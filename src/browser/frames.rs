//! The view's side of its frames' channel (src/mux/frames.rs): each JPEG
//! Chrome's screencast sends, the newest kept while one is on its way,
//! sent to the server on a connection of its own, at most one a
//! `cdp::FRAME_GAP` and the next only once the server has answered the
//! one before, which it does once the frame is sent on, so frames never
//! pile up between the view and the server (and the server passes over a
//! terminal that falls behind, src/mux/frames.rs's `Backlog`).
//!
//! The cells show one of two images (`ids`): a frame of the size and cells
//! the shown image has goes to it, and the server sends the terminals only
//! what changed onto it, with no moment empty; a frame of another size
//! (the page resized, or sharp again after a scroll's half-size frames)
//! goes to the other, and the cells are switched to it once the server
//! has answered, by when it is on its way to the terminals, ahead of the
//! cells (`heard`). While the server says a terminal showing the pane
//! takes each frame as a new image (`mux::frames::SWAP`), every frame goes
//! to the other image that way, so the image shown is never replaced.
//!
//! A server that ended (a new build after `switchboard upgrade`, whose
//! connection the old one's process took with it) is tried again a
//! second on, the last frame sent again once a connection opens, since a
//! page that isn't changing sends none; one too old to take the frames
//! (it closes the channel before answering) is tried again only when a
//! new frame comes. The server says on it, too, when only native clients
//! show the tab, so that the view closes Chrome and starts it again after,
//! and where one took the page (src/mux/native), so the connection is
//! opened before any frame and kept, and tried again, while Chrome is
//! closed (`rest`) or the page isn't drawn (`paused`). Meanwhile each frame
//! goes through the pane as before, as a PNG kitty picture
//! (`graphics::png_placed`), always to the image the cells don't show and
//! at most one a `FALLBACK_GAP`, so the workspace has drawn the cells'
//! switch before the next replaces the image they left.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::cdp;
use crate::mux::graphics;
use crate::mux::proto::{self, ClientMsg, ServerMsg, ToView};

/// How long the server has to answer a frame before its connection is
/// taken as gone.
const LOST_AFTER: Duration = Duration::from_secs(2);

/// How long after a connection couldn't open one is tried again.
const RETRY: Duration = Duration::from_secs(1);

/// The least time between two frames sent through the pane, longer than
/// the workspace takes to draw a pane's output.
const FALLBACK_GAP: Duration = Duration::from_millis(50);

/// What the server said on a connection, numbered by the connection, so
/// what an old one says once another has opened is passed over.
#[derive(Debug, PartialEq, Eq)]
pub enum Heard {
    /// The frame sent was answered, and, where the server said, whether a
    /// terminal takes each frame as a new image (`mux::frames::SWAP`).
    Taken(u64, Option<bool>),
    /// The connection closed.
    Closed(u64),
    /// What the server tells the view.
    View(ToView),
}

/// A frame's size in pixels and the cells it fills.
type Look = (u16, u16, (u32, u32));

