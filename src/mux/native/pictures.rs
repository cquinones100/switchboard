//! The pictures the macOS app shows: those in a box it is sent as cells, on
//! its native connection (src/mux/native/mod.rs), and those in a pane, on
//! the pane's screen in the core protocol (src/mux/frontends/grid.rs). Each
//! is given by where it shows and a key made of what it is, and its pixels
//! once for the key, sent for a box's and asked for of a pane's. They are
//! found as for a terminal that gets sixel, by the placeholder cells still
//! showing once everything is drawn (`sixel::place`), so a picture is placed,
//! scrolled and cut as they are, but what is sent is the picture whole, which
//! the client scales and cuts itself.
//!
//! A pane's picture is what its program gave (`sixel::Sixel` keeps it): its
//! file or data is first named, off the server's task (`Named`: the file's
//! path, time and length, or the data's hash, and its size in pixels), then
//! decoded off it only as it is asked for. One given again
//! (Notes gives its pictures again as it gets the focus) is thus never sent
//! again, and is placed by its file's last name until it is named anew, so
//! it doesn't blink. One of the server's own images is rastered for its
//! cells, a small drawing as the frame is drawn, so a switch or a meter that
//! changes shows changed at once, a photo or a large one off the task.
//!
//! The keys are the same in the next build, so an upgrade sends no picture
//! again. What a client holds is kept to a size: past it, the pictures
//! placed longest ago are given up (`ToNative::Forget`).

use std::collections::{HashMap, HashSet, hash_map::DefaultHasher};
use std::hash::{Hash, Hasher};
use std::io::{BufRead, Cursor, Seek};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use image::{ImageFormat, ImageReader, RgbaImage};
use ratatui::buffer::Buffer;
use switchboard_protocol::PictureId;
use switchboard_protocol::grid::Placed as OnGrid;

use super::wire::{Data, Placed, ToNative};
use super::{NativeClients, NativeEvent};
use crate::mux::PaneId;
use crate::mux::compose::Frame;
use crate::mux::part::Ctx;
use crate::mux::proto::ServerMsg;
use crate::mux::server::{ClientId, Event, Server};
use crate::mux::sixel::kitty::{Given, Image};
use crate::mux::sixel::place::{self, Drawn, Piece};
use crate::mux::sixel::{AT_ONCE, AT_ONCE_PIXELS, Lru, Sixel, encode};
use crate::ui::images::{Draw, Spot, rgba};

/// The most pixels a picture is sent with, well inside the largest frame a
/// client reads (`proto::MAX_FRAME`); a larger one is made smaller.
const MOST_PIXELS: u64 = 12 << 20;
/// How much of the pictures decoded is kept, for the next client.
const KEPT: usize = 96 << 20;
/// How much a client is taken to hold before it is told to let some go.
const HELD: usize = if cfg!(test) { 1 << 20 } else { 512 << 20 };
/// What a picture counts for beyond its pixels, so many small ones add up.
const EACH: usize = 1024;

/// The pictures a client holds: each one's bytes, and when it was last
/// placed.
#[derive(Default)]
pub struct Sent {
    keys: HashMap<u64, (usize, u64)>,
    bytes: usize,
    clock: u64,
}

impl Sent {
    pub fn of(held: Vec<(u64, usize)>) -> Sent {
        let mut sent = Sent::default();
        for (key, bytes) in held {
            sent.add(key, bytes);
        }
        sent
    }

    /// Each key with its size, the one placed longest ago first.
    pub fn held(&self) -> Vec<(u64, usize)> {
        let mut keys: Vec<(u64, u64, usize)> = self
            .keys
            .iter()
            .map(|(key, (bytes, used))| (*used, *key, *bytes))
            .collect();
        keys.sort_unstable();
        keys.into_iter().map(|(_, k, bytes)| (k, bytes)).collect()
    }

    fn add(&mut self, key: u64, bytes: usize) {
        self.clock += 1;
        if let Some((was, _)) = self.keys.insert(key, (bytes, self.clock)) {
            self.bytes -= was + EACH;
        }
        self.bytes += bytes + EACH;
    }

    /// Whether it holds a key, which is placed now.
    fn holds(&mut self, key: u64) -> bool {
        self.clock += 1;
        let clock = self.clock;
        match self.keys.get_mut(&key) {
            Some((_, used)) => {
                *used = clock;
                true
            }
            None => false,
        }
    }

