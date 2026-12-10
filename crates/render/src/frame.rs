//! CPU side of the VFX pass: turns an xvfx draw list into GPU-ready arrays (no GPU calls here, unit-testable).
//!
//! Inputs: the runtime ([`xivsim_xvfx::Runtime`]) and the effect definitions it plays, in engine space (yalm,
//! left-handed: +X right, +Y up, +Z forward; `xivsim_xvfx::math`). Output: a [`FramePacket`] = one vertex / index
//! array for the geometry built this frame, one [`GpuDraw`] record per drawn particle (read by `vfx.wgsl` through
//! `instance_index`) and one [`DrawCmd`] per draw (pipeline key, texture bindings, geometry range), in the game's
//! draw order.
//!
//! Sources of every rule are cited where it is applied. The renderer side (Bevy / wgpu) is `vfx.rs`.

use bevy::math::{Mat4, Vec3 as BVec3, Vec4};
use bytemuck::{Pod, Zeroable};
use std::collections::HashMap;
use std::sync::Arc;
use xivsim_xivformats::avfx::AvfxFile;
use xivsim_xivformats::tex::TexFile;
use xivsim_xivformats::GameSource;
use xivsim_xvfx::def::EffectDef;
use xivsim_xvfx::draw::{DrawItem, Geometry};
use xivsim_xvfx::instance::SpawnParams;
use xivsim_xvfx::kinds::{prvt, Camera};
use xivsim_xvfx::math::{Vec3, Xform};
use xivsim_xvfx::Runtime;

/// One vertex of every VFX draw (static model buffers and the per-frame dynamic buffer share it). 48 bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub col: [f32; 4],
}

/// Per-draw record, std430 layout of `DrawData` in `vfx.wgsl` (480 bytes, 16-byte aligned members only).
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct GpuDraw {
    /// Local -> engine world (column-major).
    pub world: [f32; 16],
    /// Engine world -> local (decal box test, normal matrix = transpose of its 3x3).
    pub inv_world: [f32; 16],
    /// Particle colour (curves, rolls) with the timeline fade in alpha.
    pub color: [f32; 4],
    /// UV transform per layer, 2 rows each: (S0, S1, S3, 0) and (S4, S5, S7, 0) of unit uvset/1403e3d00.
    pub uv: [[f32; 4]; 8],
    /// Per layer: (flags: bit0 present, bit1 base = TC1, bit2 colour-to-alpha; TCCT; TCAT; 0).
    pub layer: [[i32; 4]; 4],
    /// Per layer mip LOD bias by TFT (reverse-10, xiv_vfx_shaders.gd:398 `lod_bias`).
    pub lod_bias: [f32; 4],
    /// Fresnel colours (FresnelParameter[1] / [2] = ColB / ColE, unit model/1403ee040).
    pub fres_c1: [f32; 4],
    pub fres_c2: [f32; 4],
    /// (soft range in yalm, 0 = off; depth-offset bias; fresnel power, <= 0 = off; bATM 0 / 1).
    pub params: [f32; 4],
    /// DecalRing (band half width `wid_eff`, box scale, fan half angle, 0).
    pub ring: [f32; 4],
    /// (output mode: 0 NoneControl, 1 ModulateAlpha, 2 LerpWhite; flags: bit0 decal box, bit1 ring, bit2 ring polar UV; 0; 0).
    pub mode: [u32; 4],
    /// TD distortion slot: UV transform of its UV set (same 2-row form as `uv`).
    pub td_uv: [[f32; 4]; 2],
    /// TD: (strength, 0 = off; mip LOD bias by TFT; 0; 0). Layers whose flag bit3 is set get `+ (TD.xy - 0.5) * strength`
    /// (unit constbuf/td_distortion_and_default_textures section 1).
    pub td: [f32; 4],
}

impl Default for GpuDraw {
    fn default() -> Self {
        Zeroable::zeroed()
    }
}

/// Colour-blend class of a particle (unit renderstate/rmt_blend_depth_table.md section 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BlendClass {
    /// RMT 0: ADD (SRC_ALPHA, INV_SRC_ALPHA); alpha ONE / INV_SRC_ALPHA (ext = 1, DEDUCED in reverse33 Q1 1.2).
    Blend,
    /// RMT 1, 9: ADD (ZERO, SRC_COLOR), PS LerpWhite.
    Multiply,
    /// RMT 2, 10: ADD (SRC_ALPHA, ONE), destination alpha kept.
    Add,
    /// RMT 3, 11: REV_SUBTRACT (SRC_ALPHA, ONE).
    Subtract,
    /// RMT 4, 12: ADD (ONE, INV_SRC_COLOR), PS ModulateAlpha.
    Screen,
    /// RMT 5: ADD (INV_DEST_COLOR, ZERO).
    Reverse,
    /// RMT 6: MIN.
    Min,
    /// RMT 7: MAX.
    Max,
    /// RMT 8: blending disabled.
    Opacity,
    /// RMT 13..15: the default word (colour as Blend, alpha ZERO / ONE).
    Default,
}

impl BlendClass {
    pub fn of_rmt(rmt: i32) -> BlendClass {
        match rmt & 0xf {
            0 => BlendClass::Blend,
            1 | 9 => BlendClass::Multiply,
            2 | 10 => BlendClass::Add,
            3 | 11 => BlendClass::Subtract,
            4 | 12 => BlendClass::Screen,
            5 => BlendClass::Reverse,
            6 => BlendClass::Min,
            7 => BlendClass::Max,
            8 => BlendClass::Opacity,
            _ => BlendClass::Default,
        }
    }
    /// PS FinalColor key (table 0x142160970 of the same unit): 0 NoneControl, 1 ModulateAlpha, 2 LerpWhite.
    pub fn final_color(self) -> u32 {
        match self {
            BlendClass::Screen => 1,
            BlendClass::Multiply => 2,
            _ => 0,
        }
    }
}

/// Face culling of a draw (unit renderstate/rmt_blend_depth_table.md section 5: CulT 0 none, 1 / 3 back, 2 front).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Cull {
    None,
    Back,
    Front,
}

/// Everything that selects a render pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PipelineKey {
    pub blend: BlendClass,
    pub depth_test: bool,
    pub depth_write: bool,
    pub cull: Cull,
    /// Line list (Line type) instead of triangles.
    pub lines: bool,
    /// Decal / DecalRing box projected on the scene depth (shader variant: explicit LOD 1, no depth test).
    pub decal: bool,
}

/// Sampler of one layer: address modes from the slot border fields and the filter from TFT.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct SamplerKey {
    /// Border U / V: 0 wrap, 1 clamp, 2 mirror, 3 border (sampled as clamp, xiv_vfx_shaders.gd:107-117).
    pub border_u: u8,
    pub border_v: u8,
    /// TFT: 0 point (MIN_MAG_POINT_MIP_LINEAR), 1 trilinear, 2..4 anisotropic 4 / 8 / 16; 255 = absent (trilinear).
    pub tft: u8,
}

