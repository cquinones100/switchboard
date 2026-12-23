//! How large the browser view draws its page: the screen's scale and the
//! site's zoom.
//!
//! The scale is that of the screen the terminal's window is on, as the
//! terminal's client read it (`platform::screen`) and the server says of
//! the terminal that has the view's tab in front (`ToView::Window`), with
//! that terminal's cell, since each terminal's may differ. Where the screen
//! isn't known (over SSH, on Linux, a client from before it said) it is
//! guessed from the cell's width.
//!
//! A site's zoom is a percentage of it, in Chrome's steps, kept by the
//! site's host in `browser-zoom.json` in the state folder, where no entry
//! is 100%. The page is laid out again at each: scale and zoom together are
//! the device pixels of a CSS pixel, so zooming in gives the page fewer CSS
//! pixels, as a browser does. A view that changes a site's zoom tells the
//! server, which has the other views read theirs again (`ToView::Zoom`).

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::view::{Act, Viewer};
use crate::mux::terminal::Window;

/// The page's size: CSS pixels, device pixels to one (the screen's scale
/// and the site's zoom), and the picture's device pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub css: (u32, u32),
    pub scale: f64,
    pub device: (u32, u32),
}

impl Size {
    /// A point of the page, in CSS pixels, on its picture.
    pub fn at(&self, x: f64, y: f64) -> (f64, f64) {
        (x * self.scale, y * self.scale)
    }
}

/// Chrome's zoom steps, in percent.
const STEPS: [u16; 16] = [
    25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400,
];
/// The last of them.
const MOST: u16 = 500;

/// The step after `zoom`, or the one before; the last stays.
fn step(zoom: u16, larger: bool) -> u16 {
    let mut steps = STEPS.into_iter().chain([MOST]);
    if larger {
        steps.find(|s| *s > zoom).unwrap_or(MOST)
    } else {
        steps.rfind(|s| *s < zoom).unwrap_or(STEPS[0])
    }
}

/// The zoom one of its keys goes to from `zoom`: `C-=` (and `C-+`), `C--`
/// and `C-0`.
fn asked(key: KeyEvent, zoom: u16) -> Option<u16> {
    if key.modifiers - KeyModifiers::SHIFT != KeyModifiers::CONTROL {
        return None;
    }
    match key.code {
        KeyCode::Char('=' | '+') => Some(step(zoom, true)),
        KeyCode::Char('-') => Some(step(zoom, false)),
        KeyCode::Char('0') => Some(100),
        _ => None,
    }
}

fn file() -> PathBuf {
    crate::paths::state_dir().join("browser-zoom.json")
}

/// What is said of a zoom that couldn't be kept, before its file and why.
const NOT_KEPT: &str = "Couldn't keep the site's zoom in";

/// The site an address is of: its host, whatever its scheme and port.
fn site(address: &str) -> Option<String> {
    let url = url::Url::parse(address).ok()?;
    url.host_str().map(str::to_string)
}

