use crate::net::{
    files, identity, Network, BAD_NAME, BANNED, KICKED, LINK_OVER, NO_ACCESS, REPLACED,
};
use crate::web::{self, Found, Task, Web};
use anyhow::{bail, Result};
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};
use wyrmchime_e2e::{
    media::{self, Key},
    order::{cut, Answer, Parts, Room as Order},
};

pub const ROOMS: [&str; 3] = ["Taverne", "Spielrunde", "Ratssaal"];
/// Where everybody arrives: text only, nobody hears or sees anybody.
pub const LOBBY: u8 = 33;
pub const NO_SCRIBE: &str =
    "Die Mitschrift dürfen nur Admins starten und beenden, oder wem sie es erlauben.";
const TEXT_ONLY: &str = "In der Vorhalle gibt es nur Chat.";
pub const ROLES: [&str; 5] = ["Gast", "Mitglied", "Moderator", "Admin", "Inhaber"];
pub const MUTE: i32 = 8;
pub const SILENT: i32 = 16;
pub const NO_GAME: i32 = 64;
pub const NO_COUNCIL: i32 = 128;
/// Neither camera nor screen.
pub const NO_VIDEO: i32 = 256;
/// May start and end the transcript without being an admin.
pub const SCRIBES: i32 = 512;
const BAN: i32 = 32;
// Bits of `Person::state`. The lower three come from the person, the rest from here.
pub const CAMERA: u8 = 8;
pub const RECEIVES: u8 = 16;
/// Agrees to be written down while the transcript runs.
pub const AGREES: u8 = 32;
/// Kinds of picture in a media message.
pub const SCREEN: u8 = 0;
pub const CAM: u8 = 1;
/// Every camera goes to everyone in the room, so their number is limited.
const CAMERAS: usize = 16;
/// Longest chat message in bytes. Long links have to fit.
pub const TEXT: usize = 2000;
pub const ACTIONS: [(&str, &str); 23] = [
    ("info", "Rechte anzeigen"),
    ("mitglied", "Mitglied"),
    ("moderator", "Moderator"),
    ("admin", "Admin"),
    ("gast", "Gast"),
    ("stumm", "Mikrofon sperren"),
    ("sprechen", "Mikrofon freigeben"),
    ("chatstop", "Chat sperren"),
    ("chat", "Chat freigeben"),
    ("videostop", "Video sperren"),
    ("video", "Video freigeben"),
    ("schreiber", "Mitschrift erlauben"),
    ("keinschreiber", "Mitschrift verbieten"),
    ("spielstop", "Spielrunde sperren"),
    ("spiel", "Spielrunde freigeben"),
    ("ruhestop", "Ratssaal sperren"),
    ("ruhe", "Ratssaal freigeben"),
    ("lounge", "In die Taverne"),
    ("spielrunde", "In die Spielrunde"),
    ("ruhezone", "In den Ratssaal"),
    ("kick", "Verbindung trennen"),
    ("sperren", "Identität sperren"),
    ("entsperren", "Identität entsperren"),
];

