"""Board of the eight default players, assembled, one character per thumbnail, beside the game's own capture of the same role.

    python tools/player_board.py --tag avant            # the whole board (8 roles x 4 views), ~6 min
    python tools/player_board.py --tag test --roles mt,h1 --views full_front

Each view is rendered twice by the sim in P1's arena, spectator, 8 bots, same seed and instant: once with the role's model
(`--isolate <role>`) and once with no model at all (`--isolate none`, the empty plate). Everything else is the sim's own
path (the level's lights and environment cube, the exposure measured on the scene, the post chain), so the character is lit
exactly as in the fight. The character is then cut out by the difference of the two renders and set on a neutral grey.
The camera is fixed and relative to the character: the bearing is counted from its facing (0 = behind, 180 = in front),
the head views hang from its head bone (`--cam-head`). The game captures are cropped on the same role by `player_board_crops.json`
(boxes in the 1920 x 1080 capture; the folder is `--ref-dir`, read only).

Output (`--out`, default `captures/assembler-vs-game/`): `lot3_<tag>_full_a|b.png` (roles mt..h2 | m1..r2; game, front, three
quarters back) and `lot3_<tag>_head_a|b.png` (game, front, three quarters front), plus `lot3_<tag>/<role>_<view>.png`.
Needs the game folder (`XIVSIM_GAME_DIR`, from `.env`), the debug or release `xivsim` of `--exe`, Pillow and numpy. Windows are
opened with `--background`; the processes are killed by PID when they do not end; the work folder is removed at the end.
"""
import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

sys.path.insert(0, str(Path(__file__).resolve().parent))
from env import load_env  # noqa: E402

ROOT = Path(__file__).resolve().parents[1]
ROLES = ["mt", "ot", "h1", "h2", "m1", "m2", "r1", "r2"]
SIZE = (800, 1000)
GREY = (128, 128, 128)
# view: (bearing relative to the facing, pitch, distance, extra flags)
VIEWS = {
    "full_front": (180, 3, 4.2, ["--cam-height", "0.95"]),
    "full_back34": (35, 3, 4.2, ["--cam-height", "0.95"]),
    "head_front": (180, 0, 0.85, ["--cam-head", "0.02"]),
    "head_34": (145, 0, 0.85, ["--cam-head", "0.02"]),
}


