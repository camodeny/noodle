// Same measurements as bench.mjs, for the three.js version of the game (plain WebXR page, no Forge).
import puppeteer from 'puppeteer-core';
const args = process.argv.slice(2), url = args[0];
const opt = (n, d) => { const i = args.indexOf(n); return i >= 0 ? args[i + 1] : d; };
const throttle = Number(opt('--throttle', 1)), seconds = Number(opt('--seconds', 6));
const iwer = await (await fetch('https://cdn.jsdelivr.net/npm/iwer@2.8.0/build/iwer.min.js')).text();
const browser = await puppeteer.launch({
  executablePath: '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', headless: 'new',
  args: ['--ignore-gpu-blocklist', '--enable-webgl', '--window-size=3360,1760', '--use-angle=metal', '--autoplay-policy=no-user-gesture-required'],
  defaultViewport: { width: 3360, height: 1760 },
});
const page = await browser.newPage();
if (opt('--ua')) await page.setUserAgent(opt('--ua'));
const errors = [];
page.on('pageerror', (e) => errors.push(e.message));
await page.evaluateOnNewDocument(iwer + `;
  const dev = new IWER.XRDevice(IWER.metaQuest3); dev.installRuntime({ forceInstall: true }); dev.stereoEnabled = true; window.__dev = dev;
  window.__perf = { frames: 0, ms: 0 };
  const raf = XRSession.prototype.requestAnimationFrame;
  XRSession.prototype.requestAnimationFrame = function (cb) {
    return raf.call(this, (t, f) => { const a = performance.now(); cb(t, f); window.__perf.ms += performance.now() - a; window.__perf.frames++;
      if (window.__read) { const g = window.__read, b = performance.now(); g.readPixels(0, 0, 1, 1, g.RGBA, g.UNSIGNED_BYTE, window.__px); window.__perf.gpu = (window.__perf.gpu ?? 0) + performance.now() - b; } });
  };` + (args.includes('--gl') ? `
  const counts = (window.__gl = { calls: 0, by: {} });
  const proto = WebGL2RenderingContext.prototype;
  for (const name of Object.getOwnPropertyNames(proto)) {
    const d = Object.getOwnPropertyDescriptor(proto, name);
    if (typeof d.value !== 'function') continue;
    const fn = d.value;
    proto[name] = function (...a) { counts.calls++; counts.by[name] = (counts.by[name] ?? 0) + 1; return fn.apply(this, a); };
  }` : ''));
await page.goto(url, { waitUntil: 'load', timeout: 120000 });
await page.waitForFunction(() => { const b = document.getElementById('vr'); return b && !b.disabled && !b.hidden; }, { timeout: 120000 });
await page.evaluate(() => document.getElementById('vr').click());
await page.waitForFunction(() => window.__perf.frames > 30, { timeout: 60000 });
await new Promise((r) => setTimeout(r, 4000));
if (throttle > 1) await page.emulateCPUThrottling(throttle);
await new Promise((r) => setTimeout(r, 1500));
const r = await page.evaluate(async (seconds, read) => {
  const p = window.__perf;
  if (read) { window.__px = new Uint8Array(4); window.__read = renderer.getContext(); await new Promise((r) => setTimeout(r, 500)); }
  const f0 = p.frames, m0 = p.ms, g0 = p.gpu ?? 0, t0 = performance.now();
  if (window.__gl) { window.__gl.calls = 0; window.__gl.by = {}; }
  await new Promise((r) => setTimeout(r, seconds * 1000));
  const frames = p.frames - f0, by = window.__gl?.by ?? {}, per = (n) => (by[n] ?? 0) / frames;
  const gl = renderer.getContext();
  return { fps: frames * 1000 / (performance.now() - t0), frame: (p.ms - m0) / frames, gpu: read ? ((p.gpu ?? 0) - g0) / frames : null,
    size: gl.drawingBufferWidth + 'x' + gl.drawingBufferHeight, calls: window.__gl ? window.__gl.calls / frames : null,
    draws: per('drawElementsInstanced') + per('drawArraysInstanced') + per('drawElements') + per('drawArrays'), blits: per('blitFramebuffer'), binds: per('bindFramebuffer'),
    tris: renderer.info.render.triangles, infoCalls: renderer.info.render.calls, objects: (() => { let n = 0; scene.traverse(() => n++); return n; })(), presenting: renderer.xr.isPresenting };
}, seconds, args.includes('--gpu-read'));
console.log(`three.js x${throttle} ${r.size} ${r.fps.toFixed(1)} fps | whole frame callback ${r.frame.toFixed(2)} ms` + (r.gpu != null ? ` | gpu drain ${r.gpu.toFixed(2)} ms` : '') + (r.calls ? ` | gl calls ${r.calls.toFixed(0)} draws ${r.draws.toFixed(0)} blits ${r.blits.toFixed(1)} fb binds ${r.binds.toFixed(0)}` : '') + ` | info: tris ${r.tris} calls ${r.infoCalls} scene objects ${r.objects} presenting ${r.presenting}`);
if (opt('--shot')) await page.screenshot({ path: opt('--shot') });
if (errors.length) console.log('  errors:', errors.slice(0, 4).join(' | '));
await browser.close();