/// The frames on their way to the server.
pub struct Frames {
    pane: String,
    /// The connection and its number.
    conn: Option<(UnixStream, u64)>,
    opened: u64,
    /// When a connection is tried again, after one couldn't open.
    retry_at: Instant,
    /// The two images the cells show in turn, and which they show.
    pub ids: [u32; 2],
    pub shown: usize,
    /// The size and cells of each image as last sent.
    looks: [Option<Look>; 2],
    /// A frame sent and not yet answered: when, and the image the cells
    /// switch to once it is.
    in_flight: Option<(Instant, Option<usize>)>,
    /// When the last frame was sent.
    written: Instant,
    /// The newest frame not yet sent.
    waiting: Option<Vec<u8>>,
    /// The last frame sent, sent again on a new connection.
    last: Option<Vec<u8>>,
    /// The newest frame, owed to the channel while it is down: sent once a
    /// connection opens again, whether or not the page sends another, so a
    /// new server (after `switchboard upgrade`) has it for a terminal
    /// coming to the session later.
    owed: Option<Vec<u8>>,
    /// Whether the connection has answered a frame, and whether the last
    /// one closed before it did: a server too old for the channel, owed
    /// nothing, so an idle page isn't drawn through the pane again each
    /// retry.
    answered: bool,
    refused: bool,
    /// Whether a terminal takes each frame as a new image, as the server
    /// last said: each frame then goes to the image the cells don't show,
    /// and they switch to it, so the picture never blanks while it loads.
    swap: bool,
    /// Whether Chrome is closed (`rest`).
    resting: bool,
    /// Whether the page isn't drawn, nobody having the tab in front: the
    /// server's word to draw it again is waited for.
    pub paused: bool,
    /// Whether this connection's server has said where the tab's page is,
    /// so it takes where the page went on it; one from before it did would
    /// close the connection at it.
    pub counts: bool,
    /// Whether this connection's server has said the window that shows the
    /// view, so it takes a zoom changed (`zoomed`), as above.
    pub windows: bool,
    heard: Arc<dyn Fn(Heard) + Send + Sync>,
}

impl Frames {
    /// The frames of the view in `pane` (its `SWITCHBOARD_PANE`), drawn on
    /// `ids`, `heard` told what the server says.
    pub fn new(pane: String, ids: [u32; 2], heard: Arc<dyn Fn(Heard) + Send + Sync>) -> Frames {
        let long_ago = Instant::now()
            .checked_sub(FALLBACK_GAP)
            .unwrap_or_else(Instant::now);
        Frames {
            pane,
            conn: None,
            opened: 0,
            retry_at: long_ago,
            ids,
            shown: 0,
            looks: [None, None],
            in_flight: None,
            written: long_ago,
            waiting: None,
            last: None,
            owed: None,
            answered: false,
            refused: false,
            swap: false,
            resting: false,
            paused: false,
            counts: false,
            windows: false,
            heard,
        }
    }

    /// Chrome closed, or started again: while it is closed no frame is sent
    /// and the connection is kept open for the server's word alone.
    pub fn rest(&mut self, resting: bool) {
        self.resting = resting;
        (self.waiting, self.last, self.owed) = (None, None, None);
    }

    /// Tells the server where the page went, `moves` of a native client's
    /// taken by then; false with no connection that takes it.
    pub fn went(&mut self, address: &str, moves: u64) -> bool {
        if !self.counts {
            return false;
        }
        let went = ClientMsg::Went {
            address: address.to_string(),
            moves,
        };
        self.conn
            .as_mut()
            .is_some_and(|(stream, _)| stream.write_all(&proto::encode_client(&went)).is_ok())
    }

    /// Tells the server the site's zoom was changed, for the other views.
    pub fn zoomed(&mut self) {
        if self.windows
            && let Some((stream, _)) = &mut self.conn
        {
            let _ = stream.write_all(&proto::encode_client(&ClientMsg::Zoomed));
        }
    }

    /// A frame Chrome sent, in place of one still waiting.
    pub fn take(&mut self, jpeg: Vec<u8>) {
        self.waiting = Some(jpeg);
    }

    /// When the next frame may go, the one on its way counts as lost, or a
    /// connection is tried again for the frame owed it.
    pub fn due(&self) -> Option<Instant> {
        match self.in_flight {
            Some((sent, _)) => Some(sent + LOST_AFTER),
            None => {
                let next = self.waiting.as_ref().map(|_| self.written + self.gap());
                let listens = (self.resting || self.paused) && self.conn.is_none();
                let retry = (listens || self.owed.is_some()).then_some(self.retry_at);
                next.into_iter().chain(retry).min()
            }
        }
    }

    fn gap(&self) -> Duration {
        if self.conn.is_some() {
            cdp::FRAME_GAP
        } else {
            FALLBACK_GAP
        }
    }

