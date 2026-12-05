#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Generates packs/<pack>/phases/<p>/hud_timeline.toml (rows of the HUD Timeline) from a cactbot timeline.

cactbot decides WHICH rows exist (one per `Ability { id: ... }` line of its timeline, commented-out syncs included);
the sim decides WHEN: each row is matched to the use of the same action in the journal of `xivsim-cli run --phase <p>`
(8 bots) and takes the sim's snapshot instant and cast time. cactbot lines with no equivalent in the journal are not
invented: they are listed in the report and left out of the files.

Nothing of cactbot is copied but the ability ids and the section headings used to cut the phases (facts); the files carry a
provenance header. cactbot is Apache-2.0 (https://github.com/OverlayPlugin/cactbot/blob/main/LICENSE).

Usage (by hand; no path of a machine is written in the repository):
  python tools/hud_timeline/gen_hud_timeline.py --cactbot <the_epic_of_alexander.txt> --pack packs/tea \
      --cli target-t1/debug/xivsim-cli.exe --source-note "OverlayPlugin/cactbot main, fetched 2026-12-05" \
      --phase "p1=Phase 1" --phase "p2=Transition 1,Phase 2" --phase "p3=Transition 2,Phase 3,Transition 3" \
      --phase "p4=Phase 4" --report report.md [--seeds 0,1,2,3] [--workdir DIR] [--dry-run]

--phase ID=HEAD[,HEAD...] : the `### heading` comments of the cactbot file containing one of the HEADs belong to the pack
phase ID (a heading that matches nothing keeps the previous phase; lines before the first match are dropped). The id "skip" names
sections to drop (a phase the pack does not play), e.g. --phase "skip=Phase 1.5". Order matters: the LAST id whose HEAD is
contained in a heading wins, so give the dropped ones last.
"""
from __future__ import annotations

import argparse
import hashlib
import itertools
import json
import re
import statistics
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

LINE = re.compile(r'^\s*(\d+(?:\.\d+)?)\s+"([^"]*)"(.*)$')
ABILITY = re.compile(r'#?\s*Ability\s*\{[^}]*?id:\s*"([^"]+)"[^}]*?source:\s*"([^"]*)"')
CLUSTER_GAP = 0.5      # effects of one aid closer than this are one use (targets, entities)
CAST_SLACK = 0.5       # |cast start + cast - effect| allowed to pair a cast with its effect (the effect may be journaled under another caster)
TOL = 8.0              # largest distance (s) between a cactbot line and its sim use once the phase offset is removed
VARY = 0.05            # seconds: a snapshot that moves more than this between seeds is "choice dependent"


def expand_id(pat: str) -> list[int]:
    """'482[BC]' -> [0x482B, 0x482C]; plain hex -> itself."""
    parts = re.split(r"(\[[0-9A-Fa-f]+\])", pat)
    opts = [[c for c in p[1:-1]] if p.startswith("[") else [p] for p in parts if p]
    return [int("".join(c), 16) for c in itertools.product(*opts)]


def parse_cactbot(path: Path, phases: dict[str, list[str]]):
    """-> {phase: [(t, name, [aids], source_name)]} in file order."""
    out: dict[str, list] = {p: [] for p in phases}
    cur = None
    for raw in path.read_text(encoding="utf8").splitlines():
        if raw.startswith("###"):
            for p, heads in phases.items():
                if any(h in raw for h in heads):
                    cur = p
            continue
        m = LINE.match(raw)
        if not m or cur is None:
            continue
        t, name, rest = float(m.group(1)), m.group(2), m.group(3)
        if name.startswith("--"):
            continue
        a = ABILITY.search(rest)
        if not a:
            out[cur].append((t, name, [], ""))
            continue
        out[cur].append((t, name, expand_id(a.group(1)), a.group(2).strip()))
    return out


def run_journal(cli: str, pack: Path, phase: str, seed: int, dest: Path) -> Path:
    j = dest / f"{phase}.s{seed}.jsonl"
    if not j.exists():
        r = subprocess.run([cli, "run", str(pack), "--phase", phase, "--seed", str(seed), "--journal", str(j), "--quiet"],
                           capture_output=True, text=True)
        if not j.exists():
            sys.exit(f"run {phase} seed {seed} failed: {r.stdout[-300:]} {r.stderr[-300:]}")
    return j


def read_uses(j: Path):
    """Boss uses from a journal: [(t, aid, oid, cast_s, kind)] one per cluster of effects of an aid, plus casts that never
    resolved (kind 'cast-end')."""
    eff: dict[int, list] = {}
    casts: list = []
    for line in j.open(encoding="utf8"):
        if '"ev":"action_effect"' not in line and '"ev":"cast_started"' not in line:
            continue
        d = json.loads(line)
        src = d["src"].split("#")[0]
        try:
            oid = int(src, 16)
        except ValueError:
            continue  # a player seat
        if d["ev"] == "action_effect":
            eff.setdefault(d["aid"], []).append((d["t"], oid))
        else:
            casts.append((d["t"], d["aid"], oid, d["cast"]))
    uses = []
    paired = set()
    for aid, evs in eff.items():
        evs.sort()
        start = 0
        for i in range(1, len(evs) + 1):
            if i == len(evs) or evs[i][0] - evs[i - 1][0] > CLUSTER_GAP:
                t0, oid = evs[start]
                cast = 0.0
                for k, (ct, ca, co, cd) in enumerate(casts):
                    if ca == aid and abs(ct + cd - t0) <= CAST_SLACK and k not in paired:
                        cast = cd
                        paired.add(k)
                        break
                uses.append((t0, aid, oid, cast, "effect"))
                start = i
    for k, (ct, ca, co, cd) in enumerate(casts):
        if k not in paired and ca not in eff:
            uses.append((ct + cd, ca, co, cd, "cast-end"))
        elif k not in paired:
            # a cast of an aid that has effects elsewhere: keep it only when no effect sits at its end
            if not any(abs(e[0] - (ct + cd)) <= CAST_SLACK for e in eff[ca]):
                uses.append((ct + cd, ca, co, cd, "cast-end"))
    uses.sort()
    return uses


def mode_offset(lines, uses) -> float:
    diffs = [t - u[0] for (t, _, aids, _) in lines if aids for u in uses if u[1] in aids]
    if not diffs:
        return 0.0
    bins: dict[int, int] = {}
    for d in diffs:
        bins[round(d / 2.0)] = bins.get(round(d / 2.0), 0) + 1
    best = max(bins, key=lambda b: (bins[b], -abs(b)))
    near = [d for d in diffs if abs(d - best * 2.0) <= 2.5]
    return statistics.median(near)


def match(lines, uses):
    """-> (anchor, [(line, use|None)])"""
    anchor = mode_offset(lines, uses)
    res = []
    for _ in range(3):
        used: set[int] = set()
        got: dict[int, tuple | None] = {}
        groups: dict[frozenset, list] = {}
        for i, ln in enumerate(lines):
            got[i] = None
            if ln[2]:
                groups.setdefault(frozenset(ln[2]), []).append(i)
        for aids, idx in sorted(groups.items(), key=lambda g: min(lines[i][0] for i in g[1])):
            idx.sort(key=lambda i: lines[i][0])
            cand = [k for k, u in enumerate(uses) if u[1] in aids and k not in used]
            # monotone alignment (the n-th use of an action answers the n-th line of it), best total closeness
            n, m = len(idx), len(cand)
            score = [[0.0] * (m + 1) for _ in range(n + 1)]
            for i in range(n - 1, -1, -1):
                for j in range(m - 1, -1, -1):
                    d = abs(lines[idx[i]][0] - uses[cand[j]][0] - anchor)
                    take = (TOL + 1 - d) + score[i + 1][j + 1] if d <= TOL else -1.0
                    score[i][j] = max(take, score[i + 1][j], score[i][j + 1])
            i = j = 0
            while i < n and j < m:
                d = abs(lines[idx[i]][0] - uses[cand[j]][0] - anchor)
                if d <= TOL and score[i][j] == (TOL + 1 - d) + score[i + 1][j + 1]:
                    got[idx[i]] = uses[cand[j]]
                    used.add(cand[j])
                    i += 1
                    j += 1
                elif score[i][j] == score[i + 1][j]:
                    i += 1
                else:
                    j += 1
        res = [(lines[i], got[i]) for i in sorted(got, key=lambda i: lines[i][0])]
        mm = [ln[0] - u[0] for ln, u in res if u]
        if mm:
            anchor = statistics.median(mm)
    return anchor, res


def locale_has(pack: Path, aid: int) -> bool:
    f = pack / "locales" / "game.en.toml"
    if not f.is_file():
        return False
    return aid in {int(k) for k in tomllib.loads(f.read_text(encoding="utf8")).get("Action", {})}


def fmt(x: float) -> str:
    s = f"{x:.4f}".rstrip("0")
    return s + "0" if s.endswith(".") else s


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--cactbot", required=True, type=Path)
    ap.add_argument("--pack", required=True, type=Path)
    ap.add_argument("--cli", required=True)
    ap.add_argument("--phase", action="append", required=True)
    ap.add_argument("--source-note", default="")
    ap.add_argument("--cactbot-name", help="original name of the cactbot file for the provenance header (default: the local file name)")
    ap.add_argument("--seeds", default="0,1,2,3")
    ap.add_argument("--workdir", type=Path)
    ap.add_argument("--report", type=Path)
    ap.add_argument("--dry-run", action="store_true")
    a = ap.parse_args()

    phases = {}
    for p in a.phase:
        k, _, v = p.partition("=")
        phases[k.strip()] = [h.strip() for h in v.split(",")]
    manifest = tomllib.loads((a.pack / "pack.toml").read_text(encoding="utf8"))
    pdirs = {p["id"]: p["dir"] for p in manifest.get("phase", [])}
    seeds = [int(s) for s in a.seeds.split(",")]
    work = a.workdir or Path(tempfile.mkdtemp(prefix="hudtl_"))
    work.mkdir(parents=True, exist_ok=True)
    cb_bytes = a.cactbot.read_bytes()
    cb_sha = hashlib.sha256(cb_bytes).hexdigest()[:16]
    parsed = parse_cactbot(a.cactbot, phases)

    report = ["| phase | cactbot t | cactbot name | aid | sim snapshot | cast_s | cactbot - sim | residual | seeds | basis |", "|---|---|---|---|---|---|---|---|---|---|"]
    left = []
    summary = []
    fallback = set()
    for ph, lines in parsed.items():
        if ph == "skip":
            continue  # sections dropped on purpose (--phase "skip=Phase 1.5")
        uses0 = read_uses(run_journal(a.cli, a.pack, ph, seeds[0], work), )
        anchor, res = match(lines, uses0)
        # other seeds: same anchor, same assignment rule
        others = []
        for s in seeds[1:]:
            us = read_uses(run_journal(a.cli, a.pack, ph, s, work))
            an, rs = match(lines, us)
            others.append({id(ln): u for ln, u in rs})
        rows = []
        resid = []
        for ln, u in res:
            t, name, aids, srcname = ln
            if u is None:
                why = "no action id in cactbot (name only)" if not aids else "no use of this action in the sim journal"
                left.append((ph, t, name, ",".join(f"{x:04X}" for x in aids), why))
                continue
            vary = []
            for o in others:
                ou = o.get(id(ln))
                vary.append(None if ou is None else round(ou[0] - u[0], 2))
            changed = any(v is None or abs(v) > VARY for v in vary)
            diff = t - u[0]
            resid.append(diff - anchor)
            rows.append((u, aids, t, name, changed))
            report.append(f"| {ph} | {t:.1f} | {name} | {u[1]} | {u[0]:.3f} | {u[3]:g} | {diff:+.2f} | {diff - anchor:+.2f} | "
                          + ("varies " + ",".join("-" if v is None else f"{v:+.2f}" for v in vary) if changed else "fixed") + " | " + ("effect" if u[4] == "effect" else "cast end") + " |")
        rows.sort(key=lambda r: r[0][0])
        if resid:
            summary.append((ph, len(rows), anchor, max(abs(x) for x in resid), statistics.median(abs(x) for x in resid)))
        out = [f"# HUD Timeline of phase {ph}: the rows of the Timeline widget (docs/PACK_GUIDE.md, hud_timeline.toml).",
               "# GENERATED by tools/hud_timeline/gen_hud_timeline.py, do not edit by hand.",
               f"# Which actions: ability ids and order of the cactbot timeline {a.cactbot_name or a.cactbot.name} (sha256 {cb_sha}, Apache-2.0,"
               f" https://github.com/OverlayPlugin/cactbot){'; ' + a.source_note if a.source_note else ''}.",
               f"# When: snapshot (action effect) and cast time of the same action in the journal of `xivsim-cli run {a.pack.as_posix()} --phase {ph}"
               f" --seed {seeds[0]}` (8 bots); t = snapshot in phase seconds (journal field t, the HUD clock, not pt = pull_offset + t), the cast runs from t - cast_s to t.",
               f"# cactbot phase offset (cactbot t - sim t, median): {anchor:+.2f} s. Comments: cactbot instant, then 'varies' if the instant moves with the choices (seeds {a.seeds}).",
               "row = ["]
        for (u, aids, t, name, changed) in rows:
            t0, aid, oid, cast, kind = u
            alt = [x for x in aids if x != aid]
            fields = [f"t = {fmt(t0)}", f"aid = {aid}"]
            if alt:
                fields.append(f"alt = [{', '.join(map(str, alt))}]")
            fields.append(f"source = 0x{oid:X}")
            if cast:
                fields.append(f"cast_s = {fmt(cast)}")
            for x in [aid] + alt:
                if not locale_has(a.pack, x):
                    fallback.add((x, name))
            if not locale_has(a.pack, aid):
                fields.append('name = "' + name.replace('"', "'") + '"')
            out.append("  { " + ", ".join(fields) + " },  # cactbot " + f"{t:.1f}" + (" varies" if changed else "") + ("" if kind == "effect" else " (cast end, no effect in the journal)"))
        out.append("]")
        dest = a.pack / pdirs[ph] / "hud_timeline.toml"
        if not a.dry_run:
            dest.write_text("\n".join(out) + "\n", encoding="utf8", newline="\n")
        print(f"{ph}: {len(rows)} rows -> {dest}")

    rep = ["# cactbot vs sim", "", "## Summary", "", "| phase | rows | offset | max abs residual | median abs residual |", "|---|---|---|---|---|"]
    rep += [f"| {p} | {n} | {an:+.2f} | {mx:.2f} | {md:.2f} |" for p, n, an, mx, md in summary]
    rep += ["", "## Rows", ""] + report + ["", "## cactbot lines left out", "", "| phase | t | name | ids | reason |", "|---|---|---|---|---|"]
    rep += [f"| {p} | {t:.1f} | {n} | {i} | {w} |" for p, t, n, i, w in left]
    rep += ["", "## ids without a game name in the locale files (cactbot name kept as fallback)", ""]
    rep += [f"- {x}: {n}" for x, n in sorted(fallback)]
    text = "\n".join(rep) + "\n"
    if a.report:
        a.report.write_text(text, encoding="utf8")
    else:
        print(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
