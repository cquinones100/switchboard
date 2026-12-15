//! The text box a box over mission control types into, with its buttons
//! (UX 2.0 board 108's reply box, which it came out of): a field drawn on
//! the panel, five rows at least and growing with the text to what the box
//! gives it, scrolled past that to keep the cursor in sight, then a row
//! with a faint note at the left and Cancel and the box's own button at
//! the right. Tab moves through the text, the button, Cancel and easy
//! mode's ×; Enter on the text, or Enter or Space on the button, sends;
//! S-Enter and M-Enter are the field's new lines; Esc cancels; typing on a
//! button types in the text. Parts of the text may be drawn in a look of
//! their own (`marks`, the reply box's mentions), and `screen_of` says
//! where a part was drawn, for a list opened under it. The Slack reply box and the multi-line ask
//! box (Shape a new ticket) draw with it, each keeping the lines it has
//! around it. New, with no tmux-version file behind it.

use std::ops::Range;

use ratatui::style::Style;
use ratatui::text::Span;

use crate::mux::input::{Key, KeyCode, Mods, Mouse};
use crate::ui::draw::{self, BoxLine, Drawn, Gesture, Hit};
use crate::ui::field::{Edit, Field};
use crate::ui::form::Form;
use crate::ui::kit::{self, Press, Surface, Tone};
use crate::ui::{Look, Outcome, Picked, Step};

/// The rows the text takes at least.
pub const LEAST_ROWS: usize = 5;

/// What Tab's focus or the mouse is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Text,
    Send,
    Cancel,
    Close,
}

pub struct TextBox {
    pub field: Field,
    /// What the empty text shows, faint.
    placeholder: String,
    /// The button that sends.
    send: String,
    form: Form<Part>,
    /// The box's lines that hold the field's rows.
    field_lines: Range<usize>,
    /// The columns the field's rows were last drawn in.
    room: usize,
    /// Parts of the text drawn in a look of their own (the Slack reply
    /// box's mentions), by byte range, their style laid over the text's.
    pub marks: Vec<(Range<usize>, Style)>,
}

impl TextBox {
    /// A text box holding `field`, `placeholder` shown while it is empty,
    /// its button named `send`.
    pub fn new(field: Field, placeholder: &str, send: &str) -> TextBox {
        TextBox {
            field,
            placeholder: placeholder.to_string(),
            send: send.to_string(),
            form: Form::new(Part::Text, Part::Close),
            field_lines: 0..0,
            room: 0,
            marks: Vec::new(),
        }
    }

    /// Whether easy mode's × is lit.
    pub fn close_lit(&self) -> bool {
        self.form.close_lit()
    }

    /// The rows the text gets in a box whose screen is `height` rows tall
    /// and has `around` rows of its own besides: half the screen at most,
    /// what is left at most, and `LEAST_ROWS` at least.
    pub fn most_rows(height: usize, around: usize) -> usize {
        (height / 2)
            .min(height.saturating_sub(around))
            .max(LEAST_ROWS)
    }

