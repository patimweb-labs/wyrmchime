// Keys and everything sealed with them. The work is done by the same code as
// in the app (keys_bg.wasm). The server passes on what it cannot read.
import { S, send, toast, t, u32, hex, identity, keep, remember, handle, arrived, place, drawChat, draw, clock, unsentFailed, wrapped, TEXTLINK, store, people } from './app.js';
import init, { Keys, Sealing, Opening, piece, tag, sealed_size } from './keys.js';

const VOICE = 2;
const now = () => Date.now();
const unhex = s => Uint8Array.from(s.match(/../g) || [], x => parseInt(x, 16));
export const K = { e: null, busy: false, device: null, memory: '', entered: '', room: 0, seen: new Set(), waiting: [], parcels: new Map(), gifs: [], agreed: false, handed: -1, starter: false, whisper: 0, who: new Map(), locked: 0, complained: 0 };
const inbox = [];
let loading;
/// Has to be done before the first connection.
export async function prepare() {
  await (loading ||= init({ module_or_path: 'keys_bg.wasm' }).catch(e => { loading = null; throw e; }));
  const pair = await identity();
  K.device = { pair, key: new Uint8Array(await crypto.subtle.exportKey('raw', pair.publicKey)) };
  K.memory = await remember() || '';
}
/// Messages wait while the browser signs.
export function take(kind, d) {
  if (K.busy) inbox.push([kind, d]); else handle(kind, d);
}
export function drop() {
  K.e?.free(); K.e = null;
  inbox.length = 0;
  Object.assign(K, { busy: false, entered: '', agreed: false, handed: -1, starter: false, whisper: 0, waiting: [], who: new Map(), locked: 0 });
  K.parcels.clear(); K.gifs = [];
}
export function arm() {
  drop();
  try { K.e = new Keys(K.device.key, K.memory); } catch {
    K.e = new Keys(K.device.key, '');
    toast(t('Die gemerkten Schlüssel waren unlesbar. Bitte Sicherheitsnummern neu vergleichen.'));
  }
}
/// The own person appeared somewhere, perhaps with a new name.
export function settle() {
  const me = S.people.get(S.me);
  if (!me || !K.e) return;
  const here = S.room + ' ' + me.name;
  if (K.entered !== here) {
    if (K.room !== S.room) K.seen.clear();
    K.entered = here; K.room = S.room;
    K.waiting = []; K.parcels.clear(); K.gifs = []; K.locked = 0; K.starter = false;
    agree(false);
    const e = K.e, what = e.introduce(me.uid, me.name, now());
    K.busy = true;
    crypto.subtle.sign('Ed25519', K.device.pair.privateKey, what).then(s => {
      if (K.e !== e) return;
      e.certify(new Uint8Array(s));
      e.enter(S.room, now());
      gathered();
    }).catch(() => toast(t('Schlüssel') + ': ' + t('Dieser Browser kann die Anmeldung nicht. Bitte aktualisiere ihn.'))).finally(() => {
      if (K.e !== e) return;
      K.busy = false;
      while (inbox.length && !K.busy) handle(...inbox.shift());
      news();
    });
    return;
  }
  gathered();
}
export function gathered() {
  if (!K.e || K.busy) return;
  K.e.people(Float64Array.from([...S.people.values()].map(p => p.uid)), now());
  look();
}
function look() {
  K.who = new Map(JSON.parse(K.e.who()).map(w => [w.uid, w]));
  people();
}
/// Something sealed from the server.
export function sealed(kind, d) {
  if (!K.e) return;
  try { K.e.receive(kind, d, now()); } catch {
    if ((kind === 4 || kind === 15) && now() - K.complained > 30000) {
      K.complained = now();
      toast(t('Eine Nachricht ließ sich nicht entschlüsseln.'));
    }
  }
  news();
}
function news() {
  if (!K.e) return;
  const all = JSON.parse(K.e.news());
  for (const m of K.e.outbox()) send(m);
  const locked = K.e.locked();
  let drawn = K.locked !== locked;
  K.locked = locked;
  for (const n of all) switch (n.e) {
    case 'message': show(n); break;
    case 'keep': K.memory = K.e.memory(); keep(K.memory).catch(() => toast(t('Schlüssel nicht gespeichert'))); break;
    case 'ready': S.sealed = n.on; look(); draw(); break;
    case 'people': look(); break;
    case 'warning': toast(`${t(n.changed ? 'Neues Gerät unter bekannter Nummer, Sicherheitsnummer vergleichen' : 'Ein anderes Gerät benutzt einen bekannten Namen')}: ${n.name}`); break;
  }
  if (drawn) drawChat();
}
function show({ id, uid, name, to, at, what }) {
  if (K.seen.has(id)) return;
  K.seen.add(id);
  const mine = uid === S.uid, kind = !to ? 'room' : mine ? 'to' : 'from', side = kind === 'to' ? to : uid;
  if (kind === 'to') name = [...S.people.values()].find(p => p.uid === to)?.name || '?';
  const other = m => m.id && (kind === 'room' ? m.kind === 'room' : m.kind !== 'room' && m.kind !== 'sys' && m.uid === side);
  const find = n => S.chat.find(m => m.id === n && other(m));
  switch (what.t) {
    case 'text':
      if (mine) {
        arrived(to, what.text, at !== null);
        const link = what.text.match(TEXTLINK)?.[0];
        if (at === null && link && store.get('previews', false)) send(26, [id >>> 24, id >>> 16 & 255, id >>> 8 & 255, id & 255], link);
      }
      place({ kind, id, uid: side, name, text: what.text, time: clock(at) }, mine || at !== null);
      break;
    case 'file': {
      const f = what.file;
      place({ kind, id, uid: side, name, text: '', time: clock(at), file: { token: f.token, name: f.name, size: f.size, key: f.key } }, mine || at !== null);
      break;
    }
    case 'react': {
      const m = find(what.id);
      if (!m) break;
      const marks = (m.marks || []).map(([e, who]) => [e, [...who]]), one = marks.find(x => x[0] === what.emoji);
      if (!one) { if (marks.length < 12) marks.push([what.emoji, [uid]]); } else if (one[1].includes(uid)) one[1] = one[1].filter(u => u !== uid); else one[1].push(uid);
      m.marks = marks.filter(x => x[1].length);
      drawChat();
      break;
    }
    case 'card': {
      // Only the author of the link, and only for this link.
      const m = find(what.id);
      if (m && (m.kind === 'to' ? mine : m.uid === uid) && m.text.includes(what.card.url)) { m.card = what.card; drawChat(); }
      break;
    }
  }
}
/// The server rolled. It knows the result, so this one is not sealed.
export function rolled(d) {
  const id = u32(d.subarray(2)), text = new TextDecoder().decode(d.subarray(6));
  if (K.seen.has(id) || !text.startsWith('\u0002')) return;
  K.seen.add(id);
  const mine = d[0] === S.me, kind = !d[1] ? 'room' : mine ? 'to' : 'from', p = S.people.get(kind === 'to' ? d[1] : d[0]) || { uid: 0, name: '?' };
  if (mine) arrived(d[1] ? p.uid : 0, text);
  place({ kind, id, uid: p.uid, name: p.name, text, time: clock() }, mine);
}
const dice = s => /^\s*\/(w\s*\d|(w|r|wurf|roll)(?![a-z]))/i.test(s);
/// Text to the room (0) or one person. Dice go to the server.
export function write(slot, text) {
  if (dice(text)) wrapped(slot, 42, slot, text); else say(slot, { t: 'text', text });
}
/// Seals it as soon as the keys are there.
export function say(slot, what) {
  K.waiting.push({ at: now(), slot, uid: slot ? S.people.get(slot)?.uid : 0, room: S.room, what });
  flush();
}
function flush() {
  for (const w of K.waiting.splice(0)) {
    const valid = S.ready && !S.lost && w.room === S.room && w.uid !== undefined && (!w.slot || S.people.get(w.slot)?.uid === w.uid);
    if (valid && K.e && !K.busy) try {
      wrapped(w.slot, K.e.say(JSON.stringify(w.what), w.slot, w.uid, now()));
      continue;
    } catch { /* no keys yet */ }
    if (valid && now() - w.at < 10000) { K.waiting.push(w); continue; }
    if (w.what.t === 'text') { unsentFailed(w.uid, w.what.text); toast(t('Nicht gesendet: Es fehlen noch Schlüssel.')); }
    if (w.what.t === 'file') toast(`${t('Datei nicht gesendet')}: ${w.what.file.name}`);
  }
}
const slotOf = uid => [...S.people].find(p => p[1].uid === uid)?.[0];
const back = m => m.kind === 'room' ? 0 : slotOf(m.uid);
export function react(m, emoji) {
  const to = back(m);
  if (to !== undefined) say(to, { t: 'react', id: m.id, emoji });
}
/// The server looked at the link that was shown to it.
export function found(id, card) {
  const m = S.chat.find(m => m.id === id), to = m && back(m);
  if (to !== undefined && (m.kind === 'to' || m.uid === S.uid)) say(to, { t: 'card', id, card });
}
// ---- Files
export const sealedSize = n => sealed_size(n);
/// Sealed piece by piece, so that a large file does not have to fit in memory.
export async function sealFile(file) {
  const key = crypto.getRandomValues(new Uint8Array(32)), s = new Sealing(key), n = piece(), out = [];
  let held = [], size = 0;
  try {
    for (let at = 0; at < file.size; at += n) {
      const p = s.piece(new Uint8Array(await file.slice(at, at + n).arrayBuffer()), at + n >= file.size);
      held.push(p); size += p.length;
      if (size > 8e6) { out.push(new Blob(held)); held = []; size = 0; }
    }
  } finally { s.free(); }
  return { key: hex(key), blob: new Blob([...out, ...held]) };
}
/// Nothing is shown that was not checked before.
export async function openFile(response, f, type) {
  const o = new Opening(unhex(f.key)), n = piece() + tag(), total = sealed_size(f.size), out = [];
  try {
    const all = await response.blob();
    if (all.size !== total) throw 0;
    for (let at = 0; at < total; at += n) out.push(o.piece(new Uint8Array(await all.slice(at, at + n).arrayBuffer()), at + n >= total));
  } finally { o.free(); }
  return new Blob(out, { type });
}
/// An own file lies on the server. Now the others learn how to open it.
export function delivered(d) {
  const token = hex(d.subarray(0, 16)), p = K.parcels.get(token);
  K.parcels.delete(token);
  const size = Number(new DataView(d.buffer, d.byteOffset + 16, 8).getBigUint64(0));
  const to = p || K.gifs.shift();
  if (!to) return;
  const file = p ? { token, name: p.name, size: p.size, key: p.key } : { token, name: new TextDecoder().decode(d.subarray(24)), size, key: null };
  if (to.room !== S.room || to.slot && S.people.get(to.slot)?.uid !== to.uid) { toast(`${t('Datei nicht gesendet')}: ${file.name}`); return; }
  say(to.slot, { t: 'file', file });
}
// ---- Voice and pictures
export function voice(seq, data) {
  if (!K.e) return;
  const room = S.whisper ? S.room | 128 : S.room, about = new Uint8Array([room, seq >> 8, seq & 255]);
  // Without keys silence, never an open voice.
  const s = S.whisper ? K.whisper === S.whisper ? K.e.seal_whisper(S.people.get(S.whisper)?.uid ?? 0, about, data) : undefined : K.e.seal(VOICE, about, data);
  if (s) send(2, room, S.whisper ? [S.whisper] : [], about.subarray(1), s);
}
export function hear(d) {
  const uid = S.people.get(d[0])?.uid;
  if (!K.e || uid === undefined) return;
  const about = d.subarray(1, 4), data = d.subarray(4);
  return d[1] & 128 ? K.e.open_whisper(uid, about, data) : K.e.open(uid, VOICE, about, data);
}
export function sealPicture(head, data) { return K.e?.seal(head[1], head, data); }
export function openPicture(d) {
  const uid = S.people.get(d[0])?.uid;
  return K.e && uid !== undefined ? K.e.open(uid, d[2], d.subarray(1, 6), d.subarray(6)) : undefined;
}
/// False if there are no keys for this person yet.
export function beginWhisper(slot) {
  K.whisper = 0;
  try { K.e.whisper(slot, S.people.get(slot).uid, now()); K.whisper = slot; } catch { toast(t('Flüstern geht noch nicht: Es fehlen Schlüssel.')); }
  news();
  return K.whisper === slot;
}
// ---- Transcript
/// With the consent the server gets the key of the own voice, else never.
export function agree(on) {
  if (K.agreed && !on) send(23, 0);
  K.agreed = on; K.handed = -1;
}
export function transcribing(state) {
  if (state !== 1) agree(false); else if (K.starter) { K.starter = false; agree(true); }
}
export const number = uid => K.e?.number(uid);
export function check(uid, good) { try { K.e.check(uid, good); } catch { /* just left */ } news(); }
setInterval(() => {
  if (!K.e || K.busy || !S.ready) return;
  try { K.e.tick(now()); } catch { /* starts over by itself */ }
  news();
  if (K.agreed && S.transcript === 1) {
    const k = K.e.voice_key();
    if (k && k[0] !== K.handed) { K.handed = k[0]; send(23, 1, k); }
  }
  flush();
}, 100);
