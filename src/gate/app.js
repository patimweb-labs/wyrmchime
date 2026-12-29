// Browser client. Speaks the same messages as the app, over one WebSocket.
import { emojiMenu, diceMenu, reactMenu, jumbo, effect, gifsFound, endWhisper, whisper, relocate, profile, admin, newRoom, drawTranscript, deck, sounds, dress, settings, cameraDialog, shareDialog, hold, keyName, refresh } from './extra.js';
import { K, prepare, take, drop, arm, settle, gathered, sealed, rolled, write, react, found, sealedSize, sealFile, openFile, delivered, voice, hear, sealPicture, openPicture, transcribing, agree } from './sealed.js';
const LOBBY = 33, SCREEN = 0, CAM = 1;
const CAMERA = 8, RECEIVES = 16, AGREES = 32, NO_VIDEO = 256, SILENT = 16, MUTE = 8;
const $ = (s, r = document) => r.querySelector(s);
const enc = new TextEncoder(), dec = new TextDecoder();
const text = b => dec.decode(b), json = b => JSON.parse(dec.decode(b));
const hex = b => [...b].map(x => x.toString(16).padStart(2, '0')).join('');
const u32 = b => (b[0] * 2 ** 24) + (b[1] << 16) + (b[2] << 8) + b[3];
const sleep = ms => new Promise(r => setTimeout(r, ms));
const store = {
  get(k, d) { try { return JSON.parse(localStorage.getItem(k)) ?? d } catch { return d } },
  set(k, v) { try { localStorage.setItem(k, JSON.stringify(v)) } catch { /* private window */ } },
};
/// Builds elements. Text only ever becomes text, never HTML.
function h(tag, attrs, ...kids) {
  const [name, ...cls] = tag.split('.');
  const e = document.createElement(name || 'div');
  if (cls.length) e.className = cls.join(' ');
  for (const [k, v] of Object.entries(attrs || {})) {
    if (k.startsWith('on')) e[k] = v;
    else if (v !== undefined && v !== false) e.setAttribute(k, v === true ? '' : v);
  }
  e.append(...kids.flat(9).filter(k => k !== undefined && k !== null && k !== false));
  return e;
}
const ICONS = {
  ban: 'e051', beer: 'e2cf', check: 'e06c', alert: 'e077', cup: 'e096', crown: 'e1d6', door: 'e3d6', load: 'e0b2', eye: 'e0ba', eyeoff: 'e0bb',
  deaf: 'e629', ears: 'e0f1', checked: 'e1ff', info: 'e0f9', hall: 'e23a', lock: 'e10b', enter: 'e10d', leave: 'e10e', big: 'e113', chat: 'e116', mic: 'e118', micoff: 'e119',
  share: 'e422', shareoff: 'e1dc', clip: 'e12d', send: 'e4f2', sliders: 'e29a', shield: 'e158', swords: 'e2b4', users: 'e1a4', video: 'e1a5', videooff: 'e1a6', x: 'e1b2', captions: 'e3a4', dices: 'e2c5',
  ear: 'e382', copy: 'e09e', trash: 'e18e', plus: 'e13d', ticket: 'e20f', save: 'e14d', play: 'e13c', stop: 'e167', radio: 'e142', refresh: 'e145', smile: 'e164', smileplus: 'e301', music: 'e122', user: 'e19f',
};
const icon = n => h('span.i', { 'aria-hidden': 'true' }, String.fromCodePoint(parseInt(ICONS[n], 16)));

// ---- Language: the table of the app
let words = new Map();
async function language() {
  const rows = (await (await fetch('lang.tsv')).text()).split('\n').map(l => l.split('\t'));
  const all = ['de', 'en', 'fr', 'es', 'it', 'pt', 'nl', 'pl', 'cs', 'ro', 'sv', 'uk'];
  const chosen = store.get('lang', '');
  const mine = all.includes(chosen) ? chosen : navigator.languages.map(l => l.slice(0, 2).toLowerCase()).find(l => all.includes(l)) || 'en';
  document.documentElement.lang = mine;
  words = new Map(mine === 'de' ? [] : rows.map(r => [r[0], r[all.indexOf(mine)]]));
}
const t = (s, ...v) => v.reduce((a, x) => a.replace('{}', () => x), words.get(s) || s);
/// Server texts may carry a value after a colon.
function said(s) {
  if (words.has(s)) return t(s);
  const i = s.indexOf(': ');
  return i > 0 ? t(s.slice(0, i)) + s.slice(i) : s;
}

// ---- Identity: a key that never leaves this browser
function base() {
  return new Promise((ok, bad) => {
    const r = indexedDB.open('wyrmchime', 1);
    r.onupgradeneeded = () => r.result.createObjectStore('keys');
    r.onsuccess = () => ok(r.result);
    r.onerror = () => bad(r.error);
  });
}
async function identity() {
  const run = await vault();
  let pair = await run('readonly', s => s.get('device'));
  if (!pair) {
    pair = await crypto.subtle.generateKey('Ed25519', false, ['sign', 'verify']);
    await run('readwrite', s => s.put(pair, 'device'));
  }
  return pair;
}
/// What this browser knows about the devices of the others, and older keys.
const remember = async () => (await vault())('readonly', s => s.get('memory'));
const keep = async m => (await vault())('readwrite', s => s.put(m, 'memory'));
async function vault() {
  const db = await base();
  return (mode, f) => new Promise((ok, bad) => {
    const r = f(db.transaction('keys', mode).objectStore('keys'));
    r.onsuccess = () => ok(r.result);
    r.onerror = () => bad(r.error);
  });
}
// ---- As an app on the phone
const phone = {
  installed: matchMedia('(display-mode: standalone)').matches || navigator.standalone === true,
  // iPads call themselves Macs.
  apple: /iPhone|iPad|iPod/.test(navigator.userAgent) || navigator.platform === 'MacIntel' && navigator.maxTouchPoints > 1,
  offer: null, worker: null, awake: null,
  start() {
    // An iPhone gives the installed app a memory of its own. Without this file
    // it keeps the whole address, so the invitation comes along.
    if (!this.apple) document.head.append(h('link', { rel: 'manifest', href: 'app.webmanifest' }));
    navigator.serviceWorker?.register('sw.js').then(r => { this.worker = r; }, () => {});
    addEventListener('beforeinstallprompt', e => { e.preventDefault(); this.offer = e; this.draw(); });
    addEventListener('appinstalled', () => { this.offer = null; this.draw(); });
  },
  draw() { $('#install')?.replaceChildren(...this.button()); },
  button() {
    if (this.installed) return [];
    if (this.offer) return [h('button', { type: 'button', onclick: async () => { const o = this.offer; this.offer = null; await o.prompt(); this.draw(); } }, icon('load'), t('Als App installieren'))];
    return this.apple && S.link ? [h('span.dim', {}, t('Als App: erst teilen, dann „Zum Home-Bildschirm“, noch vor dem Beitreten.'))] : [];
  },
  /// Tells about messages while another app is in front.
  tell(title, body) {
    if (!document.hidden || !store.get('notify', false) || window.Notification?.permission !== 'granted') return;
    this.worker?.showNotification(title, { body: body.slice(0, 200), icon: 'icon-192.png', tag: 'chat', renotify: true });
  },
  async notify(on) {
    if (on && await window.Notification?.requestPermission() !== 'granted') { toast(t('Der Browser erlaubt keine Benachrichtigungen.')); return false; }
    store.set('notify', on);
    return on;
  },
  /// The screen stays on as long as there are pictures.
  async light(on) {
    if (!on) { this.awake?.release().catch(() => {}); this.awake = null; return; }
    if (this.awake && !this.awake.released || document.hidden) return;
    this.awake = await navigator.wakeLock?.request('screen').catch(() => null);
  },
};
async function proof(nonce, link) {
  const pair = await identity();
  const key = new Uint8Array(await crypto.subtle.exportKey('raw', pair.publicKey));
  const what = new Uint8Array([...enc.encode('Wyrmchime-Web-v1'), ...nonce]);
  const sign = new Uint8Array(await crypto.subtle.sign('Ed25519', pair.privateKey, what));
  return new Uint8Array([...key, ...sign, ...enc.encode(link)]);
}

