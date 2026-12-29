pub mod files;
pub mod identity;
use anyhow::{bail, ensure, Context, Result};
use bytes::Bytes;
use futures_util::{stream::FuturesUnordered, StreamExt};
use quinn::crypto::rustls::{QuicClientConfig, QuicServerConfig};
use quinn::{Connection, Endpoint, TransportConfig};
use rustls::crypto::aws_lc_rs::{self, cipher_suite, kx_group};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use socket2::{Domain, Socket, Type};
use std::{
    collections::HashMap,
    fs,
    io::{ErrorKind, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::mpsc,
    task::JoinSet,
    time::timeout,
};
type Sender = mpsc::Sender<Vec<u8>>;

// Close codes. The client translates them into a readable reason.
const QUEUE_FULL: u8 = 2;
const SERVER_FULL: u8 = 3;
const REFUSED: u8 = 4;
pub const KICKED: u8 = 5;
pub const BANNED: u8 = 6;
pub const REPLACED: u8 = 7;
pub const NO_ACCESS: u8 = 8;
pub const BAD_NAME: u8 = 9;
pub const LINK_OVER: u8 = 10;
const LINK_ENDED: &str = "Der Einladungslink ist abgelaufen oder wurde widerrufen.";
const NO_LINK: &str = "Für diesen Browser fehlt eine Einladung.";

pub(crate) fn explain(code: u64) -> Option<&'static str> {
    Some(match u8::try_from(code).ok()? {
        QUEUE_FULL => "Verbindung zu langsam. Bitte neu verbinden.",
        SERVER_FULL => "Der Server ist voll.",
        REFUSED => "Der Server hat die Einladung abgelehnt.",
        KICKED => "Ein Moderator hat deine Verbindung getrennt.",
        BANNED => "Deine Identität ist auf diesem Server gesperrt.",
        REPLACED => "Du bist jetzt in einem anderen Fenster verbunden.",
        NO_ACCESS => "Dein Zugang zu diesem Raum wurde entzogen.",
        LINK_OVER => LINK_ENDED,
        BAD_NAME => "Dieser Anzeigename ist nicht erlaubt.",
        _ => return None,
    })
}
/// Whether trying again may help. Someone who was removed stays out, and two
/// windows must not take turns replacing each other.
pub fn passing(reason: &str) -> bool {
    let decided = [
        KICKED, BANNED, REPLACED, REFUSED, BAD_NAME, NO_ACCESS, LINK_OVER,
    ]
    .iter()
    .filter_map(|c| explain(*c as u64))
    .any(|r| r == reason);
    let settled = ["verschiedene Versionen", "Einladung", "Schlüssel"];
    !decided && !settled.iter().any(|s| reason.contains(s))
}
fn close_reason(c: &Connection) -> Option<&'static str> {
    use quinn::ConnectionError::*;
    match c.close_reason()? {
        ApplicationClosed(e) => explain(e.error_code.into_inner()),
        TimedOut => Some("Zeitüberschreitung. Der Server antwortet nicht mehr."),
        _ => None,
    }
}

