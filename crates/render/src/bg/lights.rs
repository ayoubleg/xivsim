//! Level lights (LGB `LayLight` instances) in the engine's terms, and the SH ambient of the level, as the bg shader
//! reads them (one storage buffer shared by every bg material: [`LevelLightBuffer`]).
//!
//! Sources (project notes on the game's model pipeline):
//! - `14_level_lights_to_engine.md` §2: colour = `(byte / 255 x I)^2` per channel (stored squared), attenuation mode
//!   from `Attenuation` (<= 1.2 -> 0, <= 2.2 -> 1, else 2), range `R = (m x fade / (max(RangeRate, 1) x K))^(1/n)`,
//!   `K = 5/255`, n = 1 / 2 / 3 for modes 0 / 1 / 2, `R = 10000` for types 1 and 6; light skipped when `R <= 0.01`.
//! - §3: `A.z = 1 / R^2`, `A.w = 1 / max(RangeRate, 1)`, cone `cos(theta1 / 2)`, `cos(theta2 / 2)` with
//!   `theta1 = min(ConeDegree, 170)`, `theta2 = min(ConeDegree + CC, 175)` (full angles, degrees).
//! - §4: pixel shader `u = d^2 A.z` (discard when `u > 1`), LUT `common/graphics/texture/-attenuation.tex` at `(u, 0)`,
//!   Linear `sat(lut A.w / d)`, Quadratic `sat(A.w / d^2 lut)`, Cubic `sat(A.w lut / d^3)`, `x sat(N.L) x colour`;
//!   spot: discard when `dot(-L, axis) < cos(theta2 / 2)` (the `ApplyConeAttenuation_Disable` variant).
//! - §5: spot axis = local (0, 0, 1) rotated by the instance rotation.
//! - `22_player_lighting_inputs.md` §1: SH ambient packed per channel `v_c = g (k1 C3, k1 C1, k1 C2, k0 C0)`,
//!   `k0 = sqrt(pi)/2`, `k1 = sqrt(pi/3)`, `amb_c = clamp(dot((N, 1), v_c), 0, S)`, `S = max_c sum |v_c|`.
//!
//! OPEN (marked where used; docs/design/09-implementation-notes.md "arena"): which PS variant (Linear / Quadratic /
//! Cubic) each mode selects ([`ATTENUATION_MODE_IS_EXPONENT`]); the `_Enable` cone fade (not read, the hard cut is
//! used: [`SPOT_CONE_FADE`]); line (5) lights (drawn with an unproven convention, [`line_segment`]); shadows; the
//! specular term; the SH gain `g` (1) and which key of the `.amb` is active (the first).
//!
//! Plane lights (type 4): `docs/tech/decor-re/plane-light.md` (the `g_LightParam` of the game's plane function and the
//! `planelighting` pixel shaders 130 / 181); the engine-side constants no file holds are [`PlaneHost::ASSUMED`].

use xivsim_xivformats::layer::{mat_point, mat_vector, LightInstance, Mat4};

/// `K = 5/255` (`14214f17c`): the level at which the range is cut (14 §2).
pub const RANGE_CUT: f32 = 5.0 / 255.0;

/// OPEN (14 §4): the mapping attenuation mode 0 / 1 / 2 -> PS variant Linear / Quadratic / Cubic is INFERRED from the
/// key names and the exponents of the range formula; the key constructor was not followed. `true` = use that mapping.
pub const ATTENUATION_MODE_IS_EXPONENT: bool = true;

/// OPEN (14 §4): the `ApplyConeAttenuation_Enable` variant (a fade between the two cone cosines) was not read; the
/// hard cut at `cos(theta2 / 2)` of the `_Disable` variant is used. `false` = hard cut.
pub const SPOT_CONE_FADE: bool = false;

/// vec4 per light in the light buffer: the 4 of [`GpuLight`] then its 6 plane records (`LIGHT_STRIDE` of `bg.wesl`).
pub const LIGHT_STRIDE: usize = 10;

/// GPU record of one light (4 x vec4 + the 6 vec4 of [`GpuLight::plane`], WGSL `LevelLight` of `bg.wesl`). Positions in
/// the Bevy world frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct GpuLight {
    /// xyz position (line: segment end A; plane: centre of the bounding sphere of its volume), w range R (yalms; plane:
    /// radius of that sphere, for the grid and the reduced set)
    pub pos_range: [f32; 4],
    /// rgb diffuse colour (stored squared, x fade), w light type (2 point, 3 spot, 4 plane, 5 line)
    pub color: [f32; 4],
    /// xyz spot axis (unit) (line: segment vector B, not unit), w `cos(theta2 / 2)` (-2 for a point or line light: no cone)
    pub axis: [f32; 4],
    /// x attenuation mode (0 linear, 1 quadratic, 2 cubic), y `A.w = 1 / RangeRate`, z `A.z = 1 / R^2`,
    /// w `cos(theta1 / 2)` (kept for the `_Enable` fade, unused while [`SPOT_CONE_FADE`] is false);
    /// for a line: `cb2[4].x = 1 / |B|^2`
    pub att: [f32; 4],
    /// Plane light only (zero otherwise), `cb2` of the game's plane function ([`PlaneLight`], plane-light.md S1):
    /// `[0..3]` xyz = rows of `L^-1` (world -> light-local, `cb2[10..12]`), w = translation (so
    /// `P_loc = (dot(r0, P) + r0.w, ..)`); `[3]` xyz = direction `D_world` of the light (the shader reads `-D`), w = max
    /// ray `cb2[5].z`; `[4]` xyz = plane axis `cb2[9]`, w = 1 when the mask texture applies (PS 181), else 0 (PS 130);
    /// `[5]` = `(cb2[7].x, cb2[7].y, cb2[8].x, cb2[8].y)`.
    pub plane: [[f32; 4]; 6],
}

/// Header of the light buffer (14 x vec4, WGSL `LevelScene`).
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct GpuLevelHeader {
    /// SH ambient per channel `v_c` (22 §1)
    pub sh_r: [f32; 4],
    pub sh_g: [f32; 4],
    pub sh_b: [f32; 4],
    /// x `S` (ambient clamp), y light count, z ambient factor of the lit pass (0.6, `03_lighting.md` §1), w exposure
    pub misc: [f32; 4],
    /// `bg_composite` ambient inputs ([`Cb2Fill`], WGSL `LevelScene.ctl` .. `sky_b`; docs/tech/decor-re/ambient.md §8)
    /// x mode (1 = bg_composite transcription, 0 = old `0.6 amb^2`), y environment cube present, z `cb2[7].w`
    /// (volume shRecipScale), w `cb2[0].y` (skyShRecipScale)
    pub ctl: [f32; 4],
    /// `cb2[8]`: attenuation slope, intercept, value, skyVisibility
    pub att: [f32; 4],
    /// `cb2[9]`: reflectionScale, reflectionOffset, bakeLightRate, envLocationIndex
    pub refl: [f32; 4],
    /// `cb3[0]` `g_BGAmbientParameter`: rgb colour, w scale
    pub bg_amb: [f32; 4],
    /// `cb2[4..6]`: volume SH, one vec4 per channel
    pub vol: [[f32; 4]; 3],
    /// `cb2[1..3]`: sky SH, one vec4 per channel
    pub sky: [[f32; 4]; 3],
    /// light grid ([`LightGrid`]): xyz origin, w 1 / cell size
    pub grid_o: [f32; 4],
    /// xyz cells per axis, w 1 when the grid is used (0: the shader loops over every light)
    pub grid_d: [f32; 4],
    /// x word offset of the list of the lights that reach beyond the grid, y its length, z 0, w offset (vec4) of the
    /// grid words in the buffer, which is the light count x 4
    pub grid_g: [f32; 4],
}

/// Fewer lights than this: the shader loops over all of them (a grid costs more than it saves).
pub const GRID_MIN_LIGHTS: usize = 24;
/// Lights whose range exceeds this (yalms) are not "local": they are in every cell they overlap and alone outside the grid.
pub const GRID_LOCAL_RANGE: f32 = 48.0;
/// Edge of a grid cell (yalms), grown when the grid would pass [`GRID_MAX_CELLS`].
pub const GRID_CELL: f32 = 8.0;
pub const GRID_MAX_CELLS: usize = 150_000;

