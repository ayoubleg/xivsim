// Whole-archive download of the `.xpk` packs, kept between visits (docs/tech/web.md "Une archive, un téléchargement").
//
// The sim reads an archive with `Range` requests (crates/pack/src/xpk_remote.rs): hundreds of them per fight. This module
// downloads the archive once, in a few big chunks (8 MiB, three at a time, a failed chunk asked again with a growing wait),
// stores it in the browser (OPFS, else the Cache API, else memory), and answers the sim's `Range` requests from that copy.
// The copy is named by the content hash the server announces (`/api/site`, else the ETag of the first answer): a new
// version removes the old one, the same version is not downloaded again.
//
// Everything that touches the page (fetch, storage, timers) is passed in, so the logic is tested by node (xpkstore.test.mjs).

export const CHUNK = 8 * 1024 * 1024; // = the Worker's largest answer (FILES_MAX_RANGE_B): one request per chunk
export const PARALLEL = 3;
export const ATTEMPTS = 6;
const MAX_WAIT_MS = 61000;

/** Chunks of an archive of `total` bytes: `{ index, start, end }`, `end` included (the HTTP way). */
export function planChunks(total, chunk = CHUNK) {
  const out = [];
  for (let s = 0, i = 0; s < total; s += chunk, i++) out.push({ index: i, start: s, end: Math.min(s + chunk, total) - 1 });
  return out;
}

/** Wait before the next attempt (ms) after `status` (0 = the request did not reach the server), or null: the answer is final. */
export function retryWaitMs(status, attempt, retryAfterS = null) {
  const passing = status === 0 || status === 429 || (status >= 500 && status <= 599 && status !== 501);
  if (!passing || attempt + 1 >= ATTEMPTS) return null;
  const backoff = 500 * 2 ** Math.min(attempt, 6);
  if (retryAfterS == null || !Number.isFinite(retryAfterS)) return backoff;
  return Math.min(MAX_WAIT_MS, Math.max(backoff, retryAfterS * 1000));
}

/**
 * What an answer to a ranged request really gives of `want` (`{ start, end }`, end included): `{ skip, end }` = the body holds
 * the bytes `want.start..end`, after `skip` bytes to leave out (a server may answer less than asked, as the Worker does past
 * 8 MiB, or more) ; `{ error }` otherwise. A truncated body, a wrong status, another range or another file is never valid.
 */
export function coverage(ans, want, total) {
  if (ans.status === 200) {
    return want.start === 0 && ans.length === total ? { skip: 0, end: Math.min(want.end, total - 1), whole: true } : { error: 'the server ignored Range (200)' };
  }
  if (ans.status !== 206) return { error: `HTTP ${ans.status}` };
  const m = /^bytes (\d+)-(\d+)\/(\d+|\*)$/.exec(ans.contentRange || '');
  if (!m) return { error: 'no readable Content-Range' };
  const rs = Number(m[1]);
  const re = Number(m[2]);
  if (ans.length !== re - rs + 1) return { error: `truncated: ${ans.length} of ${re - rs + 1} bytes` };
  if (m[3] !== '*' && Number(m[3]) !== total) return { error: `Content-Range total ${m[3]}, expected ${total}` };
  if (rs > want.start || re < want.start) return { error: `Content-Range ${rs}-${re}, asked ${want.start}-${want.end}` };
  return { skip: want.start - rs, end: Math.min(re, want.end) };
}

/** null when the answer holds the whole chunk, else why not. */
export function checkChunk(ans, chunk, total) {
  const c = coverage(ans, chunk, total);
  if (c.error) return c.error;
  return c.end === chunk.end ? null : `partial: up to ${c.end} of ${chunk.end}`;
}

