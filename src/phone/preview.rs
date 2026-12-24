//! `switchboard phone preview`: the phone app served for developing it,
//! from the clone's `assets/phone/` on 127.0.0.1 alone, over made-up tabs
//! (`demo::phone`), framed at a phone's size, and reloaded as its files
//! are saved. New with the Rust port's phone app; nothing in the tmux
//! version served a page.
//!
//! It is the real app's routes (`web`) with none of what guards them, since
//! nothing here is anyone's: no Tailscale, pairing, cookie, push or
//! phone.json, and nothing read from the state directory. Every route the
//! app calls answers from the made-up data in memory, and what the app
//! does changes only that (`made`), in the core protocol as the server
//! answers it; no tab, server or service is reached. Each app's stream
//! (`/api/connect`) is sent what it follows and what changes in it as the
//! real one is, and ends, `live` false, as the frame's "Server goes
//! offline" is pressed, the next waiting until the server is back.
//!
//! The frame (`/preview`, `preview/frame.*`) shows the app in an iframe at
//! a phone's size, with a keyboard that shortens it, and buttons that
//! change the made-up data. A browser reports a desktop's safe-area insets
//! as 0, so the app's CSS is served with each `env(safe-area-inset-*)` as
//! a variable the frame sets on the app's page. The files are looked at
//! every `LOOK` and the frame told on `/preview/reload` when one changes,
//! which reloads the app on the same tab (its `#<pane>`).

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result};
use axum::Router;
use axum::extract::{DefaultBodyLimit, Path as UrlPath, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::{Value, json};
use switchboard_protocol::PictureId;
use switchboard_protocol::frontend::{FrontendMessage, Wanted};
use switchboard_protocol::server::ServerMessage;
use switchboard_protocol::state::{Holds, Part};
use tokio::sync::{broadcast, mpsc, watch};

use super::relay::{self, AppEvent, Opening};
use super::web::{events_of, picture_file, refused};
use crate::mux::PaneId;
use crate::mux::frontends::making;
use crate::remote::images;
use made::Made;

mod made;

/// The port tried first, so a frame left open finds the next run.
pub const PORT: u16 = 4174;
/// How often the app's files are looked at.
const LOOK: Duration = Duration::from_millis(200);
/// How long a made-up Claude takes to reply to an answer or a message.
const REPLY_AFTER: Duration = Duration::from_secs(3);

/// The real server's policy, but that the frame, from the same origin, may
/// show the app.
const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data: blob:; connect-src 'self'; manifest-src 'self'; worker-src 'self'; frame-ancestors 'self'; base-uri 'none'; form-action 'none'";

/// The app's files served, with their types; `sw.js` is left out, so no
/// service worker of the preview's keeps a copy in the browser.
const FILES: &[(&str, &str)] = &[
    ("index.html", "text/html; charset=utf-8"),
    ("app.js", "text/javascript; charset=utf-8"),
    ("markdown-it.min.js", "text/javascript; charset=utf-8"),
    ("mermaid.min.js", "text/javascript; charset=utf-8"),
    ("app.css", "text/css; charset=utf-8"),
    ("manifest.webmanifest", "application/manifest+json"),
    ("icon.svg", "image/svg+xml"),
    ("icon-180.png", "image/png"),
    ("icon-192.png", "image/png"),
    ("icon-512.png", "image/png"),
];

/// The phone app's files in the Switchboard clone `dir` is in, or why
/// there are none. The app's code runs in your browser, so a checkout
/// holding someone else's code is refused as `switchboard try` refuses it:
/// a PR `wtpr --untrusted` set up always, another unless it is yours or in
/// trusted-dirs.
pub fn assets_dir(dir: &Path) -> Result<PathBuf, String> {
    let top = dir.ancestors().find(|d| d.join(".git").exists());
    let Some(top) = top.filter(|_| crate::dev::is_switchboard_clone(dir)) else {
        return Err(
            "the phone preview is for Switchboard's clone: run it in a checkout of Switchboard"
                .into(),
        );
    };
    if crate::trust::is_untrusted(top) {
        return Err(format!(
            "{} holds a PR wtpr --untrusted set up, whose code runs only sealed",
            top.display()
        ));
    }
    crate::trust::yours_or_listed(&crate::paths::home(), top)?;
    Ok(top.join("assets/phone"))
}

pub struct Preview {
    dir: PathBuf,
    /// The port served on, which a request's Host must name.
    port: u16,
    made: Mutex<Made>,
    /// Told each time something in it changes.
    changed: watch::Sender<()>,
    /// The apps' open streams, by name: what each is said goes to its own.
    streams: Mutex<HashMap<String, mpsc::UnboundedSender<FrontendMessage>>>,
    reload: broadcast::Sender<String>,
}

impl Preview {
    fn made(&self) -> MutexGuard<'_, Made> {
        self.made.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn streams(&self) -> MutexGuard<'_, HashMap<String, mpsc::UnboundedSender<FrontendMessage>>> {
        self.streams.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The build the app is told of: the clone's, or a newer one waiting.
    fn build(&self) -> String {
        let build = build_of(&self.dir);
        match self.made().newer {
            0 => build,
            n => format!("{build}+new{n}"),
        }
    }

    /// `change` made to what is made up, and the streams told.
    fn change<T>(&self, change: impl FnOnce(&mut Made) -> T) -> T {
        let out = change(&mut self.made());
        self.changed.send_replace(());
        out
    }

    /// A made-up Claude's reply to what its tab was given, a moment later,
    /// if it still works on it.
    fn reply_later(self: &Arc<Self>, pane: PaneId) {
        let preview = self.clone();
        let resets = self.made().resets;
        tokio::spawn(async move {
            tokio::time::sleep(REPLY_AFTER).await;
            preview.change(|m| m.resets == resets && m.reply(pane));
        });
    }
}

/// Binds 127.0.0.1 alone: `port` when given, else `PORT` or, taken, any.
pub async fn bind(port: Option<u16>) -> Result<tokio::net::TcpListener> {
    let at = |port| SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    match port {
        Some(port) => tokio::net::TcpListener::bind(at(port))
            .await
            .with_context(|| format!("listening on {}", at(port))),
        None => match tokio::net::TcpListener::bind(at(PORT)).await {
            Ok(listener) => Ok(listener),
            Err(_) => tokio::net::TcpListener::bind(at(0))
                .await
                .context("listening on 127.0.0.1"),
        },
    }
}

/// Serves the app in `dir` on `listener` until the process is stopped.
pub async fn serve(listener: tokio::net::TcpListener, dir: PathBuf) -> Result<()> {
    let (reload, _) = broadcast::channel(16);
    let port = listener.local_addr()?.port();
    let preview = Arc::new(Preview {
        dir,
        port,
        made: Mutex::new(Made::new()),
        changed: watch::Sender::new(()),
        streams: Mutex::default(),
        reload,
    });
    tokio::spawn(look_at_files(preview.clone()));
    axum::serve(listener, routes(preview)).await?;
    Ok(())
}

/// Each file served's name, size and modified time: only those, so an
/// editor's swap or autosave file beside them reloads nothing.
fn files_now(dir: &Path) -> Vec<(&'static str, u64, Option<SystemTime>)> {
    FILES
        .iter()
        .map(|(name, _)| match std::fs::metadata(dir.join(name)) {
            Ok(meta) => (*name, meta.len(), meta.modified().ok()),
            Err(_) => (*name, 0, None),
        })
        .collect()
}

/// The frame told the name of each file served that is saved, added or
/// removed.
async fn look_at_files(preview: Arc<Preview>) {
    let mut before = files_now(&preview.dir);
    loop {
        tokio::time::sleep(LOOK).await;
        let now = files_now(&preview.dir);
        if now != before {
            let changed = now
                .iter()
                .find(|f| !before.contains(f))
                .or_else(|| before.iter().find(|f| !now.contains(f)))
                .map(|f| f.0.to_string())
                .unwrap_or_default();
            let _ = preview.reload.send(changed);
            before = now;
        }
    }
}

fn routes(preview: Arc<Preview>) -> Router {
    Router::new()
        .route("/", get(|s| app_file(s, "index.html")))
        .route("/{file}", get(named_file))
        .route("/preview", get(|| frame("frame.html")))
        .route("/preview/frame.js", get(|| frame("frame.js")))
        .route("/preview/frame.css", get(|| frame("frame.css")))
        .route("/preview/reload", get(reloads))
        .route("/preview/taps", get(taps))
        .route("/preview/panes", get(panes))
        .route("/preview/{what}", post(control))
        .route("/api/me", get(me))
        .route("/api/connect", get(connect))
        .route("/api/say", post(say))
        .route(
            "/api/tabs/{pane}/image",
            post(image).layer(DefaultBodyLimit::max(images::MAX_BYTES)),
        )
        .route("/api/pictures/{id}", get(picture))
        .route("/api/tabs/{pane}/screen", get(screen))
        .route("/api/tabs/{pane}/keys", post(keys))
        .route("/api/disconnect", post(disconnect))
        .fallback(|| async { (StatusCode::NOT_FOUND, "Not here") })
        .layer(middleware::from_fn_with_state(
            preview.clone(),
            loopback_host_only,
        ))
        .layer(middleware::from_fn(super::web::whole_request))
        .layer(middleware::from_fn(headers))
        .with_state(preview)
}

/// Whether a request's Host names this preview on the loopback address,
/// so a page whose own name was pointed at 127.0.0.1 (DNS rebinding)
/// can't read what the app sent, such as an image of yours.
pub fn loopback_host(host: Option<&str>, port: u16) -> bool {
    host.is_some_and(|h| {
        [format!("127.0.0.1:{port}"), format!("localhost:{port}")]
            .iter()
            .any(|ok| h.eq_ignore_ascii_case(ok))
    })
}

async fn loopback_host_only(
    State(preview): State<Arc<Preview>>,
    req: Request,
    next: Next,
) -> Response {
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok());
    if !loopback_host(host, preview.port) {
        return (StatusCode::FORBIDDEN, "Not for this address").into_response();
    }
    next.run(req).await
}

