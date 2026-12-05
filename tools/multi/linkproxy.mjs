// TCP link proxy for the multiplayer tests: sits between a client and a relay and degrades the link the way a real
// network does. No dependency (node:net only), works for ws:// and for wss:// (it never reads the bytes).
//
//   node linkproxy.mjs --listen 8790 --target 127.0.0.1:8787 [--latency 150] [--jitter 20] [--loss 0.02]
//                      [--rto 250] [--control 8791]
//
// --latency MS  one-way delay added to every chunk, in each direction (150 = 300 ms round trip)
// --jitter MS   uniform random extra delay in [0, jitter] per chunk (order is kept: TCP is ordered)
// --loss P      probability that a chunk is "lost": TCP does not lose bytes, it retransmits them after a timeout, so
//               a lost chunk is delivered --rto ms late and everything behind it waits (head-of-line blocking)
// --control PORT  HTTP control: GET /cut (kill every open connection now), GET /stats (JSON counters),
//                 GET /set?latency=..&jitter=..&loss=.. (change the link while running)
import net from 'node:net';
import http from 'node:http';

const args = Object.fromEntries(process.argv.slice(2).reduce((acc, a, i, all) => (a.startsWith('--') ? [...acc, [a.slice(2), all[i + 1]]] : acc), []));
const listen = Number(args.listen || 8790);
const [thost, tport] = (args.target || '127.0.0.1:8787').split(':');
const link = { latency: Number(args.latency || 0), jitter: Number(args.jitter || 0), loss: Number(args.loss || 0), rto: Number(args.rto || 250) };
const stats = { connections: 0, open: 0, chunks: 0, delayed: 0, bytes: 0 };
const live = new Set();

/** One direction: chunks are released in order, each no earlier than its own delay. */
function pipe(from, to) {
  let tail = 0; // release time of the previous chunk
  from.on('data', (buf) => {
    stats.chunks++;
    stats.bytes += buf.length;
    let d = link.latency + Math.random() * link.jitter;
    if (link.loss > 0 && Math.random() < link.loss) {
      d += link.rto;
      stats.delayed++;
    }
    const at = Math.max(tail, Date.now() + d);
    tail = at;
    // one queue, one timer: separate timers with rounded delays can fire out of order and scramble the byte stream
    queue.push({ at, buf });
    drain();
  });
  const queue = [];
  let armed = false;
  function drain() {
    if (armed) return;
    while (queue.length && queue[0].at <= Date.now()) {
      const c = queue.shift();
      if (to.writable) to.write(c.buf);
    }
    if (!queue.length) return;
    armed = true;
    setTimeout(() => {
      armed = false;
      drain();
    }, Math.max(1, queue[0].at - Date.now()));
  }
  // a closing side finishes the other one only after what it sent has been delivered
  let ended = false;
  const finish = () => {
    if (ended) return;
    ended = true;
    setTimeout(() => to.end(), Math.max(0, tail - Date.now()) + 10);
  };
  from.on('end', finish);
  from.on('close', finish);
  from.on('error', () => to.destroy());
}

const server = net.createServer((client) => {
  const up = net.connect(Number(tport), thost);
  client.setNoDelay(true);
  up.setNoDelay(true);
  stats.connections++;
  stats.open++;
  live.add(client);
  live.add(up);
  client.on('close', () => {
    stats.open--;
    live.delete(client);
    live.delete(up);
  });
  pipe(client, up);
  pipe(up, client);
});
server.listen(listen, '127.0.0.1', () => console.log(`linkproxy 127.0.0.1:${listen} -> ${thost}:${tport} ${JSON.stringify(link)}`));

if (args.control) {
  http
    .createServer((req, res) => {
      const u = new URL(req.url, 'http://x');
      if (u.pathname === '/cut') {
        for (const s of live) s.destroy();
        res.end('cut');
      } else if (u.pathname === '/set') {
        for (const k of ['latency', 'jitter', 'loss', 'rto']) if (u.searchParams.has(k)) link[k] = Number(u.searchParams.get(k));
        res.end(JSON.stringify(link));
      } else {
        res.setHeader('content-type', 'application/json');
        res.end(JSON.stringify({ ...stats, link }));
      }
    })
    .listen(Number(args.control), '127.0.0.1');
}
