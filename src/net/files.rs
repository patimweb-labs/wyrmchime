//! Files in the chat. They pass through the server on streams of the same
//! connection, below everything else, and stay there for a day at most.
use super::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8};
use tokio::fs as disk;
use wyrmchime_e2e::media::{self, FileOpener, FileSealer, Key, PIECE, TAG};

/// Random and only told to those who may have the file: whoever knows it may load.
pub type Token = [u8; 16];
const DAY: Duration = Duration::from_secs(24 * 3600);
/// An upload has to start this soon after it was allowed.
const START: Duration = Duration::from_secs(60);
const IDLE: Duration = Duration::from_secs(30);
const CHUNK: usize = 32 * 1024;
/// Finished upload, reported to the hub like a message of slot 0.
pub const ARRIVED: u8 = 201;

#[derive(Clone, Copy, PartialEq)]
enum State {
    Allowed,
    Receiving,
    Ready,
}
#[derive(Clone)]
pub struct Entry {
    pub name: String,
    pub size: u64,
    pub slot: u8,
    pub uid: i64,
    pub room: u8,
    /// Slot and identity of the recipient, or zeros for the room.
    pub to: (u8, i64),
    made: Instant,
    life: Duration,
    state: State,
}
impl Entry {
    pub fn new(name: String, size: u64, slot: u8, uid: i64, room: u8, to: (u8, i64)) -> Self {
        Self {
            name,
            size,
            slot,
            uid,
            room,
            to,
            made: Instant::now(),
            life: DAY,
            state: State::Allowed,
        }
    }
    pub fn lasting(mut self, life: Duration) -> Self {
        self.life = life;
        self
    }
}
struct Store {
    dir: PathBuf,
    each: u64,
    total: u64,
    files: Mutex<HashMap<Token, Entry>>,
}
static STORE: OnceLock<Store> = OnceLock::new();
impl Store {
    fn path(&self, t: &Token) -> PathBuf {
        self.dir.join(hex::encode(t))
    }
    fn remove(&self, t: &Token) {
        self.files.lock().unwrap().remove(t);
        let _ = fs::remove_file(self.path(t));
    }
    fn offer(&self, e: Entry) -> std::result::Result<Token, String> {
        if self.each == 0 {
            return Err("Dateien sind auf diesem Server ausgeschaltet.".into());
        }
        // Sealed files are a little larger than their content.
        if e.size > media::sealed_size(self.each) {
            let mb = self.each / 1_000_000;
            return Err(format!("Datei zu groß. Grenze: {mb} MB"));
        }
        let mut files = self.files.lock().unwrap();
        files.retain(|t, f| {
            let keep = match f.state {
                State::Allowed => f.made.elapsed() < START,
                State::Receiving => true,
                State::Ready => f.made.elapsed() < f.life,
            };
            if !keep {
                let _ = fs::remove_file(self.path(t));
            }
            keep
        });
        let sum = |own: bool| -> u64 {
            files
                .values()
                .filter(|f| !own || f.uid == e.uid)
                .map(|f| f.size)
                .sum()
        };
        // One person cannot use up the space of all.
        if sum(false) + e.size > self.total || sum(true) + e.size > (self.total / 4).max(self.each)
        {
            return Err("Der Speicher für Dateien ist gerade voll.".into());
        }
        let mut token = [0; 16];
        getrandom::getrandom(&mut token).map_err(|_| "RNG".to_owned())?;
        files.insert(token, e);
        Ok(token)
    }
}
/// Files of an earlier run belong to messages nobody can see any more.
pub fn init(invite: &str) -> Result<()> {
    let mb = |name, default: u64| -> Result<u64> {
        match std::env::var(name) {
            Ok(v) if !v.trim().is_empty() => {
                let n: u64 = v.trim().parse().with_context(|| format!("{name}: Zahl"))?;
                Ok(n.min(1_000_000) * 1_000_000)
            }
            _ => Ok(default * 1_000_000),
        }
    };
    let each = mb("WYRMCHIME_DATEI_MB", 100)?;
    let total = mb("WYRMCHIME_DATEIEN_MB", 2000)?;
    let dir = PathBuf::from(format!("{invite}.dateien"));
    if each > 0 {
        fs::create_dir_all(&dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
        }
        for f in fs::read_dir(&dir)?.flatten() {
            let name = f.file_name();
            let ours = name
                .to_str()
                .is_some_and(|n| n.len() == 32 && n.bytes().all(|b| b.is_ascii_hexdigit()));
            if ours {
                let _ = fs::remove_file(f.path());
            }
        }
    }
    let files = Mutex::default();
    let _ = STORE.set(Store {
        dir,
        each,
        total,
        files,
    });
    Ok(())
}
pub fn offer(e: Entry) -> std::result::Result<Token, String> {
    STORE.get().ok_or("Transport")?.offer(e)
}
/// The operator may turn files off.
pub fn enabled() -> bool {
    STORE.get().is_some_and(|s| s.each > 0)
}
/// Keeps something the server fetched itself.
pub fn store(e: Entry, data: &[u8]) -> Result<Token> {
    let s = STORE.get().context("store")?;
    let t = s.offer(e).map_err(anyhow::Error::msg)?;
    let path = s.path(&t);
    let path = path.to_str().context("path")?;
    if let Err(e) = super::save(path, data) {
        s.remove(&t);
        return Err(e);
    }
    if let Some(e) = s.files.lock().unwrap().get_mut(&t) {
        e.state = State::Ready;
    }
    Ok(t)
}
pub fn get(t: &Token) -> Option<Entry> {
    STORE.get()?.files.lock().unwrap().get(t).cloned()
}
pub fn remove(t: &Token) {
    if let Some(s) = STORE.get() {
        s.remove(t)
    }
}
/// A name that is safe to show and to save on every system.
pub fn clean_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let kept: String = last
        .chars()
        .filter(|c| {
            !c.is_control() && !crate::server::deceptive(*c, true) && !"<>:\"|?*".contains(*c)
        })
        .collect();
    let kept = kept.trim_matches(|c: char| c == '.' || c.is_whitespace());
    let (stem, ending) = match kept.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && e.len() <= 16 => (s, format!(".{e}")),
        _ => (kept, String::new()),
    };
    let mut cut = stem.len().min(120 - ending.len());
    while !stem.is_char_boundary(cut) {
        cut -= 1;
    }
    let stem = stem[..cut].trim_end();
    let first = stem.split('.').next().unwrap_or("").trim().to_uppercase();
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&first.as_str())
        || first.len() == 4
            && (first.starts_with("COM") || first.starts_with("LPT"))
            && first.as_bytes()[3].is_ascii_digit();
    if stem.is_empty() {
        format!("Datei{ending}")
    } else if device {
        format!("_{stem}{ending}")
    } else {
        format!("{stem}{ending}")
    }
}
/// Finds the speed at which the line does not begin to queue, so that voices
/// arrive as quickly as without the transfer.
struct Pace {
    base: Duration,
    rate: f64,
    next: Instant,
    slowed: Instant,
}
impl Pace {
    fn new(c: &Connection) -> Self {
        let now = Instant::now();
        Self {
            base: c.rtt(),
            rate: 1e6,
            next: now,
            slowed: now,
        }
    }
    fn adapt(&mut self, rtt: Duration, now: Instant) {
        self.base = self.base.min(rtt);
        if rtt > self.base + Duration::from_millis(40) {
            if now.duration_since(self.slowed) > rtt.max(Duration::from_millis(50)) {
                self.rate = (self.rate * 0.7).max(64e3);
                self.slowed = now;
            }
        } else {
            self.rate = (self.rate * 1.05).min(200e6);
        }
    }
    async fn wait(&mut self, c: &Connection, len: usize) {
        let now = Instant::now();
        self.adapt(c.rtt(), now);
        if self.next > now {
            tokio::time::sleep_until(self.next.into()).await;
        } else {
            self.next = now;
        }
        self.next += Duration::from_secs_f64(len as f64 / self.rate);
    }
}
async fn pour(
    c: &Connection,
    from: &mut disk::File,
    to: &mut quinn::SendStream,
    size: u64,
    done: impl Fn(u64) -> bool,
) -> Result<()> {
    let _ = to.set_priority(-20);
    let mut pace = Pace::new(c);
    let mut buf = vec![0; CHUNK];
    let mut sent = 0;
    while sent < size {
        let want = CHUNK.min((size - sent) as usize);
        let n = from.read(&mut buf[..want]).await?;
        ensure!(n > 0, "short");
        pace.wait(c, n).await;
        timeout(IDLE, to.write_all(&buf[..n])).await??;
        sent += n as u64;
        ensure!(done(sent), "cancelled");
    }
    to.finish()?;
    Ok(())
}
/// Where an upload comes from.
pub(crate) enum Input {
    Quic(quinn::RecvStream),
    Web(axum::body::BodyDataStream),
}
impl Input {
    async fn next(&mut self) -> Result<Option<Bytes>> {
        Ok(match self {
            Input::Quic(s) => s.read_chunk(CHUNK, true).await?.map(|c| c.bytes),
            Input::Web(s) => futures_util::StreamExt::next(s).await.transpose()?,
        })
    }
}
/// Stores an upload that was allowed before, and reports it to the hub.
pub(crate) async fn accept(
    token: Token,
    from: Option<u8>,
    mut input: Input,
    events: Sender,
) -> Result<()> {
    let store = STORE.get().context("store")?;
    let (size, slot) = {
        let mut files = store.files.lock().unwrap();
        let e = files.get_mut(&token).context("unknown")?;
        ensure!(from.is_none_or(|s| s == e.slot) && e.state == State::Allowed);
        e.state = State::Receiving;
        (e.size, e.slot)
    };
    // Whatever goes wrong from here on, nothing stays behind.
    struct Guard<'a>(&'a Store, Token, bool);
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            if !self.2 {
                self.0.remove(&self.1)
            }
        }
    }
    let mut guard = Guard(store, token, false);
    let mut options = disk::OpenOptions::new();
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options
        .create_new(true)
        .write(true)
        .open(store.path(&token))
        .await?;
    let mut got = 0;
    while let Some(part) = timeout(IDLE, input.next()).await?? {
        got += part.len() as u64;
        ensure!(got <= size, "too long");
        file.write_all(&part).await?;
    }
    file.flush().await?;
    ensure!(got == size, "short");
    if let Some(e) = store.files.lock().unwrap().get_mut(&token) {
        e.state = State::Ready;
        e.made = Instant::now();
    }
    events
        .send([&[0, ARRIVED, slot][..], &token].concat())
        .await?;
    guard.2 = true;
    Ok(())
}
/// A complete file that has not expired, and its size.
pub(crate) async fn open(token: &Token) -> Result<(disk::File, u64)> {
    let store = STORE.get().context("store")?;
    let e = get(token)
        .filter(|e| e.state == State::Ready && e.made.elapsed() < e.life)
        .context("unknown")?;
    Ok((disk::File::open(store.path(token)).await?, e.size))
}
/// Server side of one stream.
pub(super) async fn serve(
    c: Connection,
    mut out: quinn::SendStream,
    mut input: quinn::RecvStream,
    slot: u8,
    events: Sender,
) -> Result<()> {
    let mut head = [0; 17];
    timeout(IDLE, input.read_exact(&mut head)).await??;
    let token: Token = head[1..].try_into()?;
    match head[0] {
        1 => {
            accept(token, Some(slot), Input::Quic(input), events).await?;
            out.write_all(&[1]).await?;
            out.finish()?;
        }
        2 => {
            let Ok((mut file, size)) = open(&token).await else {
                out.write_all(&[0]).await?;
                out.finish()?;
                return Ok(());
            };
            out.write_all(&[&[1][..], &size.to_be_bytes()].concat())
                .await?;
            pour(&c, &mut file, &mut out, size, |_| true).await?;
            let _ = timeout(IDLE, out.stopped()).await;
        }
        _ => bail!("kind"),
    }
    Ok(())
}