    /// Whatever is due done: a frame on its way too long taken as lost, and
    /// the newest frame sent, `cols` by `rows` cells, when its turn has
    /// come. Gives the image the cells switch to now, when they do: a
    /// frame through the pane, written to `out`.
    pub fn tick(&mut self, cols: u16, rows: u16, out: &mut impl Write) -> Option<usize> {
        let now = Instant::now();
        if let Some((sent, _)) = self.in_flight
            && now >= sent + LOST_AFTER
        {
            self.lost();
        }
        // A server that refused the channel is tried again only for a new
        // frame, never for one already drawn through the pane.
        let worth = !self.refused || self.waiting.is_some() || self.resting || self.paused;
        if self.in_flight.is_none() && self.conn.is_none() && now >= self.retry_at && worth {
            self.open();
            // The frame owed the channel goes first, unless a newer waits.
            if self.conn.is_some() {
                let owed = self.owed.take();
                if self.waiting.is_none() {
                    self.waiting = owed;
                }
            }
        }
        if self.in_flight.is_some() || now < self.written + self.gap() {
            return None;
        }
        let jpeg = self.waiting.take()?;
        self.written = now;
        let look = look_of(&jpeg, cols, rows);
        if let Some((stream, _)) = &mut self.conn {
            let target = if !self.swap && look.is_some() && self.looks[self.shown] == look {
                self.shown
            } else {
                1 - self.shown
            };
            let bytes = proto::frame_bytes(self.ids[target], cols, rows, &jpeg);
            if stream
                .write_all(&proto::encode_client(&ClientMsg::Input(bytes)))
                .is_ok()
            {
                self.looks[target] = look;
                self.in_flight = Some((now, (target != self.shown).then_some(target)));
                self.last = Some(jpeg);
                return None;
            }
            // Closed before it answered a frame: a server too old for
            // the channel, as `heard` takes one.
            self.refused = !self.answered;
            self.conn = None;
            self.retry_at = now + RETRY;
        }
        let switched = self.through_pane(&jpeg, cols, rows, out);
        // Counted from when the write ended: a large frame takes tens of
        // milliseconds to pass, and the next written sooner would replace
        // the image the cells were just switched from before the workspace
        // has drawn them, which flickers.
        self.written = Instant::now();
        switched
    }

    /// The frame drawn through the pane, onto the image the cells don't
    /// show, which they switch to now.
    fn through_pane(
        &mut self,
        jpeg: &[u8],
        cols: u16,
        rows: u16,
        out: &mut impl Write,
    ) -> Option<usize> {
        let png = png_of(jpeg)?;
        let target = 1 - self.shown;
        let _ = out.write_all(&graphics::png_placed(self.ids[target], cols, rows, &png));
        self.looks[target] = None;
        self.last = Some(jpeg.to_vec());
        self.owed = (!self.refused).then(|| jpeg.to_vec());
        self.shown = target;
        Some(target)
    }

    /// What the server said: the image the cells switch to now, when a
    /// frame taken asks it.
    pub fn heard(&mut self, heard: Heard) -> Option<usize> {
        match heard {
            Heard::Taken(n, swap) if self.conn.as_ref().is_some_and(|(_, c)| *c == n) => {
                self.answered = true;
                if let Some(swap) = swap {
                    self.swap = swap;
                }
                self.refused = false;
                let (_, switch) = self.in_flight.take()?;
                let to = switch?;
                self.shown = to;
                Some(to)
            }
            Heard::Closed(n) if self.conn.as_ref().is_some_and(|(_, c)| *c == n) => {
                self.refused = !self.answered;
                self.lost();
                None
            }
            _ => None,
        }
    }

