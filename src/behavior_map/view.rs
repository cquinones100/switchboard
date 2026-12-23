//! The behavior map view, `switchboard behavior-map view`, beside the
//! tab's pane: the outcome, the map as a Mermaid flowchart (a picture
//! where the terminal takes them, through the PR view's renderer,
//! `views::pictures`, else characters), a compact legend, and the
//! behaviors by their short ids with their status under it, the latest
//! event's changes marked. j and k choose a behavior and Enter (or a click)
//! shows its details in a box over the view; h and l step to the event
//! before or after, g to the first and G back to the latest, as does a
//! click on the footer's slider. In the past the view is headed
//! "History: <time>" and draws that event's map with what changed at it
//! lit and why; it only reads, so nothing there changes the history or
//! the work, and the chat stays the way to steer.
//!
//! The history's file is looked at four times a second, by its size and
//! modified time as the code viewer follows its file (`code::view`), and
//! read again when either changes, the folder found again each time so the
//! view follows the history into `prd-<n>/` when the PR opens. A new event
//! never moves the view off an earlier one chosen, and the behavior chosen
//! stays chosen by its id.

use std::collections::HashSet;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant, SystemTime};

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, MouseButton, MouseEvent, MouseEventKind,
};
use crossterm::terminal;
use switchboard_ui::events::{self, Next};
use switchboard_ui::input::Key;
use switchboard_ui::kit::nav::{self, Move};

use super::diagram;
use super::history::{self, HISTORY, Recorded, State, Status};
use crate::views::markdown::{Doc, Line, Markdown, Span, Style};
use crate::views::pictures::{Got, Pictures};

/// How often the history's file is looked at.
const POLL: Duration = Duration::from_millis(250);

const DIM: u8 = 244;
const TEXT: u8 = 252;
const YELLOW: u8 = 220;
const BLUE: u8 = 75;

fn color(status: Status) -> u8 {
    match status {
        Status::Untested => 248,
        Status::Red => 203,
        Status::Green => 114,
        Status::Question => 214,
        Status::Discovery => 141,
        Status::Deferred => 67,
        Status::Discarded => 240,
    }
}

use super::diagram::mark;

/// What came of a key or the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Same,
    Redraw,
    Quit,
}

/// Where the footer's parts are, by column: the step back, the track, the
/// step on, and "G latest".
struct Slider {
    text: String,
    back: (usize, usize),
    track: (usize, usize),
    on: (usize, usize),
    latest: (usize, usize),
}

pub struct Viewer {
    dir: PathBuf,
    pr: Option<u64>,
    /// The history's file as last found, its size and modified time.
    file: PathBuf,
    seen: Option<(u64, SystemTime)>,
    history: Vec<Recorded>,
    /// The event chosen, by its number; None follows the latest.
    at: Option<u64>,
    /// The behavior chosen, by its id.
    chosen: Option<String>,
    details: bool,
    /// The first of the details' lines the box shows, which j, k and the
    /// wheel move.
    details_top: usize,
    top: usize,
    cols: usize,
    rows: usize,
    lines: Vec<Line>,
    links: Vec<String>,
    placed: Vec<crate::views::markdown::Placement>,
    /// The line each behavior's row is on, in the list's order.
    rows_of: Vec<(usize, String)>,
    markdown: Option<(String, Markdown)>,
    /// The last diagram drawn as a picture, shown in place of a newer one
    /// until its picture is had, so a new event never flickers through
    /// characters first.
    drawn: Option<(String, Markdown)>,
    /// The diagrams Mermaid couldn't draw, by their key, which stay
    /// characters.
    failed: HashSet<String>,
    pictures: Option<Pictures>,
}

impl Viewer {
    pub fn new(dir: PathBuf, pr: Option<u64>, cols: usize, rows: usize) -> Viewer {
        let mut v = Viewer {
            file: history::folder(&dir, pr).join(HISTORY),
            dir,
            pr,
            seen: None,
            history: Vec::new(),
            at: None,
            chosen: None,
            details: false,
            details_top: 0,
            top: 0,
            cols: cols.max(20),
            rows: rows.max(4),
            lines: Vec::new(),
            links: Vec::new(),
            placed: Vec::new(),
            rows_of: Vec::new(),
            markdown: None,
            drawn: None,
            failed: HashSet::new(),
            pictures: None,
        };
        v.reload();
        v.lay_out();
        v
    }

    pub fn with_pictures(mut self, mut pictures: Pictures) -> Viewer {
        // The diagram laid out already, before there were pictures to ask.
        if let Some((_, md)) = &self.markdown {
            pictures.ask(md.wanted());
        }
        self.pictures = Some(pictures);
        self.lay_out();
        self
    }

