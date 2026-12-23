//! Distance fog of the level pixel shader: the game's `g_FogParameter` (cb6, 160 bytes) of `bg.shpk` PS 138 filled from
//! the active ENVB entry (kind 13), as the shared storage buffer `LevelLighting::fog` that `bg.wesl` reads.
//!
//! Field <- ENVB word, transformation and instruction addresses: docs/tech/decor-re/envb.md section 10 (proven chain
//! up to the cbuffer writer 140279158). `v[i]` below = the parser's state word `i` ([`xivsim_xivformats::envb::FogKey`]).
//! What the files and the notes do NOT give is isolated in the constants of this module (each one says so).

use super::LevelLighting;
use crate::frame::EnvFog;
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use bevy::asset::RenderAssetUsages;

/// Smoothed luminance `Lsm` (`[0x14290b478] + 0x8dd4`, `140278db0`) the exposure factor is computed from. Deduced, see
/// docs/tech/decor-re/fog-tint.md section 0: the game feeds it `R+0x4898` (set to 1.0 at the head of `140363358` each frame,
/// replaced only when a GPU read-back is valid), whose source is not established; 1.0 is that value without read-back.
pub const SMOOTHED_LUMINANCE: f32 = 1.0;

/// `S` = `[0x14290b478] + 0x8dd8`, the exposure factor the game multiplies every fog colour by (`fogColor.rgb` of cb6 and of
/// `cFogParam`, and the two colours of the vertical fog's `g_Parameter`; not the LUT cap, not the sky colour). Deduced, see
/// docs/tech/decor-re/fog-tint.md section 0 (`140278db0`, constants 0.7 / 0.1 / 2.0 of `0x1428b4790..47a4`): `S = 1` when the
/// kind 9 word `k5` (`E+0x2f0`, `[R+0x4470]` bit 13 set at `140077224..140077234`) is not above 0, else
/// `clamp(0.7 sqrt(Lsm), 0.1, 2.0)`.
pub fn exposure(k5: f32) -> f32 {
    if k5 > 0.0 { (0.7 * SMOOTHED_LUMINANCE.sqrt()).clamp(0.1, 2.0) } else { 1.0 }
}

/// `diColorIntensity` = v19 x XMM11, XMM11 = 1.0 (0.0 when `[0x14290b4a0] + 0xb90` is set: a runtime switch not studied).
pub const DI_INTENSITY_FACTOR: f32 = 1.0;

/// Zenith fallback for cb6[8] if no time is available. The weather path uses
/// [`super::sun::sky_toward`] for both the atmosphere and the directional lobe.
pub const SUN_DIR: [f32; 3] = [0.0, 1.0, 0.0];

/// `angleAttenStart`, `invAngleAttenLength`, `angleAttenIntensity` (cb6[9]): the writer is `[0x142aa4038/40/44]` or the result
/// of `140369630` (r17_d.c l.83-97), not studied. Intensity 0 = the `(1 - A) x sky` term of ps_138 l.658-662 is the identity.
/// NOT PROVEN.
pub const ANGLE_ATTEN: [f32; 3] = [0.0, 0.0, 0.0];

// `g_FogWeightLutSampler` (t10): see [`FogLut`] (built as the game does, fog-lut.md). Its `.G` channel weights the sky buffer `t9`
// in `skyfog = mix(fogColor, t9, LUT.G)` (l.600-604); `t9` is not drawn in the level pass here, so `.G` has no reader (the sky
// colour is the fog colour); `.R` is the minimum blend alpha (l.665).

/// The cb6 fields ps_138 reads, from the active ENVB state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogParams {
    /// `fogColor.rgb` (cb6[0]): colour 1 bytes / 255 x [`exposure`]; stored-domain value (sqrt of linear), blended with the lit colour as is
    pub colour: [f32; 3],
    /// `startDistance` (cb6[3].x) = v13
    pub start: f32,
    /// `fogMinOpacity` (cb6[3].y) = v14
    pub min_opacity: f32,
    /// `fogDensity` (cb6[3].z) = v10 x 0.01
    pub density: f32,
    /// `expFogHeight` (cb6[3].w) = v11
    pub height: f32,
    /// `fogHeightFallOff` (cb6[4].x) = v12 x 0.05
    pub fall: f32,
    /// `fogDensity2` (cb6[4].y) = v15 x 0.01
    pub density2: f32,
    /// `expFogHeight2` (cb6[4].z) = v16 + v11
    pub height2: f32,
    /// `fogHeightFallOff2` (cb6[4].w) = v17 x 0.05
    pub fall2: f32,
    /// `diStartDistance` (cb6[5].x) = v18
    pub di_start: f32,
    /// `diExponent` (cb6[5].z) = v20
    pub di_exponent: f32,
    /// `useHeightFogUpdate` (cb6[5].w) = v25 squared
    pub use_height: f32,
    /// `diColor` (cb6[6].xyz) = colour 2 bytes / 255
    pub di_colour: [f32; 3],
    /// `diColorIntensity` (cb6[6].w) = v19 x [`DI_INTENSITY_FACTOR`]
    pub di_intensity: f32,
}

