// Two people try everything the page can do beyond talking and writing.
// Only for the isolated server created by browser_features.
const { chromium } = require('playwright');
const assert = require('node:assert/strict');
const fs = require('node:fs'), os = require('node:os'), path = require('node:path');

function tone(file) {
  const n = 48000 * 4, b = Buffer.alloc(44 + n * 2);
  b.write('RIFF', 0); b.writeUInt32LE(36 + n * 2, 4); b.write('WAVEfmt ', 8); b.writeUInt32LE(16, 16); b.writeUInt16LE(1, 20); b.writeUInt16LE(1, 22);
  b.writeUInt32LE(48000, 24); b.writeUInt32LE(96000, 28); b.writeUInt16LE(2, 32); b.writeUInt16LE(16, 34); b.write('data', 36); b.writeUInt32LE(n * 2, 40);
  for (let i = 0; i < n; i++) b.writeInt16LE(Math.round(9000 * Math.sin(i / 15)), 44 + i * 2);
  fs.writeFileSync(file, b);
}
async function check() {
  const url = process.env.WC_TEST_URL;
  assert.equal(new URL(url).hostname, '127.0.0.1');
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'wyrmchime-web-'));
  const shots = process.env.WC_SHOTS;
  const browser = await chromium.launch({ executablePath: process.env.WC_CHROMIUM, args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream', '--auto-select-desktop-capture-source=Entire screen'] });
  const errors = [];
  let step = '';
  const pages = [];
  const enter = async (link, name) => {
    const c = await browser.newContext({ locale: 'de-DE', viewport: { width: 1180, height: 820 }, permissions: ['microphone', 'camera', 'clipboard-read', 'clipboard-write'] });
    await c.addInitScript(() => {
      const Real = WebSocket;
      window.WebSocket = class extends Real { constructor(...x) { super(...x); window.lastSocket = this; } };
    });
    const p = await c.newPage();
    pages.push(p);
    p.setDefaultTimeout(8000);
    p.on('pageerror', e => errors.push(`${step}: ${e.message}`));
    p.on('console', m => { if (m.type() === 'error') errors.push(`${step}: ${m.text()}`); });
    await p.goto(link);
    await p.fill('#name', name);
    await p.click('form button.gold');
    await p.locator('.main').waitFor();
    return p;
  };
  try {
    const a = await enter(url, 'Lina'), b = await enter(url, 'Nils');
    const shot = async (p, name) => { if (shots) await p.screenshot({ path: path.join(shots, name + '.png') }); };
    const by = (p, label) => p.getByRole('button', { name: label, exact: true });
    const close = p => p.locator('.box .head button').click();
    const guest = (p, name) => p.locator('button.guest').filter({ hasText: name });
    const talks = (p, name, cls = 'talks') => guest(p, name).locator('.face.' + cls);
    const quiet = async (p, name) => { await p.waitForTimeout(700); for (let i = 0; i < 8; i++) { assert.equal(await talks(p, name).count(), 0, step); await p.waitForTimeout(60); } };
    await guest(a, 'Lina').locator('.i').first().waitFor(); // Admin by now.
    for (const p of [a, b]) await p.locator('button.room').nth(1).click();
    for (const p of [a, b]) await by(p, 'Mikro aus').waitFor();
    await guest(b, 'Lina').waitFor();

    step = 'dice'; console.error(new Date().toISOString().slice(14, 19), step);
    await by(a, 'Würfeln').click();
    await a.locator('.popup input').nth(0).fill('2');
    await a.locator('.popup input').nth(1).fill('5');
    await shot(a, 'wuerfel');
    await a.locator('.popup').getByText('W20', { exact: true }).click();
    await b.locator('.roll').filter({ hasText: '2w20 + 5' }).waitFor();

    step = 'emoji'; console.error(new Date().toISOString().slice(14, 19), step);
    await by(a, 'Emojis, GIFs und Effekte').click();
    await a.fill('.popup input', 'drache');
    await a.waitForFunction(() => { const n = document.querySelectorAll('.popup .grid button').length; return n > 0 && n < 5; });
    await a.locator('.popup .grid button').first().click();
    await a.fill('.popup input', '');
    await a.waitForFunction(() => document.querySelectorAll('.popup .grid button').length > 500);
    await shot(a, 'emoji');
    await a.locator('.write textarea').press('Enter');
    await b.locator('.body.jumbo').waitFor();
    assert.equal(await a.locator('.popup').count(), 1);

    step = 'effects'; console.error(new Date().toISOString().slice(14, 19), step);
    await a.locator('.popup').getByRole('tab', { name: 'Effekte' }).click();
    await a.locator('.popup').getByText('Konfetti').click();
    for (const p of [a, b]) await p.locator('#effects').waitFor({ state: 'attached' });
    await a.waitForTimeout(1300);
    await shot(a, 'effekt');
    await a.locator('.popup .emoji').first().click();
    await a.keyboard.press('Escape');
    assert.equal(await a.locator('.popup').count(), 0);

    step = 'reaction'; console.error(new Date().toISOString().slice(14, 19), step);
    await b.locator('.msg').last().hover();
    await b.locator('.msg').last().getByRole('button', { name: 'Reagieren' }).click();
    await b.fill('.popup input', 'pizza');
    await b.waitForFunction(() => document.querySelectorAll('.popup .grid button').length < 5);
    await b.locator('.popup .grid button').first().click();
    await a.locator('.marks button').filter({ hasText: '🍕 1' }).waitFor();

    step = 'whisper'; console.error(new Date().toISOString().slice(14, 19), step);
    await by(a, 'Mikro aus').click();
    await talks(b, 'Lina').waitFor();
    await guest(a, 'Nils').click();
    await shot(a, 'person');
    await a.locator('.box').getByText('Flüstern', { exact: true }).click();
    await a.locator('.notes').getByText('Du flüsterst mit Nils').waitFor();
    await talks(b, 'Lina', 'whispers').waitFor();
    console.log('WHISPER');
    await a.waitForTimeout(1500);
    // Without the person it must not reach everybody.
    await b.locator('button.room').nth(0).click();
    await by(a, 'Mikro aus').waitFor();
    assert.equal(await a.locator('.notes').getByText('Du flüsterst').count(), 0);
    console.log('OVER');
    await b.waitForTimeout(300); // The server slows down hasty changes.
    await b.locator('button.room').nth(1).click();
    await guest(a, 'Nils').locator('.face[data-slot]').waitFor();

    step = 'push-to-talk'; console.error(new Date().toISOString().slice(14, 19), step);
    await by(a, 'Einstellungen').click();
    await a.getByText('Push-to-Talk').click();
    await a.getByText('Taste aufnehmen').click();
    await a.keyboard.press('F9');
    await a.locator('kbd').getByText('F9').waitFor();
    await shot(a, 'ton');
    await close(a);
    await by(a, 'Mikro aus').click();
    await a.locator('#hold').waitFor();
    await quiet(b, 'Lina');
    await a.keyboard.down('F9');
    await talks(b, 'Lina').waitFor();
    await a.keyboard.up('F9');
    await quiet(b, 'Lina');
    await a.locator('#hold').hover();
    await a.mouse.down();
    await talks(b, 'Lina').waitFor();
    await a.mouse.move(5, 5);
    await a.mouse.up();
    await quiet(b, 'Lina');
    await by(a, 'Einstellungen').click();
    await a.getByText('Push-to-Talk').click();

    step = 'microphone test'; console.error(new Date().toISOString().slice(14, 19), step);
    await a.locator('.box').getByText('Mikrofon testen').click();
    await quiet(b, 'Lina');
    await a.locator('.box').getByText('Test stoppen').click();
    await a.locator('.box').getByText('Mikrofon einrichten').click();
    for (const n of ['1 · Bitte still sein', '2 · Jetzt normal sprechen']) {
      await a.getByText(n).waitFor();
      await a.getByText('Messen · 2,5 s').click();
    }
    // The beeps of the pretended microphone are as loud in silence as in speech.
    await a.getByText('Kein klarer Pegel').waitFor();
    await a.locator('.box').getByText('Abbrechen').click();
    for (const [i, tab] of ['Ausgabe', 'Filter', 'Allgemein'].entries()) { await a.getByRole('tab', { name: tab }).click(); await shot(a, 'einstellungen' + i); }

    step = 'looks and language'; console.error(new Date().toISOString().slice(14, 19), step);
    for (const l of ['realm', 'vault', 'pact', 'wyrm']) {
      await a.locator(`button.look[data-look=${l}]`).click();
      if (shots) { await a.waitForTimeout(250); await shot(a, 'design-' + l); }
    }
    assert.equal(await a.evaluate(() => document.documentElement.dataset.look), undefined);
    await a.locator('.box select').selectOption('en');
    await a.getByRole('tab', { name: 'General' }).waitFor();
    await a.locator('.box select').selectOption('de');
    await a.getByRole('tab', { name: 'Allgemein' }).waitFor();
    await close(a);
    await talks(b, 'Lina').waitFor();
    await by(a, 'Mikro an').click();

    step = 'sounds'; console.error(new Date().toISOString().slice(14, 19), step);
    const wav = path.join(dir, 'Horn.wav');
    tone(wav);
    await by(a, 'Klänge und Musik').click();
    await a.locator('.box input[type=file]').setInputFiles(wav);
    await a.locator('.box').getByText('Horn').waitFor();
    await quiet(b, 'Lina');
    await by(a, 'Abspielen').click();
    await talks(b, 'Lina').waitFor();
    await shot(a, 'klaenge');
    await by(a, 'Stoppen').click();
    await quiet(b, 'Lina');
    await close(a);

    step = 'upload'; console.error(new Date().toISOString().slice(14, 19), step);
    let token;
    a.on('request', r => { if (r.method() === 'PUT') token = r.url().split('/').pop(); });
    const [chooser] = await Promise.all([a.waitForEvent('filechooser'), by(a, 'Dateien senden').click()]);
    await chooser.setFiles(wav);
    await b.locator('.file').getByText('Horn.wav').waitFor();
    await a.locator('#sending > *').waitFor({ state: 'detached' });
    // The other one gets exactly what was sent.
    const [got] = await Promise.all([b.waitForEvent('download'), b.locator('.file').getByRole('button', { name: 'Speichern' }).click()]);
    assert.ok(fs.readFileSync(await got.path()).equals(fs.readFileSync(wav)));

    step = 'safety number'; console.error(new Date().toISOString().slice(14, 19), step);
    const numbers = [];
    for (const [p, name] of [[a, 'Nils'], [b, 'Lina']]) {
      await guest(p, name).click();
      numbers.push(await p.locator('.box .number').textContent());
      await shot(p, 'sicherheitsnummer-' + name);
      if (p === b) await close(p);
    }
    assert.match(numbers[0], /\d{5}/);
    assert.equal(numbers[0], numbers[1]);
    await a.locator('.box').getByText('Als geprüft markieren').click();
    await a.locator('.box').getByText('Geprüft', { exact: false }).first().waitFor();
    await close(a);
    assert.match(await guest(a, 'Nils').textContent(), /Browser/);

    step = 'moderation'; console.error(new Date().toISOString().slice(14, 19), step);
    await guest(a, 'Nils').click();
    await a.locator('.box').getByText('Chat sperren').click();
    await a.locator('.box').getByRole('tab', { name: 'Mitglied' }).click();
    await a.locator('.box').getByText('Mitglied · Nutzer').waitFor();
    assert.equal(await a.locator('.box').getByLabel('Chat sperren').isChecked(), true);
    await a.locator('.box').getByText('Chat sperren').click();
    await shot(a, 'moderation');
    await a.locator('.box select').selectOption('2');
    await b.locator('#title').getByText('Spielrunde').waitFor();
    await close(a);
    await guest(a, 'Nils').dragTo(a.locator('button.room').nth(1));
    await b.locator('#title').getByText('Taverne').waitFor();

    step = 'rooms'; console.error(new Date().toISOString().slice(14, 19), step);
    await by(a, 'Neuer Raum').click();
    await a.fill('.box input', 'Drachenhort');
    await a.keyboard.press('Enter');
    await b.locator('button.room').getByText('Drachenhort').waitFor();
    await by(a, 'Rechte und Räume').click();
    await a.getByRole('tab', { name: 'Räume' }).click();
    await shot(a, 'raeume');
    await a.locator('.box .line').filter({ hasText: 'Drachenhort' }).locator('button').click();
    await a.locator('.box').getByText('wirklich löschen').waitFor();
    await a.locator('.box .wide').click();
    await b.locator('button.room').getByText('Drachenhort').waitFor({ state: 'detached' });

    step = 'links and log'; console.error(new Date().toISOString().slice(14, 19), step);
    await by(a, 'Rechte und Räume').click();
    await a.getByRole('tab', { name: 'Einladen' }).click();
    await a.locator('.box .line').first().waitFor();
    await a.fill('.box .body input', 'Ulla');
    await a.locator('.box').getByText('Link erstellen').click();
    const link = await a.locator('.made').textContent();
    assert.match(link, /^http:\/\/127\.0\.0\.1:\d+\/#.{16,}/);
    await a.locator('.box').getByText('Link kopieren').click();
    assert.equal(await a.evaluate(() => navigator.clipboard.readText()), link);
    await a.locator('.line').filter({ hasText: 'Ulla' }).waitFor();
    await shot(a, 'links');
    const c = await enter(link, 'Ulla');
    await guest(a, 'Ulla').waitFor();
    await a.locator('.line').filter({ hasText: 'Ulla' }).getByRole('button').click();
    await c.locator('.login .callout').waitFor();
    await a.getByRole('tab', { name: 'Protokoll' }).click();
    await a.locator('.box').getByText('Raum gelöscht').waitFor();
    await a.locator('.box').getByText('Person verschoben · Nils #3 → Spielrunde').waitFor();
    await shot(a, 'protokoll');
    await close(a);

    step = 'camera and screen'; console.error(new Date().toISOString().slice(14, 19), step);
    await by(a, 'Einstellungen').click();
    await a.getByRole('tab', { name: 'Allgemein' }).click();
    await a.locator('.box').getByRole('button', { name: 'Kamera', exact: true }).click();
    await a.waitForFunction(() => document.querySelector('.preview')?.videoWidth > 0);
    await a.locator('.box').getByText('Mich beim Teilen einblenden').click();
    await a.locator('.box').getByRole('tab', { name: 'Kreis' }).click();
    await shot(a, 'kamera');
    await close(a);
    // What is shown of the screen is a plain grey picture that never changes.
    await a.evaluate(() => {
      navigator.mediaDevices.getDisplayMedia = async () => {
        const c = document.createElement('canvas');
        c.width = 1280; c.height = 720;
        const x = c.getContext('2d'); x.fillStyle = '#808080'; x.fillRect(0, 0, 1280, 720);
        const s = c.captureStream(15);
        setTimeout(() => x.fillRect(0, 0, 1280, 720), 300);
        return s;
      };
    });
    await by(a, 'Bildschirm teilen').click();
    await shot(a, 'teilen');
    await a.locator('.box').getByText('Freigabe starten').click();
    await b.waitForTimeout(1500);
    await b.locator('.notes').getByText('Zuschauen').click();
    await b.waitForFunction(() => {
      const c = document.querySelector('.video.big canvas');
      if (!c?.width) return false;
      const at = (x, y) => [...c.getContext('2d').getImageData(c.width * x, c.height * y, 1, 1).data];
      const plain = at(0.2, 0.2), cam = at(0.86, 0.82);
      return Math.abs(plain[0] - 128) < 12 && Math.max(...plain.slice(0, 3).map((v, i) => Math.abs(v - cam[i]))) > 40;
    });
    await shot(b, 'zuschauen');
    await by(a, 'Freigabe beenden').click();
    await by(a, 'Kamera einschalten').click();
    await b.locator('.video:not(.big) canvas').waitFor();
    await by(a, 'Kamera ausschalten').click();
    await b.locator('.video canvas').waitFor({ state: 'detached' });

    // This server neither writes down nor searches: its answers are played in.
    step = 'transcript and pictures'; console.error(new Date().toISOString().slice(14, 19), step);
    const tell = (p, kind, data) => p.evaluate(([k, d]) => {
      const b = typeof d === 'number' ? [d] : new TextEncoder().encode(JSON.stringify(d));
      window.lastSocket.onmessage({ data: new Uint8Array([k, ...b]).buffer });
    }, [kind, data]);
    await tell(a, 22, 0);
    await by(a, 'Mitschrift').click();
    await a.locator('.script').getByText('Mitschrift starten').waitFor();
    await shot(a, 'mitschrift-leer');
    await tell(a, 22, 1);
    const now = Math.floor(Date.now() / 1000);
    await tell(a, 23, [3, 'Nils', now, 'Ich gehe voran.']);
    await tell(a, 23, [1, 'Mira', now - 4, 'Wer öffnet die Tür?']);
    assert.deepEqual(await a.locator('.script .body').allTextContents(), ['Wer öffnet die Tür?', 'Ich gehe voran.']);
    await shot(a, 'mitschrift');
    const [saved] = await Promise.all([a.waitForEvent('download'), by(a, 'Speichern').last().click()]);
    assert.match(fs.readFileSync(await saved.path(), 'utf8'), /^\[[\d:]+\] Mira: Wer öffnet die Tür\?\n\[[\d:]+\] Nils: Ich gehe voran\.\n$/);
    await tell(a, 22, 3);
    await a.locator('.chat').waitFor();
    await tell(a, 30, 1);
    await by(a, 'Emojis, GIFs und Effekte').click();
    await a.getByRole('tab', { name: 'GIFs' }).click();
    await a.locator('.popup .gifs .spin').waitFor();
    await tell(a, 29, []);
    await a.locator('.popup').getByText('Nichts gefunden').waitFor();
    await a.keyboard.press('Escape');

    // Only an owner may pack a backup, so the page is told that it is one. The
    // file behind the answer is the sound sent before.
    step = 'backup'; console.error(new Date().toISOString().slice(14, 19), step);
    await a.evaluate(([token, size]) => {
      const slot = +document.querySelector('.bar [data-slot]').dataset.slot;
      const say = m => window.lastSocket.onmessage({ data: new Uint8Array(m).buffer });
      say([3, slot, 1, ...new TextEncoder().encode(JSON.stringify({ uid: 2, name: 'Lina', rights: 4, state: 1 }))]);
      window.answer = () => { const n = new DataView(new ArrayBuffer(8)); n.setBigUint64(0, BigInt(size)); say([36, ...token.match(/../g).map(x => parseInt(x, 16)), ...new Uint8Array(n.buffer)]); };
    }, [token, fs.statSync(wav).size]);
    await by(a, 'Rechte und Räume').click();
    await a.getByRole('tab', { name: 'Sicherung' }).click();
    await a.fill('.box input[type=password]', 'kurz');
    await a.locator('.box').getByText('Sicherung erstellen').click();
    await a.fill('.box input[type=password]', 'ein langes Passwort');
    await a.locator('.box').getByText('Sicherung erstellen').click();
    await a.locator('.box .spin').waitFor();
    await a.evaluate(() => window.answer());
    const [packed] = await Promise.all([a.waitForEvent('download'), a.locator('.box').getByText('Speichern', { exact: true }).click()]);
    assert.match(packed.suggestedFilename(), /^wyrmchime-\d{4}-\d\d-\d\d\.wcb$/);
    // What lies on the server is sealed: 16 bytes more for every 64 KiB.
    const plain = fs.readFileSync(wav), lies = fs.readFileSync(await packed.path());
    assert.equal(lies.length, plain.length + 16 * Math.ceil(plain.length / 65536));
    assert.equal(lies.includes(plain.subarray(0, 32)), false);
    await close(a);

    step = 'phone'; console.error(new Date().toISOString().slice(14, 19), step);
    await a.setViewportSize({ width: 360, height: 740 });
    await a.waitForTimeout(300);
    assert.equal(await a.evaluate(() => document.documentElement.scrollWidth), 360);
    const cut = await a.evaluate(() => [...document.querySelectorAll('.bar > *, .write > *')].filter(e => e.offsetWidth && (e.getBoundingClientRect().right > innerWidth || e.getBoundingClientRect().left < 0)).map(e => e.title));
    assert.deepEqual(cut, []);
    await shot(a, 'handy');
    await by(a, 'Emojis, GIFs und Effekte').click();
    await shot(a, 'handy-emoji');
    await a.mouse.click(180, 60);
    await by(a, 'Einstellungen').click();
    await a.locator('.box').waitFor();
    await shot(a, 'handy-einstellungen');
    await close(a);
    assert.deepEqual(errors, []);
  } catch (e) {
    console.error('Step:', step, errors);
    if (shots) for (const [i, p] of pages.entries()) await p.screenshot({ path: path.join(shots, `fehler${i}.png`) }).catch(() => {});
    throw e;
  } finally { await browser.close(); fs.rmSync(dir, { recursive: true, force: true }); }
}
check().catch(e => { console.error(e); process.exitCode = 1; });
