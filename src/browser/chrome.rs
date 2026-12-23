//! The browser view's page in Chrome: started, given its size, asked things,
//! and closed, on a thread of its own, whose updates reach the view on its
//! one channel (`view::In`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tokio::sync::mpsc::UnboundedSender;

use super::cdp::{self, Ask};
use super::view::In;
use super::zoom::Size;

/// This computer's Chrome started for the views, or found running.
fn launch(size: Size) -> Result<cdp::Launched, String> {
    let chrome = cdp::find_chrome().ok_or(cdp::NEEDS_CHROME)?;
    cdp::launch(&chrome, &super::profile_dir(), size.device)
}

/// The view's page in Chrome, which may be closed and started again.
pub(super) struct Chrome {
    tx: Sender<In>,
    /// Counts the times it was started.
    pub nth: u32,
    pub open: bool,
    /// The size the page was last given.
    size: Option<Size>,
    /// Whether the page is drawn once it has loaded, asked again as it starts.
    pub shown: bool,
    asks: UnboundedSender<Ask>,
    /// The last page's thread.
    task: Option<JoinHandle<()>>,
    /// Whether that thread is still starting Chrome.
    starting: Arc<AtomicBool>,
}

impl Chrome {
    pub fn closed(tx: Sender<In>, shown: bool) -> Chrome {
        Chrome {
            tx,
            nth: 0,
            open: false,
            size: None,
            shown,
            asks: tokio::sync::mpsc::unbounded_channel().0,
            task: None,
            starting: Arc::default(),
        }
    }

    /// Gives the page its size where it has changed.
    pub fn fit(&mut self, size: Size) {
        if self.open && self.size != Some(size) {
            self.size = Some(size);
            self.ask(Ask::Resize(size));
        }
    }

    /// Asks the page something; nothing while it is closed.
    pub fn ask(&self, ask: Ask) {
        let _ = self.asks.send(ask);
    }

    /// Starts Chrome, or finds it running, and opens the page, on the page's
    /// thread, once the last page has closed; why it couldn't be is said in
    /// the header, the view still hearing the server.
    pub fn start(&mut self, address: String, size: Size) {
        let before = self.task.take();
        let start = move || {
            if let Some(before) = before {
                let _ = before.join();
                cdp::wait_closed(&super::profile_dir());
            }
            launch(size)
        };
        self.run(start, address, size);
    }

    /// The page driven on a runtime of its own in the Chrome `launch`
    /// gives, its updates sent to the view.
    fn run(
        &mut self,
        launch: impl FnOnce() -> Result<cdp::Launched, String> + Send + 'static,
        address: String,
        size: Size,
    ) {
        let (asks, asked) = tokio::sync::mpsc::unbounded_channel::<Ask>();
        self.asks = asks;
        self.ask(Ask::Shown(self.shown));
        self.nth += 1;
        (self.open, self.size) = (true, Some(size));
        let (nth, tx) = (self.nth, self.tx.clone());
        let starting = Arc::new(AtomicBool::new(true));
        self.starting = starting.clone();
        self.task = Some(std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Couldn't start the view's runtime".to_string());
            let launched = launch();
            starting.store(false, Ordering::Relaxed);
            match launched.and_then(|l| Ok((l, rt?))) {
                Ok((l, rt)) => {
                    rt.block_on(cdp::drive(l.ws, l.launched, address, size, asked, |u| {
                        let _ = tx.send(In::Page(nth, u));
                    }));
                }
                Err(e) => {
                    let _ = tx.send(In::Unstarted(nth, e));
                }
            }
        }));
    }

    /// Closes the page, and Chrome with the last view's; nothing more is
    /// heard from it.
    pub fn close(&mut self) {
        self.ask(Ask::Close { grace: false });
        self.open = false;
        self.nth += 1;
    }

    /// Waits for the page asked to close to have, 2 seconds at most once
    /// Chrome has started, since one left as it starts would hold the
    /// profile, and as long as a start may take at most.
    pub fn wait_closed(&self) {
        let now = Instant::now();
        let (mut until, last) = (now + Duration::from_secs(2), now + cdp::START_TIMEOUT);
        while self.task.as_ref().is_some_and(|t| !t.is_finished()) && Instant::now() < until {
            if self.starting.load(Ordering::Relaxed) {
                until = (Instant::now() + Duration::from_secs(2)).min(last);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
