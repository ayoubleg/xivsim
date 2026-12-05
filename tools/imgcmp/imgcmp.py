"""imgcmp: compare an xivsim capture of a VFX against the game video it must match.

The game clip has the real (dark) arena behind the effect, the xivsim viewer has a neutral floor, so pixels are never
compared directly.  Both sides are first reduced to the *effect* they add to their own background:

  delta   = max over RGB of (frame - background), clipped at 0     (additive light only; dark blends are invisible
                                                                     on a dark floor, so they are left out on both sides)
  mask    = delta > THR, inside the part of the frame that is not HUD
  heat    = |delta_lum(game) - delta_lum(ours)|

Numbers per frame (all lengths in character heights, measured on each side, so a wrong zoom does not leak into them):
mask area, centroid and extent against the feet, mean colour and luminance inside the mask, IoU of the masks (raw, and
after the best scale+shift of ours: the second one says "same shape, wrong camera"), timing of the visible elements.

Sub-commands (python imgcmp.py -h):
  render  <stem> [--tag T]          xivsim captures of every effect frame (native exe, one process, many --shot)
  fit     <stem> [--frames a,b,c]   camera fit (pitch, distance, vertical FOV) by maximising the mask overlap
  compare <stem> [--tag T]          metrics.tsv, timing.tsv, sheet.png, timeline.png, summary.json in captures/phase0/cmp/<stem>/<T>/
  all     <stem>... [--tag T]       render + compare (+ fit when --fit)
"""
from __future__ import annotations

import argparse
import concurrent.futures as cf
import json
import math
import os
import subprocess
import sys
import time
from dataclasses import dataclass, asdict
from pathlib import Path

import cv2
import numpy as np

ROOT = Path(__file__).resolve().parents[2]
REFS = Path(os.environ.get("IMGCMP_REFS", str(ROOT.parent / "ref" / "cmp_refs.json")))
EXE = Path(os.environ.get("IMGCMP_EXE", str(ROOT / "target-vfx" / "release" / "xivsim.exe")))
CAP = ROOT / "captures" / "phase0" / "cmp"
GODOT = ROOT.parent / "ref" / "cmp" / "h50" / "work"
FPS = 30.0
FIT_THR = 110       # the camera fit only uses the bright core of the effect (glow veils differ between the renderers)
THR = 40            # brightening (0..255, max channel) above which a pixel belongs to the effect
H_RENDER = 800      # height of both sides of the comparison
BG_T = 3.0          # effect clock (s) at which the background (effect over) is captured
CAPSULE_M = 1.7     # stand-in capsule height (yalm) of the viewer, = cmp_refs char_yalm

# game path of every effect that has a reference video + the frames used to fit the camera (crisp footprint, little bloom)
CASES = {
    "m0354sp01c0c": dict(avfx="vfx/monster/m0354/eff/m0354sp01c0c.avfx", fit=[13, 19, 26]),
    "m0361sp_16c0t": dict(avfx="vfx/monster/m0361/eff/m0361sp_16c0t.avfx", fit=[6, 9, 12]),
    "d2az_b0_g03t0c": dict(avfx="vfx/monster/gimmick3/eff/d2az_b0_g03t0c.avfx", fit=[22, 34, 45]),
}

# hue classes used for the "which element is visible when" timeline (OpenCV hue 0..179 -> degrees x2)
CLASSES = ["white", "warm", "green", "blue", "violet"]


@dataclass
class Cam:
    pitch: float
    dist: float
    fov: float = 45.0
    fx: float = 0.5
    fy: float = 0.85

    def key(self):
        return (round(self.pitch, 2), round(self.dist, 3), round(self.fov, 2), round(self.fx, 4), round(self.fy, 4))


def load_entry(stem: str) -> dict:
    for e in json.loads(REFS.read_text(encoding="utf-8"))["entries"]:
        if e["stem"] == stem:
            return e
    raise SystemExit(f"no entry {stem} in {REFS}")


def size_of(e: dict) -> tuple[int, int]:
    vw, vh = e["video_size"]
    return int(round(H_RENDER * vw / vh)), H_RENDER


def refs_cam(e: dict) -> Cam:
    c = e["camera"]
    return Cam(float(c["pitch"]), float(c["distance_yalm"]), float(c["fov"]), c["foot_frac"][0], c["foot_frac"][1])


def case_dir(stem: str, tag: str) -> Path:
    d = CAP / stem / tag
    d.mkdir(parents=True, exist_ok=True)
    return d


def cam_for(stem: str, which: str) -> Cam:
    """which = 'refs' (cmp_refs.json, assumed) or 'fit' (cam_fit.json written by `fit`)."""
    e = load_entry(stem)
    if which == "fit":
        p = CAP / stem / "cam_fit.json"
        if p.exists():
            j = json.loads(p.read_text())["best"]
            return Cam(j["pitch"], j["dist"], j["fov"], j["fx"], j["fy"])
        print(f"[{stem}] no cam_fit.json, falling back to the cmp_refs camera", file=sys.stderr)
    return refs_cam(e)


# ----------------------------------------------------------------------------------------------- game side