impl FogParams {
    /// `scale` = [`exposure`] of the entry (`S`).
    pub fn from_env(f: &EnvFog, scale: f32) -> FogParams {
        let v = &f.v;
        FogParams {
            colour: [v[0] * scale, v[1] * scale, v[2] * scale],
            start: v[13],
            min_opacity: v[14],
            density: v[10] * 0.01,
            height: v[11],
            fall: v[12] * 0.05,
            density2: v[15] * 0.01,
            height2: v[16] + v[11],
            fall2: v[17] * 0.05,
            di_start: v[18],
            di_exponent: v[20],
            use_height: v[25] * v[25],
            di_colour: [v[21], v[22], v[23]],
            di_intensity: v[19] * DI_INTENSITY_FACTOR,
        }
    }

    /// The fog words of the block `bg.wesl` reads (`a[0..8]`; `a[0].w` = 1: fog present; `a[8..10]` = the sun, see `FogBlock::of`).
    pub fn pack(&self, y_offset: f32) -> FogBlock {
        let c = self.colour;
        let d = self.di_colour;
        let mut b = FogBlock::default();
        b.0[0] = [c[0], c[1], c[2], 1.0];
        b.0[1] = [self.start, self.min_opacity, self.density, self.height];
        b.0[2] = [self.fall, self.density2, self.height2, self.fall2];
        b.0[3] = [self.di_start, 0.0, self.di_exponent, self.use_height];
        b.0[4] = [d[0], d[1], d[2], self.di_intensity];
        b.0[5] = [SUN_DIR[0], SUN_DIR[1], SUN_DIR[2], y_offset];
        b.0[6] = [ANGLE_ATTEN[0], ANGLE_ATTEN[1], ANGLE_ATTEN[2], 0.0];
        b
    }
}

/// Texels of the fog weight table (`g_FogWeightLutSampler`, 256 x 1: texture creation `140368150`, docs/tech/decor-re/fog-lut.md s.4).
pub const LUT_N: usize = 256;

/// The fog weight table the game builds (`1403685f0`, fog-lut.md s.4 / s.6), CPU side, in f32 (the game stores halves).
#[derive(Clone, Debug, PartialEq)]
pub struct FogLut {
    /// `lutParamX` (cb6[2].z) = `0.5/N - lutParamY * lo`
    pub x: f32,
    /// `lutParamY` (cb6[2].w) = `(N-1) / (N S)`
    pub y: f32,
    /// texel `i` = `(R_i, G_i)` = (LUT.z, LUT.w of `ps_138`; `LUT.R`, `LUT.G` of `verticalfog`)
    pub t: Vec<[f32; 2]>,
}

impl FogLut {
    /// `cap` = colour 1 alpha (raw, not x S), `start` = p2, `rate` = p3 x 0.001, `fade` = p4, `gain_p5` = p5 (divided here by
    /// `max(1, max(p4, H) - p4)`), `far` = the camera far plane, used for `H` AND for the end of the table: the run-time value of
    /// both is OPEN (fog-lut.md s.8), the sim camera's far plane stands for it.
    pub fn build(cap: f32, start: f32, rate: f32, fade: f32, gain_p5: f32, far: f32) -> FogLut {
        let gain = gain_p5 / (fade.max(far) - fade).max(1.0);
        let lo = fade.min(start);
        let mut hi = lo;
        if rate >= 1e-6 {
            hi = hi.max(cap / rate + start);
        }
        if gain >= 1e-6 {
            hi = hi.max(1.0 / gain + fade);
        }
        let hi = hi.min(far);
        let s = (hi - lo).max(1.0);
        let n = LUT_N as f32;
        let y = (n - 1.0) / (n * s);
        let t = (0..LUT_N)
            .map(|i| {
                let d = lo + s * i as f32 / (n - 1.0);
                let r = ((d - start) * rate).min(cap).max(0.0);
                let g = ((d - fade) * gain).clamp(0.0, 1.0);
                [r, g * g]
            })
            .collect();
        FogLut { x: 0.5 / n - y * lo, y, t }
    }

