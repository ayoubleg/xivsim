// Drives the playable fight of the web build in Chromium (WebGPU): opens the page, prints the console, takes a page
// screenshot each time the app logs `XIVSIM_SHOT <name>` (the wasm build cannot write files: the `--shot t:<name>`
// options become this console line at phase time t), and stops once the app logs `XIVSIM_SUMMARY` (or after the
// timeout). Add &journal=1&exit-on-end=1 to a solo run for a journal.jsonl comparable with the native --journal.
//
// Usage:  node game_check.mjs <url> <out dir> [timeout s] [width]x[height] [headless|headed]
// Env:    PLAYWRIGHT_DIR = folder whose node_modules contains `playwright` (not a repo dependency).
// Example (server rooted at the repository, see docs/tech/app-game.md):
//   node web/game_check.mjs "http://127.0.0.1:8765/web/?phase=1&mech=protean_1&seat=r1&seed=0&shot=69.1:p1_069.png&shot-end=p1_end.png&exit-on-end=1" captures/app/web 120
import { createRequire } from 'node:module';
import path from 'node:path';
import fs from 'node:fs';

const require = createRequire(path.join(process.env.PLAYWRIGHT_DIR || process.cwd(), 'noop.js'));
const { chromium } = require('playwright');

const [url, outDir, secsArg, sizeArg, modeArg] = process.argv.slice(2);
const target = new URL(url);
// Automated fights skip the first-run picker unless the URL explicitly selects a local flow.
if (!target.searchParams.has('local') && target.searchParams.get('creator') !== '1') {
  target.search += `${target.search ? '&' : '?'}local=0`;
}
const timeout = Number(secsArg || 120) * 1000;
const [width, height] = (sizeArg || '1600x900').split('x').map(Number);
const headless = (modeArg || 'headless') !== 'headed';
fs.mkdirSync(outDir, { recursive: true });

const browser = await chromium.launch({
  headless,
  channel: 'chromium', // the full Chromium: chrome-headless-shell has no dxcompiler.dll on Windows (bevy-0.20-notes.md)
  args: [
    '--enable-unsafe-webgpu',
    '--enable-gpu',
    '--ignore-gpu-blocklist',
    '--disable-background-timer-throttling',
    '--disable-renderer-backgrounding',
    '--disable-backgrounding-occluded-windows',
    ...(process.env.XIVSIM_CHROME_ARGS || '').split(' ').filter(Boolean),
  ],
});
const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: 1 });
let done;
const finished = new Promise((r) => (done = r));
const shots = [];
page.on('console', async (msg) => {
  const text = msg.text();
  console.log(`[console.${msg.type()}] ${text}`);
  const m = text.match(/XIVSIM_SHOT (\S+)/);
  if (m) {
    const file = path.join(outDir, path.basename(m[1]));
    shots.push(page.screenshot({ path: file }).then(() => console.log(`XIVSIM_PAGE_SHOT ${file}`)));
  }
  if (text.includes('XIVSIM_SUMMARY')) done();
});
page.on('pageerror', (err) => console.log(`[pageerror] ${err}`));
console.log(`XIVSIM_BROWSER ${browser.version()} headless=${headless} viewport=${width}x${height}`);
await page.goto(target.href);
const timer = setTimeout(() => { console.log('XIVSIM_TIMEOUT'); done(); }, timeout);
await finished;
clearTimeout(timer);
await Promise.all(shots);
if (target.searchParams.get('journal') === '1') {
  const journal = await page.evaluate(() => window.xivsimJournal);
  if (typeof journal === 'string' && journal.length) {
    fs.writeFileSync(path.join(outDir, 'journal.jsonl'), journal);
  } else {
    console.error('XIVSIM_JOURNAL no completed solo run');
    process.exitCode = 1;
  }
}
await browser.close();
