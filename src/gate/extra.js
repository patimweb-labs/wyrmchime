// What a round needs beyond talking and writing: dice, emoji, effects, sounds,
// whispering, the transcript, rights and rooms, settings. The server checks
// every order again, so nothing here decides what somebody may do.
import { S, $, h, t, icon, button, dialog, toast, send, state, store, hex, enc, inCall, myself, draw, face, say, HEARS, audio, go, roomName, target, loaded, phone, V, cameraWish, changeVideo, toggleCamera, toggleShare, LOBBY, MUTE, SILENT, NO_VIDEO, AGREES } from './app.js';
import { K, agree, beginWhisper, check, number } from './sealed.js';
const NO_GAME = 64, NO_COUNCIL = 128, SCRIBES = 512;
const rank = p => (p?.rights || 0) & 7;
const ROLES = () => [t('Gast'), t('Mitglied'), t('Moderator'), t('Admin'), t('Inhaber')];
const manages = p => rank(myself()) >= 2 && rank(myself()) > rank(p);
const order = (op, uid) => send(7, `${op} ${uid}`);
const lockOf = room => ({ 2: NO_GAME, 3: NO_COUNCIL })[room] || 0;
const mayEnter = (p, id, r) => rank(p) >= r.rank && !(p.rights & lockOf(id));

// ---- Building blocks
const hint = s => h('span.dim', {}, s);
const wide = (cls, i, label, onclick) => { const b = button(cls, i, label, onclick, true); b.classList.add('wide'); return b; };
function tick(label, on, change) {
  const box = h('input', { type: 'checkbox', checked: on, onchange: () => change(box.checked) });
  return h('label.tick', {}, box, h('span', {}, label));
}
function slide(label, value, min, max, step, show, change) {
  const out = h('b', {}, show(value));
  const bar = h('input', { type: 'range', min, max, step, value, 'aria-label': label, oninput: () => { out.textContent = show(+bar.value); change(+bar.value); } });
  return h('div.slide', {}, h('div', {}, h('span', {}, label), out), bar);
}
function segments(labels, now, pick) {
  return h('div.segments', { role: 'tablist' }, labels.map((l, i) => h('button' + (i === now ? '.on' : ''), { type: 'button', role: 'tab', 'aria-selected': String(i === now), onclick: () => pick(i) }, l)));
}
const choice = (label, all, now, pick) => {
  const s = h('select', { 'aria-label': label, onchange: () => pick(s.value) }, all.map(([v, name]) => h('option', { value: v, selected: String(v) === String(now) }, name)));
  return s;
};
const percent = v => Math.round(v * 100) + ' %';

// A dialog that follows what the server says. It is only built again when its
// mark changes, so a slider in use stays under the finger.
let live = null;
function panel(name, title, mark, build) {
  live?.box.remove();
  const body = h('div.body', {}), box = dialog(name, title, body);
  const me = live = { box, last: null, again() { me.last = null; refresh(); }, close() { box.remove(); if (live === me) live = null; } };
  me.run = () => {
    const now = JSON.stringify(mark());
    if (now === me.last) return;
    me.last = now;
    const kids = build(me);
    if (!kids) { me.close(); return; }
    body.replaceChildren(...[kids].flat(9).filter(k => k));
  };
  me.run();
  return me;
}
export function refresh() {
  if (!live) return;
  if (!live.box.isConnected) { live = null; return; }
  live.run();
}
function place(p, anchor) {
  const a = anchor.getBoundingClientRect(), w = p.offsetWidth, hh = p.offsetHeight;
  p.style.left = Math.max(8, Math.min(a.left, innerWidth - w - 8)) + 'px';
  p.style.top = Math.max(8, a.top > hh + 12 ? a.top - hh - 6 : Math.min(a.bottom + 6, innerHeight - hh - 8)) + 'px';
}
/// Small window above a button. A second click closes it.
function popup(anchor, name, ...kids) {
  const old = $('.popup');
  old?.remove();
  if (old?.dataset.name === name) return;
  const p = h('div.popup', { 'data-name': name }, kids);
  document.body.append(p);
  place(p, anchor);
  // On a phone the keyboard would cover it.
  if (matchMedia('(hover:hover)').matches) $('input', p)?.focus({ preventScroll: true });
  return p;
}
const closePopup = () => $('.popup')?.remove();
document.addEventListener('pointerdown', e => { if (!e.target.closest('.popup,[data-popup]')) closePopup(); });
document.addEventListener('keydown', e => { if (e.key === 'Escape') closePopup(); });

// ---- Emoji, GIFs, effects
const QUICK = ['👍', '❤', '😂', '🎉', '🔥', '😮', '😢', '🐉'];
let table;
const emojis = async () => table ||= (await (await fetch('emoji.tsv')).text()).split('\n').filter(Boolean).map(l => l.split('\t'));
const emojiButton = (e, pick) => h('button.emoji', { type: 'button', onclick: () => pick(e), 'aria-label': e }, e);
function emojiGrid(pick) {
  const grid = h('div.grid', {});
  const find = h('input', { placeholder: t('Emoji suchen'), 'aria-label': t('Emoji suchen'), oninput: () => fill() });
  const fill = async () => {
    const words = find.value.trim().toLowerCase().split(/\s+/);
    grid.replaceChildren(...(await emojis()).filter(([, w]) => words.every(q => (w || '').includes(q))).map(([e]) => emojiButton(e, pick)));
  };
  fill();
  return [find, grid];
}
const EFFECTS = () => [['🎉', t('Konfetti')], ['🎆', t('Feuerwerk')], ['❤', t('Herzen')], ['✨', t('Funkeln')], ['🫧', t('Seifenblasen')], ['🌠', t('Sternschnuppen')]];
let gifs = null;
export function emojiMenu(anchor) {
  const input = $('.write textarea');
  const p = popup(anchor, 'emoji');
  if (!p) return;
  const tabs = ['Emojis', S.giphy && 'GIFs', 'Effekte'].filter(Boolean);
  const names = tabs.map(x => x === 'Emojis' ? t('Emojis') : x === 'GIFs' ? t('GIFs') : t('Effekte'));
  const show = i => {
    gifs = null;
    const body = tabs[i] === 'GIFs' ? gifTab() : tabs[i] === 'Effekte' ? effectTab() : emojiGrid(e => { input.setRangeText(e, input.selectionStart, input.selectionEnd, 'end'); input.oninput(); });
    p.replaceChildren(segments(names, i, show), ...body);
    place(p, anchor);
  };
  show(0);
}
function effectTab() {
  return [hint(t('Lass ein Emoji für alle im Raum aufsteigen:')), h('div.row', {}, QUICK.map(e => emojiButton(e, () => send(28, 255, e)))),
    hint(t('Oder ein Effekt über das ganze Fenster:')), h('div.two', {}, EFFECTS().map(([e, name], i) => h('button', { type: 'button', onclick: () => send(28, i) }, e, ' ', name))),
    store.get('effects', true) ? null : hint(t('Bei dir sind Effekte in den Einstellungen ausgeschaltet.'))].filter(Boolean);
}
function gifTab() {
  let wait;
  const list = h('div.gifs', {}, h('div.spin'));
  const ask = () => { gifs = list; list.replaceChildren(h('div.spin')); send(29, find.value.trim()); };
  const find = h('input', { placeholder: t('GIF suchen'), 'aria-label': t('GIF suchen'), maxlength: 60, oninput: () => { clearTimeout(wait); wait = setTimeout(ask, 750); } });
  ask();
  return [find, list, hint('Powered by GIPHY')];
}
export function gifsFound(all) {
  if (!gifs?.isConnected) return;
  const list = gifs;
  list.replaceChildren(...all.map(g => {
    const img = h('img', { alt: 'GIF' });
    loaded({ token: hex(g.picture.token) }, 'image/gif').then(u => { img.src = u; }, () => img.remove());
    return h('button', { type: 'button', onclick: () => { K.gifs.push({ slot: S.dm, uid: S.dm ? S.people.get(S.dm)?.uid : 0, room: S.room }); send(31, 0, g.id); closePopup(); } }, img);
  }));
  if (!all.length) list.append(hint(t('Nichts gefunden.')));
}
export function reactMenu(anchor, react) {
  const pick = e => { react(e); closePopup(); };
  popup(anchor, 'react' + anchor.dataset.popup, h('div.row', {}, QUICK.map(e => emojiButton(e, pick))), ...emojiGrid(pick));
}
export const jumbo = s => /^(?:\p{Extended_Pictographic}\uFE0F?\s*){1,5}$/u.test(s || '');

