// A simulated player in the browser: opens the web build of xivsim in Chromium (WebGPU), reads its console, plays a
// small script of key presses and screenshots, and reports what the session looked like from the page.
//
//   node tools/multi/web-player.mjs --url "http://127.0.0.1:8765/web/?join=CODE&nick=WebJoe&server=ws://127.0.0.1:18787&pack=../packs/tea&seat=m1"
//        [--secs 60] [--act "t=20:down:KeyW;t=23:up:KeyW;t=25:shot:web-guest.png"] [--out captures/multi]
//        [--size 1280x720] [--headed] [--code-file path]   (write the session code the page logs: a hosting page)
//
// Actions (t = seconds after the page's first `XIVSIM_NET` line; `t0` = after the page load): down:KeyX, up:KeyX, key:KeyX,
// shot:name.png, click:x:y. The console lines starting with XIVSIM_ are echoed with a `[web]` prefix; the verdict
// line is `WEBPLAYER {json}`: welcomed, session code, nicknames, the humans' positions at the first / last trace.
// Env: none (playwright-core is in tools/multi/node_modules; the Chromium is the one Playwright installed).
import { createRequire } from 'node:module';
import path from 'node:path';
import fs from 'node:fs';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const require = createRequire(path.join(here, 'noop.js'));
const { chromium } = require('playwright-core');
const argv = process.argv.slice(2);
const opt = (k, d) => (argv.includes(`--${k}`) ? argv[argv.indexOf(`--${k}`) + 1] : d);
const url = opt('url');
const secs = Number(opt('secs', 60));
const out = path.resolve(opt('out', path.join(here, '..', '..', 'captures', 'multi')));
const [width, height] = opt('size', '1280x720').split('x').map(Number);
const acts = (opt('act', '') || '').split(';').filter(Boolean).map((s) => {
  const [t, kind, ...rest] = s.split(':');
  return { t: Number(t.replace('t=', '')), kind, arg: rest };
});
const codeFile = opt('code-file', null);
fs.mkdirSync(out, { recursive: true });

const browser = await chromium.launch({
  headless: !argv.includes('--headed'),
  channel: 'chromium',
  args: ['--enable-unsafe-webgpu', '--enable-gpu', '--ignore-gpu-blocklist', '--disable-background-timer-throttling', '--disable-renderer-backgrounding', '--disable-backgrounding-occluded-windows'],
});
const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: 1 });
const facts = { welcomed: false, code: null, role: null, nick: null, first: null, last: null, ended: null, errors: [], traces: 0, sessionEnded: null };
let t0 = null;
page.on('console', (msg) => {
  const text = msg.text();
  if (!/XIVSIM_|panicked|error/i.test(text)) return;
  console.log(`[web] ${text.slice(0, 300)}`);
  let m;
  if ((m = /XIVSIM_NET (guest|host) (.+?) (?:in )?session (\w+)/.exec(text))) {
    facts.welcomed = true;
    facts.role = m[1];
    facts.nick = m[2];
    facts.code = m[3];
    t0 ??= Date.now();
    if (codeFile && m[1] === 'host') fs.writeFileSync(codeFile, m[3]);
  }
  if ((m = /XIVSIM_NET view t=([\d.]+) paused=(\w+) host=(\w+) peers=(\d+) humans=\[(.*)\]/.exec(text))) {
    facts.traces++;
    const v = { t: Number(m[1]), peers: Number(m[4]), humans: m[5] };
    facts.first ??= v;
    facts.last = v;
  }
  if (/XIVSIM_NET session ended/.test(text)) facts.sessionEnded = text.slice(text.indexOf('session ended'));
  if (/XIVSIM_NET_ERROR|XIVSIM_GAME_ERROR/.test(text)) facts.errors.push(text.slice(0, 200));
  if (/XIVSIM_VERDICT/.test(text)) facts.ended = text.slice(text.indexOf('XIVSIM_VERDICT'), text.indexOf('XIVSIM_VERDICT') + 120);
});
page.on('pageerror', (e) => {
  console.log(`[web] pageerror ${e}`);
  facts.errors.push(String(e).slice(0, 200));
});
await page.goto(url);
const started = Date.now();
const done = new Set();
while ((Date.now() - started) / 1000 < secs) {
  await page.waitForTimeout(250);
  const since = t0 ? (Date.now() - t0) / 1000 : -1;
  for (const [i, a] of acts.entries()) {
    const due = a.t < 0 ? (Date.now() - started) / 1000 >= -a.t : since >= a.t;
    if (done.has(i) || !due) continue;
    done.add(i);
    if (a.kind === 'down') await page.keyboard.down(a.arg[0]);
    else if (a.kind === 'up') await page.keyboard.up(a.arg[0]);
    else if (a.kind === 'key') await page.keyboard.press(a.arg[0]);
    else if (a.kind === 'click') await page.mouse.click(Number(a.arg[0]), Number(a.arg[1]));
    else if (a.kind === 'shot') {
      await page.screenshot({ path: path.join(out, a.arg[0]) });
      console.log(`[web] shot ${path.join(out, a.arg[0])}`);
    }
    console.log(`[web] act t=${a.t} ${a.kind} ${a.arg.join(':')}`);
  }
  if (facts.sessionEnded && !argv.includes('--stay')) break;
}
console.log(`WEBPLAYER ${JSON.stringify(facts)}`);
await browser.close();
