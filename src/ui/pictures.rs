//! Pictures shown beside a narrow lone pane (`switchboard look <file>...`,
//! what Claude and the skills run to show you an image for feedback), in
//! place of the desktop's viewer opening over the workspace: a pane in the
//! empty columns at the pane's right, drawn as a box about the tab is
//! there (UX 2.0 board 111: a header led by the tab's number and the
//! file, "tab-3 shot.png", or "tab-3 Before and after" for two, with the
//! tab's name after it, the rule at the pane's edge its only border), each picture Images' picture atom (src/ui/images.rs) scaled to
//! fit, two or more stacked top to bottom with each file's name dim above
//! it, sharing the height. More than fit at `LEAST_ROWS` rows each are
//! paged a picture at a time, by the wheel over them and M-PgDn and
//! M-PgUp.
//!
//! They go under any box already up, so a menu or a question keeps its
//! input. The pane keeps its keys and its mouse: this takes only M-Esc, which
//! closes it, the paging keys while there is more, and the mouse over its
//! own columns. As UX 2.0 boards 170 and 171 draw them, each picture is in the kit's card, the one under the mouse lit,
//! and a click on one chooses it and gives the pictures the keys, the
//! tab's pane greyed as any pane without them: `j`/`k`, the arrows and
//! Tab move the choice, paging to keep it in view, Enter, Space or a right
//! click ask the server for its menu (`take_asked`), and `h`, Esc or M-g
//! give the keys back with the pictures still up (the pane is to their
//! left), `l` doing nothing.
//!
//! Each tab keeps the files shown in it, newest first, at most
//! `MOST_KEPT`, as its `@tab_looks` option (`LOOKS`, saved with the
//! layout), which M-g shows again once they have closed (board 221,
//! `Server::choose_picture`), the newest chosen. The
//! server keeps `area` on the
//! spare columns before each draw (`Server::looks_before_draw`): hidden
//! while another tab or mission control is in front, closed once the
//! columns go (a split, a wider pane, the tab closed). Asked for from the
//! diff (a run's images, board 228) where there are none, since the diff
//! itself fills them or stands in the pane's place, they are drawn over the
//! diff until closed. The pictures are
//! decoded off the server's task, as `picture.rs` decodes one, and each
//! one's key made once.
//!
//! New with the Rust port, with no tmux-version file behind it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::RgbaImage;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::draw::{self, BoxSpec, Drawn, Gesture, Hit};
use super::images;
use super::kit::nav::{self, Move};
use super::kit::{self, Surface, Tone};
use super::pointer::{BoxPointer, Pointer};
use super::{Look, Outcome, Overlay, Step};
use crate::mux::compose::Frame;
use crate::mux::input::{Key, KeyCode, Mods, Mouse, MouseButton, MouseKind};
use crate::mux::{PaneId, TabId};
use switchboard_ui::describe::Act;

/// The narrowest the spare columns are for pictures to go there, as a box
/// about the tab needs.
pub const LEAST_COLS: u16 = 40;
/// The shortest they are: the header, a row clear, a picture at its
/// least, a row clear and the keys.
pub const LEAST_HEIGHT: u16 = LEAST_ROWS + 4;
/// The fewest rows a picture is drawn in; more pictures than fit at that
/// are paged.
const LEAST_ROWS: u16 = 8;
/// The most pictures shown there at once; more open in the desktop's
/// viewer, as they did.
pub const MOST: usize = 6;
/// The tab option keeping the files shown in a tab, a line each, newest
/// first.
pub const LOOKS: &str = "@tab_looks";
/// The most files a tab keeps.
pub const MOST_KEPT: usize = 30;

/// The largest a picture M-g brings back is kept either way, about what
/// the side panel draws: up to `MOST_KEPT` of them are held at once.
pub const SIDE_LARGEST: u32 = 1200;

/// A picture no larger than `SIDE_LARGEST` either way.
pub fn scaled_to_side(img: RgbaImage) -> RgbaImage {
    if img.width() <= SIDE_LARGEST && img.height() <= SIDE_LARGEST {
        return img;
    }
    image::DynamicImage::ImageRgba8(img)
        .resize(
            SIDE_LARGEST,
            SIDE_LARGEST,
            image::imageops::FilterType::Triangle,
        )
        .to_rgba8()
}

/// The files a tab kept, newest first, from its `LOOKS` option.
pub fn kept(option: Option<&str>) -> Vec<PathBuf> {
    option
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// `LOOKS` with `shown` added in the order shown, each moved to the front,
/// so the last shown is the newest, and cut to `MOST_KEPT`.
pub fn keep<'a>(option: Option<&str>, shown: impl Iterator<Item = &'a Path>) -> String {
    let mut files = kept(option);
    for file in shown {
        files.retain(|f| f != file);
        files.insert(0, file.to_path_buf());
    }
    files.truncate(MOST_KEPT);
    files
        .iter()
        .map(|f| f.to_string_lossy())
        .collect::<Vec<_>>()
        .join("\n")
}

/// What a tab shows, titled with the tab's number first ("tab-3 shot.png"),
/// so it says which tab it came from wherever it shows; as it is with no
/// numbered tab (0).
pub fn titled(number: usize, what: &str) -> String {
    if number == 0 {
        return what.to_string();
    }
    format!("tab-{number} {what}")
}

