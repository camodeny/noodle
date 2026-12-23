// Headless WebXR test for Rune Rings: emulates a Quest 3 with IWER, enters VR and casts real spells with
// controller gestures (trigger, hand motion through the crossed rings, grip adjust, off-hand aim).
//
//   ./forge build-web runerings && (cd dist/runerings && python3 -m http.server 8766 &)
//   node games/runerings/tools/vrtest.mjs "http://localhost:8766/?emulate&stereo" /path/to/out
//
// Writes <out>-*.png and prints the game's `rune event:` log lines. Uses the puppeteer install in
// tools/webtest (run `npm i` there once). CHROME=/path/to/chrome overrides the browser.
import { createRequire } from 'module';

const require = createRequire(new URL('../../../tools/webtest/package.json', import.meta.url));
const puppeteer = require('puppeteer-core');

const [url, out] = process.argv.slice(2);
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
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const t0 = Date.now();
await page.goto(url, { waitUntil: 'load', timeout: 120000 });
await page.waitForFunction(() => document.getElementById('loading')?.classList.contains('hidden'), { timeout: 240000 });
logs.push(`[test] ready after ${(Date.now() - t0) / 1000}s`);
await wait(2500);
await page.screenshot({ path: `${out}-flat.png` });

const entered = await page.evaluate(async () => {
  if (window.forgeXrDevice) window.forgeXrDevice.stereoEnabled = true;
  await window.forge.enterVR();
  return !!window.forge.state.session;
});
logs.push(`[test] entered VR: ${entered}`);
await wait(3000);
await page.screenshot({ path: `${out}-vr-meadow.png` });

// Install gesture helpers in the page. Directions match src/spell.rs (VR rings, head frame, -Z forward).
await page.evaluate(() => {
  const d = window.forgeXrDevice;
  const R = d.controllers.right, L = d.controllers.left;
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const VERBS = ['Reveal', 'Create', 'Shape', 'Break', 'Transform', 'Divide', 'Force', 'Bind', 'Animate', 'Influence'];
  const ANG = [0, 36, 144, 180, 216, 324, 72, 108, 252, 288];
  const SLOTS = [0, 1, 5, 2, 4];
  const FORMS = {
    Create: ['Stone', 'Light', 'Water', 'Fire', 'Plant'], Shape: ['Plane', 'Sphere', 'Wall', 'Ring', 'Line'],
    Transform: ['Grow', 'Shrink', 'Harden', 'Soften', 'Freeze'], Divide: ['Duplicate', 'Split', 'Scatter'],
    Force: ['Lift', 'Push', 'Pull', 'Spin', 'Compress'], Bind: ['Self', 'Target', 'Ground', 'Together'],
    Animate: ['Orbit', 'Follow', 'Seek', 'Wander', 'Repeat'], Influence: ['Attract', 'Repel', 'Slow', 'Accelerate'],
    Reveal: ['Properties', 'Connections', 'Hidden', 'Memory'], Break: ['Undo', 'Dispel', 'Sever', 'Shatter'],
  };
  const verbDir = (i) => {
    const a = (ANG[i] * Math.PI) / 180, x = Math.sin(a);
    const v = [x * 1.27, Math.cos(a) * 0.97, x * (i < 6 ? -0.72 : 0.57)];
    const n = Math.hypot(...v);
    return v.map((c) => c / n);
  };
  const slotDir = (s) => [Math.sin((s * Math.PI) / 3), Math.cos((s * Math.PI) / 3), 0];
  const move = async (dir, dist = 0.15, steps = 6) => {
    const p = R.position;
    const [x0, y0, z0] = [p.x, p.y, p.z];
    for (let k = 1; k <= steps; k++) {
      R.position.set(x0 + dir[0] * dist * (k / steps), y0 + dir[1] * dist * (k / steps), z0 + dir[2] * dist * (k / steps));
      await sleep(30);
    }
    await sleep(320); // ring lock (0.17 s) plus a margin for slow headless frames
  };
  const aim = (pitch) => {
    // Off-hand pointer, pitched down by `pitch` radians.
    L.position.set(-0.25, 1.3, -0.35);
    L.quaternion.set(Math.sin(-pitch / 2), 0, 0, Math.cos(pitch / 2));
  };
  window.rr = {
    aim,
    async cast(pairs, { adjustUp = 0, hold = 0 } = {}) {
      R.position.set(0.2, 1.3, -0.4);
      R.quaternion.set(0, 0, 0, 1);
      await sleep(150);
      R.setButtonValueImmediate('trigger', 1);
      await sleep(400);
      for (const pair of pairs) {
        const [verb, form] = pair.split('.');
        await move(verbDir(VERBS.indexOf(verb)));
        await move(slotDir(SLOTS[FORMS[verb].indexOf(form)]));
      }
      if (hold) await sleep(hold);
      if (adjustUp) {
        R.setButtonValueImmediate('squeeze', 1);
        await sleep(150);
        await move([0, 1, 0], adjustUp, 10);
        R.setButtonValueImmediate('squeeze', 0);
        await sleep(300);
      }
    },
    async release() {
      R.setButtonValueImmediate('trigger', 0);
      await sleep(600);
    },
  };
});

const step = async (name, fn) => {
  logs.push(`[test] ${name}`);
  await page.evaluate(fn);
};

// 1. Open the rings and screenshot the crossed verb rings.
await step('open rings', async () => {
  rr.aim(0.6);
  const R = window.forgeXrDevice.controllers.right;
  R.position.set(0.2, 1.3, -0.4);
  R.setButtonValueImmediate('trigger', 1);
  await new Promise((r) => setTimeout(r, 700));
});
await page.screenshot({ path: `${out}-vr-rings.png` });
await step('cancel', async () => {
  await rr.release();
});

// 2. Flying platform: Create Stone, Shape Plane, Bind Self (aimed at the ground ahead).
await step('platform', async () => {
  rr.aim(0.6);
  await rr.cast(['Create.Stone', 'Shape.Plane', 'Bind.Self']);
  await rr.release();
});
await wait(800);
await page.screenshot({ path: `${out}-vr-panel.png` });
// 3. Aim straight down at it and Force > Lift, squeezing grip and raising the hand to lift higher.
await step('lift', async () => {
  rr.aim(1.45);
  await rr.cast(['Force.Lift'], { adjustUp: 0.3 });
  await rr.release();
});
await wait(4000);
await page.screenshot({ path: `${out}-vr-platform.png` });

// 4. A wandering gravity well, cast down toward the glade.
await step('well', async () => {
  rr.aim(0.5);
  await rr.cast(['Create.Light', 'Influence.Attract', 'Animate.Wander']);
  await rr.release();
});
await wait(5000);
await page.screenshot({ path: `${out}-vr-well.png` });

// 5. The spellbook on the left Y button.
await step('spellbook', async () => {
  const L = window.forgeXrDevice.controllers.left;
  L.setButtonValueImmediate('y-button', 1);
  await new Promise((r) => setTimeout(r, 300));
  L.setButtonValueImmediate('y-button', 0);
  await new Promise((r) => setTimeout(r, 700));
});
await page.screenshot({ path: `${out}-vr-book.png` });

console.log(logs.filter((l) => l.includes('rune event') || l.includes('[test]') || l.includes('error') || l.includes('panic')).slice(-80).join('\n'));
await browser.close();
