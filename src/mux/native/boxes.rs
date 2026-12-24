//! The boxes over the workspace and mission control, for a native client
//! (src/mux/native/mod.rs): what each holds rather than its cells, so the
//! client draws a menu, a question or a list natively and shows mission
//! control in a window of its own (src/ui/windows.rs), while the server goes
//! on deciding what they hold and what a key or a choice does.
//!
//! A box that says what it holds (`Overlay::described`) is sent so, and so
//! are the pictures and PDFs beside a pane (`ui::pictures`). Any other is
//! drawn as cells: in the workspace's window with the screen, as a terminal
//! has it; over mission control, whose own cells no client is sent, alone
//! (`Cells`), cut from where it stands (`Told::cut`), which its mouse is
//! put back to.
//!
//! Mission control is still drawn, off the screen, at one size (`COLS` by
//! `ROWS`) whatever the window's: moving through it, paging and the pane
//! beside go by where its parts were drawn (src/mission/described.rs).

use std::collections::HashMap;
use std::sync::Arc;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::wire::{Boxes, Cells, Look, Looks, Mission, Shown, ToNative, What, Window};
use super::{cursor_of, rows_of};
use crate::mission::described;
use crate::mux::compose::{Frame, Links};
use crate::mux::input::{Input, Mods, Mouse, MouseButton, MouseKind, Parsed};
use crate::mux::proto::ServerMsg;
use crate::mux::server::{ClientId, Server};
use crate::ui::pictures::Pictures;
use crate::ui::{Layer, Outcome, Step, draw_layers};
use switchboard_ui::describe::Act;

/// The cells mission control is drawn into for a native client: wide enough
/// for three cards side by side with a pane beside.
pub const COLS: u16 = 180;
pub const ROWS: u16 = 60;

/// What a client was last sent of them; nothing yet, it is sent both even
/// when none is up, since one an upgrade handed on still shows the old
/// build's.
#[derive(Default)]
pub struct Told {
    boxes: Option<Boxes>,
    mission: Option<Option<Box<Mission>>>,
    /// The corner each box sent as cells was cut from, by its id.
    cut: HashMap<u64, (u16, u16)>,
}

/// A box a client is sent, before its pictures are.
enum Held {
    Said(What),
    Drawn(Box<Frame>, Rect),
    Panel(crate::ui::pictures::Panel),
}

/// Whether the client draws a layer of the workspace's window from what it
/// holds.
fn is_told(layer: &Layer) -> bool {
    let overlay = &layer.overlay;
    overlay.kind() == "mission"
        || overlay.as_any().is::<Pictures>()
        || overlay.described().is_some()
}

/// Draws the boxes over a client's frame: all of them for a terminal, for a
/// native client those of the workspace's window it is sent as cells.
pub fn draw_over(c: &mut crate::mux::server::Client, frame: &mut Frame, beside: Option<Rect>) {
    if c.native.is_none() {
        c.overlays.draw(frame, beside);
        return;
    }
    let look = *c.overlays.look();
    let layers = c.overlays.of_mut(Window::Main);
    if layers.iter().all(|l| l.overlay.lets_through()) {
        draw_layers(
            layers.iter_mut().filter(|l| !is_told(l)),
            look,
            frame,
            beside,
        );
        return;
    }
    draw_layers(
        layers.iter_mut().filter(|l| !is_told(l)),
        look,
        frame,
        beside,
    );
    frame.cursor = layers
        .last()
        .filter(|l| !is_told(l))
        .and_then(|l| l.overlay.cursor());
}

/// The part of a buffer anything is drawn in.
fn drawn_in(buf: &Buffer) -> Option<Rect> {
    let blank = ratatui::buffer::Cell::default();
    let mut found: Option<Rect> = None;
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            if buf[(x, y)] != blank {
                let at = Rect::new(x, y, 1, 1);
                found = Some(found.map_or(at, |f| f.union(at)));
            }
        }
    }
    found
}