def game_frames(stem: str, last: int | None = None) -> tuple[dict[int, np.ndarray], np.ndarray, dict]:
    """(frames, background, info). frames[f] = video frame video_start+f (f may be negative) resized to the render size.
    background = median of the first 5 video frames (before the effect: video_start >= 14 for the three clips)."""
    e = load_entry(stem)
    W, H = size_of(e)
    cap = cv2.VideoCapture(e["video"])
    vs = int(e["video_start"])
    raw = []
    while True:
        ok, f = cap.read()
        if not ok:
            break
        raw.append(cv2.resize(f, (W, H), interpolation=cv2.INTER_AREA))
    n = len(raw)
    bg = np.median(np.stack(raw[:5]), axis=0).astype(np.uint8)
    hi = n - 1 - vs if last is None else min(last, n - 1 - vs)
    frames = {f: raw[vs + f] for f in range(-vs, hi + 1)}
    return frames, bg, dict(n_video=n, video_start=vs, last=hi, size=(W, H), fps=float(cap.get(cv2.CAP_PROP_FPS)))


def hud_valid(h: int, w: int) -> np.ndarray:
    """Pixels where the comparison is made: the game HUD strips (left hotbar/chat, top bar, bottom bars) are excluded
    on both sides, like tools/tea_cmp_measure.py of the Godot repo."""
    m = np.ones((h, w), bool)
    m[:, : int(w * 0.12)] = False
    m[int(h * 0.82):, :] = False
    m[: int(h * 0.12), :] = False
    return m


# ----------------------------------------------------------------------------------------------- ours side

def run_render(avfx: str, cam: Cam, size: tuple[int, int], frames: list[int], out: Path, backend: str | None = None,
               extra: list[str] | None = None, tag_names: dict[int, str] | None = None) -> bool:
    """One xivsim process, effect clock f/30 s for every f (--fixed-fps 30), plus the background at BG_T. The shot at
    time t equals the frozen capture at t (checked: identical bytes)."""
    out.mkdir(parents=True, exist_ok=True)
    W, H = size
    frames = sorted(frames)
    # The viewer keeps one screenshot in flight: shots closer than ~4 effect frames are dropped ("Duplicate render
    # target"), so the frames are split into residue classes mod GAP and every class is one process.
    gap = 4
    groups = [[f for f in frames if f % gap == k] for k in range(gap)]
    groups = [g for g in groups if g]

    def one(k: int, g: list[int]) -> bool:
        args = [str(EXE), "--vfx", avfx, "--fixed-fps", "30", "--cam-yaw", "0", "--cam-pitch", f"{cam.pitch:.4f}",
                "--cam-dist", f"{cam.dist:.4f}", "--fov", f"{cam.fov:.3f}", "--feet", f"{cam.fx:.5f},{cam.fy:.5f}",
                "--size", f"{W}x{H}", "--start-after", "1.0"]
        for f in g:
            args += ["--shot", f"{f / FPS:.4f}:{(out / ('f%d.png' % f)).as_posix()}"]
        args += ["--shot", f"{BG_T + 0.01 * k:.4f}:{(out / ('bg%d.png' % k)).as_posix()}"]
        args += ["--exit-after", f"{1.6 + 0.12 * len(g) + 1.2:.1f}"] + (extra or [])
        env = dict(os.environ)
        if backend:
            env["WGPU_BACKEND"] = backend
        for attempt in range(3):
            for f in g:
                (out / f"f{f}.png").unlink(missing_ok=True)
            with open(out / f"run{k}.log", "wb") as lg:
                subprocess.run(args, cwd=ROOT, env=env, stdout=lg, stderr=subprocess.STDOUT, timeout=300)
            # every shot must have been taken at the requested clock (fixed-fps steps are exact: |dt| < 1 ms)
            log = (out / f"run{k}.log").read_text(errors="replace")
            ok = all((out / f"f{f}.png").exists() for f in g) and (out / f"bg{k}.png").exists()
            if ok:
                import re
                for m in re.finditer(r"XIVSIM_SCREENSHOT (\S+)\.png effect_t=([\d.]+)", log):
                    nm = Path(m.group(1)).name
                    if nm.startswith("f"):
                        ok &= abs(float(m.group(2)) - int(nm[1:]) / FPS) < 0.001
            if ok:
                return True
        return False

    with cf.ThreadPoolExecutor(len(groups)) as ex:
        oks = list(ex.map(lambda kg: one(*kg), enumerate(groups)))
    first_bg = next((out / f"bg{k}.png" for k in range(gap) if (out / f"bg{k}.png").exists()), None)
    if first_bg:
        (out / "bg.png").write_bytes(first_bg.read_bytes())
    return all(oks) and (out / "bg.png").exists()


def capsule(bg: np.ndarray) -> dict | None:
    """Stand-in capsule (orange) in the effect-free render: feet = bottom centre, height in px."""
    hsv = cv2.cvtColor(bg, cv2.COLOR_BGR2HSV)
    m = cv2.inRange(hsv, (5, 110, 50), (25, 255, 255))
    n, lab, st, cen = cv2.connectedComponentsWithStats(m)
    if n < 2:
        return None
    i = 1 + int(np.argmax(st[1:, cv2.CC_STAT_AREA]))
    x, y, w, h, a = st[i]
    if a < 40:
        return None
    return dict(feet=(float(x + w / 2), float(y + h)), height=float(h), width=float(w))


