// Do the painted looks match three.js r128's materials, without its colour management? Draws the gallery's still life
// with both and compares the pictures.
//   ./noodle build-web noodle_gallery, serve dist/noodle_gallery, then
//   node noodle-paint.mjs <url> <out prefix> [--models file.glb]     (another file in place of the gallery's models)
// Writes <out>-noodle.png, <out>-three.png and <out>-compare.png (Noodle, three.js, their difference times eight).
import puppeteer from 'puppeteer-core';
import fs from 'node:fs';
const [url, out] = process.argv.slice(2), at = process.argv.indexOf('--models'), models = at > 0 ? fs.readFileSync(process.argv[at + 1]) : null;
const browser = await puppeteer.launch({
  executablePath: process.env.CHROME ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', headless: 'new',
  args: ['--ignore-gpu-blocklist', '--use-angle=metal'], defaultViewport: { width: 1280, height: 720 },
});
async function open(address) {
  const page = await browser.newPage();
  page.on('pageerror', (e) => console.log('pageerror', e.message));
  page.on('console', (m) => { if (m.type() === 'error' && !m.text().includes('404')) console.log('error', m.text()); });
  if (models) {
    await page.setRequestInterception(true);
    page.on('request', (r) => (r.url().endsWith('.glb') ? r.respond({ body: models, contentType: 'model/gltf-binary' }) : r.continue()));
  }
  await page.goto(address, { waitUntil: 'load' });
  return page;
}

const noodle = await open(url);
await noodle.waitForFunction(() => document.getElementById('loading').classList.contains('hidden'));
await noodle.addStyleTag({ content: '#hint, #vr, #status { display: none }' });
await noodle.evaluate(async () => { window.noodle.state.knobs = [1, 0, 0, 0]; await new Promise((r) => setTimeout(r, 1000)); });
await noodle.screenshot({ path: `${out}-noodle.png` });

