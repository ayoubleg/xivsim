// Browser (WebGPU) captures for the backend parity check. Input: a JSON file with an array of jobs
// { "query": "<page query string without '?'>", "out": "<png path>", "log": "<console log path>", "w": W, "h": H }.
// Each job opens BASE?query, waits for XIVSIM_FROZEN (the viewer's --freeze-at), lets a few frames render, saves a
// screenshot and every console line. Playwright is not a dependency of the repository: PLAYWRIGHT_DIR names a folder
// whose node_modules holds it.
import { createRequire } from 'node:module';
import path from 'node:path';
import fs from 'node:fs';
const require = createRequire(path.join(process.env.PLAYWRIGHT_DIR || process.cwd(), 'noop.js'));
const { chromium } = require('playwright');

const jobs = JSON.parse(fs.readFileSync(process.argv[2], 'utf8'));
const BASE = process.env.BASE || 'http://127.0.0.1:8766/captures/phase0/fix/web/index.html';
const browser = await chromium.launch({
  headless: true,
  channel: 'chromium',
  args: ['--enable-unsafe-webgpu', '--enable-gpu', '--ignore-gpu-blocklist', '--disable-background-timer-throttling', '--disable-renderer-backgrounding'],
});
let failed = 0;
for (const j of jobs) {
  const page = await browser.newPage({ viewport: { width: j.w, height: j.h }, deviceScaleFactor: 1 });
  const lines = [];
  let frozen = false;
  page.on('console', (m) => {
    const t = m.text();
    lines.push(t);
    if (t.includes('XIVSIM_FROZEN')) frozen = true;
  });
  await page.goto(`${BASE}?${j.query}`);
  for (let i = 0; i < 300 && !frozen; i++) await page.waitForTimeout(100);
  await page.waitForTimeout(800);
  await page.screenshot({ path: j.out });
  fs.writeFileSync(j.log, lines.join('\n'));
  if (!frozen) failed++;
  console.log(frozen ? 'ok' : 'NOT FROZEN', j.out);
  await page.close();
}
await browser.close();
process.exit(failed ? 1 : 0);
