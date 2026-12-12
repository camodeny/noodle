// Headless browser smoke test for Forge web builds.
//   cd tools/webtest && npm install
//   node webtest.mjs <url> <outPrefix> [vr]
// e.g. node webtest.mjs "http://localhost:8080/?emulate&stereo" /tmp/shot vr
// Writes <outPrefix>-flat.png (and -vr.png, -vr2.png, -vr3.png in vr mode) and prints console logs.
// CHROME=/path/to/chrome overrides the browser.
import puppeteer from 'puppeteer-core';

const [url, out, mode] = process.argv.slice(2);
const browser = await puppeteer.launch({
  executablePath: process.env.CHROME ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
  headless: 'new',
  args: ['--ignore-gpu-blocklist', '--enable-webgl', '--window-size=1280,720', '--use-angle=metal'],
  defaultViewport: { width: 1280, height: 720 },
});
const page = await browser.newPage();
const logs = [];
page.on('console', (m) => logs.push(`[${m.type()}] ${m.text()}`));
page.on('pageerror', (e) => logs.push(`[pageerror] ${e.message}`));
const t0 = Date.now();
await page.goto(url, { waitUntil: 'load', timeout: 120000 });
try {
  await page.waitForFunction(() => document.getElementById('loading')?.classList.contains('hidden'), { timeout: 180000 });
  logs.push(`[test] ready after ${(Date.now() - t0) / 1000}s`);
} catch (e) {
  logs.push('[test] TIMEOUT waiting for ready');
}
await new Promise((r) => setTimeout(r, 3000));
await page.screenshot({ path: `${out}-flat.png` });

if (mode === 'vr') {
  const res = await page.evaluate(async () => {
    try {
      if (window.forgeXrDevice && location.search.includes('stereo')) window.forgeXrDevice.stereoEnabled = true;
      await window.forge.enterVR();
      return 'entered:' + !!window.forge.state.session;
    } catch (e) {
      return 'error:' + e;
    }
  });
  logs.push(`[test] enterVR -> ${res}`);
  await new Promise((r) => setTimeout(r, 3000));
  await page.screenshot({ path: `${out}-vr.png` });
  // Drive the emulated right controller: point at the table, grab, move, release.
  const actions = await page.evaluate(async () => {
    const d = window.forgeXrDevice;
    if (!d) return 'no device';
    const right = d.controllers.right;
    const keys = Object.keys(d.controllers);
    const wait = (ms) => new Promise((r) => setTimeout(r, ms));
    // Red cube sits at world (-0.5, 0.95, -0.5); the rig spawns at (0, 0, 1.5).
    right.position.set(-0.5, 0.97, -2.0);
    await wait(600);
    right.setButtonValueImmediate?.('squeeze', 1.0);
    await wait(400);
    right.position.set(-0.3, 1.5, -1.7);
    await wait(1200);
    window.__grabbedShot = true;
    return 'controllers=' + keys.join(',');
  });
  logs.push(`[test] actions -> ${actions}`);
  await new Promise((r) => setTimeout(r, 200));
  await page.screenshot({ path: `${out}-vr2.png` });
  // Throw: swing forward and release.
  await page.evaluate(async () => {
    const right = window.forgeXrDevice.controllers.right;
    const wait = (ms) => new Promise((r) => setTimeout(r, ms));
    for (let i = 0; i < 6; i++) { right.position.set(-0.3, 1.5 + i * 0.04, -1.7 - i * 0.12); await wait(16); }
    right.setButtonValueImmediate?.('squeeze', 0.0);
  });
  await new Promise((r) => setTimeout(r, 700));
  await page.screenshot({ path: `${out}-vr3.png` });
}
console.log(logs.filter((l) => !l.includes('wgpu_hal') || l.includes('rror')).slice(-60).join('\n'));
await browser.close();
