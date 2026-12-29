// Only the isolated server created by browser_draft_switch.
const { chromium } = require('playwright');
const assert = require('node:assert/strict');

async function check() {
  const url = new URL(process.env.WC_TEST_URL);
  assert.equal(url.hostname, '127.0.0.1');
  const browser = await chromium.launch({ executablePath: process.env.WC_CHROMIUM, args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream'] });
  try {
    const p = await browser.newPage({locale:'de-DE'});
    const errors = [];
    await p.addInitScript(() => {
      const Real = WebSocket;
      window.WebSocket = class extends Real { constructor(...a) { super(...a); window.lastSocket = this; } };
    });
    const interrupt = async () => {
      await p.evaluate(() => window.lastSocket.close());
      await p.locator('#lost').waitFor();
      await p.locator('#lost').waitFor({ state: 'detached' });
    };
    p.on('pageerror', e => errors.push(e.message));
    p.setDefaultTimeout(5000);
    await p.goto(url.href);
    await p.fill('#name','Lina');
    await p.click('form button.gold');
    await p.locator('button.room').nth(1).click();
    await p.locator('#title').getByText('Taverne').waitFor();
    const input = p.locator('textarea');
    await input.fill('public draft');
    await p.locator('button.guest').filter({hasText:'Mira'}).click();
    await p.locator('.box button').last().click();
    assert.equal(await input.inputValue(),'');
    await input.fill('private draft');
    await p.locator('#to button').click();
    assert.equal(await input.inputValue(),'');
    await input.fill('roundtrip');
    await input.press('Enter');
    await p.locator('.chat').getByText('roundtrip').waitFor();
    await input.fill('survives');
    await interrupt();
    assert.equal(await input.inputValue(),'survives');
    await input.press('Enter');
    await p.locator('.chat').getByText('survives').waitFor();
    await p.locator('button.guest').filter({hasText:'Mira'}).click();
    await p.locator('.box button').last().click();
    await input.fill('private, interrupted');
    await interrupt();
    assert.equal(await input.inputValue(),'');
    await p.locator('#unsent > *').waitFor({ state: 'detached' });
    // Nothing gets through any more. The page has to notice that by itself.
    await p.evaluate(() => { window.lastSocket.send = () => {}; });
    await input.fill('lost on the way');
    await input.press('Enter');
    await p.locator('#unsent').getByText('lost on the way').waitFor();
    await p.locator('#lost').waitFor({ timeout: 25000 });
    await p.locator('#lost').waitFor({ state: 'detached' });
    assert.equal(await p.locator('.chat').getByText('lost on the way').count(), 0);
    await p.locator('#unsent button').first().click();
    await p.locator('.chat').getByText('lost on the way').waitFor();
    await p.locator('#unsent > *').waitFor({ state: 'detached' });
    assert.equal(await p.locator('.chat').getByText('lost on the way').count(), 1);
    await input.fill('draft in first room');
    await p.locator('button.room').nth(2).click();
    await p.waitForFunction(()=>document.querySelector('textarea').value==='');
    assert.deepEqual(errors,[]);
  } finally { await browser.close(); }
}
check().catch(e=>{ console.error(e); process.exitCode=1; });
