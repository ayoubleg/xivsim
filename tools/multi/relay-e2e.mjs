// End-to-end tests of the session relay with simulated players (`xivsim-cli net-sim`), against the native relay
// (`xivsim-server`) or the Cloudflare Worker running locally (`wrangler dev`, miniflare / workerd: no account, no
// network). Scenarios: docs/tech/multiplayer.md.
//
//   node tools/multi/relay-e2e.mjs native
//   node tools/multi/relay-e2e.mjs cloudflare
//   node tools/multi/relay-e2e.mjs native --only spectate,reconnect-cut --pack packs/tea --phase p1 --mech protean_1
//
// Needs: target-net\debug\xivsim-cli.exe and xivsim-server.exe (cargo build -p xivsim-cli -p xivsim-server
// --target-dir target-net), `npm install` done in cloudflare/ for the Cloudflare target. Writes
// captures/multi/relay-e2e-<target>.txt.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const argv = process.argv.slice(2);
const target = argv[0] || 'native';
const opt = (k, d) => (argv.includes(`--${k}`) ? argv[argv.indexOf(`--${k}`) + 1] : d);
const only = (opt('only', '') || '').split(',').filter(Boolean);
const pack = opt('pack', 'crates/cli/tests/fixtures/tea');
const phase = opt('phase', 'p1');
const mech = opt('mech', 'protean_1');
const exe = (n) => path.join(root, 'target-net', 'debug', `${n}.exe`);
const logDir = path.join(root, 'captures', 'multi', 'logs');
fs.mkdirSync(logDir, { recursive: true });

const RELAY = target === 'cloudflare' ? 18788 : 18787;
const PROXY = 18790;
const CONTROL = 18791;
const procs = [];
const lines = [];
const say = (s) => {
  console.log(s);
  lines.push(s);
};

function start(name, cmd, args, opts = {}) {
  const out = fs.openSync(path.join(logDir, `${target}-${name}.log`), 'w');
  const p = spawn(cmd, args, { cwd: opts.cwd || root, stdio: ['ignore', out, out], shell: !!opts.shell, env: { ...process.env, WRANGLER_SEND_METRICS: 'false' } });
  procs.push(p);
  return p;
}

function get(url) {
  return new Promise((res, rej) => {
    http.get(url, (r) => {
      r.resume();
      r.on('end', () => res(r.statusCode));
    }).on('error', rej);
  });
}

async function waitFor(url, secs = 90) {
  const end = Date.now() + secs * 1000;
  while (Date.now() < end) {
    try {
      if ((await get(url)) === 200) return;
    } catch {}
    await new Promise((r) => setTimeout(r, 500));
  }
  throw new Error(`${url} did not come up`);
}

function sim(args, tag, over = {}) {
  return new Promise((resolve) => {
    const out = [];
    const p = spawn(exe('xivsim-cli'), ['net-sim', over.pack || pack, '--base', 'packs/common', '--phase', over.phase || phase, '--mech', over.mech || mech, ...args], { cwd: root });
    p.stdout.on('data', (d) => out.push(d.toString()));
    p.stderr.on('data', (d) => out.push(d.toString()));
    p.on('close', (code) => {
      const text = out.join('');
      fs.writeFileSync(path.join(logDir, `${target}-${tag}.log`), text);
      const res = text.split('\n').find((l) => l.startsWith('RESULT')) || `RESULT FAIL no verdict (exit ${code})`;
      resolve({ ok: code === 0, res, text });
    });
  });
}