// Reads from the home screen and sparse archives bypass ArchiveStore. A single
// asset or a batch of neighbouring textures can exceed the Worker's answer cap.
// Only return a cacheable 206 when all requested bytes are accounted for.
export async function fetchArchiveRange(start, end, size, request) {
  let total = size || 0;
  let data;
  for (let at = start; at <= end;) {
    const last = Math.min(end, at + CHUNK - 1);
    const response = await request(at, last);
    if (response.status !== 206) return response;
    const cr = response.headers.get('content-range') || '';
    const count = Number(cr.split('/')[1]);
    if (!total && Number.isSafeInteger(count)) total = count;
    if (total && end >= total) throw new Error('Range exceeds archive size');
    const bytes = new Uint8Array(await response.arrayBuffer());
    const part = coverage({ status: 206, length: bytes.length, contentRange: cr }, { start: at, end: last }, total);
    if (part.error) throw new Error(part.error);
    if (at === start && part.end === end && !part.skip && bytes.length === end - start + 1) {
      return new Response(bytes, { status: 206, headers: response.headers });
    }
    data ??= new Uint8Array(end - start + 1);
    data.set(bytes.subarray(part.skip, part.skip + part.end - at + 1), at - start);
    at = part.end + 1;
  }
  return new Response(data, { status: 206, headers: { 'content-range': `bytes ${start}-${end}/${total || '*'}` } });
}

/** A name that is safe as a file name in OPFS and as a Cache key. */
export function safe(s) {
  return String(s).replace(/[^A-Za-z0-9._-]/g, '_');
}

/** Storage key of an archive version: tied to the content (hash or validator), never to the URL. */
export function cacheKey(name, id) {
  return `${safe(name)}@${safe(id)}`;
}