/// The real server's headers, never kept, so a reload reads the files
/// again.
async fn headers(req: Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CSP),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// The app's CSS with the safe area's insets as variables the frame sets.
pub fn with_inset_variables(css: &str) -> String {
    ["top", "right", "bottom", "left"]
        .iter()
        .fold(css.to_string(), |css, side| {
            css.replace(
                &format!("env(safe-area-inset-{side})"),
                &format!("var(--safe-area-inset-{side}, 0px)"),
            )
        })
}

async fn named_file(state: State<Arc<Preview>>, UrlPath(name): UrlPath<String>) -> Response {
    match FILES.iter().find(|(n, _)| *n == name) {
        Some((name, _)) => app_file(state, name).await,
        None => (StatusCode::NOT_FOUND, "Not here").into_response(),
    }
}

/// One of the app's files, read from the clone now.
async fn app_file(State(preview): State<Arc<Preview>>, name: &'static str) -> Response {
    let kind = FILES
        .iter()
        .find(|(n, _)| *n == name)
        .map_or("text/plain", |(_, k)| k);
    match tokio::fs::read(preview.dir.join(name)).await {
        Ok(bytes) if name == "app.css" => (
            [(header::CONTENT_TYPE, kind)],
            with_inset_variables(&String::from_utf8_lossy(&bytes)),
        )
            .into_response(),
        // Stamped with the preview's own build, as the phone server stamps it.
        Ok(bytes) if name == "app.js" => (
            [(header::CONTENT_TYPE, kind)],
            super::build::stamped(&String::from_utf8_lossy(&bytes), &preview.build()),
        )
            .into_response(),
        Ok(bytes) => ([(header::CONTENT_TYPE, kind)], bytes).into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "Not here").into_response(),
    }
}