const direct = `127.0.0.1:${RELAY}`;
const viaProxy = `127.0.0.1:${PROXY}`;
const scenarios = {
  // (a) a headless host and 7 simulated guests on the relay; the host's journal equals the solo run's
  spectate: () => sim(['--server', direct, '--guests', '7', '--compare-solo'], 'spectate'),
  seat: () => sim(['--server', direct, '--guests', '7', '--scenario', 'seat'], 'seat'),
  late: () => sim(['--server', direct, '--guests', '7', '--scenario', 'late', '--late', '3'], 'late'),
  kick: () => sim(['--server', direct, '--guests', '4', '--scenario', 'kick'], 'kick'),
  hostquit: () => sim(['--server', direct, '--guests', '4', '--scenario', 'hostquit'], 'hostquit'),
  // (f) the host moves the live session to another phase (same seats, the journal equals a run started there), then to
  // another pack (the last guest does not have it: it stays connected with the message), and a guest that comes back
  // finds the current fight. Needs the real packs (the fixture pack has one phase).
  change: () =>
    sim(['--server', direct, '--guests', '3', '--scenario', 'change', '--change-phase', 'p3', '--change-mech', 'temporal_stasis', '--change-pack', 'packs/dsr', '--change-pack-phase', 'p1'], 'change', { pack: 'packs/tea' }),
  // (d) a guest's connection dies and comes back
  'reconnect': () => sim(['--server', direct, '--guests', '4', '--scenario', 'reconnect'], 'reconnect'),
  'reconnect-cut': async () => {
    await setLink({ latency: 0, jitter: 0, loss: 0 });
    return sim(['--server', viaProxy, '--host-server', direct, '--guests', '4', '--scenario', 'reconnect', '--cut-url', `http://127.0.0.1:${CONTROL}/cut`], 'reconnect-cut');
  },
  // (e) 150 ms round trip (75 each way) + 2 % losses (retransmission stalls), then a harsher link
  'link-150ms-2pct': async () => {
    await setLink({ latency: 75, jitter: 15, loss: 0.02 });
    return sim(['--server', viaProxy, '--host-server', direct, '--guests', '7', '--compare-solo'], 'link-150ms-2pct');
  },
  'link-300ms-2pct-moving': async () => {
    await setLink({ latency: 150, jitter: 30, loss: 0.02 });
    return sim(['--server', viaProxy, '--host-server', direct, '--guests', '3', '--scenario', 'seat'], 'link-300ms-2pct-moving');
  },
};

async function setLink(l) {
  await get(`http://127.0.0.1:${CONTROL}/set?latency=${l.latency}&jitter=${l.jitter}&loss=${l.loss}`);
}

async function main() {
  if (target === 'native') {
    start('relay', exe('xivsim-server'), [direct, '--create-per-min', '5000', '--join-fail-per-min', '5000']);
  } else if (target === 'cloudflare') {
    start('relay', 'npx', ['wrangler', 'dev', '--port', String(RELAY), '--ip', '127.0.0.1', '--var', 'CREATE_PER_MIN:5000', '--var', 'JOIN_FAIL_PER_MIN:5000'], { cwd: path.join(root, 'cloudflare'), shell: true });
  } else {
    throw new Error('target: native | cloudflare');
  }
  await waitFor(`http://${direct}/health`);
  start('proxy', 'node', [path.join(root, 'tools/multi/linkproxy.mjs'), '--listen', String(PROXY), '--target', direct, '--control', String(CONTROL)]);
  await new Promise((r) => setTimeout(r, 800));
  say(`== relay-e2e ${target} (relay ${direct}, pack ${pack} ${phase}/${mech}) ${new Date().toISOString()}`);
  let failed = 0;
  for (const [name, fn] of Object.entries(scenarios)) {
    if (only.length && !only.includes(name)) continue;
    const t0 = Date.now();
    const r = await fn();
    const key = r.text.split('\n').filter((l) => /IDENTICAL|DIFFERENT|reconnect|after kick|refused|code is gone|join the running/.test(l)).map((l) => '      ' + l.replace(/^\[SIM\] /, '')).join('\n');
    const worst = r.text.split('\n').filter((l) => /Guest\d: /.test(l)).map((l) => /rtt_max=(\d+)ms freezes=(\d+)/.exec(l)).filter(Boolean);
    const rtt = worst.length ? Math.max(...worst.map((m) => +m[1])) : 0;
    const fr = worst.length ? Math.max(...worst.map((m) => +m[2])) : 0;
    say(`${r.ok ? 'PASS' : 'FAIL'}  ${name.padEnd(24)} ${((Date.now() - t0) / 1000).toFixed(0)}s  ${r.res}${worst.length ? `  [worst guest: rtt ${rtt} ms, freezes ${fr}]` : ''}`);
    if (key) say(key);
    if (!r.ok) failed++;
  }
  say(failed ? `== ${failed} scenario(s) FAILED` : '== all scenarios passed');
  fs.writeFileSync(path.join(root, 'captures', 'multi', `relay-e2e-${target}.txt`), lines.join('\n') + '\n');
  return failed;
}

let code = 1;
try {
  code = await main();
} catch (e) {
  console.error(e);
} finally {
  for (const p of procs) {
    try {
      if (process.platform === 'win32' && p.pid) spawn('taskkill', ['/pid', String(p.pid), '/T', '/F']);
      else p.kill();
    } catch {}
  }
}
process.exit(code ? 1 : 0);
