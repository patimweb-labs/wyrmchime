//! The way in for browsers: a page and one WebSocket on the same port, but
//! TCP. A proxy in front of it adds HTTPS. Behind the login a browser is a
//! member like any other, so all rules stay in `server.rs`.
use crate::net::{files, identity, Budget, Link, Links, Media, Pending, Wire};
use crate::net::{limit, CONTROL_QUEUE, FRAMES, LIMIT, MAX_FRAME, MEDIA_BURST, MEDIA_RATE};
use anyhow::{bail, ensure, Context, Result};
use axum::{
    body::Body,
    extract::{
        ws::{close_code, CloseFrame, Message, WebSocket, WebSocketUpgrade},
        ConnectInfo, DefaultBodyLimit, Path, State,
    },
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use bytes::Bytes;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::{sync::mpsc, time::timeout};

#[derive(Clone)]
struct Gate {
    events: mpsc::Sender<Vec<u8>>,
    pool: Links,
    pending: Arc<Mutex<HashMap<IpAddr, usize>>>,
}
/// Only this page's own files, and nobody may put it into a frame.
const POLICY: &str =
    "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; font-src 'self'; \
    img-src 'self' blob:; media-src 'self' blob:; connect-src 'self'; worker-src 'self'; \
    manifest-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

fn page(kind: &'static str, data: &'static [u8]) -> Response {
    let mut r = Bytes::from_static(data).into_response();
    let h = r.headers_mut();
    for (name, value) in [
        (header::CONTENT_TYPE, kind),
        (header::CONTENT_SECURITY_POLICY, POLICY),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CACHE_CONTROL, "no-cache"),
    ] {
        h.insert(name, HeaderValue::from_static(value));
    }
    r
}
/// Two megabytes, a third of that when packed. Every browser unpacks it.
async fn packed() -> Response {
    let mut r = page("application/wasm", include_bytes!("keys_bg.wasm.gz"));
    let gzip = HeaderValue::from_static("gzip");
    r.headers_mut().insert(header::CONTENT_ENCODING, gzip);
    r
}
pub(crate) async fn serve(addr: SocketAddr, events: mpsc::Sender<Vec<u8>>, pool: Links) {
    let listener = crate::net::socket(addr, true).map(std::net::TcpListener::from);
    let listener = match listener.and_then(tokio::net::TcpListener::from_std) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Wyrmchime · Web aus: {e}");
            return;
        }
    };
    const JS: &str = "text/javascript; charset=utf-8";
    macro_rules! file {
        ($name:literal, $kind:expr) => {
            get(|| async { page($kind, include_bytes!($name)) })
        };
    }
    let app = Router::new()
        .route("/", file!("index.html", "text/html; charset=utf-8"))
        .route("/app.js", file!("app.js", JS))
        .route("/extra.js", file!("extra.js", JS))
        .route("/sealed.js", file!("sealed.js", JS))
        .route("/keys.js", file!("keys.js", JS))
        .route("/keys_bg.wasm", get(packed))
        .route(
            "/emoji.tsv",
            file!("../../assets/emoji.tsv", "text/plain; charset=utf-8"),
        )
        .route("/worklet.js", file!("worklet.js", JS))
        .route("/style.css", file!("style.css", "text/css; charset=utf-8"))
        .route("/icon.png", file!("icon.png", "image/png"))
        .route("/icon-192.png", file!("icon-192.png", "image/png"))
        .route("/icon-512.png", file!("../../assets/icon.png", "image/png"))
        .route("/icon-rund.png", file!("icon-rund.png", "image/png"))
        .route("/sw.js", file!("sw.js", JS))
        .route(
            "/app.webmanifest",
            file!("app.webmanifest", "application/manifest+json"),
        )
        .route("/bild.webp", file!("bild.webp", "image/webp"))
        .route(
            "/lang.tsv",
            file!("../../assets/lang.tsv", "text/plain; charset=utf-8"),
        )
        .route(
            "/inter.ttf",
            file!("../../assets/Inter-Regular.ttf", "font/ttf"),
        )
        .route(
            "/inter-bold.ttf",
            file!("../../assets/Inter-SemiBold.ttf", "font/ttf"),
        )
        .route("/lucide.ttf", file!("../../assets/lucide.ttf", "font/ttf"))
        .route(
            "/realm.ttf",
            file!("../../assets/AlegreyaSans-Medium.ttf", "font/ttf"),
        )
        .route(
            "/realm-bold.ttf",
            file!("../../assets/AlegreyaSans-ExtraBold.ttf", "font/ttf"),
        )
        .route(
            "/vault.ttf",
            file!("../../assets/PlexMono-Regular.ttf", "font/ttf"),
        )
        .route(
            "/vault-bold.ttf",
            file!("../../assets/PlexMono-SemiBold.ttf", "font/ttf"),
        )
        .route(
            "/pact.ttf",
            file!("../../assets/Spectral-Medium.ttf", "font/ttf"),
        )
        .route(
            "/pact-bold.ttf",
            file!("../../assets/Spectral-Bold.ttf", "font/ttf"),
        )
        .route("/ws", get(enter))
        .route("/datei/{token}", get(download).put(upload))
        .layer(DefaultBodyLimit::disable())
        .with_state(Gate {
            events,
            pool,
            pending: Arc::default(),
        });
    let app = app.into_make_service_with_connect_info::<SocketAddr>();
    if let Err(e) = axum::serve(listener, app).await {
        eprintln!("Wyrmchime · Web: {e}")
    }
}
/// The proxy names the real address. Others could write anything there.
fn source(peer: SocketAddr, headers: &HeaderMap) -> IpAddr {
    let ip = peer.ip().to_canonical();
    let near = match ip {
        IpAddr::V4(v) => v.is_private() || v.is_loopback(),
        IpAddr::V6(v) => v.is_loopback() || v.is_unique_local(),
    };
    let named = || {
        let all = headers.get("x-forwarded-for")?.to_str().ok()?;
        all.rsplit(',').next()?.trim().parse().ok()
    };
    near.then(named).flatten().unwrap_or(ip)
}
/// Other websites cannot use a visitor's browser to come in here.
fn same_origin(h: &HeaderMap) -> bool {
    let text = |n| h.get(n).and_then(|v: &HeaderValue| v.to_str().ok());
    let Some(origin) = text(header::ORIGIN) else {
        return false;
    };
    let host = |s: &str| {
        let s = s.split_once("://").map_or(s, |p| p.1);
        // A proxy may leave the port out.
        match s.rsplit_once(':') {
            Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name.to_lowercase(),
            _ => s.to_lowercase(),
        }
    };
    text(header::HOST).is_some_and(|h| host(h) == host(origin))
}
async fn enter(
    State(g): State<Gate>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !same_origin(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(guard) = Pending::enter(&g.pending, source(peer, &headers)) else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    ws.max_message_size(MAX_FRAME + 16)
        .max_frame_size(MAX_FRAME + 16)
        .on_upgrade(move |socket| async move {
            let _ = session(socket, g, guard).await;
        })
}
async fn close(ws: &mut WebSocket, reason: &str) {
    let frame = CloseFrame {
        code: close_code::POLICY,
        reason: reason.into(),
    };
    let _ = timeout(Duration::from_secs(2), ws.send(Message::Close(Some(frame)))).await;
}
/// The browser signs a fresh number with its key and shows its link, if any.
async fn login(ws: &mut WebSocket) -> Result<i64> {
    let mut nonce = [0; 32];
    getrandom::getrandom(&mut nonce).map_err(|_| anyhow::anyhow!("RNG"))?;
    ws.send(Message::Binary(nonce.to_vec().into())).await?;
    let Some(Ok(Message::Binary(m))) = ws.recv().await else {
        bail!("login")
    };
    ensure!((96..=160).contains(&m.len()), "login");
    let signed = [b"Wyrmchime-Web-v1", &nonce[..]].concat();
    let link = std::str::from_utf8(&m[96..])?;
    identity::admit(&signed, m[..96].try_into()?, link)
}
async fn session(mut ws: WebSocket, g: Gate, pending: Pending) -> Result<()> {
    let uid = match timeout(Duration::from_secs(8), login(&mut ws)).await {
        Ok(Ok(uid)) => uid,
        Ok(Err(e)) => {
            close(&mut ws, &e.to_string()).await;
            return Ok(());
        }
        Err(_) => return Ok(()),
    };
    drop(pending);
    let (media, mut frames) = mpsc::channel::<(Bytes, i32)>(FRAMES as usize);
    let (control, mut orders) = mpsc::channel::<Vec<u8>>(CONTROL_QUEUE);
    // About 200 ms of a few speakers. What does not fit is too late anyway.
    let (voice, mut voices) = mpsc::channel::<Vec<u8>>(40);
    let (end, mut ended) = mpsc::channel::<u8>(1);
    let wire = Wire::Web { voice, end };
    let media = Media::new(media, wire.clone());
    let inflight = media.inflight.clone();
    let Some(id) = Link::enter(&g.pool, control, wire, media) else {
        close(&mut ws, "Der Server ist voll.").await;
        return Ok(());
    };
    let hello = [&[id, 1][..], uid.to_string().as_bytes()].concat();
    // Tells the browser its number. From here on the hub takes over.
    let _ = ws.send(Message::Binary(hello[1..].to_vec().into())).await;
    let _ = g.events.send(hello).await;
    let mut control = Budget::new(40., 20.);
    let mut speech = Budget::new(30., 75.);
    let mut count = Budget::new(60., 80.);
    let mut volume = Budget::new(MEDIA_BURST, MEDIA_RATE);
    let mut alive = tokio::time::interval(Duration::from_secs(10));
    let mut quiet = 0;
    let slow = Duration::from_secs(12);
    loop {
        // Voice first, pictures last.
        let out: Bytes = tokio::select! {
            biased;
            code = ended.recv() => {
                close(&mut ws, crate::net::explain(code.unwrap_or(0).into()).unwrap_or("")).await;
                break;
            }
            Some(m) = voices.recv() => m.into(),
            Some(m) = orders.recv() => m.into(),
            m = ws.recv() => {
                quiet = 0;
                let m = match m {
                    Some(Ok(Message::Binary(m))) => m,
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                    _ => break,
                };
                let Some(&kind) = m.first() else { break };
                let message = || [&[id][..], &m].concat();
                match kind {
                    2 if m.len() <= LIMIT => {
                        if speech.take(1.) {
                            let _ = g.events.try_send(message());
                        }
                    }
                    12 => {
                        if count.take(1.) && volume.take(m.len() as f32) {
                            let _ = g.events.try_send(message());
                        }
                    }
                    // How long the way is, measured by the browser.
                    255 if m.len() <= 16 => {
                        if !control.take(0.2) || timeout(slow, ws.send(Message::Binary(m))).await.is_err() {
                            break;
                        }
                    }
                    3..=254 if m.len() <= limit(kind) => {
                        while !control.take(1.) {
                            tokio::time::sleep(Duration::from_millis(25)).await;
                        }
                        if g.events.send(message()).await.is_err() {
                            break;
                        }
                    }
                    _ => break,
                }
                continue;
            }
            _ = alive.tick() => {
                quiet += 1;
                if quiet > 3 || ws.send(Message::Ping(Bytes::new())).await.is_err() {
                    break;
                }
                continue;
            }
            Some((frame, _)) = frames.recv() => {
                let len = frame.len();
                let sent = timeout(slow, ws.send(Message::Binary(frame))).await;
                inflight.fetch_sub(len, Ordering::Relaxed);
                if !matches!(sent, Ok(Ok(()))) {
                    break;
                }
                continue;
            }
        };
        if !matches!(
            timeout(slow, ws.send(Message::Binary(out))).await,
            Ok(Ok(()))
        ) {
            break;
        }
    }
    let _ = g.events.send(vec![id, 0]).await;
    Ok(())
}
fn token(s: &str) -> Option<files::Token> {
    hex::decode(s).ok()?.try_into().ok()
}
/// Whoever knows the token was told it by the server.
async fn upload(
    State(g): State<Gate>,
    Path(name): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> StatusCode {
    let Some(t) = token(&name).filter(|_| same_origin(&headers)) else {
        return StatusCode::NOT_FOUND;
    };
    let input = files::Input::Web(body.into_data_stream());
    match files::accept(t, None, input, g.events).await {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(_) => StatusCode::BAD_REQUEST,
    }
}
async fn download(Path(name): Path<String>) -> Response {
    let load = async {
        let t = token(&name).context("token")?;
        let (file, size) = files::open(&t).await?;
        let body = Body::from_stream(tokio_util::io::ReaderStream::with_capacity(file, 32 << 10));
        let mut r = body.into_response();
        let h = r.headers_mut();
        h.insert(header::CONTENT_LENGTH, size.into());
        for (name, value) in [
            // Never shown as a page of this site, whatever is inside.
            (header::CONTENT_TYPE, "application/octet-stream"),
            (header::CONTENT_DISPOSITION, "attachment"),
            (
                header::CONTENT_SECURITY_POLICY,
                "sandbox; default-src 'none'",
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "private, no-store"),
        ] {
            h.insert(name, HeaderValue::from_static(value));
        }
        anyhow::Ok(r)
    };
    load.await
        .unwrap_or_else(|_| StatusCode::NOT_FOUND.into_response())
}
#[test]
fn other_sites_stay_out() {
    let check = |origin: &str, host: &str| {
        let mut h = HeaderMap::new();
        h.insert(header::ORIGIN, origin.parse().unwrap());
        h.insert(header::HOST, host.parse().unwrap());
        same_origin(&h)
    };
    assert!(check("https://chat.example", "chat.example"));
    assert!(check("https://chat.example:8443", "Chat.example"));
    assert!(check("http://127.0.0.1:7443", "127.0.0.1:7443"));
    assert!(!check("https://evil.example", "chat.example"));
    assert!(!check("https://chat.example.evil", "chat.example"));
    assert!(!check("null", "chat.example"));
    assert!(!same_origin(&HeaderMap::new()));
}
#[test]
fn only_a_proxy_nearby_names_addresses() {
    let mut h = HeaderMap::new();
    h.insert("x-forwarded-for", "1.1.1.1, 9.9.9.9".parse().unwrap());
    let from = |s: &str| source(s.parse().unwrap(), &h).to_string();
    assert_eq!(from("192.168.1.2:50"), "9.9.9.9");
    assert_eq!(from("8.8.8.8:50"), "8.8.8.8");
}