/// The preview's own build, for the clone whose `assets/phone` is `dir`.
fn build_of(dir: &Path) -> String {
    super::build::of(dir.parent().and_then(Path::parent))
}

async fn frame(name: &'static str) -> Response {
    let (text, kind) = match name {
        "frame.html" => (
            include_str!("preview/frame.html"),
            "text/html; charset=utf-8",
        ),
        "frame.js" => (
            include_str!("preview/frame.js"),
            "text/javascript; charset=utf-8",
        ),
        _ => (include_str!("preview/frame.css"), "text/css; charset=utf-8"),
    };
    ([(header::CONTENT_TYPE, kind)], text).into_response()
}

/// What each tapped push led to so far, for the frame to say.
async fn taps(State(preview): State<Arc<Preview>>) -> Response {
    axum::Json(json!({"taps": preview.made().taps})).into_response()
}

/// The panes of the made-up tabs, for the frame to tap a push for one.
async fn panes(State(preview): State<Arc<Preview>>) -> Response {
    axum::Json(json!({"panes": preview.made().panes()})).into_response()
}

/// The name of each file saved, as server-sent events.
async fn reloads(State(preview): State<Arc<Preview>>) -> Response {
    let rx = preview.reload.subscribe();
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(name) => {
                    return Some((
                        Ok::<_, std::convert::Infallible>(SseEvent::default().data(name)),
                        rx,
                    ));
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    });
    Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response()
}

