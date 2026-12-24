//! Chrome for the browser view, headless in the view's own profile, and
//! the few DevTools protocol calls the view makes over its WebSocket: a
//! client of its own rather than a crate's, since the view needs only the
//! screencast and its acks, navigating, the history, and the mouse and
//! keys, and the workspace already speaks WebSocket (tokio-tungstenite).
//!
//! `launch` starts Chrome with `--remote-debugging-port=0`, which has it
//! pick a free port and write it into the profile's `DevToolsActivePort`,
//! read back here, so no port is fixed or guessed. `drive` runs on a task
//! of its own: it attaches to the page (`Target.attachToTarget`, flat), sizes
//! it to the pane in pixels, starts the screencast and opens the address,
//! then hands the view each frame Chrome sends (`Update::Frame`, a JPEG),
//! which comes only when the page changes, and the page's title and
//! address as they change, and passes on what the view asks (`Ask`). A
//! frame is acked as soon as it comes, so Chrome renders the next while
//! the view draws this one, and the view draws only the newest it has.
//!
//! Chrome starts with the image views' switches (`--use-mock-keychain`,
//! `--password-store=basic`), the visible window `sign_in` opens on the same
//! profile too, so the cookies a sign-in keeps read back headless, and no
//! keychain is asked for. The headless one runs from a copy of the app, so
//! your own Chrome still opens beside it (`platform::headless_app`). Chrome lets one Chrome at a time use a profile,
//! so the views share one: the first starts it, the others find it by its
//! `DevToolsActivePort`, each opens a page of its own in a window of its
//! own, opened in the background (`new_page`), since a window paints only
//! the page in front of its tabs. On macOS Chrome also counts every such
//! window after the first as covered by it, and a covered page is hidden
//! and sends no frames, so each page is told it has the focus as the view
//! attaches to it (`Emulation.setFocusEmulationEnabled`), which keeps it
//! visible whatever covers it. A page nobody looks at (`Ask::Shown`) is told
//! it hasn't, its screencast stopped, and its window minimized, since the one
//! window nothing covers would go on being painted; the page stays loaded, and
//! its script runs as a hidden tab's does. Nothing is brought forward: activating a page
//! (`Target.activateTarget` or `Page.bringToFront`) brings Chrome to the
//! front of the desktop on macOS, taking the keys from the terminal. A
//! `chrome://` page Chrome opens itself is closed, and the last view to
//! close closes Chrome. Every view is told of every new tab, so each holds
//! only those its own page opened and lets the others go. One started while
//! another Chrome has the profile (the sign-in window still open) hands its
//! address to that one and ends, which `launch` says.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio_tungstenite::tungstenite::Message;

use super::zoom::Size;
use crate::platform::headless_app::HeadlessApp;

/// What Chrome is started with, headless or not: the image views' own
/// (`views::image::render`), keeping the profile from the keychain.
const SWITCHES: [&str; 6] = [
    "--no-first-run",
    "--no-default-browser-check",
    "--disable-extensions",
    "--mute-audio",
    "--use-mock-keychain",
    "--password-store=basic",
];

/// How long Chrome may take to say where its DevTools listen.
pub(super) const START_TIMEOUT: Duration = Duration::from_secs(20);

/// How long a Chrome on this computer may take to open a DevTools
/// connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// What the view says when Chrome ended as it started.
pub const PROFILE_BUSY: &str = "Chrome ended as it started: the browser view's profile is open in another Chrome (the sign-in one?). Quit that Chrome (⌘Q, not only its window) and open the page again";

/// What the view says with no Chrome to run.
pub const NEEDS_CHROME: &str =
    "The browser view needs Google Chrome or Chromium, and neither is installed";

/// The views' Chrome: the WebSocket its DevTools listen on, and whether
/// this view started it.
pub struct Launched {
    pub ws: String,
    pub launched: bool,
}

/// Chrome on this computer, found as the image views find it.
pub fn find_chrome() -> Option<PathBuf> {
    crate::views::image::render::find_chrome()
}

/// The profile's folder made, readable only by you.
fn make_profile(profile: &Path) -> Result<(), String> {
    std::fs::create_dir_all(profile)
        .map_err(|e| format!("Couldn't make {}: {e}", profile.display()))?;
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(profile, std::fs::Permissions::from_mode(0o700));
    no_preloading(profile);
    Ok(())
}

/// The profile's network prediction set to never, as it is read before
/// Chrome starts: a page's speculation rules otherwise prefetch and
/// prerender the pages it names, requests made past the interception that
/// holds the page to the addresses the view opens. Merged into the
/// profile's own preferences, which nothing else of them changes; one that
/// can't be read is left alone.
fn no_preloading(profile: &Path) {
    let file = profile.join("Default").join("Preferences");
    let mut prefs: serde_json::Value = match std::fs::read_to_string(&file) {
        Ok(text) => match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(_) => return,
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(_) => return,
    };
    let Some(root) = prefs.as_object_mut() else {
        return;
    };
    let net = root.entry("net").or_insert_with(|| json!({}));
    let Some(net) = net.as_object_mut() else {
        return;
    };
    if net.get("network_prediction_options") == Some(&json!(2)) {
        return;
    }
    net.insert("network_prediction_options".into(), json!(2));
    let _ = std::fs::create_dir_all(profile.join("Default"));
    let _ = crate::util::write_atomic(&file, prefs.to_string());
}

/// The DevTools WebSocket `DevToolsActivePort` names: its port on the first
/// line, the browser's path on the second.
pub fn ws_of(active_port: &str) -> Option<String> {
    let mut lines = active_port.lines();
    let port: u16 = lines.next()?.trim().parse().ok()?;
    let path = lines.next()?.trim();
    path.starts_with('/')
        .then(|| format!("ws://127.0.0.1:{port}{path}"))
}

/// The Chrome another view started on the profile, when its DevTools
/// still listen: `DevToolsActivePort`'s socket, its port answering.
fn running(active: &Path) -> Option<String> {
    let text = std::fs::read_to_string(active).ok()?;
    let ws = ws_of(&text)?;
    let port: u16 = text.lines().next()?.trim().parse().ok()?;
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(300)).ok()?;
    Some(ws)
}