/// Uniform grid over the level, so that a fragment loops over the lights that can reach it instead of all of them
/// (`bg.wesl` `level_diffuse`). Exact: a cell lists, in light order, every light whose range box overlaps the cell, and
/// the shader still tests the range itself, so the image is the one of the loop over all lights. Words: per cell
/// `(offset, count)`, then the list of the lights beyond the grid (the large ones), then the cell lists.
#[derive(Clone, Debug, PartialEq)]
pub struct LightGrid {
    pub origin: [f32; 3],
    pub cell: f32,
    pub dims: [u32; 3],
    pub outside: (u32, u32),
    pub words: Vec<u32>,
}

impl LightGrid {
    /// `None` when the level has too few lights or no local light.
    pub fn build(lights: &[GpuLight]) -> Option<LightGrid> {
        if lights.len() < GRID_MIN_LIGHTS {
            return None;
        }
        // range box of each light (a line light: its segment, grown by the range)
        let boxes: Vec<([f32; 3], [f32; 3])> = lights
            .iter()
            .map(|l| {
                let r = l.pos_range[3] * 1.0002 + 0.001;
                let a = [l.pos_range[0], l.pos_range[1], l.pos_range[2]];
                let b = if l.color[3] > 4.5 { [a[0] + l.axis[0], a[1] + l.axis[1], a[2] + l.axis[2]] } else { a };
                (std::array::from_fn(|i| a[i].min(b[i]) - r), std::array::from_fn(|i| a[i].max(b[i]) + r))
            })
            .collect();
        let local: Vec<usize> = (0..lights.len()).filter(|&i| lights[i].pos_range[3] <= GRID_LOCAL_RANGE).collect();
        if local.is_empty() {
            return None;
        }
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        for &i in &local {
            for a in 0..3 {
                lo[a] = lo[a].min(boxes[i].0[a]);
                hi[a] = hi[a].max(boxes[i].1[a]);
            }
        }
        let mut cell = GRID_CELL;
        let dims = loop {
            let d: [u32; 3] = std::array::from_fn(|a| (((hi[a] - lo[a]) / cell).ceil() as u32).max(1));
            if (d[0] as usize) * (d[1] as usize) * (d[2] as usize) <= GRID_MAX_CELLS {
                break d;
            }
            cell *= 1.25;
        };
        let inv = 1.0 / cell;
        let n = (dims[0] * dims[1] * dims[2]) as usize;
        // `XIVSIM_LIGHT_GRID_BOX=1`: the former lists (every light whose range box touches the cell), for the A/B of the image
        let box_only = std::env::var_os("XIVSIM_LIGHT_GRID_BOX").is_some();
        // Count memberships in the GPU header itself. One list per cell
        // caused thousands of small allocations on a live change of room.
        let mut words = vec![0u32; 2 * n];
        let outside_off = words.len() as u32;
        let mut pairs = Vec::<(u32, u32)>::with_capacity(n);
        for (i, (bl, bh)) in boxes.iter().enumerate() {
            if lights[i].pos_range[3] > GRID_LOCAL_RANGE {
                words.push(i as u32);
            }
            let range = |a: usize| -> Option<(u32, u32)> {
                let l = ((bl[a] - lo[a]) * inv).floor().max(0.0);
                let h = ((bh[a] - lo[a]) * inv).floor().min(dims[a] as f32 - 1.0);
                (h >= l).then_some((l as u32, h as u32))
            };
            let (Some(x), Some(y), Some(z)) = (range(0), range(1), range(2)) else { continue };
            for iz in z.0..=z.1 {
                for iy in y.0..=y.1 {
                    for ix in x.0..=x.1 {
                        let c = [ix, iy, iz];
                        let cmin: [f32; 3] = std::array::from_fn(|a| lo[a] + c[a] as f32 * cell);
                        if box_only || cell_may_be_reached(&lights[i], cmin, cell) {
                            let index = (iz * dims[1] + iy) * dims[0] + ix;
                        words[2 * index as usize + 1] += 1;
                        pairs.push((index, i as u32));
                        }
                    }
                }
            }
        }
        let outside = (outside_off, words.len() as u32 - outside_off);
        // Prefix ends become start offsets when filled backwards. Reverse
        // traversal preserves the light order, including for overlapping cells.
        let mut end = words.len() as u32;
        for header in words[..2 * n].chunks_exact_mut(2) {
            end += header[1];
            header[0] = end;
        }
        words.resize(end as usize, 0);
        for (cell, light) in pairs.into_iter().rev() {
            let at = &mut words[2 * cell as usize];
            *at -= 1;
            let index = *at as usize;
            words[index] = light;
        }
        Some(LightGrid { origin: lo, cell, dims, outside, words })
    }
}

/// False only when no point of the cell (the cube of edge `cell` at `cmin`) can be reached by the light: farther than its range
/// (the point, or the closest point of the segment of a line light) or outside its cone, with margins that absorb the float
/// rounding of the GPU (the shader tests the same two things per pixel, so a cell that drops a light drops only zero terms).
/// Plane lights are kept: their volume is not a sphere or a cone.
fn cell_may_be_reached(l: &GpuLight, cmin: [f32; 3], cell: f32) -> bool {
    if l.color[3] > 3.5 && l.color[3] < 4.5 {
        return true;
    }
    let pad = 0.02 + cell * 0.001;
    let range = f64::from(l.pos_range[3]) * 1.0002 + 0.001;
    let a = [f64::from(l.pos_range[0]), f64::from(l.pos_range[1]), f64::from(l.pos_range[2])];
    let lo: [f64; 3] = std::array::from_fn(|k| f64::from(cmin[k]) - f64::from(pad));
    let hi: [f64; 3] = std::array::from_fn(|k| f64::from(cmin[k]) + f64::from(cell) + f64::from(pad));
    let centre: [f64; 3] = std::array::from_fn(|k| 0.5 * (lo[k] + hi[k]));
    let half = 0.5 * 3f64.sqrt() * (hi[0] - lo[0]);
    if l.color[3] > 4.5 {
        // a line light: the segment A .. A + B against the sphere that holds the cell
        let b = [f64::from(l.axis[0]), f64::from(l.axis[1]), f64::from(l.axis[2])];
        let bb: f64 = b.iter().map(|v| v * v).sum();
        let t = if bb > 0.0 { ((0..3).map(|k| (centre[k] - a[k]) * b[k]).sum::<f64>() / bb).clamp(0.0, 1.0) } else { 0.0 };
        let d2: f64 = (0..3).map(|k| (centre[k] - a[k] - t * b[k]).powi(2)).sum();
        return d2.sqrt() <= range + half;
    }
    // the closest point of the cell to the light
    let d2: f64 = (0..3).map(|k| (a[k].clamp(lo[k], hi[k]) - a[k]).powi(2)).sum();
    if d2 > range * range {
        return false;
    }
    if l.axis[3] > -1.5 {
        let axis = [f64::from(l.axis[0]), f64::from(l.axis[1]), f64::from(l.axis[2])];
        let n = axis.iter().map(|v| v * v).sum::<f64>().sqrt();
        let v: [f64; 3] = std::array::from_fn(|k| centre[k] - a[k]);
        let dv = v.iter().map(|x| x * x).sum::<f64>().sqrt();
        if n > 0.0 && dv > half * 1.001 {
            let ang = ((0..3).map(|k| v[k] * axis[k]).sum::<f64>() / (n * dv)).clamp(-1.0, 1.0).acos();
            let seen = (half * 1.001 / dv).min(1.0).asin();
            let cone = f64::from(l.axis[3]).clamp(-1.0, 1.0).acos();
            if ang - seen > cone + 0.002 {
                return false;
            }
        }
    }
    true
}