/// A picture read for showing: its file, its name and its pixels.
#[derive(Debug)]
pub struct Shown {
    pub file: PathBuf,
    pub title: String,
    pub img: RgbaImage,
    /// A PDF's bytes, which a native client alone is shown, with no `img`.
    pub pdf: Option<Arc<Vec<u8>>>,
}

struct Item {
    file: PathBuf,
    title: String,
    img: Arc<RgbaImage>,
    key: u64,
    pdf: Option<Arc<Vec<u8>>>,
}

/// What a native client is to draw of them (src/mux/native/boxes.rs).
pub struct Panel {
    pub area: Rect,
    pub title: String,
    pub tab: String,
    pub items: Vec<PanelItem>,
    pub chosen: Option<usize>,
    pub first: usize,
}

/// One of them: its name, its pixels with the key made of them, and a PDF's
/// bytes.
pub struct PanelItem {
    pub title: String,
    pub key: u64,
    pub img: Arc<RgbaImage>,
    pub pdf: Option<Arc<Vec<u8>>>,
}

pub struct Pictures {
    pub tab: TabId,
    /// The spare columns beside the tab's pane, as the server last found
    /// them; none while the tab isn't the one in front.
    pub area: Option<Rect>,
    /// The pane they were asked for from, which a tool holds them over
    /// (`Server::look_spare`).
    pub over: Option<PaneId>,
    /// The tab's number, which leads the header's title (`titled`).
    number: usize,
    /// The tab's name, at the header's right; empty for one with none.
    name: String,
    items: Vec<Item>,
    /// Whether `look --before-after` named the two a before and after.
    before_after: bool,
    /// Whether M-g brought them back from what the tab kept.
    brought_back: bool,
    /// The first picture shown, while more are up than fit.
    first: usize,
    /// How many fit when last drawn.
    fit: usize,
    drawn: Option<Drawn>,
    close_lit: bool,
    /// The chosen picture, while the pictures have the keys.
    chosen: Option<usize>,
    /// The picture under the mouse.
    lit: Option<usize>,
    /// The chosen picture's menu, asked for by a key or a right click, for
    /// the server to open (`take_asked`).
    asked: bool,
    /// The tab's pane, greyed while the pictures have the keys.
    pub pane: Option<Rect>,
    /// Where each picture shown was drawn last (its card), for the mouse.
    cards: Vec<(usize, Rect)>,
}

impl Pictures {
    pub fn new(
        tab: TabId,
        number: usize,
        name: &str,
        shown: Vec<Shown>,
        before_after: bool,
    ) -> Pictures {
        let items: Vec<Item> = shown
            .into_iter()
            .map(|s| Item {
                file: s.file,
                title: s.title,
                key: match &s.pdf {
                    Some(bytes) => images::key_of(bytes),
                    None => images::picture_key(&s.img),
                },
                img: Arc::new(s.img),
                pdf: s.pdf,
            })
            .collect();
        Pictures {
            tab,
            area: None,
            over: None,
            number,
            name: name.to_string(),
            fit: items.len(),
            items,
            before_after,
            brought_back: false,
            first: 0,
            drawn: None,
            close_lit: false,
            chosen: None,
            lit: None,
            asked: false,
            pane: None,
            cards: Vec::new(),
        }
    }

    /// Whether every one is a PDF, which the macOS app draws itself.
    pub fn only_pdfs(&self) -> bool {
        self.items.iter().all(|i| i.pdf.is_some())
    }

    /// What is shown now, for a client that draws it itself; none while
    /// hidden. How many fit is worked out here, as nothing else is drawn.
    pub fn panel(&mut self) -> Option<Panel> {
        let area = self.area?;
        self.fit = fits(area.height.saturating_sub(4), self.items.len());
        self.first = self.first.min(self.items.len() - self.fit);
        let items = self.items.iter().map(|i| PanelItem {
            title: i.title.clone(),
            key: i.key,
            img: i.img.clone(),
            pdf: i.pdf.clone(),
        });
        Some(Panel {
            area,
            title: self.title(),
            tab: self.name.clone(),
            items: items.collect(),
            chosen: self.chosen,
            first: self.first,
        })
    }

    /// The chosen picture's file and name, once its menu was asked for,
    /// the ask taken.
    pub fn take_asked(&mut self) -> Option<(PathBuf, String)> {
        if !std::mem::take(&mut self.asked) {
            return None;
        }
        let item = &self.items[self.chosen?];
        Some((item.file.clone(), item.title.clone()))
    }

    /// The chosen picture's file, while the pictures have the keys.
    pub fn chosen_file(&self) -> Option<&Path> {
        self.chosen.map(|i| self.items[i].file.as_path())
    }

    /// Chooses the first picture shown, giving the pictures the keys, as a
    /// click on it does (the palette's "Choose a picture shown beside the
    /// pane"); false while they are hidden.
    pub fn choose_first(&mut self) -> bool {
        if self.area.is_none() {
            return false;
        }
        self.choose(self.first);
        true
    }

    /// Brought back by M-g from what the tab kept: headed so, with the
    /// newest, the first, chosen and holding the keys.
    pub fn bring_back(&mut self) {
        self.brought_back = true;
        self.choose(0);
    }

    /// Gives the keys back to the tab, the pictures staying up (the sidebar
    /// or the coordinator taking them).
    pub fn release(&mut self) {
        self.chosen = None;
    }

