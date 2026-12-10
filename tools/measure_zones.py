"""Measures named zones (forehead, cheek, iris, hair, white cloth) of the head board: game capture against the sim render.

    python tools/measure_zones.py --tag lot10_avant                    # table game / sim / difference, per role
    python tools/measure_zones.py --tag lot10_apres --before lot10_avant   # adds the change of the sim since another tag
    python tools/measure_zones.py --tag lot10_avant --overlay out.png      # draws the boxes on the 16 vignettes (check)

Reads the pieces of `tools/player_board.py` (`captures/assembler-vs-game/lot3_<tag>/<role>_head_front.png`) and the game
captures cropped by `tools/player_board_crops.json` ('head' box, `--ref-dir`, read only). Zones are in
`tools/player_board_zones.json`, fixed once (not tuned afterwards). Each zone value is the per-channel MEDIAN of its box.

Warning: the lighting of the captures is the game's (sun, clouds, post), the sim's is its own measured exposure, so the raw
RGB differ by a common factor that is not a defect. The RATIOS inside one picture (iris / cheek, cheek / white cloth, hair /
cheek, cheek R/G and B/G) cancel the common light and are what to read first; the raw values come second.
Output: a text table on stdout, and `--json` writes the values (for `--before`).
"""
import argparse
import json
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

sys.path.insert(0, str(Path(__file__).resolve().parent))
import player_board as pb  # noqa: E402

ROOT = Path(__file__).resolve().parents[1]
TILE = (400, 500)
ZONES = ["front", "joue", "iris", "cheveux", "blanc"]


IRIS_PAD = 4  # the iris box is an eye box (the picked boxes are a few pixels wide): grown by this many pixels each side
IRIS_KEEP = 0.25  # and only the most saturated quarter of its pixels counts (the iris is more saturated than lid, lash and sclera)


def med(im, box, zone=None):
    if box is None:
        return None
    x0, y0, x1, y1 = box
    if zone == "iris":
        x0, y0, x1, y1 = x0 - IRIS_PAD, y0 - IRIS_PAD, x1 + IRIS_PAD, y1 + IRIS_PAD
    a = np.asarray(im.crop((x0, y0, x1, y1)).convert("RGB"), dtype=np.float32).reshape(-1, 3)
    if zone == "iris":
        sat = (a.max(axis=1) - a.min(axis=1)) / np.maximum(a.max(axis=1), 1.0)
        a = a[sat >= np.quantile(sat, 1.0 - IRIS_KEEP)]
    return [float(v) for v in np.median(a, axis=0)]


def load(out, ref_dir, crops, tag, role):
    g = pb.crop_ref(ref_dir, crops[role], "head", TILE)
    s = Image.open(Path(out) / f"lot3_{tag}" / f"{role}_head_front.png").convert("RGB").resize(TILE, Image.LANCZOS)
    return g, s


def lum(c):
    return 0.2989 * c[0] + 0.5866 * c[1] + 0.1145 * c[2]


def measure(out, ref_dir, crops, zones, tag, roles):
    res = {}
    for r in roles:
        g, s = load(out, ref_dir, crops, tag, r)
        res[r] = {z: {"game": med(g, zb["game"], z), "sim": med(s, zb["sim"], z)} for z, zb in zones[r].items()}
    return res


def ratios(rz):
    """(name, game, sim) ratios inside one picture: they do not depend on the common light."""
    out = []
    def one(name, f):
        vals = []
        for k in ("game", "sim"):
            try:
                vals.append(f(k))
            except (TypeError, KeyError, ZeroDivisionError):
                vals.append(None)
        out.append((name, *vals))
    one("iris/joue (lum)", lambda k: lum(rz["iris"][k]) / lum(rz["joue"][k]))
    one("cheveux/joue (lum)", lambda k: lum(rz["cheveux"][k]) / lum(rz["joue"][k]))
    one("joue/blanc (lum)", lambda k: lum(rz["joue"][k]) / lum(rz["blanc"][k]))
    one("joue R/G", lambda k: rz["joue"][k][0] / rz["joue"][k][1])
    one("joue B/G", lambda k: rz["joue"][k][2] / rz["joue"][k][1])
    one("front R/G", lambda k: rz["front"][k][0] / rz["front"][k][1])
    one("front B/G", lambda k: rz["front"][k][2] / rz["front"][k][1])
    return out


