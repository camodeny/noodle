// Plays a built game on a real Quest over USB, with nobody wearing it: opens the page in the headset's browser, enters VR,
// and puts scripted hands and a scripted head in place of the real ones. Needs `adb` and a headset in developer mode that
// has allowed this computer.
//
//   node quest.mjs <built page folder> [--query bench] [--seconds 20] [--shot out.png] [--run script.js]
//
// It prints what the page logs. `--run` is evaluated in the page once VR is on; `questHands` is there to be moved, the same
// way as the emulator's `noodleXrDevice`.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';

export const wait = (ms) => new Promise((r) => setTimeout(r, ms));
export const adb = (...args) => execFileSync('adb', args, { encoding: 'utf8', maxBuffer: 1 << 28 }).trim();
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm', '.png': 'image/png', '.jpg': 'image/jpeg', '.svg': 'image/svg+xml' };
const PORT = 8960, TOOLS = 9333;

/// Runs in the page before anything else: real session, pretend hands and head.
function standIns() {
  const thing = (x, y, z) => {
    const position = { x, y, z, set(a, b, c) { Object.assign(position, { x: a, y: b, z: c }); } };
    const quaternion = { x: 0, y: 0, z: 0, w: 1, set(a, b, c, d) { Object.assign(quaternion, { x: a, y: b, z: c, w: d }); } };
    return { position, quaternion };
  };
  const BUTTONS = { trigger: 0, squeeze: 1, thumbstick: 3, 'a-button': 4, 'x-button': 4, 'b-button': 5, 'y-button': 5, menu: 12 };
  const controller = (handedness, x) => {
    const c = thing(x, 1.3, -0.4), space = { questHand: c };
    const buttons = Array.from({ length: 13 }, () => ({ value: 0, pressed: false }));
    c.setButtonValueImmediate = (name, v) => { buttons[BUTTONS[name]] = { value: v, pressed: v > 0.5 }; };
    c.stick = (right, forward) => { c.source.gamepad.axes = [0, 0, right, -forward]; };
    c.source = { handedness, targetRaySpace: space, gripSpace: space, gamepad: { buttons, axes: [0, 0, 0, 0], hapticActuators: [] } };
    return c;
  };
  const hands = (window.questHands = { on: true, head: thing(0, 1.6, 0), controllers: { left: controller('left', -0.25), right: controller('right', 0.25) } });
  const rigid = (t) => new XRRigidTransform({ ...t.position, w: 1 }, { ...t.quaternion });
  const getPose = XRFrame.prototype.getPose, getViewerPose = XRFrame.prototype.getViewerPose;
  XRFrame.prototype.getPose = function (space, base) { return space.questHand ? { transform: rigid(space.questHand) } : getPose.call(this, space, base); };
  XRFrame.prototype.getViewerPose = function (base) {
    const pose = getViewerPose.call(this, base);
    if (!pose || !hands.on) return pose;
    const head = rigid(hands.head).matrix, back = pose.transform.inverse;
    // Each eye keeps its place in the head.
    const place = (t) => new XRRigidTransform(...split(new DOMMatrix(head).multiply(new DOMMatrix(back.matrix)).multiply(new DOMMatrix(t.matrix))));
    return { transform: rigid(hands.head), views: pose.views.map((real) => ({ real, eye: real.eye, projectionMatrix: real.projectionMatrix, transform: place(real.transform), requestViewportScale: (s) => real.requestViewportScale(s) })) };
  };
  const split = (m) => {
    // Quaternion of a pure rotation, whichever way round it is.
    const r = [[m.m11, m.m21, m.m31], [m.m12, m.m22, m.m32], [m.m13, m.m23, m.m33]];
    const s = (a, b) => (a < 0 ? 0 : Math.sqrt(a) / 2) * Math.sign(b || 1), [a, b, c] = [r[0][0], r[1][1], r[2][2]];
    const q = { w: s(1 + a + b + c, 1), x: s(1 + a - b - c, r[2][1] - r[1][2]), y: s(1 - a + b - c, r[0][2] - r[2][0]), z: s(1 - a - b + c, r[1][0] - r[0][1]) };
    return [{ x: m.m41, y: m.m42, z: m.m43, w: 1 }, q];
  };
  // Pretend hands need no hand tracking, so don't ask the headset's owner for it.
  const ask = XRSystem.prototype.requestSession;
  XRSystem.prototype.requestSession = function (mode, o = {}) { return ask.call(this, mode, { ...o, optionalFeatures: (o.optionalFeatures ?? []).filter((f) => f !== 'hand-tracking') }); };
  const sub = XRWebGLBinding.prototype.getViewSubImage, viewport = XRWebGLLayer.prototype.getViewport;
  XRWebGLBinding.prototype.getViewSubImage = function (layer, view) { return sub.call(this, layer, view.real ?? view); };
  XRWebGLLayer.prototype.getViewport = function (view) { return viewport.call(this, view.real ?? view); };
  const inputs = Object.getOwnPropertyDescriptor(XRSession.prototype, 'inputSources').get;
  Object.defineProperty(XRSession.prototype, 'inputSources', { get() { return hands.on ? [hands.controllers.left.source, hands.controllers.right.source] : inputs.call(this); } });
}

