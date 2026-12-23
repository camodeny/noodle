// Screenshot a Forge web build from a given head pose, for side-by-side comparison with three-inv.mjs.
//   node forge-shot.mjs <url> --pose x,y,z,yawDeg,pitchDeg --shot file.png [--wait ms]
// The rig stays at the spawn point (the origin in Rune Rings), so the pose is the eyes' world pose. Yaw is about +Y
// (0 looks down -Z), pitch up/down; the same convention as three-inv.mjs. Controllers are parked behind the head
// so they don't cover the view.
import puppeteer from 'puppeteer-core';
const args = process.argv.slice(2), url = args[0];
const opt = (n, d) => { const i = args.indexOf(n); return i >= 0 ? args[i + 1] : d; };
const browser = await puppeteer.launch({
  executablePath: process.env.CHROME ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', headless: 'new',
  args: ['--ignore-gpu-blocklist', '--enable-webgl', '--window-size=3360,1760', '--use-angle=metal'],
  defaultViewport: { width: 3360, height: 1760 },
});
const page = await browser.newPage();
const errors = [];
page.on('pageerror', (e) => errors.push(e.message));
page.on('console', (m) => { const t = m.text(); if (m.type() === 'error' && !t.includes('favicon') && !t.includes('404')) errors.push(t); if (t.includes('rune event') || t.includes('forge')) { if (args.includes('--log')) console.log(t); } });
await page.goto(url, { waitUntil: 'load', timeout: 120000 });
await page.waitForFunction(() => document.getElementById('loading')?.classList.contains('hidden'), { timeout: 240000 });
await page.evaluate(async () => { window.forgeXrDevice.stereoEnabled = true; await window.forge.enterVR(); });
const [x, y, z, yaw = 0, pitch = 0] = opt('--pose', '0,1.6,0,0,0').split(',').map(Number);
await page.evaluate((x, y, z, yaw, pitch) => {
  const d = window.forgeXrDevice;
  const cy = Math.cos((yaw * Math.PI) / 360), sy = Math.sin((yaw * Math.PI) / 360);
  const cp = Math.cos((pitch * Math.PI) / 360), sp = Math.sin((pitch * Math.PI) / 360);
  // q = qYaw * qPitch (YXZ order, no roll)
  d.position.set(x, y, z);
  d.quaternion.set(cy * sp, sy * cp, -sy * sp, cy * cp);
  for (const c of [d.controllers.left, d.controllers.right]) { c.position.set(x, y - 3, z + 3); }
}, x, y, z, yaw, pitch);
await new Promise((r) => setTimeout(r, Number(opt('--wait', 6000))));
await page.screenshot({ path: opt('--shot', 'forge.png') });
if (errors.length) console.log('  errors:', errors.slice(0, 5).join(' | '));
await browser.close();
