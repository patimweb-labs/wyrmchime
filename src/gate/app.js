// Browser client. Speaks the same messages as the app, over one WebSocket.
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
  e.append(...kids.flat().filter(k => k !== undefined && k !== null && k !== false));
  return e;
}
const ICONS = {
  ban: 'e051', beer: 'e2cf', check: 'e06c', alert: 'e077', cup: 'e096', crown: 'e1d6', door: 'e3d6', load: 'e0b2', eye: 'e0ba', eyeoff: 'e0bb',
  deaf: 'e629', ears: 'e0f1', info: 'e0f9', hall: 'e23a', lock: 'e10b', enter: 'e10d', leave: 'e10e', big: 'e113', chat: 'e116', mic: 'e118', micoff: 'e119',
  share: 'e422', shareoff: 'e1dc', clip: 'e12d', send: 'e4f2', sliders: 'e29a', shield: 'e158', swords: 'e2b4', users: 'e1a4', video: 'e1a5', videooff: 'e1a6', x: 'e1b2', captions: 'e3a4', dices: 'e2c5',
};
const icon = n => h('span.i', { 'aria-hidden': 'true' }, String.fromCodePoint(parseInt(ICONS[n], 16)));

// ---- Language: the table of the app
let words = new Map();
async function language() {
  const rows = (await (await fetch('lang.tsv')).text()).split('\n').map(l => l.split('\t'));
  const all = ['de', 'en', 'fr', 'es', 'it', 'pt', 'nl', 'pl', 'cs', 'ro', 'sv', 'uk'];
  const mine = navigator.languages.map(l => l.slice(0, 2).toLowerCase()).find(l => all.includes(l)) || 'en';
  document.documentElement.lang = mine;
  if (mine !== 'de') words = new Map(rows.map(r => [r[0], r[all.indexOf(mine)]]));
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
  const db = await base();
  const run = (mode, f) => new Promise((ok, bad) => {
    const r = f(db.transaction('keys', mode).objectStore('keys'));
    r.onsuccess = () => ok(r.result);
    r.onerror = () => bad(r.error);
  });
  let pair = await run('readonly', s => s.get('device'));
  if (!pair) {
    pair = await crypto.subtle.generateKey('Ed25519', false, ['sign', 'verify']);
    await run('readwrite', s => s.put(pair, 'device'));
  }
  return pair;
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
const S = {
  ws: null, ready: false, lost: false, me: 0, uid: 0, room: LOBBY, rooms: {}, people: new Map(), chat: [],
  muted: true, deaf: false, away: false, speaking: new Map(), whispers: new Map(), gains: new Map(), source: 0, viewers: 0, watching: false,
  camera: false, sharing: false, transcript: 3, declined: false, dm: 0, rtt: 0, unread: 0,
  name: store.get('name', ''), link: '', tries: 0, back: null, quiet: 0, unsent: [],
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
  S.gains.clear(); S.whispers.clear(); S.speaking.clear();
  S.source = 0; S.watching = false;
}
// The server returns what it accepted. Whatever is missing when the connection
// breaks can be sent again, but never on its own: it could appear twice.
const sameText = (sent, shown) => sent === shown || sent.startsWith('/') && shown.startsWith('\u0002');
function arrived(uid, shown) {
  const i = S.unsent.findIndex(m => !m.failed && m.uid === uid && sameText(m.text, shown));
  if (i >= 0) S.unsent = S.unsent.filter((m, j) => m.failed || j > i);
  drawUnsent();
}
function say(text) {
  const uid = S.dm ? S.people.get(S.dm)?.uid : 0;
  S.unsent.push({ room: S.room, uid, text, at: Date.now(), failed: false });
  if (S.unsent.length > 50) S.unsent.shift();
  if (S.dm) chatSend(15, S.dm, text); else chatSend(4, text);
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
function chatSend(...parts) {
  if (!S.ready || S.lost) return;
  const uid = S.dm ? S.people.get(S.dm)?.uid : 0;
  if (!Number.isSafeInteger(uid) || (S.dm && uid <= 0)) return;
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
function connect() {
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
    if (ws === S.ws) handle(m[0], m.subarray(1));
  };
  ws.onclose = e => gone(ws, e);
}
function gone(ws, e) {
    if (ws !== S.ws) return;
    S.ws = null;
    // The server decided this. Anything else was an accident.
    if (e.code === 1008) { leave(e.reason ? said(e.reason) : t('Die Verbindung wurde getrennt.')); return; }
    if (S.ready || S.back) {
      S.back ||= { room: S.room, muted: S.muted, since: Date.now() };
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
  S.unsent = [];
  resetRoom(); S.scoped = false;
  const ws = S.ws;
  S.ws = null;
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
    case 2: audio.play(d[0], d[1] & 127, d.subarray(4)); if (d[1] & 128) S.whispers.set(d[0], performance.now()); break;
    case 3: person(d[0], d[1], json(d.subarray(2))); break;
    case 4: if (d[0] === S.me) arrived(0, text(d.subarray(5))); post('room', d[0], u32(d.subarray(1)), { text: text(d.subarray(5)) }); break;
    case 5:
      S.people.delete(d[0]); S.speaking.delete(d[0]); audio.forget(d[0]); forget(d[0], CAM);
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
    case 13: S.rooms = json(d); drawRooms(); break;
    case 15: {
      const mine = d[0] === S.me;
      if (mine) arrived(S.people.get(d[1])?.uid, text(d.subarray(6)));
      post(mine ? 'to' : 'from', mine ? d[1] : d[0], u32(d.subarray(2)), { text: text(d.subarray(6)) });
      break;
    }
    case 19: (d[0] === CAM ? sendCam : sendScreen)?.key(); break;
    case 22: S.transcript = d[0]; if (d[0] !== 1) S.declined = false; drawNotes(); break;
    case 24: files.allowed(d[0], d.subarray(1)); break;
    case 25: {
      const kind = d[1] === 0 ? 'room' : d[0] === S.me ? 'to' : 'from';
      const size = Number(new DataView(d.buffer, d.byteOffset + 22, 8).getBigUint64(0));
      post(kind, kind === 'to' ? d[1] : d[0], u32(d.subarray(2)), { text: '', file: { token: hex(d.subarray(6, 22)), size, name: text(d.subarray(30)) } });
      break;
    }
    case 26: { const m = find(d); if (m) { m.card = json(d.subarray(4)); drawChat(); } break; }
    case 27: { const m = find(d); if (m) { m.marks = json(d.subarray(4)); drawChat(); } break; }
    case 40: S.scoped = true; break;
    case 32: {
      const newest = Math.max(0, ...S.chat.map(m => m.id));
      for (const [id, uid, name, at, text] of json(d)) if (id > newest) {
        S.chat.push({ kind: 'room', id, uid, name, text, time: clock(at) });
        // It did arrive, only the answer was lost.
        const i = uid === S.uid ? S.unsent.findIndex(m => m.failed && !m.uid && m.room === S.room && sameText(m.text, text)) : -1;
        if (i >= 0) S.unsent.splice(i, 1);
      }
      drawChat(true); break;
    }
    case 255: S.rtt = Math.round(performance.now() - new DataView(d.buffer, d.byteOffset, 8).getFloat64(0)); break;
  }
}
const find = d => { const id = u32(d); return S.chat.findLast(m => m.id === id); };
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
    state(); send(21, 1);
    if (room !== LOBBY) audio.start();
    page();
  }
  if (id === S.me && room !== S.room) {
    resetRoom(); S.unsent = S.unsent.filter(m => m.failed);
    S.room = room; S.people.clear(); S.speaking.clear(); S.gains.clear(); S.chat = []; S.dm = 0; S.transcript = 3; S.declined = false;
    stopVideo(); stopCamera(); stopShare(); S.source = 0; S.watching = false;
    if (room === LOBBY) { S.muted = true; audio.stop(); state(); } else audio.start().then(() => audio.clear());
    $('.main')?.classList.remove('open');
  }
  if (room === S.room) {
    if (id !== S.me && !(p.state & CAMERA)) forget(id, CAM);
    if (id === S.me && !(p.state & CAMERA) && S.camera && S.people.get(id)?.state & CAMERA) stopCamera();
    if (S.dm === id && S.people.get(id)?.uid !== p.uid) target(0);
    S.people.set(id, p);
    // Never film on the server's word.
    if (id === S.me && p.state & CAMERA && !S.camera) send(20, 0);
  }
  draw();
}

