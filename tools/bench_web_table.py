"""Table of the web bench results (tools/bench_web.py): median over the passes.

    python tools/bench_web_table.py <results dir> <tag>
"""
import glob, json, os, re, statistics as st, sys

d, tag = sys.argv[1], sys.argv[2]
cases = {}
for f in sorted(glob.glob(os.path.join(d, tag + "-*.json"))):
    m = re.match(r"(.*)-pass(\d+)\.json", os.path.basename(f))
    r = json.load(open(f))
    if m and "bench" in r:
        cases.setdefault(m.group(1), []).append(r)
print("| case | n | frame avg ms (min..max) | fps | p50 | p95 | p99 | worst | session | sync | ui sys | first_view s | arena s | models s | JS heap MB | wasm MB |")
print("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|")
for k, runs in cases.items():
    s = lambda key: st.median(r["bench"]["steady"][key] for r in runs)
    mk = lambda key: st.median(r["bench"]["marks_ms"].get(key, 0) for r in runs) / 1000
    avgs = [r["bench"]["steady"]["avg_ms"] for r in runs]
    heap = st.median((r.get("memory") or {}).get("js_heap_mb") or 0 for r in runs)
    wasm = st.median((r.get("memory") or {}).get("wasm_mb") or 0 for r in runs)
    print(f"| {k} | {len(runs)} | {st.median(avgs):.1f} ({min(avgs):.1f}..{max(avgs):.1f}) | {1000/st.median(avgs):.0f} | {s('p50_ms'):.1f} | {s('p95_ms'):.1f} | {s('p99_ms'):.1f} | "
          f"{s('worst_ms'):.0f} | {s('session_ms'):.2f} | {s('sync_ms'):.2f} | {s('ui_systems_ms'):.2f} | {mk('first_view'):.1f} | {mk('arena_loaded_last'):.1f} | {mk('model_last'):.1f} | {heap:.0f} | {wasm:.0f} |")