# ----------------------------------------------------------------------------------------------- measurement

def delta_of(img: np.ndarray, bg: np.ndarray) -> np.ndarray:
    """Additive light the effect puts on its own background, 0..255 (max over channels)."""
    return np.clip(img.astype(np.int16) - bg.astype(np.int16), 0, 255).max(axis=2).astype(np.uint8)


def lum_of(img: np.ndarray) -> np.ndarray:
    b, g, r = [img[..., i].astype(np.float32) for i in range(3)]
    return (0.0722 * b + 0.7152 * g + 0.2126 * r) / 255.0


def hue_class(img: np.ndarray, mask: np.ndarray) -> np.ndarray:
    """Class index (into CLASSES, -1 outside the mask) of every pixel."""
    hsv = cv2.cvtColor(img, cv2.COLOR_BGR2HSV)
    hdeg = hsv[..., 0].astype(np.float32) * 2.0
    s, v = hsv[..., 1].astype(np.float32) / 255.0, hsv[..., 2].astype(np.float32) / 255.0
    cls = np.full(mask.shape, 4, np.int8)                    # violet / magenta 255..330
    cls[(hdeg < 70) | (hdeg >= 330)] = 1                    # warm: red, orange, gold, yellow
    cls[(hdeg >= 70) & (hdeg < 170)] = 2                    # green
    cls[(hdeg >= 170) & (hdeg < 255)] = 3                   # cyan / blue
    cls[(s < 0.25) & (v > 0.6)] = 0                         # white-ish
    cls[~mask] = -1
    return cls


def lab_of(bgr: np.ndarray) -> np.ndarray:
    px = np.uint8([[np.clip(bgr, 0, 255)]])
    return cv2.cvtColor(px, cv2.COLOR_BGR2LAB)[0, 0].astype(np.float32)


@dataclass
class Side:
    """Measurements of one side (game or ours) at one frame."""
    area: float = 0.0          # fraction of the valid pixels
    cx: float = 0.0            # mask centroid, character heights right of the feet
    cy: float = 0.0            # ... above the feet
    w: float = 0.0             # 1..99 percentile extent in character heights
    h: float = 0.0
    lum: float = 0.0           # mean luminance 0..1 inside the mask
    rgb: tuple = (0, 0, 0)     # mean colour inside the mask
    energy: float = 0.0        # sum of delta over the valid area / (255 * valid): "light added to the frame"
    cls: tuple = (0,) * len(CLASSES)  # area fraction per hue class


def measure(img, bg, valid, feet, charh) -> tuple[Side, np.ndarray, np.ndarray]:
    d = delta_of(img, bg)
    mask = (d > THR) & valid
    s = Side()
    n = int(mask.sum())
    s.energy = float(d[valid].sum()) / (255.0 * valid.sum())
    if n < 12:
        return s, mask, d
    ys, xs = np.nonzero(mask)
    x0, x1 = np.percentile(xs, [1, 99])
    y0, y1 = np.percentile(ys, [1, 99])
    s.area = n / float(valid.sum())
    s.cx = (float(xs.mean()) - feet[0]) / charh
    s.cy = (feet[1] - float(ys.mean())) / charh
    s.w, s.h = (x1 - x0) / charh, (y1 - y0) / charh
    px = img[mask].astype(np.float32)
    s.rgb = tuple(float(v) for v in px.mean(axis=0)[::-1])
    s.lum = float(lum_of(img)[mask].mean())
    cl = hue_class(img, mask)
    s.cls = tuple(float((cl == k).sum()) / float(valid.sum()) for k in range(len(CLASSES)))
    return s, mask, d


def best_alignment(mg: np.ndarray, mo: np.ndarray, anchor_o, max_shift=0.18, scales=None) -> dict | None:
    """Best IoU between the game mask and ours scaled about ours' feet by s and shifted. Shift and scale are what
    the camera would have to change for the shapes to coincide. Returns None when a mask is nearly empty."""
    H, W = mg.shape
    ag = float(mg.sum())
    if ag < 60 or mo.sum() < 60:
        return None
    scales = scales if scales is not None else np.exp(np.linspace(math.log(0.7), math.log(1.43), 15))
    g = np.pad(mg.astype(np.float32), ((H, H), (W, W)))
    best = None
    lim = int(max_shift * max(W, H))
    for s in scales:
        M = np.array([[s, 0, anchor_o[0] * (1 - s)], [0, s, anchor_o[1] * (1 - s)]], np.float32)
        w = cv2.warpAffine(mo.astype(np.uint8), M, (W, H), flags=cv2.INTER_NEAREST)
        ys, xs = np.nonzero(w)
        if len(xs) < 40:
            continue
        bx, by, tw, th = xs.min(), ys.min(), xs.max() - xs.min() + 1, ys.max() - ys.min() + 1
        t = w[by:by + th, bx:bx + tw].astype(np.float32)
        # search window: template top-left within +-lim of its own place
        x0, x1 = max(0, bx - lim), min(W - 1, bx + lim)
        y0, y1 = max(0, by - lim), min(H - 1, by + lim)
        # sub image of the padded game mask covering template positions [x0..x1] x [y0..y1]
        sub = g[H + y0: H + y1 + th, W + x0: W + x1 + tw]
        if sub.shape[0] < th or sub.shape[1] < tw:
            continue
        r = cv2.matchTemplate(sub, t, cv2.TM_CCORR)
        ao = float(t.sum())
        iou = r / (ag + ao - r + 1e-9)
        k = np.unravel_index(int(np.argmax(iou)), iou.shape)
        v = float(iou[k])
        if best is None or v > best["iou"]:
            best = dict(iou=v, scale=float(s), dx=float(x0 + k[1] - bx), dy=float(y0 + k[0] - by))
    return best