/// Texture + sampler of one layer; `tex = None` binds the 1x1 white texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct LayerBinding {
    pub tex: Option<u32>,
    pub sampler: SamplerKey,
}

/// Where the vertices of a draw are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GeomRef {
    /// A static model buffer (embedded AVFX model or the unit cube), indexed.
    Static { model: u32, first_index: u32, index_count: u32 },
    /// The per-frame dynamic buffers, indexed.
    Dynamic { first_index: u32, index_count: u32, base_vertex: i32 },
    /// The per-frame dynamic vertex buffer, not indexed (line list).
    DynamicLines { first_vertex: u32, vertex_count: u32 },
}

/// One draw call.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawCmd {
    pub key: PipelineKey,
    /// TC layers 0..3 (enabled colour slots in order), then the TD distortion texture at index 4.
    pub layers: [LayerBinding; 5],
    pub geom: GeomRef,
    /// Index of the [`GpuDraw`] record (passed as the first instance).
    pub draw: u32,
}

/// A texture to create on the GPU: RGBA8 mip chain (largest first), raw values (the game samples stored numbers, no
/// sRGB decode: post_chain_order_and_effect_brightness.md section 4).
#[derive(Clone, Debug)]
pub struct TextureUpload {
    pub id: u32,
    pub width: u32,
    pub height: u32,
    pub mips: Vec<Vec<u8>>,
}

/// A static model buffer to create on the GPU.
#[derive(Clone, Debug)]
pub struct ModelUpload {
    pub id: u32,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

/// ENVB kind 9 tone-map / adaptation block of the active entry (unit constbuf/envb_active_entry_tea.md section 4;
/// same table as xiv_vfx_engine.gd:5438 `ENV_TONE`): k0 rate, k1 (key = k1^2), k2 min, k3 max, k4 lerp, k5 strength.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnvTone {
    pub id: u32,
    pub k: [f32; 6],
    /// ENVB kind 10 colour filter, applied after the tone map (unit constbuf/post_chain_colour_filter_and_pixel_order.md
    /// sections 1-3): stored words (s2 = LUT curve p1, s5 = Sat, s6 = Fade, s7 = Contrast); every other word is neutral
    /// in the six TEA entries. All zero = the stage off.
    pub filter: [f32; 4],
    /// Tint stage of the same filter: colour (s8..s10) and strength (s11); strength 0 = identity.
    pub tint: [f32; 4],
    /// ENVB kind 13 fog / sky colour block of the entry (`None`: the entry has none, or a built-in entry)
    pub fog: Option<EnvFog>,
    /// ENVB kind 0 colours and kind 1 light 1 direction of the entry (`None`: built-in entry)
    pub light: Option<EnvLight>,
    /// ENVB kind 7 (light shaft) of the entry: the tints of the vertical fog slab (`None`: no tint, the slab is not drawn)
    pub shaft: Option<EnvShaft>,
    /// ENVB kind 2 (clouds) of the entry: what `bg::cloud` draws (`None`: no clouds)
    pub cloud: Option<EnvCloud>,
}

/// ENVB kind 2 of the active entry ([`xivsim_xivformats::envb::CloudKey`], docs/tech/decor-re/clouds.md §5.1): `alt` = number of
/// the sheet texture `cloud_NNN`, `main` = number of the band texture `cloudside_NNN` (0 = none), the two colours
/// `(r, g, b) * I / 255` (side lit by the sun direction, opposite side), `f3` = weight of the band, `f4` = exponent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnvCloud {
    pub alt: u32,
    pub main: u32,
    pub colour: [[f32; 3]; 2],
    pub f3: f32,
    pub f4: f32,
}

impl EnvCloud {
    pub fn from_key(k: &xivsim_xivformats::envb::CloudKey) -> EnvCloud {
        EnvCloud { alt: k.alt, main: k.main, colour: k.colour, f3: k.f3, f4: k.f4 }
    }

    /// Weather transition: the numbers (a step in the game: the textures fade by their own weights) follow the target once
    /// `t > 0`; colours and the two floats blend like every key word.
    pub fn lerp(self, to: EnvCloud, t: f32) -> EnvCloud {
        let m = |a: f32, b: f32| a + (b - a) * t;
        let c = |i: usize| [m(self.colour[i][0], to.colour[i][0]), m(self.colour[i][1], to.colour[i][1]), m(self.colour[i][2], to.colour[i][2])];
        let src = if t > 0.0 { to } else { self };
        EnvCloud { alt: src.alt, main: src.main, colour: [c(0), c(1)], f3: m(self.f3, to.f3), f4: m(self.f4, to.f4) }
    }
}

/// The textures of the clouds of the active weather, raw `.tex` bytes read from the pack by number (`None`: the file is not
/// in the pack, nothing is drawn for that part). Set by the app next to [`VfxScene::sky`].
#[derive(Clone, Debug, Default)]
pub struct CloudSource {
    /// `(alt, bytes)` of `bgcommon/nature/cloud/texture/cloud_NNN.tex`
    pub top: Option<(u32, std::sync::Arc<Vec<u8>>)>,
    /// `(main, bytes)` of `cloudside_NNN.tex`
    pub side: Option<(u32, std::sync::Arc<Vec<u8>>)>,
}

/// ENVB kind 7 of the active entry ([`xivsim_xivformats::envb::ShaftKey`]): `(near tint, thick tint, thickness scale)` =
/// `cb4[1].xyz`, `cb4[2].xyz`, `cb4[1].w` of the vertical fog pixel shader.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnvShaft {
    pub colour: [f32; 3],
    pub radiance: [f32; 3],
    pub scale: f32,
}

impl EnvShaft {
    pub fn lerp(self, to: EnvShaft, t: f32) -> EnvShaft {
        let m = |a: f32, b: f32| a + (b - a) * t;
        EnvShaft {
            colour: [m(self.colour[0], to.colour[0]), m(self.colour[1], to.colour[1]), m(self.colour[2], to.colour[2])],
            radiance: [m(self.radiance[0], to.radiance[0]), m(self.radiance[1], to.radiance[1]), m(self.radiance[2], to.radiance[2])],
            scale: m(self.scale, to.scale),
        }
    }
}

/// ENVB kind 0 / kind 1 words of the active entry the level light reads (`bg::sun`): the three kind 0 colour blocks in file
/// order (`byte * I / 255`, [`xivsim_xivformats::envb::LightKey`]) and the pitch / yaw base of kind 1 light 1
/// ([`xivsim_xivformats::envb::DirKey`]). Blended linearly with the weather, like every key word.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnvLight {
    pub colour: [[f32; 3]; 3],
    /// kind 1 a1 (degrees)
    pub pitch: f32,
    /// kind 1 w7 (degrees)
    pub yaw: f32,
}

