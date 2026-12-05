// Captures the pause menu's players page: an exe host (relay on 127.0.0.1:18790) with two exe guests (one seated, one
// spectating), once per interface theme. Usage: node tools/multi/players-shot.mjs [strike ffxiv ...] [--lang fr]
// Output: captures/multi/players-<theme>.png and logs/players-*.log. Everything it starts is stopped at the end.
import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const exe = path.join(root, 'target-net', 'debug', 'xivsim.exe');
const relay = path.join(root, 'target-net', 'debug', 'xivsim-server.exe');
const argv = process.argv.slice(2);
const lang = argv.includes('--lang') ? argv[argv.indexOf('--lang') + 1] : 'en';
const themes = argv.filter((a, i) => !a.startsWith('--') && argv[i - 1] !== '--lang');
const PORT = 18790;
const server = `ws://127.0.0.1:${PORT}`;
const shots = path.join(root, 'captures', 'multi');
const logs = path.join(shots, 'logs');
fs.mkdirSync(logs, { recursive: true });
const procs = [];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function start(name, cmd, args) {
  const out = fs.openSync(path.join(logs, `players-${name}.log`), 'w');
  const p = spawn(cmd, args, { cwd: root, stdio: ['ignore', out, out] });
  procs.push(p);
  return p;
}
const stopAll = () => procs.forEach((p) => p.pid && spawnSync('taskkill', ['/pid', String(p.pid), '/T', '/F']));
process.on('exit', stopAll);

async function waitFile(f, secs = 90) {
  const end = Date.now() + secs * 1000;
  while (Date.now() < end) {
    if (fs.existsSync(f) && fs.readFileSync(f, 'utf8').trim()) return fs.readFileSync(f, 'utf8').trim();
    await sleep(300);
  }
  throw new Error(`${f} never appeared`);
}

start('relay', relay, [`127.0.0.1:${PORT}`]);
await sleep(1000);
for (const theme of themes.length ? themes : ['strike', 'ffxiv']) {
  const codeFile = path.join(shots, `players-${theme}.code`);
  fs.rmSync(codeFile, { force: true });
  const common = ['--pack', 'packs/tea', '--ui-theme', theme, '--lang', lang, '--server', server, '--size', '1280x720'];
  const host = start(`host-${theme}`, exe, [
    ...common, '--phase', '1', '--start', 'pull', '--host', '--nick', 'Hote', '--seat', 'r1', '--session-code-file', codeFile,
    '--ui-menu-players-at', '9', '--ui-menu-nopause', '--shot', `14:captures/multi/players-${theme}.png`, '--exit-after', '24',
  ]);
  const code = await waitFile(codeFile);
  start(`guest1-${theme}`, exe, [...common, '--join', code, '--nick', 'Marie', '--seat', 'm1', '--size', '480x270', '--exit-after', '28']);
  start(`guest2-${theme}`, exe, [...common, '--join', code, '--nick', 'Spectateur Pseudo 20', '--seat', 'spectate', '--size', '480x270', '--exit-after', '28']);
  await new Promise((r) => host.on('exit', r));
  console.log(`players-${theme}.png written`);
  stopAll();
  procs.length = 0;
  await sleep(500);
  start('relay', relay, [`127.0.0.1:${PORT}`]);
  await sleep(800);
}
stopAll();
