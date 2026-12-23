// Bake the painted canvas textures of the three.js prototype into PNGs under games/runerings/assets/textures/.
// The prototype painted these with the 2D canvas API at startup; Forge loads the same pixels from files.
// Each painter below is the prototype's canvas code, verbatim, with its source location. Painters that call
// rand() get a seeded generator, so a bake is reproducible (the prototype re-rolled them on every load).
//
//   cd tools/webtest && node ../../games/runerings/art/bake_textures.mjs [name...]
//
// Painters live in art/painters/<area>.mjs (one file per area, so areas never edit the same file): export
// `painters` (name -> canvas code) and optionally `premultiply` (names). Then re-run for just your names.
import { createRequire } from 'module';
// puppeteer-core is installed in tools/webtest: run from there.
const puppeteer = createRequire(process.cwd() + '/')('puppeteer-core');
import fs from 'fs';
import path from 'path';
const here = path.dirname(new URL(import.meta.url).pathname);
const outDir = path.join(here, '..', 'assets', 'textures');



// Textures three.js uploaded with `premultiplyAlpha = true`: the PNG stores colour x alpha (and alpha), so the GPU
// filters premultiplied texels and the paint material's `restore_edges` divides by alpha as the prototype did.
const painters = {};
const PREMULTIPLY = new Set();
for (const f of fs.readdirSync(path.join(here, 'painters')).filter((f) => f.endsWith('.mjs')).sort()) {
  const m = await import(path.join(here, 'painters', f));
  for (const [k, v] of Object.entries(m.painters)) {
    if (painters[k]) throw new Error(`texture ${k} is painted twice`);
    painters[k] = v;
  }
  for (const k of m.premultiply ?? []) PREMULTIPLY.add(k);
}

const only = process.argv.slice(2);
const browser = await puppeteer.launch({
  executablePath: process.env.CHROME ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
  headless: 'new',
});
const page = await browser.newPage();
await page.setContent('<html><body></body></html>');
fs.mkdirSync(outDir, { recursive: true });
for (const [name, body] of Object.entries(painters)) {
  if (only.length && !only.includes(name)) continue;
  const url = await page.evaluate((body, seed, premultiply) => {
    let s = seed;
    const random = () => ((s = (s * 1664525 + 1013904223) >>> 0) / 4294967296);
    const rand = (a, b) => a + random() * (b - a);
    const c = new Function('rand', 'Math', body)(rand, Object.assign(Object.create(Math), { random }));
    if (premultiply) {
      const g = c.getContext('2d'), img = g.getImageData(0, 0, c.width, c.height), d = img.data;
      for (let i = 0; i < d.length; i += 4) for (let k = 0; k < 3; k++) d[i + k] = Math.round((d[i + k] * d[i + 3]) / 255);
      g.putImageData(img, 0, 0);
    }
    return c.toDataURL('image/png');
  }, body, [...name].reduce((h, ch) => (h * 31 + ch.charCodeAt(0)) >>> 0, 7), PREMULTIPLY.has(name));
  const file = path.join(outDir, name + '.png');
  fs.writeFileSync(file, Buffer.from(url.split(',')[1], 'base64'));
  console.log('baked', file);
}
await browser.close();
