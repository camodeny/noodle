// Rough treatment for a Noodle build in an emulated headset.   node noodle-chaos.mjs   (needs `./noodle build-web noodle_sandbox`)
import puppeteer from 'puppeteer-core';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
const DIST = path.resolve(import.meta.dirname, '../../dist/noodle_sandbox'), wait = (ms) => new Promise((r) => setTimeout(r, ms));
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm' };
const server = http.createServer(async (q, s) => {
  const u = new URL(q.url, 'http://x'), f = path.join(DIST, u.pathname === '/' ? 'index.html' : u.pathname);
  await wait(Number(u.searchParams.get('late') ?? 0));
  if (!fs.existsSync(f)) return s.writeHead(404).end();
  s.writeHead(200, { 'content-type': TYPES[path.extname(f)] ?? 'text/plain', 'cache-control': 'no-store' }).end(fs.readFileSync(f));
}).listen(8797);
const browser = await puppeteer.launch({ executablePath: process.env.CHROME ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', headless: 'new',
  args: ['--ignore-gpu-blocklist', '--use-angle=metal', '--js-flags=--expose-gc'], defaultViewport: { width: 1280, height: 720 } });
let failed = 0;
const check = (name, ok, extra = '') => { console.log(`${ok ? 'PASS' : 'FAIL'} ${name}  ${extra}`); failed += !ok; };
async function vr() {
  const page = await browser.newPage(); page.logs = [];
  page.on('console', (m) => page.logs.push(m.text())); page.on('pageerror', (e) => page.logs.push('pageerror ' + e.message));
  await page.goto('http://localhost:8797/?emulate', { waitUntil: 'load' });
  await page.waitForFunction(() => document.getElementById('loading').classList.contains('hidden'));
  // Like a real Quest: a new refresh rate is only answered once frames are being drawn.
  await page.evaluate(() => {
    const { updateTargetFrameRate: change, requestAnimationFrame: ask } = XRSession.prototype;
    let drawing; const frames = new Promise((r) => { drawing = r; });
    XRSession.prototype.requestAnimationFrame = function (f) { drawing(); return ask.call(this, f); };
    XRSession.prototype.updateTargetFrameRate = function (hz) { return frames.then(() => change.call(this, hz)); };
  });
  const started = await page.evaluate(() => Promise.race([window.noodle.enterVR().then(() => true), new Promise((r) => setTimeout(() => r(false), 5000))])); await wait(700);
  if (!started) throw new Error('VR never started');
  return page;
}
const frames = (page) => page.evaluate(async () => { let n = 0; const s = window.noodle.state.session, g = window.noodle.game, f = g.frame; g.frame = (t) => { f(t); n++; }; await new Promise((r) => setTimeout(r, 500)); g.frame = f; return s ? n : -1; });
const errors = (page) => [...new Set(page.logs.filter((l) => /pageerror|panick|INVALID|out of bounds|unreachable|exceeded/i.test(l)))].map((l) => l.slice(0, 140)).join(' | ');
try {
  let page = await vr();
  // How bright the middle of the picture is, read right after the game has drawn it.
  const bright = () => page.evaluate(() => new Promise((done) => window.noodle.state.session.requestAnimationFrame(() => {
    const { gl } = window.noodle.state, px = new Uint8Array(64 * 64 * 4);
    gl.readPixels((gl.drawingBufferWidth - 64) >> 1, (gl.drawingBufferHeight - 64) >> 1, 64, 64, gl.RGBA, gl.UNSIGNED_BYTE, px);
    done(px.reduce((a, v, i) => a + (i % 4 < 3 ? v : 0), 0) / (64 * 64 * 3));
  })));
  await page.evaluate(() => { Object.assign(window.noodle.state.curtain, { dark: 1, since: 0, steady: 0, lifting: 0 }); }); await wait(200);
  const early = await bright(), curtains = await page.evaluate(() => window.noodle.state.curtain.dark); await wait(2500);
  const later = await bright(), up = await page.evaluate(() => window.noodle.state.curtain.dark);
  check('VR starts in the dark and fades in', early < 2 && curtains === 1 && later > 60 && up === 0, `brightness ${early.toFixed(0)}, then ${later.toFixed(0)}`);
  const winner = await page.evaluate(async () => {
    const got = {}, f = window.noodle, go = (k, late) => f.swapCode(`game.wasm?${k}&late=${late}`).then(() => { got[k] = f.game; });
    const a = go('older', 500); await new Promise((r) => setTimeout(r, 20)); await Promise.all([a, go('newer', 30)]);
    return f.game === got.newer ? 'newer' : 'older';
  });
  check('two updates arrive out of order: the newer wins', winner === 'newer', `running the ${winner} build`);

  // Every swap makes a whole new engine: does the old one really go?
  const many = await page.evaluate(async () => {
    const f = window.noodle, heap = () => { gc(); return performance.memory.usedJSHeapSize / 1e6; };
    const times = [], before = heap();
    for (let i = 0; i < 300; i++) { await f.swapCode('game.wasm'); times.push(f.state.swapMs); }
    await new Promise((r) => setTimeout(r, 1000));
    const mid = (a) => a.sort((x, y) => x - y)[a.length >> 1];
    return { first: mid(times.slice(0, 30)), last: mid(times.slice(-30)), before, after: heap(), gl: document.querySelector('canvas').getContext('webgl2')?.getError() };
  });
  const live = await frames(page);
  check('300 code swaps in one VR session', live > 10 && many.last < many.first * 2 && many.after < many.before + 10 && !errors(page),
    `swap ${many.first.toFixed(1)} ms at first, ${many.last.toFixed(1)} at the end; page memory ${many.before.toFixed(0)} -> ${many.after.toFixed(0)} MB; ${live} frames in the next half second ${errors(page)}`);
  await page.close();

  const scene = fs.readdirSync(path.join(DIST, 'assets')).find((f) => f.endsWith('.scene.ron'));
  for (const [name, text] of [
    ['level file with 100,000 open brackets', '('.repeat(1e5)],
    ['level with an endless sphere', '(entities: [(shape: Sphere(1e999), body: Dynamic), (shape: Box((9,1,9)), body: Static), (shape: Box((1,1,1)), pos: (0,1,0), body: Dynamic)])'],
    ['empty level file (editor caught mid-save)', ''],
    ['level cut off half way', fs.readFileSync(path.join(DIST, 'assets', scene), 'utf8').slice(0, 2000)],
  ]) {
    page = await vr();
    await page.evaluate((p, t) => { try { window.noodle.game.asset(p, new TextEncoder().encode(t)); } catch (e) { console.log('pageerror ' + e.message); } }, scene, text);
    await wait(800);
    const n = await frames(page).catch(() => 0);
    const s = await page.evaluate(() => { try { return [...window.noodle.game.stats()][4]; } catch (e) { return -1; } });
    check(name + ' leaves the game running', n > 10 && s > 20 && !errors(page), `${n} frames in half a second, ${s} bodies ${errors(page)}`);
    await page.close();
  }

  page = await vr();
  const back = await page.evaluate(async () => {
    const f = window.noodle, wait = (ms) => new Promise((r) => setTimeout(r, ms));
    f.game.frame = () => { throw new Error('made-up crash'); };
    await wait(300);
    const said = document.getElementById('status').textContent, alive = !!f.state.session;
    await f.swapCode('game.wasm'); await wait(300);
    return { said, alive, bodies: f.game.stats()[4] };
  });
  check('a crash keeps VR open and the next build brings the game back', back.alive && back.said.includes('made-up crash') && back.bodies > 20 && (await frames(page)) > 10, JSON.stringify(back));
  await page.close();

  // Twenty seconds of flailing with live updates landing in the middle of it.
  page = await vr();
  const end = await page.evaluate(async () => {
    const f = window.noodle, c = window.noodleXrDevice.controllers, r = Math.random, t = performance.now();
    let swap = 0;
    while (performance.now() - t < 20000) {
      for (const h of [c.left, c.right]) {
        h.position.set(r() * 2 - 1, r() * 2, r() * -2.5 + 0.5);
        const [x, y, z, w] = [r() - 0.5, r() - 0.5, r() - 0.5, r() - 0.5], l = Math.hypot(x, y, z, w); h.quaternion.set(x / l, y / l, z / l, w / l);
        h.updateButtonValue('squeeze', r() > 0.4 ? 1 : 0); h.updateButtonValue('trigger', r() > 0.5 ? 1 : 0);
        h.updateAxes('thumbstick', r() * 2 - 1, r() * 2 - 1);
        h.connected = r() > 0.05;
      }
      if (++swap % 40 === 0) f.swapCode('game.wasm').catch((e) => console.log('pageerror ' + e.message));
      await new Promise((r) => setTimeout(r, 30));
    }
    return { swaps: f.state.swaps, stats: [...f.game.stats()].slice(4, 7) };
  });
  check('20 s of flailing with live updates', (await frames(page)) > 10 && !errors(page), `${end.swaps} swaps, ${end.stats[0]} bodies, physics ${end.stats[2].toFixed(2)} ms ${errors(page)}`);
  await page.close();
} finally { await browser.close(); server.close(); }
console.log(failed ? `${failed} failed` : 'all passed');
process.exit(failed ? 1 : 0);
