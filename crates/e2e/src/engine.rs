//! One member of one room. The app and the browser run the same code: bytes
//! from the server go in, bytes for the server and events come out.
use crate::{
    history::{self, HistoryKey},
    media::{self, Key, Window},
    safety_number, Cert,
};
use anyhow::{anyhow, bail, ensure, Context, Result};
use openmls::prelude::{tls_codec::Deserialize as _, *};
use openmls_basic_credential::SignatureKeyPair;
use openmls_libcrux_crypto::Provider;
use openmls_traits::{random::OpenMlsRand, storage::StorageProvider, OpenMlsProvider};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

/// X25519 and ML-KEM-768 together: safe as long as one of them is.
const SUITE: Ciphersuite = Ciphersuite::MLS_256_XWING_CHACHA20POLY1305_SHA256_Ed25519;
/// Every member renews its keys this often, so a thief is locked out again.
const RENEW: u64 = 10 * 60 * 1000;
/// The others need a moment to learn about a new epoch.
const SETTLE: u64 = 400;
/// People and group change one after the other. Who is missing longer goes.
const GRACE: u64 = 600;
const PART: usize = 50_000;
/// Lengths are rounded up to this, so they tell less.
const PADDING: usize = 128;
const KEYS: usize = 200;

pub const GROUP: u8 = 41;
pub const RELAY: u8 = 43;
pub const SEALED: u8 = 44;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FileRef {
    pub token: String,
    pub name: String,
    pub size: u64,
    /// Missing for GIFs, which the server fetched itself.
    pub key: Option<String>,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Card {
    pub url: String,
    pub title: String,
    pub site: String,
    pub picture: Option<Picture>,
    pub video: bool,
}
/// Lies on the server, which fetched it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Picture {
    pub token: [u8; 16],
    pub size: u64,
}
/// What people send each other. The server sees none of it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Payload {
    Text {
        text: String,
    },
    File {
        file: FileRef,
    },
    /// The same reaction again takes it back.
    React {
        id: u32,
        emoji: String,
    },
    Card {
        id: u32,
        card: Card,
    },
    /// The rest is between the programs.
    Package {
        data: String,
    },
    Keys {
        keys: Vec<HistoryKey>,
    },
    Greet {},
}
impl std::fmt::Debug for HistoryKey {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "HistoryKey({})", self.id)
    }
}
impl PartialEq for HistoryKey {
    fn eq(&self, o: &Self) -> bool {
        self.id == o.id
    }
}
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Trust {
    /// In the room, but without the keys. Cannot read along yet.
    Outside,
    New,
    Known,
    /// The numbers were compared.
    Checked,
    /// Another key than before under the same number.
    Changed,
}
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Who {
    pub uid: i64,
    pub trust: Trust,
    pub app: bool,
    pub number: String,
}
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "e", rename_all = "snake_case")]
pub enum Event {
    Message {
        id: u32,
        uid: i64,
        name: String,
        /// Whoever it was meant for, 0 for the room.
        to: i64,
        /// Seconds since 1970, for messages from before.
        at: Option<u64>,
        what: Payload,
    },
    /// The memory changed and has to be saved.
    Keep {},
    /// The keys are there, or gone.
    Ready { on: bool },
    /// Someone's keys changed, or a known name came with another device.
    Warning {
        uid: i64,
        name: String,
        changed: bool,
    },
    /// People or their keys changed.
    People {},
}
#[derive(Serialize, Deserialize, Clone)]
struct Pin {
    key: String,
    name: String,
    first: u64,
    checked: bool,
}
/// What a device remembers about one server.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Memory {
    people: BTreeMap<i64, Pin>,
    keys: BTreeMap<u8, Vec<HistoryKey>>,
}
/// Seals packets of one kind. Shared with the threads that encode pictures.
#[derive(Clone, Default)]
pub struct Sealer(Arc<Mutex<Option<(u8, Key, u64)>>>);
impl Sealer {
    pub fn seal(&self, about: &[u8], data: &[u8]) -> Option<Vec<u8>> {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let (epoch, key, count) = s.as_mut()?;
        *count += 1;
        media::seal(key, *epoch, *count - 1, about, data).ok()
    }
    fn set(&self, to: Option<(u8, Key)>) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = to.map(|(e, k)| (e, k, 0));
    }
}
/// Voice is 2, the others are the numbers of the pictures.
pub const VOICE: u8 = 2;
const KINDS: u8 = 3;
struct Epoch {
    number: u64,
    own: Vec<Key>,
    others: HashMap<i64, Vec<Key>>,
}
struct Member {
    leaf: LeafNodeIndex,
    cert: Cert,
}
struct Room {
    group: MlsGroup,
    members: Vec<Member>,
    epochs: VecDeque<Epoch>,
    /// Waits for the server to accept a commit, since then.
    pending: Option<u64>,
    renewed: u64,
    changed: u64,
    /// The epoch whose keys are used for sending.
    sealing: Option<u64>,
}
/// Direct messages: each side sends in a group of two that it made itself.
struct Pair {
    group: MlsGroup,
    made: u64,
    package: Vec<u8>,
    /// One for the life of the group: starting over would repeat its count.
    whisper: Option<Sealer>,
}
pub struct Engine {
    provider: Provider,
    signer: SignatureKeyPair,
    cert: Cert,
    body: Vec<u8>,
    packed: Vec<u8>,
    memory: Memory,
    room: u8,
    here: Vec<i64>,
    state: Option<Room>,
    asked: Option<u64>,
    parts: Vec<Vec<u8>>,
    missing: HashMap<LeafNodeIndex, u64>,
    packages: HashMap<i64, Vec<u8>>,
    own_packages: VecDeque<(u64, KeyPackageRef)>,
    outbound: HashMap<i64, Pair>,
    inbound: Vec<(i64, MlsGroup, Key)>,
    met: HashSet<Vec<u8>>,
    windows: HashMap<(i64, u8, u64), Window>,
    /// Seen for the first time since the start, and changed keys that were told.
    fresh: HashSet<i64>,
    warned: HashSet<String>,
    locked: Vec<(u32, Vec<u8>)>,
    sent: VecDeque<(u32, i64, Payload)>,
    count: u32,
    now: u64,
    out: Vec<Vec<u8>>,
    events: Vec<Event>,
    pub voice: Sealer,
    pub pictures: [Sealer; 2],
}
fn random<const N: usize>(p: &Provider) -> Result<[u8; N]> {
    p.rand().random_array().map_err(|_| anyhow!("rng"))
}
fn err<E: std::fmt::Debug>(e: E) -> anyhow::Error {
    anyhow!("MLS: {e:?}")
}
/// Two parts, the length of the first one in front.
fn join(a: &[u8], b: &[u8]) -> Vec<u8> {
    [&(a.len() as u32).to_be_bytes()[..], a, b].concat()
}
fn split(d: &[u8]) -> Result<(&[u8], &[u8])> {
    ensure!(d.len() >= 4, "short");
    let n = u32::from_be_bytes(d[..4].try_into()?) as usize;
    ensure!(d.len() - 4 >= n, "short");
    Ok(d[4..].split_at(n))
}
fn message(d: &[u8]) -> Result<MlsMessageIn> {
    MlsMessageIn::tls_deserialize_exact(d).map_err(err)
}
fn ratchets() -> SenderRatchetConfiguration {
    // Others skip what was meant for somebody else, or came late.
    SenderRatchetConfiguration::new(16, 2000)
}
impl Engine {
    /// `device` is the public Ed25519 key. Continue with `certify`.
    pub fn new(device: &[u8], app: bool, memory: &str) -> Result<Self> {
        let provider = Provider::new().map_err(err)?;
        let signer = SignatureKeyPair::new(SUITE.signature_algorithm()).map_err(err)?;
        let cert = Cert {
            key: hex::encode(device),
            uid: 0,
            name: String::new(),
            app,
            made: 0,
            session: hex::encode(signer.public()),
        };
        let memory = if memory.is_empty() {
            Memory::default()
        } else {
            serde_json::from_str(memory).context("memory")?
        };
        let count = u32::from_be_bytes(random(&provider)?);
        Ok(Self {
            provider,
            signer,
            cert,
            body: vec![],
            packed: vec![],
            memory,
            room: 0,
            here: vec![],
            state: None,
            asked: None,
            parts: vec![],
            missing: HashMap::new(),
            packages: HashMap::new(),
            own_packages: VecDeque::new(),
            outbound: HashMap::new(),
            inbound: vec![],
            met: HashSet::new(),
            windows: HashMap::new(),
            fresh: HashSet::new(),
            warned: HashSet::new(),
            locked: vec![],
            sent: VecDeque::new(),
            count,
            now: 0,
            out: vec![],
            events: vec![],
            voice: Sealer::default(),
            pictures: Default::default(),
        })
    }
    /// What the device key has to sign before anything else works.
    pub fn introduce(&mut self, uid: i64, name: &str, now: u64) -> Vec<u8> {
        self.now = now;
        (self.cert.uid, self.cert.name, self.cert.made) = (uid, name.into(), now);
        self.body = self.cert.body();
        self.packed.clear();
        Cert::to_sign(&self.body)
    }
    pub fn certify(&mut self, signature: &[u8]) -> Result<()> {
        let packed = Cert::pack(&self.body, signature);
        Cert::read(self.provider.crypto(), &packed, self.signer.public())?;
        self.packed = packed;
        Ok(())
    }
    /// What has to be kept for the next time. Contains keys.
    pub fn memory(&self) -> String {
        serde_json::to_string(&self.memory).unwrap_or_default()
    }
    pub fn outbox(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.out)
    }
    pub fn news(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }
    pub fn ready(&self) -> bool {
        self.state.is_some()
    }
    pub fn locked(&self) -> usize {
        self.locked.len()
    }
    fn credential(&self) -> CredentialWithKey {
        CredentialWithKey {
            credential: BasicCredential::new(self.packed.clone()).into(),
            signature_key: self.signer.public().into(),
        }
    }
    /// Another room, with nothing left of the old one.
    pub fn enter(&mut self, room: u8, now: u64) {
        self.now = now;
        self.leave();
        self.room = room;
        self.ask();
    }
    pub fn leave(&mut self) {
        if self.state.take().is_some() {
            self.events.push(Event::Ready { on: false });
        }
        self.room = 0;
        self.asked = None;
        self.here.clear();
        self.parts.clear();
        self.missing.clear();
        self.packages.clear();
        self.outbound.clear();
        self.inbound.clear();
        self.windows.clear();
        self.locked.clear();
        self.sent.clear();
        self.voice.set(None);
        for p in &self.pictures {
            p.set(None)
        }
        while let Some((_, r)) = self.own_packages.pop_front() {
            let _ = self.provider.storage().delete_key_package(&r);
        }
    }
    /// Everybody the server shows in the room, by number.
    pub fn people(&mut self, all: Vec<i64>, now: u64) {
        self.now = now;
        self.here = all;
    }
    fn group_message(&mut self, data: &[u8]) {
        let parts = data.chunks(PART).count().max(1);
        for (i, p) in data.chunks(PART).enumerate() {
            self.out
                .push([&[GROUP, i as u8, parts as u8][..], p].concat())
        }
    }
    fn ask(&mut self) {
        self.asked = Some(self.now);
        self.group_message(&[1]);
    }
    /// Starts over after something that cannot be repaired.
    fn again(&mut self) {
        let (room, here) = (self.room, std::mem::take(&mut self.here));
        let locked = std::mem::take(&mut self.locked);
        self.enter(room, self.now);
        (self.here, self.locked) = (here, locked);
    }

    /// A message from the server that belongs to the encryption.
    pub fn receive(&mut self, kind: u8, d: &[u8], now: u64) -> Result<()> {
        self.now = now;
        match kind {
            GROUP => {
                ensure!(d.len() > 2 && d[0] < d[1], "part");
                if d[0] == 0 {
                    self.parts.clear();
                }
                ensure!(self.parts.len() == d[0] as usize, "part");
                self.parts.push(d[2..].to_vec());
                if self.parts.len() == d[1] as usize {
                    let all = std::mem::take(&mut self.parts).concat();
                    if let Err(e) = self.group(&all) {
                        self.again();
                        return Err(e);
                    }
                }
                Ok(())
            }
            // Slot, number, own count, message.
            4 if d.len() > 9 => {
                let id = u32::from_be_bytes(d[1..5].try_into()?);
                let own = u32::from_be_bytes(d[5..9].try_into()?);
                self.chat(id, own, 0, &d[9..])
            }
            15 if d.len() > 10 => {
                let id = u32::from_be_bytes(d[2..6].try_into()?);
                let own = u32::from_be_bytes(d[6..10].try_into()?);
                self.chat(id, own, 1, &d[10..])
            }
            RELAY if d.len() > 1 => {
                let (uid, what, private) = self.unseal(&d[1..])?;
                match what {
                    Payload::Package { data } if !private => {
                        self.packages.insert(uid, hex::decode(data)?);
                        Ok(())
                    }
                    Payload::Keys { keys } => self.learn(uid, keys),
                    Payload::Greet {} => Ok(()),
                    _ => bail!("unexpected"),
                }
            }
            SEALED if d.len() > 4 => {
                let id = u32::from_be_bytes(d[..4].try_into()?);
                if self.locked.len() >= 2 * KEYS {
                    self.locked.remove(0);
                }
                self.locked.push((id, d[4..].to_vec()));
                Ok(())
            }
            // The end of the list.
            SEALED => {
                self.unlock();
                Ok(())
            }
            _ => bail!("kind"),
        }
    }
    fn group(&mut self, d: &[u8]) -> Result<()> {
        ensure!(!d.is_empty() && self.room != 0, "group");
        match d[0] {
            1 if self.state.is_none() && self.asked.is_some() => {
                self.asked = Some(self.now);
                if d.len() == 1 {
                    self.create()
                } else {
                    self.join(&d[1..])
                }
            }
            // A commit of somebody else.
            2 => {
                let Some(r) = &mut self.state else {
                    return Ok(());
                };
                let m = message(&d[1..])?.try_into_protocol_message().map_err(err)?;
                if m.epoch() < r.group.epoch() {
                    return Ok(());
                }
                if r.pending.take().is_some() {
                    r.group
                        .clear_pending_commit(self.provider.storage())
                        .map_err(err)?;
                }
                let done = r.group.process_message(&self.provider, m).map_err(err)?;
                let ProcessedMessageContent::StagedCommitMessage(c) = done.into_content() else {
                    bail!("no commit")
                };
                let out = c.self_removed();
                r.group
                    .merge_staged_commit(&self.provider, *c)
                    .map_err(err)?;
                ensure!(!out, "removed");
                self.advanced()
            }
            // The own one was accepted.
            3 => {
                let Some(r) = &mut self.state else {
                    return Ok(());
                };
                ensure!(r.pending.take().is_some(), "nothing pending");
                if r.group.pending_commit().is_some() {
                    r.group.merge_pending_commit(&self.provider).map_err(err)?;
                }
                self.advanced()
            }
            // Somebody was faster.
            4 => {
                if self.state.as_ref().is_some_and(|r| r.epochs.is_empty()) {
                    self.state = None;
                    self.ask();
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
    fn create(&mut self) -> Result<()> {
        let id: [u8; 16] = random(&self.provider)?;
        let group = MlsGroup::builder()
            .ciphersuite(SUITE)
            .with_group_id(GroupId::from_slice(&[&[self.room][..], &id].concat()))
            .use_ratchet_tree_extension(true)
            .padding_size(PADDING)
            .max_past_epochs(3)
            .sender_ratchet_configuration(ratchets())
            .with_capabilities(capabilities())
            .build(&self.provider, &self.signer, self.credential())
            .map_err(err)?;
        let info = group
            .export_group_info(self.provider.crypto(), &self.signer, true)
            .map_err(err)?
            .to_bytes()
            .map_err(err)?;
        self.offer(group, 0, &[], &info)
    }
    /// Hands a new group or the way into an existing one to the server.
    fn offer(&mut self, group: MlsGroup, epoch: u64, commit: &[u8], info: &[u8]) -> Result<()> {
        self.state = Some(Room {
            group,
            members: vec![],
            epochs: VecDeque::new(),
            pending: Some(self.now),
            renewed: self.now,
            changed: self.now,
            sealing: None,
        });
        self.submit(epoch, commit, info);
        Ok(())
    }
    fn submit(&mut self, epoch: u64, commit: &[u8], info: &[u8]) {
        let m = [&[2][..], &epoch.to_be_bytes(), &join(commit, info)].concat();
        self.group_message(&m)
    }
    fn join(&mut self, info: &[u8]) -> Result<()> {
        let MlsMessageBodyIn::GroupInfo(info) = message(info)?.extract() else {
            bail!("group info")
        };
        ensure!(info.ciphersuite() == SUITE, "suite");
        ensure!(
            info.group_id().as_slice().first() == Some(&self.room),
            "other room"
        );
        let config = MlsGroupJoinConfig::builder()
            .use_ratchet_tree_extension(true)
            .padding_size(PADDING)
            .max_past_epochs(3)
            .sender_ratchet_configuration(ratchets())
            .build();
        let epoch = info.epoch().as_u64();
        let (group, bundle) = MlsGroup::external_commit_builder()
            .with_config(config)
            .skip_lifetime_validation()
            .build_group(&self.provider, info, self.credential())
            .map_err(err)?
            .leaf_node_parameters(
                LeafNodeParameters::builder()
                    .with_capabilities(capabilities())
                    .build(),
            )
            .load_psks(self.provider.storage())
            .map_err(err)?
            .build(
                self.provider.rand(),
                self.provider.crypto(),
                &self.signer,
                |_| true,
            )
            .map_err(err)?
            .finalize(&self.provider)
            .map_err(err)?;
        let (commit, info) = packed(bundle)?;
        self.offer(group, epoch, &commit, &info)
    }
    /// A new epoch: check who is in it and take the keys.
    fn advanced(&mut self) -> Result<()> {
        let r = self.state.as_mut().context("group")?;
        let crypto = self.provider.crypto();
        let mut members = vec![];
        for m in r.group.members() {
            let cert = Cert::read(crypto, m.credential.serialized_content(), &m.signature_key)?;
            members.push(Member {
                leaf: m.index,
                cert,
            });
        }
        let own = r.group.own_leaf_index();
        let number = r.group.epoch().as_u64();
        let export = |leaf: LeafNodeIndex| -> Result<Vec<Key>> {
            (0..KINDS)
                .map(|kind| {
                    let about = [&[kind][..], &leaf.u32().to_be_bytes()].concat();
                    let k = r
                        .group
                        .export_secret(crypto, "wyrmchime media", &about, 32)
                        .map_err(err)?;
                    media::key(k.as_slice())
                })
                .collect()
        };
        let mut others = HashMap::new();
        for m in members.iter().filter(|m| m.leaf != own) {
            // After a reconnect the newer one is the living one.
            let newest = members
                .iter()
                .all(|o| o.cert.uid != m.cert.uid || o.cert.made <= m.cert.made);
            if newest {
                others.insert(m.cert.uid, export(m.leaf)?);
            }
        }
        let own = export(own)?;
        let first = r.epochs.is_empty();
        let before: HashSet<String> = r.members.iter().map(|m| m.cert.session.clone()).collect();
        r.epochs.push_back(Epoch {
            number,
            own,
            others,
        });
        while r.epochs.len() > 4 {
            r.epochs.pop_front();
        }
        r.changed = self.now;
        r.members = members;
        let oldest = r.epochs[0].number;
        self.windows
            .retain(|k, _| k.2 >= oldest || k.2 & 1 << 63 != 0);
        let new: Vec<Cert> = r
            .members
            .iter()
            .filter(|m| !before.contains(&m.cert.session) && m.cert.session != self.cert.session)
            .map(|m| m.cert.clone())
            .collect();
        self.asked = None;
        let strangers = self.meet(&new);
        if first {
            self.events.push(Event::Ready { on: true });
            self.package()?;
            self.unlock();
        } else if !new.is_empty() {
            // Newcomers have heard of nobody's package yet.
            self.package()?;
            if self.eldest() == Some(0) {
                self.share(strangers)?;
            }
        }
        self.events.push(Event::People {});
        Ok(())
    }
    /// Remembers devices seen for the first time. True if there are any.
    fn meet(&mut self, new: &[Cert]) -> bool {
        let mut strangers = false;
        for c in new.iter().filter(|c| c.uid != self.cert.uid) {
            match self.memory.people.get_mut(&c.uid) {
                Some(p) if p.key == c.key => {
                    if p.name != c.name {
                        p.name = c.name.clone();
                        self.events.push(Event::Keep {});
                    }
                }
                Some(p) => {
                    strangers = true;
                    let name = p.name.clone();
                    if self.warned.insert(c.key.clone()) {
                        self.events.push(Event::Warning {
                            uid: c.uid,
                            name,
                            changed: true,
                        });
                    }
                }
                None => {
                    strangers = true;
                    let double = self
                        .memory
                        .people
                        .values()
                        .any(|p| p.name.to_lowercase() == c.name.to_lowercase());
                    if double {
                        self.events.push(Event::Warning {
                            uid: c.uid,
                            name: c.name.clone(),
                            changed: false,
                        });
                    }
                    self.memory.people.insert(
                        c.uid,
                        Pin {
                            key: c.key.clone(),
                            name: c.name.clone(),
                            first: self.now,
                            checked: false,
                        },
                    );
                    self.fresh.insert(c.uid);
                    self.events.push(Event::Keep {});
                }
            }
        }
        strangers
    }
    /// How many living members come before this one. The first does the chores.
    fn eldest(&self) -> Option<usize> {
        let r = self.state.as_ref()?;
        let own = r.group.own_leaf_index();
        let alive = |m: &&Member| {
            m.leaf < own && self.here.contains(&m.cert.uid) && !self.missing.contains_key(&m.leaf)
        };
        Some(r.members.iter().filter(alive).count())
    }
    /// A fresh key package for direct messages, for everybody in the room.
    fn package(&mut self) -> Result<()> {
        let fresh = self
            .own_packages
            .back()
            .is_some_and(|p| self.now < p.0 + RENEW);
        if !fresh || self.own_packages.is_empty() {
            let bundle = KeyPackage::builder()
                .leaf_node_capabilities(capabilities())
                .mark_as_last_resort()
                .build(SUITE, &self.provider, &self.signer, self.credential())
                .map_err(err)?;
            let r = bundle
                .key_package()
                .hash_ref(self.provider.crypto())
                .map_err(err)?;
            self.packages.insert(
                0,
                MlsMessageOut::from(bundle.key_package().clone())
                    .to_bytes()
                    .map_err(err)?,
            );
            self.own_packages.push_back((self.now, r));
            // Whoever steals this device later cannot open older messages.
            while self.own_packages.len() > 2 {
                if let Some((_, r)) = self.own_packages.pop_front() {
                    let _ = self.provider.storage().delete_key_package(&r);
                }
            }
        }
        let data = hex::encode(&self.packages[&0]);
        let m = self.seal_room(&Payload::Package { data })?;
        self.out.push([&[RELAY, 0][..], &m].concat());
        Ok(())
    }

    // ---- Keys for the history
    fn learn(&mut self, uid: i64, keys: Vec<HistoryKey>) -> Result<()> {
        ensure!(keys.len() <= KEYS, "keys");
        // Not from somebody whose device is in doubt.
        ensure!(self.trust(uid) != Trust::Changed, "changed");
        let own = self.memory.keys.entry(self.room).or_default();
        let before = own.len();
        for k in keys {
            let sound = hex::decode(&k.id).is_ok_and(|i| i.len() == 8)
                && hex::decode(&k.key).is_ok_and(|i| i.len() == 32)
                && k.made <= self.now + 3_600_000;
            if sound && !own.contains(&k) {
                own.push(k)
            }
        }
        own.sort_by(|a, b| (a.made, &a.id).cmp(&(b.made, &b.id)));
        let extra = own.len().saturating_sub(KEYS);
        own.drain(..extra);
        if own.len() != before {
            self.events.push(Event::Keep {});
        }
        self.unlock();
        Ok(())
    }
    fn fresh_key(&mut self) -> Result<()> {
        let k = HistoryKey {
            id: hex::encode(random::<8>(&self.provider)?),
            key: hex::encode(random::<32>(&self.provider)?),
            made: self.now,
        };
        self.memory
            .keys
            .entry(self.room)
            .or_default()
            .push(k.clone());
        self.events.push(Event::Keep {});
        let m = self.seal_room(&Payload::Keys { keys: vec![k] })?;
        self.out.push([&[RELAY, 0][..], &m].concat());
        Ok(())
    }
    /// Newcomers get what was written since they were first seen here.
    fn share(&mut self, strangers: bool) -> Result<()> {
        if strangers {
            return self.fresh_key();
        }
        let since = {
            let r = self.state.as_ref().context("group")?;
            r.members
                .iter()
                .filter(|m| m.cert.session != self.cert.session)
                .map(|m| match self.memory.people.get(&m.cert.uid) {
                    Some(p) if p.key == m.cert.key => p.first,
                    _ => u64::MAX,
                })
                .max()
                .unwrap_or(u64::MAX)
        };
        // Meant for all, so it is what even the newest one may have.
        let keys: Vec<_> = self
            .memory
            .keys
            .get(&self.room)
            .into_iter()
            .flatten()
            .filter(|k| k.made >= since)
            .cloned()
            .collect();
        if keys.is_empty() {
            return Ok(());
        }
        let m = self.seal_room(&Payload::Keys { keys })?;
        self.out.push([&[RELAY, 0][..], &m].concat());
        Ok(())
    }
    /// Whatever can be read by now.
    fn unlock(&mut self) {
        let keys = self
            .memory
            .keys
            .get(&self.room)
            .cloned()
            .unwrap_or_default();
        let mut wait = vec![];
        for (id, data) in std::mem::take(&mut self.locked) {
            match history::open(&keys, self.room, &data, self.provider.crypto()) {
                Ok(None) => wait.push((id, data)),
                Ok(Some((c, at, what))) => {
                    let known = c.uid == self.cert.uid && c.key == self.cert.key
                        || self
                            .memory
                            .people
                            .get(&c.uid)
                            .is_none_or(|p| p.key == c.key);
                    if known && shown(&what) {
                        self.events.push(Event::Message {
                            id,
                            uid: c.uid,
                            name: c.name,
                            to: 0,
                            at: Some(at / 1000),
                            what,
                        })
                    }
                }
                Err(_) => (),
            }
        }
        self.locked = wait;
    }

    // ---- Messages
    fn seal_room(&mut self, what: &Payload) -> Result<Vec<u8>> {
        let r = self.state.as_mut().context("Keine Schlüssel")?;
        ensure!(!r.epochs.is_empty(), "Keine Schlüssel");
        let m = r
            .group
            .create_message(&self.provider, &self.signer, &serde_json::to_vec(what)?)
            .map_err(err)?;
        Ok([&[0][..], &m.to_bytes().map_err(err)?].concat())
    }
    fn member(&self, uid: i64) -> Result<&Member> {
        let r = self.state.as_ref().context("group")?;
        r.members
            .iter()
            .filter(|m| m.cert.uid == uid)
            .max_by_key(|m| m.cert.made)
            .context("member")
    }
    fn pair(&mut self, uid: i64) -> Result<(&mut Pair, Vec<u8>)> {
        let package = self.packages.get(&uid).context("Keine Schlüssel")?.clone();
        let mut welcome = vec![];
        let good = self
            .outbound
            .get(&uid)
            .is_some_and(|p| p.package == package && self.now < p.made + RENEW);
        if !good {
            let theirs = self.member(uid)?.cert.clone();
            let MlsMessageBodyIn::KeyPackage(k) = message(&package)?.extract() else {
                bail!("package")
            };
            let k = k
                .validate(self.provider.crypto(), ProtocolVersion::Mls10)
                .map_err(err)?;
            let leaf = k.leaf_node();
            let cert = Cert::read(
                self.provider.crypto(),
                leaf.credential().serialized_content(),
                leaf.signature_key().as_slice(),
            )?;
            ensure!(cert == theirs, "package of somebody else");
            let mut group = MlsGroup::builder()
                .ciphersuite(SUITE)
                .use_ratchet_tree_extension(true)
                .padding_size(PADDING)
                .sender_ratchet_configuration(ratchets())
                .with_capabilities(capabilities())
                .build(&self.provider, &self.signer, self.credential())
                .map_err(err)?;
            let (_, w, _) = group
                .add_members(&self.provider, &self.signer, &[k])
                .map_err(err)?;
            group.merge_pending_commit(&self.provider).map_err(err)?;
            welcome = w.to_bytes().map_err(err)?;
            self.outbound.insert(
                uid,
                Pair {
                    group,
                    made: self.now,
                    package,
                    whisper: None,
                },
            );
        }
        Ok((self.outbound.get_mut(&uid).context("pair")?, welcome))
    }
    fn seal_pair(&mut self, uid: i64, what: &Payload) -> Result<Vec<u8>> {
        let body = serde_json::to_vec(what)?;
        let (_, welcome) = self.pair(uid)?;
        let p = self.outbound.get_mut(&uid).context("pair")?;
        let m = p
            .group
            .create_message(&self.provider, &self.signer, &body)
            .map_err(err)?
            .to_bytes()
            .map_err(err)?;
        Ok([&[1][..], &join(&welcome, &m)].concat())
    }
    /// Who really wrote it, and whether only this device can read it.
    fn unseal(&mut self, d: &[u8]) -> Result<(i64, Payload, bool)> {
        ensure!(!d.is_empty(), "short");
        let (cert, body) = if d[0] == 0 {
            let r = self.state.as_mut().context("group")?;
            let m = message(&d[1..])?.try_into_protocol_message().map_err(err)?;
            ensure!(m.content_type() == ContentType::Application, "content");
            let done = r.group.process_message(&self.provider, m).map_err(err)?;
            let cert: Cert = serde_json::from_slice(
                done.credential()
                    .serialized_content()
                    .get(64..)
                    .context("cert")?,
            )?;
            let ProcessedMessageContent::ApplicationMessage(m) = done.into_content() else {
                bail!("content")
            };
            (cert, m.into_bytes())
        } else {
            let (welcome, m) = split(&d[1..])?;
            if !welcome.is_empty() {
                self.welcome(welcome)?;
            }
            let m = message(m)?.try_into_protocol_message().map_err(err)?;
            let i = self
                .inbound
                .iter()
                .position(|p| p.1.group_id() == m.group_id())
                .context("Keine Schlüssel")?;
            let (uid, group, _) = &mut self.inbound[i];
            let uid = *uid;
            let done = group.process_message(&self.provider, m).map_err(err)?;
            let ProcessedMessageContent::ApplicationMessage(m) = done.into_content() else {
                bail!("content")
            };
            (self.member(uid)?.cert.clone(), m.into_bytes())
        };
        Ok((cert.uid, serde_json::from_slice(&body)?, d[0] != 0))
    }
    fn welcome(&mut self, d: &[u8]) -> Result<()> {
        let MlsMessageBodyIn::Welcome(w) = message(d)?.extract() else {
            bail!("welcome")
        };
        let config = MlsGroupJoinConfig::builder()
            .use_ratchet_tree_extension(true)
            .padding_size(PADDING)
            .sender_ratchet_configuration(ratchets())
            .build();
        let group = StagedWelcome::new_from_welcome(&self.provider, &config, w, None)
            .map_err(err)?
            .into_group(&self.provider)
            .map_err(err)?;
        // The server may repeat it. Old messages must not appear again.
        ensure!(
            self.met.insert(group.group_id().as_slice().to_vec()),
            "repeated"
        );
        let crypto = self.provider.crypto();
        let mut other = None;
        for m in group.members() {
            let c = Cert::read(crypto, m.credential.serialized_content(), &m.signature_key)?;
            if c.session != self.cert.session {
                ensure!(other.replace(c).is_none(), "more than two");
            }
        }
        let other = other.context("alone")?;
        ensure!(self.member(other.uid)?.cert == other, "not in the room");
        let key = whisper_key(&group, crypto)?;
        self.inbound.push((other.uid, group, key));
        let of = |p: &(i64, MlsGroup, Key)| p.0 == other.uid;
        if self.inbound.iter().filter(|p| of(p)).count() > 3 {
            let at = self.inbound.iter().position(of).unwrap_or(0);
            self.inbound.remove(at);
        }
        Ok(())
    }
    /// Sends something to the room, or to one person. The number comes back
    /// with the event once the server has passed it on.
    pub fn say(&mut self, what: Payload, to: Option<(u8, i64)>, now: u64) -> Result<Vec<u8>> {
        self.now = now;
        ensure!(shown(&what), "payload");
        self.count = self.count.wrapping_add(1);
        let n = self.count.to_be_bytes();
        let m = match to {
            Some((slot, uid)) => {
                let m = self.seal_pair(uid, &what)?;
                [&[15, slot][..], &n, &m].concat()
            }
            None => {
                let m = self.seal_room(&what)?;
                let old = |k: &HistoryKey| now > k.made + history::TURN;
                if self
                    .memory
                    .keys
                    .get(&self.room)
                    .and_then(|k| k.last())
                    .is_none_or(old)
                {
                    self.fresh_key()?;
                }
                let key = self.memory.keys[&self.room].last().context("key")?;
                let nonce = random(&self.provider)?;
                let page = history::seal(
                    key,
                    self.room,
                    now,
                    &what,
                    &self.packed,
                    &self.signer,
                    nonce,
                )?;
                [&[4][..], &n, &join(&m, &page)].concat()
            }
        };
        self.sent
            .push_back((self.count, to.map_or(0, |t| t.1), what));
        if self.sent.len() > 200 {
            self.sent.pop_front();
        }
        Ok(m)
    }
    fn chat(&mut self, id: u32, own: u32, private: u8, d: &[u8]) -> Result<()> {
        // Nobody can read back what they sent, so it was kept.
        let mine = self.sent.iter().position(|s| s.0 == own);
        if let Some((_, to, what)) = mine.and_then(|i| self.sent.remove(i)) {
            self.events.push(Event::Message {
                id,
                uid: self.cert.uid,
                name: self.cert.name.clone(),
                to,
                at: None,
                what,
            });
            return Ok(());
        }
        let (uid, what, secret) = self.unseal(d)?;
        ensure!(secret == (private != 0) && shown(&what), "payload");
        let name = self.member(uid).map(|m| m.cert.name.clone());
        self.events.push(Event::Message {
            id,
            uid,
            name: name.unwrap_or_else(|_| "?".into()),
            to: if secret { self.cert.uid } else { 0 },
            at: None,
            what,
        });
        Ok(())
    }

    // ---- Voice and pictures
    /// Opens a packet of somebody else. `kind` is `VOICE` or a picture.
    pub fn open(&mut self, uid: i64, kind: u8, about: &[u8], packet: &[u8]) -> Result<Vec<u8>> {
        let (low, count) = media::head(packet).context("short")?;
        let r = self.state.as_ref().context("group")?;
        let e = r
            .epochs
            .iter()
            .rev()
            .find(|e| e.number as u8 == low)
            .context("epoch")?;
        let key = e
            .others
            .get(&uid)
            .and_then(|k| k.get(kind as usize))
            .context("key")?;
        let plain = media::open(key, about, packet)?;
        let w = self.windows.entry((uid, kind, e.number)).or_default();
        ensure!(w.fresh(count), "repeated");
        Ok(plain)
    }
    /// Prepares whispering. Nobody else in the room gets this key.
    pub fn whisper(&mut self, slot: u8, uid: i64, now: u64) -> Result<Sealer> {
        self.now = now;
        let m = self.seal_pair(uid, &Payload::Greet {})?;
        self.out.push([&[RELAY, slot][..], &m].concat());
        let p = self.outbound.get_mut(&uid).context("pair")?;
        if let Some(s) = &p.whisper {
            return Ok(s.clone());
        }
        let key = whisper_key(&p.group, self.provider.crypto())?;
        let s = Sealer::default();
        s.set(Some((p.group.group_id().as_slice()[0], key)));
        p.whisper = Some(s.clone());
        Ok(s)
    }
    pub fn open_whisper(&mut self, uid: i64, about: &[u8], packet: &[u8]) -> Result<Vec<u8>> {
        let (low, count) = media::head(packet).context("short")?;
        let (_, g, key) = self
            .inbound
            .iter()
            .rev()
            .find(|p| p.0 == uid && p.1.group_id().as_slice()[0] == low)
            .context("Keine Schlüssel")?;
        let plain = media::open(key, about, packet)?;
        // Apart from the epochs of the room by the highest bit.
        let id = g.group_id().as_slice();
        let mut n = [0; 8];
        n.copy_from_slice(&id[..8]);
        let n = u64::from_be_bytes(n) | 1 << 63;
        let w = self.windows.entry((uid, VOICE, n)).or_default();
        ensure!(w.fresh(count), "repeated");
        Ok(plain)
    }
    /// The key of the own voice, to hand it to a transcript on the server.
    /// Only ever called after the person agreed.
    pub fn voice_key(&self) -> Option<(u8, Key)> {
        let r = self.state.as_ref()?;
        let e = r.epochs.iter().find(|e| Some(e.number) == r.sealing)?;
        Some((e.number as u8, e.own[VOICE as usize].clone()))
    }

    // ---- Time
    pub fn tick(&mut self, now: u64) -> Result<()> {
        self.now = now;
        if self.asked.is_some_and(|t| now > t + 5000) {
            self.state = None;
            self.ask();
            return Ok(());
        }
        let Some(r) = &mut self.state else {
            return Ok(());
        };
        if r.pending.is_some_and(|t| now > t + 8000) {
            self.again();
            return Ok(());
        }
        let Some(newest) = r.epochs.back() else {
            return Ok(());
        };
        // The others know the new keys by now.
        if r.sealing != Some(newest.number) && (r.sealing.is_none() || now >= r.changed + SETTLE) {
            r.sealing = Some(newest.number);
            let low = newest.number as u8;
            self.voice
                .set(Some((low, newest.own[VOICE as usize].clone())));
            for (i, p) in self.pictures.iter().enumerate() {
                p.set(Some((low, newest.own[i].clone())))
            }
        }
        // Whoever holds keys without being shown in the room has to go.
        let own = r.group.own_leaf_index();
        let gone: Vec<_> = r
            .members
            .iter()
            .filter(|m| m.leaf != own)
            .filter(|m| {
                !self.here.contains(&m.cert.uid)
                    || r.members
                        .iter()
                        .any(|o| o.cert.uid == m.cert.uid && o.cert.made > m.cert.made)
            })
            .map(|m| m.leaf)
            .collect();
        self.missing.retain(|l, _| gone.contains(l));
        for l in &gone {
            self.missing.entry(*l).or_insert(now);
        }
        if r.pending.is_some() {
            return Ok(());
        }
        let turn = self.eldest().unwrap_or(0) as u64;
        let due: Vec<_> = self
            .missing
            .iter()
            .filter(|(_, t)| now >= **t + GRACE + 2500 * turn)
            .map(|(l, _)| *l)
            .collect();
        let r = self.state.as_mut().context("group")?;
        let epoch = r.group.epoch().as_u64();
        // Spread out, so that not all renew at once.
        let spread = (self.cert.uid as u64 % 64) * 5000;
        if due.is_empty() {
            if now < r.renewed + RENEW + spread {
                return Ok(());
            }
            r.renewed = now;
        }
        // The way in for the next one comes along, as it is after this commit.
        let bundle = r
            .group
            .commit_builder()
            .propose_removals(due)
            .force_self_update(true)
            .load_psks(self.provider.storage())
            .map_err(err)?
            .build(
                self.provider.rand(),
                self.provider.crypto(),
                &self.signer,
                |_| true,
            )
            .map_err(err)?
            .stage_commit(&self.provider)
            .map_err(err)?;
        r.pending = Some(now);
        let (commit, info) = packed(bundle)?;
        self.submit(epoch, &commit, &info);
        Ok(())
    }

    // ---- People
    fn trust(&self, uid: i64) -> Trust {
        let Ok(m) = self.member(uid) else {
            return Trust::Outside;
        };
        match self.memory.people.get(&uid) {
            Some(p) if p.key != m.cert.key => Trust::Changed,
            Some(p) if p.checked => Trust::Checked,
            _ if self.fresh.contains(&uid) => Trust::New,
            _ => Trust::Known,
        }
    }
    pub fn who(&self) -> Vec<Who> {
        self.here
            .iter()
            .filter(|u| **u != self.cert.uid)
            .map(|&uid| {
                let c = self.member(uid).ok().map(|m| &m.cert);
                Who {
                    uid,
                    trust: self.trust(uid),
                    app: c.is_some_and(|c| c.app),
                    number: String::new(),
                }
            })
            .collect()
    }
    /// Takes a moment, so only for the one who is looked at.
    pub fn number(&self, uid: i64) -> Option<String> {
        let m = self.member(uid).ok()?;
        Some(safety_number(&self.cert.key, &m.cert.key))
    }
    /// The numbers were compared, or a new device is accepted.
    pub fn check(&mut self, uid: i64, checked: bool) -> Result<()> {
        let c = self.member(uid)?.cert.clone();
        let first = match self.memory.people.get(&uid) {
            Some(p) if p.key == c.key => p.first,
            _ => self.now,
        };
        self.memory.people.insert(
            uid,
            Pin {
                key: c.key,
                name: c.name,
                first,
                checked,
            },
        );
        self.events.push(Event::Keep {});
        self.events.push(Event::People {});
        Ok(())
    }
}
/// The commit, and the way in for the next one.
fn packed(b: CommitMessageBundle) -> Result<(Vec<u8>, Vec<u8>)> {
    let (commit, _, info) = b.into_messages();
    let info = info.context("group info")?;
    Ok((
        commit.to_bytes().map_err(err)?,
        info.to_bytes().map_err(err)?,
    ))
}
fn capabilities() -> Capabilities {
    Capabilities::builder()
        .ciphersuites(vec![SUITE])
        .credentials(vec![CredentialType::Basic])
        .extensions(vec![ExtensionType::LastResort])
        .build()
}
fn whisper_key(g: &MlsGroup, crypto: &impl openmls_traits::crypto::OpenMlsCrypto) -> Result<Key> {
    let k = g
        .export_secret(crypto, "wyrmchime whisper", b"", 32)
        .map_err(err)?;
    media::key(k.as_slice())
}
/// Content for people, not for the programs, and within its limits.
fn shown(p: &Payload) -> bool {
    let calm = |s: &str, n: usize| s.len() <= n && !s.chars().any(char::is_control);
    match p {
        Payload::Text { text } => !text.trim().is_empty() && calm(text, 2000),
        Payload::File { file } => {
            file.token.len() == 32
                && hex::decode(&file.token).is_ok()
                && calm(&file.name, 160)
                && file.key.as_ref().is_none_or(|k| k.len() == 64)
        }
        Payload::React { emoji, .. } => emoji.chars().count() == 1,
        Payload::Card { card, .. } => {
            let web = card.url.starts_with("https://") || card.url.starts_with("http://");
            web && calm(&card.url, 2000) && calm(&card.title, 800) && calm(&card.site, 400)
        }
        _ => false,
    }
}