impl Server {
    pub(crate) fn is_native(&self, id: ClientId) -> bool {
        self.clients.get(&id).is_some_and(|c| c.native.is_some())
    }

    /// Sends a client its boxes and its mission control where they changed;
    /// gives the keys of the pictures they show.
    pub(super) fn draw_boxes(&mut self, id: ClientId) -> Vec<u64> {
        let mut keys = Vec::new();
        self.draw_mission(id, &mut keys);
        let graphics = self.clients.get(&id).and_then(|c| self.graphics_of(c));
        let Some(c) = self.clients.get_mut(&id) else {
            return keys;
        };
        let front = c.overlays.front();
        let look = *c.overlays.look();
        let size = Rect::new(0, 0, c.cols, c.rows);
        let mut held: Vec<(Shown, Held)> = Vec::new();
        let mut over: Vec<Rect> = Vec::new();
        let mut over_has_keys = false;
        for window in [Window::Main, Window::Mission] {
            for layer in c.overlays.of_mut(window) {
                let is_mission = layer.overlay.kind() == "mission";
                if is_mission {
                    continue;
                }
                if layer.overlay.as_any().is::<crate::ui::Message>() {
                    // Whether it is taller than the screen, so its keys
                    // scroll it, is known once it is drawn.
                    layer.overlay.draw(&mut Buffer::empty(size), &look);
                }
                let what = if let Some(said) = layer.overlay.described() {
                    Held::Said(What::Described(said))
                } else if let Some(p) = layer.overlay.as_any_mut().downcast_mut::<Pictures>() {
                    let Some(panel) = p.panel() else {
                        continue;
                    };
                    Held::Panel(panel)
                } else if window == Window::Main {
                    // On the screen, over the boxes under it.
                    let outer = layer.overlay.drawn().map(|d| d.outer);
                    over.extend(outer.or_else(|| {
                        let mut alone = Frame::new(size.width, size.height);
                        alone.graphics = graphics;
                        layer.overlay.draw_frame(&mut alone, &look);
                        drawn_in(&alone.buf)
                    }));
                    if !layer.overlay.lets_through() {
                        over_has_keys = true;
                        held.retain(|(_, h)| matches!(h, Held::Panel(_)));
                    }
                    continue;
                } else {
                    let mut frame = Frame::new(COLS, ROWS);
                    frame.graphics = graphics;
                    layer.overlay.draw_frame(&mut frame, &look);
                    frame.cursor = layer.overlay.cursor();
                    let outer = layer.overlay.drawn().map(|d| d.outer);
                    let Some(area) = outer.or_else(|| drawn_in(&frame.buf)) else {
                        continue;
                    };
                    Held::Drawn(Box::new(frame), area)
                };
                let shown = Shown {
                    id: layer.id,
                    window,
                    near: layer.near,
                    about: layer.about.clone(),
                    what: What::Looks(Looks::default()),
                };
                held.push((shown, what));
            }
        }
        let mut cut = HashMap::new();
        let mut shown = Vec::new();
        for (mut one, what) in held {
            one.what = match what {
                Held::Said(what) => what,
                Held::Drawn(frame, area) => {
                    cut.insert(one.id, (area.x, area.y));
                    What::Cells(self.cells_of(id, *frame, area, &mut keys))
                }
                Held::Panel(panel) => {
                    let mut items = Vec::new();
                    for item in panel.items {
                        let (width, height) = item.img.dimensions();
                        let key = match &item.pdf {
                            Some(bytes) => self.send_pdf(id, bytes, item.key),
                            None => self.send_picture(id, item.key, &item.img, false),
                        };
                        keys.push(key);
                        items.push(Look {
                            title: item.title,
                            key,
                            pdf: item.pdf.is_some(),
                            width,
                            height,
                        });
                    }
                    What::Looks(Looks {
                        x: panel.area.x,
                        y: panel.area.y,
                        cols: panel.area.width,
                        rows: panel.area.height,
                        title: panel.title,
                        tab: panel.tab,
                        items,
                        chosen: panel.chosen.filter(|_| !over_has_keys),
                        first: panel.first,
                        under: over
                            .iter()
                            .filter(|r| r.intersects(panel.area))
                            .map(|r| [r.x, r.y, r.width, r.height])
                            .collect(),
                    })
                }
            };
            shown.push(one);
        }
        let boxes = Boxes { front, shown };
        if let Some(c) = self.clients.get_mut(&id)
            && let Some(n) = &mut c.native
        {
            n.boxes.cut = cut;
            if n.boxes.boxes.as_ref() != Some(&boxes) {
                n.boxes.boxes = Some(boxes.clone());
                let _ = c.tx.send(ServerMsg::Native(ToNative::Boxes(boxes)));
            }
        }
        keys
    }

