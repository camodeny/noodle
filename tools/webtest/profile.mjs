// Function-level CPU profile of a Forge web build in VR, in headless Chrome with an emulated Quest.
//   node profile.mjs <url> [--throttle N] [--seconds S] [--interval US] [--size WxH] [--save out.cpuprofile] [--top N]
//   node profile.mjs --load out.cpuprofile [--top N] [--per-phase N] [--incl] [--grep REGEX]
// e.g. ./forge build-web runerings --fast   then
//      node profile.mjs "http://localhost:8765/?emulate&stereo&pkg=fast" --seconds 6 --save /tmp/p.cpuprofile
// Enters VR the same way as bench.mjs, records through the DevTools Profiler domain, and prints per-frame time
// (ms/frame) by engine phase, by Bevy system, by crate, and by function (self and inclusive).
//
// Build with readable names (`--fast` does this): a profile that keeps the wasm name section (strip = "debuginfo")
// and RUSTFLAGS="-Csymbol-mangling-version=v0", so generic arguments survive demangling and each system's run
// function carries the system's own path (FunctionSystem<.., my_game::my_system>). Caveats: the linker folds identical
// functions, so a trivial system can be reported under its twin's name; and commands a system
// queues are applied later, at a sync point, and are counted there.
// Open the saved .cpuprofile in Chrome DevTools (Performance > Load profile) for a flame chart.
import fs from 'node:fs';
import puppeteer from 'puppeteer-core';

const args = process.argv.slice(2);
const opt = (name, dflt) => { const i = args.indexOf(name); return i >= 0 ? args[i + 1] : dflt; };
const topN = Number(opt('--top', 40));

let profile, frames, meta = '';
if (opt('--load')) {
  const saved = JSON.parse(fs.readFileSync(opt('--load'), 'utf8'));
  profile = saved.profile ?? saved;
  frames = Number(opt('--frames', saved.frames ?? 1));
  meta = saved.meta ?? '';
} else {
  const url = args[0];
  const throttle = Number(opt('--throttle', 1));
  const seconds = Number(opt('--seconds', 6));
  const interval = Number(opt('--interval', 100));
  const [w, h] = opt('--size', '3360x1760').split('x').map(Number);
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
  await page.goto(url, { waitUntil: 'load', timeout: 120000 });
  await page.waitForFunction(() => document.getElementById('loading')?.classList.contains('hidden'), { timeout: 240000 });
  const entered = await page.evaluate(async () => {
    if (window.forgeXrDevice) window.forgeXrDevice.stereoEnabled = true;
    await window.forge.enterVR();
    return !!window.forge.state.session;
  });
  if (!entered) { console.error('could not enter VR', errors); await browser.close(); process.exit(1); }
  await new Promise((r) => setTimeout(r, 4000));
  if (throttle > 1) await page.emulateCPUThrottling(throttle);
  await new Promise((r) => setTimeout(r, 1500));
  const cdp = await page.createCDPSession();
  await cdp.send('Profiler.enable');
  await cdp.send('Profiler.setSamplingInterval', { interval });
  const f0 = await page.evaluate(() => [window.forge.state.perf.frames, window.forge.state.perf.engineMs]);
  await cdp.send('Profiler.start');
  await new Promise((r) => setTimeout(r, seconds * 1000));
  ({ profile } = await cdp.send('Profiler.stop'));
  const f1 = await page.evaluate(() => [window.forge.state.perf.frames, window.forge.state.perf.engineMs]);
  frames = f1[0] - f0[0];
  meta = `${url} x${throttle} ${seconds}s interval ${interval}us: ${frames} frames, engine timer ${((f1[1] - f0[1]) / frames).toFixed(2)} ms/frame (profiler on)`;
  if (opt('--save')) fs.writeFileSync(opt('--save'), JSON.stringify({ profile, frames, meta }));
  if (errors.length) console.log('errors:', errors.slice(0, 5).join(' | '));
  await browser.close();
}

