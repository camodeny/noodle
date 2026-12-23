// Inventory + screenshots of the three.js version of Rune Rings in the same emulated Quest as bench.mjs.
//   node three-inv.mjs <url> [--pose x,y,z,yawDeg,pitchDeg] [--shot file.png] [--dump file.json] [--gl] [--hide re]
// --pose moves the emulated headset (the player rig stays at the origin, so this is the world pose of the eyes).
// Yaw is about +Y (0 = looking down -Z, 90 = looking down -X), pitch is up/down.
// --dump walks `scene` and writes every drawable with the script lines that added it (Object3D.add is patched),
// its triangles, instance count, material and shadow flags; plus renderer.info for one VR frame.
// --hide <regex> hides drawables whose creation site matches (to see what an area contributes).
import puppeteer from 'puppeteer-core';
import fs from 'fs';
const args = process.argv.slice(2), url = args[0];
const opt = (n, d) => { const i = args.indexOf(n); return i >= 0 ? args[i + 1] : d; };
const iwer = await (await fetch('https://cdn.jsdelivr.net/npm/iwer@2.8.0/build/iwer.min.js')).text();
const browser = await puppeteer.launch({
  executablePath: '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', headless: 'new',
  args: ['--ignore-gpu-blocklist', '--enable-webgl', '--window-size=3360,1760', '--use-angle=metal', '--autoplay-policy=no-user-gesture-required'],
  defaultViewport: { width: 3360, height: 1760 },
});
const page = await browser.newPage();
const errors = [];
page.on('pageerror', (e) => errors.push(e.message));
await page.evaluateOnNewDocument(iwer + `;
  const dev = new IWER.XRDevice(IWER.metaQuest3); dev.installRuntime({ forceInstall: true }); dev.stereoEnabled = true; window.__dev = dev;
  window.__frames = 0;
  const raf = XRSession.prototype.requestAnimationFrame;
  XRSession.prototype.requestAnimationFrame = function (cb) { return raf.call(this, (t, f) => { cb(t, f); window.__frames++; }); };
  const poll = setInterval(() => {
    if (!window.THREE || !THREE.Object3D || !THREE.Mesh) return;
    clearInterval(poll);
    const add = THREE.Object3D.prototype.add;
    THREE.Object3D.prototype.add = function (...objs) {
      const st = new Error().stack.split('\\n').map((l) => l.match(/js\\/(\\w+)\\.js[^:]*:(\\d+)/)).filter(Boolean).slice(0, 3).map((m) => m[1] + ':' + m[2]);
      for (const o of objs) if (o && !o.userData.__site) o.userData.__site = st.join(' < ');
      return add.apply(this, objs);
    };
  }, 1);` + (args.includes('--gl') ? `
  const counts = (window.__gl = { calls: 0, by: {} });
  const proto = WebGL2RenderingContext.prototype;
  for (const name of Object.getOwnPropertyNames(proto)) {
    const d = Object.getOwnPropertyDescriptor(proto, name);
    if (typeof d.value !== 'function') continue;
    const fn = d.value;
    proto[name] = function (...a) { counts.calls++; counts.by[name] = (counts.by[name] ?? 0) + 1; return fn.apply(this, a); };
  }` : ''));
