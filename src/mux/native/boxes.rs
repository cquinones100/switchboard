//! The boxes over the workspace and mission control, for a native client
//! (src/mux/native/mod.rs): what each holds rather than its cells, so the
//! client draws a menu, a question or a list natively and shows mission
//! control in a window of its own (src/ui/windows.rs), while the server goes
//! on deciding what they hold and what a key or a choice does.
//!
//! A box that says what it holds (`Overlay::described`) is sent so, and so
//! are the pictures and PDFs beside a pane (`ui::pictures`). Any other is
//! drawn alone as cells (`Cells`), over mission control at mission control's
//! size, over the workspace at the size the client gives as its own, and cut
//! from where it stands (`Told::cut`), which its mouse is put back to. The
//! coordinator, which is no box of the overlays', is sent as one of those,
//! with its place beside the panes, as a picture shown full size is with the
//! pane it is over (`Seat`), the panes around them there to be used.
//!
//! Mission control is still drawn, off the screen, at one size (`COLS` by
//! `ROWS`) whatever the window's: moving through it, paging and the pane
//! beside go by where its parts were drawn (src/mission/described.rs).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::wire::{Boxes, Cells, Looks, Mission, Seat, Shot, Shown, ToNative, What, Window};
use super::{cursor_of, rows_of};
use crate::mission::described;
use crate::mux::compose::{Frame, Links};
use crate::mux::input::{Input, Mods, Mouse, MouseButton, MouseKind, Parsed};
use crate::mux::proto::ServerMsg;
use crate::mux::server::{ClientId, Server};
use crate::mux::{PaneId, TabId};
use crate::ui::picture::Picture;
use crate::ui::pictures::Pictures;
use crate::ui::{Outcome, Step, draw_layers};
use switchboard_ui::describe::Act;

/// The cells mission control is drawn into for a native client: wide enough
/// for three cards side by side with a pane beside.
pub const COLS: u16 = 180;
pub const ROWS: u16 = 60;

