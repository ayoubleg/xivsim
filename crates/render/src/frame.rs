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
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use xivsim_xivformats::avfx::AvfxFile;
use xivsim_xivformats::tex::TexFile;
use xivsim_xivformats::GameSource;
use xivsim_xvfx::def::EffectDef;
use xivsim_xvfx::draw::{DrawItem, DrawList, DrawOrder, Geometry};
use xivsim_xvfx::instance::SpawnParams;
use xivsim_xvfx::kinds::{prvt, Camera};
use xivsim_xvfx::math::{Vec3, Xform};
use xivsim_xvfx::Runtime;

/// One vertex of every VFX draw (static model buffers and the per-frame dynamic buffer share it). 64 bytes.
///
/// `uv` is the first UV set (+ 0.5); `uv_ext` holds the model's UV sets 2..4 as stored in the file (f16 bits, centred
/// on 0: the shader adds the 0.5). The other geometry (quads, ribbons, lines) has a single UV set and leaves them zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
#[repr(C)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub col: [f32; 4],
    pub uv_ext: [[u16; 2]; 3],
    /// Dynamic vertices index the original per-particle record. Static ones
    /// leave this zero and get the record from the instance index.
    pub draw_offset: u32,
}

impl Vertex {
    /// The UV a layer reads from this vertex (the CPU twin of `layer_uv` in `vfx.wgsl`): set 0..3 = the file's uv1..uv4.
    pub fn uv_of_set(&self, set: usize) -> [f32; 2] {
        match set {
            1..=3 => {
                let [u, v] = self.uv_ext[set - 1];
                [half::f16::from_bits(u).to_f32() + 0.5, half::f16::from_bits(v).to_f32() + 0.5]
            }
            _ => self.uv,
        }
    }
}

/// The vertex UV set a texture slot reads on a model (apricot_model pixel shaders: TC1 uv1, TC2 uv2, TC3 uv3, TC4 uv4,
/// whichever other layers exist; docs/tech/vfx-in-fight.md). `None` for the other slots.
pub fn layer_uv_set(slot: &str) -> Option<i32> {
    match slot {
        "TC1" => Some(0),
        "TC2" => Some(1),
        "TC3" => Some(2),
        "TC4" => Some(3),
        _ => None,
    }
}

/// Per-draw record, std430 layout of `DrawData` in `vfx.wgsl` (480 bytes, 16-byte aligned members only).
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct GpuDraw {
    /// Local -> engine world (column-major).
    pub world: [f32; 16],
    /// Engine world -> local for decals. The owner-lit model variant instead uses
    /// these four columns for two position + colour/radius pairs (no decal matrix).
    pub inv_world: [f32; 16],
    /// Particle colour (curves, rolls) with the timeline fade in alpha.
    pub color: [f32; 4],
    /// UV transform per layer, 2 rows each: (S0, S1, S3, 0) and (S4, S5, S7, 0) of unit uvset/1403e3d00.
    pub uv: [[f32; 4]; 8],
    /// Per layer: (flags: bit0 present, bit1 base = TC1, bit2 colour-to-alpha; TCCT; TCAT; vertex UV set 0..3 read by
    /// the layer = its TC number on a Model / LightModel, 0 elsewhere).
    pub layer: [[i32; 4]; 4],
    /// Per layer mip LOD bias by TFT (reverse-10, xiv_vfx_shaders.gd:398 `lod_bias`).
    pub lod_bias: [f32; 4],
    /// Fresnel colours (FresnelParameter[1] / [2] = ColB / ColE, unit model/1403ee040).
    pub fres_c1: [f32; 4],
    pub fres_c2: [f32; 4],
    /// (soft range in yalm, 0 = off; depth-offset bias; fresnel power, <= 0 = off; bATM 0 / 1).
    pub params: [f32; 4],
    /// DecalRing (band half width `wid_eff`, box scale, fan half angle), non-decal camera fade distance.
    pub ring: [f32; 4],
    /// (output mode: 0 NoneControl, 1 ModulateAlpha, 2 LerpWhite; flags: bit0 decal box, bit1 ring, bit2 ring polar UV; TP enabled; decal receiver mask).
    pub mode: [u32; 4],
    /// TD distortion slot: UV transform of its UV set (same 2-row form as `uv`).
    pub td_uv: [[f32; 4]; 2],
    /// TD and TP: (distortion strength, TD mip bias, palette offset, TP derivative multiplier).
    /// Layers whose flag bit3 is set get `+ (TD.xy - 0.5) * strength`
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

impl Cull {
    // A mirrored layout or particle scale reverses triangle winding.
    // Keep the side selected by CulT, including the inside of a panorama.
    fn for_mesh(mode: i32, reflected: bool) -> Self {
        match mode {
            1 | 3 => if reflected { Self::Front } else { Self::Back },
            2 => if reflected { Self::Back } else { Self::Front },
            _ => Self::None,
        }
    }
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
    /// Colour layers the draw reads, 0..=4 (the shader samples only these: a layer it does not read is never applied,
    /// `apply_layer` returns on its flag). 4 = the generic variant, which reads all four.
    pub layers: u8,
    /// The draw has a TD distortion texture (without one the shader skips its read: `off` is zero when the strength is).
    pub td: bool,
    /// The draw may sample TP. Non-paletted variants can reject decal pixels before any texture fetch.
    pub tp: bool,
    /// A Model lit by its effect’s own PointLight emitters.
    pub owner_light: bool,
}

impl PipelineKey {
    /// The variant that reads every layer, TD and TP: the one every effect warms and the one a draw falls back to
    /// while its specialised pipeline compiles (same pixels, only slower).
    pub fn generic(self) -> PipelineKey {
        PipelineKey { layers: 4, td: true, tp: true, ..self }
    }
}

/// `XIVSIM_VFX_SPECIALIZE=0`: every draw takes the generic pipeline (A/B switch of the shader specialisation).
pub fn specialize_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("XIVSIM_VFX_SPECIALIZE").map(|v| v != "0").unwrap_or(true))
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
    Dynamic { first_index: u32, index_count: u32 },
    /// The per-frame dynamic vertex buffer, not indexed (line list).
    DynamicLines { first_vertex: u32, vertex_count: u32 },
}

/// One particle. Compatible adjacent records can share a draw call.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawCmd {
    pub key: PipelineKey,
    /// TC layers 0..3, TD distortion at 4 and TP palette at 5.
    pub layers: [LayerBinding; 6],
    pub geom: GeomRef,
    /// Index of the [`GpuDraw`] record (first instance for static meshes).
    pub draw: u32,
}

impl DrawCmd {
    /// Extend a run without changing primitive order. Call separately for
    /// each side of the glare pass. Dynamic indices already point into the
    /// frame-wide buffers, even when batching is disabled.
    fn extend(&mut self, next: &Self, count: u32) -> bool {
        if self.draw + count != next.draw || self.key != next.key || self.layers != next.layers {
            return false;
        }
        match (&mut self.geom, next.geom) {
            (GeomRef::Static { .. }, GeomRef::Static { .. }) => self.geom == next.geom,
            (
                GeomRef::Dynamic { first_index, index_count },
                GeomRef::Dynamic { first_index: start, index_count: len },
            ) if *first_index + *index_count == start && *index_count % 3 == 0 => {
                *index_count += len;
                true
            }
            (
                GeomRef::DynamicLines { first_vertex, vertex_count },
                GeomRef::DynamicLines { first_vertex: start, vertex_count: len },
            ) if *first_vertex + *vertex_count == start && *vertex_count % 2 == 0 => {
                *vertex_count += len;
                true
            }
            _ => false,
        }
    }
}

