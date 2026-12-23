//! The browser view's frames (src/browser/view.rs), on a channel of their
//! own rather than as escapes through its pane's output, so a frame isn't
//! base64'd into the pane, picked out of its output and written again on
//! its way: the view opens a connection to the server's socket naming its
//! pane (`ClientMsg::Frames`), and sends each frame Chrome's screencast
//! gave it as it came, a JPEG with the image id its cells show and the
//! cells it fills (`proto::frame_bytes`). Its cells (the placeholders, the
//! address bar) still go through the pane, as any program's.
//!
//! The connection's task (`serve`) decodes each frame off the server's
//! task and compares it with the one before under the same id, 16 pixels
//! square at a time (`changed`): a frame with nothing changed is answered
//! at once and goes no further, so a page that doesn't change sends
//! nothing; one with a few changed rectangles goes on with those
//! rectangles' pixels; one with most of it changed, or of another size,
//! goes on whole. The server (`Server::frame_arrived`) sends it on to each
//! terminal that gets kitty's pictures, by the way it takes them
//! (`graphics::frames_way`): to kitty, and to Ghostty from 1.4 on, by the
//! version its client or the terminal itself says, the changed rectangles
//! as frame updates (`a=f`) onto the image the terminal holds, where it
//! holds the frame before; otherwise the whole frame, as an update too
//! where it holds the id at that size (so the cells showing it never go
//! empty) and as a new image elsewhere; to an older Ghostty, which takes no
//! frame updates, or one whose version isn't known, each frame whole as a
//! new image, to the one of the view's two images its cells don't show
//! (`SWAP`) on this computer, and in place of the image they show over SSH,
//! or with a terminal over SSH showing them too (`graphics::cells_switch`);
//! a whole frame's pixels in a shared-memory object the server makes for a
//! terminal on this computer that reads one (`t=s`, Ghostty and kitty,
//! `graphics::shared_memory`, by its client's word that it is local),
//! inline and compressed otherwise; and as Chrome's JPEG whole to
//! `switchboard headless`. A terminal that gets sixel has each frame kept
//! for the server to draw as sixel (src/mux/sixel), and one that gets
//! neither is sent nothing, nor is one with another tab in front. Each
//! terminal's commands are made off the server's task, on a thread of their
//! own that takes each frame's in turn, so they reach a terminal in order;
//! the frame is answered once they are sent on, so the view switches its
//! cells to an image only once it is on its way to the terminals, ahead of
//! the cells, and sends its next frame only then. A terminal whose
//! connection is far behind (`Backlog`: one over SSH that can't take frames
//! as fast as they come) is passed over and sent the newest frames whole
//! once it has caught up, so frames never pile up for it.
//!
//! Each terminal's last frame of each image is kept (`Frames::held`), so a
//! terminal attaching later, coming to the pane's tab, or one that
//! missed a frame, gets the frame whole, and the newest frame of each image
//! is kept to give it (`Frames::latest`). Only a pane allowed to send pictures (the view marks
//! its own, src/mux/passthrough.rs) has its frames taken. A new build after
//! `switchboard upgrade` starts with none of this: the view's connection
//! ends with the old server's process, and the view opens another, whose
//! first frames go whole.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use tokio::io::AsyncWriteExt;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::{mpsc, oneshot};

use super::PaneId;
use super::graphics::{self, FramesWay, Pixels};
use super::native::{NativeClients, NativeEvent};
use super::proto::{self, ClientMsg, ServerMsg};
use super::server::{ClientId, Event, Server};

/// The side of the squares two frames are compared in, in pixels.
const TILE: u32 = 16;

/// The most rectangles a frame goes on as; past it, it goes whole.
const MOST_RECTS: usize = 32;

/// The widest or tallest frame decoded, in pixels.
const MOST_SIDE: u32 = 16384;

/// Each frame's number, unique to the server's process, so the frame an
/// update is drawn onto is named whatever connection it came on.
static NEXT: AtomicU64 = AtomicU64::new(1);

/// A rectangle of a frame, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// What changed from one frame to the next of the same size.
#[derive(Debug, PartialEq, Eq)]
pub enum Changed {
    Nothing,
    /// Most of it: it goes whole.
    Whole,
    Rects(Vec<Rect>),
}