    /// The keys to let go of to be back under `HELD`, none of `shown`.
    fn over(&mut self, shown: &HashSet<u64>) -> Vec<u64> {
        let mut gone = Vec::new();
        if self.bytes <= HELD {
            return gone;
        }
        for (key, bytes) in self.held() {
            if self.bytes <= HELD {
                break;
            }
            if !shown.contains(&key) {
                self.keys.remove(&key);
                self.bytes -= bytes + EACH;
                gone.push(key);
            }
        }
        gone
    }
}

/// A pane's picture named: its key, and its size in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Named {
    key: u64,
    size: (u32, u32),
}

/// What the work off the server's task found.
pub enum PicturesEvent {
    /// A pane's picture, by its transmission, named, or no picture.
    Named {
        serial: u64,
        path: Option<PathBuf>,
        named: Option<Named>,
    },
    /// A picture's pixels, or none for one that couldn't be read.
    Made {
        key: u64,
        pixels: Option<Arc<RgbaImage>>,
    },
}

/// What the server keeps of the pictures its native clients are sent.
pub struct Pictures {
    /// Each pane's picture as named, by its transmission (`Image::serial`).
    named: HashMap<u64, Option<Named>>,
    /// Each file as last named.
    files: HashMap<PathBuf, Named>,
    naming: HashSet<u64>,
    pixels: Lru<u64, Arc<RgbaImage>>,
    making: HashSet<u64>,
    /// Pictures that couldn't be read, not tried again: a file changed since
    /// has another key.
    failed: HashSet<u64>,
}

impl Default for Pictures {
    fn default() -> Self {
        Pictures {
            named: HashMap::new(),
            files: HashMap::new(),
            naming: HashSet::new(),
            pixels: Lru::new(KEPT),
            making: HashSet::new(),
            failed: HashSet::new(),
        }
    }
}

/// How a picture's pixels are made.
#[derive(Clone)]
enum Make {
    Given(Arc<RgbaImage>),
    Read(Given),
    Raster(Draw),
}

/// A picture a frame shows: its key, the cells it fills, how it is made, and
/// whether on the server's task.
struct Shown {
    key: u64,
    of: (u32, u32),
    make: Make,
    at_once: bool,
}

fn key_of(parts: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    parts.hash(&mut h);
    h.finish()
}

