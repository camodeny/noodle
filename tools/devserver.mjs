#!/usr/bin/env node
// Forge web dev server: serves dist/<game>, watches sources, and pushes live updates
// to the page over Server-Sent Events so you never have to leave VR.
//
//   node tools/devserver.mjs <game> [--port 8080] [--https] [--host IP]
//
// - games/<game>/assets/**   -> copied to dist, page re-fetches just that asset (`asset` event)
// - crates/**, games/<game>/src/**, Cargo files -> wasm rebuilt into pkg/v<N>/, page hot-swaps it (`code`)
// - web/**                   -> engine runtime changed, page must reload (`page`)
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import https from 'node:https';
import { createGzip } from 'node:zlib';
import { pipeline } from 'node:stream';
import { credentials, lanAddress } from './lan-https.mjs';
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
const tls = args.includes('--https');
const live = !args.includes('--release');
const host = opt('--host') ?? (tls ? lanAddress() : '127.0.0.1');
if (!game || !fs.existsSync(path.join(ROOT, 'games', game))) {
  console.error('usage: node tools/devserver.mjs <game> [--port N] [--https] [--host IP]');
  process.exit(1);
}
const DIST = path.join(ROOT, 'dist', game);
const ASSETS = path.join(ROOT, 'games', game, 'assets');
const env = { ...process.env, PATH: `${process.env.HOME}/.cargo/bin:${process.env.PATH}` };

// Games on the from-scratch engine build to a single .wasm with no bindgen step, and have their own page runtime.
const anvil = /^anvil\b/m.test(fs.readFileSync(path.join(ROOT, 'games', game, 'Cargo.toml'), 'utf8'));
const WEB = path.join(ROOT, 'web', ...(anvil ? ['anvil'] : []));
let current = { url: anvil ? './game.wasm' : './pkg/game.js', version: 0 };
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
const server = tls ? https.createServer(credentials(ROOT, host)) : http.createServer();
server.on('request', (req, res) => {
    let pathname;
    try {
      pathname = decodeURIComponent(new URL(req.url, 'http://x').pathname);
    } catch {
      return res.writeHead(400).end();
    }
    if (live && pathname === '/__forge/xr' && req.method === 'POST') {
      if (req.headers.origin !== `https://${req.headers.host}` && req.headers.origin !== `http://${req.headers.host}`) return res.writeHead(403).end();
      let message = '';
      req.setEncoding('utf8');
      req.on('data', chunk => { if (message.length < 512) message += chunk.slice(0, 512); });
      req.on('end', () => {
        log('XR', message.slice(0,512).replace(/[^ -~]/g, ' '));
        res.writeHead(204).end();
      });
      return;
    }
    if (live && pathname === '/__forge/events') {
      res.writeHead(200, { 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-store', Connection: 'keep-alive' });
      res.write(': connected\n\n');
      clients.add(res);
      req.on('close', () => clients.delete(res));
      return;
    }
    if (live && pathname === '/__forge/dev.json') {
      res.writeHead(200, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
      return res.end(JSON.stringify(current));
    }
    let file = path.join(DIST, pathname);
    if (!file.startsWith(DIST + path.sep) || pathname.includes('\0')) return res.writeHead(403).end();
    if (pathname.endsWith('/')) file = path.join(file, 'index.html');
    fs.realpath(file, (err, resolved) => {
      if (err || !resolved.startsWith(DIST + path.sep)) return res.writeHead(404).end('not found');
      const ext = path.extname(file);
      res.setHeader('Content-Type', MIME[ext] ?? 'application/octet-stream');
      res.setHeader('Cache-Control', 'no-store');
      const streams = [fs.createReadStream(resolved)];
      // Debug wasm is large. Stream it compressed to keep headset loads quick over Wi-Fi.
      if (ext === '.wasm' && /\bgzip\b/.test(req.headers['accept-encoding'] ?? '')) {
        res.setHeader('Content-Encoding', 'gzip');
        streams.push(createGzip({ level: 1 }));
      }
      pipeline(...streams, res, () => {}); // A refresh can close a stream mid-transfer.
    });
  })
  .listen(port, host, () => {
    const url = `${tls ? 'https' : 'http'}://${host}:${port}`;
    log(`serving ${url} (${live ? 'live updates on' : 'static release'})`);
    if (tls) log(`Quest on the same Wi-Fi: open ${url} and accept the local certificate warning.`);
    else log(`Quest over USB: adb reverse tcp:${port} tcp:${port}, then open http://localhost:${port} in Quest Browser`);
  });
if (live) {
// Keep SSE connections alive through proxies/idle timers.
setInterval(() => { for (const res of clients) res.write(': ping\n\n'); }, 15000);

// ---- rebuilds -------------------------------------------------------------------
const buildAnvil = () => run('cargo', ['build', '-p', game, '--lib', '--target', 'wasm32-unknown-unknown', '--profile', 'web',
  '--target-dir', 'target/anvil', '--message-format=short'], { RUSTFLAGS: '-Ctarget-feature=+simd128,+bulk-memory' });
const run = (cmd, argv, extra = {}) =>
  new Promise((resolve) => {
    const p = spawn(cmd, argv, { cwd: ROOT, env: { ...env, ...extra } });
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
  const cargo = anvil ? await buildAnvil() : await run('cargo', [
    'build', '-p', game, '--target', 'wasm32-unknown-unknown', '--config', 'profile.dev.debug=false',
    '--message-format=short',
  ]);
  if (cargo.code !== 0) {
    const errors = cargo.out.split('\n').filter((l) => /error/.test(l)).slice(0, 12).join('\n');
    log('build failed');
    send('build-error', { message: errors || cargo.out.slice(-2000) });
  } else if (anvil) {
    const version = current.version + 1;
    fs.copyFileSync(path.join(ROOT, 'target/anvil/wasm32-unknown-unknown/web', `${game}.wasm`), path.join(DIST, `game.v${version}.wasm`));
    fs.rmSync(path.join(DIST, `game.v${version - 2}.wasm`), { force: true });
    current = { url: `./game.v${version}.wasm`, version };
    log(`built v${version} in ${((Date.now() - t0) / 1000).toFixed(1)}s -> hot-swapping ${clients.size} page(s)`);
    send('code', current);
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
for (const dir of [path.join(ROOT, 'crates', anvil ? 'anvil' : 'forge'), path.join(ROOT, 'games', game, 'src')]) {
  fs.watch(dir, { recursive: true }, (_, f) => {
    if (!ignore(f) && /\.(rs|toml|wgsl|vert|frag|glsl)$/.test(f)) codeChanged();
  });
}
fs.watch(path.join(ROOT, 'games', game, 'Cargo.toml'), () => codeChanged());
fs.watch(WEB, (_, f) => {
  if (ignore(f) || !fs.statSync(path.join(WEB, f), { throwIfNoEntry: false })?.isFile()) return;
  fs.copyFileSync(path.join(WEB, f), path.join(DIST, f));
  log(`runtime ${f} changed`);
  send('page', {});
});
}