fn said(words: impl Into<String>) -> Response {
    axum::Json(json!({"said": words.into()})).into_response()
}

/// What the real server answers while Switchboard's can't be reached.
fn offline() -> Response {
    refused(StatusCode::SERVICE_UNAVAILABLE, relay::DOWN)
}

fn no_tab() -> Response {
    refused(StatusCode::NOT_FOUND, "no such Claude tab")
}

/// The frame's buttons: a tab starts waiting, a reply arrives, the server
/// goes offline and comes back, autopilot reaches its spend limit, a new
/// build waits (for the frame's tap on a push), the data starts again.
async fn control(State(preview): State<Arc<Preview>>, UrlPath(what): UrlPath<String>) -> Response {
    match what.as_str() {
        "wait" => match preview.change(Made::start_waiting) {
            Some(number) => said(format!("Tab {number} started waiting")),
            None => refused(StatusCode::CONFLICT, "every tab already needs you"),
        },
        "reply" => preview.change(|m| match m.first_working() {
            Some((pane, number)) => {
                m.reply(pane);
                said(format!("Tab {number} replied"))
            }
            None => refused(
                StatusCode::CONFLICT,
                "no tab is working: answer or message one first",
            ),
        }),
        "offline" => {
            preview.change(|m| m.live = false);
            said("The server is offline")
        }
        "online" => {
            preview.change(|m| m.live = true);
            said("The server is back")
        }
        "limit" => {
            preview.change(Made::reach_limit);
            said("Autopilot reached its spend limit")
        }
        // Not sent on the stream, as a page iOS froze hears nothing: the
        // app learns of it as it comes back (or at the stream's next look).
        "newer" => {
            preview.made().newer += 1;
            said("A new build is waiting")
        }
        "reset" => {
            preview.change(Made::start_again);
            said("The made-up tabs are as they started")
        }
        _ => (StatusCode::NOT_FOUND, "Not here").into_response(),
    }
}

async fn me(State(preview): State<Arc<Preview>>, headers: HeaderMap) -> Response {
    // What a tapped push led to, said where the real server's phone.log
    // would, and kept for the frame to show.
    if let Some(tap) = headers
        .get(super::tap::HEADER)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| super::tap::line("preview", h))
    {
        eprintln!("phone preview: {tap}");
        preview.made().taps.push(tap);
    }
    axum::Json(json!({
        "paired": true,
        "revoked": false,
        "device": "preview",
        "computer": "preview",
        "color": super::identity::color("preview"),
        "build": preview.build(),
    }))
    .into_response()
}

/// Disconnect this phone, answered with the device's own name alone and
/// refused for another's, as the real route is; the preview stays paired.
async fn disconnect(axum::Json(body): axum::Json<Value>) -> Response {
    if body["device"] != "preview" {
        return refused(StatusCode::FORBIDDEN, "a phone can disconnect only itself");
    }
    said("Disconnected from preview (the preview stays paired)")
}

/// An app's stream, as the real route opens one.
async fn connect(State(preview): State<Arc<Preview>>, uri: Uri) -> Response {
    let Some(opening) = super::web::opening_of(&uri) else {
        return refused(StatusCode::BAD_REQUEST, "it doesn't say what it follows");
    };
    let (give, take) = mpsc::channel(16);
    tokio::spawn(feed(preview, opening, give));
    events_of(take)
}

/// Fills an app's stream until the app goes or the server goes offline.
async fn feed(preview: Arc<Preview>, opening: Opening, out: mpsc::Sender<String>) {
    let name = preview.change(|m| m.name_of_stream());
    let (tell, told) = mpsc::unbounded_channel();
    preview.streams().insert(name.clone(), tell);
    let ended = follow(&preview, &name, opening.parts, told, out);
    ended.await;
    preview.streams().remove(&name);
}

/// The parts an app follows, each as it was last sent.
type Followed = Vec<(Part, Option<Holds>)>;