/// The part of `cb2` / `cb3` the host fills for `bg_composite` (one global volume, `paramNum = 1`, so the volume loop
/// of the shader does not run and the volume is the fallback, asm l.315-337).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cb2Fill {
    pub vol: [[f32; 4]; 3],
    pub sky: [[f32; 4]; 3],
    pub sh_recip: f32,
    pub sky_recip: f32,
    pub att: [f32; 4],
    pub refl: [f32; 4],
    pub bg_amb: [f32; 4],
}

/// How the game fills `cb2` / `cb3` from the `.amb` is NOT PROVEN (ambient.md §8 (c): 3 vec4 of 4 coefficients per
/// volume do not hold the 27 floats of L2; the host conversion was not read). The most direct choice from the file
/// format, in ONE place:
/// - volume SH = the L0 + L1 bands of each channel, packed as the character path proves for its own `dp4((N, 1), v_c)`
///   (22 §1: `v_c = (k1 C3, k1 C1, k1 C2, k0 C0)`; the same packing as [`pack_sh`] at gain 1);
/// - sky SH = the same coefficients (the file has no separate sky);
/// - `cb2[7].w` = 1 and `cb2[0].y` = 1 (`.amb` values are about 0.05: the saturate does not act, so a reciprocal
///   scale of 1 is the identity);
/// - `cb2[8]` = (0, 1, 0, 1): attenuation by view depth off (a constant 1), sky visibility 1;
/// - `cb2[9]` = (1, 0, 1, 0): reflection scale 1, offset 0, baked-light rate 1 (take the cube as is), cube slice 0;
/// - `cb3[0]` = (0, 0, 0, 1): the ambient colour fallback is not used (scale 1 selects the SH).
pub fn cb2_fill_from_amb(sh: &[[f32; 9]; 3]) -> Cb2Fill {
    let (v, _s) = pack_sh(sh, 1.0);
    Cb2Fill { vol: v, sky: v, sh_recip: 1.0, sky_recip: 1.0, att: [0.0, 1.0, 0.0, 1.0], refl: [1.0, 0.0, 1.0, 0.0], bg_amb: [0.0, 0.0, 0.0, 1.0] }
}

/// `XIVSIM_BG_AMBIENT=old|new` (debug): `old` is the character-derived `0.6 amb^2`, anything else (default) the
/// `bg_composite` transcription.
pub fn ambient_mode_new() -> bool {
    !matches!(std::env::var("XIVSIM_BG_AMBIENT").as_deref(), Ok("old"))
}

/// One level light converted to engine values (game frame), before the Bevy offset.
#[derive(Clone, Debug, PartialEq)]
pub struct EngineLight {
    pub instance_id: u32,
    pub specular_enabled: bool,
    pub light_type: i32,
    pub position: [f32; 3],
    pub axis: [f32; 3],
    /// squared colour, fade 1
    pub color: [f32; 3],
    pub mode: u8,
    pub range: f32,
    pub inv_range_rate: f32,
    pub cos_inner: f32,
    pub cos_outer: f32,
    /// the plane's own values (type 4 only)
    pub plane: Option<PlaneLight>,
    /// Byte `+0x5a` of the instance (bit `0x04` of the engine light): the light may take a shadow slot
    /// ([`super::shadow_lights`]).
    pub shadow_slot: bool,
    /// Weight of the camera distance in the ranking of the shadow slots (`+0x68` of the instance, [`LightInstance::rank_weight`]).
    pub rank_weight: f32,
}

/// Why a light is not drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LightSkip {
    /// directional (1) light, or a plane (4) the port does not cover (attenuation other than Quadratic, axis taken from
    /// the directional light, plane-light.md S1 / S2): not ported
    UnsupportedType(i32),
    /// `R <= 0.01` (14 §3)
    NoRange,
}

/// Attenuation mode from the LGB `Attenuation` field (14 §2, thresholds 1.2 and 2.2).
pub fn attenuation_mode(attenuation: f32) -> u8 {
    if attenuation <= 1.2 {
        0
    } else if attenuation <= 2.2 {
        1
    } else {
        2
    }
}

/// Range in yalms (14 §2) of a squared colour maximum `m`, fade 1.
pub fn light_range(light_type: i32, m: f32, range_rate: f32, mode: u8) -> f32 {
    if light_type == 1 || light_type == 6 {
        return 10_000.0;
    }
    let x = m / (range_rate.max(1.0) * RANGE_CUT);
    match mode {
        0 => x,
        1 => x.sqrt(),
        _ => x.cbrt(),
    }
}

/// Segment (A, B) of a line light (type 5), game frame; the shader's segment is `[A, A + B]` (`linelighting`:
/// `t = sat(dot(B, P - A) cb2[4].x)`, `Q = A + t B`).
///
/// NOT PROVEN (lights.md "NON PROUVE"): what the host writes into `cb2[0]`, `cb2[1]` and `cb2[4].x` for a line, and
/// whether `scale.x` is a length or a half-length. The most direct choice: `B` = local X axis of the instance times
/// `scale.x` (the matrix X column), `A` = the instance position. `XIVSIM_BG_LINE` (debug) compares conventions:
/// `a_plus_b` (default) segment from A to A + B; `centered` segment centred on the position (A = pos - B/2);
/// `off` draws no line light. `cb2[4].x` = `1 / |B|^2` is set by [`EngineLight::gpu`].
pub fn line_segment(world: &Mat4) -> Option<([f32; 3], [f32; 3])> {
    let b = mat_vector(world, [1.0, 0.0, 0.0]);
    let p = mat_point(world, [0.0; 3]);
    match std::env::var("XIVSIM_BG_LINE").as_deref() {
        Ok("off") => None,
        Ok("centered") => Some(([p[0] - b[0] * 0.5, p[1] - b[1] * 0.5, p[2] - b[2] * 0.5], b)),
        _ => Some((p, b)),
    }
}

/// The constants of the plane light that the game's renderer fills and no file holds, in ONE place (the water has the same
/// pattern, `WaterHost::ASSUMED`). `ASSUMED` is what the engine uses; each field says what the shader reads, why the value
/// is unknown and why this one. A value is never tuned to make the picture look right. Listed in docs/tech/decor.md S6.2.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaneHost {
    /// `cb2[5].z` = `B+0x58` (plane-light.md S1: "defaut 10000"): the ray length beyond which a pixel is rejected. [ASSUMPTION]
    /// 10000, the default of the note; where a non-default value would come from was not read. The range cut `u > 1` (R is
    /// about 10.7 y for both DSR lights) acts long before it.
    pub max_ray: f32,
    /// Product `B+0x34 x f_lod x G+0x1148` of `cb2[2]` (fade x level-of-detail x global diffuse gain). [ASSUMPTION] 1: the
    /// same value as the point and spot lights of the engine (which apply no factor), none of the three was read as a file value.
    pub colour_scale: f32,
    /// `r1.w` of the pixel shaders: occlusion x shadow factor read from the G-buffer (`t1`, `t6`), which the forward bg shader
    /// does not have (`GB_AO` of `bg.wesl`). [ASSUMPTION] 1 (no occlusion, and both DSR lights have no shadow slot).
    pub occlusion: f32,
    /// Sign of `PlaneRotX / PlaneRotY` in `Mrot = Rx x Ry` (`B+0x70 / B+0x74`): +1 = the right-handed rotations of
    /// `Transform::matrix`. [ASSUMPTION] +1, the note gives the matrix functions but not their sign convention; both DSR
    /// lights have 0 / 0, so it does not act.
    pub rotation_handedness: f32,
    /// Address mode of `g_SamplerLight` (the mask `t9`, `s8`): its sampler state was not read. [ASSUMPTION] clamp + linear,
    /// no mip chain (level 0 only); inside the plane `0.5 - uv x cb2[8]` is in [0, 1], so the address mode does not act there.
    pub mask_clamp: bool,
    /// OPEN (plane-light.md S1, "Volume de dessin"): the game draws the box `W` and shades the pixels inside it; the port
    /// tests the pixel shader's own rejections only (`P_loc.z >= 0`, `u <= 1`, the edge fade), which bound the same volume
    /// when `PlaneRotX = PlaneRotY = 0` (both DSR lights). The unit box that `W` scales was not read: [ASSUMPTION]
    /// `[-1/2, 1/2]^2 x [0, 1]` (local z from the plane to `R`, as the shader's rejections), used only for the bounding
    /// sphere of the grid (a culling bound, not a shading term). `false` = the sphere of the box centred on the light.
    pub unit_box_from_plane: bool,
}