#[derive(Default, Serialize, Deserialize, Clone, Debug)]
pub struct Person {
    pub state: u8,
    pub uid: i64,
    pub name: String,
    pub rights: i32,
}
impl Person {
    pub fn role(&self) -> &'static str {
        ROLES
            .get((self.rights & 7) as usize)
            .copied()
            .unwrap_or("?")
    }
    pub fn rank(&self) -> i32 {
        self.rights & 7
    }
    pub fn scribes(&self) -> bool {
        self.rank() >= 3 || self.rights & SCRIBES != 0
    }
    fn summary(&self) -> String {
        let mut s = format!("#{} · {}", self.uid, self.role());
        for (bit, what) in [
            (MUTE, "stumm"),
            (SILENT, "Chat gesperrt"),
            (NO_VIDEO, "Video gesperrt"),
            (BAN, "gesperrt"),
            (NO_GAME, "ohne Spielrunde"),
            (NO_COUNCIL, "ohne Ratssaal"),
            (SCRIBES, "darf mitschreiben"),
        ] {
            if self.rights & bit != 0 {
                s += " · ";
                s += what;
            }
        }
        s
    }
}
#[derive(Default, Clone)]
struct Peer {
    sharing: bool,
    watch: bool,
    /// Pictures dropped on a slow line: nothing but a key frame helps now.
    broken: HashSet<(usize, u8)>,
    /// When someone last asked this person for a key frame.
    asked: HashMap<u8, Instant>,
    person: Person,
    room: u8,
    controls: u16,
    /// Messages about keys. They come in bursts when somebody joins.
    relays: u16,
    parts: Parts,
    /// Keys of the own voice, handed over for the transcript only.
    heard: Vec<(u8, Key)>,
    voices: u16,
    last_claim: Option<Instant>,
    last_link: Option<Instant>,
    last_backup: Option<Instant>,
    /// Last link preview, search and effect of this person.
    last_page: Option<Instant>,
    last_search: Option<Instant>,
    last_effect: Option<Instant>,
    last_move: Option<Instant>,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Room {
    pub name: String,
    pub rank: i32,
    pub people: Vec<Guest>,
}
/// Someone as seen from another room.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Guest {
    pub id: u8,
    pub uid: i64,
    pub rights: i32,
    pub name: String,
}
/// Longest sealed message with its copy for the history.
const SEALED: usize = 16_000;
const RELAYS: u16 = 100;
/// Messages somebody gets to see on entering a room, and their size.
const HISTORY: usize = 100;
const HISTORY_SIZE: usize = 30_000;
const DAY: i64 = 24 * 3600;
/// Longest life of an invitation link in hours.
pub const LINK_HOURS: u16 = 24 * 90;
pub(crate) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |t| t.as_secs() as i64)
}
/// Effects for the whole window: confetti, fireworks, hearts, sparkles,
/// bubbles and meteors. 255 lets one emoji fly.
pub const EFFECTS: u8 = 6;
pub const FLYING: u8 = 255;
/// One emoji without joined sequences.
pub fn valid_emoji(d: &[u8]) -> Option<&str> {
    let s = std::str::from_utf8(d).ok()?;
    let mut c = s.chars();
    let first = c.next()? as u32;
    (c.next().is_none() && matches!(first, 0x203C..=0x3299 | 0x1F000..=0x1FAFF)).then_some(s)
}
fn soon(last: &mut Option<Instant>, wait: u64) -> bool {
    if last.is_some_and(|t| t.elapsed() < Duration::from_millis(wait)) {
        return true;
    }
    *last = Some(Instant::now());
    false
}
struct Hub {
    web: Web,
    /// The order of commits per room. The keys stay with the members.
    groups: HashMap<u8, Order>,
    number: u32,
    /// Days that room messages are kept, 0 for not at all.
    keep: i64,
    /// The invitation; key and database lie beside it.
    file: String,
    expired: Instant,
    /// When links were last checked.
    checked: Instant,
    rooms: BTreeMap<u8, Room>,
    peers: [Peer; 65],
    net: Network,
    reset: Instant,
    /// Rooms with a running transcript.
    writing: HashSet<u8>,
    #[cfg(feature = "transcript")]
    scribe: Option<crate::transcript::Transcriber>,
}
/// Lines and state changes from the transcript thread come in like messages.
const SCRIBE: u8 = 200;
/// Added to the room of a voice packet that is meant for one person.
pub const WHISPER: u8 = 128;
/// A finished backup, or none, for the person in this slot.
const BACKUP: u8 = 203;
pub fn run(addr: &str, file: &str) -> Result<()> {
    let minimum = |name| -> Result<i32> {
        let n = std::env::var(name).unwrap_or_else(|_| "0".into()).parse()?;
        anyhow::ensure!((0..=4).contains(&n), "{name}: 0–4");
        Ok(n)
    };
    let floor = [
        0,
        0,
        minimum("WYRMCHIME_SPIELRANG")?,
        minimum("WYRMCHIME_RATSRANG")?,
    ];
    let rooms = ROOMS
        .iter()
        .enumerate()
        .map(|(i, name)| {
            (
                (i + 1) as u8,
                Room {
                    name: name.to_string(),
                    rank: floor[i + 1],
                    people: vec![],
                },
            )
        })
        .chain([(
            LOBBY,
            Room {
                name: "Vorhalle".into(),
                rank: 0,
                people: vec![],
            },
        )])
        .collect();
    let keep = match std::env::var("WYRMCHIME_VERLAUF") {
        Ok(days) => days.parse()?,
        Err(_) => 30,
    };
    anyhow::ensure!((0..=3650).contains(&keep), "WYRMCHIME_VERLAUF: 0–3650");
    let mut loaded = false;
    let net = Network::start(addr.into(), file.into(), true);
    #[cfg(feature = "transcript")]
    let scribe = {
        let (lines, changes) = (net.injector(), net.injector());
        crate::transcript::Transcriber::from_env(
            file,
            move |l| {
                let mut m = vec![0, SCRIBE, l.room];
                m.extend(serde_json::to_vec(&(l.uid, l.name, l.start, l.text)).unwrap_or_default());
                let _ = lines.blocking_send(m);
            },
            move || {
                let _ = changes.blocking_send(vec![0, SCRIBE]);
            },
        )
    };
    let found = net.injector();
    let mut hub = Hub {
        web: Web::from_env(move |m| {
            let _ = found.blocking_send(m);
        }),
        groups: HashMap::new(),
        // Continues after a restart, so no number is given twice.
        number: now() as u32,
        keep,
        file: file.into(),
        expired: Instant::now(),
        checked: Instant::now(),
        rooms,
        net,
        writing: HashSet::new(),
        #[cfg(feature = "transcript")]
        scribe,
        peers: std::array::from_fn(|_| Peer::default()),
        reset: Instant::now(),
    };
    while let Some(msg) = hub.net.recv() {
        if msg[0] == 0 && msg[1] == SCRIBE {
            hub.scribed(&msg[2..]);
            continue;
        }
        if msg[0] == 0 && msg[1] == web::FOUND {
            hub.found(&msg[2..]);
            continue;
        }
        if msg[0] == 0 && msg[1] == BACKUP {
            hub.packed(msg[2] as usize, &msg[3..]);
            continue;
        }
        if msg[0] == 0 && msg[1] == files::ARRIVED {
            if let Ok(token) = msg[3..].try_into() {
                hub.deliver(token)
            }
            continue;
        }
        if msg[0] == 0 {
            bail!("{}", String::from_utf8_lossy(&msg[2..]))
        }
        if !loaded {
            for (id, name, rank) in identity::rooms()? {
                if rank < 0 {
                    hub.rooms.remove(&id);
                    continue;
                }
                hub.rooms.insert(
                    id,
                    Room {
                        name,
                        rank,
                        people: vec![],
                    },
                );
            }
            // In a lively round, numbers run ahead of the clock.
            hub.number = hub.number.max(identity::chat_last());
            hub.expire();
            crate::backup::start(file)?;
            loaded = true;
        }
        hub.handle(msg[0] as usize, msg[1], &msg[2..]);
    }
    bail!("Transport beendet")
}