const three = await open(url + 'assets/models/'); // any page on the same site
await three.setContent('<style>body { margin: 0 }</style>');
for (const src of ['https://cdnjs.cloudflare.com/ajax/libs/three.js/r128/three.min.js', 'https://cdn.jsdelivr.net/npm/three@0.128.0/examples/js/loaders/GLTFLoader.js']) await three.addScriptTag({ url: src });
await three.evaluate(async (base) => {
  const T = window.THREE, sun = new T.Vector3(-27, 24, 17);
  const renderer = new T.WebGLRenderer({ antialias: true });
  renderer.setSize(1280, 720);
  document.body.appendChild(renderer.domElement);
  renderer.shadowMap.enabled = true;
  const scene = new T.Scene(), camera = new T.PerspectiveCamera(75, 1280 / 720, 0.05, 1000);
  camera.position.set(0, 1.6, 3);
  scene.fog = new T.Fog(0xb6d0e4, 9, 71);
  scene.add(new T.HemisphereLight(0xdbeaff, 0xc0a181, 0.68));
  const light = new T.DirectionalLight(0xffe6bb, 0.64);
  light.position.copy(camera.position).add(sun); light.target.position.copy(camera.position);
  light.castShadow = true; light.shadow.mapSize.set(2048, 2048); light.shadow.bias = -0.0006; light.shadow.normalBias = 0.03;
  Object.assign(light.shadow.camera, { left: -16, right: 16, top: 16, bottom: -16, near: 1, far: 70 });
  scene.add(light, light.target);

  const texture = async (name) => { const t = await new T.TextureLoader().loadAsync(base + 'assets/textures/' + name); t.anisotropy = 4; return t; };
  const lit = (o) => { o.castShadow = o.receiveShadow = true; return o; };

  // The toon look: a two-step ramp, light left in the shade, cool shade, warm light, a rim and haze.
  const ramp = new T.DataTexture(new Uint8Array([105, 105, 255, 255].flatMap((v) => [v, v, v, 255])), 4, 1, T.RGBAFormat);
  ramp.minFilter = ramp.magFilter = T.LinearFilter; ramp.needsUpdate = true;
  const toon = new T.MeshToonMaterial({ vertexColors: true, gradientMap: ramp });
  toon.onBeforeCompile = (sh) => {
    const shade = 'getShadow( directionalShadowMap[ i ], directionalLightShadow.shadowMapSize, directionalLightShadow.shadowBias, directionalLightShadow.shadowRadius, vDirectionalShadowCoord[ i ] )';
    sh.fragmentShader = sh.fragmentShader
      .replace('#include <lights_fragment_begin>', T.ShaderChunk.lights_fragment_begin.replace(shade, `mix(0.34, 1.0, ${shade})`))
      .replace('gl_FragColor = vec4( outgoingLight, diffuseColor.a );', `
        { vec3 nv = normalize(vViewPosition), nn = normalize(normal);
          float lum = dot(outgoingLight, vec3(.3,.59,.11)), base = max(dot(diffuseColor.rgb, vec3(.3,.59,.11)), .02);
          float lit = smoothstep(.6, .95, lum / base);
          outgoingLight = mix(outgoingLight * vec3(.66,.88,1.24), outgoingLight * vec3(1.04,1.,.90), lit);
          outgoingLight += .32 * pow(1. - clamp(dot(nn, nv), 0., 1.), 3.) * (.3 + .7 * lit) * vec3(1.,.95,.82);
          outgoingLight = mix(outgoingLight, vec3(.48,.77,.87), (1. - exp(-max(0., length(vViewPosition) - 12.) * .0036)) * .71); }
        gl_FragColor = vec4( outgoingLight, diffuseColor.a );`);
  };
  const file = await new T.GLTFLoader().loadAsync(base + 'assets/models/toys.glb'), found = [];
  file.scene.traverse((o) => { if (o.isMesh) found.push(o.geometry); });
  found.slice(0, 6).forEach((g, i) => {
    g.computeBoundingBox();
    const { min, max } = g.boundingBox, s = 1.5 / Math.max(max.x - min.x, max.y - min.y, max.z - min.z);
    for (const [z, aside, m] of [[-5, 0, toon], [-9, 1, new T.MeshLambertMaterial({ vertexColors: true })], [-14, 0.5, new T.MeshBasicMaterial({ vertexColors: true })]]) {
      const o = lit(new T.Mesh(g, m));
      o.position.set((i * 2 - 5 + aside) * Math.max(z / -7, 1), -min.y * s, z); o.rotation.y = 0.4; o.scale.setScalar(s);
      scene.add(o);
    }
  });
  const ground = new T.Mesh(new T.PlaneGeometry(60, 60), new T.MeshLambertMaterial({ color: 0x9db86a }));
  ground.rotation.x = -Math.PI / 2; ground.receiveShadow = true;
  scene.add(ground);

  const grass = new T.MeshBasicMaterial({ map: await texture('clump.png'), alphaTest: 0.38, side: T.DoubleSide });
  grass.onBeforeCompile = (sh) => { sh.fragmentShader = sh.fragmentShader.replace('#include <alphatest_fragment>', 'diffuseColor.rgb /= max(.38, texture2D(map, vUv).a);\n#include <alphatest_fragment>'); };
  const card = new T.PlaneGeometry(0.61, 0.38).translate(0, 0.19, 0), tufts = new T.InstancedMesh(card, grass, 40), o = new T.Object3D();
  for (let i = 0; i < 40; i++) {
    o.position.set((i % 20) * 0.45 - 4.3, 0, -2.6 - Math.floor(i / 20) * 0.5); o.rotation.y = i * 0.7; o.scale.setScalar(0.9); o.updateMatrix();
    tufts.setMatrixAt(i, o.matrix); tufts.setColorAt(i, new T.Color(0xffdc67).lerp(new T.Color(0x77aa45), i / 39));
  }
  scene.add(tufts);

  const c = document.createElement('canvas'); c.width = c.height = 64;
  const g = c.getContext('2d'), soft = g.createRadialGradient(32, 32, 0, 32, 32, 32);
  soft.addColorStop(0, 'rgba(255,255,255,1)'); soft.addColorStop(0.3, 'rgba(255,255,255,.6)'); soft.addColorStop(1, 'rgba(255,255,255,0)');
  g.fillStyle = soft; g.fillRect(0, 0, 64, 64);
  const dots = new T.BufferGeometry().setFromPoints([-1.5, 0, 1.5].map((x) => new T.Vector3(x, 1.9, -4)));
  scene.add(new T.Points(dots, new T.PointsMaterial({ map: new T.CanvasTexture(c), color: 0xff873a, size: 1.2, opacity: 0.8, transparent: true, depthWrite: false, blending: T.AdditiveBlending })));

  const dome = new T.Mesh(new T.SphereGeometry(450, 48, 32), new T.ShaderMaterial({
    side: T.BackSide, depthWrite: false, uniforms: { painting: { value: await texture('sky.jpg') } },
    vertexShader: 'varying vec3 ray; void main() { ray = position; gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.); }',
    fragmentShader: `varying vec3 ray; uniform sampler2D painting;
      void main() {
        vec3 d = normalize(ray);
        float u = 1. - abs(mod(atan(d.x, -d.z) * .318309886, 2.) - 1.), v = .283 + .91 * asin(clamp(d.y, -1., 1.));
        vec3 sky = mix(texture2D(painting, vec2(u, v)).rgb, vec3(.14,.426,.76), smoothstep(.89, 1., v));
        sky = mix(vec3(.69,.79,.82), sky, smoothstep(-.06, .14, v));
        float sun = max(dot(d, normalize(vec3(-27., 24., 17.))), 0.);
        gl_FragColor = vec4(sky + vec3(1.,.83,.55) * (.44 * pow(sun, 10.) + pow(sun, 380.)), 1.);
      }` }));
  dome.position.copy(camera.position); dome.renderOrder = -10;
  scene.add(dome);
  renderer.render(scene, camera);
}, url);
await three.screenshot({ path: `${out}-three.png` });

