//! `switchboard phone run`: the phone app served over HTTPS on this
//! computer's tailnet addresses alone, never on 127.0.0.1 or 0.0.0.0, so
//! only a tailnet peer reaches it and neither `tailscale serve` nor Funnel
//! can proxy to it; with the certificate `tailscale cert` issues for its
//! `*.ts.net` name, through rustls; axum over hyper for the routes.
//!
//! Every request passes `guard` first (`gate`): its address's `whois`, the
//! owner and a listed device, then, but for the page's own files and
//! pairing, the cookie the device was paired with, and for a write the
//! app's own `Origin`. A refusal is a 403 with a page that says nothing of
//! who is allowed (board 169), and a line in this process's log saying
//! why. Each request is read before it is answered, whole once admitted and
//! a little of it when refused. No response allows another origin (no CORS
//! headers), and each carries a strict Content-Security-Policy.
//!
//! What the app shows and does goes past here in the core protocol
//! (`relay`): each open app has a connection to Switchboard's server of its
//! own, whose messages come as server-sent events on `/api/connect` and
//! which it answers on `/api/say`. The server says what a phone sees and
//! may do, and refuses the rest (src/mux/frontends/limits.rs). Beside it
//! are a picture from the phone's photo library, handed to the server to be
//! kept until a message names it, the pictures sent and shown, read of the
//! server by the process's own connection, a Claude tab's screen and the keys pressed
//! in it, asked for with commands that refuse a pane not running Claude
//! (a pane is taken only when the server lists it as a Claude tab's), and
//! the phone disconnecting itself (asked about first in the app): its own
//! pairing and push subscriptions taken away here, as `switchboard phone
//! revoke` does, and never another device's.
//!
//! A connection of the process's own follows the tabs with no app open: a
//! tab starting to wait, or a tab's reminder coming due, sends a Web Push
//! naming it.

