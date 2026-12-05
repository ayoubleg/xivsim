// TLS terminator for testing wss:// locally: node tools/multi/tlsproxy.mjs --listen 18796 --target 127.0.0.1:18788 --cert leaf.pem --key leaf.key
// Anything that speaks plain TCP behind it (the native relay, `wrangler dev`) is then reachable as wss://127.0.0.1:18796.
// The native client trusts the test CA through the environment variable XIVSIM_TLS_CA (a PEM file).
import tls from 'node:tls';
import net from 'node:net';
import fs from 'node:fs';

const argv = process.argv.slice(2);
const opt = (k) => argv[argv.indexOf(`--${k}`) + 1];
const [host, port] = opt('target').split(':');
tls
  .createServer({ cert: fs.readFileSync(opt('cert')), key: fs.readFileSync(opt('key')) }, (c) => {
    const up = net.connect(Number(port), host);
    c.pipe(up).pipe(c);
    const end = () => {
      c.destroy();
      up.destroy();
    };
    c.on('error', end);
    up.on('error', end);
    c.on('close', end);
    up.on('close', end);
  })
  .listen(Number(opt('listen')), '127.0.0.1', () => console.log('tls proxy up'));