def fmt(c):
    return "   -   " if c is None else f"{c[0]:3.0f},{c[1]:3.0f},{c[2]:3.0f}"


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--tag", required=True)
    ap.add_argument("--before", default=None, help="another tag: adds the sim value of that run and the change")
    ap.add_argument("--roles", default=",".join(pb.ROLES))
    ap.add_argument("--out", default=str(ROOT / "captures" / "assembler-vs-game"))
    ap.add_argument("--ref-dir", default=str(ROOT.parent / "ref" / "persos_jeu"))
    ap.add_argument("--crops", default=str(ROOT / "tools" / "player_board_crops.json"))
    ap.add_argument("--zones", default=str(ROOT / "tools" / "player_board_zones.json"))
    ap.add_argument("--overlay", default=None)
    ap.add_argument("--json", default=None)
    a = ap.parse_args()
    roles = a.roles.split(",")
    crops = json.loads(Path(a.crops).read_text(encoding="utf-8"))
    zones = json.loads(Path(a.zones).read_text(encoding="utf-8"))
    if a.overlay:
        sheet = Image.new("RGB", (TILE[0] * 4, TILE[1] * 4), (0, 0, 0))
        for i, r in enumerate(roles):
            g, s = load(a.out, a.ref_dir, crops, a.tag, r)
            for j, im in enumerate((g, s)):
                d = ImageDraw.Draw(im)
                for z, zb in zones[r].items():
                    b = zb["game" if j == 0 else "sim"]
                    if b:
                        d.rectangle(b, outline=(255, 0, 255))
                        d.text((b[0], b[1] - 11), z[:2], fill=(255, 255, 0))
                d.text((4, 4), f"{r} {'game' if j == 0 else 'sim'}", fill=(255, 255, 255))
                sheet.paste(im, ((i % 2) * 2 * TILE[0] + j * TILE[0], (i // 2) * TILE[1]))
        sheet.save(a.overlay)
        print("overlay written to", a.overlay)
        return
    now = measure(a.out, a.ref_dir, crops, zones, a.tag, roles)
    before = measure(a.out, a.ref_dir, crops, zones, a.before, roles) if a.before else None
    if a.json:
        Path(a.json).write_text(json.dumps(now, indent=1), encoding="utf-8")
    print("zone medians, R,G,B of 0-255. diff = sim - game, in % of the game value (per channel)")
    for r in roles:
        print(f"\n== {r}")
        print(f"{'zone':9} {'game':>12} {'sim':>12} {'diff %':>16}" + (f" {'sim before':>12} {'change %':>16}" if before else ""))
        for z, v in now[r].items():
            g, s = v["game"], v["sim"]
            d = "   -   " if g is None or s is None else ",".join(f"{(s[c] - g[c]) / max(g[c], 1) * 100:+4.0f}" for c in range(3))
            line = f"{z:9} {fmt(g):>12} {fmt(s):>12} {d:>16}"
            if before and before[r][z]["sim"] is not None and s is not None:
                b = before[r][z]["sim"]
                line += f" {fmt(b):>12} " + ",".join(f"{(s[c] - b[c]) / max(b[c], 1) * 100:+4.0f}" for c in range(3))
            print(line)
        print("ratios (game / sim; read these first)")
        for name, gv, sv in ratios(now[r]):
            if gv is not None and sv is not None:
                print(f"  {name:20} {gv:6.2f} {sv:6.2f}  sim/game {sv / gv:5.2f}")


if __name__ == "__main__":
    main()