// ---- State
export const S = {
  ws: null, ready: false, lost: false, me: 0, uid: 0, room: LOBBY, rooms: {}, people: new Map(), chat: [],
  muted: true, deaf: false, away: false, speaking: new Map(), whispers: new Map(), gains: new Map(), source: 0, viewers: 0, watching: false,
  camera: false, sharing: false, transcript: 3, declined: false, dm: 0, rtt: 0, unread: 0,
  name: store.get('name', ''), link: '', tries: 0, back: null, quiet: 0, unsent: [],
  whisper: 0, sealed: false, talking: false, giphy: false, reading: false, lines: [], links: [], made: '', log: [], backup: null, packing: false,
};
const send = (...parts) => {
  if (S.ws?.readyState !== 1) return;
  const all = parts.map(p => typeof p === 'string' ? enc.encode(p) : typeof p === 'number' ? [p] : p);
  const m = new Uint8Array(all.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of all) { m.set(p, at); at += p.length; }
  S.ws.send(m);
};
// Keep the recipient of a draft, chooser or pending file stable.
let targetVersion = 0;
function target(slot, force = false) {
  if (!force && S.dm === slot) return;
  targetVersion++;
  S.dm = slot;
  const input = $('.write textarea');
  if (input) { input.value = ''; input.style.height = ''; }
}
// After a broken connection a message for the room may wait, one for a person may not.
function resetRoom(lost = false) {
  if (lost && !S.dm) targetVersion++; else target(0, true);
  files.waiting.clear();
  // Without the person a whisper would reach everybody.
  if (S.whisper) { S.whisper = 0; S.muted = true; }
  S.talking = false; S.lines = []; S.reading = false;
  S.gains.clear(); S.whispers.clear(); S.speaking.clear();
  S.source = 0; S.watching = false;
}
// The server returns what it accepted. Whatever is missing when the connection
// breaks can be sent again, but never on its own: it could appear twice.
const sameText = (sent, shown) => sent === shown || sent.startsWith('/') && shown.startsWith('\u0002');
function arrived(uid, shown, before) {
  // From the history: it did arrive, only the answer was lost.
  if (before) {
    const n = S.unsent.findIndex(m => m.failed && !m.uid && m.room === S.room && sameText(m.text, shown));
    if (n >= 0) S.unsent.splice(n, 1);
    drawUnsent();
    return;
  }
  const i = S.unsent.findIndex(m => !m.failed && m.uid === uid && sameText(m.text, shown));
  if (i >= 0) S.unsent = S.unsent.filter((m, j) => m.failed || j > i);
  drawUnsent();
}
function say(text) {
  const uid = S.dm ? S.people.get(S.dm)?.uid : 0;
  S.unsent.push({ room: S.room, uid, text, at: Date.now(), failed: false });
  if (S.unsent.length > 50) S.unsent.shift();
  write(S.dm, text);
}
function unsentFailed(uid, text) {
  const m = S.unsent.find(m => !m.failed && m.uid === uid && m.text === text);
  if (m) m.failed = true;
  drawUnsent();
}
function unsentTo(m) {
  if (!S.ready || S.lost) return;
  return m.uid ? [...S.people].find(p => p[1].uid === m.uid)?.[0] : m.room === S.room ? 0 : undefined;
}
function drawUnsent() {
  const now = Date.now();
  S.unsent = S.unsent.filter(m => m.failed || now - m.at < 30000);
  const box = $('#unsent');
  if (!box) return;
  const drop = m => { S.unsent = S.unsent.filter(o => o !== m); drawUnsent(); };
  box.replaceChildren(...S.unsent.filter(m => m.failed || now - m.at > 2000).slice(0, 4).map(m => {
    const slot = unsentTo(m);
    const again = button('', 'send', t('Erneut senden'), () => {
      const old = S.dm; S.dm = slot; say(m.text); S.dm = old; drop(m);
    });
    again.disabled = slot === undefined;
    return h('div.unsent', {}, icon(m.failed ? 'alert' : 'send'), h('b', {}, t(m.failed ? 'Nicht angekommen' : 'Wird gesendet …')), h('span', {}, m.text),
      m.failed && again, m.failed && button('.plain', 'x', t('Verwerfen'), () => drop(m)));
  }));
}
setInterval(() => { if (S.unsent.length) drawUnsent(); }, 1000);
function wrapped(slot, ...parts) {
  if (!S.ready || S.lost) return;
  const uid = slot ? S.people.get(slot)?.uid : 0;
  if (!Number.isSafeInteger(uid) || (slot && uid <= 0)) return;
  if (!S.scoped) return send(...parts);
  const bytes = new DataView(new ArrayBuffer(8));
  bytes.setBigInt64(0, BigInt(uid));
  send(40, S.room, new Uint8Array(bytes.buffer), ...parts);
}
const state = () => send(16, S.muted | S.deaf << 1 | S.away << 2);
const myself = () => S.people.get(S.me) || { state: 0, rights: 0, name: S.name, uid: S.uid };
const inCall = () => S.ready && S.room !== LOBBY;
const roomName = id => {
  const r = S.rooms[id];
  return id === LOBBY ? t('Vorhalle') : r ? t(r.name) : '';
};

// ---- Connection
let attempt = 0;
async function connect() {
  const mine = ++attempt;
  try { await prepare(); } catch { fail(t('Dieser Browser kann die Anmeldung nicht. Bitte aktualisiere ihn.')); return; }
  if (mine !== attempt) return;
  const url = location.origin.replace(/^http/, 'ws') + location.pathname.replace(/[^/]*$/, '') + 'ws';
  const ws = S.ws = new WebSocket(url);
  ws.binaryType = 'arraybuffer';
  let first = true;
  ws.onmessage = async ({ data }) => {
    const m = new Uint8Array(data);
    if (ws === S.ws) S.quiet = 0;
    if (first) {
      first = false;
      try {
        ws.send(await proof(m, S.link));
      } catch {
        fail(t('Dieser Browser kann die Anmeldung nicht. Bitte aktualisiere ihn.'));
        ws.close();
      }
      return;
    }
    if (ws === S.ws) take(m[0], m.subarray(1));
  };
  ws.onclose = e => gone(ws, e);
}
function gone(ws, e) {
    if (ws !== S.ws) return;
    S.ws = null;
    drop(); S.sealed = false;
    // The server decided this. Anything else was an accident.
    if (e.code === 1008) { leave(e.reason ? said(e.reason) : t('Die Verbindung wurde getrennt.')); return; }
    if (S.ready || S.back) {
      S.back ||= { room: S.room, muted: S.muted || S.whisper > 0, since: Date.now() };
      if (Date.now() - S.back.since > 600000) { leave(t('Die Verbindung wurde getrennt.')); return; }
      for (const m of S.unsent) m.failed = true;
      resetRoom(true); S.scoped = false;
      S.lost = true; S.ready = false; S.me = 0; S.people.clear();
      stopVideo(); stopCamera(); stopShare(); audio.stop();
      draw();
      setTimeout(() => { if (S.lost && !S.ws) connect(); }, [1000, 2000, 4000, 8000, 15000][Math.min(S.tries++, 4)]);
    } else fail(t('Der Server nimmt keine Verbindung an.'));
}
function leave(why) {
  attempt++;
  files.stop();
  S.unsent = [];
  resetRoom(); S.scoped = false;
  const ws = S.ws;
  S.ws = null;
  drop(); S.sealed = false;
  ws?.close();
  Object.assign(S, { ready: false, lost: false, back: null, me: 0, room: LOBBY, chat: [], dm: 0, tries: 0, muted: true, deaf: false, away: false });
  S.people.clear();
  stopVideo(); stopCamera(); stopShare(); audio.stop();
  login(why);
}
const fail = why => leave(why);
const go = room => send(3, room, S.name);

function handle(kind, d) {
  switch (kind) {
    case 1:
      S.uid = +text(d);
      go(S.back ? S.back.room : LOBBY);
      break;
    case 2: { const sound = hear(d); if (!sound) break; audio.play(d[0], d[1] & 127, sound); if (d[1] & 128) S.whispers.set(d[0], performance.now()); break; }
    case 3: person(d[0], d[1], json(d.subarray(2))); break;
    case 4: case 15: case 41: case 43: case 44: sealed(kind, d); break;
    case 42: rolled(d); break;
    case 5:
      if (S.whisper === d[0]) { endWhisper(); toast(t('Die Person ist weg. Dein Mikrofon ist aus.')); }
      S.people.delete(d[0]); S.speaking.delete(d[0]); audio.forget(d[0]); forget(d[0], CAM); gathered();
      if (S.dm === d[0]) target(0);
      draw(); break;
    case 8: {
      const s = said(text(d));
      toast(s);
      S.chat.push({ kind: 'sys', id: 0, text: s, time: clock() });
      if (S.back && !S.me && S.back.room !== LOBBY) { S.back.room = LOBBY; go(LOBBY); }
      drawChat(); break;
    }
    case 10: S.muted = true; state(); draw(); break;
    case 11: share(d[0], d[1]); break;
    case 12: picture(d); break;
    case 13: S.rooms = json(d); drawRooms(); refresh(); break;
    case 19: (d[0] === CAM ? sendCam : sendScreen)?.key(); break;
    case 22: S.transcript = d[0]; transcribing(d[0]); if (d[0] !== 1) S.declined = false; drawNotes(); drawTranscript(); break;
    case 23: {
      const line = json(d);
      // Passages are finished in a different order than begun.
      let i = S.lines.length;
      while (i && S.lines[i - 1][2] > line[2]) i--;
      S.lines.splice(i, 0, line);
      if (S.lines.length > 2000) S.lines.shift();
      drawTranscript(); break;
    }
    case 28: effect(d[0], d[1], text(d.subarray(2))); break;
    case 29: gifsFound(json(d)); break;
    case 30: S.giphy = !!(d[0] & 1); break;
    case 33: { const l = text(d); S.made = l.includes('://') ? l : `${location.origin}${location.pathname}#${l}`; refresh(); break; }
    case 34: S.links = json(d); refresh(); break;
    case 36: S.packing = false; S.backup = d.length === 24 ? hex(d.subarray(0, 16)) : null; refresh(); break;
    case 37: S.log = json(d); refresh(); break;
    case 24: files.allowed(d[0], d.subarray(1)); break;
    case 25: delivered(d); break;
    case 26: found(u32(d), json(d.subarray(4))); break;
    case 40: S.scoped = true; break;
    case 32: {
      // Rolls, and what was written before messages were sealed.
      for (const [id, uid, name, at, text] of json(d)) {
        if (uid === S.uid) arrived(0, text, true);
        place({ kind: 'room', id, uid, name, text, time: clock(at), open: !text.startsWith('\u0002') }, true);
      }
      drawChat(true); break;
    }
    case 255: S.rtt = Math.round(performance.now() - new DataView(d.buffer, d.byteOffset, 8).getFloat64(0)); break;
  }
}
setInterval(() => {
  if (!S.ready) return;
  // A browser may take minutes to notice that nobody answers any more.
  if (++S.quiet > 5) { const ws = S.ws; ws?.close(); gone(ws, { code: 1006 }); return; }
  const b = new DataView(new ArrayBuffer(8));
  b.setFloat64(0, performance.now());
  send(255, new Uint8Array(b.buffer));
  const e = $('#rtt'); if (e) e.textContent = S.rtt + ' ms';
}, 3000);