impl EnvLight {
    pub fn from_entry(e: &xivsim_xivformats::envb::EnvbEntry) -> Option<EnvLight> {
        let k = e.light?;
        let (pitch, yaw) = e.dirs.map_or((0.0, 0.0), |d| (d.pitch[0], d.yaw));
        Some(EnvLight { colour: k.colour, pitch, yaw })
    }

    pub fn lerp(self, to: EnvLight, t: f32) -> EnvLight {
        let mut colour = self.colour;
        for (a, b) in colour.iter_mut().zip(to.colour) {
            for (x, y) in a.iter_mut().zip(b) {
                *x += (y - *x) * t;
            }
        }
        EnvLight { colour, pitch: self.pitch + (to.pitch - self.pitch) * t, yaw: self.yaw + (to.yaw - self.yaw) * t }
    }
}

/// ENVB kind 13 state of the active entry: the 26 words `v` the game's parser writes (see
/// [`xivsim_xivformats::envb::FogKey`]) and the time key of the entry. The weather blend is linear on every word
/// (`1400681e0`: `dst[i] = (1 - f) A[i] + f B[i]`, envb.md section 9); the time key is not blended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnvFog {
    pub time: f32,
    pub v: [f32; xivsim_xivformats::envb::FOG_WORDS],
}

impl EnvFog {
    pub fn from_key(k: &xivsim_xivformats::envb::FogKey) -> EnvFog {
        EnvFog { time: k.time, v: k.v }
    }

    pub fn lerp(self, to: EnvFog, t: f32) -> EnvFog {
        let mut v = self.v;
        for (a, b) in v.iter_mut().zip(to.v) {
            *a += (b - *a) * t;
        }
        EnvFog { time: if t > 0.0 { to.time } else { self.time }, v }
    }
}

/// The entries of the mounted pack's environment file (`install`), read before the built-in copy.
static ENV_TABLE: std::sync::RwLock<Option<xivsim_xivformats::envb::EnvbFile>> = std::sync::RwLock::new(None);

impl EnvTone {
    /// The environment file of the shown territory (`.envb` of the pack, by weather id): from now on [`EnvTone::of`]
    /// answers from it. `None` goes back to the built-in copy.
    pub fn install(file: Option<xivsim_xivformats::envb::EnvbFile>) {
        *ENV_TABLE.write().unwrap_or_else(|e| e.into_inner()) = file;
    }

    /// The entry of an environment file: its kind 9 key and its kind 10 filter words (neutral when the entry has none).
    pub fn from_entry(id: u32, e: &xivsim_xivformats::envb::EnvbEntry) -> Option<EnvTone> {
        let k = e.tone?;
        let (filter, tint) = match e.filter {
            Some(f) => ([f.lut_p1, f.sat, f.fade, f.contrast], [f.tint[0], f.tint[1], f.tint[2], f.tint_strength]),
            None => ([0.0; 4], [0.0; 4]),
        };
        Some(EnvTone { id, k, filter, tint, fog: e.fog.as_ref().map(EnvFog::from_key), light: EnvLight::from_entry(e), shaft: e.shaft.map(|s| EnvShaft { colour: s.colour, radiance: s.radiance, scale: s.scale }), cloud: e.cloud.as_ref().map(EnvCloud::from_key) })
    }

    /// The entry `id`: from the installed environment file when there is one, else from the built-in copy of the six
    /// entries of genv_d2az.envb (what the viewer and the tests use without a pack; `tests` checks it against the file).
    /// `None` for an unknown id.
    pub fn of(id: u32) -> Option<EnvTone> {
        if let Some(t) = ENV_TABLE.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
            return t.entries.get(&id).and_then(|e| EnvTone::from_entry(id, e));
        }
        EnvTone::builtin(id)
    }

    /// The copy of genv_d2az.envb kept in the code (docs/tech/p4-enrage-stasis-re.md B for 72 / 108 / 132).
    pub fn builtin(id: u32) -> Option<EnvTone> {
        let k = match id {
            2 => [1.0, 0.25, 1.0, 3.0, 0.95, 0.75],
            105 => [2.0, 0.27, 1.0, 3.0, 0.95, 0.75],
            71 => [2.0, 0.3, 1.0, 3.0, 0.95, 0.1],
            72 => [2.0, 0.3, 1.0, 3.0, 0.95, 0.001],
            108 | 132 => [2.0, 0.2, 1.0, 3.0, 0.95, 0.1],
            _ => return None,
        };
        let filter = match id {
            105 => [0.0, 0.1, 0.0, 0.15],
            71 | 108 | 132 => [0.0, -0.1, 0.05, 0.0],
            72 => [0.0, -0.6, 0.1, 0.05],
            2 => [0.3, 0.0, 0.0, 0.0],
            _ => [0.0; 4],
        };
        let tint = if id == 72 { [1.0, 211.0 / 255.0, 127.0 / 255.0, 0.15] } else { [0.0; 4] };
        Some(EnvTone { id, k, filter, tint, fog: None, light: None, shaft: None, cloud: None })
    }

    /// The same entry without the colour filter stage.
    pub fn without_filter(self) -> EnvTone {
        EnvTone { filter: [0.0; 4], tint: [0.0; 4], ..self }
    }

    /// EnvManager transition (`envb_active_entry_tea.md` section 1: target id, 1 s transition): the blended keyset
    /// outputs, `t` = 0 -> `self`, 1 -> `to`. The id is the target's once `t` > 0.
    pub fn lerp(self, to: EnvTone, t: f32) -> EnvTone {
        let t = t.clamp(0.0, 1.0);
        let mut k = self.k;
        for (a, b) in k.iter_mut().zip(to.k) {
            *a += (b - *a) * t;
        }
        let mut filter = self.filter;
        for (a, b) in filter.iter_mut().zip(to.filter) {
            *a += (b - *a) * t;
        }
        let mut tint = self.tint;
        for (a, b) in tint.iter_mut().zip(to.tint) {
            *a += (b - *a) * t;
        }
        // an entry without kind 13 (built-in copy) has no fog words to blend: the nearer side's block is kept
        let fog = match (self.fog, to.fog) {
            (Some(a), Some(b)) => Some(a.lerp(b, t)),
            (a, b) => if t >= 0.5 { b } else { a },
        };
        let light = match (self.light, to.light) {
            (Some(a), Some(b)) => Some(a.lerp(b, t)),
            (a, b) => if t >= 0.5 { b } else { a },
        };
        let shaft = match (self.shaft, to.shaft) {
            (Some(a), Some(b)) => Some(a.lerp(b, t)),
            (a, b) => if t >= 0.5 { b } else { a },
        };
        let cloud = match (self.cloud, to.cloud) {
            (Some(a), Some(b)) => Some(a.lerp(b, t)),
            (a, b) => if t >= 0.5 { b } else { a },
        };
        EnvTone { id: if t > 0.0 { to.id } else { self.id }, k, filter, tint, fog, light, shaft, cloud }
    }
}