def iou(a: np.ndarray, b: np.ndarray) -> float:
    u = float((a | b).sum())
    return float((a & b).sum()) / u if u > 0 else float("nan")


def pair_metrics(g_img, o_img, g_bg, o_bg, valid, g_feet, g_h, o_feet, o_h) -> dict:
    gs, gm, gd = measure(g_img, g_bg, valid, g_feet, g_h)
    os_, om, od = measure(o_img, o_bg, valid, o_feet, o_h)
    r = dict(g=gs, o=os_)
    r["iou_raw"] = iou(gm, om) if (gm.any() or om.any()) else float("nan")
    al = best_alignment(gm, om, o_feet)
    r["align"] = al
    # colour inside the intersection and a field-level comparison of the added light
    inter = gm & om
    if inter.sum() > 30:
        gi, oi = g_img[inter].astype(np.float32).mean(axis=0), o_img[inter].astype(np.float32).mean(axis=0)
        r["dE_inter"] = float(np.linalg.norm(lab_of(gi) - lab_of(oi)))
        r["lum_g_inter"], r["lum_o_inter"] = float(lum_of(g_img)[inter].mean()), float(lum_of(o_img)[inter].mean())
    else:
        r["dE_inter"] = r["lum_g_inter"] = r["lum_o_inter"] = float("nan")
    dg, do = gd.astype(np.float32) * valid, od.astype(np.float32) * valid
    uni = (gm | om)
    r["heat_mean"] = float(np.abs(dg - do)[uni].mean()) / 255.0 if uni.any() else 0.0
    r["_masks"] = (gm, om, gd, od)
    return r


def timing(series_g: np.ndarray, series_o: np.ndarray, minabs: float) -> dict:
    """appear / peak / disappear frame of a series of areas; None when the series never reaches minabs."""
    def one(s):
        pk = float(s.max()) if len(s) else 0.0
        if pk < minabs:
            return dict(first=None, peak=None, last=None, peak_area=pk)
        ok = np.nonzero(s >= max(minabs, 0.05 * pk))[0]
        return dict(first=int(ok[0]), peak=int(np.argmax(s)), last=int(ok[-1]), peak_area=pk)
    return dict(game=one(series_g), ours=one(series_o))


def best_lag(g: np.ndarray, o: np.ndarray, rng=8) -> tuple[int, float]:
    """Lag (frames) by which ours trails the game: game(t) best matches ours(t + lag) (lag > 0: ours is late, i.e. ours
    shows at frame t + lag what the game shows at frame t). Pearson correlation of the area series."""
    best = (0, -2.0)
    n = min(len(g), len(o))
    for L in range(-rng, rng + 1):
        a, b = [], []
        for t in range(n):
            u = t - L
            if 0 <= u < len(o):
                a.append(g[t])
                b.append(o[u])
        if len(a) < 6 or np.std(a) < 1e-9 or np.std(b) < 1e-9:
            continue
        c = float(np.corrcoef(a, b)[0, 1])
        if c > best[1]:
            best = (L, c)
    return -best[0], best[1]


# ----------------------------------------------------------------------------------------------- drawing

def put(img, text, org, scale=0.5, col=(0, 255, 255)):
    cv2.putText(img, text, org, cv2.FONT_HERSHEY_SIMPLEX, scale, (0, 0, 0), 3, cv2.LINE_AA)
    cv2.putText(img, text, org, cv2.FONT_HERSHEY_SIMPLEX, scale, col, 1, cv2.LINE_AA)


def heat_image(g_img, gd, od, valid):
    diff = np.abs(gd.astype(np.int16) - od.astype(np.int16)).astype(np.uint8)
    diff = (diff * valid).astype(np.uint8)
    col = cv2.applyColorMap(cv2.convertScaleAbs(diff, alpha=1.6), cv2.COLORMAP_TURBO)
    base = (cv2.cvtColor(cv2.cvtColor(g_img, cv2.COLOR_BGR2GRAY), cv2.COLOR_GRAY2BGR) * 0.25).astype(np.uint8)
    a = np.clip(diff.astype(np.float32) / 40.0, 0, 1)[..., None]
    return (base * (1 - a) + col * a).astype(np.uint8)


def overlay_image(g_img, gm, om):
    base = (cv2.cvtColor(cv2.cvtColor(g_img, cv2.COLOR_BGR2GRAY), cv2.COLOR_GRAY2BGR) * 0.3).astype(np.uint8)
    base[gm & ~om] = (60, 60, 255)      # game only: red
    base[om & ~gm] = (90, 230, 60)      # ours only: green
    base[gm & om] = (40, 230, 255)      # both: yellow
    return base