use crate::mux::socket;
use crate::settings::Key;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use aws_lc_rs::signature::EcdsaKeyPair;
use axum::Router;
use axum::extract::{DefaultBodyLimit, Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use switchboard_protocol::PictureId;
use switchboard_protocol::action::{Target, names};
use switchboard_protocol::frontend::{FrontendMessage, Run, Wanted};
use switchboard_protocol::server::Reply;
use switchboard_protocol::state::{ClaudeState, Tab};
use tokio::sync::mpsc;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::{self, ServerConfig};

use super::build::Noted;
use super::guard::{self, Refusal, Rules, WhoisCache};
use super::identity;
use super::pairing;
use super::push;
use super::relay::{self, Answered, Opening, Refused, Standing, Streams, Unsaid};
use super::tailnet::{Peer, Status, peer_from};
use crate::remote::images;
use crate::remote::notify::{self, Kind};
use crate::{assets, platform, settings, util};

/// How many events wait for a phone slow to take them before what the
/// server says waits too.
const EVENTS_WAITING: usize = 16;

/// The most read of a refused request's body, and how long it is waited for.
const REFUSED_BYTES: usize = 64 * 1024;
const REFUSED_WAIT: Duration = Duration::from_secs(2);

const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data: blob:; connect-src 'self'; manifest-src 'self'; worker-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

/// What every request shares.
pub struct App {
    /// The app's own origin, which a write must name.
    origin: String,
    whois: Mutex<WhoisCache>,
    /// The apps open now.
    streams: Arc<Streams>,
    /// The process's own connection to the server.
    standing: Arc<Standing>,
    push_key: Option<Arc<EcdsaKeyPair>>,
    /// Which devices were last said to be behind the build, and how.
    builds: super::build::Seen,
}

/// The address a request came from, put on it as it arrives.
#[derive(Clone, Copy)]
struct From(IpAddr);

/// The device a request passed the guard as.
#[derive(Clone)]
struct Device(String);

/// The addresses served on: the tailnet's alone. A loopback or unspecified
/// address is never one, whatever Tailscale says.
pub fn listen_addrs(status: &Status, port: u16) -> Vec<SocketAddr> {
    status
        .ips
        .iter()
        .filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
        .map(|ip| SocketAddr::new(*ip, port))
        .collect()
}

/// Binds every tailnet address, or fails naming why.
pub async fn bind(status: &Status, port: u16) -> Result<Vec<tokio::net::TcpListener>> {
    let addrs = listen_addrs(status, port);
    if addrs.is_empty() {
        return Err(anyhow!("this computer has no tailnet address to listen on"));
    }
    let mut listeners = Vec::new();
    for addr in addrs {
        listeners.push(
            tokio::net::TcpListener::bind(addr)
                .await
                .with_context(|| format!("listening on {addr}"))?,
        );
    }
    Ok(listeners)
}

/// The certificate Tailscale issues for `name`, fetched (or renewed) now
/// and kept in memory alone, never written to a file.
fn tls(name: &str) -> Result<TlsAcceptor> {
    let pem =
        platform::tailscale_cert(name).context("tailscale cert couldn't issue a certificate")?;
    let (chain, key) = cert_and_key(pem.as_bytes())?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(chain, key)?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(TlsAcceptor::from(Arc::new(config)))
}

/// The app's origin as a browser sends it, which leaves out the default
/// port.
pub fn origin(name: &str, port: u16) -> String {
    if port == 443 {
        format!("https://{name}")
    } else {
        format!("https://{name}:{port}")
    }
}

/// The certificate chain and the key in what `tailscale cert` printed,
/// both in one PEM stream.
fn cert_and_key(
    pem: &[u8],
) -> Result<(
    Vec<rustls::pki_types::CertificateDer<'static>>,
    rustls::pki_types::PrivateKeyDer<'static>,
)> {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(pem)
        .collect::<Result<_, _>>()
        .context("reading the certificate")?;
    if chain.is_empty() {
        return Err(anyhow!("tailscale cert printed no certificate"));
    }
    let key = PrivateKeyDer::from_pem_slice(pem).context("reading the certificate's key")?;
    Ok((chain, key))
}

/// Serves until the process is stopped.
pub async fn serve(status: Status, config: super::config::Config) -> Result<()> {
    let acceptor = tls(&status.name)?;
    let listeners = bind(&status, config.port).await?;
    let push_key = match push::key() {
        Ok(key) => Some(Arc::new(key)),
        Err(e) => {
            super::log::line(&format!("no Web Push: {e:#}"));
            None
        }
    };
    tokio::task::spawn_blocking(|| images::prune(&images::dir(), std::time::SystemTime::now()));
    let standing = Arc::new(Standing::new(socket::socket_path()));
    tokio::spawn({
        let (standing, key) = (standing.clone(), push_key.clone());
        async move {
            standing
                .follow(|before, now| push_changes(key.as_ref(), before, now))
                .await
        }
    });
    let app = Arc::new(App {
        origin: origin(&status.name, config.port),
        whois: Mutex::new(WhoisCache::default()),
        streams: Arc::default(),
        standing,
        push_key,
        builds: super::build::Seen::default(),
    });
    let router = routes(app.clone());
    for l in &listeners {
        super::log::line(&format!(
            "serving https://{}:{} on {}",
            status.name,
            config.port,
            l.local_addr()?
        ));
    }
    let mut tasks = Vec::new();
    for listener in listeners {
        let (router, acceptor) = (router.clone(), acceptor.clone());
        tasks.push(tokio::spawn(accept(listener, router, acceptor)));
    }
    for t in tasks {
        let _ = t.await;
    }
    Ok(())
}

async fn accept(listener: tokio::net::TcpListener, router: Router, acceptor: TlsAcceptor) {
    loop {
        let Ok((stream, peer)) = listener.accept().await else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let (router, acceptor) = (router.clone(), acceptor.clone());
        tokio::spawn(async move {
            let Ok(tls) = acceptor.accept(stream).await else {
                return;
            };
            let service =
                hyper::service::service_fn(move |mut req: Request<hyper::body::Incoming>| {
                    req.extensions_mut().insert(From(peer.ip()));
                    let mut router = router.clone();
                    async move {
                        use tower_service::Service;
                        router.call(req.map(axum::body::Body::new)).await
                    }
                });
            let _ = hyper::server::conn::http1::Builder::new()
                .serve_connection(hyper_util::rt::TokioIo::new(tls), service)
                .with_upgrades()
                .await;
        });
    }
}

fn routes(app: Arc<App>) -> Router {
    Router::new()
        .route("/", get(page))
        .route("/app.js", get(|| file("app.js")))
        .route("/markdown-it.min.js", get(|| file("markdown-it.min.js")))
        .route("/mermaid.min.js", get(|| file("mermaid.min.js")))
        .route("/app.css", get(|| file("app.css")))
        .route("/sw.js", get(|| file("sw.js")))
        .route("/manifest.webmanifest", get(manifest))
        .route("/icon.svg", get(svg_icon))
        .route("/icon-180.png", get(|| png(ICON_180)))
        .route("/icon-192.png", get(|| png(ICON_192)))
        .route("/icon-512.png", get(|| png(ICON_512)))
        .route("/api/disconnect", post(disconnect))
        .route("/api/me", get(me))
        .route("/api/pair", post(pair_start).get(pair_look))
        .route("/api/events", get(older_app))
        .route("/api/connect", get(connect))
        .route("/api/say", post(say))
        .route(
            "/api/tabs/{pane}/image",
            post(image).layer(DefaultBodyLimit::max(images::MAX_BYTES)),
        )
        .route("/api/pictures/{id}", get(picture))
        .route("/api/tabs/{pane}/screen", get(screen))
        .route("/api/tabs/{pane}/keys", post(keys))
        .route("/api/push/key", get(push_key))
        .route("/api/push/subscribe", post(subscribe))
        .fallback(|| async { (StatusCode::NOT_FOUND, "Not here") })
        .layer(middleware::from_fn_with_state(app.clone(), gate))
        .layer(middleware::from_fn(headers))
        .with_state(app)
}

/// The headers every response carries.
async fn headers(req: Request, next: Next) -> Response {
    let api = req.uri().path().starts_with("/api/");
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
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(
        header::STRICT_TRANSPORT_SECURITY,
        HeaderValue::from_static("max-age=31536000"),
    );
    // A picture's id is never reused, so it alone may be kept, by the
    // phone's browser alone.
    if api && !h.contains_key(header::CACHE_CONTROL) {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    res
}

/// The paths a listed device reaches before it is paired: the page's own
/// files, which hold nothing of yours, and pairing.
fn before_pairing(path: &str, method: &Method) -> bool {
    matches!(
        path,
        "/" | "/app.js"
            | "/markdown-it.min.js"
            | "/mermaid.min.js"
            | "/app.css"
            | "/sw.js"
            | "/manifest.webmanifest"
            | "/icon.svg"
            | "/icon-180.png"
            | "/icon-192.png"
            | "/icon-512.png"
            | "/api/me"
    ) && method == Method::GET
        || path == "/api/pair"
}

/// Every rule in `guard`, before anything else.
async fn gate(State(app): State<Arc<App>>, mut req: Request, next: Next) -> Response {
    // The look, which holds nothing of yours, for the refused page too.
    if req.uri().path() == "/app.css" && req.method() == Method::GET {
        let (parts, body) = req.into_parts();
        read_a_little(body).await;
        let bodiless = Request::from_parts(parts, axum::body::Body::empty());
        return next.run(bodiless).await;
    }
    let refused = refusal(&app, &mut req).await;
    read_then_answer(refused, req, next).await
}

/// The answer to a request once its body is read: whole when `guard` admits
/// it, only a little of it when `refused`.
async fn read_then_answer(refused: Option<Response>, req: Request, next: Next) -> Response {
    match refused {
        None => whole_request(req, next).await,
        Some(refused) => {
            read_a_little(req.into_body()).await;
            refused
        }
    }
}

/// Each request read whole before it is answered: a route that takes no body
/// (`stop`) would otherwise answer and close the connection with the body
/// still on its way, which resets it, and the browser can lose the answer.
pub(super) async fn whole_request(req: Request, next: Next) -> Response {
    let (parts, body) = req.into_parts();
    match axum::body::to_bytes(body, images::MAX_BYTES).await {
        Ok(body) => next.run(Request::from_parts(parts, body.into())).await,
        Err(_) => (StatusCode::PAYLOAD_TOO_LARGE, "Too large").into_response(),
    }
}

/// Up to `REFUSED_BYTES` of a body read and dropped, for a device not
/// admitted, which must not have more than that kept in memory.
async fn read_a_little(body: axum::body::Body) {
    let read = axum::body::to_bytes(body, REFUSED_BYTES);
    let _ = tokio::time::timeout(REFUSED_WAIT, read).await;
}

/// The answer to a request `guard` refuses; one it lets through has none,
/// and its device put on it.
async fn refusal(app: &Arc<App>, req: &mut Request) -> Option<Response> {
    let Some(From(ip)) = req.extensions().get::<From>().copied() else {
        return Some(refuse(Refusal::NotOnTailnet, None, req.uri().path()));
    };
    let path = req.uri().path().to_string();
    let peer = tokio::task::spawn_blocking({
        let app = app.clone();
        move || {
            let mut cache = app.whois.lock().unwrap_or_else(|e| e.into_inner());
            cache.peer(ip, Instant::now(), whois)
        }
    })
    .await
    .ok()
    .flatten();
    // phone.json read again for each request, so a device taken out of it
    // is refused at once; its port is the one served on until a restart.
    let rules = match super::config::read() {
        Ok(config) => Rules {
            owner: config.owner,
            devices: config.devices,
            origin: app.origin.clone(),
        },
        // Unreadable, it admits no one: the plain refusal, why only in the
        // log, so a device refused learns nothing of what runs here.
        Err(why) => {
            super::log::line(&format!("refused {path} from {ip}: {why}"));
            return Some(refuse(Refusal::NotListed, Some(ip), &path));
        }
    };
    let device = match guard::admit(&rules, peer.as_ref()) {
        Ok(device) => device,
        Err(refusal) => return Some(refuse(refusal, Some(ip), &path)),
    };
    // Off, said only to a device it would answer.
    if settings::setting(Key::PHONE) != Some(Value::Bool(true)) {
        super::log::line(&format!(
            "refused {path} from {ip}: the phone app is off in Settings"
        ));
        return Some((StatusCode::SERVICE_UNAVAILABLE, "The phone app is off.").into_response());
    }
    if let Err(refusal) = guard::same_origin(
        &rules,
        req.method().as_str(),
        req.headers()
            .get(header::ORIGIN)
            .and_then(|o| o.to_str().ok()),
    ) {
        return Some(refuse(refusal, Some(ip), &path));
    }
    if !before_pairing(&path, req.method()) {
        let cookie = req
            .headers()
            .get(header::COOKIE)
            .and_then(|c| c.to_str().ok());
        if let Err(refusal) = guard::paired(&pairing::devices(), &device, cookie) {
            return Some(refuse(refusal, Some(ip), &path));
        }
    }
    if let Some(builds) = req
        .headers()
        .get(super::build::HEADER)
        .and_then(|h| h.to_str().ok())
    {
        match app
            .builds
            .note(&device, builds, &served_build(), util::now_ms())
        {
            Noted::Quiet => {}
            Noted::Updated(line) => super::log::line(&line),
            // Said only when the page hasn't updated itself by then.
            Noted::FellBehind => {
                let (app, device) = (app.clone(), device.clone());
                tokio::spawn(async move {
                    tokio::time::sleep(super::build::LATE).await;
                    if let Some(line) = app.builds.overdue(&device, util::now_ms()) {
                        super::log::line(&line);
                    }
                });
            }
        }
    }
    req.extensions_mut().insert(Device(device));
    None
}

/// The build serving the app, as `app.js` and `sw.js` are stamped with it.
fn served_build() -> String {
    let assets = assets::dir();
    super::build::of(assets.as_deref().and_then(std::path::Path::parent))
}

fn whois(ip: IpAddr) -> Option<Peer> {
    platform::tailscale_whois(&ip.to_string())
        .ok()
        .and_then(|v| peer_from(&v))
}

/// A 403, logged with why; the page says only that it was refused.
fn refuse(refusal: Refusal, ip: Option<IpAddr>, path: &str) -> Response {
    let from = ip.map(|i| i.to_string()).unwrap_or_else(|| "?".into());
    super::log::line(&format!("refused {path} from {from}: {}", refusal.why()));
    if path.starts_with("/api/") {
        let why = if refusal == Refusal::NotPaired {
            "not paired"
        } else {
            "refused"
        };
        return (StatusCode::FORBIDDEN, axum::Json(json!({"error": why}))).into_response();
    }
    (
        StatusCode::FORBIDDEN,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        REFUSED,
    )
        .into_response()
}

/// The refused page (board 169): it names neither the computer nor what is
/// checked, and looks the same to every device refused.
const REFUSED: &str = "<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width\"><title>Switchboard</title><link rel=stylesheet href=/app.css><body class=refused><main><h1>Not for this device</h1><p>This page answers one person's devices alone.</p></main></body>";

/// The home screen's icons, drawn from icon.svg: iOS's (180, square, since
/// iOS rounds it itself), and the manifest's 192 and 512 (maskable, its art
/// inside the safe zone).
const ICON_180: &[u8] = include_bytes!("../../assets/phone/icon-180.png");
const ICON_192: &[u8] = include_bytes!("../../assets/phone/icon-192.png");
const ICON_512: &[u8] = include_bytes!("../../assets/phone/icon-512.png");

/// The computer's name in the app: phone.json's, else its host name.
fn computer() -> String {
    super::config::read()
        .map(|c| c.name)
        .unwrap_or_else(|_| platform::host_name())
}

/// An icon tinted in the computer's color, off the async threads.
async fn png(bytes: &'static [u8]) -> Response {
    let tinted = tokio::task::spawn_blocking(move || identity::png(bytes, &computer()))
        .await
        .unwrap_or_else(|_| bytes.to_vec());
    ([(header::CONTENT_TYPE, "image/png")], tinted).into_response()
}

async fn svg_icon() -> Response {
    let art = assets::text(
        "phone/icon.svg",
        include_str!("../../assets/phone/icon.svg"),
    );
    (
        [(header::CONTENT_TYPE, "image/svg+xml")],
        identity::svg(&art, &computer()),
    )
        .into_response()
}

async fn manifest() -> Response {
    let template = assets::text(
        "phone/manifest.webmanifest",
        include_str!("../../assets/phone/manifest.webmanifest"),
    );
    (
        [(header::CONTENT_TYPE, "application/manifest+json")],
        identity::manifest(&template, &computer()),
    )
        .into_response()
}

async fn page() -> Response {
    let template = assets::text(
        "phone/index.html",
        include_str!("../../assets/phone/index.html"),
    );
    (
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        identity::page(&template, &computer()),
    )
        .into_response()
}

async fn file(name: &'static str) -> Response {
    let (text, kind) = match name {
        "app.js" | "sw.js" => {
            let text = if name == "app.js" {
                assets::text("phone/app.js", include_str!("../../assets/phone/app.js"))
            } else {
                assets::text("phone/sw.js", include_str!("../../assets/phone/sw.js"))
            };
            return (
                [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                super::build::stamped(&text, &served_build()),
            )
                .into_response();
        }
        // markdown-it 15.0.3's browser build, as published, for app.js's
        // `markdown` (its license beside it).
        "markdown-it.min.js" => (
            assets::text(
                "phone/markdown-it.min.js",
                include_str!("../../assets/phone/markdown-it.min.js"),
            ),
            "text/javascript; charset=utf-8",
        ),
        // Mermaid 12.4.0's browser build, as published, which app.js's
        // `drawMermaid` loads once a page first holds a `mermaid` block
        // (its license beside it).
        "mermaid.min.js" => (
            assets::text(
                "phone/mermaid.min.js",
                include_str!("../../assets/phone/mermaid.min.js"),
            ),
            "text/javascript; charset=utf-8",
        ),
        _ => (
            assets::text("phone/app.css", include_str!("../../assets/phone/app.css")),
            "text/css; charset=utf-8",
        ),
    };
    ([(header::CONTENT_TYPE, kind)], text.into_owned()).into_response()
}

fn device_of(req_device: Option<axum::Extension<Device>>) -> String {
    req_device.map(|d| d.0.0).unwrap_or_default()
}

/// Whether this device is paired, for the page to show the drawer or the
/// pairing; `revoked` when it carries a cookie that no longer counts.
async fn me(device: Option<axum::Extension<Device>>, headers: HeaderMap) -> Response {
    let device = device_of(device);
    let cookie = headers.get(header::COOKIE).and_then(|c| c.to_str().ok());
    let paired = guard::paired(&pairing::devices(), &device, cookie).is_ok();
    let revoked = !paired && guard::cookie(cookie, guard::COOKIE).is_some();
    // What a tapped push led to, which the page says here once a tap.
    if let Some(tap) = headers
        .get(super::tap::HEADER)
        .and_then(|h| h.to_str().ok())
    {
        super::tap::log_in(&super::config::state_dir(), &device, tap);
    }
    let computer = computer();
    axum::Json(json!({
        "paired": paired,
        "revoked": revoked,
        "device": device,
        "computer": computer,
        // The computer's own color, for the header (`identity`).
        "color": identity::color(&computer),
        // What the drawer tells a page or worker behind by.
        "build": served_build(),
    }))
    .into_response()
}

/// A pairing started: a code for the phone to show, and the workspace
/// asked to have it typed.
async fn pair_start(
    State(app): State<Arc<App>>,
    device: Option<axum::Extension<Device>>,
) -> Response {
    let device = device_of(device);
    let Some(bytes) = util::random_bytes(4) else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "no randomness").into_response();
    };
    let code = format!(
        "{:06}",
        u32::from_be_bytes(bytes.try_into().unwrap_or_default()) % 1_000_000
    );
    if let Err(e) = pairing::start(&device, &code, util::now_ms()) {
        return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
    }
    super::log::line(&format!("{device} asked to pair"));
    let pair = |request| {
        FrontendMessage::Run(Run {
            request,
            action: names::PAIR_PHONE.into(),
            on: Target::Nothing,
            given: [("device".to_string(), vec![device])].into(),
        })
    };
    // Approved on the computer, or not: `pair_look` looks for which. Never
    // asked of the computer, a code would wait for nobody.
    if app.standing.ask(pair).await.is_none() {
        pairing::cancel();
        return refused(StatusCode::SERVICE_UNAVAILABLE, relay::DOWN);
    }
    axum::Json(json!({
        "code": pairing::shown(&code),
        "expires": util::now_ms() + pairing::CODE_LIFE_MS,
    }))
    .into_response()
}

/// Whether the pairing was approved: then the device's cookie is set.
async fn pair_look(device: Option<axum::Extension<Device>>) -> Response {
    let device = device_of(device);
    let now = util::now_ms();
    let Some(pending) = pairing::pending().filter(|p| p.device.eq_ignore_ascii_case(&device))
    else {
        return axum::Json(json!({"state": "refused"})).into_response();
    };
    if pending.expires <= now {
        pairing::cancel();
        return axum::Json(json!({"state": "refused"})).into_response();
    }
    if !pairing::take_approved(&device, &pending.code, now) {
        return axum::Json(json!({"state": "waiting"})).into_response();
    }
    let Some(token) = util::random_bytes(32).map(|b| URL_SAFE_NO_PAD.encode(b)) else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "no randomness").into_response();
    };
    if let Err(e) = pairing::add(&device, &token, now) {
        return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
    }
    super::log::line(&format!("paired {device}"));
    let cookie = format!(
        "{}={token}; HttpOnly; Secure; SameSite=Strict; Path=/; Max-Age=31536000",
        guard::COOKIE
    );
    (
        [(header::SET_COOKIE, cookie)],
        axum::Json(json!({"state": "paired"})),
    )
        .into_response()
}

