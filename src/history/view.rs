//! A tab's history on the screen (M-h): over the tab's area under its
//! header, the conversation at the moment shown (the turn it falls in, as
//! the peek draws a turn, read from the transcript, so every moment back
//! to the session's start has one) and the timeline under it
//! (src/history/timeline.rs). An overlay, so it takes the keys while it is
//! up: h/l move a column through time, `[` and `]` to the turn before and
//! after, c to the next commit, w to the next wait, s between the
//! conversation and the pane's screen as it was then, `{` and `}` to the
//! tab's session before and after, `/` searches the session's turns and
//! n and N go to the next and last match, Esc back to now and, at now,
//! closes it, as the key that opened it does; any other key closes it and
//! goes on to the tab, so typing goes to Claude as before. A click on the
//! lanes shows that moment, and the wheel moves through time.
//!
//! The server keeps what it draws current on each draw
//! (`Histories::before_draw`): its place, the timeline's model of the
//! session shown, and the screen at the moment shown, a snapshot kept then
//! or, at now, the pane as it is. The pane itself is never resized for it,
//! so Claude doesn't draw itself again.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::lanes::Said;
use super::timeline::{self, Model, Move};
use crate::mux::compose::Frame;
use crate::mux::input::{Key, KeyCode, Mouse};
use crate::mux::{PaneId, TabId};
use crate::sidebar::peek::{prompt_lines, reply_lines};
use crate::sidebar::text;
use crate::ui::draw::{self, Gesture};
use crate::ui::field::{Edit, Field};
use crate::ui::kit::{self, Tone};
use crate::ui::pointer::Pointer;
use crate::ui::{Look, Outcome, Overlay, Step};

pub struct HistoryView {
    pub tab: TabId,
    pub pane: PaneId,
    /// The tab's area under its header, as the server last found it.
    pub area: Option<Rect>,
    pub model: Model,
    /// The screen at the moment shown; `None` when none was kept from then.
    pub screen: Option<Vec<Vec<Span<'static>>>>,
    /// A header says which moment is shown, so the keys row needn't.
    pub header: bool,
    /// The terminal draws the kit's half circles.
    pub caps: bool,
    /// The moment shown, `None` being now.
    pub shown: Option<i64>,
    /// The earlier session shown, by its place among the pane's, `None`
    /// being the one it has now; how many it has, its own counted; and
    /// what the header says of the one shown, with no earlier one nothing.
    pub session: Option<usize>,
    pub sessions: usize,
    pub label: Option<String>,
    /// Switched to an earlier session: shown from its first turn once its
    /// transcript is read.
    from_first: bool,
    /// The pane's screen at the moment shown, in place of the conversation
    /// (s).
    pub screen_mode: bool,
    /// The session's transcript couldn't be read, or holds nothing.
    pub unreadable: bool,
    /// The search being typed (/), and the one taken, which n and N follow.
    typing: Option<Field>,
    pub find: String,
    /// The turns the search found, and what they were worked out for (the
    /// words, the session, the turns' count and the last turn's copy), so
    /// a draw doesn't search the whole session again.
    found: Vec<usize>,
    found_for: (String, Option<usize>, usize, usize),
    /// The keys bound to opening it, which close it too.
    toggles: Vec<Key>,
    /// Where the lanes went, for a click.
    plot: Rect,
    /// Where each key on the keys row went, with the key it names, for a
    /// click.
    keys: Vec<(Rect, String)>,
    /// Where easy mode's × went, for a click.
    close: Option<Rect>,
}

impl HistoryView {
    pub fn new(tab: TabId, pane: PaneId, toggles: Vec<Key>) -> HistoryView {
        HistoryView {
            tab,
            pane,
            area: None,
            model: Model::default(),
            screen: None,
            header: false,
            caps: false,
            shown: None,
            session: None,
            sessions: 1,
            label: None,
            from_first: false,
            screen_mode: false,
            unreadable: false,
            typing: None,
            find: String::new(),
            found: Vec::new(),
            found_for: (String::new(), None, 0, 0),
            toggles,
            plot: Rect::default(),
            keys: Vec::new(),
            close: None,
        }
    }

    /// Once the server has given it the model of the session shown: an
    /// earlier session switched to goes to its first turn, and one no
    /// longer there gives way to the session now.
    pub fn settle(&mut self) {
        if self.session.is_some_and(|i| i + 1 >= self.sessions) {
            self.session = None;
            self.shown = None;
            self.from_first = false;
        }
        if self.from_first && self.model.lanes.first.is_some() {
            let first = self.model.lanes.turns.first().copied();
            self.shown = Some(first.unwrap_or(self.model.start));
            self.from_first = false;
        }
    }