    /// Chooses picture `i`, paging so it shows.
    fn choose(&mut self, i: usize) {
        self.chosen = Some(i);
        if i < self.first {
            self.first = i;
        } else if i >= self.first + self.fit {
            self.first = i + 1 - self.fit;
        }
    }

    /// Moves the choice a picture on or back: `wrap` past either end to
    /// the other (Tab), else staying at the end.
    fn step_choice(&mut self, on: bool, wrap: bool) -> Step {
        let Some(at) = self.chosen else {
            return Step::Same;
        };
        let last = self.items.len() - 1;
        let to = match (on, wrap) {
            (true, _) if at < last => at + 1,
            (false, _) if at > 0 => at - 1,
            (true, true) => 0,
            (false, true) => last,
            _ => return Step::Same,
        };
        self.choose(to);
        Step::Redraw
    }

    /// The picture whose card is under a cell.
    fn card_at(&self, col: u16, row: u16) -> Option<usize> {
        self.cards
            .iter()
            .find(|(_, r)| col >= r.x && col < r.right() && row >= r.y && row < r.bottom())
            .map(|(i, _)| *i)
    }

    /// The keys while the pictures have them: moving the choice, its menu,
    /// `h` and Esc giving them back (the pane is to their left), paging and
    /// closing; the rest go on to the workspace's bindings alone, M-g among
    /// them, which gives them back too, and `l`, which none binds, so it does
    /// nothing and stays the prefix's.
    fn chosen_key(&mut self, key: Key) -> Step {
        let plain = key.mods == Mods::NONE;
        let shift = key.mods == Mods::SHIFT;
        match key.code {
            KeyCode::Esc | KeyCode::Char('h') if plain => {
                self.chosen = None;
                Step::Redraw
            }
            _ if nav::step(key) == Some(Move::Down) => self.step_choice(true, false),
            _ if nav::step(key) == Some(Move::Up) => self.step_choice(false, false),
            KeyCode::Tab if plain => self.step_choice(true, true),
            KeyCode::BackTab if plain || shift => self.step_choice(false, true),
            KeyCode::Enter | KeyCode::Char(' ') if plain => {
                self.asked = true;
                Step::Redraw
            }
            // C-w would hand the pane a key of its own (`pane_nav`), so the
            // pictures keep it.
            KeyCode::Char('w') if key.mods == Mods::CTRL => Step::Same,
            // S-F10 opens what a right click on the chosen one would.
            KeyCode::F(10) if shift => {
                self.asked = true;
                Step::Redraw
            }
            // The rest go on to the workspace's bindings (M-p, M-1 to M-9,
            // the prefix and the key after it), never to the greyed pane
            // (`Server::key`).
            _ => Step::Through,
        }
    }

    /// What the header says, the tab's number first: the one file's name,
    /// "Before and after" for the two `look --before-after` names so, how
    /// many otherwise.
    pub fn title(&self) -> String {
        let what = match self.items.as_slice() {
            [one] => one.title.clone(),
            [_, _] if self.before_after => "Before and after".to_string(),
            many if self.brought_back => format!("{} pictures shown in this tab", many.len()),
            many => format!("{} pictures", many.len()),
        };
        titled(self.number, &what)
    }

    fn pages(&self) -> bool {
        self.fit < self.items.len()
    }

    /// Moves a picture on or back, staying within them.
    fn page(&mut self, on: bool) -> Step {
        if !self.pages() {
            return Step::Same;
        }
        let last = self.items.len() - self.fit;
        let first = if on {
            (self.first + 1).min(last)
        } else {
            self.first.saturating_sub(1)
        };
        if first == self.first {
            return Step::Same;
        }
        self.first = first;
        // The choice stays among those shown.
        if let Some(at) = self.chosen {
            self.chosen = Some(at.clamp(first, first + self.fit - 1));
        }
        Step::Redraw
    }

    fn inside(&self, col: u16, row: u16) -> bool {
        self.area
            .is_some_and(|a| col >= a.x && col < a.right() && row >= a.y && row < a.bottom())
    }
}

/// The rows each picture takes besides its own: its card's top and bottom
/// edges.
const FRAMING: u16 = 2;

/// How many of `count` pictures fit in `rows` rows at `LEAST_ROWS` each,
/// in their cards (`FRAMING`) and a row clear between them; one at least.
fn fits(rows: u16, count: usize) -> usize {
    let framed = FRAMING as usize;
    (1..=count)
        .rev()
        .find(|n| n * (framed + LEAST_ROWS as usize) + (n - 1) <= rows as usize)
        .unwrap_or(1)
}

/// Where a picture goes in `body`: its place among them all, its card
/// (with the column of the chosen one's bar left of it) and its own rows.
#[derive(Debug, PartialEq)]
struct Slot {
    index: usize,
    card: Rect,
    picture: Rect,
}

/// Where the pictures from `first` go in `body`, top to bottom, sharing
/// its height, each in a card.
fn places(body: Rect, count: usize, first: usize) -> Vec<Slot> {
    if count == 0 || body.width < 8 {
        return Vec::new();
    }
    let n = fits(body.height, count);
    let first = first.min(count - n);
    let each = (body.height.saturating_sub(n as u16 - 1) / n as u16).saturating_sub(FRAMING);
    if each == 0 {
        return Vec::new();
    }
    (0..n)
        .map(|i| {
            let top = body.y + i as u16 * (FRAMING + each + 1);
            let card = Rect::new(body.x + 2, top, body.width - 2, each + 2);
            Slot {
                index: first + i,
                card,
                picture: Rect::new(card.x + 2, top + 1, card.width - 4, each),
            }
        })
        .collect()
}

