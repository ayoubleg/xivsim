//! Draw lists: what the runtime hands to a renderer each frame, independent of any graphics API.
//!
//! One [`DrawList`] per frame holds every visible particle as a [`DrawItem`]: its type, world matrix (engine space,
//! see [`crate::math`]), colour, UV animation state per UV set, texture slots and the render state read from the
//! AVFX flags. Geometry (quads, ribbons, model meshes, Powder sprites, Disc grids) is the particle type's job and goes
//! in [`DrawItem::geometry`]; the core fills only what every type shares.
//!
//! Flag sources (field meaning and where the Godot sim reads it):
//! - header `DwLy` draw layer 0..9 and `DwOT` draw order type (`REF/apricot_engine.md:183`; layers 0..7 are drawn into the
//!   scene target BEFORE bloom and tone map: `REF/apricot_port/constbuf/post_chain_order_and_effect_brightness.md:29-40`);
//!   header `ZBMs` / `ZBMd` depth-bias scale / distance (mesh_particle.gd:710-711);
//! - particle `RMT` blend mode (`REF/apricot_port/renderstate/rmt_blend_depth_table.md`), `DsDt` / `DsDw` depth test and
//!   write (default 1 / 0, mesh_particle.gd:601-602), `CulT` culling (applied by the sim to Model / LightModel / Disc only,
//!   mesh_particle.gd:598), `DsSp` soft particle with the header `SPFR` range (mesh_particle.gd:523-542), `DwPr` priority
//!   bucket 0..15, lower drawn first (mesh_particle.gd:705, unit sort/1403b4060), `DpOf` depth offset, `bATM` exposure
//!   compensation (mesh_particle.gd:697), `RBDT` billboard, texture slots `TC1..TC4 TN TR TD TP`.

use crate::def::EffectDef;
use crate::math::{Vec3, Xform};
use xivsim_xivformats::avfx::Particle;

/// `RMT` (xivformats `enums::DRAW_MODE`): 0 Blend, 1 Multiply, 2 Add, 3 Subtract, 4 Screen, 5 Reverse, 6 Min, 7 Max,
/// 8 Opacity, 9..12 the "Unknown_*" variants. Kept as the raw value; the renderer maps it with the RMT table.
pub type BlendMode = i32;

/// Render state of a particle, straight from the file.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderState {
    pub blend: BlendMode,
    pub depth_test: bool,
    pub depth_write: bool,
    /// `CulT` raw value.
    pub culling: i32,
    /// `DsSp` == 1 (soft particle) and the header `SPFR` range in yalm (0 = none / absent).
    pub soft: bool,
    pub soft_range: f32,
    /// `DwPr` clamped to the 16 owner buckets (mesh_particle.gd:705).
    pub priority: i32,
    pub depth_offset: f32,
    /// `bATM` != 0.
    pub apply_tone_map: bool,
    /// `RBDT`.
    pub billboard: i32,
    /// Header `DwLy`, `DwOT`, `ZBMs`, `ZBMd`.
    pub draw_layer: i32,
    pub draw_order_type: i32,
    pub zbias_scale: f32,
    pub zbias_distance: f32,
}

impl RenderState {
    pub fn of(def: &EffectDef, p: &Particle) -> RenderState {
        let h = &def.file.header;
        let raw = &p.raw;
        // The sim reads the TYPED `depth_test` / `depth_write` of the JSON (C# `c.Int`, AvfxModel.cs:328: 0 when the
        // 4-byte read fails), so the `get(..., 1)` default of mesh_particle.gd:601 never applies; DsSp is read from `raw`.
        let dssp = crate::def::raw_int(raw, "DsSp").unwrap_or(0);
        RenderState {
            blend: p.draw_mode,
            depth_test: p.depth_test != 0,
            depth_write: p.depth_write != 0,
            culling: p.culling,
            soft: dssp == 1,
            soft_range: crate::def::raw_f(def.file.root(), "SPFR").unwrap_or(0.0) as f32,
            priority: p.draw_priority.clamp(0, 15),
            depth_offset: p.depth_offset,
            apply_tone_map: p.apply_tone_map,
            billboard: p.billboard,
            draw_layer: h.draw_layer,
            draw_order_type: h.draw_order_type,
            zbias_scale: h.zbias_max_scale,
            zbias_distance: h.zbias_max_distance,
        }
    }
}