function serve(folder) {
  const server = http.createServer((q, r) => {
    const f = path.join(folder, path.normalize(decodeURIComponent(q.url.split('?')[0])).replace(/\/$/, '/index.html'));
    if (!f.startsWith(path.resolve(folder)) || !fs.existsSync(f)) return r.writeHead(404).end();
    r.writeHead(200, { 'content-type': TYPES[path.extname(f)] ?? 'application/octet-stream', 'cache-control': 'no-store' }).end(fs.readFileSync(f));
  });
  return new Promise((done) => server.listen(PORT, '127.0.0.1', () => done(server)));
}

/// Opens a built page on the headset. `eval` runs in it, `log` is what it said, `close` puts the headset back as it was.
export async function openOnQuest(folder, { query = '', show = () => {} } = {}) {
  const server = await serve(path.resolve(folder));
  if (!adb('shell', 'dumpsys', 'power').includes('mWakefulness=Awake')) {
    // It only notices being put on, so take it off first.
    adb('shell', 'am', 'broadcast', '-a', 'com.oculus.vrpowermanager.automation_disable');
    await wait(1500);
  }
  adb('shell', 'am', 'broadcast', '-a', 'com.oculus.vrpowermanager.prox_close'); // as if it were being worn
  await wait(500);
  adb('shell', 'input', 'keyevent', 'KEYCODE_WAKEUP');
  adb('reverse', `tcp:${PORT}`, `tcp:${PORT}`);
  adb('forward', `tcp:${TOOLS}`, 'localabstract:chrome_devtools_remote');
  const restore = () => {
    server.close(); server.closeAllConnections();
    // Asleep it loses its bearings, and VR won't start again until somebody moves it. QUEST_AWAKE=1 is for several runs in a row.
    const sleep = process.env.QUEST_AWAKE ? [] : [['shell', 'am', 'broadcast', '-a', 'com.oculus.vrpowermanager.automation_disable']];
    for (const undo of [...sleep, ['reverse', '--remove', `tcp:${PORT}`], ['forward', '--remove', `tcp:${TOOLS}`]]) {
      try { adb(...undo); } catch { /* unplugged, or already gone */ }
    }
  };
  try {
    const mark = `quest=${Date.now()}`, url = `http://localhost:${PORT}/?${mark}${query && '&' + query}`;
    adb('shell', `am start -a android.intent.action.VIEW -d '${url}' com.oculus.browser`);
    let tab;
    for (let i = 0; i < 60 && !tab; i++) {
      await wait(500);
      const tabs = await fetch(`http://localhost:${TOOLS}/json`).then((r) => r.json()).catch(() => []);
      tab = tabs.find((t) => t.url.includes(mark));
    }
    if (!tab) throw new Error('the page never opened in the headset');
    const socket = new WebSocket(tab.webSocketDebuggerUrl.replace(/^ws:\/\/[^/]*/, `ws://localhost:${TOOLS}`));
    await new Promise((ok, no) => { socket.onopen = ok; socket.onerror = () => no(new Error('the browser refused the connection')); });
    let id = 0;
    const waiting = new Map(), log = [];
    const note = (line) => { log.push(line); show(line); };
    socket.onmessage = ({ data }) => {
      const m = JSON.parse(data), p = m.params;
      if (m.id) { waiting.get(m.id)?.(m); waiting.delete(m.id); }
      if (m.method === 'Runtime.consoleAPICalled') note(`[${p.type}] ${p.args.map((a) => a.value ?? a.description).join(' ')}`);
      if (m.method === 'Runtime.exceptionThrown') note(`[exception] ${p.exceptionDetails.exception?.description ?? p.exceptionDetails.text}`);
    };
    socket.onclose = () => { waiting.forEach((f) => f({ error: { message: 'the page went away' } })); waiting.clear(); };
    const send = (method, params = {}) => new Promise((ok, no) => {
      waiting.set(++id, (m) => (m.error ? no(new Error(m.error.message)) : ok(m.result)));
      socket.send(JSON.stringify({ id, method, params }));
    });
    const evaluate = async (code, ...args) => {
      const expression = typeof code === 'function' ? `(${code})(${args.map((a) => JSON.stringify(a)).join(', ')})` : code;
      const r = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true, userGesture: true });
      if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
      return r.result.value;
    };
    await send('Runtime.enable');
    await send('Page.enable');
    await send('Page.addScriptToEvaluateOnNewDocument', { source: `(${standIns})()` });
    await send('Page.reload');
    await wait(1500);
    for (let i = 0; !(await evaluate(`!!window.noodle && document.getElementById('loading').classList.contains('hidden')`).catch(() => false)); i++) {
      if (i > 120) throw new Error('the game never finished loading: ' + log.slice(-3).join('\n'));
      await wait(500);
    }
    return {
      eval: evaluate, log, send,
      async enterVR() {
        // A headset that was asleep takes a while to show the page, and VR can't start before that.
        for (let i = 0; i < 40 && !(await evaluate("document.visibilityState === 'visible'")); i++) await wait(500);
        await wait(500);
        await evaluate('void noodle.enterVR()');
        for (let i = 0; i < 40; i++) { await wait(500); if (await evaluate('!!noodle.state.session && noodle.state.perf.frames > 0 && !noodle.state.curtain?.dark')) return; }
        throw new Error('VR never started: ' + log.slice(-4).join('\n'));
      },
      shot(file) { fs.writeFileSync(file, execFileSync('adb', ['exec-out', 'screencap', '-p'], { maxBuffer: 1 << 28 })); },
      async close() {
        await evaluate('noodle.state.session?.end()').catch(() => {});
        await wait(500);
        await fetch(`http://localhost:${TOOLS}/json/close/${tab.id}`).catch(() => {});
        socket.close(); restore();
      },
    };
  } catch (e) { restore(); throw e; }
}

if (import.meta.filename === process.argv[1]) {
  const args = process.argv.slice(2), opt = (n) => { const i = args.indexOf('--' + n); return i < 0 ? null : args[i + 1]; };
  const q = await openOnQuest(args[0], { query: opt('query') ?? '', show: console.log });
  try {
    await q.enterVR();
    if (opt('run')) await q.eval(`(async () => { ${fs.readFileSync(opt('run'), 'utf8')} })()`);
    await wait(Number(opt('seconds') ?? 20) * 1000);
    if (opt('shot')) q.shot(opt('shot'));
  } finally { await q.close(); }
}
