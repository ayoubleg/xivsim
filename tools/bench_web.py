"""Web bench (docs/tech/perf.md): the same scenario as the native bench, in Chromium (Playwright for Python, WebGPU).

    python tools/serve-web.py 8765 --pkg target-bench\\web-pkg       (another terminal)
    python tools/bench_web.py <out.json> [--phase 2] [--theme ffxiv] [--size 1920x1080] [--secs 20] [--warm 8] [--port 8765]

Opens `/web/?pack=../packs/tea&phase=N&seat=spectate&no-ui-save&ui-theme=T&bench-out=web&bench-secs=S&bench-warm=W`, waits for the
`XIVSIM_BENCH_JSON {...}` console line written by crates/app/src/game/bench.rs, and adds what only the browser knows:
time to the first frame, bytes and requests of the load, JS heap and wasm memory. One JSON file per run.
"""
import argparse, json, sys, time
from playwright.sync_api import sync_playwright

ap = argparse.ArgumentParser()
ap.add_argument("out")
ap.add_argument("--phase", default="2")
ap.add_argument("--theme", default="ffxiv")
ap.add_argument("--size", default="1920x1080")
ap.add_argument("--secs", type=int, default=20)
ap.add_argument("--warm", type=int, default=8)
ap.add_argument("--port", type=int, default=8765)
ap.add_argument("--timeout", type=int, default=240)
ap.add_argument("--quality", default="2")
ap.add_argument("--headed", action="store_true")
ap.add_argument("--cdp-port", type=int, default=0)  # attach to an Edge started with this debugging port instead of Playwright's own launch
ap.add_argument("--extra", default="")  # more URL query, e.g. "read-seq&no-pace" (the load-time switches, perf.md)
ap.add_argument("--channel", default="msedge")  # headless "chromium" runs on SwiftShader (software); Edge uses the real GPU
a = ap.parse_args()
w, h = (int(x) for x in a.size.split("x"))
url = (f"http://127.0.0.1:{a.port}/web/?pack=..%2Fpacks%2Ftea&phase={a.phase}&seat=spectate&no-ui-save&ui-theme={a.theme}"
       f"&ui-quality={a.quality}&strat=lpdu&bench-out=web&bench-secs={a.secs}&bench-warm={a.warm}" + (f"&{a.extra}" if a.extra else ""))
