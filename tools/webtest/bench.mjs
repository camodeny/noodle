// Frame-cost benchmark for a Forge web build, in headless Chrome with an emulated Quest.
//   node bench.mjs <url> [--throttle N] [--seconds S] [--size WxH] [--gl] [--label NAME]
// e.g. node bench.mjs "http://localhost:8765/?emulate&stereo&pkg=fast" --throttle 4
// Reports average time inside forge_frame, split into the main schedule, fixed steps (physics) and the rest
// (extract + render + submit), --gpu / --gpu-read add a GPU drain time after each frame, and with --gl the WebGL calls per frame. Timings are CPU-side wall times on
// this machine: use them to compare builds, not to predict a headset's GPU.
import puppeteer from 'puppeteer-core';

const args = process.argv.slice(2);
const url = args[0];
const opt = (name, dflt) => { const i = args.indexOf(name); return i >= 0 ? args[i + 1] : dflt; };
const throttle = Number(opt('--throttle', 1));
const seconds = Number(opt('--seconds', 8));
const [w, h] = opt('--size', '3360x1760').split('x').map(Number);
const countGl = args.includes('--gl');
const label = opt('--label', new URL(url).searchParams.get('pkg') ?? 'build');

const browser = await puppeteer.launch({
  executablePath: process.env.CHROME ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
  headless: 'new',
  args: ['--ignore-gpu-blocklist', '--enable-webgl', `--window-size=${w},${h}`, '--use-angle=metal',
    '--disable-background-timer-throttling', '--disable-renderer-backgrounding'],
  defaultViewport: { width: w, height: h },
});
const page = await browser.newPage();
const errors = [];
page.on('pageerror', (e) => errors.push(e.message));
page.on('console', (m) => { if (m.type() === 'error' && !m.text().includes('favicon')) errors.push(m.text()); });
if (countGl) {
  await page.evaluateOnNewDocument(() => {
    const counts = (window.__gl = { calls: 0, by: {} });
    const proto = WebGL2RenderingContext.prototype;
    for (const name of Object.getOwnPropertyNames(proto)) {
      const d = Object.getOwnPropertyDescriptor(proto, name);
      if (typeof d.value !== 'function') continue;
      const f = d.value;
      proto[name] = function (...a) {
        counts.calls++; counts.by[name] = (counts.by[name] ?? 0) + 1;
        const t = window.__glTrace;
        if (t) {
          // One frame as a list of passes: each framebuffer bind starts a pass; draws, clears and blits are tallied in it.
          if (name === 'useProgram') { if (a[0] && !a[0].__id) a[0].__id = ++counts.pids || (counts.pids = 1); t.prog = a[0] ? a[0].__id : 0; }
          else if (name === 'bindBufferRange' || name === 'bindBufferBase') {
            const b = a[2]; if (b && !b.__id) b.__id = ++counts.bids || (counts.bids = 1);
            (t.ubo ??= {})[a[1]] = (b ? b.__id : 0) + '@' + (a[3] ?? 0);
          }
          else if (name === 'bindTexture') { (t.tex ??= {})[t.unit ?? 0] = a[1] ? (a[1].__id ??= (counts.tids = (counts.tids ?? 0) + 1)) : 0; }
          else if (name === 'activeTexture') { t.unit = a[0] - 0x84C0; }
          if (name === 'framebufferTextureLayer' && t.length) { const p = t[t.length - 1]; p.layer = a[4]; }
          if (name === 'bindFramebuffer') {
            const fb = a[1]; if (fb && !fb.__id) fb.__id = ++counts.ids || (counts.ids = 1);
            t.push({ target: a[0] === 0x8CA8 ? 'read' : a[0] === 0x8CA9 ? 'draw' : 'both', fb: fb ? fb.__id : 0, draws: 0, inst: 0, tris: 0, clears: 0, blit: '' });
          } else if (t.length) {
            const p = t[t.length - 1];
            if (name.startsWith('draw')) (p.list ??= []).push({ prog: t.prog, n: name === 'drawElementsInstanced' || name === 'drawElements' ? a[1] : a[2], inst: name === 'drawElementsInstanced' ? a[4] : name === 'drawArraysInstanced' ? a[3] : 1, off: name.startsWith('drawElements') ? a[3] : a[1], ubo: JSON.stringify(t.ubo ?? {}), tex: JSON.stringify(t.tex ?? {}) });
            if (name === 'drawElementsInstanced') { p.draws++; p.inst += a[4]; p.tris += a[1] / 3 * a[4]; }
            else if (name === 'drawArraysInstanced') { p.draws++; p.inst += a[3]; p.tris += a[2] / 3 * a[3]; }
            else if (name === 'drawArrays') { p.draws++; p.inst++; p.tris += a[2] / 3; }
            else if (name === 'drawElements') { p.draws++; p.inst++; p.tris += a[1] / 3; }
            else if (name.startsWith('clear')) p.clears++;
            else if (name === 'viewport') p.vp = a.join(',');
            else if (name === 'blitFramebuffer') p.blit = a.slice(0, 8).join(',');
            else if (name === 'framebufferTexture2D' || name === 'framebufferRenderbuffer') p.attach = (p.attach ?? 0) + 1;
          }
        }
        return f.apply(this, a);
      };
    }
  });
}
await page.goto(url, { waitUntil: 'load', timeout: 120000 });
await page.waitForFunction(() => document.getElementById('loading')?.classList.contains('hidden'), { timeout: 240000 });
const entered = await page.evaluate(async () => {
  if (window.forgeXrDevice) window.forgeXrDevice.stereoEnabled = true;
  await window.forge.enterVR();
  return !!window.forge.state.session;
});
if (!entered) { console.error('could not enter VR', errors); await browser.close(); process.exit(1); }
// --pose x,y,z,yawDeg,pitchDeg: move the emulated headset (world pose of the eyes, as forge-shot.mjs; the rig stays
// at the spawn and the game drops it onto the ground under the head).
if (opt('--pose')) {
  const [x, y, z, yaw = 0, pitch = 0] = opt('--pose').split(',').map(Number);
  await page.evaluate((x, y, z, yaw, pitch) => {
    const d = window.forgeXrDevice;
    const cy = Math.cos((yaw * Math.PI) / 360), sy = Math.sin((yaw * Math.PI) / 360);
    const cp = Math.cos((pitch * Math.PI) / 360), sp = Math.sin((pitch * Math.PI) / 360);
    d.position.set(x, y, z);
    d.quaternion.set(cy * sp, sy * cp, -sy * sp, cy * cp);
  }, x, y, z, yaw, pitch);
}
await new Promise((r) => setTimeout(r, 4000)); // shaders compile, level settles
if (throttle > 1) await page.emulateCPUThrottling(throttle);
await new Promise((r) => setTimeout(r, 1500));
const result = await page.evaluate(async (seconds, gpuTime) => {
  const f = window.forge, perf = f.state.perf;
  // GPU cost: block on gl.finish() after each frame and time it. This is the GPU process and GPU draining the
  // frame's commands on this machine, a relative measure for comparing render-pass layouts.
  const gpu = { ms: 0, n: 0 };
  if (gpuTime) {
    const session = f.state.session, raf = session.requestAnimationFrame.bind(session);
    const ctx = f.state.gl ?? document.getElementById('forge-canvas').getContext('webgl2');
    const px = new Uint8Array(4);
    session.requestAnimationFrame = (cb) => raf((t, fr) => {
      cb(t, fr);
      // gl.finish() does not block in Chrome; a 1-pixel readPixels does wait for the GPU to finish the frame.
      const a = performance.now();
      if (gpuTime === 'read') {
        const fb = ctx.getParameter(ctx.FRAMEBUFFER_BINDING);
        ctx.bindFramebuffer(ctx.FRAMEBUFFER, null);
        ctx.readPixels(0, 0, 1, 1, ctx.RGBA, ctx.UNSIGNED_BYTE, px);
        ctx.bindFramebuffer(ctx.FRAMEBUFFER, fb);
      } else ctx.finish();
      gpu.ms += performance.now() - a; gpu.n++;
    });
    await new Promise((r) => setTimeout(r, 500));
    gpu.ms = gpu.n = 0;
  }
  f.wasm.forge_take_profile?.();
  const f0 = perf.frames, e0 = perf.engineMs, t0 = performance.now();
  if (window.__gl) { window.__gl.calls = 0; window.__gl.by = {}; }
  await new Promise((r) => setTimeout(r, seconds * 1000));
  const frames = perf.frames - f0, wall = performance.now() - t0;
  const [main, fixed, ticks] = f.wasm.forge_take_profile?.() ?? [NaN, NaN, NaN];
  const gl = f.state.gl ?? document.getElementById('forge-canvas').getContext('webgl2');
  const out = { frames, fps: frames * 1000 / wall, engine: (perf.engineMs - e0) / frames, main, fixed, ticks,
    size: gl.drawingBufferWidth + 'x' + gl.drawingBufferHeight, gpu: gpu.n ? gpu.ms / gpu.n : null };
  if (window.__gl) {
    const by = window.__gl.by, per = (n) => +((by[n] ?? 0) / frames).toFixed(1);
    out.gl = { calls: +(window.__gl.calls / frames).toFixed(0),
      draws: per('drawElementsInstanced') + per('drawArraysInstanced') + per('drawElements') + per('drawArrays'),
      blits: per('blitFramebuffer'), bindFramebuffer: per('bindFramebuffer'), clears: per('clear') + per('clearBufferfv') + per('clearBufferfi') + per('clearBufferuiv') + per('clearBufferiv'),
      uniformUploads: per('bufferSubData') + per('bufferData'), invalidate: per('invalidateFramebuffer') };
    out.top = Object.entries(by).sort((a, b) => b[1] - a[1]).slice(0, 14).map(([k, v]) => `${k}=${(v / frames).toFixed(0)}`).join(' ');
  }
  return out;
}, seconds, args.includes('--gpu-read') ? 'read' : args.includes('--gpu'));
if (args.includes('--trace')) {
  const passes = await page.evaluate(async () => {
    const raf = () => new Promise((r) => window.forge.state.session.requestAnimationFrame(r));
    await raf(); window.__glTrace = []; await raf(); const t = window.__glTrace; window.__glTrace = null; return t;
  });
  for (const p of passes) if (p.draws || p.clears || p.blit) {
    console.log(`  ${p.target.padEnd(4)} fb${String(p.fb).padEnd(3)} vp=${(p.vp ?? '').padEnd(20)} draws=${String(p.draws).padStart(3)} inst=${String(p.inst).padStart(4)} tris=${String(Math.round(p.tris)).padStart(7)} clears=${p.clears}${p.blit ? ' BLIT ' + p.blit : ''}`);
    // --draws: one line per draw call (program, index count, instances, index offset, uniform bindings) to say what each draw is.
    if (args.includes('--draws')) for (const d of p.list ?? []) console.log(`      prog${String(d.prog).padEnd(3)} idx=${String(d.n).padStart(6)} inst=${String(d.inst).padStart(3)} off=${String(d.off).padStart(8)} ubo=${d.ubo} tex=${d.tex}`);
  }
}
const r = result, ms = (x) => (x ?? NaN).toFixed(2).padStart(6);
console.log(`${label.padEnd(14)} x${throttle} ${r.size} ${r.fps.toFixed(1).padStart(5)} fps | engine ${ms(r.engine)} ms = main ${ms(r.main)} (fixed ${ms(r.fixed)} @ ${(r.ticks ?? NaN).toFixed(2)} ticks, other ${ms(r.main - r.fixed)}) + render ${ms(r.engine - r.main)}`);
if (r.gpu != null) console.log(`  gpu drain (${args.includes('--gpu-read') ? 'readPixels' : 'gl.finish'}) ${r.gpu.toFixed(2)} ms/frame`);
if (r.gl) { console.log('  gl/frame:', JSON.stringify(r.gl)); console.log('  top:', r.top); }
if (opt('--shot')) await page.screenshot({ path: opt('--shot') });
if (errors.length) console.log('  errors:', errors.slice(0, 5).join(' | '));
await browser.close();
