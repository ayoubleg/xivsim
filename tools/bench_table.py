"""Table of the bench results (docs/tech/perf.md): one row per case (median over the passes, min..max of the average frame).

    python tools/bench_table.py [results dir] [tag prefix]
"""
import glob, json, os, re, statistics, sys

d = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "target-bench", "results")
tag = sys.argv[2] if len(sys.argv) > 2 else ""
cases = {}
for f in sorted(glob.glob(os.path.join(d, tag + "*.json"))):
    m = re.match(r"(.*)-pass(\d+)\.json", os.path.basename(f))
    if not m:
        continue
    cases.setdefault(m.group(1), []).append(json.load(open(f)))

def med(runs, key, sub="steady"):
    return statistics.median(r[sub][key] for r in runs)

print("| case | n | frame avg ms (min..max) | fps | p50 | p95 | p99 | worst | session | sync | ui sys | load worst | first_view s |")
print("|---|---|---|---|---|---|---|---|---|---|---|---|---|")
for k, runs in cases.items():
    avgs = [r["steady"]["avg_ms"] for r in runs]
    fv = statistics.median(r["marks_ms"].get("first_view", 0) for r in runs) / 1000
    print(f"| {k} | {len(runs)} | {statistics.median(avgs):.2f} ({min(avgs):.2f}..{max(avgs):.2f}) | {1000/statistics.median(avgs):.0f} | "
          f"{med(runs,'p50_ms'):.2f} | {med(runs,'p95_ms'):.2f} | {med(runs,'p99_ms'):.2f} | {med(runs,'worst_ms'):.1f} | "
          f"{med(runs,'session_ms'):.3f} | {med(runs,'sync_ms'):.3f} | {med(runs,'ui_systems_ms'):.3f} | {med(runs,'worst_ms','load'):.0f} | {fv:.1f} |")
