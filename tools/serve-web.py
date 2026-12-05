"""Static server for the browser build (repository root as document root, `.wasm` served as application/wasm).

Usage: python tools/serve-web.py [port] [--legacy]   then open http://127.0.0.1:8765/web/

- `x.wasm.gz` (or any `x.ext.gz`) next to a file is served with `Content-Encoding: gzip` when the client accepts it
  (`tools/build-web.ps1` writes it for the wasm); text files without a sidecar are gzipped on the fly.
- Cache: the game files (`packs/*/game/**`) are immutable for an hour; the page, the wasm/JS and the manifests are
  revalidated each time (ETag/Last-Modified -> 304), so a rebuild is seen at once.
- `GET /__stats` returns the request counters (requests, 404, bytes sent, per top folder), `GET /__stats/reset` zeroes them.
- `Range: bytes=...` is served (206, 416): the `.xpk` pack archives are read in byte ranges (`?pack=<url of a .xpk>`).
  `/__stats` also counts the ranged requests (`ranged`) and their bytes.
- `--legacy`: the old behaviour (no cache, no compression), to measure a "before".
"""
import gzip
import http.server
import json
import os
import sys
import threading
from functools import partial
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LEGACY = "--legacy" in sys.argv
PKG = sys.argv[sys.argv.index("--pkg") + 1] if "--pkg" in sys.argv else None
TEXT = (".html", ".js", ".json", ".toml", ".rhai", ".css", ".svg", ".txt", ".mjs")
# game files that still shrink (models, animations, effects; textures/PNG are already compressed)
BINARY = (".glb", ".mdl", ".pap", ".avfx", ".sklb", ".tmb", ".lgb", ".eid", ".mtrl", ".tex", ".atex")
GZ_CACHE = {}
LOCK = threading.Lock()
STATS = {"requests": 0, "status": {}, "bytes": 0, "paths": {}}


def count(status, nbytes, path):
    top = "/".join(path.split("?")[0].split("/")[:3])
    with LOCK:
        STATS["requests"] += 1
        STATS["status"][str(status)] = STATS["status"].get(str(status), 0) + 1
        STATS["bytes"] += nbytes
        STATS["paths"][top] = STATS["paths"].get(top, 0) + 1


