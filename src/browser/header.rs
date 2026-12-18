//! The browser view's header line (UX 2.0 board 229): ← (back), → (forward)
//! and ↻ (reload), the address bar, the zoom chip while the site's zoom
//! isn't 100%, and × (close), each lit under the mouse, a click and, after
//! F6, a stop of Tab's in that order.
//!
//! At rest the address bar shows the page's address and title (or what
//! went wrong); C-l, a click on it, or Enter on it after F6 edits it, in
//! the kit's input atom with what Enter does at its right, going to an
//! address or searching for words (`super::address`), and the keys on a
//! line under the header, over the page's top row, until Enter, Esc or Tab
//! ends the edit. It is drawn with the kit into cells and written as
//! escapes (`views::menu::ansi`), as the views' menus are.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use super::address::{self, Go};
use crate::mux::input::Key;
use crate::ui::field::{Edit, Field};
use crate::ui::kit::{self, Surface, Tone};

/// The header's buttons, in their Tab order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Back,
    Forward,
    Reload,
    Address,
    Zoom,
    Close,
}

const ORDER: [Button; 6] = [
    Button::Back,
    Button::Forward,
    Button::Reload,
    Button::Address,
    Button::Zoom,
    Button::Close,
];

/// What a key or click on the header asks of the view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Press {
    Back,
    Forward,
    Reload,
    /// Go to this address (or search page).
    Go(String),
    /// The zoom back to 100%.
    ZoomReset,
    Close,
    /// Drawn again, the header alone.
    Redraw,
    /// Drawn again with the page, since the keys line under the header
    /// came or went.
    Repaint,
    /// Nothing to do.
    Same,
}

/// The header's state.
#[derive(Clone, Debug)]
pub struct Header {
    pub cols: u16,
    pub title: String,
    pub address: String,
    /// What went wrong, or "Loading…", shown in the address bar's place.
    pub said: Option<String>,
    /// Whether a frame has been drawn yet.
    pub drawn: bool,
    /// The button with the keys, after F6.
    pub focus: Option<Button>,
    pub hover: Option<Button>,
    /// Whether the mouse is on what Enter does, at the edited bar's right.
    pub hint_hover: bool,
    /// The address bar while it is edited.
    pub editing: Option<Field>,
    /// Whether the address it started with is still chosen whole, so the
    /// first character typed or pasted replaces it.
    pub fresh: bool,
    /// Why Enter in the address bar went nowhere.
    pub refused: Option<String>,
    /// Whether there is a page to go back to, and one forward.
    pub history: (bool, bool),
    /// The site's zoom, in percent.
    pub zoom: u16,
    /// The search page words go to (Settings' browser_search).
    pub search: String,
}

impl Header {
    pub fn new(cols: u16, address: String) -> Header {
        Header {
            cols,
            title: String::new(),
            address,
            said: Some("Loading…".into()),
            drawn: false,
            focus: None,
            hover: None,
            hint_hover: false,
            editing: None,
            fresh: false,
            refused: None,
            history: (false, false),
            zoom: 100,
            search: address::search_page(),
        }
    }

    /// The rows the header covers: one, two while the address is edited.
    pub fn rows(&self) -> u16 {
        if self.editing.is_some() { 2 } else { 1 }
    }

    fn zoom_text(&self) -> Option<String> {
        (self.zoom != 100).then(|| format!("{}%", self.zoom))
    }

    /// Where each button is: its first column and its width.
    pub fn spots(&self) -> Vec<(Button, u16, u16)> {
        let cols = self.cols;
        let close = cols.saturating_sub(2);
        let zoom_w = self
            .zoom_text()
            .map_or(0, |t| crate::ui::draw::width(&t) as u16 + 2);
        let address_end = close.saturating_sub(1 + if zoom_w > 0 { zoom_w + 1 } else { 0 });
        let mut out = vec![
            (Button::Back, 1, 1),
            (Button::Forward, 3, 1),
            (Button::Reload, 5, 1),
            (Button::Address, 7, address_end.saturating_sub(7)),
        ];
        if zoom_w > 0 {
            out.push((Button::Zoom, address_end + 1, zoom_w));
        }
        out.push((Button::Close, close, 1));
        out
    }