impl PlaneHost {
    pub const ASSUMED: PlaneHost =
        PlaneHost { max_ray: 10_000.0, colour_scale: 1.0, occlusion: 1.0, rotation_handedness: 1.0, mask_clamp: true, unit_box_from_plane: true };
}

/// What the plane light needs beyond a point light (plane-light.md S1), game frame. `T` = the light's transform.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaneLight {
    /// world directions (unit) of the light's local x, y, z axes: the columns of `Q(T.quat)`
    pub basis: [[f32; 3]; 3],
    /// `cb2[9]`: `(0, 0, 1) x Mrot`, the plane axis in the light's local frame
    pub axis_local: [f32; 3],
    /// `D_world = (0, 0, 1) x Mrot x Q(T.quat)`; the pixel shader reads `-D`
    pub dir: [f32; 3],
    /// `cb2[7].xy` = `sqrt(sx^2 + sy^2) / h` (both)
    pub fade_k: [f32; 2],
    /// `cb2[8].xy` = `1 / (2h + sx)`, `1 / (2h + sy)`
    pub inv_size: [f32; 2],
    /// `(2h + sx, 2h + sy)`, the x / y extent of the box `W`
    pub size: [f32; 2],
    /// the mask texture path of the instance (lower case), empty = none
    pub texture: String,
    pub host: PlaneHost,
}

impl PlaneLight {
    /// `h = max(CC / 50, 1e-4)`, `Mrot`, `cb2[7..9]` of plane-light.md S1 from the LGB values and the placed matrix.
    pub fn new(l: &LightInstance, world: &Mat4, host: PlaneHost) -> PlaneLight {
        let cols = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|e| mat_vector(world, e));
        let len = |v: [f32; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let basis = cols.map(|c| {
            let n = len(c).max(1e-12);
            [c[0] / n, c[1] / n, c[2] / n]
        });
        let (sx, sy) = (len(cols[0]), len(cols[1]));
        let h = (l.attenuation_cone_coefficient / 50.0).max(1e-4);
        // Mrot = Rx(PlaneRotX) x Ry(PlaneRotY), row vectors: (0, 0, 1) goes through Rx, then Ry
        let (a, b) = (l.plane_light_rotation_x * host.rotation_handedness, l.plane_light_rotation_y * host.rotation_handedness);
        let (sa, ca) = a.sin_cos();
        let (sb, cb) = b.sin_cos();
        let v = [0.0, -sa, ca];
        let axis_local = [cb * v[0] + sb * v[2], v[1], -sb * v[0] + cb * v[2]];
        let dir = std::array::from_fn(|i| basis[0][i] * axis_local[0] + basis[1][i] * axis_local[1] + basis[2][i] * axis_local[2]);
        let k = (sx * sx + sy * sy).sqrt() / h;
        PlaneLight {
            basis,
            axis_local,
            dir,
            fade_k: [k, k],
            inv_size: [1.0 / (2.0 * h + sx), 1.0 / (2.0 * h + sy)],
            size: [2.0 * h + sx, 2.0 * h + sy],
            texture: l.texture_path.to_ascii_lowercase(),
            host,
        }
    }
}

/// Converts a `LayLight` placed by `world` (game frame) to engine values.
pub fn engine_light(instance_id: u32, l: &LightInstance, world: &Mat4) -> Result<EngineLight, LightSkip> {
    if !matches!(l.light_type, 2 | 3 | 4 | 5) {
        return Err(LightSkip::UnsupportedType(l.light_type));
    }
    // plane: only the Quadratic variants (130 / 181, `Attenuation` 2.0 -> mode 1) were read, and the axis of a light that
    // follows the directional light (`B+0x18` bit 4) comes from the weather: neither is ported
    // `XIVSIM_BG_PLANE=off` (debug, before / after captures): draws no plane light, as before the port
    if l.light_type == 4
        && (attenuation_mode(l.attenuation) != 1 || l.follows_directional_light != 0 || std::env::var("XIVSIM_BG_PLANE").as_deref() == Ok("off"))
    {
        return Err(LightSkip::UnsupportedType(4));
    }
    let c = |b: u8| {
        let v = b as f32 / 255.0 * l.intensity;
        v * v
    };
    let color = [c(l.color[0]), c(l.color[1]), c(l.color[2])];
    let m = color[0].max(color[1]).max(color[2]);
    let mode = attenuation_mode(l.attenuation);
    let range = light_range(l.light_type, m, l.range_rate, mode);
    if range <= 0.01 {
        return Err(LightSkip::NoRange);
    }
    let a = mat_vector(world, [0.0, 0.0, 1.0]);
    let n = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-12);
    let half = |deg: f32| (deg.to_radians() * 0.5).cos();
    let (position, axis) = if l.light_type == 5 {
        line_segment(world).ok_or(LightSkip::UnsupportedType(5))?
    } else {
        (mat_point(world, [0.0; 3]), [a[0] / n, a[1] / n, a[2] / n])
    };
    if l.character_shadow_enabled != 0 && std::env::var_os("XIVSIM_LIGHT_SHADOWS_LOG").is_some() {
        eprintln!(
            "light-shadow instance {instance_id}: type {} +0x59 {} +0x5a {} +0x5b {} clip {} cone {} +{} intensity {} spec {} follows_dir {}",
            l.light_type, l.bg_shadow_enabled, l.character_shadow_enabled, l.render_byte_11d, l.shadow_clip_range, l.cone_degree, l.attenuation_cone_coefficient, l.intensity, l.specular_enabled, l.follows_directional_light
        );
    }
    let plane = (l.light_type == 4).then(|| PlaneLight::new(l, world, PlaneHost::ASSUMED));
    let axis = plane.as_ref().map_or(axis, |p| p.dir);
    Ok(EngineLight {
        instance_id,
        specular_enabled: l.specular_enabled != 0,
        light_type: l.light_type,
        position,
        axis,
        color,
        mode,
        range,
        inv_range_rate: 1.0 / l.range_rate.max(1.0),
        cos_inner: half(l.cone_degree.min(170.0)),
        cos_outer: half((l.cone_degree + l.attenuation_cone_coefficient).min(175.0)),
        plane,
        shadow_slot: l.character_shadow_enabled != 0,
        rank_weight: l.rank_weight,
    })
}

impl EngineLight {
    /// The GPU record, positions shifted by `offset` (game frame -> Bevy world: minus the arena centre).
    pub fn gpu(&self, offset: [f32; 3]) -> GpuLight {
        self.gpu_with_mask(offset, None)
    }

    /// [`gpu`](Self::gpu) for a level whose plane-light mask texture is `mask` (its path, lower case): the plane lights that
    /// name it use the masked variant (PS 181), the others PS 130.
    pub fn gpu_with_mask(&self, offset: [f32; 3], mask: Option<&str>) -> GpuLight {
        if let Some(pl) = &self.plane {
            return self.gpu_plane(pl, offset, mask);
        }
        let p = self.position;
        // line: `att.w` = `cb2[4].x` = 1 / |B|^2 (axis holds B, not a unit vector)
        let aw = if self.light_type == 5 {
            1.0 / (self.axis[0] * self.axis[0] + self.axis[1] * self.axis[1] + self.axis[2] * self.axis[2]).max(1e-12)
        } else {
            self.cos_inner
        };
        GpuLight {
            pos_range: [p[0] + offset[0], p[1] + offset[1], p[2] + offset[2], self.range],
            color: [self.color[0], self.color[1], self.color[2], self.light_type as f32],
            axis: [self.axis[0], self.axis[1], self.axis[2], if self.light_type == 3 { self.cos_outer } else { -2.0 }],
            att: [self.mode as f32, self.inv_range_rate, 1.0 / (self.range * self.range), aw],
            plane: [[0.0; 4]; 6],
        }
    }

