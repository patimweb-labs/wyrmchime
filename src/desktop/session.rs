use anyhow::Result;
use crossbeam_channel::{Receiver, Sender};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use wyrmchime::{
    audio::Source,
    audio::{self, deck::Deck, Devices, Engine, Settings},
    keys::Keys,
    net::{
        files::{self, Job, Token, Transfer},
        Network,
    },
    screen::Capture,
    server::{Person, Room, CAM, CAMERA, LOBBY, MUTE, RECEIVES, SCREEN, WHISPER},
    video::{
        self,
        camera::Camera,
        publish::Publisher,
        viewer::{Pictures, Viewer},
        Live, Slot,
    },
    web::{Card, Gif},
};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    #[serde(deserialize_with = "super::profiles::readable")]
    pub favorites: Vec<super::profiles::Favorite>,
    pub name: String,
    pub server: String,
    pub file: String,
    pub settings: Settings,
    /// Show effects that others start.
    pub effects: bool,
    pub video: video::Settings,
    /// Two letters, or empty for the language of the system.
    pub lang: String,
    /// One of `theme::ALL`, empty for the first.
    pub theme: String,
    /// Look for new versions now and then.
    pub updates: bool,
    /// Who speaks, above the game: 0 off, 1 left, 2 right.
    pub overlay: usize,
    /// Tell about messages while another window is active.
    pub notify: bool,
    /// Show links of the own messages to the server, which fetches a preview.
    pub previews: bool,
    /// Always the pointer of the system.
    pub plain_pointer: bool,
    /// Closing the window leaves the app running.
    pub tray: bool,
    /// It was said once where the app has gone.
    pub tray_known: bool,
}
impl Default for Profile {
    fn default() -> Self {
        Self {
            favorites: vec![],
            name: std::env::var("USER")
                .or_else(|_| std::env::var("USERNAME"))
                .unwrap_or_default(),
            server: "127.0.0.1:7443".into(),
            file: "einladung.wc".into(),
            settings: Settings::default(),
            effects: true,
            video: video::Settings::default(),
            lang: String::new(),
            theme: String::new(),
            updates: true,
            overlay: 0,
            notify: true,
            previews: false,
            plain_pointer: false,
            tray: true,
            tray_known: false,
        }
    }
}
impl Profile {
    fn path() -> std::path::PathBuf {
        wyrmchime::profile_dir().join("settings.json")
    }
    pub fn load() -> Self {
        std::fs::read(Self::path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) -> Result<()> {
        let f = Self::path();
        std::fs::create_dir_all(f.parent().unwrap())?;
        // Replace in one step, so a crash cannot leave half a file behind.
        let tmp = f.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(tmp, f)?;
        Ok(())
    }
}
/// How long to try again after the connection broke.
const PATIENCE: Duration = Duration::from_secs(600);
/// Who a line comes from. Never derived from the freely chosen name.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Room,
    PrivateFrom,
    PrivateTo,
    System,
}
#[derive(Clone)]
pub struct Message {
    pub kind: Kind,
    pub uid: i64,
    pub name: String,
    pub text: String,
    pub time: String,
    pub file: Option<Shared>,
    /// Number on the server, 0 for notices.
    pub id: u32,
    pub card: Option<Card>,
    pub reactions: Vec<(String, Vec<i64>)>,
    /// From before messages were sealed: the server could read it.
    pub open: bool,
}
impl Message {
    /// Empty for today.
    pub fn day(&self) -> &str {
        self.time.split_once(' ').map_or("", |t| t.0)
    }
}
/// A file someone sent. It stays on the server for a day.
#[derive(Clone)]
pub struct Shared {
    pub token: Token,
    pub name: String,
    pub size: u64,
    /// Opens it. GIFs come from the server and have none.
    pub key: Option<wyrmchime_e2e::media::Key>,
}
impl Shared {
    /// Small pictures appear right in the chat.
    pub fn picture(&self) -> bool {
        self.size <= 10_000_000 && self.ends(&[".png", ".jpg", ".jpeg", ".gif", ".webp"])
    }
    /// Videos of a kind the built-in player may know.
    pub fn video(&self) -> bool {
        self.size <= 300_000_000 && self.ends(&[".mp4", ".m4v", ".mov"])
    }
    fn ends(&self, with: &[&str]) -> bool {
        let name = self.name.to_lowercase();
        with.iter().any(|e| name.ends_with(e))
    }
}
/// One passage of the transcript.
#[derive(Clone)]
pub struct Line {
    pub uid: i64,
    pub name: String,
    pub start: u64,
    pub text: String,
}
#[derive(Default, Clone)]
pub struct View {
    pub generation: u64,
    pub scoped: bool,
    /// Own messages the server has not returned yet.
    pub outbox: super::unsent::Outbox,
    pub ready: bool,
    /// The keys of the room are there.
    pub sealed: bool,
    /// Older messages this device has no key for.
    pub locked: usize,
    /// What is known about the devices of the others.
    pub who: BTreeMap<i64, wyrmchime_e2e::Who>,
    /// The safety number somebody asked for.
    pub number: Option<(i64, String)>,
    pub connecting: bool,
    /// The connection broke and is being made again.
    pub lost: bool,
    pub error: String,
    pub audio_error: String,
    pub devices: Devices,
    pub room: u8,
    pub rooms: BTreeMap<u8, Room>,
    pub people: BTreeMap<u8, Person>,
    pub me: u8,
    pub muted: bool,
    pub deaf: bool,
    pub away: bool,
    pub testing: bool,
    pub reading: super::profiles::Reading,
    /// The push-to-talk key or button is held.
    pub talking: bool,
    /// Keys are visible while another window is active.
    pub everywhere: bool,
    /// Number of the recording and its key, none after Escape.
    pub recorded: (u32, Option<u16>),
    pub speaking: HashMap<u8, Instant>,
    /// Who whispers to me, and to whom I whisper (0 for nobody).
    pub whispers: HashMap<u8, Instant>,
    pub whisper: u8,
    pub gains: HashMap<u8, f32>,
    pub level: f32,
    pub played: f32,
    pub rtt: u8,
    pub loss: u8,
    pub rate: i32,
    pub chat: VecDeque<Message>,
    /// Counts server notices, so the window shows each one once.
    pub notices: u32,
    pub source: u8,
    pub watching: bool,
    pub viewers: u8,
    pub cameras: Vec<String>,
    /// The own camera is on for the others.
    pub camera: bool,
    pub camera_error: String,
    /// Sent video in bits per second.
    pub video_rate: u32,
    /// 0 off, 1 running, 2 loading, 3 not offered by the server.
    pub transcript: u8,
    pub lines: Vec<Line>,
    /// The file on its way, and how many wait behind it.
    pub upload: Option<(String, Arc<Transfer>, usize)>,
    pub downloads: BTreeMap<Token, Arc<Transfer>>,
    /// Pictures for the chat, loaded into memory.
    pub previews: BTreeMap<Token, Arc<Transfer>>,
    /// Invitation links, for admins, and the one just made.
    pub links: Vec<wyrmchime::net::identity::Invite>,
    pub link: String,
    /// What people with rights did, for admins.
    pub log: Vec<wyrmchime::net::identity::Deed>,
    /// A packed backup that waits to be saved.
    pub backup: Option<(Token, u64)>,
    /// Counts answers to the wish for a backup.
    pub packed: u32,
    /// The server can search GIFs.
    pub giphy: bool,
    /// Result of the last search.
    pub gifs: Option<Vec<Gif>>,
    /// Start, sender, kind and emoji.
    pub effects: Vec<(Instant, u8, u8, String)>,
}
impl View {
    pub(super) fn post(&mut self, kind: Kind, from: u8, text: String) {
        if self.chat.len() >= 160 {
            self.chat.pop_front();
        }
        if kind == Kind::System {
            self.notices = self.notices.wrapping_add(1);
        }
        let person = self.people.get(&from);
        self.chat.push_back(Message {
            kind,
            uid: person.map_or(0, |p| p.uid),
            name: person.map_or_else(|| "?".into(), |p| p.name.clone()),
            text,
            time: clock(None),
            file: None,
            id: 0,
            card: None,
            reactions: vec![],
            open: false,
        });
    }
    /// What was written before, or while the connection was lost.
    fn history(&mut self, all: Vec<wyrmchime::net::identity::Written>) {
        let newest = self.chat.iter().map(|m| m.id).max().unwrap_or(0);
        let own = self.people.get(&self.me).map(|p| p.uid);
        for (id, uid, name, at, text) in all {
            if id <= newest {
                continue;
            }
            if Some(uid) == own {
                self.outbox.in_history(self.room, &text)
            }
            // Dice were never a secret.
            let open = wyrmchime::dice::read(&text).is_none();
            self.place(Message {
                kind: Kind::Room,
                uid,
                name,
                text,
                time: clock(Some(at)),
                file: None,
                id,
                card: None,
                reactions: vec![],
                open,
            });
        }
    }
    /// Puts it where it belongs: older ones may be opened later.
    pub(super) fn place(&mut self, m: Message) {
        if self.chat.iter().any(|c| c.id == m.id) {
            return;
        }
        let after = self.chat.iter().rposition(|c| c.id != 0 && c.id < m.id);
        let newer = self.chat.iter().any(|c| c.id > m.id);
        match after {
            _ if !newer => self.chat.push_back(m),
            Some(i) => self.chat.insert(i + 1, m),
            None => self.chat.push_front(m),
        }
        if self.chat.len() > 160 {
            self.chat.pop_front();
        }
    }
    pub(super) fn find(&mut self, id: u32) -> Option<&mut Message> {
        self.chat.iter_mut().rev().find(|m| m.id == id && id != 0)
    }
    pub(super) fn slot_of(&self, uid: i64) -> Option<u8> {
        self.people.iter().find(|p| p.1.uid == uid).map(|p| *p.0)
    }
    /// Forgets downloads whose message has scrolled away.
    pub(super) fn tidy_downloads(&mut self) {
        let chat = &self.chat;
        let shown = |t: &Token| {
            chat.iter()
                .any(|m| m.file.as_ref().is_some_and(|f| f.token == *t))
        };
        self.downloads.retain(|t, _| shown(t));
    }
    pub fn display(&self, id: u8) -> String {
        self.people
            .get(&id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "?".into())
    }
}
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Destination {
    generation: u64,
    room: u8,
    slot: u8,
    uid: i64,
}
impl View {
    /// A broken connection leads back to the same room, so a message for that
    /// room may wait. One for a person may not: the slot can belong to
    /// somebody else afterwards.
    pub fn keeps_draft(&self, next: &View, dm: u8) -> bool {
        dm == 0 && next.lost && self.room == next.room
    }
    pub fn destination(&self, slot: u8) -> Destination {
        Destination {
            generation: self.generation,
            room: self.room,
            slot,
            uid: if slot == 0 {
                0
            } else {
                self.people.get(&slot).map_or(-1, |p| p.uid)
            },
        }
    }
}
impl Destination {
    pub(super) fn slot(self) -> u8 {
        self.slot
    }
    pub(super) fn uid(self) -> i64 {
        self.uid
    }
    pub(super) fn valid(self, v: &View) -> bool {
        v.ready && !v.lost && self.uid >= 0 && self == v.destination(self.slot)
    }
    pub(super) fn wrap(self, v: &View, message: Vec<u8>) -> Vec<u8> {
        if !v.scoped {
            return message;
        }
        let mut out = vec![40, self.room];
        out.extend(self.uid.to_be_bytes());
        out.extend(message);
        out
    }
}
pub enum Action {
    Chat(Destination, Vec<u8>),
    /// A message that did not arrive, once more or not at all.
    Resend(u64),
    Discard(u64),
    Connect(Box<Profile>),
    /// Out of the call, but still connected.
    HangUp,
    Leave,
    Send(Vec<u8>),
    /// Files for the room (0) or one person.
    Files(Vec<PathBuf>, Destination),
    ForgetGifs,
    /// Load something small into memory, and forget it again.
    Load(Token, u64),
    Drop(Token),
    /// Sound of a video.
    Sound(Option<Arc<dyn Source>>),
    /// Save a file here.
    Save(Shared, PathBuf),
    Mute,
    Deaf,
    Away,
    Hold(bool),
    /// Whether to tell about new messages: not while the window is active.
    Tell(bool),
    Previews(bool),
    /// The same emoji again takes it back.
    React(u32, String),
    /// Let the server hear the own voice for the transcript.
    Agree(bool),
    /// Calculate the safety number, and say whether it was compared.
    Number(i64),
    Check(i64, bool),
    /// Wait for the next key. 0 stops waiting.
    Record(u32),
    Apply(Settings),
    RetryAudio,
    Refresh,
    Test(bool),
    Measure(u64, Settings),
    Tone,
    Gain(u8, f32),
    /// Only this person hears me, 0 for everybody again.
    Whisper(u8),
    Share(bool),
    Camera(bool),
    /// Own picture in the settings, visible to nobody else.
    Preview(bool),
    Video(video::Settings),
    Watch(bool),
    Stop,
}
pub struct Session {
    pub tx: Sender<Action>,
    pub view: Arc<Mutex<View>>,
    /// What the others send.
    pub pictures: Pictures,
    /// What the own camera sees, effects included.
    pub mirror: Arc<Slot>,
    pub deck: Arc<Deck>,
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.tx.send(Action::Stop);
    }
}
impl Session {
    pub fn start(profile: Profile) -> Self {
        let (tx, rx) = crossbeam_channel::unbounded();
        let view = Arc::new(Mutex::new(View {
            muted: true,
            ..Default::default()
        }));
        let output = view.clone();
        let viewer = Viewer::default();
        let pictures = viewer.pictures.clone();
        let mirror = Arc::new(Slot::default());
        let slot = mirror.clone();
        let deck = Arc::<Deck>::default();
        let sounds = deck.clone();
        std::thread::Builder::new()
            .name("voice".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || worker(rx, output, profile, viewer, slot, sounds))
            .unwrap();
        Self {
            tx,
            view,
            pictures,
            mirror,
            deck,
        }
    }
    pub fn act(&self, a: Action) {
        let _ = self.tx.send(a);
    }
}
pub(super) struct Call {
    pub(super) safe: super::sealed::Safe,
    net: Option<Network>,
    engine: Option<Engine>,
    cap: Option<Capture>,
    /// Files that wait, the one the server was asked about, and its number.
    sound: Option<Arc<dyn Source>>,
    files: VecDeque<(PathBuf, Destination)>,
    offered: Option<(PathBuf, String, u64, Instant, Destination)>,
    number: u8,
    camera: Option<Camera>,
    /// Pictures of the camera and of the screen, shared with their threads.
    face: Arc<Slot>,
    screen: Arc<Slot>,
    live: Live,
    send_cam: Option<Publisher>,
    send_screen: Option<Publisher>,
    viewer: Viewer,
    preview: bool,
    /// Camera switched on here, but not yet confirmed by the server.
    asked: Option<Instant>,
    retry: Instant,
    pub(super) v: View,
    pub(super) profile: Profile,
    held: bool,
    keys: Keys,
    /// The key is down, and when that was last checked.
    pressed: bool,
    checked: Instant,
    recording: u32,
    sequence: u16,
    requested: bool,
    back: Option<Back>,
    deck: Arc<Deck>,
    tell: bool,
    told: Option<Instant>,
}
/// The way back after the connection broke.
struct Back {
    since: Instant,
    next: Instant,
    tries: u32,
    muted: bool,
}
impl Call {
    pub(super) fn send(&self, d: Vec<u8>) {
        if let Some(n) = &self.net {
            n.send(1, d)
        }
    }
    fn state(&self) {
        if self.v.ready {
            self.send(vec![
                16,
                self.v.muted as u8 | ((self.v.deaf as u8) << 1) | ((self.v.away as u8) << 2),
            ])
        }
    }
    fn stop_camera(&mut self) {
        self.v.camera = false;
        self.asked = None;
        self.send_cam = None;
    }
    fn others(&self) -> impl Iterator<Item = (&u8, &Person)> {
        self.v.people.iter().filter(|(id, _)| **id != self.v.me)
    }
    /// Starts and stops capture and senders to match what is wanted now.
    fn video(&mut self) {
        let overlay = self.cap.is_some() && self.profile.video.overlay.on;
        let needed = self.v.camera || self.preview || overlay;
        if let Some(Ok(e)) = self.camera.as_ref().map(|c| c.failed.try_recv()) {
            self.camera = None;
            self.v.camera_error = e.clone();
            if self.v.camera {
                self.stop_camera();
                self.send(vec![20, 0]);
            }
            if self.preview {
                self.preview = false;
            } else {
                self.v.post(Kind::System, 0, format!("Kamera: {e}"));
            }
            self.profile.video.overlay.on = false;
            self.live.lock().unwrap().overlay.on = false;
            return;
        }
        if !needed {
            self.camera = None;
        } else if self.camera.is_none() {
            self.v.camera_error.clear();
            self.camera = Some(Camera::start(self.live.clone(), self.face.clone()));
        }
        let Some(out) = self.net.as_ref().and_then(|n| n.media(1)) else {
            return;
        };
        let sealers = [SCREEN, CAM].map(|m| self.picture_sealer(m).unwrap_or_default());
        let start = |media, slot: &Arc<Slot>| {
            let (slot, face, live) = (slot.clone(), self.face.clone(), self.live.clone());
            let sealer = sealers[media as usize].clone();
            Publisher::start(media, self.v.room, slot, face, live, out.clone(), sealer)
        };
        let confirmed = self
            .v
            .people
            .get(&self.v.me)
            .is_some_and(|p| p.state & CAMERA != 0);
        if self.v.camera && confirmed {
            if self.send_cam.is_none() {
                self.send_cam = Some(start(CAM, &self.face));
            }
        } else {
            self.send_cam = None;
        }
        if self.cap.is_none() {
            self.send_screen = None;
        } else if self.send_screen.is_none() {
            self.send_screen = Some(start(SCREEN, &self.screen));
        }
        // Nothing is encoded unless somebody wants to see it.
        let seen = self.others().any(|(_, p)| p.state & RECEIVES != 0);
        let mut rate = 0;
        for (p, on) in [
            (&self.send_cam, seen),
            (&self.send_screen, self.v.viewers > 0),
        ] {
            if let Some(p) = p {
                p.wanted(on);
                rate += p.bps();
            }
        }
        self.v.video_rate = rate;
        if self
            .asked
            .is_some_and(|t| t.elapsed() > Duration::from_secs(4))
        {
            self.stop_camera();
        }
        // Ask again for pictures that never came.
        if self.retry.elapsed() > Duration::from_millis(1500) {
            self.retry = Instant::now();
            let have = self.viewer.pictures.lock().unwrap();
            let missing: Vec<_> = self
                .others()
                .filter(|(_, p)| self.profile.video.receive && p.state & CAMERA != 0)
                .map(|(id, _)| (*id, CAM))
                .chain(self.v.watching.then_some((self.v.source, SCREEN)))
                .filter(|s| !have.contains_key(s))
                .collect();
            drop(have);
            for (id, media) in missing {
                self.send(vec![19, id, media])
            }
        }
        for (id, media) in self.viewer.lost.try_iter() {
            self.send(vec![19, id, media])
        }
    }
    pub(super) fn unsent(&mut self, name: &str) {
        self.v
            .post(Kind::System, 0, format!("Datei nicht gesendet: {name}"))
    }
    /// One file after the other: ask the server, then send.
    fn send_files(&mut self) {
        if let Some((name, t, _)) = &self.v.upload {
            if t.running() {
                let waiting = self.files.len();
                if let Some(u) = &mut self.v.upload {
                    u.2 = waiting
                }
                return;
            }
            let (name, bad) = (
                name.clone(),
                !t.finished() && !t.cancel.load(std::sync::atomic::Ordering::Relaxed),
            );
            self.v.upload = None;
            if bad {
                self.unsent(&name)
            }
        }
        if let Some((_, name, _, at, _)) = &self.offered {
            if at.elapsed() < Duration::from_secs(10) {
                return;
            }
            let name = name.clone();
            self.offered = None;
            self.unsent(&name)
        }
        let Some((path, to)) = self.files.pop_front() else {
            return;
        };
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let name = files::clean_name(&name);
        let size = std::fs::metadata(&path)
            .ok()
            .filter(|m| m.is_file() && m.len() > 0);
        let Some(size) = size.map(|m| m.len()) else {
            self.unsent(&name);
            return;
        };
        self.number = self.number.wrapping_add(1);
        if !to.valid(&self.v) {
            self.unsent(&name);
            return;
        }
        // The server learns how long it is, but not what and for whom.
        let mut m = vec![24, self.number];
        m.extend(wyrmchime_e2e::media::sealed_size(size).to_be_bytes());
        self.send(m);
        self.offered = Some((path, name, size, Instant::now(), to));
    }
    /// Pending actions belong to one room and connection only.
    fn invalidate_room(&mut self) {
        self.v.generation = self.v.generation.wrapping_add(1);
        self.files.clear();
        self.offered = None;
        if let Some((_, upload, _)) = self.v.upload.take() {
            upload
                .cancel
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
    /// Keep room and chat visible while reconnecting.
    fn lose(&mut self) {
        self.invalidate_room();
        self.v.outbox.lost();
        self.v.scoped = false;
        self.v.gains.clear();
        self.v.whispers.clear();
        // Without the person, a whisper would reach everybody.
        let muted = self.v.muted || self.v.whisper != 0;
        self.v.whisper = 0;
        self.deck.clear();
        self.offered = None;
        self.v.upload = None;
        self.stop_camera();
        self.send_screen = None;
        self.viewer.clear();
        self.cap = None;
        self.net = None;
        self.engine = None;
        self.held = false;
        self.requested = false;
        self.safe = Default::default();
        self.v.sealed = false;
        self.v.lost = true;
        self.v.me = 0;
        self.v.people.clear();
        self.v.speaking.clear();
        self.v.source = 0;
        self.v.watching = false;
        self.v.level = 0.;
        self.v.testing = false;
        let now = Instant::now();
        let back = self.back.get_or_insert(Back {
            since: now,
            next: now,
            tries: 0,
            muted,
        });
        let wait = [1, 2, 4, 8, 15][back.tries.min(4) as usize];
        back.tries += 1;
        back.next = now + Duration::from_secs(wait);
    }
    fn come_back(&mut self) {
        if self.net.is_none() && self.back.as_ref().is_some_and(|b| Instant::now() >= b.next) {
            self.net = Some(Network::start(
                self.profile.server.clone(),
                self.profile.file.clone(),
                false,
            ));
        }
    }
    /// The voice must not suddenly reach everybody.
    fn end_whisper(&mut self) {
        if self.v.whisper != 0 {
            self.v.whisper = 0;
            self.v.muted = true;
            self.held = false;
            self.state();
        }
    }
    fn disconnect(&mut self) {
        self.invalidate_room();
        self.deck.clear();
        self.back = None;
        self.files.clear();
        self.offered = None;
        self.stop_camera();
        self.send_screen = None;
        self.viewer.clear();
        self.cap = None;
        self.net = None;
        self.engine = None;
        self.held = false;
        self.requested = false;
        self.safe = Default::default();
        self.v = View {
            generation: self.v.generation,
            muted: true,
            devices: self.v.devices.clone(),
            cameras: self.v.cameras.clone(),
            everywhere: self.v.everywhere,
            recorded: self.v.recorded,
            ..Default::default()
        };
    }
    fn open_audio(&mut self, sys: Option<&sdl2::AudioSubsystem>) {
        self.engine = None;
        match sys
            .ok_or_else(|| anyhow::anyhow!("Kein Audio-System"))
            .and_then(|s| Engine::new(s, self.profile.settings.clone()))
        {
            Ok(mut e) => {
                e.deck = self.deck.clone();
                e.gains = self.v.gains.clone();
                self.v.audio_error.clear();
                self.engine = Some(e);
            }
            Err(e) => {
                self.v.audio_error = e.to_string();
                self.v.muted = true;
                self.v.testing = false;
                self.state()
            }
        }
    }
    fn in_call(&self) -> bool {
        self.v.ready && !self.v.lost && self.v.room != LOBBY
    }
    /// Outside a call the microphone closes once nothing needs it any more.
    fn rest(&mut self) {
        if !self.in_call() && !self.v.testing && self.sound.is_none() {
            self.engine = None;
            self.v.level = 0.;
        }
    }
    fn keyboard(&mut self) {
        if self.checked.elapsed() < Duration::from_millis(8) {
            return;
        }
        self.checked = Instant::now();
        if self.recording != 0 {
            if let Some(key) = self.keys.recorded() {
                self.v.recorded = (self.recording, key);
                self.recording = 0;
            }
        }
        // Looks at the keyboard only when it matters.
        let s = &self.profile.settings;
        self.pressed = s.ptt
            && self.recording == 0
            && self.v.ready
            && self.v.room != LOBBY
            && !self.v.muted
            && self.keys.down(s.ptt_key);
        self.v.talking = self.held || self.pressed;
    }
    fn receive(&self) {
        let on = self.profile.video.receive;
        self.send(vec![21, on as u8]);
        if !on {
            for (id, _) in self.others() {
                self.viewer.forget((*id, CAM))
            }
        }
    }
    fn action(&mut self, a: Action, sys: Option<&sdl2::AudioSubsystem>) {
        use Action::*;
        match a {
            Connect(p) => {
                self.disconnect();
                self.profile = *p;
                *self.live.lock().unwrap() = self.profile.video.clone();
                self.v.connecting = true;
                self.net = Some(Network::start(
                    self.profile.server.clone(),
                    self.profile.file.clone(),
                    false,
                ));
            }
            HangUp => {
                let name = self.profile.name.as_bytes();
                self.send([&[3, LOBBY][..], name].concat())
            }
            Leave => self.disconnect(),
            Send(d) => {
                if d == [22, 1] {
                    // Whoever starts it agrees to it.
                    self.safe.starter = true
                }
                self.send(d)
            }
            Previews(b) => self.profile.previews = b,
            React(id, emoji) => self.react(id, emoji),
            Agree(b) => self.agree(b),
            Number(uid) => self.look_up(uid),
            Check(uid, good) => self.check(uid, good),
            Chat(to, msg) => {
                if to.valid(&self.v) {
                    let text = match msg.as_slice() {
                        [4, text @ ..] | [15, _, text @ ..] => std::str::from_utf8(text).ok(),
                        _ => None,
                    };
                    match (text.map(str::to_owned), msg.first()) {
                        (Some(text), _) => self.write(to, &text),
                        // The server fetches it and tells only this app.
                        (_, Some(31)) => {
                            self.safe.gifs.push_back(to);
                            self.send(msg)
                        }
                        _ => (),
                    }
                } else {
                    self.v.post(
                        Kind::System,
                        0,
                        "Empfänger geändert. Versand abgebrochen.".into(),
                    )
                }
            }
            Resend(id) => {
                let slot = self.v.outbox.all.iter().find(|p| p.id == id);
                if let Some(slot) = slot.and_then(|p| p.slot(&self.v)) {
                    if let Some(p) = self.v.outbox.take(id) {
                        self.action(Chat(self.v.destination(slot), p.message(slot)), sys)
                    }
                }
            }
            Discard(id) => {
                self.v.outbox.take(id);
            }
            Files(paths, to) => {
                if to.valid(&self.v) {
                    self.files.extend(paths.into_iter().map(|p| (p, to)))
                } else if !paths.is_empty() {
                    self.v.post(
                        Kind::System,
                        0,
                        "Empfänger geändert. Versand abgebrochen.".into(),
                    )
                }
            }
            ForgetGifs => self.v.gifs = None,
            Load(token, size) => {
                if self.v.previews.contains_key(&token) {
                    return;
                }
                let mut files = self.v.chat.iter().filter_map(|m| m.file.as_ref());
                let key = files.find(|f| f.token == token).and_then(|f| f.key.clone());
                let net = self.net.as_ref();
                if let Some(t) = net.and_then(|n| n.transfer(token, size, Job::Download(None, key)))
                {
                    self.v.previews.insert(token, t);
                }
            }
            Drop(token) => {
                if let Some(t) = self.v.previews.remove(&token) {
                    t.cancel.store(true, std::sync::atomic::Ordering::Relaxed)
                }
            }
            Sound(s) => {
                if s.is_some() && self.engine.is_none() {
                    self.open_audio(sys)
                }
                self.sound = s;
                self.rest();
            }
            Save(f, path) => {
                let job = Job::Download(Some(path), f.key.clone());
                if let Some(t) = self
                    .net
                    .as_ref()
                    .and_then(|n| n.transfer(f.token, f.size, job))
                {
                    self.v.downloads.insert(f.token, t);
                }
            }
            Mute if self.engine.is_none() && self.in_call() => self.action(RetryAudio, sys),
            Mute => {
                self.v.muted = !self.v.muted;
                self.held = false;
                self.state()
            }
            Deaf => {
                self.v.deaf = !self.v.deaf;
                self.state()
            }
            Away => {
                self.v.away = !self.v.away;
                self.state()
            }
            Hold(b) => self.held = b,
            Tell(b) => self.tell = b,
            Record(n) => {
                self.recording = n;
                if n != 0 {
                    self.keys.record()
                }
                self.v.everywhere = self.keys.global();
            }
            Apply(settings) => {
                self.profile.settings = settings;
                if self.in_call() {
                    self.open_audio(sys)
                }
                self.held = false;
                if let Some(e) = &mut self.engine {
                    e.gains = self.v.gains.clone()
                }
            }
            RetryAudio => {
                self.v.muted = true;
                self.held = false;
                self.state();
                if let Some(s) = sys {
                    self.v.devices = audio::devices(s)
                }
                if self.in_call() {
                    self.open_audio(sys)
                }
            }
            Refresh => {
                self.v.cameras = video::camera::devices();
                if let Some(s) = sys {
                    self.v.devices = audio::devices(s)
                }
            }
            Measure(id, settings) => {
                self.profile.settings = settings;
                self.v.reading = Default::default();
                self.v.reading.id = id;
                self.v.muted = true;
                self.state();
                self.open_audio(sys);
                self.v.testing = self.engine.is_some();
                if let Some(e) = &mut self.engine {
                    e.gains = self.v.gains.clone();
                    e.begin_measurement();
                }
            }
            Test(b) => {
                self.v.reading = Default::default();
                if b && self.engine.is_none() {
                    self.open_audio(sys)
                }
                self.v.testing = b && self.engine.is_some();
                self.rest();
                if b {
                    self.v.muted = true;
                    self.state()
                }
            }
            Tone => {
                if self.engine.is_none() {
                    self.open_audio(sys)
                }
                if let Some(e) = &mut self.engine {
                    e.tone()
                }
            }
            Gain(id, g) => {
                self.v.gains.insert(id, g);
                if let Some(e) = &mut self.engine {
                    e.gains.insert(id, g);
                }
            }
            Whisper(to) => {
                if to == 0 {
                    self.v.whisper = 0
                } else if to != self.v.me && self.v.people.contains_key(&to) {
                    // Quiet until it is certain that only this person hears it.
                    self.v.whisper = to;
                    if !self.begin_whisper(to) {
                        self.end_whisper()
                    }
                }
            }
            Share(b) => {
                self.requested = b;
                if !b {
                    self.cap = None;
                }
                self.send(vec![11, b as u8]);
            }
            Camera(b) => {
                if b == self.v.camera || b && !self.v.ready {
                    return;
                }
                self.stop_camera();
                if b {
                    self.v.camera = true;
                    self.asked = Some(Instant::now());
                }
                self.send(vec![20, b as u8]);
            }
            Preview(b) => {
                self.preview = b;
                self.v.camera_error.clear();
            }
            Video(new) => {
                let old = std::mem::replace(&mut self.profile.video, new.clone());
                if (&old.camera, old.hd) != (&new.camera, new.hd) {
                    // Opened again with the new choice.
                    self.camera = None;
                }
                if old.receive != new.receive {
                    self.receive()
                }
                *self.live.lock().unwrap() = new;
            }
            Watch(b) => {
                self.v.watching = b;
                self.viewer.forget((self.v.source, SCREEN));
                self.send(vec![14, b as u8]);
            }
            Stop => (),
        }
    }
    /// Shows the newest message on the desktop.
    fn tell(&mut self) {
        let Some(m) = self.v.chat.back() else { return };
        let own = self.v.people.get(&self.v.me).map(|p| p.uid);
        if !self.tell || m.kind == Kind::PrivateTo || Some(m.uid) == own {
            return;
        }
        // One at a time is enough in a lively room. Private ones always count.
        let wait = Duration::from_secs(4);
        if m.kind == Kind::Room && self.told.is_some_and(|t| t.elapsed() < wait) {
            return;
        }
        self.told = Some(Instant::now());
        let room = self.v.rooms.get(&self.v.room);
        let title = match (m.kind, room) {
            (Kind::Room, Some(r)) => format!("{} · {}", m.name, r.name),
            _ => m.name.clone(),
        };
        let roll = wyrmchime::dice::read(&m.text).map(|r| format!("{} = {}", r.what, r.total));
        let text = m.file.as_ref().map(|f| &f.name).or(roll.as_ref());
        let text = text.unwrap_or(&m.text);
        let mut short: String = text.chars().take(180).collect();
        if short.len() < text.len() {
            short.push('…')
        }
        notify(title, short)
    }
    fn handle(&mut self, msg: Vec<u8>, sys: Option<&sdl2::AudioSubsystem>) {
        let kind = msg[1];
        let before = self.v.chat.back().map(|m| m.id);
        self.take(msg, sys);
        let new = before != self.v.chat.back().map(|m| m.id);
        if matches!(kind, 4 | 15 | 42) && new {
            self.tell()
        }
    }
    fn take(&mut self, msg: Vec<u8>, sys: Option<&sdl2::AudioSubsystem>) {
        let d = &msg[2..];
        let text = |v: &[u8]| String::from_utf8_lossy(v).into_owned();
        match msg[1] {
            0 if (self.v.ready || self.back.is_some())
                && wyrmchime::net::passing(&text(d))
                && self
                    .back
                    .as_ref()
                    .is_none_or(|b| b.since.elapsed() < PATIENCE) =>
            {
                self.lose()
            }
            0 => {
                self.disconnect();
                self.v.error = if d.is_empty() {
                    "Die Verbindung wurde getrennt.".into()
                } else {
                    text(d)
                };
            }
            // Straight back to where it broke off.
            1 if self.back.is_some() => {
                let name = self.profile.name.as_bytes();
                self.send([&[3, self.v.room][..], name].concat())
            }
            1 => self.action(Action::HangUp, sys),
            2 if d.len() >= 5
                && self.v.room == d[1] & !WHISPER
                && self.v.people.contains_key(&d[0]) =>
            {
                let Some(sound) = self.open_voice(d) else {
                    return;
                };
                if d[1] & WHISPER != 0 {
                    self.v.whispers.insert(d[0], Instant::now());
                }
                self.v.speaking.insert(d[0], Instant::now());
                if let Some(e) = &mut self.engine {
                    let _ = e.receive(d[0], u16::from_be_bytes([d[2], d[3]]), &sound);
                }
            }
            3 if d.len() > 2 => {
                let Ok(person) = serde_json::from_slice::<Person>(&d[2..]) else {
                    return;
                };
                if self.v.me == 0 {
                    self.v.me = d[0];
                    self.v.ready = true;
                    self.v.connecting = false;
                    self.v.lost = false;
                    if let Some(back) = self.back.take() {
                        if self.v.room == d[1] && d[1] != LOBBY {
                            self.v.muted = back.muted;
                            self.open_audio(sys);
                            if let Some(e) = &mut self.engine {
                                e.gains = self.v.gains.clone()
                            }
                        }
                    }
                    self.state();
                    self.receive();
                    self.arm();
                }
                if d[0] == self.v.me && self.v.room != d[1] {
                    self.invalidate_room();
                    self.v.outbox.moved();
                    self.end_whisper();
                    self.deck.clear();
                    self.v.whispers.clear();
                    self.v.room = d[1];
                    self.v.people.clear();
                    self.v.speaking.clear();
                    self.v.gains.clear();
                    self.v.chat.clear();
                    self.v.lines.clear();
                    self.v.transcript = 3;
                    self.stop_camera();
                    self.send_screen = None;
                    self.viewer.clear();
                    self.v.source = 0;
                    self.v.watching = false;
                    self.cap = None;
                    self.requested = false;
                    if d[1] == LOBBY {
                        // The microphone is only open during a call.
                        self.engine = None;
                        self.v.audio_error.clear();
                        self.v.level = 0.;
                        self.v.testing = false;
                        self.v.muted = true;
                        self.held = false;
                        self.state();
                    } else if let Some(e) = &mut self.engine {
                        e.clear()
                    } else {
                        self.open_audio(sys)
                    }
                }
                if self.v.room == d[1] {
                    let on = person.state & CAMERA != 0;
                    if d[0] != self.v.me {
                        if !on {
                            self.viewer.forget((d[0], CAM))
                        }
                    } else if on {
                        self.asked = None;
                        if !self.v.camera {
                            // Never film on the server's word.
                            self.send(vec![20, 0]);
                        }
                    } else if self.v.camera && self.asked.is_none() {
                        self.stop_camera();
                    }
                    self.v.people.insert(d[0], person);
                    if d[0] == self.v.me {
                        self.settle()
                    } else {
                        self.gathered()
                    }
                }
            }
            kind @ (4 | 15 | 41 | 43 | 44) => self.sealed(kind, d),
            42 if d.len() > 6 => self.rolled(d),
            26 if d.len() > 4 => {
                if let Ok(card) = serde_json::from_slice(&d[4..]) {
                    self.found(u32::from_be_bytes(d[..4].try_into().unwrap()), card)
                }
            }
            28 if d.len() > 1 => {
                let e = &mut self.v.effects;
                e.retain(|e| e.0.elapsed() < Duration::from_secs(5));
                if e.len() < 40 {
                    e.push((Instant::now(), d[0], d[1], text(&d[2..])))
                }
            }
            29 => self.v.gifs = serde_json::from_slice(d).ok(),
            33 => {
                let link = text(d);
                self.v.link = if link.contains("://") {
                    link
                } else {
                    let host = self.profile.server.rsplit_once(':');
                    let host = host.map_or(self.profile.server.as_str(), |h| h.0);
                    format!("https://{host}/#{link}")
                };
            }
            36 => {
                self.v.packed += 1;
                self.v.backup = (d.len() == 24).then(|| {
                    let size = u64::from_be_bytes(d[16..].try_into().unwrap());
                    (d[..16].try_into().unwrap(), size)
                });
            }
            37 => {
                if let Ok(all) = serde_json::from_slice(d) {
                    self.v.log = all
                }
            }
            34 => {
                if let Ok(all) = serde_json::from_slice(d) {
                    self.v.links = all
                }
            }
            32 => {
                if let Ok(all) = serde_json::from_slice(d) {
                    self.v.history(all)
                }
            }
            40 => self.v.scoped = true,
            30 if d.len() == 1 => self.v.giphy = d[0] & 1 != 0,
            5 if !d.is_empty() => {
                if self.v.whisper == d[0] {
                    self.end_whisper();
                    let text = "Die Person ist weg. Dein Mikrofon ist aus.";
                    self.v.post(Kind::System, 0, text.into());
                }
                self.v.whispers.remove(&d[0]);
                self.v.people.remove(&d[0]);
                self.gathered();
                self.viewer.forget((d[0], CAM));
                self.v.gains.remove(&d[0]);
                self.v.speaking.remove(&d[0]);
                if let Some(e) = &mut self.engine {
                    e.forget(d[0]);
                }
            }
            8 => {
                self.v.post(Kind::System, 0, text(d));
                if self.back.is_some() && self.v.me == 0 && self.v.room != LOBBY {
                    // The old room is gone or closed.
                    self.v.room = 0;
                    self.action(Action::HangUp, sys)
                }
            }
            10 => {
                self.v.muted = true;
                self.held = false;
                self.state();
            }
            11 if d.len() == 2 => {
                if self.v.source != d[0] {
                    self.viewer.forget((self.v.source, SCREEN));
                    self.v.watching = false;
                }
                self.v.source = d[0];
                self.v.viewers = d[1];
                if d[0] == self.v.me && self.requested {
                    if self.cap.is_none() {
                        let motion = self.profile.video.motion;
                        self.cap = Some(Capture::start(self.screen.clone(), motion));
                    }
                } else {
                    self.cap = None;
                    if d[0] == self.v.me {
                        // Not asked for (any more): never record on the server's word.
                        self.send(vec![11, 0]);
                    } else if d[0] != 0 {
                        // Someone else was first. A later "it's you" needs a new click.
                        self.requested = false;
                    }
                }
            }
            12 if d.len() > 6 && self.v.room == d[1] => {
                let source = (d[0], d[2]);
                let wanted = match d[2] {
                    SCREEN => self.v.watching && self.v.source == d[0],
                    _ => {
                        self.profile.video.receive
                            && self
                                .v
                                .people
                                .get(&d[0])
                                .is_some_and(|p| p.state & CAMERA != 0)
                    }
                };
                if wanted {
                    let seq = u16::from_be_bytes([d[4], d[5]]);
                    if let Some(picture) = self.open_picture(d) {
                        self.viewer.push(source, d[3] & 1 != 0, seq, &picture)
                    }
                }
            }
            19 if d.len() == 2 => {
                let p = if d[0] == CAM {
                    &self.send_cam
                } else {
                    &self.send_screen
                };
                if let Some(p) = p {
                    p.key(d[1] != 0)
                }
            }
            22 if d.len() == 1 => {
                if d[0] == 1 && self.v.transcript != 1 {
                    self.v.lines.clear();
                }
                self.v.transcript = d[0];
                match d[0] {
                    1 if std::mem::take(&mut self.safe.starter) => self.agree(true),
                    1 => (),
                    _ => self.agree(false),
                }
            }
            23 => {
                if let Ok((uid, name, start, text)) = serde_json::from_slice(d) {
                    let line = Line {
                        uid,
                        name,
                        start,
                        text,
                    };
                    // Passages are finished in a different order than begun.
                    let at = self.v.lines.partition_point(|l| l.start <= line.start);
                    self.v.lines.insert(at, line);
                    if self.v.lines.len() > 5000 {
                        self.v.lines.remove(0);
                    }
                }
            }
            13 => {
                if let Ok(r) = serde_json::from_slice(d) {
                    self.v.rooms = r;
                }
            }
            24 if d.first() == Some(&self.number) => {
                let Some((path, name, size, _, to)) = self.offered.take() else {
                    return;
                };
                // Without a token the server has already said why not.
                if let Ok(token) = d[1..].try_into() {
                    let Ok(key) = super::sealed::file_key() else {
                        return self.unsent(&name);
                    };
                    let parcel = super::sealed::Parcel {
                        to,
                        name: name.clone(),
                        size,
                        key: key.clone(),
                    };
                    self.safe.parcels.push((token, parcel));
                    let net = self.net.as_ref();
                    self.v.upload = net
                        .and_then(|n| n.transfer(token, size, Job::Upload(path, key)))
                        .map(|t| (name, t, 0));
                }
            }
            25 if d.len() >= 24 => {
                let token = d[..16].try_into().unwrap();
                let size = u64::from_be_bytes(d[16..24].try_into().unwrap());
                self.delivered(token, size, files::clean_name(&text(&d[24..])))
            }
            255 if d.len() == 2 => {
                self.v.rtt = d[0];
                self.v.loss = d[1];
                if let Some(e) = &mut self.engine {
                    let _ = e.adapt(d[1]);
                }
            }
            _ => (),
        }
    }
    fn tick(&mut self, sys: Option<&sdl2::AudioSubsystem>) {
        let mut finished = false;
        self.v.outbox.tidy();
        self.come_back();
        self.turn_keys();
        for _ in 0..96 {
            let Some(m) = self.net.as_mut().and_then(Network::poll) else {
                break;
            };
            self.handle(m, sys);
        }
        if let Some(Ok(e)) = self.cap.as_ref().map(|c| c.failed.try_recv()) {
            self.v.post(Kind::System, 0, format!("Freigabe: {e}"));
            self.action(Action::Share(false), sys)
        }
        if let Some(e) = &mut self.engine {
            e.extra = self.sound.clone()
        }
        self.video();
        self.send_files();
        self.keyboard();
        if let (Some(e), Some(sys)) = (&mut self.engine, sys) {
            let permitted = self
                .v
                .people
                .get(&self.v.me)
                .is_some_and(|p| p.rights & MUTE == 0);
            let talk = self.v.ready
                && self.v.room != LOBBY
                && permitted
                && !self.v.muted
                && !self.v.deaf
                && !self.v.away
                && (!e.settings.ptt || self.v.talking);
            let play = self.v.ready && self.v.room != LOBBY && permitted;
            let result = e.step(sys, !self.v.deaf, talk, self.v.testing, play);
            if self.v.reading.id != 0 && self.v.testing {
                self.v.reading.blocks = e.measurement().len();
                if self.v.reading.blocks == audio::MEASURE_BLOCKS {
                    self.v.reading.finish(e.measurement());
                    finished = true;
                    self.v.testing = false;
                }
            }
            self.v.level = e.level;
            self.v.played = e.played;
            self.v.rate = e.rate;
            if e.speaking {
                self.v.speaking.insert(self.v.me, Instant::now());
            }
            match result {
                Ok(packets) => {
                    for payload in packets {
                        let seq = self.sequence.to_be_bytes();
                        self.sequence = self.sequence.wrapping_add(1);
                        // Without keys silence, never an open voice.
                        if let Some(m) = self.seal_voice(seq, &payload) {
                            self.send(m)
                        }
                    }
                }
                Err(e) => {
                    self.engine = None;
                    self.v.audio_error = e.to_string();
                    self.v.muted = true;
                    self.v.testing = false;
                    self.state()
                }
            }
        }
        if finished {
            self.rest()
        }
    }
}
/// Time of a message, with the day unless it is from today.
pub(super) fn clock(at: Option<i64>) -> String {
    let now = jiff::Zoned::now();
    let at = at.and_then(|t| jiff::Timestamp::from_second(t).ok());
    let at = at.map_or(now.clone(), |t| t.to_zoned(jiff::tz::TimeZone::system()));
    let form = if at.date() == now.date() {
        "%H:%M"
    } else {
        "%d.%m. %H:%M"
    };
    at.strftime(form).to_string()
}
pub(super) fn notify(title: String, text: String) {
    // Linux desktops read this as HTML.
    let text = if cfg!(target_os = "linux") {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    } else {
        text
    };
    // The desktop may take its time to answer.
    std::thread::spawn(move || {
        let _ = notify_rust::Notification::new()
            .appname("Wyrmchime")
            .icon("wyrmchime")
            .summary(&title)
            .body(&text)
            .show();
    });
}
fn worker(
    rx: Receiver<Action>,
    output: Arc<Mutex<View>>,
    profile: Profile,
    viewer: Viewer,
    face: Arc<Slot>,
    deck: Arc<Deck>,
) {
    // SDL would otherwise swallow SIGTERM and Ctrl+C.
    sdl2::hint::set("SDL_NO_SIGNAL_HANDLERS", "1");
    let sdl = sdl2::init().ok();
    let sys = sdl.as_ref().and_then(|s| s.audio().ok());
    let mut call = Call {
        safe: Default::default(),
        net: None,
        engine: None,
        cap: None,
        sound: None,
        files: VecDeque::new(),
        offered: None,
        number: 0,
        camera: None,
        face,
        screen: Arc::default(),
        live: Arc::new(Mutex::new(profile.video.clone())),
        send_cam: None,
        send_screen: None,
        viewer,
        preview: false,
        asked: None,
        retry: Instant::now(),
        profile,
        v: View {
            muted: true,
            ..Default::default()
        },
        held: false,
        keys: Keys::default(),
        pressed: false,
        checked: Instant::now(),
        recording: 0,
        sequence: 0,
        requested: false,
        back: None,
        deck,
        tell: false,
        told: None,
    };
    call.action(Action::Refresh, sys.as_ref());
    call.v.everywhere = call.keys.global();
    let mut last = Instant::now();
    loop {
        for a in rx.try_iter() {
            if matches!(a, Action::Stop) {
                return;
            }
            call.action(a, sys.as_ref());
        }
        call.tick(sys.as_ref());
        if last.elapsed() >= Duration::from_millis(32) {
            *output.lock().unwrap() = call.v.clone();
            last = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(
            if call.net.is_some() || call.engine.is_some() || call.preview || call.recording != 0 {
                2
            } else {
                15
            },
        ));
    }
}

#[test]
fn only_a_broken_connection_keeps_the_room_draft() {
    let v = View {
        ready: true,
        room: 1,
        ..Default::default()
    };
    let mut next = v.clone();
    next.lost = true;
    assert!(v.keeps_draft(&next, 0));
    assert!(!v.keeps_draft(&next, 5));
    next.room = 2;
    assert!(!v.keeps_draft(&next, 0));
    // Left on purpose, perhaps for another server.
    assert!(!v.keeps_draft(&View::default(), 0));
    assert!(!v.keeps_draft(&v, 0));
}

#[test]
fn reject_old_file_chooser_after_move_disconnect_or_slot_reuse() {
    let mut v = View {
        ready: true,
        room: 1,
        ..Default::default()
    };
    v.people.insert(
        5,
        Person {
            uid: 53,
            ..Default::default()
        },
    );
    let dm = v.destination(5);
    let room = v.destination(0);
    assert!(dm.valid(&v) && room.valid(&v));
    v.people.get_mut(&5).unwrap().uid = 70;
    assert!(!dm.valid(&v));
    v.room = 2;
    assert!(!room.valid(&v));
    v.room = 1;
    v.generation += 1;
    assert!(!room.valid(&v));
    v.lost = true;
    assert!(!v.destination(0).valid(&v));
}