/// What changed from `before` to `after`, both RGB, `width` by `height`:
/// the squares of `TILE` pixels that differ, joined along each row and
/// then down into rectangles; the whole frame where they cover more than
/// half of it or are more than `MOST_RECTS`.
pub fn changed(before: &[u8], after: &[u8], width: u32, height: u32) -> Changed {
    let stride = width as usize * 3;
    if before.len() != after.len() || before.len() != stride * height as usize {
        return Changed::Whole;
    }
    let (across, down) = (width.div_ceil(TILE), height.div_ceil(TILE));
    let mut rects: Vec<Rect> = Vec::new();
    // The rectangles still open at the row above: each run's columns.
    let mut open: Vec<usize> = Vec::new();
    let mut area: u64 = 0;
    for ty in 0..down {
        let (y0, y1) = (ty * TILE, ((ty + 1) * TILE).min(height));
        let differs = |tx: u32| {
            let (x0, x1) = (
                (tx * TILE) as usize * 3,
                ((tx + 1) * TILE).min(width) as usize * 3,
            );
            (y0..y1).any(|y| {
                let row = y as usize * stride;
                before[row + x0..row + x1] != after[row + x0..row + x1]
            })
        };
        let mut runs: Vec<(u32, u32)> = Vec::new();
        let mut tx = 0;
        while tx < across {
            if differs(tx) {
                let start = tx;
                while tx < across && differs(tx) {
                    tx += 1;
                }
                runs.push((start, tx));
            } else {
                tx += 1;
            }
        }
        let mut still_open = Vec::new();
        for (start, end) in runs {
            let (x, x_end) = (start * TILE, (end * TILE).min(width));
            area += u64::from(x_end - x) * u64::from(y1 - y0);
            // A run under one of the same columns carries its rectangle on.
            match open
                .iter()
                .position(|&i| rects[i].x == x && rects[i].w == x_end - x)
            {
                Some(at) => {
                    let i = open.remove(at);
                    rects[i].h = y1 - rects[i].y;
                    still_open.push(i);
                }
                None => {
                    rects.push(Rect {
                        x,
                        y: y0,
                        w: x_end - x,
                        h: y1 - y0,
                    });
                    still_open.push(rects.len() - 1);
                }
            }
        }
        open = still_open;
        if rects.len() > MOST_RECTS {
            return Changed::Whole;
        }
    }
    if rects.is_empty() {
        Changed::Nothing
    } else if area * 2 > u64::from(width) * u64::from(height) {
        Changed::Whole
    } else {
        Changed::Rects(rects)
    }
}

/// A rectangle's pixels cut out of a frame `width` wide, RGB.
fn cut(rgb: &[u8], width: u32, r: Rect) -> Vec<u8> {
    let stride = width as usize * 3;
    let mut out = Vec::with_capacity(r.w as usize * r.h as usize * 3);
    for y in r.y..r.y + r.h {
        let from = y as usize * stride + r.x as usize * 3;
        out.extend_from_slice(&rgb[from..from + r.w as usize * 3]);
    }
    out
}

/// A frame as the server keeps it: the newest of an image.
#[derive(Clone, Debug)]
pub struct Frame {
    pub cols: u16,
    pub rows: u16,
    /// Its size in pixels.
    pub size: (u32, u32),
    /// Its number (`NEXT`).
    pub seq: u64,
    /// Its pixels, RGB.
    pub rgb: Arc<Vec<u8>>,
    /// As Chrome sent it.
    pub jpeg: Arc<[u8]>,
    /// When it came.
    pub at: Instant,
}

impl Frame {
    /// Whether a terminal holding an image as `held` holds it at this
    /// frame's size and cells.
    fn fits(&self, held: &Held) -> bool {
        (held.cols, held.rows, held.size) == (self.cols, self.rows, self.size)
    }
}

/// The rectangles of a frame that changed since the frame numbered first,
/// each with its pixels, RGB.
pub type Patches = (u64, Vec<(Rect, Vec<u8>)>);

/// A frame on its way to the server: the pane and image it is for, and
/// the rectangles that changed since the frame `after`, with their pixels,
/// or none when it goes whole.
#[derive(Debug)]
pub struct Arrived {
    pub pane: PaneId,
    pub id: u32,
    pub frame: Frame,
    pub patches: Option<Arc<Patches>>,
    /// Its JPEG base64'd, for the terminals that get sixel, unless kitty's
    /// protocol is chosen for every terminal.
    pub sixel: Option<Arc<[u8]>>,
}

/// A JPEG decoded to RGB, no larger than `MOST_SIDE` either way.
fn decode(jpeg: &[u8]) -> Option<image::RgbImage> {
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(jpeg), image::ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MOST_SIDE);
    limits.max_image_height = Some(MOST_SIDE);
    reader.limits(limits);
    Some(reader.decode().ok()?.to_rgb8())
}

/// A frame as it arrives, compared with `before`, the one before under the
/// same id: `None` for one that couldn't be read or has nothing changed.
fn arrive(
    pane: PaneId,
    id: u32,
    cols: u16,
    rows: u16,
    jpeg: Arc<[u8]>,
    before: Option<&Frame>,
) -> Option<Arrived> {
    let image = decode(&jpeg)?;
    let size = image.dimensions();
    let rgb = Arc::new(image.into_raw());
    let same_size = before.filter(|b| (b.cols, b.rows, b.size) == (cols, rows, size));
    let patches = match same_size {
        Some(b) => match changed(&b.rgb, &rgb, size.0, size.1) {
            Changed::Nothing => return None,
            Changed::Whole => None,
            Changed::Rects(rects) => Some(Arc::new((
                b.seq,
                rects
                    .into_iter()
                    .map(|r| (r, cut(&rgb, size.0, r)))
                    .collect(),
            ))),
        },
        None => None,
    };
    // Kept as sixel's unless kitty's protocol is chosen for every
    // terminal, as a pane's pictures given inline are.
    let sixel = (graphics::chosen() != graphics::Chosen::Kitty)
        .then(|| Arc::from(crate::util::base64(&jpeg).into_bytes()));
    Some(Arrived {
        pane,
        id,
        sixel,
        frame: Frame {
            cols,
            rows,
            size,
            seq: NEXT.fetch_add(1, Ordering::Relaxed),
            rgb,
            jpeg,
            at: Instant::now(),
        },
        patches,
    })
}