/// Adjacent equal-state commands in a single pass, with the number of particle records consumed.
/// Streaming keeps the diagnostic packet intact and costs no per-frame allocation.
pub(crate) fn batches(mut commands: &[DrawCmd], enabled: bool) -> impl Iterator<Item = (DrawCmd, u32)> + '_ {
    std::iter::from_fn(move || {
        let (head, rest) = commands.split_first()?;
        let mut batch = *head;
        let mut count = 1;
        commands = rest;
        if enabled {
            while let Some((next, rest)) = commands.split_first() {
                if !batch.extend(next, count) {
                    break;
                }
                count += 1;
                commands = rest;
            }
        }
        Some((batch, count))
    })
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
    /// Previous id and fraction toward `id`, for tracks stored separately from the ENVB.
    pub blend_from: Option<(u32, f32)>,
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
    /// Kind 6, shared by the instance vertex pass and the cloud sheet.
    pub wind: Option<xivsim_xivformats::envb::WindKey>,
    /// ENVB kind 8: the gains the lit passes put in the glare alpha (`m_Misc.x` / `.y`)
    pub glare: EnvGlare,
}

/// `EM+0x840` / `EM+0x844` of the environment manager (docs/tech/npc-re/glare-exe.md §3, `glare_chain_on_tea.md` §1): the ENVB
/// kind 8 words `a = p3`, `b = p2` divided by `S = max(1, a, b, e, c, d)` (`e = p4`, `c` = word 7 of kind 0, `d` = 0 as inferred
/// there).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnvGlare {
    /// `m_Misc.x`, the gain of the specular part of the glare alpha
    pub gain_x: f32,
    /// `m_Misc.y`, the gain of the emissive part of the background composite.
    pub gain_y: f32,
    /// Character lit passes use their own gain, `cb4[1].w`: R32 140073be0,
    /// kind 8 word 4 at EM+0x260 divided by max(1, S), outside local volumes.
    pub model_emissive: f32,
    /// `S` = `EM+0x850`, the first weight of `GlareMerge` (`cMergeWeight.x`)
    pub scale: f32,
}

impl EnvGlare {
    pub fn from_words(a: f32, b: f32, e: f32, c: f32) -> EnvGlare {
        let s = [a, b, e, c].into_iter().fold(1.0f32, f32::max);
        EnvGlare { gain_x: a / s, gain_y: b / s, model_emissive: e / s, scale: s }
    }

    pub fn lerp(self, to: EnvGlare, t: f32) -> EnvGlare {
        let m = |a: f32, b: f32| a + (b - a) * t;
        EnvGlare {
            gain_x: m(self.gain_x, to.gain_x),
            gain_y: m(self.gain_y, to.gain_y),
            model_emissive: m(self.model_emissive, to.model_emissive),
            scale: m(self.scale, to.scale),
        }
    }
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

    /// The volume id lives beside the sky lighting intensity in the active entry.
    pub fn sky_id(&self) -> Option<u32> {
        ENV_TABLE.read().unwrap_or_else(|e| e.into_inner()).as_ref()?.entries.get(&self.id)?.sky_light.map(|s| s.0)
    }

    /// The entry of an environment file: its kind 9 key and its kind 10 filter words (neutral when the entry has none).
    pub fn from_entry(id: u32, e: &xivsim_xivformats::envb::EnvbEntry) -> Option<EnvTone> {
        let k = e.tone?;
        let glare = match e.glare {
            Some([a, b, ev]) => EnvGlare::from_words(a, b, ev, e.light.map_or(0.0, |l| l.w[3])),
            // no kind 8 key: the gains are 0 and `EM+0x850` = S only when the other words make M > 0 (else 0: the chain does not run)
            None => {
                let c = e.light.map_or(0.0, |l| l.w[3]);
                EnvGlare { gain_x: 0.0, gain_y: 0.0, model_emissive: 0.0, scale: if c > 0.0 { c.max(1.0) } else { 0.0 } }
            }
        };
        let (filter, tint) = match e.filter {
            Some(f) => ([f.lut_p1, f.sat, f.fade, f.contrast], [f.tint[0], f.tint[1], f.tint[2], f.tint_strength]),
            None => ([0.0; 4], [0.0; 4]),
        };
        Some(EnvTone { id, blend_from: None, k, filter, tint, fog: e.fog.as_ref().map(EnvFog::from_key), light: EnvLight::from_entry(e), shaft: e.shaft.map(|s| EnvShaft { colour: s.colour, radiance: s.radiance, scale: s.scale }), cloud: e.cloud.as_ref().map(EnvCloud::from_key), wind: e.wind, glare })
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
        // kind 8 words of the same entries of genv_d2az.envb (a = p3, b = p2; c = 0.5 and e = 0.17 leave S = 1)
        let (a, b) = match id {
            2 => (0.05, 0.5),
            105 | 108 => (0.07, 0.4),
            71 | 132 => (0.035, 0.2),
            _ => (0.07, 0.2),
        };
        Some(EnvTone { id, blend_from: None, k, filter, tint, fog: None, light: None, shaft: None, cloud: None, wind: None, glare: EnvGlare::from_words(a, b, 0.17, 0.5) })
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
        let wind = match (self.wind, to.wind) {
            (Some(a), Some(b)) => Some(a.lerp(b, t)),
            (a, b) => if t >= 0.5 { b } else { a },
        };
        let blend_from = (t > 0.0 && t < 1.0 && self.id != to.id).then_some((self.id, t));
        EnvTone { id: if t > 0.0 { to.id } else { self.id }, blend_from, k, filter, tint, fog, light, shaft, cloud, wind, glare: self.glare.lerp(to.glare, t) }
    }
}

/// The active sky volume. The GPU cache uses its texture number, which can be shared by multiple weathers.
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
    /// LVB axial tilt in degrees.
    pub tilt: i32,
    pub time: f32,
    /// `c25` of `cSkyParam`: (fog colour 1 rgb, `p6`) of the fog key, `[0; 4]` without one (see `sky::sky_params`)
    pub mix: [f32; 4],
}

/// Temporary data that stays on the main thread. The index breaks ties in
/// insertion order, exactly as with the stable reference sort in sort_items.
#[derive(Default)]
pub(crate) struct BuildScratch {
    list: DrawList,
    order: Vec<(DrawOrder, usize)>,
}

/// Only discard impossible draws. A very faint particle can still pass the
/// alpha test after the vertex colour and Fresnel multipliers. Polyline alpha
/// is carried on the vertices, independent of the particle colour.
fn drawable(item: &DrawItem) -> bool {
    if matches!(item.geometry, Geometry::Default) || item.fade == 0.0 || (item.kind != prvt::POLYLINE && item.color[3] == 0.0) {
        return false;
    }
    // Zero emitter axes (including model emission with zero initial speed)
    // can produce 0 * infinity in the original generation math. Keep the
    // node and its RNG history alive, but never feed NaNs to sorting or WGSL.
    item.world.to_engine().iter().all(|v| v.is_finite())
}

// R32 1403e89c0 / 140405040, table 142160968 and the two ordinary passes
// in 1403911b0. G-buffer decals use a different shader and keep their old
// scene-depth fallback until those passes are available.
fn decal_receivers(terrain: i64, project_on_water: bool) -> u32 {
    const LEVEL: u32 = 1;
    const WATER: u32 = 2;
    match terrain {
        0 if !project_on_water => LEVEL,
        1 => WATER,
        2 | 0 => LEVEL | WATER,
        _ => 0,
    }
}

