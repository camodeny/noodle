// One frame's WebGL calls, in order, for a Forge web build in emulated VR.
//   node gltrace.mjs <url> [--out file.txt] [--flat]
// Prints the call count by name and writes every call (name + short args) to --out, with draw calls numbered, so
// the state changes between two draws can be read off directly.
import fs from 'node:fs';
import puppeteer from 'puppeteer-core';
const args = process.argv.slice(2);
const url = args[0];
const opt = (n, d) => { const i = args.indexOf(n); return i >= 0 ? args[i + 1] : d; };
const browser = await puppeteer.launch({
  executablePath: process.env.CHROME ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
  headless: 'new',
  args: ['--ignore-gpu-blocklist', '--enable-webgl', '--window-size=3360,1760', '--use-angle=metal'],
  defaultViewport: { width: 3360, height: 1760 },
});
const page = await browser.newPage();
await page.evaluateOnNewDocument(() => {
  const proto = WebGL2RenderingContext.prototype;
  window.__calls = null;
  const short = (v) => {
    if (v == null) return String(v);
    if (typeof v === 'number') return v > 0x1000 && v < 0x10000 ? '0x' + v.toString(16) : String(+v.toFixed?.(3) ?? v);
    if (typeof v === 'object') { if (!v.__id) v.__id = (window.__oid = (window.__oid ?? 0) + 1); return (v.constructor?.name ?? 'obj').replace('WebGL', '') + '#' + v.__id; }
    return String(v).slice(0, 20);
  };
  for (const name of Object.getOwnPropertyNames(proto)) {
    const d = Object.getOwnPropertyDescriptor(proto, name);
    if (typeof d.value !== 'function') continue;
    const f = d.value;
    proto[name] = function (...a) {
      if (window.__calls) window.__calls.push(name + '(' + a.slice(0, 5).map(short).join(',') + ')');
      return f.apply(this, a);
    };
  }
});
await page.goto(url, { waitUntil: 'load', timeout: 120000 });
await page.waitForFunction(() => document.getElementById('loading')?.classList.contains('hidden'), { timeout: 240000 });
if (!args.includes('--flat')) {
  await page.evaluate(async () => { if (window.forgeXrDevice) window.forgeXrDevice.stereoEnabled = true; await window.forge.enterVR(); });
}
await new Promise((r) => setTimeout(r, 5000));
const calls = await page.evaluate(async (flat) => {
  const raf = flat ? (() => new Promise((r) => requestAnimationFrame(r))) : (() => new Promise((r) => window.forge.state.session.requestAnimationFrame(r)));
  await raf(); window.__calls = []; await raf(); const c = window.__calls; window.__calls = null; return c;
}, args.includes('--flat'));
const by = {};
for (const c of calls) { const n = c.slice(0, c.indexOf('(')); by[n] = (by[n] ?? 0) + 1; }
const draws = calls.filter((c) => c.startsWith('draw')).length;
console.log(`calls ${calls.length}, draws ${draws}, calls/draw ${(calls.length / draws).toFixed(1)}`);
console.log(Object.entries(by).sort((a, b) => b[1] - a[1]).map(([k, v]) => `${k}=${v}`).join(' '));
if (opt('--out')) { let d = 0; fs.writeFileSync(opt('--out'), calls.map((c) => (c.startsWith('draw') ? `---- draw ${++d}: ` : '  ') + c).join('\n')); }
await browser.close();
