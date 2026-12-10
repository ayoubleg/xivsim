// Local test server of the appearance cache (a development tool: not shipped, not deployed). It runs the very code of the Worker
// (cloudflare/src/skinshare.js, skinindex.js, skinledger.js, skinpacks.js) behind a plain node HTTP server:
//   - the index on node:sqlite (in memory), real SQL, the same rules and the same 2 GiB cap logic;
//   - a fake R2 bucket in memory that checks SHA-256 like the real one;
//   - every well formed session code counts as a live session (the real relay is a separate process on the same machine);
//   - optional hosted pack: --pack <file.xpk> --pack-index <file.skinidx.json> (made by `xivsim-cli pack skin-index`): the files it
//     holds are served out of the archive by ranged reads, as the Worker does with the packs of its private bucket.
// Usage:  node tools/skin-test-server/server.mjs [--port N] [--bind 127.0.0.1] [--pack f.xpk --pack-index f.skinidx.json]
// Prints "SKINTEST listening <host:port>" when ready. Test controls (local only):
// Options: --delay-ms N (every file transfer takes N ms longer), --corrupt K (the first K stored files read come back altered).
//   POST /__ctl/corrupt?n=K        the next K reads of a stored (non hosted) file return altered bytes
//   POST /__ctl/corrupt-hash?hash=H every read of that file returns altered bytes
//   GET  /__ctl/stats               counts of requests by kind, bytes sent and received
// Needs Node 22.5+ (node:sqlite). Nothing here reads a secret: the signing key is random at each start.
import { createHash, randomBytes } from "node:crypto";
import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { DatabaseSync } from "node:sqlite";
import { Readable } from "node:stream";
import { SkinIndexCore, skinLimits } from "../../cloudflare/src/skinindex.js";
import { skinRoute } from "../../cloudflare/src/skinshare.js";

const arg = (name, def) => {
  const i = process.argv.indexOf(name);
  return i >= 0 && process.argv[i + 1] !== undefined ? process.argv[i + 1] : def;
};
const DELAY_MS = Number(arg("--delay-ms", "0"));
const sha = (b) => createHash("sha256").update(b).digest("hex");

const env0 = { SKIN_SHARE: "1", SKININDEX: {}, SKIN_SECRET: randomBytes(24).toString("hex") };
const limits = skinLimits(env0);
const db = new DatabaseSync(":memory:");
const sql = {
  exec(q, ...b) {
    const st = db.prepare(q);
    const rows = /^\s*select/i.test(q) ? st.all(...b) : (st.run(...b), []);
    return { toArray: () => rows };
  },
};
const tx = (fn) => {
  db.exec("BEGIN");
  try {
    const r = fn();
    db.exec("COMMIT");
    return r;
  } catch (e) {
    db.exec("ROLLBACK");
    throw e;
  }
};
const core = new SkinIndexCore(sql, tx, limits);

const store = new Map();
const stats = { plan: 0, put: 0, get: 0, hostedGet: 0, putBytes: 0, getBytes: 0, corrupted: 0, status: {} };
const corrupt = { next: Number(arg("--corrupt", "0")), hashes: new Set() }; // --corrupt K: the first K stored files read come back altered
const SKINS = {
  async put(key, stream, opts = {}) {
    const bytes = new Uint8Array(await new Response(stream).arrayBuffer());
    if (opts.sha256 && sha(bytes) !== opts.sha256) throw new Error("put: The SHA-256 checksum you specified did not match what we received. (10037)");
    store.set(key, bytes);
  },
  async get(key, o) {
    let b = store.get(key);
    if (!b) return null;
    const hash = key.slice("skins/".length);
    if (!(o && o.range && o.range.length === 8) && (corrupt.next > 0 || corrupt.hashes.has(hash)) && b.length > 20) {
      if (corrupt.next > 0) corrupt.next -= 1;
      b = Uint8Array.from(b);
      b[Math.floor(b.length / 2)] ^= 0xff;
      stats.corrupted += 1;
    }
    let part = b;
    if (o && o.range) part = b.slice(o.range.offset, o.range.length === undefined ? undefined : o.range.offset + o.range.length);
    return { size: b.length, body: new Response(part).body, arrayBuffer: async () => part.buffer.slice(part.byteOffset, part.byteOffset + part.length) };
  },
  async delete(keys) {
    for (const k of [].concat(keys)) store.delete(k);
  },
};