fn read(file: &Path) -> BTreeMap<String, u16> {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// The zoom kept for an address's site, 100 where none is.
fn kept(file: &Path, address: &str) -> u16 {
    site(address)
        .and_then(|site| read(file).get(&site).copied())
        .filter(|zoom| (STEPS[0]..=MOST).contains(zoom))
        .unwrap_or(100)
}

/// Keeps the zoom of an address's site, one view at a time, so two that
/// zoom at once both stay.
fn keep(file: &Path, address: &str, zoom: u16) -> io::Result<()> {
    let Some(site) = site(address) else {
        return Ok(());
    };
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let lock = std::fs::File::create(file.with_extension("lock"))?;
    lock.lock()?;
    // One that can't be read is left as it is, not written over.
    let mut zooms: BTreeMap<String, u16> = match std::fs::read_to_string(file) {
        Ok(text) if text.trim().is_empty() => BTreeMap::new(),
        Ok(text) => serde_json::from_str(&text)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
        Err(e) => return Err(e),
    };
    if zoom == 100 {
        zooms.remove(&site);
    } else {
        zooms.insert(site, zoom);
    }
    crate::util::write_atomic(file, serde_json::to_string_pretty(&zooms)?)
}

impl Viewer {
    /// Device pixels to a point of the terminal's screen.
    fn screen(&self) -> f64 {
        match self.window.scale {
            Some(scale) if scale > 0 => f64::from(scale) / 100.0,
            _ if self.cell.0 >= 14 => 2.0,
            _ => 1.0,
        }
    }

    /// The site's zoom, 1 at 100%.
    pub fn zoom(&self) -> f64 {
        f64::from(self.head.zoom) / 100.0
    }

    /// Device pixels to a CSS pixel.
    pub fn scale(&self) -> f64 {
        self.screen() * self.zoom()
    }

    /// The page's size for the pane as it is, its last CSS pixel cut short
    /// rather than the picture's edge left blank.
    pub fn size(&self) -> Size {
        let device = (
            u32::from(self.page_cols()) * u32::from(self.cell.0),
            u32::from(self.page_rows().max(1)) * u32::from(self.cell.1),
        );
        let scale = self.scale();
        let css = |device: u32| ((f64::from(device) / scale - 1e-6).ceil() as u32).max(1);
        Size {
            css: (css(device.0), css(device.1)),
            scale,
            device,
        }
    }

    /// The pane's size, `cell` as its PTY says.
    pub fn resize(&mut self, cols: u16, rows: u16, cell: (u16, u16)) {
        (self.cols, self.rows, self.pty_cell) = (cols, rows, cell);
        self.head.cols = cols;
        self.shown_in(self.window);
    }

    /// The window of the terminal that shows the view, whose cell is taken
    /// over the PTY's, which is the terminal's that said it last. The labels
    /// go when it draws the page another size, being where things were.
    pub fn shown_in(&mut self, window: Window) {
        let was = (self.cell, self.window.scale);
        self.window = window;
        self.cell = window.cell.unwrap_or(self.pty_cell);
        if was != (self.cell, self.window.scale) {
            self.put_hints_away();
        }
    }

    /// One of the zoom's keys, whatever has the keys in the view.
    pub fn zoom_key(&mut self, key: KeyEvent) -> Option<Act> {
        asked(key, self.head.zoom).map(|zoom| self.zoom_to(zoom))
    }

    /// The site's zoom changed by you, to be kept (`keep_zoom`).
    pub fn zoom_to(&mut self, zoom: u16) -> Act {
        if zoom == self.head.zoom {
            return Act::Same;
        }
        self.zoomed = true;
        self.set_zoom(zoom)
    }

    /// The page drawn at `zoom`: the labels go, being where things were.
    fn set_zoom(&mut self, zoom: u16) -> Act {
        self.head.set_zoom(zoom);
        if self.hints.is_some() {
            self.put_hints_away();
            return Act::Repaint;
        }
        Act::Redraw
    }

    /// The zoom kept for the site the page is on.
    pub fn read_zoom(&mut self) -> Act {
        match kept(&file(), &self.head.address) {
            zoom if zoom == self.head.zoom => Act::Same,
            zoom => self.set_zoom(zoom),
        }
    }

    /// Keeps the site's zoom once you have changed it: whether it was, for
    /// the other views to be told.
    pub fn keep_zoom(&mut self) -> bool {
        if !std::mem::take(&mut self.zoomed) {
            return false;
        }
        let file = file();
        match keep(&file, &self.head.address, self.head.zoom) {
            Ok(()) => {
                let failed = |said: &mut String| said.starts_with(NOT_KEPT);
                self.head.said.take_if(failed);
                true
            }
            Err(e) => {
                self.head.said = Some(format!("{NOT_KEPT} {}: {e}", file.display()));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::hints::Hints;

    fn viewer(cell: (u16, u16)) -> Viewer {
        Viewer::new(80, 41, cell, "https://example.com/".into())
    }

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    #[test]
    fn the_steps_are_chromes_and_stop_at_their_ends() {
        let mut up = vec![25];
        while *up.last().unwrap() < MOST {
            up.push(step(*up.last().unwrap(), true));
        }
        let steps: Vec<u16> = STEPS.into_iter().chain([MOST]).collect();
        assert_eq!(up, steps);
        let mut down = vec![MOST];
        while *down.last().unwrap() > 25 {
            down.push(step(*down.last().unwrap(), false));
        }
        down.reverse();
        assert_eq!(down, steps);
        assert_eq!((step(MOST, true), step(25, false)), (MOST, 25));
        assert_eq!((step(95, true), step(95, false)), (100, 90));
    }

    #[test]
    fn the_scale_is_the_screens_whatever_the_font_and_the_cells_where_it_isnt_known() {
        for cell in [(11, 24), (16, 32)] {
            let mut v = viewer(cell);
            let guessed = if cell.0 >= 14 { 2.0 } else { 1.0 };
            assert_eq!(v.size().scale, guessed);
            for (scale, is) in [(200, 2.0), (100, 1.0)] {
                v.shown_in(Window {
                    cell: None,
                    scale: Some(scale),
                });
                assert_eq!(v.size().scale, is);
                assert_eq!(v.size().device.0, u32::from(cell.0) * 80);
            }
        }
    }

    #[test]
    fn the_cell_is_that_of_the_terminal_showing_the_view() {
        let mut v = viewer((8, 16));
        v.shown_in(Window {
            cell: Some((16, 32)),
            scale: Some(200),
        });
        assert_eq!(v.size().device, (1280, 1280));
        // The PTY's follows whichever terminal said its size last.
        v.resize(80, 41, (8, 16));
        assert_eq!(v.size().device, (1280, 1280));
    }

    #[test]
    fn a_zoom_lays_the_page_out_in_fewer_css_pixels_or_more() {
        let mut v = viewer((16, 32));
        assert_eq!(v.size().css, (640, 640));
        v.zoom_to(200);
        assert_eq!((v.size().css, v.size().scale), ((320, 320), 4.0));
        v.zoom_to(50);
        assert_eq!((v.size().css, v.size().scale), ((1280, 1280), 1.0));
        // Never short of the picture's edge, nor past it by a whole pixel.
        for zoom in STEPS {
            v.zoom_to(zoom);
            let Size { css, scale, device } = v.size();
            let over = f64::from(css.0) * scale - f64::from(device.0);
            assert!((-0.01..scale).contains(&over), "{zoom}%: {over}");
        }
    }

    #[test]
    fn its_keys_zoom_whatever_has_the_keys_in_the_view() {
        let mut v = viewer((16, 32));
        assert_eq!(v.key(ctrl('=')), Act::Redraw);
        assert_eq!(v.head.zoom, 110);
        v.head.edit();
        v.key(ctrl('-'));
        v.key(ctrl('-'));
        assert_eq!(v.head.zoom, 90);
        assert!(v.head.editing.is_some(), "the address still edited");
        let shifted = KeyModifiers::CONTROL | KeyModifiers::SHIFT;
        v.key(KeyEvent::new(KeyCode::Char('+'), shifted));
        assert_eq!(v.head.zoom, 100);
        assert_eq!(v.key(ctrl('0')), Act::Same, "100% already");
        // The find field stays, drawn as it was, with the keys.
        v.open_find();
        v.key(KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE));
        let field = v.head.note.clone();
        assert!(field.is_some());
        v.key(ctrl('='));
        v.key(ctrl('0'));
        v.key(ctrl('0'));
        assert_eq!(v.head.note, field);
        // Nor does a resize, another screen or another address take it.
        v.put_hints_away();
        v.shown_in(Window {
            cell: Some((8, 16)),
            scale: Some(100),
        });
        assert_eq!(v.head.note, field);
        v.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(v.head.note, None);
        // The labels are where things were, so another screen or zoom takes
        // them away.
        v.hints = Hints::new(&[((9.0, 9.0), (9.0, 9.0))], (8, 16), 1.0, 80, 40);
        v.shown_in(v.window);
        assert!(v.hints.is_some(), "the same window");
        v.shown_in(Window {
            cell: Some((16, 32)),
            scale: Some(200),
        });
        assert!(v.hints.is_none());
        v.hints = Hints::new(&[((9.0, 9.0), (9.0, 9.0))], (16, 32), 2.0, 80, 40);
        assert_eq!(v.key(ctrl('=')), Act::Repaint);
        assert!(v.hints.is_none());
    }

    #[test]
    fn the_chip_puts_it_back_with_a_click_or_enter() {
        let mut v = viewer((16, 32));
        for press in 0..2 {
            v.zoom_to(150);
            let chip = v.head.spots().into_iter();
            let (_, x, _) = chip
                .clone()
                .find(|(b, _, _)| *b == super::super::header::Button::Zoom)
                .expect("the chip shown");
            if press == 0 {
                v.mouse(crossterm::event::MouseEvent {
                    kind: crossterm::event::MouseEventKind::Down(
                        crossterm::event::MouseButton::Left,
                    ),
                    column: x,
                    row: 0,
                    modifiers: KeyModifiers::NONE,
                });
            } else {
                v.head.focus = Some(super::super::header::Button::Zoom);
                v.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
            }
            assert_eq!(v.head.zoom, 100);
            assert_eq!(v.head.focus, None, "the chip has gone with the keys");
        }
    }

    #[test]
    fn a_site_s_zoom_is_kept_by_its_host() {
        let dir = std::env::temp_dir().join(format!("sb-zoom-{}", std::process::id()));
        let file = dir.join("browser-zoom.json");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(kept(&file, "https://github.com/a"), 100);
        keep(&file, "https://github.com/a", 125).unwrap();
        keep(&file, "http://localhost:3000/", 50).unwrap();
        assert_eq!(kept(&file, "https://github.com/b?c#d"), 125);
        assert_eq!(kept(&file, "https://example.com/"), 100);
        assert_eq!(kept(&file, "http://localhost:3000/x"), 50);
        assert_eq!(kept(&file, super::super::BLANK), 100);
        keep(&file, "https://github.com/", 100).unwrap();
        assert_eq!(read(&file).len(), 1, "100% keeps nothing");
        std::fs::write(&file, r#"{"github.com": 9000}"#).unwrap();
        assert_eq!(kept(&file, "https://github.com/"), 100);
        std::fs::write(&file, "").unwrap();
        keep(&file, "https://example.org/", 50).unwrap();
        assert_eq!(kept(&file, "https://example.org/"), 50);
        std::fs::write(&file, r#"{"example.com": 125,}"#).unwrap();
        assert!(keep(&file, "https://github.com/", 50).is_err());
        assert!(std::fs::read_to_string(&file).unwrap().contains("125"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
