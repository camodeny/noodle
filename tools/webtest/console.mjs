// Print a page's console for N seconds: node console.mjs <url> [seconds]
import puppeteer from 'puppeteer-core';
const browser = await puppeteer.launch({ executablePath: '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', headless: 'new', protocolTimeout: 600000,
  args: ['--ignore-gpu-blocklist', '--enable-webgl', '--use-angle=metal'] });
const page = await browser.newPage();
page.on('console', (m) => console.log(m.type(), m.text().slice(0, 600)));
page.on('pageerror', (e) => console.log('pageerror', e.message.slice(0, 600)));
await page.goto(process.argv[2]);
await new Promise((r) => setTimeout(r, (Number(process.argv[3]) || 30) * 1000));
await browser.close();