// The two side by side, and how far apart they are.
const data = (f) => 'data:image/png;base64,' + fs.readFileSync(f).toString('base64');
const { png, share } = await three.evaluate(async (a, b) => {
  const [x, y] = await Promise.all([a, b].map(async (src) => { const i = new Image(); i.src = src; await i.decode(); return i; }));
  const { width: w, height: h } = x, c = Object.assign(document.createElement('canvas'), { width: w, height: h * 3 }), g = c.getContext('2d');
  g.drawImage(x, 0, 0); g.drawImage(y, 0, h);
  const A = g.getImageData(0, 0, w, h), B = g.getImageData(0, h, w, h), D = g.createImageData(w, h), share = [0, 0, 0, 0];
  for (let i = 0; i < A.data.length; i += 4) {
    let most = 0;
    for (let k = 0; k < 3; k++) { const d = Math.abs(A.data[i + k] - B.data[i + k]); most = Math.max(most, d); D.data[i + k] = d * 8; }
    D.data[i + 3] = 255; share[most <= 2 ? 0 : most <= 8 ? 1 : most <= 30 ? 2 : 3]++;
  }
  g.putImageData(D, 0, h * 2);
  return { png: c.toDataURL(), share: share.map((n) => (n / (w * h)) * 100) };
}, data(`${out}-noodle.png`), data(`${out}-three.png`));
fs.writeFileSync(`${out}-compare.png`, Buffer.from(png.split(',')[1], 'base64'));
console.log(`of 255 steps, pixels differ by up to 2: ${share[0].toFixed(2)}%, up to 8: ${share[1].toFixed(2)}%, up to 30: ${share[2].toFixed(2)}%, more: ${share[3].toFixed(2)}%`);
await browser.close();