    fn at(&self, col: u16) -> Option<Button> {
        self.spots()
            .into_iter()
            .find(|(_, x, w)| col >= *x && col < x + w)
            .map(|(b, _, _)| b)
    }

    /// The mouse pointer over the header where the mouse last moved: a
    /// hand on what a click presses, the beam in the address being edited.
    pub fn pointer(&self) -> crate::ui::pointer::Pointer {
        use crate::ui::pointer::Pointer;
        match self.hover {
            Some(Button::Address) if self.editing.is_some() && !self.hint_hover => Pointer::Text,
            Some(Button::Back) if !self.history.0 => Pointer::Arrow,
            Some(Button::Forward) if !self.history.1 => Pointer::Arrow,
            Some(_) => Pointer::Hand,
            None if self.hint_hover => Pointer::Hand,
            None => Pointer::Arrow,
        }
    }

    /// The buttons Tab steps through: all but the zoom chip when it isn't
    /// shown.
    fn ring(&self) -> Vec<Button> {
        ORDER
            .into_iter()
            .filter(|b| *b != Button::Zoom || self.zoom != 100)
            .collect()
    }

    /// The address bar edited, from the address the page is at.
    pub fn edit(&mut self) -> Press {
        self.focus = None;
        self.refused = None;
        self.search = address::search_page();
        let start = if self.address == super::BLANK {
            ""
        } else {
            &self.address
        };
        self.editing = Some(Field::new().with_text(start.to_string()));
        self.fresh = true;
        Press::Repaint
    }

    fn stop_editing(&mut self) {
        self.editing = None;
        self.fresh = false;
        self.hint_hover = false;
        self.refused = None;
    }

    fn press(&mut self, button: Button) -> Press {
        match button {
            Button::Back => Press::Back,
            Button::Forward => Press::Forward,
            Button::Reload => Press::Reload,
            Button::Address => self.edit(),
            Button::Zoom => Press::ZoomReset,
            Button::Close => Press::Close,
        }
    }

    /// F6: the keys to the buttons, or back to the page.
    pub fn toggle_focus(&mut self) -> Press {
        self.focus = match self.focus {
            Some(_) => None,
            None => Some(Button::Back),
        };
        Press::Redraw
    }

    fn step(&mut self, by: isize) -> Press {
        let ring = self.ring();
        let at = self
            .focus
            .and_then(|f| ring.iter().position(|b| *b == f))
            .unwrap_or(0) as isize;
        // Past either end goes back to the page.
        self.focus = usize::try_from(at + by)
            .ok()
            .and_then(|i| ring.get(i))
            .copied();
        Press::Redraw
    }

    /// A key while the address bar is edited or a button has the keys;
    /// `None` when the header doesn't take it (the page's).
    pub fn key(&mut self, key: KeyEvent) -> Option<Press> {
        if let Some(field) = &mut self.editing {
            return Some(match key.code {
                KeyCode::Enter => self.submit(),
                KeyCode::Esc => {
                    self.stop_editing();
                    Press::Repaint
                }
                KeyCode::Tab | KeyCode::BackTab => {
                    self.stop_editing();
                    self.focus = Some(Button::Address);
                    self.step(if key.code == KeyCode::Tab { 1 } else { -1 });
                    Press::Repaint
                }
                _ => match Key::of_crossterm(&key).map(|k| {
                    // The address chosen whole is replaced by what is typed,
                    // and kept by a key that moves or deletes; a key the
                    // field ignores leaves it chosen.
                    let types = matches!(key.code, KeyCode::Char(_))
                        && !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
                    if self.fresh && types {
                        self.fresh = false;
                        field.set("");
                    }
                    let edit = field.key(k);
                    if matches!(edit, Edit::Changed | Edit::Moved) {
                        self.fresh = false;
                    }
                    edit
                }) {
                    Some(Edit::Changed) => {
                        self.refused = None;
                        Press::Redraw
                    }
                    Some(Edit::Moved) => Press::Redraw,
                    _ => Press::Same,
                },
            });
        }
        let button = self.focus?;
        Some(match key.code {
            KeyCode::Tab | KeyCode::Right => self.step(1),
            KeyCode::BackTab | KeyCode::Left => self.step(-1),
            KeyCode::Enter | KeyCode::Char(' ') => self.press(button),
            KeyCode::Esc => {
                self.focus = None;
                Press::Redraw
            }
            KeyCode::Char('l') if key.modifiers == KeyModifiers::CONTROL => self.edit(),
            // The header has the keys: nothing reaches the page.
            _ => Press::Same,
        })
    }