/// The phone asking unpaired at its own request ("Disconnect this phone",
/// asked first in the app): its pairing and push subscriptions taken away,
/// so its next request gets the pairing screen. Its cookie is left, no
/// longer counting, so the app opened again says it was unpaired and waits
/// for a tap to pair rather than asking the computer by itself. Refused for
/// any device but the one asking.
async fn disconnect(
    device: Option<axum::Extension<Device>>,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    let asking = device_of(device);
    let named = text_of(&body, "device");
    let dir = super::config::state_dir();
    let done = {
        let (asking, named) = (asking.clone(), named.clone());
        tokio::task::spawn_blocking(move || pairing::disconnect_in(&dir, &asking, &named)).await
    };
    match done {
        Ok(Ok(_)) => {
            super::log::line(&format!("{asking} disconnected itself"));
            axum::Json(json!({"said": format!("Disconnected from {}", computer())})).into_response()
        }
        Ok(Err(why)) => {
            super::log::line(&format!("refused {asking} disconnecting {named}: {why}"));
            (StatusCode::FORBIDDEN, axum::Json(json!({"error": why}))).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

/// Whether the phone app is on, phone.json still lists `device` and it
/// carries the cookie it was paired with: an open stream asks before each
/// update, so turning the app off, taking a device out of phone.json or
/// unpairing a phone ends what it is sent.
fn still_allowed(device: &str, cookie: Option<&str>) -> bool {
    settings::setting(Key::PHONE) == Some(Value::Bool(true))
        && listed(device)
        && guard::paired(&pairing::devices(), device, cookie).is_ok()
}

/// Whether phone.json, read now, still lists `device`.
pub fn listed(device: &str) -> bool {
    super::config::read().is_ok_and(|c| c.devices.iter().any(|d| d.eq_ignore_ascii_case(device)))
}

/// Events sent as they come out of `from`.
pub(super) fn events_of(from: mpsc::Receiver<String>) -> Response {
    let stream = futures_util::stream::unfold(from, |mut from| async move {
        let data = from.recv().await?;
        let event = SseEvent::default().data(data);
        Some((Ok::<_, std::convert::Infallible>(event), from))
    });
    Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response()
}

/// Where an app from before it spoke the protocol listens: told the build
/// alone, it reloads onto the app there is now, and is sent nothing more.
async fn older_app() -> Response {
    let (give, take) = mpsc::channel(1);
    tokio::spawn(async move {
        let build = tokio::task::spawn_blocking(served_build).await;
        let told = json!({"build": build.unwrap_or_default()});
        if give.send(told.to_string()).await.is_ok() {
            give.closed().await;
        }
    });
    events_of(take)
}

/// An app's own connection to the server, whose messages come on it:
/// `?hello=<base64url>` is the parts it follows and what it still holds of
/// them, as JSON (`relay::Opening`), since an event stream takes no body.
async fn connect(
    State(app): State<Arc<App>>,
    device: Option<axum::Extension<Device>>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let Some(opening) = opening_of(&uri) else {
        return (StatusCode::BAD_REQUEST, "it doesn't say what it follows").into_response();
    };
    let device = device_of(device);
    let Some(place) = app.streams.open(&device) else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "no randomness").into_response();
    };
    let cookie = headers
        .get(header::COOKIE)
        .and_then(|c| c.to_str().ok())
        .map(str::to_string);
    let is_allowed = move || still_allowed(&device, cookie.as_deref());
    let beside = || {
        let has_screen = settings::setting(Key::PHONE_SCREEN) == Some(Value::Bool(true));
        (served_build(), has_screen)
    };
    let (give, take) = mpsc::channel(EVENTS_WAITING);
    tokio::spawn(relay::feed(
        socket::socket_path(),
        place,
        opening,
        give,
        beside,
        is_allowed,
    ));
    events_of(take)
}

/// What an app opening its stream says of itself, in its address.
pub(super) fn opening_of(uri: &Uri) -> Option<Opening> {
    let given = uri.query()?.split('&');
    let hello = given
        .filter_map(|pair| pair.strip_prefix("hello="))
        .next()?;
    let text = URL_SAFE_NO_PAD.decode(hello).ok()?;
    serde_json::from_slice(&text).ok()
}

/// What an app says to the server, as `{"stream", "message"}`: sent on by
/// the connection of its own stream, which the answer comes on.
async fn say(
    State(app): State<Arc<App>>,
    device: Option<axum::Extension<Device>>,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    let Ok(message) = serde_json::from_value::<FrontendMessage>(body["message"].clone()) else {
        return refused(StatusCode::BAD_REQUEST, "that couldn't be read");
    };
    let stream = text_of(&body, "stream");
    match app.streams.say(&stream, &device_of(device), message) {
        Ok(()) => axum::Json(json!({"ok": true})).into_response(),
        Err(Unsaid::Down) => refused(StatusCode::SERVICE_UNAVAILABLE, relay::DOWN),
        Err(Unsaid::NoStream) => refused(StatusCode::GONE, "its connection has ended"),
        Err(Unsaid::NotTheApps) => refused(StatusCode::BAD_REQUEST, "the phone doesn't ask that"),
    }
}

pub(super) fn refused(status: StatusCode, why: &str) -> Response {
    (status, axum::Json(json!({"error": why}))).into_response()
}

/// A Claude tab's pane as the server lists it, from its number in a path:
/// no other is ever reached.
fn claude_pane(app: &App, number: &str) -> Result<String, Box<Response>> {
    let gone = "its Claude isn't running in the tab any more";
    let pane = number.parse().ok();
    match pane.map(|pane| (pane, app.standing.lists(pane))) {
        Some((pane, Some(true))) => Ok(format!("%{pane}")),
        Some((_, None)) => Err(Box::new(refused(
            StatusCode::SERVICE_UNAVAILABLE,
            relay::DOWN,
        ))),
        _ => Err(Box::new(refused(StatusCode::CONFLICT, gone))),
    }
}

/// Asks the server a command, off the async threads: what it printed, or
/// the answer refusing it in the server's words, shown whole.
async fn asked(args: Vec<String>) -> Result<String, Box<Response>> {
    let answer =
        tokio::task::spawn_blocking(move || relay::command(&socket::socket_path(), &args)).await;
    let refusal = match answer {
        Ok(Ok(out)) => return Ok(out),
        Ok(Err(Refused::No(why))) => refused(StatusCode::CONFLICT, &why),
        _ => refused(StatusCode::SERVICE_UNAVAILABLE, relay::DOWN),
    };
    Err(Box::new(refusal))
}

fn text_of(body: &Value, key: &str) -> String {
    body[key].as_str().unwrap_or("").to_string()
}

/// An image for a tab's Claude, handed to the server to keep until a
/// message names it by the id answered.
async fn image(
    State(app): State<Arc<App>>,
    Path(pane): Path<String>,
    body: axum::body::Bytes,
) -> Response {
    if let Err(refused) = claude_pane(&app, &pane) {
        return *refused;
    }
    let picture = |request| FrontendMessage::Picture {
        request,
        name: "photo".into(),
        data: util::base64(&body),
    };
    match app.standing.ask(picture).await {
        Some(Answered::Reply(Reply::Kept { picture })) => {
            axum::Json(json!({"id": picture})).into_response()
        }
        Some(Answered::Reply(Reply::Refused { why })) => refused(StatusCode::BAD_REQUEST, &why),
        _ => refused(StatusCode::SERVICE_UNAVAILABLE, relay::DOWN),
    }
}

/// A picture sent to a Claude or shown by one, read of the server, which
/// says whether a phone may see it. It comes by a request of its own, never
/// on an app's stream, where a large one would hold up what comes after it.
async fn picture(State(app): State<Arc<App>>, Path(id): Path<String>) -> Response {
    let wanted = Wanted::Picture {
        picture: PictureId(id),
    };
    let ask = |request| FrontendMessage::Ask { request, wanted };
    match app.standing.ask(ask).await {
        Some(Answered::Reply(reply)) => picture_file(reply),
        _ => refused(StatusCode::SERVICE_UNAVAILABLE, relay::DOWN),
    }
}

/// A picture read, as a file the phone keeps: its id is never another's.
pub(super) fn picture_file(reply: Reply) -> Response {
    let read = match reply {
        Reply::Picture { media, data, .. } => util::unbase64(data.as_bytes()).map(|b| (media, b)),
        _ => None,
    };
    let Some((media, bytes)) = read else {
        return (StatusCode::NOT_FOUND, "Not here").into_response();
    };
    let kept = "private, max-age=2592000, immutable";
    let headers = [
        (header::CONTENT_TYPE, media.as_str()),
        (header::CACHE_CONTROL, kept),
    ];
    (headers, bytes).into_response()
}

/// A tab's Claude pane as it is drawn at the computer, for the screen view,
/// through `claude-screen`, which refuses a pane not running Claude and
/// Settings' `phone_screen` off.
async fn screen(State(app): State<Arc<App>>, Path(pane): Path<String>) -> Response {
    let pane = match claude_pane(&app, &pane) {
        Ok(pane) => pane,
        Err(refused) => return *refused,
    };
    match asked(vec!["claude-screen".into(), "-t".into(), pane]).await {
        Ok(out) => match serde_json::from_str::<Value>(out.trim()) {
            Ok(v) => axum::Json(v).into_response(),
            Err(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "the screen couldn't be read",
            )
                .into_response(),
        },
        Err(refused) => *refused,
    }
}

/// Keys pressed in a tab's Claude pane from the screen view (`keys`, by
/// name), or `text` typed as it is, with `enter` Enter after it, but where
/// that would choose a menu's option it didn't name, through `claude-keys`, refused as `screen` is.
async fn keys(
    State(app): State<Arc<App>>,
    Path(pane): Path<String>,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    let pane = match claude_pane(&app, &pane) {
        Ok(pane) => pane,
        Err(refused) => return *refused,
    };
    let text = text_of(&body, "text");
    let (words, typed) = if text.is_empty() {
        let names = body["keys"].as_array().into_iter().flatten();
        (
            names
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect(),
            false,
        )
    } else {
        (vec![text], true)
    };
    // When the app gives the press up (its SCREEN_WAIT_MS after sending
    // it, by the computer's clock as the screen's reads give it), so the
    // server presses nothing handed over later, delayed on the network or
    // by the server, which would land on whatever the pane shows by then
    // once tapped again; never later than five seconds from now.
    let latest = crate::util::now_ms() + 5_000;
    let until = body["until"].as_i64().map_or(latest, |at| at.min(latest));
    let until = until.to_string();
    let asks = ["claude-keys", "-t", &pane, "-s", "phone", "-u", &until];
    let mut args: Vec<String> = asks.iter().map(|a| a.to_string()).collect();
    args.extend(typed.then(|| "-l".to_string()));
    let submits = typed && body["enter"] == true;
    args.extend(submits.then(|| "-e".to_string()));
    args.push("--".into());
    args.extend(words);
    match asked(args).await {
        Ok(_) => axum::Json(json!({"said": ""})).into_response(),
        Err(refused) => *refused,
    }
}

async fn push_key(State(app): State<Arc<App>>) -> Response {
    match &app.push_key {
        Some(key) => axum::Json(json!({"key": push::public_key(key)})).into_response(),
        None => (StatusCode::NOT_FOUND, "no push key").into_response(),
    }
}

async fn subscribe(
    device: Option<axum::Extension<Device>>,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    let sub = push::Subscription {
        device: device_of(device),
        endpoint: text_of(&body, "endpoint"),
        p256dh: body["keys"]["p256dh"].as_str().unwrap_or("").to_string(),
        auth: body["keys"]["auth"].as_str().unwrap_or("").to_string(),
    };
    match push::subscribe(sub) {
        Ok(()) => axum::Json(json!({"ok": true})).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

/// The tabs that started waiting between two of the server's lists.
pub fn started_waiting(before: &[Tab], now: &[Tab]) -> Vec<Tab> {
    let is_waiting = |tab: &&Tab| tab.claude == ClaudeState::Waiting;
    let was_waiting = |tab: &Tab| before.iter().filter(is_waiting).any(|b| b.id == tab.id);
    let waiting = now.iter().filter(is_waiting);
    waiting.filter(|t| !was_waiting(t)).cloned().collect()
}

/// The tabs whose reminder came due between two of the server's lists:
/// due now, and not due before with the same time, so each reminder is
/// pushed once.
pub fn came_due(before: &[Tab], now: &[Tab]) -> Vec<Tab> {
    let due_at = |tab: &Tab| tab.reminder.as_ref().filter(|r| r.due).map(|r| r.at);
    let was_due = |tab: &Tab| {
        let was = before.iter().find(|b| b.id == tab.id);
        was.is_some_and(|b| due_at(b) == due_at(tab))
    };
    let due = now.iter().filter(|t| due_at(t).is_some());
    due.filter(|t| !was_due(t)).cloned().collect()
}

/// A push for each tab that started waiting and each whose reminder came
/// due, its note never in it.
fn push_changes(key: Option<&Arc<EcdsaKeyPair>>, before: &[Tab], now: &[Tab]) {
    let Some(key) = key else { return };
    let waiting = started_waiting(before, now).into_iter();
    let due = came_due(before, now).into_iter();
    let waiting = waiting.map(|t| (t, Kind::Prompts));
    for (tab, kind) in waiting.chain(due.map(|t| (t, Kind::Notices))) {
        // Read as each push goes, so turned off while it runs, it pushes
        // nothing.
        if !notify::pushes(&settings::setting, kind) {
            continue;
        }
        let title = identity::push_title(&computer(), tab.number, &tab.name);
        let body = if kind == Kind::Notices {
            "Reminder"
        } else {
            ""
        };
        let id = tab.panes.first().map(|p| p.0.to_string());
        let (key, id) = (key.clone(), id.unwrap_or_default());
        tokio::spawn(async move {
            push::send(&key, &title, body, &id).await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_tailnet_addresses_are_listened_on() {
        let status = Status {
            ips: vec![
                "100.64.0.1".parse().unwrap(),
                "127.0.0.1".parse().unwrap(),
                "0.0.0.0".parse().unwrap(),
                "::1".parse().unwrap(),
            ],
            name: "studio.tail1.ts.net".into(),
        };
        assert_eq!(
            listen_addrs(&status, 8443),
            vec!["100.64.0.1:8443".parse::<SocketAddr>().unwrap()]
        );
    }

    /// With no tailnet address but loopback, nothing is bound, so a
    /// connection to 127.0.0.1 is refused.
    #[test]
    fn the_listener_refuses_a_loopback_connection() {
        let status = Status {
            ips: vec!["127.0.0.1".parse().unwrap()],
            name: "studio.tail1.ts.net".into(),
        };
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        let bound = util::block_on(bind(&status, port));
        assert!(bound.is_err(), "nothing to listen on");
        assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
    }

    #[test]
    fn the_certificate_and_key_are_read_from_one_stream() {
        let pem = "-----BEGIN CERTIFICATE-----\nAQID\n-----END CERTIFICATE-----\n-----BEGIN CERTIFICATE-----\nBAUG\n-----END CERTIFICATE-----\n-----BEGIN EC PRIVATE KEY-----\nBwgJ\n-----END EC PRIVATE KEY-----\n";
        let (chain, key) = cert_and_key(pem.as_bytes()).unwrap();
        assert_eq!(chain.len(), 2);
        assert_eq!(key.secret_der(), &[7, 8, 9]);
        assert!(cert_and_key(b"").is_err());
    }

    /// Zooming would throw the channel out of its layout (issue 187).
    #[test]
    fn the_page_viewport_turns_zooming_off() {
        let page = include_str!("../../assets/phone/index.html");
        let viewport = page
            .lines()
            .find(|line| line.contains("name=\"viewport\""))
            .expect("a viewport meta tag");
        assert!(viewport.contains("maximum-scale=1"), "{viewport}");
        assert!(viewport.contains("user-scalable=no"), "{viewport}");
    }

    #[test]
    fn the_origin_leaves_out_the_default_port() {
        assert_eq!(
            origin("studio.tail1.ts.net", 443),
            "https://studio.tail1.ts.net"
        );
        assert_eq!(
            origin("studio.tail1.ts.net", 8443),
            "https://studio.tail1.ts.net:8443"
        );
    }

    fn tab(id: u32, claude: ClaudeState) -> Tab {
        let wire = json!({
            "id": id, "number": id, "name": "", "session": "main", "repository": "",
            "group": "idle", "place": 0, "claude": "idle", "since": null,
            "badge": "idle", "color": null, "waits_on": null, "doing": null, "says": "",
            "last_turn": null, "seen": true, "flagged": false, "reminder": null,
            "directory": "", "branch": null, "pr": null, "ticket": null,
            "note": null, "panes": [id],
        });
        let tab: Tab = serde_json::from_value(wire).unwrap();
        Tab { claude, ..tab }
    }

    #[test]
    fn a_tab_that_starts_waiting_is_pushed_once() {
        use ClaudeState::{Waiting, Working};
        let before = [tab(1, Working), tab(2, Waiting)];
        let now = [tab(1, Waiting), tab(2, Waiting)];
        let started = started_waiting(&before, &now);
        assert_eq!(started.iter().map(|t| t.id.0).collect::<Vec<_>>(), [1]);
        assert!(started_waiting(&now, &now).is_empty(), "never twice");
    }

    #[test]
    fn a_reminder_that_comes_due_is_pushed_once() {
        let remind = |id: u32, at: i64, due: bool| Tab {
            reminder: Some(switchboard_protocol::state::Reminder {
                at,
                note: "check the deploy".into(),
                due,
            }),
            ..tab(id, ClaudeState::Idle)
        };
        let none = tab(4, ClaudeState::Idle);
        let before = [
            remind(1, 100, false),
            remind(2, 100, true),
            remind(3, 100, true),
            none.clone(),
        ];
        let now = [
            remind(1, 100, true),
            remind(2, 100, true),
            remind(3, 200, true),
            none,
        ];
        let due: Vec<u32> = came_due(&before, &now).iter().map(|t| t.id.0).collect();
        assert_eq!(due, [1, 3], "come due, or set again and due");
        assert!(came_due(&now, &now).is_empty(), "never twice");
    }

    #[test]
    fn an_app_says_what_it_follows_and_holds_in_its_address() {
        let hello = json!({
            "parts": [{"type": "tabs"}],
            "last": {"run": "r", "change": 4, "parts": [{"type": "tabs"}]},
        });
        let uri = |hello: &str| -> Uri { format!("/api/connect?hello={hello}").parse().unwrap() };
        let opening = opening_of(&uri(&URL_SAFE_NO_PAD.encode(hello.to_string()))).unwrap();
        assert_eq!(opening.parts, [switchboard_protocol::state::Part::Tabs]);
        assert_eq!(opening.last.unwrap().change, 4);
        assert!(opening_of(&uri("nonsense")).is_none());
        assert!(opening_of(&"/api/connect".parse().unwrap()).is_none());
    }

    #[test]
    fn only_the_pages_files_and_pairing_come_before_pairing() {
        assert!(before_pairing("/", &Method::GET));
        assert!(before_pairing("/api/pair", &Method::POST));
        for path in ["/api/connect", "/api/events", "/api/tabs/1/screen"] {
            assert!(!before_pairing(path, &Method::GET), "{path}");
        }
        for path in ["/api/say", "/api/tabs/1/image", "/api/tabs/1/keys"] {
            assert!(!before_pairing(path, &Method::POST), "{path}");
        }
        assert!(!before_pairing("/", &Method::POST));
    }

    /// A PNG's width and height, from its IHDR.
    fn size_of(png: &[u8]) -> (u32, u32) {
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let at = |n: usize| u32::from_be_bytes(png[n..n + 4].try_into().unwrap());
        (at(16), at(20))
    }

    /// What an installed app needs: iOS's 180 icon on the page, the
    /// manifest's id and its 192 and 512 icons (one maskable), each served
    /// before pairing as the page's other files are.
    #[test]
    fn the_app_carries_its_home_screen_icons() {
        assert_eq!(size_of(ICON_180), (180, 180));
        assert_eq!(size_of(ICON_192), (192, 192));
        assert_eq!(size_of(ICON_512), (512, 512));
        let index = include_str!("../../assets/phone/index.html");
        assert!(index.contains(r#"rel="apple-touch-icon" sizes="180x180" href="/icon-180.png""#));
        let manifest: Value =
            serde_json::from_str(include_str!("../../assets/phone/manifest.webmanifest")).unwrap();
        assert_eq!(manifest["id"], "/");
        let icons = manifest["icons"].as_array().unwrap();
        let icon = |src: &str| icons.iter().find(|i| i["src"] == src).cloned();
        assert_eq!(icon("/icon-192.png").unwrap()["sizes"], "192x192");
        let large = icon("/icon-512.png").unwrap();
        assert_eq!(
            (large["sizes"].as_str(), large["purpose"].as_str()),
            (Some("512x512"), Some("maskable"))
        );
        for path in ["/icon-180.png", "/icon-192.png", "/icon-512.png"] {
            assert!(before_pairing(path, &Method::GET), "{path}");
        }
    }

    /// The service worker keeps a copy of the page's own files, and lets
    /// everything under /api/ go to the computer untouched.
    #[test]
    fn the_service_worker_keeps_the_apps_files_and_never_the_api() {
        let sw = include_str!("../../assets/phone/sw.js");
        assert!(sw.contains(r#"addEventListener("fetch""#));
        assert!(
            sw.contains(r#"url.pathname.startsWith("/api/") || !isShell(url)) return;"#),
            "a request under /api/ is left to the browser"
        );
        let shell = &sw[sw.find("const SHELL = [").unwrap()..];
        let shell = &shell[..shell.find("];").unwrap()];
        for file in [
            "\"/\"",
            "/app.js",
            "/markdown-it.min.js",
            "/app.css",
            "/icon-180.png",
            "/manifest.webmanifest",
        ] {
            assert!(shell.contains(file), "{file} kept");
        }
        assert!(!shell.contains("/api"), "nothing of the API kept: {shell}");
        // Each file it keeps is one the server serves before pairing.
        for path in shell.split('"').skip(1).step_by(2) {
            assert!(before_pairing(path, &Method::GET), "{path}");
        }
        // Mermaid is kept once a page has loaded it, never on install.
        assert!(!shell.contains("/mermaid.min.js"), "{shell}");
        let lazy = &sw[sw.find("const LAZY = [").unwrap()..];
        let lazy = &lazy[..lazy.find("];").unwrap()];
        assert!(lazy.contains("\"/mermaid.min.js\""), "{lazy}");
        for path in lazy.split('"').skip(1).step_by(2) {
            assert!(before_pairing(path, &Method::GET), "{path}");
        }
    }

    /// Mermaid's browser build is served as JavaScript, with the page's
    /// CSP as every response carries it, unchanged: no inline style or
    /// script, images from `data:` and `blob:` alone.
    #[tokio::test]
    async fn mermaid_is_served_with_the_csp_unchanged() {
        use tower_service::Service;
        let mut router = Router::new()
            .route("/mermaid.min.js", get(|| file("mermaid.min.js")))
            .layer(middleware::from_fn(headers));
        let req = axum::http::Request::get("/mermaid.min.js")
            .body(axum::body::Body::empty())
            .unwrap();
        let res = router.call(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            res.headers()[header::CONTENT_TYPE],
            "text/javascript; charset=utf-8"
        );
        assert_eq!(
            res.headers()[header::CONTENT_SECURITY_POLICY],
            "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data: blob:; connect-src 'self'; manifest-src 'self'; worker-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"
        );
        let body = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        assert!(body.ends_with(b"globalThis[\"mermaid\"] = globalThis.__esbuild_esm_mermaid_nm[\"mermaid\"].default;\n"));
        assert!(before_pairing("/mermaid.min.js", &Method::GET));
    }

    /// A picture is kept by the phone's browser, and nothing else asked of
    /// the api is.
    #[tokio::test]
    async fn only_a_picture_is_kept_by_the_browser() {
        use tower_service::Service;
        let read = || async {
            picture_file(Reply::Picture {
                picture: PictureId("a.png".into()),
                media: "image/png".into(),
                data: util::base64(b"png"),
            })
        };
        let mut router = Router::new()
            .route("/api/pictures/a.png", get(read))
            .route("/api/me", get(|| async { "me" }))
            .layer(middleware::from_fn(headers));
        for (path, kept) in [
            ("/api/pictures/a.png", "private, max-age=2592000, immutable"),
            ("/api/me", "no-store"),
        ] {
            let asked = Request::get(path).body(axum::body::Body::empty()).unwrap();
            let answer = router.call(asked).await.unwrap();
            assert_eq!(answer.headers()[header::CACHE_CONTROL], kept, "{path}");
        }
    }

    /// What a browser reads when its request's headers arrive, then its
    /// body, at a route that takes none.
    async fn answer_to_a_late_body(admitted: bool) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let gate = move |req, next| {
            let refused = (!admitted).then(|| StatusCode::FORBIDDEN.into_response());
            read_then_answer(refused, req, next)
        };
        let router = Router::new()
            .route("/stop", post(|| async { "stopped" }))
            .layer(middleware::from_fn(gate));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, router).await });
        let mut stream = tokio::net::TcpStream::connect(at).await.unwrap();
        let head = format!(
            "POST /stop HTTP/1.1\r\nHost: {at}\r\nConnection: close\r\nContent-Length: 2\r\n\r\n"
        );
        let moment = Duration::from_millis(200);
        stream.write_all(head.as_bytes()).await.unwrap();
        tokio::time::sleep(moment).await;
        stream.write_all(b"{}").await.unwrap();
        // Read once a reset has had time to arrive, which loses an answer
        // not read yet.
        tokio::time::sleep(moment).await;
        let mut out = String::new();
        let read = stream.read_to_string(&mut out).await;
        server.abort();
        read.map_or_else(|e| format!("lost: {e}"), |_| out)
    }

    #[tokio::test]
    async fn an_admitted_request_is_answered_once_its_body_is_read() {
        let out = answer_to_a_late_body(true).await;
        assert!(out.starts_with("HTTP/1.1 200"), "{out}");
    }

    #[tokio::test]
    async fn a_refused_request_gets_its_403_with_a_body_on_its_way() {
        let out = answer_to_a_late_body(false).await;
        assert!(out.starts_with("HTTP/1.1 403"), "{out}");
    }

    #[tokio::test]
    async fn a_refused_request_is_read_only_so_far() {
        const CHUNK: usize = 1024;
        let read = Arc::new(Mutex::new(0));
        let counted = read.clone();
        let chunks = (0..images::MAX_BYTES / CHUNK).map(move |_| {
            *counted.lock().unwrap() += CHUNK;
            Ok::<_, std::io::Error>(vec![0u8; CHUNK])
        });
        let body = axum::body::Body::from_stream(futures_util::stream::iter(chunks));
        read_a_little(body).await;
        let read = *read.lock().unwrap();
        assert!(read <= REFUSED_BYTES + CHUNK, "{read}");
    }
}
