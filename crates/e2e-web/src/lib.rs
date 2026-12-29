//! The same engine as in the app, callable from the page.
use std::collections::HashMap;
use wasm_bindgen::prelude::*;
use wyrmchime_e2e::{
    media::{self, FileOpener, FileSealer},
    Engine, Payload, Sealer, VOICE,
};

fn bad(e: anyhow::Error) -> JsError {
    JsError::new(&format!("{e:#}"))
}
/// JavaScript has no 64-bit integers without extra effort. Numbers of people
/// and milliseconds fit exactly into its floating point.
fn uid(n: f64) -> i64 {
    n as i64
}

#[wasm_bindgen]
pub struct Keys {
    engine: Engine,
    whispers: HashMap<i64, Sealer>,
}
#[wasm_bindgen]
impl Keys {
    #[wasm_bindgen(constructor)]
    pub fn new(device: &[u8], memory: &str) -> Result<Keys, JsError> {
        Ok(Self {
            engine: Engine::new(device, false, memory).map_err(bad)?,
            whispers: HashMap::new(),
        })
    }
    pub fn introduce(&mut self, id: f64, name: &str, now: f64) -> Vec<u8> {
        self.engine.introduce(uid(id), name, now as u64)
    }
    pub fn certify(&mut self, signature: &[u8]) -> Result<(), JsError> {
        self.engine.certify(signature).map_err(bad)
    }
    pub fn enter(&mut self, room: u8, now: f64) {
        self.whispers.clear();
        self.engine.enter(room, now as u64)
    }
    pub fn people(&mut self, all: Vec<f64>, now: f64) {
        self.engine
            .people(all.into_iter().map(uid).collect(), now as u64)
    }
    pub fn receive(&mut self, kind: u8, d: &[u8], now: f64) -> Result<(), JsError> {
        self.engine.receive(kind, d, now as u64).map_err(bad)
    }
    pub fn tick(&mut self, now: f64) -> Result<(), JsError> {
        self.engine.tick(now as u64).map_err(bad)
    }
    pub fn outbox(&mut self) -> js_sys::Array {
        let all = self.engine.outbox();
        all.iter()
            .map(|m| js_sys::Uint8Array::from(&m[..]))
            .collect()
    }
    /// Events as JSON.
    pub fn news(&mut self) -> String {
        serde_json::to_string(&self.engine.news()).unwrap_or_default()
    }
    pub fn who(&self) -> String {
        serde_json::to_string(&self.engine.who()).unwrap_or_default()
    }
    pub fn memory(&self) -> String {
        self.engine.memory()
    }
    pub fn ready(&self) -> bool {
        self.engine.ready()
    }
    pub fn locked(&self) -> usize {
        self.engine.locked()
    }
    pub fn number(&self, id: f64) -> Option<String> {
        self.engine.number(uid(id))
    }
    pub fn check(&mut self, id: f64, good: bool) -> Result<(), JsError> {
        self.engine.check(uid(id), good).map_err(bad)
    }
    /// To the room with slot 0.
    pub fn say(&mut self, what: &str, slot: u8, id: f64, now: f64) -> Result<Vec<u8>, JsError> {
        let what: Payload = serde_json::from_str(what)?;
        let to = (slot != 0).then(|| (slot, uid(id)));
        self.engine.say(what, to, now as u64).map_err(bad)
    }
    /// `kind` as in the engine: a picture, or `VOICE`.
    pub fn seal(&self, kind: u8, about: &[u8], data: &[u8]) -> Option<Vec<u8>> {
        let s = match kind {
            VOICE => &self.engine.voice,
            k => self.engine.pictures.get(k as usize)?,
        };
        s.seal(about, data)
    }
    pub fn open(&mut self, id: f64, kind: u8, about: &[u8], data: &[u8]) -> Option<Vec<u8>> {
        self.engine.open(uid(id), kind, about, data).ok()
    }
    pub fn whisper(&mut self, slot: u8, id: f64, now: f64) -> Result<(), JsError> {
        let s = self
            .engine
            .whisper(slot, uid(id), now as u64)
            .map_err(bad)?;
        self.whispers.insert(uid(id), s);
        Ok(())
    }
    pub fn seal_whisper(&self, id: f64, about: &[u8], data: &[u8]) -> Option<Vec<u8>> {
        self.whispers.get(&uid(id))?.seal(about, data)
    }
    pub fn open_whisper(&mut self, id: f64, about: &[u8], data: &[u8]) -> Option<Vec<u8>> {
        self.engine.open_whisper(uid(id), about, data).ok()
    }
    /// Number and key of the own voice, only after consent.
    pub fn voice_key(&self) -> Option<Vec<u8>> {
        let (n, k) = self.engine.voice_key()?;
        Some([&[n][..], &k[..]].concat())
    }
}
#[wasm_bindgen]
pub struct Sealing(FileSealer);
#[wasm_bindgen]
impl Sealing {
    #[wasm_bindgen(constructor)]
    pub fn new(key: &[u8]) -> Result<Sealing, JsError> {
        Ok(Self(FileSealer::new(&media::key(key).map_err(bad)?)))
    }
    pub fn piece(&mut self, data: &[u8], last: bool) -> Result<Vec<u8>, JsError> {
        self.0.piece(data, last).map_err(bad)
    }
}
#[wasm_bindgen]
pub struct Opening(FileOpener);
#[wasm_bindgen]
impl Opening {
    #[wasm_bindgen(constructor)]
    pub fn new(key: &[u8]) -> Result<Opening, JsError> {
        Ok(Self(FileOpener::new(&media::key(key).map_err(bad)?)))
    }
    pub fn piece(&mut self, data: &[u8], last: bool) -> Result<Vec<u8>, JsError> {
        self.0.piece(data, last).map_err(bad)
    }
}
/// Length of a piece, and how much longer it is when sealed.
#[wasm_bindgen]
pub fn piece() -> usize {
    media::PIECE
}
#[wasm_bindgen]
pub fn tag() -> usize {
    media::TAG
}
#[wasm_bindgen]
pub fn sealed_size(size: f64) -> f64 {
    media::sealed_size(size as u64) as f64
}
