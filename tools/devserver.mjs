#!/usr/bin/env node
// Forge web dev server: serves dist/<game>, watches sources, and pushes live updates
// to the page over Server-Sent Events so you never have to leave VR.
//
//   node tools/devserver.mjs <game> [--port 8080] [--host 127.0.0.1]
//
// - games/<game>/assets/**   -> copied to dist, page re-fetches just that asset (`asset` event)
// - crates/**, games/<game>/src/**, Cargo files -> wasm rebuilt into pkg/v<N>/, page hot-swaps it (`code`)
// - web/**                   -> engine runtime changed, page must reload (`page`)
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const args = process.argv.slice(2);
const game = args[0];
const opt = (name, dflt) => {
  const i = args.indexOf(name);
  return i >= 0 ? args[i + 1] : dflt;
};
const port = Number(opt('--port', 8080));
const host = opt('--host', '127.0.0.1');
if (!game || !fs.existsSync(path.join(ROOT, 'games', game))) {
  console.error('usage: node tools/devserver.mjs <game> [--port N] [--host H]');
  process.exit(1);
}
const DIST = path.join(ROOT, 'dist', game);
const ASSETS = path.join(ROOT, 'games', game, 'assets');
const env = { ...process.env, PATH: `${process.env.HOME}/.cargo/bin:${process.env.PATH}` };

let current = { url: './pkg/game.js', version: 0 };
const clients = new Set();
const send = (event, data) => {
  const msg = `event: ${event}\ndata: ${JSON.stringify(data)}\n\n`;
  for (const res of clients) res.write(msg);
};
const log = (...a) => console.log(`[forge dev ${new Date().toLocaleTimeString()}]`, ...a);

// ---- static server ------------------------------------------------------------
const MIME = {
  '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.mjs': 'text/javascript',
  '.wasm': 'application/wasm', '.json': 'application/json', '.ron': 'text/plain; charset=utf-8',
  '.png': 'image/png', '.jpg': 'image/jpeg', '.jpeg': 'image/jpeg', '.ktx2': 'image/ktx2',
  '.glb': 'model/gltf-binary', '.gltf': 'model/gltf+json', '.bin': 'application/octet-stream',
  '.ogg': 'audio/ogg', '.wav': 'audio/wav', '.mp3': 'audio/mpeg', '.css': 'text/css', '.svg': 'image/svg+xml',
};
http
  .createServer((req, res) => {
    const url = new URL(req.url, 'http://x');
    if (url.pathname === '/__forge/events') {
      res.writeHead(200, { 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-store', Connection: 'keep-alive' });
      res.write(': connected\n\n');
      clients.add(res);
      req.on('close', () => clients.delete(res));
      return;
    }
    if (url.pathname === '/__forge/dev.json') {
      res.writeHead(200, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
      return res.end(JSON.stringify(current));
    }
    let file = path.join(DIST, decodeURIComponent(url.pathname));
    if (!file.startsWith(DIST)) return res.writeHead(403).end();
    if (fs.existsSync(file) && fs.statSync(file).isDirectory()) file = path.join(file, 'index.html');
    fs.readFile(file, (err, buf) => {
      if (err) return res.writeHead(404).end('not found');
      res.writeHead(200, {
        'Content-Type': MIME[path.extname(file)] ?? 'application/octet-stream',
        'Cache-Control': 'no-store',
      });
      res.end(buf);
    });
  })
  .listen(port, host, () => {
    log(`serving http://${host === '0.0.0.0' ? 'localhost' : host}:${port}  (live updates on; add ?emulate to fake a Quest 3)`);
    log(`Quest over USB: adb reverse tcp:${port} tcp:${port}, then open http://localhost:${port} in Quest Browser`);
  });
// Keep SSE connections alive through proxies/idle timers.
setInterval(() => { for (const res of clients) res.write(': ping\n\n'); }, 15000);

// ---- rebuilds -------------------------------------------------------------------
const run = (cmd, argv) =>
  new Promise((resolve) => {
    const p = spawn(cmd, argv, { cwd: ROOT, env });
    let out = '';
    p.stdout.on('data', (d) => (out += d));
    p.stderr.on('data', (d) => { out += d; process.stderr.write(d); });
    p.on('close', (code) => resolve({ code, out }));
  });

let building = false;
let again = false;
async function rebuild() {
  if (building) return void (again = true);
  building = true;
  send('building', {});
  const t0 = Date.now();
  log('rebuilding wasm…');
  const cargo = await run('cargo', [
    'build', '-p', game, '--target', 'wasm32-unknown-unknown', '--config', 'profile.dev.debug=false',
    '--message-format=short',
  ]);
  if (cargo.code !== 0) {
    const errors = cargo.out.split('\n').filter((l) => /error/.test(l)).slice(0, 12).join('\n');
    log('build failed');
    send('build-error', { message: errors || cargo.out.slice(-2000) });
  } else {
    const version = current.version + 1;
    const outDir = path.join(DIST, 'pkg', `v${version}`);
    const bindgen = await run('wasm-bindgen', [
      '--target', 'web', '--no-typescript', '--out-dir', outDir, '--out-name', 'game',
      path.join(ROOT, 'target', 'wasm32-unknown-unknown', 'debug', `${game}.wasm`),
    ]);
    if (bindgen.code !== 0) {
      send('build-error', { message: bindgen.out.slice(-2000) });
    } else {
      current = { url: `./pkg/v${version}/game.js`, version };
      // Keep only the last two versions on disk.
      const stale = path.join(DIST, 'pkg', `v${version - 2}`);
      fs.rmSync(stale, { recursive: true, force: true });
      log(`built v${version} in ${((Date.now() - t0) / 1000).toFixed(1)}s -> hot-swapping ${clients.size} page(s)`);
      send('code', current);
    }
  }
  building = false;
  if (again) {
    again = false;
    rebuild();
  }
}

// ---- watchers -------------------------------------------------------------------
const debounce = (fn, ms) => {
  let t;
  return (...a) => { clearTimeout(t); t = setTimeout(() => fn(...a), ms); };
};
const pendingAssets = new Set();
const flushAssets = debounce(() => {
  for (const rel of pendingAssets) {
    const src = path.join(ASSETS, rel);
    const dst = path.join(DIST, 'assets', rel);
    if (!fs.existsSync(src) || fs.statSync(src).isDirectory()) continue;
    fs.mkdirSync(path.dirname(dst), { recursive: true });
    fs.copyFileSync(src, dst);
    log(`asset ${rel}`);
    send('asset', { path: rel.split(path.sep).join('/') });
  }
  pendingAssets.clear();
}, 120);
const ignore = (f) => !f || /(^|[\\/])\.|~$|\.swp$|\.tmp$/.test(f);

if (fs.existsSync(ASSETS)) {
  fs.watch(ASSETS, { recursive: true }, (_, f) => {
    if (ignore(f)) return;
    pendingAssets.add(f);
    flushAssets();
  });
}
const codeChanged = debounce(rebuild, 250);
for (const dir of [path.join(ROOT, 'crates'), path.join(ROOT, 'games', game, 'src')]) {
  fs.watch(dir, { recursive: true }, (_, f) => {
    if (!ignore(f) && /\.(rs|toml|wgsl)$/.test(f)) codeChanged();
  });
}
fs.watch(path.join(ROOT, 'games', game, 'Cargo.toml'), () => codeChanged());
fs.watch(path.join(ROOT, 'web'), (_, f) => {
  if (ignore(f)) return;
  fs.copyFileSync(path.join(ROOT, 'web', f), path.join(DIST, f));
  log(`runtime ${f} changed`);
  send('page', {});
});