    /// The record of a plane light (plane-light.md S1): `cb2[0..24]` re-expressed in the Bevy world frame, where the shader
    /// works on world positions (`P_loc = cb2[10..12] . P_view` becomes `L^-1 . P_world`, `L` = the light's rotation and
    /// position, no scale).
    fn gpu_plane(&self, pl: &PlaneLight, offset: [f32; 3], mask: Option<&str>) -> GpuLight {
        let pos = [self.position[0] + offset[0], self.position[1] + offset[1], self.position[2] + offset[2]];
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let row = |k: usize| [pl.basis[k][0], pl.basis[k][1], pl.basis[k][2], -dot(pl.basis[k], pos)];
        // bounding sphere of the box (2h + sx, 2h + sy, R): centre half way along the axis, radius half the diagonal
        let r = self.range;
        let (centre, radius) = if pl.host.unit_box_from_plane {
            let c = std::array::from_fn(|i| pos[i] + pl.dir[i] * r * 0.5);
            (c, 0.5 * (pl.size[0] * pl.size[0] + pl.size[1] * pl.size[1] + r * r).sqrt())
        } else {
            (pos, (pl.size[0] * pl.size[0] + pl.size[1] * pl.size[1] + r * r).sqrt())
        };
        let s = pl.host.colour_scale;
        let masked = !pl.texture.is_empty() && mask == Some(pl.texture.as_str());
        GpuLight {
            pos_range: [centre[0], centre[1], centre[2], radius],
            color: [self.color[0] * s, self.color[1] * s, self.color[2] * s, 4.0],
            axis: [0.0, 0.0, 0.0, -2.0],
            att: [self.mode as f32, self.inv_range_rate, 1.0 / (r * r), 0.0],
            plane: [
                row(0),
                row(1),
                row(2),
                [pl.dir[0], pl.dir[1], pl.dir[2], pl.host.max_ray],
                [pl.axis_local[0], pl.axis_local[1], pl.axis_local[2], if masked { 1.0 } else { 0.0 }],
                [pl.fade_k[0], pl.fade_k[1], pl.inv_size[0], pl.inv_size[1]],
            ],
        }
    }

    /// CPU copy of the plane light's diffuse term at a world point `p` with normal `n` (game frame): the formulas of
    /// plane-light.md S1 / S2 (PS 130, and PS 181 when `mask` is given: the texel at `(0.5 - uv x cb2[8])`, squared). The
    /// shader of `bg.wesl` is the same arithmetic.
    pub fn plane_diffuse_at(&self, p: [f32; 3], n: [f32; 3], lut: &[f32], mask: Option<&dyn Fn([f32; 2]) -> [f32; 3]>) -> [f32; 3] {
        let Some(pl) = &self.plane else { return [0.0; 3] };
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let d = [p[0] - self.position[0], p[1] - self.position[1], p[2] - self.position[2]];
        let loc = [dot(pl.basis[0], d), dot(pl.basis[1], d), dot(pl.basis[2], d)];
        if loc[2] < 0.0 {
            return [0.0; 3];
        }
        let t = -loc[2] / pl.axis_local[2];
        let ray = pl.axis_local.map(|a| a * t);
        let dist2 = dot(ray, ray);
        if dist2.sqrt() > pl.host.max_ray {
            return [0.0; 3];
        }
        let u = dist2 / (self.range * self.range);
        if 1.0 - u < 0.0 {
            return [0.0; 3];
        }
        let uv = [pl.axis_local[0] * t + loc[0], pl.axis_local[1] * t + loc[1]];
        let a = [uv[0] * pl.inv_size[0] + 0.5, uv[1] * pl.inv_size[1] + 0.5];
        let b = [0.5 - uv[0] * pl.inv_size[0], 0.5 - uv[1] * pl.inv_size[1]];
        let s = [(a[0].min(b[0]) * pl.fade_k[0]).clamp(0.0, 1.0), (a[1].min(b[1]) * pl.fade_k[1]).clamp(0.0, 1.0)];
        let m = s[0].min(s[1]);
        let fade = m * m;
        let ndl = (-dot(n, pl.dir)).clamp(0.0, 1.0);
        if fade <= 0.0 || ndl <= 0.0 {
            return [0.0; 3];
        }
        // dist2 = 0 (a pixel on the plane): the game divides by 0 and `mul_sat` gives 1
        let att = if dist2 > 0.0 { (lut_sample(lut, u) * self.inv_range_rate / dist2).clamp(0.0, 1.0) } else { 1.0 };
        let k = fade * att * pl.host.occlusion * ndl;
        let mk = mask.map_or([1.0; 3], |f| f(b).map(|v| v * v));
        let s = pl.host.colour_scale;
        std::array::from_fn(|i| k * mk[i] * self.color[i] * s)
    }

    /// CPU copy of the shader's diffuse term at a point with normal `n` (game frame), for checks against the tables of
    /// 14 §6-§7 and for the character "main light" estimate. `lut` = the attenuation LUT (256 values 0..1).
    pub fn diffuse_at(&self, p: [f32; 3], n: [f32; 3], lut: &[f32]) -> [f32; 3] {
        // a plane light is not a point light (its own term: [`plane_diffuse_at`](Self::plane_diffuse_at)); nothing proves
        // the character pass reads it, so it stays out of this estimate
        if self.plane.is_some() {
            return [0.0; 3];
        }
        let l =[self.position[0] - p[0], self.position[1] - p[1], self.position[2] - p[2]];
        let d2 = l[0] * l[0] + l[1] * l[1] + l[2] * l[2];
        let u = d2 / (self.range * self.range);
        if u > 1.0 || d2 <= 0.0 {
            return [0.0; 3];
        }
        let d = d2.sqrt();
        let ln = [l[0] / d, l[1] / d, l[2] / d];
        if self.light_type == 3 && -(ln[0] * self.axis[0] + ln[1] * self.axis[1] + ln[2] * self.axis[2]) < self.cos_outer {
            return [0.0; 3];
        }
        let lu = lut_sample(lut, u);
        let aw = self.inv_range_rate;
        let att = match self.mode {
            0 => lu * aw / d,
            1 => aw / d2 * lu,
            _ => aw * lu / (d * d2),
        }
        .clamp(0.0, 1.0);
        let ndl = (n[0] * ln[0] + n[1] * ln[1] + n[2] * ln[2]).clamp(0.0, 1.0);
        [self.color[0] * att * ndl, self.color[1] * att * ndl, self.color[2] * att * ndl]
    }
}

/// Linear sample of a 1D LUT at `u` in [0, 1] with clamp-to-edge texel centres (the GPU sampler's rule).
pub fn lut_sample(lut: &[f32], u: f32) -> f32 {
    if lut.is_empty() {
        return 1.0;
    }
    let x = (u.clamp(0.0, 1.0) * lut.len() as f32 - 0.5).clamp(0.0, (lut.len() - 1) as f32);
    let i = x.floor() as usize;
    let j = (i + 1).min(lut.len() - 1);
    let f = x - i as f32;
    lut[i] * (1.0 - f) + lut[j] * f
}

/// The light the directional map (the characters' cascade of Bevy's sun) stands for, as `index + 1` in `lights` (0 = none). IMPLEMENTATION
/// CHOICE (not read from the game), the rendering of the default setting of the level light shadows (off): one map serves one light,
/// and in the arena of TEA P1 the one that lights the floor is the ceiling spot (docs/tech/decor.md): the brightest spot light.
pub fn shadow_light(lights: &[GpuLight]) -> usize {
    let lum = |l: &GpuLight| 0.29891 * l.color[0] + 0.58661 * l.color[1] + 0.11448 * l.color[2];
    lights
        .iter()
        .enumerate()
        .filter(|(_, l)| l.color[3] > 2.5 && l.color[3] < 3.5)
        .max_by(|a, b| lum(a.1).total_cmp(&lum(b.1)))
        .map_or(0, |(i, _)| i + 1)
}

/// Marks the light of [`shadow_light`] for the shader (`plane[0][1] = 1`, free for every light but a plane): its share is multiplied by
/// the visibility read in the directional map. Called only while no level light holds a map of its own.
pub fn mark_sun_light(lights: &mut [GpuLight]) {
    let i = shadow_light(lights);
    if i > 0 {
        lights[i - 1].plane[0][1] = 1.0;
    }
}