fn decal_inverse(world: Mat4) -> Option<[f32; 16]> {
    // At spawn a box can be flat for one tick. There is no inverse projection
    // for a zero-volume decal, even if its forward transform is finite.
    let det = world.determinant();
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    let inverse = world.inverse();
    inverse.is_finite().then(|| inverse.to_cols_array())
}

impl BuildScratch {
    fn index(&mut self, cam: &Camera, only: Option<&[usize]>) {
        self.order.clear();
        for (i, item) in self.list.items.iter().enumerate() {
            if !drawable(item) || only.is_some_and(|o| !o.contains(&item.particle)) {
                continue;
            }
            self.order.push((item.sort_key(cam), i));
        }
        self.order.sort_unstable();
    }
}

/// The namespace of a world's texture and model IDs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VfxWorldId(u64);

/// Everything the render world needs for one frame.
#[derive(Clone, Debug, Default)]
pub struct FramePacket {
    pub project_decals_on_water: bool,
    pub world_id: VfxWorldId,
    /// Sky behind the level (drawn in the encode pass where no level geometry wrote depth)
    pub sky: Option<SkyDraw>,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub draws: Vec<GpuDraw>,
    pub cmds: Vec<DrawCmd>,
    /// `XIVSIM_VFX_PROBE` only: the effect file and particle of each command (`vfx_probe`).
    pub probe: Vec<String>,
    pub texture_uploads: Vec<TextureUpload>,
    pub model_uploads: Vec<ModelUpload>,
    /// Pipelines to compile ahead of use (keys of every loaded effect).
    pub warm_keys: Vec<PipelineKey>,
    /// Effect clock step of this frame in seconds (drives the adaptation, `AdaptLum` z term).
    pub dt: f32,
    /// Active ENVB entry.
    pub env: Option<EnvTone>,
    /// The glare pass runs (`DecorGfx::glare`).
    pub glare: bool,
    /// Number of leading commands that belong to the layers 7 to 1 (the layers sorted before the layer 0): the `sGeometry`
    /// chain of the glare reads the scene alpha at this point of the frame.
    pub layers_before_0: u32,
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
        vertices.push(Vertex { pos: p, normal: [0.0, 1.0, 0.0], uv: [0.0; 2], col: [1.0; 4], ..Vertex::default() });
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
    /// Opt-in fade of bright particles close to the camera, in yalms.
    pub camera_fade: f32,
    /// Static model id per `Modl` index (`None` = model without drawable triangles).
    pub models: Vec<Option<u32>>,
    /// Bit per particle. Empty for effects without a local lighting rig.
    owner_lit: Box<[bool]>,
}

impl LoadedEffect {
    fn has_owner_light(&self, particle: usize) -> bool {
        self.owner_lit.get(particle).copied().unwrap_or(false)
    }
}

/// AVFX owner gather (1403b2390) and apricot_model PS 110. Only the
/// two-owner-slot Lambert variant with no ambient or directional contribution
/// is covered. Mixed scene slots and half-Lambert need different inputs.
fn owner_lit_models(file: &AvfxFile) -> Box<[bool]> {
    use xivsim_xivformats::avfx::chunk::ChunkList;
    let root = &file.tree.root;
    if root.int("PL1S") != Some(3) || root.int("PL2S") != Some(3) || !file.effectors.iter().any(|e| e.kind == 0) {
        return Box::default();
    }
    file.particles.iter().map(|p| {
        p.kind == prvt::MODEL && p.raw.int("EvAR") == Some(0) && p.raw.int("DlAR") == Some(0)
            && p.raw.child("Data").is_some_and(|data|
                data.int("bLgt") == Some(1) && data.int("DLT") == Some(0) && data.int("PLT") == Some(0))
    }).collect()
}

