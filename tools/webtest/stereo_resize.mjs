// Flat -> VR (scale A) -> flat -> VR (scale B): screenshots each, for checking eye-target resize.
//   node stereo_resize.mjs <url> <outPrefix>
import puppeteer from 'puppeteer-core';
const [url, out] = process.argv.slice(2);
const browser = await puppeteer.launch({
  executablePath: process.env.CHROME ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
  headless: 'new', args: ['--ignore-gpu-blocklist', '--enable-webgl', '--use-angle=metal', '--window-size=1600,900'],
  defaultViewport: { width: 1600, height: 900 },
});
const page = await browser.newPage();
const errors = [];
page.on('pageerror', (e) => errors.push(e.message));
page.on('console', (m) => { const t = m.text(); if (m.type() === 'error' || /panic|forge:/.test(t)) errors.push(t); });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
await page.goto(url, { waitUntil: 'load', timeout: 120000 });
await page.waitForFunction(() => document.getElementById('loading')?.classList.contains('hidden'), { timeout: 240000 });
await wait(3000);
await page.screenshot({ path: `${out}-flat1.png` });
const vr = async (scale, name) => {
  await page.evaluate(async (scale) => {
    const r = document.getElementById('resolution'); r.value = scale;
    if (window.forgeXrDevice) window.forgeXrDevice.stereoEnabled = true;
    await window.forge.enterVR();
  }, scale);
  await wait(4000);
  const size = await page.evaluate(() => { const l = window.forge.state.session?.renderState.baseLayer; return l ? l.framebufferWidth + 'x' + l.framebufferHeight : 'none'; });
  await page.screenshot({ path: `${out}-${name}.png` });
  console.log(name, 'scale', scale, 'fb', size);
  // Resize while immersive: shrink every WebXR viewport to 60% (as a viewport-scale change would), then restore.
  await page.evaluate(() => {
    const proto = XRWebGLLayer.prototype, orig = proto.getViewport;
    window.__origVp = orig;
    proto.getViewport = function (v) {
      const r = orig.call(this, v);
      return { x: Math.round(r.x * 0.6), y: Math.round(r.y * 0.6), width: Math.round(r.width * 0.6), height: Math.round(r.height * 0.6) };
    };
  });
  await wait(2000);
  await page.screenshot({ path: `${out}-${name}-vp60.png` });
  await page.evaluate(() => { XRWebGLLayer.prototype.getViewport = window.__origVp; });
  await wait(2000);
  await page.screenshot({ path: `${out}-${name}-vp100.png` });
  await page.evaluate(() => window.forge.state.session.end());
  await wait(2000);
};
await vr(1, 'vr100');
await page.screenshot({ path: `${out}-flat2.png` });
await vr(0.5, 'vr50');
await page.screenshot({ path: `${out}-flat3.png` });
console.log('messages:', errors.filter((e) => !e.includes('favicon') && !e.includes('404')).slice(0, 20).join('\n'));
await browser.close();