    /// Text pasted while the address bar is edited.
    pub fn paste(&mut self, text: &str) -> Press {
        match &mut self.editing {
            Some(field) => {
                if std::mem::take(&mut self.fresh) {
                    field.set("");
                }
                field.paste(text);
                self.refused = None;
                Press::Redraw
            }
            None => Press::Same,
        }
    }

    /// The mouse on the header's rows.
    pub fn mouse(&mut self, m: MouseEvent) -> Press {
        if m.row > 0 {
            return Press::Same;
        }
        let over = self.at(m.column);
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => match over {
                // The first click chooses the whole address, as C-l does;
                // one in the address being edited places the cursor, and
                // one on what Enter does at its right does it.
                Some(Button::Address) if self.editing.is_none() => self.edit(),
                Some(Button::Address) => {
                    let (_, x, w) = self.spots()[3];
                    if self.over_hint(m.column) {
                        return self.submit();
                    }
                    let room = kit::input_field_room("", usize::from(w), self.hint_width());
                    self.fresh = false;
                    if let Some(field) = &mut self.editing {
                        field.click_one_row(room, usize::from(m.column.saturating_sub(x + 3)));
                    }
                    Press::Redraw
                }
                Some(b) => {
                    let was_editing = self.editing.is_some();
                    self.stop_editing();
                    let press = self.press(b);
                    if was_editing && press == Press::Same {
                        Press::Repaint
                    } else {
                        press
                    }
                }
                None => Press::Same,
            },
            MouseEventKind::Moved
                if over != self.hover || self.over_hint(m.column) != self.hint_hover =>
            {
                self.hover = over;
                self.hint_hover = self.over_hint(m.column);
                Press::Redraw
            }
            _ => Press::Same,
        }
    }

    /// A click on the page: an edit of the address ends.
    pub fn page_clicked(&mut self) -> bool {
        let editing = self.editing.is_some();
        self.stop_editing();
        self.focus = None;
        editing
    }

    /// Enter in the address bar: go, search, or say why neither.
    fn submit(&mut self) -> Press {
        let Some(field) = &self.editing else {
            return Press::Same;
        };
        match address::go(field.text(), &self.search) {
            Ok(go) => {
                self.stop_editing();
                Press::Go(go.url().to_string())
            }
            Err(why) => {
                self.refused = Some(why);
                Press::Redraw
            }
        }
    }

    /// Whether a column is on what Enter does, at the edited address
    /// bar's right.
    fn over_hint(&self, col: u16) -> bool {
        if self.editing.is_none() {
            return false;
        }
        let (_, x, w) = self.spots()[3];
        let end = x + w;
        let start = end.saturating_sub(self.hint_width() as u16 + 2);
        col >= start && col < end
    }

    /// What Enter does with what is typed, at the address bar's right.
    fn hint(&self) -> Vec<(String, String)> {
        let what = match self
            .editing
            .as_ref()
            .map(|f| address::go(f.text(), &self.search))
        {
            Some(Ok(Go::Search(_))) => format!("search {}", address::search_name(&self.search)),
            _ => "go".to_string(),
        };
        vec![("↵".into(), what)]
    }

    fn hint_width(&self) -> usize {
        self.hint()
            .iter()
            .map(|(k, w)| crate::ui::draw::width(k) + 1 + crate::ui::draw::width(w))
            .sum()
    }

    /// The address bar's words at rest: the address without its scheme and
    /// the page's title, or what was said.
    fn at_rest(&self) -> (String, bool) {
        match &self.said {
            Some(s) if !self.drawn || s != "Loading…" => (s.clone(), true),
            _ => {
                let host = url::Url::parse(&self.address)
                    .ok()
                    .map(|u| {
                        let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
                        let query = u.query().map(|q| format!("?{q}")).unwrap_or_default();
                        let part = u.fragment().map(|p| format!("#{p}")).unwrap_or_default();
                        format!(
                            "{}{port}{}{query}{part}",
                            u.host_str().unwrap_or(""),
                            u.path()
                        )
                    })
                    .unwrap_or_else(|| self.address.clone());
                let words = if self.title.is_empty() {
                    host
                } else {
                    format!("{host} · {}", self.title)
                };
                (words, false)
            }
        }
    }

    /// The header's rows as escapes that draw them.
    pub fn draw(&self) -> String {
        let theme = switchboard_ui::theme::theme();
        let area = Rect::new(0, 0, self.cols.max(1), self.rows());
        let mut buf = Buffer::empty(area);
        let bar = Surface::Sunken.color(&theme);
        buf.set_style(Rect::new(0, 0, area.width, 1), Style::new().bg(bar));
        let lit = |b: Button| self.focus == Some(b) || self.hover == Some(b);
        for (button, x, w) in self.spots() {
            if w == 0 {
                continue;
            }
            let chosen = Surface::Chosen.color(&theme);
            let spans: Vec<Span<'static>> = match button {
                Button::Address => {
                    let mut spans = match &self.editing {
                        // The address chosen whole is drawn reversed, as a
                        // chosen text is, until a key replaces or keeps it;
                        // what Enter does lights under the mouse.
                        Some(field) => {
                            let pairs = self.hint();
                            let hint: Vec<(&str, &str)> = pairs
                                .iter()
                                .map(|(k, w)| (k.as_str(), w.as_str()))
                                .collect();
                            let mut right = kit::hints(&hint, &theme);
                            if self.hint_hover {
                                for s in &mut right {
                                    s.style =
                                        Tone::Needs.style(&theme).add_modifier(Modifier::BOLD);
                                }
                            }
                            let mut spans = kit::input_field(
                                "",
                                field,
                                "",
                                usize::from(w),
                                right,
                                &theme,
                                false,
                                !self.fresh,
                            );
                            if self.fresh {
                                for s in &mut spans {
                                    if s.content.as_ref() == field.text() {
                                        s.style = s.style.add_modifier(Modifier::REVERSED);
                                    }
                                }
                            }
                            spans
                        }
                        None => {
                            let (words, wrong) = self.at_rest();
                            let words: String = words.chars().filter(|c| !c.is_control()).collect();
                            let field = Field::new().with_text(words);
                            let mut spans = kit::input_field(
                                "",
                                &field,
                                "",
                                usize::from(w),
                                Vec::new(),
                                &theme,
                                false,
                                false,
                            );
                            if wrong {
                                for s in &mut spans {
                                    if s.style.fg == Tone::Text.style(&theme).fg {
                                        s.style = s.style.fg(Tone::Failed.fg(&theme));
                                    }
                                }
                            }
                            spans
                        }
                    };
                    if lit(button) && self.editing.is_none() {
                        for s in &mut spans {
                            s.style = s.style.bg(chosen);
                        }
                    }
                    spans
                }
                Button::Zoom => {
                    let text = self.zoom_text().unwrap_or_default();
                    let tone = if lit(button) { Tone::Accent } else { Tone::Dim };
                    kit::chip(&text, tone, false, &theme)
                }
                _ => {
                    let (mark, off) = match button {
                        Button::Back => ("←", !self.history.0),
                        Button::Forward => ("→", !self.history.1),
                        Button::Reload => ("↻", false),
                        _ => ("×", false),
                    };
                    let mut style = if off {
                        Tone::Faint.style(&theme)
                    } else {
                        Tone::Accent.style(&theme)
                    };
                    if self.hover == Some(button) && !off {
                        style = Tone::Needs.style(&theme).add_modifier(Modifier::BOLD);
                    }
                    style = style.bg(if self.focus == Some(button) {
                        chosen
                    } else {
                        bar
                    });
                    vec![Span::styled(mark.to_string(), style)]
                }
            };
            buf.set_line(x, 0, &Line::from(spans), w);
        }
        if self.editing.is_some() {
            let panel = Surface::Panel.color(&theme);
            buf.set_style(Rect::new(0, 1, area.width, 1), Style::new().bg(panel));
            let line = match &self.refused {
                Some(why) => Line::from(Span::styled(why.clone(), Tone::Failed.style(&theme))),
                None => Line::from(kit::hints(
                    &[
                        ("↵", "go"),
                        ("Esc", "back to the page"),
                        ("Tab", "next button"),
                    ],
                    &theme,
                )),
            };
            buf.set_line(2, 1, &line, area.width.saturating_sub(3));
        }
        crate::views::menu::ansi(&buf, area)
    }
}
