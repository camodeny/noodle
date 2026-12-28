// Stress-test driver, loaded by `?bench` on the noodle_bench game. Raises one thing at a time until the frame no longer
// fits, and reports what each amount costs. Works on the desktop, in the emulator and in a headset.
export const TESTS = [
  { id: 1, name: 'triangles (thousands)', steps: [250, 500, 1000, 2000, 4000, 8000, 16000] },
  { id: 9, name: 'triangles in the scene (thousands), drawn as seen', steps: [1000, 2000, 5000, 10000, 20000, 40000, 80000], settle: 2500 },
  { id: 2, name: 'moving objects', steps: [500, 1000, 2000, 5000, 10000, 20000, 50000] },
  { id: 3, name: 'different meshes (draw calls)', steps: [100, 250, 500, 1000, 2000, 4000] },
  { id: 4, name: 'fixed scenery pieces', steps: [1000, 5000, 20000, 50000, 100000] },
  { id: 5, name: 'awake physics boxes', steps: [100, 250, 500, 1000, 2000, 4000], settle: 2500 },
  { id: 6, name: 'particles', steps: [1000, 5000, 10000, 25000, 50000, 100000], settle: 3000 },
  { id: 7, name: 'full-screen see-through layers', steps: [5, 10, 20, 40, 80, 160] },
  { id: 8, name: 'different painted meshes, standing still', steps: [100, 250, 500, 1000, 2000, 4000] },
];
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const mid = (a) => (a.length ? [...a].sort((x, y) => x - y)[a.length >> 1] : null);
const mean = (a) => (a.length ? a.reduce((x, y) => x + y, 0) / a.length : null);

/// `limit`: give up on a test once CPU or GPU time passes this many ms.
export async function runBench(noodle, { limit = 50, only = null, show = () => {} } = {}) {
  const { state } = noodle, rows = [];
  for (const t of TESTS.filter((t) => !only || only.includes(t.id))) {
    let slow = 0;
    for (const n of t.steps) {
      state.probe = { cpu: [], gpu: [], gap: [], physics: [], particles: [], render: [] };
      state.knobs = [t.id, n, 0, 0];
      const before = state.perf.frames;
      while (state.perf.frames < before + 2) await wait(20);
      const hitch = Math.max(...state.probe.cpu);
      await wait(t.settle ?? 700);
      const p = (state.probe = { cpu: [], gpu: [], gap: [], physics: [], particles: [], render: [] });
      const t0 = performance.now();
      while (p.cpu.length < 90 && performance.now() - t0 < 4000) await wait(50);
      const s = noodle.game.stats();
      const row = { test: t.name, n, cpu: mean(p.cpu), gpu: mid(p.gpu), fps: 1000 / mean(p.gap), physics: mean(p.physics),
        particles: mean(p.particles), render: mean(p.render), build: hitch, draws: s[0], triangles: s[2], awake: s[5] };
      rows.push(row);
      const f = (v) => (v == null ? 'n/a' : v.toFixed(2));
      const line = `BENCH ${t.name} ${n}: ${f(row.fps)} fps, cpu ${f(row.cpu)} (physics ${f(row.physics)}, particles ${f(row.particles)}, render ${f(row.render)}), gpu ${f(row.gpu)}, build ${f(hitch)}, ${row.draws} draws, ${row.triangles} tris`;
      console.log(line); noodle.report(line); show(line);
      if (row.cpu > limit || row.gpu > limit) break;
      // In a headset, stop once it is well under the slowest refresh rate twice running.
      slow = state.session && row.fps < 50 ? slow + 1 : 0;
      if (slow >= 2 && !window.noodleXrDevice) break;
    }
  }
  state.probe = null; state.knobs = [0, 0, 0, 0];
  show('Stress test finished');
  noodle.report('BENCH finished');
  return rows;
}