/// Index of the vec4 where the shadow table of the buffer starts: after the lights and the grid words (0 = no table).
pub fn shadow_table_offset(lights: usize, grid: Option<&LightGrid>) -> usize {
    lights.max(1) * LIGHT_STRIDE + grid.map_or(0, |g| g.words.len().div_ceil(4))
}

/// Writes the shadow slot of `slot_of` lights into the `plane[0][0]` of the lights (`slot + 1`, 0 = none; free for every light but
/// a plane) and returns the table the shader reads: a vec4 `(count, 0, 0, 0)` then, for each slot's light, its world position and its
/// type (2 point, 3 spot: `slots[k] = (x, y, z, type)`), which the shader matches to the Bevy light of that slot; after the
/// positions come the strengths of the shadows (`1 - fd`, the ramps of `shadow_lights::step_fade`), four to a vec4, slot `k` in
/// component `k % 4` of the vec4 `1 + count + k / 4` of the table (a slot with no value counts 1).
pub fn apply_shadow_slots(lights: &mut [GpuLight], slots: &[[f32; 4]], strengths: &[f32]) -> Vec<[f32; 4]> {
    let mut table = vec![[slots.len() as f32, 0.0, 0.0, 0.0]];
    for (k, s) in slots.iter().enumerate() {
        if let Some(l) = lights.iter_mut().find(|l| l.color[3] == s[3] && l.pos_range[..3] == s[..3]) {
            l.plane[0][0] = (k + 1) as f32;
        }
        table.push([s[0], s[1], s[2], s[3]]);
    }
    for chunk in 0..slots.len().div_ceil(4) {
        let mut v = [1.0f32; 4];
        for (j, x) in v.iter_mut().enumerate() {
            *x = strengths.get(chunk * 4 + j).copied().unwrap_or(1.0).clamp(0.0, 1.0);
        }
        table.push(v);
    }
    table
}

/// SH ambient packing (22 §1): `v_c = g (k1 C[3], k1 C[1], k1 C[2], k0 C[0])` and `S`.
pub fn pack_sh(sh: &[[f32; 9]; 3], gain: f32) -> ([[f32; 4]; 3], f32) {
    const K0: f32 = 0.886_227;
    const K1: f32 = 1.023_327;
    let v = |c: &[f32; 9]| [gain * K1 * c[3], gain * K1 * c[1], gain * K1 * c[2], gain * K0 * c[0]];
    let out = [v(&sh[0]), v(&sh[1]), v(&sh[2])];
    let s = out.iter().map(|c| c.iter().map(|x| x.abs()).sum::<f32>()).fold(0.0f32, f32::max);
    (out, s)
}

