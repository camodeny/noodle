// Lists every system Bevy runs, per world and schedule, in a Forge web build in emulated VR (after a few frames).
//   node systems.mjs <url> [--flat] [--out file.tsv]   prints counts per schedule; --out writes the full list
import fs from 'node:fs';
import puppeteer from 'puppeteer-core';
const args = process.argv.slice(2);
const opt = (n, d) => { const i = args.indexOf(n); return i >= 0 ? args[i + 1] : d; };
const browser = await puppeteer.launch({
  executablePath: process.env.CHROME ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
  headless: 'new', args: ['--ignore-gpu-blocklist', '--enable-webgl', '--use-angle=metal'],
});
const page = await browser.newPage();
const errors = [];
page.on('pageerror', (e) => errors.push(e.message));
await page.goto(args[0], { waitUntil: 'load', timeout: 120000 });
await page.waitForFunction(() => document.getElementById('loading')?.classList.contains('hidden'), { timeout: 240000 });
if (!args.includes('--flat')) await page.evaluate(async () => { if (window.forgeXrDevice) window.forgeXrDevice.stereoEnabled = true; await window.forge.enterVR(); });
await new Promise((r) => setTimeout(r, 3000));
const text = await page.evaluate(() => window.forge.wasm.forge_systems());
const counts = {};
for (const line of text.trim().split('\n')) { const [w, s] = line.split('\t'); const k = `${w} ${s}`; counts[k] = (counts[k] ?? 0) + 1; }
let total = 0;
for (const [k, v] of Object.entries(counts).sort((a, b) => b[1] - a[1])) { console.log(String(v).padStart(5), k); total += v; }
console.log(String(total).padStart(5), 'total');
if (opt('--out')) fs.writeFileSync(opt('--out'), text);
if (errors.length) console.log('errors:', errors.slice(0, 5).join(' | '));
await browser.close();