def fit_h(img, h):
    w = int(round(img.shape[1] * h / img.shape[0]))
    return cv2.resize(img, (w, h), interpolation=cv2.INTER_AREA)


def timeline_plot(path: Path, title: str, g: dict, o: dict, lag: int, vs_note: str):
    """Area (per cent of the valid frame) of the effect mask against the frame number: game dashed, ours solid; total in
    white and one colour per hue class. Two rows: total, and the classes."""
    cols = {"total": (255, 255, 255), "white": (230, 230, 230), "warm": (60, 160, 255), "green": (90, 220, 90),
            "blue": (255, 150, 60), "violet": (230, 80, 200)}
    W, Hh = 1100, 640
    img = np.full((Hh, W, 3), 24, np.uint8)
    names = ["total"] + CLASSES
    n = max(len(g["total"]), len(o["total"]))
    left, top, bot = 70, 40, 40
    per = (Hh - top - bot) // 2
    for row, (nm_list, ttl) in enumerate([(["total"], "total"), (CLASSES, "by hue class")]):
        y0 = top + row * (per + 6)
        ymax = max(max(g[k].max() for k in nm_list), max(o[k].max() for k in nm_list), 1e-6) * 1.05
        cv2.rectangle(img, (left, y0), (W - 20, y0 + per - 10), (70, 70, 70), 1)
        put(img, f"{ttl}: area % of frame (max {100 * ymax:.2f})", (left + 6, y0 + 16), 0.45, (200, 200, 200))
        for k in nm_list:
            for src, dash in ((g, True), (o, False)):
                pts = [(left + int((W - 20 - left) * i / max(1, n - 1)), y0 + per - 12 - int((per - 28) * src[k][i] / ymax))
                       for i in range(len(src[k]))]
                for a, b in zip(pts[:-1], pts[1:]):
                    if dash and (pts.index(a) % 2):
                        continue
                    cv2.line(img, a, b, cols[k], 1 if dash else 2, cv2.LINE_AA)
        for i in range(0, n, 5):
            x = left + int((W - 20 - left) * i / max(1, n - 1))
            cv2.line(img, (x, y0 + per - 10), (x, y0 + per - 6), (150, 150, 150), 1)
            if row == 1:
                put(img, str(i), (x - 8, y0 + per + 8), 0.35, (180, 180, 180))
    put(img, f"{title}   dashed = game, solid = xivsim   best lag {lag:+d} frame(s) (+ = xivsim late)   {vs_note}", (10, 22), 0.5, (255, 255, 255))
    x = left
    for k in names:
        put(img, k, (x, Hh - 8), 0.45, cols[k])
        x += 90
    cv2.imwrite(str(path), img)


# ----------------------------------------------------------------------------------------------- commands

def frame_list(info: dict, e: dict, tail: int = 4) -> list[int]:
    return list(range(0, min(info["last"], int(e["video_end"]) - int(e["video_start"]) + tail) + 1))


def cmd_render(stem: str, tag: str, cam_src: str, backend: str | None, size_override=None) -> Path:
    e = load_entry(stem)
    case = CASES[stem]
    cam = cam_for(stem, cam_src)
    d = case_dir(stem, tag)
    n_video = int(cv2.VideoCapture(e["video"]).get(cv2.CAP_PROP_FRAME_COUNT))
    frames = list(range(0, min(n_video - 1 - int(e["video_start"]), int(e["video_end"]) - int(e["video_start"]) + 4) + 1))
    ok = run_render(case["avfx"], cam, size_of(e), frames, d, backend)
    (d / "cam.json").write_text(json.dumps(dict(cam=asdict(cam), source=cam_src, frames=frames, backend=backend or "default"), indent=1))
    print(f"[{stem}] rendered {len(frames)} frames into {d} ok={ok}")
    return d


def _fmt(v, p=3):
    return "" if v is None or (isinstance(v, float) and math.isnan(v)) else f"{v:.{p}f}"