// The same pictures as in the app, drawn from the same numbers.
const LASTS = 4.5, TAU = Math.PI * 2;
const running = [];
let canvas = null;
function random(seed, i, k) {
  let x = (seed ^ Math.imul(i, 0x9E3779B9) ^ Math.imul(k, 0x85EBCA6B)) >>> 0;
  for (let n = 0; n < 2; n++) { x = Math.imul(x ^ x >>> 15, 0x2C1B3C6D) >>> 0; x = Math.imul(x ^ x >>> 12, 0x297A2D39) >>> 0; }
  return ((x ^ x >>> 15) >>> 0) / 4294967295;
}
export function effect(from, kind, emoji) {
  if (!store.get('effects', true) || matchMedia('(prefers-reduced-motion:reduce)').matches || document.hidden || running.length >= 40) return;
  running.push({ start: performance.now(), seed: running.length * 977 + from * 31 + kind, kind, emoji, name: S.people.get(from)?.name || '' });
  if (canvas) return;
  canvas = h('canvas', { id: 'effects', 'aria-hidden': 'true' });
  document.body.append(canvas);
  requestAnimationFrame(paint);
}
function paint(now) {
  const scale = devicePixelRatio || 1, w = innerWidth, hh = innerHeight, c = canvas.getContext('2d');
  if (canvas.width !== Math.round(w * scale) || canvas.height !== Math.round(hh * scale)) { canvas.width = Math.round(w * scale); canvas.height = Math.round(hh * scale); }
  c.setTransform(scale, 0, 0, scale, 0, 0);
  c.clearRect(0, 0, w, hh);
  for (let i = running.length; i--;) if (now - running[i].start > LASTS * 1000) running.splice(i, 1);
  if (!running.length) { canvas.remove(); canvas = null; return; }
  const css = getComputedStyle(document.documentElement);
  const colors = [css.getPropertyValue('--gold'), css.getPropertyValue('--mint'), css.getPropertyValue('--red'), '#818cf8', '#f472b6', '#38bdf8'];
  for (const e of running) {
    c.save();
    const s = Math.max(0, (now - e.start) / 1000);
    if (e.kind === 255) fly(c, w, hh, s, e); else shower(c, w, hh, s, e.seed, e.kind, colors);
    c.restore();
  }
  requestAnimationFrame(paint);
}
const clamp = (v, a = 0, b = 1) => Math.min(b, Math.max(a, v));
function glyph(c, x, y, e, size, alpha) {
  c.globalAlpha = clamp(alpha); c.font = size + 'px sans-serif'; c.textAlign = 'center'; c.textBaseline = 'middle'; c.fillStyle = '#fff';
  c.fillText(e, x, y);
}
function fly(c, w, hh, time, e) {
  const x0 = w * (0.25 + 0.5 * random(e.seed, 0, 9));
  for (let i = 0; i < 5; i++) {
    const r = k => random(e.seed, i, k), s = time - i * 0.14;
    if (s < 0) continue;
    const rise = s / 3.2, a = clamp((1 - rise) * 3);
    const x = x0 + (r(1) - 0.5) * 130 + Math.sin(s * 2.4 + r(2) * TAU) * 16, y = hh - 80 - rise * hh * (0.65 + 0.25 * r(3));
    glyph(c, x, y, e.emoji, i % 2 ? 28 : 40, a);
    if (!i && rise < 1) glyph(c, x, y + 34, e.name, 12, a);
  }
}
function shower(c, w, hh, s, seed, kind, colors) {
  const a = clamp((LASTS - s) / 0.8), dot = (x, y, r) => { c.beginPath(); c.arc(x, y, r, 0, TAU); };
  const line = (x1, y1, x2, y2, width, color, alpha) => { c.globalAlpha = clamp(alpha); c.strokeStyle = color; c.lineWidth = width; c.beginPath(); c.moveTo(x1, y1); c.lineTo(x2, y2); c.stroke(); };
  if (kind === 0) for (let i = 0; i < 150; i++) {
    const r = k => random(seed, i, k), spin = s * (3 + 6 * r(6)) + r(7) * TAU, x = 5 + 5 * r(8), y = (3 + 4 * r(9)) * Math.max(0.2, Math.abs(Math.cos(spin * 0.7)));
    c.save();
    c.translate((r(3) + Math.sin(s * (1 + r(4)) + r(5) * TAU) * 0.02) * w, (-0.35 * r(1) - 0.05 + s * (0.28 + 0.2 * r(2))) * hh);
    c.rotate(spin); c.globalAlpha = a; c.fillStyle = colors[i % 6]; c.fillRect(-x, -y, 2 * x, 2 * y);
    c.restore();
  } else if (kind === 1) for (let b = 0; b < 7; b++) {
    const r = k => random(seed, b, k), at = s - b * 0.42, up = 0.45;
    if (at < 0 || at >= 1.9) continue;
    const x = (0.12 + 0.76 * r(1)) * w, y = (0.14 + 0.36 * r(2)) * hh, color = colors[(b + seed % 6) % 6];
    if (at < up) { const q = 1 - at / up, top = y + q * q * (hh - y); line(x, top, x, top + 16, 2.5, color, 1); continue; }
    const after = at - up, alpha = clamp(1 - after / 1.4);
    for (let i = 0; i < 46; i++) {
      const q = k => random(seed + b, i, k + 20), turn = TAU * (i + q(1)) / 46, dx = Math.cos(turn), dy = Math.sin(turn);
      const far = (1 - Math.exp(-3 * after)) * (70 + 90 * q(2)) * clamp(hh / 700, 0.6, 1.4), ex = x + dx * far, ey = y + dy * far + 55 * after * after;
      line(ex - dx * 9 * alpha, ey - dy * 9 * alpha, ex, ey, 2.2, color, alpha);
    }
  } else if (kind === 2 || kind === 3) for (let i = 0; i < (kind === 2 ? 34 : 40); i++) {
    const r = k => random(seed, i, k), size = [20, 28, 40][i % 3];
    if (kind === 2) { glyph(c, (r(3) + Math.sin(s * 2 + r(4) * TAU) * 0.018) * w, (1.1 + 0.5 * r(1) - s * (0.3 + 0.25 * r(2))) * hh, '❤️', size, a); continue; }
    const p = s * (0.7 + 0.6 * r(1)) + r(2), place = Math.floor(p);
    glyph(c, random(seed + place, i, 5) * w, random(seed + place, i, 6) * hh, '✨', size, a * Math.sin((p - place) * Math.PI));
  } else if (kind === 4) for (let i = 0; i < 42; i++) {
    const r = k => random(seed, i, k), size = 7 + 22 * r(5), x = (r(3) + Math.sin(s * 1.7 + r(4) * TAU) * 0.015) * w, y = (1.1 + 0.6 * r(1) - s * (0.26 + 0.22 * r(2))) * hh, color = colors[[1, 5, 3][i % 3]];
    dot(x, y, size); c.globalAlpha = 0.12 * a; c.fillStyle = color; c.fill(); c.globalAlpha = 0.75 * a; c.strokeStyle = color; c.lineWidth = 1.3; c.stroke();
    dot(x - size * 0.36, y - size * 0.36, size * 0.15); c.globalAlpha = 0.7 * a; c.fillStyle = '#fff'; c.fill();
  } else for (let i = 0; i < 20; i++) {
    const r = k => random(seed, i, k), q = (s - r(1) * 3) / (0.7 + 0.5 * r(2));
    if (q < 0 || q >= 1) continue;
    const x = (0.15 + 1.05 * r(3)) * w - 0.82 * q * Math.max(w, hh) * 0.6, y = (-0.05 + 0.35 * r(4)) * hh + 0.57 * q * Math.max(w, hh) * 0.6, alpha = Math.sin(q * Math.PI);
    for (let k = 0; k < 8; k++) line(x + 0.82 * k * 13, y - 0.57 * k * 13, x + 0.82 * (k + 1) * 13, y - 0.57 * (k + 1) * 13, 3.2 - k * 0.35, colors[0], alpha * (1 - k / 8));
    dot(x, y, 2.6); c.globalAlpha = alpha; c.fillStyle = '#fff'; c.fill();
  }
}

