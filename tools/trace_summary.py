"""Summary of a Bevy Chrome trace (`--features trace`, `TRACE_CHROME=<file>`): total time per span name, per frame.

    python tools/trace_summary.py <trace.json> <from_ms> <to_ms> [top N]

Only spans that START between from_ms and to_ms (ms since the trace began, about the process start; pick the bench's
steady window: marks_ms.first_view + warm .. + secs) are counted. Prints, per span name: calls, total ms, ms per frame,
self ms per frame (total minus the children on the same thread), largest single span. Streams the file (can be GBs).
"""
import re, sys, collections

path, lo, hi = sys.argv[1], float(sys.argv[2]) * 1000, float(sys.argv[3]) * 1000
top = int(sys.argv[4]) if len(sys.argv) > 4 else 60
rx_ph = re.compile(r'"ph":"([BE])"')
rx_ts = re.compile(r'"ts":([0-9.]+)')
rx_tid = re.compile(r'"tid":(\d+)')
rx_name = re.compile(r'"name":"((?:[^"\\]|\\.)*)"')
rx_sys = re.compile(r'name=\\"([^"\\]+)\\"')
stacks = collections.defaultdict(list)  # tid -> [(name, ts, child_us)]
tot = collections.Counter(); selft = collections.Counter(); calls = collections.Counter(); worst = collections.Counter()
frames = 0
with open(path, "r", encoding="utf-8", errors="replace") as f:
    for line in f:
        m = rx_ph.search(line)
        if not m:
            continue
        ts = float(rx_ts.search(line).group(1)); tid = rx_tid.search(line).group(1)
        st = stacks[tid]
        if m.group(1) == "B":
            n = rx_name.search(line).group(1)
            if n.startswith("system: "):
                s = rx_sys.search(line)
                n = "system:" + (s.group(1) if s else n)
            elif n.startswith("system_commands: "):
                s = rx_sys.search(line)
                n = "cmds:" + (s.group(1) if s else n)
            st.append([n, ts, 0.0])
        elif st:
            n, t0, child = st.pop()
            d = ts - t0
            if st:
                st[-1][2] += d
            if lo <= t0 <= hi:
                tot[n] += d; selft[n] += d - child; calls[n] += 1; worst[n] = max(worst[n], d)
                if n == "frame" or n == "main_schedule" or n.endswith("Main"):
                    pass
                if n.startswith("schedule") and "Main" in n and tid == "0":
                    pass
fr = max(calls.get("schedule: name=Main", 0), 1)
print(f"frames (Main schedule runs) in window: {fr}")
print(f"{'ms/frame':>9} {'self/frame':>10} {'calls/fr':>8} {'worst ms':>9}  name")
for n, v in tot.most_common(top):
    print(f"{v/1000/fr:9.3f} {selft[n]/1000/fr:10.3f} {calls[n]/fr:8.1f} {worst[n]/1000:9.2f}  {n[:110]}")