/// What the transport knows about the path. Counters only ever grow.
#[derive(Clone, Copy, Default, Debug)]
pub struct Health {
    pub rtt: Duration,
    pub sent: u64,
    pub lost: u64,
}
/// Outgoing pictures of one connection. Each one travels on a stream of its
/// own, below voice and control messages, and expires instead of piling up.
#[derive(Clone)]
pub struct Media {
    tx: mpsc::Sender<(Bytes, i32)>,
    wire: Wire,
    pub(crate) inflight: Arc<AtomicUsize>,
}
/// How a member is connected.
#[derive(Clone)]
pub(crate) enum Wire {
    Quic(Connection),
    /// A browser: queues that its task empties.
    Web {
        voice: Sender,
        end: mpsc::Sender<u8>,
    },
}
impl Wire {
    fn close(&self, code: u8, why: &[u8]) {
        match self {
            Wire::Quic(c) => c.close(code.into(), why),
            Wire::Web { end, .. } => {
                let _ = end.try_send(code);
            }
        }
    }
    fn voice(&self, data: Vec<u8>) {
        match self {
            Wire::Quic(c) => {
                let _ = c.send_datagram(data.into());
            }
            Wire::Web { voice, .. } => {
                let _ = voice.try_send(data);
            }
        }
    }
}
impl Media {
    pub(crate) fn new(tx: mpsc::Sender<(Bytes, i32)>, wire: Wire) -> Self {
        Self {
            tx,
            wire,
            inflight: Arc::default(),
        }
    }
    /// Whether the path can take another picture of about this size without
    /// delaying everything after it. Ask before encoding, not afterwards.
    pub fn ready(&self, len: usize) -> bool {
        let waiting = self.inflight.load(Ordering::Relaxed);
        if waiting == 0 {
            return true;
        }
        let Wire::Quic(conn) = &self.wire else {
            // TCP hides the state of the path. What waits here tells enough.
            return waiting + len < 400_000;
        };
        let rtt = conn.rtt().as_secs_f32().max(0.002);
        let window = conn.stats().path.cwnd as f32;
        // What the path carries in one round trip plus a quarter of a second.
        ((waiting + len) as f32) < (window * (1. + 0.25 / rtt)).min(4_000_000.)
    }
    /// Cameras are small and go before a shared screen.
    pub fn send(&self, frame: Bytes, camera: bool) -> bool {
        let len = frame.len();
        if len > MAX_FRAME || !self.ready(len) {
            return false;
        }
        self.inflight.fetch_add(len, Ordering::Relaxed);
        let ok = self
            .tx
            .try_send((frame, if camera { -5 } else { -10 }))
            .is_ok();
        if !ok {
            self.inflight.fetch_sub(len, Ordering::Relaxed);
        }
        ok
    }
    pub fn health(&self) -> Health {
        let Wire::Quic(conn) = &self.wire else {
            return Health::default();
        };
        let path = conn.stats().path;
        Health {
            rtt: conn.rtt(),
            sent: path.sent_packets,
            lost: path.lost_packets,
        }
    }
}
pub(crate) struct Link {
    control: Sender,
    wire: Wire,
    media: Media,
}
impl Link {
    /// Takes a free place, if there is one.
    pub(crate) fn enter(pool: &Links, control: Sender, wire: Wire, media: Media) -> Option<u8> {
        let mut links = pool.lock().unwrap();
        let id = (1..=64).find(|i| links[*i].is_none())?;
        links[id] = Some(Link {
            control,
            wire,
            media,
        });
        Some(id as u8)
    }
}
pub(crate) type Links = Arc<Mutex<[Option<Link>; 65]>>;
pub struct Network {
    links: Links,
    events: mpsc::Receiver<Vec<u8>>,
    inject: mpsc::Sender<Vec<u8>>,
    cancel: Option<tokio::sync::oneshot::Sender<()>>,
    runtime: tokio::runtime::Handle,
}
impl Drop for Network {
    fn drop(&mut self) {
        if let Some(tx) = self.cancel.take() {
            let _ = tx.send(());
        }
    }
}
impl Network {
    pub fn start(addr: String, file: String, host: bool) -> Self {
        Self::with_key(addr, file, host, None)
    }
    pub fn with_key(
        addr: String,
        file: String,
        host: bool,
        key: Option<std::path::PathBuf>,
    ) -> Self {
        let (tx, events) = mpsc::channel(512);
        let inject = tx.clone();
        let links: Links = Arc::new(Mutex::new(std::array::from_fn(|_| None)));
        let pool = links.clone();
        let (cancel, rx) = tokio::sync::oneshot::channel();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let runtime = rt.handle().clone();
        std::thread::spawn(move || {
            let result = rt.block_on(async {
                tokio::select! {
                 x=run(addr,file,host,tx.clone(),pool,key)=>x,
                 _=rx=>Ok(())
                }
            });
            let mut reason = vec![0, 0];
            if let Err(e) = result {
                reason.extend(format!("{e:#}").bytes());
            }
            let _ = tx.blocking_send(reason);
        });
        Self {
            links,
            events,
            inject,
            cancel: Some(cancel),
            runtime,
        }
    }
    /// Lets another thread of the server add its results to the same queue.
    pub fn injector(&self) -> mpsc::Sender<Vec<u8>> {
        self.inject.clone()
    }
    pub fn recv(&mut self) -> Option<Vec<u8>> {
        let v = self.events.blocking_recv()?;
        if v[0] != 0 && v[1] == 0 {
            self.links.lock().unwrap()[v[0] as usize] = None;
        }
        Some(v)
    }
    pub fn poll(&mut self) -> Option<Vec<u8>> {
        self.events.try_recv().ok()
    }
    pub fn send(&self, id: u8, data: Vec<u8>) {
        if data.is_empty() || data.len() > LONG {
            return;
        }
        if let Some(Some(link)) = self.links.lock().unwrap().get(id as usize) {
            if data[0] == 0 {
                let code = data.get(1).copied().unwrap_or(1);
                link.wire.close(code, b"disconnected");
            } else if data[0] == 2 {
                link.wire.voice(data);
            } else if link.control.try_send(data).is_err() {
                link.wire.close(QUEUE_FULL, b"control queue full");
            }
        }
    }
    /// Starts sending or loading a file. For the app, which has one connection.
    pub fn transfer(
        &self,
        token: files::Token,
        size: u64,
        job: files::Job,
    ) -> Option<Arc<files::Transfer>> {
        let Wire::Quic(conn) = self.links.lock().unwrap()[1].as_ref()?.wire.clone() else {
            return None;
        };
        Some(files::start(&self.runtime, conn, token, size, job))
    }
    /// Channel for pictures to this connection.
    pub fn media(&self, id: u8) -> Option<Media> {
        let links = self.links.lock().unwrap();
        links.get(id as usize)?.as_ref().map(|l| l.media.clone())
    }
}
pub(crate) const LIMIT: usize = 8192;
/// Lists of the server and sealed messages with their keys may be longer.
pub(crate) const LONG: usize = 60_000;
/// Longest message of this kind that a member may send.
pub(crate) fn limit(kind: u8) -> usize {
    if matches!(kind, 4 | 15 | 40 | 41 | 43) {
        LONG
    } else {
        LIMIT
    }
}
// A join announces up to 64 people at once, so the queue must hold more.
pub(crate) const CONTROL_QUEUE: usize = 512;
// Handshakes in progress. Members already connected are not affected by them.
const PENDING: usize = 64;
const PENDING_PER_IP: usize = 16;
/// Largest encoded picture. Only sharp full-screen key frames get near it.
pub const MAX_FRAME: usize = 500_000;
/// Pictures per connection that may arrive at the same time.
pub(crate) const FRAMES: u32 = 48;
/// Bytes of pictures a member may send per second, and in one burst.
pub(crate) const MEDIA_RATE: f32 = 1_500_000.;
pub(crate) const MEDIA_BURST: f32 = 2_000_000.;
/// Changes with every incompatible message format.
const PROTOCOL: &[u8] = b"wyrmchime/4";
// No classical-only fallback. QUIC Initial protection is separate from application keys.
fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    let mut p = aws_lc_rs::default_provider();
    p.kx_groups = vec![kx_group::X25519MLKEM768];
    p.cipher_suites = vec![
        cipher_suite::TLS13_AES_256_GCM_SHA384,
        cipher_suite::TLS13_AES_128_GCM_SHA256,
    ];
    Arc::new(p)
}
fn initial() -> rustls::quic::Suite {
    cipher_suite::TLS13_AES_128_GCM_SHA256
        .tls13()
        .unwrap()
        .quic_suite()
        .unwrap()
}
fn tuning(host: bool) -> Arc<TransportConfig> {
    let mut t = TransportConfig::default();
    t.keep_alive_interval(Some(Duration::from_secs(3)));
    t.max_idle_timeout(Some(Duration::from_secs(12).try_into().unwrap()));
    // The control stream and three files at a time.
    t.max_concurrent_bidi_streams(4u32.into())
        .max_concurrent_uni_streams(FRAMES.into())
        .stream_receive_window((MAX_FRAME as u32).into())
        .receive_window(3_000_000u32.into())
        .send_window(4_000_000)
        // Finish older pictures before newer ones.
        .send_fairness(false);
    // Voice that waited longer than about 200 ms is dropped, oldest first.
    // The server queues several speakers for one listener.
    t.datagram_send_buffer_size(if host { 12000 } else { 2000 });
    Arc::new(t)
}
pub(crate) fn save(path: &str, bytes: &[u8]) -> Result<()> {
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
        .create_new(true)
        .write(true)
        .open(path)?
        .write_all(bytes)?;
    Ok(())
}
/// A socket for this address. `[::]` also takes IPv4, or nothing but IPv4
/// where IPv6 is switched off.
pub(crate) fn socket(addr: SocketAddr, tcp: bool) -> std::io::Result<Socket> {
    let open = |addr: SocketAddr| -> std::io::Result<Socket> {
        let kind = if tcp { Type::STREAM } else { Type::DGRAM };
        let s = Socket::new(Domain::for_address(addr), kind, None)?;
        if addr.is_ipv6() {
            s.set_only_v6(false)?;
        }
        // Windows would let another program take the port over.
        #[cfg(unix)]
        if tcp {
            s.set_reuse_address(true)?;
        }
        s.set_nonblocking(true)?;
        s.bind(&addr.into())?;
        if tcp {
            s.listen(256)?;
        }
        Ok(s)
    };
    match open(addr) {
        Err(e) if addr.ip() == Ipv6Addr::UNSPECIFIED && e.kind() != ErrorKind::AddrInUse => {
            open((Ipv4Addr::UNSPECIFIED, addr.port()).into())
        }
        r => r,
    }
}
/// Whoever has one IPv6 address usually has the whole /64 around it.
fn origin(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v) => Ipv6Addr::from_bits(v.to_bits() >> 64 << 64).into(),
        v4 => v4,
    }
}
/// IPv6 and IPv4 by turns, the order of the system otherwise.
fn by_turns(all: impl Iterator<Item = SocketAddr>) -> Vec<SocketAddr> {
    let (six, four): (Vec<_>, Vec<_>) = all.partition(|a| a.is_ipv6());
    let n = six.len().max(four.len());
    (0..n)
        .flat_map(|i| [six.get(i), four.get(i)])
        .flatten()
        .copied()
        .take(6)
        .collect()
}
/// Counts unfinished handshakes per source address.
pub(crate) struct Pending {
    counts: Arc<Mutex<HashMap<IpAddr, usize>>>,
    ip: IpAddr,
}
impl Pending {
    pub(crate) fn enter(counts: &Arc<Mutex<HashMap<IpAddr, usize>>>, ip: IpAddr) -> Option<Self> {
        let ip = origin(ip);
        let mut map = counts.lock().unwrap();
        if map.values().sum::<usize>() >= PENDING
            || map.get(&ip).is_some_and(|n| *n >= PENDING_PER_IP)
        {
            return None;
        }
        *map.entry(ip).or_default() += 1;
        Some(Self {
            counts: counts.clone(),
            ip,
        })
    }
}
impl Drop for Pending {
    fn drop(&mut self) {
        let mut map = self.counts.lock().unwrap();
        if let Some(n) = map.get_mut(&self.ip) {
            *n -= 1;
            if *n == 0 {
                map.remove(&self.ip);
            }
        }
    }
}
async fn run(
    addr: String,
    file: String,
    host: bool,
    events: Sender,
    pool: Links,
    key: Option<std::path::PathBuf>,
) -> Result<()> {
    if host {
        let keyfile = format!("{file}.key");
        if !std::path::Path::new(&file).exists() {
            ensure!(
                !std::path::Path::new(&keyfile).exists(),
                "{keyfile} existiert, aber die Einladung {file} fehlt."
            );
            let id = rcgen::generate_simple_self_signed(vec!["wyrmchime.local".to_owned()])?;
            let mut secret = vec![0; 32];
            getrandom::getrandom(&mut secret).map_err(|_| anyhow::anyhow!("RNG"))?;
            secret.extend(id.cert.der().as_ref());
            save(&keyfile, &id.key_pair.serialize_der())?;
            save(&file, &secret)?;
        }
        let invite = read_invite(&file)?;
        let mut tls = rustls::ServerConfig::builder_with_provider(provider())
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from(invite[32..].to_vec())],
                PrivatePkcs8KeyDer::from(fs::read(keyfile)?).into(),
            )?;
        tls.alpn_protocols = vec![PROTOCOL.to_vec()];
        tls.send_tls13_tickets = 0;
        tls.ignore_client_order = true;
        let mut cfg = quinn::ServerConfig::with_crypto(Arc::new(QuicServerConfig::with_initial(
            Arc::new(tls),
            initial(),
        )?));
        cfg.transport_config(tuning(true));
        let ep = Endpoint::new(
            Default::default(),
            Some(cfg),
            socket(addr.parse()?, false)?.into(),
            Arc::new(quinn::TokioRuntime),
        )?;
        identity::init(&file)?;
        files::init(&file)?;
        let here = ep.local_addr()?;
        if std::env::var("WYRMCHIME_WEB").as_deref() != Ok("0") {
            tokio::spawn(crate::gate::serve(here, events.clone(), pool.clone()));
        }
        eprintln!("Wyrmchime · UDP {here}");
        let counts = Arc::new(Mutex::new(HashMap::new()));
        while let Some(incoming) = ep.accept().await {
            // Spoofed source addresses never get as far as a TLS handshake.
            if !incoming.remote_address_validated() {
                let _ = incoming.retry();
                continue;
            }
            let Some(guard) = Pending::enter(&counts, incoming.remote_address().ip()) else {
                incoming.refuse();
                continue;
            };
            let tx = events.clone();
            let links = pool.clone();
            let token = invite[..32].to_vec();
            tokio::spawn(async move {
                if let Ok(Ok(c)) = timeout(Duration::from_secs(5), incoming).await {
                    let _ = session(c, tx, Some(guard), token, links, None).await;
                }
            });
        }
    } else {
        let invite = read_invite(&file)?;
        let mut roots = rustls::RootCertStore::empty();
        roots
            .add(CertificateDer::from(invite[32..].to_vec()))
            .context("Die Einladung ist beschädigt.")?;
        let mut tls = rustls::ClientConfig::builder_with_provider(provider())
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_root_certificates(roots)
            .with_no_client_auth();
        tls.alpn_protocols = vec![PROTOCOL.to_vec()];
        tls.resumption = rustls::client::Resumption::disabled();
        let mut cfg = quinn::ClientConfig::new(Arc::new(QuicClientConfig::with_initial(
            Arc::new(tls),
            initial(),
        )?));
        cfg.transport_config(tuning(false));
        let found = tokio::net::lookup_host(&addr)
            .await
            .with_context(|| format!("Adresse nicht gefunden: {addr}"))?;
        // All addresses take part, each one a little later. The first
        // connection wins, so a broken IPv6 costs nothing but a moment.
        let mut tries: FuturesUnordered<_> = by_turns(found)
            .into_iter()
            .enumerate()
            .map(|(i, remote)| {
                let cfg = cfg.clone();
                async move {
                    tokio::time::sleep(Duration::from_millis(250) * i as u32).await;
                    let any: IpAddr = match remote {
                        SocketAddr::V4(_) => Ipv4Addr::UNSPECIFIED.into(),
                        SocketAddr::V6(_) => Ipv6Addr::UNSPECIFIED.into(),
                    };
                    let mut ep = Endpoint::client((any, 0).into()).ok()?;
                    ep.set_default_client_config(cfg);
                    let c = ep.connect(remote, "wyrmchime.local").ok()?.await;
                    Some(c.map(|c| (ep, c)))
                }
            })
            .collect();
        let race = async {
            let mut told = None;
            while let Some(r) = tries.next().await {
                match r {
                    Some(Ok(c)) => return Some(Ok(c)),
                    // What the server says counts more than silence.
                    Some(Err(e)) if told.is_none() || e != quinn::ConnectionError::TimedOut => {
                        told = Some(Err(e))
                    }
                    _ => (),
                }
            }
            told
        };
        let done = timeout(Duration::from_secs(6), race).await;
        drop(tries);
        // The endpoint has to live as long as the connection.
        let (_ep, c) = done
            .ok()
            .flatten()
            .context("Server nicht erreichbar. Adresse und UDP-Port prüfen.")?
            .map_err(|e| match e {
                // TLS alert 120: no common application protocol.
                quinn::ConnectionError::ConnectionClosed(ref e)
                    if e.error_code == quinn::TransportErrorCode::crypto(120) =>
                {
                    anyhow::anyhow!(
                        "Server und App haben verschiedene Versionen. Bitte aktualisieren."
                    )
                }
                quinn::ConnectionError::TransportError(_) => {
                    anyhow::anyhow!("Die Einladung passt nicht zu diesem Server.")
                }
                quinn::ConnectionError::TimedOut => {
                    anyhow::anyhow!("Server nicht erreichbar. Adresse und UDP-Port prüfen.")
                }
                _ => anyhow::anyhow!("Der Server nimmt keine Verbindung an."),
            })?;
        let result = session(c.clone(), events, None, invite[..32].to_vec(), pool, key).await;
        // The end of a stream can overtake the reason for closing.
        let _ = timeout(Duration::from_millis(500), c.closed()).await;
        if let Some(reason) = close_reason(&c) {
            bail!("{reason}");
        }
        result?;
    }
    Ok(())
}
fn read_invite(file: &str) -> Result<Vec<u8>> {
    let size = fs::metadata(file)
        .with_context(|| format!("Einladung nicht gefunden: {file}"))?
        .len();
    ensure!((33..=16384).contains(&size), "Keine Einladung: {file}");
    fs::read(file).with_context(|| format!("Einladung nicht lesbar: {file}"))
}
/// `pending` is set on the server only and ends with a successful login.
async fn session(
    c: Connection,
    events: Sender,
    pending: Option<Pending>,
    token: Vec<u8>,
    pool: Links,
    key: Option<std::path::PathBuf>,
) -> Result<()> {
    let host = pending.is_some();
    let mut binding = [0; 32];
    c.export_keying_material(&mut binding, b"EXPORTER-Wyrmchime-Device-v2", b"")
        .map_err(|_| anyhow::anyhow!("TLS exporter"))?;
    let login = timeout(Duration::from_secs(5), async {
        if host {
            let (mut o, mut i) = c.accept_bi().await?;
            let mut t = [0; 32];
            i.read_exact(&mut t).await?;
            ensure!(bool::from(token.as_slice().ct_eq(&t)));
            let mut proof = [0; 96];
            i.read_exact(&mut proof).await?;
            let uid = identity::verify(&binding, &proof)?;
            o.write_all(&[1]).await?;
            Ok::<_, anyhow::Error>((o, i, uid))
        } else {
            let (mut o, mut i) = c.open_bi().await?;
            o.write_all(&token).await?;
            o.write_all(&identity::proof(&binding, key)?).await?;
            let mut ok = [0];
            i.read_exact(&mut ok).await?;
            ensure!(ok == [1]);
            Ok((o, i, 0))
        }
    })
    .await;
    let (mut out, mut input, uid) = match login {
        Ok(Ok(v)) => v,
        other => {
            if host {
                c.close(REFUSED.into(), b"login");
            }
            other??
        }
    };
    drop(pending);
    let (media, mut frames) = mpsc::channel::<(Bytes, i32)>(FRAMES as usize);
    let wire = Wire::Quic(c.clone());
    let media = Media::new(media, wire.clone());
    let inflight = media.inflight.clone();
    let (tx, mut rx) = mpsc::channel::<Vec<u8>>(CONTROL_QUEUE);
    let Some(id) = Link::enter(&pool, tx, wire, media) else {
        c.close(SERVER_FULL.into(), b"full");
        bail!("full");
    };

    let mut ready = vec![id, 1];
    if host {
        ready.extend(uid.to_string().bytes());
    }
    let _ = events.send(ready).await;
    // Per-connection budgets keep one member from filling the shared queue.
    // Control waits (QUIC flow control slows the sender), media is dropped.
    let control = async {
        let mut budget = Budget::new(40., 20.);
        loop {
            while host && !budget.take(1.) {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            let n = input.read_u16().await? as usize;
            ensure!((1..=LONG).contains(&n));
            let mut msg = vec![id; n + 1];
            input.read_exact(&mut msg[1..]).await?;
            ensure!(msg[1] >= 3 && msg[1] != 12 && msg[1] != 255);
            ensure!(!host || n <= limit(msg[1]));
            events.send(msg).await?;
        }
        #[allow(unreachable_code)]
        Ok::<(), anyhow::Error>(())
    };
    let voice = async {
        let mut budget = Budget::new(30., 75.);
        while let Ok(d) = c.read_datagram().await {
            if host && !budget.take(1.) {
                continue;
            }
            if d.first() == Some(&2) && d.len() <= LIMIT {
                let mut m = vec![id];
                m.extend(d);
                let _ = events.try_send(m);
            }
        }
    };
    let write = async {
        while let Some(m) = rx.recv().await {
            if out.write_u16(m.len() as u16).await.is_err() || out.write_all(&m).await.is_err() {
                break;
            }
        }
    };
    // Independent, low-priority streams keep a late picture from blocking
    // voice, control messages or the pictures after it.
    let send_media = async {
        let mut tasks = JoinSet::new();
        while let Some((frame, priority)) = frames.recv().await {
            while tasks.try_join_next().is_some() {}
            let len = frame.len();
            // Opened here, so that streams start in the order of the pictures.
            let Ok(mut stream) = c.open_uni().await else {
                break;
            };
            let _ = stream.set_priority(priority);
            let inflight = inflight.clone();
            tasks.spawn(async move {
                let sent = timeout(Duration::from_millis(2500), async {
                    stream.write_chunk(frame).await.ok()?;
                    stream.finish().ok()?;
                    stream.stopped().await.ok()
                })
                .await;
                if !matches!(sent, Ok(Some(_))) {
                    let _ = stream.reset(0u32.into());
                }
                inflight.fetch_sub(len, Ordering::Relaxed);
            });
        }
    };
    let read_media = async {
        let mut count = Budget::new(60., 80.);
        let mut volume = Budget::new(MEDIA_BURST, MEDIA_RATE);
        let mut tasks = JoinSet::new();
        loop {
            tokio::select! {
                stream = c.accept_uni(), if tasks.len() < FRAMES as usize => {
                    let Ok(mut stream) = stream else { break };
                    tasks.spawn(timeout(Duration::from_secs(4), async move {
                        stream.read_to_end(MAX_FRAME).await
                    }));
                }
                Some(done) = tasks.join_next() => {
                    let Ok(Ok(Ok(frame))) = done else { continue };
                    if host && !(count.take(1.) && volume.take(frame.len() as f32)) {
                        continue;
                    }
                    if frame.first() == Some(&12) {
                        let mut msg = Vec::with_capacity(frame.len() + 1);
                        msg.push(id);
                        msg.extend(frame);
                        let _ = events.try_send(msg);
                    }
                }
            }
        }
    };
    let transfers = async {
        let mut tasks = JoinSet::new();
        while let Ok((o, i)) = c.accept_bi().await {
            if host {
                while tasks.try_join_next().is_some() {}
                tasks.spawn(files::serve(c.clone(), o, i, id, events.clone()));
            }
        }
    };
    let stats = async {
        let mut prev = (0, 0);
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let s = c.stats();
            let sent = s.path.sent_packets.saturating_sub(prev.0);
            let lost = s.path.lost_packets.saturating_sub(prev.1);
            prev = (s.path.sent_packets, s.path.lost_packets);
            if !host {
                let loss = if sent < 10 {
                    0
                } else {
                    (100 * lost / sent).min(100)
                };
                let _ = events.try_send(vec![
                    id,
                    255,
                    c.rtt().as_millis().min(255) as u8,
                    loss as u8,
                ]);
            }
        }
    };
    tokio::select! {_=control=>(),_=voice=>(),_=write=>(),_=stats=>(),_=read_media=>(),_=send_media=>(),_=transfers=>()}
    if host {
        let _ = events.send(vec![id, 0]).await;
    }
    Ok(())
}
pub(crate) struct Budget {
    tokens: f32,
    burst: f32,
    rate: f32,
    last: Instant,
}
impl Budget {
    pub(crate) fn new(burst: f32, rate: f32) -> Self {
        Self {
            tokens: burst,
            burst,
            rate,
            last: Instant::now(),
        }
    }
    pub(crate) fn take(&mut self, cost: f32) -> bool {
        let now = Instant::now();
        let gained = now.duration_since(self.last).as_secs_f32() * self.rate;
        self.tokens = (self.tokens + gained).min(self.burst);
        self.last = now;
        let ok = self.tokens >= cost;
        if ok {
            self.tokens -= cost;
        }
        ok
    }
}
#[test]
fn budget_limits_bursts() {
    let mut b = Budget::new(3., 1.);
    assert!(b.take(1.) && b.take(1.) && b.take(1.));
    assert!(!b.take(1.));
    b.last -= Duration::from_secs(2);
    assert!(b.take(1.));
}
#[test]
fn pending_handshakes_are_limited_per_address() {
    let counts = Arc::new(Mutex::new(HashMap::new()));
    let ip = |n: u8| IpAddr::from([10, 0, 0, n]);
    let held: Vec<_> = (0..PENDING_PER_IP)
        .map(|_| Pending::enter(&counts, ip(1)).unwrap())
        .collect();
    assert!(Pending::enter(&counts, ip(1)).is_none());
    assert!(Pending::enter(&counts, ip(2)).is_some());
    drop(held);
    assert!(counts.lock().unwrap().is_empty());
}
#[test]
fn handshake_uses_hybrid_group_and_aes256() -> Result<()> {
    use rustls::{CipherSuite, ClientConnection, NamedGroup, ServerConnection};
    let identity = rcgen::generate_simple_self_signed(vec!["wyrmchime.local".to_owned()])?;
    let cert = identity.cert.der().clone();
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert.clone())?;
    let srv = rustls::ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(
            vec![cert],
            PrivatePkcs8KeyDer::from(identity.key_pair.serialize_der()).into(),
        )?;
    let cli = rustls::ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let mut server = ServerConnection::new(Arc::new(srv))?;
    let mut client = ClientConnection::new(Arc::new(cli), "wyrmchime.local".try_into()?)?;
    for _ in 0..8 {
        let mut buf = vec![];
        while client.wants_write() {
            client.write_tls(&mut buf)?;
        }
        if !buf.is_empty() {
            server.read_tls(&mut &buf[..])?;
            server.process_new_packets()?;
        }
        buf.clear();
        while server.wants_write() {
            server.write_tls(&mut buf)?;
        }
        if !buf.is_empty() {
            client.read_tls(&mut &buf[..])?;
            client.process_new_packets()?;
        }
        if !client.is_handshaking() && !server.is_handshaking() {
            break;
        }
    }
    assert!(!client.is_handshaking() && !server.is_handshaking());
    assert_eq!(
        client.negotiated_key_exchange_group().unwrap().name(),
        NamedGroup::X25519MLKEM768
    );
    assert_eq!(
        client.negotiated_cipher_suite().unwrap().suite(),
        CipherSuite::TLS13_AES_256_GCM_SHA384
    );
    assert_eq!(provider().kx_groups.len(), 1);
    Ok(())
}
#[test]
fn only_accidents_are_tried_again() {
    for code in [KICKED, BANNED, REPLACED, REFUSED, NO_ACCESS, BAD_NAME] {
        assert!(!passing(explain(code.into()).unwrap()));
    }
    for reason in [
        "Server und App haben verschiedene Versionen. Bitte aktualisieren.",
        "Die Einladung passt nicht zu diesem Server.",
    ] {
        assert!(!passing(reason), "{reason}");
    }
    for reason in [
        "",
        "Zeitüberschreitung. Der Server antwortet nicht mehr.",
        "Server nicht erreichbar. Adresse und UDP-Port prüfen.",
        "Der Server nimmt keine Verbindung an.",
    ] {
        assert!(passing(reason), "{reason}");
    }
}
#[test]
fn addresses_take_turns_and_networks_count_as_one() {
    let a = |s: &str| s.parse::<SocketAddr>().unwrap();
    let all = [a("1.1.1.1:1"), a("2.2.2.2:1"), a("[2001:db8::1]:1")];
    let turns = by_turns(all.into_iter());
    assert_eq!(turns, [all[2], all[0], all[1]]);
    let o = |s: &str| origin(s.parse().unwrap()).to_string();
    assert_eq!(o("2001:db8:1:2:3:4:5:6"), "2001:db8:1:2::");
    assert_eq!(o("::ffff:10.0.0.7"), "10.0.0.7");
}