/// Progress of an upload or download, for the app.
#[derive(Default)]
pub struct Transfer {
    pub total: AtomicU64,
    pub done: AtomicU64,
    /// 0 running, 1 finished, 2 failed.
    state: AtomicU8,
    pub cancel: AtomicBool,
    /// A file loaded for display only.
    pub data: Mutex<Vec<u8>>,
}
impl Transfer {
    pub fn part(&self) -> f32 {
        let total = self.total.load(Ordering::Relaxed).max(1);
        self.done.load(Ordering::Relaxed) as f32 / total as f32
    }
    pub fn running(&self) -> bool {
        self.state.load(Ordering::Acquire) == 0
    }
    pub fn finished(&self) -> bool {
        self.state.load(Ordering::Acquire) == 1
    }
    fn step(&self, n: u64) -> bool {
        self.done.store(n, Ordering::Relaxed);
        !self.cancel.load(Ordering::Relaxed)
    }
}
pub enum Job {
    /// Sealed with this key on the way. The size is that of the content.
    Upload(PathBuf, Key),
    /// To this file, or into memory. GIFs of the server have no key.
    Download(Option<PathBuf>, Option<Key>),
}
pub(super) fn start(
    rt: &tokio::runtime::Handle,
    c: Connection,
    token: Token,
    size: u64,
    job: Job,
) -> Arc<Transfer> {
    let t = Arc::new(Transfer::default());
    t.total.store(size, Ordering::Relaxed);
    /// Also reports a failure if the connection ends in between.
    struct Guard(Arc<Transfer>, bool);
    impl Drop for Guard {
        fn drop(&mut self) {
            let state = if self.1 { 1 } else { 2 };
            self.0.state.store(state, Ordering::Release)
        }
    }
    let mut guard = Guard(t.clone(), false);
    rt.spawn(async move {
        let t = guard.0.clone();
        let result = match job {
            Job::Upload(path, key) => upload(&c, token, size, &path, &key, &t).await,
            Job::Download(to, key) => {
                download(&c, token, size, to.as_deref(), key.as_ref(), &t).await
            }
        };
        guard.1 = result.is_ok();
        drop(guard);
    });
    t
}
async fn upload(
    c: &Connection,
    token: Token,
    size: u64,
    path: &Path,
    key: &Key,
    t: &Transfer,
) -> Result<()> {
    let mut file = disk::File::open(path).await?;
    let (mut out, mut input) = c.open_bi().await?;
    out.write_all(&[&[1][..], &token].concat()).await?;
    let sent = async {
        let _ = out.set_priority(-20);
        let mut pace = Pace::new(c);
        let mut seal = FileSealer::new(key);
        let mut buf = vec![0; PIECE];
        let mut done = 0;
        while done < size {
            let n = PIECE.min((size - done) as usize);
            file.read_exact(&mut buf[..n]).await?;
            done += n as u64;
            let sealed = seal.piece(&buf[..n], done == size)?;
            for part in sealed.chunks(CHUNK) {
                pace.wait(c, part.len()).await;
                timeout(IDLE, out.write_all(part)).await??;
            }
            ensure!(t.step(done), "cancelled");
        }
        out.finish()?;
        anyhow::Ok(())
    }
    .await;
    if let Err(e) = sent {
        let _ = out.reset(0u32.into());
        return Err(e);
    }
    let mut ok = [0];
    timeout(IDLE * 2, input.read_exact(&mut ok)).await??;
    ensure!(ok == [1]);
    Ok(())
}
async fn download(
    c: &Connection,
    token: Token,
    size: u64,
    to: Option<&Path>,
    key: Option<&Key>,
    t: &Transfer,
) -> Result<()> {
    let wire = key.map_or(size, |_| media::sealed_size(size));
    let mut open = key.map(FileOpener::new);
    let (mut out, mut input) = c.open_bi().await?;
    out.write_all(&[&[2][..], &token].concat()).await?;
    let mut head = [0; 9];
    timeout(IDLE, input.read_exact(&mut head)).await??;
    ensure!(head[0] == 1 && head[1..] == wire.to_be_bytes());
    let part = to.map(|p| {
        let mut name = p.as_os_str().to_owned();
        name.push(".part");
        PathBuf::from(name)
    });
    let mut file = match &part {
        Some(p) => Some(disk::File::create(p).await?),
        None => None,
    };
    let result = async {
        let (mut got, mut done) = (0, 0);
        let mut held = Vec::new();
        while got < wire {
            let part = timeout(IDLE, input.read_chunk(CHUNK, true))
                .await??
                .context("short")?;
            got += part.bytes.len() as u64;
            ensure!(got <= wire, "too long");
            held.extend_from_slice(&part.bytes);
            // Nothing is kept that was not checked before.
            loop {
                let last = got == wire && held.len() <= PIECE + TAG;
                let n = match &open {
                    None => held.len(),
                    Some(_) if last => held.len(),
                    Some(_) => PIECE + TAG,
                };
                if n == 0 || held.len() < n {
                    break;
                }
                let piece: Vec<u8> = held.drain(..n).collect();
                let plain = match &mut open {
                    Some(o) => o.piece(&piece, last)?,
                    None => piece,
                };
                done += plain.len() as u64;
                match &mut file {
                    Some(f) => f.write_all(&plain).await?,
                    None => t.data.lock().unwrap().extend_from_slice(&plain),
                }
                if last {
                    break;
                }
            }
            ensure!(t.step(done), "cancelled");
        }
        ensure!(done == size, "size");
        if let Some(f) = &mut file {
            f.flush().await?;
        }
        Ok(())
    }
    .await;
    drop(file);
    if let (Some(part), Some(to)) = (part, to) {
        if result.is_ok() {
            disk::rename(&part, to).await?;
            // Windows then warns before it runs something from others.
            #[cfg(windows)]
            {
                let mut mark = to.as_os_str().to_owned();
                mark.push(":Zone.Identifier");
                let _ = fs::write(mark, "[ZoneTransfer]\r\nZoneId=3\r\n");
            }
        } else {
            let _ = disk::remove_file(&part).await;
        }
    }
    result
}
#[test]
fn names_are_safe_everywhere() {
    for (from, to) in [
        ("Karte.png", "Karte.png"),
        ("../../etc/passwd", "passwd"),
        ("C:\\Windows\\böse.exe", "böse.exe"),
        ("..", "Datei"),
        (".bashrc", "bashrc"),
        ("con.txt", "_con.txt"),
        ("COM1", "_COM1"),
        ("a\u{202e}gnp.exe", "agnp.exe"),
        ("a:b|c?.txt. ", "abc.txt"),
        ("", "Datei"),
    ] {
        assert_eq!(clean_name(from), to, "{from}");
    }
    let long = clean_name(&format!("{}.pdf", "ü".repeat(300)));
    assert!(long.len() <= 120 && long.ends_with("ü.pdf"));
}
#[test]
fn space_is_shared_and_limited() {
    let dir = std::env::temp_dir().join("wyrmchime-no-such-dir");
    let s = Store {
        dir,
        each: 100,
        total: 1000,
        files: Mutex::default(),
    };
    let file = |uid, size| Entry::new("a".into(), size, 1, uid, 1, (0, 0));
    assert!(s.offer(file(1, media::sealed_size(100) + 1)).is_err());
    assert!(s.offer(file(1, 100)).is_ok() && s.offer(file(1, 100)).is_ok());
    // A quarter of the space per person.
    assert!(s.offer(file(1, 100)).is_err());
    let full = (2..9).filter(|u| s.offer(file(*u, 100)).is_ok() && s.offer(file(*u, 100)).is_ok());
    assert_eq!(full.count(), 4);
    // Permissions nobody used expire.
    for e in s.files.lock().unwrap().values_mut() {
        e.made -= START;
    }
    assert!(s.offer(file(1, 100)).is_ok());
    assert_eq!(s.files.lock().unwrap().len(), 1);
}
#[test]
fn transfers_make_room_on_a_full_line() {
    let now = Instant::now();
    let ms = Duration::from_millis;
    let mut p = Pace {
        base: ms(20),
        rate: 1e6,
        next: now,
        slowed: now,
    };
    for _ in 0..50 {
        p.adapt(ms(22), now);
    }
    let fast = p.rate;
    assert!(fast > 5e6);
    for i in 1..20 {
        p.adapt(ms(90), now + ms(100 * i));
    }
    assert!(p.rate < fast / 50.);
}