/// The answer to a frame when a terminal showing its pane gets each frame
/// as a new image (`graphics::cells_switch`), which the view then sends to the
/// image its cells don't show and switches them to, so the picture never
/// blanks while a frame loads; 0 otherwise, and `UNSAID` for a frame that
/// went no further (unchanged, or refused), which says neither.
pub const SWAP: i32 = 2;
pub const UNSAID: i32 = 1;

/// Whether a frame was taken (its pane being one allowed to send
/// pictures), and then whether its view's cells switch images (`SWAP`).
pub type Taken = Option<bool>;

/// What a view's build takes of what the server tells views.
#[derive(Clone, Copy, Debug)]
pub struct Takes {
    /// `ToView::Pause`.
    pub pauses: bool,
    /// `ToView::Window` and `ToView::Zoom`.
    pub windows: bool,
}

/// A browser view's frames connection, `pane` the one its first message
/// named: each frame read, compared off the server's task, sent to the
/// server to send on, and answered once it has (or at once, when it goes
/// no further). A view that says whether it is `resting` is known to the server by it
/// (src/mux/native), which tells it here when to close Chrome, when to stop
/// drawing the page, where a native client took it and the window that shows it,
/// as its build `takes` them.
pub(super) async fn serve(
    mut r: OwnedReadHalf,
    mut w: OwnedWriteHalf,
    pane: String,
    resting: Option<bool>,
    takes: Takes,
    tx: mpsc::UnboundedSender<Event>,
) {
    let Ok(pane) = pane.parse::<PaneId>() else {
        return;
    };
    let (out, mut outs) = mpsc::unbounded_channel::<ServerMsg>();
    if let Some(resting) = resting {
        let view = NativeEvent::View {
            pane,
            resting,
            takes,
            tx: out.clone(),
        };
        let _ = tx.send(Event::to::<NativeClients>(view));
    }
    let write = async {
        while let Some(msg) = outs.recv().await {
            if w.write_all(&proto::encode_server(&msg)).await.is_err() {
                break;
            }
        }
    };
    tokio::select! {
        () = write => {}
        () = answer_frames(&mut r, pane, &out, &tx) => {}
    }
}

/// Reads a view's frames until it goes, each answered on `out`.
async fn answer_frames(
    r: &mut OwnedReadHalf,
    pane: PaneId,
    out: &mpsc::UnboundedSender<ServerMsg>,
    tx: &mpsc::UnboundedSender<Event>,
) {
    let mut before: HashMap<u32, Frame> = HashMap::new();
    loop {
        let bytes = match proto::read_client_async(r).await {
            Ok(Some(ClientMsg::Input(bytes))) => bytes,
            Ok(Some(ClientMsg::Went { address, moves })) => {
                let went = NativeEvent::Went {
                    pane,
                    address,
                    moves,
                };
                let _ = tx.send(Event::to::<NativeClients>(went));
                continue;
            }
            Ok(Some(ClientMsg::Zoomed)) => {
                let _ = tx.send(Event::to::<NativeClients>(NativeEvent::Zoomed(pane)));
                continue;
            }
            _ => break,
        };
        let Some((id, cols, rows, jpeg)) = proto::frame_parts(&bytes) else {
            break;
        };
        let jpeg: Arc<[u8]> = jpeg.into();
        let was = before.get(&id).cloned();
        let arrived =
            tokio::task::spawn_blocking(move || arrive(pane, id, cols, rows, jpeg, was.as_ref()))
                .await
                .ok()
                .flatten();
        let mut code = UNSAID;
        if let Some(arrived) = arrived {
            let frame = arrived.frame.clone();
            let (done, sent) = oneshot::channel();
            if tx.send(Event::Frame(Box::new(arrived), done)).is_err() {
                break;
            }
            // Compared with only once taken, so a frame refused (its pane
            // not yet allowed pictures) doesn't make the same one again
            // count as unchanged.
            if let Ok(Some(swap)) = sent.await {
                before.insert(id, frame);
                code = if swap { SWAP } else { 0 };
            }
        }
        let answer = ServerMsg::Reply {
            code,
            stdout: Vec::new(),
            stderr: Vec::new(),
        };
        if out.send(answer).is_err() {
            break;
        }
    }
}

/// What a terminal holds of an image: the frame it was last sent, at what
/// size and cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    pub seq: u64,
    pub cols: u16,
    pub rows: u16,
    pub size: (u32, u32),
}

impl Held {
    fn of(frame: &Frame) -> Held {
        Held {
            seq: frame.seq,
            cols: frame.cols,
            rows: frame.rows,
            size: frame.size,
        }
    }
}

/// How far behind a terminal's connection may be, in bytes not yet
/// written to it, and still be sent a frame; one further behind is owed
/// the newest whole once it has caught up (`Backlog`).
const FAR_BEHIND: usize = 256 * 1024;