    /// The table of an ENVB fog state (`None`: no fog block: all zero).
    pub fn of(fog: Option<&EnvFog>, far: f32) -> FogLut {
        match fog {
            Some(f) => FogLut::build(f.v[3], f.v[4], f.v[5] * 0.001, f.v[6], f.v[7], far),
            None => FogLut { x: 0.0, y: 0.0, t: vec![[0.0; 2]; LUT_N] },
        }
    }

    /// `LUT` at a view depth (`-v6.z`): `u = x - y v6.z`, clamp, linear filter between texel centres (the sampler is inferred, s.8).
    pub fn at(&self, depth: f32) -> [f32; 2] {
        let u = (self.x + self.y * depth).clamp(0.0, 1.0);
        let t = (u * LUT_N as f32 - 0.5).clamp(0.0, (LUT_N - 1) as f32);
        let i = (t.floor() as usize).min(LUT_N - 2);
        let f = t - i as f32;
        let (a, b) = (self.t[i], self.t[i + 1]);
        [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]
    }
}

/// The words of the storage buffer (144 x vec4; `bg.wesl` and `vfog.wesl` declare the part they read): `a[0..8]` the fog (all zero
/// = no fog, `a[0].w` = 0), `a[8]` = (direction toward the sun, 0), `a[9]` = (sun colour, 0) ([`super::sun::Sun`]; zero colour =
/// no sun), then for the vertical fog slab (`vfog.wesl`) the ENVB kind 7 of the weather: `a[10]` = (`S` x near tint
/// `cb4[1].xyz`, thickness scale `cb4[1].w` = `f4`), `a[11]` = (`S` x thick tint `cb4[2].xyz`, 1 = the weather has a kind 7 block; 0 = no tint established, the slab is not
/// drawn), then the weight table: `a[12]` = (`lutParamX`, `lutParamY`, `glare.gain_x`, `glare.gain_y`), `a[13 + i]` = texels `2i`, `2i + 1` as
/// `(R, G, R, G)`. The last three vectors hold the active weather's packed RGB ambient, after the LUT
/// so the screen fog and vertical fog shaders retain their original layout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogBlock(pub [[f32; 4]; 16 + LUT_N / 2]);

impl Default for FogBlock {
    fn default() -> Self {
        FogBlock([[0.0; 4]; 16 + LUT_N / 2])
    }
}

impl FogBlock {
    /// `s` = [`exposure`] of the entry: multiplies the fog colour and the two vertical fog colours (writer `1402bb560`).
    pub fn of(fog: Option<&EnvFog>, sun: &super::sun::Sun, y_offset: f32, shaft: Option<&crate::frame::EnvShaft>, far: f32, s: f32) -> FogBlock {
        let mut b = fog.map(|f| FogParams::from_env(f, s).pack(y_offset)).unwrap_or_default();
        b.0[8] = [sun.dir[0], sun.dir[1], sun.dir[2], 0.0];
        b.0[9] = [sun.colour[0], sun.colour[1], sun.colour[2], 0.0];
        if let Some(h) = shaft {
            b.0[10] = [h.colour[0] * s, h.colour[1] * s, h.colour[2] * s, h.scale];
            b.0[11] = [h.radiance[0] * s, h.radiance[1] * s, h.radiance[2] * s, 1.0];
        }
        let lut = FogLut::of(fog, far);
        b.0[12] = [lut.x, lut.y, 0.0, 0.0];
        for i in 0..LUT_N / 2 {
            let (a, c) = (lut.t[2 * i], lut.t[2 * i + 1]);
            b.0[13 + i] = [a[0], a[1], c[0], c[1]];
        }
        b
    }

    fn with_ambient(mut self, sh: [[f32; 4]; 3]) -> Self {
        self.0[13 + LUT_N / 2..].copy_from_slice(&sh);
        self
    }

    fn with_glare(mut self, glare: crate::frame::EnvGlare) -> Self {
        self.0[12][2..].copy_from_slice(&[glare.gain_x, glare.gain_y]);
        self
    }