/// The sky volume of the active weather (`bgcommon/nature/sky/sky_NNN.tex` raw bytes, named by the pack index
/// `[territory.<id>.weather.sky]`): `id` = the weather id, the cache key of the GPU texture.
#[derive(Clone, Debug)]
pub struct SkySource {
    pub id: u32,
    pub bytes: std::sync::Arc<Vec<u8>>,
    /// hour (0..24) the pack asks the volume to be read at for this weather; `None` = the time key of the ENVB entry
    pub hour: Option<f32>,
}

/// The sky to draw behind the level this frame: the volume and the time key of the ENVB entry (seconds of the day).
#[derive(Clone, Debug)]
pub struct SkyDraw {
    pub src: SkySource,
    pub time: f32,
    /// `c25` of `cSkyParam`: (fog colour 1 rgb, `p6`) of the fog key, `[0; 4]` without one (see `sky::sky_params`)
    pub mix: [f32; 4],
}

/// Everything the render world needs for one frame.
#[derive(Clone, Debug, Default)]
pub struct FramePacket {
    /// Sky behind the level (drawn in the encode pass where no level geometry wrote depth)
    pub sky: Option<SkyDraw>,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub draws: Vec<GpuDraw>,
    pub cmds: Vec<DrawCmd>,
    pub texture_uploads: Vec<TextureUpload>,
    pub model_uploads: Vec<ModelUpload>,
    /// Pipelines to compile ahead of use (keys of every loaded effect).
    pub warm_keys: Vec<PipelineKey>,
    /// Effect clock step of this frame in seconds (drives the adaptation, `AdaptLum` z term).
    pub dt: f32,
    /// Active ENVB entry.
    pub env: Option<EnvTone>,
    /// > 0: the adaptation A is forced to this value (viewer option); 0 = measured.
    pub force_adapt: f32,
    /// Statistics: drawn particles, live Powder / Line items, effects playing.
    pub stats: FrameStats,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameStats {
    pub draws: u32,
    pub items: u32,
    pub effects: u32,
    pub vertices: u32,
    /// CPU time of the runtime step and of the packet build, microseconds.
    pub step_us: u32,
    pub build_us: u32,
}

/// Static model id of the unit cube [-0.5, 0.5]^3 drawn for Decal / DecalRing boxes.
pub const CUBE_MODEL: u32 = 0;

/// The unit cube (8 corners, 12 triangles, outward winding irrelevant: drawn with both faces of interest by the decal
/// pipeline, which culls the front faces).
pub fn cube_model() -> ModelUpload {
    let mut vertices = Vec::with_capacity(8);
    for i in 0..8u32 {
        let p = [
            if i & 1 != 0 { 0.5 } else { -0.5 },
            if i & 2 != 0 { 0.5 } else { -0.5 },
            if i & 4 != 0 { 0.5 } else { -0.5 },
        ];
        vertices.push(Vertex { pos: p, normal: [0.0, 1.0, 0.0], uv: [0.0; 2], col: [1.0; 4] });
    }
    // Faces as quads (a, b, c, d) wound clockwise seen from OUTSIDE (front = CW, see `front_face_cw`).
    let quads: [[u32; 4]; 6] = [
        [0, 2, 3, 1], // -Z
        [4, 5, 7, 6], // +Z
        [0, 1, 5, 4], // -Y
        [2, 6, 7, 3], // +Y
        [0, 4, 6, 2], // -X
        [1, 3, 7, 5], // +X
    ];
    let mut indices = Vec::with_capacity(36);
    for q in quads {
        indices.extend_from_slice(&[q[0], q[1], q[2], q[0], q[2], q[3]]);
    }
    ModelUpload { id: CUBE_MODEL, vertices, indices }
}

/// One effect file ready to play: its definition, the ids of its embedded models and of its textures.
pub struct LoadedEffect {
    pub path: String,
    pub def: Arc<EffectDef>,
    /// Static model id per `Modl` index (`None` = model without drawable triangles).
    pub models: Vec<Option<u32>>,
}

/// Main-world VFX state: the runtime (ONE RNG stream for everything that plays), the loaded effects, the GPU ids of
/// their textures / models, and the uploads still to send to the render world.
pub struct VfxWorld {
    pub rt: Runtime,
    pub effects: Vec<LoadedEffect>,
    /// Playing effect id -> index in `effects`.
    pub playing: HashMap<u64, usize>,
    textures: HashMap<String, u32>,
    next_model: u32,
    next_texture: u32,
    pending_textures: Vec<TextureUpload>,
    pending_models: Vec<ModelUpload>,
    /// Pipeline keys of every loaded effect.
    pub warm: Vec<PipelineKey>,
    /// Missing / unreadable textures (game path, reason), reported once.
    pub texture_errors: Vec<(String, String)>,
}

impl Default for VfxWorld {
    fn default() -> Self {
        VfxWorld::new()
    }
}

impl VfxWorld {
    pub fn new() -> VfxWorld {
        VfxWorld {
            rt: Runtime::new(),
            effects: Vec::new(),
            playing: HashMap::new(),
            textures: HashMap::new(),
            next_model: CUBE_MODEL + 1,
            next_texture: 0,
            pending_textures: Vec::new(),
            pending_models: vec![cube_model()],
            warm: Vec::new(),
            texture_errors: Vec::new(),
        }
    }

    /// Loads an AVFX and every texture it names from `src`. Returns the effect index.
    pub fn load(&mut self, src: &impl GameSource, path: &str) -> Result<usize, String> {
        let file = AvfxFile::load(src, path).map_err(|e| format!("{path}: {e}"))?;
        let mut tex = Vec::new();
        for p in &file.textures {
            match TexFile::load(src, p) {
                Ok(t) => tex.push((p.clone(), Some(t))),
                Err(e) => {
                    self.texture_errors.push((p.clone(), e.to_string()));
                    tex.push((p.clone(), None));
                }
            }
        }
        Ok(self.add(path, file, tex))
    }