/// The bytes of the light storage buffer: header then lights.
pub fn buffer_bytes(header: &GpuLevelHeader, lights: &[GpuLight], grid: Option<&LightGrid>, shadow_table: &[[f32; 4]]) -> Vec<[f32; 4]> {
    let mut v: Vec<[f32; 4]> = vec![header.sh_r, header.sh_g, header.sh_b, header.misc, header.ctl, header.att, header.refl, header.bg_amb];
    v.extend_from_slice(&header.vol);
    v.extend_from_slice(&header.sky);
    v.extend_from_slice(&[header.grid_o, header.grid_d, header.grid_g]);
    for l in lights {
        v.extend_from_slice(&[l.pos_range, l.color, l.axis, l.att]);
        v.extend_from_slice(&l.plane);
    }
    if lights.is_empty() {
        // a runtime-sized array needs at least one element on some backends
        v.extend_from_slice(&[[0.0; 4]; LIGHT_STRIDE]);
    }
    // the grid words follow the lights, read in the shader as `bitcast<vec4<u32>>` of vec4 elements
    if let Some(g) = grid {
        for c in g.words.chunks(4) {
            let mut e = [0u32; 4];
            e[..c.len()].copy_from_slice(c);
            v.push(e.map(f32::from_bits));
        }
    }
    // the shadow table follows ([`shadow_table_offset`])
    v.extend_from_slice(shadow_table);
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_xivformats::layer::Transform;

    /// The slots land on the spot lights at the given positions only; the table lists the positions after the count.
    #[test]
    fn shadow_slots_mark_the_spots_and_fill_the_table() {
        let g = |ty: f32, x: f32| GpuLight { pos_range: [x, 1.0, 2.0, 5.0], color: [1.0, 1.0, 1.0, ty], ..Default::default() };
        let mut ls = vec![g(2.0, 7.0), g(3.0, 7.0), g(3.0, 8.0)];
        let table = apply_shadow_slots(&mut ls, &[[8.0, 1.0, 2.0, 3.0], [7.0, 1.0, 2.0, 3.0]], &[0.25, 1.0]);
        assert_eq!(table.len(), 4, "count, two positions, one vec4 of strengths");
        assert_eq!(table[3], [0.25, 1.0, 1.0, 1.0]);
        assert_eq!(table[0][0], 2.0);
        assert_eq!((ls[0].plane[0][0], ls[1].plane[0][0], ls[2].plane[0][0]), (0.0, 2.0, 1.0), "the point at x = 7 is not the spot of the slot");
        let table = apply_shadow_slots(&mut ls, &[[7.0, 1.0, 2.0, 2.0]], &[]);
        assert_eq!((table[1][3], ls[0].plane[0][0]), (2.0, 1.0), "a point takes a slot by its own type");
        assert_eq!(shadow_table_offset(3, None), 30);
    }

    /// The directional map stands for the brightest spot (type 3): it is the only light marked, none without a spot.
    #[test]
    fn the_sun_mark_goes_to_the_brightest_spot() {
        let g = |ty: f32, c: f32| GpuLight { color: [c, c, c, ty], ..Default::default() };
        let mut none = vec![g(2.0, 9.0), g(4.0, 9.0)];
        mark_sun_light(&mut none);
        assert!(none.iter().all(|l| l.plane[0][1] == 0.0), "points and planes do not cast");
        let mut ls = vec![g(2.0, 9.0), g(3.0, 0.5), g(3.0, 2.0), g(3.0, 1.0)];
        mark_sun_light(&mut ls);
        assert_eq!(ls.iter().map(|l| l.plane[0][1]).collect::<Vec<_>>(), vec![0.0, 0.0, 1.0, 0.0]);
    }

    fn light(ty: i32, rgb: [u8; 3], i: f32, att: f32, cone: f32, cc: f32) -> LightInstance {
        LightInstance {
            light_type: ty,
            attenuation: att,
            range_rate: 1.0,
            point_light_type: 0,
            attenuation_cone_coefficient: cc,
            cone_degree: cone,
            texture_path: String::new(),
            color: [rgb[0], rgb[1], rgb[2], 255],
            intensity: i,
            follows_directional_light: 0,
            render_flag_20: 0,
            render_flag_40: 0,
            unused_57: 0,
            specular_enabled: 1,
            bg_shadow_enabled: 1,
            character_shadow_enabled: 1,
            render_byte_11d: 0,
            shadow_clip_range: 0.01,
            plane_light_rotation_x: 0.0,
            plane_light_rotation_y: 0.0,
            merge_group_id: 0,
            rank_weight: 1.0,
        }
    }

    #[test]
    fn ranges_of_the_reference_table() {
        // 14 section 6: ceiling spot (248,241,220) x 35 att 2 -> R 243.1; blue spots I 25 att 3 -> 31.7;
        // floor lamps (255,223,159) x 2.5 att 3 -> 6.8; SGB spots I 2 att 3 -> 5.9
        let t = Transform { translation: [99.766, 35.816, 90.352], rotation: [1.0349, 1.1146, -0.4898], scale: [1.0; 3] };
        let spot = engine_light(8170097, &light(3, [248, 241, 220], 35.0, 2.0, 45.0, 10.0), &t.matrix()).unwrap();
        assert!((spot.range - 243.1).abs() < 0.2, "{}", spot.range);
        assert_eq!(spot.mode, 1);
        let blue = engine_light(1, &light(3, [156, 220, 255], 25.0, 3.0, 20.0, 25.0), &t.matrix()).unwrap();
        assert!((blue.range - 31.7).abs() < 0.1, "{}", blue.range);
        let lamp = engine_light(2, &light(2, [255, 223, 159], 2.5, 3.0, 0.0, 0.5), &t.matrix()).unwrap();
        assert!((lamp.range - 6.8).abs() < 0.05, "{}", lamp.range);
        // 14 section 7: white surface facing up at the centre lit by the ceiling spot = (0.813, 0.768, 0.640),
        // computed there with the LUT flat at 1 for u <= 0.5 (u = (37.1 / 243.1)^2 = 0.023)
        let e = spot.diffuse_at([100.0, 0.0, 100.0], [0.0, 1.0, 0.0], &[1.0; 256]);
        assert!((e[0] - 0.813).abs() < 0.005 && (e[1] - 0.768).abs() < 0.005 && (e[2] - 0.640).abs() < 0.005, "{e:?}");
        assert_eq!(engine_light(3, &light(4, [1, 1, 1], 1.0, 1.0, 0.0, 0.0), &t.matrix()), Err(LightSkip::UnsupportedType(4)));
    }

    #[test]
    fn boss2_light_line_becomes_an_accepted_segment() {
        // boss2_light line (d2az bg.lgb): translation (100, -13, 129), scale (20, 1, 1), type 5, att 3, I 4, colour ffae8e;
        // rot Y = 90 deg: the local X axis goes to world -Z (T Rz Ry Rx S), so B = (0, 0, -20)
        let t = Transform { translation: [100.0, -13.0, 129.0], rotation: [0.0, std::f32::consts::FRAC_PI_2, 0.0], scale: [20.0, 1.0, 1.0] };
        let e = engine_light(7, &light(5, [0xff, 0xae, 0x8e], 4.0, 3.0, 45.0, 0.5), &t.matrix()).unwrap();
        assert_eq!(e.light_type, 5);
        assert_eq!(e.position, [100.0, -13.0, 129.0]);
        let b = e.axis;
        assert!(b[0].abs() < 1e-4 && b[1].abs() < 1e-4 && (b[2].abs() - 20.0).abs() < 1e-4, "{b:?}");
        let g = e.gpu([0.0; 3]);
        assert!((g.att[3] - 1.0 / 400.0).abs() < 1e-7, "cb2[4].x = 1/|B|^2");
        assert_eq!(g.axis[3], -2.0);
        assert_eq!(g.color[3], 5.0);
    }

    const DSR_MASK: &str = "bg/ffxiv/roc_r1/fld/r1fz/texture/r1fz_b1_lmk01_i.tex";

    /// The two plane lights of DSR with the raw values of plane-light.md S4 (rec A id 9271166, rec B id 8600173).
    fn dsr_planes() -> (EngineLight, EngineLight) {
        let a = Transform { translation: [100.0, -1.124, 100.0], rotation: [-std::f32::consts::FRAC_PI_2, 0.0, 0.0], scale: [50.0, 50.0, 1.0] };
        let b = Transform { translation: [100.0, 0.05, 100.0], rotation: [-std::f32::consts::FRAC_PI_2, -0.3927, 0.0], scale: [80.0, 80.0, 1.0] };
        let la = LightInstance { texture_path: DSR_MASK.into(), ..light(4, [76, 238, 255], 1.5, 2.0, 45.0, 0.5) };
        let lb = light(4, [135, 255, 189], 1.5, 2.0, 45.0, 0.5);
        (engine_light(9271166, &la, &a.matrix()).unwrap(), engine_light(8600173, &lb, &b.matrix()).unwrap())
    }

    #[test]
    fn dsr_plane_lights_are_converted_as_in_the_note() {
        let (a, b) = dsr_planes();
        for (e, size, k) in [(&a, 50.02, 7071.07), (&b, 80.02, 11313.7)] {
            let p = e.plane.as_ref().unwrap();
            assert_eq!((e.light_type, e.mode), (4, 1));
            // R = sqrt((1.5)^2 / (5/255)): colour max 1.5 squared, RangeRate 1, Quadratic
            assert!((e.range - 10.7121).abs() < 1e-3, "{}", e.range);
            // Euler (-pi/2, .., 0) sends the local z to +y (the note S4); PlaneRotX/Y = 0 -> cb2[9] = (0, 0, 1)
            assert!(p.dir[0].abs() < 1e-4 && (p.dir[1] - 1.0).abs() < 1e-4 && p.dir[2].abs() < 1e-4, "{:?}", p.dir);
            assert_eq!(p.axis_local, [0.0, 0.0, 1.0]);
            // h = 0.5 / 50 = 0.01: box (2h + sx, 2h + sy), cb2[8] its inverse, cb2[7] = sqrt(sx^2 + sy^2) / h
            assert!((p.size[0] - size).abs() < 1e-3 && (p.inv_size[1] - 1.0 / size).abs() < 1e-5);
            assert!((p.fade_k[0] - k).abs() < k * 1e-4, "{:?}", p.fade_k);
        }
        // the textured record keeps its mask path, the other has none
        assert_eq!(a.plane.as_ref().unwrap().texture, DSR_MASK);
        assert!(b.plane.as_ref().unwrap().texture.is_empty());
        // Euler y = -0.3927 turns rec B's local x around the vertical axis by 22.5 degrees
        let bx = b.plane.as_ref().unwrap().basis[0];
        assert!((bx[0] - 0.3927f32.cos()).abs() < 1e-4 && (bx[2] - 0.3927f32.sin()).abs() < 1e-4 && bx[1].abs() < 1e-4, "{bx:?}");
        // the other attenuations and a light that follows the directional light are not ported
        let t = Transform { translation: [0.0; 3], rotation: [0.0; 3], scale: [1.0; 3] };
        assert_eq!(engine_light(1, &light(4, [9, 9, 9], 1.0, 3.0, 45.0, 0.5), &t.matrix()), Err(LightSkip::UnsupportedType(4)));
        let follow = LightInstance { follows_directional_light: 1, ..light(4, [9, 9, 9], 1.0, 2.0, 45.0, 0.5) };
        assert_eq!(engine_light(1, &follow, &t.matrix()), Err(LightSkip::UnsupportedType(4)));
    }

    /// The numeric check of plane-light.md S9: a known point under rec B against the formulas of S1 / S2, and the GPU rows
    /// (what the shader reads) against the same point.
    #[test]
    fn plane_diffuse_follows_the_formulas_of_the_note() {
        let (a, b) = dsr_planes();
        let lut = [1.0f32; 256];
        let at = |e: &EngineLight, x: f32, z: f32| -> ([f32; 3], [f32; 3]) {
            let pl = e.plane.as_ref().unwrap();
            (std::array::from_fn(|i| e.position[i] + pl.basis[0][i] * x + pl.dir[i] * z), pl.dir)
        };
        // 3 y above the plane, 10 y along its local x, surface facing down (N = -D): u = 9 / R^2, LUT 1,
        // att = sat(1 x (1 / RangeRate) / 9), fade 1, N.L = 1, colour = (byte / 255 x 1.5)^2
        let (p, d) = at(&b, 10.0, 3.0);
        let n = d.map(|v| -v);
        let got = b.plane_diffuse_at(p, n, &lut, None);
        let c = |byte: f32| (byte / 255.0 * 1.5) * (byte / 255.0 * 1.5);
        let want = [c(135.0) / 9.0, c(255.0) / 9.0, c(189.0) / 9.0];
        for i in 0..3 {
            assert!((got[i] - want[i]).abs() < want[i] * 1e-4, "{got:?} {want:?}");
        }
        // outside the box in x (half width 40.01), behind the plane, beyond R, facing away: nothing
        assert_eq!(b.plane_diffuse_at(at(&b, 41.0, 3.0).0, n, &lut, None), [0.0; 3]);
        assert_eq!(b.plane_diffuse_at(at(&b, 10.0, -1.0).0, n, &lut, None), [0.0; 3]);
        assert_eq!(b.plane_diffuse_at(at(&b, 10.0, 11.0).0, n, &lut, None), [0.0; 3]);
        assert_eq!(b.plane_diffuse_at(p, d, &lut, None), [0.0; 3]);
        // the light shines up (D = +y): a floor facing up gets nothing from the diffuse term
        assert_eq!(b.plane_diffuse_at(p, [0.0, 1.0, 0.0], &lut, None), [0.0; 3]);
        // the GPU rows give P_loc = (10, 0, 3) for the same point (Bevy frame = game frame + offset)
        let off = [1.0, 2.0, -3.0];
        let g = b.gpu(off);
        let pw = [p[0] + off[0], p[1] + off[1], p[2] + off[2]];
        let loc: Vec<f32> = (0..3).map(|k| g.plane[k][0] * pw[0] + g.plane[k][1] * pw[1] + g.plane[k][2] * pw[2] + g.plane[k][3]).collect();
        assert!((loc[0] - 10.0).abs() < 1e-3 && loc[1].abs() < 1e-3 && (loc[2] - 3.0).abs() < 1e-3, "{loc:?}");
        assert_eq!(g.color[3], 4.0);
        assert_eq!(g.plane[3][3], 10_000.0);
        assert_eq!(g.plane[4][3], 0.0, "no texture: PS 130");
        assert!((g.att[2] - 1.0 / (b.range * b.range)).abs() < 1e-9);
        // bounding sphere: centre half way up the axis, radius half the diagonal of the box
        assert!((g.pos_range[1] - (0.05 + 2.0 + b.range * 0.5)).abs() < 1e-3);
        assert!((g.pos_range[3] - 0.5 * (2.0 * 80.02f32 * 80.02 + b.range * b.range).sqrt()).abs() < 1e-2);

        // rec A has a texture: PS 181 once it is loaded, PS 130 before; the mask texel is squared and read at 0.5 - uv x cb2[8]
        assert_eq!(a.gpu_with_mask(off, None).plane[4][3], 0.0);
        assert_eq!(a.gpu_with_mask(off, Some("other.tex")).plane[4][3], 0.0);
        assert_eq!(a.gpu_with_mask(off, Some(DSR_MASK)).plane[4][3], 1.0);
        let (p, d) = at(&a, 10.0, 3.0);
        let n = d.map(|v| -v);
        let plain = a.plane_diffuse_at(p, n, &lut, None);
        let texel = |uv: [f32; 2]| [uv[0], uv[1], 1.0];
        let masked = a.plane_diffuse_at(p, n, &lut, Some(&texel));
        let ua = 0.5 - 10.0 / 50.02;
        assert!((masked[0] - plain[0] * ua * ua).abs() < plain[0] * 1e-4, "{masked:?} {plain:?}");
        assert!((masked[1] - plain[1] * 0.25).abs() < plain[1] * 1e-4);
        assert!((masked[2] - plain[2]).abs() < plain[2] * 1e-4);
    }

    #[test]
    fn sh_packing_matches_the_reference_value() {
        // 22 section 1: evl8097323 key 1, N = up: R = 0.0590 x 0.8862 - 0.0032 x 1.0233 = 0.049
        let mut sh = [[0.0f32; 9]; 3];
        sh[0][..4].copy_from_slice(&[0.0590, -0.0032, 0.0165, -0.0010]);
        let (v, s) = pack_sh(&sh, 1.0);
        let up = v[0][1] + v[0][3];
        assert!((up - 0.049).abs() < 0.0005, "{up}");
        assert!(s > 0.06 && s < 0.08);
    }

    #[test]
    fn cb2_fill_is_the_l01_packing_and_the_header_has_14_vec4() {
        let mut sh = [[0.0f32; 9]; 3];
        sh[1][..4].copy_from_slice(&[0.0554, 0.01, 0.02, 0.03]);
        let f = cb2_fill_from_amb(&sh);
        assert_eq!(f.vol, pack_sh(&sh, 1.0).0);
        assert_eq!(f.vol, f.sky);
        // header (17 vec4) + the placeholder light of an empty list (4 vec4)
        assert_eq!(buffer_bytes(&GpuLevelHeader::default(), &[], None, &[]).len(), 17 + LIGHT_STRIDE);
        assert_eq!(LIGHT_STRIDE, 4 + GpuLight::default().plane.len());
    }

    /// The grid lists, for every point of the level, at least the lights that reach it, in light order.
    #[test]
    fn grid_cells_hold_every_light_that_reaches_them() {
        let lights: Vec<GpuLight> = (0..40)
            .map(|i| {
                let f = i as f32;
                GpuLight {
                    pos_range: [(f * 7.3) % 90.0 - 45.0, (f * 3.1) % 20.0, (f * 11.7) % 90.0 - 45.0, if i % 9 == 0 { 120.0 } else { 3.0 + f % 11.0 }],
                    color: [1.0, 1.0, 1.0, if i % 13 == 0 { 5.0 } else { 2.0 }],
                    // every third point light is a spot light looking down (or sideways) in a 25 to 40 degree half cone
                    axis: if i % 13 != 0 && i % 3 == 1 { [0.0, -1.0, 0.0, (0.44 + 0.1 * (f % 3.0)).cos()] } else if i % 13 != 0 && i % 3 == 2 { [1.0, 0.0, 0.0, 0.8] } else { [4.0, 0.0, 1.0, -2.0] },
                    att: [0.0; 4],
                    plane: [[0.0; 4]; 6],
                }
            })
            .collect();
        let g = LightGrid::build(&lights).expect("grid");
        let (offset, outside) = g.outside;
        assert_eq!(offset, 2 * g.dims.iter().product::<u32>());
        assert_eq!(&g.words[offset as usize..(offset + outside) as usize], &[0, 9, 18, 27, 36]);
        let mut next = offset + outside;
        for header in g.words[..offset as usize].chunks_exact(2) {
            assert_eq!(header[0], next, "no gap or overlap between cell lists");
            next += header[1];
        }
        assert_eq!(next as usize, g.words.len());
        let inv = 1.0 / g.cell;
        let word = |k: u32| g.words[k as usize];
        for ix in 0..60 {
            for iy in 0..8 {
                for iz in 0..60 {
                    let p = [ix as f32 * 1.7 - 50.0, iy as f32 * 2.9 - 2.0, iz as f32 * 1.7 - 50.0];
                    let cell: [f32; 3] = std::array::from_fn(|a| (p[a] - g.origin[a]) * inv);
                    let inside = (0..3).all(|a| cell[a] >= 0.0 && cell[a] < g.dims[a] as f32);
                    let (off, n) = if inside {
                        let c = (cell[2] as u32 * g.dims[1] + cell[1] as u32) * g.dims[0] + cell[0] as u32;
                        (word(2 * c), word(2 * c + 1))
                    } else {
                        g.outside
                    };
                    let list: Vec<u32> = (off..off + n).map(word).collect();
                    assert!(list.windows(2).all(|w| w[0] < w[1]), "light order");
                    for (i, l) in lights.iter().enumerate() {
                        let a = [l.pos_range[0], l.pos_range[1], l.pos_range[2]];
                        let q = if l.color[3] > 4.5 {
                            // closest point of the segment
                            let b = [l.axis[0], l.axis[1], l.axis[2]];
                            let t = ((0..3).map(|k| (p[k] - a[k]) * b[k]).sum::<f32>() / (0..3).map(|k| b[k] * b[k]).sum::<f32>()).clamp(0.0, 1.0);
                            std::array::from_fn(|k| a[k] + t * b[k])
                        } else {
                            a
                        };
                        let d2: f32 = (0..3).map(|k| (q[k] - p[k]).powi(2)).sum();
                        // the shader's own tests: range, then the cone of a spot light
                        let in_cone = l.color[3] > 4.5 || l.axis[3] < -1.5 || d2 <= 0.0 || (0..3).map(|k| (p[k] - q[k]) * l.axis[k]).sum::<f32>() / d2.sqrt() >= l.axis[3];
                        if d2 <= l.pos_range[3] * l.pos_range[3] && in_cone {
                            assert!(list.contains(&(i as u32)), "light {i} missing at {p:?}");
                        }
                    }
                }
            }
        }
    }
}