    /// A box drawn alone, as its own cells and pictures.
    fn cells_of(
        &mut self,
        id: ClientId,
        mut frame: Frame,
        area: Rect,
        keys: &mut Vec<u64>,
    ) -> Cells {
        let mut pictures = self.native_pictures(id, &mut frame, &Default::default());
        pictures.retain(|p| area.contains((p.x, p.y).into()));
        for p in &mut pictures {
            (p.x, p.y) = (p.x - area.x, p.y - area.y);
        }
        keys.extend(pictures.iter().map(|p| p.key));
        let mut own = Buffer::empty(Rect::new(0, 0, area.width, area.height));
        for y in 0..area.height {
            for x in 0..area.width {
                if let Some(cell) = frame.buf.cell((area.x + x, area.y + y)) {
                    own[(x, y)] = cell.clone();
                }
            }
        }
        let cursor = cursor_of(&frame).filter(|c| area.contains((c.x, c.y).into()));
        Cells {
            cols: area.width,
            rows: area.height,
            lines: rows_of(&own, &Links::default(), None, 0),
            cursor: cursor.map(|c| super::wire::Cursor {
                x: c.x - area.x,
                y: c.y - area.y,
                ..c
            }),
            pictures,
        }
    }

    /// Draws mission control off the screen and sends what it shows.
    fn draw_mission(&mut self, id: ClientId, keys: &mut Vec<u64>) {
        let graphics = self.clients.get(&id).and_then(|c| self.graphics_of(c));
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        let look = *c.overlays.look();
        let mut frame = Frame::new(COLS, ROWS);
        frame.graphics = graphics;
        let layers = c.overlays.of_mut(Window::Mission).iter_mut();
        let own = layers.filter(|l| l.overlay.kind() == "mission");
        draw_layers(own, look, &mut frame, None);
        let mut diagrams: Vec<(u64, Arc<image::RgbaImage>)> = Vec::new();
        let said = c.overlays.find::<crate::mission::Mission>().map(|m| {
            let said = described::mission(m, &frame.buf);
            let placed = described::diagrams(&said).map(|d| d.key);
            let ready: Vec<u64> = placed.collect();
            let held = m.snap.diagrams.values();
            diagrams.extend(
                held.filter(|d| ready.contains(&d.content))
                    .map(|d| (d.content, d.image.clone())),
            );
            Box::new(said)
        });
        let mut sent = HashMap::new();
        for (content, image) in diagrams {
            let key = self.send_picture(id, content, &image, false);
            keys.push(key);
            sent.insert(content, key);
        }
        let said = said.map(|mut said| {
            described::name_diagrams(&mut said, &sent);
            said
        });
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        if let Some(n) = &mut c.native
            && n.boxes.mission.as_ref() != Some(&said)
        {
            n.boxes.mission = Some(said.clone());
            let _ = c.tx.send(ServerMsg::Native(ToNative::Mission(said)));
        }
    }

    /// The client's keys go to this window from now on.
    pub(super) fn native_front(&mut self, id: ClientId, window: Window) {
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        if c.overlays.front() == window
            || (window == Window::Mission && !c.overlays.mission_apart())
        {
            return;
        }
        c.overlays.bring(window);
        c.dirty = true;
        self.mission_changed();
    }