// ---- analysis ----
const nodes = new Map(profile.nodes.map((n) => [n.id, n]));
const parent = new Map();
for (const n of profile.nodes) for (const c of n.children ?? []) parent.set(c, n.id);
// Strip v0 crate disambiguators ([0123abcd]) and legacy hashes so instances of one function merge.
const clean = (s) => s.replace(/\[[0-9a-f]{4,16}\]/g, '').replace(/::h[0-9a-f]{16}$/, '');
const nameOf = (n) => clean(n.callFrame.functionName) || (n.callFrame.url ? `(anon ${n.callFrame.url.split('/').pop()}:${n.callFrame.lineNumber})` : '(root)');
const isWasm = (n) => /^wasm:|\.wasm$/.test(n.callFrame.url);
const crateOf = (n) => {
  const s = nameOf(n);
  if (!isWasm(n)) {
    if (s.startsWith('(')) return s;
    const file = n.callFrame.url.split('/').pop();
    return file ? `js ${file}` : 'browser native (WebGL etc.)';
  }
  const m = s.replace(/^([<&*\s]|dyn |mut |const )+/, '').match(/^([A-Za-z_][A-Za-z0-9_]*)/);
  return m ? m[1] : '(wasm ?)';
};
// Split "A<B, C<D>>" generic args at top level, starting just after the opening '<'.
const genericArgs = (s, start) => {
  const out = []; let depth = 0, cur = '';
  for (let i = start; i < s.length; i++) {
    const c = s[i];
    if (c === '-' && s[i + 1] === '>') { cur += '->'; i++; continue; }
    if (c === '<' || c === '(' || c === '[') depth++;
    if (c === '>' || c === ')' || c === ']') { if (depth === 0) { out.push(cur.trim()); return out; } depth--; }
    if (c === ',' && depth === 0) { out.push(cur.trim()); cur = ''; continue; }
    cur += c;
  }
  return out;
};
// A system's path from its FunctionSystem<Marker, In, Out, F> / ExclusiveFunctionSystem<Marker, Out, F> frame.
const systemOf = (s) => {
  for (const kind of ['ExclusiveFunctionSystem<', 'FunctionSystem<']) {
    const i = s.indexOf(kind);
    if (i >= 0) { const a = genericArgs(s, i + kind.length); if (a.length) return a[a.length - 1]; }
  }
  return null;
};
// Engine phases: the first rule with a marker anywhere on the stack. Priority, not innermost-first: the linker folds
// identical functions, so e.g. FixedMain's schedule loop shows up under Main::run_main's name.
const phases = [
  ['main: fixed steps', /bevy_time::fixed::run_fixed_main_schedule/],
  ['extract', /bevy_render::extract_plugin::extract\b|ExtractPlugin as bevy_app::plugin::Plugin>::build::\{closure/],
  ['render: present', /ExtractedWindow>::present/],
  ['render: graph (RenderGraph schedule)', /bevy_render::renderer::render_system/],
  ['render: render-world systems', /bevy_render::run_render_schedule/],
  ['main: other schedules', /bevy_app::main_schedule::Main>::run_main/],
  ['engine: other (SubApps::update)', /<bevy_app::sub_app::SubApps>::update/],
  ['forge_frame outside App::update', /^forge::web::forge_frame$/],
];
const ignoreSystems = /^(bevy_render::run_render_schedule|bevy_render::renderer::render_system|<bevy_app::main_schedule::Main>::run_main|bevy_time::fixed::run_fixed_main_schedule)$/;
const ts = profile.timeDeltas;
const sampleTime = new Map();
for (let i = 0; i < profile.samples.length; i++) {
  const dt = i + 1 < ts.length ? ts[i + 1] : 0;
  sampleTime.set(profile.samples[i], (sampleTime.get(profile.samples[i]) ?? 0) + dt);
}
const add = (m, k, v) => m.set(k, (m.get(k) ?? 0) + v);
const self = new Map(), incl = new Map(), crateSelf = new Map(), phase = new Map(), account = new Map(), grepHits = new Map();
const grep = opt('--grep') ? new RegExp(opt('--grep')) : null;
let total = 0;
for (const [id, us] of sampleTime) {
  if (!us) continue;
  total += us;
  const st = []; for (let c = id; c != null; c = parent.get(c)) st.push(nodes.get(c));
  const names = st.map(nameOf), leaf = st[0];
  add(self, names[0], us);
  const leafCrate = crateOf(leaf);
  add(crateSelf, leafCrate, us);
  const seen = new Set();
  for (const k of names) if (!seen.has(k)) { seen.add(k); add(incl, k, us); }
  let ph = null;
  for (const [p, re] of phases) if (names.some((nm) => re.test(nm))) { ph = p; break; }
  if (!ph) ph = names[0].startsWith('(') ? names[0] : `outside the engine: ${leafCrate}`;
  add(phase, ph, us);
  // engine account: phase > innermost system > where the leaf time is spent
  let system = null;
  for (const nm of names) { const s = systemOf(nm); if (s && !ignoreSystems.test(s)) { system = s; break; } }
  const bucket = /^(wgpu|wgpu_core|wgpu_hal|glow|web_sys|js_sys|wasm_bindgen)$/.test(leafCrate) || leafCrate.startsWith('js game.js') || leafCrate === 'browser native (WebGL etc.)' ? 'wgpu/GL' : 'cpu';
  if (!ph.startsWith('(') && !ph.startsWith('outside')) add(account, `${ph}\t${system ?? '(no system: schedule/executor/glue)'}\t${bucket}`, us);
  if (grep) for (const nm of new Set(names)) if (grep.test(nm)) add(grepHits, nm, us);
}
const ms = (us) => us / 1000 / frames;
const fmt = (us) => ms(us).toFixed(3).padStart(7);
const short = (s, n = 160) => (s.length > n ? s.slice(0, n - 1) + '…' : s);
const table = (title, m, n = topN) => {
  console.log(`\n== ${title} (ms/frame)`);
  for (const [k, v] of [...m].sort((a, b) => b[1] - a[1]).slice(0, n)) console.log(`${fmt(v)}  ${short(k)}`);
};
console.log(meta);
console.log(`sampled ${(total / 1000).toFixed(0)} ms of main-thread time over ${frames} frames = ${fmt(total)} ms/frame`);
table('engine phase (by marker frames on the stack; fixed steps are inside main)', phase, 30);
// per phase: systems, with how much of each is wgpu/GL
const byPhase = new Map();
for (const [k, v] of account) {
  const [ph, sys, bucket] = k.split('\t');
  if (!byPhase.has(ph)) byPhase.set(ph, new Map());
  const m = byPhase.get(ph); const e = m.get(sys) ?? { cpu: 0, gl: 0 }; e[bucket === 'cpu' ? 'cpu' : 'gl'] += v; m.set(sys, e);
}
const perPhase = Number(opt('--per-phase', 25));
for (const [ph, m] of [...byPhase].sort((a, b) => phase.get(b[0]) - phase.get(a[0]))) {
  console.log(`\n== ${ph}: ${fmt(phase.get(ph))} ms/frame, by system (total | of which wgpu/GL leaf time)`);
  for (const [sys, e] of [...m].sort((a, b) => b[1].cpu + b[1].gl - a[1].cpu - a[1].gl).slice(0, perPhase))
    console.log(`${fmt(e.cpu + e.gl)} | ${fmt(e.gl)}  ${short(sys, 140)}`);
  const rest = [...m].sort((a, b) => b[1].cpu + b[1].gl - a[1].cpu - a[1].gl).slice(perPhase);
  if (rest.length) console.log(`${fmt(rest.reduce((t, [, e]) => t + e.cpu + e.gl, 0))}           (${rest.length} more systems; ${m.size} systems seen in this phase)`);
}
table('self time by crate (leaf frame)', crateSelf, 30);
table('self time by function', self, topN);
if (args.includes('--incl')) table('inclusive time by function', incl, topN);
if (grep) table(`inclusive time of frames matching ${grep}`, grepHits, topN);
