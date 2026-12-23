// node --test web/xpkstore.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash, randomBytes } from 'node:crypto';
import { ArchiveStore, MemoryStore, Sha256, cacheKey, checkChunk, fetchArchiveRange, parseRange, planChunks, retryWaitMs, validatorId, ATTEMPTS, CHUNK } from './xpkstore.js';

const sha = (b) => createHash('sha256').update(b).digest('hex');

test('a sparse DSR floor read stays within the Worker limit and preserves both ends', async () => {
  const first = 18913552, last = 28046394, total = 419651489, calls = [];
  const response = await fetchArchiveRange(first, last, total, async (start, end) => {
    calls.push([start, end]);
    return new Response(new Uint8Array(end - start + 1).fill(calls.length), {
      status: 206, headers: { 'content-range': `bytes ${start}-${end}/${total}` },
    });
  });
  assert.deepEqual(calls, [[first, first + CHUNK - 1], [first + CHUNK, last]]);
  assert.equal(response.headers.get('content-range'), `bytes ${first}-${last}/${total}`);
  const bytes = new Uint8Array(await response.arrayBuffer());
  assert.equal(bytes.length, last - first + 1);
  assert.deepEqual([bytes[0], bytes[CHUNK - 1], bytes[CHUNK], bytes.at(-1)], [1, 1, 2, 2]);
});

test('sparse reads continue short answers, reject inconsistent pieces and forward HTTP errors', async () => {
  const part = (cr) => new Response('ab', { status: 206, headers: { 'content-range': cr } });
  const start = () => part('bytes 7-8/11');
  const read = next => fetchArchiveRange(7, 10, 0, async at => at === 7 ? start() : next());
  assert.equal(await (await read(() => part('bytes 9-10/11'))).text(), 'abab');
  await assert.rejects(read(start), /Content-Range/);
  await assert.rejects(read(() => part('bytes 9-10\/12')), /total/);
  await assert.rejects(read(() => part('bytes 9-9/11')), /truncated/);
  assert.equal((await read(() => new Response(null, { status: 429 }))).status, 429);
});

test('chunks cover the file exactly, in order, end included', () => {
  const c = planChunks(100, 40);
  assert.deepEqual(c, [{ index: 0, start: 0, end: 39 }, { index: 1, start: 40, end: 79 }, { index: 2, start: 80, end: 99 }]);
  assert.deepEqual(planChunks(80, 40).length, 2);
  assert.deepEqual(planChunks(0, 40), []);
  const big = planChunks(290_408_815);
  assert.equal(big.length, 35);
  assert.equal(big.at(-1).end, 290_408_814);
  assert.ok(big.every((x, i) => i === 0 || x.start === big[i - 1].end + 1));
});

test('waits grow, Retry-After is followed and bounded, final answers are not retried', () => {
  assert.equal(retryWaitMs(0, 0), 500);
  assert.equal(retryWaitMs(503, 1), 1000);
  assert.equal(retryWaitMs(429, 2), 2000);
  assert.equal(retryWaitMs(429, 0, 60), 60000);
  assert.equal(retryWaitMs(429, 0, 99999), 61000);
  assert.equal(retryWaitMs(429, 3, 0), 4000);
  for (const s of [200, 206, 304, 401, 403, 404, 416, 501]) assert.equal(retryWaitMs(s, 0), null, String(s));
  assert.equal(retryWaitMs(500, ATTEMPTS - 1), null);
});

test('a truncated, mislabelled or wrong-status answer is not a chunk', () => {
  const c = { index: 1, start: 100, end: 199 };
  assert.equal(checkChunk({ status: 206, length: 100, contentRange: 'bytes 100-199/1000' }, c, 1000), null);
  assert.match(checkChunk({ status: 206, length: 99, contentRange: 'bytes 100-199/1000' }, c, 1000), /truncated/);
  assert.match(checkChunk({ status: 206, length: 100, contentRange: 'bytes 0-99/1000' }, c, 1000), /Content-Range/);
  assert.match(checkChunk({ status: 206, length: 100, contentRange: 'bytes 100-199/999' }, c, 1000), /total/);
  assert.match(checkChunk({ status: 206, length: 100, contentRange: '' }, c, 1000), /Content-Range/);
  assert.match(checkChunk({ status: 200, length: 1000, contentRange: '' }, c, 1000), /ignored Range/);
  assert.equal(checkChunk({ status: 200, length: 1000, contentRange: '' }, { index: 0, start: 0, end: 999 }, 1000), null);
  assert.match(checkChunk({ status: 404, length: 0, contentRange: '' }, c, 1000), /HTTP 404/);
});

