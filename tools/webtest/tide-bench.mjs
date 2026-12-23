// bench.mjs measured during the Moon Tide: same arguments and output as bench.mjs, but before measuring it summons
// the tide with a real Reveal › Hidden cast into the sky (emulated controllers, head at the spawn looking -Z) and
// freezes it at about --age seconds (F7, the dev hold in world/tide.rs), so the whole measurement sees that moment.
//   node tide-bench.mjs <url> [--age 6] [bench.mjs options]
// It runs bench.mjs itself, with this step spliced in after its settle wait, so the measuring code is identical.
import fs from 'fs';
import path from 'path';
import { fileURLToPath } from 'url';
const here = path.dirname(fileURLToPath(import.meta.url));
const src = fs.readFileSync(path.join(here, 'bench.mjs'), 'utf8');
const anchor = 'await new Promise((r) => setTimeout(r, 4000)); // shaders compile, level settles\n';
if (!src.includes(anchor)) throw new Error('bench.mjs changed: settle wait not found');
const step = `
{
  const ageArg = Number(opt('--age', 6));
  const rune = [];
  page.on('console', (m) => { if (m.text().includes('rune event')) rune.push(m.text()); });
  const until = async (s, ms = 20000) => { const t = Date.now(); while (!rune.some((l) => l.includes(s))) { if (Date.now() - t > ms) throw new Error('no ' + s); await new Promise((r) => setTimeout(r, 10)); } return rune.find((l) => l.includes(s)); };
  const saved = await page.evaluate(() => { const c = window.forgeXrDevice.controllers; return [c.left, c.right].map((h) => [h.position.toArray?.() ?? [h.position.x, h.position.y, h.position.z], [h.quaternion.x, h.quaternion.y, h.quaternion.z, h.quaternion.w]]); });
  // Hands relative to the (default, unrotated) head pose.
  const head = await page.evaluate(() => { const d = window.forgeXrDevice; return [d.position.x, d.position.y, d.position.z, d.quaternion.y]; });
  console.log('tide: head at ' + head.map((v) => v.toFixed(2)).join(','));
  const hands = (left) => page.evaluate((left, h) => {
    const d = window.forgeXrDevice;
    d.controllers.left.position.set(h[0] + left[0], h[1] + left[1], h[2] + left[2]); d.controllers.left.quaternion.set(0, 0, 0, 1);
    const p = (50 * Math.PI) / 180;
    d.controllers.right.position.set(h[0] + 0.22, h[1] - 0.3, h[2] - 0.3); d.controllers.right.quaternion.set(Math.sin(p / 2), 0, 0, Math.cos(p / 2));
  }, left, head);
  const trig = (v) => page.evaluate((v) => window.forgeXrDevice.controllers.left.updateButtonValue('trigger', v), v);
  const nap = (ms) => new Promise((r) => setTimeout(r, ms));
  await hands([-0.2, -0.3, -0.35]); await nap(500);
  await trig(1); await nap(400);
  await hands([-0.2, -0.14, -0.35]); await nap(450);
  await hands([-0.339, -0.06, -0.35]); await nap(450);
  await trig(0);
  await until('moon tide begins');
  const t0 = Date.now();
  await page.evaluate((s) => { const c = window.forgeXrDevice.controllers; [c.left, c.right].forEach((h, i) => { h.position.set(...s[i][0]); h.quaternion.set(...s[i][1]); }); }, saved);
  await nap(Math.max(0, ageArg * 1000 - (Date.now() - t0) - 60));
  await page.keyboard.press('F7');
  console.log('tide: ' + (await until('moon tide held')).replace(/.*rune event: /, '').replace(/ color:.*/, ''));
}
`;
const tmp = path.join(here, '.tide-bench-run.mjs');
fs.writeFileSync(tmp, src.replace(anchor, anchor + step));
process.on('exit', () => fs.rmSync(tmp, { force: true }));
await import(tmp);