/** Version id from the answer headers when the site announced no hash: strong validator + size. null = nothing to name it by. */
export function validatorId(headers, total) {
  const get = (k) => (headers && headers.get ? headers.get(k) : null);
  const v = get('etag') || get('last-modified');
  if (!v || /^W\//.test(v) || !total) return null;
  return `v-${safe(v)}-${total}`;
}

/** `bytes=a-b`, `bytes=a-`, `bytes=-n` against a file of `total` bytes: `{ start, end }` (end included) or null. */
export function parseRange(h, total) {
  const m = /^bytes=(\d*)-(\d*)$/.exec(h || '');
  if (!m || (m[1] === '' && m[2] === '')) return null;
  let start;
  let end;
  if (m[1] === '') {
    const n = Number(m[2]);
    if (n === 0) return null;
    start = Math.max(0, total - n);
    end = total - 1;
  } else {
    start = Number(m[1]);
    end = m[2] === '' ? total - 1 : Math.min(Number(m[2]), total - 1);
  }
  return start <= end && start < total ? { start, end } : null;
}

// ---- SHA-256, streaming (SubtleCrypto wants the whole archive in one buffer) -----------------------------------------------

const K = new Uint32Array([
  0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3,
  0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
  0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
  0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
  0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
  0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
]);

export class Sha256 {
  constructor() {
    this.h = new Uint32Array([0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19]);
    this.buf = new Uint8Array(64);
    this.fill = 0;
    this.len = 0;
    this.w = new Uint32Array(64);
  }

  block(b, o) {
    const w = this.w;
    for (let i = 0; i < 16; i++, o += 4) w[i] = (b[o] << 24) | (b[o + 1] << 16) | (b[o + 2] << 8) | b[o + 3];
    for (let i = 16; i < 64; i++) {
      const a = w[i - 15];
      const c = w[i - 2];
      const s0 = ((a >>> 7) | (a << 25)) ^ ((a >>> 18) | (a << 14)) ^ (a >>> 3);
      const s1 = ((c >>> 17) | (c << 15)) ^ ((c >>> 19) | (c << 13)) ^ (c >>> 10);
      w[i] = (w[i - 16] + s0 + w[i - 7] + s1) | 0;
    }
    const h = this.h;
    let [a, b2, c, d, e, f, g, hh] = h;
    for (let i = 0; i < 64; i++) {
      const S1 = ((e >>> 6) | (e << 26)) ^ ((e >>> 11) | (e << 21)) ^ ((e >>> 25) | (e << 7));
      const ch = (e & f) ^ (~e & g);
      const t1 = (hh + S1 + ch + K[i] + w[i]) | 0;
      const S0 = ((a >>> 2) | (a << 30)) ^ ((a >>> 13) | (a << 19)) ^ ((a >>> 22) | (a << 10));
      const mj = (a & b2) ^ (a & c) ^ (b2 & c);
      const t2 = (S0 + mj) | 0;
      hh = g;
      g = f;
      f = e;
      e = (d + t1) | 0;
      d = c;
      c = b2;
      b2 = a;
      a = (t1 + t2) | 0;
    }
    h[0] += a;
    h[1] += b2;
    h[2] += c;
    h[3] += d;
    h[4] += e;
    h[5] += f;
    h[6] += g;
    h[7] += hh;
  }

  update(data) {
    let i = 0;
    this.len += data.length;
    if (this.fill) {
      const n = Math.min(64 - this.fill, data.length);
      this.buf.set(data.subarray(0, n), this.fill);
      this.fill += n;
      i = n;
      if (this.fill === 64) {
        this.block(this.buf, 0);
        this.fill = 0;
      }
    }
    for (; i + 64 <= data.length; i += 64) this.block(data, i);
    if (i < data.length) {
      this.buf.set(data.subarray(i), 0);
      this.fill = data.length - i;
    }
    return this;
  }

  hex() {
    const bits = this.len * 8;
    const pad = new Uint8Array(((this.fill < 56 ? 56 : 120) - this.fill) + 8);
    pad[0] = 0x80;
    const dv = new DataView(pad.buffer);
    dv.setUint32(pad.length - 8, Math.floor(bits / 2 ** 32));
    dv.setUint32(pad.length - 4, bits >>> 0);
    this.update(pad);
    return [...this.h].map((x) => (x >>> 0).toString(16).padStart(8, '0')).join('');
  }
}

// ---- chunk stores: where the downloaded chunks live --------------------------------------------------------------------------
// Interface: kind, persistent, list(key) -> Map(index -> size), put(key, index, u8), get(key, index) -> Blob, meta(key) / setMeta(key, obj),
// remove(key), purge(name, keepKey) (every other version of this archive), names() -> keys present.

/** OPFS: one file per chunk (`<key>.<index>`) and one small json (`<key>.json`); a chunk file appears whole at `close()` (atomic swap). */
export class OpfsStore {
  constructor(dir) {
    this.kind = 'opfs';
    this.persistent = true;
    this.dir = dir;
  }

  static async open(storage) {
    if (!storage || !storage.getDirectory || typeof FileSystemFileHandle === 'undefined' || !FileSystemFileHandle.prototype.createWritable) return null;
    try {
      const root = await storage.getDirectory();
      return new OpfsStore(await root.getDirectoryHandle('xivsim-xpk', { create: true }));
    } catch (_) {
      return null;
    }
  }

  async entries() {
    const out = [];
    for await (const [n, h] of this.dir.entries()) if (h.kind === 'file') out.push(n);
    return out;
  }

  async list(key) {
    const m = new Map();
    for (const n of await this.entries()) {
      const r = /^(.*)\.(\d+)$/.exec(n);
      if (r && r[1] === key) m.set(Number(r[2]), (await (await this.dir.getFileHandle(n)).getFile()).size);
    }
    return m;
  }

  async put(key, index, u8) {
    const h = await this.dir.getFileHandle(`${key}.${index}`, { create: true });
    const w = await h.createWritable();
    try {
      await w.write(u8);
      await w.close();
    } catch (e) {
      try { await w.abort(); } catch (_) { /* already closed */ }
      throw e;
    }
  }

  async get(key, index) {
    return (await this.dir.getFileHandle(`${key}.${index}`)).getFile();
  }

  async meta(key) {
    try {
      return JSON.parse(await (await (await this.dir.getFileHandle(`${key}.json`)).getFile()).text());
    } catch (_) {
      return null;
    }
  }

  async setMeta(key, obj) {
    const w = await (await this.dir.getFileHandle(`${key}.json`, { create: true })).createWritable();
    await w.write(JSON.stringify(obj));
    await w.close();
  }

  async remove(key) {
    for (const n of await this.entries()) if (n === `${key}.json` || (n.startsWith(`${key}.`) && /^\d+$/.test(n.slice(key.length + 1)))) await this.dir.removeEntry(n).catch(() => {});
  }

  async keys() {
    const s = new Set();
    for (const n of await this.entries()) s.add(n.replace(/\.(json|\d+)$/, ''));
    return [...s];
  }

  async purge(name, keepKey) {
    for (const k of await this.keys()) if (k.startsWith(`${safe(name)}@`) && k !== keepKey) await this.remove(k);
  }
}

/** The Cache API (browsers without a writable OPFS): one entry per chunk, one for the json. */
export class CacheChunkStore {
  constructor(cache, cachesApi) {
    this.kind = 'cache';
    this.persistent = true;
    this.cache = cache;
    this.api = cachesApi;
  }

  static async open(cachesApi) {
    if (!cachesApi) return null;
    try {
      return new CacheChunkStore(await cachesApi.open('xivsim-xpk-chunks'), cachesApi);
    } catch (_) {
      return null;
    }
  }

  req(key, what) {
    return `https://xpk.invalid/${key}/${what}`;
  }

  async list(key) {
    const m = new Map();
    for (const r of await this.cache.keys()) {
      const x = /^https:\/\/xpk\.invalid\/([^/]+)\/(\d+)$/.exec(r.url);
      if (x && x[1] === key) m.set(Number(x[2]), Number((await this.cache.match(r)).headers.get('x-size') || 0));
    }
    return m;
  }

  async put(key, index, u8) {
    await this.cache.put(this.req(key, index), new Response(u8, { headers: { 'x-size': String(u8.length) } }));
  }

  async get(key, index) {
    const r = await this.cache.match(this.req(key, index));
    if (!r) throw new Error('chunk missing');
    return r.blob();
  }

  async meta(key) {
    try {
      const r = await this.cache.match(this.req(key, 'json'));
      return r ? await r.json() : null;
    } catch (_) {
      return null;
    }
  }

  async setMeta(key, obj) {
    await this.cache.put(this.req(key, 'json'), new Response(JSON.stringify(obj)));
  }

  async remove(key) {
    for (const r of await this.cache.keys()) if (r.url.startsWith(`https://xpk.invalid/${key}/`)) await this.cache.delete(r);
  }

  async keys() {
    const s = new Set();
    for (const r of await this.cache.keys()) {
      const x = /^https:\/\/xpk\.invalid\/([^/]+)\//.exec(r.url);
      if (x) s.add(x[1]);
    }
    return [...s];
  }

  async purge(name, keepKey) {
    for (const k of await this.keys()) if (k.startsWith(`${safe(name)}@`) && k !== keepKey) await this.remove(k);
    // the per-range caches of the previous page version (`xivsim-xpk-<name>-<hash>`) hold the same bytes again
    for (const k of await this.api.keys()) if (k.startsWith(`xivsim-xpk-${name}-`)) await this.api.delete(k);
  }
}

/** Memory only (storage refused or full): the chunks are Blobs, which the browser may keep on disk itself. */
export class MemoryStore {
  constructor() {
    this.kind = 'memory';
    this.persistent = false;
    this.m = new Map();
  }

  async list(key) {
    const out = new Map();
    for (const [k, v] of this.m) if (k.startsWith(`${key}/`) && /^\d+$/.test(k.slice(key.length + 1))) out.set(Number(k.slice(key.length + 1)), v.size);
    return out;
  }

  async put(key, index, u8) {
    this.m.set(`${key}/${index}`, new Blob([u8]));
  }

  async get(key, index) {
    return this.m.get(`${key}/${index}`);
  }

  async meta(key) {
    return this.m.get(`${key}/json`) || null;
  }

  async setMeta(key, obj) {
    this.m.set(`${key}/json`, obj);
  }

  async remove(key) {
    for (const k of [...this.m.keys()]) if (k.startsWith(`${key}/`)) this.m.delete(k);
  }

  async keys() {
    return [...new Set([...this.m.keys()].map((k) => k.split('/')[0]))];
  }

  async purge(name, keepKey) {
    for (const k of await this.keys()) if (k.startsWith(`${safe(name)}@`) && k !== keepKey) await this.remove(k);
  }
}

// ---- the archive store -----------------------------------------------------------------------------------------------------

/**
 * env: { fetch, sleep(ms), target(name) -> url, refresh(name) (forget a signed url), ident(name) -> Promise<{ id, size }>,
 *        stores: () -> Promise<store[]> (best first; the last one is the memory store), chunk, parallel, log(msg) }
 * An entry: { name, phase: 'idle' | 'check' | 'download' | 'verify' | 'ready' | 'failed', done, total, kind, persisted, error, note }.
 */
export class ArchiveStore {
  constructor(env) {
    this.env = env;
    this.chunkSize = env.chunk || CHUNK;
    this.parallel = env.parallel || PARALLEL;
    this.entries = new Map();
    this.waiting = []; // chunk jobs waiting for a free slot (the archive asked first is served first)
    this.busy = 0;
    this.requests = 0;
    this.bytes = 0;
  }

  state(name) {
    return this.entries.get(name) || null;
  }

  /** Starts (once) the download of `name`; the promise ends when the copy is readable (rejects when it cannot be made). */
  start(name) {
    let e = this.entries.get(name);
    if (!e) {
      e = { name, phase: 'idle', done: 0, total: 0, kind: '', persisted: false, error: null, note: '', blob: null, promise: null };
      e.promise = this.run(e).catch((err) => {
        e.phase = 'failed';
        e.error = String(err && err.message ? err.message : err);
        this.env.log && this.env.log(`XIVSIM_XPK_STORE ${name}: failed: ${e.error}`);
        throw err;
      });
      e.promise.catch(() => {});
      this.entries.set(name, e);
    }
    return e.promise;
  }

  /** True when a whole copy of the version the server announces is already stored (no download, no request but `ident`). */
  async peek(name) {
    const e0 = this.entries.get(name);
    if (e0) return e0.phase === 'ready';
    if (!this.peeked) this.peeked = new Map();
    if (!this.peeked.has(name)) {
      this.peeked.set(
        name,
        (async () => {
          const ident = await this.env.ident(name);
          if (!ident.id || !ident.size) return false;
          const key = cacheKey(name, ident.id);
          const chunks = planChunks(ident.size, this.chunkSize);
          for (const store of await this.stores()) {
            if (!store.persistent) continue;
            const meta = await store.meta(key);
            if (!meta || !meta.complete || meta.total !== ident.size || meta.chunk !== this.chunkSize) continue;
            const present = await store.list(key);
            if (!chunks.every((c) => present.get(c.index) === c.end - c.start + 1)) continue;
            if (this.entries.has(name)) return this.entries.get(name).phase === 'ready';
            this.entries.set(name, { name, phase: 'ready', done: ident.size, total: ident.size, kind: store.kind, persisted: true, error: null, note: '', cached: true, blob: await this.assemble(store, key, chunks), promise: Promise.resolve() });
            return true;
          }
          return false;
        })().catch(() => false),
      );
    }
    return this.peeked.get(name);
  }

  /** The bytes `[start, end]` of the stored copy (after `start(name)` resolved). */
  slice(name, start, end) {
    const e = this.entries.get(name);
    return e.blob.slice(start, end + 1);
  }

  total(name) {
    const e = this.entries.get(name);
    return e ? e.total : 0;
  }

  /** A transfer slot: at most `parallel` chunks in flight over every archive. */
  slot() {
    return new Promise((res) => {
      const go = () => {
        this.busy++;
        res(() => {
          this.busy--;
          const n = this.waiting.shift();
          if (n) n();
        });
      };
      if (this.busy < this.parallel) go();
      else this.waiting.push(go);
    });
  }

  async stores() {
    if (!this.storeList) this.storeList = await this.env.stores();
    return this.storeList;
  }

  async run(e) {
    const { name } = e;
    e.phase = 'check';
    const ident = await this.env.ident(name);
    let id = ident.id || null;
    let total = ident.size || 0;
    // the first request tells the size and the version when the site did not
    if (!id || !total) {
      const probe = await this.fetchChunk(name, { index: 0, start: 0, end: 0 }, null, true);
      total = probe.total;
      if (!id) id = validatorId(probe.headers, total);
    }
    if (!total) throw new Error('size of the archive unknown');
    e.total = total;
    const stores = await this.stores();
    // no way to name this version: nothing is kept between visits, the copy lives in memory
    let list = id ? stores.slice() : [stores[stores.length - 1]];
    let fallbackNote = '';
    for (;;) {
      const store = list[0];
      try {
        const key = id ? cacheKey(name, id) : `${safe(name)}@anon`;
        await this.fetchInto(e, store, key, id, total, !!id);
        e.kind = store.kind;
        e.persisted = store.persistent && !!id;
        if (fallbackNote) e.note = fallbackNote;
        e.phase = 'ready';
        this.env.log && this.env.log(`XIVSIM_XPK_STORE ${name}: ready from ${store.kind}${e.cached ? ' (kept from an earlier visit)' : ''}, ${e.total} bytes`);
        return;
      } catch (err) {
        if (err && err.fatal) throw err;
        if (list.length > 1) {
          // storage refused or full: the next store, from the start (what is already stored is dropped)
          fallbackNote = 'storage';
          this.env.log && this.env.log(`XIVSIM_XPK_STORE ${name}: ${store.kind} unusable (${err && err.message}), trying ${list[1].kind}`);
          await store.remove(id ? cacheKey(name, id) : `${safe(name)}@anon`).catch(() => {});
          list = list.slice(1);
          e.done = 0;
          continue;
        }
        throw err;
      }
    }
  }

  async fetchInto(e, store, key, id, total, keepable) {
    const { name } = e;
    const chunks = planChunks(total, this.chunkSize);
    let have = new Map();
    let meta = await store.meta(key);
    if (id && keepable) {
      if (meta && meta.complete && meta.total === total && meta.chunk === this.chunkSize) {
        const present = await store.list(key);
        if (chunks.every((c) => present.get(c.index) === c.end - c.start + 1)) {
          e.cached = true;
          e.done = total;
          e.blob = await this.assemble(store, key, chunks);
          return;
        }
      }
      // an interrupted download of this same version: the chunks that are whole stay (resume)
      if (meta && meta.total === total && meta.chunk === this.chunkSize && !meta.complete) {
        const present = await store.list(key);
        for (const c of chunks) if (present.get(c.index) === c.end - c.start + 1) have.set(c.index, true);
      } else {
        await store.remove(key);
      }
      await store.purge(name, key); // the other versions of this archive go
    } else {
      await store.remove(key);
    }
    e.phase = 'download';
    e.done = 0;
    for (const c of chunks) if (have.has(c.index)) e.done += c.end - c.start + 1;
    if (keepable) await store.setMeta(key, { id, total, chunk: this.chunkSize, complete: false });
    const todo = chunks.filter((c) => !have.has(c.index));
    let failure = null;
    let next = 0;
    const worker = async () => {
      while (!failure) {
        const c = todo[next++];
        if (!c) return;
        const release = await this.slot();
        try {
          if (failure) return;
          const got = await this.fetchChunk(name, c, e, false);
          if (got.whole) {
            // the server answered 200 with the whole file: cut it in our chunks
            for (const cc of chunks) await store.put(key, cc.index, got.data.subarray(cc.start, cc.end + 1));
            return;
          }
          await store.put(key, c.index, got.data);
        } catch (err) {
          failure = err;
        } finally {
          release();
        }
      }
    };
    await Promise.all(Array.from({ length: Math.min(this.parallel, todo.length) }, worker));
    if (failure) throw failure;
    e.phase = 'verify';
    const blob = await this.assemble(store, key, chunks);
    for (const c of chunks) {
      const b = await store.get(key, c.index);
      if (b.size !== c.end - c.start + 1) throw new Error(`chunk ${c.index} stored with ${b.size} bytes`);
    }
    if (id && /^[0-9a-f]{64}$/.test(id)) {
      const h = new Sha256();
      for (const c of chunks) {
        h.update(new Uint8Array(await (await store.get(key, c.index)).arrayBuffer()));
        await this.env.sleep(0);
      }
      const got = h.hex();
      if (got !== id) {
        await store.remove(key);
        const err = new Error(`SHA-256 of the download is ${got}, the server announced ${id}`);
        err.fatal = true;
        throw err;
      }
    }
    if (keepable) await store.setMeta(key, { id, total, chunk: this.chunkSize, complete: true });
    e.done = total;
    e.blob = blob;
  }

  async assemble(store, key, chunks) {
    const parts = [];
    for (const c of chunks) parts.push(await store.get(key, c.index));
    return new Blob(parts);
  }

  /** One chunk: as many requests as the server needs to give it (it may answer less than asked: the Worker caps a range at 8 MiB). */
  async fetchChunk(name, c, e, probe) {
    if (probe) return this.fetchPiece(name, c, e, true);
    const size = c.end - c.start + 1;
    let out = null;
    let at = c.start;
    while (at <= c.end) {
      const got = await this.fetchPiece(name, { index: c.index, start: at, end: c.end }, e, false);
      if (got.whole) return got;
      if (got.data.length === size) return got; // the usual case: the whole chunk in one answer
      out = out || new Uint8Array(size);
      out.set(got.data, at - c.start);
      at += got.data.length;
    }
    return { data: out, whole: false };
  }

  /** One request with its retries (the piece of the chunk the server gives); `probe` asks one byte only and returns `{ total, headers }`. */
  async fetchPiece(name, c, e, probe) {
    const total = e ? e.total : 0;
    let lastErr = 'no answer';
    let refreshed = false;
    for (let attempt = 0; ; attempt++) {
      let status = 0;
      let retryAfter = null;
      try {
        this.requests++;
        const r = await this.env.fetch(await this.env.target(name), { headers: { Range: `bytes=${c.start}-${c.end}` } });
        status = r.status;
        const ra = r.headers.get('retry-after');
        retryAfter = ra && /^\d+$/.test(ra.trim()) ? Number(ra) : null;
        if (probe && status === 200) {
          // a server that ignores Range sends the whole file: do not read it, the probe wanted one byte
          if (r.body && r.body.cancel) r.body.cancel().catch(() => {});
          throw Object.assign(new Error('the server ignored Range (200)'), { fatal: true });
        }
        if (status === 206 || status === 200) {
          const want = c.end - c.start + 1;
          const data = await this.readBody(r, want, e);
          const cr = r.headers.get('content-range') || '';
          if (probe) {
            const m = /\/(\d+)$/.exec(cr);
            if (!m) throw new Error('no readable Content-Range');
            return { total: Number(m[1]), headers: r.headers };
          }
          const cov = coverage({ status, length: data.length, contentRange: cr }, c, total);
          if (cov.error) {
            if (e) e.done -= data.length; // a bad answer is not counted
            if (status === 200) throw Object.assign(new Error(cov.error), { fatal: true });
            lastErr = cov.error;
            status = 599; // retried like a failing server
          } else {
            this.bytes += data.length;
            if (cov.whole) return { data, whole: true };
            // bytes outside the asked range (a server that extends it) are not ours
            const part = data.subarray(cov.skip, cov.skip + (cov.end - c.start + 1));
            if (e) e.done -= data.length - part.length;
            return { data: part, whole: !!cov.whole };
          }
        } else {
          lastErr = `HTTP ${status}`;
          // a refused signed URL (expired): back to the Worker route, once
          if ((status === 401 || status === 403) && !refreshed && this.env.refresh) {
            refreshed = true;
            this.env.refresh(name);
            continue;
          }
        }
      } catch (err) {
        if (err && err.fatal) throw err;
        lastErr = String(err && err.message ? err.message : err);
        status = status || 0;
      }
      const wait = retryWaitMs(status, attempt, retryAfter);
      // out of attempts: not a storage problem, so no other store is tried (the page falls back to per-file ranges)
      if (wait == null) throw Object.assign(new Error(`${name} bytes ${c.start}-${c.end}: ${lastErr}`), { fatal: true });
      this.env.log && this.env.log(`XIVSIM_FETCH_RETRY ${name} bytes ${c.start}-${c.end}: ${lastErr} (attempt ${attempt + 1} of ${ATTEMPTS}), again in ${wait} ms`);
      await this.env.sleep(wait);
    }
  }

  /** The body as bytes, counting them into `e.done` as they arrive (the bar moves inside a chunk). A failed read gives the bytes back. */
  async readBody(r, want, e) {
    if (!r.body || !r.body.getReader) {
      const u = new Uint8Array(await r.arrayBuffer());
      if (e) e.done += u.length;
      return u;
    }
    const rd = r.body.getReader();
    let out = new Uint8Array(Math.min(want, 64 * 1024 * 1024));
    let n = 0;
    try {
      for (;;) {
        const { value, done } = await rd.read();
        if (done) break;
        if (n + value.length > out.length) {
          const bigger = new Uint8Array(Math.max(out.length * 2, n + value.length));
          bigger.set(out.subarray(0, n));
          out = bigger;
        }
        out.set(value, n);
        n += value.length;
        if (e) e.done += value.length;
      }
    } catch (err) {
      if (e) e.done -= n;
      throw err;
    }
    return n === out.length ? out : out.subarray(0, n); // the caller takes the count back when the answer is bad
  }
}
