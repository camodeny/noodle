// Plays random billiards shots flat out, without graphics, and reports what the momentum meter said.
//   ./noodle build-web noodle_billiards && node tools/webtest/noodle-billiards.mjs [shots]
import fs from 'node:fs';
import path from 'node:path';
const file = path.resolve(import.meta.dirname, '../../dist/noodle_billiards/game.wasm'), shots = Number(process.argv[2] ?? 300);
const module = await WebAssembly.compile(fs.readFileSync(file));
let seed = 11; const rnd = () => ((seed = (seed * 1103515245 + 12345) & 0x7fffffff) / 0x7fffffff);
async function play(hz, cheat) {
  let id = 1, e; const logs = [];
  const text = (p, n) => new TextDecoder().decode(new Uint8Array(e.memory.buffer, p, n));
  const host = Object.fromEntries(WebAssembly.Module.imports(module).map((i) => [i.name, () => id++]));
  host.now = () => performance.now(); host.log = (l, p, n) => { logs.push(text(p, n)); };
  e = (await WebAssembly.instantiate(module, { host })).exports;
  const at = e.noodle_init(), f = () => new Float32Array(e.memory.buffer, at, 128);
  let now = 1, slowest = 0;
  const step = (n, trigger, aim, b = 0) => { for (let i = 0; i < n; i++) {
    const d = f(), h = Math.hypot(...aim), [x, y, z] = aim.map((v) => v / h);
    d.fill(0); d[0] = 1; d[1] = 1; d[14] = 1; d[57] = 1.6; d[62] = 1;
    // Right hand at the eye, turned so that -Z points along `aim`.
    const q = [y, -x, 0, 1 - z], l = Math.hypot(...q);
    d[96] = 1; d[103] = 1; d[105] = 1.6; d.set(q.map((v) => v / l), 107); d[111] = trigger; d[117] = b;
    e.noodle_frame((now += 1 / hz)); slowest = Math.max(slowest, new Float32Array(e.memory.buffer, e.noodle_stats(), 10)[6]);
  } };
  const count = (s) => logs.filter((l) => l.includes(s)).length;
  const button = [1.2, 1.02 - 1.6, 0.2 - 1.92];
  if (cheat) { step(5, 0, button); step(5, 1, button); step(5, 0, button); }
  for (let i = 0; i < shots; i++) {
    const a = [(rnd() - 0.5) * 1.6, -0.77, -0.3 - rnd() * 2.6];
    if (i % 25 === 24) { step(5, 0, a, 1); }
    step(4, 0, a); step(Math.round(hz * (0.2 + rnd() * 1.1)), 1, a); step(Math.round(hz * 5), 0, a);
  }
  step(3, 0, button, 1);
  const caught = count('momentum went'), hits = Number(logs.filter((l) => l.includes('hits checked')).pop()?.match(/(\d+) hits/)[1]);
  console.log(`${hz} Hz${cheat ? ', cheating' : ''}: ${shots} shots, ${count('went down')} balls potted, ${hits} hits checked, caught cheating ${caught} times, slowest physics ${slowest.toFixed(2)} ms`);
  if (!cheat) logs.filter((l) => l.includes('momentum went') || l.includes('panick')).slice(0, 5).forEach((l) => console.log('   ' + l));
  if (cheat && !count('cheating true')) console.log('   the button was missed');
  return hits > shots / 2 && (cheat ? caught > hits / 4 : caught === 0);
}
let ok = true;
for (const [hz, cheat] of [[72, false], [90, false], [120, false], [90, true]]) ok = (await play(hz, cheat)) && ok;
console.log(ok ? 'PASS' : 'FAIL'); process.exit(ok ? 0 : 1);