def render(exe, role, who, view, out, work, game_dir, shadows=None):
    """One shot of the sim; `who` = the role to draw or `none`; `shadows` = value of `--gfx shadows=` (None: the setting's default)."""
    bearing, pitch, dist, extra = VIEWS[view]
    appdata = Path(work) / ("appdata_" + out.stem)
    appdata.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, APPDATA=str(appdata), XIVSIM_PLAYERS="assembled", XIVSIM_NO_CHARA_PACK="1", XIVSIM_GAME_DIR=game_dir)
    args = [str(exe), "--pack", "packs/tea", "--phase", "1", "--no-ui", "--hide-overlay", "--decor", "arena", "--seat", "spectate",
            "--cam-on", role, "--isolate", who, "--cam-bearing", str(bearing), "--cam-pitch", str(pitch), "--cam-dist", str(dist),
            *extra, *(["--gfx", f"shadows={shadows}"] if shadows is not None else []), "--size", f"{SIZE[0]}x{SIZE[1]}", "--shot", f"4:{out}", "--background", "--exit-after", "9"]
    p = subprocess.Popen(args, cwd=ROOT, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        p.wait(timeout=120)
    except subprocess.TimeoutExpired:
        p.kill()  # by PID, never by name
        p.wait()
    shutil.rmtree(appdata, ignore_errors=True)
    if not out.is_file():
        raise RuntimeError(f"no capture for {role} {who} {view}")


def matte(with_char, plate, no_shadow=None):
    """Character on grey: alpha from the difference of the two renders (closed, softened).

    With `no_shadow` (the character rendered with `--gfx shadows=0`) the alpha comes from that render, which holds no floor
    shadow, and the shadow the character casts is put back on the grey as a darkening factor (shadow map on / off), not as
    opaque floor-coloured pixels: the floor is masked in this view, but it was kept where the shadow made it differ from the plate."""
    full = np.asarray(Image.open(with_char).convert("RGB"), dtype=np.float32)
    a = np.asarray(Image.open(no_shadow or with_char).convert("RGB"), dtype=np.float32)
    b = np.asarray(Image.open(plate).convert("RGB"), dtype=np.float32)
    # the exposure is measured on the scene, so the character shifts it a little: fit plate -> render per channel (gain and
    # offset) on the pixels that agree best (the background), twice, then compare
    fit = b.copy()
    for _ in range(2):
        d0 = np.abs(a - fit).max(axis=2)
        bg = d0 <= np.percentile(d0, 40)
        for c in range(3):
            x, y = b[..., c][bg], a[..., c][bg]
            if x.std() > 1e-3:
                s, o = np.polyfit(x, y, 1)
                fit[..., c] = b[..., c] * s + o
    d = np.abs(a - fit).max(axis=2)
    alpha = np.clip((d - 5.0) / 10.0, 0.0, 1.0)
    m = Image.fromarray((alpha * 255).astype(np.uint8))
    m = m.filter(ImageFilter.MaxFilter(5)).filter(ImageFilter.MinFilter(5)).filter(ImageFilter.GaussianBlur(0.7))
    al = np.asarray(m, dtype=np.float32)[..., None] / 255.0
    back = np.array(GREY, dtype=np.float32)
    if no_shadow:
        # shadow factor per pixel = lit render with the map / without it (the same scene and clock); 1 where they agree
        lum_on, lum_off = full.sum(axis=2), np.maximum(a.sum(axis=2), 1.0)
        k = np.where(np.abs(full - a).max(axis=2) > 4.0, np.clip(lum_on / lum_off, 0.0, 1.0), 1.0)
        back = back * k[..., None]
    out = full * al + back * (1 - al)
    return Image.fromarray(out.clip(0, 255).astype(np.uint8)), float(alpha.mean())


def crop_ref(ref_dir, spec, kind, tile):
    f = Path(ref_dir) / spec["file"]
    if not f.is_file():
        im = Image.new("RGB", tile, (60, 20, 20))
        ImageDraw.Draw(im).text((10, 10), "no capture", fill=(255, 255, 255))
        return im
    box = spec[kind]
    return Image.open(f).convert("RGB").crop(tuple(box)).resize(tile, Image.LANCZOS)


def label(im, text):
    d = ImageDraw.Draw(im)
    d.rectangle([0, 0, 8 * len(text) + 8, 14], fill=(0, 0, 0))
    d.text((4, 2), text, fill=(255, 255, 255))
    return im


def main():
    load_env()
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--tag", required=True)
    ap.add_argument("--roles", default=",".join(ROLES))
    ap.add_argument("--views", default=",".join(VIEWS))
    ap.add_argument("--out", default=str(ROOT / "captures" / "assembler-vs-game"))
    ap.add_argument("--exe", default=str(ROOT / "target-t3" / "debug" / "xivsim.exe"))
    ap.add_argument("--ref-dir", default=str(ROOT.parent / "ref" / "persos_jeu"))
    ap.add_argument("--crops", default=str(ROOT / "tools" / "player_board_crops.json"))
    ap.add_argument("--jobs", type=int, default=2)
    ap.add_argument("--tile", default="400x500")
    ap.add_argument("--work", default=None, help="keep the raw renders in this folder and reuse them (matte tuning); never deleted")
    a = ap.parse_args()
    game_dir = os.environ.get("XIVSIM_GAME_DIR")
    if not game_dir:
        sys.exit("XIVSIM_GAME_DIR is not set (.env)")
    roles, views = a.roles.split(","), a.views.split(",")
    tile = tuple(int(x) for x in a.tile.split("x"))
    out = Path(a.out)
    pieces = out / f"lot3_{a.tag}"
    pieces.mkdir(parents=True, exist_ok=True)
    crops = json.loads(Path(a.crops).read_text(encoding="utf-8"))
    work = a.work or tempfile.mkdtemp(prefix="player_board_")
    Path(work).mkdir(parents=True, exist_ok=True)
    try:
        jobs = []
        for r in roles:
            for v in views:
                jobs.append((r, v))

        def one(job):
            r, v = job
            wc, pl = Path(work) / f"{r}_{v}_char.png", Path(work) / f"{r}_{v}_plate.png"
            ns = Path(work) / f"{r}_{v}_noshadow.png"
            if not (a.work and wc.is_file() and pl.is_file()):
                render(a.exe, r, r, v, wc, work, game_dir)
                render(a.exe, r, "none", v, pl, work, game_dir)
            if not (a.work and ns.is_file()):
                render(a.exe, r, r, v, ns, work, game_dir, shadows=0)
            im, cover = matte(wc, pl, ns)
            im.save(pieces / f"{r}_{v}.png")
            print(f"{r:3} {v:12} covers {cover * 100:5.1f} % of the frame", flush=True)

        with ThreadPoolExecutor(max_workers=a.jobs) as ex:
            list(ex.map(one, jobs))
        # boards: full (game, front, back 3/4) and head (game, front, front 3/4), four roles per image
        sets = {"full": ("full_front", "full_back34"), "head": ("head_front", "head_34")}
        for kind, (v1, v2) in sets.items():
            if v1 not in views and v2 not in views:
                continue
            for part, group in (("a", roles[:4]), ("b", roles[4:])):
                if not group:
                    continue
                board = Image.new("RGB", (tile[0] * 3, tile[1] * len(group)), (20, 20, 20))
                for i, r in enumerate(group):
                    board.paste(label(crop_ref(a.ref_dir, crops[r], kind, tile), f"{r} game"), (0, i * tile[1]))
                    for j, v in enumerate((v1, v2)):
                        f = pieces / f"{r}_{v}.png"
                        if f.is_file():
                            board.paste(label(Image.open(f).convert("RGB").resize(tile, Image.LANCZOS), f"{r} {v}"), ((j + 1) * tile[0], i * tile[1]))
                board.save(out / f"lot3_{a.tag}_{kind}_{part}.png")
        print("board written to", out)
    finally:
        if not a.work:
            shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