/// How far behind a terminal's connection is, which its task (
/// `server::serve_client`) keeps as it writes, so the frames never pile up
/// for a terminal that can't take them as fast as they come (one over
/// SSH): a frame is sent to it only while it is less than `FAR_BEHIND`
/// behind, and one passed over is owed, the newest whole frames sent once
/// it has caught up (`Event::FramesOwed`).
#[derive(Default, Debug)]
pub struct Backlog {
    behind: AtomicUsize,
    owed: AtomicBool,
}

impl Backlog {
    /// Its connection's task says how far behind it is (the bytes held to
    /// write and the messages waiting): whether frames owed are due now
    /// that it has caught up.
    pub(super) fn note(&self, held: usize, waiting: usize) -> bool {
        let behind = held + waiting;
        self.behind.store(behind, Ordering::Relaxed);
        behind == 0 && self.owed.swap(false, Ordering::Relaxed)
    }

    /// Whether a frame may go to it now; when not, one is owed.
    fn takes_one(&self) -> bool {
        if self.behind.load(Ordering::Relaxed) < FAR_BEHIND {
            return true;
        }
        self.owed.store(true, Ordering::Relaxed);
        false
    }
}

/// How recently a page's newest frame came for it to count as still
/// changing, its next frame due (`Server::frames_owed`).
const STILL_CHANGING: Duration = Duration::from_millis(250);

/// One terminal's share of a frame, as decided on the server's task, to be
/// made into kitty's commands off it (`encode`).
struct Job {
    client: ClientId,
    tx: mpsc::UnboundedSender<ServerMsg>,
    way: FramesWay,
    id: u32,
    frame: Frame,
    /// The changed rectangles, where the terminal holds the frame before.
    patches: Option<Arc<Patches>>,
    /// Whether the terminal holds the image at this frame's size.
    fits: bool,
}

/// What the encoder is given: the jobs, in order, and who to tell once
/// they are sent.
type Batch = (Vec<Work>, Option<(oneshot::Sender<Taken>, bool)>);

/// What the encoder sends a terminal: a frame's commands, or an image's
/// deletion, which goes the same way so it can't overtake a frame of the
/// image still being made.
enum Work {
    Frame(Job),
    Delete(mpsc::UnboundedSender<ServerMsg>, u32),
    /// A client gone: the shared memory it left unread removed.
    Gone(ClientId),
}

/// The shared memory each terminal was last sent: while it is there, the
/// terminal hasn't read it yet, and its next whole frame goes inline
/// (where its connection's backlog counts it) rather than in another, so
/// a terminal slow to read holds at most one frame's; and removed when the
/// terminal goes.
#[derive(Default)]
struct Unread(HashMap<ClientId, String>);

impl Unread {
    /// `bytes` in new shared memory for `client`, unless it hasn't read
    /// the last.
    fn share(&mut self, client: ClientId, bytes: &[u8]) -> Option<String> {
        if self
            .0
            .get(&client)
            .is_some_and(|n| graphics::shared_memory_unread(n))
        {
            return None;
        }
        let name = graphics::shared_memory(bytes)?;
        self.0.insert(client, name.clone());
        Some(name)
    }

    fn gone(&mut self, client: ClientId) {
        if let Some(name) = self.0.remove(&client) {
            graphics::shared_memory_remove(&name);
        }
    }
}

/// The frames the server keeps: the newest of each image, and what each
/// terminal holds; and the thread that makes each terminal's commands,
/// one batch after another, so they reach each terminal in order.
#[derive(Default, Debug)]
pub struct Frames {
    latest: HashMap<(PaneId, u32), Frame>,
    held: HashMap<ClientId, HashMap<(PaneId, u32), Held>>,
    encoder: Option<std::sync::mpsc::Sender<Batch>>,
}

impl Frames {
    /// A pane gone, with its images: each client's ids of them, to delete.
    fn forget_pane(&mut self, pane: PaneId) -> Vec<(ClientId, u32)> {
        self.latest.retain(|(p, _), _| *p != pane);
        let mut gone = Vec::new();
        for (client, held) in &mut self.held {
            held.retain(|(p, id), _| {
                if *p == pane {
                    gone.push((*client, *id));
                }
                *p != pane
            });
        }
        gone
    }

    /// A client gone, with the shared memory it left unread.
    pub fn forget_client(&mut self, client: ClientId) {
        if self.held.remove(&client).is_some() {
            self.encode(vec![Work::Gone(client)], None);
        }
    }

    /// The jobs handed to the encoder, started the first time, `done` told
    /// once they are sent.
    fn encode(&mut self, jobs: Vec<Work>, done: Option<(oneshot::Sender<Taken>, bool)>) {
        if jobs.is_empty() {
            if let Some((done, swap)) = done {
                let _ = done.send(Some(swap));
            }
            return;
        }
        let encoder = self.encoder.get_or_insert_with(|| {
            let (tx, rx) = std::sync::mpsc::channel::<Batch>();
            std::thread::spawn(move || {
                let mut unread = Unread::default();
                for (jobs, done) in rx {
                    for work in jobs {
                        let (tx, bytes) = match work {
                            Work::Frame(job) => {
                                let bytes = encode(&job, &mut |b| unread.share(job.client, b));
                                (job.tx, bytes)
                            }
                            Work::Delete(tx, id) => (tx, graphics::delete_placed(id)),
                            Work::Gone(client) => {
                                unread.gone(client);
                                continue;
                            }
                        };
                        let _ = tx.send(ServerMsg::Output(bytes));
                    }
                    if let Some((done, swap)) = done {
                        let _ = done.send(Some(swap));
                    }
                }
            });
            tx
        });
        let _ = encoder.send((jobs, done));
    }
}

