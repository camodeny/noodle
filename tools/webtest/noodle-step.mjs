// Steady physics timing: runs a noodle_bench .wasm flat out in Node (the same engine as Chrome), without graphics.
//   node noodle-step.mjs <a.wasm> [b.wasm ...]     several builds take turns, so they see the same conditions
import fs from 'node:fs';
async function load(file) {
  const module = await WebAssembly.compile(fs.readFileSync(file));
  let id = 1;
  const host = Object.fromEntries(WebAssembly.Module.imports(module).map((i) => [i.name, () => id++]));
  host.now = () => performance.now();
  const { exports: e } = await WebAssembly.instantiate(module, { host });
  const at = e.noodle_init();
  const block = () => new Float32Array(e.memory.buffer, at, 128);
  const f = block();
  f[0] = 1; for (const q of [8, 56, 65, 72, 97, 104]) f[q + 6] = 1;
  f[57] = 1.6; f[15] = 1; f[20] = 1; f[25] = -1; f[26] = -1; f[29] = -0.1;
  let now = 1;
  return {
    test(kind, n) { const b = block(); b[4] = kind; b[5] = n; },
    run(frames, hz) {
      let physics = 0;
      for (let i = 0; i < frames; i++) { e.noodle_frame((now += 1 / hz)); physics += new Float32Array(e.memory.buffer, e.noodle_stats(), 10)[6]; }
      return physics / frames;
    },
  };
}
const files = process.argv.slice(2), games = await Promise.all(files.map(load));
console.log('ms of physics per frame, heap of awake boxes'); console.log('   n   Hz ' + files.map((f) => f.split('/').pop().padStart(16)).join(''));
for (const n of [250, 500, 1000, 2000]) for (const hz of [72, 90, 120]) {
  games.forEach((g) => { g.test(5, 0); g.run(2, hz); g.test(5, n); g.run(2.5 * hz, hz); });
  const best = games.map(() => []);
  for (let round = 0; round < 7; round++) games.forEach((g, i) => best[i].push(g.run(20, hz)));
  const mid = best.map((b) => b.sort((x, y) => x - y)[3]);
  console.log(`${String(n).padStart(5)} ${String(hz).padStart(4)}` + mid.map((m) => m.toFixed(2).padStart(16)).join('') + (mid.length > 1 ? `   ${(mid[0] / mid.at(-1)).toFixed(2)}x` : ''));
}