    /// Adds a parsed AVFX with its textures (already read; used by the web loader, which fetches asynchronously).
    pub fn add(&mut self, path: &str, file: AvfxFile, textures: Vec<(String, Option<TexFile>)>) -> usize {
        for (p, t) in textures {
            if self.textures.contains_key(&p) {
                continue;
            }
            let Some(t) = t else { continue };
            let mut mips = Vec::new();
            for level in 0..t.mips.len() {
                match t.decode_rgba8(level) {
                    Ok(px) => mips.push(px),
                    Err(_) => break,
                }
            }
            if mips.is_empty() {
                self.texture_errors.push((p.clone(), "no decodable mip level".into()));
                continue;
            }
            let id = self.next_texture;
            self.next_texture += 1;
            self.pending_textures.push(TextureUpload { id, width: t.width(), height: t.height(), mips });
            self.textures.insert(p, id);
        }
        let def = EffectDef::new(file);
        let mut models = Vec::with_capacity(def.file.models.len());
        for m in &def.file.models {
            if m.vertices.is_empty() || m.indices.is_empty() || m.indices.len() % 3 != 0 {
                models.push(None);
                continue;
            }
            let id = self.next_model;
            self.next_model += 1;
            let vertices = m.vertices.iter().map(model_vertex).collect();
            // A vertex index past the vertex count would read garbage in the engine; clamp it to the last vertex.
            let last = m.vertices.len() as u32 - 1;
            let indices = m.indices.iter().map(|&i| u32::from(i).min(last)).collect();
            self.pending_models.push(ModelUpload { id, vertices, indices });
            models.push(Some(id));
        }
        let eff = LoadedEffect { path: path.to_string(), def, models };
        for k in warm_keys(&eff) {
            if !self.warm.contains(&k) {
                self.warm.push(k);
            }
        }
        self.effects.push(eff);
        self.effects.len() - 1
    }

    /// Starts a loaded effect.
    pub fn spawn(&mut self, effect: usize, params: SpawnParams) -> u64 {
        let id = self.rt.spawn(self.effects[effect].def.clone(), params);
        self.playing.insert(id, effect);
        id
    }

    /// One step of the effect clock (`delta` seconds; the AVFX counts 30 frames per second, xvfx `FPS`).
    pub fn step(&mut self, delta: f64) {
        self.step_except(delta, &[]);
    }

    /// [`VfxWorld::step`] where the effects in `held` do not move (they keep their last image).
    pub fn step_except(&mut self, delta: f64, held: &[u64]) {
        self.rt.step_except(delta, held);
        let live: std::collections::HashSet<u64> = self.rt.effects.iter().map(|e| e.id).collect();
        self.playing.retain(|id, _| live.contains(id));
    }

    /// Effects still playing.
    pub fn live(&self) -> usize {
        self.rt.effects.len()
    }

    /// Takes the uploads that were not sent yet.
    pub fn take_uploads(&mut self) -> (Vec<TextureUpload>, Vec<ModelUpload>) {
        self.take_uploads_within(usize::MAX)
    }

    /// Same, textures up to about `max_bytes` of texels (always at least one while any waits): the rest stays for the next
    /// frames. The web build spreads the uploads of a loading effect set like this instead of sending them all in one frame
    /// (a texture still waiting is drawn white, as before its upload).
    pub fn take_uploads_within(&mut self, max_bytes: usize) -> (Vec<TextureUpload>, Vec<ModelUpload>) {
        let mut taken = 0usize;
        let mut n = 0usize;
        for t in &self.pending_textures {
            if n > 0 && taken >= max_bytes {
                break;
            }
            taken += t.mips.iter().map(|m| m.len()).sum::<usize>();
            n += 1;
        }
        let rest = self.pending_textures.split_off(n);
        let tex = std::mem::replace(&mut self.pending_textures, rest);
        (tex, std::mem::take(&mut self.pending_models))
    }

    pub fn texture_id(&self, path: &str) -> Option<u32> {
        self.textures.get(path).copied()
    }

    /// Builds this frame's packet for the camera `cam` (engine space).
    pub fn build(&self, cam: &Camera, out: &mut FramePacket) {
        let list = self.rt.draw_list_cam(cam);
        let mut items: Vec<&DrawItem> = list.items.iter().filter(|i| !matches!(i.geometry, Geometry::Default)).collect();
        // debug aid: `XIVSIM_VFX_ONLY=1,2` draws only those particle indices (of every effect)
        static ONLY: std::sync::OnceLock<Option<Vec<usize>>> = std::sync::OnceLock::new();
        let only = ONLY.get_or_init(|| std::env::var("XIVSIM_VFX_ONLY").ok().map(|v| v.split(',').filter_map(|s| s.trim().parse().ok()).collect()));
        if let Some(o) = only {
            items.retain(|i| o.contains(&i.particle));
        }
        sort_items(&mut items, cam);
        out.stats.effects = self.rt.effects.len() as u32;
        for it in items {
            let Some(&eff) = self.playing.get(&it.effect) else { continue };
            self.push_item(&self.effects[eff], it, cam, out);
        }
        out.stats.vertices = out.vertices.len() as u32;
    }