await page.goto(url, { waitUntil: 'load', timeout: 120000 });
await page.waitForFunction(() => { const b = document.getElementById('vr'); return b && !b.disabled && !b.hidden; }, { timeout: 120000 });
await page.evaluate(() => document.getElementById('vr').click());
await page.waitForFunction(() => window.__frames > 30, { timeout: 60000 });
// --rig x,z moves the player group there first (the prototype's sun and shadow box follow `player.position`, so
// without it everything farther than 24 m from the spawn is unshadowed); --pose stays a world pose.
const [rx, rz] = (opt('--rig') ?? '0,0').split(',').map(Number);
if (opt('--rig')) await page.evaluate((rx, rz) => { player.position.set(rx, surfaceHeight(rx, rz), rz); }, rx, rz);
if (opt('--pose')) {
  const [x, y, z, yaw = 0, pitch = 0] = opt('--pose').split(',').map(Number);
  await page.evaluate((x, y, z, yaw, pitch) => {
    const q = new THREE.Quaternion().setFromEuler(new THREE.Euler((pitch * Math.PI) / 180, (yaw * Math.PI) / 180, 0, 'YXZ'));
    window.__dev.position.set(x, y, z);
    window.__dev.quaternion.set(q.x, q.y, q.z, q.w);
  }, x - rx, y, z - rz, yaw, pitch);
}
if (opt('--hide')) await page.evaluate((re) => { const r = new RegExp(re); scene.traverse((o) => { if (o.userData.__site && r.test(o.userData.__site)) o.visible = false; }); }, opt('--hide'));
await new Promise((r) => setTimeout(r, 4000));
const info = await page.evaluate(async () => {
  if (window.__gl) { window.__gl.calls = 0; window.__gl.by = {}; }
  const f0 = window.__frames;
  await new Promise((r) => setTimeout(r, 2000));
  const frames = window.__frames - f0, by = window.__gl?.by ?? {}, per = (n) => (by[n] ?? 0) / frames;
  return { tris: renderer.info.render.triangles, calls: renderer.info.render.calls, geometries: renderer.info.memory.geometries, textures: renderer.info.memory.textures,
    programs: renderer.info.programs?.length, glCalls: window.__gl ? window.__gl.calls / frames : null,
    glDraws: per('drawElementsInstanced') + per('drawArraysInstanced') + per('drawElements') + per('drawArrays') };
});
console.log('renderer.info (last render call = one eye or shadow?):', JSON.stringify(info));
if (opt('--eval')) console.log('eval:', JSON.stringify(await page.evaluate(opt('--eval'))));
if (opt('--dump')) {
  const list = await page.evaluate(() => {
    const out = [];
    const v = new THREE.Vector3();
    scene.updateMatrixWorld(true);
    scene.traverse((o) => {
      if (!(o.isMesh || o.isPoints || o.isLine || o.isSprite)) return;
      let site = o.userData.__site, p = o;
      while (!site && p.parent) { p = p.parent; site = p.userData.__site && '(parent) ' + p.userData.__site; }
      let vis = o.visible; for (let q = o.parent; q; q = q.parent) vis = vis && q.visible;
      const g = o.geometry;
      const idx = g?.index ? g.index.count : g?.attributes?.position?.count ?? 0;
      const per = o.isMesh ? idx / 3 : idx;
      const inst = o.isInstancedMesh ? o.count : 1;
      const m = Array.isArray(o.material) ? o.material[0] : o.material;
      if (!g.boundingSphere) g.computeBoundingSphere();
      v.copy(g.boundingSphere.center).applyMatrix4(o.matrixWorld);
      out.push({ site, type: o.isInstancedMesh ? 'InstancedMesh' : o.type, name: o.name, vis, per: Math.round(per), inst, tris: Math.round(per * inst),
        mat: m?.type, map: !!m?.map, vc: !!m?.vertexColors, transp: !!m?.transparent, alphaTest: m?.alphaTest || 0, blend: m?.blending, side: m?.side,
        custom: !!(m?.onBeforeCompile && m.onBeforeCompile.toString().length > 30) || m?.type === 'ShaderMaterial', rim: m?.userData?.rim,
        cast: o.castShadow, recv: o.receiveShadow, culled: o.frustumCulled, order: o.renderOrder,
        at: [v.x, v.y, v.z].map((n) => +n.toFixed(1)), r: +(g.boundingSphere.radius * o.matrixWorld.getMaxScaleOnAxis()).toFixed(1),
        attrs: Object.keys(g.attributes).join(',') });
    });
    return out;
  });
  fs.writeFileSync(opt('--dump'), JSON.stringify(list, null, 1));
  console.log('dumped', list.length, 'drawables');
}
if (opt('--shot')) await page.screenshot({ path: opt('--shot') });
if (errors.length) console.log('  errors:', errors.slice(0, 4).join(' | '));
await browser.close();
