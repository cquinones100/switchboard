//! A picture shown full size over the pane that asked for it (`switchboard
//! picture <file>`, from the notes app's Enter on a picture), in place of
//! Quick Look: Images' picture atom (src/ui/images.rs) as large as the pane,
//! less a row of key hints under it, reaching the terminal as any atom
//! does (src/mux/graphics.rs): sent inline by kitty's protocol, or drawn
//! as sixel over its cells with Settings' "Image protocol" on sixel.
//!
//! It belongs to its pane, not the screen: while the pane has the focus,
//! Esc, q, Enter or a click on it go back and every other key the pane would have had is
//! kept from it, the workspace's own keys (moving between panes, switching
//! tabs, M-p) still acting; once another pane has the focus, the keys and
//! the mouse are that pane's, the picture staying up over its own pane,
//! greyed as any pane without the keys, and a click on it gives its pane
//! the focus back (`Server::overlay_input`).
//!
//! The server keeps `area` on the pane's place on each draw
//! (`Server::pictures_before_draw`), so a resize or a split moves it with
//! the pane, and closes it when the pane goes or leaves the screen. The
//! picture is decoded and made no larger than `LARGEST` off the server's
//! task, and its key made once, so a draw neither reads, hashes nor copies
//! its pixels.

use std::path::Path;
use std::sync::Arc;

use image::{ImageDecoder, RgbaImage};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};

use super::draw;
use super::pointer::Pointer;
use super::{Look, Outcome, Overlay, Step};
use super::{images, kit};
use crate::mux::PaneId;
use crate::mux::compose::Frame;
use crate::mux::input::{Key, KeyCode, Mouse, MouseButton, MouseKind};
use crate::mux::server::{ClientId, Server};

/// The widest or tallest a picture is kept, in pixels: more than a pane
/// on a large screen draws, so nothing shows softer, and little enough that
/// rastering it at a new size stays quick.
pub const LARGEST: u32 = 3200;
/// The largest file read as a picture.
pub const LARGEST_FILE: u64 = 64 * 1024 * 1024;
/// The most memory a picture may take once decoded, checked before any is
/// taken, since a small file can say it is enormous.
pub const LARGEST_DECODED: u64 = 512 * 1024 * 1024;