def cmd_compare(stem: str, tag: str, with_godot: bool = True) -> dict:
    e = load_entry(stem)
    d = case_dir(stem, tag)
    W, H = size_of(e)
    meta = json.loads((d / "cam.json").read_text())
    frames_o = meta["frames"]
    gf, gbg, info = game_frames(stem)
    valid = hud_valid(H, W)
    obg = cv2.imread(str(d / "bg.png"))
    cap = capsule(obg)
    c = e["camera"]
    g_feet = (c["foot_frac"][0] * W, c["foot_frac"][1] * H)
    g_h = c["char_h_frac"] * H
    if cap is None:
        raise SystemExit(f"[{stem}] capsule not found in {d / 'bg.png'}")
    o_feet, o_h = cap["feet"], cap["height"]
    sheet_frames = [f for f in e["effect_frames"] if f in frames_o]
    rows, lines = [], []
    tg = {k: [] for k in ["total"] + CLASSES}
    to = {k: [] for k in ["total"] + CLASSES}
    en_g, en_o = [], []
    hdr = ["f", "g_area", "o_area", "area_ratio", "iou_raw", "iou_aligned", "align_scale", "align_dx_ch", "align_dy_ch",
           "g_cx", "g_cy", "o_cx", "o_cy", "centroid_dist", "g_w", "g_h", "o_w", "o_h", "g_lum", "o_lum",
           "g_rgb", "o_rgb", "dE_inter", "lum_g_inter", "lum_o_inter", "heat_mean", "g_energy", "o_energy"]
    summ_rows = []
    for f in frames_o:
        o_img = cv2.imread(str(d / f"f{f}.png"))
        g_img = gf[f]
        m = pair_metrics(g_img, o_img, gbg, obg, valid, g_feet, g_h, o_feet, o_h)
        G, O, al = m["g"], m["o"], m["align"]
        tg["total"].append(G.area); to["total"].append(O.area)
        for k, nm in enumerate(CLASSES):
            tg[nm].append(G.cls[k]); to[nm].append(O.cls[k])
        en_g.append(G.energy); en_o.append(O.energy)
        cd = math.hypot(G.cx - O.cx, G.cy - O.cy) if (G.area > 0 and O.area > 0) else float("nan")
        ratio = O.area / G.area if G.area > 0 else float("nan")
        line = [f, _fmt(G.area, 4), _fmt(O.area, 4), _fmt(ratio, 2), _fmt(m["iou_raw"], 3),
                _fmt(al["iou"], 3) if al else "", _fmt(al["scale"], 2) if al else "",
                _fmt(al["dx"] / o_h, 2) if al else "", _fmt(al["dy"] / o_h, 2) if al else "",
                _fmt(G.cx, 2), _fmt(G.cy, 2), _fmt(O.cx, 2), _fmt(O.cy, 2), _fmt(cd, 2),
                _fmt(G.w, 2), _fmt(G.h, 2), _fmt(O.w, 2), _fmt(O.h, 2), _fmt(G.lum, 3), _fmt(O.lum, 3),
                "/".join(f"{v:.0f}" for v in G.rgb), "/".join(f"{v:.0f}" for v in O.rgb),
                _fmt(m["dE_inter"], 1), _fmt(m["lum_g_inter"], 3), _fmt(m["lum_o_inter"], 3), _fmt(m["heat_mean"], 4),
                _fmt(G.energy, 4), _fmt(O.energy, 4)]
        lines.append("\t".join(map(str, line)))
        summ_rows.append(dict(f=f, g_area=G.area, o_area=O.area, iou_raw=m["iou_raw"], align=al, dE=m["dE_inter"],
                              g_lum=G.lum, o_lum=O.lum, cd=cd, g=asdict(G), o=asdict(O)))
        if f in sheet_frames:
            gm, om, gd, od = m["_masks"]
            cells = [fit_h(g_img, 360), fit_h(o_img, 360), fit_h(overlay_image(g_img, gm, om), 360), fit_h(heat_image(g_img, gd, od, valid), 360)]
            labels = ["game", "xivsim", "masks: game red / ours green / both yellow", "|delta light| game vs ours"]
            for cc, lb in zip(cells, labels):
                put(cc, lb, (4, 14), 0.4)
            gp = GODOT / stem / "ours" / f"f{f}.png"
            gm_rep = None
            if with_godot and gp.exists():
                gi = cv2.resize(cv2.imread(str(gp)), (W, H), interpolation=cv2.INTER_AREA)
                gb = cv2.resize(cv2.imread(str(GODOT / stem / "ours" / "bg.png")), (W, H), interpolation=cv2.INTER_AREA)
                gcap = capsule(gb)
                if gcap:
                    mg = pair_metrics(g_img, gi, gbg, gb, valid, g_feet, g_h, gcap["feet"], gcap["height"])
                    gm_rep = dict(iou_raw=mg["iou_raw"], align=mg["align"], dE=mg["dE_inter"], lum=mg["o"].lum, area=mg["o"].area)
                    gc = fit_h(gi, 360)
                    put(gc, "godot (25/11, old pipeline)", (4, 14), 0.4)
                    cells.insert(2, gc)
            row = np.hstack(cells)
            txt1 = (f"f{f}  area g/o {G.area*100:.2f}/{O.area*100:.2f}%  IoU raw {m['iou_raw']:.2f}"
                    + (f"  aligned {al['iou']:.2f} (ours x{al['scale']:.2f}, shift {al['dx']/o_h:+.2f},{al['dy']/o_h:+.2f} ch)" if al else "")
                    + f"  lum g/o {G.lum:.2f}/{O.lum:.2f}  dE {m['dE_inter']:.0f}")
            if gm_rep:
                txt1 += f"  | godot IoU {gm_rep['iou_raw']:.2f}" + (f" aligned {gm_rep['align']['iou']:.2f}" if gm_rep["align"] else "")
                summ_rows[-1]["godot"] = gm_rep
            bar = np.full((22, row.shape[1], 3), 20, np.uint8)
            put(bar, txt1, (4, 15), 0.45, (255, 255, 255))
            rows.append(np.vstack([bar, row]))
    # sheet
    wmax = max(r.shape[1] for r in rows)
    rows = [np.pad(r, ((0, 0), (0, wmax - r.shape[1]), (0, 0))) for r in rows]
    cam = meta["cam"]
    head = np.full((30, wmax, 3), 10, np.uint8)
    put(head, f"{stem}  camera ({meta['source']}) pitch {cam['pitch']:.1f} dist {cam['dist']:.2f} fov {cam['fov']:.1f} feet {cam['fx']:.3f},{cam['fy']:.3f}   "
              f"char h game {g_h:.0f}px / ours {o_h:.0f}px   threshold {THR}", (6, 20), 0.5, (255, 255, 255))
    cv2.imwrite(str(d / "sheet.png"), np.vstack([head] + rows))
    (d / "metrics.tsv").write_text("\t".join(hdr) + "\n" + "\n".join(lines) + "\n", encoding="utf-8")

    # timing
    ag = {k: np.array(v) for k, v in tg.items()}
    ao = {k: np.array(v) for k, v in to.items()}
    lag, corr = best_lag(ag["total"], ao["total"])
    tim = {"total": timing(ag["total"], ao["total"], 4e-4)}
    for k in CLASSES:
        tim[k] = timing(ag[k], ao[k], 2e-4)
    tl = ["element\tgame_first\tgame_peak\tgame_last\tours_first\tours_peak\tours_last\td_first\td_last\tgame_peak_pct\tours_peak_pct"]
    for k, t in tim.items():
        gg, oo = t["game"], t["ours"]
        df = None if gg["first"] is None or oo["first"] is None else oo["first"] - gg["first"]
        dl = None if gg["last"] is None or oo["last"] is None else oo["last"] - gg["last"]
        tl.append("\t".join(str(x) if x is not None else "-" for x in
                  [k, gg["first"], gg["peak"], gg["last"], oo["first"], oo["peak"], oo["last"], df, dl,
                   f"{100*gg['peak_area']:.2f}", f"{100*oo['peak_area']:.2f}"]))
    (d / "timing.tsv").write_text("\n".join(tl) + "\n", encoding="utf-8")
    timeline_plot(d / "timeline.png", stem, ag, ao, lag, f"frame 0 = video frame {info['video_start']}")
    ok_al = [r["align"]["iou"] for r in summ_rows if r["align"]]
    summary = dict(stem=stem, tag=tag, camera=meta["cam"], camera_source=meta["source"], g_char_px=g_h, o_char_px=o_h,
                   best_lag=lag, lag_corr=corr, timing=tim, rows=summ_rows,
                   mean_iou_raw=float(np.nanmean([r["iou_raw"] for r in summ_rows])),
                   mean_iou_aligned=float(np.mean(ok_al)) if ok_al else None)
    (d / "summary.json").write_text(json.dumps(summary, indent=1, default=lambda o: None if o != o else str(o)), encoding="utf-8")
    print(f"[{stem}/{tag}] mean IoU raw {summary['mean_iou_raw']:.3f} aligned {summary['mean_iou_aligned']}, lag {lag:+d} (corr {corr:.2f}); wrote {d}")
    return summary