/// What a terminal taking frames `way`, holding `held` of image `id`, is
/// to be sent of `frame`: the changed rectangles where it holds the frame
/// they were taken from at the same size, else the whole frame.
fn job_for(
    client: ClientId,
    tx: mpsc::UnboundedSender<ServerMsg>,
    way: FramesWay,
    id: u32,
    held: Option<&Held>,
    frame: &Frame,
    patches: Option<&Arc<Patches>>,
) -> Job {
    // Taken as holding no image where it gets each frame as a new one.
    let fits = !way.is_whole() && held.is_some_and(|h| frame.fits(h));
    let patches = patches
        .filter(|p| way != FramesWay::Jpeg && fits && held.is_some_and(|h| h.seq == p.0))
        .cloned();
    Job {
        client,
        tx,
        way,
        id,
        frame: frame.clone(),
        patches,
        fits,
    }
}

/// A job's commands: the changed rectangles, where the terminal holds the
/// frame they were taken from, else the whole frame, as an update where it
/// holds the image at that size, else as a new image; Chrome's JPEG whole
/// for `FramesWay::Jpeg`. A whole frame's pixels go in shared memory
/// `share` makes for a terminal that reads it (`FramesWay::Shared`, and
/// `Whole` where `shared`), else inline, compressed.
fn encode(job: &Job, share: &mut dyn FnMut(&[u8]) -> Option<String>) -> Vec<u8> {
    let (id, frame) = (job.id, &job.frame);
    if job.way == FramesWay::Jpeg {
        return graphics::png_placed(id, frame.cols, frame.rows, &frame.jpeg);
    }
    if let Some(patches) = &job.patches {
        return patches
            .1
            .iter()
            .flat_map(|(r, px)| {
                graphics::frame_update(id, (r.x, r.y), (r.w, r.h), Pixels::Inline(px))
            })
            .collect();
    }
    let name = match job.way {
        FramesWay::Shared | FramesWay::Whole { shared: true } => share(&frame.rgb),
        _ => None,
    };
    let packed;
    let pixels = match &name {
        Some(n) => Pixels::Shared(n),
        None => {
            packed = deflate(&frame.rgb);
            Pixels::Compressed(&packed)
        }
    };
    if job.fits {
        graphics::frame_update(id, (0, 0), frame.size, pixels)
    } else if job.way.is_whole() {
        graphics::frame_again(id, frame.cols, frame.rows, frame.size, pixels)
    } else {
        graphics::frame_new(id, frame.cols, frame.rows, frame.size, pixels)
    }
}

/// Pixels compressed as kitty takes them (`o=z`, zlib), quickly.
fn deflate(bytes: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    let _ = z.write_all(bytes);
    z.finish().unwrap_or_default()
}

impl Server {
    /// A browser view's frame, sent on to every terminal with its pane's tab
    /// in front that takes it, and kept for one that gets sixel and for one
    /// coming to the tab later; `done` told whether it was
    /// (`Taken`) once it is sent.
    pub(super) fn frame_arrived(&mut self, a: Arrived, done: oneshot::Sender<Taken>) {
        let Some(slot) = self.panes.get(&a.pane) else {
            let _ = done.send(None);
            return;
        };
        if !super::passthrough::graphics_allowed(&slot.opts) {
            let _ = done.send(None);
            return;
        }
        let tab = slot.tab;
        let key = (a.pane, a.id);
        if let Some(data) = a.sixel {
            let f = &a.frame;
            let (pane, id, cols, rows) = (a.pane, a.id, f.cols, f.rows);
            self.with(|s: &mut super::sixel::Sixel, _| s.take_frame(pane, id, cols, rows, data));
            // Drawn again only where a terminal draws it as sixel.
            let sixel = |c: &super::server::Client| {
                graphics::for_panes(&c.term) == graphics::Protocol::Sixel
            };
            if self.clients.values().any(sixel) {
                self.dirty_tab(tab);
            }
        }
        let ids: Vec<ClientId> = self.clients.keys().copied().collect();
        // Said of every terminal in the pane's session, sent this frame or
        // passed over, or with another tab in front and coming to this one.
        let session = self.session_of_tab(tab).map(|s| s.name.clone());
        let ways: Vec<FramesWay> = self
            .clients
            .values()
            .filter(|c| Some(&c.session) == session.as_ref())
            .filter_map(|c| graphics::frames_way(&c.term))
            .collect();
        let swap = graphics::cells_switch(&ways);
        let jobs: Vec<Job> = ids
            .into_iter()
            .filter_map(|client| self.frame_to(client, key, &a.frame, a.patches.as_ref()))
            .collect();
        self.frames.latest.insert(key, a.frame);
        let jobs = jobs.into_iter().map(Work::Frame).collect();
        self.frames.encode(jobs, Some((done, swap)));
    }