// ---- Chat
const clock = at => {
  const d = at ? new Date(at * 1000) : new Date(), time = d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  return d.toDateString() === new Date().toDateString() ? time : d.toLocaleDateString([], { day: '2-digit', month: '2-digit' }) + ' ' + time;
};
function post(kind, from, id, more) {
  const p = S.people.get(from) || { uid: 0, name: '?' };
  S.chat.push({ kind, id, uid: p.uid, name: p.name, time: clock(), ...more });
  if (S.chat.length > 200) S.chat.shift();
  if (document.hidden && from !== S.me) {
    document.title = `(${++S.unread}) Wyrmchime`;
    const s = more.file ? more.file.name : more.text.startsWith('\u0002') ? more.text.split('\u0002').slice(1, 4).filter((_, i) => i !== 1).join(' = ') : more.text;
    phone.tell(kind === 'from' ? `${p.name} (${t('Private Nachricht')})` : p.name, s);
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
    return URL.createObjectURL(new Blob([await r.arrayBuffer()], { type }));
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
  const react = e => () => send(27, [m.id >>> 24, m.id >>> 16 & 255, m.id >>> 8 & 255, m.id & 255], e);
  const e = h('div.msg' + (first ? '.first' : '') + (secret ? '.private' : ''), {},
    first ? face(m.name, m.uid) : h('span'),
    first ? h('div', {}, h('span.who', {}, m.name), h('span.dim', {}, `  #${m.uid} · ${m.time}` + (secret ? ' · ' + t(m.kind === 'to' ? 'privat von dir' : 'privat an dich') : ''))) : h('span'),
    h('div.body', {}, linked(m.text), m.file ? attachment(m.file) : null,
      m.card && (m.card.title || m.card.site) ? h('a.card', { href: /^https?:/.test(m.card.url) ? m.card.url : '#', target: '_blank', rel: 'noopener noreferrer' }, h('div.dim', {}, m.card.site), m.card.title) : null,
      m.marks?.length ? h('div.marks', {}, m.marks.map(([x, who]) => h('button' + (who.includes(S.uid) ? '.on' : ''), { onclick: react(x) }, `${x} ${who.length}`))) : null),
    h('div.react', {}, EMOJI.map(x => h('button', { onclick: react(x), 'aria-label': x }, x))));
  e.onclick = ev => { if (ev.target.closest('button,a,img,video')) return; document.querySelectorAll('.tapped').forEach(x => x !== e && x.classList.remove('tapped')); e.classList.toggle('tapped'); };
  return e;
}
let stick = true;
const bottom = () => { const c = $('.chat'); if (c && stick) c.scrollTop = c.scrollHeight; };
function drawChat(all) {
  const c = $('.chat');
  if (!c) return;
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
  waiting: new Map(), n: 0,
  offer(list) {
    for (const f of list) {
      if (!f.size) continue;
      const n = this.n = (this.n + 1) % 256;
      if (this.waiting.has(n)) { toast(t('Bitte kurz warten.')); break; }
      this.waiting.set(n, f);
      const size = new DataView(new ArrayBuffer(8));
      size.setBigUint64(0, BigInt(f.size));
      chatSend(24, n, S.dm, new Uint8Array(size.buffer), f.name || 'Bild.png');
    }
  },
  async allowed(n, token) {
    const f = this.waiting.get(n);
    this.waiting.delete(n);
    // Without a token the server has already said why not.
    if (!f || token.length !== 16) return;
    toast(t('Wird gesendet …'));
    const r = await fetch('datei/' + hex(token), { method: 'PUT', body: f }).catch(() => null);
    toast(r?.ok ? '' : `${t('Datei nicht gesendet')}: ${f.name}`);
  },
};

// ---- Sound
const audio = {
  ctx: null, mix: null, mic: null, stream: null, enc: null, seq: 0, dec: new Map(), hang: 0, level: 0, busy: null, problem: '',
  gate: store.get('gate', -48), device: store.get('mic', ''),
  /// Called from a click, so the browser lets sound out.
  async wake() {
    if (!this.ctx) {
      this.ctx = new AudioContext({ sampleRate: 48000, latencyHint: 'interactive' });
      await this.ctx.audioWorklet.addModule('worklet.js');
      this.mix = new AudioWorkletNode(this.ctx, 'mix', { numberOfInputs: 0, outputChannelCount: [2] });
      this.mix.connect(this.ctx.destination);
    }
    await this.ctx.resume();
  },
  start() { return this.busy ||= this.open().finally(() => { this.busy = null; draw(); }); },
  async open() {
    this.problem = '';
    try {
      await this.wake();
      if (this.stream || !inCall()) return;
      if (!window.AudioEncoder) throw 'Dieser Browser kann keinen Ton senden. Zuhören und Schreiben gehen trotzdem.';
      const stream = await navigator.mediaDevices.getUserMedia({ audio: { deviceId: this.device ? { ideal: this.device } : undefined, echoCancellation: true, noiseSuppression: true, autoGainControl: true, channelCount: 1 } });
      if (!inCall()) { stream.getTracks().forEach(x => x.stop()); return; }
      this.stream = stream;
      this.enc = new AudioEncoder({ output: c => this.packet(c), error: () => { this.enc = null; } });
      const config = { codec: 'opus', sampleRate: 48000, numberOfChannels: 1, bitrate: 32000 };
      const fine = { ...config, opus: { frameDuration: 20000, application: 'voip', signal: 'voice' } };
      const ok = await AudioEncoder.isConfigSupported(fine).then(r => r.supported, () => false);
      this.enc.configure(ok ? fine : config);
      const input = this.ctx.createMediaStreamSource(stream);
      this.mic = new AudioWorkletNode(this.ctx, 'mic', { numberOfOutputs: 0, channelCount: 1, channelCountMode: 'explicit' });
      this.mic.port.onmessage = ({ data }) => this.feed(data);
      input.connect(this.mic);
      this.input = input;
      stream.getTracks()[0].onended = () => { this.problem = t('Das Mikrofon ist weg.'); this.closeMic(); draw(); };
    } catch (e) {
      this.problem = t(typeof e === 'string' ? e : e.name === 'NotAllowedError' ? 'Der Browser erlaubt den Zugriff auf das Mikrofon nicht.' : 'Kein Mikrofon gefunden.');
    }
  },
  feed(pcm) {
    let sum = 0;
    for (const x of pcm) sum += x * x;
    const db = 10 * Math.log10(sum / pcm.length + 1e-10);
    this.level = Math.max(0, Math.min(1, (db + 80) / 70));
    if (db > this.gate) this.hang = 18; else if (this.hang) this.hang--;
    const me = myself();
    if (!this.hang || !inCall() || S.muted || S.deaf || S.away || me.rights & MUTE || !this.enc) return;
    S.speaking.set(S.me, performance.now());
    this.time = (this.time || 0) + 20000;
    const data = new AudioData({ format: 'f32-planar', sampleRate: 48000, numberOfFrames: pcm.length, numberOfChannels: 1, timestamp: this.time, data: pcm });
    this.enc.encode(data);
    data.close();
  },
  packet(c) {
    // On a slow line old sound is worth nothing.
    if (S.ws?.bufferedAmount > 60000 || c.byteLength > 400) return;
    const d = new Uint8Array(c.byteLength);
    c.copyTo(d);
    send(2, S.room, this.seq >> 8, this.seq & 255, d);
    this.seq = this.seq + 1 & 65535;
  },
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
    this.input?.disconnect(); this.mic?.disconnect();
    if (this.enc && this.enc.state !== 'closed') this.enc.close();
    this.stream = this.mic = this.input = this.enc = null; this.level = 0; this.hang = 0;
  },
  stop() { this.closeMic(); this.clear(); this.problem = ''; },
};
setInterval(() => {
  const now = performance.now();
  for (const e of document.querySelectorAll('[data-slot]')) {
    e.classList.toggle('talks', now - (S.speaking.get(+e.dataset.slot) || -1e9) < 300);
    e.classList.toggle('whispers', now - (S.whispers.get(+e.dataset.slot) || -1e9) < 300);
  }
  const l = $('.level i'); if (l) l.style.width = audio.level * 100 + '%';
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
  if (media === SCREEN ? !(S.watching && S.source === id) : !(S.people.get(id)?.state & CAMERA)) return;
  const name = id + '/' + media;
  if (!views.has(name)) views.set(name, new View(id, media));
  views.get(name).push(d[4] << 8 | d[5], key === 1, d.slice(6));
}
function forget(id, media) { views.get(id + '/' + media)?.close(); views.delete(id + '/' + media); }
function stopVideo() { for (const v of views.values()) v.close(); views.clear(); }
// Ask again for pictures that never came.
setInterval(() => {
  if (!S.ready || !window.VideoDecoder) return;
  for (const [id, p] of S.people) if (id !== S.me && p.state & CAMERA && !views.has(id + '/' + CAM)) send(19, id, CAM);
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
class Publisher {
  constructor(stream, media) {
    this.media = media; this.stream = stream; this.want = true; this.on = true; this.seq = Math.random() * 65536 | 0;
    this.fps = media === CAM ? 25 : 15; this.last = 0; this.size = '';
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
  frame(f) {
    const now = performance.now();
    const seen = this.media === CAM ? [...S.people].some(([id, p]) => id !== S.me && p.state & RECEIVES) : S.viewers > 0;
    if (!seen) this.want = true;
    // Encode only what the line can carry right now.
    if (!this.on || !seen || now - this.last < 1000 / this.fps - 6 || S.ws?.bufferedAmount > 200000 || this.enc.encodeQueueSize > 1) { f.close(); return; }
    this.last = now;
    const most = this.media === CAM ? 640 : 1920, scale = Math.min(1, most / f.displayWidth);
    const w = Math.round(f.displayWidth * scale / 2) * 2, hh = Math.round(f.displayHeight * scale / 2) * 2;
    try {
      if (this.size !== w + 'x' + hh) {
        this.size = w + 'x' + hh; this.want = true;
        this.enc.configure({ codec: this.media === CAM ? 'avc1.42e01f' : 'avc1.42e028', width: w, height: hh, bitrate: this.media === CAM ? 800000 : 3000000, framerate: this.fps, latencyMode: 'realtime', avc: { format: 'annexb' } });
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
    send(12, S.room, this.media, c.type === 'key' ? 1 : 0, this.seq >> 8, this.seq & 255, d);
    this.seq = this.seq + 1 & 65535;
  }
  stop() { this.on = false; this.stream.getTracks().forEach(x => { x.onended = null; x.stop(); }); if (this.enc.state !== 'closed') this.enc.close(); if (this.v) this.v.srcObject = null; }
}
let mirror = null;
async function toggleCamera() {
  if (S.camera) { stopCamera(); send(20, 0); draw(); return; }
  if (!window.VideoEncoder) { toast(t('Dieser Browser kann kein Bild senden.')); return; }
  const room = S.room;
  try {
    const s = await navigator.mediaDevices.getUserMedia({ video: { width: { ideal: 1280 }, height: { ideal: 720 }, frameRate: { ideal: 25 }, facingMode: 'user' } });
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
    const s = await navigator.mediaDevices.getDisplayMedia({ video: { frameRate: { ideal: 15 }, width: { max: 1920 } }, audio: false });
    if (S.room !== room || !inCall()) { s.getTracks().forEach(x => x.stop()); return; }
    S.sharing = s;
    s.getTracks()[0].onended = () => { if (S.sharing) toggleShare(); };
    send(11, 1);
  } catch { /* closed the dialog */ }
  draw();
}
function stopShare() { const s = S.sharing; S.sharing = false; sendScreen?.stop(); sendScreen = null; if (s) s.getTracks().forEach(x => { x.onended = null; x.stop(); }); }

// ---- Pages
let hide;
function toast(s) { $('#toast').textContent = s; clearTimeout(hide); hide = setTimeout(() => { $('#toast').textContent = ''; }, 5000); }
const button = (cls, i, label, onclick, word) => h('button' + cls + (word ? '' : '.icon'), { onclick, title: label, 'aria-label': label }, icon(i), word ? h('span.word', {}, label) : null);
function login(problem) {
  document.querySelectorAll('.over').forEach(x => x.remove());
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
  document.querySelectorAll('.over').forEach(x => x.remove());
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
  const pick = h('input', { type: 'file', multiple: true, hidden: true, onchange: () => { if (picking === targetVersion) files.offer([...pick.files]); else toast(t('Empfänger geändert. Versand abgebrochen.')); pick.value = ''; } });
  const chat = h('div.chat', { onscroll: () => { stick = chat.scrollHeight - chat.scrollTop - chat.clientHeight < 60; } });
  const main = h('div.main', {},
    h('nav.side', {}, h('div.head', {}, h('img', { src: 'icon.png', alt: '' }), h('div', {}, h('b', {}, 'Wyrmchime'), h('span.dim', { id: 'rtt' }, ''))), h('div', { id: 'rooms' })),
    h('main.stage', {}, h('header.top', {}, h('button.icon.menu', { onclick: e => { e.stopPropagation(); main.classList.add('open'); }, 'aria-label': t('Sprachräume') }, icon('users')), h('h1', { id: 'title' })),
      h('div.notes'), h('div.videos'), chat, h('div', { id: 'unsent' }), h('div', { id: 'to' }),
      h('div.write', {}, pick, button('', 'clip', t('Dateien senden'), () => { picking = targetVersion; pick.click(); }), input, button('.gold', 'send', t('Senden'), write))),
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
  drawRooms(); drawNotes(); drawBar();
  $('#title').textContent = roomName(S.room);
  $('.write textarea').placeholder = S.dm ? t('Private Nachricht') : t('Nachricht an {}', roomName(S.room));
  const to = S.people.get(S.dm);
  $('#to').replaceChildren(...(to ? [h('div.to', {}, icon('lock'), `${t('Private Nachricht')} · ${to.name}`, button('.plain', 'x', t('Schließen'), () => { target(0); draw(); }))] : []));
  const old = $('#lost');
  if (S.lost && !old) document.body.append(h('div.over', { id: 'lost' }, h('div.box', {}, h('div.spin'), h('h2', {}, t('Verbindung verloren')), h('span.dim', {}, t('Wird automatisch wiederhergestellt …')), button('', 'x', t('Trennen'), () => leave(), true))));
  if (!S.lost) old?.remove();
}
const BUILT_IN = { 1: 'beer', 2: 'swords', 3: 'hall' };
function drawRooms() {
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
      const flags = here ? [here.state & AGREES && 'captions', here.state & CAMERA && 'video', S.source === g.id && 'share', here.state & 4 && 'cup', here.state & 2 && 'deaf', here.rights & MUTE ? 'ban' : here.state & 1 && +id !== LOBBY && 'micoff'] : [];
      const kids = [f, h('span.n', {}, g.name + (g.id === S.me ? ` (${t('Du')})` : '')), (g.rights & 7) === 4 ? icon('crown') : (g.rights & 7) >= 2 ? icon('shield') : null, ...flags.filter(Boolean).map(icon)];
      return here && g.id !== S.me ? h('button.guest', { onclick: () => profile(g.id) }, kids) : h('div.guest', {}, kids);
    })];
  };
  const ids = Object.keys(S.rooms).filter(i => +i !== LOBBY);
  box.replaceChildren(...one(LOBBY), h('div.caption', {}, t('Sprachräume')), ...ids.flatMap(one));
}
function dialog(name, title, ...kids) {
  const o = h('div.over', { onclick: e => { if (e.target === o) o.remove(); } }, h('div.box', { role: 'dialog', 'aria-label': title }, h('div.head', {}, icon(name), h('h2', {}, title), button('.plain', 'x', t('Schließen'), () => o.remove())), kids));
  document.body.append(o);
  $('button', o).focus();
  return o;
}
document.addEventListener('keydown', e => { if (e.key === 'Escape') { document.querySelector('.over:not(#lost)')?.remove(); $('.main')?.classList.remove('open'); } });
function profile(id) {
  const p = S.people.get(id);
  if (!p) return;
  const range = h('input', { type: 'range', min: 0, max: 2, step: 0.05, value: S.gains.get(id) ?? 1, oninput: () => audio.gain(id, +range.value), 'aria-label': t('Lautstärke') });
  const o = dialog('users', p.name, h('span.dim', {}, `#${p.uid}`), h('span', {}, t('Lautstärke')), range,
    h('button', { onclick: () => { target(id); o.remove(); $('.main').classList.remove('open'); draw(); $('.write textarea').focus(); } }, icon('lock'), t('Private Nachricht')));
}
async function settings() {
  const all = (await navigator.mediaDevices?.enumerateDevices().catch(() => []) || []).filter(d => d.kind === 'audioinput' && d.deviceId);
  const list = h('select', { 'aria-label': t('Mikrofon'), onchange: async () => { audio.device = list.value; store.set('mic', list.value); if (audio.stream) { audio.closeMic(); await audio.start(); } } },
    h('option', { value: '' }, t('Systemstandard')), all.filter(d => d.deviceId !== 'default').map(d => h('option', { value: d.deviceId, selected: d.deviceId === audio.device }, d.label || t('Mikrofon'))));
  const range = h('input', { type: 'range', min: -80, max: -18, value: audio.gate, 'aria-label': t('Sprachschwelle'), oninput: () => { audio.gate = +range.value; db.textContent = range.value + ' dB'; store.set('gate', audio.gate); } });
  const db = h('span.dim', {}, audio.gate + ' dB');
  const tell = h('input', { type: 'checkbox', checked: store.get('notify', false), onchange: async () => { tell.checked = await phone.notify(tell.checked); } });
  dialog('sliders', t('Einstellungen'), t('Mikrofon'), list, h('div', {}, t('Sprachschwelle'), ' ', db), range, h('div.level', {}, h('i')),
    window.Notification && phone.worker ? h('label.tick', {}, tell, t('Neue Nachrichten melden')) : null, h('div', { id: 'install' }, phone.button()));
}
function drawNotes() {
  const box = $('.notes');
  if (!box) return;
  const agrees = myself().state & AGREES, list = [];
  if (audio.problem && inCall()) list.push(h('div.callout', { role: 'alert' }, icon('alert'), h('span', {}, audio.problem), h('button', { onclick: () => audio.start() }, t('Erneut versuchen'))));
  if (S.transcript === 1 && !agrees && !S.declined) list.push(h('div.callout.info', {}, icon('captions'), h('span', {}, t('Hier läuft eine Mitschrift. Deine Stimme wird nur mitgeschrieben, wenn du zustimmst.')), h('button', { onclick: () => send(23, 1) }, t('Zustimmen')), h('button', { onclick: () => { S.declined = true; drawNotes(); } }, t('Ablehnen'))));
  if (S.transcript === 1 && agrees) list.push(h('div.callout.info', {}, icon('captions'), h('span', {}, t('Deine Stimme wird mitgeschrieben.')), h('button', { onclick: () => { S.declined = true; send(23, 0); } }, t('Beenden'))));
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
  bar.replaceChildren(h('div.me', {}, f, h('div', {}, h('b', {}, me.name), call ? h('div.level', {}, h('i')) : h('span.dim', {}, t('Nicht im Gespräch')))),
    ...(call ? [
      button(S.muted ? '.off' : '.on', S.muted ? 'micoff' : 'mic', t(S.muted ? 'Mikro aus' : 'Mikro an'), flip('muted', () => { if (!audio.stream) audio.start(); }), true),
      button(S.deaf ? '.off' : '', S.deaf ? 'deaf' : 'ears', t(S.deaf ? 'Ton aus' : 'Ton an'), flip('deaf'), true),
      me.rights & NO_VIDEO ? null : button(S.camera ? '.on' : '', S.camera ? 'video' : 'videooff', t(S.camera ? 'Kamera ausschalten' : 'Kamera einschalten'), toggleCamera),
      me.rights & NO_VIDEO || !navigator.mediaDevices?.getDisplayMedia || !window.VideoEncoder ? null : button(S.sharing ? '.on' : '', S.sharing ? 'shareoff' : 'share', t(S.sharing ? 'Freigabe beenden' : 'Bildschirm teilen'), toggleShare),
    ] : []).filter(Boolean),
    button(S.away ? '.on' : '', 'cup', t('Abwesend'), flip('away')), h('span.space'), button('', 'sliders', t('Einstellungen'), settings),
    call ? button('.off', 'leave', t('Verlassen'), () => go(LOBBY), true) : button('', 'x', t('Trennen'), () => leave(), true));
}
S.link = location.hash.slice(1);
addEventListener('hashchange', () => { if (!S.ready && location.hash.length > 1) { S.link = location.hash.slice(1); login(); } });
await language().catch(() => {});
phone.start();
login();
