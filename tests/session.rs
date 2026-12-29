use std::{
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use wyrmchime::net::{
    files::{Job, Token, Transfer},
    Network,
};
use wyrmchime_e2e::{media, Engine, Event, Payload, VOICE};
struct Server {
    child: Child,
    path: PathBuf,
    addr: String,
    code: Option<String>,
}
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Server {
    fn start(path: PathBuf) -> Self {
        Self::start_at(path, "127.0.0.1:0")
    }
    fn start_at(path: PathBuf, listen: &str) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_wyrmchime"))
            .args(["server", listen])
            .arg(path.join("test.wc"))
            .env("WYRMCHIME_RATSRANG", "1")
            .env("WYRMCHIME_DATEI_MB", "1")
            .env("WYRMCHIME_VORSCHAU", "0")
            .env_remove("GIPHY_API_KEY")
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut code = None;
        let mut addr = String::new();
        for l in BufReader::new(child.stderr.as_mut().unwrap()).lines() {
            let line = l.unwrap();
            if let Some(c) = line.strip_prefix("WYRMCHIME_ADMIN_CODE=") {
                code = Some(c.to_string());
            }
            if let Some(a) = line.strip_prefix("Wyrmchime · UDP ") {
                addr = a.into();
                break;
            }
        }
        assert!(!addr.is_empty());
        Self {
            child,
            path,
            addr,
            code,
        }
    }
    /// Connects and expects to be turned away with this reason.
    fn refused(&self, key: &str, reason: &str) {
        let invite = self.path.join("test.wc").display().to_string();
        Peer(Network::with_key(
            self.addr.clone(),
            invite,
            false,
            Some(self.path.join(key)),
        ))
        .get(0, reason);
    }
    fn connect(&self, key: &str) -> Peer {
        let mut p = Peer(Network::with_key(
            self.addr.clone(),
            self.path.join("test.wc").display().to_string(),
            false,
            Some(self.path.join(key)),
        ));
        p.get(1, "");
        p.send(3, b"\x01Mira");
        p
    }
}
struct Peer(Network);
impl Peer {
    fn send(&self, kind: u8, payload: &[u8]) {
        let mut msg = vec![kind];
        msg.extend(payload);
        self.0.send(1, msg)
    }
    fn get(&mut self, k: u8, s: &str) -> Vec<u8> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if let Some(m) = self.0.poll() {
                if m[1] == k && String::from_utf8_lossy(&m[2..]).contains(s) {
                    return m[2..].to_vec();
                }
                assert!(
                    m[1] != 0,
                    "peer disconnected awaiting {k}: {}",
                    String::from_utf8_lossy(&m[2..])
                )
            } else {
                thread::sleep(Duration::from_millis(3))
            }
        }
        panic!("timeout waiting for {k} / {s}")
    }
    fn absent(&mut self, k: u8) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(220) {
            if let Some(m) = self.0.poll() {
                assert_ne!(m[1], k);
                assert_ne!(m[1], 0)
            } else {
                thread::sleep(Duration::from_millis(4))
            }
        }
    }
    /// The server cannot tell sealed content from any other, so here it is
    /// plain: own count, length, message, and the page for the history.
    fn chat(&self, text: &str) {
        let n = (text.len() as u32).to_be_bytes();
        let t = text.as_bytes();
        self.send(4, &[&[0, 0, 0, 1][..], &n, t, b"page:", t].concat())
    }
    fn private(&self, to: u8, text: &str) {
        self.send(15, &[&[to, 0, 0, 0, 1][..], text.as_bytes()].concat())
    }
    /// Voice as long as sealed voice has to be at least.
    fn voice(&self, head: &[u8], sound: &[u8]) {
        self.send(2, &[head, sound, &[0; 24]].concat())
    }
    /// Sends a picture as the app does: room, medium, key frame, number.
    fn picture(&self, room: u8, media: u8, key: bool, seq: u8, data: &[u8]) {
        let head = [12, room, media, key as u8, 0, seq];
        let m = self.0.media(1).expect("connected");
        assert!(m.send([&head[..], data].concat().into(), media == 1));
    }
    /// Waits until the person in this slot has these state bits set or not.
    fn state(&mut self, slot: u8, bits: u8, set: bool) {
        loop {
            let d = self.get(3, "Mira");
            let p: serde_json::Value = serde_json::from_slice(&d[2..]).unwrap();
            let now = p["state"].as_u64().unwrap() as u8;
            if d[0] == slot && (now & bits == bits) == set {
                return;
            }
        }
    }
    /// Asks to send a file. Without a token the server refused.
    fn offer(&mut self, size: u64) -> Option<Token> {
        let sealed = media::sealed_size(size);
        self.send(24, &[&[7][..], &sealed.to_be_bytes()].concat());
        let d = self.get(24, "");
        assert_eq!(d[0], 7);
        d[1..].try_into().ok()
    }
    fn run(&self, token: Token, size: u64, job: Job) -> std::sync::Arc<Transfer> {
        let t = self.0.transfer(token, size, job).expect("connected");
        let start = Instant::now();
        while t.running() {
            assert!(start.elapsed() < Duration::from_secs(10), "transfer hangs");
            thread::sleep(Duration::from_millis(3));
        }
        t
    }
    fn command(&mut self, cmd: &str, s: &str) {
        self.send(7, cmd.as_bytes());
        self.get(8, s);
    }
}
#[test]
fn live_server() {
    let path = std::env::temp_dir().join(format!(
        "wyrmchime-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&path).unwrap();
    {
        let s = Server::start(path.clone());
        let mut a = s.connect("a");
        let owner_slot = a.get(3, "Mira")[0];
        let code = s.code.as_ref().unwrap();
        a.send(6, code.as_bytes());
        a.get(8, "Inhaber");
        let mut b = s.connect("b");
        let b_slot = b.get(3, "Mira")[0];
        b.send(6, code.as_bytes());
        b.get(8, "ungültig");
        b.command("admin 2", "Keine Berechtigung");
        a.command("moderator 2", "Moderator");
        b.command("kick 1", "Keine Berechtigung");
        let mut c = s.connect("c");
        c.get(3, "Mira");
        let mut away = s.connect("away");
        away.get(3, "Mira");
        away.send(3, b"\x02Max");
        away.get(3, "Max");
        a.chat("Hallo");
        b.get(4, "Hallo");
        c.get(4, "Hallo");
        away.absent(4);
        a.private(b_slot, "DM");
        b.get(15, "DM");
        c.absent(15);
        a.send(11, &[1]);
        while b.get(11, "")[0] != owner_slot {}
        b.send(14, &[1]);
        while a.get(11, "") != [owner_slot, 1] {}
        let frame = vec![34; 20000];
        a.picture(1, 0, true, 7, &frame);
        assert_eq!(b.get(12, "")[1..6], [1, 0, 1, 0, 7]);
        // Media nobody announced does not travel.
        a.picture(1, 1, true, 8, &frame);
        b.absent(12);
        c.absent(12);
        away.absent(12);
        b.command("stumm 3", "stumm");
        c.voice(&[1, 0, 1], &[55]);
        a.absent(2);
        b.command("sprechen 3", "Gast");
        c.voice(&[1, 0, 2], &[55]);
        assert_eq!(a.get(2, "")[4], 55);
        away.absent(2);
        c.absent(2);
        b.command("chatstop 3", "Chat gesperrt");
        c.chat("nein");
        c.get(8, "Chat gesperrt.");
        b.command("ruhezone 3", "keinen Zugang");
        a.command("mitglied 3", "Mitglied");
        b.command("ruhezone 3", "verschoben");
        c.get(10, "");
        a.send(17, b"\x01Dungeon");
        a.get(13, "Dungeon");
        b.command("kick 3", "getrennt");
        c.get(0, "");
        a.command("sperren 3", "gesperrt");
    }
    {
        let s = Server::start(path.clone());
        assert!(s.code.is_none());
        let mut a = s.connect("a");
        a.get(3, "\"rights\":4");
        a.get(13, "Dungeon");
        a.command("info 2", "Moderator");
        s.refused("c", "gesperrt");
        a.command("entsperren 3", "Mitglied");
        s.connect("c").get(3, "Mira");
    }
    let _ = std::fs::remove_dir_all(path);
}

/// Server that removes its directory when the test ends.
fn temporary(name: &str) -> (Server, PathBuf) {
    let path = std::env::temp_dir().join(format!("wyrmchime-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir(&path).unwrap();
    (Server::start(path.clone()), path)
}
/// The free UDP port of the server may be taken for TCP. Then there is no page.
fn with_page(name: &str) -> (Server, PathBuf) {
    for _ in 0..5 {
        let (s, path) = temporary(name);
        for _ in 0..20 {
            if std::net::TcpStream::connect(&s.addr).is_ok() {
                return (s, path);
            }
            thread::sleep(Duration::from_millis(25));
        }
    }
    panic!("no free port for the page")
}
#[test]
fn only_the_sharer_can_end_a_share() {
    let (s, path) = temporary("share");
    let mut a = s.connect("a");
    let slot = a.get(3, "Mira")[0];
    let mut b = s.connect("b");
    b.get(3, "Mira");
    let mut c = s.connect("c");
    c.get(3, "Mira");
    // Nothing is shared yet, so there is nothing to consent to.
    b.send(14, &[1]);
    // Separate connections have no common order: wait until it was handled.
    b.chat("da");
    a.get(4, "da");
    a.send(11, &[1]);
    while a.get(11, "") != [slot, 0] {}
    b.send(14, &[1]);
    while a.get(11, "") != [slot, 1] {}
    c.send(11, &[0]);
    a.absent(11);
    // A new share by the same person needs a new consent.
    a.send(11, &[0]);
    while a.get(11, "") != [0, 0] {}
    a.send(11, &[1]);
    while a.get(11, "") != [slot, 0] {}
    drop((a, b, c, s));
    let _ = std::fs::remove_dir_all(path);
}
#[test]
fn whispers_reach_one_person_and_the_server_rolls_the_dice() {
    let (s, path) = temporary("whisper");
    let mut a = s.connect("a");
    let from = a.get(3, "Mira")[0];
    let mut b = s.connect("b");
    let to = b.get(3, "Mira")[0];
    let mut c = s.connect("c");
    c.get(3, "Mira");
    for p in [&mut a, &mut b, &mut c] {
        p.send(3, b"\x01Mira");
    }
    // Everybody is in the room as soon as everybody hears this.
    thread::sleep(Duration::from_millis(300));
    for _ in 0..5 {
        a.voice(&[1 | 128, to, 0, 1], b"psst");
    }
    let got = b.get(2, "psst");
    assert_eq!(got[..2], [from, 1 | 128]);
    c.absent(2);
    // Nobody can whisper to a place that does not exist.
    a.voice(&[1 | 128, 255, 0, 2], b"psst");
    a.send(2, &[1 | 128, to]);

    a.send(42, b"\x00/w 2w6+3");
    let got = c.get(42, "2w6 + 3");
    let start = got.windows(4).position(|w| w == b"\x022w6").unwrap();
    let text = std::str::from_utf8(&got[start..]).unwrap();
    let roll = wyrmchime::dice::read(text).unwrap();
    assert!((5..=15).contains(&roll.total.parse::<i32>().unwrap()));
    a.send(42, b"\x00/w 2w");
    a.get(8, "So geht ein Wurf");
    // A roll for one person.
    a.send(42, &[&[to][..], b"/w 1w20"].concat());
    assert_eq!(b.get(42, "1w20")[..2], [from, to]);
    c.absent(42);
    drop((a, b, c, s));
    let _ = std::fs::remove_dir_all(path);
}
#[test]
fn both_kinds_of_addresses_reach_the_server() {
    if std::net::UdpSocket::bind("[::1]:0").is_err() {
        eprintln!("no IPv6 here");
        return;
    }
    let (first, path) = temporary("six");
    drop(first);
    let mut s = Server::start_at(path.clone(), "[::]:0");
    let port = s.addr.rsplit_once(':').unwrap().1.to_owned();
    for (i, host) in ["[::1]", "127.0.0.1", "localhost"].iter().enumerate() {
        s.addr = format!("{host}:{port}");
        s.connect(&format!("k{i}")).get(3, "Mira");
        // The page is there as well.
        std::net::TcpStream::connect(&s.addr).unwrap();
    }
    drop(s);
    let _ = std::fs::remove_dir_all(path);
}
#[test]
fn misleading_names_are_refused_and_nobody_joins_twice() {
    let (s, path) = temporary("names");
    let mut a = s.connect("a");
    a.get(3, "Mira");
    a.send(3, "\u{1}Mi\u{202e}ra".as_bytes());
    a.get(8, "nicht erlaubt");
    let mut other = s.connect("b");
    let own = other.get(3, "Mira")[0];
    let old = other.get(3, "Mira")[0];
    assert_ne!(own, old);
    // The same device again: the older window leaves, the new one stays.
    let mut again = s.connect("a");
    again.get(3, "Mira");
    a.get(0, "anderen Fenster");
    assert_eq!(other.get(5, "")[0], old);
    let new = other.get(3, "Mira")[0];
    assert_ne!(new, own);
    again.chat("noch da");
    other.get(4, "noch da");
    drop((a, again, other, s));
    let _ = std::fs::remove_dir_all(path);
}
#[test]
fn lobby_is_for_text_only() {
    let (s, path) = temporary("lobby");
    let mut a = s.connect("a");
    let own = a.get(3, "Mira")[0];
    let mut b = s.connect("b");
    b.get(3, "Mira");
    a.send(3, b"\x21Mira");
    while a.get(3, "Mira")[..2] != [own, 33] {}
    assert_eq!(b.get(5, "")[0], own);
    b.send(3, b"\x21Mira");
    while a.get(3, "Mira")[0] == own {}
    // Both are in the lobby and can write to each other.
    b.chat("hallo");
    a.get(4, "hallo");
    // Neither voice nor pictures nor a transcript.
    b.voice(&[33, 0, 1], &[9]);
    a.absent(2);
    b.send(20, &[1]);
    b.get(8, "nur Chat");
    b.send(11, &[1]);
    b.get(8, "nur Chat");
    assert_eq!(b.get(11, ""), [0, 0]);
    // Back in a call, voice arrives again.
    a.send(3, b"\x01Mira");
    b.send(3, b"\x01Mira");
    while b.get(3, "Mira")[1] != 1 {}
    while a.get(3, "Mira")[1] != 1 {}
    thread::sleep(Duration::from_millis(100));
    b.voice(&[1, 0, 1], &[9]);
    a.get(2, "");
    drop((a, b, s));
    let _ = std::fs::remove_dir_all(path);
}
#[test]
fn admins_manage_rooms_and_move_people() {
    let (s, path) = temporary("rooms");
    let mut a = s.connect("a");
    a.get(3, "Mira");
    a.send(6, s.code.as_ref().unwrap().as_bytes());
    a.get(8, "Inhaber");
    let mut b = s.connect("b");
    let slot = b.get(3, "Mira")[0];
    // Guests can neither create nor delete nor move anyone.
    b.send(17, b"\x00Keller");
    b.send(18, &[2]);
    b.command("raum2 1", "Keine Berechtigung");
    a.send(17, b"\x00Dungeon");
    let list = a.get(13, "Dungeon");
    assert!(!String::from_utf8_lossy(&list).contains("Keller"));
    // Into the new room, and everyone sees where people are.
    a.send(7, b"raum4 2");
    b.get(10, "");
    let rooms = |d: &[u8]| serde_json::from_slice::<serde_json::Value>(d).unwrap();
    while rooms(&a.get(13, ""))["4"]["people"][0]["id"] != slot {}
    a.get(8, "verschoben");
    a.command("raum99 2", "keinen Zugang");
    // Deleting a room moves its people to the lobby.
    a.send(18, &[4]);
    b.get(8, "gelöscht");
    let list = loop {
        let r = rooms(&a.get(13, ""));
        if r["4"].is_null() {
            break r;
        }
    };
    assert_eq!(list["33"]["people"][0]["id"], slot);
    a.send(18, &[33]);
    a.get(8, "nicht gelöscht");
    // Built-in rooms stay deleted after a restart and can come back.
    a.send(18, &[2]);
    while !rooms(&a.get(13, ""))["2"].is_null() {}
    drop((a, b, s));
    let s = Server::start(path.clone());
    let mut a = s.connect("a");
    assert!(rooms(&a.get(13, ""))["2"].is_null());
    a.send(17, b"\x01Spielrunde");
    a.get(13, "Spielrunde");
    drop((a, s));
    let _ = std::fs::remove_dir_all(path);
}
#[test]
fn full_room_announces_everyone() {
    let (s, path) = temporary("full");
    let mut peers: Vec<_> = (0..63).map(|i| s.connect(&format!("k{i}"))).collect();
    for p in &mut peers {
        p.get(3, "Mira");
    }
    let mut last = s.connect("last");
    let mut seen = std::collections::HashSet::new();
    while seen.len() < 64 {
        seen.insert(last.get(3, "Mira")[0]);
    }
    s.refused("late", "voll");
    drop((peers, last, s));
    let _ = std::fs::remove_dir_all(path);
}
#[cfg(unix)]
#[test]
fn secrets_are_private_and_wrong_invites_fail() {
    use std::os::unix::fs::PermissionsExt;
    let (s, path) = temporary("secrets");
    s.connect("a").get(3, "Mira");
    for f in ["test.wc", "test.wc.key", "test.wc.sqlite3", "a"] {
        let mode = std::fs::metadata(path.join(f))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "{f}");
    }
    let mut invite = std::fs::read(path.join("test.wc")).unwrap();
    invite[0] ^= 1;
    std::fs::write(path.join("test.wc"), invite).unwrap();
    s.refused("b", "abgelehnt");
    drop(s);
    let _ = std::fs::remove_dir_all(path);
}

const CAMERA: u8 = 8;
const RECEIVES: u8 = 16;
#[test]
fn cameras_reach_only_who_wants_them() {
    let (s, path) = temporary("camera");
    let mut a = s.connect("a");
    let slot = a.get(3, "Mira")[0];
    a.send(6, s.code.as_ref().unwrap().as_bytes());
    a.get(8, "Inhaber");
    let mut b = s.connect("b");
    let b_slot = b.get(3, "Mira")[0];
    let mut c = s.connect("c");
    let c_slot = c.get(3, "Mira")[0];
    b.send(21, &[1]);
    a.state(b_slot, RECEIVES, true);
    // Without the camera switched on nothing passes.
    a.picture(1, 1, true, 1, &[5; 3000]);
    b.absent(12);
    a.send(20, &[1]);
    b.state(slot, CAMERA, true);
    c.state(slot, CAMERA, true);
    a.picture(1, 1, true, 2, &[6; 3000]);
    let got = b.get(12, "");
    assert_eq!(got[..6], [slot, 1, 1, 1, 0, 2]);
    assert_eq!(got[6..], [6; 3000]);
    c.absent(12);
    // Asking for a whole picture reaches the camera, but not too often.
    c.send(21, &[1]);
    a.state(c_slot, RECEIVES, true);
    assert_eq!(a.get(19, ""), [1, 0]);
    b.send(19, &[slot, 1]);
    b.send(19, &[slot, 1]);
    a.absent(19);
    // Changing the room switches the camera off.
    a.send(3, b"\x02Mira");
    a.state(slot, CAMERA, false);
    a.picture(2, 1, true, 3, &[7; 3000]);
    b.absent(12);
    // Moderation: video can be taken away and stays away.
    b.send(20, &[1]);
    c.state(b_slot, CAMERA, true);
    a.command("videostop 2", "Video gesperrt");
    c.state(b_slot, CAMERA, false);
    b.send(20, &[1]);
    b.get(8, "Video gesperrt.");
    b.send(11, &[1]);
    b.get(8, "Video gesperrt.");
    drop((a, b, c, s));
    let _ = std::fs::remove_dir_all(path);
}
#[test]
fn files_are_sealed_and_only_the_sender_hears_of_them() {
    let (s, path) = temporary("files");
    let mut a = s.connect("a");
    a.get(3, "Mira");
    a.send(6, s.code.as_ref().unwrap().as_bytes());
    a.get(8, "Inhaber");
    let mut b = s.connect("b");
    let b_slot = b.get(3, "Mira")[0];
    let data: Vec<u8> = (0..700_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let file = path.join("quelle.bin");
    std::fs::write(&file, &data).unwrap();
    let size = data.len() as u64;
    let key = media::key(&[5; 32]).unwrap();
    let up = |file: &PathBuf| Job::Upload(file.clone(), key.clone());

    let token = a.offer(size).unwrap();
    assert!(a.run(token, size, up(&file)).finished());
    let d = a.get(25, "");
    assert_eq!(d[..16], token);
    assert_eq!(d[16..24], media::sealed_size(size).to_be_bytes());
    // The others hear of it from the sender, in a sealed message.
    b.absent(25);
    // Nothing of the content lies on the server.
    let mut stored = 0;
    let mut dirs = vec![path.clone()];
    while let Some(d) = dirs.pop() {
        for f in std::fs::read_dir(d).unwrap().flatten() {
            let f = f.path();
            if f.is_dir() {
                dirs.push(f);
            } else if f != file {
                let all = std::fs::read(&f).unwrap();
                stored += (all.len() as u64 == media::sealed_size(size)) as u32;
                assert!(!all.windows(64).any(|w| w == &data[..64]), "{f:?}");
            }
        }
    }
    assert_eq!(stored, 1);
    let t = b.run(token, size, Job::Download(None, Some(key.clone())));
    assert!(t.finished() && *t.data.lock().unwrap() == data);
    let to = path.join("ziel.bin");
    let load = |key: &media::Key| Job::Download(Some(to.clone()), Some(key.clone()));
    assert!(b.run(token, size, load(&key)).finished());
    assert!(std::fs::read(&to).unwrap() == data);
    // Another key opens nothing and leaves nothing behind.
    std::fs::remove_file(&to).unwrap();
    let wrong = media::key(&[6; 32]).unwrap();
    assert!(!b.run(token, size, load(&wrong)).finished());
    assert!(!to.exists());
    // The same token cannot be filled a second time, unknown ones lead nowhere.
    assert!(!b.run(token, size, up(&file)).finished());
    assert!(!b.run([9; 16], size, load(&key)).finished());

    // Too large, empty, more or less than announced, blocked.
    a.send(24, &[&[7][..], &2_000_001u64.to_be_bytes()].concat());
    a.get(8, "zu groß");
    assert_eq!(a.get(24, ""), [7]);
    a.send(24, &[&[7][..], &[0; 8]].concat());
    assert_eq!(a.get(24, ""), [7]);
    let token = a.offer(size + 1).unwrap();
    assert!(!a.run(token, size + 1, up(&file)).finished());
    a.absent(25);
    a.command(&format!("chatstop {b_slot}"), "");
    b.get(8, "");
    assert_eq!(b.offer(10), None);
    drop((a, b, s));
    let _ = std::fs::remove_dir_all(path);
}
#[test]
fn effects_are_limited_and_can_be_forbidden() {
    let (s, path) = temporary("react");
    let mut a = s.connect("a");
    let slot = a.get(3, "Mira")[0];
    assert_eq!(a.get(30, ""), [0]);
    a.send(6, s.code.as_ref().unwrap().as_bytes());
    a.get(8, "Inhaber");
    let mut b = s.connect("b");
    let b_slot = b.get(3, "Mira")[0];
    let mut c = s.connect("c");
    c.get(3, "Mira");
    // Effects, not all the time.
    a.send(28, &[1]);
    assert_eq!(b.get(28, ""), [slot, 1]);
    a.send(28, &[2]);
    b.absent(28);
    b.send(28, &[99]);
    b.send(28, &[&[255][..], "🐉".as_bytes()].concat());
    assert_eq!(a.get(28, "🐉")[..2], [b_slot, 255]);
    a.command(&format!("chatstop {b_slot}"), "");
    b.get(8, "");
    b.send(28, &[1]);
    c.get(28, "🐉");
    c.absent(28);
    drop((a, b, c, s));
    let _ = std::fs::remove_dir_all(path);
}
#[test]
fn transcript_is_off_unless_the_operator_wants_it() {
    let (s, path) = temporary("transcript");
    let mut a = s.connect("a");
    assert_eq!(a.get(22, ""), [3]);
    a.send(6, s.code.as_ref().unwrap().as_bytes());
    a.get(8, "Inhaber");
    a.send(22, &[1]);
    assert_eq!(a.get(22, ""), [3]);
    drop((a, s));
    let _ = std::fs::remove_dir_all(path);
}
/// Sends a real recording through a real server. Needs `WYRMCHIME_MITSCHRIFT=1`,
/// the model in `WYRMCHIME_MODELL` and mono 48 kHz WAV in `WYRMCHIME_PROBE`.
#[cfg(feature = "transcript")]
#[test]
#[ignore = "Needs the speech model and a recording"]
fn transcript_names_only_who_agreed() {
    let wav = std::fs::read(std::env::var("WYRMCHIME_PROBE").unwrap()).unwrap();
    let pcm: Vec<i16> = wav[44..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect();
    let (s, path) = temporary("scribe");
    let mut a = s.connect("a");
    a.send(6, s.code.as_ref().unwrap().as_bytes());
    a.get(8, "Inhaber");
    let mut b = s.connect("b");
    b.get(3, "Mira");
    let start = Instant::now();
    loop {
        a.send(22, &[1]);
        if a.get(22, "") == [1] {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(60));
        thread::sleep(Duration::from_millis(500));
    }
    // Guests cannot start one, and there is only one at a time.
    b.send(22, &[1]);
    b.get(8, "nur Admins");
    a.command("schreiber 2", "darf mitschreiben");
    b.send(3, b"\x02Mira");
    while b.get(3, "Mira")[1] != 2 {}
    b.send(22, &[1]);
    b.get(8, "anderen Raum");
    thread::sleep(Duration::from_millis(200));
    b.send(3, b"\x01Mira");
    while b.get(3, "Mira")[1] != 1 {}
    let mut e = opus::Encoder::new(48000, opus::Channels::Mono, opus::Application::Voip).unwrap();
    let mut packets = vec![];
    for f in pcm.as_chunks::<960>().0 {
        packets.push(e.encode_vec(f, 400).unwrap());
    }
    // Only the first one hands over a key. The second voice stays closed.
    let key = media::key(&[3; 32]).unwrap();
    a.send(23, &[&[1, 7][..], &key[..]].concat());
    thread::sleep(Duration::from_millis(200));
    let begin = Instant::now();
    for (i, p) in packets.iter().enumerate() {
        let head = [1, (i >> 8) as u8, i as u8];
        let sealed = media::seal(&key, 7, i as u64, &head, p).unwrap();
        let voice = [&head[..], &sealed].concat();
        a.send(2, &voice);
        b.send(2, &voice);
        let next = begin + Duration::from_millis(20 * (i as u64 + 1));
        thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    let line = b.get(23, "Mira");
    println!("{}", String::from_utf8_lossy(&line));
    let line: serde_json::Value = serde_json::from_slice(&line).unwrap();
    assert_eq!(line[0], 1);
    assert!(line[3].as_str().unwrap().len() > 5);
    // The second voice never agreed.
    let until = Instant::now();
    while until.elapsed() < Duration::from_secs(3) {
        if let Some(m) = b.0.poll() {
            assert!(m[1] != 23 || String::from_utf8_lossy(&m[2..]).starts_with("[1,"));
        }
        thread::sleep(Duration::from_millis(5));
    }
    drop((a, b, s));
    let _ = std::fs::remove_dir_all(path);
}
#[test]
fn a_room_remembers_what_was_written() {
    let (s, path) = temporary("history");
    let mut a = s.connect("a");
    a.get(3, "Mira");
    a.send(6, s.code.as_ref().unwrap().as_bytes());
    a.get(8, "Inhaber");
    let mut b = s.connect("b");
    let slot = b.get(3, "Mira")[0];
    a.chat("Gruß <an> alle");
    let number = b.get(4, "alle")[1..5].to_vec();
    a.private(slot, "geheim");
    b.get(15, "geheim");
    a.send(42, b"\x00/w 1w20");
    b.get(42, "1w20");
    // Whoever comes later gets the room's pages, but nothing private.
    let mut c = s.connect("c");
    assert!(String::from_utf8_lossy(&c.get(32, "")).contains("1w20"));
    let page = c.get(44, "");
    assert_eq!(page[..4], number[..]);
    assert_eq!(&page[4..], "page:Gruß <an> alle".as_bytes());
    assert!(c.get(44, "").is_empty());
    // Other rooms have their own history.
    c.send(3, b"\x02Mira");
    c.absent(32);
    for i in 0..12 {
        a.chat(&format!("Zeile {i:02}"));
        b.get(4, &format!("Zeile {i:02}"));
        thread::sleep(Duration::from_millis(75));
    }
    // The server shows a message first and stores it right after. Whoever
    // comes now is served after that.
    let mut d = s.connect("d");
    d.get(44, "Zeile 11");
    drop((a, b, c, d, s));
    // It outlives a restart, and numbers go on.
    let s = Server::start(path.clone());
    let mut a = s.connect("a");
    let mut all = vec![];
    loop {
        let m = a.get(44, "");
        if m.is_empty() {
            break;
        }
        all.push(u32::from_be_bytes(m[..4].try_into().unwrap()))
    }
    assert_eq!(all.len(), 13);
    assert!(all.windows(2).all(|m| m[0] < m[1]));
    a.chat("danach");
    let next = u32::from_be_bytes(a.get(4, "danach")[1..5].try_into().unwrap());
    assert!(next > *all.last().unwrap());
    // A deleted room takes its history along.
    a.send(18, &[1]);
    a.get(8, "gelöscht");
    a.send(17, b"\x00Taverne");
    a.get(13, "Taverne");
    thread::sleep(Duration::from_millis(200));
    while a.0.poll().is_some() {}
    a.send(3, b"\x01Mira");
    while a.get(3, "Mira")[1] != 1 {}
    assert!(a.get(44, "").is_empty());
    drop((a, s));
    let _ = std::fs::remove_dir_all(path);
}
/// A member with real keys on a real connection.
struct Member {
    peer: Peer,
    keys: Engine,
    slot: u8,
    uid: i64,
    people: std::collections::HashMap<u8, i64>,
    news: Vec<Event>,
    voices: Vec<Vec<u8>>,
}
fn millis() -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.unwrap().as_millis() as u64
}
impl Member {
    fn new(s: &Server, key: &str, memory: &str) -> Self {
        let peer = s.connect(key);
        let device = wyrmchime::net::identity::device(Some(s.path.join(key))).unwrap();
        use ring::signature::KeyPair;
        let keys = Engine::new(device.public_key().as_ref(), true, memory).unwrap();
        let mut m = Member {
            peer,
            keys,
            slot: 0,
            uid: 0,
            people: Default::default(),
            news: vec![],
            voices: vec![],
        };
        while m.slot == 0 {
            m.step(&device);
        }
        m
    }
    fn step(&mut self, device: &ring::signature::Ed25519KeyPair) {
        let now = millis();
        while let Some(m) = self.peer.0.poll() {
            let d = &m[2..];
            match m[1] {
                3 => {
                    let p: serde_json::Value = serde_json::from_slice(&d[2..]).unwrap();
                    let uid = p["uid"].as_i64().unwrap();
                    if self.slot == 0 {
                        (self.slot, self.uid) = (d[0], uid);
                        let what = self.keys.introduce(uid, "Mira", now);
                        self.keys.certify(device.sign(&what).as_ref()).unwrap();
                        self.keys.enter(d[1], now);
                    }
                    self.people.insert(d[0], uid);
                    self.keys
                        .people(self.people.values().copied().collect(), now);
                }
                5 => {
                    self.people.remove(&d[0]);
                    self.keys
                        .people(self.people.values().copied().collect(), now);
                }
                2 => {
                    let uid = self.people[&d[0]];
                    if let Ok(v) = self.keys.open(uid, VOICE, &d[1..4], &d[4..]) {
                        self.voices.push(v)
                    }
                }
                k @ (4 | 15 | 41 | 43 | 44) => self.keys.receive(k, d, now).unwrap(),
                0 => panic!("{}", String::from_utf8_lossy(d)),
                _ => (),
            }
        }
        self.keys.tick(now).unwrap();
        for m in self.keys.outbox() {
            self.peer.0.send(1, m)
        }
        self.news.extend(self.keys.news())
    }
    fn texts(&self) -> Vec<String> {
        let text = |e: &Event| match e {
            Event::Message {
                what: Payload::Text { text },
                ..
            } => Some(text.clone()),
            _ => None,
        };
        self.news.iter().filter_map(text).collect()
    }
    fn say(&mut self, to: Option<(u8, i64)>, text: &str) {
        let what = Payload::Text { text: text.into() };
        let m = self.keys.say(what, to, millis()).unwrap();
        self.peer.0.send(1, m)
    }
}
#[test]
fn members_talk_through_a_real_server_that_learns_nothing() {
    let (s, path) = temporary("sealed");
    let device = |k: &str| wyrmchime::net::identity::device(Some(path.join(k))).unwrap();
    let mut all = vec![Member::new(&s, "a", ""), Member::new(&s, "b", "")];
    all.push(Member::new(&s, "c", ""));
    let keys: Vec<_> = ["a", "b", "c"].iter().map(|k| device(k)).collect();
    let wait = |all: &mut Vec<Member>, done: &dyn Fn(&[Member]) -> bool, what: &str| {
        let start = Instant::now();
        while !done(all) {
            assert!(start.elapsed() < Duration::from_secs(12), "{what}");
            for (m, k) in all.iter_mut().zip(&keys) {
                m.step(k)
            }
            thread::sleep(Duration::from_millis(3));
        }
    };
    let met = |all: &[Member]| {
        all.iter().all(|m| {
            m.keys.ready() && (all.iter()).all(|o| m.uid == o.uid || m.keys.number(o.uid).is_some())
        })
    };
    wait(&mut all, &met, "keys");
    // A moment for the packages of direct messages.
    let start = Instant::now();
    wait(
        &mut all,
        &|_| start.elapsed() > Duration::from_millis(900),
        "",
    );
    assert_eq!(
        all[0].keys.number(all[1].uid),
        all[1].keys.number(all[0].uid)
    );
    all[0].say(None, "Losungswort Drachenei");
    wait(
        &mut all,
        &|a| a.iter().all(|m| m.texts().len() == 1),
        "room",
    );
    let to = (all[1].slot, all[1].uid);
    all[0].say(Some(to), "Losungswort unter vier Augen");
    wait(&mut all, &|a| a[1].texts().len() == 2, "private");
    assert_eq!(all[2].texts(), ["Losungswort Drachenei"]);
    for i in 0..5 {
        let sealed = all[0].keys.voice.seal(&[1, 0, i], b"Losungswort").unwrap();
        all[0].peer.send(2, &[&[1, 0, i][..], &sealed].concat());
    }
    wait(
        &mut all,
        &|a| {
            a[1..]
                .iter()
                .all(|m| m.voices.iter().any(|v| v == b"Losungswort"))
        },
        "voice",
    );
    // Back later, on the same device: what was said is still readable.
    let memory = all[1].keys.memory();
    let gone = all.remove(1);
    drop(gone);
    let key_b = device("b");
    all[0].say(None, "Losungswort verpasst");
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(500) {
        all[0].step(&keys[0]);
        all[1].step(&keys[2]);
        thread::sleep(Duration::from_millis(3));
    }
    let mut b = Member::new(&s, "b", &memory);
    let start = Instant::now();
    while b.texts().len() < 2 {
        assert!(start.elapsed() < Duration::from_secs(12), "history");
        b.step(&key_b);
        all[0].step(&keys[0]);
        all[1].step(&keys[2]);
        thread::sleep(Duration::from_millis(3));
    }
    assert_eq!(b.texts(), ["Losungswort Drachenei", "Losungswort verpasst"]);
    drop((all, b, s));
    // Nothing readable was kept, not even in deleted pages of the database.
    let mut files = 0;
    let mut dirs = vec![path.clone()];
    while let Some(d) = dirs.pop() {
        for f in std::fs::read_dir(d).unwrap().flatten() {
            if f.path().is_dir() {
                dirs.push(f.path());
                continue;
            }
            files += 1;
            let data = std::fs::read(f.path()).unwrap();
            let word = b"Losungswort";
            assert!(!data.windows(word.len()).any(|w| w == word), "{f:?}");
        }
    }
    assert!(files >= 3);
    let _ = std::fs::remove_dir_all(path);
}
type Socket = tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<std::net::TcpStream>>;
/// Logs in like the page does. The error is the reason the server gave.
fn browse(addr: &str, key: &ring::signature::Ed25519KeyPair, link: &str) -> Result<Socket, String> {
    use ring::signature::KeyPair;
    use tungstenite::{client::IntoClientRequest, Message};
    let mut request = format!("ws://{addr}/ws").into_client_request().unwrap();
    let origin = format!("http://{addr}").parse().unwrap();
    request.headers_mut().insert("origin", origin);
    let (mut ws, _) = tungstenite::connect(request).unwrap();
    if let tungstenite::stream::MaybeTlsStream::Plain(s) = ws.get_ref() {
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    }
    let nonce = ws.read().unwrap().into_data();
    let sign = key.sign(&[b"Wyrmchime-Web-v1", &nonce[..]].concat());
    let proof = [key.public_key().as_ref(), sign.as_ref(), link.as_bytes()].concat();
    ws.send(Message::Binary(proof.into())).unwrap();
    loop {
        match ws.read().unwrap() {
            Message::Binary(m) => break assert_eq!(m[0], 1),
            Message::Close(Some(c)) => return Err(c.reason.to_string()),
            _ => continue,
        }
    }
    ws.send(Message::Binary(b"\x03\x01Webbi".to_vec().into()))
        .unwrap();
    Ok(ws)
}
fn web_get(ws: &mut Socket, kind: u8, s: &str) -> Vec<u8> {
    loop {
        match ws.read().expect("web") {
            tungstenite::Message::Binary(m)
                if m[0] == kind && String::from_utf8_lossy(&m[1..]).contains(s) =>
            {
                return m[1..].to_vec()
            }
            tungstenite::Message::Close(c) => panic!("closed awaiting {kind}: {c:?}"),
            _ => (),
        }
    }
}
#[test]
fn browsers_come_in_with_a_link_and_leave_with_it() {
    let (s, path) = temporary("web");
    let key = |n: u8| ring::signature::Ed25519KeyPair::from_seed_unchecked(&[n; 32]).unwrap();
    let web = s.addr.clone();
    let mut a = s.connect("a");
    let owner = a.get(3, "Mira")[0];
    a.send(33, b"\x00\x18Emil");
    a.absent(33);
    a.send(6, s.code.as_ref().unwrap().as_bytes());
    a.get(8, "Inhaber");
    a.send(33, b"\x00\x18Emil");
    let link = String::from_utf8(a.get(33, "")).unwrap();
    assert!(link.len() >= 24);
    let id = |a: &mut Peer| -> i64 {
        let all: serde_json::Value = serde_json::from_slice(&a.get(34, "Emil")).unwrap();
        assert!(!all.to_string().contains(&link));
        all[0]["id"].as_i64().unwrap()
    };
    let first = id(&mut a);
    assert!(browse(&web, &key(1), "").unwrap_err().contains("fehlt"));
    assert!(browse(&web, &key(1), "falsch")
        .unwrap_err()
        .contains("abgelaufen"));
    let mut w = browse(&web, &key(1), &link).unwrap();
    let slot = a.get(3, "Webbi")[0];
    let say = |w: &mut Socket, m: &[u8]| {
        w.send(tungstenite::Message::Binary(m.to_vec().into()))
            .unwrap()
    };
    // Chat, voice and pictures go both ways.
    let text = "vom Browser";
    let n = (text.len() as u32).to_be_bytes();
    say(
        &mut w,
        &[&[4, 0, 0, 0, 1][..], &n, text.as_bytes(), b"page"].concat(),
    );
    a.get(4, "vom Browser");
    a.chat("von der App");
    web_get(&mut w, 4, "von der App");
    say(&mut w, &[&[2, 1, 0, 1, 9][..], &[0; 24]].concat());
    assert_eq!(a.get(2, "")[..5], [slot, 1, 0, 1, 9]);
    a.voice(&[1, 0, 1], &[7]);
    assert_eq!(web_get(&mut w, 2, "")[..5], [owner, 1, 0, 1, 7]);
    a.send(11, &[1]);
    while web_get(&mut w, 11, "")[0] != owner {}
    say(&mut w, &[14, 1]);
    while a.get(11, "") != [owner, 1] {}
    a.picture(1, 0, true, 7, &[34; 20000]);
    assert_eq!(web_get(&mut w, 12, "")[..6], [owner, 1, 0, 1, 0, 7]);
    // Files, with the same rules.
    say(&mut w, &[&[24, 5][..], &3u64.to_be_bytes()].concat());
    let token = web_get(&mut w, 24, "")[1..].to_vec();
    let url = format!("http://{web}/datei/{}", hex::encode(&token));
    let origin = format!("http://{web}");
    assert!(ureq::put(&url).send(&b"abc"[..]).is_err());
    assert!(ureq::get(&url).call().is_err());
    ureq::put(&url)
        .header("origin", &origin)
        .send(&b"abc"[..])
        .unwrap();
    assert_eq!(web_get(&mut w, 25, "")[..16], token);
    let mut got = ureq::get(&url).call().unwrap();
    assert_eq!(got.headers()["content-disposition"], "attachment");
    assert_eq!(got.body_mut().read_to_vec().unwrap(), b"abc");
    // The page itself, without anything from elsewhere.
    let page = ureq::get(&origin).call().unwrap();
    let policy = page.headers()["content-security-policy"].to_str().unwrap();
    assert!(policy.contains("default-src 'none'"));
    // Known browsers may return without the link, until it is revoked.
    drop(w);
    a.get(5, "");
    let mut w = browse(&web, &key(1), "").unwrap();
    a.get(3, "Webbi");
    let mut member = browse(&web, &key(2), &link).unwrap();
    let new = a.get(3, "Webbi");
    let who: serde_json::Value = serde_json::from_slice(&new[2..]).unwrap();
    a.command(&format!("mitglied {}", who["uid"]), "Mitglied");
    a.send(35, &first.to_be_bytes());
    let over = loop {
        match w.read().unwrap() {
            tungstenite::Message::Close(Some(c)) => break c.reason.to_string(),
            _ => continue,
        }
    };
    assert!(over.contains("widerrufen"), "{over}");
    assert!(browse(&web, &key(1), &link).is_err());
    assert!(browse(&web, &key(3), &link).is_err());
    a.chat("noch da?");
    web_get(&mut member, 4, "noch da?");
    drop((a, member, s));
    let _ = std::fs::remove_dir_all(path);
}
#[test]
fn backups_restore_the_server_and_deeds_are_noted() {
    let (s, path) = temporary("backup");
    let mut a = s.connect("a");
    a.get(3, "Mira");
    a.send(6, s.code.as_ref().unwrap().as_bytes());
    a.get(8, "Inhaber");
    let mut b = s.connect("b");
    b.get(3, "Mira");
    a.command("admin 2", "Admin");
    a.send(17, b"\x00Drachenhort");
    a.get(13, "Drachenhort");
    // Admins read the log, but only the owner gets the server's key.
    b.send(37, b"");
    let log = String::from_utf8(b.get(37, "")).unwrap();
    assert!(
        log.contains("Raum erstellt") && log.contains("Drachenhort") && log.contains("Mira #2")
    );
    b.send(36, "ein langes Passwort".as_bytes());
    b.absent(36);
    a.command("mitglied 2", "Mitglied");
    b.send(37, b"");
    b.absent(37);
    a.send(36, b"kurz");
    a.absent(36);
    a.send(36, "ein langes Passwort".as_bytes());
    let d = a.get(36, "");
    let size = u64::from_be_bytes(d[16..].try_into().unwrap());
    let packed = path.join("kopie.wcb");
    let job = Job::Download(Some(packed.clone()), None);
    assert!(a.run(d[..16].try_into().unwrap(), size, job).finished());
    // The daily copy lies beside the originals.
    let days = path.join("test.wc.sicherungen");
    let day = std::fs::read_dir(days)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(std::fs::read_dir(day).unwrap().count(), 3);
    drop((a, b, s));
    let new = path.join("neu");
    std::fs::create_dir(&new).unwrap();
    let restore = |password: &str| {
        Command::new(env!("CARGO_BIN_EXE_wyrmchime"))
            .arg("restore")
            .args([&packed, &new.join("test.wc")])
            .env("WYRMCHIME_PASSWORT", password)
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    };
    assert!(!restore("falsches Passwort"));
    assert!(restore("ein langes Passwort"));
    // Never over an existing server.
    assert!(!restore("ein langes Passwort"));
    std::fs::copy(path.join("a"), new.join("a")).unwrap();
    let s = Server::start(new);
    assert!(s.code.is_none());
    let mut a = s.connect("a");
    a.get(3, "\"rights\":4");
    a.get(13, "Drachenhort");
    drop((a, s));
    let _ = std::fs::remove_dir_all(path);
}

#[test]
fn bound_chat_checks_room_and_recipient() {
    let (s, path) = temporary("bound");
    let mut a = s.connect("a");
    a.get(40, "");
    a.get(3, "Mira");
    let mut b = s.connect("b");
    let peer = b.get(3, "Mira");
    let slot = peer[0];
    let uid = serde_json::from_slice::<wyrmchime::server::Person>(&peer[2..])
        .unwrap()
        .uid;
    let packet =
        |room: u8, target: i64, data: &[u8]| [&[room][..], &target.to_be_bytes(), data].concat();
    a.send(40, &packet(2, 0, b"\x04\0\0\0\x01\0\0\0\x01xx"));
    a.get(8, "abgebrochen");
    a.send(40, &packet(1, uid + 1, &[15, slot, 0, 0, 0, 1, b'x', b'x']));
    a.get(8, "abgebrochen");
    a.send(40, &packet(1, uid, &[15, slot, 0, 0, 0, 1, b'y', b'y']));
    assert_eq!(b.get(15, "")[6..], [0, 0, 0, 1, b'y', b'y']);
    a.send(40, &packet(1, 0, b"\x04\0\0\0\x01\0\0\0\x02okpage"));
    assert_eq!(&b.get(4, "")[5..], b"\0\0\0\x01ok");
    drop((a, b, s));
    let _ = std::fs::remove_dir_all(path);
}

#[test]
#[ignore = "Repeated real connections, room changes and shares. Set WYRMCHIME_SOAK_SECONDS for a long run."]
fn session_endurance() {
    let (s, path) = temporary("endurance");
    let start = Instant::now();
    let seconds = std::env::var("WYRMCHIME_SOAK_SECONDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0u64);
    let mut a = s.connect("persistent");
    let slot = a.get(3, "Mira")[0];
    let mut count = 0;
    while count < 100 || start.elapsed().as_secs() < seconds {
        if count % 10 == 0 {
            let mut guest = s.connect("guest");
            guest.get(3, "Mira");
            a.send(11, &[1]);
            while guest.get(11, "")[0] != slot {}
            while a.get(11, "")[0] != slot {}
            a.send(11, &[0]);
            assert_eq!(a.get(11, "")[0], 0);
            let rss = std::fs::read_to_string(format!("/proc/{}/status", s.child.id()))
                .unwrap_or_default();
            eprintln!(
                "{}s {count} changes {}",
                start.elapsed().as_secs(),
                rss.lines().find(|x| x.starts_with("VmRSS:")).unwrap_or("")
            );
        }
        thread::sleep(Duration::from_millis(if count < 100 { 200 } else { 5000 }));
        let room = 2 - count % 2;
        a.send(3, &[room as u8, b'A']);
        let own = a.get(3, "\"A\"");
        assert_eq!(&own[..2], &[slot, room as u8]);
        count += 1;
    }
    drop((a, s));
    let _ = std::fs::remove_dir_all(path);
}

#[test]
#[ignore = "Requires Node and Playwright with Chromium"]
fn browser_draft_switch() {
    let (s, path) = with_page("web-ui");
    let mut a = s.connect("owner");
    a.get(3, "Mira");
    a.send(6, s.code.as_ref().unwrap().as_bytes());
    a.get(8, "Inhaber");
    a.send(33, b"\x00\x01Test");
    let link = String::from_utf8(a.get(33, "")).unwrap();
    let result = Command::new("node")
        .arg("tests/chat.cjs")
        .env("WC_TEST_URL", format!("http://{}/#{}", s.addr, link))
        .status()
        .unwrap();
    drop((a, s));
    let _ = std::fs::remove_dir_all(path);
    assert!(result.success());
}
#[test]
#[ignore = "Requires Node and Playwright with Chromium"]
fn browser_features() {
    let (s, path) = with_page("web-features");
    let mut a = s.connect("owner");
    a.get(3, "Mira");
    a.send(6, s.code.as_ref().unwrap().as_bytes());
    a.get(8, "Inhaber");
    a.send(33, b"\x00\x01Test");
    let link = String::from_utf8(a.get(33, "")).unwrap();
    let mut child = Command::new("node")
        .arg("tests/web.cjs")
        .env("WC_TEST_URL", format!("http://{}/#{link}", s.addr))
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let (tx, lines) = std::sync::mpsc::channel();
    let out = BufReader::new(child.stdout.take().unwrap());
    thread::spawn(move || {
        for line in out.lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    let (mut promoted, mut heard, mut whispers) = (false, 0, false);
    let result = loop {
        while let Some(m) = a.0.poll() {
            if m[1] == 13 && !promoted {
                let rooms: serde_json::Value = serde_json::from_slice(&m[2..]).unwrap();
                let all = rooms.as_object().unwrap().values();
                let mut all = all.flat_map(|r| r["people"].as_array().unwrap());
                if let Some(p) = all.find(|p| p["name"] == "Lina") {
                    a.send(7, format!("admin {}", p["uid"]).as_bytes());
                    promoted = true
                }
            }
            if m[1] == 2 {
                heard += 1;
                assert!(!whispers, "a whisper reached somebody else");
            }
        }
        match lines.try_recv().as_deref() {
            // What was said before may still be on its way.
            Ok("WHISPER") => {
                thread::sleep(Duration::from_millis(300));
                while a.0.poll().is_some() {}
                whispers = true
            }
            Ok("OVER") => whispers = false,
            _ => (),
        }
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        thread::sleep(Duration::from_millis(3))
    };
    drop((a, s));
    let _ = std::fs::remove_dir_all(path);
    assert!(
        result.success() && promoted && heard > 0,
        "{result} {promoted} {heard}"
    );
}
#[test]
#[ignore = "Requires Node and Playwright with Chromium"]
fn browser_meets_the_app() {
    let (s, path) = with_page("web-meets");
    let mut a = s.connect("owner");
    a.get(3, "Mira");
    a.send(6, s.code.as_ref().unwrap().as_bytes());
    a.get(8, "Inhaber");
    a.send(33, b"\x00\x01Test");
    let link = String::from_utf8(a.get(33, "")).unwrap();
    drop(a);
    let device = wyrmchime::net::identity::device(Some(path.join("m"))).unwrap();
    let mut m = Member::new(&s, "m", "");
    let mut child = Command::new("node")
        .arg("tests/meet.cjs")
        .env("WC_TEST_URL", format!("http://{}/#{link}", s.addr))
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let (mut greeted, mut seq) = (None::<Instant>, 0u16);
    let status = loop {
        m.step(&device);
        let other = m.people.iter().find(|p| *p.1 != m.uid);
        let other = other.map(|(slot, uid)| (*slot, *uid));
        let met = other.filter(|o| m.keys.number(o.1).is_some());
        if let (None, Some(to), true) = (greeted, met, m.keys.ready()) {
            // A direct message needs a package of the other one first.
            if let Ok(d) = m.keys.say(
                Payload::Text {
                    text: "Nur für dich".into(),
                },
                Some(to),
                millis(),
            ) {
                m.peer.0.send(1, d);
                m.say(None, "Hallo aus der App");
                greeted = Some(Instant::now());
            }
        }
        if greeted.is_some() && met.is_some() {
            let about = [1, (seq >> 8) as u8, seq as u8];
            // An Opus packet of silence.
            if let Some(v) = m.keys.voice.seal(&about, &[0xf8, 0xff, 0xfe]) {
                m.peer.send(2, &[&about[..], &v].concat());
            }
            seq = seq.wrapping_add(1);
        }
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        thread::sleep(Duration::from_millis(20));
    };
    let mut out = String::new();
    use std::io::Read;
    child.stdout.unwrap().read_to_string(&mut out).unwrap();
    assert!(status.success(), "{:?}", m.texts());
    let number = out.lines().find_map(|l| l.strip_prefix("NUMBER ")).unwrap();
    let browser = (m.news.iter()).find_map(|e| match e {
        Event::Message {
            uid,
            what: Payload::Text { text },
            ..
        } if text == "Hallo aus dem Browser" => Some(*uid),
        _ => None,
    });
    assert_eq!(m.keys.number(browser.unwrap()).as_deref(), Some(number));
    assert!(m.texts().iter().any(|t| t == "Geheim zurück"));
    assert!(m.voices.len() > 10, "{}", m.voices.len());
    drop((m, s));
    let _ = std::fs::remove_dir_all(path);
}
/// The home server is built from a list of files. Whatever the page needs has
/// to be on all of them.
#[test]
fn the_server_image_gets_every_file_of_the_page() {
    let gate = include_str!("../src/gate/mod.rs");
    let needed: Vec<_> = gate
        .split("\"../../assets/")
        .skip(1)
        .map(|s| format!("assets/{}", s.split('"').next().unwrap()))
        .collect();
    assert!(needed.len() > 10);
    for (name, list) in [
        ("Dockerfile", include_str!("../Dockerfile")),
        (".dockerignore", include_str!("../.dockerignore")),
        ("deploy.yml", include_str!("../.gitea/workflows/deploy.yml")),
    ] {
        for n in &needed {
            assert!(list.contains(n.as_str()), "{n} is missing in {name}");
        }
        assert!(list.contains("crates"), "crates is missing in {name}");
    }
}
