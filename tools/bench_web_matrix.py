"""Web bench matrix (docs/tech/perf.md): tools/bench_web.py over phases x themes x sizes, N passes, one JSON per run in <out dir>.

    python tools/bench_web_matrix.py <out dir> <tag> [passes] [port]
"""
import os, subprocess, sys
out, tag = sys.argv[1], sys.argv[2]
passes = int(sys.argv[3]) if len(sys.argv) > 3 else 2
port = sys.argv[4] if len(sys.argv) > 4 else "8791"
os.makedirs(out, exist_ok=True)
cases = [(p, t, "1920x1080") for t in ("ffxiv", "strike") for p in (1, 2, 3, 4)] + [(2, "ffxiv", "3840x2160"), (4, "ffxiv", "3840x2160")]
for n in range(1, passes + 1):
    for p, t, s in cases:
        f = os.path.join(out, f"{tag}-p{p}-{t}-{s}-pass{n}.json")
        if os.path.exists(f):
            continue
        r = subprocess.run([sys.executable, os.path.join(os.path.dirname(__file__), "bench_web.py"), f, "--port", port, "--phase", str(p),
                            "--theme", t, "--size", s, "--secs", "15", "--warm", "40", "--timeout", "240"], capture_output=True, text=True)
        print((r.stdout.strip().splitlines() or ["?"])[-1], flush=True)