class Handler(http.server.SimpleHTTPRequestHandler):
    protocol_version = "HTTP/1.1"  # keep-alive: thousands of small game files without one connection each
    extensions_map = {**http.server.SimpleHTTPRequestHandler.extensions_map, ".wasm": "application/wasm", ".js": "text/javascript"}
    _status = 0

    def log_message(self, *a):
        pass

    def translate_path(self, path):
        # `--pkg <dir>`: /web/pkg/ comes from another folder (a measurement build that must not touch web/pkg)
        p = path.split("?")[0]
        if PKG and p.startswith("/web/pkg/"):
            return str(Path(PKG) / p[len("/web/pkg/"):].replace("/", os.sep))
        return super().translate_path(path)

    def log_request(self, code="-", size="-"):
        if not self.path.startswith("/__stats"):
            count(int(code), 0, self.path)
            if str(code) == "404":
                with LOCK:
                    STATS.setdefault("missing", []).append(self.path.split("?")[0])

    def send_response(self, code, message=None):
        self._status = code
        super().send_response(code, message)

    def end_headers(self):
        p = self.path.split("?")[0]
        self.send_header("Accept-Ranges", "bytes")
        if LEGACY:
            self.send_header("Cache-Control", "no-store")
        elif "/game/" in p or "/players/" in p:
            self.send_header("Cache-Control", "public, max-age=3600, immutable")
        else:
            self.send_header("Cache-Control", "no-cache")
        super().end_headers()

    def do_GET(self):
        p = self.path.split("?")[0]
        if p == "/__stats":
            body = json.dumps(STATS).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if p == "/__stats/reset":
            with LOCK:
                STATS.clear()
                STATS.update({"requests": 0, "status": {}, "bytes": 0, "paths": {}})
            self.send_response(200)
            self.send_header("Content-Length", "2")
            self.end_headers()
            self.wfile.write(b"ok")
            return
        super().do_GET()

    def send_head(self):
        # sidecar .gz, else on-the-fly gzip of small text files; otherwise the stock behaviour
        path = self.translate_path(self.path)
        ae = self.headers.get("Accept-Encoding", "")
        if self.headers.get("Range") and os.path.isfile(path):
            return self._serve_range(path)
        if not LEGACY and "gzip" in ae and os.path.isfile(path) and not self.headers.get("Range"):
            gz = path + ".gz"
            if os.path.isfile(gz) and os.path.getmtime(gz) >= os.path.getmtime(path):
                return self._serve_gz(path, open(gz, "rb"), os.path.getsize(gz))
            if path.endswith(TEXT + BINARY) and os.path.getsize(path) < 80_000_000:
                import io
                key = (path, os.path.getmtime(path))
                data = GZ_CACHE.get(key)
                if data is None:
                    data = GZ_CACHE[key] = gzip.compress(Path(path).read_bytes(), 4)
                return self._serve_gz(path, io.BytesIO(data), len(data))
        return super().send_head()

    def _serve_range(self, path):
        """`Range: bytes=a-b`, `bytes=a-`, `bytes=-n` (one range): 206 with Content-Range, 416 when outside the file.
        The `.xpk` archives (docs/tech/pack-format.md) are read this way by the browser. The bytes are served as they are
        (no gzip: the archive is already compressed, and a range of a gzip stream would be meaningless)."""
        import io
        import re
        size = os.path.getsize(path)
        m = re.fullmatch(r"bytes=(\d*)-(\d*)", self.headers.get("Range", "").strip())
        if not m or (m.group(1) == "" and m.group(2) == ""):
            return super().send_head()  # not a range we understand (multi-range...): the whole file, as the RFC allows
        if m.group(1) == "":  # suffix: the last n bytes
            n = int(m.group(2))
            start, end = max(0, size - n), size - 1
        else:
            start = int(m.group(1))
            end = min(int(m.group(2)), size - 1) if m.group(2) else size - 1
        if start >= size or start > end:
            self.send_response(416)
            self.send_header("Content-Range", f"bytes */{size}")
            self.send_header("Content-Length", "0")
            self.end_headers()
            return None
        with open(path, "rb") as f:
            f.seek(start)
            data = f.read(end - start + 1)
        with LOCK:
            STATS["ranged"] = STATS.get("ranged", 0) + 1
        self.send_response(206)
        self.send_header("Content-Type", self.guess_type(path))
        self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        return io.BytesIO(data)

    def _serve_gz(self, path, f, size):
        mtime = os.path.getmtime(path)
        ims = self.headers.get("If-Modified-Since")
        from email.utils import formatdate, parsedate_to_datetime
        if ims:
            try:
                if parsedate_to_datetime(ims).timestamp() >= int(mtime):
                    self.send_response(304)
                    self.end_headers()
                    f.close()
                    return None
            except Exception:
                pass
        self.send_response(200)
        self.send_header("Content-Type", self.guess_type(path))
        self.send_header("Content-Encoding", "gzip")
        self.send_header("X-Raw-Length", str(os.path.getsize(path)))
        self.send_header("Vary", "Accept-Encoding")
        self.send_header("Content-Length", str(size))
        self.send_header("Last-Modified", formatdate(mtime, usegmt=True))
        self.end_headers()
        return f

    def copyfile(self, source, outputfile):
        data = source.read()
        ext = os.path.splitext(self.path.split("?")[0])[1] or "-"
        with LOCK:
            STATS["bytes"] += len(data)
            e = STATS.setdefault("ext", {}).setdefault(ext, [0, 0])
            e[0] += 1
            e[1] += len(data)
            if "/game/" in self.path:
                STATS.setdefault("served", []).append(self.path.split("?")[0])
        outputfile.write(data)


if __name__ == "__main__":
    nums = [a for a in sys.argv[1:] if a.isdigit() and sys.argv[sys.argv.index(a) - 1] != "--pkg"]
    port = int(nums[0]) if nums else 8765
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", port), partial(Handler, directory=str(ROOT)))
    print(f"serving {ROOT} on http://127.0.0.1:{port}/web/" + (" (legacy)" if LEGACY else ""))
    srv.serve_forever()