    /// The mouse in the workspace's window, which is its own whichever
    /// window has the keys; a press gives it them.
    pub(super) fn native_mouse(&mut self, id: ClientId, mouse: Mouse) {
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        let before = c.overlays.front();
        c.overlays.bring(Window::Main);
        let input = Input::Mouse(mouse);
        let raw = super::raw_of(&input);
        self.take_input(id, vec![Parsed { input, raw }]);
        if !gives_keys(mouse) {
            self.keys_back(id, before);
        }
    }

    /// Leaves the keys with the window that had them, after what the mouse
    /// did in the other without a click.
    fn keys_back(&mut self, id: ClientId, before: Window) {
        if let Some(c) = self.clients.get_mut(&id)
            && c.overlays.mission_apart()
        {
            c.overlays.bring(before);
        }
    }

    /// The window of a box still up, brought to the front with the box on
    /// top there; none for one since closed or with another box over it. The
    /// window that had the keys until then.
    fn box_on_top(&mut self, id: ClientId, on: u64) -> Option<Window> {
        // In use, as by a key.
        self.take_input(id, Vec::new());
        let c = self.clients.get_mut(&id)?;
        let window = [Window::Main, Window::Mission]
            .into_iter()
            .find(|w| c.overlays.of(*w).last().is_some_and(|l| l.id == on))?;
        let before = c.overlays.front();
        c.overlays.bring(window);
        Some(before)
    }

    /// What the mouse did to a box the client draws.
    pub(super) fn native_act(&mut self, id: ClientId, on: u64, act: Act) {
        let is_cells = |n: &super::Native| n.boxes.cut.contains_key(&on);
        let of = self.clients.get(&id).and_then(|c| c.native.as_ref());
        // One drawn in cells says itself what a click outside it does.
        if act == Act::Close && of.is_some_and(is_cells) {
            let outside = Mouse {
                kind: MouseKind::Press,
                button: MouseButton::Left,
                col: u16::MAX,
                row: u16::MAX,
                mods: Mods::NONE,
            };
            return self.native_over(id, on, outside);
        }
        let Some(before) = self.box_on_top(id, on) else {
            return;
        };
        // Pictures beside the pane, which leave the keys where they were
        // until one is chosen.
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        c.dirty = true;
        let let_through = c.overlays.lets_through();
        // A row pointed at, or words scrolled; a picture is clicked.
        let is_click = let_through || !matches!(act, Act::Go(_));
        let top = c.overlays.layers.last_mut();
        let step = top.map(|l| l.overlay.act(act));
        self.forget_coming(id);
        match step {
            Some(Step::Close(outcome)) => self.finish_top(id, outcome),
            Some(Step::Pass) => self.finish_top(id, Outcome::Dismissed),
            Some(Step::Redraw) => self.pictures_acted(id, let_through),
            _ => {}
        }
        if !is_click {
            self.keys_back(id, before);
        }
        self.mission_changed();
    }

    /// The mouse over a box shown as cells over mission control.
    pub(super) fn native_over(&mut self, id: ClientId, on: u64, mouse: Mouse) {
        let cut = self
            .clients
            .get(&id)
            .and_then(|c| c.native.as_ref()?.boxes.cut.get(&on).copied());
        let Some((x, y)) = cut else {
            return;
        };
        let Some(before) = self.box_on_top(id, on) else {
            return;
        };
        let input = Input::Mouse(Mouse {
            col: mouse.col.saturating_add(x),
            row: mouse.row.saturating_add(y),
            ..mouse
        });
        let raw = super::raw_of(&input);
        self.overlay_input(id, Parsed { input, raw });
        if !gives_keys(mouse) {
            self.keys_back(id, before);
        }
        self.mission_changed();
    }
}

/// Whether what the mouse did in a window gives it the keys, as a click does
/// and a wheel or a move doesn't.
fn gives_keys(mouse: Mouse) -> bool {
    mouse.kind == MouseKind::Press && !mouse.button.is_wheel()
}
