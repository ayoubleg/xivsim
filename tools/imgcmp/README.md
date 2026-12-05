# imgcmp

Compares xivsim VFX captures with the game video of the same effect (frames from `<dossier ref>\*.mp4`, list in
`ref\cmp_refs.json`). Python 3.13, packages: `numpy`, `opencv-python` (see `requirements.txt`); ffmpeg is not needed.

    python tools/imgcmp/imgcmp.py fit     all --workers 2            # camera fit -> captures/phase0/cmp/<stem>/cam_fit.json
    python tools/imgcmp/imgcmp.py all     all --tag refs             # render with the cmp_refs camera + compare
    python tools/imgcmp/imgcmp.py all     all --tag fit --cam fit    # same with the fitted camera
    python tools/imgcmp/imgcmp.py render  m0354sp01c0c --backend dx12 --tag dx12
    python tools/imgcmp/imgcmp.py compare m0354sp01c0c --tag fit
    python tools/imgcmp/test_imgcmp.py                               # synthetic self-checks

Outputs in `captures/phase0/cmp/<stem>/<tag>/` (captures/ is not tracked by git): `sheet.png` (rows = frames of
cmp_refs; columns game | xivsim | Godot 25/11 | masks | heat map), `metrics.tsv` (every frame), `timing.tsv`,
`timeline.png`, `summary.json`, plus the renders `f<N>.png` and `bg.png`.

Method (the game clip has the real dark arena, xivsim a neutral floor):

* Each side is reduced to the light the effect adds to its own background: `delta = max_rgb(frame - background)`,
  clipped at 0. Game background = median of the first 5 video frames; xivsim background = the same render at t = 3 s
  (effect over). The mask is `delta > 40` outside the HUD strips. Dark blends are invisible on both sides.
* Lengths are in character heights (game: `char_h_frac` of cmp_refs, by eye; xivsim: the stand-in capsule measured in
  the render), so a wrong zoom does not leak into centroid and extent.
* IoU is given raw and after the best scale + shift of the xivsim mask ("same shape, wrong camera").
* Timing: per frame the mask area, total and per hue class (white, warm, green, blue, violet); first / peak / last frame
  per class and the lag that best aligns the two total-area curves.
* `fit` searches (pitch, distance, vertical FOV) with a pattern search, scoring the mean best-shift IoU of the
  bright core (`delta > 110`) of the effect on a few clean frames. The size of the effect on the ground comes from the AVFX
  data, so it is the known-size object; the by-eye character is only used as a cross-check (implied character height).
  The picture shift that gives the best fit is reported as a correction of the feet position.

The viewer takes one screenshot at a time, so renders are split into four processes by frame number mod 4; each shot is
checked to have been taken at the requested clock (and was verified bit-identical to a frozen `--freeze-at` capture).