/// Waits, for a moment at most, for the views' Chrome to end, once a view
/// that closed its page starts one again: it may have closed Chrome with
/// it, whose DevTools answer a little longer and which holds the profile
/// until it has ended. One whose DevTools go on answering is another
/// view's.
pub fn wait_closed(profile: &Path) {
    let until = Instant::now() + Duration::from_millis(500);
    while running(&profile.join("DevToolsActivePort")).is_some() {
        if Instant::now() >= until {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    profile_free(profile, Duration::from_secs(2));
}

/// The views' one Chrome, headless on the profile: the one another view
/// started, or one started here, its window `size` pixels, once its
/// DevTools listen. It outlives the view that started it, so it is closed
/// with the last view's page (`drive`) rather than with this process.
pub fn launch(chrome: &Path, profile: &Path, size: (u32, u32)) -> Result<Launched, String> {
    use std::os::unix::process::CommandExt;
    make_profile(profile)?;
    let active = profile.join("DevToolsActivePort");
    if let Some(ws) = running(&active) {
        return Ok(Launched {
            ws,
            launched: false,
        });
    }
    let _ = std::fs::remove_file(&active);
    let app = HeadlessApp::of(chrome);
    let mut child = Command::new(&app.program)
        .args(SWITCHES)
        .args([
            "--headless",
            "--hide-scrollbars",
            "--remote-debugging-port=0",
        ])
        // The screencast sends frames at Chrome's own scale, one for every
        // view, so each sizes its page's picture itself (`sized`).
        .arg("--force-device-scale-factor=1")
        // Every frame the page holds says it is Chrome, the bot check's own
        // among them, which the page's override alone doesn't reach.
        .args(agent_of(&app).map(|a| format!("--user-agent={a}")))
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(format!("--window-size={},{}", size.0.max(1), size.1.max(1)))
        .arg("about:blank")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| format!("Couldn't start Chrome ({}): {e}", chrome.display()))?;
    let started = Instant::now();
    loop {
        if let Some(ws) = std::fs::read_to_string(&active)
            .ok()
            .as_deref()
            .and_then(ws_of)
        {
            // Reaped as it ends, while this view lasts.
            std::thread::spawn(move || child.wait());
            return Ok(Launched { ws, launched: true });
        }
        if let Ok(Some(_)) = child.try_wait() {
            // Another view's Chrome, started as this one was, has the
            // profile.
            return running(&active)
                .map(|ws| Launched {
                    ws,
                    launched: false,
                })
                .ok_or_else(|| PROFILE_BUSY.into());
        }
        if started.elapsed() > START_TIMEOUT {
            stop(&mut child);
            return Err("Chrome didn't start its DevTools in time".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Ends a Chrome that didn't start in time, and what it started.
fn stop(child: &mut Child) {
    let pid = child.id() as i32;
    // SAFETY: a signal to the group the view's Chrome leads.
    unsafe {
        libc::kill(-pid, libc::SIGTERM);
    }
    let until = Instant::now() + Duration::from_secs(2);
    while Instant::now() < until {
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    // SAFETY: as above.
    unsafe {
        libc::kill(-pid, libc::SIGKILL);
    }
    let _ = child.wait();
}

/// Counts a request to an address the view opens, in the request audit,
/// but for one to this computer.
pub fn count(url: &str) {
    if let Ok(u) = url::Url::parse(url)
        && let Some(host) = u.host_str()
        && !matches!(host, "localhost" | "127.0.0.1" | "[::1]")
    {
        crate::requests::count(host, "HTTPS", super::SOURCE);
    }
}

/// Opens the view's profile in a visible Chrome window at `url`, for you to
/// sign in, left running on its own.
pub fn sign_in(chrome: &Path, profile: &Path, url: &str) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    make_profile(profile)?;
    // The views' Chrome, closing with their pages, may still hold the
    // profile a moment, or have none left to close it (a view that ended
    // without its page): asked to quit, then given as long again. A
    // Chrome started on a held profile hands its window to the one
    // holding it, which for the headless one opens nothing; a sign-in
    // Chrome still open (no DevTools) opens the window itself.
    let mut handed = false;
    if !profile_free(profile, Duration::from_secs(5)) {
        match running(&profile.join("DevToolsActivePort")) {
            Some(ws) => {
                crate::util::block_on(async {
                    let _ = tokio::time::timeout(Duration::from_secs(3), quit(&ws)).await;
                });
                if !profile_free(profile, Duration::from_secs(5)) {
                    return Err(PROFILE_HELD.into());
                }
            }
            None => handed = true,
        }
    }
    let mut child = Command::new(chrome)
        .args(SWITCHES)
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg("--new-window")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| format!("Couldn't start Chrome ({}): {e}", chrome.display()))?;
    count(url);
    // A Chrome that ends as it starts opened no window of its own: one
    // that couldn't start, or one that handed its window to another.
    let until = Instant::now() + SIGN_IN_SETTLE;
    while Instant::now() < until {
        // A hand-off ends at once and well; anything else is no window.
        if let Ok(Some(status)) = child.try_wait() {
            return if handed && status.success() {
                Ok(())
            } else {
                Err(SIGN_IN_ENDED.into())
            };
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    // Reaped once you quit it, so it leaves no zombie behind.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// How long the sign-in Chrome must keep running to count as having
/// opened its window.
const SIGN_IN_SETTLE: Duration = Duration::from_millis(1500);

/// What sign-in says when its Chrome ended as it started.
const SIGN_IN_ENDED: &str = "Chrome ended as it started, so no sign-in window opened: try again, and quit any Chrome using the browser view's profile first";

/// How long a view closing with no other page open waits before it
/// closes Chrome, for a view starting in its place to open its page.
const CLOSE_GRACE: Duration = Duration::from_millis(1000);

/// What sign-in says when the views' Chrome won't let go of the profile.
pub const PROFILE_HELD: &str = "The browser view's Chrome didn't quit, so its profile can't open in a window: try again in a moment";

/// Whether the profile is free of a Chrome holding it, waiting up to
/// `wait` for one to let go.
pub fn profile_free(profile: &Path, wait: Duration) -> bool {
    let until = Instant::now() + wait;
    while profile_held(profile) {
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

/// Whether a running Chrome holds the profile: its lock names
/// `<host>-<pid>`, and a lock whose Chrome has gone (one killed) is left
/// behind, which Chrome takes over as it starts, so it doesn't count.
fn profile_held(profile: &Path) -> bool {
    let Ok(to) = std::fs::read_link(profile.join("SingletonLock")) else {
        return false;
    };
    let pid = to
        .to_string_lossy()
        .rsplit_once('-')
        .and_then(|(_, pid)| pid.parse::<i32>().ok());
    match pid {
        // SAFETY: signal 0 only asks whether the process is there.
        Some(pid) if pid > 0 => {
            let alive = unsafe { libc::kill(pid, 0) } == 0;
            alive || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
        }
        _ => true,
    }
}

/// Asks the Chrome whose DevTools listen at `ws` to quit; the caller
/// bounds how long it may take.
async fn quit(ws: &str) {
    if let Ok((mut stream, _)) = tokio_tungstenite::connect_async(ws).await {
        let close = json!({ "id": 1, "method": "Browser.close" }).to_string();
        let _ = stream.send(Message::Text(close.into())).await;
        // Its answer, or the connection closing as it quits.
        let _ = tokio::time::timeout(Duration::from_secs(2), stream.next()).await;
    }
}

/// A key as Chrome's `Input.dispatchKeyEvent` takes it.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyPress {
    pub key: String,
    pub code: String,
    pub text: Option<String>,
    pub vk: u32,
    /// Alt 1, Ctrl 2, Meta 4, Shift 8.
    pub modifiers: u32,
}

/// What the view asks of the page.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Navigate(String),
    Back,
    Forward,
    Reload,
    Resize(Size),
    /// A mouse event in CSS pixels: `mousePressed`, `mouseReleased` or
    /// `mouseMoved`, its button (`left`, `right`, `none`) and modifiers.
    Mouse {
        kind: &'static str,
        x: f64,
        y: f64,
        button: &'static str,
        modifiers: u32,
    },
    Wheel {
        x: f64,
        y: f64,
        dy: f64,
    },
    Key(KeyPress),
    /// Text pasted into the page where its cursor is.
    Paste(String),
    /// The CSS cursor of what is at this point, in CSS pixels, asked for
    /// as the mouse moves over the page.
    Hover {
        x: f64,
        y: f64,
    },
    /// What can be clicked, for the link hints (`Update::Hints`), unless
    /// a field of the page is being typed in and a key is given, which
    /// then goes to the page as it was typed.
    Hints {
        or_key: Option<KeyPress>,
    },
    /// What one of Vimium's keys does to the page, unless a field of it
    /// is being typed in, which then gets the key as it was typed.
    Vim {
        key: Vim,
        or_key: KeyPress,
    },
    /// This text found on the page from its top, as it is typed in the
    /// find field (`Update::Found`).
    Find(String),
    /// The text chosen on the page, for the clipboard (`Update::Chosen`),
    /// or, with none chosen (or, when `typed`, a field being typed in),
    /// this key for the page as it was typed.
    Copy {
        or_key: KeyPress,
        /// Whether a field of the page being typed in gets the key
        /// whatever is chosen (y), rather than only with nothing chosen
        /// (C-c).
        typed: bool,
    },
    /// Frames at the view's full size, or at half while you scroll.
    Sharp(bool),
    /// Whether the page is drawn, or kept loaded and hidden, once it has
    /// loaded.
    Shown(bool),
    /// A left click, at this point in CSS pixels.
    Click {
        x: f64,
        y: f64,
    },
    Close {
        /// Whether another view may be starting in its place (the pane hung
        /// up, as switching its page does), so Chrome is left a moment
        /// for it rather than closed with the last page at once.
        grace: bool,
    },
}

/// Whether a field of the page has the keys, set as `typing`.
macro_rules! typing {
    () => {
        r#"
  const a = document.activeElement;
  const typing = !!a && (a.isContentEditable || a.tagName === 'TEXTAREA' || a.tagName === 'SELECT' ||
    (a.tagName === 'INPUT' && !['button', 'submit', 'reset', 'checkbox', 'radio', 'image', 'file', 'color', 'range'].includes(a.type)));"#
    };
}

/// The script that finds what on the page can be clicked and is in sight:
/// whether a field has the keys, and the point of each that takes a click
/// (the middle of its first box, when that is what is on top there) and
/// that box's top left corner, where its label goes.
const HINTS: &str = concat!(
    "(() => {",
    typing!(),
    r#"
  const sel = 'a[href], button, input:not([type=hidden]), textarea, select, summary, label, [role=button], [role=link], [role=tab], [role=checkbox], [role=menuitem], [role=option], [onclick], [tabindex]:not([tabindex="-1"]), [contenteditable=""], [contenteditable=true]';
  const w = innerWidth, h = innerHeight, at = [], seen = new Set();
  for (const e of document.querySelectorAll(sel)) {
    if (e.disabled) continue;
    const r = [...e.getClientRects()].find(r => r.width > 2 && r.height > 2 && r.bottom > 0 && r.right > 0 && r.top < h && r.left < w);
    if (!r) continue;
    const x = Math.min(Math.max((Math.max(r.left, 0) + Math.min(r.right, w)) / 2, 0), w - 1);
    const y = Math.min(Math.max((Math.max(r.top, 0) + Math.min(r.bottom, h)) / 2, 0), h - 1);
    const top = document.elementFromPoint(x, y);
    if (!top || !(e === top || e.contains(top) || top.contains(e))) continue;
    const key = Math.round(x) + ',' + Math.round(y);
    if (seen.has(key)) continue;
    seen.add(key);
    at.push([x, y, Math.max(r.left, 0), Math.max(r.top, 0)]);
  }
  return { typing, at };
})()"#
);

/// The script that gives the text chosen on the page, in a field of it
/// or out of one, empty when none is.
const CHOSEN: &str = concat!(
    "(() => {",
    typing!(),
    r#"
  if (a && (a.tagName === 'TEXTAREA' || a.tagName === 'INPUT') && typeof a.selectionStart === 'number' && a.type !== 'password')
    return { typing, text: a.value.slice(a.selectionStart, a.selectionEnd) };
  return { typing, text: String(getSelection() || '') };
})()"#
);

/// The script that says whether a field of the page has the keys.
const TYPING: &str = concat!("(() => {", typing!(), " return typing; })()");

/// What one of Vimium's keys does to the page.
#[derive(Debug, Clone, PartialEq)]
pub enum Vim {
    /// Nothing, a key that waits for the next (the first `g` of `gg`).
    Nothing,
    /// A scroll by this many CSS pixels, down, as the wheel would over the
    /// page's middle.
    By(f64),
    /// Half the view's height, down or up.
    HalfPage(bool),
    /// To the bottom, or the top.
    End(bool),
    Reload,
    Back,
    Forward,
    /// The find field opened (`/`), with `Update::Find`.
    Find,
    /// The next match of this, or the one before (`n`, `N`).
    Again(String, bool),
}

/// The script that finds text on the page as Chrome's find bar does,
/// choosing the match and scrolling it into sight, going round at the
/// end, from the top when `fresh` (a search being typed), and counts the
/// matches: `{found, matches}`.
fn find(query: &str, back: bool, fresh: bool) -> String {
    let q = serde_json::to_string(query).unwrap_or_else(|_| "''".into());
    format!(
        "(() => {{ const q = {q}; if ({fresh}) getSelection().removeAllRanges(); \
         const found = q !== '' && window.find(q, false, {back}, true, false, false, false); \
         const t = (document.body ? document.body.innerText : '').toLowerCase(), l = q.toLowerCase(); \
         let matches = 0, i = 0; if (l) while ((i = t.indexOf(l, i)) !== -1) {{ matches++; i += l.length; }} \
         return {{ found, matches }}; }})()"
    )
}

/// The script that scrolls to the top or the bottom what scrolls under a
/// point, the page itself when nothing in it does: a page that scrolls a
/// panel of its own (a web app) has the panel scrolled.
fn to_end(x: f64, y: f64, bottom: bool) -> String {
    format!(
        "(() => {{ const root = document.scrollingElement || document.documentElement; \
         let e = document.elementFromPoint({x}, {y}); \
         while (e && e !== root) {{ const s = getComputedStyle(e).overflowY; \
           if ((s === 'auto' || s === 'scroll') && e.scrollHeight > e.clientHeight) break; e = e.parentElement; }} \
         (e || root).scrollTop = {to}; }})()",
        to = if bottom { "1e9" } else { "0" }
    )
}

/// The script that names the CSS cursor of what is at a point of the page,
/// `auto` over a link counted as Chrome draws it, a hand.
fn cursor_at(x: f64, y: f64) -> String {
    format!(
        "(() => {{ const e = document.elementFromPoint({x}, {y}); if (!e) return 'default'; \
         const c = getComputedStyle(e).cursor; \
         if (c !== 'auto') return c; \
         if (e.closest('a[href], button, [role=button], [role=link], summary, label, select')) return 'pointer'; \
         if (e.closest('input, textarea, [contenteditable=\"\"], [contenteditable=true]')) return 'text'; \
         if (getComputedStyle(e).userSelect === 'none') return 'default'; \
         const at = document.caretRangeFromPoint({x}, {y}); \
         const t = at && at.startContainer; \
         if (!t || t.nodeType !== 3 || !t.textContent.trim()) return 'default'; \
         const r = document.createRange(); r.selectNodeContents(t); \
         for (const b of r.getClientRects()) \
           if ({x} >= b.left && {x} <= b.right && {y} >= b.top && {y} <= b.bottom) return 'text'; \
         return 'default'; }})()"
    )
}

/// Where something that can be clicked takes a click, and its top left
/// corner, where its label goes, in CSS pixels.
pub type Clickable = ((f64, f64), (f64, f64));

/// What the page tells the view.
#[derive(Clone, Debug, PartialEq)]
pub enum Update {
    /// A frame as JPEG.
    Frame(Vec<u8>),
    Title(String),
    /// The main frame went to this address.
    Address(String),
    /// Whether there is a page to go back to, and one to go forward to.
    History {
        back: bool,
        forward: bool,
    },
    /// What went wrong, for the view to say.
    Failed(String),
    /// The page finished loading.
    Loaded,
    /// The CSS cursor of what the mouse is over (`pointer` on a link).
    Cursor(String),
    /// Where on the page, in CSS pixels, each thing that can be clicked
    /// and is in sight takes a click, and its top left corner, for the
    /// link hints.
    Hints(Vec<Clickable>),
    /// The text chosen on the page, asked for to copy.
    Chosen(String),
    /// `/` reached the page with no field being typed in: the find field
    /// opens.
    Find,
    /// What finding this text found: whether a match is chosen, and how
    /// many there are.
    Found {
        query: String,
        found: bool,
        matches: usize,
    },
    /// Chrome's connection closed.
    Gone,
}

/// What an answer is to, among the calls whose answers are read.
enum Waiting {
    Targets,
    Created,
    Attached,
    Intercepting,
    Popups,
    Navigated,
    /// The history, to step through by this many entries, or 0 to tell
    /// the view where it stands.
    History(i64),
    Title,
    Cursor,
    /// What can be clicked, or this key for the page when a field of it
    /// is being typed in.
    Hints(Option<KeyPress>),
    /// What finding this text found.
    Found(String),
    /// What a Vimium key does, or this key for the page when a field of
    /// it is being typed in.
    Vim(Vim, KeyPress),
    /// The page's window.
    Window,
    /// The pages open as the view closes.
    /// The pages open as the view closes, asked once more a moment after
    /// the first found none but its own (`true`).
    Closing(bool),
    /// The text chosen, or this key for the page when none is.
    Chosen(KeyPress, bool),
}

/// The connection and the ids of the calls on it.
struct Conn<S> {
    ws: S,
    next: i64,
    session: Option<String>,
    waiting: Vec<(i64, Waiting)>,
    /// The page's window, whose contents are sized to the page.
    window: Option<i64>,
    /// Whether frames come at the view's full size (`Ask::Sharp`).
    sharp: bool,
    /// Whether the page is drawn (`paint`).
    painting: bool,
}

impl<S> Conn<S>
where
    S: futures_util::Sink<Message> + Unpin,
{
    async fn call(&mut self, method: &str, params: Value, on_page: bool, waiting: Option<Waiting>) {
        self.next += 1;
        let mut msg = json!({ "id": self.next, "method": method, "params": params });
        if on_page && let Some(s) = &self.session {
            msg["sessionId"] = Value::String(s.clone());
        }
        if let Some(w) = waiting {
            self.waiting.push((self.next, w));
        }
        let _ = self.ws.send(Message::Text(msg.to_string().into())).await;
    }

    /// A call on another page's session (a new tab held before it loads).
    async fn on(&mut self, session: &str, method: &str, params: Value) {
        self.next += 1;
        let msg =
            json!({ "id": self.next, "method": method, "params": params, "sessionId": session });
        let _ = self.ws.send(Message::Text(msg.to_string().into())).await;
    }

    async fn page(&mut self, method: &str, params: Value) {
        self.call(method, params, true, None).await;
    }

    /// A key pressed and let go on the page.
    async fn key(&mut self, k: &KeyPress) {
        let mut down = json!({
            "type": if k.text.is_some() { "keyDown" } else { "rawKeyDown" },
            "key": k.key, "code": k.code,
            "windowsVirtualKeyCode": k.vk, "nativeVirtualKeyCode": k.vk,
            "modifiers": k.modifiers,
        });
        if let Some(t) = &k.text {
            down["text"] = Value::String(t.clone());
            down["unmodifiedText"] = Value::String(t.clone());
        }
        self.page("Input.dispatchKeyEvent", down).await;
        self.page(
            "Input.dispatchKeyEvent",
            json!({
                "type": "keyUp", "key": k.key, "code": k.code,
                "windowsVirtualKeyCode": k.vk, "nativeVirtualKeyCode": k.vk,
                "modifiers": k.modifiers,
            }),
        )
        .await;
    }

    /// The page drawn at `size`, or hidden: its screencast stopped, and its
    /// window without the focus and minimized, which stops its animations.
    async fn paint(&mut self, on: bool, size: Size) {
        if self.session.is_none() || self.painting == on {
            return;
        }
        self.painting = on;
        if !on {
            self.page("Page.stopScreencast", json!({})).await;
        }
        let focus = json!({ "enabled": on });
        self.page("Emulation.setFocusEmulationEnabled", focus).await;
        if let Some(w) = self.window {
            let bounds = json!({ "windowState": if on { "normal" } else { "minimized" } });
            let window = json!({ "windowId": w, "bounds": bounds });
            self.call("Browser.setWindowBounds", window, false, None)
                .await;
        }
        if on {
            self.sized(size).await;
        }
    }

    /// The page sized, and drawn so; one hidden is once it is drawn again.
    /// It is laid out in its CSS pixels and drawn `scale` times as large, in
    /// a window and a visible size of the picture's device pixels, so it is
    /// sharp at any scale and zoom, whatever another view's is; the mouse is
    /// in the picture's pixels too (`Size::at`).
    async fn sized(&mut self, size: Size) {
        if !self.painting {
            return;
        }
        // Chrome paints its window, less the frame a window has even
        // headless, not the size the page is given: a window of another
        // size sends frames of that size, which the view would draw
        // letterboxed, its labels and clicks off the page.
        if let Some(w) = self.window {
            self.call(
                "Browser.setContentsSize",
                json!({ "windowId": w, "width": size.device.0, "height": size.device.1 }),
                false,
                None,
            )
            .await;
        }
        self.page(
            "Emulation.setDeviceMetricsOverride",
            json!({
                "width": size.css.0,
                "height": size.css.1,
                "deviceScaleFactor": size.scale,
                "scale": size.scale,
                "dontSetVisibleSize": true,
                "mobile": false,
            }),
        )
        .await;
        let visible = json!({ "width": size.device.0, "height": size.device.1 });
        self.page("Emulation.setVisibleSize", visible).await;
        self.screencast(size).await;
    }

    /// The screencast started again, its frames the view's size in device
    /// pixels, or half that while you scroll (`Ask::Sharp`): a quarter
    /// of the bytes to encode, send and draw, stretched over the same cells.
    async fn screencast(&mut self, size: Size) {
        if !self.painting {
            return;
        }
        let (w, h) = if self.sharp {
            size.device
        } else {
            (size.device.0.div_ceil(2), size.device.1.div_ceil(2))
        };
        self.page("Page.stopScreencast", json!({})).await;
        self.page(
            "Page.startScreencast",
            json!({ "format": "jpeg", "quality": QUALITY, "maxWidth": w, "maxHeight": h, "everyNthFrame": 1 }),
        )
        .await;
    }
}

/// The JPEG quality the screencast's frames are encoded at: text stays
/// sharp, and a frame is a tenth of its PNG.
const QUALITY: u32 = 85;

/// The least time between two frames the view sends, about a 60th of a
/// second, so a page that changes all the time costs the workspace sixty
/// frames a second at most.
pub const FRAME_GAP: Duration = Duration::from_millis(16);

/// The user agent a Chrome with a window sends, from its copy's version, else
/// what `chrome --version` prints (`Google Chrome 159.0.8154.108`).
/// Waits two seconds at most, so a Chrome that doesn't answer starts with
/// its own user agent rather than holding the view.
fn agent_of(app: &HeadlessApp) -> Option<String> {
    if let Some(agent) = app.version().as_deref().and_then(agent_for) {
        return Some(agent);
    }
    let mut child = Command::new(&app.program)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // Read on a thread of its own, so a helper Chrome leaves holding its
    // output open can't hold the read past the deadline either.
    let mut out = child.stdout.take()?;
    let (send, read) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // Each line sent as it ends, the first holding a version settling
        // it, so a helper keeping the output open after it doesn't lose it;
        // 4096 bytes at most are read.
        let mut reader = std::io::BufReader::new(std::io::Read::take(&mut out, 4096));
        let mut line = String::new();
        while matches!(std::io::BufRead::read_line(&mut reader, &mut line), Ok(1..)) {
            if let Some(agent) = agent_for(&line) {
                let _ = send.send(agent);
                return;
            }
            line.clear();
        }
    });
    let agent = read.recv_timeout(Duration::from_secs(2));
    let _ = child.kill();
    // Reaped off the view's way too, since even a killed probe may take
    // its time to end.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    agent.ok()
}

/// The reduced user agent Chrome sends, for what `--version` printed.
pub fn agent_for(version: &str) -> Option<String> {
    // The first word shaped as a version (Chromium may add words after it).
    let major = version
        .split_whitespace()
        .find(|w| w.contains('.') && w.split('.').all(|p| p.parse::<u32>().is_ok()))?
        .split('.')
        .next()?;
    Some(format!(
        "Mozilla/5.0 ({}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{major}.0.0.0 Safari/537.36",
        crate::platform::chrome_agent_system()
    ))
}

/// How long a blank tab the view's page opened has to be sent to an
/// address before it is closed: `window.open()` and then an address set
/// once the page has it (from a server, as a checkout or sign-in does),
/// the view's page getting no frames meanwhile. A second in the tests.
const BLANK_GRACE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 10 });

