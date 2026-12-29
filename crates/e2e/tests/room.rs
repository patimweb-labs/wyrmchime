//! Members and a server that only forwards, all in one place.
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::collections::BTreeMap;
use wyrmchime_e2e::{
    order::{cut, Answer, Parts, Room},
    Engine, Event, FileRef, Payload, Trust,
};

struct One {
    e: Engine,
    key: [u8; 32],
    uid: i64,
    seen: Vec<Event>,
    parts: Parts,
}
#[derive(Default)]
struct World {
    all: BTreeMap<u8, One>,
    room: Room,
    now: u64,
    id: u32,
    kept: Vec<(u32, Vec<u8>)>,
    /// Everything that passed the server.
    wire: Vec<u8>,
}
fn pair(key: &[u8; 32]) -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(key).unwrap()
}
impl World {
    fn new() -> Self {
        World {
            now: 1_800_000_000_000,
            ..Default::default()
        }
    }
    fn come(&mut self, slot: u8, key: u8, memory: &str) {
        let key = [key; 32];
        let device = pair(&key);
        let mut e = Engine::new(device.public_key().as_ref(), true, memory).unwrap();
        let uid = key[0] as i64;
        let what = e.introduce(uid, &format!("P{uid}"), self.now);
        e.certify(device.sign(&what).as_ref()).unwrap();
        e.enter(1, self.now);
        for (id, page) in &self.kept {
            let m = [&id.to_be_bytes()[..], page].concat();
            e.receive(44, &m, self.now).unwrap();
        }
        e.receive(44, &[], self.now).unwrap();
        self.all.insert(
            slot,
            One {
                e,
                key,
                uid,
                seen: vec![],
                parts: Parts::default(),
            },
        );
        self.present();
    }
    fn go(&mut self, slot: u8) -> One {
        let one = self.all.remove(&slot).unwrap();
        self.room.leave(slot);
        self.present();
        one
    }
    fn present(&mut self) {
        let here: Vec<i64> = self.all.values().map(|o| o.uid).collect();
        for o in self.all.values_mut() {
            o.e.people(here.clone(), self.now)
        }
    }
    fn give(&mut self, slot: u8, kind: u8, d: &[u8]) {
        let now = self.now;
        if let Some(o) = self.all.get_mut(&slot) {
            o.e.receive(kind, d, now)
                .unwrap_or_else(|e| panic!("slot {slot} kind {kind}: {e:#}"));
        }
    }
    fn inside(&self, all: &[u8]) -> Vec<u8> {
        let on = |s: &&u8| self.room.inside(**s);
        all.iter().filter(on).copied().collect()
    }
    fn serve(&mut self, from: u8, m: Vec<u8>) {
        self.wire.extend(&m);
        let others: Vec<u8> = self.all.keys().copied().filter(|s| *s != from).collect();
        match m[0] {
            41 => {
                let Some(d) = self.all.get_mut(&from).unwrap().parts.add(&m[1..]).unwrap() else {
                    return;
                };
                match self.room.take(from, &d) {
                    Answer::Back(b) => {
                        for p in cut(41, &b) {
                            self.give(from, 41, &p[1..])
                        }
                    }
                    Answer::Pass(b) => {
                        for s in self.inside(&others) {
                            for p in cut(41, &b) {
                                self.give(s, 41, &p[1..])
                            }
                        }
                        self.give(from, 41, &[0, 1, 3]);
                    }
                    Answer::Nothing => panic!("refused"),
                }
            }
            43 if m[1] == 0 => {
                for s in self.inside(&others) {
                    self.give(s, 43, &[&[from], &m[2..]].concat())
                }
            }
            43 => self.give(m[1], 43, &[&[from], &m[2..]].concat()),
            4 => {
                self.id += 1;
                let n = u32::from_be_bytes(m[5..9].try_into().unwrap()) as usize;
                let (msg, page) = m[9..].split_at(n);
                self.kept.push((self.id, page.to_vec()));
                let d = [&[from][..], &self.id.to_be_bytes(), &m[1..5], msg].concat();
                self.give(from, 4, &d);
                for s in self.inside(&others) {
                    self.give(s, 4, &d)
                }
            }
            15 => {
                self.id += 1;
                let d = [&[from, m[1]][..], &self.id.to_be_bytes(), &m[2..]].concat();
                self.give(from, 15, &d);
                self.give(m[1], 15, &d)
            }
            k => panic!("kind {k}"),
        }
    }
    /// Lets time pass and everything arrive.
    fn run(&mut self, ms: u64) {
        let end = self.now + ms;
        while self.now < end {
            self.now += 100;
            let slots: Vec<u8> = self.all.keys().copied().collect();
            for s in &slots {
                let now = self.now;
                self.all.get_mut(s).unwrap().e.tick(now).unwrap();
            }
            loop {
                let mut quiet = true;
                for s in &slots {
                    for m in self.all.get_mut(s).unwrap().e.outbox() {
                        quiet = false;
                        self.serve(*s, m)
                    }
                }
                if quiet {
                    break;
                }
            }
            for o in self.all.values_mut() {
                let news = o.e.news();
                o.seen.extend(news)
            }
        }
    }
    fn say(&mut self, from: u8, to: Option<u8>, text: &str) {
        let to = to.map(|s| (s, self.all[&s].uid));
        let now = self.now;
        let what = Payload::Text { text: text.into() };
        let m = self
            .all
            .get_mut(&from)
            .unwrap()
            .e
            .say(what, to, now)
            .unwrap();
        self.run(100);
        self.serve(from, m);
        self.run(100);
    }
    fn heard(&self, slot: u8) -> Vec<String> {
        texts(&self.all[&slot].seen)
    }
    fn voice(&mut self, from: u8, to: u8) -> bool {
        let p = self.all[&from].e.voice.seal(b"x", b"hello").unwrap();
        let uid = self.all[&from].uid;
        let e = &mut self.all.get_mut(&to).unwrap().e;
        let good = e.open(uid, 2, b"x", &p).is_ok_and(|v| v == b"hello");
        assert!(e.open(uid, 2, b"x", &p).is_err(), "replayed");
        good
    }
}
fn texts(all: &[Event]) -> Vec<String> {
    all.iter()
        .filter_map(|e| match e {
            Event::Message {
                what: Payload::Text { text },
                ..
            } => Some(text.clone()),
            _ => None,
        })
        .collect()
}
fn trust(w: &World, slot: u8, uid: i64) -> Trust {
    let all = w.all[&slot].e.who();
    all.iter().find(|p| p.uid == uid).unwrap().trust
}

