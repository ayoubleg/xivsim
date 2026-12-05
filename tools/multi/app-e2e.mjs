// Players on the real clients through the relay: the native app (xivsim.exe, a real window) and the web build in
// Chromium (WebGPU, driven by tools/multi/web-player.mjs). Both directions:
//   exe-host-web-guest  the exe hosts; the browser joins by the code, takes a seat (?seat=m1), holds W; the host
//                       must see that seat move (its trace `XIVSIM_NET view ... humans=[...]`)
//   web-host-exe-guest  the browser hosts; the exe joins by the code with --seat m1 --auto-run; the page must see
//                       the seat move
//
//   node tools/multi/app-e2e.mjs [exe-host-web-guest|web-host-exe-guest|both] [--relay native|cloudflare]
// Needs: target-net\debug\xivsim.exe (cargo build -p xivsim-app --target-dir target-net), web\pkg built
// (tools\build-web.ps1), python (tools/serve-web.py), packs/tea with its game files, the relay binary or wrangler.
import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '..', '..');
const argv = process.argv.slice(2);
const which = argv.find((a) => !a.startsWith('--')) || 'both';
const opt = (k, d) => (argv.includes(`--${k}`) ? argv[argv.indexOf(`--${k}`) + 1] : d);
const relayKind = opt('relay', 'native');
const RELAY = relayKind === 'cloudflare' ? 18788 : 18787;
const WEB = 18765;
const logs = path.join(root, 'captures', 'multi', 'logs');
const shots = path.join(root, 'captures', 'multi');
fs.mkdirSync(logs, { recursive: true });
const procs = [];
const lines = [];
const say = (s) => {
  console.log(s);
  lines.push(s);
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function start(name, cmd, args, opts = {}) {
  const out = fs.openSync(path.join(logs, `app-${name}.log`), 'w');
  const p = spawn(cmd, args, { cwd: opts.cwd || root, stdio: ['ignore', out, out], shell: !!opts.shell, env: { ...process.env, WRANGLER_SEND_METRICS: 'false' } });
  procs.push(p);
  return p;
}
const kill = (p) => {
  try {
    if (p.pid) spawnSync('taskkill', ['/pid', String(p.pid), '/T', '/F']);
  } catch {}
};
function get(url) {
  return new Promise((res, rej) => http.get(url, (r) => (r.resume(), r.on('end', () => res(r.statusCode)))).on('error', rej));
}
async function waitFor(url, secs = 60) {
  const end = Date.now() + secs * 1000;
  while (Date.now() < end) {
    try {
      if ((await get(url)) === 200) return;
    } catch {}
    await sleep(500);
  }
  throw new Error(`${url} did not come up`);
}
async function waitFile(f, secs = 120) {
  const end = Date.now() + secs * 1000;
  while (Date.now() < end) {
    if (fs.existsSync(f) && fs.readFileSync(f, 'utf8').trim()) return fs.readFileSync(f, 'utf8').trim();
    await sleep(300);
  }
  throw new Error(`${f} never written`);
}
const readLog = (name) => (fs.existsSync(path.join(logs, `app-${name}.log`)) ? fs.readFileSync(path.join(logs, `app-${name}.log`), 'utf8').replace(/\x1b\[[0-9;]*m/g, '') : '');

/** Positions of one seat in the `XIVSIM_NET view` traces of a log: [{t,x,z}] */
function seatTrace(text, seat) {
  const out = [];
  for (const l of text.split('\n')) {
    const m = /XIVSIM_NET view t=([\d.]+) .*humans=\[(.*)\]/.exec(l);
    if (!m) continue;
    const p = new RegExp(`${seat}=\\(([-\\d.]+),([-\\d.]+)\\)`).exec(m[2]);
    if (p) out.push({ t: Number(m[1]), x: Number(p[1]), z: Number(p[2]) });
  }
  return out;
}
const moved = (tr) => tr.length >= 2 && Math.hypot(tr[tr.length - 1].x - tr[0].x, tr[tr.length - 1].z - tr[0].z) > 3;

const encode = encodeURIComponent;
const webUrl = (params) => `http://127.0.0.1:${WEB}/web/?` + Object.entries(params).map(([k, v]) => (v === true ? k : `${k}=${encode(v)}`)).join('&');
const server = `ws://127.0.0.1:${RELAY}`;
const exe = path.join(root, 'target-net', 'debug', 'xivsim.exe');

function webPlayer(name, url, secs, acts, extra = []) {
  return new Promise((resolve) => {
    const out = fs.openSync(path.join(logs, `app-${name}.log`), 'w');
    const p = spawn('node', [path.join(here, 'web-player.mjs'), '--url', url, '--secs', String(secs), '--act', acts, '--out', shots, ...extra], { cwd: root, stdio: ['ignore', out, out] });
    procs.push(p);
    p.on('close', () => resolve());
  });
}

async function exeHostWebGuest() {
  const codeFile = path.join(shots, 'app-exe-host.code');
  fs.rmSync(codeFile, { force: true });
  const host = start('exe-host', exe, ['--pack', 'packs/tea', '--phase', '1', '--start', 'pull', '--host', '--nick', 'HostExe', '--seat', 'r1', '--server', server, '--session-code-file', codeFile, '--size', '1280x720', '--exit-after', '170', '--shot', '30:captures/multi/exe-host-with-web-guest.png']);
  const code = await waitFile(codeFile);
  say(`   exe host up, session ${code}`);
  await webPlayer('web-guest', webUrl({ pack: '../packs/tea', join: code, nick: 'WebJoe', server, seat: 'm1', lang: 'en' }), 100, 't=6:down:KeyW;t=9:up:KeyW;t=10:shot:web-guest-moved.png');
  await sleep(1500);
  const h = readLog('exe-host');
  const g = readLog('web-guest');
  const m1h = seatTrace(h, 'm1');
  const m1g = seatTrace(g, 'm1');
  const facts = JSON.parse((/WEBPLAYER (\{.*\})/.exec(g) || [, '{}'])[1]);
  kill(host);
  const ok = facts.welcomed && moved(m1h) && moved(m1g);
  say(`${ok ? 'PASS' : 'FAIL'}  exe-host-web-guest   web welcomed=${facts.welcomed} as ${facts.nick}; m1 seen by the HOST: ${fmt(m1h)}; seen by the web page: ${fmt(m1g)}`);
  return ok;
}

async function webHostExeGuest() {
  const codeFile = path.join(shots, 'app-web-host.code');
  fs.rmSync(codeFile, { force: true });
  const hostDone = webPlayer('web-host', webUrl({ pack: '../packs/tea', phase: '1', start: 'pull', host: true, nick: 'WebHost', server, seat: 'r1', lang: 'en' }), 140, 't=30:shot:web-host-with-exe-guest.png', ['--code-file', codeFile, '--stay']);
  const code = await waitFile(codeFile, 150);
  say(`   web host up, session ${code}`);
  const guest = start('exe-guest', exe, ['--pack', 'packs/tea', '--join', code, '--nick', 'ExeGuest', '--seat', 'm1', '--server', server, '--size', '1280x720', '--auto-run', '8:11', '--exit-after', '40']);
  await sleep(45000);
  kill(guest);
  const g = readLog('exe-guest');
  const m1g = seatTrace(g, 'm1');
  // the page's trace needs the web host's own console: wait for it to finish
  await hostDone;
  const h = readLog('web-host');
  const m1h = seatTrace(h, 'm1');
  const facts = JSON.parse((/WEBPLAYER (\{.*\})/.exec(h) || [, '{}'])[1]);
  const ok = facts.welcomed && moved(m1g) && moved(m1h);
  say(`${ok ? 'PASS' : 'FAIL'}  web-host-exe-guest   web hosted=${facts.welcomed} (${facts.code}); m1 seen by the exe guest: ${fmt(m1g)}; seen by the web HOST: ${fmt(m1h)}`);
  return ok;
}

/** The link of two real guests (the exe and the browser) dies while the exe host plays; both must come back with their seat. */
async function reconnectReal() {
  const codeFile = path.join(shots, 'app-reconnect.code');
  fs.rmSync(codeFile, { force: true });
  const PROXY = 18790;
  const CONTROL = 18791;
  start('proxy', 'node', [path.join(here, 'linkproxy.mjs'), '--listen', String(PROXY), '--target', `127.0.0.1:${RELAY}`, '--control', String(CONTROL)]);
  const host = start('reconnect-host', exe, ['--pack', 'packs/tea', '--phase', '1', '--start', 'pull', '--host', '--nick', 'HostExe', '--seat', 'r1', '--server', server, '--session-code-file', codeFile, '--size', '1280x720', '--exit-after', '200']);
  const code = await waitFile(codeFile);
  say(`   exe host up, session ${code}; two guests will join through the link proxy`);
  const viaProxy = `ws://127.0.0.1:${PROXY}`;
  const exeGuest = start('reconnect-exe-guest', exe, ['--pack', 'packs/tea', '--join', code, '--nick', 'ExeGuest', '--seat', 'm1', '--server', viaProxy, '--size', '960x540', '--exit-after', '150', '--shot', '70:captures/multi/exe-guest-after-cut.png']);
  const noWeb = argv.includes('--no-web');
  const webDone = noWeb ? Promise.resolve() : webPlayer('reconnect-web-guest', webUrl({ pack: '../packs/tea', join: code, nick: 'WebJoe', server: viaProxy, seat: 'h1', lang: 'en' }), 110, 't=40:shot:web-guest-before-cut.png;t=62:shot:web-guest-after-cut.png', ['--stay']);
  await sleep(50000);
  const cut = await get(`http://127.0.0.1:${CONTROL}/cut`).catch((e) => String(e));
  say(`   link cut at the proxy (${cut}); connections so far: ${JSON.stringify(await new Promise((r) => http.get(`http://127.0.0.1:${CONTROL}/stats`, (x) => { let d = ''; x.on('data', (c) => (d += c)); x.on('end', () => r(JSON.parse(d))); })).then((s) => s.connections))}`);
  await webDone;
  await sleep(1000);
  kill(exeGuest);
  const a = readLog('reconnect-exe-guest');
  const b = readLog('reconnect-web-guest');
  const h = readLog('reconnect-host');
  const grab = (t, re) => ((re.exec(t) || [])[0] || "missing").replace(/ color:.*/, "");
  const okA = /link lost/.test(a) && /link back/.test(a) && /rejoined: seat Some[(]M1[)]/.test(a);
  const okB = noWeb || /link lost/.test(b) && /link back/.test(b) && /rejoined: seat Some[(]H1[)]/.test(b);
  const line = (t) => [grab(t, /link lost.*/), grab(t, /link back.*/), grab(t, /rejoined.*/)].join(" | ");
  say((okA ? "PASS" : "FAIL") + "  reconnect exe guest   " + line(a));
  if (!noWeb) say((okB ? "PASS" : "FAIL") + "  reconnect web guest   " + line(b));
  const stillTwo = (h.match(/peers=3/g) || []).length > 0;
  say(`   host saw 3 peers (itself + 2 guests): ${stillTwo}`);
  kill(host);
  return okA && okB;
}

const fmt = (tr) => (tr.length ? `${tr.length} traces, (${tr[0].x.toFixed(1)},${tr[0].z.toFixed(1)}) -> (${tr[tr.length - 1].x.toFixed(1)},${tr[tr.length - 1].z.toFixed(1)})` : 'no trace');

let failed = 0;
try {
  if (relayKind === 'cloudflare') {
    start('relay', 'npx', ['wrangler', 'dev', '--port', String(RELAY), '--ip', '127.0.0.1'], { cwd: path.join(root, 'cloudflare'), shell: true });
  } else {
    start('relay', path.join(root, 'target-net', 'debug', 'xivsim-server.exe'), [`127.0.0.1:${RELAY}`, '--create-per-min', '5000']);
  }
  await waitFor(`http://127.0.0.1:${RELAY}/health`, 90);
  start('web', 'python', [path.join(root, 'tools', 'serve-web.py'), String(WEB)]);
  await waitFor(`http://127.0.0.1:${WEB}/web/index.html`, 30);
  say(`== app-e2e (relay ${relayKind}) ${new Date().toISOString()}`);
  if (which === 'both' || which === 'exe-host-web-guest') failed += (await exeHostWebGuest()) ? 0 : 1;
  if (which === 'both' || which === 'web-host-exe-guest') failed += (await webHostExeGuest()) ? 0 : 1;
  if (which === 'reconnect-real') failed += (await reconnectReal()) ? 0 : 1;
  say(failed ? `== ${failed} FAILED` : '== all passed');
  fs.writeFileSync(path.join(shots, `app-e2e-${relayKind}.txt`), lines.join('\n') + '\n');
} catch (e) {
  console.error(e);
  failed = 1;
} finally {
  for (const p of procs) kill(p);
}
process.exit(failed ? 1 : 0);