/// One texture layer of a particle (`TC1`..`TC4`, `TN`, `TR`, `TD`, `TP`).
#[derive(Clone, Debug, PartialEq)]
pub struct TextureSlot {
    pub slot: String,
    pub enabled: bool,
    /// Game path of the texture (`AvfxFile::textures`), `None` when the index is out of range (255 = none).
    pub path: Option<String>,
    pub uv_set: i32,
    pub color_to_alpha: bool,
    pub calc_color: i32,
    pub calc_alpha: i32,
    pub border_u: i32,
    pub border_v: i32,
}

/// Texture slots of a particle, in the order TC1, TC2, TC3, TC4, TN, TR, TD, TP.
pub fn texture_slots(def: &EffectDef, p: &Particle) -> Vec<TextureSlot> {
    p.textures
        .iter()
        .map(|t| TextureSlot {
            slot: t.slot.clone(),
            enabled: t.enabled,
            path: if t.texture_index >= 0 { def.file.textures.get(t.texture_index as usize).cloned() } else { None },
            uv_set: t.uv_set,
            color_to_alpha: t.color_to_alpha,
            calc_color: t.calc_color,
            calc_alpha: t.calc_alpha,
            border_u: t.border_u,
            border_v: t.border_v,
        })
        .collect()
}

/// UV animation of one UV set at a frame (mesh_particle.gd:2760 `_set_uv`): scale (`CV.eval3(scale, t, ONE)`.xy),
/// scroll offset (`CV.eval3(scroll, t, ZERO)`.xy: an offset curve, not a velocity) and rotation (`eval1(rot, t, 0)`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UvState {
    pub scale: [f32; 2],
    pub scroll: [f32; 2],
    pub rot: f32,
}

/// Geometry a particle type attaches to its draw item (filled by [`crate::kinds`]; positions are in the space the item's
/// `world` maps from).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Geometry {
    /// Nothing to draw this frame from the type (no camera given for a camera-dependent build, or nothing alive).
    #[default]
    Default,
    /// An embedded AVFX model (`Modl` index) drawn with `world` (Model / LightModel). `morph` = model B of the pair and
    /// the unclamped fraction `f - k` (unit model/apricot_model_morph_vs). `fresnel` = Model `FrsT` 1..3 parameters.
    Model { index: usize, morph: Option<(usize, f32)>, fresnel: Option<Fresnel> },
    /// CPU-built triangles (positions, per-vertex base UVs, per-vertex colours to multiply with the item colour, indices).
    /// Quad corners, Disc grid, Laser ribbon, Windmill blades, Powder sprites. The UV-set animation of [`DrawItem::uv`]
    /// applies on top of the base UVs (the units bake it: quad_uvcorners 1403e39e0, disc 1403e8e50).
    Mesh { pos: Vec<[f32; 3]>, uv: Vec<[f32; 2]>, col: Vec<[f32; 4]>, idx: Vec<u32> },
    /// A D3D line list (Line type, 1 px wide in the engine: unit line/1403ec550): 2 vertices per segment; the vertex
    /// colours are `c/255 x ColE` / `c/255 x ColB` (END then BEGIN vertex), the item colour multiplies them as a tint.
    Lines { pos: Vec<[f32; 3]>, col: Vec<[f32; 4]> },
    /// The decal box `[-0.5, 0.5]^3 x world` projected on the scene depth (unit decal/1403e85e0; DecalRing
    /// decalring/140404d30 + 14037fef0 with `ring`).
    DecalBox { ring: Option<RingParams> },
}

/// Model fresnel (unit model/1403ee040, CB C4): `lerp(ColB, ColE, |N.V| ^ power)`; `mode` = `FrsT` (1 camera, 2 / 3
/// FrRt axis), `rot` = FrRt euler.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fresnel {
    pub mode: i32,
    pub power: f32,
    pub col_b: [f32; 4],
    pub col_e: [f32; 4],
    pub rot: [f32; 3],
}