async fn follow(
    preview: &Arc<Preview>,
    name: &str,
    parts: Vec<Part>,
    mut told: mpsc::UnboundedReceiver<FrontendMessage>,
    out: mpsc::Sender<String>,
) -> Option<()> {
    let build_now = || {
        let preview = preview.clone();
        async move {
            let build = tokio::task::spawn_blocking(move || preview.build());
            build.await.ok()
        }
    };
    let live = |live| AppEvent {
        live: Some(live),
        ..AppEvent::default()
    };
    let mut build = build_now().await?;
    let first = AppEvent {
        stream: Some(name.to_string()),
        build: Some(build.clone()),
        screen: Some(true),
        live: None,
    };
    out.send(first.text()).await.ok()?;
    let mut changed = preview.changed.subscribe();
    if !preview.made().live {
        out.send(live(false).text()).await.ok()?;
        while !preview.made().live {
            tokio::select! {
                changed = changed.changed() => changed.ok()?,
                () = out.closed() => return None,
            }
        }
    }
    let mut follows: Followed = Vec::new();
    let mut messages = vec![ServerMessage::Welcome(preview.made().welcome())];
    messages.extend(followed(&preview.made(), &mut follows, parts));
    let mut look = tokio::time::interval(super::build::LOOK);
    loop {
        if !messages.is_empty() {
            let texts = messages.drain(..).map(|m| serde_json::to_string(&m));
            let texts: Vec<String> = texts.collect::<Result<_, _>>().ok()?;
            out.send(relay::said_event(&texts)).await.ok()?;
        }
        tokio::select! {
            message = told.recv() => match message? {
                FrontendMessage::Follow { parts, .. } => {
                    messages.extend(followed(&preview.made(), &mut follows, parts));
                }
                message => {
                    let answered = preview.change(|m| m.answer(message));
                    let Some((message, replies)) = answered else { continue };
                    messages.push(message);
                    if let Some(pane) = replies {
                        preview.reply_later(pane);
                    }
                }
            },
            changed = changed.changed() => {
                changed.ok()?;
                if !preview.made().live {
                    return out.send(live(false).text()).await.ok();
                }
                messages.extend(changes(&preview.made(), &mut follows));
            }
            _ = look.tick() => {
                let now = build_now().await?;
                if now != build {
                    build = now;
                    let event = AppEvent { build: Some(build.clone()), ..AppEvent::default() };
                    out.send(event.text()).await.ok()?;
                }
            }
            () = out.closed() => return None,
        }
    }
}

/// The parts followed from now on, each new one sent whole.
fn followed(made: &Made, follows: &mut Followed, parts: Vec<Part>) -> Option<ServerMessage> {
    let mut whole = Vec::new();
    let was = std::mem::take(follows);
    for part in parts {
        let kept = was.iter().find(|(p, _)| *p == part);
        let is = match kept {
            Some((_, is)) => is.clone(),
            None => {
                let is = made.held(&part);
                whole.extend(is.clone());
                is
            }
        };
        follows.push((part, is));
    }
    (!whole.is_empty()).then_some(ServerMessage::State {
        change: 0,
        parts: whole,
    })
}

/// What changed in the parts followed since they were last sent.
fn changes(made: &Made, follows: &mut Followed) -> Vec<ServerMessage> {
    let mut changes = Vec::new();
    for (part, was) in follows {
        let Some(is) = made.held(part) else { continue };
        if let Some(was) = was {
            changes.extend(making::changes(was, &is));
        }
        *was = Some(is);
    }
    let changes = changes.into_iter();
    changes
        .map(|to| ServerMessage::Changed {
            change: 0,
            to: Box::new(to),
        })
        .collect()
}

/// What an app says, taken by its own stream, as the real route takes it.
async fn say(State(preview): State<Arc<Preview>>, axum::Json(body): axum::Json<Value>) -> Response {
    let Ok(message) = serde_json::from_value::<FrontendMessage>(body["message"].clone()) else {
        return refused(StatusCode::BAD_REQUEST, "that couldn't be read");
    };
    if !preview.made().live {
        return offline();
    }
    let stream = body["stream"].as_str().unwrap_or_default();
    let is_told = preview
        .streams()
        .get(stream)
        .is_some_and(|tell| tell.send(message).is_ok());
    match is_told {
        true => axum::Json(json!({"ok": true})).into_response(),
        false => refused(StatusCode::GONE, "its connection has ended"),
    }
}

/// The made-up tab a path names, while the server is reached.
fn pane_of(preview: &Preview, number: &str) -> Result<PaneId, Box<Response>> {
    let mut made = preview.made();
    if !made.live {
        return Err(Box::new(offline()));
    }
    let pane = number.parse().ok().map(PaneId);
    pane.filter(|pane| made.tab(*pane).is_some())
        .ok_or_else(|| Box::new(no_tab()))
}