/// Main-world VFX state: the runtime (ONE RNG stream for everything that plays), the loaded effects, the GPU ids of
/// their textures / models, and the uploads still to send to the render world.
pub struct VfxWorld {
    id: VfxWorldId,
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
        static NEXT_WORLD_ID: AtomicU64 = AtomicU64::new(1);
        VfxWorld {
            id: VfxWorldId(NEXT_WORLD_ID.fetch_add(1, Ordering::Relaxed)),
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

    pub(crate) fn id(&self) -> VfxWorldId {
        self.id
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
        let owner_lit = owner_lit_models(&def.file);
        let eff = LoadedEffect { path: path.to_string(), def, models, owner_lit, camera_fade: 0.0 };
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

    /// Textures or models wait for the next packet.
    pub fn has_uploads(&self) -> bool {
        !self.pending_textures.is_empty() || !self.pending_models.is_empty()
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
        self.build_reusing(cam, out, &mut BuildScratch::default());
    }

    pub(crate) fn build_reusing(&self, cam: &Camera, out: &mut FramePacket, scratch: &mut BuildScratch) {
        out.world_id = self.id;
        self.rt.draw_into_cam(cam, &mut scratch.list);
        // debug aid: `XIVSIM_VFX_ONLY=1,2` draws only those particle indices (of every effect)
        static ONLY: std::sync::OnceLock<Option<Vec<usize>>> = std::sync::OnceLock::new();
        let only = ONLY.get_or_init(|| std::env::var("XIVSIM_VFX_ONLY").ok().map(|v| v.split(',').filter_map(|s| s.trim().parse().ok()).collect()));
        scratch.index(cam, only.as_deref());
        out.stats.effects = self.rt.effects.len() as u32;
        for &(_, i) in &scratch.order {
            let it = &scratch.list.items[i];
            let Some(&eff) = self.playing.get(&it.effect) else { continue };
            self.push_item(&self.effects[eff], it, cam, out);
        }
        // Release per-item geometry and effect references even if the fight
        // ends or pauses before the next build.
        scratch.list.items.clear();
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
            layers: 4,
            td: true,
            tp: true,
            owner_light: eff.has_owner_light(it.particle),
        };
        // CulT is applied to Model / LightModel / Disc only (draw.rs, mesh_particle.gd:598).
        if matches!(it.kind, prvt::MODEL | prvt::LIGHT_MODEL | prvt::DISC) {
            key.cull = Cull::for_mesh(st.culling, it.world.basis.determinant() < 0.0);
        }

        // Texture layers: enabled TC1..TC4 naming a texture of the effect, at most 4 (mesh_particle.gd:1040
        // `_texture_slots_legacy`, xvfx `kinds::colour_layers`).
        let mut layers = [LayerBinding::default(); 6];
        let lod_of = |tft: i32| if (0..=4).contains(&tft) { [0.0, -0.5, -1.0, -1.5, -2.0][tft as usize] } else { 0.0 };
        let sampler_of = |slot: &xivsim_xvfx::draw::TextureSlot| SamplerKey {
            border_u: slot.border_u.clamp(0, 3) as u8,
            border_v: slot.border_v.clamp(0, 3) as u8,
            tft: if (0..=4).contains(&slot.filter) { slot.filter as u8 } else { 255 },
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
            if let Some(slot) = it.textures.iter().find(|s| s.slot == "TD" && s.enabled) {
                if let Some(tex) = slot.path.as_ref().and_then(|p| self.texture_id(p)) {
                    layers[4] = LayerBinding { tex: Some(tex), sampler: sampler_of(slot) };
                    d.td_uv = uv_rows(slot.uv_set);
                    d.td = [td_strength, lod_of(slot.filter), 0.0, 0.0];
                }
            }
        }
        let mut n = 0usize;
        for slot in it.textures.iter() {
            if n >= 4 {
                break;
            }
            if !matches!(slot.slot.as_str(), "TC1" | "TC2" | "TC3" | "TC4") || !slot.enabled {
                continue;
            }
            let Some(path) = &slot.path else { continue };
            // An enabled layer that names a texture the world does not hold (file absent, unreadable, truncated, or still on its
            // way) draws nothing: it used to bind the 1x1 white texture, whose alpha is 1, so the quad came out as an opaque white
            // rectangle (docs/tech/web.md "Rectangles blancs"). The loader says why once (`texture_errors`, `XIVSIM_FX texture`).
            let Some(tex) = self.texture_id(path) else { return };
            layers[n] = LayerBinding { tex: Some(tex), sampler: sampler_of(slot) };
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
                // only the Model geometry carries UV sets 2..4; the others have the one set
                if matches!(it.geometry, Geometry::Model { .. }) { layer_uv_set(&slot.slot).unwrap_or(0) } else { 0 },
            ];
            d.lod_bias[n] = lod_of(slot.filter);
            // Polyline: the vertex UV is the raw strip coordinate (x across, t along); the layer applies its own UvSt
            // set like every other class (the sim bakes one UV per set: the same affine map, xvfx kinds::polyline)
            let rows = uv_rows(slot.uv_set);
            d.uv[2 * n] = rows[0];
            d.uv[2 * n + 1] = rows[1];
            n += 1;
        }

        // A palette maps each channel of TC1 before TC2..4 are combined. TP has
        // one border mode (TBT), not the separate U/V controls of a colour slot.
        // The shape vertex carries POff in byte 1, the other classes use a float.
        if d.layer[0][0] & 2 != 0 {
            if let Some(slot) = it.textures.iter().find(|s| s.slot == "TP" && s.enabled) {
                let Some(tex) = slot.path.as_ref().and_then(|path| self.texture_id(path)) else { return };
                let mut sampler = sampler_of(slot);
                sampler.border_u = slot.palette_border.clamp(0, 3) as u8;
                sampler.border_v = sampler.border_u;
                layers[5] = LayerBinding { tex: Some(tex), sampler };
                d.mode[2] = 1;
                d.td[2] = if model_like { it.palette_offset } else { (((it.palette_offset * 255.0) as i32) & 255) as f32 / 255.0 };
                d.td[3] = lod_of(slot.filter).exp2();
            }
        }

        if specialize_on() {
            key.layers = n as u8;
            key.td = layers[4].tex.is_some();
            key.tp = layers[5].tex.is_some();
        }
        d.color = [it.color[0], it.color[1], it.color[2], it.color[3] * it.fade];
        if it.kind == prvt::POLYLINE {
            // the particle colour is already multiplied into the vertex colours (engine.gd:1596-1611)
            d.color = [1.0, 1.0, 1.0, it.fade];
        }
        d.mode[0] = blend.final_color();
        d.params[3] = if st.apply_tone_map { 1.0 } else { 0.0 };
        d.params[2] = -1.0;

        // Soft particle (DsSp 1, header SPFR > 0). Powder uses the same depth fade as Windmill (apricot_powder PS 25).
        if st.soft
            && st.soft_range > 0.0
            && matches!(it.kind, prvt::QUAD | prvt::DISC | prvt::POWDER | prvt::WINDMILL | prvt::MODEL | prvt::LIGHT_MODEL)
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
                        let base_vertex = out.vertices.len() as u32;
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
                            out.vertices.push(Vertex {
                                pos: l3(a.pos, bv.pos),
                                normal: l3(a.normal, bv.normal),
                                uv: a.uv,
                                col: c,
                                uv_ext: a.uv_ext,
                                draw_offset: draw_index,
                            });
                        }
                        let first_index = out.indices.len() as u32;
                        let last = model_a.vertices.len().saturating_sub(1) as u32;
                        out.indices.extend(model_a.indices.iter().map(|&i| base_vertex + u32::from(i).min(last)));
                        GeomRef::Dynamic { first_index, index_count: model_a.indices.len() as u32 }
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
                let base_vertex = out.vertices.len() as u32;
                for i in 0..pos.len() {
                    out.vertices.push(Vertex {
                        pos: pos[i],
                        normal: [0.0, 1.0, 0.0],
                        uv: uv.get(i).copied().unwrap_or([0.0; 2]),
                        col: col.get(i).copied().unwrap_or([1.0; 4]),
                        draw_offset: draw_index,
                        ..Vertex::default()
                    });
                }
                let first_index = out.indices.len() as u32;
                out.indices.extend(idx.iter().map(|&i| base_vertex + i));
                GeomRef::Dynamic { first_index, index_count: idx.len() as u32 }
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
                        draw_offset: draw_index,
                        ..Vertex::default()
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
                d.mode[3] = decal_receivers(eff.def.particles.get(it.particle).map_or(0, |p| p.decal_terrain), out.project_decals_on_water);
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
        if !key.decal && matches!(blend, BlendClass::Add | BlendClass::Screen) {
            d.ring[3] = eff.camera_fade;
        }
        if key.decal {
            let Some(inverse) = decal_inverse(world) else { return };
            d.inv_world = inverse;
        } else if key.owner_light {
            let Some(owner) = self.rt.effect(it.effect) else { return };
            d.inv_world = bytemuck::cast(owner.owner_point_lights());
        }
        out.draws.push(d);
        out.cmds.push(DrawCmd { key, layers, geom, draw: draw_index });
        if crate::vfx_probe::on() {
            out.probe.push(format!("{}#{}", eff.path, it.particle));
        }
        // the items arrive sorted by layer rank: the prefix of the layers drawn before the layer 0
        if layer_rank(it.state.draw_layer) < layer_rank(0) {
            out.layers_before_0 = out.cmds.len() as u32;
        }
        out.stats.draws += 1;
        out.stats.items += it.items as u32;
    }
}

/// The pipeline keys the particles of an effect can ask for (queued at load so that no particle waits for a pipeline
/// compile on its first frame: the sim's prewarm, xiv_vfx_shaders.gd:898-947 `warm_materials`).
pub fn warm_keys(eff: &LoadedEffect) -> Vec<PipelineKey> {
    let mut out = Vec::new();
    for p in &eff.def.particles {
        let st = &p.render_state;
        let decal = matches!(p.kind, prvt::DECAL | prvt::DECAL_RING);
        let cull = if decal {
            Cull::Front
        } else if matches!(p.kind, prvt::MODEL | prvt::LIGHT_MODEL | prvt::DISC) {
            Cull::for_mesh(st.culling, false)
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
            layers: 4,
            td: true,
            tp: true,
            owner_light: eff.has_owner_light(p.index),
        };
        if !out.contains(&k) {
            out.push(k);
        }
        if !decal && cull != Cull::None {
            let mirrored = PipelineKey { cull: Cull::for_mesh(st.culling, true), ..k };
            if !out.contains(&mirrored) {
                out.push(mirrored);
            }
        }
    }
    out
}

