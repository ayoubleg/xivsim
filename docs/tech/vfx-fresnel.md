# Model particle fresnel and the normal matrix (Apricot)

Scope: the two open points of the VFX pixel spec on Model (type 5) particles, closed from the game's own shaders and
decompiled units (reference copies kept outside the repo: `apricot_pipeline.md`, `apricot_port/`, `apricot_shaders/`).

## Established

- **Formula** (`apricot_model/ps_1592`, `ps_1016`, instruction by instruction):
  `V = normalize(FresnelParameter[0].xyz - worldPos * FresnelAxisModifier)`, `N = normalize(v4.xyz)`,
  `f = pow(max(|dot(V, N)|, 1e-5), FresnelParameter[0].w)`, `fres = lerp(FresnelParameter[1], FresnelParameter[2], f)` on rgba,
  then `colour = texcombine * fres * v1 * ModulateColor`, `max 0`, `a = min(a, 1)`, `rgb *= ToneMap.w`, discard `a < 1/255`,
  then the bATM gain. No cap on rgb. (The older "V from EyePosition" line of `apricot_pipeline.md` is wrong: the
  eye register is not read by these variants.)
- **Sources of the constants** (unit `model/1403ee040`, `constbuf/CB_TABLES.md` C2 / C4): `FresnelParameter[1]` = `ColB`,
  `[2]` = `ColE` (Model data, evaluated each frame by the colour evaluator; an absent A curve gives 1.0), `[0].w` = `FrC`
  curve value. `FrsT` 0: all white (fresnel = 1). `FrsT` 1: `[0].xyz` = camera position of the render context
  (camera block +0x3c, the same vector the binders call "camera position"), `FresnelAxisModifier` = 1. `FrsT` 2 / 3: `[0].xyz`
  = the `FrRt` axis (local / world), `FresnelAxisModifier` = 0. Ours (`vfx.wgsl` `finish`, `model.rs`) matches for `FrsT` 1;
  `FrsT` 2 / 3 axis modes are not drawn by the runtime (`Fresnel.rot` is parsed but unused: no TEA effect read so far needs it).
- **bATM** (`ApplyToneMap`): `rgb *= 1 + bATM * (rsqrt(1 + T.x * (L - 1)) - 1)`, L = 1x1 adapted luminance. Same as ours. For
  Model, `color_pack`-style clamps (colour x1000 capped at 10.0) apply to Disc only, not to Model.
- **DecalRing (m0598 p14)**: our final colour at t = 315 s is (0.0078, 0.5098, 0.1725, 1.0) = the last RGB key (t61), alpha key 1.0:
  equals the file's curves (post = hold). TC1 only, `CalculateColor` 0 so the texture gives alpha only (glow603_c: rgb 0, mean alpha
  0.127). The shader family (`apricot_decal_ring_ps_variants.md`) is already what `finish` follows; p14 is not a source of overbright
  by its own numbers (max rgb 0.51).
- Expected output for p15 / p16 / p17 at t = 315 s, normal incidence (f = 1, fres = ColE = (1,1,1,1)): rgb = tone017bc.rgb x
  (0.84, 2.0, 1.17) / (0.64, 2.0, 0.75) / (1.36, 2.0, 0.76), alpha = snic001bt.a x tone017bc.a (mean 0.27, TC1 rgb ignored);
  grazing incidence: f -> 0, fres -> ColB = (1,1,1,0): output -> 0 (SRC_ALPHA, ONE blend). Ours gave the same numbers for those
  stages (`xvfx-items`), the difference was elsewhere (below).

## Proven difference, fixed

Every `apricot_model` vertex shader (46 of 46, e.g. `vs_0`: `add r0.xyz, v1.xyz, -0.5; ... mad o3.xyz, r0.zzzz, cb2[2].xyzx, ...`)
builds the normal as `(normal - 0.5) * rows 0..2 of WorldMatrix`, the SAME matrix as the position, scale included, with no
inverse transpose, and the pixel shader only normalises it. Ours used `transpose(inverse(M3)) * n`. For a non-uniform scale
(m0598 p15: width 10, height 20; p16: width 20, height 10; p17 is uniform 15) the two disagree, so `|N.V|`, hence the fresnel alpha, differed.
`vfx.wgsl` `vertex` now uses `M3 * n` (column-vector form of the game's row-vector product).

Effect on m0598 (spectator, 8 bots, phase 4 from `temporal_interference`, t = 315.1 s, default camera): the floor, boss legs and
grids are visibly less washed (floor detail and gold lines return at the bottom right); it is still brighter than the game image,
which is framed differently (far camera), so no claim of full parity. Non-regression: `b1723had01_u` and `m0361sp_16c0t` render
the same (files identical or within 18 bytes, scenes visually identical); `b1739blk01_u` stays blank in the viewer at 0.8 s and 2.5 s
both before and after (not exercised).

## Not determined

- The values of `FrsT` 2 / 3 consumers in the exe beyond `model_fresnel_vectors` (not needed by TEA data read so far).
- Whether the game's scene target is FP16 (`GraphicsConfig+0x32`): unprovable from the exe, see `post_chain_order_and_effect_brightness.md`.