/// An image the app sent, for a message to name by the id answered.
async fn image(
    State(preview): State<Arc<Preview>>,
    UrlPath(n): UrlPath<String>,
    body: axum::body::Bytes,
) -> Response {
    if let Err(refused) = pane_of(&preview, &n) {
        return *refused;
    }
    match preview.made().keep_image(&body) {
        Ok(id) => axum::Json(json!({"id": id})).into_response(),
        Err(why) => refused(StatusCode::BAD_REQUEST, &why),
    }
}

async fn picture(State(preview): State<Arc<Preview>>, UrlPath(id): UrlPath<String>) -> Response {
    let wanted = Wanted::Picture {
        picture: PictureId(id),
    };
    match preview.made().reply_to(&wanted) {
        Ok(reply) => picture_file(reply),
        Err(why) => refused(StatusCode::NOT_FOUND, &why),
    }
}

async fn screen(State(preview): State<Arc<Preview>>, UrlPath(n): UrlPath<String>) -> Response {
    let pane = match pane_of(&preview, &n) {
        Ok(pane) => pane,
        Err(refused) => return *refused,
    };
    match preview.made().screen(pane) {
        Some(screen) => axum::Json(screen).into_response(),
        None => no_tab(),
    }
}

async fn keys(
    State(preview): State<Arc<Preview>>,
    UrlPath(n): UrlPath<String>,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    let pane = match pane_of(&preview, &n) {
        Ok(pane) => pane,
        Err(refused) => return *refused,
    };
    let text = body["text"].as_str().unwrap_or_default();
    let names = body["keys"].as_array().into_iter().flatten();
    let names = names.filter_map(Value::as_str).map(str::to_string);
    let names: Vec<String> = names.collect();
    let answered = preview.change(|m| match body["enter"] == true {
        true => m.send_typed(pane, text),
        false => m.keys(pane, &names, text),
    });
    if answered == Some(true) {
        preview.reply_later(pane);
    }
    said("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_safe_area_inset_becomes_a_variable() {
        let css = with_inset_variables(
            "a { padding: env(safe-area-inset-top) 0 env(safe-area-inset-bottom); top: calc(12px + env(safe-area-inset-top)); }",
        );
        assert!(!css.contains("env("), "{css}");
        assert_eq!(css.matches("var(--safe-area-inset-top, 0px)").count(), 2);
        assert!(css.contains("var(--safe-area-inset-bottom, 0px)"));
    }

    #[test]
    fn outside_switchboards_clone_it_says_what_it_is_for() {
        let dir = std::env::temp_dir();
        let why = assets_dir(&dir).unwrap_err();
        assert!(why.contains("Switchboard's clone"), "{why}");
    }

    #[test]
    fn the_app_and_its_icons_are_served_but_not_its_service_worker() {
        let names: Vec<&str> = FILES.iter().map(|(n, _)| *n).collect();
        for name in ["index.html", "app.js", "app.css", "icon-180.png"] {
            assert!(names.contains(&name), "{name}");
        }
        assert!(!names.contains(&"sw.js"));
    }

    /// Mermaid, which app.js loads itself as a page first holds a diagram,
    /// is served as the app's other files are.
    #[test]
    fn mermaid_is_served() {
        assert!(FILES.contains(&("mermaid.min.js", "text/javascript; charset=utf-8")));
        let app = include_str!("../../assets/phone/app.js");
        assert!(app.contains("src: \"/mermaid.min.js\""));
    }

    #[test]
    fn every_file_the_page_loads_is_served() {
        let names: Vec<&str> = FILES.iter().map(|(n, _)| *n).collect();
        let page = include_str!("../../assets/phone/index.html");
        let loaded: Vec<&str> = page
            .split(['"', '\''])
            .filter_map(|part| part.strip_prefix('/'))
            .filter(|path| !path.is_empty() && !path.contains(['/', ' ']))
            .collect();
        assert!(loaded.contains(&"markdown-it.min.js"), "{loaded:?}");
        for path in loaded {
            assert!(
                names.contains(&path),
                "{path} is loaded by index.html but not served"
            );
        }
    }

    #[test]
    fn only_a_loopback_host_on_its_port_is_answered() {
        assert!(loopback_host(Some("127.0.0.1:4174"), 4174));
        assert!(loopback_host(Some("localhost:4174"), 4174));
        assert!(!loopback_host(Some("evil.example:4174"), 4174));
        assert!(!loopback_host(Some("127.0.0.1:4175"), 4174));
        assert!(!loopback_host(None, 4174));
    }
}