    pub fn buffer(&self) -> ShaderBuffer {
        ShaderBuffer::new(bytemuck::cast_slice::<[f32; 4], u8>(&self.0).to_vec(), RenderAssetUsages::default())
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct FogInputs {
    fog: Option<EnvFog>,
    sun: super::sun::Sun,
    sun_shadows: bool,
    y_offset: f32,
    shaft: Option<crate::frame::EnvShaft>,
    far: f32,
    exposure: f32,
    glare: Option<crate::frame::EnvGlare>,
    sky_dir: [f32; 3],
}

impl FogInputs {
    fn block(&self) -> FogBlock {
        let mut block = FogBlock::of(self.fog.as_ref(), &self.sun, self.y_offset, self.shaft.as_ref(), self.far, self.exposure);
        block.0[8][3] = if self.sun_shadows { 1.0 } else { 0.0 };
        block.0[5][..3].copy_from_slice(&self.sky_dir);
        if let Some(g) = self.glare { block.with_glare(g) } else { block }
    }
}

/// Follows the active ENVB entry of the scene (`VfxScene::env`, set by the arena schedule / the sim's weather): rewrites the
/// shared fog buffer when its words change (one weather change, or each frame of a transition).
pub(crate) fn update_fog(
    mut last: Local<Option<FogInputs>>,
    scene: Option<Res<crate::VfxScene>>,
    gfx: Res<super::gfx::DecorGfx>,
    cameras: Query<(&Projection, &Transform), With<Camera3d>>,
    mut lighting: ResMut<LevelLighting>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
) {
    let Some(scene) = scene else { return };
    // the plane the table is cut at (`far`, `H` of fog-lut.md s.4): the far plane of the sim's camera (run-time value OPEN)
    let (far, back) = cameras.iter().find_map(|(p, t)| match p {
        Projection::Perspective(p) => Some((p.far, t.back().to_array())),
        _ => None,
    }).unwrap_or((1000.0, [0.0; 3]));
    // the video setting "fog" off: the level shader gets no fog key (the sun and shaft words of the block stay)
    let ambient = lighting.weather.sample(&scene.env, back).map(|sh| super::lights::pack_sh(&sh, 1.0).0).unwrap_or(lighting.header.vol);
    let inputs = FogInputs {
        fog: scene.env.fog.filter(|_| gfx.fog != super::gfx::FogDetail::Off),
        sun: lighting.weather.directional.unwrap_or_else(|| super::sun::Sun::of(scene.env.light.as_ref())),
        sun_shadows: lighting.weather.directional_shadows,
        y_offset: lighting.fog_y_offset,
        shaft: scene.env.shaft,
        far,
        exposure: lighting.weather.fog_exposure.unwrap_or_else(|| exposure(scene.env.k[5])),
        glare: gfx.glare.then_some(scene.env.glare),
        sky_dir: lighting.weather.time.map(|t| super::sun::sky_toward(t, lighting.weather.tilt)).unwrap_or(SUN_DIR),
    };
    // A rotating camera changes the ambient light but not the 256-entry weight LUT.
    let block = if last.as_ref() != Some(&inputs) || lighting.is_added() {
        *last = Some(inputs);
        inputs.block()
    } else if lighting.fog_block.0[13 + LUT_N / 2..] != ambient {
        lighting.fog_block
    } else {
        return;
    };
    let block = block.with_ambient(ambient);
    if block != lighting.fog_block {
        lighting.fog_block = block;
        let _ = buffers.insert(&lighting.fog, block.buffer());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_xivformats::envb::FOG_WORDS;

    #[test]
    fn changing_ambient_does_not_move_the_fog_lut() {
        let sun = super::super::sun::Sun::default();
        let base = FogBlock::of(None, &sun, 0.0, None, 1000.0, 1.0);
        let ambient = [[1.0; 4], [2.0; 4], [3.0; 4]];
        let changed = base.with_ambient(ambient);
        assert_eq!(&base.0[..141], &changed.0[..141]);
        assert_eq!(&changed.0[141..], &ambient);
    }

    #[test]
    fn shared_weather_block_carries_glare_gains_without_fog() {
        let glare = crate::frame::EnvTone::builtin(105).unwrap().glare;
        let sun = super::super::sun::Sun::default();
        let fallback = FogBlock::of(None, &sun, 0.0, None, 3000.0, 1.0);
        let mut active = fallback.with_glare(glare);
        assert_eq!(active.0[0][3], 0.0);
        assert_eq!(&active.0[12][2..], &[0.07, 0.4]);
        active.0[12][2..].fill(0.0);
        assert_eq!(active, fallback);
    }

    /// DSR entry 1 (genv_r1fz.envb): the words of the file, through the transformations of envb.md section 10.
    #[test]
    fn dsr_entry_1_cb6_fields() {
        let mut v = [0.0; FOG_WORDS];
        v[0..4].copy_from_slice(&[1.0, 172.0 / 255.0, 76.0 / 255.0, 114.0 / 255.0]);
        v[4..10].copy_from_slice(&[300.0, 0.5, 1000.0, 1.0, 0.0, 0.0]);
        v[10..21].copy_from_slice(&[0.2, -0.25, 0.2, 800.0, 0.0, 0.0, -0.25, 0.0, 100.0, 1.0, 16.0]);
        v[21..25].copy_from_slice(&[1.0; 4]);
        v[25] = 1.0;
        let p = FogParams::from_env(&EnvFog { time: 57600.0, v }, 1.0);
        assert_eq!(p.colour, [1.0, 172.0 / 255.0, 76.0 / 255.0]);
        // DSR entry 1: kind 9 k5 = 0.01 > 0 -> S = 0.7 (fog-tint.md s.0); the colour is scaled, the LUT cap is not
        let s = exposure(0.01);
        assert!((s - 0.7).abs() < 1e-6);
        let q = FogParams::from_env(&EnvFog { time: 57600.0, v }, s);
        assert!((q.colour[0] - 0.7).abs() < 1e-6 && (q.colour[1] - 0.7 * 172.0 / 255.0).abs() < 1e-6);
        assert_eq!(exposure(0.0), 1.0);
        assert_eq!((p.start, p.min_opacity, p.height, p.height2, p.di_start, p.di_exponent, p.use_height), (800.0, 0.0, -0.25, -0.5, 100.0, 16.0, 1.0));
        assert!((p.density - 0.002).abs() < 1e-9 && (p.fall - 0.01).abs() < 1e-9 && p.density2 == 0.0 && p.fall2 == 0.0);
        assert_eq!(p.di_colour, [1.0; 3]);
        assert_eq!(p.pack(0.0).0[0][3], 1.0);
        assert_eq!(FogBlock::of(None, &super::super::sun::Sun::default(), 0.0, None, 3000.0, 1.0).0[0][3], 0.0);
        let h = crate::frame::EnvShaft { colour: [0.4, 0.3, 0.2], radiance: [0.3, 0.25, 0.2], scale: 0.1 };
        let b = FogBlock::of(None, &super::super::sun::Sun::default(), 0.0, Some(&h), 3000.0, 0.7);
        assert!((b.0[10][0] - 0.28).abs() < 1e-6 && b.0[10][3] == 0.1 && (b.0[11][0] - 0.21).abs() < 1e-6 && b.0[11][3] == 1.0);
    }

    /// DSR entry 1 (fog-lut.md s.7): cap 0.4471, start 300, rate 0.0005, fade 1000, p5 1; with far = H = 3000: lo = 300, hi = 3000,
    /// `R(d) = clamp((d - 300) 0.0005, 0, cap)`: nothing before 300 y, 0.150 at 600, cap from 1194.
    #[test]
    fn dsr_entry_1_table() {
        let cap = 114.0 / 255.0;
        let l = FogLut::build(cap, 300.0, 0.0005, 1000.0, 1.0, 3000.0);
        assert!((l.y - 255.0 / (256.0 * 2700.0)).abs() < 1e-9);
        assert_eq!(l.at(150.0), [0.0, 0.0]);
        assert!((l.at(600.0)[0] - 0.150).abs() < 0.001, "{:?}", l.at(600.0));
        assert!((l.at(2000.0)[0] - cap).abs() < 1e-6);
        assert!((l.at(1100.0)[1] - (100.0f32 / 2000.0).powi(2)).abs() < 0.002, "{:?}", l.at(1100.0));
    }

    /// TEA entry 105 (file words: colour alpha 1, p2 = 20, p3 = 4.5, p4 = p5 = 0, no density): the table is NOT null (R rises from
    /// 20 y at 0.0045 / y to 1 at 242 y), unlike the exponential fog (density 0). The expectation "TEA table null" is false for the
    /// words as the pseudo-code reads them; `bg.wesl` therefore does not apply `LUT.R` to the level (fog-lut.md, "implemented").
    #[test]
    fn tea_entry_105_table_is_not_null() {
        let l = FogLut::build(1.0, 20.0, 0.0045, 0.0, 0.0, 2000.0);
        assert!((l.at(130.0)[0] - 0.495).abs() < 0.01 && l.at(500.0)[0] == 1.0, "{:?}", l.at(130.0));
    }

    /// The flag is squared (envb.md section 10: useHeightFogUpdate = v25 squared) and an entry with density 0 gives a transmittance of 1.
    #[test]
    fn flag_squared() {
        let mut v = [0.0; FOG_WORDS];
        v[25] = -1.0;
        assert_eq!(FogParams::from_env(&EnvFog { time: 0.0, v }, 1.0).use_height, 1.0);
    }
}