    /// Whether a client has a pane's tab in front.
    fn has_in_front(&self, client: ClientId, pane: PaneId) -> bool {
        let front = self
            .clients
            .get(&client)
            .and_then(|c| self.session(&c.session))
            .map(|s| s.current);
        front.is_some() && front == self.panes.get(&pane).map(|slot| slot.tab)
    }

    /// One client's share of a frame, by the way its terminal takes them:
    /// none where another tab is in front, it takes no frames, or it is
    /// too far behind (`Backlog`).
    fn frame_to(
        &mut self,
        client: ClientId,
        key: (PaneId, u32),
        frame: &Frame,
        patches: Option<&Arc<Patches>>,
    ) -> Option<Job> {
        if !self.has_in_front(client, key.0) {
            return None;
        }
        let c = self.clients.get(&client)?;
        let way = graphics::frames_way(&c.term)?;
        if !c.backlog.takes_one() {
            return None;
        }
        let held = self.frames.held.entry(client).or_default();
        let job = job_for(
            client,
            c.tx.clone(),
            way,
            key.1,
            held.get(&key),
            frame,
            patches,
        );
        held.insert(key, Held::of(frame));
        Some(job)
    }

    /// A pane gone, or its program replaced: its frames forgotten, and
    /// deleted from each terminal that holds them, which its view's own
    /// deletion, through its pane, reaches only in its session; sent after
    /// any frame of them still being made.
    pub(super) fn frames_pane_gone(&mut self, pane: PaneId) {
        let gone = self.frames.forget_pane(pane);
        let deletes = gone
            .into_iter()
            .filter_map(|(client, id)| {
                Some(Work::Delete(self.clients.get(&client)?.tx.clone(), id))
            })
            .collect();
        self.frames.encode(deletes, None);
    }

    /// A client that may lack the newest frames (just attached, come to
    /// another tab or session, or caught up after frames passed it over) sent
    /// each it doesn't hold whole, so a page that isn't changing shows
    /// there too. A terminal that takes each frame as a new image, caught
    /// up while the page is still changing (its newest frame came within
    /// `STILL_CHANGING`), isn't sent the newest of a pane's images where it
    /// holds one already: the cells show that one, which would be replaced
    /// in place, and the next frame, to the other image, brings it up to
    /// date; it is looked at again once the page would count as idle, when
    /// it is sent all the same, so a page's last frame always arrives.
    pub(super) fn frames_owed(&mut self, client: ClientId) {
        let whole = self
            .clients
            .get(&client)
            .and_then(|c| graphics::frames_way(&c.term))
            .is_some_and(FramesWay::switches);
        let newest = |pane: PaneId| {
            let of_pane = self.frames.latest.iter().filter(|((p, _), _)| *p == pane);
            of_pane.max_by_key(|(_, f)| f.seq).map(|(k, _)| *k)
        };
        let held = self.frames.held.get(&client);
        let mut withheld = false;
        let owed: Vec<((PaneId, u32), Frame)> = self
            .frames
            .latest
            .iter()
            .filter(|(k, _)| self.has_in_front(client, k.0))
            .filter(|(k, f)| held.and_then(|h| h.get(k)).is_none_or(|h| h.seq != f.seq))
            .filter(|(k, f)| {
                let shown_held = held.is_some_and(|h| h.contains_key(k));
                let changing = f.at.elapsed() < STILL_CHANGING;
                let wait = whole && changing && shown_held && newest(k.0) == Some(**k);
                withheld |= wait;
                !wait
            })
            .map(|(k, f)| (*k, f.clone()))
            .collect();
        if withheld {
            self.send_later(STILL_CHANGING, Event::FramesOwed(client));
        }
        let jobs = owed
            .into_iter()
            .filter_map(|(key, frame)| self.frame_to(client, key, &frame, None))
            .map(Work::Frame)
            .collect();
        self.frames.encode(jobs, None);
    }

    /// Each client showing `session` sent the frames it lacks, as
    /// `frames_owed`.
    pub(super) fn frames_owed_in(&mut self, session: &str) {
        let ids: Vec<ClientId> = self
            .clients
            .values()
            .filter(|c| c.session == session)
            .map(|c| c.id)
            .collect();
        for client in ids {
            self.frames_owed(client);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame `w` by `h` of one gray.
    fn plain(w: u32, h: u32, v: u8) -> Vec<u8> {
        vec![v; (w * h * 3) as usize]
    }

    fn paint(rgb: &mut [u8], w: u32, r: Rect, v: u8) {
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                let at = ((y * w + x) * 3) as usize;
                rgb[at..at + 3].fill(v);
            }
        }
    }

    #[test]
    fn a_frame_that_did_not_change_has_nothing_to_send() {
        let a = plain(100, 60, 200);
        assert_eq!(changed(&a, &a.clone(), 100, 60), Changed::Nothing);
    }