/// The coordinator's id among the boxes, which an overlay's never is.
#[cfg(feature = "coordinator")]
const COORDINATOR: u64 = 0;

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
    /// With its place among the panes, and whether it passes keys on.
    Drawn(Box<Frame>, Rect, Option<Seat>, bool),
    /// The pictures of a tab, asked for from a pane of it that holds them.
    Panel(crate::ui::pictures::Panel, TabId, Option<PaneId>),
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

    /// The repository a client shows a session's tabs filtered to: a native
    /// one's own, else the session's sidebar's.
    pub(crate) fn repo_shown(&self, client: Option<ClientId>, session: &str) -> Option<&Path> {
        let native = client
            .and_then(|id| self.clients.get(&id))
            .and_then(|c| c.native.as_ref());
        match native {
            Some(native) => native.repositories.get(session).map(PathBuf::as_path),
            None => self.sidebar_repo(session),
        }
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
        let mut held: Vec<(u64, Window, Option<String>, Held)> = Vec::new();
        #[cfg(feature = "coordinator")]
        if let Some((frame, area)) = self.coordinator_box(id) {
            let coordinator = self.part::<crate::coordinator::Coordinator>();
            let seat = Seat {
                pane: None,
                has_keys: coordinator.focused(id),
            };
            let drawn = Held::Drawn(Box::new(frame), area, Some(seat), false);
            held.push((COORDINATOR, Window::Main, None, drawn));
        }
        let Some(c) = self.clients.get_mut(&id) else {
            return keys;
        };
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
                    let (tab, over) = (p.tab, p.over);
                    let Some(panel) = p.panel() else {
                        continue;
                    };
                    Held::Panel(panel, tab, over)
                } else {
                    // The pictures under it have no keys to take.
                    if !layer.overlay.lets_through() {
                        for (.., what) in held.iter_mut().filter(|h| h.1 == window) {
                            if let Held::Panel(panel, ..) = what {
                                panel.chosen = None;
                            }
                        }
                    }
                    let (cols, rows) = match window {
                        Window::Main => (size.width, size.height),
                        Window::Mission => (COLS, ROWS),
                    };
                    let mut frame = Frame::new(cols.max(1), rows.max(1));
                    frame.graphics = graphics;
                    layer.overlay.draw_frame(&mut frame, &look);
                    frame.cursor = layer.overlay.cursor();
                    let outer = layer.overlay.drawn().map(|d| d.outer);
                    let Some(area) = outer.or_else(|| drawn_in(&frame.buf)) else {
                        continue;
                    };
                    let picture = layer.overlay.as_any().downcast_ref::<Picture>();
                    let seat = picture.map(|p| Seat {
                        pane: Some(p.pane),
                        has_keys: p.focused,
                    });
                    let passes = layer.overlay.lets_through() || layer.overlay.kind() == "tip";
                    Held::Drawn(Box::new(frame), area, seat, passes)
                };
                held.push((layer.id, window, layer.about.clone(), what));
            }
        }
        let mut cut = HashMap::new();
        let mut shown = Vec::new();
        for (box_id, window, about, what) in held {
            let what = match what {
                Held::Said(what) => what,
                Held::Drawn(frame, area, seat, passes_keys) => {
                    cut.insert(box_id, (area.x, area.y));
                    What::Cells(Cells {
                        seat,
                        passes_keys,
                        ..self.cells_of(id, *frame, area, &mut keys)
                    })
                }
                Held::Panel(panel, tab, over) => {
                    let Some((pane, over)) = self.looks_go(tab, over) else {
                        continue;
                    };
                    let mut items = Vec::new();
                    for item in panel.items {
                        let (width, height) = item.img.dimensions();
                        let key = match &item.pdf {
                            Some(bytes) => self.send_pdf(id, bytes, item.key),
                            None => self.send_picture(id, item.key, &item.img, false),
                        };
                        keys.push(key);
                        items.push(Shot {
                            title: item.title,
                            key,
                            pdf: item.pdf.is_some(),
                            width,
                            height,
                        });
                    }
                    What::Looks(Looks {
                        pane,
                        over,
                        title: panel.title,
                        tab: panel.tab,
                        items,
                        chosen: panel.chosen,
                        first: panel.first,
                    })
                }
            };
            shown.push(Shown {
                id: box_id,
                window,
                about,
                what,
            });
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

    /// The pane a tab's pictures go beside in the app, or over (a tool, which
    /// holds them itself): its Claude's, else the one in front there.
    fn looks_go(&self, tab: TabId, over: Option<PaneId>) -> Option<(PaneId, bool)> {
        let t = self.tabs.get(&tab)?;
        let panes = self.tab_panes(tab);
        if let Some(tool) = over.filter(|p| panes.contains(p)) {
            return Some((tool, true));
        }
        let claude = panes.into_iter().find(|p| self.runs_claude(*p));
        Some((claude.unwrap_or(t.active), false))
    }

    /// The coordinator, while the client shows it, drawn alone.
    #[cfg(feature = "coordinator")]
    fn coordinator_box(&self, id: ClientId) -> Option<(Frame, Rect)> {
        let c = self.clients.get(&id)?;
        let mut frame = Frame::new(c.cols.max(1), c.rows.max(1));
        let coordinator = self.part::<crate::coordinator::Coordinator>();
        coordinator.draw(self, &mut frame, id);
        let area = drawn_in(&frame.buf)?;
        Some((frame, area))
    }

    /// A box drawn alone, as its own cells and pictures.
    fn cells_of(
        &mut self,
        id: ClientId,
        mut frame: Frame,
        area: Rect,
        keys: &mut Vec<u64>,
    ) -> Cells {
        let mut pictures = self.native_pictures(id, &mut frame);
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
            seat: None,
            passes_keys: false,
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

    /// The mouse over a box shown as cells.
    pub(super) fn native_over(&mut self, id: ClientId, on: u64, mouse: Mouse) {
        let cut = self
            .clients
            .get(&id)
            .and_then(|c| c.native.as_ref()?.boxes.cut.get(&on).copied());
        let Some((x, y)) = cut else {
            return;
        };
        #[cfg(feature = "coordinator")]
        if on == COORDINATOR {
            let mouse = Mouse {
                col: mouse.col.saturating_add(x),
                row: mouse.row.saturating_add(y),
                ..mouse
            };
            self.take_input(id, Vec::new());
            if gives_keys(mouse) {
                self.native_front(id, Window::Main);
            }
            self.with(|c: &mut crate::coordinator::Coordinator, ctx| c.mouse(ctx, id, mouse));
            return;
        }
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
