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
//! used: [`SPOT_CONE_FADE`]); plane (4) and line (5) lights (not drawn); shadows; the specular term; the SH gain `g`
//! (1) and which key of the `.amb` is active (the first).

use xivsim_xivformats::layer::{mat_point, mat_vector, LightInstance, Mat4};

/// `K = 5/255` (`14214f17c`): the level at which the range is cut (14 §2).
pub const RANGE_CUT: f32 = 5.0 / 255.0;

/// OPEN (14 §4): the mapping attenuation mode 0 / 1 / 2 -> PS variant Linear / Quadratic / Cubic is INFERRED from the
/// key names and the exponents of the range formula; the key constructor was not followed. `true` = use that mapping.
pub const ATTENUATION_MODE_IS_EXPONENT: bool = true;

/// OPEN (14 §4): the `ApplyConeAttenuation_Enable` variant (a fade between the two cone cosines) was not read; the
/// hard cut at `cos(theta2 / 2)` of the `_Disable` variant is used. `false` = hard cut.
pub const SPOT_CONE_FADE: bool = false;

/// GPU record of one light (4 x vec4, WGSL `LevelLight` of `bg.wesl`). Positions in the Bevy world frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct GpuLight {
    /// xyz position (line: segment end A), w range R (yalms)
    pub pos_range: [f32; 4],
    /// rgb diffuse colour (stored squared, x fade), w light type (2 point, 3 spot, 5 line)
    pub color: [f32; 4],
    /// xyz spot axis (unit) (line: segment vector B, not unit), w `cos(theta2 / 2)` (-2 for a point or line light: no cone)
    pub axis: [f32; 4],
    /// x attenuation mode (0 linear, 1 quadratic, 2 cubic), y `A.w = 1 / RangeRate`, z `A.z = 1 / R^2`,
    /// w `cos(theta1 / 2)` (kept for the `_Enable` fade, unused while [`SPOT_CONE_FADE`] is false);
    /// for a line: `cb2[4].x = 1 / |B|^2`
    pub att: [f32; 4],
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
        let mut cells: Vec<Vec<u32>> = vec![Vec::new(); n];
        let mut outside = Vec::new();
        for (i, (bl, bh)) in boxes.iter().enumerate() {
            if lights[i].pos_range[3] > GRID_LOCAL_RANGE {
                outside.push(i as u32);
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
                        cells[((iz * dims[1] + iy) * dims[0] + ix) as usize].push(i as u32);
                    }
                }
            }
        }
        let mut words = vec![0u32; 2 * n];
        let outside_off = words.len() as u32;
        words.extend_from_slice(&outside);
        for (c, list) in cells.iter().enumerate() {
            words[2 * c] = words.len() as u32;
            words[2 * c + 1] = list.len() as u32;
            words.extend_from_slice(list);
        }
        Some(LightGrid { origin: lo, cell, dims, outside: (outside_off, outside.len() as u32), words })
    }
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
}

/// Why a light is not drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LightSkip {
    /// plane (4) or line (5) light, directional (1): not ported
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

/// Converts a `LayLight` placed by `world` (game frame) to engine values.
pub fn engine_light(instance_id: u32, l: &LightInstance, world: &Mat4) -> Result<EngineLight, LightSkip> {
    if !matches!(l.light_type, 2 | 3 | 5) {
        return Err(LightSkip::UnsupportedType(l.light_type));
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
    Ok(EngineLight {
        instance_id,
        light_type: l.light_type,
        position,
        axis,
        color,
        mode,
        range,
        inv_range_rate: 1.0 / l.range_rate.max(1.0),
        cos_inner: half(l.cone_degree.min(170.0)),
        cos_outer: half((l.cone_degree + l.attenuation_cone_coefficient).min(175.0)),
    })
}

impl EngineLight {
    /// The GPU record, positions shifted by `offset` (game frame -> Bevy world: minus the arena centre).
    pub fn gpu(&self, offset: [f32; 3]) -> GpuLight {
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
        }
    }

    /// CPU copy of the shader's diffuse term at a point with normal `n` (game frame), for checks against the tables of
    /// 14 §6-§7 and for the character "main light" estimate. `lut` = the attenuation LUT (256 values 0..1).
    pub fn diffuse_at(&self, p: [f32; 3], n: [f32; 3], lut: &[f32]) -> [f32; 3] {
        let l = [self.position[0] - p[0], self.position[1] - p[1], self.position[2] - p[2]];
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
pub fn buffer_bytes(header: &GpuLevelHeader, lights: &[GpuLight], grid: Option<&LightGrid>) -> Vec<[f32; 4]> {
    let mut v: Vec<[f32; 4]> = vec![header.sh_r, header.sh_g, header.sh_b, header.misc, header.ctl, header.att, header.refl, header.bg_amb];
    v.extend_from_slice(&header.vol);
    v.extend_from_slice(&header.sky);
    v.extend_from_slice(&[header.grid_o, header.grid_d, header.grid_g]);
    for l in lights {
        v.extend_from_slice(&[l.pos_range, l.color, l.axis, l.att]);
    }
    if lights.is_empty() {
        // a runtime-sized array needs at least one element on some backends
        v.extend_from_slice(&[[0.0; 4]; 4]);
    }
    // the grid words follow the lights, read in the shader as `bitcast<vec4<u32>>` of vec4 elements
    if let Some(g) = grid {
        for c in g.words.chunks(4) {
            let mut e = [0u32; 4];
            e[..c.len()].copy_from_slice(c);
            v.push(e.map(f32::from_bits));
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_xivformats::layer::Transform;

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
            padding1: 0,
            padding2: 0,
            specular_enabled: 1,
            bg_shadow_enabled: 1,
            character_shadow_enabled: 1,
            padding3: 0,
            shadow_clip_range: 0.01,
            plane_light_rotation_x: 0.0,
            plane_light_rotation_y: 0.0,
            merge_group_id: 0,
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
        assert_eq!(buffer_bytes(&GpuLevelHeader::default(), &[], None).len(), 17 + 4);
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
                    axis: [4.0, 0.0, 1.0, -2.0],
                    att: [0.0; 4],
                }
            })
            .collect();
        let g = LightGrid::build(&lights).expect("grid");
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
                        if d2 <= l.pos_range[3] * l.pos_range[3] {
                            assert!(list.contains(&(i as u32)), "light {i} missing at {p:?}");
                        }
                    }
                }
            }
        }
    }
}
