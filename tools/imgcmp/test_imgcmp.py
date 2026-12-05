"""Self-checks of the comparator on synthetic images (no GPU, no game files):  python tools/imgcmp/test_imgcmp.py"""
import sys
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
import imgcmp as ic  # noqa: E402


def disc(h, w, cx, cy, r):
    m = np.zeros((h, w), np.uint8)
    cv2.circle(m, (int(cx), int(cy)), int(r), 1, -1)
    return m.astype(bool)


def test_alignment_recovers_scale_and_shift():
    g = disc(400, 400, 220, 180, 60)
    o = disc(400, 400, 200, 200, 40)          # smaller, offset; scaled about the feet (200, 200)
    al = ic.best_alignment(g, o, (200, 200))
    assert al and al["iou"] > 0.85, al
    assert abs(al["scale"] - 1.5) < 0.2, al
    assert abs(al["dx"] - 20) < 8 and abs(al["dy"] + 20) < 8, al


def test_alignment_identity():
    g = disc(300, 300, 150, 150, 50)
    al = ic.best_alignment(g, g.copy(), (150, 150))
    assert al["iou"] > 0.97 and abs(al["scale"] - 1) < 0.05 and abs(al["dx"]) <= 1 and abs(al["dy"]) <= 1


def test_delta_ignores_darkening_and_background():
    bg = np.full((50, 50, 3), 100, np.uint8)
    img = bg.copy()
    img[:10] = 20            # dark blend: no additive light
    img[40:] = 200           # additive light
    d = ic.delta_of(img, bg)
    assert d[:10].max() == 0 and d[40:].min() == 100


def test_measure_units_are_character_heights():
    bg = np.zeros((400, 400, 3), np.uint8)
    img = bg.copy()
    cv2.rectangle(img, (100, 100), (300, 200), (255, 255, 255), -1)
    valid = np.ones((400, 400), bool)
    s, m, _ = ic.measure(img, bg, valid, (200, 300), 100.0)
    assert abs(s.cx) < 0.05 and abs(s.cy - 1.5) < 0.05 and abs(s.w - 2.0) < 0.1 and abs(s.h - 1.0) < 0.1
    assert s.lum > 0.99


def test_lag_sign():
    g = np.array([0, 0, 1, 3, 5, 3, 1, 0, 0, 0, 0, 0], float)
    o = np.roll(g, 3)                       # ours shows the peak 3 frames after the game
    lag, c = ic.best_lag(g, o)
    assert lag == 3 and c > 0.99, (lag, c)


def test_timing_first_last():
    s = np.array([0, 0, 0.01, 0.05, 0.05, 0.01, 0, 0])
    t = ic.timing(s, s, 1e-3)
    assert t["game"]["first"] == 2 and t["game"]["last"] == 5 and t["game"]["peak"] in (3, 4)


if __name__ == "__main__":
    n = 0
    for k, v in list(globals().items()):
        if k.startswith("test_"):
            v()
            n += 1
            print("ok", k)
    print(n, "passed")