// the hosted pack, when one is given
const packFile = arg("--pack", "");
const packIndex = arg("--pack-index", "");
let hostedFiles = null;
let packBytes = null;
if (packFile && packIndex) {
  hostedFiles = JSON.parse(readFileSync(packIndex, "utf8")).files || {};
  packBytes = readFileSync(packFile);
}
const PACK_KEY = "hosted-test-pack";
// ONE bucket, like the real one: the packs' keys and the deposited files under `skins/` (no SKINS binding, as in production)
const PRIVATE = {
  async get(key, o) {
    if (key.startsWith("skins/")) return SKINS.get(key, o);
    if (key !== PACK_KEY || !packBytes) return null;
    const part = o && o.range ? packBytes.subarray(o.range.offset, o.range.offset + o.range.length) : packBytes;
    return { body: new Response(part).body };
  },
  put: (key, stream, opts) => (key.startsWith("skins/") ? SKINS.put(key, stream, opts) : Promise.reject(new Error("the packs are never written"))),
  delete: (keys) => SKINS.delete([].concat(keys).filter((k) => k.startsWith("skins/"))),
};
const env = { ...env0, PRIVATE };
const deps = {
  registry: () => ({ peek: async () => "ok" }),
  room: () => ({ sessionInfo: async () => ({ peers: 2 }) }),
  index: () => ({
    plan: async (req, now) => core.plan(req, now),
    commit: async (h, s, now, who) => core.commit(h, s, now, who),
    abort: async (h, now) => core.abort(h, now),
    purged: async (l) => core.purged(l),
    forget: async (h) => core.forget(h),
    sanction: async (req, now) => core.sanction(req, now),
    orphan: async (h, now) => core.orphan(h, now),
    journal: async (n) => core.journal(n),
  }),
  hosted: async (_e, hashes) => {
    const m = new Map();
    if (!hostedFiles) return m;
    for (const h of hashes) {
      const l = hostedFiles[h];
      if (l && Number.isSafeInteger(l.offset)) m.set(h, { key: PACK_KEY, offset: l.offset, stored: l.stored, size: l.size, method: l.method });
    }
    return m;
  },
};

const server = createServer(async (req, res) => {
  const url = new URL(req.url, "http://local.invalid");
  try {
    if (url.pathname.startsWith("/__ctl/")) {
      if (url.pathname === "/__ctl/corrupt") corrupt.next = Number(url.searchParams.get("n") || 1);
      else if (url.pathname === "/__ctl/corrupt-hash") corrupt.hashes.add(url.searchParams.get("hash") || "");
      res.writeHead(200, { "content-type": "application/json" });
      return res.end(JSON.stringify({ ...stats, cacheFiles: store.size, used: core.used() }));
    }
    const hasBody = req.method !== "GET" && req.method !== "HEAD";
    const request = new Request(new URL(req.url, "http://local.invalid"), {
      method: req.method,
      headers: req.headers,
      body: hasBody ? Readable.toWeb(req) : undefined,
      duplex: hasBody ? "half" : undefined,
    });
    const kind = url.pathname === "/skin/plan" ? "plan" : req.method === "PUT" ? "put" : "get";
    if (kind !== "plan" && DELAY_MS > 0) await new Promise((ok) => setTimeout(ok, DELAY_MS)); // --delay-ms: a slow link, to see the progress
    const r = await skinRoute(request, env, url, req.socket.remoteAddress || "127.0.0.1", deps);
    const body = Buffer.from(await r.arrayBuffer());
    stats.status[r.status] = (stats.status[r.status] || 0) + 1;
    if (kind === "get" && r.headers.get("x-skin-codec")) stats.hostedGet += 1;
    else stats[kind] += 1;
    if (kind === "put" && r.status < 300) stats.putBytes += Number(req.headers["content-length"] || 0);
    if (kind === "get") stats.getBytes += body.length;
    console.log(`SKINTEST ${kind} ${req.method} ${url.pathname.slice(0, 22)} -> ${r.status} ${body.length}B`);
    res.writeHead(r.status, Object.fromEntries(r.headers));
    res.end(body);
  } catch (e) {
    console.log(`SKINTEST error ${e && e.message}`);
    res.writeHead(500, { "content-type": "application/json" });
    res.end(JSON.stringify({ error: "internal" }));
  }
});
server.listen(Number(arg("--port", "0")), arg("--bind", "127.0.0.1"), () => {
  const a = server.address();
  console.log(`SKINTEST listening ${a.address}:${a.port}`);
});