test('the cache key follows the content, never the URL', () => {
  assert.equal(cacheKey('tea.xpk', 'a'.repeat(64)), `tea.xpk@${'a'.repeat(64)}`);
  assert.notEqual(cacheKey('tea.xpk', 'a'.repeat(64)), cacheKey('tea.xpk', 'b'.repeat(64)));
  assert.equal(cacheKey('a/b c.xpk', 'x:y'), 'a_b_c.xpk@x_y');
  assert.equal(validatorId(new Headers({ etag: '"abc-1f"' }), 5), 'v-_abc-1f_-5');
  assert.equal(validatorId(new Headers({ etag: 'W/"abc"' }), 5), null);
  assert.equal(validatorId(new Headers({}), 5), null);
});

test('Range headers are read like a server does', () => {
  assert.deepEqual(parseRange('bytes=0-9', 100), { start: 0, end: 9 });
  assert.deepEqual(parseRange('bytes=90-', 100), { start: 90, end: 99 });
  assert.deepEqual(parseRange('bytes=-10', 100), { start: 90, end: 99 });
  assert.deepEqual(parseRange('bytes=95-500', 100), { start: 95, end: 99 });
  assert.equal(parseRange('bytes=100-120', 100), null);
  assert.equal(parseRange('bytes=-', 100), null);
  assert.equal(parseRange('garbage', 100), null);
});

test('streaming SHA-256 equals node crypto for every split', () => {
  for (const n of [0, 1, 55, 56, 63, 64, 65, 119, 120, 1000, 100_003]) {
    const b = randomBytes(n);
    assert.equal(new Sha256().update(b).hex(), sha(b), `n=${n}`);
    const h = new Sha256();
    for (let i = 0; i < n; i += 37) h.update(b.subarray(i, Math.min(n, i + 37)));
    assert.equal(h.hex(), sha(b), `split n=${n}`);
  }
});

// ---- the store, against a fake server ------------------------------------------------------------------------------------------

function server(data, opts = {}) {
  const log = { requests: [], fail: opts.fail || (() => null) };
  const fetch = async (url, init) => {
    const m = /^bytes=(\d+)-(\d+)$/.exec(init.headers.Range);
    const start = Number(m[1]);
    const end = Math.min(Number(m[2]), data.length - 1, opts.cap ? start + opts.cap - 1 : Infinity);
    log.requests.push([start, end]);
    const f = log.fail(start, log.requests.length);
    if (f === 'net') throw new TypeError('network error');
    if (f === 429) return new Response('', { status: 429, headers: { 'retry-after': '2' } });
    if (f === 503) return new Response('', { status: 503 });
    if (f === 404) return new Response('', { status: 404 });
    let body = data.subarray(start, end + 1);
    if (f === 'short') body = body.subarray(0, body.length - 5);
    if (f === 'whole') return new Response(data, { status: 200 });
    const headers = { 'content-range': `bytes ${start}-${end}/${data.length}`, etag: '"v1"' };
    if (f === 'badrange') headers['content-range'] = `bytes ${start + 1}-${end + 1}/${data.length}`;
    return new Response(body, { status: 206, headers });
  };
  return { fetch, log };
}

function env(srv, extra = {}) {
  const waits = [];
  const mem = extra.stores || [new MemoryStore()];
  return {
    waits,
    env: { fetch: srv.fetch, sleep: async (ms) => { waits.push(ms); }, target: () => 'u', ident: async () => extra.ident, stores: async () => mem, chunk: extra.chunk || 1000, parallel: 3, log: () => {} },
    mem,
  };
}

const read = async (store, name, s, e) => Buffer.from(await store.slice(name, s, e).arrayBuffer());

