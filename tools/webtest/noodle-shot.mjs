// Screenshots and interaction checks for a Noodle build.   node noodle-shot.mjs <base url> <outPrefix> [flat] [vr] [mv]
import puppeteer from 'puppeteer-core';
import fs from 'node:fs';
const [base, out, ...modes] = process.argv.slice(2);
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
async function open(query, angle) {
  const browser = await puppeteer.launch({
    executablePath: process.env.CHROME ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', headless: 'new',
    args: ['--ignore-gpu-blocklist', '--enable-unsafe-swiftshader', '--use-angle=' + angle, '--window-size=1280,720'],
    defaultViewport: { width: 1280, height: 720 },
  });
  const page = await browser.newPage();
  page.on('console', (m) => console.log(`[${m.type()}] ${m.text()}`));
  page.on('pageerror', (e) => console.log('[pageerror]', e.message));
  await page.goto(base + query, { waitUntil: 'load' });
  await page.waitForFunction(() => document.getElementById('loading').classList.contains('hidden'), { timeout: 60000 });
  await wait(1500);
  return { browser, page };
}
for (const mode of modes) {
  const { browser, page } = await open({ flat: '', vr: '?emulate', mv: '?mvtest' }[mode], mode === 'mv' ? 'swiftshader' : 'metal');
  if (mode === 'vr') {
    await page.evaluate(async () => {
      window.noodleXrDevice.stereoEnabled = true;
      await window.noodle.enterVR();
      while (window.noodle.state.curtain.dark) await new Promise((r) => setTimeout(r, 50)); // it fades in
    });
    await wait(1500);
    await page.screenshot({ path: `${out}-vr.png` });
    // Reach the red cube at world (-0.5, 0.93, -0.5); the player starts at z = 1.5.
    await page.evaluate(async () => {
      const wait = (ms) => new Promise((r) => setTimeout(r, ms));
      const r = window.noodleXrDevice.controllers.right;
      r.quaternion.set(0, 0, 0, 1);
      r.position.set(-0.5, 0.95, -2.0); await wait(400);
      r.updateButtonValue('squeeze', 1); await wait(300);
      for (let i = 0; i < 30; i++) { r.position.set(-0.5 + i * 0.015, 0.95 + i * 0.017, -2 + i * 0.01); await wait(16); }
    });
    await page.screenshot({ path: `${out}-vr-held.png` });
    await page.evaluate(async () => {
      const wait = (ms) => new Promise((r) => setTimeout(r, ms));
      const r = window.noodleXrDevice.controllers.right;
      for (let i = 0; i < 8; i++) { r.position.set(-0.05, 1.46 + i * 0.02, -1.7 - i * 0.07); await wait(16); }
      r.updateButtonValue('squeeze', 0); await wait(500);
    });
    await page.screenshot({ path: `${out}-vr-thrown.png` });
  } else if (mode === 'mv') {
    const data = await page.evaluate(() => document.getElementById('mvtest').toDataURL('image/png'));
    fs.writeFileSync(`${out}-mv.png`, Buffer.from(data.split(',')[1], 'base64'));
  } else await page.screenshot({ path: `${out}-flat.png` });
  console.log(mode, await page.evaluate(() => JSON.stringify(window.noodle.state.stats) + ' stats ' + JSON.stringify([...window.noodle.game.stats()])));
  await browser.close();
}
