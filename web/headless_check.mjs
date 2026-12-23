// Loads the web build in an automated Chromium with WebGPU, collects the console frame-time
// lines and saves a screenshot.
//
// Usage:  node headless_check.mjs <url> <screenshot.png> <seconds> [headless|headed] [width]x[height]
// Env:    PLAYWRIGHT_DIR = folder whose node_modules contains `playwright` (it is not a repo dependency).
import { createRequire } from 'node:module';
import path from 'node:path';

const require = createRequire(path.join(process.env.PLAYWRIGHT_DIR || process.cwd(), 'noop.js'));
const { chromium } = require('playwright');

const [url, shot, secsArg, modeArg, sizeArg] = process.argv.slice(2);
const target = new URL(url);
// Default captures show the sim. Explicit local and creator URLs still open their dialog.
if (!target.searchParams.has('local') && target.searchParams.get('creator') !== '1') {
  target.search += `${target.search ? '&' : '?'}local=0`;
}
const seconds = Number(secsArg || 15);
// Modes:
//   headless   full Chromium in new headless mode (channel "chromium"). The default.
//   shell      chrome-headless-shell: FAILS on Windows, it ships no dxcompiler.dll so Dawn's
//              D3D12 backend cannot create a device (see docs/tech/bevy-0.20-notes.md).
//   headed     full Chromium with a visible window.
const mode = modeArg || 'headless';
const headless = mode !== 'headed';
const [width, height] = (sizeArg || '1920x1080').split('x').map(Number);

const browser = await chromium.launch({
  headless,
  ...(mode === 'shell' ? {} : { channel: 'chromium' }),
  args: [
    '--enable-unsafe-webgpu',
    '--enable-gpu',
    '--ignore-gpu-blocklist',
    // Do not throttle rAF/timers when the window is not focused.
    '--disable-background-timer-throttling',
    '--disable-renderer-backgrounding',
    '--disable-backgrounding-occluded-windows',
    // Extra flags, e.g. XIVSIM_CHROME_ARGS="--disable-gpu-vsync --disable-frame-rate-limit"
    // to uncap requestAnimationFrame for frame-time measurements.
    ...(process.env.XIVSIM_CHROME_ARGS || '').split(' ').filter(Boolean),
  ],
});
const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: 1 });
page.on('console', (msg) => console.log(`[console.${msg.type()}] ${msg.text()}`));
page.on('pageerror', (err) => console.log(`[pageerror] ${err}`));

console.log(`XIVSIM_BROWSER ${browser.version()} headless=${headless} viewport=${width}x${height}`);
await page.goto(target.href);
const gpu = await page.evaluate(async () => {
  if (!navigator.gpu) return 'navigator.gpu undefined';
  const a = await navigator.gpu.requestAdapter();
  if (!a) return 'requestAdapter() returned null';
  return JSON.stringify(a.info || {});
});
console.log(`XIVSIM_WEBGPU ${gpu}`);
await page.waitForTimeout(seconds * 1000);
await page.screenshot({ path: shot });
console.log(`XIVSIM_SCREENSHOT ${shot}`);
await browser.close();