/// AVFX model vertex -> [`Vertex`]: position xyz, normal (byte - 128, normalised), uv1 + 0.5 (the stored model UVs are
/// centred on 0, xiv_vfx_db.gd:365-367), uv2..uv4 as stored (f16 bits, the shader adds the 0.5), colour bytes / 255.
pub fn model_vertex(v: &xivsim_xivformats::avfx::mesh::ModelVertex) -> Vertex {
    let h = |x: f32| half::f16::from_f32(x).to_bits();
    Vertex {
        pos: [v.position[0], v.position[1], v.position[2]],
        normal: v.normal(),
        uv: [v.uv[0][0] + 0.5, v.uv[0][1] + 0.5],
        col: v.color_f32(),
        draw_offset: 0,
        uv_ext: [[h(v.uv[1][0]), h(v.uv[1][1])], [h(v.uv[2][0]), h(v.uv[2][1])], [h(v.uv[3][0]), h(v.uv[3][1])]],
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

pub use xivsim_xvfx::draw::{layer_rank, owner_sort_key};

/// Shared draw order for the GPU pass and the headless runtime.
pub fn sort_items(items: &mut [&DrawItem], cam: &Camera) {
    items.sort_by_cached_key(|it| it.sort_key(cam));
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

/// Depth offset of a particle (unit sort/1403e3740, `DpOf` scaled by `ZBMs` / `ZBMd`): the clip z of a vertex of view depth
/// `w` pushed `bias` yalm towards the camera, in a reverse-Z infinite projection (`z_clip = near`, `ndc z = near / depth`).
/// Never past the near plane (`z <= w`, the `min(w, ..)` of the game's vertex shader). CPU twin of the vertex stage of
/// `vfx.wgsl`.
pub fn biased_clip_z(w: f32, near: f32, bias: f32) -> f32 {
    near * w / (w - bias).max(near)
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

    /// The depth offset is the view-space distance it names: the biased vertex has the depth of the point `bias` closer to
    /// the camera, whatever the near plane (the game's own near plane is not in the files), and stops at the near plane.
    #[test]
    fn depth_offset_is_a_view_distance() {
        for near in [0.01_f32, 0.1, 1.0] {
            // reverse-Z infinite projection: a point of view depth d has clip (z = near, w = d), ndc z = near / d
            for (depth, bias) in [(20.0_f32, 0.3_f32), (5.0, 0.5), (60.0, 2.0)] {
                let z = biased_clip_z(depth, near, bias);
                let moved_ndc = near / (depth - bias);
                assert!((z / depth - moved_ndc).abs() < 1.0e-5 * moved_ndc, "near {near} depth {depth} bias {bias}");
                assert!(z > near, "closer to the camera = a larger reverse-Z value");
            }
            // a bias larger than the distance to the near plane stops at the near plane (ndc z 1)
            assert!((biased_clip_z(2.0, near, 50.0) / 2.0 - 1.0).abs() < 1.0e-5);
        }
    }

    #[test]
    fn soft_particle_fades_from_biased_raster_depth_on_the_pixel_ray() {
        let near = 0.1;
        let bias = 0.35;
        let soft_range = 0.5;
        let clip_from_engine = bevy::math::proj::perspective_infinite_reverse(1.0, 1.6, near) * mirror();
        let engine_from_clip = clip_from_engine.inverse();
        let world_pos = BVec3::new(4.0, -3.0, 20.0);
        let clip = clip_from_engine * world_pos.extend(1.0);
        let ndc_x = clip.x / clip.w;
        let ndc_y = clip.y / clip.w;
        let raster_z = biased_clip_z(clip.w, near, bias) / clip.w;
        let point_at_depth = |depth| {
            let h = engine_from_clip * Vec4::new(ndc_x, ndc_y, depth, 1.0);
            h.truncate() / h.w
        };
        let fade_at_depth = |scene_z, particle_z| {
            if scene_z <= 0.0 || particle_z <= 0.0 {
                return 1.0;
            }
            let gap = point_at_depth(scene_z).distance(point_at_depth(particle_z));
            let fade = (gap / soft_range).min(1.0);
            fade * fade
        };

        let expected_particle = world_pos * ((world_pos.z - bias) / world_pos.z);
        assert!(point_at_depth(raster_z).distance(expected_particle) < 1.0e-5);
        // Even when the biased particle and scene meet, its geometric position remains over 0.35 yalm away.
        assert!(point_at_depth(raster_z).distance(world_pos) > bias);
        for (separation, expected_fade) in [(0.0_f32, 0.0), (0.25, 0.25), (0.5, 1.0), (0.75, 1.0)] {
            let scene_pos = expected_particle + world_pos.normalize() * separation;
            let scene_clip = clip_from_engine * scene_pos.extend(1.0);
            let fade = fade_at_depth(scene_clip.z / scene_clip.w, raster_z);
            assert!((fade - expected_fade).abs() < 3.0e-5, "separation {separation}: {fade}");
        }
        assert_eq!(fade_at_depth(0.0, raster_z), 1.0);
    }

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
            assert_eq!(EnvTone { fog: None, light: None, shaft: None, cloud: None, wind: None, ..file_entry }, EnvTone::builtin(*id).unwrap(), "entry {id}");
        }
    }

    /// Largest |uv_k - uv_0| over the vertices of a model, per UV set 1..3.
    fn uv_set_gaps(m: &xivsim_xivformats::avfx::Model) -> [f32; 3] {
        let mut g = [0.0f32; 3];
        for v in &m.vertices {
            for k in 1..4 {
                g[k - 1] = g[k - 1].max((v.uv[k][0] - v.uv[0][0]).abs()).max((v.uv[k][1] - v.uv[0][1]).abs());
            }
        }
        g
    }

    fn game_dir(name: &str) -> Option<std::path::PathBuf> {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs").join(name).join("game");
        p.is_dir().then_some(p)
    }

    /// The weapon effect of H2 (w2701 / b0036 vw0001): the models m5 and m7 carry UV sets 2..4 that differ from the first
    /// set and are equal to each other, and the vertex a layer reads follows its TC number (skipped without the game files).
    #[test]
    fn real_effect_model_uv_sets_reach_the_vertex() {
        let Some(root) = game_dir("common") else { return };
        let src = xivsim_xivformats::DirSource::new(root.clone());
        let rel = "chara/weapon/w2701/obj/body/b0036/vfx/eff/vw0001.avfx";
        if !root.join(rel).is_file() {
            return;
        }
        let f = AvfxFile::load(&src, rel).unwrap();
        for mi in [5usize, 7] {
            let m = &f.models[mi];
            let g = uv_set_gaps(m);
            assert!(g[0] > 0.1, "model {mi}: set 2 differs from set 1 ({g:?})");
            for v in &m.vertices {
                assert_eq!(v.uv[1], v.uv[2], "model {mi}");
                assert_eq!(v.uv[2], v.uv[3], "model {mi}");
                let gv = model_vertex(v);
                assert_eq!(gv.uv_of_set(0), [v.uv[0][0] + 0.5, v.uv[0][1] + 0.5]);
                for k in 1..4 {
                    assert_eq!(gv.uv_of_set(k), [v.uv[k][0] + 0.5, v.uv[k][1] + 0.5], "model {mi} set {k}");
                }
            }
        }
    }

    // Optional real pack. Both handed variants use a different palette for the
    // model and the fire sprites. Check what actually reaches the GPU packet.
    #[test]
    fn both_monk_effects_bind_the_palette_and_animate_the_sprite_cutout() {
        let Some(root) = game_dir("common") else { return };
        let cam = engine_camera(BVec3::new(0.0, 3.0, 12.0), BVec3::X, BVec3::Y, BVec3::NEG_Z);
        let src = xivsim_xivformats::DirSource::new(root.clone());
        for set in ["w0342", "w0392"] {
            let folder = format!("chara/weapon/{set}/obj/body/b0001/vfx");
            let rel = format!("{folder}/eff/vw0002.avfx");
            if !root.join(&rel).is_file() {
                continue;
            }
            let mut world = VfxWorld::new();
            let id = world.load(&src, &rel).unwrap();
            let palette = |name| world.texture_id(&format!("{folder}/texture/{name}.atex")).unwrap();
            let (model, sprite) = (palette("palet02_c"), palette("palet04_rvc_f"));
            world.spawn(id, SpawnParams::default());
            let mut model_seen = false;
            let mut offsets = std::collections::BTreeSet::new();
            for _ in 0..60 {
                world.step(1.0 / 30.0);
                let mut packet = FramePacket::default();
                world.build(&cam, &mut packet);
                for cmd in &packet.cmds {
                    let d = &packet.draws[cmd.draw as usize];
                    let tp = &cmd.layers[5];
                    assert_eq!(d.mode[2] != 0, tp.tex.is_some());
                    assert_eq!(cmd.key.tp, !specialize_on() || tp.tex.is_some());
                    if tp.tex == Some(model) {
                        model_seen = true;
                        assert!((d.td[2] - 0.55).abs() < 1e-5);
                    } else if tp.tex == Some(sprite) {
                        assert_eq!((tp.sampler.border_u, tp.sampler.border_v, tp.sampler.tft), (1, 1, 4));
                        assert!(cmd.layers[4].tex.is_some() || d.td[0] == 0.0);
                        let q = d.td[2] * 255.0;
                        assert!((q - q.round()).abs() < 1e-4);
                        offsets.insert(q.round() as i32);
                    }
                }
            }
            assert!(model_seen && offsets.len() > 5, "{set} / {model_seen} / {offsets:?}");
        }
    }

    /// Reads everything but the textures (what a failed or truncated range read leaves of an effect).
    struct NoTextures(xivsim_xivformats::DirSource);
    impl GameSource for NoTextures {
        fn read(&self, p: &str) -> xivsim_xivformats::Result<Vec<u8>> {
            if p.ends_with("tex") {
                Err(xivsim_xivformats::FormatError::NotFound(p.to_string()))
            } else {
                self.0.read(p)
            }
        }
    }

    /// The weapon effect of H2 with its textures missing draws nothing: it used to draw opaque white rectangles (the layers
    /// were bound to the 1x1 white texture). With the textures, the same effect draws, every enabled layer on its texture.
    /// Skipped without the game files.
    #[test]
    fn an_effect_whose_textures_are_missing_draws_no_white_layer() {
        let Some(root) = game_dir("common") else { return };
        let rel = "chara/weapon/w2701/obj/body/b0036/vfx/eff/vw0001.avfx";
        if !root.join(rel).is_file() {
            return;
        }
        let cam = engine_camera(BVec3::new(0.0, 3.0, 12.0), BVec3::new(1.0, 0.0, 0.0), BVec3::new(0.0, 1.0, 0.0), BVec3::new(0.0, 0.0, -1.0));
        fn white_layers(src: impl GameSource, rel: &str, cam: &Camera) -> (usize, usize) {
            let mut w = VfxWorld::new();
            let i = w.load(&src, rel).unwrap();
            w.spawn(i, SpawnParams::default());
            let (mut drawn, mut white) = (0, 0);
            for _ in 0..30 {
                w.step(0.1);
                let mut p = FramePacket::default();
                w.build(cam, &mut p);
                for c in &p.cmds {
                    drawn += 1;
                    for n in 0..4 {
                        if p.draws[c.draw as usize].layer[n][0] & 1 != 0 && c.layers[n].tex.is_none() {
                            white += 1;
                        }
                    }
                }
            }
            (drawn, white)
        }
        let (drawn, white) = white_layers(xivsim_xivformats::DirSource::new(root.clone()), rel, &cam);
        assert!(drawn > 0, "the effect draws with its textures");
        assert_eq!(white, 0);
        let (_, white) = white_layers(NoTextures(xivsim_xivformats::DirSource::new(root.clone())), rel, &cam);
        assert_eq!(white, 0, "no layer is bound to the white texture when its texture is missing");
    }

    /// Scope of the UV-set port: the effect models of the packs whose UV sets differ from the first one, and the Model /
    /// LightModel particles whose enabled TC2..TC4 layers read such a set. `--ignored --nocapture`.
    #[test]
    #[ignore]
    fn survey_uv_sets_in_packs() {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            let Ok(rd) = std::fs::read_dir(dir) else { return };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "avfx") {
                    out.push(p);
                }
            }
        }
        for name in ["common", "tea", "dsr"] {
            let Some(root) = game_dir(name) else { continue };
            let src = xivsim_xivformats::DirSource::new(root.clone());
            let mut files = Vec::new();
            walk(&root, &mut files);
            let (mut n_files, mut n_models, mut n_diff, mut n_zero, mut n_verts, mut n_particles, mut n_changed, mut files_changed) =
                (0, 0, 0, 0, 0usize, 0, 0, 0);
            for p in &files {
                let rel = p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
                let Ok(f) = AvfxFile::load(&src, &rel) else { continue };
                n_files += 1;
                let gaps: Vec<[f32; 3]> = f.models.iter().map(uv_set_gaps).collect();
                n_models += f.models.len();
                n_verts += f.models.iter().map(|m| m.vertices.len()).sum::<usize>();
                n_diff += gaps.iter().filter(|g| g.iter().any(|&x| x > 0.0)).count();
                n_zero += f
                    .models
                    .iter()
                    .filter(|m| m.vertices.iter().all(|v| v.uv[1..].iter().all(|s| *s == [0.0, 0.0])) && m.vertices.iter().any(|v| v.uv[0] != [0.0, 0.0]))
                    .count();
                let mut changed_here = false;
                for pt in f.particles.iter().filter(|pt| pt.kind == 5 || pt.kind == 13) {
                    n_particles += 1;
                    let mut hit = false;
                    for &mi in pt.model_list.iter().filter(|&&m| m >= 0) {
                        let Some(g) = gaps.get(mi as usize) else { continue };
                        for t in pt.textures.iter().filter(|t| t.enabled && t.texture_index >= 0) {
                            if let Some(k @ 1..=3) = layer_uv_set(&t.slot) {
                                hit |= g[k as usize - 1] > 0.0;
                            }
                        }
                    }
                    if hit {
                        n_changed += 1;
                        changed_here = true;
                    }
                }
                if changed_here {
                    println!("  {name}: {rel}");
                }
                files_changed += changed_here as usize;
            }
            println!(
                "{name}: {n_files} avfx, {n_models} models ({n_verts} vertices), {n_diff} with a set differing from set 1, {n_zero} with sets 2..4 all zero; \
                 {n_particles} model particles, {n_changed} change ({files_changed} files)"
            );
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

    fn test_item(effect: u64, origin_z: f32, priority: i32) -> DrawItem {
        DrawItem {
            effect,
            owner_serial: effect,
            owner_origin: Vec3::new(0.0, 0.0, origin_z),
            particle: 0,
            kind: 0,
            serial: 0,
            world: Xform::IDENTITY,
            billboard_euler: Vec3::ZERO,
            billboard_rot_order: 0,
            color: [1.0; 4],
            fade: 1.0,
            age: 0.0,
            life: 1.0,
            uv: Vec::new(),
            textures: Arc::default(),
            state: xivsim_xvfx::draw::RenderState {
                blend: 0,
                depth_test: true,
                depth_write: false,
                culling: 0,
                soft: false,
                soft_range: 0.0,
                priority,
                depth_offset: 0.0,
                apply_tone_map: false,
                billboard: 0,
                draw_layer: 2,
                draw_order_type: 0,
                zbias_scale: 1.0,
                zbias_distance: 0.0,
            },
            geometry: Geometry::Default,
            billboard_resolved: false,
            items: 1,
            distortion: 0.0,
            palette_offset: 0.0,
            distortion_uv_sets: 0,
        }
    }

    #[test]
    fn mesh_winding_tracks_reflections_without_reversing_two_sided_effects() {
        for (mode, direct, mirrored) in [
            (0, Cull::None, Cull::None), (1, Cull::Back, Cull::Front),
            (2, Cull::Front, Cull::Back), (3, Cull::Back, Cull::Front),
        ] {
            assert_eq!(Cull::for_mesh(mode, false), direct);
            assert_eq!(Cull::for_mesh(mode, true), mirrored);
        }
    }

    #[test]
    fn beam_fade_preserves_the_body_and_other_effects() {
        let mut world = VfxWorld::new();
        let idx = world.add("beam.avfx", AvfxFile::parse(b"XFVA\0\0\0\0").unwrap(), Vec::new());
        let camera = Camera::look_at(Vec3::new(0.0, 0.0, -50.0), Vec3::ZERO);
        let mut item = test_item(0, 0.0, 1);
        item.geometry = Geometry::Mesh {
            pos: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            uv: Vec::new(),
            col: Vec::new(),
            idx: vec![0, 1, 2],
        };
        assert_eq!(world.effects[idx].camera_fade, 0.0);
        world.effects[idx].camera_fade = 1.5;
        for (blend, expected) in [(0, 0.0), (2, 1.5), (4, 1.5), (8, 0.0)] {
            item.state.blend = blend;
            let mut packet = FramePacket::default();
            world.push_item(&world.effects[idx], &item, &camera, &mut packet);
            assert_eq!(packet.draws[0].ring[3], expected);
        }
    }

    #[test]
    fn powder_sends_soft_range_to_the_shader_only_with_dssp_and_positive_spfr() {
        let world = VfxWorld::new();
        let effect = LoadedEffect {
            path: "test_powder.avfx".into(),
            camera_fade: 0.0,
            def: EffectDef::new(AvfxFile::parse(b"XFVA\0\0\0\0").unwrap()),
            models: Vec::new(),
            owner_lit: Box::default(),
        };
        let camera = Camera::look_at(Vec3::new(0.0, 0.0, -50.0), Vec3::ZERO);
        let mut item = test_item(0, 0.0, 1);
        item.geometry = Geometry::Mesh {
            pos: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            uv: Vec::new(),
            col: Vec::new(),
            idx: vec![0, 1, 2],
        };
        for (kind, soft, range, expected) in [
            (prvt::POWDER, true, 0.2, 0.2),
            (prvt::POWDER, false, 0.2, 0.0),
            (prvt::POWDER, true, 0.0, 0.0),
            (prvt::POWDER, true, -0.2, 0.0),
            (prvt::WINDMILL, true, 0.2, 0.2),
            (prvt::LINE, true, 0.2, 0.0),
        ] {
            item.kind = kind;
            item.state.soft = soft;
            item.state.soft_range = range;
            let mut packet = FramePacket::default();
            world.push_item(&effect, &item, &camera, &mut packet);
            assert_eq!(packet.draws[0].params[0], expected, "kind={kind}, DsSp={soft}, SPFR={range}");
        }
    }

    #[test]
    fn scratch_sort_keeps_ties_filters_and_clears_previous_items() {
        let camera = Camera::look_at(Vec3::new(0.0, 0.0, -50.0), Vec3::ZERO);
        let mut scratch = BuildScratch::default();
        for i in 0..80 {
            let mut item = test_item((i % 5) as u64, 1.0, (i % 2) as i32);
            item.particle = i;
            if i % 7 != 0 { item.geometry = Geometry::DecalBox { ring: None }; }
            scratch.list.items.push(item);
        }
        for only in [None, Some(&[1, 7, 11, 51, 61][..]), Some(&[][..])] {
            scratch.index(&camera, only);
            let mut reference: Vec<_> = scratch.list.items.iter().filter(|item| {
                !matches!(item.geometry, Geometry::Default) && only.is_none_or(|o| o.contains(&item.particle))
            }).collect();
            sort_items(&mut reference, &camera);
            assert_eq!(scratch.order.iter().map(|(_, i)| *i).collect::<Vec<_>>(),
                reference.iter().map(|i| i.particle).collect::<Vec<_>>());
        }
    }

    /// The owners of a pass are drawn one after the other, each with all its `DwPr` buckets (units 1403b9110 /
    /// 1403b4060): a high `DwPr` of a near effect does not go after a low `DwPr` of a far one, and the owner key is the
    /// view depth of the effect's position (times 10, plus serial % 1000 times 0.01).
    #[test]
    fn owners_draw_whole_in_view_depth_order() {
        let cam = Camera::look_at(Vec3::new(0.0, 0.0, -50.0), Vec3::ZERO);
        // effect 7 near the camera (depth 40) with buckets 3 then 0; effect 2 far (depth 60) with bucket 0
        let items = [test_item(7, -10.0, 3), test_item(2, 10.0, 0), test_item(7, -10.0, 0)];
        let mut refs: Vec<&DrawItem> = items.iter().collect();
        sort_items(&mut refs, &cam);
        let order: Vec<(u64, i32)> = refs.iter().map(|i| (i.effect, i.state.priority)).collect();
        assert_eq!(order, vec![(7, 0), (7, 3), (2, 0)]);
        // the key is the view depth * 10 + (effect % 1000) * 0.01
        let k = owner_sort_key(&items[0], &cam);
        assert!((k - (40.0 * 10.0 + 7.0 * 0.01)).abs() < 1e-3, "{k}");
    }

    #[test]
    fn coincident_owners_keep_placement_order_when_weather_restarts_the_flare() {
        let camera = Camera::look_at(Vec3::new(0.0, 0.0, -50.0), Vec3::ZERO);
        let mut chain = test_item(3, 0.0, 0);
        chain.owner_serial = 4;
        for handle in [1, 958, 1095] {
            let mut flare = test_item(handle, 0.0, 9);
            flare.owner_serial = 0;
            let mut items = [&chain, &flare];
            sort_items(&mut items, &camera);
            assert_eq!(items.map(|i| i.effect), [handle, 3]);
        }
    }

    #[test]
    fn mixed_walkers_agree_with_the_headless_runtime() {
        let cam = Camera::look_at(Vec3::ZERO, Vec3::BACK);
        let particle = |effect, walker, serial, z| {
            let mut item = test_item(effect, effect as f32, 0);
            item.state.draw_order_type = walker;
            item.serial = serial;
            item.world.origin.z = z;
            item
        };
        let mut list = xivsim_xvfx::draw::DrawList {
            items: vec![
                particle(2, 1, 0, 0.0),
                particle(1, 2, 1, 8.0),
                particle(2, 1, u64::MAX, 1.0),
                particle(1, 2, 2, 2.0),
                particle(1, 2, 0, 2.0),
            ],
        };
        let mut refs: Vec<_> = list.items.iter().collect();
        sort_items(&mut refs, &cam);
        let order: Vec<_> = refs.iter().map(|it| (it.effect, it.serial)).collect();
        assert_eq!(order, [(1, 0), (1, 2), (1, 1), (2, u64::MAX), (2, 0)]);
        list.sort_for_camera(&cam);
        assert_eq!(list.items.iter().map(|it| (it.effect, it.serial)).collect::<Vec<_>>(), order);
        list.items.reverse();
        list.sort(|it| it.world.origin.z);
        assert_eq!(list.items.iter().map(|it| (it.effect, it.serial)).collect::<Vec<_>>(), order);
    }

    /// The glare gains of the environment manager (glare-exe.md §3): `EM+0x840 = a / S`, `EM+0x844 = b / S`, S = max(1, M).
    #[test]
    fn glare_gains_follow_the_environment_manager() {
        let g = EnvGlare::from_words(0.07, 0.4, 0.17, 0.5);
        assert_eq!((g.gain_x, g.gain_y, g.scale), (0.07, 0.4, 1.0));
        // a word above 1 raises S and divides the gains
        let big = EnvGlare::from_words(0.5, 2.0, 0.17, 0.5);
        assert_eq!((big.scale, big.gain_x, big.gain_y), (2.0, 0.25, 1.0));
        assert_eq!((g.model_emissive, big.model_emissive), (0.17, 0.085));
        let next = EnvGlare::from_words(0.07, 0.4, 0.15, 0.5);
        assert!((g.lerp(next, 0.5).model_emissive - 0.16).abs() < 1e-6);
        assert_eq!(EnvTone::builtin(105).unwrap().glare.gain_y, 0.4);
        assert_eq!(EnvTone::builtin(71).unwrap().glare.gain_x, 0.035);
    }

    /// The kind 8 words of the pack file are the ones the built-in copy holds (skipped without the pack).
    #[test]
    fn kind_8_words_of_the_pack_file() {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../packs/common/game/bgcommon/env/global/ex1_genv/genv_dra_d2/genv_d2_alx/genv_d2az.envb");
        let Ok(d) = std::fs::read(p) else { return };
        let f = xivsim_xivformats::envb::EnvbFile::parse(&d).unwrap();
        let w = f.entries[&105].glare.unwrap();
        assert_eq!(w, [0.07, 0.4, 0.17]);
        for (&id, entry) in &f.entries {
            assert_eq!(EnvTone::from_entry(id, entry).unwrap().glare, EnvTone::builtin(id).unwrap().glare);
        }
    }

    #[test]
    fn zero_alpha_and_invalid_transforms_never_reach_the_gpu() {
        let mut item = test_item(1, 0.0, 0);
        item.geometry = Geometry::DecalBox { ring: None };
        item.color[3] = 0.0001;
        assert!(drawable(&item), "Fresnel can still boost a faint particle");
        item.color[3] = 0.0;
        assert!(!drawable(&item));
        item.kind = prvt::POLYLINE;
        assert!(drawable(&item));
        item.fade = 0.0;
        assert!(!drawable(&item));
        item.fade = 1.0;
        item.world.origin.y = f32::NAN;
        assert!(!drawable(&item));
        item.world.origin = Vec3::ZERO;
        assert!(drawable(&item));
        assert!(decal_inverse(Mat4::from_scale(BVec3::new(1.0, 0.0, 1.0))).is_none());
        assert_eq!(decal_inverse(Mat4::IDENTITY), Some(Mat4::IDENTITY.to_cols_array()));
    }

    fn draw(index: u32, geom: GeomRef) -> DrawCmd {
        let key = PipelineKey { blend: BlendClass::Add, depth_test: true, depth_write: false, cull: Cull::None, lines: false, decal: false, layers: 1, td: false, tp: false, owner_light: false };
        DrawCmd { key, layers: Default::default(), geom, draw: index }
    }

    #[test]
    fn batching_preserves_instance_order_and_stops_at_state_changes() {
        let model = GeomRef::Static { model: 4, first_index: 2, index_count: 6 };
        let mut cmds = (5..13).map(|i| draw(i, model)).collect::<Vec<_>>();
        cmds[2].layers[5].tex = Some(3);
        cmds[3].key.blend = BlendClass::Multiply;
        cmds[4].geom = GeomRef::Static { model: 3, first_index: 2, index_count: 6 };
        cmds[7].draw += 1;
        let got = batches(&cmds, true).map(|(c, n)| (c.draw, n)).collect::<Vec<_>>();
        assert_eq!(got, [(5, 2), (7, 1), (8, 1), (9, 1), (10, 2), (13, 1)]);
        assert_eq!(batches(&cmds, false).map(|(c, _)| c).collect::<Vec<_>>(), cmds);
        assert!(batches(&[], true).next().is_none());
    }

    #[test]
    fn dynamic_batches_only_join_whole_adjacent_primitives() {
        let mesh = |first_index, index_count| GeomRef::Dynamic { first_index, index_count };
        let lines = |first_vertex, vertex_count| GeomRef::DynamicLines { first_vertex, vertex_count };
        let cmds = [mesh(9, 6), mesh(15, 3), mesh(24, 5), mesh(29, 3), lines(0, 2), lines(2, 4), lines(7, 2)]
            .into_iter().enumerate().map(|(i, geom)| draw(i as u32, geom)).collect::<Vec<_>>();
        let got = batches(&cmds, true).map(|(c, n)| (c.geom, n)).collect::<Vec<_>>();
        assert_eq!(got, [(mesh(9, 9), 2), (mesh(24, 5), 1), (mesh(29, 3), 1), (lines(0, 6), 2), (lines(7, 2), 1)]);
        // The glare pass boundary is an independent slice on the GPU.
        assert_eq!(batches(&cmds[..1], true).count() + batches(&cmds[1..], true).count(), 6);
    }

    #[test]
    fn the_generic_key_reads_every_layer() {
        let k = PipelineKey { blend: BlendClass::Add, depth_test: true, depth_write: false, cull: Cull::None, lines: false, decal: false, layers: 1, td: false, tp: false, owner_light: false };
        let g = k.generic();
        assert_eq!((g.layers, g.td, g.tp), (4, true, true));
        assert_eq!(PipelineKey { layers: 1, td: false, tp: false, ..g }, k);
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
        assert_eq!(std::mem::size_of::<Vertex>(), 64);
        assert_eq!(std::mem::offset_of!(Vertex, draw_offset), 60);
    }

    /// Each layer of a model reads the vertex UV set of its TC number (apricot_model ps_1102: TC1 v2.xy = uv1, TC2
    /// v2.zw = uv2, TC3 v3.xy = uv3; ps_1024: TC4 v3.zw = uv4 with TC2 / TC3 absent).
    #[test]
    fn layers_pick_their_own_vertex_uv_set() {
        use xivsim_xivformats::avfx::mesh::ModelVertex;
        let mv = ModelVertex {
            position: [0.0; 4],
            normal_raw: [128; 4],
            tangent_raw: [128; 4],
            color: [255; 4],
            uv: [[0.125, -0.25], [0.5, 0.25], [-0.375, 0.0625], [0.0, -0.5]],
        };
        let v = model_vertex(&mv);
        let by_slot = |s: &str| v.uv_of_set(layer_uv_set(s).unwrap() as usize);
        assert_eq!(by_slot("TC1"), [0.625, 0.25]);
        assert_eq!(by_slot("TC2"), [1.0, 0.75]);
        assert_eq!(by_slot("TC3"), [0.125, 0.5625]);
        assert_eq!(by_slot("TC4"), [0.5, 0.0]);
        assert_eq!(layer_uv_set("TD"), None);
        assert_eq!(layer_uv_set("TN"), None);
    }

    #[test]
    fn scene_flag_only_extends_default_decal_receivers() {
        assert_eq!(decal_receivers(0, false), 1);
        assert_eq!(decal_receivers(0, true), 3);
        for flag in [false, true] {
            assert_eq!(decal_receivers(1, flag), 2);
            assert_eq!(decal_receivers(2, flag), 3);
        }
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