# ----------------------------------------------------------------------------------------------- camera fit

def cmd_fit(stem: str, frames: list[int] | None, workers: int, backend: str | None) -> dict:
    """Pattern search over (pitch, distance, vertical FOV) maximising the mean best-shift IoU of the effect masks on the
    fit frames. The shift is free (a translation of the picture = the feet position), so the fit does not depend on the
    by-eye feet of cmp_refs.json; it is reported as a feet correction. What constrains the fit is the *size and shape of
    the effect's own footprint on the ground* (its dimensions come from the AVFX data), not the character."""
    e = load_entry(stem)
    case = CASES[stem]
    W, H = size_of(e)
    frames = frames or case["fit"]
    gf, gbg, info = game_frames(stem, last=max(frames))
    valid = hud_valid(H, W)
    gmask = {f: (delta_of(gf[f], gbg) > FIT_THR) & valid for f in frames}
    base = refs_cam(e)
    work = CAP / stem / "fit"
    work.mkdir(parents=True, exist_ok=True)
    cache: dict[tuple, dict] = {}
    lock_dir = work

    def evaluate(cam: Cam) -> dict:
        k = cam.key()
        if k in cache:
            return cache[k]
        sub = lock_dir / f"p{cam.pitch:.1f}_d{cam.dist:.2f}_v{cam.fov:.1f}"
        ok = run_render(case["avfx"], cam, (W, H), frames, sub, backend)
        res = dict(cam=asdict(cam), score=-1.0, per=[], ok=ok)
        if ok:
            obg = cv2.imread(str(sub / "bg.png"))
            cap = capsule(obg)
            ious, per = [], []
            for f in frames:
                om = (delta_of(cv2.imread(str(sub / f"f{f}.png")), obg) > FIT_THR) & valid
                al = best_alignment(gmask[f], om, cap["feet"] if cap else (cam.fx * W, cam.fy * H))
                per.append(al)
                ious.append(al["iou"] if al else 0.0)
            res["score"] = float(np.mean(ious))
            res["per"] = per
            res["capsule"] = cap
            # keep the PNGs of the best only: drop the rest to spare the disk
            for p in sub.glob("f*.png"):
                p.unlink()
        cache[k] = res
        return res

    step = dict(pitch=6.0, dist=0.12 * base.dist, fov=8.0)
    lo = dict(pitch=8.0, dist=3.0, fov=20.0)
    hi = dict(pitch=80.0, dist=80.0, fov=70.0)
    cur = Cam(base.pitch, base.dist, 45.0, base.fx, base.fy)
    best = evaluate(cur)
    history = [best]
    t0 = time.time()
    for it in range(14):
        cands = []
        for p in ("pitch", "dist", "fov"):
            for sgn in (-1, 1):
                v = getattr(cur, p) + sgn * step[p]
                if lo[p] <= v <= hi[p]:
                    c = Cam(**{**asdict(cur), p: v})
                    cands.append(c)
        with cf.ThreadPoolExecutor(workers) as ex:
            rs = list(ex.map(evaluate, cands))
        top = max(rs, key=lambda r: r["score"])
        print(f"[{stem}] it {it} best {best['score']:.4f} @ {best['cam']['pitch']:.1f}/{best['cam']['dist']:.2f}/{best['cam']['fov']:.1f}  "
              f"step {step['pitch']:.1f}/{step['dist']:.2f}/{step['fov']:.1f}  evals {len(cache)}  {time.time()-t0:.0f}s", flush=True)
        if top["score"] > best["score"] + 1e-4:
            best = top
            cur = Cam(**best["cam"])
            history.append(best)
        else:
            step = {k: v * 0.5 for k, v in step.items()}
            if step["pitch"] < 1.0 and step["fov"] < 1.5:
                break
    # sensitivity: parameter ranges among the evaluated cameras whose score is within 0.01 of the best
    near = [r for r in cache.values() if r["ok"] and r["score"] >= best["score"] - 0.01]
    rng = {p: (min(r["cam"][p] for r in near), max(r["cam"][p] for r in near)) for p in ("pitch", "dist", "fov")}
    # feet correction from the best alignment shifts (mean over the frames), in frame fractions
    shifts = [(a["dx"], a["dy"]) for a in best["per"] if a]
    sx = float(np.mean([s[0] for s in shifts])) if shifts else 0.0
    sy = float(np.mean([s[1] for s in shifts])) if shifts else 0.0
    bc = best["cam"]
    # shifts are of OUR mask onto the game one, so the feet that fit are those of the by-eye ones moved by it
    fitted = dict(bc, fx=bc["fx"] + sx / W, fy=bc["fy"] + sy / H)
    cap = best.get("capsule") or {}
    g_h = load_entry(stem)["camera"]["char_h_frac"] * H
    implied = CAPSULE_M * g_h / cap["height"] if cap.get("height") else None
    out = dict(stem=stem, frames=frames, score=best["score"], best=fitted, start=asdict(base), score_start=history[0]["score"],
               shift_px=(sx, sy), near_best_ranges=rng, n_evals=len(cache), per_frame=best["per"],
               capsule_px_at_best=cap, game_char_px_by_eye=g_h, implied_char_height_yalm=implied,
               table=sorted(({"pitch": r["cam"]["pitch"], "dist": r["cam"]["dist"], "fov": r["cam"]["fov"], "score": r["score"]} for r in cache.values() if r["ok"]),
                            key=lambda x: -x["score"])[:40])
    (CAP / stem / "cam_fit.json").write_text(json.dumps(out, indent=1, default=float), encoding="utf-8")
    print(f"[{stem}] FIT pitch {bc['pitch']:.1f} dist {bc['dist']:.2f} fov {bc['fov']:.1f} feet {fitted['fx']:.3f},{fitted['fy']:.3f} "
          f"score {best['score']:.3f} (start {history[0]['score']:.3f}) near-best {rng} implied char {implied}")
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("render", "compare", "all", "fit"):
        p = sub.add_parser(name)
        p.add_argument("stems", nargs="+", help="effect stem(s) (m0354sp01c0c, m0361sp_16c0t, d2az_b0_g03t0c) or 'all'")
        p.add_argument("--tag", default="refs", help="capture set name (directory under captures/phase0/cmp/<stem>/)")
        p.add_argument("--cam", default="refs", choices=["refs", "fit"], help="camera of the render: cmp_refs.json or the fit")
        p.add_argument("--backend", default=None, help="WGPU_BACKEND for the native renders (vulkan, dx12)")
        p.add_argument("--frames", default=None, help="fit: comma list of effect frames")
        p.add_argument("--workers", type=int, default=3)
        p.add_argument("--fit", action="store_true", help="all: fit the camera first and render with it")
        p.add_argument("--no-godot", action="store_true")
    a = ap.parse_args()
    stems = list(CASES) if a.stems == ["all"] else a.stems
    for s in stems:
        if a.cmd == "fit" or (a.cmd == "all" and a.fit):
            cmd_fit(s, [int(x) for x in a.frames.split(",")] if a.frames else None, a.workers, a.backend)
            if a.cmd == "all":
                a.cam = "fit"
        if a.cmd in ("render", "all"):
            cmd_render(s, a.tag, a.cam, a.backend)
        if a.cmd in ("compare", "all"):
            cmd_compare(s, a.tag, not a.no_godot)


if __name__ == "__main__":
    main()