test('download in chunks, parallel, verified, readable by ranges', async () => {
  const data = randomBytes(10_500);
  const srv = server(data);
  const { env: e } = env(srv, { ident: { id: sha(data), size: data.length } });
  const st = new ArchiveStore(e);
  await st.start('t.xpk');
  assert.equal(srv.log.requests.length, 11, 'one request per chunk, none for the probe (the site gave id and size)');
  assert.equal(st.state('t.xpk').phase, 'ready');
  assert.equal(st.state('t.xpk').done, data.length);
  assert.deepEqual(await read(st, 't.xpk', 900, 2100), data.subarray(900, 2101), 'a read across chunk edges');
  assert.deepEqual(await read(st, 't.xpk', 10_000, 10_499), data.subarray(10_000));
});

test('a 429 / 503 / network error is asked again with growing waits, then the file is whole', async () => {
  const data = randomBytes(5000);
  const srv = server(data, { fail: (start, n) => (n === 1 ? 429 : n === 2 ? 503 : n === 3 ? 'net' : null) });
  const x = env(srv, { ident: { id: sha(data), size: data.length } });
  const st = new ArchiveStore(x.env);
  await st.start('t.xpk');
  assert.deepEqual(await read(st, 't.xpk', 0, 4999), data);
  assert.ok(x.waits.length >= 3 && x.waits.includes(2000), `waits ${x.waits}`);
});

test('a truncated answer or a wrong Content-Range is never kept: it is asked again', async () => {
  const data = randomBytes(3000);
  let n = 0;
  const srv = server(data, { fail: (start) => (start === 1000 && n++ === 0 ? 'short' : start === 2000 && n++ === 1 ? 'badrange' : null) });
  const x = env(srv, { ident: { id: sha(data), size: data.length } });
  const st = new ArchiveStore(x.env);
  await st.start('t.xpk');
  assert.deepEqual(await read(st, 't.xpk', 0, 2999), data);
  assert.equal(st.state('t.xpk').done, 3000, 'the bytes of the bad answers are not counted');
});

test('a server that answers less than asked (the Worker caps a range) is asked for the rest', async () => {
  const data = randomBytes(5000);
  const srv = server(data, { cap: 400 });
  const x = env(srv, { ident: { id: sha(data), size: data.length } });
  const st = new ArchiveStore(x.env);
  await st.start('t.xpk');
  assert.deepEqual(await read(st, 't.xpk', 0, 4999), data);
  assert.equal(st.state('t.xpk').done, 5000);
  assert.ok(srv.log.requests.length >= 15, `${srv.log.requests.length} requests`);
});

test('a chunk that keeps failing ends the download (no half archive is served)', async () => {
  const data = randomBytes(3000);
  const srv = server(data, { fail: (start) => (start === 1000 ? 503 : null) });
  const x = env(srv, { ident: { id: sha(data), size: data.length } });
  const st = new ArchiveStore(x.env);
  await assert.rejects(st.start('t.xpk'), /bytes 1000-1999/);
  assert.equal(st.state('t.xpk').phase, 'failed');
  assert.equal(srv.log.requests.filter((r) => r[0] === 1000).length, ATTEMPTS);
});

test('a download that does not match the announced SHA-256 is refused and removed', async () => {
  const data = randomBytes(3000);
  const srv = server(data);
  const x = env(srv, { ident: { id: sha(Buffer.from('other')), size: data.length } });
  const st = new ArchiveStore(x.env);
  await assert.rejects(st.start('t.xpk'), /SHA-256/);
  assert.equal((await x.mem[0].keys()).length, 0);
});

test('without a hash from the site, the first answer names the version and gives the size', async () => {
  const data = randomBytes(2500);
  const srv = server(data);
  const x = env(srv, { ident: { id: null, size: 0 } });
  const st = new ArchiveStore(x.env);
  await st.start('t.xpk');
  assert.deepEqual(srv.log.requests[0], [0, 0], 'the probe asks one byte');
  assert.equal(st.state('t.xpk').total, 2500);
  assert.equal(st.state('t.xpk').persisted, false, 'a memory store keeps nothing between visits');
  assert.deepEqual(await read(st, 't.xpk', 0, 2499), data);
});

test('a server that ignores Range during the probe is refused without reading the file', async () => {
  const data = randomBytes(2500);
  const srv = server(data, { fail: () => 'whole' });
  const x = env(srv, { ident: { id: null, size: 0 } });
  await assert.rejects(new ArchiveStore(x.env).start('t.xpk'), /ignored Range/);
});