// ---- Dice
let dice = [1, 0];
export function diceMenu(anchor) {
  const number = (label, i, min, max) => {
    const n = h('input', { type: 'number', min, max, value: dice[i], 'aria-label': label, oninput: () => { dice[i] = clamp(Math.round(+n.value) || 0, min, max); } });
    return h('label', {}, label, n);
  };
  const roll = sides => {
    const [n, bonus] = dice;
    say(`/w ${Math.max(1, n)}w${sides}${bonus ? (bonus > 0 ? '+' : '') + bonus : ''}`);
    closePopup();
  };
  popup(anchor, 'dice', h('div.row.dice', {}, number(t('Anzahl'), 0, 1, 20), number(t('Bonus'), 1, -50, 50)),
    h('div.four', {}, [4, 6, 8, 10, 12, 20, 100].map(s => h('button' + (s === 20 ? '.gold' : ''), { type: 'button', onclick: () => roll(s) }, 'W' + s))),
    hint(t('Oder schreib /w 2w20h1+5: zwei Würfel, der höhere zählt.')));
}

// ---- Whispering
/// Packets already encoded were meant for somebody else, so they are dropped.
export function whisper(id) {
  if (S.whisper === id) return;
  // Quiet until it is certain that only this person hears it.
  S.whisper = id;
  if (id && !beginWhisper(id)) { endWhisper(); return; }
  audio.renew();
  draw();
}
/// The voice must not suddenly reach everybody.
export function endWhisper() {
  if (!S.whisper) return;
  whisper(0);
  S.muted = true;
  state();
}