impl Overlay for Pictures {
    fn kind(&self) -> &'static str {
        "pictures"
    }

    fn draw(&mut self, _buf: &mut Buffer, _look: &Look) {}

    fn draw_frame(&mut self, canvas: &mut dyn crate::ui::Canvas, look: &Look) {
        self.drawn = None;
        let Some(frame) = Frame::of(canvas) else {
            return;
        };
        let Some(area) = self.area.map(|a| a.intersection(frame.buf.area)) else {
            return;
        };
        if area.width < LEAST_COLS || area.height < LEAST_HEIGHT {
            return;
        }
        frame.links.clear_area(area);
        // With the keys, the tab's pane is greyed as any pane without them.
        if self.chosen.is_some()
            && let Some(pane) = self.pane.map(|p| p.intersection(frame.buf.area))
        {
            kit::unfocused(&mut frame.buf, pane, &look.theme);
        }
        // The header and the keys take a row each, with a row clear under
        // the one and over the other.
        self.fit = fits(area.height - 4, self.items.len());
        self.first = self.first.min(self.items.len() - self.fit);
        let page = format!(
            "{}–{}/{}",
            self.first + 1,
            self.first + self.fit,
            self.items.len()
        );
        let keys = match (self.chosen.is_some(), self.pages()) {
            (true, true) => {
                "j/k ↑↓ Tab choose  ↵ Space its menu  h Esc M-g keys back to the tab  \
                             M-PgUp/PgDn page  M-Esc close"
            }
            (true, false) => {
                "j/k ↑↓ Tab choose  ↵ Space its menu  h Esc M-g keys back to the tab  M-Esc close"
            }
            (false, true) => "M-PgUp/PgDn more  M-Esc close",
            (false, false) => "M-Esc close",
        };
        // The page goes at the keys' right end, the keys cut before it.
        let page = if self.pages() { page } else { String::new() };
        let page_room = if page.is_empty() {
            0
        } else {
            draw::width(&page) + 2
        };
        // Cut to the columns, so the box is a pane there whatever a file
        // is called.
        let close = if look.close {
            draw::width(draw::CLOSE)
        } else {
            0
        };
        let room = area.width as usize;
        let title = draw::cut(&self.title(), room.saturating_sub(8 + close));
        let keys = draw::cut(keys, room.saturating_sub(5 + page_room));
        let mut spec = BoxSpec::new(&title, &[]);
        spec.keys = Some(&keys);
        spec.close_lit = self.close_lit;
        let mut beside = *look;
        beside.middle = Some(area);
        let drawn = draw::draw_box(&mut frame.buf, &spec, &beside);
        let Some((from, to)) = drawn.header_end else {
            return;
        };
        draw::put_line(
            &mut frame.buf,
            from,
            drawn.outer.y,
            to.saturating_sub(from),
            &Line::from(Span::styled(format!("   {}", self.name), look.dim())),
        );
        if !page.is_empty() && drawn.inner.height > 0 {
            let cols = draw::width(&page) as u16;
            draw::put_line(
                &mut frame.buf,
                drawn.inner.right().saturating_sub(cols + 1),
                drawn.inner.bottom() - 1,
                cols,
                &Line::from(Span::styled(page, look.dim())),
            );
        }
        let body = Rect {
            height: drawn.inner.height.saturating_sub(2),
            ..drawn.inner
        };
        if frame.graphics.is_none() {
            let say = Line::from(Span::styled(
                "This terminal doesn't draw pictures",
                look.dim(),
            ));
            draw::put_line(&mut frame.buf, body.x, body.y, body.width, &say);
            self.drawn = Some(drawn);
            return;
        }
        self.cards.clear();
        let count = self.items.len();
        for slot in places(body, count, self.first) {
            let i = slot.index;
            let item = &self.items[i];
            let chosen = self.chosen == Some(i);
            let lit = !chosen && self.lit == Some(i);
            draw_card(
                &mut frame.buf,
                slot.card,
                &item.title,
                &format!("{} of {count}", i + 1),
                chosen,
                lit,
                look,
            );
            self.cards.push((i, slot.card));
            images::picture_shared(
                frame,
                &format!("look:{}:{i}", self.tab),
                slot.picture,
                &item.title,
                &item.img,
                item.key,
            );
        }
        self.drawn = Some(drawn);
    }

    fn drawn(&self) -> Option<&Drawn> {
        self.drawn.as_ref()
    }

    /// A click on one chooses it, a right click or its button asks for its
    /// menu, and the close button closes them all.
    fn act(&mut self, act: Act) -> Step {
        match act {
            Act::Go(i) if i < self.items.len() => {
                self.choose(i);
                Step::Redraw
            }
            Act::Take(i) if i < self.items.len() => {
                self.choose(i);
                self.asked = true;
                Step::Redraw
            }
            Act::Close => Step::Close(Outcome::Dismissed),
            _ => Step::Same,
        }
    }

    /// Keys go on to the tab, the pictures staying up, but M-Esc, which
    /// closes them, and the paging keys while there are more than fit;
    /// while a picture is chosen they are the pictures' (`chosen_key`).
    fn key(&mut self, key: Key, _look: &Look) -> Step {
        if self.area.is_none() {
            return Step::Through;
        }
        let alt = |code| Key::new(code, Mods::ALT);
        if key == alt(KeyCode::Esc) {
            return Step::Close(Outcome::Dismissed);
        }
        if self.pages() && (key == alt(KeyCode::PageDown) || key == alt(KeyCode::PageUp)) {
            // At either end the key is still its own, never the pane's.
            return self.page(key == alt(KeyCode::PageDown));
        }
        if self.chosen.is_some() {
            return self.chosen_key(key);
        }
        Step::Through
    }

    /// The pane keeps its focus and its cursor but while a picture is
    /// chosen.
    fn lets_through(&self) -> bool {
        self.chosen.is_none() || self.area.is_none()
    }

    /// A paste is the tab's, but while a picture is chosen, when it goes
    /// nowhere rather than into the greyed pane.
    fn paste(&mut self, _text: &str, _look: &Look) -> Step {
        if self.chosen.is_some() && self.area.is_some() {
            return Step::Same;
        }
        Step::Through
    }

    /// Over its own columns the wheel pages and a click chooses the picture
    /// under it (its × closing them), a right click opening that one's menu too; the mouse
    /// anywhere else is the tab's, a click there giving the tab its keys
    /// back.
    fn mouse(&mut self, mouse: Mouse, _look: &Look) -> Step {
        if !self.inside(mouse.col, mouse.row) {
            self.close_lit = false;
            let pressed = mouse.kind == MouseKind::Press
                && matches!(mouse.button, MouseButton::Left | MouseButton::Right);
            if pressed {
                self.chosen = None;
            }
            if self.lit.take().is_some() && !pressed && self.area.is_some() {
                return Step::Redraw;
            }
            return Step::Through;
        }
        let on_close = self
            .drawn
            .as_ref()
            .is_some_and(|d| d.hit(mouse.col, mouse.row) == Hit::Close);
        let under = self.card_at(mouse.col, mouse.row);
        if mouse.kind == MouseKind::Press && mouse.button == MouseButton::Right {
            let Some(i) = under else {
                return Step::Same;
            };
            self.choose(i);
            self.asked = true;
            return Step::Redraw;
        }
        match draw::gesture(&mouse) {
            Gesture::Click if on_close => Step::Close(Outcome::Dismissed),
            Gesture::Click => match under {
                Some(i) => {
                    self.choose(i);
                    Step::Redraw
                }
                None => Step::Same,
            },
            Gesture::WheelDown => self.page(true),
            Gesture::WheelUp => self.page(false),
            Gesture::Move => {
                let lit = under;
                if on_close == self.close_lit && lit == self.lit {
                    return Step::Same;
                }
                self.close_lit = on_close;
                self.lit = lit;
                Step::Redraw
            }
            Gesture::Other => Step::Same,
        }
    }

    /// The hand over its close button, the arrow over the rest of it, and
    /// whatever is under the mouse anywhere else.
    fn pointer(&self, col: u16, row: u16, _look: &Look) -> Option<Pointer> {
        if !self.inside(col, row) {
            return None;
        }
        let shape = self.drawn.as_ref().and_then(|d| d.pointer(col, row));
        Some(shape.unwrap_or(Pointer::Arrow))
    }
}