// a persistent store that lives in the test (what OPFS does in the page)
class FakePersistent extends MemoryStore {
  constructor() {
    super();
    this.kind = 'fake';
    this.persistent = true;
  }
}

test('second visit: same hash, zero downloads; a new hash drops the old copy', async () => {
  const v1 = randomBytes(4000);
  const store = new FakePersistent();
  const s1 = server(v1);
  await new ArchiveStore(env(s1, { ident: { id: sha(v1), size: v1.length }, stores: [store, new MemoryStore()] }).env).start('t.xpk');
  assert.equal(s1.log.requests.length, 4);
  const s2 = server(v1);
  const st2 = new ArchiveStore(env(s2, { ident: { id: sha(v1), size: v1.length }, stores: [store, new MemoryStore()] }).env);
  await st2.start('t.xpk');
  assert.equal(s2.log.requests.length, 0, 'nothing downloaded');
  assert.equal(st2.state('t.xpk').cached, true);
  assert.deepEqual(await read(st2, 't.xpk', 0, 3999), v1);
  // a new version
  const v2 = randomBytes(4500);
  const s3 = server(v2);
  await new ArchiveStore(env(s3, { ident: { id: sha(v2), size: v2.length }, stores: [store, new MemoryStore()] }).env).start('t.xpk');
  const keys = await store.keys();
  assert.deepEqual(keys, [cacheKey('t.xpk', sha(v2))], 'the old version is gone');
  // peek: stored copy found without any request
  const s4 = server(v2);
  const st4 = new ArchiveStore(env(s4, { ident: { id: sha(v2), size: v2.length }, stores: [store, new MemoryStore()] }).env);
  assert.equal(await st4.peek('t.xpk'), true);
  assert.equal(await new ArchiveStore(env(s4, { ident: { id: sha(v1), size: v1.length }, stores: [store, new MemoryStore()] }).env).peek('t.xpk'), false);
  assert.equal(s4.log.requests.length, 0);
});

test('an interrupted download resumes: the chunks already stored are not asked again', async () => {
  const data = randomBytes(6000);
  const store = new FakePersistent();
  const key = cacheKey('t.xpk', sha(data));
  for (const c of planChunks(6000, 1000).slice(0, 3)) await store.put(key, c.index, data.subarray(c.start, c.end + 1));
  await store.setMeta(key, { id: sha(data), total: 6000, chunk: 1000, complete: false });
  await store.put(key, 3, data.subarray(3000, 3400)); // a chunk cut short by the interruption: whole again
  const srv = server(data);
  const st = new ArchiveStore(env(srv, { ident: { id: sha(data), size: 6000 }, stores: [store, new MemoryStore()] }).env);
  await st.start('t.xpk');
  assert.deepEqual(srv.log.requests.map((r) => r[0]).sort((a, b) => a - b), [3000, 4000, 5000]);
  assert.deepEqual(await read(st, 't.xpk', 0, 5999), data);
});

test('storage that refuses or is full: the download goes on in memory', async () => {
  const data = randomBytes(3000);
  class Full extends FakePersistent {
    async put() {
      throw new DOMException('quota', 'QuotaExceededError');
    }
  }
  const srv = server(data);
  const st = new ArchiveStore(env(srv, { ident: { id: sha(data), size: 3000 }, stores: [new Full(), new MemoryStore()] }).env);
  await st.start('t.xpk');
  assert.equal(st.state('t.xpk').kind, 'memory');
  assert.equal(st.state('t.xpk').persisted, false);
  assert.equal(st.state('t.xpk').note, 'storage');
  assert.deepEqual(await read(st, 't.xpk', 0, 2999), data);
});

test('at most `parallel` chunks are in flight, over every archive', async () => {
  const data = randomBytes(12_000);
  let live = 0;
  let peak = 0;
  const base = server(data);
  const fetch = async (u, i) => {
    live++;
    peak = Math.max(peak, live);
    await new Promise((r) => setTimeout(r, 5));
    const r = await base.fetch(u, i);
    live--;
    return r;
  };
  const x = env(base, { ident: { id: sha(data), size: data.length } });
  const st = new ArchiveStore({ ...x.env, fetch });
  await Promise.all([st.start('a.xpk'), st.start('b.xpk')]);
  assert.ok(peak <= 3, `peak ${peak}`);
  assert.ok(peak >= 2, `peak ${peak}`);
});