// ---- People
function findPerson(id) {
  const near = S.people.get(id);
  if (near) return [S.room, near];
  for (const [room, r] of Object.entries(S.rooms)) {
    const g = r.people.find(g => g.id === id);
    if (g) return [+room, { ...g, state: 0 }];
  }
}
export function relocate(id, uid, room) {
  if (id === S.me) go(room); else order('raum' + room, uid);
}
/// Whether it is really this person, and nobody in between.
function safety(uid, me) {
  const w = K.who.get(uid);
  if (!w) return [];
  if (w.trust === 'outside') return [hint(t('Noch ohne Schlüssel, liest nicht mit.'))];
  const good = w.trust === 'checked';
  const state = good ? t('Geprüft') : w.trust === 'changed' ? t('Achtung: Das ist ein anderes Gerät als bisher.') : t('Noch nicht geprüft');
  return [h('b' + (w.trust === 'changed' ? '.red' : ''), {}, icon(good ? 'checked' : w.trust === 'changed' ? 'alert' : 'shield'), ` ${t('Sicherheitsnummer')} · ${state}`), h('div.number', {}, number(uid) || ''),
    hint(t('Vergleicht die Nummer über einen anderen Weg, am besten persönlich. Ist sie bei beiden gleich, liest niemand mit.')),
    hint(t('Im Browser: Der Schutz vor dem Serverbetreiber ist schwächer, weil er die Seite selbst ausliefert.')),
    wide(good ? '' : '.on', 'checked', good ? t('Prüfung zurücknehmen') : t('Als geprüft markieren'), () => { check(uid, !good); me.again(); })];
}
export function profile(id) {
  const uid = findPerson(id)?.[1].uid;
  if (!uid) return;
  let sure = false;
  // Slots are given away again: only as long as it is the same person.
  const now = () => { const f = findPerson(id); return f && f[1].uid === uid ? f : null; };
  panel('user', now()[1].name, () => { const f = now(); return f && [f[0], f[1].rights, f[1].name, S.whisper, rank(myself()), sure, JSON.stringify(K.who.get(uid)), S.gains.get(id) === 0]; }, me => {
    const f = now();
    if (!f) return;
    const [room, p] = f, out = [hint(`${ROLES()[rank(p)]} · ${t('Nutzer')} #${uid}`)];
    if (id === S.me) return [...out, hint(t('Nenne einem Admin deine Nutzer-ID, damit er dir Rechte geben kann.')), wide('', 'shield', t('Rechte und Räume'), admin)];
    if (room === S.room) {
      out.push(...safety(uid, me));
      out.push(slide(t('Lautstärke bei dir'), S.gains.get(id) ?? 1, 0, 2, 0.05, percent, v => audio.gain(id, v)),
        tick(t('Nur für mich stummschalten'), S.gains.get(id) === 0, on => { audio.gain(id, on ? 0 : 1); me.again(); }));
      if (inCall()) out.push(wide(S.whisper === id ? '.on' : '', 'ear', S.whisper === id ? t('Nicht mehr flüstern') : t('Flüstern'), () => { whisper(S.whisper === id ? 0 : id); me.close(); }));
      out.push(wide('.gold', 'chat', t('Private Nachricht'), () => { target(id); me.close(); $('.main').classList.remove('open'); draw(); $('.write textarea').focus(); }));
    }
    if (!manages(p)) return out;
    const mine = rank(myself());
    out.push(h('div.caption', {}, t('MODERATION')));
    for (const [bit, label, lock, free, least] of [
      [MUTE, t('Mikrofon sperren'), 'stumm', 'sprechen', 2], [SILENT, t('Chat sperren'), 'chatstop', 'chat', 2], [NO_VIDEO, t('Video sperren'), 'videostop', 'video', 2],
      S.rooms[2] && [NO_GAME, t('Spielrunde sperren'), 'spielstop', 'spiel', 3], S.rooms[3] && [NO_COUNCIL, t('Ratssaal sperren'), 'ruhestop', 'ruhe', 3],
      rank(p) < 3 && [SCRIBES, t('Mitschrift erlauben'), 'schreiber', 'keinschreiber', 3]].filter(Boolean))
      if (mine >= least) out.push(tick(label, !!(p.rights & bit), on => order(on ? lock : free, uid)));
    const rooms = Object.entries(S.rooms).filter(([i, r]) => mayEnter(p, +i, r) || +i === room).map(([i]) => [i, roomName(+i)]);
    out.push(hint(t('Verschieben nach')), choice(t('Verschieben nach'), rooms, room, v => relocate(id, uid, +v)));
    if (mine >= 3) out.push(hint(t('Rolle')), segments(ROLES().slice(0, mine), rank(p), i => { if (i !== rank(p)) order(['gast', 'mitglied', 'moderator', 'admin'][i], uid); }));
    const kick = wide('', 'leave', t('Trennen'), () => order('kick', uid));
    kick.title = t('Trennt die Verbindung. Die Person kann wiederkommen.');
    const ban = mine >= 3 && wide('.off', 'ban', sure ? t('Wirklich sperren?') : t('Sperren'), () => { if (sure) order('sperren', uid); sure = !sure; me.again(); });
    if (ban) ban.title = t('Sperrt diese Geräteidentität dauerhaft.');
    return [...out, h('div.two', {}, kick, ban)];
  });
}

// ---- Rights and rooms
const ACTIONS = () => [['info', t('Rechte anzeigen')], ['mitglied', t('Mitglied')], ['moderator', t('Moderator')], ['admin', t('Admin')], ['gast', t('Gast')], ['stumm', t('Mikrofon sperren')], ['sprechen', t('Mikrofon freigeben')],
  ['chatstop', t('Chat sperren')], ['chat', t('Chat freigeben')], ['videostop', t('Video sperren')], ['video', t('Video freigeben')], ['schreiber', t('Mitschrift erlauben')], ['keinschreiber', t('Mitschrift verbieten')],
  ['spielstop', t('Spielrunde sperren')], ['spiel', t('Spielrunde freigeben')], ['ruhestop', t('Ratssaal sperren')], ['ruhe', t('Ratssaal freigeben')], ['lounge', t('In die Taverne')], ['spielrunde', t('In die Spielrunde')], ['ruhezone', t('In den Ratssaal')],
  ['kick', t('Verbindung trennen')], ['sperren', t('Identität sperren')], ['entsperren', t('Identität entsperren')]];