fn reader<R: BufRead + Seek>(from: R, format: ImageFormat) -> ImageReader<R> {
    let mut reader = ImageReader::with_format(from, format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(encode::MOST);
    limits.max_image_height = Some(encode::MOST);
    reader.limits(limits);
    reader
}

/// Names what a pane gave: a file by its path, time and length, data by
/// what it is.
fn name(given: &Given) -> Option<Named> {
    let (key, size) = match given {
        Given::Path(path) => {
            let m = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
            let at = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
            let file = std::io::BufReader::new(std::fs::File::open(path).ok()?);
            let size = reader(file, ImageFormat::Png).into_dimensions().ok()?;
            (key_of(("file", path, at.as_nanos(), m.len())), size)
        }
        Given::Data(data) => {
            let png = crate::util::unbase64(data)?;
            let size = reader(Cursor::new(&png), ImageFormat::Png)
                .into_dimensions()
                .ok()?;
            (key_of(("data", &png)), size)
        }
    };
    Some(Named { key, size })
}

/// A picture's pixels, no more than `MOST_PIXELS` of them.
fn make(make: &Make) -> Option<RgbaImage> {
    let image = match make {
        Make::Given(image) => image.as_ref().clone(),
        Make::Read(Given::Path(path)) => encode::read_png(path).ok()?,
        Make::Read(Given::Data(data)) => {
            encode::read_png_bytes(&crate::util::unbase64(data)?).ok()?
        }
        Make::Raster(draw) => rgba(&draw()),
    };
    let (w, h) = image.dimensions();
    let pixels = u64::from(w) * u64::from(h);
    if pixels <= MOST_PIXELS {
        return Some(image);
    }
    let by = (MOST_PIXELS as f64 / pixels as f64).sqrt();
    let side = |n: u32| ((f64::from(n) * by) as u32).max(1);
    let filter = image::imageops::FilterType::Triangle;
    Some(image::imageops::resize(&image, side(w), side(h), filter))
}

fn path_of(given: &Given) -> Option<&PathBuf> {
    match given {
        Given::Path(path) => Some(path),
        Given::Data(_) => None,
    }
}

/// What a frontend asks for a pane's picture by, which says it is one.
const OF_A_PANE: &str = "pane:";

impl Pictures {
    pub fn event(&mut self, event: PicturesEvent) {
        match event {
            PicturesEvent::Named {
                serial,
                path,
                named,
            } => {
                self.naming.remove(&serial);
                if self.named.len() >= 4096 {
                    self.named.clear();
                }
                self.named.insert(serial, named);
                if let (Some(path), Some(named)) = (path, named) {
                    if self.files.len() >= 1024 {
                        self.files.clear();
                    }
                    self.files.insert(path, named);
                }
            }
            PicturesEvent::Made { key, pixels } => {
                self.making.remove(&key);
                match pixels {
                    Some(pixels) => {
                        let bytes = pixels.as_raw().len();
                        self.pixels.insert(key, pixels, bytes);
                    }
                    None => {
                        if self.failed.len() >= 256 {
                            self.failed.clear();
                        }
                        self.failed.insert(key);
                    }
                }
            }
        }
    }

    /// Has a pane's picture named, once.
    fn name_later(&mut self, ctx: &dyn Ctx, image: &Image) {
        let serial = image.serial;
        if self.named.contains_key(&serial) || !self.naming.insert(serial) {
            return;
        }
        let path = path_of(&image.given).cloned();
        let given = image.given.clone();
        off_task(ctx, move || PicturesEvent::Named {
            serial,
            path,
            named: name(&given),
        });
    }

    /// A pane's picture as it was named, or as its file last was.
    fn named(&self, image: &Image) -> Option<Named> {
        match self.named.get(&image.serial) {
            Some(named) => *named,
            None => self.files.get(path_of(&image.given)?).copied(),
        }
    }

    /// Sends a client a picture's pixels unless it holds them, once they
    /// are made.
    fn send(&mut self, ctx: &mut dyn Ctx, client: ClientId, shown: &Shown) {
        let key = shown.key;
        let holds = |ctx: &mut dyn Ctx| {
            let n = ctx.clients_mut().get_mut(&client)?.native.as_mut()?;
            Some(n.pictures.holds(key))
        };
        if holds(ctx) != Some(false) || self.failed.contains(&key) {
            return;
        }
        if shown.at_once && self.pixels.get(&key).is_none() {
            let pixels = make(&shown.make).map(Arc::new);
            self.event(PicturesEvent::Made { key, pixels });
        }
        let Some(pixels) = self.pixels.get(&key) else {
            if self.making.len() < AT_ONCE && self.making.insert(key) {
                let how = shown.make.clone();
                off_task(ctx, move || PicturesEvent::Made {
                    key,
                    pixels: make(&how).map(Arc::new),
                });
            }
            return;
        };
        let Some(c) = ctx.clients_mut().get_mut(&client) else {
            return;
        };
        let (width, height) = pixels.dimensions();
        let bytes = pixels.as_raw().clone();
        if let Some(n) = &mut c.native {
            n.pictures.add(key, bytes.len());
        }
        let what = Data::Picture { key, width, height };
        let _ = c.tx.send(ServerMsg::NativeData { what, bytes });
    }
}

/// Runs `work` off the server's task, its answer an event.
fn off_task(ctx: &dyn Ctx, work: impl FnOnce() -> PicturesEvent + Send + 'static) {
    let tx = ctx.queue();
    tokio::task::spawn_blocking(move || {
        let event = NativeEvent::Pictures(work());
        let _ = tx.send(Event::to::<NativeClients>(event));
    });
}

impl Server {
    /// The server's own images a native client's box shows, their cells
    /// blanked and their pixels on their way to it.
    pub(super) fn native_pictures(&mut self, id: ClientId, frame: &mut Frame) -> Vec<Placed> {
        let mut own: HashMap<u32, crate::ui::images::Placed> = HashMap::new();
        for image in std::mem::take(&mut frame.images) {
            if image.spot == Spot::Placeholders {
                own.entry(image.id).or_insert(image);
            }
        }
        let ids = own.keys().copied().collect();
        // To the last row: nothing here scrolls the screen.
        let bottom = frame.buf.area.bottom();
        let pieces = place::find(&mut frame.buf, &Drawn::default(), &ids, bottom);
        let cell = self.terminal.cell.unwrap_or(crate::mux::pane::CELL);
        self.with(|this: &mut NativeClients, ctx| {
            let pictures = &mut this.pictures;
            let mut placed = Vec::new();
            for piece in pieces {
                let Some(i) = own.get(&piece.id) else {
                    continue;
                };
                let (w, h) = (u32::from(i.cols), u32::from(i.rows));
                let pixels = w * u32::from(cell.0) * h * u32::from(cell.1);
                let shown = Shown {
                    key: key_of(("own", i.key, i.cols, i.rows, cell)),
                    of: (w, h),
                    make: Make::Raster(i.draw.clone()),
                    at_once: !i.photo && pixels <= AT_ONCE_PIXELS,
                };
                pictures.send(ctx, id, &shown);
                placed.push(Placed {
                    key: shown.key,
                    x: piece.area.x,
                    y: piece.area.y,
                    cols: piece.area.width,
                    rows: piece.area.height,
                    from: (piece.col, piece.row),
                    of: shown.of,
                    stretched: true,
                });
            }
            placed
        })
    }

    /// Has a client holding too many pictures let go of those longest out of
    /// sight, none of the `shown`.
    pub(super) fn pictures_let_go(&mut self, id: ClientId, shown: impl Iterator<Item = u64>) {
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        let Some(n) = &mut c.native else {
            return;
        };
        let gone = n.pictures.over(&shown.collect());
        if !gone.is_empty() {
            let _ = c.tx.send(ServerMsg::Native(ToNative::Forget(gone)));
        }
    }

    /// Sends a client a picture whole, by the key made of its pixels, and
    /// gives the key it is known by there. A large one is made smaller off
    /// the task and sent as it is asked for again, by the next draw, unless
    /// `at_once`, for one already small that nothing asks for twice.
    pub(super) fn send_picture(
        &mut self,
        id: ClientId,
        content: u64,
        pixels: &Arc<RgbaImage>,
        at_once: bool,
    ) -> u64 {
        let shown = Shown {
            key: key_of(("whole", content)),
            of: (0, 0),
            make: Make::Given(pixels.clone()),
            at_once,
        };
        self.with(|this: &mut NativeClients, ctx| this.pictures.send(ctx, id, &shown));
        shown.key
    }

    /// Sends a client a PDF whole, once, as `send_picture`.
    pub(super) fn send_pdf(&mut self, id: ClientId, bytes: &Arc<Vec<u8>>, content: u64) -> u64 {
        let key = key_of(("pdf", content));
        if let Some(c) = self.clients.get_mut(&id)
            && let Some(n) = &mut c.native
            && !n.pictures.holds(key)
        {
            n.pictures.add(key, bytes.len());
            let what = Data::Pdf { key };
            let bytes = bytes.to_vec();
            let _ = c.tx.send(ServerMsg::NativeData { what, bytes });
        }
        key
    }

    /// The pictures a pane's program gave; none of the browser view's, whose
    /// page a frontend shows itself.
    fn given_by_pane(&self, pane: PaneId) -> impl Iterator<Item = (u32, &Image)> {
        #[cfg(feature = "browser")]
        let is_page = crate::browser::serve::is_view(self, pane);
        #[cfg(not(feature = "browser"))]
        let is_page = false;
        let images = self.part::<Sixel>().images.get(&pane);
        let images = images.filter(|_| !is_page).into_iter();
        images
            .flat_map(|images| images.all())
            .filter(|(_, i)| i.placed)
    }

    /// Has the pictures of a pane named, off the server's task, for its
    /// screen to place (`pane_pictures`), which is drawn again once they are.
    pub(in crate::mux) fn name_pane_pictures(&mut self, pane: PaneId) {
        let images = self.given_by_pane(pane).map(|(_, i)| i.clone());
        let images: Vec<Image> = images.collect();
        if !images.is_empty() {
            self.with(|this: &mut NativeClients, ctx| {
                for image in &images {
                    this.pictures.name_later(ctx, image);
                }
            });
        }
    }

    /// The pictures a pane's screen shows, for a frontend, their cells in
    /// `screen` blanked.
    pub(in crate::mux) fn pane_pictures(&self, pane: PaneId, screen: &mut Buffer) -> Vec<OnGrid> {
        let area = screen.area;
        let allowed = self
            .panes
            .get(&pane)
            .is_some_and(|slot| crate::mux::passthrough::graphics_allowed(&slot.opts));
        let panes = if allowed {
            vec![(pane, area)]
        } else {
            Vec::new()
        };
        let drawn = Drawn::of(screen, panes);
        let pieces = place::find(screen, &drawn, &HashSet::new(), area.bottom());
        if pieces.is_empty() {
            return Vec::new();
        }
        let given: HashMap<u32, &Image> = self.given_by_pane(pane).collect();
        let cell = self.terminal.cell.unwrap_or(crate::mux::pane::CELL);
        let cell = (cell.0.into(), cell.1.into());
        let pictures = &self.part::<NativeClients>().pictures;
        let placed = |piece: Piece| {
            let image = given.get(&piece.id)?;
            let named = pictures.named(image)?;
            let of = encode::cells_of((image.cols, image.rows), named.size, cell);
            Some(OnGrid {
                picture: PictureId(format!("{OF_A_PANE}{:016x}", named.key)),
                col: piece.area.x,
                row: piece.area.y,
                cols: piece.area.width,
                rows: piece.area.height,
                from_col: piece.col,
                from_row: piece.row,
                of_cols: of.0,
                of_rows: of.1,
                stretched: false,
            })
        };
        pieces.into_iter().filter_map(placed).collect()
    }

    /// What makes a pane's picture a PNG, by the id its screen named it by:
    /// nothing for another kind of id, an error for one no pane shows now.
    pub(in crate::mux) fn pane_picture(
        &self,
        id: &str,
    ) -> Option<Result<impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static, String>> {
        let key = u64::from_str_radix(id.strip_prefix(OF_A_PANE)?, 16).ok();
        let pictures = &self.part::<NativeClients>().pictures;
        let mut images = self.panes.keys().flat_map(|pane| self.given_by_pane(*pane));
        let is_it = |i: &Image| key.is_some() && pictures.named(i).map(|n| n.key) == key;
        let given = images.find(|(_, i)| is_it(i)).map(|(_, i)| i.given.clone());
        let made = given.ok_or("That picture is gone.".to_string());
        Some(made.map(|given| {
            move || {
                let pixels = make(&Make::Read(given)).ok_or("That picture couldn't be read.")?;
                let mut png = Cursor::new(Vec::new());
                let written = pixels.write_to(&mut png, ImageFormat::Png);
                written.map_err(|e| e.to_string())?;
                Ok(png.into_inner())
            }
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_holding_too_much_lets_go_of_what_was_placed_longest_ago() {
        let mut sent = Sent::default();
        for key in 1..=3 {
            sent.add(key, HELD / 3 - EACH);
        }
        assert!(sent.over(&HashSet::new()).is_empty());
        assert!(sent.holds(1) && !sent.holds(9));
        sent.add(4, 10);
        // 2 was placed longest ago, but shows now.
        assert_eq!(sent.over(&HashSet::from([2])), [3]);
        assert!(!sent.holds(3));
        // Handed over, it is as it was.
        let held = sent.held();
        assert_eq!(Sent::of(held.clone()).held(), held);
        assert_eq!(Sent::of(held).bytes, sent.bytes);
    }

    #[test]
    fn a_picture_is_named_by_its_file_or_by_what_it_is() {
        let dir = std::env::temp_dir().join(format!("sb-native-name-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("a.png");
        RgbaImage::from_pixel(4, 2, image::Rgba([1, 2, 3, 255]))
            .save(&png)
            .unwrap();
        let file = Given::Path(png.clone());
        let named = name(&file).unwrap();
        assert_eq!(named.size, (4, 2));
        assert_eq!(name(&file), Some(named));
        let bytes = std::fs::read(&png).unwrap();
        let data = Given::Data(crate::util::base64(&bytes).into_bytes().into());
        assert_eq!(name(&data).unwrap().size, (4, 2));
        let pixels = make(&Make::Read(data)).unwrap();
        assert_eq!(pixels.get_pixel(3, 1).0, [1, 2, 3, 255]);
        assert_eq!(name(&Given::Path(dir.join("gone.png"))), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
