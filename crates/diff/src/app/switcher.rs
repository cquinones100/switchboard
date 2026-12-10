//! The view switcher (boards 201 and 208): a row at the top of every view
//! while the diff has a story, Story · Diff with the view in front lit,
//! `{` and `}` beside it stepping to the view before and after. Each view
//! is a click and a Tab stop: Tab reaches the switcher after the side of
//! the diff (or the column), where ←→ move between the views and Enter
//! shows one. Below 42 columns it shows only the view in front between
//! `{` and `}`. Easy mode's row of buttons, which had the views at its
//! head, leaves them to it.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::{Line as Spans, Span};
use switchboard_ui::draw::put_line;
use switchboard_ui::kit::{self, Tone};

use super::{Act, App, Button, Focus};

/// The narrowest the whole switcher is drawn at.
const WHOLE: u16 = 42;

impl App {
    /// Whether the switcher heads the screen: the branch's own diff with
    /// a story told, not while a commit of the history is shown, nor on
    /// a page (page.rs).
    pub(super) fn has_switcher(&self) -> bool {
        self.has_story_view() && self.history.is_none() && !self.page
    }

    /// The screen row the switcher is drawn on: under the header and the
    /// row of buttons.
    pub(super) fn switcher_row(&self) -> u16 {
        u16::from(self.has_header()) + u16::from(self.has_buttons())
    }

    /// Tab onto the switcher, its cursor on the view in front.
    pub(super) fn switch_to(&mut self) {
        let at = self
            .views()
            .iter()
            .position(|(_, mode)| *mode == self.mode)
            .unwrap_or(0);
        self.switching = Some(at);
        self.visual = None;
        self.list_visual = None;
    }

    /// A key while the switcher has the keys: ←→ (h l) move between the
    /// views, Enter or Space shows the one chosen, Tab goes on to the
    /// list or the outline and Shift-Tab back to the side or the column,
    /// Esc leaves it; the table's keys (`{`, `}`, `?`, `q`...) work as in
    /// the list.
    pub(super) fn switch_key(&mut self, key: KeyEvent) -> Act {
        let views = self.views();
        let Some(at) = self.switching.filter(|_| self.has_switcher()) else {
            self.switching = None;
            return Act::Same;
        };
        let n = views.len();
        let at = at.min(n - 1);
        match key.code {
            KeyCode::Left | KeyCode::Char('h') => self.switching = Some((at + n - 1) % n),
            KeyCode::Right | KeyCode::Char('l') => self.switching = Some((at + 1) % n),
            KeyCode::Enter | KeyCode::Char(' ') => {
                self.switching = None;
                self.choose_mode(views[at].1);
            }
            KeyCode::Tab | KeyCode::Esc => {
                self.switching = None;
                self.focus = Focus::List;
            }
            KeyCode::BackTab => {
                self.switching = None;
                self.focus = if self.on_story() {
                    Focus::New
                } else {
                    self.main_side()
                };
            }
            _ => {
                // The table's keys as the list has them; the focus stays
                // where it was for a key the table doesn't take.
                let was = self.focus;
                self.focus = Focus::List;
                let Some(act) = self.table_key(&key) else {
                    self.focus = was;
                    return Act::Same;
                };
                // A view stepped to keeps the switcher's cursor on it.
                self.switching = match self.switching {
                    Some(_) => views.iter().position(|(_, m)| *m == self.mode),
                    None => None,
                }
                .filter(|_| self.menu.is_none() && self.has_switcher());
                return act;
            }
        }
        Act::Redraw
    }

    /// The switcher on row `y`: `{`, the views (only the one in front
    /// below 42 columns), `}`, each a click.
    pub(super) fn draw_switcher(&mut self, buf: &mut Buffer, y: u16) {
        let theme = self.theme();
        let views = self.views();
        let front = views.iter().position(|(_, mode)| *mode == self.mode);
        let whole = self.cols >= WHOLE;
        let shown: Vec<usize> = if whole {
            (0..views.len()).collect()
        } else {
            front.into_iter().collect()
        };
        let parts: Vec<&str> = shown.iter().map(|&i| views[i].0).collect();
        let place = |i: Option<usize>| i.and_then(|i| shown.iter().position(|&s| s == i));
        let hovered = views
            .iter()
            .position(|(_, mode)| self.hover == Some(Button::Mode(*mode)));
        let lit = place(self.switching.or(hovered));
        let (spans, places) = kit::choice_switch(&parts, place(front), lit, &[], false, &theme);
        let brace = |c: &'static str, button: Button| {
            let style = if self.hover == Some(button) {
                Tone::Text.bold(&theme)
            } else {
                Tone::Accent.style(&theme)
            };
            Span::styled(c, style)
        };
        let mut x = 1;
        let before = Button::ViewStep(false);
        put_line(buf, x, y, 1, &Spans::from(vec![brace("{", before)]));
        self.bar.push((before, Rect::new(x, y, 1, 1)));
        x += 2;
        let w = kit::spans_width(&spans) as u16;
        put_line(buf, x, y, w, &Spans::from(spans));
        for (&i, (at, pw)) in shown.iter().zip(places) {
            self.bar.push((
                Button::Mode(views[i].1),
                Rect::new(x + at as u16, y, pw as u16, 1),
            ));
        }
        x += w + 1;
        let after = Button::ViewStep(true);
        put_line(buf, x, y, 1, &Spans::from(vec![brace("}", after)]));
        self.bar.push((after, Rect::new(x, y, 1, 1)));
    }
}