const when = s => new Date(s * 1000).toLocaleString([], { day: '2-digit', month: '2-digit', hour: '2-digit', minute: '2-digit' });
export function admin() {
  let tab = 0, asked = -1;
  const kept = {};
  const text = (id, label, more) => h('input', { placeholder: label, 'aria-label': label, value: kept[id] || '', oninput: e => { kept[id] = e.target.value; }, ...more });
  const all = () => {
    const r = rank(myself());
    return [r >= 2 && [t('Nutzer'), users], r >= 3 && [t('Räume'), rooms], r >= 3 && [t('Einladen'), links], r >= 3 && [t('Protokoll'), log], r === 4 && [t('Sicherung'), backup], r < 4 && [t('Einmalcode'), claim]].filter(Boolean);
  };
  const users = me => {
    const who = text('who', t('Nutzer-ID, zum Beispiel 12'), { inputmode: 'numeric' });
    return [hint(t('Wer im Raum ist, lässt sich leichter per Klick auf den Namen verwalten. Hier geht es auch, wenn jemand offline ist.')), who,
      choice(t('Rechte anzeigen'), ACTIONS(), kept.op || 'info', v => { kept.op = v; }),
      wide('.gold', 'check', t('Anwenden'), () => { const id = who.value.trim().replace(/^#/, ''); if (/^[1-9]\d*$/.test(id)) { order(kept.op || 'info', id); me.close(); } else who.focus(); })];
  };
  const rooms = me => [...roomForm(() => {}), h('div.caption', {}, t('SPRACHRÄUME')), Object.keys(S.rooms).filter(i => +i !== LOBBY).map(i => h('div.line', {}, h('span', {}, roomName(+i)), button('.off', 'trash', t('Raum löschen'), () => { me.close(); dropRoom(+i); })))];
  const links = () => {
    const now = Date.now() / 1000, who = text('guest', t('Für wen? (freiwillig)'), { maxlength: 30 });
    return [hint(t('Wer den Link öffnet, kommt mit dem Browser herein, ohne etwas zu installieren.')), who,
      segments([t('1 Tag'), t('7 Tage'), t('30 Tage')], kept.days ?? 1, i => { kept.days = i; live.again(); }),
      wide('.gold', 'ticket', t('Link erstellen'), () => { const hours = [24, 168, 720][kept.days ?? 1]; send(33, hours >> 8, hours & 255, who.value.trim()); kept.guest = ''; }),
      S.made ? [h('div.made', {}, S.made), hint(t('Der Link wird nur jetzt angezeigt.')), wide('', 'copy', t('Link kopieren'), () => copy(S.made, t('Link kopiert.')))] : null,
      S.links.map(l => {
        const over = l.revoked || l.ends <= now;
        const id = new DataView(new ArrayBuffer(8)); id.setBigInt64(0, BigInt(l.id));
        return h('div.line', {}, h('span', {}, h('div' + (over ? '.dim' : ''), {}, l.label || t('Ohne Namen')), hint(`${l.revoked ? t('widerrufen') : over ? t('abgelaufen') : t('bis {}', when(l.ends))} · ${l.guests === 1 ? t('1 Person') : t('{} Personen', l.guests)}`)),
          over ? null : button('.off', 'trash', t('Widerrufen'), () => send(35, new Uint8Array(id.buffer))));
      }), S.links.length ? hint(t('Widerrufen trennt auch Gäste, die über den Link gekommen sind. Mitglieder bleiben.')) : null];
  };
  const log = () => [hint(t('Was Moderatoren und Admins getan haben. Einträge bleiben 90 Tage.')),
    S.log.length ? S.log.map(([at, uid, name, what, about]) => h('div', {}, t(what || 'Person verschoben') + (about ? ' · ' + t(about) : ''), h('div.dim', {}, `${when(at)} · ${name} #${uid}`))) : hint(t('Noch keine Einträge.'))];
  const backup = () => {
    const out = [hint(t('Enthält Einladung, Serverschlüssel, Rollen, Räume und Chatverlauf. Wer Datei und Passwort hat, kann sich als dein Server ausgeben.'))];
    if (S.backup) return [...out, hint(t('Die Sicherung ist fertig und wartet 15 Minuten.')), wide('.gold', 'save', t('Speichern'), async () => {
      try { download(await loaded({ token: S.backup }, 'application/octet-stream'), `wyrmchime-${today()}.wcb`); } catch { toast(t('Die Sicherung ist fehlgeschlagen.')); }
    })];
    if (S.packing) return [...out, h('div.spin')];
    const secret = h('input', { type: 'password', autocomplete: 'new-password', placeholder: t('Neues Passwort, mindestens 10 Zeichen'), 'aria-label': t('Neues Passwort, mindestens 10 Zeichen') });
    return [...out, secret, wide('.gold', 'lock', t('Sicherung erstellen'), () => { if (enc.encode(secret.value).length < 10) { secret.focus(); return; } S.packing = true; send(36, secret.value); refresh(); }),
      hint(t('Merk dir das Passwort gut: Ohne es ist die Sicherung wertlos.'))];
  };
  const claim = me => {
    const code = h('input', { type: 'password', autocomplete: 'off', placeholder: 'WC-…', 'aria-label': t('Einmalcode') });
    return [hint(t('Nur für die Ersteinrichtung: Der Einmalcode steht im Protokoll des Servers und macht dich zum Inhaber.')), code,
      wide('.gold', 'crown', t('Server übernehmen'), () => { const c = code.value.trim().replace(/^WYRMCHIME_ADMIN_CODE=/, ''); if (c) { send(6, c); me.close(); } })];
  };
  S.made = '';
  panel('shield', t('Rechte und Räume'), () => [rank(myself()), tab, S.links, S.made, S.log, S.backup, S.packing, S.rooms && Object.keys(S.rooms)], me => {
    const tabs = all();
    tab = Math.min(tab, tabs.length - 1);
    const kind = tabs[tab][1] === links ? 34 : tabs[tab][1] === log ? 37 : 0;
    if (asked !== tab) { asked = tab; if (kind) send(kind); }
    return [tabs.length > 1 ? segments(tabs.map(x => x[0]), tab, i => { tab = i; me.again(); }) : null, tabs[tab][1](me)];
  });
}
function roomForm(done) {
  let who = 0;
  const name = h('input', { placeholder: t('Raumname'), 'aria-label': t('Raumname'), maxlength: 40, onkeydown: e => { if (e.key === 'Enter') make(); } });
  const make = () => { const n = name.value.trim(); if (!n || enc.encode(n).length > 40) { name.focus(); return; } send(17, who, n); name.value = ''; done(); };
  return [hint(t('Neuer Raum')), name, hint(t('Zutritt')), choice(t('Zutritt'), [t('Alle'), t('Ab Mitglied'), t('Ab Moderator'), t('Ab Admin')].map((x, i) => [i, x]), 0, v => { who = +v; }), wide('.gold', 'plus', t('Raum erstellen'), make)];
}
export function newRoom() {
  const me = panel('door', t('Neuer Raum'), () => 0, () => roomForm(() => me.close()));
  $('input', me.box).focus();
}
function dropRoom(id) {
  const people = S.rooms[id]?.people.length;
  panel('trash', t('Raum löschen'), () => !!S.rooms[id], me => S.rooms[id] && [t('„{}“ wirklich löschen?', roomName(id)), people ? hint(t('Wer gerade drin ist, kommt in die Vorhalle.')) : null, wide('.off', 'trash', t('Raum löschen'), () => { send(18, id); me.close(); })]);
}
const today = () => new Date().toLocaleDateString('sv');
function download(href, name) { h('a', { href, download: name }).click(); }
async function copy(s, done) { try { await navigator.clipboard.writeText(s); toast(done); } catch { toast(t('Nicht gespeichert: {}', '')); } }

// ---- Transcript
const spoken = at => new Date(at * 1000).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' });
export function drawTranscript() {
  const box = $('.script');
  if (!box) return;
  const show = S.reading && S.transcript !== 3;
  box.hidden = !show; $('.chat').hidden = show;
  const tab = $('#reading');
  tab.hidden = S.transcript === 3; tab.classList.toggle('on', show); tab.classList.toggle('live', S.transcript === 1);
  tab.title = show ? t('Chat wieder zeigen') : t('Mitschrift');
  if (!show) return;
  const on = S.transcript === 1, may = rank(myself()) >= 3 || myself().rights & SCRIBES, some = S.lines.length > 0;
  const begin = label => { const b = button('.gold', 'captions', label, () => { K.starter = true; send(22, 1); }, true); b.disabled = !may; if (!may) b.title = t('Die Mitschrift dürfen nur Admins starten und beenden, oder wem sie es erlauben.'); return b; };
  if (!on && !some) {
    box.replaceChildren(h('div.empty', {}, icon('captions'), h('h1', {}, t('Mitschrift')), S.transcript === 2 ? [hint(t('Der Server lädt gerade das Sprachmodell. Das passiert nur einmal.')), h('div.spin')]
      : [hint(t('Der Server schreibt mit, wer was sagt: jede Stimme einzeln, mit Namen und Uhrzeit. Nur wer zustimmt, wird mitgeschrieben. Nichts davon wird auf dem Server gespeichert.')), hint(t(HEARS)), begin(t('Mitschrift starten'))]));
    return;
  }
  const old = $('.lines', box), low = !old || old.scrollHeight - old.scrollTop - old.clientHeight < 60, at = old?.scrollTop;
  const text = () => S.lines.map(l => `[${spoken(l[2])}] ${l[1]}: ${l[3]}\n`).join('');
  const stop = button('.off', 'stop', t('Beenden'), () => send(22, 0), true);
  stop.disabled = !may;
  const save = button('', 'save', t('Speichern'), () => { const u = URL.createObjectURL(new Blob([text()], { type: 'text/plain' })); download(u, `${t('Mitschrift')} ${roomName(S.room)} ${today()}.txt`); setTimeout(() => URL.revokeObjectURL(u), 10000); });
  const take = button('', 'copy', t('Kopieren'), () => copy(text(), t('Mitschrift kopiert.')));
  save.disabled = take.disabled = !some;
  let before;
  const lines = h('div.lines', {}, some ? S.lines.map(l => {
    const first = before !== l[0];
    before = l[0];
    return h('div.msg' + (first ? '.first' : ''), {}, first ? face(l[1], l[0]) : h('span'), first ? h('div', {}, h('span.who', {}, l[1]), hint(`  #${l[0]} · ${spoken(l[2])}`)) : h('span'), h('div.body', {}, l[3]));
  }) : hint(t('Sobald jemand spricht, erscheint hier der Text.')));
  box.replaceChildren(h('div.row', {}, h('b' + (on ? '.red' : '.dim'), {}, on ? t('Läuft') : t('Beendet')), h('span.space'), take, save, on ? stop : begin(t('Neu starten'))),
    on ? tick(t('Meine Stimme mitschreiben'), !!(myself().state & AGREES), v => { S.declined = !v; agree(v); }) : '', on ? hint(t(HEARS)) : '', lines);
  lines.scrollTop = low ? lines.scrollHeight : at;
}

// ---- Sounds and music: files stay in this browser
const shelf = () => new Promise((ok, bad) => {
  const r = indexedDB.open('wyrmchime-klaenge', 1);
  r.onupgradeneeded = () => r.result.createObjectStore('files');
  r.onsuccess = () => ok(r.result);
  r.onerror = () => bad(r.error);
});
async function files(mode, work) {
  const db = await shelf();
  try {
    return await new Promise((ok, bad) => {
      const tx = db.transaction('files', mode), r = work(tx.objectStore('files'));
      tx.oncomplete = () => ok(r?.result);
      tx.onerror = tx.onabort = () => bad(tx.error);
    });
  } finally { db.close(); }
}
export const deck = {
  playing: new Map(), again: false,
  async play(name) {
    if (this.playing.size >= 6 || this.playing.has(name)) return;
    const blob = await files('readonly', s => s.get(name));
    if (!blob || !inCall()) return;
    await audio.wake();
    const url = URL.createObjectURL(blob), a = new Audio(url);
    a.loop = this.again;
    const node = audio.ctx.createMediaElementSource(a);
    node.connect(audio.music);
    this.playing.set(name, { a, node, url });
    a.onended = () => this.stop(name);
    a.onerror = () => { this.stop(name); toast(`${t('Kein lesbarer Klang')}: ${name}`); };
    a.play().catch(() => a.onerror?.());
    refresh();
  },
  stop(name) {
    const p = this.playing.get(name);
    if (!p) return;
    this.playing.delete(name);
    p.a.onended = p.a.onerror = null;
    p.a.pause(); p.node.disconnect(); URL.revokeObjectURL(p.url);
    refresh();
  },
  clear() { for (const n of [...this.playing.keys()]) this.stop(n); },
};
export async function sounds() {
  let names = [], add;
  const load = async () => { names = await files('readonly', s => s.getAllKeys()).catch(() => []); names.sort((a, b) => a.localeCompare(b)); };
  await load();
  const pick = h('input', { type: 'file', multiple: true, hidden: true, accept: 'audio/*,.mp3,.ogg,.flac,.wav,.m4a,.aac', onchange: async () => {
    for (const f of pick.files) {
      if (!f.type.startsWith('audio/') && !/\.(mp3|ogg|flac|wav|m4a|aac)$/i.test(f.name)) { toast(`${t('Kein lesbarer Klang')}: ${f.name}`); continue; }
      await files('readwrite', s => s.put(f, f.name)).catch(() => toast(t('Nicht gespeichert: {}', f.name)));
    }
    pick.value = '';
    await load(); refresh();
  } });
  panel('music', t('Klänge und Musik'), () => [names, [...deck.playing.keys()], myself().rights & MUTE], () => [
    hint(t('Alle im Raum hören es über deine Stimme, auch wenn dein Mikrofon aus ist.')), myself().rights & MUTE ? hint(t('Ein Moderator hat dein Mikrofon gesperrt.')) : null,
    slide(t('Lautstärke'), audio.set.music, 0, 1, 0.05, percent, v => audio.change({ music: v })), tick(t('Wiederholen'), deck.again, on => { deck.again = on; }),
    names.length ? names.map(n => { const on = deck.playing.has(n); return h('div.line', {}, button(on ? '.on' : '', on ? 'stop' : 'play', on ? t('Stoppen') : t('Abspielen'), () => on ? deck.stop(n) : deck.play(n)), h('span', {}, n.replace(/\.[^.]+$/, '')),
      button('.plain', 'trash', t('Aus der Sammlung löschen'), async () => { deck.stop(n); await files('readwrite', s => s.delete(n)); await load(); refresh(); })); }) : hint(t('Noch keine Klänge. Füge MP3, OGG, FLAC, WAV oder M4A hinzu.')),
    pick, wide('.gold', 'plus', t('Klänge hinzufügen'), () => pick.click())]);
}

// ---- Settings
const LOOKS = () => [['', 'Wyrmchime'], ['realm', t('Königreich')], ['vault', t('Ödland')], ['pact', t('Blutpakt')]];
export function dress() { const l = store.get('look', ''); if (l) document.documentElement.dataset.look = l; else delete document.documentElement.dataset.look; }
const LANGUAGES = [['', null], ['de', 'Deutsch'], ['en', 'English'], ['fr', 'Français'], ['es', 'Español'], ['it', 'Italiano'], ['pt', 'Português'], ['nl', 'Nederlands'], ['pl', 'Polski'], ['cs', 'Čeština'], ['ro', 'Română'], ['sv', 'Svenska'], ['uk', 'Українська']];
const devices = async kind => (await navigator.mediaDevices?.enumerateDevices().catch(() => []) || []).filter(d => d.kind === kind && d.deviceId && d.deviceId !== 'default');
export async function settings(first = 0) {
  let tab = first, record = false, step = null;
  const lists = { audioinput: [], audiooutput: [] };
  const load = async () => { for (const k in lists) lists[k] = await devices(k); };
  await load();
  const A = audio.set;
  const device = (label, kind, now, change) => choice(label, [['', t('Systemstandard')], ...lists[kind].map(d => [d.deviceId, d.label || label])], now, change);
  const meter = () => h('div.level', {}, h('i'));
  const test = async on => { await audio.test(on); if (on) await load(); me?.again(); };
  const wizard = () => {
    const [stage, noise, result] = step, stop = () => { step = null; audio.measure(null); audio.test(false); me.again(); };
    const out = [h('b', {}, t('Mikrofon einrichten')), hint(t('Nur Pegel. Es wird nichts gesendet.'))];
    if (stage === 'done') {
      if (result) out.push(`${t('Verstärkung')}  ${percent(A.gain)} → ${percent(result[0])}`, h('br'), A.ptt ? null : `${t('Sprachschwelle')}  ${Math.round(A.gate)} → ${Math.round(result[1])} dB`,
        wide('.gold', 'check', t('Werte einsetzen'), () => { audio.change(A.ptt ? { gain: result[0], auto: false } : { gain: result[0], gate: result[1], auto: false }); stop(); }));
      else out.push(hint(audio.problem || t('Kein klarer Pegel. Abstand und Mikrofon prüfen.')));
      out.push(wide('', 'refresh', t('Wiederholen'), () => { step = ['ready', null]; me.again(); }));
    } else {
      out.push(h('b', {}, noise === null ? t('1 · Bitte still sein') : t('2 · Jetzt normal sprechen')));
      if (stage === 'run') out.push(meter(), h('progress', { max: 125, value: 0, id: 'measure' }));
      else out.push(wide('.on', 'mic', t('Messen · 2,5 s'), async () => {
        step = ['run', noise]; me.again();
        const got = await audio.measured();
        if (!step || !me.box.isConnected) return;
        step = !got ? ['done', null, null] : noise === null ? ['ready', got.level] : ['done', null, suggest(got, noise)];
        me.again();
      }));
    }
    return [...out, wide('.plain', 'x', t('Abbrechen'), stop)];
  };
  const tabs = [() => [
    hint(t('Gerät')), device(t('Mikrofon'), 'audioinput', A.device, v => audio.change({ device: v }, true)),
    wide('.on', 'mic', t('Mikrofon einrichten'), () => { step = ['ready', null]; me.again(); }),
    slide(t('Verstärkung'), A.gain, 0, 3, 0.05, percent, v => audio.change({ gain: v })),
    tick(t('Push-to-Talk'), A.ptt, on => { audio.change({ ptt: on }); draw(); me.again(); }),
    A.ptt ? [h('div.row', {}, h('kbd', {}, keyName(A.key)), button(record ? '.on' : '', record ? 'x' : 'radio', record ? t('Taste drücken (Esc bricht ab)') : t('Taste aufnehmen'), () => { record = !record; if (record) catchKey(k => { record = false; if (k) audio.change({ key: k }); me.again(); draw(); }); me.again(); }, true)), hint(t('Wirkt nur, solange das Wyrmchime-Fenster aktiv ist.'))]
      : slide(t('Sprachschwelle'), A.gate, -80, -18, 1, v => v + ' dB', v => audio.change({ gate: v })),
    meter(), button(audio.testing ? '.on' : '', audio.testing ? 'stop' : 'mic', audio.testing ? t('Test stoppen') : t('Mikrofon testen'), () => test(!audio.testing), true), audio.testing ? hint(t('Nur Pegel. Es wird nichts gesendet.')) : null,
  ], () => [
    'setSinkId' in AudioContext.prototype ? [hint(t('Lautsprecher oder Kopfhörer')), device(t('Ausgabe'), 'audiooutput', A.out, v => audio.change({ out: v }))] : null,
    slide(t('Gesamtlautstärke'), A.volume, 0, 1.5, 0.05, percent, v => audio.change({ volume: v })), button('', 'play', t('Testton abspielen'), () => audio.tone(), true),
  ], () => [
    tick(t('Echo entfernen'), A.echo, on => audio.change({ echo: on }, true)), tick(t('Hintergrundgeräusche reduzieren'), A.denoise, on => audio.change({ denoise: on }, true)),
    tick(t('Lautstärke automatisch regeln'), A.auto, on => audio.change({ auto: on })),
    slide(t('Höchste Sprachqualität'), A.bitrate / 1000, 16, 64, 2, v => v + ' kbit/s', v => { audio.change({ bitrate: v * 1000 }); audio.renew(); }),
  ], () => [
    hint(t('Design')), h('div.two', {}, LOOKS().map(([id, name]) => h('button.look' + (store.get('look', '') === id ? '.chosen' : ''), { type: 'button', 'data-look': id || 'wyrm', onclick: () => { store.set('look', id); dress(); me.again(); } }, h('b', {}, name), h('i.a'), h('i.b')))),
    hint(t('Sprache')), choice(t('Sprache'), LANGUAGES.map(([id, name]) => [id, name || t('Wie das System')]), store.get('lang', ''), async v => { store.set('lang', v); me.close(); await S.translate(); settings(3); }),
    tick(t('Effekte im Fenster zeigen'), store.get('effects', true), on => store.set('effects', on)),
    tick(t('Vorschau für meine Links (der Server sieht den Link)'), store.get('previews', false), on => store.set('previews', on)),
    window.Notification && phone.worker ? tick(t('Neue Nachrichten melden'), store.get('notify', false), async on => { if (!await phone.notify(on)) me.again(); }) : null,
    S.ready ? wide('', 'video', t('Kamera'), () => { me.close(); cameraDialog(); }) : null, h('div', { id: 'install' }, phone.button()),
  ]];
  let me;
  me = panel('sliders', t('Einstellungen'), () => [tab, record, step, audio.testing], () => step ? wizard() : [segments([t('Mikrofon'), t('Ausgabe'), t('Filter'), t('Allgemein')], tab, i => { tab = i; if (audio.testing) audio.test(false); me.again(); }), tabs[tab]()]);
  // However it is closed, the microphone does not stay open for it.
  const watch = setInterval(() => {
    const bar = $('#measure');
    if (bar) bar.value = audio.samples?.length || 0;
    if (me.box.isConnected) return;
    clearInterval(watch);
    catchKey(null);
    audio.measure(null);
    if (audio.testing) audio.test(false);
  }, 100);
}
/// The same rule as in the app: -18 dB with room for peaks, and a threshold
/// between the room and the voice.
export function suggest({ level, peak }, noise) {
  if (!(level >= 0.003) || level < noise * 3.16 || peak >= 0.999) return null;
  const gain = clamp(Math.min(0.126 / level, 0.9 / Math.max(peak, 0.001)), 0.1, 3), db = v => 20 * Math.log10(Math.max(v * gain, 0.00001));
  const gate = clamp(Math.min(Math.max(db(noise) + 6, db(level) - 18), db(level) - 5), -80, -18);
  return gate <= db(noise) + 2 ? null : [gain, gate];
}

// ---- Camera and shared screen
function insetForm(again) {
  return [tick(t('Mich beim Teilen einblenden'), V.over, async on => { await changeVideo({ over: on }); again(); }),
    V.over ? [segments([t('Karte'), t('Kreis')], V.shape, i => { changeVideo({ shape: i }); again(); }),
      choice(t('Im Bildschirm'), [t('Oben links'), t('Oben rechts'), t('Unten links'), t('Unten rechts')].map((x, i) => [i, x]), V.corner, v => changeVideo({ corner: +v })),
      segments([t('Klein'), t('Mittel'), t('Groß')], V.size, i => { changeVideo({ size: i }); again(); })]
      : hint(t('Teilst du deinen Bildschirm, sitzt deine Kamera wie im Stream in einer Ecke.'))];
}
export function shareDialog() {
  panel('share', t('Bildschirm teilen'), () => 0, me => [hint(t('Im nächsten Schritt wählst du im Systemdialog ein Fenster oder einen Bildschirm. Alle im Raum können zuschauen.')),
    segments([t('Scharfer Text'), t('Flüssige Bewegung')], +V.motion, i => { changeVideo({ motion: i === 1 }); me.again(); }), insetForm(() => me.again()),
    wide('.gold', 'share', t('Freigabe starten'), () => { me.close(); toggleShare(); })]);
}
export async function cameraDialog() {
  let list = [], problem = '', stream = null, turn = 0, me;
  const view = h('video.preview', { playsinline: true });
  view.muted = true;
  const stop = () => { stream?.getTracks().forEach(x => x.stop()); stream = null; };
  const look = async () => {
    const mine = ++turn;
    stop(); problem = '';
    const s = await navigator.mediaDevices?.getUserMedia(cameraWish()).catch(() => null);
    if (mine !== turn || !me.box.isConnected) { s?.getTracks().forEach(x => x.stop()); return; }
    if (s) { stream = view.srcObject = s; view.play().catch(() => {}); } else problem = t('Keine Kamera gefunden');
    list = await devices('videoinput');
    me.again();
  };
  me = panel('video', t('Kamera'), () => [problem, S.camera, inCall()], () => [problem ? hint(problem) : view,
    choice(t('Gerät'), [['', t('Erste gefundene Kamera')], ...list.map(d => [d.deviceId, d.label || t('Kamera')])], V.camera, async v => { await changeVideo({ camera: v }); look(); }),
    tick(t('HD-Bild (braucht mehr Leitung und Rechenzeit)'), V.hd, on => changeVideo({ hd: on })), tick(t('Kameras der anderen anzeigen'), V.receive, on => changeVideo({ receive: on })),
    insetForm(() => me.again()),
    problem ? wide('', 'refresh', t('Erneut versuchen'), look) : null,
    inCall() && !(myself().rights & NO_VIDEO) ? wide(S.camera ? '.off' : '.gold', S.camera ? 'videooff' : 'video', S.camera ? t('Kamera ausschalten') : t('Kamera einschalten'), () => { me.close(); toggleCamera(); }) : null]);
  const watch = setInterval(() => { if (!me.box.isConnected) { clearInterval(watch); turn++; stop(); } }, 200);
  look();
}

// ---- Push-to-talk, as long as this window has the keyboard
export const keyName = k => k.replace(/^Key|^Digit/, '').replace(/^Mouse/, 'M');
let catching = null;
const catchKey = f => { catching = f; };
const typing = e => /^(TEXTAREA|INPUT|SELECT)$/.test(e.target?.tagName) && !/^(F\d+|Mouse\d|Control|Alt|Shift|Pause|Insert|ScrollLock)/.test(e.code || '');
let pressed = false;
export function hold(on, pointer = false) {
  if (!on && pointer !== pressed) return;
  on = on && audio.set.ptt;
  pressed = on && pointer;
  if (S.talking === on) return;
  S.talking = on;
  $('#hold')?.classList.toggle('on', on);
}
function key(code, down, e) {
  if (catching && down) { const f = catching; catching = null; e.preventDefault(); e.stopPropagation(); f(code === 'Escape' ? null : code); return; }
  if (!audio.set.ptt || code !== audio.set.key || down && (typing(e) || !inCall())) return;
  e.preventDefault();
  hold(down);
}
addEventListener('keydown', e => key(e.code, true, e), true);
addEventListener('keyup', e => key(e.code, false, e), true);
addEventListener('mousedown', e => { if (e.button) key('Mouse' + (e.button + 1), true, e); }, true);
addEventListener('mouseup', e => { if (e.button) key('Mouse' + (e.button + 1), false, e); }, true);
for (const e of ['pointerup', 'pointercancel']) addEventListener(e, () => hold(false, true));
addEventListener('blur', () => { hold(false); hold(false, true); });
