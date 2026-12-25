// Runs the Noodle stress tests in an emulated Quest at Quest 3 resolution (1680x1760 per eye) and prints a table.
//   node noodle-stress.mjs <url of noodle_bench> [--throttle N] [--only 1,5] [--shot prefix] [--json file]
import puppeteer from 'puppeteer-core';
import fs from 'node:fs';
const args = process.argv.slice(2), opt = (n) => { const i = args.indexOf(n); return i < 0 ? null : args[i + 1]; };
const browser = await puppeteer.launch({ executablePath: process.env.CHROME ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', headless: 'new', protocolTimeout: 1200000,
  args: ['--ignore-gpu-blocklist', '--use-angle=metal', '--window-size=3360,1760', '--enable-precise-memory-info'], defaultViewport: { width: 3360, height: 1760 } });
const page = await browser.newPage();
page.on('pageerror', (e) => console.log('pageerror', e.message));
page.on('console', (m) => { if (m.type() === 'error' && !m.text().includes('404')) console.log('error', m.text()); });
await page.goto(args[0] + '?emulate', { waitUntil: 'load' });
await page.waitForFunction(() => document.getElementById('loading').classList.contains('hidden'));
await page.evaluate(async () => { window.noodleXrDevice.stereoEnabled = true; await window.noodle.enterVR(); });
const only = opt('--only')?.split(',').map(Number) ?? null;
if (opt('--throttle')) await page.emulateCPUThrottling(Number(opt('--throttle')));
if (opt('--shot')) {
  for (const [id, n] of [[1, 1000], [2, 5000], [5, 1000], [6, 25000]]) {
    await page.evaluate((k) => { window.noodle.state.knobs = k; }, [id, n, 0, 0]);
    await new Promise((r) => setTimeout(r, 3000));
    await page.screenshot({ path: `${opt('--shot')}-${id}.png` });
  }
} else {
  const rows = await page.evaluate(async (only) => (await import('./bench.js')).runBench(window.noodle, { only }), only);
  const f = (v, w = 7) => (v == null ? '-' : v.toFixed(2)).padStart(w);
  let last = '';
  for (const r of rows) {
    if (r.test !== last) console.log(`\n${(last = r.test)}\n       n     fps     cpu  (phys   parts  render)    gpu   build  draws      tris awake`);
    console.log(`${String(r.n).padStart(8)} ${f(r.fps)} ${f(r.cpu)} ${f(r.physics)} ${f(r.particles)} ${f(r.render)} ${f(r.gpu, 6)} ${f(r.build)} ${String(r.draws).padStart(6)} ${String(r.triangles).padStart(9)} ${String(r.awake).padStart(5)}`);
  }
  if (opt('--json')) fs.writeFileSync(opt('--json'), JSON.stringify(rows));
}
await browser.close();
