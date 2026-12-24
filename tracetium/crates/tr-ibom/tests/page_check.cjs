// The page of the interactive bill of materials in a real browser (Playwright with Chromium; run by hand):
//   mkdir -p /tmp/pages && TRACETIUM_IBOM_PAGES=/tmp/pages cargo test --release -p tr-ibom
//   node crates/tr-ibom/tests/page_check.cjs /tmp/pages/small.html /tmp/pages/large.html [folder for pictures]
'use strict';
const assert = require('node:assert/strict');
const path = require('node:path');
const { pathToFileURL } = require('node:url');
const { chromium } = require('playwright');

const [small, large, pictures] = process.argv.slice(2);

(async () => {
  const browser = await chromium.launch();
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 2 });
  const problems = [];
  const requests = [];
  const open = async (file) => {
    const page = await context.newPage();
    page.on('pageerror', (e) => problems.push(String(e)));
    page.on('console', (m) => { if (m.type() === 'error') problems.push(m.text()); });
    page.on('request', (r) => requests.push(r.url()));
    page.on('dialog', (d) => (d.message().startsWith('Clear all') ? d.accept() : problems.push(d.message())));
    await page.goto(pathToFileURL(path.resolve(file)).href);
    return page;
  };
  const picture = async (page, name) => {
    await page.waitForTimeout(100);
    if (pictures) await page.screenshot({ path: path.join(pictures, name + '.png') });
  };
  const row = (page, text) => page.locator('tbody tr', { hasText: text });
  const selected = (page) => page.locator('tbody tr[aria-selected=true]');

  let page = await open(small);
  const progress = page.locator('#progress');
  assert.equal(await progress.textContent(), '0 of 5 placed');
  await picture(page, 'small');

  // where a part is drawn: the page's own data and the way it fits the board into the picture
  const spot = (side, name) => page.evaluate(([s, n]) => {
    const d = JSON.parse(document.getElementById('data').textContent);
    const c = document.querySelectorAll('canvas')[s];
    const r = c.getBoundingClientRect();
    const [x0, y0, x1, y1] = d.extent;
    const k = 0.92 * Math.min(r.width / (x1 - x0), r.height / (y1 - y0));
    const b = d.parts.find((p) => p.name === n).box;
    const x = (b[0] + b[2]) / 2 - (x0 + x1) / 2;
    const y = (b[1] + b[3]) / 2 - (y0 + y1) / 2;
    return [r.x + r.width / 2 + (s ? -1 : 1) * k * x, r.y + r.height / 2 - k * y];
  }, [side, name]);

  // board -> table
  await page.mouse.click(...await spot(0, 'U1'));
  assert.match(await selected(page).textContent(), /U1/);
  // the bottom part stands on the right of the board: seen from below it is on the left
  const [bottomX, bottomY] = await spot(1, 'C1');
  const middle = await page.evaluate(() => {
    const r = document.querySelectorAll('canvas')[1].getBoundingClientRect();
    return r.x + r.width / 2;
  });
  assert.ok(bottomX < middle);
  await page.mouse.click(bottomX, bottomY);
  assert.match(await selected(page).textContent(), /C1/);
  assert.match(await page.locator('#detail').textContent(), /C1 \(bottom\)/);
  // its place on the top side is empty
  await page.mouse.click(...await spot(0, 'C1'));
  assert.equal(await selected(page).count(), 0);

  // table -> board: the picture gets the colour of the selection
  const marks = (s) => page.evaluate((side) => {
    const c = document.querySelectorAll('canvas')[side];
    const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data;
    let n = 0;
    for (let i = 0; i < d.length; i += 4) if (d[i] === 255 && d[i + 1] === 216 && d[i + 2] === 77) n += 1;
    return n;
  }, s);
  assert.equal(await marks(0), 0);
  await row(page, 'R1').click();
  await page.waitForTimeout(100);
  assert.ok(await marks(0) > 50);
  assert.equal(await marks(1), 0);
  await picture(page, 'small-selected');

  // ticks: of a line, of one part, kept after a new start, separate for each variant
  await row(page, 'R1').locator('input').check();
  assert.equal(await progress.textContent(), '3 of 5 placed');
  await page.locator('#detail label', { hasText: 'R2' }).locator('input').uncheck();
  assert.equal(await progress.textContent(), '2 of 5 placed');
  assert.equal(await row(page, 'R1').locator('input').evaluate((e) => e.indeterminate), true);
  await page.reload();
  assert.equal(await progress.textContent(), '2 of 5 placed');
  await picture(page, 'small-placed');
  await page.getByLabel('Variant').selectOption({ label: 'Without U1' });
  assert.equal(await progress.textContent(), '0 of 4 placed');
  assert.match(await row(page, 'U1').textContent(), /not fitted/);
  assert.equal(await row(page, 'U1').locator('input').isDisabled(), true);
  await picture(page, 'small-variant');
  await page.getByLabel('Variant').selectOption({ index: 0 });
  assert.equal(await progress.textContent(), '2 of 5 placed');

  // search by any text, and the filter
  const search = page.getByLabel('Search the parts');
  await search.fill('r3');
  assert.equal(await page.locator('tbody tr:visible').count(), 1);
  await search.fill('capacitor maker');
  assert.match(await page.locator('tbody tr:visible').textContent(), /C1/);
  await search.fill('nothing like this');
  assert.equal(await page.getByText('No line fits the search and the filter.').isVisible(), true);
  await search.fill('');
  await row(page, 'C1').locator('input').check();
  await page.getByLabel('Hide placed').check();
  assert.equal(await row(page, 'C1').isVisible(), false);
  await page.getByLabel('Hide placed').uncheck();
  await page.getByRole('button', { name: 'Clear Ticks' }).click();
  assert.equal(await progress.textContent(), '0 of 5 placed');

  // keys, one side, wheel and drag
  await row(page, 'C1').focus();
  await page.keyboard.press('Space');
  assert.equal(await progress.textContent(), '1 of 5 placed');
  await page.keyboard.press('ArrowDown');
  assert.equal(await selected(page).count(), 1);
  await page.keyboard.press('Escape');
  assert.equal(await selected(page).count(), 0);
  await page.getByRole('button', { name: 'Top', exact: true }).click();
  assert.equal(await page.locator('canvas:visible').count(), 1);
  await row(page, 'C1').click();
  assert.equal(await page.getByRole('button', { name: 'Bottom', exact: true }).getAttribute('aria-pressed'), 'true');
  await page.mouse.move(800, 400);
  await page.mouse.wheel(0, -400);
  await page.mouse.down();
  await page.mouse.move(860, 420, { steps: 5 });
  await page.mouse.up();
  assert.match(await selected(page).textContent(), /C1/, 'a drag is no click');
  await page.getByRole('button', { name: 'Both Sides' }).click();
  await page.getByRole('button', { name: 'Fit' }).click();
  await page.emulateMedia({ colorScheme: 'dark' });
  await picture(page, 'small-dark');
  await page.setViewportSize({ width: 420, height: 800 });
  await picture(page, 'small-narrow');
  // hostile texts are shown as texts
  assert.equal(await page.locator('img').count(), 0);
  assert.match(await page.locator('h1').textContent(), /<img src=x/);
  await page.close();

  if (large) {
    const start = Date.now();
    page = await open(large);
    await page.waitForFunction(() => document.querySelectorAll('tbody tr').length > 0);
    const opened = Date.now() - start;
    const frames = await page.evaluate(async () => {
      const c = document.querySelector('canvas');
      const times = [];
      const next = () => new Promise((r) => requestAnimationFrame(r));
      for (let i = 0; i < 12; i += 1) {
        const t = performance.now();
        c.dispatchEvent(new WheelEvent('wheel', { deltaY: i % 2 ? 100 : -100, cancelable: true }));
        await next();
        c.getContext('2d').getImageData(0, 0, 1, 1);
        times.push(performance.now() - t);
      }
      return times.sort((a, b) => a - b)[6];
    });
    console.log(`large board: open ${opened} ms, one picture ${Math.round(frames)} ms`);
    await page.locator('tbody tr').first().click();
    await picture(page, 'large');
  }
  assert.deepEqual(problems, []);
  assert.deepEqual(requests.filter((r) => !r.startsWith('file:')), [], 'nothing from the network');
  await browser.close();
  console.log('page check: all good');
})().catch((e) => { console.error(e); process.exit(1); });