    /// The text's rows, added to `lines`, `inner` wide, `most` rows at
    /// most, then a blank line.
    pub fn text_lines(&mut self, lines: &mut Vec<BoxLine>, inner: usize, most: usize, look: &Look) {
        self.form.clear();
        let theme = &look.theme;
        let area = inner.saturating_sub(4);
        let panel = Surface::Panel.color(theme);
        let typing = self.form.focus == Part::Text;
        let on_panel = |tone: Tone| tone.style(theme).bg(panel);
        let room = area.saturating_sub(2);
        let taken = self.field.rows(room).len();
        let shown = taken.clamp(LEAST_ROWS, most.max(LEAST_ROWS));
        let rows = self.field.view(
            room,
            shown,
            on_panel(Tone::Text),
            on_panel(Tone::Accent),
            typing,
        );
        self.room = room;
        let starts: Vec<usize> = self
            .field
            .rows(room)
            .iter()
            .skip(self.field.top())
            .map(|r| r.0)
            .collect();
        let first = lines.len();
        for i in 0..shown {
            let mut spans = vec![Span::raw(" "), Span::styled(" ", on_panel(Tone::Text))];
            if let Some(row) = rows.get(i) {
                let start = starts.get(i).copied().unwrap_or(0);
                spans.extend(marked(row, start, &self.marks));
            }
            if self.field.is_empty() && i == 0 {
                spans.push(Span::styled(
                    self.placeholder.clone(),
                    on_panel(Tone::Faint),
                ));
            }
            let used = kit::spans_width(&spans) - 1;
            spans.push(Span::styled(
                " ".repeat(area.saturating_sub(used)),
                on_panel(Tone::Text),
            ));
            self.form.cols(lines.len(), 1, area as u16, Part::Text);
            lines.push(BoxLine::spans(spans).clickable());
        }
        self.field_lines = first..lines.len();
        lines.push(BoxLine::blank());
    }

    /// Where byte `at` of the text was last drawn on the screen of
    /// `drawn`, while its row is in sight.
    pub fn screen_of(&self, at: usize, drawn: &Drawn) -> Option<(u16, u16)> {
        let rows = self.field.rows(self.room);
        let row = rows.iter().rposition(|&(start, _)| start <= at)?;
        let line = self.field_lines.start + row.checked_sub(self.field.top())?;
        if !self.field_lines.contains(&line) {
            return None;
        }
        let (y, _) = drawn.rows.iter().find(|(_, i)| *i == line)?;
        let start = rows[row].0;
        let before = draw::width(&self.field.text()[start..at].replace('\t', " "));
        Some((drawn.inner.x + 2 + before as u16, *y))
    }

    /// The buttons' row, added to `lines`: `note` faint at the left, then
    /// Cancel and the button that sends at the right.
    pub fn buttons_line(
        &mut self,
        lines: &mut Vec<BoxLine>,
        inner: usize,
        note: &str,
        look: &Look,
    ) {
        let theme = &look.theme;
        let press = |part: Part| {
            if self.form.focus == part {
                Press::Lit
            } else if self.form.hover == Some(part) {
                Press::Hover
            } else {
                Press::Rest
            }
        };
        let cancel = kit::button(" Cancel ", None, press(Part::Cancel), false, theme);
        let send = kit::button(
            &format!(" {} ", self.send),
            None,
            press(Part::Send),
            false,
            theme,
        );
        let (cw, sw) = (kit::spans_width(&cancel), kit::spans_width(&send));
        let gap = inner.saturating_sub(draw::width(note) + cw + sw + 3);
        let mut row = vec![
            Span::styled(note.to_string(), Tone::Faint.style(theme)),
            Span::raw(" ".repeat(gap)),
        ];
        let cancel_at = kit::spans_width(&row);
        row.extend(cancel);
        row.push(Span::raw(" "));
        let send_at = kit::spans_width(&row);
        row.extend(send);
        let line = lines.len();
        self.form.cols(
            line,
            cancel_at as u16,
            (cancel_at + cw) as u16,
            Part::Cancel,
        );
        self.form
            .cols(line, send_at as u16, (send_at + sw) as u16, Part::Send);
        lines.push(BoxLine::spans(row).clickable());
    }

    /// The Tab stops, easy mode's × after them.
    const STOPS: [Part; 3] = [Part::Text, Part::Send, Part::Cancel];

    /// A part pressed: the button sends what is typed (`Outcome::Picked`,
    /// its query the text as typed), unless nothing is.
    fn press(&mut self, part: Part) -> Step {
        match part {
            Part::Text => {
                self.form.focus = Part::Text;
                Step::Redraw
            }
            // Nothing typed, nothing to send: the box stays.
            Part::Send if self.field.text().trim().is_empty() => {
                self.form.focus = Part::Text;
                Step::Redraw
            }
            Part::Send => Step::Close(Outcome::Picked(Picked {
                index: 0,
                value: String::new(),
                query: self.field.text().to_string(),
            })),
            Part::Cancel | Part::Close => Step::Close(Outcome::Dismissed),
        }
    }

