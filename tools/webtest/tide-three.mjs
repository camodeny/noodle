// Moon Tide screenshots of the three.js version: `tide.begin(camera direction)`, then freeze the tide's clock at
// exactly the given ages (tide.update is wrapped so the tide stops advancing there) and shoot.
//   node tide-three.mjs <url> --pose x,y,z,yaw,pitch [--alt x,y,z,yaw,pitch] --at 1.93,5.96,10.01 --out prefix
//   [--clock seconds]  set main.js clockT first (the migrant whale's orbit)
import puppeteer from 'puppeteer-core';
const args = process.argv.slice(2), url = args[0];
const opt = (n, d) => { const i = args.indexOf(n); return i >= 0 ? args[i + 1] : d; };
const iwer = await (await fetch('https://cdn.jsdelivr.net/npm/iwer@2.8.0/build/iwer.min.js')).text();
const browser = await puppeteer.launch({
  executablePath: '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', headless: 'new',
  args: ['--ignore-gpu-blocklist', '--enable-webgl', '--window-size=3360,1760', '--use-angle=metal', '--autoplay-policy=no-user-gesture-required'],
  defaultViewport: { width: 3360, height: 1760 },
});
const page = await browser.newPage();
page.on('pageerror', (e) => console.log('pageerror', e.message));
await page.evaluateOnNewDocument(iwer + `;
  const dev = new IWER.XRDevice(IWER.metaQuest3); dev.installRuntime({ forceInstall: true }); dev.stereoEnabled = true; window.__dev = dev;
  window.__frames = 0;
  const raf = XRSession.prototype.requestAnimationFrame;
  XRSession.prototype.requestAnimationFrame = function (cb) { return raf.call(this, (t, f) => { cb(t, f); window.__frames++; }); };`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
await page.goto(url, { waitUntil: 'load', timeout: 120000 });
await page.waitForFunction(() => { const b = document.getElementById('vr'); return b && !b.disabled && !b.hidden; }, { timeout: 120000 });
await page.evaluate(() => document.getElementById('vr').click());
await page.waitForFunction(() => window.__frames > 30, { timeout: 60000 });
const setHead = (s) => page.evaluate(([x, y, z, yaw = 0, pitch = 0]) => {
  const q = new THREE.Quaternion().setFromEuler(new THREE.Euler((pitch * Math.PI) / 180, (yaw * Math.PI) / 180, 0, 'YXZ'));
  window.__dev.position.set(x, y, z);
  window.__dev.quaternion.set(q.x, q.y, q.z, q.w);
  for (const c of [window.__dev.controllers.left, window.__dev.controllers.right]) c.position.set(x, y - 3, z + 3);
}, s.split(',').map(Number));
const head = opt('--pose', '0,1.6,0,0,0');
await setHead(head);
await sleep(Number(opt('--wait', 4000)));
if (opt('--clock')) await page.evaluate((c) => { clockT = c; }, Number(opt('--clock')));
const out = opt('--out', 'three');
if (opt('--at')) {
  await page.evaluate(() => {
    const orig = tide.update;
    window.__age = -1;
    tide.update = (dt) => {
      if (window.__age >= 0) {
        if (window.__hold) dt = 0;
        else if (window.__target != null && window.__age + dt >= window.__target) { dt = window.__target - window.__age; window.__hold = true; }
        window.__age += dt;
      }
      orig(dt);
    };
    window.__age = 0;
    tide.begin(camera.getWorldDirection(new THREE.Vector3()));
  });
  for (const target of opt('--at').split(',').map(Number)) {
    await page.evaluate((t) => { window.__target = t; window.__hold = false; }, target);
    await page.waitForFunction(() => window.__hold, { timeout: 30000, polling: 16 });
    await sleep(700);
    const name = String(Math.round(target));
    await page.screenshot({ path: `${out}-${name}.png` });
    if (opt('--alt')) {
      await setHead(opt('--alt'));
      await sleep(700);
      await page.screenshot({ path: `${out}-${name}-alt.png` });
      await setHead(head);
      await sleep(300);
    }
    console.log(`held at ${await page.evaluate(() => window.__age.toFixed(3))} s -> ${out}-${name}.png`);
  }
} else {
  await page.screenshot({ path: `${out}.png` });
}
await browser.close();