    #[test]
    fn a_blinking_cursor_is_one_small_rectangle() {
        let before = plain(800, 600, 255);
        let mut after = before.clone();
        // A caret two pixels wide and 18 tall, across two squares' rows.
        paint(
            &mut after,
            800,
            Rect {
                x: 101,
                y: 30,
                w: 2,
                h: 18,
            },
            0,
        );
        assert_eq!(
            changed(&before, &after, 800, 600),
            Changed::Rects(vec![Rect {
                x: 96,
                y: 16,
                w: 16,
                h: 32
            }])
        );
    }

    #[test]
    fn changes_apart_are_rectangles_apart_and_the_edge_is_cut_to_the_frame() {
        let before = plain(50, 40, 0);
        let mut after = before.clone();
        paint(
            &mut after,
            50,
            Rect {
                x: 0,
                y: 0,
                w: 1,
                h: 1,
            },
            9,
        );
        paint(
            &mut after,
            50,
            Rect {
                x: 49,
                y: 39,
                w: 1,
                h: 1,
            },
            9,
        );
        assert_eq!(
            changed(&before, &after, 50, 40),
            Changed::Rects(vec![
                Rect {
                    x: 0,
                    y: 0,
                    w: 16,
                    h: 16
                },
                Rect {
                    x: 48,
                    y: 32,
                    w: 2,
                    h: 8
                },
            ])
        );
    }

    #[test]
    fn a_frame_mostly_changed_or_in_many_pieces_goes_whole() {
        let before = plain(64, 64, 0);
        assert_eq!(changed(&before, &plain(64, 64, 1), 64, 64), Changed::Whole);
        // Every other square changed: under half the area, too many pieces.
        let (w, h) = (16 * 40, 16 * 4);
        let before = plain(w, h, 0);
        let mut after = before.clone();
        for i in (0..40).step_by(2) {
            paint(
                &mut after,
                w,
                Rect {
                    x: i * 16,
                    y: 0,
                    w: 1,
                    h: 1,
                },
                5,
            );
            paint(
                &mut after,
                w,
                Rect {
                    x: i * 16,
                    y: 32,
                    w: 1,
                    h: 1,
                },
                5,
            );
        }
        assert_eq!(changed(&before, &after, w, h), Changed::Whole);
        assert_eq!(changed(&before, &after[3..], w, h), Changed::Whole);
    }

    fn frame(seq: u64, size: (u32, u32)) -> Frame {
        Frame {
            cols: 10,
            rows: 5,
            size,
            seq,
            rgb: Arc::new(plain(size.0, size.1, 7)),
            jpeg: Arc::from(&b"\xff\xd8jpeg"[..]),
            at: Instant::now(),
        }
    }

    /// What a terminal is sent of `frame`, as `frame_to` decides it and the
    /// encoder makes it.
    fn commands_for(
        way: FramesWay,
        id: u32,
        held: Option<&Held>,
        frame: &Frame,
        patches: Option<&Arc<Patches>>,
        share: &mut dyn FnMut(&[u8]) -> Option<String>,
    ) -> Vec<u8> {
        let (tx, _rx) = mpsc::unbounded_channel();
        encode(
            &job_for(ClientId(1), tx, way, id, held, frame, patches),
            share,
        )
    }

    #[test]
    fn a_terminal_slow_to_read_holds_one_frame_s_shared_memory_removed_once_it_goes() {
        let mut unread = Unread::default();
        let (a, b) = (ClientId(1), ClientId(2));
        let first = unread.share(a, b"rgb").expect("shared");
        assert!(unread.share(a, b"rgb").is_none(), "the last not yet read");
        let other = unread.share(b, b"rgb").expect("another terminal's own");
        // Read (removed by the terminal): the next is shared again.
        graphics::shared_memory_remove(&first);
        let next = unread.share(a, b"rgb").expect("shared again");
        unread.gone(a);
        assert!(!graphics::shared_memory_unread(&next), "removed with it");
        assert!(graphics::shared_memory_unread(&other));
        unread.gone(b);
        assert!(!graphics::shared_memory_unread(&other));
    }

    fn keys(out: &[u8]) -> Vec<String> {
        String::from_utf8_lossy(out)
            .split("\x1b_G")
            .skip(1)
            .filter(|c| !c.starts_with("m="))
            .map(|c| c.split(';').next().unwrap_or("").to_string())
            .collect()
    }

    #[test]
    fn a_terminal_holding_the_frame_before_gets_only_the_rectangles() {
        let now = frame(5, (64, 32));
        let held = Held {
            seq: 4,
            ..Held::of(&now)
        };
        let r = Rect {
            x: 16,
            y: 0,
            w: 16,
            h: 16,
        };
        let patches = Arc::new((4, vec![(r, plain(16, 16, 1))]));
        let mut shared = Vec::new();
        let mut share = |b: &[u8]| {
            shared.push(b.len());
            Some("/sbf1-0".to_string())
        };
        let out = commands_for(
            FramesWay::Shared,
            3,
            Some(&held),
            &now,
            Some(&patches),
            &mut share,
        );
        assert_eq!(
            keys(&out),
            vec!["a=f,r=1,f=24,x=16,y=0,s=16,v=16,q=2,i=3,t=d,m=0"]
        );
        assert!(shared.is_empty(), "a rectangle goes inline");
    }