    /// The connection gone: the frame on its way, or the last one sent,
    /// sent again once another opens, since the new one holds none.
    fn lost(&mut self) {
        // Shut both ways, so the thread listening on its clone and the
        // server's end see it close rather than wait on it for good.
        if let Some((stream, _)) = self.conn.take() {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
        self.in_flight = None;
        self.retry_at = Instant::now() + RETRY;
        self.looks = [None, None];
        if self.waiting.is_none() {
            self.waiting = self.last.take();
        }
    }

    /// A connection opened, with a thread telling `heard` what it says.
    pub fn open(&mut self) {
        let Ok(mut stream) = UnixStream::connect(crate::mux::socket::socket_path()) else {
            self.retry_at = Instant::now() + RETRY;
            return;
        };
        let first = ClientMsg::Frames {
            pane: self.pane.clone(),
            resting: Some(self.resting),
            pauses: true,
            windows: true,
        };
        let Ok(reader) = stream.try_clone() else {
            self.retry_at = Instant::now() + RETRY;
            return;
        };
        if stream.write_all(&proto::encode_client(&first)).is_err() {
            self.retry_at = Instant::now() + RETRY;
            return;
        }
        self.opened += 1;
        let n = self.opened;
        let heard = self.heard.clone();
        std::thread::spawn(move || listen(reader, n, heard.as_ref()));
        // A new connection's server holds no image: both sent anew.
        self.looks = [None, None];
        self.answered = false;
        self.counts = false;
        self.windows = false;
        self.conn = Some((stream, n));
    }
}

/// What connection `n` says, told to `heard` until it closes.
fn listen(mut reader: impl Read, n: u64, heard: &(dyn Fn(Heard) + Send + Sync)) {
    loop {
        match proto::read_server(&mut reader) {
            Ok(Some(ServerMsg::Reply { code, .. })) => {
                let said = (code != crate::mux::frames::UNSAID)
                    .then_some(code == crate::mux::frames::SWAP);
                heard(Heard::Taken(n, said))
            }
            Ok(Some(ServerMsg::View(said))) => heard(Heard::View(said)),
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => break,
        }
    }
    heard(Heard::Closed(n));
}

/// A frame's size in pixels, from its JPEG's header, with its cells.
fn look_of(jpeg: &[u8], cols: u16, rows: u16) -> Option<Look> {
    let size = image::ImageReader::with_format(io::Cursor::new(jpeg), image::ImageFormat::Jpeg)
        .into_dimensions()
        .ok()?;
    Some((cols, rows, size))
}

/// A JPEG as a PNG, for a frame through the pane.
fn png_of(jpeg: &[u8]) -> Option<Vec<u8>> {
    let image = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg).ok()?;
    let mut out = Vec::new();
    image
        .write_to(&mut io::Cursor::new(&mut out), image::ImageFormat::Png)
        .ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use std::sync::Mutex;

