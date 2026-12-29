//! Everything the app does with keys: they stay with the members, the server
//! only passes on what it cannot read.
use super::session::{Call, Destination, Kind, Message, Shared};
use anyhow::{Context, Result};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use wyrmchime::{
    dice,
    net::{files, files::Token, identity},
    server::WHISPER,
    web,
};
use wyrmchime_e2e::{
    media::{self, Key},
    Card, Engine, Event, FileRef, Payload, Sealer, VOICE,
};

/// How long something waits for the keys to be exchanged.
const PATIENCE: Duration = Duration::from_secs(10);

/// An upload that the server has not confirmed yet.
pub struct Parcel {
    pub to: Destination,
    pub name: String,
    pub size: u64,
    pub key: Key,
}
#[derive(Default)]
pub struct Safe {
    engine: Option<Engine>,
    file: PathBuf,
    /// Room and name the keys were made for.
    entered: (u8, String),
    /// Messages already dealt with. The history repeats them.
    seen: HashSet<u32>,
    waiting: VecDeque<(Instant, Destination, Payload)>,
    pub parcels: Vec<(Token, Parcel)>,
    pub gifs: VecDeque<Destination>,
    whisper: Option<Sealer>,
    /// Agreed to the transcript, and the last key that was handed over.
    agreed: bool,
    handed: Option<u8>,
    pub starter: bool,
    complained: Option<Instant>,
    changed: bool,
}
fn millis() -> u64 {
    jiff::Timestamp::now().as_millisecond().max(0) as u64
}
impl Call {
    fn note(&mut self, text: &str) {
        self.v.post(Kind::System, 0, text.into())
    }
    /// Once per connection, as soon as the own number is known.
    pub fn arm(&mut self) {
        self.safe = Safe::default();
        self.v.sealed = false;
        let file = identity::memory_path(&self.profile.file);
        let device = identity::device(None);
        let (file, device) = match (file, device) {
            (Ok(f), Ok(d)) => (f, d),
            (Err(e), _) | (_, Err(e)) => return self.note(&format!("Schlüssel: {e}")),
        };
        use ring::signature::KeyPair;
        let public = device.public_key().as_ref().to_vec();
        let memory = std::fs::read_to_string(&file).unwrap_or_default();
        let engine = Engine::new(&public, true, &memory).or_else(|_| {
            // Kept beside the new one, in case somebody can repair it.
            let _ = std::fs::rename(&file, file.with_extension("defekt"));
            self.note(
                "Die gemerkten Schlüssel waren unlesbar. Bitte Sicherheitsnummern neu vergleichen.",
            );
            Engine::new(&public, true, "")
        });
        match engine {
            Ok(e) => (self.safe.engine, self.safe.file) = (Some(e), file),
            Err(e) => self.note(&format!("Schlüssel: {e}")),
        }
    }
    /// The own person appeared somewhere, perhaps with a new name.
    pub fn settle(&mut self) {
        let Some(me) = self.v.people.get(&self.v.me).cloned() else {
            return;
        };
        let here = (self.v.room, me.name.clone());
        if self.safe.entered != here {
            if self.safe.entered.0 != here.0 {
                self.safe.seen.clear();
                self.safe.gifs.clear();
                self.safe.parcels.clear();
                self.safe.waiting.clear();
                self.v.locked = 0;
            }
            self.agree(false);
            self.safe.starter = false;
            self.safe.entered = here;
            self.v.sealed = false;
            let Some(e) = &mut self.safe.engine else {
                return;
            };
            let what = e.introduce(me.uid, &me.name, millis());
            let signed = identity::device(None)
                .and_then(|d| e.certify(d.sign(&what).as_ref()))
                .map(|_| e.enter(self.v.room, millis()));
            if let Err(e) = signed {
                self.note(&format!("Schlüssel: {e}"))
            }
        }
        self.gathered()
    }
    /// Tells the keys who is shown in the room.
    pub fn gathered(&mut self) {
        let here = self.v.people.values().map(|p| p.uid).collect();
        if let Some(e) = &mut self.safe.engine {
            e.people(here, millis());
            self.safe.changed = true;
        }
    }
    /// Something sealed from the server.
    pub fn sealed(&mut self, kind: u8, d: &[u8]) {
        let Some(e) = &mut self.safe.engine else {
            return;
        };
        let bad = e.receive(kind, d, millis()).is_err();
        let often = Duration::from_secs(30);
        if bad && matches!(kind, 4 | 15) && self.safe.complained.is_none_or(|t| t.elapsed() > often)
        {
            self.safe.complained = Some(Instant::now());
            self.note("Eine Nachricht ließ sich nicht entschlüsseln.")
        }
        self.news()
    }
    fn news(&mut self) {
        let Some(e) = &mut self.safe.engine else {
            return;
        };
        let news = e.news();
        self.v.locked = e.locked();
        let out = e.outbox();
        for m in out {
            self.send(m)
        }
        for n in news {
            match n {
                Event::Message {
                    id,
                    uid,
                    name,
                    to,
                    at,
                    what,
                } => self.show(id, uid, name, to, at, what),
                Event::Keep {} => self.keep(),
                Event::Ready { on } => {
                    self.v.sealed = on;
                    self.safe.changed = true
                }
                Event::People {} => self.safe.changed = true,
                Event::Warning { name, changed, .. } => self.note(&if changed {
                    format!(
                        "Neues Gerät unter bekannter Nummer, Sicherheitsnummer vergleichen: {name}"
                    )
                } else {
                    format!("Ein anderes Gerät benutzt einen bekannten Namen: {name}")
                }),
            }
        }
    }
    fn keep(&mut self) {
        let Some(e) = &self.safe.engine else { return };
        if let Err(e) = identity::memory_save(&self.safe.file, e.memory().as_bytes()) {
            self.note(&format!("Schlüssel nicht gespeichert: {e}"))
        }
    }
    fn show(&mut self, id: u32, uid: i64, name: String, to: i64, at: Option<u64>, what: Payload) {
        if !self.safe.seen.insert(id) {
            return;
        }
        let own = self.v.people.get(&self.v.me).map_or(0, |p| p.uid);
        // The other side of a private conversation, 0 for the room.
        let (kind, side, name) = match (to, uid == own) {
            (0, _) => (Kind::Room, uid, name),
            (_, false) => (Kind::PrivateFrom, uid, name),
            (_, true) => {
                let p = self.v.people.values().find(|p| p.uid == to);
                (
                    Kind::PrivateTo,
                    to,
                    p.map_or_else(|| "?".into(), |p| p.name.clone()),
                )
            }
        };
        let fits = |m: &Message| match kind {
            Kind::Room => m.kind == Kind::Room,
            _ => m.uid == side && matches!(m.kind, Kind::PrivateFrom | Kind::PrivateTo),
        };
        let (text, file) = match what {
            Payload::Text { text } => {
                if uid == own {
                    match at {
                        None => self.v.outbox.arrived(to, &text),
                        Some(_) => self.v.outbox.in_history(self.v.room, &text),
                    }
                    if at.is_none() && self.profile.previews {
                        if let Some(url) = web::first_link(&text) {
                            self.send([&[26][..], &id.to_be_bytes(), url.as_bytes()].concat())
                        }
                    }
                }
                (text, None)
            }
            Payload::File { file } => {
                let token = hex::decode(&file.token).ok();
                let key = match file.key {
                    None => None,
                    Some(k) => match hex::decode(k).map(|k| media::key(&k)) {
                        Ok(Ok(k)) => Some(k),
                        _ => return,
                    },
                };
                let Some(token) = token.and_then(|t| t.try_into().ok()) else {
                    return;
                };
                let f = Shared {
                    token,
                    name: files::clean_name(&file.name),
                    size: file.size,
                    key,
                };
                (String::new(), Some(f))
            }
            Payload::React { id, emoji } => {
                if let Some(m) = self.v.find(id).filter(|m| fits(m)) {
                    toggle(&mut m.reactions, &emoji, uid)
                }
                return;
            }
            Payload::Card { id, card } => {
                // Only the author of the link, and only for this link.
                let author = |m: &Message| match m.kind {
                    Kind::PrivateTo => uid == own,
                    _ => m.uid == uid,
                };
                if let Some(m) = self.v.find(id).filter(|m| fits(m) && author(m)) {
                    if web::first_link(&m.text).as_deref() == Some(&*card.url) {
                        m.card = Some(web::Card {
                            url: card.url,
                            site: card.site,
                            title: card.title,
                            picture: card.picture.map(|p| web::Picture {
                                token: p.token,
                                size: p.size,
                            }),
                            video: card.video,
                        })
                    }
                }
                return;
            }
            _ => return,
        };
        self.v.place(Message {
            kind,
            uid: side,
            name,
            text,
            time: super::session::clock(at.map(|t| t as i64)),
            file,
            id,
            card: None,
            reactions: vec![],
            open: false,
        });
        self.v.tidy_downloads()
    }
    /// The server rolled. It knows the result, so this one is not sealed.
    pub fn rolled(&mut self, d: &[u8]) {
        let id = u32::from_be_bytes(d[2..6].try_into().unwrap());
        if !self.safe.seen.insert(id) {
            return;
        }
        let text = String::from_utf8_lossy(&d[6..]).into_owned();
        if dice::read(&text).is_none() {
            return;
        }
        let own = d[0] == self.v.me;
        let (kind, who) = match (d[1], own) {
            (0, _) => (Kind::Room, d[0]),
            (to, true) => (Kind::PrivateTo, to),
            _ => (Kind::PrivateFrom, d[0]),
        };
        let person = self.v.people.get(&who);
        let uid = person.map_or(0, |p| p.uid);
        let name = person.map_or_else(|| "?".into(), |p| p.name.clone());
        if own {
            self.v
                .outbox
                .arrived(if d[1] == 0 { 0 } else { uid }, &text)
        }
        self.v.place(Message {
            kind,
            uid,
            name,
            text,
            time: super::session::clock(None),
            file: None,
            id,
            card: None,
            reactions: vec![],
            open: false,
        })
    }
    /// Seals it as soon as the keys are there.
    pub fn say(&mut self, to: Destination, what: Payload) {
        self.safe.waiting.push_back((Instant::now(), to, what));
        self.flush()
    }
    /// Text to somebody. Dice go to the server, which throws them.
    pub fn write(&mut self, to: Destination, text: &str) {
        self.v.outbox.add(self.v.room, to.uid(), text);
        if dice::roll(text).is_some() {
            let m = [&[42, to.slot()][..], text.as_bytes()].concat();
            self.send(to.wrap(&self.v, m))
        } else {
            self.say(to, Payload::Text { text: text.into() })
        }
    }
    fn flush(&mut self) {
        for (since, to, what) in std::mem::take(&mut self.safe.waiting) {
            let valid = to.valid(&self.v);
            let person = (to.slot() != 0).then(|| (to.slot(), to.uid()));
            let sealed = match &mut self.safe.engine {
                Some(e) if valid => e.say(what.clone(), person, millis()).ok(),
                _ => None,
            };
            if let Some(m) = sealed {
                self.send(to.wrap(&self.v, m));
                continue;
            }
            if valid && since.elapsed() < PATIENCE {
                self.safe.waiting.push_back((since, to, what));
                continue;
            }
            match what {
                Payload::Text { text } => {
                    self.v.outbox.fail(to.uid(), &text);
                    self.note("Nicht gesendet: Es fehlen noch Schlüssel.")
                }
                Payload::File { file } => self.unsent(&file.name),
                _ => (),
            }
        }
    }
    pub fn react(&mut self, id: u32, emoji: String) {
        let Some(m) = self.v.find(id) else { return };
        let (kind, uid) = (m.kind, m.uid);
        let to = match kind {
            Kind::Room => Some(0),
            Kind::System => None,
            _ => self.v.slot_of(uid),
        };
        if let Some(to) = to {
            self.say(self.v.destination(to), Payload::React { id, emoji })
        }
    }
    /// The server looked at the link that was shown to it.
    pub fn found(&mut self, id: u32, card: web::Card) {
        let own = self.v.people.get(&self.v.me).map(|p| p.uid);
        let Some(m) = self.v.find(id) else { return };
        let to = match m.kind {
            Kind::Room if Some(m.uid) == own => Some(0),
            Kind::PrivateTo => Some(m.uid),
            _ => None,
        };
        let to = match to {
            Some(0) => Some(0),
            Some(uid) => self.v.slot_of(uid),
            None => None,
        };
        let card = Card {
            url: card.url,
            title: card.title,
            site: card.site,
            picture: card.picture.map(|p| wyrmchime_e2e::Picture {
                token: p.token,
                size: p.size,
            }),
            video: card.video,
        };
        if let Some(to) = to {
            self.say(self.v.destination(to), Payload::Card { id, card })
        }
    }
    /// An own file lies on the server. Now the others learn how to open it.
    pub fn delivered(&mut self, token: Token, size: u64, name: String) {
        let at = self.safe.parcels.iter().position(|p| p.0 == token);
        let (to, file) = match at.map(|i| self.safe.parcels.remove(i).1) {
            Some(p) => (
                p.to,
                FileRef {
                    token: hex::encode(token),
                    name: p.name,
                    size: p.size,
                    key: Some(hex::encode(&p.key[..])),
                },
            ),
            // A GIF, which the server fetched.
            None => {
                let Some(to) = self.safe.gifs.pop_front() else {
                    return;
                };
                (
                    to,
                    FileRef {
                        token: hex::encode(token),
                        name,
                        size,
                        key: None,
                    },
                )
            }
        };
        if to.valid(&self.v) {
            self.say(to, Payload::File { file })
        } else {
            self.unsent(&file.name)
        }
    }
    // ---- Voice and pictures
    pub fn seal_voice(&mut self, sequence: [u8; 2], data: &[u8]) -> Option<Vec<u8>> {
        let to = self.v.whisper;
        let room = self.v.room | if to != 0 { WHISPER } else { 0 };
        let about = [room, sequence[0], sequence[1]];
        let sealer = match to {
            0 => &self.safe.engine.as_ref()?.voice,
            _ => self.safe.whisper.as_ref()?,
        };
        let sealed = sealer.seal(&about, data)?;
        let mut m = vec![2, room];
        if to != 0 {
            m.push(to)
        }
        m.extend(sequence);
        m.extend(sealed);
        Some(m)
    }
    /// From, room, sequence, sealed sound.
    pub fn open_voice(&mut self, d: &[u8]) -> Option<Vec<u8>> {
        let uid = self.v.people.get(&d[0])?.uid;
        let e = self.safe.engine.as_mut()?;
        let r = if d[1] & WHISPER != 0 {
            e.open_whisper(uid, &d[1..4], &d[4..])
        } else {
            e.open(uid, VOICE, &d[1..4], &d[4..])
        };
        r.ok()
    }
    /// From, room, medium, key frame, sequence, sealed picture.
    pub fn open_picture(&mut self, d: &[u8]) -> Option<Vec<u8>> {
        let uid = self.v.people.get(&d[0])?.uid;
        let e = self.safe.engine.as_mut()?;
        e.open(uid, d[2], &d[1..6], &d[6..]).ok()
    }
    pub fn picture_sealer(&self, media: u8) -> Option<Sealer> {
        let all = &self.safe.engine.as_ref()?.pictures;
        all.get(media as usize).cloned()
    }
    /// False if there are no keys for this person. The voice must not reach
    /// everybody then.
    pub fn begin_whisper(&mut self, slot: u8) -> bool {
        let uid = self.v.people.get(&slot).map(|p| p.uid);
        let sealer = uid.and_then(|uid| {
            let e = self.safe.engine.as_mut()?;
            e.whisper(slot, uid, millis()).ok()
        });
        self.safe.whisper = sealer;
        if self.safe.whisper.is_none() {
            self.note("Flüstern geht noch nicht: Es fehlen Schlüssel.")
        }
        self.news();
        self.safe.whisper.is_some()
    }
    // ---- Transcript
    /// With the consent the server gets the key of the own voice, else never.
    pub fn agree(&mut self, on: bool) {
        if self.safe.agreed && !on {
            self.send(vec![23, 0])
        }
        self.safe.agreed = on;
        self.safe.handed = None;
    }
    fn hand_over(&mut self) {
        if !self.safe.agreed || self.v.transcript != 1 {
            return;
        }
        let key = self.safe.engine.as_ref().and_then(|e| e.voice_key());
        if let Some((epoch, key)) = key.filter(|k| Some(k.0) != self.safe.handed) {
            self.safe.handed = Some(epoch);
            self.send([&[23, 1, epoch][..], &key[..]].concat())
        }
    }
    pub fn check(&mut self, uid: i64, good: bool) {
        if let Some(e) = &mut self.safe.engine {
            let _ = e.check(uid, good);
        }
        self.news()
    }
    pub fn look_up(&mut self, uid: i64) {
        let e = self.safe.engine.as_ref();
        self.v.number = e.and_then(|e| e.number(uid)).map(|n| (uid, n))
    }
    pub fn turn_keys(&mut self) {
        let Some(e) = &mut self.safe.engine else {
            return;
        };
        if let Err(e) = e.tick(millis()) {
            eprintln!("Wyrmchime · Schlüssel: {e:#}")
        }
        self.news();
        if std::mem::take(&mut self.safe.changed) {
            if let Some(e) = &self.safe.engine {
                self.v.who = e.who().into_iter().map(|w| (w.uid, w)).collect()
            }
        }
        self.hand_over();
        self.flush()
    }
}
fn toggle(all: &mut Vec<(String, Vec<i64>)>, emoji: &str, uid: i64) {
    let count = all.len();
    match all.iter_mut().find(|r| r.0 == emoji) {
        Some((_, who)) => match who.iter().position(|u| *u == uid) {
            Some(i) => {
                who.remove(i);
            }
            None => who.push(uid),
        },
        // Enough for a message.
        None if count < 12 => all.push((emoji.into(), vec![uid])),
        None => (),
    }
    all.retain(|r| !r.1.is_empty())
}
/// A new secret for one file.
pub fn file_key() -> Result<Key> {
    let mut k = [0; 32];
    getrandom::getrandom(&mut k).ok().context("RNG")?;
    media::key(&k)
}
#[test]
fn a_reaction_again_takes_it_back() {
    let mut all = vec![];
    toggle(&mut all, "👍", 1);
    toggle(&mut all, "👍", 2);
    toggle(&mut all, "🐉", 1);
    toggle(&mut all, "👍", 1);
    assert_eq!(all, [("👍".into(), vec![2]), ("🐉".into(), vec![1])]);
    toggle(&mut all, "👍", 2);
    assert_eq!(all.len(), 1);
    for i in 0..20u32 {
        let e = char::from_u32(0x1f600 + i).unwrap().to_string();
        toggle(&mut all, &e, 1)
    }
    assert_eq!(all.len(), 12);
}