    /// The history read again when its file changed (or another file is
    /// now the map's); whether it was.
    pub fn reload(&mut self) -> bool {
        // While an earlier event is chosen, the history it is from stays,
        // whichever is written to; once it has moved (into its PR's folder,
        // whole), the newest is read again.
        let newest = history::folder(&self.dir, self.pr).join(HISTORY);
        let file = if self.in_history() && self.file.is_file() {
            self.file.clone()
        } else {
            // A chosen event whose history moved can't be told from one of
            // another history: the latest shows instead.
            if self.in_history() && newest != self.file {
                self.at = None;
            }
            newest
        };
        let seen = std::fs::metadata(&file)
            .ok()
            .map(|m| (m.len(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
        if file == self.file && seen == self.seen {
            return false;
        }
        self.file = file;
        self.seen = seen;
        let was = self.history.first().map(|r| (r.seq, r.at));
        self.history = history::read(&self.file);
        // Another history in its place (the full one moved aside): a chosen
        // event of the old one gives way to the latest.
        if self.history.first().map(|r| (r.seq, r.at)) != was {
            self.at = None;
        }
        true
    }

    /// The history read again and laid out when it changed.
    pub fn follow(&mut self) -> bool {
        let changed = self.reload();
        if changed {
            self.lay_out();
        }
        changed
    }

    /// The event shown: the one chosen, else the latest.
    fn shown(&self) -> Option<usize> {
        match self.at {
            Some(seq) => self
                .history
                .iter()
                .rposition(|r| r.seq <= seq)
                .or(Some(0))
                .filter(|_| !self.history.is_empty()),
            None => self.history.len().checked_sub(1),
        }
    }

    pub fn in_history(&self) -> bool {
        self.at.is_some()
    }

    fn body(&self) -> usize {
        self.rows.saturating_sub(1).max(1)
    }

    fn go_to(&mut self, i: usize) {
        let last = self.history.len().saturating_sub(1);
        let i = i.min(last);
        self.at = (i < last).then(|| self.history[i].seq);
        self.lay_out();
    }

    fn step(&mut self, by: isize) -> Act {
        let Some(i) = self.shown() else {
            return Act::Same;
        };
        let to = i.saturating_add_signed(by);
        if to == i || to >= self.history.len() {
            return Act::Same;
        }
        self.go_to(to);
        Act::Redraw
    }

    fn latest(&mut self) -> Act {
        if self.at.take().is_none() {
            return Act::Same;
        }
        self.lay_out();
        Act::Redraw
    }

    fn choose(&mut self, by: isize) -> Act {
        if self.rows_of.is_empty() {
            return Act::Same;
        }
        let i = self
            .chosen
            .as_ref()
            .and_then(|c| self.rows_of.iter().position(|(_, id)| id == c));
        let to = match i {
            Some(i) => i.saturating_add_signed(by).min(self.rows_of.len() - 1),
            None => 0,
        };
        self.chosen = Some(self.rows_of[to].1.clone());
        self.lay_out();
        self.keep_chosen_in_sight();
        Act::Redraw
    }

    fn keep_chosen_in_sight(&mut self) {
        let Some(line) = self
            .chosen
            .as_ref()
            .and_then(|c| self.rows_of.iter().find(|(_, id)| id == c))
            .map(|(l, _)| *l)
        else {
            return;
        };
        let body = self.body();
        if line < self.top {
            self.top = line;
        } else if line >= self.top + body {
            self.top = line + 1 - body;
        }
    }

    fn scroll(&mut self, by: isize) -> Act {
        let last = self.lines.len().saturating_sub(self.body());
        let to = self.top.saturating_add_signed(by).min(last);
        if to == self.top {
            return Act::Same;
        }
        self.top = to;
        Act::Redraw
    }

    pub fn key(&mut self, key: KeyEvent) -> Act {
        if key.kind == KeyEventKind::Release {
            return Act::Same;
        }
        if self.details {
            if matches!(key.code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q')) {
                self.details = false;
                return Act::Redraw;
            }
            let page = self.details_rows() as isize;
            return match (key.code, Key::of_crossterm(&key).and_then(nav::step)) {
                (KeyCode::PageDown | KeyCode::Char(' '), _) => self.scroll_details(page),
                (KeyCode::PageUp, _) => self.scroll_details(-page),
                (_, Some(Move::Down)) => self.scroll_details(1),
                (_, Some(Move::Up)) => self.scroll_details(-1),
                (_, Some(Move::Top)) => self.scroll_details(isize::MIN / 2),
                (_, Some(Move::Bottom)) => self.scroll_details(isize::MAX / 2),
                (_, Some(Move::HalfDown)) => self.scroll_details(page / 2),
                (_, Some(Move::HalfUp)) => self.scroll_details(-page / 2),
                _ => Act::Same,
            };
        }
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => return Act::Quit,
            KeyCode::Enter if self.chosen.is_some() => {
                self.details = true;
                self.details_top = 0;
                return Act::Redraw;
            }
            KeyCode::PageDown | KeyCode::Char(' ') => return self.scroll(self.body() as isize),
            KeyCode::PageUp => return self.scroll(-(self.body() as isize)),
            _ => {}
        }
        let Some(step) = Key::of_crossterm(&key).and_then(nav::step) else {
            return Act::Same;
        };
        match step {
            Move::Down => self.choose(1),
            Move::Up => self.choose(-1),
            Move::Left => self.step(-1),
            Move::Right => self.step(1),
            Move::Top if !self.history.is_empty() => {
                self.go_to(0);
                Act::Redraw
            }
            Move::Top => Act::Same,
            Move::Bottom => self.latest(),
            Move::HalfDown => self.scroll(self.body() as isize / 2),
            Move::HalfUp => self.scroll(-(self.body() as isize) / 2),
        }
    }

    pub fn mouse(&mut self, m: MouseEvent) -> Act {
        let (col, row) = (m.column as usize, m.row as usize);
        match m.kind {
            MouseEventKind::ScrollDown if self.details => self.scroll_details(3),
            MouseEventKind::ScrollUp if self.details => self.scroll_details(-3),
            MouseEventKind::ScrollDown => self.scroll(3),
            MouseEventKind::ScrollUp => self.scroll(-3),
            MouseEventKind::Down(MouseButton::Left) if self.details => {
                self.details = false;
                Act::Redraw
            }
            MouseEventKind::Down(MouseButton::Left) if row == self.rows - 1 => {
                let s = self.slider();
                let within = |(a, b): (usize, usize)| col >= a && col < b;
                if within(s.back) {
                    self.step(-1)
                } else if within(s.on) {
                    self.step(1)
                } else if within(s.latest) {
                    self.latest()
                } else if within(s.track) && self.history.len() > 1 {
                    let w = (s.track.1 - s.track.0).max(2) - 1;
                    let n = self.history.len() - 1;
                    let i = ((col - s.track.0) * n + w / 2) / w;
                    self.go_to(i);
                    Act::Redraw
                } else {
                    Act::Same
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let line = self.top + row;
                let Some((_, id)) = self.rows_of.iter().find(|(l, _)| *l == line) else {
                    return Act::Same;
                };
                self.chosen = Some(id.clone());
                self.details = true;
                self.details_top = 0;
                self.lay_out();
                Act::Redraw
            }
            _ => Act::Same,
        }
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        self.cols = cols.max(20);
        self.rows = rows.max(4);
        self.lay_out();
    }

    /// A picture had: laid out again with it.
    pub fn picture(&mut self, got: Got) -> bool {
        if got.1.is_err() {
            self.failed.insert(got.0.clone());
        }
        let failed = got.1.is_err();
        let changed = self.pictures.as_mut().is_some_and(|p| p.got(got)) || failed;
        if changed {
            self.lay_out();
        }
        changed
    }

    pub fn graphics(&mut self) -> Vec<u8> {
        match &mut self.pictures {
            Some(p) => p.commands(&self.placed),
            None => Vec::new(),
        }
    }

    pub fn forget(&mut self) -> Vec<u8> {
        self.pictures
            .as_mut()
            .map(|p| p.forget())
            .unwrap_or_default()
    }

    fn lay_out(&mut self) {
        let mut lines: Vec<Vec<Span>> = Vec::new();
        self.rows_of.clear();
        self.placed.clear();
        self.links.clear();
        let wrap = |text: &str, cols: usize| crate::ui::draw::wrap(text, cols.saturating_sub(4));
        let Some(i) = self.shown() else {
            self.markdown = None;
            lines.push(vec![Span::new("  Behavior map", Style::fg(TEXT).bold())]);
            lines.push(vec![]);
            let words = format!(
                "No behavior map in {} yet. Claude records one as it works with /switchboard:behavior-map, and it shows here as it does.",
                self.dir.display()
            );
            for l in wrap(&words, self.cols) {
                lines.push(vec![Span::new(format!("  {l}"), Style::fg(DIM))]);
            }
            self.lines = to_lines(lines);
            self.top = 0;
            return;
        };
        let now = jiff::Zoned::now();
        let event = &self.history[i];
        let map = &event.map;
        let (changed, outcome_changed) = history::changed_at(&self.history, i);
        // Head: where in time, and how the work stands.
        let when = switchboard_ui::when::stamp(event.at, &now);
        if self.in_history() {
            lines.push(vec![
                Span::new(format!("  History: {when}"), Style::fg(YELLOW).bold()),
                Span::new(
                    format!("  ·  event {} of {}", i + 1, self.history.len()),
                    Style::fg(DIM),
                ),
            ]);
        } else {
            let state = match map.state {
                State::Active => Style::fg(114),
                State::Waiting => Style::fg(214),
                State::Finished => Style::fg(BLUE),
                State::Stopped => Style::fg(203),
            };
            lines.push(vec![
                Span::new("  Behavior map  ", Style::fg(TEXT).bold()),
                Span::new(format!("● {}", map.state.word()), state),
                Span::new(format!("  ·  updated {when}"), Style::fg(DIM)),
            ]);
        }
        for (n, l) in wrap(&format!("Outcome: {}", map.outcome), self.cols)
            .into_iter()
            .enumerate()
        {
            let mut spans = vec![Span::new(format!("  {l}"), Style::fg(TEXT))];
            if n == 0 && outcome_changed {
                spans.push(Span::new("  changed", Style::fg(BLUE).bold()));
            }
            lines.push(spans);
        }
        let why = format!("{:?}: {}", event.kind, event.summary);
        let why_style = if self.in_history() {
            Style::fg(BLUE)
        } else {
            Style::fg(DIM)
        };
        for l in wrap(&why, self.cols) {
            lines.push(vec![Span::new(format!("  {l}"), why_style)]);
        }
        let head = lines.len();
        // The map.
        let source = diagram::source(map, &changed);
        let text = format!("```mermaid\n{source}```\n");
        if self.markdown.as_ref().is_none_or(|(s, _)| *s != text) {
            let md = Markdown::parse(&text, "");
            if let Some(p) = &mut self.pictures {
                p.ask(md.wanted());
            }
            self.markdown = Some((text, md));
        }
        let body = self.body();
        let images = self
            .pictures
            .as_mut()
            .map(|p| p.layout(body.saturating_sub(head + 4).max(6)));
        // With pictures, the new diagram shows once its picture is had (or
        // Mermaid refused it): the last picture meanwhile, or a line saying
        // it is being drawn.
        let ready = |md: &Markdown| {
            md.wanted().iter().all(|w| {
                let key = w.key();
                self.failed.contains(&key)
                    || images.as_ref().is_some_and(|i| i.ready.contains_key(&key))
            })
        };
        let drawing = images.is_some() && self.markdown.as_ref().is_some_and(|(_, md)| !ready(md));
        // The last picture stands in only for the latest event's: an earlier
        // event never shows a later map, so it shows none until its own is
        // drawn.
        // Kept only when drawn as a picture: one Mermaid refused (or a
        // Chrome that failed) never stands in for the next.
        let drawn_whole = self.markdown.as_ref().is_some_and(|(_, md)| {
            md.wanted().iter().all(|w| {
                images
                    .as_ref()
                    .is_some_and(|i| i.ready.contains_key(&w.key()))
            })
        });
        if !drawing && drawn_whole && !self.in_history() {
            self.drawn = self.markdown.clone();
        }
        // Only the pictures shown or kept to show are held, so a long
        // history never fills the memory the view's pictures may take.
        if let Some(p) = &mut self.pictures {
            let keep: HashSet<String> = [&self.markdown, &self.drawn]
                .into_iter()
                .flatten()
                .flat_map(|(_, md)| md.wanted())
                .map(|w| w.key())
                .collect();
            p.keep_only(&keep);
        }
        let laid = match (drawing, self.in_history()) {
            (false, _) => &self.markdown,
            (true, false) => &self.drawn,
            (true, true) => &None,
        };
        let doc: Doc = laid
            .as_ref()
            .map(|(_, md)| md.layout_with(self.cols, images.as_ref()))
            .unwrap_or_default();
        if drawing {
            lines.push(vec![Span::new("  Drawing the map…", Style::fg(DIM))]);
        }
        let mut all = to_lines(lines);
        all.extend(doc.lines);
        self.links = doc.links;
        self.placed = doc.placed;
        // The legend.
        // Its items wrapped onto as many lines as the width takes.
        let items = Status::ALL
            .iter()
            .map(|s| (format!("{} {}", mark(*s), s.word()), Style::fg(color(*s))))
            .chain([
                ("▌current".to_string(), Style::fg(YELLOW)),
                ("▌changed".to_string(), Style::fg(BLUE)),
            ]);
        let mut rest: Vec<Vec<Span>> = vec![vec![Span::new("  ", Style::default())]];
        let mut used = 2;
        for (text, style) in items {
            let w = crate::ui::draw::width(&text) + 2;
            if used + w > self.cols.max(4) && used > 2 {
                rest.push(vec![Span::new("  ", Style::default())]);
                used = 2;
            }
            used += w;
            rest.last_mut()
                .expect("a line")
                .push(Span::new(format!("{text}  "), style));
        }
        rest.push(vec![]);
        rest.push(vec![Span::new("  Behaviors", Style::fg(TEXT).bold())]);
        let start = all.len() + rest.len();
        let widest = map.nodes.iter().map(|n| n.id.len()).max().unwrap_or(0);
        if self.chosen.as_ref().is_none_or(|c| map.node(c).is_none()) {
            self.chosen = map
                .current
                .clone()
                .or_else(|| map.nodes.first().map(|n| n.id.clone()));
        }
        for (k, n) in map.nodes.iter().enumerate() {
            let chosen = self.chosen.as_deref() == Some(n.id.as_str());
            let current = map.current.as_deref() == Some(n.id.as_str());
            let mut spans = vec![
                if chosen {
                    Span::new("› ", Style::fg(YELLOW).bold())
                } else {
                    Span::new("  ", Style::default())
                },
                Span::new(
                    format!("{:<widest$}  ", n.id),
                    if current {
                        Style::fg(YELLOW).bold()
                    } else {
                        Style::fg(TEXT).bold()
                    },
                ),
                Span::new(
                    format!("{} {:<16} ", mark(n.status), n.status.word()),
                    Style::fg(color(n.status)),
                ),
            ];
            let mut label = Style::fg(TEXT);
            label.crossed = n.status == Status::Discarded;
            spans.push(Span::new(n.label.clone(), label));
            if current {
                spans.push(Span::new("  now", Style::fg(YELLOW)));
            }
            if changed.contains(&n.id) {
                let was = i
                    .checked_sub(1)
                    .and_then(|b| self.history[b].map.node(&n.id))
                    .is_some();
                let word = if was { "  changed" } else { "  new" };
                spans.push(Span::new(word, Style::fg(BLUE).bold()));
            }
            self.rows_of.push((start + k, n.id.clone()));
            rest.push(spans);
        }
        all.extend(to_lines(rest));
        self.lines = all;
        self.top = self.top.min(self.lines.len().saturating_sub(body));
    }

    /// The footer: the step back, the slider, the step on, where it is
    /// and the way back to the latest.
    fn slider(&self) -> Slider {
        let n = self.history.len();
        let i = self.shown().unwrap_or(0);
        let back = "◀ h ";
        let on = " l ▶";
        let place = format!("  {}/{}  ", if n == 0 { 0 } else { i + 1 }, n);
        let latest = if self.in_history() {
            format!("G latest ({} newer)", n.saturating_sub(i + 1))
        } else {
            "latest".to_string()
        };
        let fixed =
            1 + back.chars().count() + on.chars().count() + place.len() + latest.chars().count();
        let w = self.cols.saturating_sub(fixed + 1).max(3);
        let knob = if n > 1 { i * (w - 1) / (n - 1) } else { w - 1 };
        let track: String = (0..w).map(|c| if c == knob { '●' } else { '━' }).collect();
        let b0 = 1;
        let t0 = b0 + back.chars().count();
        let o0 = t0 + w;
        let l0 = o0 + on.chars().count() + place.len();
        Slider {
            text: format!(" {back}{track}{on}{place}{latest}"),
            back: (b0, t0),
            track: (t0, o0),
            on: (o0, o0 + on.chars().count()),
            latest: (l0, l0 + latest.chars().count()),
        }
    }

    /// The chosen behavior's details, as the lines of the box over the view.
    fn detail_lines(&self) -> Vec<(String, Style)> {
        let Some(map) = self.shown().map(|i| &self.history[i].map) else {
            return Vec::new();
        };
        let Some(n) = self.chosen.as_deref().and_then(|c| map.node(c)) else {
            return Vec::new();
        };
        let w = self.cols.saturating_sub(8).max(10);
        let mut out = vec![(format!("{} · {}", n.id, n.label), Style::fg(TEXT).bold())];
        out.push((
            format!("{} {}", mark(n.status), n.status.word()),
            Style::fg(color(n.status)),
        ));
        if let Some(g) = n
            .group
            .as_deref()
            .and_then(|g| map.groups.iter().find(|x| x.id == g))
        {
            out.push((format!("In {}", g.label), Style::fg(DIM)));
        }
        let mut section = |title: &str, items: &[String]| {
            if items.iter().all(|s| s.trim().is_empty()) {
                return;
            }
            out.push((String::new(), Style::default()));
            out.push((title.to_string(), Style::fg(YELLOW)));
            for item in items {
                for (k, l) in crate::ui::draw::wrap(item, w - 2).into_iter().enumerate() {
                    let lead = if k == 0 { "• " } else { "  " };
                    out.push((format!("{lead}{l}"), Style::fg(TEXT)));
                }
            }
        };
        section("Examples", &n.examples);
        section("Test result seen", std::slice::from_ref(&n.result));
        section("Why it changed", &n.reasons);
        // Each event up to the one shown that changed it, oldest first.
        let shown = self.shown().unwrap_or(0);
        let changes: Vec<String> = (0..=shown)
            .filter(|&i| history::changed_at(&self.history, i).0.contains(&n.id))
            .map(|i| {
                let e = &self.history[i];
                format!("{} · {:?}: {}", i + 1, e.kind, e.summary)
            })
            .collect();
        section("How it got here", &changes);
        out.push((String::new(), Style::default()));
        out.push(("Esc, q or Enter closes".into(), Style::fg(DIM)));
        out
    }

    pub fn frame(&self) -> String {
        let mut out = String::from("\x1b[?2026h\x1b[?25l");
        let body = self.body();
        for r in 0..body {
            out.push_str(&format!("\x1b[{};1H", r + 1));
            if let Some(line) = self.lines.get(self.top + r) {
                out.push_str(&line.ansi(&self.links, 0, self.cols, &[]));
            }
            out.push_str("\x1b[0m\x1b[K");
        }
        let slider = self.slider();
        out.push_str(&format!(
            "\x1b[{};1H\x1b[0m\x1b[K{}{}",
            self.rows,
            Style::fg(if self.in_history() { YELLOW } else { DIM }).sgr(),
            crate::ui::draw::cut(&slider.text, self.cols)
        ));
        if self.details {
            out.push_str(&self.details_box());
        }
        out.push_str("\x1b[0m\x1b[?2026l");
        out
    }

    /// How many of the details' lines the box has room for.
    fn details_rows(&self) -> usize {
        self.detail_lines().len().min(self.body().saturating_sub(2))
    }

    fn scroll_details(&mut self, by: isize) -> Act {
        let most = self
            .detail_lines()
            .len()
            .saturating_sub(self.details_rows());
        let top = self.details_top.saturating_add_signed(by).min(most);
        if top == self.details_top {
            return Act::Same;
        }
        self.details_top = top;
        Act::Redraw
    }

    fn details_box(&self) -> String {
        let lines = self.detail_lines();
        let w = self.cols.saturating_sub(4).max(10);
        let h = (lines.len() + 2).min(self.body());
        let x = (self.cols - w) / 2 + 1;
        let y = (self.body() - h) / 2 + 1;
        let edge = Style::fg(YELLOW).sgr();
        let mut out = format!("\x1b[{y};{x}H{edge}╭{}╮", "─".repeat(w - 2));
        for (k, (text, style)) in lines.iter().skip(self.details_top).take(h - 2).enumerate() {
            // What a history says is anyone's words (a cloned repository's
            // file): no control character of it reaches the terminal, as
            // `Line::ansi` keeps them from the rest of the view.
            let text: String = text.chars().filter(|c| !c.is_control()).collect();
            let text = crate::ui::draw::cut(&text, w - 4);
            let pad = (w - 4).saturating_sub(crate::ui::draw::width(&text));
            out.push_str(&format!(
                "\x1b[{};{x}H{edge}│\x1b[0m {}{text}{} {edge}│",
                y + 1 + k,
                style.sgr(),
                " ".repeat(pad)
            ));
        }
        out.push_str(&format!(
            "\x1b[{};{x}H{edge}╰{}╯\x1b[0m",
            y + h - 1,
            "─".repeat(w - 2)
        ));
        out
    }

    /// The screen as text, for the tests.
    #[cfg(test)]
    fn screen(&self) -> Vec<String> {
        self.lines
            .iter()
            .skip(self.top)
            .take(self.body())
            .map(Line::plain)
            .chain([self.slider().text])
            .collect()
    }
}

fn to_lines(lines: Vec<Vec<Span>>) -> Vec<Line> {
    lines
        .into_iter()
        .enumerate()
        .map(|(i, spans)| Line::of(spans, (i, 0, 1)))
        .collect()
}

/// The terminal as the view wants it while it runs, put back however it
/// ends, as the pager's (`views::pager`).
struct Screen;

impl Screen {
    fn enter() -> io::Result<Screen> {
        terminal::enable_raw_mode()?;
        let mut out = io::stdout();
        out.write_all(b"\x1b[?1049h\x1b[?25l\x1b[?1000h\x1b[?1006h")?;
        out.flush()?;
        Ok(Screen)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let mut out = io::stdout();
        let _ = out.write_all(b"\x1b[?1006l\x1b[?1000l\x1b[0m\x1b[?25h\x1b[?1049l");
        let _ = out.flush();
        let _ = terminal::disable_raw_mode();
    }
}

/// Runs the view on this terminal until it is closed.
pub fn run(dir: &Path, pr: Option<u64>) -> ExitCode {
    let (cols, rows) = terminal::size().unwrap_or((80, 24));
    let mut viewer = Viewer::new(dir.to_path_buf(), pr, cols as usize, rows as usize);
    let screen = match Screen::enter() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("switchboard: can't take the terminal: {e}");
            return ExitCode::FAILURE;
        }
    };
    let (pictures_tx, pictures) = channel();
    let drawing_pictures = crate::views::pictures::on();
    if drawing_pictures {
        crate::notes::app::mark_pane("@allow_passthrough", true);
    }
    // Caught only now: a view replaced before then ends at once, rather than
    // go on to mark a pane that is the next one's.
    events::end_on_signals();
    if drawing_pictures {
        let (colors, _) = crate::mux::terminal::ask(Duration::from_millis(200));
        if let Some(light) = colors.light() {
            crate::status::theme::set_system(light);
        }
        viewer = viewer.with_pictures(Pictures::new(pictures_tx, false));
    }
    let draw = |viewer: &mut Viewer| {
        let graphics = viewer.graphics();
        let mut out = io::stdout().lock();
        let _ = out.write_all(&graphics);
        let _ = out.write_all(viewer.frame().as_bytes());
        let _ = out.flush();
    };
    draw(&mut viewer);
    let mut looked = Instant::now();
    let mut polls: u32 = 0;
    loop {
        let mut redraw = false;
        while let Ok(got) = pictures.try_recv() {
            redraw |= viewer.picture(got);
        }
        if looked.elapsed() >= POLL {
            looked = Instant::now();
            redraw |= viewer.follow();
            // Settings' behavior_map turned off closes the view.
            polls += 1;
            if polls.is_multiple_of(8) {
                crate::settings::reload_settings();
                if !crate::settings::is_on(crate::settings::Key::BEHAVIOR_MAP) {
                    break;
                }
            }
        }
        let act = match events::next(Duration::from_millis(100)) {
            Next::Event(Event::Key(key)) => viewer.key(key),
            Next::Event(Event::Mouse(m)) => viewer.mouse(m),
            Next::Event(Event::Resize(c, r)) => {
                viewer.resize(c as usize, r as usize);
                Act::Redraw
            }
            Next::Event(_) | Next::Quiet => Act::Same,
            Next::Gone => Act::Quit,
        };
        match act {
            Act::Quit => break,
            Act::Redraw => redraw = true,
            Act::Same => {}
        }
        if redraw {
            draw(&mut viewer);
        }
    }
    let mut out = io::stdout().lock();
    let _ = out.write_all(&viewer.forget());
    let _ = out.flush();
    drop(out);
    // Hung up, the pane may be another view's already, whose mark it is.
    if drawing_pictures && !events::hung_up() {
        crate::notes::app::mark_pane("@allow_passthrough", false);
    }
    drop(screen);
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behavior_map::history::tests::{event, scratch};

    fn key(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), crossterm::event::KeyModifiers::NONE)
    }

    fn record(dir: &Path, text: &str) {
        let file = history::folder(dir, None).join(HISTORY);
        history::append(&file, history::parse(text).unwrap(), 0).unwrap();
    }

    fn shows(v: &Viewer, text: &str) -> bool {
        v.screen().iter().any(|l| l.contains(text))
    }

    #[test]
    fn an_earlier_event_shows_its_own_map_and_stays_as_events_arrive() {
        let dir = scratch("view-2");
        record(
            dir.as_path(),
            &event("added", &[("B1", "untested")], Some("B1")),
        );
        record(dir.as_path(), &event("red", &[("B1", "red")], Some("B1")));
        let mut v = Viewer::new(dir.clone(), None, 100, 60);
        assert!(shows(&v, "Behavior map"));
        assert!(shows(&v, "2/2"));

        assert_eq!(v.key(key('h')), Act::Redraw);
        assert!(shows(&v, "History:"), "{:#?}", v.screen());
        assert!(shows(&v, "1/2"));
        assert!(shows(&v, "untested"));

        // A discovery arrives while an earlier event is chosen.
        std::thread::sleep(Duration::from_millis(20));
        record(
            dir.as_path(),
            &event(
                "discovery",
                &[("B1", "red"), ("B2", "discovery")],
                Some("B1"),
            ),
        );
        assert!(v.follow());
        assert!(shows(&v, "1/3"), "{:#?}", v.screen());
        assert!(
            !shows(&v, "B2"),
            "a later behavior leaks: {:#?}",
            v.screen()
        );

        assert_eq!(v.key(key('G')), Act::Redraw);
        assert!(!shows(&v, "History:"));
        assert!(shows(&v, "3/3"));
        assert!(
            v.screen()
                .iter()
                .any(|l| l.contains("B2") && l.contains("discovery") && l.contains("new")),
            "{:#?}",
            v.screen()
        );
    }

    #[test]
    fn in_the_past_the_footer_counts_the_newer_events() {
        let dir = scratch("view-newer");
        for _ in 0..3 {
            record(&dir, &event("added", &[("B1", "untested")], None));
        }
        let mut v = Viewer::new(dir.clone(), None, 100, 40);
        assert!(!v.slider().text.contains("newer"));
        v.key(key('h'));
        v.key(key('h'));
        assert!(v.slider().text.contains("2 newer"), "{}", v.slider().text);
        std::thread::sleep(Duration::from_millis(20));
        record(&dir, &event("added", &[("B1", "untested")], None));
        v.follow();
        assert!(v.slider().text.contains("3 newer"), "{}", v.slider().text);
        v.key(key('G'));
        assert!(!v.slider().text.contains("newer"));
    }

    #[test]
    fn the_details_list_the_events_that_changed_the_behavior() {
        let dir = scratch("view-changes");
        record(&dir, &event("added", &[("B1", "untested")], Some("B1")));
        record(&dir, &event("red", &[("B1", "red")], Some("B1")));
        record(
            &dir,
            &event(
                "discovery",
                &[("B1", "red"), ("B2", "question")],
                Some("B1"),
            ),
        );
        record(
            &dir,
            &event("green", &[("B1", "green"), ("B2", "question")], Some("B1")),
        );
        let v = Viewer::new(dir.clone(), None, 100, 60);
        let shown: Vec<String> = v.detail_lines().into_iter().map(|(t, _)| t).collect();
        let at = |text: &str| shown.iter().position(|l| l.contains(text));
        assert!(at("How it got here").is_some(), "{shown:#?}");
        assert!(
            at("1 · Added").unwrap() < at("2 · Red").unwrap(),
            "{shown:#?}"
        );
        assert!(at("4 · Green").is_some(), "{shown:#?}");
        assert!(
            at("3 · Discovery").is_none(),
            "B1 didn't change at 3: {shown:#?}"
        );
    }

    #[test]
    fn long_details_scroll_to_their_last_line() {
        let dir = scratch("view-scroll");
        let mut e: serde_json::Value =
            serde_json::from_str(&event("red", &[("B1", "red")], Some("B1"))).unwrap();
        let examples: Vec<String> = (1..=40).map(|n| format!("example {n}")).collect();
        e["map"]["nodes"][0]["examples"] = serde_json::json!(examples);
        record(&dir, &e.to_string());
        let mut v = Viewer::new(dir.clone(), None, 100, 20);
        v.key(KeyEvent::new(
            KeyCode::Enter,
            crossterm::event::KeyModifiers::NONE,
        ));
        assert!(
            !v.frame().contains("1 · Red"),
            "the history is below the box"
        );
        v.key(key('G'));
        assert!(v.details, "G scrolls the box, leaving it open");
        assert!(v.frame().contains("1 · Red"), "{}", v.frame());
        v.key(key('g'));
        assert!(v.frame().contains("example 1 "), "{}", v.frame());
    }

    #[test]
    fn the_details_send_the_terminal_no_control_character() {
        let dir = scratch("view-escapes");
        let mut e: serde_json::Value =
            serde_json::from_str(&event("red", &[("B1", "red")], Some("B1"))).unwrap();
        e["map"]["nodes"][0]["label"] = serde_json::json!("Evil\u{1b}]52;c;aGk=\u{7} label");
        e["map"]["nodes"][0]["examples"] = serde_json::json!(["one\u{1b}[2Jtwo"]);
        record(&dir, &e.to_string());
        let mut v = Viewer::new(dir.clone(), None, 100, 40);
        v.key(KeyEvent::new(
            KeyCode::Enter,
            crossterm::event::KeyModifiers::NONE,
        ));
        let frame = v.frame();
        assert!(
            frame.contains("one[2Jtwo"),
            "the example, its escape left out"
        );
        assert!(!frame.contains("\u{1b}]52"), "{frame:?}");
        assert!(!frame.contains("\u{1b}[2J"), "{frame:?}");
    }

    #[test]
    fn j_chooses_a_behavior_and_enter_shows_its_details() {
        let dir = scratch("view-3");
        let mut e: serde_json::Value =
            serde_json::from_str(&event("red", &[("B1", "red"), ("B2", "green")], Some("B1")))
                .unwrap();
        e["map"]["nodes"][1]["examples"] = serde_json::json!(["An empty file imports nothing"]);
        record(dir.as_path(), &e.to_string());
        let mut v = Viewer::new(dir.clone(), None, 100, 60);
        assert!(v.screen().iter().any(|l| l.starts_with("› B1")));
        v.key(key('j'));
        assert!(v.screen().iter().any(|l| l.starts_with("› B2")));
        v.key(KeyEvent::new(
            KeyCode::Enter,
            crossterm::event::KeyModifiers::NONE,
        ));
        assert!(v.frame().contains("An empty file imports nothing"));
        v.key(key('q'));
        assert!(!v.frame().contains("An empty file imports nothing"));
        assert_eq!(v.key(key('q')), Act::Quit);
    }

    #[test]
    fn with_no_history_it_says_so_and_waits_for_one() {
        let dir = scratch("view-4");
        let mut v = Viewer::new(dir.clone(), None, 100, 30);
        assert!(shows(&v, "No behavior map"));
        record(dir.as_path(), &event("added", &[("B1", "untested")], None));
        assert!(v.follow());
        assert!(shows(&v, "B1"));
    }

    #[test]
    fn a_click_on_the_slider_goes_to_that_event() {
        let dir = scratch("view-5");
        for _ in 0..3 {
            record(dir.as_path(), &event("added", &[("B1", "untested")], None));
        }
        let mut v = Viewer::new(dir.clone(), None, 80, 40);
        let s = v.slider();
        let click = |col: usize| MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: col as u16,
            row: 39,
            modifiers: crossterm::event::KeyModifiers::NONE,
        };
        v.mouse(click(s.track.0));
        assert!(shows(&v, "1/3"));
        let s = v.slider();
        v.mouse(click(s.latest.0));
        assert!(shows(&v, "3/3"));
        assert!(!v.in_history());
    }
}