/// A picture's card (board 170): the kit's card with its file's name on
/// the top edge and its place at the right, the chosen one's edge and name
/// in the accent with the kit's `▌` bar two columns left of it, the one
/// under the mouse on the chosen surface with its edge in the text's tone.
fn draw_card(
    buf: &mut Buffer,
    card: Rect,
    title: &str,
    place: &str,
    chosen: bool,
    lit: bool,
    look: &Look,
) {
    let theme = &look.theme;
    let name = if chosen {
        Tone::Accent.bold(theme)
    } else {
        Style::new().fg(Tone::Text.fg(theme))
    };
    let edge = kit::card_edge(chosen, lit.then(|| Tone::Text.fg(theme)), theme);
    let lines = kit::card(
        card.width as usize,
        card.height as usize,
        vec![Span::styled(title.to_string(), name)],
        vec![Span::styled(place.to_string(), look.dim())],
        &[],
        edge,
    );
    let surface = lit.then(|| Surface::Chosen.color(theme));
    for (j, spans) in lines.into_iter().enumerate() {
        let spans = spans
            .into_iter()
            .map(|s| match surface {
                Some(bg) => Span::styled(s.content, s.style.bg(bg)),
                None => s,
            })
            .collect::<Vec<_>>();
        draw::put_line(
            buf,
            card.x,
            card.y + j as u16,
            card.width,
            &Line::from(spans),
        );
    }
    if chosen {
        let bar = Line::from(Span::styled("▌", Tone::Accent.style(theme)));
        for y in card.y + 1..card.bottom().saturating_sub(1) {
            draw::put_line(buf, card.x.saturating_sub(2), y, 1, &bar);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(names: &[&str]) -> Vec<Shown> {
        names
            .iter()
            .map(|n| Shown {
                file: PathBuf::from(format!("/tmp/{n}")),
                title: n.to_string(),
                img: RgbaImage::new(40, 20),
                pdf: None,
            })
            .collect()
    }

    fn drawn(p: &mut Pictures, area: Rect) -> Frame {
        p.area = Some(area);
        let mut frame = Frame::new(area.right(), area.bottom());
        frame.graphics = Some(crate::mux::graphics::Graphics::kitty((8, 16)));
        p.draw_frame(&mut frame, &Look::default());
        frame
    }

    fn row(frame: &Frame, y: u16) -> String {
        (0..frame.buf.area.width)
            .map(|x| frame.buf[(x, y)].symbol().to_string())
            .collect()
    }

    #[test]
    fn one_picture_fills_the_columns_under_a_header_naming_it_and_the_tab() {
        let mut p = Pictures::new(TabId(1), 1, "planning", shown(&["shot.png"]), false);
        let frame = drawn(&mut p, Rect::new(100, 0, 60, 30));
        let header = row(&frame, 0);
        assert!(header.contains("tab-1 shot.png   planning"), "{header}");
        assert_eq!(frame.images.len(), 1);
        let placed = &frame.images[0];
        assert_eq!(
            (placed.cols, placed.rows),
            (52, 24),
            "a column clear each side, the header, the keys and a row clear by each"
        );
        assert!(
            row(&frame, 29).contains("M-Esc close"),
            "{}",
            row(&frame, 29)
        );
        assert_eq!(frame.buf[(99, 5)].symbol(), " ", "nothing left of it");
    }

    #[test]
    fn two_are_stacked_with_their_names_sharing_the_height() {
        let mut p = Pictures::new(
            TabId(1),
            1,
            "planning",
            shown(&["one.png", "two.png"]),
            false,
        );
        let frame = drawn(&mut p, Rect::new(100, 0, 60, 30));
        assert!(
            row(&frame, 0).contains("tab-1 2 pictures   planning"),
            "{}",
            row(&frame, 0)
        );
        assert!(row(&frame, 2).contains("one.png"), "{}", row(&frame, 2));
        assert!(row(&frame, 15).contains("two.png"), "{}", row(&frame, 15));
        let sizes: Vec<(u16, u16)> = frame.images.iter().map(|i| (i.cols, i.rows)).collect();
        assert_eq!(sizes, [(52, 10), (52, 10)]);
    }

    #[test]
    fn two_named_a_before_and_after_are_headed_so() {
        let mut p = Pictures::new(
            TabId(1),
            1,
            "planning",
            shown(&["old.png", "new.png"]),
            true,
        );
        let frame = drawn(&mut p, Rect::new(100, 0, 60, 30));
        assert!(
            row(&frame, 0).contains("tab-1 Before and after   planning"),
            "{}",
            row(&frame, 0)
        );
    }

    #[test]
    fn a_tab_with_no_name_leaves_the_headers_right_empty() {
        let mut p = Pictures::new(TabId(1), 3, "", shown(&["shot.png"]), false);
        let frame = drawn(&mut p, Rect::new(100, 0, 60, 30));
        let header = row(&frame, 0);
        let after = header.split("tab-3 shot.png").nth(1).expect("the title");
        assert!(!after.contains(char::is_alphanumeric), "{header}");
    }

    #[test]
    fn more_than_fit_are_paged_by_the_wheel_and_the_paging_keys() {
        let names = ["a.png", "b.png", "c.png", "d.png"];
        let mut p = Pictures::new(TabId(1), 1, "planning", shown(&names), false);
        let area = Rect::new(100, 0, 60, 30);
        let frame = drawn(&mut p, area);
        assert_eq!(frame.images.len(), 2, "two fit at their least");
        assert!(row(&frame, 29).contains("1–2/4"), "{}", row(&frame, 29));
        let look = Look::default();
        let wheel = |down: bool| Mouse {
            kind: crate::mux::input::MouseKind::Press,
            button: if down {
                crate::mux::input::MouseButton::WheelDown
            } else {
                crate::mux::input::MouseButton::WheelUp
            },
            col: 120,
            row: 10,
            mods: Mods::NONE,
        };
        assert_eq!(p.mouse(wheel(true), &look), Step::Redraw);
        let frame = drawn(&mut p, area);
        assert!(row(&frame, 2).contains("b.png"), "{}", row(&frame, 2));
        assert_eq!(
            p.key(Key::new(KeyCode::PageDown, Mods::ALT), &look),
            Step::Redraw
        );
        assert_eq!(
            p.key(Key::new(KeyCode::PageDown, Mods::ALT), &look),
            Step::Same,
            "the last two are showing"
        );
        assert_eq!(p.mouse(wheel(false), &look), Step::Redraw);
        let frame = drawn(&mut p, area);
        assert!(row(&frame, 29).contains("2–3/4"), "{}", row(&frame, 29));
    }

    #[test]
    fn keys_reach_the_tab_but_m_esc_and_the_mouse_elsewhere_does_too() {
        let mut p = Pictures::new(TabId(1), 1, "planning", shown(&["shot.png"]), false);
        drawn(&mut p, Rect::new(100, 0, 60, 30));
        let look = Look::default();
        assert_eq!(
            p.key(Key::new(KeyCode::Char('j'), Mods::NONE), &look),
            Step::Through
        );
        assert_eq!(
            p.key(Key::new(KeyCode::PageDown, Mods::ALT), &look),
            Step::Through,
            "nothing to page"
        );
        assert_eq!(
            p.key(Key::new(KeyCode::Esc, Mods::ALT), &look),
            Step::Close(Outcome::Dismissed)
        );
        let click = |col| Mouse {
            kind: crate::mux::input::MouseKind::Press,
            button: crate::mux::input::MouseButton::Left,
            col,
            row: 10,
            mods: Mods::NONE,
        };
        assert_eq!(p.mouse(click(20), &look), Step::Through);
        assert_eq!(
            p.mouse(click(120), &look),
            Step::Redraw,
            "a click chooses it"
        );
        assert_eq!(p.pointer(20, 10, &look), None);
        assert_eq!(p.pointer(120, 10, &look), Some(Pointer::Arrow));
        // Hidden behind another tab, every key is the tab's.
        p.area = None;
        assert_eq!(
            p.key(Key::new(KeyCode::Esc, Mods::ALT), &look),
            Step::Through
        );
    }

    #[test]
    fn a_long_name_is_cut_so_it_stays_a_pane() {
        let long = "a-very-long-name-for-a-screenshot-of-the-settings-page-at-its-widest.png";
        let mut p = Pictures::new(TabId(1), 1, "planning", shown(&[long]), false);
        let frame = drawn(&mut p, Rect::new(100, 0, 40, 20));
        assert!(row(&frame, 0)[100..].contains('…'), "{}", row(&frame, 0));
        assert_eq!(frame.images.len(), 1);
        assert_eq!(frame.buf[(60, 10)].symbol(), " ", "no box in the middle");
    }

    fn press(button: crate::mux::input::MouseButton, col: u16, row: u16) -> Mouse {
        Mouse {
            kind: MouseKind::Press,
            button,
            col,
            row,
            mods: Mods::NONE,
        }
    }

    /// Three pictures with the menu on, two fitting, drawn beside a pane.
    fn chooseable() -> (Pictures, Rect) {
        let names = ["a.png", "b.png", "c.png"];
        let mut p = Pictures::new(TabId(1), 1, "planning", shown(&names), false);
        let area = Rect::new(100, 0, 110, 30);
        p.pane = Some(Rect::new(0, 0, 99, 30));
        drawn(&mut p, area);
        (p, area)
    }

    /// Where a picture's card was drawn, by its place.
    fn card_of(p: &Pictures, i: usize) -> Rect {
        p.cards.iter().find(|(at, _)| *at == i).expect("shown").1
    }

    #[test]
    fn a_click_on_a_picture_chooses_it_and_takes_the_keys() {
        let (mut p, area) = chooseable();
        let look = Look::default();
        assert!(
            p.lets_through(),
            "nothing chosen yet: the pane has the keys"
        );
        let second = card_of(&p, 1);
        let step = p.mouse(press(MouseButton::Left, second.x + 5, second.y + 3), &look);
        assert_eq!(step, Step::Redraw, "chosen rather than closed");
        assert_eq!(p.chosen_file(), Some(Path::new("/tmp/b.png")));
        assert!(!p.lets_through(), "the pictures have the keys");
        assert_eq!(
            p.key(Key::plain(KeyCode::Char('x')), &look),
            Step::Through,
            "on to the workspace's bindings, which hold it from the pane"
        );
        let frame = drawn(&mut p, area);
        let bottom = row(&frame, 29);
        assert!(
            bottom.contains("h Esc M-g keys back to the tab"),
            "{bottom}"
        );
        let second = card_of(&p, 1);
        assert_eq!(
            frame.buf[(second.x - 2, second.y + 2)].symbol(),
            "▌",
            "the chosen one's bar"
        );
        assert_eq!(
            frame.buf[(10, 10)].bg,
            Look::default().theme.panel,
            "the tab's pane greyed"
        );
    }

    #[test]
    fn j_moves_the_choice_on_and_pages_to_keep_it_shown() {
        let (mut p, area) = chooseable();
        let look = Look::default();
        let first = card_of(&p, 0);
        p.mouse(press(MouseButton::Left, first.x + 5, first.y + 3), &look);
        assert_eq!(p.key(Key::plain(KeyCode::Char('j')), &look), Step::Redraw);
        assert_eq!(p.chosen_file(), Some(Path::new("/tmp/b.png")));
        assert_eq!(p.key(Key::plain(KeyCode::Char('j')), &look), Step::Redraw);
        assert_eq!(p.chosen_file(), Some(Path::new("/tmp/c.png")));
        let frame = drawn(&mut p, area);
        assert!(row(&frame, 29).contains("2–3/3"), "{}", row(&frame, 29));
        assert_eq!(
            p.key(Key::plain(KeyCode::Char('j')), &look),
            Step::Same,
            "the last stays chosen"
        );
        assert_eq!(p.key(Key::plain(KeyCode::Tab), &look), Step::Redraw);
        assert_eq!(p.chosen_file(), Some(Path::new("/tmp/a.png")), "Tab wraps");
    }

    #[test]
    fn enter_or_a_right_click_asks_for_the_chosen_pictures_menu() {
        let (mut p, _) = chooseable();
        let look = Look::default();
        let first = card_of(&p, 0);
        p.mouse(press(MouseButton::Left, first.x + 5, first.y + 3), &look);
        assert_eq!(p.take_asked(), None);
        assert_eq!(p.key(Key::plain(KeyCode::Enter), &look), Step::Redraw);
        assert_eq!(
            p.take_asked(),
            Some((PathBuf::from("/tmp/a.png"), "a.png".to_string()))
        );
        assert_eq!(p.take_asked(), None, "asked once");
        assert_eq!(
            p.key(Key::new(KeyCode::F(10), Mods::SHIFT), &look),
            Step::Redraw
        );
        assert!(p.take_asked().is_some(), "S-F10 asks as a right click does");
        assert_eq!(
            p.key(Key::new(KeyCode::Char('p'), Mods::ALT), &look),
            Step::Through,
            "the workspace's keys still reach it"
        );
        let second = card_of(&p, 1);
        p.mouse(press(MouseButton::Right, second.x + 5, second.y + 3), &look);
        assert_eq!(
            p.take_asked(),
            Some((PathBuf::from("/tmp/b.png"), "b.png".to_string())),
            "a right click chooses the picture under it and asks for its menu"
        );
    }

    #[test]
    fn esc_gives_the_keys_back_with_the_pictures_still_shown() {
        let (mut p, area) = chooseable();
        let look = Look::default();
        let first = card_of(&p, 0);
        p.mouse(press(MouseButton::Left, first.x + 5, first.y + 3), &look);
        assert_eq!(
            p.paste("typed", &look),
            Step::Same,
            "not into the greyed pane"
        );
        assert_eq!(p.key(Key::plain(KeyCode::Esc), &look), Step::Redraw);
        assert_eq!(p.paste("typed", &look), Step::Through);
        assert!(p.lets_through());
        assert_eq!(p.key(Key::plain(KeyCode::Char('j')), &look), Step::Through);
        let frame = drawn(&mut p, area);
        assert_eq!(frame.images.len(), 2, "still shown");
        assert_eq!(
            p.key(Key::new(KeyCode::Esc, Mods::ALT), &look),
            Step::Close(Outcome::Dismissed)
        );
    }

    #[test]
    fn the_picture_under_the_mouse_lights() {
        let (mut p, area) = chooseable();
        let look = Look::default();
        let second = card_of(&p, 1);
        let moved = Mouse {
            kind: MouseKind::Move,
            ..press(MouseButton::Left, second.x + 5, second.y + 3)
        };
        assert_eq!(p.mouse(moved, &look), Step::Redraw);
        let frame = drawn(&mut p, area);
        let second = card_of(&p, 1);
        assert_eq!(
            frame.buf[(second.x + 1, second.y + 1)].bg,
            Surface::Chosen.color(&look.theme)
        );
    }

    #[test]
    fn choosing_the_first_from_the_palette_gives_the_pictures_the_keys() {
        let (mut p, _) = chooseable();
        assert!(p.choose_first());
        assert_eq!(p.chosen_file(), Some(Path::new("/tmp/a.png")));
        assert!(!p.lets_through());
    }

    #[test]
    fn h_gives_the_keys_back_to_the_pane_at_their_left_and_l_does_nothing() {
        let (mut p, area) = chooseable();
        let look = Look::default();
        assert!(p.choose_first());
        assert_eq!(
            p.key(Key::plain(KeyCode::Char('l')), &look),
            Step::Through,
            "on to the bindings, which give the pane nothing"
        );
        assert!(p.chosen_file().is_some(), "l keeps the choice");
        let bottom = row(&drawn(&mut p, area), 29);
        assert!(
            bottom.contains("h Esc M-g keys back to the tab"),
            "{bottom}"
        );
        assert_eq!(p.key(Key::plain(KeyCode::Char('h')), &look), Step::Redraw);
        assert_eq!(p.chosen_file(), None);
        assert!(p.lets_through());
        assert_eq!(p.key(Key::plain(KeyCode::Char('h')), &look), Step::Through);
        assert_eq!(drawn(&mut p, area).images.len(), 2, "still shown");
    }

    #[test]
    fn brought_back_they_are_headed_as_the_tab_s_with_the_newest_chosen() {
        let mut p = Pictures::new(
            TabId(1),
            1,
            "planning",
            shown(&["c.png", "b.png", "a.png"]),
            false,
        );
        p.bring_back();
        assert_eq!(p.title(), "tab-1 3 pictures shown in this tab");
        assert_eq!(p.chosen_file(), Some(Path::new("/tmp/c.png")));
    }

    #[test]
    fn a_picture_brought_back_is_scaled_to_the_side_panel_keeping_its_shape() {
        let big = scaled_to_side(RgbaImage::new(3000, 1500));
        assert_eq!(
            (big.width(), big.height()),
            (SIDE_LARGEST, SIDE_LARGEST / 2)
        );
        let small = scaled_to_side(RgbaImage::new(40, 20));
        assert_eq!((small.width(), small.height()), (40, 20));
    }

    #[test]
    fn a_tab_keeps_its_files_newest_first_one_shown_again_moved_up_at_most_thirty() {
        let files = |names: &[&str]| names.iter().map(PathBuf::from).collect::<Vec<_>>();
        let one = keep(None, files(&["/a.png"]).iter().map(PathBuf::as_path));
        let two = keep(
            Some(&one),
            files(&["/b.png", "/c.png"]).iter().map(PathBuf::as_path),
        );
        assert_eq!(kept(Some(&two)), files(&["/c.png", "/b.png", "/a.png"]));
        let again = keep(Some(&two), files(&["/a.png"]).iter().map(PathBuf::as_path));
        assert_eq!(kept(Some(&again)), files(&["/a.png", "/c.png", "/b.png"]));
        let many: Vec<PathBuf> = (0..40)
            .map(|i| PathBuf::from(format!("/{i}.png")))
            .collect();
        let full = kept(Some(&keep(Some(&again), many.iter().map(PathBuf::as_path))));
        assert_eq!(full.len(), MOST_KEPT);
        assert_eq!(full[0], PathBuf::from("/39.png"));
        assert!(kept(None).is_empty());
    }
}