    #[test]
    fn a_terminal_that_missed_a_frame_or_holds_another_size_gets_it_whole() {
        let now = frame(5, (64, 32));
        let patches = Arc::new((
            4,
            vec![(
                Rect {
                    x: 0,
                    y: 0,
                    w: 16,
                    h: 16,
                },
                plain(16, 16, 1),
            )],
        ));
        let mut share = |_: &[u8]| Some("/sbf1-0".to_string());
        // Missed one: the whole frame onto the image it shows.
        let missed = Held {
            seq: 3,
            ..Held::of(&now)
        };
        let out = commands_for(
            FramesWay::Shared,
            3,
            Some(&missed),
            &now,
            Some(&patches),
            &mut share,
        );
        assert_eq!(
            keys(&out),
            vec!["a=f,r=1,f=24,x=0,y=0,s=64,v=32,q=2,i=3,t=s,m=0"]
        );
        assert!(String::from_utf8_lossy(&out).contains(&crate::util::base64(b"/sbf1-0")));
        // Another size, or none held: a new image.
        let other = Held {
            size: (32, 16),
            ..missed
        };
        for held in [Some(&other), None] {
            let out = commands_for(FramesWay::Inline, 3, held, &now, Some(&patches), &mut share);
            let k = keys(&out);
            assert_eq!(k[0], "a=T,U=1,f=24,s=64,v=32,q=2,i=3,c=10,r=5,o=z,t=d,m=0");
        }
        // Shared memory that couldn't be made: inline, compressed, and read
        // back whole.
        let mut none = |_: &[u8]| None;
        let out = commands_for(FramesWay::Shared, 3, None, &now, None, &mut none);
        assert!(keys(&out)[0].contains(",o=z,t=d,"));
        let packed = String::from_utf8_lossy(&out);
        let data = packed.split(';').nth(1).unwrap().trim_end_matches("\x1b\\");
        let mut unpacked = Vec::new();
        std::io::Read::read_to_end(
            &mut flate2::read::ZlibDecoder::new(
                &crate::util::unbase64(data.as_bytes()).unwrap()[..],
            ),
            &mut unpacked,
        )
        .unwrap();
        assert_eq!(unpacked, *now.rgb);
        // A terminal that may not take kitty's animation: a new image, though
        // it holds the frame before, in shared memory to a Ghostty here.
        for (shared, pixels) in [(false, "o=z,t=d"), (true, "t=s")] {
            let out = commands_for(
                FramesWay::Whole { shared },
                3,
                Some(&Held { seq: 4, ..missed }),
                &now,
                Some(&patches),
                &mut share,
            );
            assert_eq!(
                keys(&out),
                vec![format!(
                    "a=T,U=1,f=24,s=64,v=32,q=2,i=3,c=10,r=5,p=1,{pixels},m=0"
                )]
            );
        }
        // A Ghostty over SSH: a new image too, inline.
        let out = commands_for(
            FramesWay::InPlace,
            3,
            Some(&Held { seq: 4, ..missed }),
            &now,
            Some(&patches),
            &mut share,
        );
        assert_eq!(
            keys(&out),
            vec!["a=T,U=1,f=24,s=64,v=32,q=2,i=3,c=10,r=5,p=1,o=z,t=d,m=0"]
        );
        // Headless: Chrome's JPEG, whole.
        let out = commands_for(
            FramesWay::Jpeg,
            3,
            Some(&missed),
            &now,
            Some(&patches),
            &mut share,
        );
        assert_eq!(
            keys(&out),
            vec!["a=T,U=1,f=100,t=d,q=2,i=3,c=10,r=5,p=1,m=0"]
        );
    }

    #[test]
    fn a_frame_unchanged_goes_no_further_and_a_changed_one_carries_its_rectangles() {
        use image::ImageEncoder;
        let jpeg = |rgb: &[u8]| {
            let mut out = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90)
                .write_image(rgb, 64, 64, image::ExtendedColorType::Rgb8)
                .unwrap();
            Arc::<[u8]>::from(out)
        };
        let white = plain(64, 64, 255);
        let first = arrive(PaneId(1), 3, 8, 4, jpeg(&white), None).expect("a frame");
        assert!(first.patches.is_none(), "the first goes whole");
        assert!(arrive(PaneId(1), 3, 8, 4, jpeg(&white), Some(&first.frame)).is_none());
        let mut dot = white.clone();
        paint(
            &mut dot,
            64,
            Rect {
                x: 40,
                y: 40,
                w: 4,
                h: 4,
            },
            0,
        );
        let next = arrive(PaneId(1), 3, 8, 4, jpeg(&dot), Some(&first.frame)).expect("changed");
        let (after, patches) = &*next.patches.expect("rectangles");
        assert_eq!(*after, first.frame.seq);
        assert!(next.frame.seq > first.frame.seq);
        assert!(!patches.is_empty() && patches.len() <= 4);
        // Other cells: whole.
        let moved = arrive(PaneId(1), 3, 9, 4, jpeg(&dot), Some(&first.frame)).unwrap();
        assert!(moved.patches.is_none());
        assert!(arrive(PaneId(1), 3, 8, 4, Arc::from(&b"not a jpeg"[..]), None).is_none());
    }
}