function person(id, room, p) {
  if (!S.me) {
    S.me = id; S.ready = true; S.lost = false; S.tries = 0;
    const back = S.back; S.back = null;
    if (!back || back.room !== room) { S.chat = S.chat.filter(m => back && m.kind === 'sys'); S.muted = true; } else S.muted = back.muted;
    if (S.room !== room) target(0, true);
    S.room = room;
    S.link = ''; history.replaceState(null, '', location.pathname);
    arm();
    state(); send(21, V.receive ? 1 : 0);
    if (room !== LOBBY) audio.start();
    page();
  }
  if (id === S.me && room !== S.room) {
    audio.clearDeck(); resetRoom(); audio.renew(); S.unsent = S.unsent.filter(m => m.failed);
    S.room = room; S.people.clear(); S.speaking.clear(); S.gains.clear(); S.chat = []; S.dm = 0; S.transcript = 3; S.declined = false;
    stopVideo(); stopCamera(); stopShare(); S.source = 0; S.watching = false;
    if (room === LOBBY) { S.muted = true; audio.stop(); state(); } else audio.start().then(() => audio.clear());
    $('.main')?.classList.remove('open');
  }
  if (room === S.room) {
    if (id !== S.me && !(p.state & CAMERA)) forget(id, CAM);
    if (id === S.me && !(p.state & CAMERA) && S.camera && S.people.get(id)?.state & CAMERA) stopCamera();
    if (S.dm === id && S.people.get(id)?.uid !== p.uid) target(0);
    if (S.whisper === id && S.people.get(id)?.uid !== p.uid) endWhisper();
    S.people.set(id, p);
    // Never film on the server's word.
    if (id === S.me && p.state & CAMERA && !S.camera) send(20, 0);
    if (id === S.me) settle(); else gathered();
  }
  draw();
}

