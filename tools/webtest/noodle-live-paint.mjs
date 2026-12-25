// Live updates of pictures, looks' shaders and models: edits the gallery's files while it runs, checks that the picture
// follows, and puts them back.   node noodle-live-paint.mjs   (starts its own dev server)
import puppeteer from 'puppeteer-core';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
const ROOT = path.resolve(import.meta.dirname, '../..'), PORT = 8911, wait = (ms) => new Promise((r) => setTimeout(r, ms));
const server = spawn('node', ['tools/devserver.mjs', 'games/noodle_gallery', 'dist/noodle_gallery', 'target/noodle', '--port', PORT], { cwd: ROOT, stdio: 'inherit' });
const asset = (f) => path.join(ROOT, 'games/noodle_gallery/assets', f);
const files = ['shaders/flowers.glsl', 'textures/clump.png', 'models/toys.glb'], original = files.map((f) => fs.readFileSync(asset(f)));
const [flowers, , toys] = original;
let browser, failed = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'PASS' : 'FAIL'} ${name} ${extra}`); failed += !ok; };
try {
  await wait(800);
  browser = await puppeteer.launch({ executablePath: process.env.CHROME ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', headless: 'new',
    args: ['--ignore-gpu-blocklist', '--use-angle=metal'], defaultViewport: { width: 1280, height: 720 } });
  const page = await browser.newPage(), logs = [];
  page.on('console', (m) => logs.push(m.text())); page.on('pageerror', (e) => logs.push('pageerror ' + e.message));
  await page.goto(`http://localhost:${PORT}/`, { waitUntil: 'load' });
  await page.waitForFunction(() => document.getElementById('loading').classList.contains('hidden'));
  // Pixels of a flat signal colour, straight from the canvas after a frame.
  const count = (r, g, b) => page.evaluate((want) => new Promise((done) => requestAnimationFrame(() => {
    const src = document.getElementById('noodle-canvas'), c = Object.assign(document.createElement('canvas'), { width: src.width, height: src.height }), x = c.getContext('2d');
    x.drawImage(src, 0, 0);
    const d = x.getImageData(0, 0, c.width, c.height).data; let n = 0;
    for (let i = 0; i < d.length; i += 4) n += want.every((v, k) => Math.abs(d[i + k] - v) < 40);
    done(n);
  })), [r, g, b]);
  const magenta = () => count(255, 0, 255);
  check('nothing is magenta to begin with', (await magenta()) === 0);
  const loud = flowers.toString().replace(/color = vec4\(fogged.*;/, 'color = vec4(1.0, 0.0, 1.0, 1.0);');
  fs.writeFileSync(asset(files[0]), loud); await wait(1500);
  check('a shader edit is live', (await magenta()) > 300, `${await magenta()} pixels`);
  fs.writeFileSync(asset(files[0]), loud.replace('void main() {', 'void main() { oops')); await wait(1500);
  const said = await page.$eval('#status', (e) => e.textContent);
  check('a broken shader leaves the last good one in use, and says why', (await magenta()) > 300 && said.includes('oops'), said.split('\n')[0]);
  fs.writeFileSync(asset(files[0]), flowers); await wait(1500);
  check('the mended one takes over', (await magenta()) === 0);
  // A solid magenta card for every clump of grass, painted by the browser.
  const solid = await page.evaluate(() => { const c = Object.assign(document.createElement('canvas'), { width: 64, height: 32 }), x = c.getContext('2d'); x.fillStyle = '#f0f'; x.fillRect(0, 0, 64, 32); return c.toDataURL().split(',')[1]; });
  const before = await page.evaluate(() => window.noodle.state.gl.getError());
  fs.writeFileSync(asset(files[1]), Buffer.from(solid, 'base64')); await wait(1500);
  // Its tint keeps red and drops some of it; look for "no green at all" instead of pure magenta.
  const purple = await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => {
    const src = document.getElementById('noodle-canvas'), c = Object.assign(document.createElement('canvas'), { width: src.width, height: src.height }), x = c.getContext('2d');
    x.drawImage(src, 0, 0); const d = x.getImageData(0, 0, c.width, c.height).data; let n = 0;
    for (let i = 0; i < d.length; i += 4) n += d[i] > 80 && d[i + 1] < 30 && d[i + 2] > 20; done(n);
  })));
  check('a picture of another size is live', purple > 3000 && before === 0, `${purple} pixels`);
  fs.writeFileSync(asset(files[1]), original[1]); await wait(1000);
  const triangles = () => page.evaluate(() => window.noodle.game.stats()[2]), all = await triangles();
  fs.writeFileSync(asset(files[2]), toys.subarray(0, 5000)); await wait(1200);
  check('a model file cut short is refused', logs.some((l) => l.includes('toys.glb')) && Math.abs((await triangles()) - all) < 2000);
  fs.writeFileSync(asset(files[2]), toys); await wait(1200);
  check('a model saved again is loaded again, once', Math.abs((await triangles()) - all) < 2000, `${all} triangles, then ${await triangles()}`);
  const loads = await page.evaluate(() => performance.getEntriesByType('resource').filter((r) => r.name.endsWith('.png')).length);
  await page.evaluate(() => window.noodle.swapCode('game.wasm')); await wait(1000);
  const after = await page.evaluate(() => performance.getEntriesByType('resource').filter((r) => r.name.endsWith('.png')).length);
  check('new code keeps the pictures it has', after === loads && Math.abs((await triangles()) - all) < 2000, `${after - loads} downloads`);
  const bad = logs.filter((l) => /pageerror|panick|INVALID/i.test(l));
  check('no runtime errors', bad.length === 0, bad.slice(0, 3).join('\n'));
} finally {
  files.forEach((f, i) => fs.writeFileSync(asset(f), original[i]));
  await browser?.close();
  server.kill();
}
process.exit(failed ? 1 : 0);
