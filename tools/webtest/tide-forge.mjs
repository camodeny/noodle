// Moon Tide screenshots of a Forge build: summon the tide with a real Reveal › Hidden cast into the sky (emulated
// controllers), then freeze the tide's clock (F7, a dev key in world/tide.rs) near each requested age and shoot.
//   node tide-forge.mjs <url> --pose x,y,z,yaw,pitch [--alt x,y,z,yaw,pitch] --at 2,6,10 --out prefix [--aim pitchDeg]
// Writes <prefix>-<age>.png (and <prefix>-<age>-alt.png from the second head pose), prints the exact held ages.
import puppeteer from 'puppeteer-core';
const args = process.argv.slice(2), url = args[0];
const opt = (n, d) => { const i = args.indexOf(n); return i >= 0 ? args[i + 1] : d; };
const browser = await puppeteer.launch({
  executablePath: process.env.CHROME ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', headless: 'new',
  args: ['--ignore-gpu-blocklist', '--enable-webgl', '--window-size=3360,1760', '--use-angle=metal'],
  defaultViewport: { width: 3360, height: 1760 },
});
const page = await browser.newPage();
const log = [];
let waiters = [];
page.on('pageerror', (e) => console.log('pageerror', e.message));
page.on('console', (m) => {
  const t = m.text();
  if (m.type() === 'error' && !t.includes('favicon')) console.log('console error:', t.slice(0, 300));
  if (t.includes('rune event')) { log.push(t); if (args.includes('--log')) console.log(t); waiters = waiters.filter((w) => !(t.includes(w.s) && (w.r(t), true))); }
});
const event = (s, ms = 20000) => new Promise((r, j) => { waiters.push({ s, r }); setTimeout(() => j(new Error('timeout waiting for ' + s)), ms); });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
await page.goto(url, { waitUntil: 'load', timeout: 120000 });
await page.waitForFunction(() => document.getElementById('loading')?.classList.contains('hidden'), { timeout: 240000 });
await page.evaluate(async () => { window.forgeXrDevice.stereoEnabled = true; await window.forge.enterVR(); });
const pose = (s) => s.split(',').map(Number);
const setHead = (p) => page.evaluate(([x, y, z, yaw = 0, pitch = 0]) => {
  const d = window.forgeXrDevice;
  const cy = Math.cos((yaw * Math.PI) / 360), sy = Math.sin((yaw * Math.PI) / 360);
  const cp = Math.cos((pitch * Math.PI) / 360), sp = Math.sin((pitch * Math.PI) / 360);
  d.position.set(x, y, z);
  d.quaternion.set(cy * sp, sy * cp, -sy * sp, cy * cp);
}, p);
// Hands: offsets in the head's yaw frame. The right hand aims up into the sky along the head's heading.
const hands = (p, left, aimPitch, park) => page.evaluate(([x, y, z, yaw = 0], left, aimPitch, park) => {
  const d = window.forgeXrDevice, a = (yaw * Math.PI) / 180;
  const R = ([u, v, w]) => [x + u * Math.cos(a) + w * Math.sin(a), y + v, z - u * Math.sin(a) + w * Math.cos(a)];
  const L = park ? [x, y - 3, z + 3] : R(left), Rt = park ? [x, y - 3, z + 3] : R([0.22, -0.3, -0.3]);
  d.controllers.left.position.set(...L);
  d.controllers.right.position.set(...Rt);
  const cy = Math.cos(a / 2), sy = Math.sin(a / 2), p = (aimPitch * Math.PI) / 180, cp = Math.cos(p / 2), sp = Math.sin(p / 2);
  d.controllers.right.quaternion.set(cy * sp, sy * cp, -sy * sp, cy * cp);
  d.controllers.left.quaternion.set(0, sy, 0, cy);
}, p, left, aimPitch, park);
const trigger = (v) => page.evaluate((v) => window.forgeXrDevice.controllers.left.updateButtonValue('trigger', v), v);

const head = pose(opt('--pose', '0,1.6,0,0,0'));
const aim = Number(opt('--aim', 50));
await setHead(head);
await hands(head, [-0.2, -0.3, -0.35], aim, false);
await sleep(Number(opt('--wait', 4000)));
// Reveal is straight up on the verb ring; Hidden is form slot 5 (up-left) on the form ring.
await trigger(1);
await sleep(400);
await hands(head, [-0.2, -0.3 + 0.16, -0.35], aim, false);
await sleep(450);
await hands(head, [-0.2 - 0.866 * 0.16, -0.3 + 0.16 + 0.5 * 0.16, -0.35], aim, false);
await sleep(450);
const begun = event('moon tide begins');
await trigger(0);
await begun;
let ref = Date.now(), refAge = 0;
await hands(head, [0, 0, 0], aim, true);
console.log(log.filter((l) => /picked|cast released|reveal|moon tide/.test(l)).map((l) => l.replace(/.*rune event: /, '')).join('\n'));
const out = opt('--out', 'tide');
for (const target of opt('--at', '2,6,10').split(',').map(Number)) {
  const wait = (target - refAge) * 1000 - (Date.now() - ref) - 60;
  if (wait > 0) await sleep(wait);
  const held = event('moon tide held');
  await page.keyboard.press('F7');
  const line = await held;
  const age = line.match(/at ([\d.]+) s/)[1];
  await sleep(700);
  await page.screenshot({ path: `${out}-${target}.png` });
  if (opt('--alt')) {
    await setHead(pose(opt('--alt')));
    await sleep(700);
    await page.screenshot({ path: `${out}-${target}-alt.png` });
    await setHead(head);
    await sleep(300);
  }
  console.log(`held at ${age} s -> ${out}-${target}.png`);
  const released = event('moon tide released');
  await page.keyboard.press('F7');
  await released;
  ref = Date.now();
  refAge = Number(age);
}
await browser.close();