    pub fn key(&mut self, key: Key, look: &Look) -> Step {
        let k = key.normalized();
        if self.form.tab(&k, &Self::STOPS, look) {
            return Step::Redraw;
        }
        let on_button = self.form.focus != Part::Text;
        match k.code {
            KeyCode::Esc => return Step::Close(Outcome::Dismissed),
            KeyCode::Char('c') if k.mods == Mods::CTRL => return Step::Close(Outcome::Dismissed),
            KeyCode::Enter | KeyCode::Char(' ') if on_button => return self.press(self.form.focus),
            _ => {}
        }
        // Typing on a button types in the text.
        self.form.focus = Part::Text;
        match self.field.key(k) {
            // Enter on the text sends; S-Enter and M-Enter are the field's
            // new lines.
            Edit::Not if k.code == KeyCode::Enter => self.press(Part::Send),
            Edit::Changed | Edit::Moved => Step::Redraw,
            Edit::Same | Edit::Up | Edit::Down | Edit::Not => Step::Same,
        }
    }

    pub fn mouse(&mut self, mouse: Mouse, drawn: Option<&Drawn>, _look: &Look) -> Step {
        let Some(drawn) = drawn else {
            return Step::Same;
        };
        let hit = drawn.hit(mouse.col, mouse.row);
        let part = match hit {
            Hit::Close => Some(Part::Close),
            Hit::Line(line, x) => self.form.at_line(line, x),
            _ => None,
        };
        match draw::gesture(&mouse) {
            // A click outside keeps what was typed rather than losing it.
            Gesture::Click => match (hit, part) {
                (Hit::Line(line, x), Some(Part::Text)) if self.field_lines.contains(&line) => {
                    self.form.focus = Part::Text;
                    self.field.click(
                        line - self.field_lines.start,
                        (x as usize).saturating_sub(2),
                    );
                    Step::Redraw
                }
                (_, part) => part.map_or(Step::Same, |p| self.press(p)),
            },
            Gesture::Move => self.form.hover_on(part),
            _ => Step::Same,
        }
    }

    /// Whether Tab's focus is on the text.
    pub fn typing(&self) -> bool {
        self.form.focus == Part::Text
    }

    pub fn paste(&mut self, text: &str) -> Step {
        self.form.focus = Part::Text;
        self.field.paste(text);
        Step::Redraw
    }
}

/// A row's spans, the text from byte `start`, with each of `marks` laid
/// over the part of it that falls in its range; what lies past the text
/// (the cursor's `▏` at a row's end) is left as it is.
fn marked(
    row: &[Span<'static>],
    start: usize,
    marks: &[(Range<usize>, Style)],
) -> Vec<Span<'static>> {
    if marks.is_empty() {
        return row.to_vec();
    }
    let mut out = Vec::new();
    let mut at = start;
    for span in row {
        let text = span.content.as_ref();
        if text == "▏" {
            out.push(span.clone());
            continue;
        }
        let end = at + text.len();
        let mut cuts = vec![at, end];
        for (range, _) in marks {
            cuts.extend(
                [range.start, range.end]
                    .into_iter()
                    .filter(|c| (at..end).contains(c)),
            );
        }
        cuts.sort_unstable();
        cuts.dedup();
        if cuts.iter().any(|c| !text.is_char_boundary(c - at)) {
            out.push(span.clone());
            at = end;
            continue;
        }
        for pair in cuts.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            let piece = &text[from - at..to - at];
            let style = marks
                .iter()
                .filter(|(r, _)| r.start <= from && to <= r.end)
                .fold(span.style, |s, (_, m)| s.patch(*m));
            out.push(Span::styled(piece.to_string(), style));
        }
        at = end;
    }
    out
}