enum Decision {
    Update(i32),
    Kick,
    Move(u8),
}
fn decide(rank: i32, old: i32, op: &str) -> Option<Decision> {
    let lower = old & 7;
    if rank < 2 || old < 0 || rank <= lower {
        return None;
    }
    if let Some(room) = op.strip_prefix("raum") {
        return room.parse().ok().map(Decision::Move);
    }
    let set = |bit: i32, on: bool| Some(Decision::Update(if on { old | bit } else { old & !bit }));
    match op {
        "kick" => Some(Decision::Kick),
        "lounge" | "spielrunde" | "ruhezone" => Some(Decision::Move(match op {
            "lounge" => 1,
            "spielrunde" => 2,
            _ => 3,
        })),
        "stumm" | "sprechen" => set(MUTE, op == "stumm"),
        "chatstop" | "chat" => set(SILENT, op == "chatstop"),
        "videostop" | "video" => set(NO_VIDEO, op == "videostop"),
        _ if rank < 3 => None,
        "sperren" | "entsperren" => set(BAN, op == "sperren"),
        "schreiber" | "keinschreiber" => set(SCRIBES, op == "schreiber"),
        "spielstop" | "spiel" => set(NO_GAME, op == "spielstop"),
        "ruhestop" | "ruhe" => set(NO_COUNCIL, op == "ruhestop"),
        _ => {
            let role = ["gast", "mitglied", "moderator", "admin"]
                .iter()
                .position(|v| *v == op)? as i32;
            (role < rank).then_some(Decision::Update((old & !7) | role))
        }
    }
}
/// Characters that reorder or hide text and so help to imitate someone else.
pub fn deceptive(c: char, name: bool) -> bool {
    matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        || name
            && matches!(c, '\u{ad}' | '\u{34f}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
                | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200d}' | '\u{2060}'..='\u{206f}'
                | '\u{2800}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e0fff}')
}
/// Display and room names: visible, at most 40 bytes, no padding.
pub fn valid_name(data: &[u8]) -> Option<&str> {
    let s = valid(data, 40)?;
    (s.trim() == s && !s.contains("  ") && !s.chars().any(|c| deceptive(c, true))).then_some(s)
}
fn valid(data: &[u8], limit: usize) -> Option<&str> {
    let s = std::str::from_utf8(data).ok()?;
    (!s.trim().is_empty()
        && s.len() <= limit
        && !s.chars().any(|c| c.is_control() || deceptive(c, false)))
    .then_some(s)
}
/// The right that bars someone from one of the built-in rooms.
pub fn room_lock(room: u8) -> i32 {
    match room {
        2 => NO_GAME,
        3 => NO_COUNCIL,
        _ => 0,
    }
}
impl Hub {
    fn send(&self, id: usize, m: Vec<u8>) {
        self.net.send(id as u8, m)
    }
    fn notice(&self, id: usize, text: &str) {
        self.send(id, [&[8u8][..], text.as_bytes()].concat())
    }
    fn presence(&self, to: usize, id: usize) {
        let peer = &self.peers[id];
        let mut data = vec![3, id as u8, peer.room];
        data.extend(serde_json::to_vec(&peer.person).unwrap());
        self.send(to, data)
    }
    fn can_join(&self, acl: i32, r: u8) -> bool {
        self.rooms
            .get(&r)
            .is_some_and(|room| (acl & 7) >= room.rank)
            && acl >= 0
            && acl & BAN == 0
            && acl & room_lock(r) == 0
    }
    fn directory(&mut self) {
        for (&r, info) in &mut self.rooms {
            info.people = self
                .peers
                .iter()
                .enumerate()
                .filter(|(_, p)| p.room == r)
                .map(|(id, p)| Guest {
                    id: id as u8,
                    uid: p.person.uid,
                    rights: p.person.rights,
                    name: p.person.name.clone(),
                })
                .collect()
        }
        let mut m = vec![13];
        m.extend(serde_json::to_vec(&self.rooms).unwrap());
        for (j, p) in self.peers.iter().enumerate() {
            if p.room != 0 {
                self.send(j, m.clone())
            }
        }
    }
    fn screen_state(&self, room: u8) {
        if room == 0 {
            return;
        }
        let source = self
            .peers
            .iter()
            .position(|p| p.room == room && p.sharing)
            .unwrap_or(0);
        let count = self
            .peers
            .iter()
            .filter(|p| p.room == room && p.watch)
            .count();
        for (j, p) in self.peers.iter().enumerate() {
            if p.room == room {
                self.send(j, vec![11, source as u8, count as u8]);
            }
        }
    }
    fn stop_watching(&mut self, room: u8) {
        for t in &mut self.peers {
            if t.room == room {
                t.watch = false
            }
        }
    }
    /// 0 off, 1 running, 2 loading, 3 not offered by this server.
    fn transcript_state(&self, room: u8) -> u8 {
        if room == LOBBY {
            return 3;
        }
        #[cfg(feature = "transcript")]
        if let Some(s) = &self.scribe {
            return match s.state() {
                crate::transcript::State::Ready => self.writing.contains(&room) as u8,
                other => other as u8,
            };
        }
        let _ = room;
        3
    }
    fn show_transcript(&self, room: u8) {
        for (j, t) in self.peers.iter().enumerate() {
            if room != 0 && t.room == room {
                self.send(j, vec![22, self.transcript_state(room)])
            }
        }
    }
    /// A finished line (room and JSON), or nothing if the model state changed.
    fn scribed(&mut self, d: &[u8]) {
        let Some((&room, line)) = d.split_first() else {
            let rooms: Vec<u8> = self.rooms.keys().copied().collect();
            for r in rooms {
                self.show_transcript(r)
            }
            return;
        };
        if self.writing.contains(&room) {
            for (j, t) in self.peers.iter().enumerate() {
                if t.room == room {
                    self.send(j, [&[23u8][..], line].concat())
                }
            }
        }
    }
    fn count(&mut self) -> [u8; 4] {
        self.number = self.number.wrapping_add(1);
        self.number.to_be_bytes()
    }
    fn expire(&mut self) {
        self.expired = Instant::now();
        if let Err(e) = identity::chat_expire(now() - self.keep * DAY + (self.keep == 0) as i64) {
            eprintln!("Verlauf: {e}")
        }
    }
    /// Keeps a roll of the dice, which the server knows anyway.
    fn keep(&mut self, room: u8, number: [u8; 4], who: &Person, text: String) {
        if self.keep == 0 {
            return;
        }
        if self.expired.elapsed() > Duration::from_secs(3600) {
            self.expire()
        }
        let n = u32::from_be_bytes(number);
        let m = (n, who.uid, who.name.clone(), now(), text);
        if let Err(e) = identity::chat_save(room, &m) {
            eprintln!("Verlauf: {e}")
        }
    }
    fn history(&self, id: usize, room: u8) {
        if self.keep != 0 {
            let since = now() - self.keep * DAY;
            // Rolls, and what was written before messages were sealed.
            let open = identity::chat_read(room, since, HISTORY, HISTORY_SIZE).unwrap_or_default();
            if !open.is_empty() {
                let list = serde_json::to_vec(&open).unwrap_or_default();
                self.send(id, [&[32][..], &list].concat());
            }
            for (n, data) in identity::sealed_read(room, since, HISTORY).unwrap_or_default() {
                self.send(id, [&[44][..], &n.to_be_bytes(), &data].concat())
            }
        }
        self.send(id, vec![44])
    }
    /// Keys and commits: order them, pass them on, understand nothing.
    fn relay(&mut self, id: usize, kind: u8, d: &[u8]) {
        let p = &mut self.peers[id];
        p.relays = p.relays.saturating_add(1);
        let room = p.room;
        if p.relays > RELAYS || room == 0 {
            return;
        }
        if kind == 43 {
            let Some((&to, m)) = d.split_first().filter(|m| !m.1.is_empty()) else {
                return;
            };
            let m = [&[43, id as u8][..], m].concat();
            for (j, t) in self.peers.iter().enumerate() {
                let inside = || self.groups.get(&room).is_some_and(|g| g.inside(j as u8));
                if j != id && t.room == room && (to == 0 && inside() || to as usize == j) {
                    self.send(j, m.clone())
                }
            }
            return;
        }
        let Ok(Some(all)) = p.parts.add(d) else {
            return;
        };
        let group = self.groups.entry(room).or_default();
        match group.take(id as u8, &all) {
            Answer::Back(m) => {
                for part in cut(41, &m) {
                    self.send(id, part)
                }
            }
            Answer::Pass(m) => {
                let inside: Vec<_> = (1..65).filter(|j| group.inside(*j as u8)).collect();
                for part in cut(41, &m) {
                    for j in &inside {
                        if *j != id && self.peers[*j].room == room {
                            self.send(*j, part.clone())
                        }
                    }
                }
                self.send(id, vec![41, 0, 1, 3])
            }
            Answer::Nothing => (),
        }
    }
    fn found(&self, d: &[u8]) {
        let Ok(f) = serde_json::from_slice(d) else {
            return;
        };
        let here = |slot: u8, uid: i64| self.peers[slot as usize].person.uid == uid;
        match f {
            Found::Card(slot, uid, number, card) if here(slot, uid) => {
                let card = serde_json::to_vec(&card).unwrap_or_default();
                self.send(
                    slot as usize,
                    [&[26][..], &number.to_be_bytes(), &card].concat(),
                )
            }
            Found::Gifs(slot, uid, list) if here(slot, uid) => {
                let list = serde_json::to_vec(&list).unwrap_or_default();
                self.send(slot as usize, [&[29][..], &list].concat())
            }
            Found::Failed(slot, uid) if here(slot, uid) => {
                self.notice(slot as usize, "GIPHY antwortet gerade nicht.");
                self.send(slot as usize, b"\x1d[]".to_vec())
            }
            _ => (),
        }
    }
    /// An upload is complete. Only the sender hears of it, and tells the
    /// others in a sealed message what it is and how to open it.
    fn deliver(&mut self, token: files::Token) {
        let Some(e) = files::get(&token) else { return };
        let p = &self.peers[e.slot as usize];
        if p.person.uid != e.uid || p.room != e.room || p.person.rights & SILENT != 0 {
            files::remove(&token);
            if p.person.uid == e.uid {
                self.notice(e.slot as usize, "Die Datei wurde nicht zugestellt.");
            }
            return;
        }
        let m = [&[25][..], &token, &e.size.to_be_bytes(), e.name.as_bytes()].concat();
        self.send(e.slot as usize, m)
    }
    fn write_down(&self, id: usize, room: u8, d: &[u8]) {
        #[cfg(feature = "transcript")]
        if let Some(s) = &self.scribe {
            let peer = &self.peers[id];
            let p = &peer.person;
            if !self.writing.contains(&room) || p.state & AGREES == 0 || d.len() < 2 {
                return;
            }
            // Without the key of the speaker there is nothing to hear.
            let Some((epoch, _)) = media::head(&d[2..]) else {
                return;
            };
            let key = peer.heard.iter().rev().find(|k| k.0 == epoch);
            let about = [room, d[0], d[1]];
            if let Some(Ok(plain)) = key.map(|k| media::open(&k.1, &about, &d[2..])) {
                s.voice(id as u8, room, p.uid, &p.name, &[&d[..2], &plain].concat())
            }
        }
        #[cfg(not(feature = "transcript"))]
        let _ = (id, room, d);
    }
    fn end_passage(&self, id: usize, keep: bool) {
        #[cfg(feature = "transcript")]
        if let Some(s) = &self.scribe {
            s.end(id as u8, keep)
        }
        #[cfg(not(feature = "transcript"))]
        let _ = (id, keep);
    }
    /// Ends with the last person, so nobody walks into a forgotten transcript.
    fn stop_writing(&mut self, room: u8) {
        if !self.writing.remove(&room) {
            return;
        }
        for j in 1..65 {
            if self.peers[j].room == room {
                self.end_passage(j, false);
                self.peers[j].person.state &= !AGREES;
                self.peers[j].heard.clear();
                self.announce(j)
            }
        }
        self.show_transcript(room)
    }
    /// Asks for a key frame, at most once per second and source.
    fn refresh_picture(&mut self, source: usize, media: u8, congested: bool) {
        let asked = &mut self.peers[source].asked;
        if asked
            .get(&media)
            .is_some_and(|t| t.elapsed() < Duration::from_secs(1))
        {
            return;
        }
        asked.insert(media, Instant::now());
        self.send(source, vec![19, media, congested as u8]);
    }
    fn picture(&mut self, id: usize, d: &[u8]) {
        let p = &self.peers[id];
        let (room, media, key) = (p.room, d[1], d[2] & 1 != 0);
        let live = match media {
            SCREEN => p.sharing,
            CAM => p.person.state & CAMERA != 0,
            _ => false,
        };
        if room == 0 || d[0] != room || !live {
            return;
        }
        let mut frame = Vec::with_capacity(d.len() + 2);
        frame.extend([12, id as u8]);
        frame.extend(d);
        let frame = Bytes::from(frame);
        let mut late = false;
        for (j, t) in self.peers.iter_mut().enumerate() {
            let wanted = match media {
                SCREEN => t.watch,
                _ => t.person.state & RECEIVES != 0,
            };
            if j == id || t.room != room || !wanted {
                continue;
            }
            if !key && t.broken.contains(&(id, media)) {
                late = true;
                continue;
            }
            // A slow line loses pictures here, and only its own.
            let sent = self
                .net
                .media(j as u8)
                .is_some_and(|m| m.send(frame.clone(), media == CAM));
            if sent {
                t.broken.remove(&(id, media));
            } else {
                t.broken.insert((id, media));
                late = true;
            }
        }
        if late {
            self.refresh_picture(id, media, true)
        }
    }
    /// Shows a changed person to the room.
    fn announce(&self, id: usize) {
        for (j, t) in self.peers.iter().enumerate() {
            if t.room != 0 && t.room == self.peers[id].room {
                self.presence(j, id)
            }
        }
    }
    fn leave(&mut self, id: usize) {
        self.peers[id].watch = false;
        self.peers[id].broken.clear();
        // Changing rooms never takes a running camera along.
        // Consent to the transcript is given per room, too.
        self.peers[id].person.state &= !(CAMERA | AGREES);
        self.peers[id].heard.clear();
        self.peers[id].parts = Parts::default();
        self.end_passage(id, true);
        let shared = std::mem::take(&mut self.peers[id].sharing);
        let room = std::mem::take(&mut self.peers[id].room);
        if let Some(g) = self.groups.get_mut(&room) {
            g.leave(id as u8)
        }
        if shared {
            // Watching is consent to one particular share.
            self.stop_watching(room);
        }
        if room != 0 && !self.peers.iter().any(|p| p.room == room) {
            self.writing.remove(&room);
        }
        if room != 0 {
            self.screen_state(room);
            for (j, p) in self.peers.iter().enumerate() {
                if p.room == room {
                    self.send(j, vec![5, id as u8]);
                }
            }
        }
    }
    fn disconnect(&mut self, id: usize, code: u8) {
        self.leave(id);
        self.peers[id] = Peer::default();
        self.directory();
        self.send(id, vec![0, code]);
    }
    fn join(&mut self, id: usize, r: u8, moved: bool) {
        self.leave(id);
        self.peers[id].room = r;
        if moved {
            self.send(id, vec![10, r]);
        }
        self.send(id, vec![40]); // Supports destination-bound chat.
        self.presence(id, id);
        self.history(id, r);
        for (j, p) in self.peers.iter().enumerate() {
            if p.room == r && j != id {
                self.presence(j, id);
                self.presence(id, j)
            }
        }
        self.directory();
        self.screen_state(r);
        self.send(id, vec![22, self.transcript_state(r)]);
        self.send(id, vec![30, self.web.giphy() as u8]);
    }
    /// Guests whose link ended or was revoked have to go.
    fn check_links(&mut self) {
        self.checked = Instant::now();
        let t = now();
        for j in 1..65 {
            let p = &self.peers[j].person;
            if p.uid != 0 && p.rank() == 0 && identity::lapsed(p.uid, t) {
                self.disconnect(j, LINK_OVER)
            }
        }
    }
    /// Notes what somebody with rights did.
    fn note(&self, id: usize, what: &str, about: &str) {
        let p = &self.peers[id].person;
        let deed = (now(), p.uid, p.name.clone(), what.into(), about.into());
        if let Err(e) = identity::log_add(&deed) {
            eprintln!("Protokoll: {e}")
        }
    }
    /// Packs a backup beside the hub, because the password takes its time.
    fn pack(&self, id: usize, password: String) {
        let (file, done) = (self.file.clone(), self.net.injector());
        let uid = self.peers[id].person.uid;
        std::thread::spawn(move || {
            let made = crate::backup::pack(&file, &password).and_then(|data| {
                let size = data.len() as u64;
                let e = files::Entry::new(String::new(), size, id as u8, uid, 0, (id as u8, uid));
                let e = e.lasting(Duration::from_secs(900));
                Ok((files::store(e, &data)?, size))
            });
            let mut m = vec![0, BACKUP, id as u8];
            m.extend(uid.to_be_bytes());
            match made {
                Ok((token, size)) => {
                    m.extend(token);
                    m.extend(size.to_be_bytes());
                }
                Err(e) => eprintln!("Sicherung: {e:#}"),
            }
            let _ = done.blocking_send(m);
        });
    }
    /// Number of the person, then token and size unless it failed.
    fn packed(&self, id: usize, d: &[u8]) {
        let p = &self.peers[id].person;
        if p.rank() != 4 || d[..8] != p.uid.to_be_bytes() {
            return;
        }
        if d.len() > 8 {
            self.send(id, [&[36][..], &d[8..]].concat())
        } else {
            self.notice(id, "Die Sicherung ist fehlgeschlagen.");
            self.send(id, vec![36])
        }
    }
    /// Sends a list, without its end if it does not fit into one message.
    fn list<T: Serialize>(&self, id: usize, kind: u8, mut all: Vec<T>) {
        let list = loop {
            let list = serde_json::to_vec(&all).unwrap_or_default();
            if list.len() < HISTORY_SIZE {
                break list;
            }
            all.pop();
        };
        self.send(id, [&[kind][..], &list].concat())
    }
    fn show_links(&self, id: usize) {
        self.list(id, 34, identity::links(now()).unwrap_or_default())
    }
    fn handle(&mut self, id: usize, kind: u8, d: &[u8]) {
        if self.checked.elapsed() >= Duration::from_secs(30) {
            self.check_links()
        }
        if self.reset.elapsed() >= Duration::from_secs(1) {
            self.reset = Instant::now();
            for p in &mut self.peers {
                p.controls = 0;
                p.relays = 0;
                p.voices = 0;
            }
        }
        let p = &mut self.peers[id];
        match kind {
            0 => {
                self.leave(id);
                self.peers[id] = Peer::default();
                self.directory();
                return;
            }
            1 => {
                let uid = std::str::from_utf8(d).unwrap_or("").parse().unwrap_or(0);
                let rights = identity::acl(uid);
                if uid <= 0 || rights < 0 || rights & BAN != 0 {
                    self.disconnect(id, BANNED);
                    return;
                }
                // Nobody sits in the room twice: the newest window wins. This also
                // clears what is left of a client that crashed.
                for j in 0..self.peers.len() {
                    if j != id && self.peers[j].person.uid == uid {
                        self.disconnect(j, REPLACED)
                    }
                }
                self.peers[id].person = Person {
                    uid,
                    rights,
                    ..Default::default()
                };
                return;
            }
            _ if p.person.uid == 0 => return,
            _ => (),
        }
        let room = p.room;
        let acl = p.person.rights;
        if kind == 2 {
            // With the high bit, only one person in the room hears it.
            let whisper = d.first().is_some_and(|r| r & WHISPER != 0);
            if matches!(room, 0 | LOBBY)
                || acl & MUTE != 0
                || !(4 + media::OVERHEAD..=405 + media::OVERHEAD).contains(&d.len())
                || d[0] & !WHISPER != room
                || p.voices >= 75
            {
                return;
            }
            p.voices += 1;
            if whisper {
                let to = d[1] as usize;
                if to != id && self.peers.get(to).is_some_and(|t| t.room == room) {
                    self.send(to, [&[2, id as u8, d[0]][..], &d[2..]].concat())
                }
                return;
            }
            self.write_down(id, room, &d[1..]);
            let mut data = vec![2, id as u8];
            data.extend(d);
            for (j, target) in self.peers.iter().enumerate() {
                if j != id && target.room == room {
                    self.send(j, data.clone())
                }
            }
            return;
        }
        if kind == 12 {
            if d.len() >= 6 {
                self.picture(id, d)
            }
            return;
        }
        if matches!(kind, 41 | 43) {
            self.relay(id, kind, d);
            return;
        }
        p.controls = p.controls.saturating_add(1);
        if p.controls > 15 {
            return;
        }
        // The sender may have been moved or a slot recycled while the
        // message was in flight. Validate the original destination first.
        let (kind, d) = if kind == 40 {
            if d.len() < 11 {
                return;
            }
            let uid = i64::from_be_bytes(d[1..9].try_into().unwrap());
            let payload = &d[10..];
            let to = match d[9] {
                4 => 0,
                15 | 42 => payload[0],
                _ => return,
            };
            let valid = if to == 0 {
                uid == 0
            } else {
                uid > 0
                    && self
                        .peers
                        .get(to as usize)
                        .is_some_and(|peer| peer.room == room && peer.person.uid == uid)
            };
            if room == 0 || room != d[0] || !valid {
                self.notice(id, "Empfänger geändert. Versand abgebrochen.");
                return;
            }
            (d[9], payload)
        } else {
            (kind, d)
        };
        let p = &mut self.peers[id];
        match kind {
            3 if d.len() >= 2 => {
                let Some(name) = valid_name(&d[1..]) else {
                    self.notice(id, "Dieser Name ist nicht erlaubt.");
                    if room == 0 {
                        self.disconnect(id, BAD_NAME);
                    }
                    return;
                };
                if !self.can_join(acl, d[0]) {
                    self.notice(id, "Raumzugang gesperrt.");
                    self.send(id, vec![9, room]);
                    return;
                }
                let name = name.to_owned();
                if room != 0 && soon(&mut self.peers[id].last_move, 150) {
                    self.notice(id, "Bitte kurz warten.");
                    return;
                }
                self.peers[id].person.name = name;
                self.join(id, d[0], false)
            }
            _ if room == 0 => (),
            // Count of the sender, length, sealed for the room, and once more
            // for those who come later.
            4 if d.len() > 12 && d.len() <= SEALED => {
                if acl & SILENT != 0 {
                    self.notice(id, "Chat gesperrt.");
                    return;
                }
                let n = u32::from_be_bytes(d[4..8].try_into().unwrap()) as usize;
                if n == 0 || n >= d.len() - 8 {
                    return;
                }
                let (message, page) = d[8..].split_at(n);
                let number = self.count();
                let m = [&[4, id as u8][..], &number, &d[..4], message].concat();
                for (j, t) in self.peers.iter().enumerate() {
                    if t.room == room {
                        self.send(j, m.clone())
                    }
                }
                if self.keep > 0 {
                    if self.expired.elapsed() > Duration::from_secs(3600) {
                        self.expire()
                    }
                    let n = u32::from_be_bytes(number);
                    if let Err(e) = identity::sealed_save(n, room, now(), page) {
                        eprintln!("Verlauf: {e}")
                    }
                }
            }
            // The server rolls, so nobody can cheat. It has to know the result.
            42 if d.len() > 1 => {
                if acl & SILENT != 0 {
                    self.notice(id, "Chat gesperrt.");
                    return;
                }
                let to = d[0] as usize;
                if to >= 65 || to != 0 && self.peers[to].room != room {
                    return;
                }
                let Some(Ok(text)) = valid(&d[1..], 200).and_then(crate::dice::roll) else {
                    self.notice(id, "So geht ein Wurf: /w 2w20+5");
                    return;
                };
                let number = self.count();
                let m = [&[42, id as u8, to as u8][..], &number, text.as_bytes()].concat();
                for (j, t) in self.peers.iter().enumerate() {
                    if t.room == room && (to == 0 || j == to || j == id) {
                        self.send(j, m.clone())
                    }
                }
                if to == 0 {
                    let who = self.peers[id].person.clone();
                    self.keep(room, number, &who, text)
                }
            }
            // The sender wants a preview and shows the server this one link.
            26 if d.len() > 4 && self.web.previews && acl & SILENT == 0 => {
                let n = u32::from_be_bytes(d[..4].try_into().unwrap());
                let url = valid(&d[4..], TEXT).and_then(web::first_link);
                if let Some(url) = url {
                    if !soon(&mut p.last_page, 1500) {
                        let uid = p.person.uid;
                        self.web.ask(Task::Page(id as u8, uid, n, url));
                    }
                }
            }
            11 => {
                let start = d == [1];
                if start == p.sharing {
                    return;
                }
                if start && room == LOBBY {
                    self.notice(id, TEXT_ONLY);
                    self.screen_state(room);
                    return;
                }
                if start && acl & NO_VIDEO != 0 {
                    self.notice(id, "Video gesperrt.");
                    self.screen_state(room);
                    return;
                }
                if start && self.peers.iter().any(|t| t.room == room && t.sharing) {
                    self.notice(id, "In diesem Raum läuft bereits eine Freigabe.");
                    self.screen_state(room);
                    return;
                }
                self.peers[id].sharing = start;
                self.stop_watching(room);
                self.screen_state(room)
            }
            14 => {
                let source = self.peers.iter().position(|t| t.room == room && t.sharing);
                let p = &mut self.peers[id];
                p.watch = d == [1] && !p.sharing && source.is_some();
                if let (true, Some(source)) = (p.watch, source) {
                    self.refresh_picture(source, SCREEN, false)
                }
                self.screen_state(room)
            }
            // Recipient, count of the sender, sealed for this one person.
            15 if d.len() > 6 && d.len() <= SEALED => {
                if acl & SILENT != 0 {
                    self.notice(id, "Chat gesperrt.");
                    return;
                }
                let to = d[0] as usize;
                if to == 0 || to >= 65 || self.peers[to].room != room {
                    return;
                }
                let number = self.count();
                let m = [&[15, id as u8, to as u8][..], &number, &d[1..]].concat();
                self.send(to, m.clone());
                if to != id {
                    self.send(id, m)
                }
            }
            28 if !d.is_empty() && acl & SILENT == 0 => {
                let flying = d[0] == FLYING;
                if if flying {
                    valid_emoji(&d[1..]).is_none()
                } else {
                    d.len() != 1 || d[0] >= EFFECTS
                } {
                    return;
                }
                if soon(&mut p.last_effect, if flying { 150 } else { 2500 }) {
                    return;
                }
                let m = [&[28, id as u8][..], d].concat();
                for (j, t) in self.peers.iter().enumerate() {
                    if t.room == room {
                        self.send(j, m.clone())
                    }
                }
            }
            29 if self.web.giphy() && acl & SILENT == 0 => {
                let query = match d {
                    [] => "",
                    _ => match valid(d, 80) {
                        Some(q) => q.trim(),
                        None => return,
                    },
                };
                let uid = p.person.uid;
                if soon(&mut p.last_search, 700)
                    || !self.web.ask(Task::Search(id as u8, uid, query.into()))
                {
                    self.notice(id, "Bitte kurz warten.");
                    self.send(id, b"\x1d[]".to_vec())
                }
            }
            31 if d.len() > 1 && self.web.giphy() && acl & SILENT == 0 => {
                let uid = p.person.uid;
                let Some(gif) = valid(&d[1..], 60) else {
                    return;
                };
                if soon(&mut p.last_search, 700) {
                    self.notice(id, "Bitte kurz warten.");
                    return;
                }
                let e = files::Entry::new(String::new(), 0, id as u8, uid, room, (0, 0));
                self.web.ask(Task::Gif(gif.into(), e));
            }
            // Asks for permission to send a file: number and size. What it is
            // and for whom stays between the members.
            24 if d.len() == 9 => {
                let number = d[0];
                let size = u64::from_be_bytes(d[1..].try_into().unwrap());
                let uid = p.person.uid;
                let answer = if acl & SILENT != 0 {
                    Err("Chat gesperrt.".to_owned())
                } else if size == 0 {
                    Err("Die Datei wurde nicht zugestellt.".to_owned())
                } else {
                    let e = files::Entry::new(String::new(), size, id as u8, uid, room, (0, 0));
                    files::offer(e)
                };
                match answer {
                    Ok(token) => self.send(id, [&[24, number][..], &token].concat()),
                    Err(why) => {
                        self.notice(id, &why);
                        self.send(id, vec![24, number])
                    }
                }
            }
            16 if d.len() == 1 => {
                p.person.state = (p.person.state & !7) | (d[0] & 7);
                self.announce(id)
            }
            19 if d.len() == 2 => {
                let source = d[0] as usize;
                if source < 65 && self.peers[source].room == room && d[1] <= CAM {
                    self.refresh_picture(source, d[1], false)
                }
            }
            20 => {
                let on = d == [1];
                if on == (p.person.state & CAMERA != 0) {
                    return;
                }
                if on {
                    let running = |t: &&Peer| t.room == room && t.person.state & CAMERA != 0;
                    let refused = if room == LOBBY {
                        Some(TEXT_ONLY)
                    } else if acl & NO_VIDEO != 0 {
                        Some("Video gesperrt.")
                    } else if self.peers.iter().filter(running).count() >= CAMERAS {
                        Some("In diesem Raum laufen schon zu viele Kameras.")
                    } else {
                        None
                    };
                    if let Some(why) = refused {
                        self.notice(id, why);
                        // Repeats the truth, so the app switches its camera off.
                        self.presence(id, id);
                        return;
                    }
                }
                self.peers[id].person.state ^= CAMERA;
                self.announce(id)
            }
            21 => {
                let on = d == [1];
                if on == (p.person.state & RECEIVES != 0) {
                    return;
                }
                p.person.state ^= RECEIVES;
                self.announce(id);
                if on {
                    for j in 1..65 {
                        let t = &self.peers[j];
                        if t.room == room && t.person.state & CAMERA != 0 {
                            self.refresh_picture(j, CAM, false)
                        }
                    }
                }
            }
            17 if d.len() > 1 && acl & 7 >= 3 => {
                let Some(name) = valid_name(&d[1..]) else {
                    self.notice(id, "Dieser Raumname ist nicht erlaubt (höchstens 40 Byte).");
                    return;
                };
                // A built-in room somebody deleted comes back under its number.
                let built_in = ROOMS.iter().position(|r| r.eq_ignore_ascii_case(name));
                let idx = built_in
                    .map(|i| i as u8 + 1)
                    .into_iter()
                    .chain(4..LOBBY)
                    .find(|i| !self.rooms.contains_key(i));
                let Some(idx) = idx else {
                    self.notice(id, "Raumlimit erreicht.");
                    return;
                };
                if d[0] > 3
                    || self
                        .rooms
                        .values()
                        .any(|r| r.name.eq_ignore_ascii_case(name))
                    || identity::room_save(idx, name, d[0] as i32).is_err()
                {
                    self.notice(id, "Raum konnte nicht angelegt werden.");
                    return;
                }
                self.rooms.insert(
                    idx,
                    Room {
                        name: name.into(),
                        rank: d[0] as i32,
                        people: vec![],
                    },
                );
                self.note(id, "Raum erstellt", name);
                self.directory()
            }
            18 if d.len() == 1 && acl & 7 >= 3 => {
                if d[0] == LOBBY
                    || !self.rooms.contains_key(&d[0])
                    || identity::room_delete(d[0]).is_err()
                {
                    self.notice(id, "Raum konnte nicht gelöscht werden.");
                    return;
                }
                for j in 1..65 {
                    if self.peers[j].room == d[0] {
                        self.join(j, LOBBY, true);
                        self.notice(j, "Der Raum wurde gelöscht.")
                    }
                }
                if let Some(r) = self.rooms.remove(&d[0]) {
                    self.note(id, "Raum gelöscht", &r.name)
                }
                self.directory()
            }
            22 => {
                let on = d == [1];
                if !p.person.scribes() {
                    self.notice(id, NO_SCRIBE);
                } else if on && self.writing.iter().any(|r| *r != room) {
                    // One at a time: the model works for a single conversation.
                    self.notice(id, "In einem anderen Raum läuft schon eine Mitschrift.");
                } else if on && self.transcript_state(room) == 0 {
                    self.writing.insert(room);
                    let name = self.rooms[&room].name.clone();
                    self.note(id, "Mitschrift gestartet", &name);
                } else if !on {
                    self.stop_writing(room);
                    return;
                }
                self.show_transcript(room)
            }
            // Consent, and with it the key of the own voice. It changes from
            // time to time and is sent again then.
            23 => {
                let on = d.len() == 34 && d[0] == 1 && self.writing.contains(&room);
                if on {
                    if let Ok(k) = media::key(&d[2..]) {
                        p.heard.retain(|h| h.0 != d[1]);
                        p.heard.push((d[1], k));
                        if p.heard.len() > 3 {
                            p.heard.remove(0);
                        }
                    }
                } else {
                    p.heard.clear()
                }
                if on == (p.person.state & AGREES != 0) {
                    return;
                }
                p.person.state ^= AGREES;
                self.end_passage(id, false);
                self.announce(id)
            }
            6 => {
                if p.last_claim
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(1))
                {
                    self.notice(id, "Bitte kurz warten.");
                    return;
                }
                p.last_claim = Some(Instant::now());
                let uid = p.person.uid;
                if identity::claim(uid, d) == 1 {
                    self.refresh(id, uid, 4);
                    self.note(id, "Server übernommen", "")
                } else {
                    self.notice(id, "Code ungültig oder bereits vergeben.")
                }
            }
            // Invitation links: make one, list them, take one back.
            33 if d.len() >= 2 && acl & 7 >= 3 => {
                let hours = u16::from_be_bytes([d[0], d[1]]);
                let label = valid(&d[2..], 60).unwrap_or("").trim().to_owned();
                if !(1..=LINK_HOURS).contains(&hours) || soon(&mut p.last_link, 500) {
                    self.notice(id, "Bitte kurz warten.");
                    return;
                }
                let (uid, t) = (p.person.uid, now());
                match identity::link_make(uid, &label, t, t + hours as i64 * 3600) {
                    Ok(link) => {
                        self.note(id, "Einladungslink erstellt", &label);
                        // Without an address the app takes that of the server.
                        let page = std::env::var("WYRMCHIME_WEB").unwrap_or_default();
                        let page = page.trim_end_matches('/');
                        let full = match page.starts_with("http") {
                            true => format!("{page}/#{link}"),
                            false => link,
                        };
                        self.send(id, [&[33][..], full.as_bytes()].concat())
                    }
                    Err(_) => self.notice(id, "Datenbankfehler."),
                }
                self.show_links(id)
            }
            34 if acl & 7 >= 3 => self.show_links(id),
            35 if d.len() == 8 && acl & 7 >= 3 => {
                let link = i64::from_be_bytes(d.try_into().unwrap());
                if !identity::link_revoke(link).unwrap_or(false) {
                    self.notice(id, "Datenbankfehler.");
                    return;
                }
                let all = identity::links(now()).unwrap_or_default();
                let label = all.iter().find(|l| l.id == link).map(|l| l.label.clone());
                self.note(id, "Einladungslink widerrufen", &label.unwrap_or_default());
                self.check_links();
                self.show_links(id)
            }
            36 if acl & 7 == 4 => {
                let password = valid(d, 200).map(str::to_owned);
                let Some(password) = password.filter(|p| p.len() >= crate::backup::SHORTEST) else {
                    return;
                };
                if soon(&mut p.last_backup, 5000) {
                    self.notice(id, "Bitte kurz warten.");
                    self.send(id, vec![36]);
                    return;
                }
                self.note(id, "Sicherung geladen", "");
                self.pack(id, password)
            }
            37 if acl & 7 >= 3 => self.list(id, 37, identity::log_read().unwrap_or_default()),
            7 => {
                if let Some(cmd) = valid(d, 80) {
                    self.manage(id, cmd)
                }
            }
            _ => (),
        }
    }
    fn manage(&mut self, id: usize, cmd: &str) {
        let rank = self.peers[id].person.rank();
        let denied = "Keine Berechtigung.";
        if rank < 2 {
            self.notice(id, denied);
            return;
        }
        let Some((op, arg)) = cmd.split_once(' ') else {
            return;
        };
        let uid = arg.parse().unwrap_or(0);
        let old = identity::acl(uid);
        if uid <= 0 || old < 0 {
            self.notice(id, "Unbekannte Nutzer-ID.");
            return;
        }
        if op == "info" {
            self.notice(
                id,
                &Person {
                    uid,
                    rights: old,
                    ..Default::default()
                }
                .summary(),
            );
            return;
        }
        let what = ACTIONS.iter().find(|a| a.0 == op).map_or("", |a| a.1);
        let name = self.peers.iter().find(|p| p.person.uid == uid);
        let about = match name {
            Some(p) => format!("{} #{uid}", p.person.name),
            None => format!("#{uid}"),
        };
        match decide(rank, old, op) {
            Some(Decision::Update(new)) => {
                if identity::change(uid, old, new) == 1 {
                    self.note(id, what, &about);
                    self.refresh(id, uid, new)
                } else {
                    self.notice(id, "Datenbankfehler.")
                }
            }
            Some(Decision::Move(r)) if self.can_join(old, r) => {
                let mut moved = false;
                for j in 1..65 {
                    if self.peers[j].person.uid == uid
                        && self.peers[j].room != 0
                        && self.peers[j].room != r
                    {
                        self.join(j, r, true);
                        self.notice(j, "Du wurdest verschoben. Mikrofon ausgeschaltet.");
                        moved = true;
                    }
                }
                if moved {
                    let about = format!("{about} → {}", self.rooms[&r].name);
                    self.note(id, "Person verschoben", &about)
                }
                self.notice(
                    id,
                    if moved {
                        "Person verschoben."
                    } else {
                        "Offline oder schon im Zielraum."
                    },
                )
            }
            Some(Decision::Move(_)) => {
                self.notice(id, "Die Person hat zu diesem Raum keinen Zugang.")
            }
            Some(Decision::Kick) => {
                self.note(id, what, &about);
                for j in 1..65 {
                    if self.peers[j].person.uid == uid {
                        self.disconnect(j, KICKED)
                    }
                }
                self.notice(id, "Verbindung getrennt.")
            }
            _ => self.notice(id, denied),
        }
    }
    fn refresh(&mut self, actor: usize, uid: i64, rights: i32) {
        let text = Person {
            uid,
            rights,
            ..Default::default()
        }
        .summary();
        self.notice(actor, &text);
        for j in 1..65 {
            if self.peers[j].person.uid != uid {
                continue;
            }
            let r = self.peers[j].room;
            if rights & BAN != 0 || (r > 0 && !self.can_join(rights, r)) {
                self.disconnect(j, if rights & BAN != 0 { BANNED } else { NO_ACCESS });
                continue;
            }
            self.peers[j].person.rights = rights;
            if rights & NO_VIDEO != 0 {
                self.peers[j].person.state &= !CAMERA;
                if std::mem::take(&mut self.peers[j].sharing) {
                    self.stop_watching(r);
                    self.screen_state(r);
                }
            }
            if r != 0 {
                if j != actor {
                    self.notice(j, &format!("Deine Rechte wurden geändert: {text}"))
                }
                for (k, p) in self.peers.iter().enumerate() {
                    if p.room == r {
                        self.presence(k, j)
                    }
                }
            }
        }
        self.directory()
    }
}
#[test]
fn transcript_needs_an_admin_or_a_grant() {
    let may = |rights| {
        Person {
            rights,
            ..Default::default()
        }
        .scribes()
    };
    assert!(!may(0) && !may(1) && !may(2) && may(3) && may(4));
    assert!(may(1 | SCRIBES) && !may(1 | NO_VIDEO));
    // Moderators cannot hand it out.
    assert!(decide(2, 0, "schreiber").is_none());
    assert!(matches!(
        decide(3, 1, "schreiber"),
        Some(Decision::Update(r)) if r == 1 | SCRIBES
    ));
}
#[test]
fn names_cannot_hide_or_reorder_text() {
    for ok in ["Mira", "Jörg der Große", "Ольга", "龍"] {
        assert_eq!(valid_name(ok.as_bytes()), Some(ok));
    }
    for bad in [
        "",
        " ",
        " Mira",
        "Mira ",
        "Mi  ra",
        "Mi\u{200b}ra",
        "\u{3164}",
        "Mira\u{202e}",
        "Mira\n",
        &"x".repeat(41),
    ] {
        assert_eq!(valid_name(bad.as_bytes()), None, "{bad:?}");
    }
    assert!(valid("👩‍🚀 los".as_bytes(), 500).is_some());
    assert!(valid("a\u{202e}b".as_bytes(), 500).is_none());
}
#[test]
fn only_single_emoji_react() {
    for good in ["👍", "❤", "🐉", "⭐"] {
        assert!(valid_emoji(good.as_bytes()).is_some(), "{good}");
    }
    for bad in ["", "a", "👍👍", "ü", "\u{202e}", "<b>"] {
        assert!(valid_emoji(bad.as_bytes()).is_none(), "{bad}");
    }
}
#[test]
fn hierarchy() {
    assert!(decide(3, 3, "kick").is_none());
    assert!(decide(2, 0, "admin").is_none());
    assert!(decide(3, 0, "admin").is_none());
    assert!(decide(4, 4, "gast").is_none());
    assert!(matches!(decide(4, 8, "admin"), Some(Decision::Update(11))));
    assert!(matches!(decide(2, 1, "stumm"), Some(Decision::Update(9))));
}
