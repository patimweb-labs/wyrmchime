// A browser and a member with the engine of the app understand each other.
// Only for the isolated server created by browser_meets_the_app.
const { chromium } = require('playwright');
const assert = require('node:assert/strict');

(async () => {
  assert.equal(new URL(process.env.WC_TEST_URL).hostname, '127.0.0.1');
  const browser = await chromium.launch({ executablePath: process.env.WC_CHROMIUM, args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream'] });
  try {
    const p = await browser.newPage({ locale: 'de-DE' }), errors = [];
    p.on('pageerror', e => errors.push(e.message));
    p.setDefaultTimeout(10000);
    const enter = async () => {
      await p.fill('#name', 'Lina');
      await p.click('form button.gold');
      await p.locator('button.room').nth(1).click();
      await p.locator('#title').getByText('Taverne').waitFor();
      await p.locator('#safe').getByText('Ende-zu-Ende verschlüsselt').waitFor();
    };
    await p.goto(process.env.WC_TEST_URL);
    await enter();
    // Written by the other one as soon as the keys are there.
    await p.locator('.chat').getByText('Hallo aus der App').waitFor();
    await p.locator('.msg.private').getByText('Nur für dich').waitFor();
    await p.locator('button.guest').filter({ hasText: 'Mira' }).locator('.face.talks').waitFor();
    await p.fill('textarea', 'Hallo aus dem Browser');
    await p.locator('textarea').press('Enter');
    await p.locator('.chat').getByText('Hallo aus dem Browser').waitFor();
    await p.locator('button.guest').filter({ hasText: 'Mira' }).click();
    console.log('NUMBER ' + await p.locator('.box .number').textContent());
    await p.locator('.box').getByText('Private Nachricht').click();
    await p.fill('textarea', 'Geheim zurück');
    await p.locator('textarea').press('Enter');
    await p.locator('.msg.private').getByText('Geheim zurück').waitFor();
    await p.getByRole('button', { name: 'Mikro aus', exact: true }).click();
    // The same browser later: the keys were remembered.
    await p.waitForTimeout(1200);
    await p.reload();
    await enter();
    await p.locator('.chat').getByText('Hallo aus der App').waitFor();
    await p.locator('.chat').getByText('Hallo aus dem Browser').waitFor();
    assert.deepEqual(errors, []);
  } catch (e) { console.error(await browser.contexts()[0]?.pages()[0]?.locator('body').innerText().catch(() => '')); throw e; } finally { await browser.close(); }
})().catch(e => { console.error(e); process.exitCode = 1; });