    fn push_item(&self, eff: &LoadedEffect, it: &DrawItem, cam: &Camera, out: &mut FramePacket) {
        let st = &it.state;
        let blend = BlendClass::of_rmt(st.blend);
        let mut d = GpuDraw::default();
        let mut world = xform_mat(&it.world);
        let mut key = PipelineKey {
            blend,
            depth_test: st.depth_test,
            depth_write: st.depth_write,
            cull: Cull::None,
            lines: false,
            decal: false,
        };
        // CulT is applied to Model / LightModel / Disc only (draw.rs, mesh_particle.gd:598).
        if matches!(it.kind, prvt::MODEL | prvt::LIGHT_MODEL | prvt::DISC) {
            key.cull = match st.culling {
                1 | 3 => Cull::Back,
                2 => Cull::Front,
                _ => Cull::None,
            };
        }

        // Texture layers: enabled TC1..TC4 naming a texture of the effect, at most 4 (mesh_particle.gd:1040
        // `_texture_slots_legacy`, xvfx `kinds::colour_layers`).
        let mut layers = [LayerBinding::default(); 5];
        let src = &eff.def.particles[it.particle].src;
        let tft_of = |si: usize| {
            src.textures.get(si).and_then(|t| xivsim_xvfx::def::raw_int(&t.raw, "TFT")).map(|v| v as i32).unwrap_or(-1)
        };
        let lod_of = |tft: i32| if (0..=4).contains(&tft) { [0.0, -0.5, -1.0, -1.5, -2.0][tft as usize] } else { 0.0 };
        let sampler_of = |slot: &xivsim_xvfx::draw::TextureSlot, tft: i32| SamplerKey {
            border_u: slot.border_u.clamp(0, 3) as u8,
            border_v: slot.border_v.clamp(0, 3) as u8,
            tft: if (0..=4).contains(&tft) { tft as u8 } else { 255 },
        };
        let uv_rows = |uv_set: i32| {
            let uv = it.uv.get(uv_set.max(0) as usize).copied().unwrap_or(xivsim_xvfx::draw::UvState {
                scale: [1.0, 1.0],
                scroll: [0.0, 0.0],
                rot: 0.0,
            });
            let (s, c) = uv.rot.sin_cos();
            let (sx, sy) = (uv.scale[0], uv.scale[1]);
            // unit uvset/1403e3d00: S = R(rot) x diag(sx, sy) with offsets + 0.5
            [[c * sx, -s * sx, uv.scroll[0] + 0.5, 0.0], [s * sy, c * sy, uv.scroll[1] + 0.5, 0.0]]
        };
        // TD distortion (unit constbuf/td_distortion_and_default_textures section 1). Strength = DPow: the float
        // g_PS_Parameters.x for Model / LightModel / Decal / DecalRing; for the shape classes the vertex byte
        // `(u8)(int)(DPow * 255)` times the byte-2 weight 0xff (callback 1403e72e0, engine.gd:1904-1905: only the
        // Polyline builder rewrites byte 2). Which layers move: by UV set, below.
        let model_like = matches!(it.kind, prvt::MODEL | prvt::LIGHT_MODEL | prvt::DECAL | prvt::DECAL_RING);
        let td_strength = if model_like {
            it.distortion
        } else {
            (((it.distortion * 255.0) as i32) & 0xff) as f32 / 255.0
        };
        if td_strength != 0.0 {
            if let Some((si, slot)) = it.textures.iter().enumerate().find(|(_, s)| s.slot == "TD" && s.enabled) {
                if let Some(tex) = slot.path.as_ref().and_then(|p| self.texture_id(p)) {
                    let tft = tft_of(si);
                    layers[4] = LayerBinding { tex: Some(tex), sampler: sampler_of(slot, tft) };
                    d.td_uv = uv_rows(slot.uv_set);
                    d.td = [td_strength, lod_of(tft), 0.0, 0.0];
                }
            }
        }
        let mut n = 0usize;
        for (si, slot) in it.textures.iter().enumerate() {
            if n >= 4 {
                break;
            }
            if !matches!(slot.slot.as_str(), "TC1" | "TC2" | "TC3" | "TC4") || !slot.enabled {
                continue;
            }
            let Some(path) = &slot.path else { continue };
            let tft = tft_of(si);
            layers[n] = LayerBinding { tex: self.texture_id(path), sampler: sampler_of(slot, tft) };
            let base = slot.slot == "TC1";
            // a colour texture is shifted iff the TD key enables its UV set (bT1..bT4 = sets 0..3): unit
            // constbuf/1403a96d0 keys 40..43, decalring section 7.2; it reproduces apricot_shape ps_1757 (TC1 Uv0
            // shifted, TC2 Uv1 not) and apricot_model ps_104 (both sets enabled).
            let displaced = d.td[0] != 0.0 && (0..4).contains(&slot.uv_set) && it.distortion_uv_sets & (1 << slot.uv_set) != 0;
            // strict: TC1's TCCT / TCAT are 0 / 1 weights (CB_TABLES.md C2, xiv_vfx_shaders.gd:857-862)
            let (cc, ca) = if base { (slot.calc_color.min(1), slot.calc_alpha.min(1)) } else { (slot.calc_color, slot.calc_alpha) };
            d.layer[n] = [
                1 | if base { 2 } else { 0 } | if slot.color_to_alpha { 4 } else { 0 } | if displaced { 8 } else { 0 },
                cc,
                ca,
                0,
            ];
            d.lod_bias[n] = lod_of(tft);
            // Polyline: the vertex UV is the raw strip coordinate (x across, t along); the layer applies its own UvSt
            // set like every other class (the sim bakes one UV per set: the same affine map, xvfx kinds::polyline)
            let rows = uv_rows(slot.uv_set);
            d.uv[2 * n] = rows[0];
            d.uv[2 * n + 1] = rows[1];
            n += 1;
        }

        d.color = [it.color[0], it.color[1], it.color[2], it.color[3] * it.fade];
        if it.kind == prvt::POLYLINE {
            // the particle colour is already multiplied into the vertex colours (engine.gd:1596-1611)
            d.color = [1.0, 1.0, 1.0, it.fade];
        }
        d.mode[0] = blend.final_color();
        d.params[3] = if st.apply_tone_map { 1.0 } else { 0.0 };
        d.params[2] = -1.0;

        // Soft particle (DsSp 1, header SPFR > 0): Quad, Disc, Windmill, Model, LightModel (mesh_particle.gd:527-542).
        if st.soft
            && st.soft_range > 0.0
            && matches!(it.kind, prvt::QUAD | prvt::DISC | prvt::WINDMILL | prvt::MODEL | prvt::LIGHT_MODEL)
        {
            d.params[0] = st.soft_range;
        }
        // Depth offset (unit sort/1403e3740, mesh_particle.gd:1963-1970): DpOf, scaled by the camera distance when
        // ZBMs > 1 and ZBMd > 0.
        if st.depth_offset != 0.0 {
            let mut bias = st.depth_offset;
            if st.zbias_scale > 1.0 && st.zbias_distance > 0.0 {
                let dist = (cam.eye - it.world.origin).length();
                bias *= (dist / st.zbias_distance * st.zbias_scale).clamp(1.0, st.zbias_scale);
            }
            d.params[1] = bias;
        }

        let draw_index = out.draws.len() as u32;
        let geom = match &it.geometry {
            Geometry::Default => return,
            Geometry::Model { index, morph, fresnel } => {
                if it.kind == prvt::MODEL {
                    if let Some(f) = fresnel {
                        d.params[2] = f.power.max(1.0e-4);
                        d.fres_c1 = f.col_b;
                        d.fres_c2 = f.col_e;
                    }
                }
                let model_a = &eff.def.file.models[*index];
                match morph {
                    Some((b, frac)) if *b < eff.def.file.models.len() => {
                        // unit model/apricot_model_morph_vs: lerp(A, B, t) of position / normal / colour, UVs and
                        // indices = A's; a vertex index past B's count reuses A's data (xiv_vfx_db.gd:393).
                        let model_b = &eff.def.file.models[*b];
                        let base_vertex = out.vertices.len() as i32;
                        for (vi, va) in model_a.vertices.iter().enumerate() {
                            let a = model_vertex(va);
                            let bv = model_b.vertices.get(vi).map(model_vertex).unwrap_or(a);
                            let l3 = |x: [f32; 3], y: [f32; 3]| [x[0] + (y[0] - x[0]) * frac, x[1] + (y[1] - x[1]) * frac, x[2] + (y[2] - x[2]) * frac];
                            let c = [
                                a.col[0] + (bv.col[0] - a.col[0]) * frac,
                                a.col[1] + (bv.col[1] - a.col[1]) * frac,
                                a.col[2] + (bv.col[2] - a.col[2]) * frac,
                                a.col[3] + (bv.col[3] - a.col[3]) * frac,
                            ];
                            out.vertices.push(Vertex { pos: l3(a.pos, bv.pos), normal: l3(a.normal, bv.normal), uv: a.uv, col: c });
                        }
                        let first_index = out.indices.len() as u32;
                        let last = model_a.vertices.len().saturating_sub(1) as u32;
                        out.indices.extend(model_a.indices.iter().map(|&i| u32::from(i).min(last)));
                        GeomRef::Dynamic { first_index, index_count: model_a.indices.len() as u32, base_vertex }
                    }
                    _ => {
                        let Some(Some(id)) = eff.models.get(*index) else { return };
                        GeomRef::Static { model: *id, first_index: 0, index_count: model_a.indices.len() as u32 }
                    }
                }
            }
            Geometry::Mesh { pos, uv, col, idx } => {
                if pos.is_empty() || idx.is_empty() {
                    return;
                }
                let base_vertex = out.vertices.len() as i32;
                for i in 0..pos.len() {
                    out.vertices.push(Vertex {
                        pos: pos[i],
                        normal: [0.0, 1.0, 0.0],
                        uv: uv.get(i).copied().unwrap_or([0.0; 2]),
                        col: col.get(i).copied().unwrap_or([1.0; 4]),
                    });
                }
                let first_index = out.indices.len() as u32;
                out.indices.extend_from_slice(idx);
                GeomRef::Dynamic { first_index, index_count: idx.len() as u32, base_vertex }
            }
            Geometry::Lines { pos, col } => {
                if pos.len() < 2 {
                    return;
                }
                key.lines = true;
                let first_vertex = out.vertices.len() as u32;
                for i in 0..pos.len() {
                    out.vertices.push(Vertex {
                        pos: pos[i],
                        normal: [0.0, 1.0, 0.0],
                        uv: [0.0; 2],
                        col: col.get(i).copied().unwrap_or([1.0; 4]),
                    });
                }
                GeomRef::DynamicLines { first_vertex, vertex_count: (pos.len() / 2 * 2) as u32 }
            }
            Geometry::DecalBox { ring } => {
                // ADAPTATION of the stencil-volume decal (unit decal/1403e85e0: back faces, GREATER test, cull BACK):
                // the box is drawn with its back faces, no depth test, and the pixel shader keeps only scene points
                // inside the unit box (the same adaptation as xiv_vfx_shaders.gd:544-560), so a camera inside the
                // box still works.
                key.decal = true;
                key.depth_test = false;
                key.depth_write = false;
                key.cull = Cull::Front;
                d.mode[1] |= 1;
                if let Some(r) = ring {
                    // VS matrix = diag(box, 1, box) x A; PS position = box-local x (box, 1, box) (mesh_particle.gd:832)
                    world *= Mat4::from_scale(BVec3::new(r.box_scale, 1.0, r.box_scale));
                    d.ring = [r.wid_eff, r.box_scale, r.fan_half, 0.0];
                    d.mode[1] |= 2;
                    // textured variant (ps_100): polar base UV (mesh_particle.gd:836)
                    if n > 0 && r.wid_eff > 0.0 {
                        d.mode[1] |= 4;
                    }
                } else {
                    d.ring = [0.0, 1.0, 0.0, 0.0];
                }
                GeomRef::Static { model: CUBE_MODEL, first_index: 0, index_count: 36 }
            }
        };
        d.world = world.to_cols_array();
        d.inv_world = world.inverse().to_cols_array();
        out.draws.push(d);
        out.cmds.push(DrawCmd { key, layers, geom, draw: draw_index });
        out.stats.draws += 1;
        out.stats.items += it.items as u32;
    }
}

/// The pipeline keys the particles of an effect can ask for (queued at load so that no particle waits for a pipeline
/// compile on its first frame: the sim's prewarm, xiv_vfx_shaders.gd:898-947 `warm_materials`).
pub fn warm_keys(eff: &LoadedEffect) -> Vec<PipelineKey> {
    let mut out = Vec::new();
    for p in &eff.def.particles {
        let st = xivsim_xvfx::draw::RenderState::of(&eff.def, &p.src);
        let decal = matches!(p.kind, prvt::DECAL | prvt::DECAL_RING);
        let cull = if decal {
            Cull::Front
        } else if matches!(p.kind, prvt::MODEL | prvt::LIGHT_MODEL | prvt::DISC) {
            match st.culling {
                1 | 3 => Cull::Back,
                2 => Cull::Front,
                _ => Cull::None,
            }
        } else {
            Cull::None
        };
        let k = PipelineKey {
            blend: BlendClass::of_rmt(st.blend),
            depth_test: st.depth_test && !decal,
            depth_write: st.depth_write && !decal,
            cull,
            lines: p.kind == prvt::LINE,
            decal,
        };
        if !out.contains(&k) {
            out.push(k);
        }
    }
    out
}

/// AVFX model vertex -> [`Vertex`]: position xyz, normal (byte - 128, normalised), uv1 + 0.5 (the stored model UVs are
/// centred on 0, xiv_vfx_db.gd:365-367), colour bytes / 255.
pub fn model_vertex(v: &xivsim_xivformats::avfx::mesh::ModelVertex) -> Vertex {
    Vertex {
        pos: [v.position[0], v.position[1], v.position[2]],
        normal: v.normal(),
        uv: [v.uv[0][0] + 0.5, v.uv[0][1] + 0.5],
        col: v.color_f32(),
    }
}

/// Godot-form [`Xform`] (basis columns = engine rows, `p' = basis * p + origin`) as a column-major [`Mat4`].
pub fn xform_mat(x: &Xform) -> Mat4 {
    let c = |i: usize| x.basis.column(i);
    let (a, b, z) = (c(0), c(1), c(2));
    Mat4::from_cols(
        Vec4::new(a.x, a.y, a.z, 0.0),
        Vec4::new(b.x, b.y, b.z, 0.0),
        Vec4::new(z.x, z.y, z.z, 0.0),
        Vec4::new(x.origin.x, x.origin.y, x.origin.z, 1.0),
    )
}

/// Rank of a draw layer in the game's execution order (unit constbuf/post_chain_order_and_effect_brightness.md
/// section 2: passes 7, 6, 5, 4, 10, 11, 3, 2, 1, 0 before bloom and tone map; 8 and 9 after the tone map).
pub fn layer_rank(layer: i32) -> u32 {
    match layer {
        7 => 0,
        6 => 1,
        5 => 2,
        4 => 3,
        10 => 4,
        11 => 5,
        3 => 6,
        2 => 7,
        1 => 8,
        0 => 9,
        8 => 10,
        9 => 11,
        _ => 9,
    }
}

/// Sorts the items in the game's order: layer pass, then `DwPr` bucket (lower first, unit sort/1403b4060), then the
/// header `DwOT` walker: 0 registration order, 1 reverse, 2 by view depth ASCENDING (near first: key
/// `(int64)(viewZ * 1000) << 16 | serial`, sort/1403b11a0 as transcribed in mesh_particle.gd:1952-1962; xvfx's
/// `DrawList::sort` draws far first, see 09-implementation-notes "render-vfx"). Stable: ties keep the list order.
pub fn sort_items(items: &mut [&DrawItem], cam: &Camera) {
    let view_z = |it: &DrawItem| -> i64 {
        let v = it.world.origin - cam.eye;
        (f64::from(v.dot(cam.forward)) * 1000.0).floor() as i64
    };
    // One key per item so the order is total when effects with different DwOT share a layer (several effects play in
    // the fight; a comparator switching on `a`'s DwOT alone is not an order and the std sort panics on it). Within one
    // DwOT the order is the one above; items of different DwOT in the same bucket go by DwOT (ADAPTATION: the game's
    // walker per DwOT across effects is not traced).
    items.sort_by_cached_key(|it| {
        let (k1, k2, k3) = match it.state.draw_order_type {
            1 => (1, -(it.serial as i64), 0i64),
            2 => (2, view_z(it), it.serial as i64),
            _ => (0, it.effect as i64, it.serial as i64),
        };
        (layer_rank(it.state.draw_layer), it.state.priority, k1, k2, k3)
    });
}

/// FNV-1a 64 over the bytes of the packet's geometry, draw records and draw commands (diagnostics: the same effect at
/// the same effect time must give the same hash on every target and backend).
pub fn packet_hash(p: &FramePacket) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |bytes: &[u8]| {
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    eat(bytemuck::cast_slice(&p.vertices));
    eat(bytemuck::cast_slice(&p.indices));
    eat(bytemuck::cast_slice(&p.draws));
    for c in &p.cmds {
        eat(format!("{:?}{:?}{:?}{}", c.key, c.layers, c.geom, c.draw).as_bytes());
    }
    h
}

/// One text line per draw record (command, world matrix, colour, params; floats as exact bit patterns and values).
pub fn packet_lines(p: &FramePacket) -> Vec<String> {
    p.cmds
        .iter()
        .map(|c| {
            let d = &p.draws[c.draw as usize];
            let f = |v: &[f32]| v.iter().map(|x| format!("{x:.6}")).collect::<Vec<_>>().join(",");
            format!(
                "#{} key={:?} geom={:?} world=[{}] color=[{}] params=[{}] ring=[{}] mode={:?} uv0=[{}] td=[{}]",
                c.draw,
                c.key,
                c.geom,
                f(&d.world),
                f(&d.color),
                f(&d.params),
                f(&d.ring),
                d.mode,
                f(&d.uv[0]),
                f(&d.td)
            )
        })
        .collect()
}

/// Engine space (left-handed) <-> Bevy world (right-handed): z is mirrored. A Bevy camera and the engine camera built
/// with [`engine_camera`] see the same image, so the picture is the game's left-handed projection.
pub fn mirror() -> Mat4 {
    Mat4::from_scale(BVec3::new(1.0, 1.0, -1.0))
}

/// The engine-space camera of a Bevy camera transform (eye, right, up, forward mirrored in z; `right = up x forward`
/// holds in the left-handed engine space, xvfx `Camera::look_at`).
pub fn engine_camera(eye: BVec3, right: BVec3, up: BVec3, forward: BVec3) -> Camera {
    let m = |v: BVec3| Vec3::new(v.x, v.y, -v.z);
    Camera { eye: m(eye), right: m(right), up: m(up), forward: m(forward) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_xvfx::kinds::cross;

    /// The built-in copy of genv_d2az.envb equals the file of the pack (skipped when the game files are not here).
    #[test]
    fn builtin_env_entries_equal_the_pack_file() {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../packs/common/game/bgcommon/env/global/ex1_genv/genv_dra_d2/genv_d2_alx/genv_d2az.envb");
        let Ok(d) = std::fs::read(p) else { return };
        let f = xivsim_xivformats::envb::EnvbFile::parse(&d).unwrap();
        assert_eq!(f.entries.len(), 6);
        for (id, e) in &f.entries {
            // the built-in copy keeps the post chain's words only: the fog block (kind 13) is read from the file
            let file_entry = EnvTone::from_entry(*id, e).unwrap();
            assert!(file_entry.fog.is_some(), "entry {id}");
            assert_eq!(EnvTone { fog: None, light: None, shaft: None, cloud: None, ..file_entry }, EnvTone::builtin(*id).unwrap(), "entry {id}");
        }
    }

    #[test]
    fn engine_camera_is_left_handed() {
        // Bevy camera at (0, 10, 25) looking at the origin.
        let eye = BVec3::new(0.0, 10.0, 25.0);
        let fwd = (-eye).normalize();
        let right = fwd.cross(BVec3::Y).normalize();
        let up = right.cross(fwd);
        let c = engine_camera(eye, right, up, fwd);
        let r2 = cross(c.up, c.forward);
        assert!((r2.x - c.right.x).abs() < 1e-5 && (r2.y - c.right.y).abs() < 1e-5 && (r2.z - c.right.z).abs() < 1e-5);
        let l = Camera::look_at(Vec3::new(0.0, 10.0, -25.0), Vec3::ZERO);
        assert!((l.forward.z - c.forward.z).abs() < 1e-5 && (l.right.x - c.right.x).abs() < 1e-5);
    }

    #[test]
    fn layer_order_matches_the_executor() {
        let order: Vec<i32> = {
            let mut l: Vec<i32> = (0..12).collect();
            l.sort_by_key(|&x| layer_rank(x));
            l
        };
        assert_eq!(order, vec![7, 6, 5, 4, 10, 11, 3, 2, 1, 0, 8, 9]);
    }

    #[test]
    fn blend_table() {
        assert_eq!(BlendClass::of_rmt(9), BlendClass::Multiply);
        assert_eq!(BlendClass::of_rmt(12), BlendClass::Screen);
        assert_eq!(BlendClass::of_rmt(14), BlendClass::Default);
        assert_eq!(BlendClass::Screen.final_color(), 1);
        assert_eq!(BlendClass::Multiply.final_color(), 2);
        // std430 DrawData of vfx.wgsl: 16-byte multiple, no implicit padding (td_uv + td added 48 bytes)
        assert_eq!(std::mem::size_of::<GpuDraw>(), 480);
        assert_eq!(std::mem::size_of::<GpuDraw>() % 16, 0);
        assert_eq!(std::mem::size_of::<Vertex>(), 48);
    }

    #[test]
    fn cube_is_closed() {
        let c = cube_model();
        assert_eq!(c.indices.len(), 36);
        // every edge used twice, in opposite directions (consistent winding)
        let mut edges = HashMap::new();
        for t in c.indices.chunks(3) {
            for k in 0..3 {
                *edges.entry((t[k], t[(k + 1) % 3])).or_insert(0) += 1;
            }
        }
        for (&(a, b), &n) in &edges {
            assert_eq!(n, 1);
            assert_eq!(edges.get(&(b, a)), Some(&1));
        }
    }
}