#[test]
fn a_room_talks_and_the_server_learns_nothing() {
    let mut w = World::new();
    for s in 1..=4 {
        w.come(s, s, "")
    }
    w.run(3000);
    assert!(w.all.values().all(|o| o.e.ready()));
    w.say(1, None, "geheimes Treffen");
    w.say(3, None, "bin dabei");
    for s in 1..=4 {
        assert_eq!(w.heard(s), ["geheimes Treffen", "bin dabei"], "slot {s}");
    }
    for (a, b) in [(1, 2), (2, 1), (4, 3), (3, 1)] {
        assert!(w.voice(a, b), "{a} to {b}")
    }
    for word in ["Treffen", "dabei", "text"] {
        let word = word.as_bytes();
        assert!(!w.wire.windows(word.len()).any(|p| p == word));
    }
}
#[test]
fn whoever_leaves_loses_the_keys_and_newcomers_get_no_old_ones() {
    let mut w = World::new();
    for s in 1..=3 {
        w.come(s, s, "")
    }
    w.run(3000);
    let old = w.all[&1].e.voice.seal(b"x", b"before").unwrap();
    let mut gone = w.go(2);
    w.run(3000);
    let new = w.all[&1].e.voice.seal(b"x", b"after").unwrap();
    assert!(gone.e.open(1, 2, b"x", &old).is_ok());
    assert!(gone.e.open(1, 2, b"x", &new).is_err());
    assert!(w.voice(3, 1) && w.voice(1, 3));
    w.come(4, 4, "");
    w.run(3000);
    let e = &mut w.all.get_mut(&4).unwrap().e;
    assert!(e.open(1, 2, b"x", &old).is_err() && e.open(1, 2, b"x", &new).is_err());
    assert!(w.voice(4, 1) && w.voice(1, 4));
}
#[test]
fn direct_messages_are_for_one() {
    let mut w = World::new();
    for s in 1..=3 {
        w.come(s, s, "")
    }
    w.run(3000);
    w.say(1, Some(2), "nur für dich");
    w.say(2, Some(1), "danke");
    w.say(1, Some(2), "gern");
    assert_eq!(w.heard(2), ["nur für dich", "danke", "gern"]);
    assert_eq!(w.heard(1), w.heard(2));
    assert!(w.heard(3).is_empty());
    // Even with the server's help, the third one cannot open it.
    let now = w.now;
    let what = Payload::Text { text: "x".into() };
    let one = &mut w.all.get_mut(&1).unwrap().e;
    let m = one.say(what, Some((2, 2)), now).unwrap();
    let d = [&[1, 2][..], &[0, 0, 0, 9], &m[2..]].concat();
    assert!(w.all.get_mut(&3).unwrap().e.receive(15, &d, now).is_err());
    let two = &mut w.all.get_mut(&2).unwrap().e;
    two.receive(15, &d, now).unwrap();
    assert!(two.receive(15, &d, now).is_err(), "replayed");
}
#[test]
fn whispers_are_for_one() {
    let mut w = World::new();
    for s in 1..=3 {
        w.come(s, s, "")
    }
    w.run(3000);
    let now = w.now;
    let s = w.all.get_mut(&1).unwrap().e.whisper(2, 2, now).unwrap();
    w.run(200);
    let p = s.seal(b"y", b"psst").unwrap();
    let open = |w: &mut World, slot, p: &[u8]| {
        let e = &mut w.all.get_mut(&slot).unwrap().e;
        e.open_whisper(1, b"y", p).ok()
    };
    assert_eq!(open(&mut w, 2, &p).unwrap(), b"psst");
    assert!(open(&mut w, 2, &p).is_none() && open(&mut w, 3, &p).is_none());
    // Whispering again goes on counting. The same key and count would be fatal.
    let again = w.all.get_mut(&1).unwrap().e.whisper(2, 2, now).unwrap();
    w.run(200);
    let q = again.seal(b"y", b"psst").unwrap();
    assert_ne!(p, q);
    assert_eq!(open(&mut w, 2, &q).unwrap(), b"psst");
}
#[test]
fn history_is_for_members_from_their_first_visit_on() {
    let mut w = World::new();
    w.come(1, 1, "");
    w.come(2, 2, "");
    w.run(3000);
    w.say(1, None, "früher");
    let away = w.go(2);
    w.run(2000);
    w.say(1, None, "währenddessen");
    // Known here: gets what was missed.
    w.come(2, 2, &away.e.memory());
    w.run(3000);
    assert_eq!(w.heard(2), ["früher", "währenddessen"]);
    // Never seen before: nothing from before, everything afterwards.
    w.come(3, 3, "");
    w.run(3000);
    assert!(w.heard(3).is_empty());
    assert_eq!(w.all[&3].e.locked(), 2);
    w.say(2, None, "willkommen");
    let third = w.go(3);
    w.run(2000);
    w.say(1, None, "schon weg?");
    w.come(3, 3, &third.e.memory());
    w.run(3000);
    assert_eq!(w.heard(3), ["willkommen", "schon weg?"]);
}
#[test]
fn history_survives_an_empty_room() {
    let mut w = World::new();
    w.come(1, 1, "");
    w.run(2000);
    w.say(1, None, "Notiz");
    let one = w.go(1);
    w.run(1000);
    w.come(1, 1, &one.e.memory());
    w.run(2000);
    assert_eq!(w.heard(1), ["Notiz"]);
    // The server cannot change what it keeps.
    let (_, page) = w.kept[0].clone();
    let one = w.go(1);
    for i in (0..page.len()).step_by(37) {
        let mut bad = page.clone();
        bad[i] ^= 1;
        w.kept = vec![(1, bad)];
        w.come(1, 1, &one.e.memory());
        w.run(1000);
        assert!(w.heard(1).is_empty(), "byte {i}");
        w.go(1);
    }
}
#[test]
fn another_device_under_a_known_number_is_noticed() {
    let mut w = World::new();
    w.come(1, 1, "");
    w.come(2, 2, "");
    w.run(3000);
    assert_eq!(trust(&w, 1, 2), Trust::New);
    let n = w.all[&1].e.number(2).unwrap();
    assert_eq!(Some(n), w.all[&2].e.number(1));
    let e = &mut w.all.get_mut(&1).unwrap().e;
    e.check(2, true).unwrap();
    assert_eq!(trust(&w, 1, 2), Trust::Checked);
    w.say(1, None, "vertraulich");
    w.go(2);
    w.run(2000);
    // The server lets somebody else in as number 2.
    let device = pair(&[77; 32]);
    let mut e = Engine::new(device.public_key().as_ref(), true, "").unwrap();
    let what = e.introduce(2, "P2", w.now);
    e.certify(device.sign(&what).as_ref()).unwrap();
    e.enter(1, w.now);
    for (id, page) in &w.kept {
        let m = [&id.to_be_bytes()[..], page].concat();
        e.receive(44, &m, w.now).unwrap();
    }
    let one = One {
        e,
        key: [77; 32],
        uid: 2,
        seen: vec![],
        parts: Parts::default(),
    };
    w.all.insert(2, one);
    w.present();
    w.run(3000);
    assert_eq!(trust(&w, 1, 2), Trust::Changed);
    assert!(w.all[&1].seen.iter().any(|e| matches!(
        e,
        Event::Warning {
            uid: 2,
            changed: true,
            ..
        }
    )));
    // It gets none of the old keys.
    assert!(w.heard(2).is_empty());
    assert_eq!(w.all[&2].key, [77; 32]);
}
#[test]
fn a_hidden_member_is_thrown_out() {
    let mut w = World::new();
    w.come(1, 1, "");
    w.come(2, 2, "");
    w.come(3, 3, "");
    w.run(3000);
    // The server hides number 3 from the others but keeps passing on.
    for s in [1, 2] {
        let now = w.now;
        w.all.get_mut(&s).unwrap().e.people(vec![1, 2], now)
    }
    for _ in 0..20 {
        w.now += 100;
        let now = w.now;
        w.all.get_mut(&1).unwrap().e.tick(now).unwrap();
        w.all.get_mut(&2).unwrap().e.tick(now).unwrap();
        for m in w.all.get_mut(&1).unwrap().e.outbox() {
            w.room.leave(3);
            w.serve(1, m)
        }
    }
    let p = w.all[&1].e.voice.seal(b"x", b"secret").unwrap();
    let e = &mut w.all.get_mut(&3).unwrap().e;
    assert!(e.open(1, 2, b"x", &p).is_err());
    assert!(w.voice(1, 2));
}
#[test]
fn keys_are_renewed_and_reconnects_replace_the_old_self() {
    let mut w = World::new();
    for s in 1..=3 {
        w.come(s, s, "")
    }
    w.run(3000);
    let before = w.all[&1].e.voice_key().unwrap();
    w.run(11 * 60 * 1000);
    let after = w.all[&1].e.voice_key().unwrap();
    assert_ne!(before.1, after.1);
    assert!(w.voice(1, 2) && w.voice(3, 1));
    // Back at once in another slot, while the old one is still in the group.
    let old = w.go(2);
    w.now += 50;
    w.come(9, 2, &old.e.memory());
    w.run(4000);
    assert!(w.voice(9, 1) && w.voice(1, 9) && w.voice(3, 9));
    w.say(9, None, "wieder da");
    w.say(1, Some(9), "gut");
    assert_eq!(w.heard(9), ["wieder da", "gut"]);
}
#[test]
fn a_full_room_works() {
    let mut w = World::new();
    for s in 1..=24 {
        w.come(s, s, "")
    }
    w.run(6000);
    assert!(w.all.values().all(|o| o.e.ready()));
    w.say(24, None, "voll");
    assert!((1..=24).all(|s| w.heard(s) == ["voll"]));
    assert!(w.voice(24, 1) && w.voice(1, 24));
}
#[test]
fn only_sound_content_is_sent() {
    let mut w = World::new();
    w.come(1, 1, "");
    w.run(2000);
    let file = FileRef {
        token: "zz".into(),
        name: "a".into(),
        size: 1,
        key: None,
    };
    let now = w.now;
    let e = &mut w.all.get_mut(&1).unwrap().e;
    for bad in [
        Payload::Text { text: " ".into() },
        Payload::Text {
            text: "a\u{7}".into(),
        },
        Payload::Keys { keys: vec![] },
        Payload::File { file },
    ] {
        assert!(e.say(bad, None, now).is_err())
    }
}