/// A picture file decoded, no larger than `LARGEST` either way.
pub fn decode(file: &Path) -> Result<RgbaImage, String> {
    let size = std::fs::metadata(file)
        .map_err(|e| format!("Couldn't read {}: {e:#}", file.display()))?
        .len();
    if size > LARGEST_FILE {
        return Err(format!("{} is too large to show", file.display()));
    }
    let unreadable = |_| format!("{} isn't a picture this can show", file.display());
    let mut decoder = image::ImageReader::open(file)
        .and_then(|r| r.with_guessed_format())
        .map_err(|e| format!("Couldn't read {}: {e:#}", file.display()))?
        .into_decoder()
        .map_err(unreadable)?;
    // A photo stored on its side is turned as its EXIF says, as Quick Look
    // turns it.
    if decoder.total_bytes() > LARGEST_DECODED {
        return Err(format!("{} is too large to show", file.display()));
    }
    let orientation = decoder.orientation().ok();
    let mut img = image::DynamicImage::from_decoder(decoder).map_err(unreadable)?;
    if let Some(o) = orientation {
        img.apply_orientation(o);
    }
    let img = if img.width() > LARGEST || img.height() > LARGEST {
        img.resize(LARGEST, LARGEST, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    Ok(img.to_rgba8())
}

pub struct Picture {
    pub pane: PaneId,
    /// The pane's place on the screen, as the server last found it.
    pub area: Option<Rect>,
    /// Whether its pane has the focus, as the server last found it: then
    /// the picture takes the pane's keys.
    pub focused: bool,
    /// A click on it while another pane had the focus, for the server to
    /// give its pane the focus back (`Server::picture_focus_asked`).
    asked_focus: bool,
    /// A press on it, whose drag and release are its too (a drag begun
    /// elsewhere goes on to the workspace across it): `Some(true)` for a
    /// left press while its pane had the focus, whose release over it
    /// closes it, as Esc does.
    pressed: Option<bool>,
    title: String,
    img: Arc<RgbaImage>,
    key: u64,
}

impl Picture {
    pub fn new(pane: PaneId, title: &str, img: RgbaImage) -> Picture {
        Picture {
            pane,
            area: None,
            focused: true,
            asked_focus: false,
            pressed: None,
            title: title.to_string(),
            key: images::picture_key(&img),
            img: Arc::new(img),
        }
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// Whether a click asked for its pane to have the focus, the ask taken.
    pub fn take_asked_focus(&mut self) -> bool {
        std::mem::take(&mut self.asked_focus)
    }

    fn inside(&self, col: u16, row: u16) -> bool {
        self.area
            .is_some_and(|a| col >= a.x && col < a.right() && row >= a.y && row < a.bottom())
    }
}

fn is_wheel(button: MouseButton) -> bool {
    matches!(
        button,
        MouseButton::WheelUp
            | MouseButton::WheelDown
            | MouseButton::WheelLeft
            | MouseButton::WheelRight
    )
}

/// The row of key hints under the picture: its name, then the key in the
/// accent color and what it does dim; while another pane has the keys, that
/// a click gives them back.
fn hints(title: &str, focused: bool, look: &Look) -> Line<'static> {
    let mut spans = vec![
        Span::styled(format!(" {title}"), look.text()),
        Span::raw("  "),
    ];
    let hint = if focused {
        ("Esc", "back")
    } else {
        ("Click", "its keys")
    };
    spans.extend(kit::hints(&[hint], &look.theme));
    Line::from(spans)
}

impl Overlay for Picture {
    fn kind(&self) -> &'static str {
        "picture"
    }

    fn draw(&mut self, _buf: &mut Buffer, _look: &Look) {}

    fn draw_frame(&mut self, canvas: &mut dyn crate::ui::Canvas, look: &Look) {
        let Some(frame) = Frame::of(canvas) else {
            return;
        };
        let Some(area) = self.area.map(|a| a.intersection(frame.buf.area)) else {
            return;
        };
        if area.height < 2 || area.width == 0 {
            return;
        }
        for y in area.top()..area.bottom() {
            for x in area.left()..area.right() {
                frame.buf[(x, y)].reset();
            }
        }
        frame.links.clear_area(area);
        let shown = Rect {
            height: area.height - 1,
            ..area
        };
        if frame.graphics.is_some() {
            images::picture_shared(
                frame,
                &format!("picture:{}", self.pane),
                shown,
                &self.title,
                &self.img,
                self.key,
            );
        } else {
            let say = Line::from(Span::styled(
                format!(" {}: this terminal doesn't draw pictures", self.title),
                look.dim(),
            ));
            draw::put_line(&mut frame.buf, area.x, area.y, area.width, &say);
        }
        draw::put_line(
            &mut frame.buf,
            area.x,
            area.bottom() - 1,
            area.width,
            &hints(&self.title, self.focused, look),
        );
        if !self.focused {
            kit::unfocused(&mut frame.buf, area, &look.theme);
        }
    }

    /// With its pane's focus, Esc, q and Enter close it and the rest go
    /// on to the workspace's bindings alone (`Server::key`'s `held`),
    /// never to the pane under it; without it, every key is the pane's
    /// that has the focus.
    fn key(&mut self, key: Key, _look: &Look) -> Step {
        if !self.focused {
            return Step::Through;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => Step::Close(Outcome::Dismissed),
            _ => Step::Through,
        }
    }

    /// Its pane keeps its focus and its cursor but while the picture has
    /// the keys.
    fn lets_through(&self) -> bool {
        !self.focused
    }

    /// A paste goes nowhere while the picture has the keys, rather than
    /// into the pane under it.
    fn paste(&mut self, _text: &str, _look: &Look) -> Step {
        if self.focused {
            return Step::Same;
        }
        Step::Through
    }

    /// A press over it, its drag and its release, and the wheel and the
    /// pointer moving over it, never reach the pane under it: a click on it
    /// gives that pane the focus back, or, while the pane has it, closes
    /// the picture, as Esc does; the rest is the workspace's, a click on
    /// another pane giving that one the focus, and a drag begun there (a
    /// selection, an edge) going on across the picture to its release.
    fn mouse(&mut self, mouse: Mouse, _look: &Look) -> Step {
        let inside = self.inside(mouse.col, mouse.row);
        match mouse.kind {
            MouseKind::Press if inside && is_wheel(mouse.button) => Step::Same,
            MouseKind::Press if inside => {
                let left = mouse.button == MouseButton::Left;
                self.pressed = Some(left && self.focused);
                if !self.focused {
                    self.asked_focus = true;
                    return Step::Redraw;
                }
                Step::Same
            }
            MouseKind::Press => {
                self.pressed = None;
                Step::Through
            }
            MouseKind::Release if self.pressed.is_some() => {
                if self.pressed.take() == Some(true) && inside {
                    return Step::Close(Outcome::Dismissed);
                }
                Step::Same
            }
            MouseKind::Drag if self.pressed.is_some() => Step::Same,
            MouseKind::Move if inside => Step::Same,
            _ => Step::Through,
        }
    }

    /// The hand over it, which a click gives the focus or closes, and
    /// whatever is under the mouse anywhere else.
    fn pointer(&self, col: u16, row: u16, _look: &Look) -> Option<Pointer> {
        self.inside(col, row).then_some(Pointer::Hand)
    }
}

impl Server {
    /// Keeps each picture shown full size on its pane's place before a
    /// client is drawn, and closes one whose pane has gone or isn't on the
    /// screen any more.
    pub fn pictures_before_draw(&mut self, id: ClientId) {
        let Some(c) = self.clients.get(&id) else {
            return;
        };
        let panes: Vec<PaneId> = c
            .overlays
            .main()
            .iter()
            .filter_map(|l| l.overlay.as_ref().as_any().downcast_ref::<Picture>())
            .map(|p| p.pane)
            .collect();
        if panes.is_empty() {
            return;
        }
        let places: Vec<Option<Rect>> = panes.iter().map(|p| self.pane_rect(id, *p)).collect();
        if places.iter().any(Option::is_none) {
            self.close_overlays(id, "picture");
            return;
        }
        let c = self.clients.get_mut(&id).expect("checked above");
        let shown = c
            .overlays
            .of_mut(crate::ui::windows::Window::Main)
            .iter_mut()
            .filter_map(|l| l.overlay.as_mut().as_any_mut().downcast_mut::<Picture>());
        for (p, place) in shown.zip(places) {
            p.area = place;
        }
        self.pictures_focus(id);
    }

    /// Gives each picture shown full size the keys while its pane has the
    /// focus, and lets them through to the pane that has it otherwise (the
    /// sidebar's or the coordinator's taking them too).
    pub(super) fn pictures_focus(&mut self, id: ClientId) {
        let Some(c) = self.clients.get(&id) else {
            return;
        };
        if c.overlays.find::<Picture>().is_none() {
            return;
        }
        #[cfg(feature = "coordinator")]
        let coordinator_has_keys = self.part::<crate::coordinator::Coordinator>().focused(id);
        #[cfg(not(feature = "coordinator"))]
        let coordinator_has_keys = false;
        let keys_elsewhere = coordinator_has_keys || self.sidebar_focused(&c.session);
        let current = self.current_pane(id).filter(|_| !keys_elsewhere);
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        let mut changed = false;
        for layer in c.overlays.of_mut(crate::ui::windows::Window::Main) {
            if let Some(p) = layer.overlay.as_any_mut().downcast_mut::<Picture>() {
                let focused = current == Some(p.pane);
                changed |= p.focused != focused;
                p.focused = focused;
            }
        }
        if changed {
            c.dirty = true;
        }
    }

    /// A click on a picture shown full size while another pane had the
    /// focus gives its pane the focus back. Whether one asked.
    pub(super) fn picture_focus_asked(&mut self, client: ClientId) -> bool {
        let Some(pane) = self
            .clients
            .get_mut(&client)
            .and_then(|c| c.overlays.layers.last_mut())
            .and_then(|l| l.overlay.as_any_mut().downcast_mut::<Picture>())
            .and_then(|p| p.take_asked_focus().then_some(p.pane))
        else {
            return false;
        };
        self.focus_pane(pane);
        self.pictures_took_keys(client);
        self.pictures_focus(client);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::input::Mods;

    fn picture() -> Picture {
        Picture::new(PaneId(3), "shot.png", RgbaImage::new(40, 20))
    }

    #[test]
    fn it_fills_the_pane_with_the_picture_and_its_keys_under_it() {
        let mut p = picture();
        p.area = Some(Rect::new(10, 2, 30, 12));
        let mut frame = Frame::new(60, 20);
        frame.graphics = Some(crate::mux::graphics::Graphics::kitty((8, 16)));
        p.draw_frame(&mut frame, &Look::default());
        assert_eq!(frame.images.len(), 1, "one image");
        let placed = &frame.images[0];
        assert_eq!(
            (placed.cols, placed.rows),
            (30, 11),
            "the pane less the hints row"
        );
        let hints: String = (10..40)
            .map(|x| frame.buf[(x, 13)].symbol().to_string())
            .collect();
        assert!(hints.contains("shot.png  Esc back"), "{hints}");
        assert_eq!(frame.buf[(9, 5)].symbol(), " ", "nothing left of the pane");
    }

    #[test]
    fn without_graphics_it_says_so_rather_than_drawing() {
        let mut p = picture();
        p.area = Some(Rect::new(0, 0, 60, 10));
        let mut frame = Frame::new(60, 10);
        p.draw_frame(&mut frame, &Look::default());
        assert!(frame.images.is_empty());
        let top: String = (0..60)
            .map(|x| frame.buf[(x, 0)].symbol().to_string())
            .collect();
        assert!(top.contains("doesn't draw pictures"), "{top}");
    }

    #[test]
    fn esc_goes_back_and_other_keys_stay_with_it() {
        let mut p = picture();
        let look = Look::default();
        assert_eq!(
            p.key(Key::new(KeyCode::Esc, Mods::NONE), &look),
            Step::Close(Outcome::Dismissed)
        );
        assert_eq!(
            p.key(Key::new(KeyCode::Char('j'), Mods::NONE), &look),
            Step::Through,
            "on to the workspace's bindings alone"
        );
        assert!(!p.lets_through(), "held from the pane");
    }

    #[test]
    fn without_its_pane_s_focus_it_lets_everything_through_but_a_click_on_it() {
        let mut p = picture();
        p.area = Some(Rect::new(10, 2, 30, 12));
        p.focused = false;
        let look = Look::default();
        assert!(p.lets_through());
        assert_eq!(
            p.key(Key::new(KeyCode::Esc, Mods::NONE), &look),
            Step::Through,
            "Esc is the other pane's"
        );
        assert_eq!(p.paste("typed", &look), Step::Through);
        let click = |col, kind| Mouse {
            kind,
            button: MouseButton::Left,
            col,
            row: 5,
            mods: Mods::NONE,
        };
        assert_eq!(p.mouse(click(2, MouseKind::Press), &look), Step::Through);
        assert!(!p.take_asked_focus());
        assert_eq!(p.mouse(click(12, MouseKind::Press), &look), Step::Redraw);
        assert!(p.take_asked_focus(), "its pane asked for");
        assert!(!p.take_asked_focus(), "once");
        assert_eq!(
            p.mouse(click(12, MouseKind::Release), &look),
            Step::Same,
            "never the view's under it, nor closing it"
        );
        // With its pane's focus, a click on it closes it, as Esc does.
        p.focused = true;
        assert_eq!(p.mouse(click(12, MouseKind::Press), &look), Step::Same);
        assert_eq!(
            p.mouse(click(12, MouseKind::Release), &look),
            Step::Close(Outcome::Dismissed)
        );
        p.focused = false;
        assert_eq!(p.pointer(12, 5, &look), Some(Pointer::Hand));
        assert_eq!(p.pointer(2, 5, &look), None, "the pane's own there");
        // A drag begun on another pane goes on across it to its release.
        assert_eq!(p.mouse(click(2, MouseKind::Press), &look), Step::Through);
        assert_eq!(p.mouse(click(12, MouseKind::Drag), &look), Step::Through);
        assert_eq!(p.mouse(click(12, MouseKind::Release), &look), Step::Through);
    }

    #[test]
    fn without_its_pane_s_focus_it_is_greyed() {
        let mut p = picture();
        p.area = Some(Rect::new(0, 0, 40, 6));
        let mut frame = Frame::new(40, 6);
        p.draw_frame(&mut frame, &Look::default());
        let focused_bg = frame.buf[(0, 5)].bg;
        p.focused = false;
        let mut frame = Frame::new(40, 6);
        p.draw_frame(&mut frame, &Look::default());
        assert_ne!(frame.buf[(0, 5)].bg, focused_bg, "the pane's grey");
    }

    #[test]
    fn a_picture_is_decoded_no_larger_than_the_largest_kept() {
        let dir = std::env::temp_dir().join(format!(
            "sb-picture-{}-{}",
            std::process::id(),
            crate::util::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("wide.png");
        RgbaImage::new(LARGEST * 2, 10).save(&file).unwrap();
        let img = decode(&file).unwrap();
        assert_eq!(img.width(), LARGEST);
        let text = dir.join("note.md");
        std::fs::write(&text, "# not a picture").unwrap();
        assert!(decode(&text).is_err());
        // A small file saying it is far larger than any screen.
        let huge = dir.join("huge.bmp");
        let mut bmp = b"BM".to_vec();
        bmp.extend(70u32.to_le_bytes());
        bmp.extend([0; 4]);
        bmp.extend(54u32.to_le_bytes());
        bmp.extend(40u32.to_le_bytes());
        bmp.extend(60000i32.to_le_bytes());
        bmp.extend(60000i32.to_le_bytes());
        bmp.extend(1u16.to_le_bytes());
        bmp.extend(24u16.to_le_bytes());
        bmp.extend([0; 24]);
        std::fs::write(&huge, bmp).unwrap();
        assert!(
            decode(&huge).unwrap_err().contains("too large"),
            "refused before taking the memory"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