    fn jpeg(w: u32, h: u32) -> Vec<u8> {
        use image::ImageEncoder;
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut out)
            .write_image(
                &vec![128; (w * h * 3) as usize],
                w,
                h,
                image::ExtendedColorType::Rgb8,
            )
            .unwrap();
        out
    }

    fn quiet() -> Arc<dyn Fn(Heard) + Send + Sync> {
        Arc::new(|_| {})
    }

    #[test]
    fn with_no_server_a_frame_goes_through_the_pane_to_the_image_not_shown() {
        let mut f = Frames::new("%1".into(), [10, 11], quiet());
        f.retry_at = Instant::now() + Duration::from_secs(60);
        assert_eq!(f.due(), None);
        f.take(jpeg(16, 8));
        f.take(jpeg(32, 16));
        let mut out = Vec::new();
        assert_eq!(f.tick(4, 2, &mut out), Some(1));
        let said = String::from_utf8_lossy(&out);
        assert!(said.starts_with("\x1b_Ga=T,U=1,f=100,t=d,q=2,i=11,c=4,r=2"));
        assert_eq!(f.shown, 1);
        // The next waits its gap, then goes to the other image.
        f.take(jpeg(32, 16));
        assert_eq!(f.tick(4, 2, &mut Vec::new()), None);
        f.written = Instant::now() - FALLBACK_GAP;
        assert_eq!(f.tick(4, 2, &mut Vec::new()), Some(0));
        // The frame drawn through the pane is owed the channel, tried again
        // when its retry comes though no new frame does.
        assert_eq!(f.due(), Some(f.retry_at));
        // A server that closed the channel before answering a frame (one
        // too old for it) is owed nothing: an idle page stays as drawn.
        f.refused = true;
        f.take(jpeg(32, 16));
        f.written = Instant::now() - FALLBACK_GAP;
        assert_eq!(f.tick(4, 2, &mut Vec::new()), Some(1));
        assert_eq!(f.due(), None);
    }

    #[test]
    fn on_its_channel_a_frame_of_the_same_look_stays_on_the_shown_image() {
        let (mut a, b) = UnixStream::pair().unwrap();
        let mut f = Frames::new("%1".into(), [10, 11], quiet());
        f.conn = Some((b, 1));
        f.take(jpeg(32, 16));
        assert_eq!(
            f.tick(4, 2, &mut Vec::new()),
            None,
            "switched only once taken"
        );
        let sent = proto::read_client(&mut a).unwrap();
        let Some(ClientMsg::Input(bytes)) = sent else {
            panic!("a frame")
        };
        assert_eq!(proto::frame_parts(&bytes).unwrap().0, 11);
        // Nothing more goes until the server answers.
        f.take(jpeg(32, 16));
        f.written = Instant::now() - Duration::from_secs(1);
        assert_eq!(f.tick(4, 2, &mut Vec::new()), None);
        assert_eq!(
            f.heard(Heard::Taken(7, Some(false))),
            None,
            "another connection's"
        );
        assert_eq!(f.heard(Heard::Taken(1, Some(false))), Some(1));
        f.written = Instant::now() - Duration::from_secs(1);
        f.tick(4, 2, &mut Vec::new());
        let Some(ClientMsg::Input(bytes)) = proto::read_client(&mut a).unwrap() else {
            panic!("a frame")
        };
        assert_eq!(proto::frame_parts(&bytes).unwrap().0, 11, "the same image");
        // A terminal that takes each frame as a new image: the next goes to
        // the other image, and the cells switch once it is taken.
        assert_eq!(f.heard(Heard::Taken(1, Some(true))), None, "no switch");
        f.take(jpeg(32, 16));
        f.written = Instant::now() - Duration::from_secs(1);
        f.tick(4, 2, &mut Vec::new());
        let Some(ClientMsg::Input(bytes)) = proto::read_client(&mut a).unwrap() else {
            panic!("a frame")
        };
        assert_eq!(proto::frame_parts(&bytes).unwrap().0, 10, "the other image");
        assert_eq!(f.heard(Heard::Taken(1, Some(true))), Some(0));
        // A frame that went no further says nothing of it: still swapping.
        f.in_flight = Some((Instant::now(), None));
        assert_eq!(f.heard(Heard::Taken(1, None)), None);
        assert!(f.swap);
        // Lost: the last frame waits for the next connection.
        assert_eq!(f.heard(Heard::Closed(1)), None);
        assert!(f.conn.is_none() && f.waiting.is_some());
    }

    #[test]
    fn a_connection_names_its_pane_and_hears_each_answer() {
        let dir = std::env::temp_dir().join(format!("sbf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s");
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let got = Arc::new(Mutex::new(Vec::new()));
        let heard: Arc<dyn Fn(Heard) + Send + Sync> = {
            let got = got.clone();
            Arc::new(move |h| got.lock().unwrap().push(h))
        };
        let reader = UnixStream::connect(&path).unwrap();
        let (mut server, _) = listener.accept().unwrap();
        let taken = proto::encode_server(&ServerMsg::Reply {
            code: 0,
            stdout: Vec::new(),
            stderr: Vec::new(),
        });
        server.write_all(&taken).unwrap();
        drop(server);
        listen(reader, 3, heard.as_ref());
        assert_eq!(
            *got.lock().unwrap(),
            vec![Heard::Taken(3, Some(false)), Heard::Closed(3)]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