// ---- Chat
const clock = at => {
  const d = at ? new Date(at * 1000) : new Date(), time = d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  return d.toDateString() === new Date().toDateString() ? time : d.toLocaleDateString([], { day: '2-digit', month: '2-digit' }) + ' ' + time;
};
function place(m, quiet) {
  if (S.chat.some(o => o.id === m.id)) return;
  let i = S.chat.length;
  // Older ones may be opened later. Notices stay where they are.
  if (S.chat.some(o => o.id > m.id)) { i = S.chat.findLastIndex(o => o.id && o.id < m.id) + 1; }
  S.chat.splice(i, 0, m);
  if (S.chat.length > 200) S.chat.shift();
  if (document.hidden && !quiet) {
    document.title = `(${++S.unread}) Wyrmchime`;
    const s = m.file ? m.file.name : m.text.startsWith('\u0002') ? m.text.split('\u0002').slice(1, 4).filter((_, i) => i !== 1).join(' = ') : m.text;
    phone.tell(m.kind === 'from' ? `${m.name} (${t('Private Nachricht')})` : m.name, s);
  }
  drawChat();
}
document.addEventListener('visibilitychange', () => {
  if (document.hidden) return;
  S.unread = 0; document.title = 'Wyrmchime';
  // A phone cuts the connection in the pocket: do not wait for the next try.
  if (S.lost && !S.ws) connect();
  if (inCall()) audio.wake().catch(() => {});
});
setInterval(() => phone.light(S.ready && (S.watching || S.camera || !!$('.videos canvas'))), 3000);
const HUES = ['#5b4a8a', '#3b5a8f', '#7a4a6a', '#2f6f73', '#8a5a34', '#4d6b3c', '#8a3f4a', '#46618a'];
const face = (name, uid) => paint(h('span.face', {}, [...(name || '?')][0].toUpperCase()), uid);
function paint(e, uid) { e.style.background = HUES[uid % HUES.length]; return e; }
/// Links become clickable, everything else stays text.
function linked(s) {
  // A roll of the server. Nobody can type this sign.
  if (s.startsWith('\u0002')) {
    const [, what, each, total] = s.split('\u0002');
    return [h('span.roll', {}, icon('dices'), h('b', {}, total), `${what} · ${each}`)];
  }
  return s.split(/(https?:\/\/[^\s<>"]+)/).map((p, i) => i % 2 ? h('a', { href: p, target: '_blank', rel: 'noopener noreferrer' }, p) : p);
}
const EMOJI = ['👍', '❤', '😂', '🎉', '🐉'];
const bytes = n => n < 1e6 ? Math.ceil(n / 1e3) + ' kB' : (n / 1e6).toFixed(1) + ' MB';
const blobs = new Map();
function loaded(f, type) {
  if (!blobs.has(f.token)) blobs.set(f.token, fetch('datei/' + f.token).then(async r => {
    if (!r.ok) throw 0;
    return URL.createObjectURL(f.key ? await openFile(r, f, type) : new Blob([await r.arrayBuffer()], { type }));
  }));
  return blobs.get(f.token);
}
const TYPES = { png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', gif: 'image/gif', webp: 'image/webp', mp4: 'video/mp4', m4v: 'video/mp4', mov: 'video/quicktime' };
function attachment(f) {
  const type = TYPES[f.name.split('.').pop().toLowerCase()] || '';
  const gone = () => toast(t('Nicht geladen. Dateien bleiben nur einen Tag.'));
  const save = async () => {
    try { h('a', { href: await loaded(f, 'application/octet-stream'), download: f.name }).click(); } catch { gone(); }
  };
  const row = h('span.file', {}, icon('clip'), h('span', {}, f.name, h('div.dim', {}, bytes(f.size))), h('button.icon', { onclick: save, title: t('Speichern'), 'aria-label': t('Speichern') }, icon('load')));
  if (type.startsWith('image/') && f.size <= 1e7) {
    const img = h('img.shot', { alt: f.name });
    loaded(f, type).then(u => { img.src = u; img.onload = () => bottom(); }, () => img.remove());
    img.onclick = () => { const o = h('div.over', { onclick: () => o.remove() }, h('img', { src: img.src, alt: f.name })); document.body.append(o); };
    return [img, row];
  }
  if (type.startsWith('video/') && f.size <= 3e8) {
    row.append(h('button.icon', { title: t('Abspielen'), 'aria-label': t('Abspielen'), onclick: async () => {
      try { const v = h('video.shot', { controls: true, src: await loaded(f, type) }); row.after(v); v.play(); } catch { gone(); }
    } }, icon('video')));
  }
  return row;
}
const nodes = new Map();
function message(m, first) {
  if (m.kind === 'sys') return h('div.sys', {}, icon('info'), `${m.text} · ${m.time}`);
  const secret = m.kind !== 'room';
  const mark = e => () => react(m, e);
  const e = h('div.msg' + (first ? '.first' : '') + (secret ? '.private' : ''), {},
    first ? face(m.name, m.uid) : h('span'),
    first ? h('div', {}, h('span.who', {}, m.name), h('span.dim', {}, `  #${m.uid} · ${m.time}` + (secret ? ' · ' + t(m.kind === 'to' ? 'privat von dir' : 'privat an dich') : '')), m.open ? h('span.dim', { title: t('Vor der Verschlüsselung geschrieben, der Server konnte es lesen') }, ' ', icon('eye')) : null) : h('span'),
    h('div.body' + (jumbo(m.text) ? '.jumbo' : ''), {}, linked(m.text), m.file ? attachment(m.file) : null,
      m.card && (m.card.title || m.card.site) ? h('a.card', { href: /^https?:/.test(m.card.url) ? m.card.url : '#', target: '_blank', rel: 'noopener noreferrer' }, h('div.dim', {}, m.card.site), m.card.title) : null,
      m.marks?.length ? h('div.marks', {}, m.marks.map(([x, who]) => h('button' + (who.includes(S.uid) ? '.on' : ''), { onclick: mark(x), title: who.map(u => [...S.people.values()].find(p => p.uid === u)?.name || '#' + u).join(', ') }, `${x} ${who.length}`))) : null),
    h('div.react', {}, EMOJI.map(x => h('button', { onclick: mark(x), 'aria-label': x }, x)),
      h('button', { 'data-popup': m.id, title: t('Reagieren'), 'aria-label': t('Reagieren'), onclick: ev => reactMenu(ev.currentTarget, x => mark(x)()) }, icon('smileplus'))));
  e.onclick = ev => { if (ev.target.closest('button,a,img,video')) return; document.querySelectorAll('.tapped').forEach(x => x !== e && x.classList.remove('tapped')); e.classList.toggle('tapped'); };
  return e;
}
let stick = true;
const bottom = () => { const c = $('.chat'); if (c && stick) c.scrollTop = c.scrollHeight; };
function drawChat(all) {
  const c = $('.chat');
  if (!c) return;
  const lock = $('#locked');
  if (lock) { lock.hidden = !K.locked; lock.textContent = K.locked ? t('{} ältere Nachrichten sind verschlüsselt und auf diesem Gerät nicht lesbar.', K.locked) : ''; }
  if (!S.chat.length) {
    c.replaceChildren(h('div.empty', {}, icon('chat'), h('h1', {}, t('Willkommen in der Runde')), h('span.dim', {}, t(inCall() ? 'Für eine private Nachricht einen Namen auswählen.' : 'Hier wird nur geschrieben. Zum Reden wähle einen Sprachraum.'))));
    nodes.clear();
    return;
  }
  // Only what changed is built again, so running videos keep playing.
  const keep = new Set();
  let before;
  const list = S.chat.map(m => {
    const first = !before || before.kind !== m.kind || before.uid !== m.uid || before.time.length !== m.time.length;
    before = m;
    const mark = JSON.stringify([first, m.marks, m.card, m.name]);
    let n = nodes.get(m);
    if (!n || n.mark !== mark) nodes.set(m, n = { mark, e: message(m, first) });
    keep.add(m);
    return n.e;
  });
  for (const m of nodes.keys()) if (!keep.has(m)) nodes.delete(m);
  list.forEach((e, i) => { if (c.children[i] !== e) c.insertBefore(e, c.children[i] || null); });
  while (c.children.length > list.length) c.lastChild.remove();
  if (all) stick = true;
  bottom();
}

// ---- Files
const files = {
  waiting: new Map(), to: new Map(), running: new Set(), n: 0,
  offer(list) {
    for (const f of list) {
      if (!f.size) continue;
      const n = this.n = (this.n + 1) % 256;
      if (this.waiting.has(n)) { toast(t('Bitte kurz warten.')); break; }
      this.waiting.set(n, f);
      const size = new DataView(new ArrayBuffer(8)), slot = S.dm;
      size.setBigUint64(0, BigInt(sealedSize(f.size)));
      this.to.set(n, { slot, uid: slot ? S.people.get(slot)?.uid : 0, room: S.room, name: f.name || 'Bild.png', size: f.size });
      // The server learns how long it is, but not what and for whom.
      send(24, n, new Uint8Array(size.buffer));
    }
  },
  async allowed(n, token) {
    const f = this.waiting.get(n), to = this.to.get(n);
    this.waiting.delete(n); this.to.delete(n);
    // Without a token the server has already said why not.
    if (!f || token.length !== 16) return;
    const x = new XMLHttpRequest(), bar = h('progress', { max: 1, value: 0 });
    const row = h('div.unsent', {}, icon('clip'), h('span', {}, f.name), bar, button('.plain', 'x', t('Senden abbrechen'), () => { if (x.readyState) x.abort(); else { this.running.delete(x); row.remove(); } }));
    this.running.add(x);
    $('#sending')?.append(row);
    x.upload.onprogress = e => { if (e.total) bar.value = e.loaded / e.total; };
    x.onloadend = () => {
      this.running.delete(x); row.remove();
      if (x.status < 200 || x.status > 299) toast(`${t('Datei nicht gesendet')}: ${f.name}`);
    };
    const name = hex(token);
    try {
      const { key, blob } = await sealFile(f);
      if (!this.running.has(x)) return;
      K.parcels.set(name, { ...to, key });
      x.open('PUT', 'datei/' + name);
      x.send(blob);
    } catch { x.onloadend(); }
  },
  stop() { for (const x of this.running) x.abort(); this.running.clear(); },
};

// ---- Sound
const audio = {
  ctx: null, ready: null, mix: null, mic: null, stream: null, enc: null, tried: 0, seq: 0, dec: new Map(), hang: 0, level: 0, busy: null, problem: '',
  testing: false, samples: null, done: null, raw: false,
  set: { device: store.get('mic', ''), gate: store.get('gate', -48), gain: 1, auto: true, echo: true, denoise: true, bitrate: 32000, out: '', volume: 1, music: 0.5, ptt: false, key: 'F8', ...store.get('audio', {}) },
  /// Called from a click, so the browser lets sound out.
  async wake() {
    this.ready ||= this.build().catch(e => { this.ready = null; throw e; });
    await this.ready;
    await this.ctx.resume();
  },
  async build() {
    const ctx = this.ctx = new AudioContext({ sampleRate: 48000, latencyHint: 'interactive' });
    await ctx.audioWorklet.addModule('worklet.js');
    this.out = ctx.createGain(); this.out.connect(ctx.destination);
    this.music = ctx.createGain(); this.music.connect(this.out);
    this.mix = new AudioWorkletNode(ctx, 'mix', { numberOfInputs: 0, outputChannelCount: [2] });
    this.mix.connect(this.out);
    // The microphone and the own sounds, 20 ms at a time.
    this.mic = new AudioWorkletNode(ctx, 'mic', { numberOfInputs: 2, numberOfOutputs: 0, channelCount: 1, channelCountMode: 'explicit' });
    this.mic.port.onmessage = ({ data }) => this.feed(...data);
    this.music.connect(this.mic, 0, 1);
    this.apply();
    if (this.set.out) await ctx.setSinkId?.(this.set.out).catch(() => {});
  },
  apply() {
    if (!this.out) return;
    this.out.gain.value = S.deaf ? 0 : this.set.volume;
    this.music.gain.value = this.set.music;
  },
  async change(patch, reopen) {
    reopen ||= 'auto' in patch && patch.auto !== this.set.auto;
    Object.assign(this.set, patch);
    store.set('audio', this.set);
    this.apply();
    if ('out' in patch) await this.ctx?.setSinkId?.(patch.out).catch(() => toast(t('Ausgabe getrennt')));
    if (reopen) await this.reopen();
  },
  async reopen() {
    await this.busy;
    if (!this.stream) return;
    this.closeMic();
    await this.start();
  },
  start() { return this.busy ||= this.open().finally(() => { this.busy = null; draw(); }); },
  async open() {
    this.problem = '';
    const wanted = () => inCall() || this.testing;
    try {
      await this.wake();
      if (this.stream || !wanted()) return;
      if (!window.AudioEncoder && !this.testing) throw 'Dieser Browser kann keinen Ton senden. Zuhören und Schreiben gehen trotzdem.';
      const { device, echo, denoise, auto } = this.set;
      const stream = await navigator.mediaDevices.getUserMedia({ audio: { deviceId: device ? { ideal: device } : undefined, echoCancellation: echo, noiseSuppression: denoise, autoGainControl: auto && !this.raw, channelCount: 1 } });
      if (!wanted()) { stream.getTracks().forEach(x => x.stop()); return; }
      this.stream = stream;
      this.input = this.ctx.createMediaStreamSource(stream);
      this.input.connect(this.mic, 0, 0);
      stream.getTracks()[0].onended = () => { this.problem = t('Das Mikrofon ist weg.'); this.closeMic(); this.test(false); draw(); };
    } catch (e) {
      this.problem = t(typeof e === 'string' ? e : e.name === 'NotAllowedError' ? 'Der Browser erlaubt den Zugriff auf das Mikrofon nicht.' : 'Kein Mikrofon gefunden.');
    }
  },
  /// Only a level, nothing is sent meanwhile.
  async test(on) {
    if (this.testing === on) return;
    this.testing = on;
    if (on) { await this.start(); if (!this.stream) this.testing = false; return; }
    this.measure(null);
    const plain = this.raw;
    this.raw = false; this.level = 0;
    if (!inCall()) this.closeMic(); else if (plain) await this.reopen();
  },
  /// Measures for 2.5 s without the browser's own level control.
  async measured() {
    if (!this.raw) { this.raw = true; await this.reopen(); }
    this.testing = true;
    await this.start();
    if (!this.stream) { this.testing = false; return null; }
    return new Promise(ok => { this.done = ok; this.samples = []; });
  },
  measure(result) { const f = this.done; this.done = this.samples = null; f?.(result); },
  encoder() {
    if (this.enc || !window.AudioEncoder || performance.now() - this.tried < 200) return;
    this.tried = performance.now();
    const to = S.whisper, room = S.room;
    const enc = new AudioEncoder({ output: c => { if (enc === this.enc && to === S.whisper && room === S.room) this.packet(c); }, error: () => { if (enc === this.enc) this.enc = null; } });
    const config = { codec: 'opus', sampleRate: 48000, numberOfChannels: 1, bitrate: this.set.bitrate };
    try { enc.configure({ ...config, opus: { frameDuration: 20000, application: 'voip', signal: 'voice' } }); } catch { enc.configure(config); }
    this.enc = enc;
  },
  /// Nothing encoded so far leaves any more.
  renew() {
    const old = this.enc;
    this.enc = null; this.tried = 0;
    if (old && old.state !== 'closed') old.close();
  },
  feed(pcm, music) {
    const { gain, gate, ptt } = this.set, me = myself();
    if (pcm) {
      let sum = 0, peak = 0;
      for (const x of pcm) { sum += x * x; peak = Math.max(peak, Math.abs(x)); }
      if (this.samples?.push([Math.sqrt(sum / pcm.length), peak]) >= 125) {
        const steady = this.samples.slice(25), levels = steady.map(x => x[0]).sort((a, b) => a - b);
        this.measure({ level: levels[Math.floor(levels.length * 0.85)], peak: Math.max(...steady.map(x => x[1])) });
      }
      const db = 10 * Math.log10(sum / pcm.length * gain * gain + 1e-10);
      this.level = Math.max(0, Math.min(1, (db + 80) / 70), this.level * 0.85);
      if (db > gate) this.hang = 18; else if (this.hang) this.hang--;
    }
    if (this.testing || !inCall() || me.rights & MUTE) return;
    const voice = pcm && (ptt ? S.talking : this.hang) && !S.muted && !S.deaf && !S.away;
    music = deck.playing.size ? music : null;
    if (!voice && !music) return;
    if (voice) S.speaking.set(S.me, performance.now());
    this.encoder();
    if (!this.enc) return;
    // The voice stays on top of the music.
    const data = new Float32Array(960);
    for (let i = 0; i < 960; i++) data[i] = Math.max(-1, Math.min(1, (voice ? pcm[i] * gain : 0) + (music ? music[i] * (voice ? 0.5 : 1) : 0)));
    this.time = (this.time || 0) + 20000;
    const frame = new AudioData({ format: 'f32-planar', sampleRate: 48000, numberOfFrames: 960, numberOfChannels: 1, timestamp: this.time, data });
    this.enc.encode(frame);
    frame.close();
  },
  packet(c) {
    // On a slow line old sound is worth nothing.
    if (S.ws?.bufferedAmount > 60000 || c.byteLength > 400) return;
    const d = new Uint8Array(c.byteLength);
    c.copyTo(d);
    voice(this.seq, d);
    this.seq = this.seq + 1 & 65535;
  },
  async tone() {
    await this.wake();
    const o = this.ctx.createOscillator(), g = this.ctx.createGain(), now = this.ctx.currentTime;
    o.frequency.value = 440;
    g.gain.setValueAtTime(0, now); g.gain.linearRampToValueAtTime(0.2, now + 0.02); g.gain.setValueAtTime(0.2, now + 0.45); g.gain.linearRampToValueAtTime(0, now + 0.5);
    o.connect(g).connect(this.out); o.start(); o.stop(now + 0.5);
  },
  clearDeck() { deck.clear(); },
  play(id, room, d) {
    if (room !== S.room || !S.people.has(id)) return;
    S.speaking.set(id, performance.now());
    if (S.deaf || !this.mix || !window.AudioDecoder) return;
    let x = this.dec.get(id);
    if (!x || x.state === 'closed') {
      x = new AudioDecoder({
        output: a => {
          const pcm = new Float32Array(a.numberOfFrames);
          a.copyTo(pcm, { planeIndex: 0, format: 'f32-planar' });
          a.close();
          this.mix.port.postMessage({ id, pcm }, [pcm.buffer]);
        }, error: () => this.dec.delete(id),
      });
      x.configure({ codec: 'opus', sampleRate: 48000, numberOfChannels: 1 });
      this.dec.set(id, x);
      if (S.gains.has(id)) this.gain(id, S.gains.get(id));
    }
    x.decode(new EncodedAudioChunk({ type: 'key', timestamp: performance.now() * 1000 | 0, data: d }));
  },
  gain(id, gain) { S.gains.set(id, gain); this.mix?.port.postMessage({ id, gain }); },
  forget(id) { this.dec.get(id)?.state !== 'closed' && this.dec.get(id)?.close(); this.dec.delete(id); this.mix?.port.postMessage({ forget: id }); },
  clear() { for (const id of [...this.dec.keys()]) this.forget(id); this.mix?.port.postMessage({ forget: 0 }); },
  closeMic() {
    this.stream?.getTracks().forEach(x => { x.onended = null; x.stop(); });
    this.input?.disconnect();
    this.stream = this.input = null; this.level = 0; this.hang = 0;
  },
  stop() { deck.clear(); this.testing = false; this.raw = false; this.measure(null); this.closeMic(); this.renew(); this.clear(); this.problem = ''; },
};
setInterval(() => {
  const now = performance.now();
  for (const e of document.querySelectorAll('[data-slot]')) {
    e.classList.toggle('talks', now - (S.speaking.get(+e.dataset.slot) || -1e9) < 300);
    e.classList.toggle('whispers', now - (S.whispers.get(+e.dataset.slot) || -1e9) < 300);
  }
  for (const l of document.querySelectorAll('.level i')) l.style.width = audio.level * 100 + '%';
}, 80);

// ---- Pictures of the others
const views = new Map();
class View {
  constructor(id, media) {
    this.id = id; this.media = media; this.next = null; this.early = new Map(); this.asked = 0;
    this.canvas = h('canvas');
    this.box = h('div.video' + (media === SCREEN ? '.big' : ''), {}, this.canvas, h('span.name', {}, S.people.get(id)?.name || ''),
      h('button.icon', { title: t('Vollbild'), 'aria-label': t('Vollbild'), onclick: () => document.fullscreenElement ? document.exitFullscreen() : this.box.requestFullscreen?.() }, icon('big')));
    this.open();
  }
  open() {
    this.dec = new VideoDecoder({
      output: f => {
        if (this.canvas.width !== f.displayWidth) this.canvas.width = f.displayWidth;
        if (this.canvas.height !== f.displayHeight) this.canvas.height = f.displayHeight;
        this.canvas.getContext('2d').drawImage(f, 0, 0);
        f.close();
        if (!this.box.isConnected) { const v = $('.videos'); this.media === SCREEN ? v?.prepend(this.box) : v?.append(this.box); bottom(); }
      }, error: () => { this.next = null; this.open(); this.ask(); },
    });
    this.config = '';
  }
  ask() {
    if (performance.now() - this.asked < 1000) return;
    this.asked = performance.now();
    send(19, this.id, this.media);
  }
  push(seq, key, data) {
    if (key) {
      for (const s of this.early.keys()) if ((s - seq & 65535) >= 32768) this.early.delete(s);
      this.next = seq;
    } else if (this.next === null) { this.ask(); return; } else if ((seq - this.next & 65535) >= 32768) return;
    this.early.set(seq, [key, data]);
    for (let e; (e = this.early.get(this.next)); this.next = this.next + 1 & 65535) {
      this.early.delete(this.next);
      this.decode(...e);
      if (this.next === null) return;
    }
    if (this.early.size > 12) { this.early.clear(); this.next = null; this.ask(); }
  }
  decode(key, data) {
    if (key) {
      const codec = codecOf(data);
      if (codec && codec !== this.config) { this.dec.configure({ codec, optimizeForLatency: true }); this.config = codec; }
    }
    if (!this.config || this.dec.decodeQueueSize > 20) { this.next = null; this.ask(); return; }
    this.dec.decode(new EncodedVideoChunk({ type: key ? 'key' : 'delta', timestamp: performance.now() * 1000 | 0, data }));
  }
  close() { if (this.dec.state !== 'closed') this.dec.close(); this.box.remove(); }
}
/// Profile and level from the parameter set in front of a key frame.
function codecOf(d) {
  for (let i = 0; i + 7 < d.length && i < 400; i++)
    if (!d[i] && !d[i + 1] && d[i + 2] === 1 && (d[i + 3] & 31) === 7) return 'avc1.' + hex(d.subarray(i + 4, i + 7));
}
function picture(d) {
  const [id, room, media, key] = d;
  if (room !== S.room || !window.VideoDecoder) return;
  if (media === CAM && !V.receive) return;
  if (media === SCREEN ? !(S.watching && S.source === id) : !(S.people.get(id)?.state & CAMERA)) return;
  const name = id + '/' + media;
  if (!views.has(name)) views.set(name, new View(id, media));
  const plain = openPicture(d);
  if (plain) views.get(name).push(d[4] << 8 | d[5], key === 1, plain);
}
function forget(id, media) { views.get(id + '/' + media)?.close(); views.delete(id + '/' + media); }
function stopVideo() { for (const v of views.values()) v.close(); views.clear(); }
// Ask again for pictures that never came.
setInterval(() => {
  if (!S.ready || !window.VideoDecoder) return;
  if (V.receive) for (const [id, p] of S.people) if (id !== S.me && p.state & CAMERA && !views.has(id + '/' + CAM)) send(19, id, CAM);
  if (S.watching && !views.has(S.source + '/' + SCREEN)) send(19, S.source, SCREEN);
}, 1500);
function share(source, viewers) {
  if (S.source !== source) { forget(S.source, SCREEN); S.watching = false; }
  S.source = source; S.viewers = viewers;
  if (source === S.me && S.me) {
    if (!S.sharing) send(11, 0);
    else if (!sendScreen) sendScreen = new Publisher(S.sharing, SCREEN);
  } else if (S.sharing && source) stopShare();
  draw();
}

// ---- Own pictures
let sendCam = null, sendScreen = null;
const V = { camera: '', hd: false, receive: true, motion: false, over: false, shape: 0, corner: 3, size: 1, ...store.get('video', {}) };
const cameraWish = () => ({ video: { ...(V.camera ? { deviceId: { exact: V.camera } } : { facingMode: 'user' }), width: { ideal: 1280 }, height: { ideal: 720 }, frameRate: { ideal: 25 } } });
async function changeVideo(patch) {
  const before = { ...V };
  Object.assign(V, patch);
  store.set('video', V);
  if (before.receive !== V.receive && S.ready) { send(21, V.receive ? 1 : 0); if (!V.receive) for (const id of S.people.keys()) forget(id, CAM); }
  if (before.camera !== V.camera) { inset.stop(); if (S.camera) { await toggleCamera(); await toggleCamera(); } }
  await inset.update();
}
/// The own camera inside the shared screen, with a stream of its own.
const inset = {
  video: null, busy: false,
  async update() {
    if (!S.sharing || !V.over) { this.stop(); return; }
    if (this.video || this.busy) return;
    this.busy = true;
    try {
      const s = await navigator.mediaDevices.getUserMedia(cameraWish());
      const v = h('video', { playsinline: true });
      v.muted = true; v.srcObject = s; v.play().catch(() => {});
      this.video = v;
    } catch { toast(t('Keine Kamera gefunden')); } finally { this.busy = false; }
    if (!S.sharing || !V.over) this.stop();
  },
  stop() { this.video?.srcObject.getTracks().forEach(x => x.stop()); this.video = null; },
  on() { return this.video?.videoWidth > 0; },
  draw(c, w, hh) {
    const v = this.video, size = w * [0.16, 0.23, 0.32][V.size], cw = V.shape === 1 ? size * 0.75 : size, ch = Math.min(hh, V.shape === 1 ? cw : size * v.videoHeight / v.videoWidth);
    const gap = w / 50, x = V.corner & 1 ? w - cw - gap : gap, y = V.corner & 2 ? Math.max(0, hh - ch - gap) : Math.min(gap, hh - ch);
    const scale = Math.max(cw / v.videoWidth, ch / v.videoHeight), sw = cw / scale, sh = ch / scale;
    c.save(); c.beginPath(); c.roundRect(x, y, cw, ch, V.shape === 1 ? cw / 2 : cw * 0.06); c.clip();
    c.drawImage(v, (v.videoWidth - sw) / 2, (v.videoHeight - sh) / 2, sw, sh, x, y, cw, ch);
    c.restore();
  },
};
class Publisher {
  constructor(stream, media) {
    this.media = media; this.stream = stream; this.want = true; this.on = true; this.seq = Math.random() * 65536 | 0;
    this.last = 0; this.size = ''; this.held = null;
    // A still screen brings no new pictures. Newcomers and the own camera need some.
    if (media === SCREEN) this.timer = setInterval(() => {
      if (this.held && (inset.on() || this.want) && performance.now() - this.last > 100) this.encode(new VideoFrame(this.held, { timestamp: performance.now() * 1000 | 0 }));
    }, 60);
    this.enc = new VideoEncoder({ output: c => this.out(c), error: () => { this.size = ''; if (this.on) this.enc = new VideoEncoder({ output: c => this.out(c), error: () => this.stop() }); } });
    const track = stream.getVideoTracks()[0];
    if (window.MediaStreamTrackProcessor) {
      const r = new MediaStreamTrackProcessor({ track }).readable.getReader();
      (async () => { for (;;) { const { value, done } = await r.read(); if (done) break; this.frame(value); if (!this.on) { r.cancel(); break; } } })();
    } else {
      const v = this.v = h('video', { muted: true, playsinline: true });
      v.muted = true; v.srcObject = stream; v.play();
      const step = () => { if (!this.on) return; if (v.videoWidth) this.frame(new VideoFrame(v, { timestamp: performance.now() * 1000 | 0 })); v.requestVideoFrameCallback(step); };
      v.requestVideoFrameCallback(step);
    }
  }
  key() { this.want = true; }
  get fps() { return this.media === CAM ? 25 : V.motion ? 30 : 15; }
  frame(f) {
    if (this.media === SCREEN && this.on) { this.held?.close(); this.held = f.clone(); }
    this.encode(f);
  }
  encode(f) {
    const now = performance.now();
    const seen = this.media === CAM ? [...S.people].some(([id, p]) => id !== S.me && p.state & RECEIVES) : S.viewers > 0;
    if (!seen) this.want = true;
    // Encode only what the line can carry right now.
    if (!this.on || !seen || now - this.last < 1000 / this.fps - 6 || S.ws?.bufferedAmount > 200000 || this.enc.encodeQueueSize > 1) { f.close(); return; }
    this.last = now;
    const cam = this.media === CAM, most = cam ? V.hd ? 1280 : 640 : 1920, rate = cam ? V.hd ? 2000000 : 800000 : 3000000, scale = Math.min(1, most / f.displayWidth);
    const w = Math.round(f.displayWidth * scale / 2) * 2, hh = Math.round(f.displayHeight * scale / 2) * 2;
    try {
      if (!cam && inset.on()) {
        this.paper ||= new OffscreenCanvas(w, hh);
        if (this.paper.width !== w || this.paper.height !== hh) { this.paper.width = w; this.paper.height = hh; }
        const c = this.paper.getContext('2d'), timestamp = f.timestamp;
        c.drawImage(f, 0, 0, w, hh);
        inset.draw(c, w, hh);
        f.close();
        f = new VideoFrame(this.paper, { timestamp });
      }
      const size = [w, hh, rate, this.fps].join();
      if (this.size !== size) {
        this.size = size; this.want = true;
        this.enc.configure({ codec: cam ? 'avc1.42e01f' : 'avc1.42e028', width: w, height: hh, bitrate: rate, framerate: this.fps, latencyMode: 'realtime', avc: { format: 'annexb' } });
      }
      this.enc.encode(f, { keyFrame: this.want });
      this.want = false;
    } catch { this.size = ''; }
    f.close();
  }
  out(c) {
    const d = new Uint8Array(c.byteLength);
    c.copyTo(d);
    if (d.length > 490000) { this.want = true; return; }
    const head = new Uint8Array([S.room, this.media, c.type === 'key' ? 1 : 0, this.seq >> 8, this.seq & 255]), s = sealPicture(head, d);
    if (!s) { this.want = true; return; }
    send(12, head, s);
    this.seq = this.seq + 1 & 65535;
  }
  stop() { this.on = false; clearInterval(this.timer); this.held?.close(); this.held = null; this.stream.getTracks().forEach(x => { x.onended = null; x.stop(); }); if (this.enc.state !== 'closed') this.enc.close(); if (this.v) this.v.srcObject = null; }
}
let mirror = null;
async function toggleCamera() {
  if (S.camera) { stopCamera(); send(20, 0); draw(); return; }
  if (!window.VideoEncoder) { toast(t('Dieser Browser kann kein Bild senden.')); return; }
  const room = S.room;
  try {
    const s = await navigator.mediaDevices.getUserMedia(cameraWish());
    if (S.room !== room || !inCall()) { s.getTracks().forEach(x => x.stop()); return; }
    S.camera = true;
    sendCam = new Publisher(s, CAM);
    s.getTracks()[0].onended = () => { if (S.camera) toggleCamera(); };
    const v = h('video', { playsinline: true });
    v.muted = true; v.srcObject = s; v.play().catch(() => {}); v.style.transform = 'scaleX(-1)';
    mirror = h('div.video', {}, v, h('span.name', {}, t('Du')));
    $('.videos')?.append(mirror);
    send(20, 1);
  } catch { toast(t('Keine Kamera gefunden')); }
  draw();
}
function stopCamera() { S.camera = false; sendCam?.stop(); sendCam = null; mirror?.remove(); mirror = null; }
async function toggleShare() {
  if (S.sharing) { stopShare(); send(11, 0); draw(); return; }
  const room = S.room;
  try {
    const s = await navigator.mediaDevices.getDisplayMedia({ video: { frameRate: { ideal: V.motion ? 30 : 15 }, width: { max: 1920 } }, audio: false });
    if (S.room !== room || !inCall()) { s.getTracks().forEach(x => x.stop()); return; }
    S.sharing = s;
    s.getTracks()[0].contentHint = V.motion ? 'motion' : 'detail';
    inset.update();
    s.getTracks()[0].onended = () => { if (S.sharing) toggleShare(); };
    send(11, 1);
  } catch { /* closed the dialog */ }
  draw();
}
function stopShare() { const s = S.sharing; S.sharing = false; sendScreen?.stop(); sendScreen = null; if (s) s.getTracks().forEach(x => { x.onended = null; x.stop(); }); inset.stop(); }

// ---- Pages
let hide;
function toast(s) { $('#toast').textContent = s; clearTimeout(hide); hide = setTimeout(() => { $('#toast').textContent = ''; }, 5000); }
const button = (cls, i, label, onclick, word) => h('button' + cls + (word ? '' : '.icon'), { onclick, title: label, 'aria-label': label }, icon(i), word ? h('span.word', {}, label) : null);
function login(problem) {
  document.querySelectorAll('.over,.popup').forEach(x => x.remove());
  const name = h('input', { id: 'name', maxlength: 40, autocomplete: 'nickname', value: S.name, placeholder: t('Anzeigename') });
  const go = h('button.gold', { type: 'submit' }, icon('enter'), t('Beitreten'));
  const enter = async e => {
    e.preventDefault();
    S.name = name.value.trim();
    if (!S.name) { name.focus(); toast(t('Bitte einen Anzeigenamen eingeben.')); return; }
    if (enc.encode(S.name).length > 40) { toast(t('Dieser Anzeigename ist nicht erlaubt.')); return; }
    store.set('name', S.name);
    go.disabled = true;
    // The click allows sound, no matter how that goes.
    audio.wake().catch(() => {});
    connect();
  };
  const form = h('form.form', { onsubmit: enter }, h('h1', {}, t('Der Runde beitreten')), h('span.dim', {}, t('Danach entscheidest du selbst, wann du in einen Sprachraum gehst.')),
    problem ? h('div.callout', { role: 'alert' }, icon('alert'), h('span', {}, problem)) : null,
    window.isSecureContext ? null : h('div.callout', {}, icon('alert'), h('span', {}, t('Diese Seite braucht HTTPS.'))),
    h('label', {}, t('Anzeigename'), name), go, h('div', { id: 'install' }, phone.button()));
  $('#app').replaceChildren(h('div.login', {}, h('div.art', {}, h('div.brand', {}, h('img', { src: 'icon.png', alt: '' }), h('div', {}, h('b', {}, 'Wyrmchime'), t('Sprachchat für deine Spielrunde')))), form));
  if (!S.name) name.focus();
}
function page() {
  document.querySelectorAll('.over,.popup').forEach(x => x.remove());
  if ($('.main')) { nodes.clear(); $('.chat').replaceChildren(); drawChat(true); return; }
  const input = h('textarea', { rows: 1, maxlength: 2000, 'aria-label': t('Nachricht') });
  const write = () => {
    const s = input.value.trim();
    if (!s || !S.ready || S.lost) return;
    if (enc.encode(s).length > 2000) { toast(t('Die Nachricht ist zu lang.')); return; }
    say(s);
    input.value = ''; input.style.height = ''; stick = true;
  };
  input.onkeydown = e => { if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); write(); } };
  input.oninput = () => { input.style.height = ''; input.style.height = Math.min(140, input.scrollHeight + 2) + 'px'; };
  input.onpaste = e => { if (e.clipboardData.files.length) { e.preventDefault(); files.offer(e.clipboardData.files); } };
  let picking;
  const menu = (i, label, open) => { const b = button('', i, label, () => open(b)); b.dataset.popup = i; return b; };
  const pick = h('input', { type: 'file', multiple: true, hidden: true, onchange: () => { if (picking === targetVersion) files.offer([...pick.files]); else toast(t('Empfänger geändert. Versand abgebrochen.')); pick.value = ''; } });
  const chat = h('div.chat', { onscroll: () => { stick = chat.scrollHeight - chat.scrollTop - chat.clientHeight < 60; } });
  const main = h('div.main', {},
    h('nav.side', {}, h('div.head', {}, h('img', { src: 'icon.png', alt: '' }), h('div', {}, h('b', {}, 'Wyrmchime'), h('span.dim', { id: 'rtt' }, ''), h('span.dim', { id: 'safe' }, ''))), h('div', { id: 'rooms' })),
    h('main.stage', {}, h('header.top', {}, h('button.icon.menu', { onclick: e => { e.stopPropagation(); main.classList.add('open'); }, 'aria-label': t('Sprachräume') }, icon('users')), h('h1', { id: 'title' }),
        h('button.icon', { id: 'reading', hidden: true, 'aria-label': t('Mitschrift'), onclick: () => { S.reading = !S.reading; drawTranscript(); drawChat(true); } }, icon('captions'))),
      h('div.notes'), h('div.videos'), h('div.dim', { id: 'locked', hidden: true }), chat, h('div.script', { hidden: true }), h('div', { id: 'sending' }), h('div', { id: 'unsent' }), h('div', { id: 'to' }),
      h('div.write', {}, pick, button('', 'clip', t('Dateien senden'), () => { picking = targetVersion; pick.click(); }),
        menu('smile', t('Emojis, GIFs und Effekte'), emojiMenu), menu('dices', t('Würfeln'), diceMenu), input, button('.gold', 'send', t('Senden'), write))),
    h('footer.bar'));
  main.onclick = e => { if (!e.target.closest('.side')) main.classList.remove('open'); };
  main.ondragover = e => e.preventDefault();
  main.ondrop = e => { e.preventDefault(); if (e.dataTransfer.files.length) files.offer(e.dataTransfer.files); };
  $('#app').replaceChildren(main);
  // Pictures above the chat take room away: stay at the newest message.
  new ResizeObserver(bottom).observe(chat);
  draw(); drawChat(true);
}
function draw() {
  if (!$('.main')) return;
  audio.apply(); drawRooms(); drawNotes(); drawBar(); drawTranscript(); refresh();
  $('#title').textContent = roomName(S.room);
  $('#safe').replaceChildren(icon('lock'), t(S.sealed ? 'Ende-zu-Ende verschlüsselt' : 'Schlüssel werden ausgetauscht …'));
  $('.write textarea').placeholder = S.dm ? t('Private Nachricht') : t('Nachricht an {}', roomName(S.room));
  const to = S.people.get(S.dm);
  $('#to').replaceChildren(...(to ? [h('div.to', {}, icon('lock'), `${t('Private Nachricht')} · ${to.name}`, button('.plain', 'x', t('Schließen'), () => { target(0); draw(); }))] : []));
  const old = $('#lost');
  if (S.lost && !old) document.body.append(h('div.over', { id: 'lost' }, h('div.box', {}, h('div.spin'), h('h2', {}, t('Verbindung verloren')), h('span.dim', {}, t('Wird automatisch wiederhergestellt …')), button('', 'x', t('Trennen'), () => leave(), true))));
  if (!S.lost) old?.remove();
}
const BUILT_IN = { 1: 'beer', 2: 'swords', 3: 'hall' };
let dragged = null;
function drawRooms() {
  const rank = myself().rights & 7;
  const box = $('#rooms');
  if (!box) return;
  const one = id => {
    const r = S.rooms[id];
    if (!r) return [];
    return [h('button.room' + (+id === S.room ? '.here' : ''), { onclick: () => { audio.wake().catch(() => {}); if (+id !== S.room) go(+id); $('.main').classList.remove('open'); } },
      icon(+id === LOBBY ? 'chat' : BUILT_IN[id] || 'door'), h('span.n', {}, roomName(+id)), r.people.length ? h('span.dim', {}, r.people.length) : null),
    ...r.people.map(g => {
      const here = +id === S.room ? S.people.get(g.id) : null, f = face(g.name, g.uid);
      if (here) f.dataset.slot = g.id;
      const flags = here ? [S.whisper === g.id && 'ear', here.state & AGREES && 'captions', here.state & CAMERA && 'video', S.source === g.id && 'share', here.state & 4 && 'cup', K.who.get(g.uid)?.trust === 'checked' && 'checked', K.who.get(g.uid)?.trust === 'changed' && 'alert', here.state & 2 && 'deaf', here.rights & MUTE ? 'ban' : here.state & 1 && +id !== LOBBY && 'micoff'] : [];
      const kids = [f, h('span.n', {}, g.name + (g.id === S.me ? ` (${t('Du')})` : here && K.who.get(g.uid)?.app === false && K.who.get(g.uid).trust !== 'outside' ? ' · Browser' : '')), (g.rights & 7) === 4 ? icon('crown') : (g.rights & 7) >= 2 ? icon('shield') : null, ...flags.filter(Boolean).map(icon)];
      const own = g.id === S.me, moves = own || rank >= 2 && rank > (g.rights & 7);
      return h('button.guest', { onclick: () => profile(g.id), oncontextmenu: e => { e.preventDefault(); profile(g.id); }, draggable: moves ? 'true' : undefined, title: moves ? t('Zum Verschieben auf einen Raum ziehen') : undefined,
        ondragstart: e => { dragged = { id: g.id, uid: g.uid, from: +id }; e.dataTransfer.setData('text/plain', g.name); }, ondragend: () => { dragged = null; } }, kids);
    })].map(e => {
      e.ondragover = ev => { if (dragged && dragged.from !== +id) { ev.preventDefault(); ev.dataTransfer.dropEffect = 'move'; } };
      e.ondrop = ev => { if (!dragged) return; ev.preventDefault(); ev.stopPropagation(); if (dragged.from !== +id) { audio.wake().catch(() => {}); relocate(dragged.id, dragged.uid, +id); } dragged = null; };
      return e;
    });
  };
  const ids = Object.keys(S.rooms).filter(i => +i !== LOBBY);
  box.replaceChildren(...one(LOBBY), h('div.caption', {}, h('span', {}, t('Sprachräume')), rank >= 3 ? button('.plain', 'plus', t('Neuer Raum'), newRoom) : null), ...ids.flatMap(one));
}
function dialog(name, title, ...kids) {
  const o = h('div.over', { onclick: e => { if (e.target === o) o.remove(); } }, h('div.box', { role: 'dialog', 'aria-label': title }, h('div.head', {}, icon(name), h('h2', {}, title), button('.plain', 'x', t('Schließen'), () => o.remove())), kids));
  document.body.append(o);
  $('button', o).focus();
  return o;
}
document.addEventListener('keydown', e => { if (e.key === 'Escape') { document.querySelector('.over:not(#lost)')?.remove(); $('.main')?.classList.remove('open'); } });
const HEARS = 'Für die Mitschrift bekommt der Server den Schlüssel deiner Stimme und hört sie unverschlüsselt. Chat und Bilder bleiben geschützt.';
function drawNotes() {
  const box = $('.notes');
  if (!box) return;
  const agrees = myself().state & AGREES, list = [];
  if (audio.problem && inCall()) list.push(h('div.callout', { role: 'alert' }, icon('alert'), h('span', {}, audio.problem), h('button', { onclick: () => audio.start() }, t('Erneut versuchen'))));
  if (S.whisper) list.push(h('div.callout.info', {}, icon('ear'), h('span', {}, t('Du flüsterst mit {}. Nur ihr beide hört es.', S.people.get(S.whisper)?.name || '')), h('button', { onclick: () => whisper(0) }, t('Nicht mehr flüstern'))));
  if (S.transcript === 1 && !agrees && !S.declined) list.push(h('div.callout.info', {}, icon('captions'), h('span', {}, t('Hier läuft eine Mitschrift. Deine Stimme wird nur mitgeschrieben, wenn du zustimmst.')), h('span.dim', {}, t(HEARS)), h('button', { onclick: () => agree(true) }, t('Zustimmen')), h('button', { onclick: () => { S.declined = true; drawNotes(); } }, t('Ablehnen'))));
  if (S.transcript === 1 && agrees) list.push(h('div.callout.info', {}, icon('captions'), h('span', {}, t('Deine Stimme wird mitgeschrieben.')), h('button', { onclick: () => { S.declined = true; agree(false); } }, t('Beenden'))));
  if (S.source && S.source !== S.me && S.people.has(S.source)) list.push(h('div.callout.info', {}, icon('share'), h('span', {}, t('{} teilt den Bildschirm', S.people.get(S.source).name)),
    h('button' + (S.watching ? '' : '.gold'), { onclick: () => {
      if (!window.VideoDecoder) { toast(t('Dieser Browser kann kein Bild empfangen.')); return; }
      S.watching = !S.watching; forget(S.source, SCREEN); send(14, S.watching ? 1 : 0); drawNotes();
    } }, icon(S.watching ? 'eyeoff' : 'eye'), t(S.watching ? 'Nicht mehr zuschauen' : 'Zuschauen'))));
  if (S.sharing) list.push(h('div.callout.info', {}, icon('share'), h('span', {}, `${t('Du teilst deinen Bildschirm')} · ${S.viewers}`)));
  box.replaceChildren(...list);
}
function drawBar() {
  const bar = $('.bar');
  if (!bar) return;
  const me = myself(), call = inCall(), f = face(me.name, me.uid);
  f.dataset.slot = S.me;
  const flip = (k, also) => () => { S[k] = !S[k]; also?.(); state(); draw(); };
  const press = () => {
    const b = button('.hold' + (S.talking ? '.on' : ''), 'radio', t('Halten: {}', keyName(audio.set.key)), null, true);
    b.id = 'hold'; b.title = t('Zum Sprechen gedrückt halten');
    b.onpointerdown = e => { if (!e.button) hold(true, true); };
    b.oncontextmenu = e => e.preventDefault();
    return b;
  };
  bar.replaceChildren(h('button.me', { onclick: () => profile(S.me), title: t('Deine Rolle und Rechte') }, f, h('div', {}, h('b', {}, me.name), call ? h('div.level', {}, h('i')) : h('span.dim', {}, t('Nicht im Gespräch')))),
    ...(call ? [
      button(S.muted ? '.off' : '.on', S.muted ? 'micoff' : 'mic', t(S.muted ? 'Mikro aus' : 'Mikro an'), flip('muted', () => { if (!audio.stream) audio.start(); }), true),
      audio.set.ptt && !S.muted && !S.deaf && !S.away ? press() : null,
      button(S.deaf ? '.off' : '', S.deaf ? 'deaf' : 'ears', t(S.deaf ? 'Ton aus' : 'Ton an'), flip('deaf'), true),
      me.rights & NO_VIDEO ? null : button(S.camera ? '.on' : '', S.camera ? 'video' : 'videooff', t(S.camera ? 'Kamera ausschalten' : 'Kamera einschalten'), toggleCamera),
      me.rights & NO_VIDEO || !navigator.mediaDevices?.getDisplayMedia || !window.VideoEncoder ? null : button(S.sharing ? '.on' : '', S.sharing ? 'shareoff' : 'share', t(S.sharing ? 'Freigabe beenden' : 'Bildschirm teilen'), () => S.sharing ? toggleShare() : shareDialog()),
      button(deck.playing.size ? '.on' : '', 'music', t('Klänge und Musik'), sounds),
    ] : []).filter(Boolean),
    button(S.away ? '.on' : '', 'cup', t('Abwesend'), flip('away')), h('span.space'), button('', 'sliders', t('Einstellungen'), () => settings()), button('.rights', 'shield', t('Rechte und Räume'), admin),
    call ? button('.off', 'leave', t('Verlassen'), () => go(LOBBY), true) : button('', 'x', t('Trennen'), () => leave(), true));
}
S.link = location.hash.slice(1);
addEventListener('hashchange', () => { if (!S.ready && location.hash.length > 1) { S.link = location.hash.slice(1); login(); } });
S.cameraDialog = cameraDialog;
/// Everything is written again in the language just chosen.
S.translate = async () => {
  await language();
  const main = $('.main'), draft = $('.write textarea')?.value;
  if (!main) { login(); return; }
  main.remove(); nodes.clear(); page();
  $('.write textarea').value = draft;
  if (mirror) $('.videos').append(mirror);
};
dress();
await language().catch(() => {});
phone.start();
login();

const TEXTLINK = /https?:\/\/[^\s<>"]+/;
const people = () => { drawRooms(); refresh(); };
export { u32, identity, keep, remember, handle, arrived, place, drawChat, clock, unsentFailed, wrapped, TEXTLINK, people, HEARS, $, h, t, icon, button, dialog, toast, send, state, store, hex, enc, inCall, myself, draw, face, say, audio, go, roomName, target, loaded, phone, V, cameraWish, changeVideo, toggleCamera, toggleShare, LOBBY, MUTE, SILENT, NO_VIDEO, AGREES };