    /// What the header says: the session shown, when there are more than
    /// one, and the moment shown when it isn't now.
    pub fn viewing(&self, now: i64) -> Option<String> {
        let moment = self.shown.map(|at| timeline::viewing(at, now));
        match (&self.label, moment) {
            (Some(l), Some(m)) => Some(format!("{l} · {m}")),
            (Some(l), None) => Some(l.clone()),
            (None, m) => m,
        }
    }

    /// `{` (`back`) and `}`: the session before or after.
    fn switch(&mut self, back: bool) -> Step {
        let to = match (self.session, back) {
            (None, true) if self.sessions > 1 => Some(self.sessions - 2),
            (Some(i), true) if i > 0 => Some(i - 1),
            (Some(i), false) if i + 2 < self.sessions => Some(i + 1),
            (Some(_), false) => None,
            _ => return Step::Same,
        };
        self.session = to;
        self.shown = None;
        self.from_first = to.is_some();
        self.model = Model::default();
        Step::Redraw
    }

    /// The search just taken: the first match from the turn shown on.
    fn next_match_from_here(&mut self) {
        let found = self.matches().to_vec();
        let here = self
            .model
            .lanes
            .talk_at(self.shown.unwrap_or(self.model.now));
        if here.is_some_and(|h| found.contains(&h)) {
            return;
        }
        self.next_match(true);
    }

    /// The turns the search finds, worked out again only when the words
    /// or the session's turns changed.
    fn matches(&mut self) -> &[usize] {
        let talk = &self.model.lanes.talk;
        let key = (
            self.find.clone(),
            self.session,
            talk.len(),
            talk.last()
                .map_or(0, |t| std::sync::Arc::as_ptr(t) as usize),
        );
        if key != self.found_for {
            self.found = self.model.lanes.find(&self.find);
            self.found_for = key;
        }
        &self.found
    }

    /// n (`on`) and N: the turn of the next or last match.
    fn next_match(&mut self, on: bool) -> Step {
        let found = self.matches().to_vec();
        let talk = &self.model.lanes.talk;
        let here = self
            .model
            .lanes
            .talk_at(self.shown.unwrap_or(self.model.now));
        let to = if on {
            found
                .iter()
                .copied()
                .find(|i| here.is_none_or(|h| *i > h))
                .or(found.first().copied())
        } else {
            found
                .iter()
                .rev()
                .copied()
                .find(|i| here.is_none_or(|h| *i < h))
                .or(found.last().copied())
        };
        let Some(at) = to.map(|i| talk[i].at) else {
            return Step::Same;
        };
        self.shown = Some(at.min(self.model.now - 1).max(self.model.start));
        Step::Redraw
    }

    fn go(&mut self, how: Move) -> Step {
        let cols = self.plot.width.max(1);
        let to = self.model.moved(self.shown, how, cols);
        if to == self.shown {
            return Step::Same;
        }
        self.shown = to;
        Step::Redraw
    }

    /// What the chip under the screen says at the moment shown: how long it
    /// waited on you, and what you chose.
    fn chip(&self) -> Option<String> {
        let at = self.shown?;
        if let Some(a) = self.model.answer_at(at) {
            return Some(format!(
                "waited {} for you · you chose {}",
                timeline::span_words(a.at - a.asked),
                a.chose
            ));
        }
        let (from, to) = self.model.wait_at(at)?;
        Some(if to >= self.model.now {
            format!("waiting on you for {}", timeline::span_words(to - from))
        } else {
            format!("waited {} for you", timeline::span_words(to - from))
        })
    }