/// DecalRing draw parameters (engine.gd:358 `decalring_params`, :383 `decalring_mode`, mesh_particle.gd:844 `_fan_half`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingParams {
    /// Shader band half-width (`wid_eff`, constant y of the ring PS).
    pub wid_eff: f32,
    /// VS box scale on x / z (`2 * WID + 1`); the PS inverse excludes it.
    pub box_scale: f32,
    /// Half angle of the fan (0 = full ring): `acos(1 - 2 (RF + 1e-4))` for RF in (0, 1).
    pub fan_half: f32,
    /// Submit mode 0 / 1 / 2 (camera inside the footprint / outside / ring mesh path); -1 without a camera.
    pub mode: i32,
}

/// One visible particle this frame.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawItem {
    /// Index of the playing effect in the runtime and of the particle in its AVFX.
    pub effect: u64,
    pub particle: usize,
    /// `PrVT`.
    pub kind: i32,
    /// Creation serial of the particle node inside its effect (registration order, the DwOT 0 / 1 walkers).
    pub serial: u64,
    /// Final world matrix in engine space (host x root x binder x chain). For a camera-facing particle the basis is
    /// `diag(size)` and the renderer applies the billboard rotation of `state.billboard` with `billboard_euler`.
    pub world: Xform,
    /// Euler and `RoOT` order of a camera-facing particle: RBDT 4 / 5 / 6 / 8 apply `rot_matrix(euler, order)` before the
    /// camera term (reverse-32 Q4, mesh_particle.gd:2838-2857).
    pub billboard_euler: Vec3,
    pub billboard_rot_order: i64,
    /// Particle colour (RGBA, the `Col` curves with rolls) times the timeline fade in alpha... see `fade`.
    pub color: [f32; 4],
    /// KILL / FADI fade factor of the timeline spawn (product over the ancestor emitters, mesh_particle.gd:2549).
    pub fade: f32,
    /// Particle age and life in frames (-1 = infinite).
    pub age: f32,
    pub life: f32,
    pub uv: Vec<UvState>,
    pub textures: Vec<TextureSlot>,
    pub state: RenderState,
    pub geometry: Geometry,
    /// The billboard rotation is already in `world` (a camera was given to the draw list).
    pub billboard_resolved: bool,
    /// Live sub-instances of the particle (Powder / Line items alive; 1 for the other types).
    pub items: usize,
    /// TD distortion strength `DPow` of this frame (0 = no enabled TD slot). Unit
    /// constbuf/td_distortion_and_default_textures section 1: the colour UV moves by `(tex(TD).xy - 0.5) * strength`.
    /// Model / LightModel / Decal / DecalRing: the float `g_PS_Parameters.x` (CV.eval1 at the particle time,
    /// mesh_particle.gd:1983); shape classes: the per-vertex byte `(u8)(int)(DPow * 255)` (curve_key_eval(age, life),
    /// engine.gd:1904), quantised by the renderer.
    pub distortion: f32,
    /// Bits 0..3: UV sets shifted by the distortion (`TD/bT1..bT4`, see [`crate::def::ParticleDef::td_uv_sets`]).
    pub distortion_uv_sets: u8,
}

/// Everything to draw this frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawList {
    pub items: Vec<DrawItem>,
}

impl DrawList {
    /// The game's order inside one draw layer: `DwPr` bucket first (lower first, unit sort/1403b4060), then the header
    /// `DwOT` walker: 0 registration order, 1 reverse, 2 by view depth (comparator 140406bf0 unresolved: far to near
    /// here, the Godot default the sim kept, mesh_particle.gd:706-720). `view_depth` gives a depth per item for DwOT 2.
    pub fn sort(&mut self, view_depth: impl Fn(&DrawItem) -> f32) {
        self.items.sort_by(|a, b| {
            let la = (a.state.draw_layer, a.state.priority);
            let lb = (b.state.draw_layer, b.state.priority);
            la.cmp(&lb).then_with(|| {
                let o = a.state.draw_order_type;
                if o == 1 {
                    b.serial.cmp(&a.serial)
                } else if o == 2 {
                    view_depth(b).partial_cmp(&view_depth(a)).unwrap_or(std::cmp::Ordering::Equal)
                } else {
                    (a.effect, a.serial).cmp(&(b.effect, b.serial))
                }
            })
        });
    }
}