res = {"url": url, "size": a.size}
with sync_playwright() as p:
    FLAGS = ["--enable-unsafe-webgpu", "--enable-gpu", "--ignore-gpu-blocklist", "--disable-background-timer-throttling",
             "--disable-renderer-backgrounding", "--disable-backgrounding-occluded-windows", "--disable-gpu-vsync", "--disable-frame-rate-limit"]
    if a.cdp_port:
        # Playwright's own launch (debugging pipe) closes at once on some setups: start Edge with a debugging port, then attach
        import subprocess, tempfile, urllib.request
        exe = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"
        proc = subprocess.Popen([exe, "--headless", f"--remote-debugging-port={a.cdp_port}", "--no-first-run", "--mute-audio",
                                 f"--user-data-dir={tempfile.mkdtemp(prefix='edgebench')}"] + FLAGS + ["about:blank"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        for _ in range(60):
            try:
                urllib.request.urlopen(f"http://127.0.0.1:{a.cdp_port}/json/version", timeout=1).read(); break
            except Exception:
                time.sleep(0.5)
        b = p.chromium.connect_over_cdp(f"http://127.0.0.1:{a.cdp_port}")
    else:
        b = p.chromium.launch(headless=not a.headed, channel=a.channel, args=FLAGS)
    ctx = b.new_context(viewport={"width": w, "height": h}, device_scale_factor=1)
    page = ctx.new_page()
    # keep the wasm linear memories: their size is the sim's own memory (not part of the JS heap)
    page.add_init_script("""(() => { const M = WebAssembly.Memory; window.__mems = [];
        WebAssembly.Memory = function(d) { const m = new M(d); window.__mems.push(m); return m; };
        WebAssembly.Memory.prototype = M.prototype;
        const grab = (r) => { const inst = r.instance || r; for (const v of Object.values(inst.exports)) if (v instanceof M) window.__mems.push(v); return r; };
        const I = WebAssembly.instantiate; WebAssembly.instantiate = async function(...a) { return grab(await I.apply(this, a)); };
        const S = WebAssembly.instantiateStreaming; WebAssembly.instantiateStreaming = async function(...a) { return grab(await S.apply(this, a)); }; })()""")
    cdp = ctx.new_cdp_session(page)
    cdp.send("Performance.enable")
    reqs = {"n": 0, "bytes": 0, "wasm_bytes": 0}
    def on_done(r):
        try:
            sz = r.sizes().get("responseBodySize", 0) + r.sizes().get("responseHeadersSize", 0)
        except Exception:
            sz = 0
        reqs["n"] += 1; reqs["bytes"] += sz
        if r.url.endswith(".wasm") or r.url.endswith(".wasm.gz"):
            reqs["wasm_bytes"] = sz
    page.on("requestfinished", on_done)
    # timeline of the requests: [start s, end s, body bytes, extension], summarised after the run (overlap = how parallel the load is)
    net, started = [], {}
    page.on("request", lambda r: started.__setitem__(r, time.time()))
    page.on("requestfinished", lambda r: net.append([round(started.get(r, time.time()) - t0, 3), round(time.time() - t0, 3), 0, r.url.rsplit(".", 1)[-1][:6]]))
    t0 = time.time(); got = {}
    tail = res.setdefault("console_tail", [])
    def on_msg(m):
        t = m.text
        tail.append(t[:220])
        del tail[:-12]
        if "XIVSIM_ARENA loaded" in t or "XIVSIM_MODEL " in t or "XIVSIM_ARENA shown" in t or "XIVSIM_FX level" in t:
            res.setdefault("load_lines", []).append([round(time.time() - t0, 1), t.split("%c", 3)[-1][:210] if "%c" in t else t[:210]])
        if "XIVSIM_MEM" in t:  # feature `memstat` build: live / peak Rust heap, wasm linear memory, CPU copies of assets, load stages
            res.setdefault("mem_lines", []).append(t[t.index("XIVSIM_MEM"):].split(" color:")[0][:200])
        if "XIVSIM_BENCH_JSON" in t:
            got["json"] = t[t.index("{"):]; got["at"] = time.time() - t0
        elif "XIVSIM_" in t and "ERROR" in t:
            res.setdefault("errors", []).append(t[:200])
    page.on("console", on_msg)
    page.on("pageerror", lambda e: res.setdefault("pageerrors", []).append(str(e)[:300]))
    res["browser"] = b.version
    page.goto(url)
    while "json" not in got and time.time() - t0 < a.timeout:
        page.wait_for_timeout(500)
    res["wall_s"] = round(time.time() - t0, 1)
    if "json" in got:
        res["bench"] = json.JSONDecoder().raw_decode(got["json"])[0]
    # memory: the JS heap and the wasm linear memory (what the page holds)
    try:
        res["memory"] = page.evaluate("""() => ({
            js_heap_mb: performance.memory ? performance.memory.usedJSHeapSize / 1048576 : null,
            nav: (() => { const n = performance.getEntriesByType('navigation')[0]; return n ? {dom_ms: n.domContentLoadedEventEnd} : null; })(),
            wasm_mb: (window.__mems || []).reduce((s, m) => Math.max(s, m.buffer.byteLength), 0) / 1048576})""")
        m = {x["name"]: x["value"] for x in cdp.send("Performance.getMetrics")["metrics"]}
        res["cdp"] = {k: m[k] for k in ("JSHeapUsedSize", "JSHeapTotalSize", "Nodes", "TaskDuration", "ScriptDuration") if k in m}
        res["resources"] = page.evaluate("""() => { const r = performance.getEntriesByType('resource');
            const wasm = r.find(e => e.name.includes('.wasm'));
            return {n: r.length, wasm_ms: wasm ? wasm.responseEnd - wasm.startTime : null, wasm_transfer: wasm ? wasm.transferSize : null,
                    wasm_decoded: wasm ? wasm.decodedBodySize : null, transfer_mb: r.reduce((s, e) => s + e.transferSize, 0) / 1048576}; }""")
    except Exception as e:
        res["memory_error"] = str(e)[:200]
    res["requests"] = reqs
    if net:
        ev = sorted([(x[0], 1) for x in net] + [(x[1], -1) for x in net]); cur = peak = 0; busy = 0.0; last = None
        for t, d in ev:
            if cur > 0 and last is not None:
                busy += t - last
            cur += d; peak = max(peak, cur); last = t
        by = {}
        for x in net:
            e = by.setdefault(x[3], [0, 0.0]); e[0] += 1; e[1] += x[1] - x[0]
        res["net_summary"] = {"requests": len(net), "peak_parallel": peak, "time_with_a_request_in_flight_s": round(busy, 1),
                              "sum_of_durations_s": round(sum(x[1] - x[0] for x in net), 1),
                              "by_ext": {k: [v[0], round(v[1], 1)] for k, v in sorted(by.items(), key=lambda kv: -kv[1][1])[:8]}}
    b.close()
    if a.cdp_port:
        proc.kill()
json.dump(res, open(a.out, "w"), indent=1)
print("ok" if "bench" in res else "NO RESULT", a.out, res.get("wall_s"))
