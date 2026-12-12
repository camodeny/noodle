// Live-update test: enter emulated VR, then change an asset and Rust code; the XR session
// must survive and the changes must show up.
//   node livetest.mjs <url> <outPrefix>    (dev server must be running: ./forge web <game>)
// Edits are made by the caller; this script waits on signals in /tmp files... simpler: it
// exposes two phases separated by `touch <outPrefix>.go` from outside.
import puppeteer from 'puppeteer-core';
import fs from 'node:fs';

const [url, out] = process.argv.slice(2);
const browser = await puppeteer.launch({
  executablePath: process.env.CHROME ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
  headless: 'new',
  args: ['--ignore-gpu-blocklist', '--use-angle=metal', '--window-size=1280,720'],
  defaultViewport: { width: 1280, height: 720 },
});
const page = await browser.newPage();
const logs = [];
page.on('console', (m) => logs.push(`[${m.type()}] ${m.text()}`));
page.on('pageerror', (e) => logs.push(`[pageerror] ${e.message}`));
const say = (m) => console.log(`[live] ${m}`);
await page.goto(url, { waitUntil: 'load' });
await page.waitForFunction(() => document.getElementById('loading')?.classList.contains('hidden'), { timeout: 120000 });
await page.evaluate(async () => {
  window.forgeXrDevice.stereoEnabled = true;
  await window.forge.enterVR();
});
await new Promise((r) => setTimeout(r, 2500));
await page.screenshot({ path: `${out}-0.png` });
say('in VR: ' + (await page.evaluate(() => !!window.forge.state.session)));
fs.writeFileSync(`${out}.ready`, '');

// Phase loop: caller writes `${out}.step<N>` with a description; we wait for the update then shoot.
for (let n = 1; n <= 2; n++) {
  while (!fs.existsSync(`${out}.step${n}`)) await new Promise((r) => setTimeout(r, 200));
  const kind = fs.readFileSync(`${out}.step${n}`, 'utf8').trim();
  const t0 = Date.now();
  if (kind === 'code') {
    // Film the transition: screenshot whenever the phase changes (plus a few mid-hold).
    let k = 0, last = '';
    const deadline = Date.now() + 600000;
    while (Date.now() < deadline) {
      const st = await page.evaluate(() => ({
        phase: window.forge.state.transition?.phase ?? 'none',
        swaps: window.__swaps ?? 0,
        alive: !!window.forge.state.session,
      }));
      if (st.swaps > 0) break;
      if (st.phase !== 'none' && (st.phase !== last || k % 4 === 0)) {
        await page.screenshot({ path: `${out}-t${k}-${st.phase}.png` });
        say(`transition ${st.phase}, XR alive: ${st.alive}`);
      }
      if (st.phase !== 'none') k++;
      last = st.phase;
      await new Promise((r) => setTimeout(r, 150));
    }
  }
  await new Promise((r) => setTimeout(r, kind === 'code' ? 2500 : 1500));
  await page.screenshot({ path: `${out}-${n}.png` });
  const alive = await page.evaluate(() => !!window.forge.state.session);
  say(`step ${n} (${kind}) done in ${(Date.now() - t0) / 1000}s, XR session alive: ${alive}`);
  fs.writeFileSync(`${out}.done${n}`, '');
}
console.log(logs.filter((l) => /forge|rror|panic|swap|reload/i.test(l)).slice(-25).join('\n'));
await browser.close();