    fn draw_screen(&self, frame: &mut Frame, area: Rect, look: &Look) {
        for y in area.top()..area.bottom() {
            for x in area.left()..area.right() {
                frame.buf[(x, y)].reset();
            }
        }
        frame.links.clear_area(area);
        let chip = self.chip();
        let search = self.search_line(look);
        let below = u16::from(chip.is_some()) + u16::from(search.is_some());
        let rows = usize::from(area.height.saturating_sub(below));
        if !self.screen_mode {
            self.draw_talk(
                frame,
                Rect {
                    height: rows as u16,
                    ..area
                },
                look,
            );
        } else {
            match &self.screen {
                Some(lines) => {
                    // The end of the screen, where Claude asks and you type,
                    // when the screen was taller than the room here.
                    let from = lines.len().saturating_sub(rows);
                    for (i, line) in lines[from..].iter().enumerate() {
                        draw::put_line(
                            &mut frame.buf,
                            area.x,
                            area.y + i as u16,
                            area.width,
                            &Line::from(line.clone()),
                        );
                    }
                }
                None => {
                    let say = if self.session.is_some() {
                        "No screen was kept of an earlier session: s shows its conversation"
                    } else {
                        "No screen was kept from then: a tab's screens are kept in memory from when the server started; s shows the conversation"
                    };
                    draw::put_line(
                        &mut frame.buf,
                        area.x + 1,
                        area.y,
                        area.width.saturating_sub(1),
                        &Line::from(Span::styled(say, look.dim())),
                    );
                }
            }
        }
        if let Some(words) = chip {
            let spans = kit::chip(&words, Tone::Accent, self.caps, &look.theme);
            draw::put_line(
                &mut frame.buf,
                area.x + 1,
                area.bottom() - below,
                area.width.saturating_sub(1),
                &Line::from(spans),
            );
        }
        if let Some(line) = search {
            draw::put_line(
                &mut frame.buf,
                area.x + 1,
                area.bottom() - 1,
                area.width.saturating_sub(1),
                &line,
            );
        }
    }

    /// The search's row: what is being typed after `/`, or the search
    /// taken with which of its matches is shown.
    fn search_line(&self, look: &Look) -> Option<Line<'static>> {
        if let Some(field) = &self.typing {
            let mut spans = vec![Span::styled("/", Tone::Accent.style(&look.theme))];
            spans.extend(field.one_row(60, look.text(), Tone::Accent.style(&look.theme)));
            return Some(Line::from(spans));
        }
        if self.find.is_empty() {
            return None;
        }
        let found = &self.found;
        let here = self
            .model
            .lanes
            .talk_at(self.shown.unwrap_or(self.model.now));
        let words = match found.iter().position(|i| Some(*i) == here) {
            _ if found.is_empty() => "no turn says it".to_string(),
            Some(n) => format!(
                "turn {} of {} found · n N for the others",
                n + 1,
                found.len()
            ),
            None => format!("{} turns found · n N to go to them", found.len()),
        };
        Some(Line::from(vec![
            Span::styled(format!("/{} ", self.find), look.text()),
            Span::styled(words, look.dim()),
        ]))
    }

    /// The conversation from the turn the moment shown falls in, as the
    /// peek draws a turn: your prompt, then what Claude said and the tools
    /// it called in a few words, scrolled to the search's first match in
    /// it when that is further down.
    fn draw_talk(&self, frame: &mut Frame, area: Rect, look: &Look) {
        let talk = &self.model.lanes.talk;
        let at = self.shown.unwrap_or(self.model.now);
        let Some(from) = self.model.lanes.talk_at(at) else {
            let say = if self.model.lanes.first.is_some() {
                "Nothing was said in this session yet"
            } else if self.unreadable {
                "This session's transcript couldn't be read, or holds nothing"
            } else {
                "Reading the conversation…"
            };
            draw::put_line(
                &mut frame.buf,
                area.x + 1,
                area.y,
                area.width.saturating_sub(1),
                &Line::from(Span::styled(say, look.dim())),
            );
            return;
        };
        let cols = usize::from(area.width.saturating_sub(2)).max(4);
        let rows = usize::from(area.height);
        let find = self.find.to_lowercase();
        let mut lines: Vec<(String, Style)> = Vec::new();
        let mut hit: Option<usize> = None;
        for (i, turn) in talk.iter().enumerate().skip(from) {
            if i > from {
                // Past the room and past the first turn's match: enough.
                if lines.len() >= rows + hit.unwrap_or(0) {
                    break;
                }
                lines.push((String::new(), Style::new()));
            }
            if !turn.prompt.is_empty() {
                lines.extend(
                    prompt_lines(&turn.prompt, cols)
                        .into_iter()
                        .map(|l| (l, look.dim())),
                );
                lines.push((String::new(), Style::new()));
            }
            for said in &turn.said {
                match said {
                    Said::Text(t) => {
                        lines.extend(reply_lines(t, cols).into_iter().map(|l| (l, look.text())))
                    }
                    Said::Tool(t) => lines.push((text::cut(&format!("⏺ {t}"), cols), look.dim())),
                }
            }
            if i == from && !find.is_empty() {
                // The words, else their first word, where wrapping split
                // them over two lines.
                let first = find.split_whitespace().next().unwrap_or("");
                let at = |w: &str| lines.iter().position(|(l, _)| l.to_lowercase().contains(w));
                hit = at(&find).or_else(|| at(first).filter(|_| !first.is_empty()));
            }
        }
        // The match in sight, a few lines of what led to it above.
        let top = hit
            .filter(|h| *h >= rows)
            .map_or(0, |h| h.saturating_sub(3));
        for (y, (line, style)) in lines.iter().skip(top).take(rows).enumerate() {
            let spans = highlighted(line, *style, &find, look);
            draw::put_line(
                &mut frame.buf,
                area.x + 1,
                area.y + y as u16,
                area.width.saturating_sub(1),
                &Line::from(spans),
            );
        }
    }
}