/// How long a page opened with nobody looking has to load before it is
/// hidden all the same.
const LOAD_GRACE: Duration = Duration::from_secs(30);

/// How long a page just loaded is drawn on before it is hidden, so its
/// last picture is of it loaded.
const LOADED_GRACE: Duration = Duration::from_secs(1);

/// `Target.createTarget`'s options for a view's page: a window of its own,
/// so no other view's page is in front of it there, opened in the
/// background, so Chrome isn't brought forward.
fn new_page() -> Value {
    json!({ "url": "about:blank", "newWindow": true, "background": true })
}

/// Drives the page at `ws` until the view closes or Chrome goes: `url`
/// opened at `size`, each update handed to `tell`, each ask passed on.
pub async fn drive(
    ws: String,
    launched: bool,
    url: String,
    size: Size,
    mut asks: UnboundedReceiver<Ask>,
    tell: impl Fn(Update),
) {
    // A Chrome that hangs still takes the connection, and never answers it.
    let connect = tokio_tungstenite::connect_async(ws.as_str());
    let connected = match tokio::time::timeout(CONNECT_TIMEOUT, connect).await {
        Ok(Ok((stream, _))) => Ok(stream),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("it doesn't answer".to_string()),
    };
    let stream = match connected {
        Ok(stream) => stream,
        Err(e) => {
            tell(Update::Failed(format!(
                "Couldn't reach Chrome's DevTools: {e}"
            )));
            tell(Update::Gone);
            return;
        }
    };
    let (sink, mut read) = stream.split();
    let mut conn = Conn {
        ws: sink,
        next: 0,
        session: None,
        waiting: Vec::new(),
        window: None,
        sharp: true,
        painting: true,
    };
    // Whether the page is looked at (`Ask::Shown`), whether it is still
    // loading, and when one not looked at is hidden.
    let (mut shown, mut loading) = (true, true);
    let mut hide_at: Option<tokio::time::Instant> = None;
    let mut size = size;
    let mut target: Option<String> = None;
    let mut startup: Vec<String> = Vec::new();
    // Whether Chrome has answered for the view's page, before which a close
    // waits: its own page couldn't be told from another view's.
    let mut created = false;
    // The close asked for, after which nothing else is.
    let mut closing: Option<bool> = None;
    // When a close Chrome doesn't answer is given up on.
    let mut give_up: Option<tokio::time::Instant> = None;
    let mut main_frame: Option<String> = None;
    conn.call(
        "Target.setDiscoverTargets",
        json!({ "discover": true }),
        false,
        None,
    )
    .await;
    conn.call(
        "Target.getTargets",
        json!({}),
        false,
        Some(Waiting::Targets),
    )
    .await;
    // Whether Chrome holds the page to the addresses the view may open;
    // nothing is navigated to once it wouldn't.
    // None while it is being set up, when an address asked for waits.
    let mut guarded: Option<bool> = None;
    let mut asked: Option<String> = None;
    // New tabs held before they load, by their session: their target, till
    // their first document says where they were going.
    let mut held: std::collections::HashMap<String, String> = Default::default();
    // Held tabs that committed a blank document, by their session: when
    // they're closed unless they ask for an address first.
    let mut blank: std::collections::HashMap<String, tokio::time::Instant> = Default::default();
    // Whether a hover's cursor is being asked, and where the mouse went since.
    let mut hovering = false;
    let mut hover_next: Option<(f64, f64)> = None;
    loop {
        tokio::select! {
            msg = read.next() => {
                let Some(Ok(msg)) = msg else {
                    tell(Update::Gone);
                    return;
                };
                let Message::Text(text) = msg else { continue };
                let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
                if let Some(id) = v.get("id").and_then(Value::as_i64) {
                    let Some(at) = conn.waiting.iter().position(|(w, _)| *w == id) else {
                        continue;
                    };
                    let (_, what) = conn.waiting.remove(at);
                    let result = &v["result"];
                    match what {
                        Waiting::Targets => {
                            // The page Chrome started with, when this view
                            // started Chrome, closed once the view's own is
                            // open, so a Chrome left with no view's page is
                            // one no view uses.
                            if launched {
                                startup = result["targetInfos"]
                                    .as_array()
                                    .into_iter()
                                    .flatten()
                                    .filter(|t| t["type"] == "page")
                                    .filter_map(|t| t["targetId"].as_str().map(str::to_string))
                                    .collect();
                            }
                            conn.call("Target.createTarget", new_page(), false, Some(Waiting::Created)).await;
                        }
                        Waiting::Created => {
                            for id in &startup {
                                conn.call("Target.closeTarget", json!({ "targetId": id }), false, None).await;
                            }
                            if let Some(id) = result["targetId"].as_str() {
                                conn.call("Target.attachToTarget", json!({ "targetId": id, "flatten": true }), false, Some(Waiting::Attached)).await;
                                target = Some(id.to_string());
                            } else {
                                tell(Update::Failed("Chrome wouldn't open a page for the view".into()));
                            }
                            created = true;
                            if let Some(grace) = closing {
                                conn.call("Target.getTargets", json!({}), false, Some(Waiting::Closing(!grace))).await;
                            }
                        }
                        Waiting::Attached => {
                            let Some(session) = result["sessionId"].as_str() else {
                                tell(Update::Failed("Chrome wouldn't let the view reach the page".into()));
                                continue;
                            };
                            conn.session = Some(session.to_string());
                            // Visible, and so painted, even with another
                            // view's window over its own.
                            conn.page("Emulation.setFocusEmulationEnabled", json!({ "enabled": true })).await;
                            conn.page("Page.enable", json!({})).await;
                            if let Some(id) = &target {
                                conn.call("Browser.getWindowForTarget", json!({ "targetId": id }), false, Some(Waiting::Window)).await;
                            }
                            // Every document the page asks for, redirects
                            // included, held until it passes the address
                            // check, and counted.
                            // Nothing is navigated before Chrome has said yes.
                            conn.call("Fetch.enable", json!({ "patterns": [{ "resourceType": "Document", "requestStage": "Request" }] }), true, Some(Waiting::Intercepting)).await;
                        }
                        Waiting::Intercepting | Waiting::Popups if v.get("error").is_some() => {
                            guarded = Some(false);
                            tell(Update::Failed("Chrome wouldn't let the view hold the page to its addresses, so it opens nothing".into()));
                        }
                        Waiting::Intercepting => {
                            // Every new tab (a link to one, a window the
                            // page opens, with its opener or without) held
                            // before it loads, to be opened here; asked of
                            // the browser, since a tab opened without its
                            // opener isn't the page's to attach; only pages,
                            // so frames inside one never wait.
                            conn.call("Target.setAutoAttach", json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true, "filter": [{ "type": "page" }] }), false, Some(Waiting::Popups)).await;
                        }
                        Waiting::Popups => {
                            guarded = Some(true);
                            conn.sized(size).await;
                            let to = asked.take().unwrap_or_else(|| url.clone());
                            conn.call("Page.navigate", json!({ "url": to }), true, Some(Waiting::Navigated)).await;
                        }
                        Waiting::Navigated => {
                            if let Some(e) = result["errorText"].as_str().filter(|e| !e.is_empty()) {
                                tell(Update::Failed(format!("The page didn't load: {e}")));
                            }
                            // One that failed, or went to a place in the
                            // page already open, says nothing more.
                            if result["loaderId"].as_str().is_none() || result["errorText"].is_string() {
                                loading = false;
                                hide_at = (!shown).then(|| tokio::time::Instant::now() + LOADED_GRACE);
                            }
                        }
                        Waiting::Cursor => {
                            hovering = false;
                            if let Some(c) = result["result"]["value"].as_str() {
                                tell(Update::Cursor(c.to_string()));
                            }
                            // Where the mouse went while this was asked.
                            if let Some((x, y)) = hover_next.take() {
                                hovering = true;
                                conn.call("Runtime.evaluate", json!({ "expression": cursor_at(x, y), "returnByValue": true }), true, Some(Waiting::Cursor)).await;
                            }
                        }
                        Waiting::Found(query) => {
                            let v = &result["result"]["value"];
                            tell(Update::Found {
                                query,
                                found: v["found"].as_bool() == Some(true),
                                matches: v["matches"].as_u64().unwrap_or(0) as usize,
                            });
                        }
                        Waiting::Chosen(k, typed) => match result["result"]["value"]["text"].as_str().filter(|t| !t.is_empty()) {
                            _ if typed && result["result"]["value"]["typing"].as_bool() == Some(true) => conn.key(&k).await,
                            Some(text) => tell(Update::Chosen(text.to_string())),
                            None => conn.key(&k).await,
                        },
                        // A failed listing counts no page, so it closes
                        // only this view's, never Chrome under another.
                        Waiting::Closing(_) if !result["targetInfos"].is_array() => {
                            if let Some(id) = &target {
                                conn.call("Target.closeTarget", json!({ "targetId": id }), false, None).await;
                            }
                            return;
                        }
                        Waiting::Closing(again) => {
                            // Chrome closed with the last view's page, else
                            // only this view's. A view whose page is being
                            // switched closes as its new one starts, which
                            // may not have its page yet: a moment later it
                            // has, and Chrome is left running for it.
                            let others = result["targetInfos"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter(|t| t["type"] == "page" && t["targetId"].as_str() != target.as_deref())
                                .filter(|t| !startup.iter().any(|id| t["targetId"] == id.as_str()))
                                .filter(|t| !t["url"].as_str().is_some_and(|u| u.starts_with("chrome")))
                                .filter(|t| !t["targetId"].as_str().is_some_and(|id| held.values().any(|h| h == id)))
                                .count();
                            if others == 0 && !again {
                                tokio::time::sleep(CLOSE_GRACE).await;
                                conn.call("Target.getTargets", json!({}), false, Some(Waiting::Closing(true))).await;
                                continue;
                            }
                            if others == 0 {
                                conn.call("Browser.close", json!({}), false, None).await;
                            } else if let Some(id) = &target {
                                conn.call("Target.closeTarget", json!({ "targetId": id }), false, None).await;
                            }
                            return;
                        }
                        Waiting::Window => {
                            conn.window = result["windowId"].as_i64();
                            if conn.window.is_some() {
                                conn.sized(size).await;
                            }
                        }
                        Waiting::Vim(vim, k) => {
                            if result["result"]["value"].as_bool() == Some(true) {
                                conn.key(&k).await;
                            } else {
                                let (x, y) = (f64::from(size.css.0) / 2.0, f64::from(size.css.1) / 2.0);
                                let (px, py) = size.at(x, y);
                                let wheel = |dy: f64| json!({ "type": "mouseWheel", "x": px, "y": py, "deltaX": 0, "deltaY": dy });
                                match vim {
                                    Vim::Nothing => {}
                                    Vim::By(dy) => conn.page("Input.dispatchMouseEvent", wheel(dy)).await,
                                    Vim::HalfPage(down) => {
                                        let half = f64::from(size.css.1) / 2.0;
                                        conn.page("Input.dispatchMouseEvent", wheel(if down { half } else { -half })).await;
                                    }
                                    Vim::End(bottom) => {
                                        conn.page("Runtime.evaluate", json!({ "expression": to_end(x, y, bottom) })).await;
                                    }
                                    Vim::Reload => conn.page("Page.reload", json!({})).await,
                                    Vim::Find => tell(Update::Find),
                                    Vim::Again(q, back) => {
                                        conn.call("Runtime.evaluate", json!({ "expression": find(&q, back, false), "returnByValue": true }), true, Some(Waiting::Found(q))).await;
                                    }
                                    Vim::Back => conn.call("Page.getNavigationHistory", json!({}), true, Some(Waiting::History(-1))).await,
                                    Vim::Forward => conn.call("Page.getNavigationHistory", json!({}), true, Some(Waiting::History(1))).await,
                                }
                            }
                        }
                        Waiting::Hints(or_key) => {
                            let value = &result["result"]["value"];
                            match or_key {
                                // `f` typed into the page's field, as it was meant.
                                Some(k) if value["typing"].as_bool() == Some(true) => conn.key(&k).await,
                                _ => {
                                    let at = value["at"].as_array().map(|a| {
                                        a.iter().filter_map(|p| Some(((p[0].as_f64()?, p[1].as_f64()?), (p[2].as_f64()?, p[3].as_f64()?)))).collect()
                                    });
                                    tell(Update::Hints(at.unwrap_or_default()));
                                }
                            }
                        }
                        Waiting::Title => {
                            if let Some(t) = result["result"]["value"].as_str().filter(|t| !t.is_empty()) {
                                tell(Update::Title(t.to_string()));
                            }
                        }
                        Waiting::History(by) => {
                            let at = result["currentIndex"].as_i64().unwrap_or(0);
                            let entries = result["entries"].as_array().map_or(0, Vec::len) as i64;
                            if by == 0 {
                                tell(Update::History { back: at > 0, forward: at + 1 < entries });
                            } else {
                                let entry = result["entries"]
                                    .as_array()
                                    .and_then(|e| e.get(usize::try_from(at + by).ok()?))
                                    .and_then(|e| e["id"].as_i64());
                                if let Some(entry) = entry {
                                    conn.page("Page.navigateToHistoryEntry", json!({ "entryId": entry })).await;
                                }
                            }
                        }
                    }
                    continue;
                }
                let params = &v["params"];
                match v["method"].as_str().unwrap_or("") {
                    "Page.screencastFrame" => {
                        use base64::Engine;
                        let id = params["sessionId"].as_i64().unwrap_or(0);
                        let data = params["data"].as_str().unwrap_or("");
                        // Acked at once, so Chrome renders the next while
                        // the view draws this one.
                        conn.page("Page.screencastFrameAck", json!({ "sessionId": id })).await;
                        if let Ok(jpeg) = base64::engine::general_purpose::STANDARD.decode(data) {
                            tell(Update::Frame(jpeg));
                        }
                    }
                    // A new tab held that commits a document with no request
                    // to refuse, which would stay in front of the view's page
                    // in its window and take its frames: a blank one
                    // (`window.open()` with no address) given `BLANK_GRACE`
                    // to be sent somewhere, as a script may do, before it is
                    // closed; any other (a `blob:` or `data:` document)
                    // closed at once, its address taken as a link's.
                    "Page.frameNavigated"
                        if v["sessionId"].as_str().is_some_and(|t| held.contains_key(t))
                            && params["frame"].get("parentId").is_none() =>
                    {
                        let tab = v["sessionId"].as_str().unwrap_or("").to_string();
                        let url = params["frame"]["url"].as_str().unwrap_or("");
                        if url.starts_with("about:") {
                            blank.entry(tab).or_insert_with(|| tokio::time::Instant::now() + BLANK_GRACE);
                        } else if let Some(t) = held.remove(&tab) {
                            blank.remove(&tab);
                            conn.call("Target.closeTarget", json!({ "targetId": t }), false, None).await;
                            match super::check_address(url) {
                                Ok(ok) => conn.call("Page.navigate", json!({ "url": ok }), true, Some(Waiting::Navigated)).await,
                                Err(e) => tell(Update::Failed(e)),
                            }
                        }
                    }
                    "Page.frameNavigated" if v["sessionId"].as_str() == conn.session.as_deref() => {
                        let frame = &params["frame"];
                        if frame.get("parentId").is_none()
                            && let Some(u) = frame["url"].as_str()
                        {
                            main_frame = frame["id"].as_str().map(str::to_string);
                            let part = frame["urlFragment"].as_str().unwrap_or("");
                            tell(Update::Address(format!("{u}{part}")));
                            conn.call("Page.getNavigationHistory", json!({}), true, Some(Waiting::History(0))).await;
                        }
                    }
                    // A route the page changes to itself (the History API).
                    "Page.navigatedWithinDocument" => {
                        if params["frameId"].as_str() == main_frame.as_deref()
                            && let Some(u) = params["url"].as_str()
                        {
                            tell(Update::Address(u.to_string()));
                            conn.call("Page.getNavigationHistory", json!({}), true, Some(Waiting::History(0))).await;
                        }
                    }
                    // A new tab is held before it loads and let go only to
                    // ask for its first document, which is refused, the tab
                    // closed and the address opened here instead, when the
                    // view may open it. A tab already open when the view
                    // started (one Chrome opened itself) is closed.
                    "Target.attachedToTarget"
                        if params["targetInfo"]["type"] == "page"
                            && params["targetInfo"]["targetId"].as_str() != target.as_deref() =>
                    {
                        let id = params["targetInfo"]["targetId"].as_str().unwrap_or("").to_string();
                        // Opened from this view's page (a link names its
                        // opener even with noopener), or another view's
                        // page or new tab, every view being told of each.
                        let ours = target.is_some() && params["targetInfo"]["openerId"].as_str() == target.as_deref();
                        match params["sessionId"].as_str() {
                            Some(tab) if ours && params["waitingForDebugger"] == true => {
                                held.insert(tab.to_string(), id);
                                conn.on(tab, "Fetch.enable", json!({ "patterns": [{ "resourceType": "Document", "requestStage": "Request" }] })).await;
                                conn.on(tab, "Page.enable", json!({})).await;
                                conn.on(tab, "Runtime.runIfWaitingForDebugger", json!({})).await;
                            }
                            None if ours => conn.call("Target.closeTarget", json!({ "targetId": id }), false, None).await,
                            // Another's, let go as it was.
                            Some(tab) => {
                                if params["waitingForDebugger"] == true {
                                    conn.on(tab, "Runtime.runIfWaitingForDebugger", json!({})).await;
                                }
                                conn.call("Target.detachFromTarget", json!({ "sessionId": tab }), false, None).await;
                            }
                            None => {}
                        }
                    }
                    "Fetch.requestPaused"
                        if v["sessionId"].as_str().is_some_and(|t| held.contains_key(t)) =>
                    {
                        let tab = v["sessionId"].as_str().unwrap_or("").to_string();
                        let id = params["requestId"].as_str().unwrap_or("");
                        conn.on(&tab, "Fetch.failRequest", json!({ "requestId": id, "errorReason": "Aborted" })).await;
                        blank.remove(&tab);
                        if let Some(t) = held.remove(&tab) {
                            conn.call("Target.closeTarget", json!({ "targetId": t }), false, None).await;
                        }
                        match super::check_address(params["request"]["url"].as_str().unwrap_or("")) {
                            Ok(ok) => conn.call("Page.navigate", json!({ "url": ok }), true, Some(Waiting::Navigated)).await,
                            Err(e) => tell(Update::Failed(e)),
                        }
                    }
                    // A page Chrome opens itself (chrome://settings/help),
                    // which would take the frames from the view's page in
                    // the window it opens in, closed; a page the view's own
                    // opens is held and closed above.
                    "Target.targetCreated"
                        if params["targetInfo"]["type"] == "page"
                            && params["targetInfo"]["targetId"].as_str() != target.as_deref()
                            && params["targetInfo"]["url"].as_str().is_some_and(|u| u.starts_with("chrome://")) =>
                    {
                        if let Some(id) = params["targetInfo"]["targetId"].as_str() {
                            conn.call("Target.closeTarget", json!({ "targetId": id }), false, None).await;
                        }
                    }
                    "Fetch.requestPaused" => {
                        let id = params["requestId"].as_str().unwrap_or("").to_string();
                        let asked = params["request"]["url"].as_str().unwrap_or("");
                        match super::check_address(asked) {
                            Ok(ok) => {
                                count(&ok);
                                conn.page("Fetch.continueRequest", json!({ "requestId": id })).await;
                            }
                            Err(e) => {
                                tell(Update::Failed(e));
                                conn.page("Fetch.failRequest", json!({ "requestId": id, "errorReason": "BlockedByClient" })).await;
                            }
                        }
                    }
                    // The view's own page sent somewhere, however it was (a
                    // link, back, a reload), and there: hidden only then.
                    "Page.frameStartedLoading" | "Page.frameStoppedLoading"
                        if main_frame.is_some() && params["frameId"].as_str() == main_frame.as_deref() =>
                    {
                        loading = v["method"] == "Page.frameStartedLoading";
                        let grace = if loading { LOAD_GRACE } else { LOADED_GRACE };
                        hide_at = (!shown).then(|| tokio::time::Instant::now() + grace);
                    }
                    // The view's own page only, not a new tab held.
                    "Page.loadEventFired" if v["sessionId"].as_str() == conn.session.as_deref() => {
                        tell(Update::Loaded);
                        // The title the page set, which the target's info
                        // may not carry yet.
                        conn.call("Runtime.evaluate", json!({ "expression": "document.title", "returnByValue": true }), true, Some(Waiting::Title)).await;
                    }
                    "Target.targetInfoChanged" => {
                        let info = &params["targetInfo"];
                        if info["targetId"].as_str() == target.as_deref()
                            && let Some(t) = info["title"].as_str()
                        {
                            tell(Update::Title(t.to_string()));
                        }
                    }
                    // A new tab held that went by itself (a page closing the
                    // window it opened), let go of without a word.
                    "Target.detachedFromTarget"
                        if params["sessionId"].as_str().is_some_and(|t| held.contains_key(t)) =>
                    {
                        let tab = params["sessionId"].as_str().unwrap_or("");
                        held.remove(tab);
                        blank.remove(tab);
                    }
                    // The view's own page going, not a closed new window's.
                    "Target.detachedFromTarget"
                        if params["sessionId"].as_str() == conn.session.as_deref() =>
                    {
                        tell(Update::Gone);
                        return;
                    }
                    // The view's own page's session only: a new tab held and
                    // closed says its render process is gone on its own.
                    "Inspector.detached" if v["sessionId"].as_str() == conn.session.as_deref() => {
                        tell(Update::Gone);
                        return;
                    }
                    _ => {}
                }
            }
            // A blank tab whose grace is over, closed, which the view says.
            () = tokio::time::sleep_until(blank.values().min().copied().unwrap_or_else(tokio::time::Instant::now)), if !blank.is_empty() => {
                let now = tokio::time::Instant::now();
                let due: Vec<String> = blank.iter().filter(|(_, at)| **at <= now).map(|(tab, _)| tab.clone()).collect();
                for tab in due {
                    blank.remove(&tab);
                    if let Some(t) = held.remove(&tab) {
                        conn.call("Target.closeTarget", json!({ "targetId": t }), false, None).await;
                        tell(Update::Failed(format!("A window the page opened wasn't sent anywhere within {} seconds, so it was closed", BLANK_GRACE.as_secs())));
                    }
                }
            }
            () = tokio::time::sleep_until(give_up.unwrap_or_else(tokio::time::Instant::now)), if give_up.is_some() => return,
            () = tokio::time::sleep_until(hide_at.unwrap_or_else(tokio::time::Instant::now)), if hide_at.is_some() => {
                hide_at = None;
                conn.paint(false, size).await;
            }
            ask = asks.recv(), if closing.is_none() => {
                let Some(ask) = ask else { return };
                match ask {
                    // Only while every address the page goes to is checked.
                    Ask::Navigate(u) if guarded.is_none() => asked = Some(u),
                    Ask::Navigate(_) if guarded == Some(false) => tell(Update::Failed("Chrome wouldn't let the view hold the page to its addresses, so it opens nothing".into())),
                    Ask::Navigate(u) => {
                        // Drawn as it loads, so its picture is the new page's.
                        loading = true;
                        hide_at = (!shown).then(|| tokio::time::Instant::now() + LOAD_GRACE);
                        conn.paint(true, size).await;
                        conn.call("Page.navigate", json!({ "url": u }), true, Some(Waiting::Navigated)).await;
                    }
                    Ask::Shown(on) => {
                        shown = on;
                        let grace = if loading { LOAD_GRACE } else { Duration::ZERO };
                        hide_at = (!on).then(|| tokio::time::Instant::now() + grace);
                        if on {
                            conn.paint(true, size).await;
                        }
                    }
                    // One asked at a time, the newest point kept for next.
                    Ask::Hover { x, y } if hovering => hover_next = Some((x, y)),
                    Ask::Hover { x, y } => {
                        hovering = true;
                        conn.call("Runtime.evaluate", json!({ "expression": cursor_at(x, y), "returnByValue": true }), true, Some(Waiting::Cursor)).await;
                    }
                    Ask::Paste(text) => conn.page("Input.insertText", json!({ "text": text })).await,
                    Ask::Back => conn.call("Page.getNavigationHistory", json!({}), true, Some(Waiting::History(-1))).await,
                    Ask::Forward => conn.call("Page.getNavigationHistory", json!({}), true, Some(Waiting::History(1))).await,
                    Ask::Reload => conn.page("Page.reload", json!({})).await,
                    Ask::Resize(s) => {
                        size = s;
                        if conn.session.is_some() {
                            conn.sized(size).await;
                        }
                    }
                    Ask::Mouse { kind, x, y, button, modifiers } => {
                        let (x, y) = size.at(x, y);
                        // The buttons held down as it happens: the one
                        // pressed, or held through a move, none on release.
                        let bit = match button { "left" => 1, "right" => 2, "middle" => 4, _ => 0 };
                        let buttons = if kind == "mouseReleased" { 0 } else { bit };
                        conn.page("Input.dispatchMouseEvent", json!({
                            "type": kind, "x": x, "y": y, "button": button,
                            "buttons": buttons, "clickCount": if kind == "mouseMoved" { 0 } else { 1 },
                            "modifiers": modifiers,
                        })).await;
                    }
                    Ask::Wheel { x, y, dy } => {
                        let (x, y) = size.at(x, y);
                        conn.page("Input.dispatchMouseEvent", json!({
                            "type": "mouseWheel", "x": x, "y": y, "deltaX": 0, "deltaY": dy,
                        })).await;
                    }
                    Ask::Key(k) => conn.key(&k).await,
                    Ask::Hints { or_key } => {
                        conn.call("Runtime.evaluate", json!({ "expression": HINTS, "returnByValue": true }), true, Some(Waiting::Hints(or_key))).await;
                    }
                    Ask::Vim { key, or_key } => {
                        conn.call("Runtime.evaluate", json!({ "expression": TYPING, "returnByValue": true }), true, Some(Waiting::Vim(key, or_key))).await;
                    }
                    Ask::Click { x, y } => {
                        let (x, y) = size.at(x, y);
                        for (kind, buttons) in [("mouseMoved", 0), ("mousePressed", 1), ("mouseReleased", 0)] {
                            conn.page("Input.dispatchMouseEvent", json!({
                                "type": kind, "x": x, "y": y,
                                "button": if kind == "mouseMoved" { "none" } else { "left" },
                                "buttons": buttons, "clickCount": if kind == "mouseMoved" { 0 } else { 1 },
                            })).await;
                        }
                    }
                    // Asked of the browser first, since closing the page
                    // ends the view's session.
                    Ask::Close { grace } => {
                        closing = Some(grace);
                        give_up = Some(tokio::time::Instant::now() + CLOSE_GRACE + Duration::from_secs(4));
                        if created {
                            conn.call("Target.getTargets", json!({}), false, Some(Waiting::Closing(!grace))).await;
                        }
                    }
                    Ask::Find(query) => {
                        conn.call("Runtime.evaluate", json!({ "expression": find(&query, false, true), "returnByValue": true }), true, Some(Waiting::Found(query))).await;
                    }
                    Ask::Copy { or_key, typed } => {
                        conn.call("Runtime.evaluate", json!({ "expression": CHOSEN, "returnByValue": true }), true, Some(Waiting::Chosen(or_key, typed))).await;
                    }
                    Ask::Sharp(sharp) if sharp != conn.sharp => {
                        conn.sharp = sharp;
                        if conn.session.is_some() {
                            conn.screencast(size).await;
                        }
                    }
                    Ask::Sharp(_) => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_is_free_once_its_lock_is_gone() {
        let dir = std::env::temp_dir().join(format!("sb-profile-free-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let lock = dir.join("SingletonLock");
        assert!(profile_free(&dir, Duration::ZERO));
        // A lock whose Chrome is running, this process standing in.
        std::os::unix::fs::symlink(format!("host-{}", std::process::id()), &lock).unwrap();
        assert!(!profile_free(&dir, Duration::from_millis(150)));
        std::fs::remove_file(&lock).unwrap();
        // One left by a Chrome that has gone.
        std::os::unix::fs::symlink(format!("host-{}", i32::MAX), &lock).unwrap();
        assert!(profile_free(&dir, Duration::ZERO));
        std::fs::remove_file(&lock).unwrap();
        assert!(profile_free(&dir, Duration::ZERO));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_devtools_socket_is_read_from_its_file() {
        assert_eq!(
            ws_of("53211\n/devtools/browser/abc-123\n").as_deref(),
            Some("ws://127.0.0.1:53211/devtools/browser/abc-123")
        );
        assert_eq!(ws_of("53211\n"), None);
        assert_eq!(ws_of(""), None);
        assert_eq!(ws_of("x\n/devtools"), None);
    }

    #[test]
    fn chromes_version_gives_its_user_agent() {
        let agent = agent_for("Google Chrome 159.0.8154.108 \n").unwrap();
        assert!(agent.contains("Chrome/159.0.0.0 Safari/537.36"), "{agent}");
        assert!(!agent.contains("Headless"));
        assert!(
            agent_for("Chromium 143.0.7499.109 built on Debian GNU/Linux 12 (bookworm)\n")
                .unwrap()
                .contains("Chrome/143.0.0.0")
        );
        assert_eq!(agent_for("Chromium\n"), None);
        assert_eq!(agent_for(""), None);
    }

    /// A stand-in for Chrome's DevTools: answers what `drive` asks, opens a
    /// `chrome://` page of its own and, once the page is set up, a new tab
    /// from it, and hands back every call it was sent.
    async fn stand_in(
        listener: tokio::net::TcpListener,
        done: tokio::sync::mpsc::UnboundedSender<()>,
    ) -> Vec<Value> {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
        let mut sent = Vec::new();
        let mut closed = std::collections::HashSet::new();
        let page = |id: &str, url: &str, opener: Option<&str>| json!({ "targetId": id, "type": "page", "url": url, "openerId": opener });
        while let Some(Ok(Message::Text(text))) = ws.next().await {
            let v: Value = serde_json::from_str(&text).unwrap();
            let method = v["method"].as_str().unwrap_or("").to_string();
            let result = match method.as_str() {
                "Target.getTargets" => json!({ "targetInfos": [] }),
                "Target.createTarget" => json!({ "targetId": "view" }),
                "Target.attachToTarget" => json!({ "sessionId": "s-view" }),
                "Browser.getWindowForTarget" => json!({ "windowId": 1 }),
                _ => json!({}),
            };
            sent.push(v.clone());
            let _ = ws
                .send(Message::Text(
                    json!({ "id": v["id"], "result": result })
                        .to_string()
                        .into(),
                ))
                .await;
            let event = |m: &str, p: Value| {
                Message::Text(json!({ "method": m, "params": p }).to_string().into())
            };
            match method.as_str() {
                "Target.setDiscoverTargets" => {
                    let _ = ws
                        .send(event(
                            "Target.targetCreated",
                            json!({ "targetInfo": page("help", "chrome://settings/help", None) }),
                        ))
                        .await;
                }
                "Target.setAutoAttach" => {
                    let _ = ws
                        .send(event(
                            "Target.targetCreated",
                            json!({ "targetInfo": page("tab", "about:blank", Some("view")) }),
                        ))
                        .await;
                    // The tabs the page opens: a link's, which asks for its
                    // document; a blank popup sent somewhere later; one left
                    // blank; and a `blob:` one, which asks for nothing.
                    let attached = |tab: &str| {
                        event(
                            "Target.attachedToTarget",
                            json!({ "sessionId": format!("s-{tab}"), "targetInfo": page(tab, "", Some("view")), "waitingForDebugger": true }),
                        )
                    };
                    let on = |tab: &str, m: &str, p: Value| {
                        Message::Text(
                            json!({ "method": m, "sessionId": format!("s-{tab}"), "params": p })
                                .to_string()
                                .into(),
                        )
                    };
                    let committed = |tab: &str, url: &str| {
                        on(
                            tab,
                            "Page.frameNavigated",
                            json!({ "frame": { "id": tab, "url": url } }),
                        )
                    };
                    let paused = |tab: &str, url: &str| {
                        on(
                            tab,
                            "Fetch.requestPaused",
                            json!({ "requestId": tab, "request": { "url": url } }),
                        )
                    };
                    let _ = ws
                        .send(event(
                            "Target.targetCreated",
                            json!({ "targetInfo": page("tab", "about:blank", Some("view")) }),
                        ))
                        .await;
                    for tab in ["tab", "later", "stale", "blob", "gone"] {
                        let _ = ws.send(attached(tab)).await;
                    }
                    for tab in ["later", "stale", "gone"] {
                        let _ = ws.send(committed(tab, "about:blank")).await;
                    }
                    // One the page closes itself.
                    let _ = ws
                        .send(event(
                            "Target.detachedFromTarget",
                            json!({ "sessionId": "s-gone", "targetId": "gone" }),
                        ))
                        .await;
                    let _ = ws
                        .send(committed("blob", "blob:https://example.com/1"))
                        .await;
                    let _ = ws.send(paused("tab", "https://example.com/tab")).await;
                    let _ = ws.send(paused("later", "https://example.com/later")).await;
                }
                "Target.closeTarget" => {
                    let id = v["params"]["targetId"].as_str().unwrap_or("").to_string();
                    closed.insert(id);
                    if ["tab", "later", "stale", "blob"]
                        .iter()
                        .all(|t| closed.contains(*t))
                    {
                        let _ = done.send(());
                    }
                }
                "Browser.close" => break,
                _ => {}
            }
        }
        sent
    }

    /// A Chrome that hangs takes the connection and never answers it.
    #[test]
    fn a_chrome_that_never_answers_is_given_up_on() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let ws = format!("ws://{}", listener.local_addr().unwrap());
        let (_asks, rx) = tokio::sync::mpsc::unbounded_channel();
        let size = Size {
            css: (800, 600),
            scale: 1.0,
            device: (800, 600),
        };
        let told = std::sync::Mutex::new(Vec::new());
        let view = drive(ws, false, "https://example.com/".into(), size, rx, |u| {
            told.lock().unwrap().push(match u {
                Update::Failed(why) => why,
                Update::Gone => "gone".into(),
                _ => "else".into(),
            });
        });
        rt.block_on(async { tokio::time::timeout(Duration::from_secs(60), view).await })
            .unwrap();
        assert_eq!(
            *told.lock().unwrap(),
            [
                "Couldn't reach Chrome's DevTools: it doesn't answer",
                "gone"
            ]
        );
    }

    /// A Chrome just started, asked to close before the view's page is
    /// open: it closes, the page it started with no other view's.
    #[test]
    fn a_close_asked_as_chrome_starts_closes_it() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let sent = rt.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let ws = format!("ws://{}", listener.local_addr().unwrap());
            let chrome = tokio::spawn(async move {
                let (tcp, _) = listener.accept().await.unwrap();
                let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
                let mut targets =
                    vec![json!({ "targetId": "first", "type": "page", "url": "about:blank" })];
                let mut sent = Vec::new();
                while let Some(Ok(Message::Text(text))) = ws.next().await {
                    let v: Value = serde_json::from_str(&text).unwrap();
                    let method = v["method"].as_str().unwrap().to_string();
                    let result = match method.as_str() {
                        "Target.getTargets" => json!({ "targetInfos": targets }),
                        "Target.createTarget" => {
                            targets.push(
                                json!({ "targetId": "view", "type": "page", "url": "about:blank" }),
                            );
                            json!({ "targetId": "view" })
                        }
                        _ => json!({}),
                    };
                    sent.push(method);
                    let answer = json!({ "id": v["id"], "result": result }).to_string();
                    let _ = ws.send(Message::Text(answer.into())).await;
                }
                sent
            });
            let (asks, rx) = tokio::sync::mpsc::unbounded_channel();
            // The view lets go of the page as it asks.
            asks.send(Ask::Close { grace: false }).unwrap();
            drop(asks);
            let size = Size {
                css: (800, 600),
                scale: 1.0,
                device: (800, 600),
            };
            let view = drive(ws, true, "https://example.com/".into(), size, rx, |_| {});
            tokio::time::timeout(Duration::from_secs(60), view)
                .await
                .unwrap();
            chrome.await.unwrap()
        });
        assert!(sent.iter().any(|m| m == "Browser.close"), "{sent:?}");
    }

    #[test]
    fn a_page_opens_in_a_background_window_and_nothing_brings_chrome_forward() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        // The addresses the view was told its page went to, and what failed.
        let told = std::sync::Mutex::new(Vec::<String>::new());
        let sent = rt.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let ws = format!("ws://{}", listener.local_addr().unwrap());
            let (done, mut tab_closed) = tokio::sync::mpsc::unbounded_channel();
            let chrome = tokio::spawn(stand_in(listener, done));
            let (asks, rx) = tokio::sync::mpsc::unbounded_channel();
            let size = Size {
                css: (800, 600),
                scale: 1.0,
                device: (800, 600),
            };
            let view = drive(
                ws,
                false,
                "https://example.com/".into(),
                size,
                rx,
                |u| match u {
                    Update::Address(a) => told.lock().unwrap().push(a),
                    Update::Failed(e) => told.lock().unwrap().push(format!("failed: {e}")),
                    _ => {}
                },
            );
            let close = async {
                tab_closed.recv().await;
                asks.send(Ask::Close { grace: false }).unwrap();
            };
            let _ =
                tokio::time::timeout(Duration::from_secs(60), async { tokio::join!(view, close) })
                    .await;
            chrome.await.unwrap()
        });
        let methods: Vec<&str> = sent.iter().filter_map(|v| v["method"].as_str()).collect();
        let created = sent
            .iter()
            .find(|v| v["method"] == "Target.createTarget")
            .unwrap();
        assert_eq!(created["params"]["newWindow"], true);
        assert_eq!(created["params"]["background"], true);
        assert!(
            sent.iter().any(|v| {
                v["method"] == "Emulation.setFocusEmulationEnabled"
                    && v["sessionId"] == "s-view"
                    && v["params"]["enabled"] == true
            }),
            "the page can be hidden by another view's window: {methods:?}"
        );
        for activating in ["Target.activateTarget", "Page.bringToFront"] {
            assert!(
                !methods.contains(&activating),
                "{activating} sent: {methods:?}"
            );
        }
        let closed = |id: &str| {
            sent.iter()
                .any(|v| v["method"] == "Target.closeTarget" && v["params"]["targetId"] == id)
        };
        assert!(closed("help"), "Chrome's own page left open: {methods:?}");
        // Every tab the page opened closed, the addresses asked for opened
        // in the view instead, and the blob refused.
        for tab in ["tab", "later", "stale", "blob"] {
            assert!(closed(tab), "the page's {tab} tab left open: {methods:?}");
        }
        let navigated: Vec<&str> = sent
            .iter()
            .filter(|v| v["method"] == "Page.navigate")
            .filter_map(|v| v["params"]["url"].as_str())
            .collect();
        assert!(
            navigated.contains(&"https://example.com/tab"),
            "{navigated:?}"
        );
        assert!(
            navigated.contains(&"https://example.com/later"),
            "{navigated:?}"
        );
        let told = told.lock().unwrap();
        assert!(
            told.iter()
                .any(|u| u.starts_with("failed:") && u.contains("blob")),
            "the blob wasn't refused: {told:?}"
        );
        // Said once, for the one left blank, not the one the page closed.
        assert_eq!(
            told.iter()
                .filter(|u| u.contains("wasn't sent anywhere"))
                .count(),
            1,
            "{told:?}"
        );
        assert!(!closed("gone"), "{methods:?}");
        assert!(!told.iter().any(|u| u == "about:blank"), "{told:?}");
        assert!(methods.contains(&"Browser.close"), "{methods:?}");
    }

    /// A page taller than the view, whose title says whether Chrome counts it
    /// as visible.
    const TALL_PAGE: &str = "<!doctype html><title>loading</title>\
            <body style='margin:0;height:200000px;background:repeating-linear-gradient(red 0 50px,blue 50px 100px)'>\
            <script>const say = () => document.title = document.visibilityState;\
            say(); document.addEventListener('visibilitychange', say)</script>";

    /// Answers every request with `page`, one for `/slow` a second later.
    async fn serve_page(listener: tokio::net::TcpListener, page: &'static str) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        while let Ok((mut tcp, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut asked = [0; 4096];
                let _ = tcp.read(&mut asked).await;
                if asked.starts_with(b"GET /slow ") {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                let answer = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
                    page.len()
                );
                let _ = tcp.write_all(answer.as_bytes()).await;
            });
        }
    }

    /// Waits for the page to load, then for it to have sent nothing for a
    /// moment, and scrolls it until it has sent five frames or ten seconds
    /// have gone, giving how many it sent and the last title it had.
    async fn frames_as_it_scrolls(
        asks: &tokio::sync::mpsc::UnboundedSender<Ask>,
        updates: &mut UnboundedReceiver<Update>,
    ) -> (usize, String) {
        let mut title = String::new();
        let mut loaded = false;
        loop {
            let quiet = Duration::from_secs(if loaded { 1 } else { 30 });
            match tokio::time::timeout(quiet, updates.recv()).await {
                Ok(Some(Update::Loaded)) => loaded = true,
                Ok(Some(Update::Title(t))) => title = t,
                Ok(Some(Update::Failed(why))) => panic!("{why}"),
                Ok(Some(_)) => {}
                Ok(None) => panic!("the view ended"),
                Err(_) => break,
            }
        }
        assert!(loaded, "the page never loaded");
        let mut frames = 0;
        let until = Instant::now() + Duration::from_secs(10);
        while frames < 5 && Instant::now() < until {
            let _ = asks.send(Ask::Wheel {
                x: 100.0,
                y: 100.0,
                dy: 120.0,
            });
            tokio::time::sleep(Duration::from_millis(50)).await;
            while let Ok(update) = updates.try_recv() {
                match update {
                    Update::Frame(_) => frames += 1,
                    Update::Title(t) => title = t,
                    _ => {}
                }
            }
        }
        (frames, title)
    }

    /// What a view of a test's own is driven by.
    type Driven = (
        tokio::sync::mpsc::UnboundedSender<Ask>,
        UnboundedReceiver<Update>,
    );

    /// A real headless Chrome of the test's own, in the profile `name`,
    /// where one is installed, closed whatever comes of `test`: given what
    /// opens a view on the page `page` serves, the first with `true`.
    fn in_a_chrome<T, F>(
        name: &str,
        page: &'static str,
        test: impl FnOnce(Box<dyn Fn(bool) -> Driven + Send>) -> F,
    ) -> Option<T>
    where
        T: Send + 'static,
        F: Future<Output = T> + Send + 'static,
    {
        let Some(chrome) = crate::views::image::render::any_chrome() else {
            eprintln!("no Chrome installed, so nothing was tested");
            return None;
        };
        let profile = std::env::temp_dir().join(format!("sb-{name}-{}", std::process::id()));
        let size = Size {
            css: (800, 600),
            scale: 1.0,
            device: (800, 600),
        };
        let ws = match launch(&chrome, &profile, size.device) {
            Ok(l) => l.ws,
            // A Chrome that ends as it starts can't run here (a Linux CI
            // runner's, refused its sandbox); on macOS, where a window
            // covers another, the test has to count.
            Err(why) if why == PROFILE_BUSY && !cfg!(target_os = "macos") => {
                eprintln!("Chrome can't run here, so nothing was tested");
                let _ = std::fs::remove_dir_all(&profile);
                return None;
            }
            Err(why) => panic!("{why}"),
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let seen = rt.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/", listener.local_addr().unwrap());
            tokio::spawn(serve_page(listener, page));
            let to = ws.clone();
            let open = move |launched| {
                let (asks, rx) = tokio::sync::mpsc::unbounded_channel();
                let (tell, updates) = tokio::sync::mpsc::unbounded_channel();
                let tell = move |u| {
                    let _ = tell.send(u);
                };
                tokio::spawn(drive(to.clone(), launched, url.clone(), size, rx, tell));
                (asks, updates)
            };
            let seen = tokio::spawn(test(Box::new(open))).await;
            // Closed whatever came of it, so no Chrome is left running.
            quit(&ws).await;
            seen
        });
        profile_free(&profile, Duration::from_secs(10));
        // Chrome writes in it for a moment more as it ends, making it again,
        // so it is removed until it has stayed gone for a second.
        let until = Instant::now() + Duration::from_secs(10);
        let mut gone = Instant::now();
        while gone.elapsed() < Duration::from_secs(1) && Instant::now() < until {
            if profile.exists() {
                let _ = std::fs::remove_dir_all(&profile);
                gone = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Some(seen.unwrap())
    }

    /// A page's updates read until `take` gives something of one.
    async fn until<T>(
        updates: &mut UnboundedReceiver<Update>,
        what: &str,
        mut take: impl FnMut(Update) -> Option<T>,
    ) -> T {
        let read = async {
            loop {
                let update = updates.recv().await.expect("the view ended");
                if let Update::Failed(why) = &update {
                    panic!("{why}");
                }
                if let Some(taken) = take(update) {
                    return taken;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(60), read)
            .await
            .unwrap_or_else(|_| panic!("never {what}"))
    }

    /// Two views of one Chrome, on screens of two scales: at each zoom each
    /// has a picture of its cells' size with the button where its scale puts
    /// it, sharp, its label and a click land on it, it scrolls as far as
    /// asked, and the page is laid out again without loading again.
    #[test]
    fn a_page_is_drawn_and_clicked_in_place_at_every_scale_and_zoom() {
        const BUTTON: &str = "<!doctype html><body style='margin:0;background:white;height:20000px'>\
            <button style='position:fixed;left:40px;top:40px;width:20px;height:20px;background:red;border:0'></button>\
            <script>const born = Math.floor(Math.random() * 1e9);\
            const say = (what) => history.replaceState(null, '', '#' + [what, innerWidth, devicePixelRatio, born].join('_'));\
            say('loaded'); addEventListener('mousedown', e => say('down_' + Math.round(e.clientX) + '_' + Math.round(e.clientY)));\
            addEventListener('scrollend', () => say('at_' + Math.round(scrollY)));\
            </script>";
        in_a_chrome("scales", BUTTON, |open| async move {
            let (first, mut from_first) = open(true);
            let (second, mut from_second) = open(false);
            let mut born = [String::new(), String::new()];
            let last = |a: &str| a.rsplit('_').next().unwrap().to_string();
            born[0] = last(&until_says(&mut from_first, "loaded").await);
            born[1] = last(&until_says(&mut from_second, "loaded").await);
            for zoom in [0.5, 1.0, 2.0, 5.0] {
                for (view, screen) in [(0, 1.0), (1, 2.0)] {
                    let (asks, updates) = if view == 0 {
                        (&first, &mut from_first)
                    } else {
                        (&second, &mut from_second)
                    };
                    let scale = screen * zoom;
                    let device = (1200u32, 800u32);
                    let css = |d: u32| (f64::from(d) / scale) as u32;
                    let size = Size {
                        css: (css(device.0), css(device.1)),
                        scale,
                        device,
                    };
                    asks.send(Ask::Resize(size)).unwrap();
                    // The button's edges are where they are to be, each a
                    // pixel either side of it apart in color.
                    let at = |css: f64, by: f64| (css * scale + by) as u32;
                    until(updates, &format!("drawn at {scale}"), |u| {
                        let Update::Frame(jpeg) = u else { return None };
                        let image = image::load_from_memory(&jpeg).unwrap().to_rgb8();
                        let red = |x: u32, y: u32| {
                            let p = image.get_pixel(x, y);
                            p[0] > 150 && p[1] < 110
                        };
                        let middle = at(50.0, 0.0);
                        (image.dimensions() == device
                            && red(at(40.0, 2.0), middle)
                            && !red(at(40.0, -3.0), middle)
                            && red(middle, at(60.0, -3.0))
                            && !red(middle, at(60.0, 2.0)))
                        .then_some(())
                    })
                    .await;
                    asks.send(Ask::Hints { or_key: None }).unwrap();
                    let hint = until(updates, "labeled", |u| match u {
                        Update::Hints(at) => at.first().copied(),
                        _ => None,
                    })
                    .await;
                    assert_eq!(hint, ((50.0, 50.0), (40.0, 40.0)), "at {scale}");
                    let ((x, y), _) = hint;
                    asks.send(Ask::Click { x, y }).unwrap();
                    let said = format!("down_50_50_{}_{scale}_{}", size.css.0, born[view]);
                    until_says(updates, &said).await;
                    // Another click elsewhere, so the next says itself anew.
                    asks.send(Ask::Click { x: 5.0, y: 5.0 }).unwrap();
                    until_says(updates, "down_5_5").await;
                    // A turn of the wheel, half the view and the top, each
                    // in CSS pixels at any scale.
                    let half = size.css.1 / 2;
                    let vim = |key| Ask::Vim {
                        key,
                        or_key: KeyPress {
                            key: "j".into(),
                            code: "KeyJ".into(),
                            text: Some("j".into()),
                            vk: 74,
                            modifiers: 0,
                        },
                    };
                    for (ask, to) in [
                        (Ask::Wheel { x, y, dy: 60.0 }, 60),
                        (vim(Vim::HalfPage(true)), 60 + half),
                        (vim(Vim::By(-60.0)), half),
                        (vim(Vim::End(false)), 0),
                    ] {
                        asks.send(ask).unwrap();
                        let at = until_says(updates, "at_").await;
                        assert!(
                            at.contains(&format!("#at_{to}_")),
                            "to {to} at {scale}: {at}"
                        );
                    }
                }
            }
        });
    }

    /// Two views in one real headless Chrome: on macOS the first one's
    /// window covers the second's.
    #[test]
    fn a_second_view_s_page_sends_frames_as_it_scrolls() {
        let seen = in_a_chrome("two-views", TALL_PAGE, |open| async move {
            let (first, mut from_first) = open(true);
            let (second, mut from_second) = open(false);
            let one = frames_as_it_scrolls(&first, &mut from_first).await;
            let two = frames_as_it_scrolls(&second, &mut from_second).await;
            (one, two)
        });
        let Some((first, second)) = seen else {
            return;
        };
        for (which, (frames, title)) in [("first", first), ("second", second)] {
            assert_eq!(title, "visible", "the {which} page");
            assert!(frames >= 5, "the {which} page sent {frames} frames");
        }
    }

    /// Reads a view's updates until its page says `what` after its address's
    /// #, where a page may say what it likes as it changes, and gives it.
    async fn until_says(updates: &mut UnboundedReceiver<Update>, what: &str) -> String {
        let read = async {
            loop {
                match updates.recv().await {
                    Some(Update::Address(a)) if a.contains(&format!("#{what}")) => return a,
                    Some(Update::Failed(why)) => panic!("{why}"),
                    Some(_) => {}
                    None => panic!("the view ended"),
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(60), read)
            .await
            .unwrap_or_else(|_| panic!("never said {what}"))
    }

    /// Reads a view's updates for `secs` seconds: how many are frames.
    async fn frames_in(updates: &mut UnboundedReceiver<Update>, secs: u64) -> usize {
        let until = tokio::time::Instant::now() + Duration::from_secs(secs);
        let mut frames = 0;
        while let Ok(update) = tokio::time::timeout_at(until, updates.recv()).await {
            frames += usize::from(matches!(update, Some(Update::Frame(_))));
        }
        frames
    }

    /// Reads a view's updates until its page says it is hidden: how many
    /// frames came once it had loaded.
    async fn frames_once_loaded(updates: &mut UnboundedReceiver<Update>) -> usize {
        let read = async {
            let (mut loaded, mut frames) = (false, 0);
            loop {
                match updates.recv().await {
                    Some(Update::Loaded) => loaded = true,
                    Some(Update::Frame(_)) if loaded => frames += 1,
                    Some(Update::Address(a)) if a.contains("#hidden") => return frames,
                    Some(_) => {}
                    None => panic!("the view ended"),
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(60), read)
            .await
            .expect("never hidden")
    }

    /// Two views on a page that moves without end, the first's window over
    /// the second's: each stops while hidden, and goes on where it was.
    #[test]
    fn a_page_nobody_looks_at_stops_until_it_is_shown_and_keeps_its_place() {
        const MOVING: &str = "<!doctype html><title>moving</title>\
            <body style='margin:0;height:9000px'><input id=i><img src=/slow>\
            <div id=d style='position:fixed;top:0;width:99px;height:99px'></div><script>\
            let n = 0;\
            const say = () => history.replaceState(null, '', '#' + [document.visibilityState, scrollY, i.value, n].join('-'));\
            const step = () => { n++; d.style.background = n % 2 ? 'red' : 'blue'; requestAnimationFrame(step); };\
            scrollTo(0, 1200); i.value = 'typed'; say(); step();\
            document.addEventListener('visibilitychange', say);</script>";
        in_a_chrome("hidden-views", MOVING, |open| async move {
            // The second opened with nobody looking: drawn, then hidden once
            // it has loaded.
            let (first, mut from_first) = open(true);
            until_says(&mut from_first, "visible-1200-typed").await;
            let (second, mut from_second) = open(false);
            second.send(Ask::Shown(false)).unwrap();
            until_says(&mut from_second, "hidden-1200-typed").await;
            assert!(frames_in(&mut from_first, 2).await > 5, "the one shown");
            first.send(Ask::Shown(false)).unwrap();
            for (asks, updates) in [(&first, &mut from_first), (&second, &mut from_second)] {
                for _ in 0..2 {
                    asks.send(Ask::Shown(false)).unwrap();
                    frames_in(updates, 1).await;
                    assert_eq!(frames_in(updates, 1).await, 0, "hidden, it still draws");
                    asks.send(Ask::Shown(true)).unwrap();
                    until_says(updates, "visible-1200-typed").await;
                    assert!(frames_in(updates, 2).await > 5, "shown, it stays still");
                }
                // Its animation, not only its pictures, stops.
                asks.send(Ask::Shown(false)).unwrap();
                let left = until_says(updates, "hidden-1200-typed").await;
                frames_in(updates, 2).await;
                asks.send(Ask::Shown(true)).unwrap();
                let back = until_says(updates, "visible-1200-typed").await;
                let step = |t: &str| t.rsplit('-').next().unwrap().parse::<u32>().unwrap();
                assert!(step(&back) - step(&left) < 10, "{left}, then {back}");
                // Left as it loads again, it is drawn until it has.
                asks.send(Ask::Reload).unwrap();
                until_says(updates, "visible-1200-typed-0").await;
                asks.send(Ask::Shown(false)).unwrap();
                assert!(frames_once_loaded(updates).await > 0, "hidden as it loaded");
            }
        });
    }
}

#[cfg(test)]
mod preloading {
    #[test]
    fn the_profile_never_predicts_and_keeps_its_other_preferences() {
        let dir = std::env::temp_dir().join(format!("sb-browser-prefs-{}", std::process::id()));
        let file = dir.join("Default").join("Preferences");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, r#"{"profile":{"name":"x"},"net":{"other":1}}"#).unwrap();
        super::no_preloading(&dir);
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(v["net"]["network_prediction_options"], 2);
        assert_eq!(v["net"]["other"], 1);
        assert_eq!(v["profile"]["name"], "x");
        // One it can't read is left as it was.
        std::fs::write(&file, "not json").unwrap();
        super::no_preloading(&dir);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "not json");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
