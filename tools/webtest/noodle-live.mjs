// Live-update test for a Noodle game: edits its Rust, a shader and its scene while a VR session is running, checks
// that each change arrives, and puts the files back.   node noodle-live.mjs   (starts its own dev server)
import puppeteer from 'puppeteer-core';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
const ROOT = path.resolve(import.meta.dirname, '../..'), PORT = 8796, wait = (ms) => new Promise((r) => setTimeout(r, ms));
const server = spawn('node', ['tools/devserver.mjs', 'games/noodle_sandbox', 'dist/noodle_sandbox', 'target/noodle', '--port', PORT], { cwd: ROOT, stdio: 'inherit' });
const files = { code: 'games/noodle_sandbox/src/lib.rs', shader: 'crates/noodle/src/shaders/sky.frag', scene: 'games/noodle_sandbox/assets/sandbox.scene.ron' };
const original = Object.fromEntries(Object.entries(files).map(([k, f]) => [k, fs.readFileSync(path.join(ROOT, f), 'utf8')]));
const edit = (k, a, b) => { if (!original[k].includes(a)) throw new Error('nothing to edit in ' + k); fs.writeFileSync(path.join(ROOT, files[k]), original[k].replace(a, b)); };
let browser, failed = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'PASS' : 'FAIL'} ${name} ${extra}`); failed += !ok; };
try {
  await wait(800);
  browser = await puppeteer.launch({ executablePath: process.env.CHROME ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', headless: 'new',
    args: ['--ignore-gpu-blocklist', '--use-angle=metal'], defaultViewport: { width: 1280, height: 720 } });
  const page = await browser.newPage(), logs = [];
  page.on('console', (m) => logs.push(m.text()));
  page.on('pageerror', (e) => logs.push('pageerror ' + e.message));
  await page.goto(`http://localhost:${PORT}/?emulate`, { waitUntil: 'load' });
  await page.waitForFunction(() => document.getElementById('loading').classList.contains('hidden'));
  await page.evaluate(() => window.noodle.enterVR());
  await wait(800);
  // Longest gap between frames, i.e. what the player would notice.
  await page.evaluate(() => { let last = 0; const s = window.noodle.state.session; const f = (t) => { const n = performance.now(); if (last) window.gap = Math.max(window.gap ?? 0, n - last); last = n; s.requestAnimationFrame(f); }; s.requestAnimationFrame(f); });
  const alive = () => page.evaluate(() => !!window.noodle.state.session);
  const until = async (n) => { const t = Date.now(); await page.waitForFunction((n) => window.noodle.state.swaps >= n, { timeout: 60000 }, n); return Date.now() - t; };
  for (const [i, [k, a, b]] of [['code', '* 18.0', '* 9.0'], ['shader', '0.55, 0.75, 1.15', '1.2, 0.5, 0.9']].entries()) {
    await page.evaluate(() => { window.gap = 0; });
    edit(k, a, b);
    const ms = await until(i + 1);
    await wait(500);
    check(`${k} edit is live, VR still running`, await alive(), `${ms} ms after saving; swap ${await page.evaluate(() => window.noodle.state.swapMs.toFixed(1))} ms, longest frame gap ${await page.evaluate(() => window.gap.toFixed(1))} ms`);
  }
  const before = logs.length;
  edit('scene', '(name: Some("ball")', '(name: Some("extra"), shape: Some(Box((0.3, 0.3, 0.3))), pos: (0.0, 1.5, -0.6), body: Dynamic),\n    (name: Some("ball")');
  await wait(1500);
  check('scene edit is live', logs.slice(before).some((l) => l.includes('28 entities')) && (await alive()));
  edit('code', 'fn fire', 'fn fire(oops');
  await wait(6000);
  check('a compile error leaves the game running', (await alive()) && (await page.$eval('#status', (e) => e.textContent.includes('error'))));
  await page.screenshot({ path: process.argv[2] ?? '/tmp/noodle-live.png' });
  const bad = logs.filter((l) => /pageerror|panick|INVALID/i.test(l));
  check('no runtime errors', bad.length === 0, bad.join('\n'));
} finally {
  for (const k in files) fs.writeFileSync(path.join(ROOT, files[k]), original[k]);
  await browser?.close();
  server.kill();
}
process.exit(failed ? 1 : 0);