/// A line with the search's words in it lit.
fn highlighted(line: &str, style: Style, find: &str, look: &Look) -> Vec<Span<'static>> {
    let lower = line.to_lowercase();
    // Lowercasing that changes a character's length leaves the offsets
    // unsure: unlit.
    let same = line
        .chars()
        .all(|c| c.to_lowercase().map(char::len_utf8).sum::<usize>() == c.len_utf8());
    if find.is_empty() || !same {
        return vec![Span::styled(line.to_string(), style)];
    }
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = lower[at..].find(find) {
        let (start, end) = (at + i, at + i + find.len());
        out.push(Span::styled(line[at..start].to_string(), style));
        out.push(Span::styled(
            line[start..end].to_string(),
            Tone::Needs.bold(&look.theme),
        ));
        at = end;
    }
    out.push(Span::styled(line[at..].to_string(), style));
    out
}

impl Overlay for HistoryView {
    fn kind(&self) -> &'static str {
        "history"
    }

    fn passes_chords_on(&self) -> bool {
        self.typing.is_none()
    }

    fn draw(&mut self, _buf: &mut Buffer, _look: &Look) {}

    fn draw_frame(&mut self, canvas: &mut dyn crate::ui::Canvas, look: &Look) {
        let Some(frame) = Frame::of(canvas) else {
            return;
        };
        let Some(area) = self.area.map(|a| a.intersection(frame.buf.area)) else {
            return;
        };
        if !self.find.is_empty() {
            self.matches();
        }
        let rows = self.model.rows();
        if area.height < rows || area.width == 0 {
            return;
        }
        let screen = Rect {
            height: area.height - rows,
            ..area
        };
        if screen.height > 0 {
            self.draw_screen(frame, screen, look);
        }
        let lanes = Rect::new(area.x, screen.bottom(), area.width, rows);
        let mut more = vec![(
            "s",
            if self.screen_mode {
                "conversation"
            } else {
                "screen"
            },
        )];
        more.push(("/", "search"));
        if !self.find.is_empty() {
            more.push(("n N", "matches"));
        }
        if self.sessions > 1 {
            more.push(("{ }", "sessions"));
        }
        let viewing = (!self.header)
            .then(|| self.viewing(crate::util::now_secs()))
            .flatten();
        (self.plot, self.keys) = timeline::draw_timeline(
            frame,
            lanes,
            &self.model,
            self.shown,
            &look.theme,
            &more,
            viewing,
        );
        // Easy mode's ×, at the keys row's right end.
        self.close = look.close.then(|| {
            let at = Rect::new(lanes.right().saturating_sub(4), lanes.bottom() - 1, 3, 1);
            draw::put_line(
                &mut frame.buf,
                at.x,
                at.y,
                at.width,
                &Line::from(Span::styled(" × ", look.dim())),
            );
            at
        });
    }

    fn key(&mut self, key: Key, _look: &Look) -> Step {
        if let Some(field) = &mut self.typing {
            return match key.code {
                KeyCode::Esc => {
                    self.typing = None;
                    Step::Redraw
                }
                KeyCode::Enter => {
                    self.find = field.text().trim().to_string();
                    self.typing = None;
                    // From the turn before the one shown, so a match in it
                    // is the first gone to.
                    self.next_match_from_here();
                    Step::Redraw
                }
                _ => match field.key(key) {
                    Edit::Not => Step::Same,
                    _ => Step::Redraw,
                },
            };
        }
        if self.toggles.contains(&key) {
            return Step::Close(Outcome::Dismissed);
        }
        let plain = !key.mods.alt && !key.mods.ctrl;
        match key.code {
            // An earlier session's Esc comes back to now, the session in
            // front.
            KeyCode::Esc if self.shown.is_some() || self.session.is_some() => {
                self.shown = None;
                self.session = None;
                self.from_first = false;
                Step::Redraw
            }
            KeyCode::Esc => Step::Close(Outcome::Dismissed),
            KeyCode::Left if plain => self.go(Move::Back),
            KeyCode::Right if plain => self.go(Move::On),
            KeyCode::Char('h') if plain => self.go(Move::Back),
            KeyCode::Char('l') if plain => self.go(Move::On),
            KeyCode::Char('[') if plain => self.go(Move::PrevTurn),
            KeyCode::Char(']') if plain => self.go(Move::NextTurn),
            KeyCode::Char('c') if plain => self.go(Move::NextCommit),
            KeyCode::Char('w') if plain => self.go(Move::NextWait),
            KeyCode::Char('s') if plain => {
                self.screen_mode = !self.screen_mode;
                Step::Redraw
            }
            KeyCode::Char('{') if plain => self.switch(true),
            KeyCode::Char('}') if plain => self.switch(false),
            KeyCode::Char('/') if plain => {
                self.typing = Some(Field::new().with_text(self.find.clone()));
                Step::Redraw
            }
            KeyCode::Char('n') if plain && !self.find.is_empty() => self.next_match(true),
            KeyCode::Char('N') if plain && !self.find.is_empty() => self.next_match(false),
            _ => Step::Pass,
        }
    }

    /// A paste goes into the search being typed, else closes it and goes
    /// on to the tab, as typing does.
    fn paste(&mut self, text: &str, _look: &Look) -> Step {
        match &mut self.typing {
            Some(field) => {
                field.paste(text);
                Step::Redraw
            }
            None => Step::Pass,
        }
    }

    /// A hand over easy mode's × and the timeline a click moves to, the
    /// arrow everywhere else, since a click there only closes it or does
    /// nothing.
    fn pointer(&self, col: u16, row: u16, _look: &Look) -> Option<Pointer> {
        let within = |r: Rect| col >= r.x && col < r.right() && row >= r.y && row < r.bottom();
        let pressed = self.close.is_some_and(within)
            || self.keys.iter().any(|(r, _)| within(*r))
            || (self.plot.width > 0 && within(self.plot));
        Some(if pressed {
            Pointer::Hand
        } else {
            Pointer::Arrow
        })
    }

    fn mouse(&mut self, mouse: Mouse, look: &Look) -> Step {
        match draw::gesture(&mouse) {
            Gesture::WheelUp => self.go(Move::Back),
            Gesture::WheelDown => self.go(Move::On),
            // Easy mode's ×, or the header over it (its History key among
            // what is there), closes it.
            Gesture::Click
                if (self.close.is_some_and(|c| {
                    mouse.col >= c.x && mouse.col < c.right() && mouse.row == c.y
                }) || self.area.is_some_and(|a| mouse.row < a.y)) =>
            {
                Step::Close(Outcome::Dismissed)
            }
            Gesture::Click
                if let Some((r, keys)) = self.keys.iter().find(|(r, _)| {
                    mouse.row == r.y && mouse.col >= r.x && mouse.col < r.right()
                }) =>
            {
                // The key under the click among the ones it names (`h` of
                // `h/l`), the first when the click is on its words.
                let at = usize::from(mouse.col - r.x);
                let pick = keys
                    .chars()
                    .nth(at)
                    .filter(|c| !c.is_whitespace() && *c != '/' || keys == "/")
                    .unwrap_or_else(|| keys.chars().next().unwrap_or(' '));
                let code = if keys == "Esc" {
                    KeyCode::Esc
                } else {
                    KeyCode::Char(pick)
                };
                let key = Key {
                    code,
                    mods: crate::mux::input::Mods::NONE,
                };
                // A click on a key does what it says, never typing it
                // into a search being typed.
                self.typing = None;
                self.key(key, look)
            }
            Gesture::Click
                if self.plot.width > 0
                    && mouse.col >= self.plot.x
                    && mouse.col < self.plot.right()
                    && mouse.row >= self.plot.y
                    && mouse.row < self.plot.bottom() =>
            {
                let per = self.model.per_col(self.plot.width);
                let col = f64::from(mouse.col - self.plot.x) + 0.5;
                let at = self.model.start + (col * per) as i64;
                self.shown = (at < self.model.now - per as i64).then_some(at);
                Step::Redraw
            }
            _ => Step::Same,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::State;
    use crate::history::lanes::{Answer, Lanes, Said, Talk};
    use crate::history::timeline::ROWS;
    use crate::mux::input::Mods;
    use std::sync::Arc;

    fn talk(at: i64, prompt: &str, said: &[&str]) -> Arc<Talk> {
        Arc::new(Talk {
            at,
            prompt: prompt.into(),
            said: said
                .iter()
                .map(|s| match s.strip_prefix("tool:") {
                    Some(t) => Said::Tool(t.into()),
                    None => Said::Text((*s).into()),
                })
                .collect(),
        })
    }

    fn view() -> HistoryView {
        let mut lanes = Lanes::default();
        lanes.first = Some(1000);
        lanes.turns = vec![1000, 2200];
        lanes.talk = vec![
            talk(
                1000,
                "Rename the Widget type",
                &["Renaming it.", "tool:Bash: cargo check"],
            ),
            talk(2200, "Now update the docs", &["The docs say Gadget now."]),
        ];
        lanes.answers = vec![Answer {
            asked: 2000,
            at: 2360,
            chose: "1. Fix it".into(),
        }];
        let mut v = HistoryView::new(
            TabId(1),
            PaneId(2),
            vec![Key {
                code: KeyCode::Char('h'),
                mods: Mods {
                    alt: true,
                    ..Mods::NONE
                },
            }],
        );
        v.model = Model {
            start: 1000,
            now: 4000,
            states: vec![(1000, Some(State::Working)), (2000, Some(State::Waiting))],
            lanes,
            window: 200_000,
        };
        v.area = Some(Rect::new(0, 0, 112, 30));
        v.screen = Some(vec![
            vec![Span::raw("first")],
            vec![Span::raw("❯ 1. Fix it")],
        ]);
        v
    }

    fn key(c: char) -> Key {
        Key {
            code: KeyCode::Char(c),
            mods: Mods::NONE,
        }
    }

    fn text(frame: &Frame, y: u16) -> String {
        (0..frame.buf.area.width)
            .map(|x| frame.buf[(x, y)].symbol().to_string())
            .collect::<String>()
            .trim_end()
            .to_string()
    }

    fn rows(frame: &Frame) -> Vec<String> {
        (0..frame.buf.area.height).map(|y| text(frame, y)).collect()
    }

    #[test]
    fn a_moment_with_no_snapshot_shows_its_turn_and_s_its_screen() {
        let mut v = view();
        v.screen = None;
        v.shown = Some(1500);
        let look = Look::default();
        let mut frame = Frame::new(112, 30);
        v.draw_frame(&mut frame, &look);
        assert_eq!(text(&frame, 0), " › Rename the Widget type");
        assert_eq!(text(&frame, 2), " Renaming it.");
        assert_eq!(text(&frame, 3), " ⏺ Bash: cargo check");
        assert_eq!(
            text(&frame, 5),
            " › Now update the docs",
            "the turns after it"
        );
        assert_eq!(v.key(key('s'), &look), Step::Redraw);
        let mut frame = Frame::new(112, 30);
        v.draw_frame(&mut frame, &look);
        assert!(text(&frame, 0).contains("No screen was kept from then"));
        v.screen = Some(vec![vec![Span::raw("the screen then")]]);
        let mut frame = Frame::new(112, 30);
        v.draw_frame(&mut frame, &look);
        assert_eq!(text(&frame, 0), "the screen then");
        assert_eq!(v.key(key('s'), &look), Step::Redraw);
        assert!(!v.screen_mode, "s again: the conversation");
    }

    #[test]
    fn braces_switch_to_the_session_before_from_its_first_turn() {
        let mut v = view();
        let look = Look::default();
        assert_eq!(v.key(key('{'), &look), Step::Same, "no session before");
        v.sessions = 3;
        assert_eq!(v.key(key('{'), &look), Step::Redraw);
        assert_eq!(v.session, Some(1));
        // The server gives it the earlier session's model, then it goes to
        // its first turn.
        v.label = Some("session 2 of 3 · before /wt".into());
        v.model.lanes.first = Some(400);
        v.model.lanes.turns = vec![450, 700];
        v.model.start = 400;
        v.model.now = 900;
        v.settle();
        assert_eq!(v.shown, Some(450));
        assert!(
            v.viewing(1000)
                .unwrap()
                .starts_with("session 2 of 3 · before /wt · viewing ")
        );
        assert_eq!(v.key(key('{'), &look), Step::Redraw);
        assert_eq!(v.session, Some(0));
        assert_eq!(v.key(key('{'), &look), Step::Same, "the first already");
        assert_eq!(v.key(key('}'), &look), Step::Redraw);
        assert_eq!(v.key(key('}'), &look), Step::Redraw);
        assert_eq!(
            (v.session, v.shown),
            (None, None),
            "the session now, at now"
        );
        assert_eq!(v.key(key('{'), &look), Step::Redraw);
        let esc = Key {
            code: KeyCode::Esc,
            mods: Mods::NONE,
        };
        assert_eq!(v.key(esc, &look), Step::Redraw);
        assert_eq!((v.session, v.shown), (None, None), "Esc comes back to now");
        assert_eq!(v.key(key('}'), &look), Step::Same);
    }

    #[test]
    fn slash_searches_the_turns_and_n_goes_to_the_next_match() {
        let mut v = view();
        v.model.lanes.talk.push(talk(3000, "Ship the gadget", &[]));
        v.model.lanes.turns.push(3000);
        let look = Look::default();
        let mut frame = Frame::new(112, 30);
        v.draw_frame(&mut frame, &look);
        assert_eq!(v.key(key('/'), &look), Step::Redraw);
        for c in "gadget".chars() {
            v.key(key(c), &look);
        }
        let enter = Key {
            code: KeyCode::Enter,
            mods: Mods::NONE,
        };
        // At now, the last turn says it: it stays there.
        assert_eq!(v.key(enter, &look), Step::Redraw);
        assert_eq!(v.find, "gadget");
        assert_eq!(v.key(key('n'), &look), Step::Redraw);
        assert_eq!(v.shown, Some(2200), "from the first again");
        let mut frame = Frame::new(112, 30);
        v.draw_frame(&mut frame, &look);
        assert_eq!(text(&frame, 0), " › Now update the docs");
        let all = rows(&frame);
        assert!(
            all.iter().any(|l| l.contains("/gadget turn 1 of 2 found")),
            "{all:?}"
        );
        assert_eq!(v.key(key('n'), &look), Step::Redraw);
        assert_eq!(v.shown, Some(3000));
        let shift_n = Key {
            code: KeyCode::Char('N'),
            mods: Mods::NONE,
        };
        assert_eq!(v.key(shift_n, &look), Step::Redraw);
        assert_eq!(v.shown, Some(2200));
    }

    #[test]
    fn says_so_when_a_sessions_transcript_couldnt_be_read() {
        let mut v = HistoryView::new(TabId(1), PaneId(2), Vec::new());
        v.area = Some(Rect::new(0, 0, 112, 20));
        let look = Look::default();
        let mut frame = Frame::new(112, 20);
        v.draw_frame(&mut frame, &look);
        assert!(text(&frame, 0).contains("Reading the conversation"));
        v.unreadable = true;
        let mut frame = Frame::new(112, 20);
        v.draw_frame(&mut frame, &look);
        assert!(text(&frame, 0).contains("couldn't be read"));
    }

    #[test]
    fn a_line_whose_lowercase_moves_its_characters_is_left_unlit() {
        let look = Look::default();
        let spans = highlighted("İé ẞ", Style::new(), "é", &look);
        assert_eq!(spans.len(), 1);
        let spans = highlighted("a Gadget b", Style::new(), "gadget", &look);
        assert_eq!(spans[1].content, "Gadget");
    }

    #[test]
    fn headerless_it_says_the_session_and_moment_before_the_keys() {
        let mut v = view();
        v.sessions = 3;
        v.session = Some(0);
        v.label = Some("session 1 of 3 · before /wt".into());
        v.shown = Some(1500);
        let mut frame = Frame::new(100, 30);
        v.draw_frame(&mut frame, &Look::default());
        let keys = text(&frame, 29);
        assert!(
            keys.contains("session 1 of 3 · before /wt · viewing"),
            "{keys}"
        );
        assert!(keys.starts_with(" h/l move in time"), "{keys}");
    }

    #[test]
    fn an_empty_lane_gives_its_rows_to_the_conversation() {
        let mut v = view();
        v.shown = Some(1500);
        let mut frame = Frame::new(112, 30);
        v.draw_frame(&mut frame, &Look::default());
        let all = rows(&frame);
        assert!(!all.iter().any(|l| l.contains("commits")), "{all:?}");
        let rule = all.iter().position(|l| l.starts_with("───")).unwrap();
        assert_eq!(rule, 30 - usize::from(v.model.rows()));
        assert!(v.model.rows() < ROWS);
    }

    #[test]
    fn draws_the_screen_then_and_what_you_chose() {
        let mut v = view();
        v.screen_mode = true;
        v.shown = Some(2100);
        let mut frame = Frame::new(112, 30);
        v.draw_frame(&mut frame, &Look::default());
        assert_eq!(text(&frame, 0), "first");
        assert_eq!(text(&frame, 1), "❯ 1. Fix it");
        let chip = text(&frame, 30 - v.model.rows() - 1);
        assert!(
            chip.contains("waited 6m for you · you chose 1. Fix it"),
            "{chip}"
        );
        assert!(
            text(&frame, 30 - v.model.rows()).starts_with("───"),
            "the timeline under it"
        );
    }

    #[test]
    fn keys_move_through_time_and_esc_comes_back_then_closes() {
        let mut v = view();
        let look = Look::default();
        let mut frame = Frame::new(112, 30);
        v.draw_frame(&mut frame, &look);
        assert_eq!(v.key(key('['), &look), Step::Redraw);
        assert_eq!(v.shown, Some(2200));
        assert_eq!(v.key(key('w'), &look), Step::Redraw);
        assert_eq!(v.shown, Some(2000));
        assert_eq!(v.key(key('h'), &look), Step::Redraw);
        assert_eq!(v.shown, Some(1970));
        let esc = Key {
            code: KeyCode::Esc,
            mods: Mods::NONE,
        };
        assert_eq!(v.key(esc, &look), Step::Redraw);
        assert_eq!(v.shown, None);
        assert_eq!(v.key(esc, &look), Step::Close(Outcome::Dismissed));
        assert_eq!(v.key(key('x'), &look), Step::Pass, "typing goes to the tab");
        assert_eq!(
            v.paste("a prompt", &look),
            Step::Pass,
            "and so does a paste"
        );
        let alt_left = Key {
            code: KeyCode::Left,
            mods: Mods {
                alt: true,
                ..Mods::NONE
            },
        };
        assert_eq!(v.key(alt_left, &look), Step::Pass, "M-Left moves to a pane");
        let toggle = v.toggles[0];
        assert_eq!(v.key(toggle, &look), Step::Close(Outcome::Dismissed));
    }

    #[test]
    fn says_so_when_no_screen_was_kept() {
        let mut v = view();
        v.screen_mode = true;
        v.screen = None;
        v.shown = Some(1500);
        let mut frame = Frame::new(112, 30);
        v.draw_frame(&mut frame, &Look::default());
        assert!(text(&frame, 0).contains("No screen was kept from then"));
    }
}

#[cfg(test)]
mod easy_tests {
    use super::*;
    use crate::mux::input::{Mods, MouseButton, MouseKind};

    fn click(col: u16, row: u16) -> Mouse {
        Mouse {
            kind: MouseKind::Press,
            button: MouseButton::Left,
            col,
            row,
            mods: Mods::NONE,
        }
    }

    #[test]
    fn a_click_on_a_key_does_what_the_key_does() {
        let mut v = HistoryView::new(TabId(1), PaneId(2), Vec::new());
        v.model = Model {
            start: 1000,
            now: 4000,
            window: 200_000,
            ..Model::default()
        };
        v.sessions = 2;
        v.area = Some(Rect::new(0, 0, 112, 20));
        let look = Look::default();
        let mut frame = Frame::new(112, 20);
        v.draw_frame(&mut frame, &look);
        let at = |v: &HistoryView, key: &str| {
            v.keys
                .iter()
                .find(|(_, k)| k == key)
                .map(|(r, _)| (r.x, r.y))
                .unwrap()
        };
        let (x, y) = at(&v, "s");
        assert_eq!(v.mouse(click(x, y), &look), Step::Redraw);
        assert!(v.screen_mode);
        let (x, y) = at(&v, "h/l");
        assert_eq!(v.mouse(click(x, y), &look), Step::Redraw, "h");
        assert!(v.shown.is_some());
        let (x, y) = at(&v, "{ }");
        assert_eq!(v.mouse(click(x, y), &look), Step::Redraw, "{{");
        assert_eq!(v.session, Some(0));
        let (x, y) = at(&v, "/");
        assert_eq!(
            v.mouse(click(x + 2, y), &look),
            Step::Redraw,
            "on its words"
        );
        assert!(v.typing.is_some());
    }

    #[test]
    fn easy_modes_cross_closes_it_and_clicks_follow_menu_mouse() {
        let mut v = HistoryView::new(TabId(1), PaneId(2), Vec::new());
        v.model = Model {
            start: 1000,
            now: 4000,
            window: 200_000,
            ..Model::default()
        };
        v.area = Some(Rect::new(0, 4, 112, 30));
        let look = Look {
            close: true,
            ..Look::default()
        };
        let mut frame = Frame::new(112, 34);
        v.draw_frame(&mut frame, &look);
        let cross = v.close.expect("drawn with easy_keys");
        assert_eq!(frame.buf[(cross.x + 1, cross.y)].symbol(), "×");
        let lanes_row = 34 - v.model.rows() + 1;
        assert_eq!(v.mouse(click(60, lanes_row), &look), Step::Redraw);
        assert_eq!(
            v.mouse(click(30, 2), &look),
            Step::Close(Outcome::Dismissed),
            "the header"
        );
        assert_eq!(
            v.mouse(click(cross.x + 1, cross.y), &look),
            Step::Close(Outcome::Dismissed)
        );
    }
}
