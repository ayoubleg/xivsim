//! Particle types: each type's ctor draws (in the unit's order on the ONE global stream), its per-frame evaluation and
//! the geometry it hands to the renderer.
//!
//! Port of the strict path of `xiv_vfx_mesh_particle.gd` (`setup` :257-741, `_apply` :1160-2014) and of the type
//! sections of `xiv_vfx_engine.gd` (`model_ctor` :3481, `lightmodel_ctor` :3944, `quad_ctor` :3974, `laser_ctor`
//! :3992, `windmill_ctor` :4002, `decalring_ctor` :4059, `disc_ctor` :4077, `powder_new` :4748, `powder_items` :2832,
//! `line_sim` :2701, `powder_sim` :4821, builders). Spec units: `REF/apricot_port/{model,quad,decal,decalring,disc,
//! laser,line,powder,windmill,particle}/`. Godot workarounds (sub-viewports, the `_base` mesh-axis mapping, flat
//! placeholders, the `0.005` lift, the node tree of the sprites) are NOT ported: geometry is built in engine space the
//! way the units build it.
//!
//! Which type takes which path (strict `setup`, mesh_particle.gd:310-578, placeholders `AvfxJson.cs:13-27`):
//!
//! | PrVT | type | ctor draws | per frame | geometry |
//! |---|---|---|---|---|
//! | 1 | Powder (Smpl, no blocker) | base, items, curves, jitter | curves, sim x2 | pool quads (camera rows) |
//! | 1 | Powder (no Smpl / blocked) | none | pure curves | one camera-facing sprite |
//! | 2 | Windmill | base, curves | curves | 4 blades (camera rows) |
//! | 3 | Line (bSCt 1) | items only | pure curves, line sim, ColB / ColE | line list |
//! | 4 | Laser (RBDT 0..2) | base, WdtR, LenR, curves | curves, Wdt / Len | 8-vertex ribbon |
//! | 5 | Model | base, UV burn, FrCR, ColB, ColE, FrRt, MNRv, curves | curves x2, FrC, ColB, ColE, FrRt, choice | embedded model |
//! | 8 / 10 | Quad / Decal | base, UV burn, curves | curves | quad (plane by RBDT) / decal box |
//! | 11 | DecalRing | base, WIDR, UV burn, curves | curves, WID | ring box |
//! | 12 | Disc | base, 9 rolls, UV burn, CEI, CEO, curves | curves, 9 curves + edge colours | grid |
//! | 13 | LightModel | base, UV burn, curves | curves | embedded model (MNO) |
//! | 6 | Polyline (`polyline`) | base, 6 x 5 colour rolls, 7 curve rolls, 5 per UvSt set | curves, PB fill, points (+ jitter) | camera-facing strip / edge ribbon |
//! | other | Parameter / Polygon / ModelSkin / Dissolve | none (no ctor in the sim) | pure curves | - |

pub mod geom;
pub mod model;
pub mod polyline;
pub mod powder;
pub mod shape;

use crate::curve::{Curve1Def, KeyCurve};
use crate::def::{raw_curve, raw_int, EffectDef, ParticleDef};
use crate::math::Vec3;
use crate::particle::ParticleKind;
use crate::runtime::Kinds;
use xivsim_xivformats::avfx::chunk::Chunk;
use xivsim_xivformats::avfx::Particle;

/// `PrVT` values (`REF/apricot_port/INDEX.md`, xivformats `enums::PARTICLE_TYPE`).
pub mod prvt {
    pub const PARAMETER: i32 = 0;
    pub const POWDER: i32 = 1;
    pub const WINDMILL: i32 = 2;
    pub const LINE: i32 = 3;
    pub const LASER: i32 = 4;
    pub const MODEL: i32 = 5;
    pub const POLYLINE: i32 = 6;
    pub const QUAD: i32 = 8;
    pub const POLYGON: i32 = 9;
    pub const DECAL: i32 = 10;
    pub const DECAL_RING: i32 = 11;
    pub const DISC: i32 = 12;
    pub const LIGHT_MODEL: i32 = 13;
    pub const MODEL_SKIN: i32 = 14;
    pub const DISSOLVE: i32 = 15;
}

/// Registers every particle type of this module (the runtime does it in [`crate::Runtime::new`]).
pub fn register_all(k: &mut Kinds) {
    use prvt::*;
    k.by_type.insert(MODEL, Box::new(model::ModelKind));
    k.by_type.insert(LIGHT_MODEL, Box::new(model::LightModelKind));
    k.by_type.insert(QUAD, Box::new(shape::QuadKind { decal: false }));
    k.by_type.insert(DECAL, Box::new(shape::QuadKind { decal: true }));
    k.by_type.insert(DECAL_RING, Box::new(shape::DecalRingKind));
    k.by_type.insert(DISC, Box::new(shape::DiscKind));
    k.by_type.insert(LASER, Box::new(shape::LaserKind));
    k.by_type.insert(WINDMILL, Box::new(shape::WindmillKind));
    k.by_type.insert(POWDER, Box::new(powder::PowderKind));
    k.by_type.insert(LINE, Box::new(powder::LineKind));
    k.by_type.insert(POLYLINE, Box::new(polyline::PolylineKind));
    for t in [PARAMETER, 7, POLYGON, MODEL_SKIN, DISSOLVE] {
        k.by_type.insert(t, Box::new(PlainKind));
    }
}

/// Exporter placeholder per type (`AvfxJson.cs:13-27` `ParticlePlaceholder`), with the Laser / Line / Polyline override
/// of mesh_particle.gd:311. The strict `setup` reads it for its hide rules.
pub fn placeholder(kind: i32) -> &'static str {
    match kind {
        3 | 4 | 6 => "laser",
        0 => "none",
        1 | 8 => "gpu_quad",
        2 => "quad",
        5 | 13 | 14 | 15 => "mesh",
        9 => "disc",
        10 => "decal_plane",
        11 | 12 => "ring",
        _ => "quad",
    }
}

/// `rec_mode(raw.<parent>.<tag>)` (engine.gd:2954): the record mode of a raw node, 0 when absent or not a curve object.
pub fn rec_mode(parent: Option<&Chunk>, tag: &str) -> i32 {
    parent.and_then(|p| raw_curve(p, tag)).map(|c| c.random & 7).unwrap_or(0)
}

/// A raw `Data` 1-axis curve with its random record (`curve1_eval(D.get(k), D.get(r))`, engine.gd:3118).
pub fn data_curve1(data: Option<&Chunk>, key: &str, rand: &str) -> Curve1Def {
    Curve1Def::new(data.and_then(|d| raw_curve(d, key)).as_ref(), data.and_then(|d| raw_curve(d, rand)).as_ref())
}

/// A raw `Data` key curve.
pub fn data_key(data: Option<&Chunk>, key: &str) -> KeyCurve {
    KeyCurve::new(data.and_then(|d| raw_curve(d, key)).as_ref())
}

/// `int(raw.<tag>)` with a default.
pub fn ri(node: Option<&Chunk>, tag: &str, dflt: i64) -> i64 {
    node.and_then(|n| raw_int(n, tag)).unwrap_or(dflt)
}

/// `_bits_f` (engine.gd:2598): the float of the exported raw int bits.
pub fn bits_f(v: i64) -> f64 {
    f64::from(f32::from_bits((v & 0xffff_ffff) as u32))
}

/// Texture layers the sim builds (`_texture_slots_legacy`, mesh_particle.gd:1040): enabled TC1..TC4 naming a texture of
/// the effect, at most 4 (SH.LAYERS). An empty list hides a quad / sprite / decal (mesh_particle.gd:576).
pub fn colour_layers(eff: &EffectDef, p: &Particle) -> usize {
    p.textures
        .iter()
        .filter(|t| matches!(t.slot.as_str(), "TC1" | "TC2" | "TC3" | "TC4"))
        .filter(|t| t.enabled && t.texture_index >= 0 && (t.texture_index as usize) < eff.file.textures.len())
        .count()
        .min(4)
}

/// `DB.mesh(desc, i) != null` (xiv_vfx_db.gd:353): a model with vertices and a whole number of triangles.
pub fn mesh_ok(eff: &EffectDef, i: i64) -> bool {
    if i < 0 || i as usize >= eff.file.models.len() {
        return false;
    }
    let m = &eff.file.models[i as usize];
    !m.vertices.is_empty() && !m.indices.is_empty() && m.indices.len().is_multiple_of(3)
}

/// The strict hide rules of `setup` that run BEFORE any ctor draw (mesh_particle.gd:336-341): a type / placeholder that
/// is not drawn, a Laser whose RBDT is not a matrix row, a mesh placeholder without its model.
pub fn hidden_before_ctor(eff: &EffectDef, p: &ParticleDef) -> bool {
    let ph = placeholder(p.kind);
    if matches!(ph, "omni" | "skip" | "none" | "ribbon") {
        return true;
    }
    if p.kind == prvt::LASER && p.src.billboard > 2 {
        return true;
    }
    if ph == "mesh" && !mesh_ok(eff, i64::from(p.src.model_index)) {
        return true;
    }
    false
}

/// The hide rule that runs AFTER the ctors (mesh_particle.gd:575-578): no colour layer on a quad / sprite / decal / mesh
/// placeholder, except the mesh types (strict `untex_mesh`). The ctor draws already happened.
///
/// NOTE: the GDScript also exempts `ph == "quad" and type == Quad`, but a Quad's placeholder is `gpu_quad`, so an
/// untextured Quad IS hidden in the sim (09 xvfx-types, item 2).
pub fn hidden_untextured(eff: &EffectDef, p: &ParticleDef) -> bool {
    let ph = placeholder(p.kind);
    let untex_mesh = ph == "mesh" || (ph == "quad" && p.kind == prvt::QUAD);
    colour_layers(eff, &p.src) == 0 && matches!(ph, "quad" | "gpu_quad" | "decal_plane" | "mesh") && !untex_mesh
}

/// Owner colour tint (engine.gd:3634 `tint_state` + :3661 `tint_mul`, unit 1403e5f40) with the sim's default host
/// blocks C = D = (1, 1, 1) (mesh_particle.gd:218 `_host`, H18). `None` = the callback does not run.
pub fn owner_tint(raw: &Chunk) -> Option<[f64; 3]> {
    let dl = ri(Some(raw), "DlAR", 0) & 0xff;
    let ev = ri(Some(raw), "EvAR", 0) & 0xff;
    let on = (dl > 0 || ev > 0) && (ri(Some(raw), "ShT", 0) & 0xff) == 0;
    if !on {
        return None;
    }
    let k = dl as f64 / 100.0;
    let kk = ev as f64 / 100.0;
    let x = 1.0f64; // host tint_c / tint_d default (1, 1, 1)
    let t = ((x - 1.0) * k + 1.0) * 1.0 + kk * 1.0;
    Some([t, t, t])
}

/// A particle type that is never drawn and draws nothing (Polyline: out of the spike set; the sim's Polyline ctor
/// `EN.polyline_new` draws from the stream, so an effect with a Polyline drifts from the sim after it: 09 xvfx-types).
pub struct HiddenKind;

#[derive(Debug)]
pub struct HiddenState;

impl ParticleKind for HiddenKind {
    fn construct(&self, _eff: &EffectDef, _def: &ParticleDef, _rng: &mut crate::rng::Rng) -> Box<dyn crate::particle::ParticleState> {
        Box::new(HiddenState)
    }
}

impl crate::particle::ParticleState for HiddenState {
    fn frame(&mut self, _def: &ParticleDef, _age: f64, _rng: &mut crate::rng::Rng) -> crate::particle::KindFrame {
        crate::particle::KindFrame { base: None, visible: false }
    }
    fn hidden_at_setup(&self) -> bool {
        true
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// Types the strict sim gives no ctor (`_bi` / `_mi` / `_pw_I` all empty): the curves are the plain `CV.eval3` /
/// `CV.eval_color` forms with no random record and no draw (mesh_particle.gd:1179-1182, :1891).
pub struct PlainKind;

#[derive(Debug)]
pub struct PlainState {
    pub hidden: bool,
}

impl ParticleKind for PlainKind {
    fn construct(&self, eff: &EffectDef, def: &ParticleDef, _rng: &mut crate::rng::Rng) -> Box<dyn crate::particle::ParticleState> {
        let hidden = hidden_before_ctor(eff, def) || hidden_untextured(eff, def);
        Box::new(PlainState { hidden })
    }
}

impl crate::particle::ParticleState for PlainState {
    fn frame(&mut self, def: &ParticleDef, age: f64, _rng: &mut crate::rng::Rng) -> crate::particle::KindFrame {
        crate::particle::KindFrame { base: Some(plain_curves(def, age)), visible: !self.hidden }
    }
    fn hidden_at_setup(&self) -> bool {
        self.hidden
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `CV.eval3(scale / rot / pos)` and `CV.eval_color(color)` (xiv_curve.gd:91, :131): the draw-free evaluation the
/// sim uses for particles without a 1:1 ctor (Line, simple Powder, other types).
pub fn plain_curves(def: &ParticleDef, t: f64) -> crate::particle::BaseFrame {
    let s = def.scale.eval_plain(t, [1.0; 3]);
    let r = def.rot.eval_plain(t, [0.0; 3]);
    let p = def.pos.eval_plain(t, [0.0; 3]);
    let f = |v: [f32; 3]| [f64::from(v[0]), f64::from(v[1]), f64::from(v[2])];
    crate::particle::BaseFrame { scale: f(s), rot: f(r), pos: f(p), col: color_plain(&def.color, t) }
}

/// `CV.eval_color` (xiv_curve.gd:131, strict: `eval1` = the engine key evaluator, RGB keys linear and clamped by
/// `_color_keys` :145). Colour components are float32 (Godot `Color`).
pub fn color_plain(c: &crate::curve::ColorDef, t: f64) -> [f64; 4] {
    if !c.present {
        return [1.0; 4];
    }
    let mut col = [1.0f32; 4];
    let rgb = &c.rgb;
    if rgb.present() {
        let n = rgb.v.len();
        let pick = |i: usize| [rgb.v[i][0] as f32, rgb.v[i][1] as f32, rgb.v[i][2] as f32];
        let first = rgb.t[0];
        let last = rgb.t[n - 1];
        let v = if t <= first || n == 1 {
            pick(0)
        } else if t >= last {
            pick(n - 1)
        } else {
            let mut out = pick(n - 1);
            for i in 0..n - 1 {
                let (t0, t1) = (rgb.t[i], rgb.t[i + 1]);
                if t >= t0 && t <= t1 {
                    let u = if t1 <= t0 { 0.0 } else { (t - t0) / (t1 - t0) } as f32;
                    let (a, b) = (pick(i), pick(i + 1));
                    out = [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u, a[2] + (b[2] - a[2]) * u];
                    break;
                }
            }
            out
        };
        col[0] = v[0];
        col[1] = v[1];
        col[2] = v[2];
    }
    let a = c.a.at(t, f64::from(col[3])) * c.scl[3].at(t, 1.0);
    let bri = c.bri.at(t, 1.0);
    [
        f64::from((f64::from(col[0]) * bri * c.scl[0].at(t, 1.0)) as f32),
        f64::from((f64::from(col[1]) * bri * c.scl[1].at(t, 1.0)) as f32),
        f64::from((f64::from(col[2]) * bri * c.scl[2].at(t, 1.0)) as f32),
        f64::from(a as f32),
    ]
}

/// The engine-space camera a renderer hands to [`crate::Runtime::draw_list_cam`]: eye position and the three axes of
/// the camera block (`Cb`, `REF/apricot_port/STRUCTS.md`: `+0x00` 3x3 orientation rows = right / up / forward, `+0x30`
/// forward, `+0x3c` eye). Engine space is left-handed: `forward` is the viewing direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub eye: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub forward: Vec3,
}

impl Camera {
    /// A camera at `eye` looking at `target` with world up (0, 1, 0): `look_at_lh` rows (forward, right = up x forward,
    /// up = forward x right).
    pub fn look_at(eye: Vec3, target: Vec3) -> Camera {
        let f = (target - eye).normalized();
        let r = cross(Vec3::UP, f).normalized();
        let u = cross(f, r);
        Camera { eye, right: r, up: u, forward: f }
    }

    /// The camera block's `+0x30..0x38` vector: the HORIZONTAL view direction `(v02, 0, v22)`, y zeroed and NOT
    /// normalised (unit renderstate/1403b7f30 set_camera: `K+0x30 = v02 ; K+0x34 = 0 ; K+0x38 = v22`). The billboard
    /// case 4 (`particle/1403e1f00`, `emitter/1403ccd80`) and the Linear binder case 2 look along it: a RBDT 4 particle
    /// stays upright (world Y) whatever the camera pitch. The full 3-D forward (`K+0x18..0x20` / `+0x60..0x68`) is
    /// [`Camera::forward`] (Laser ribbon, view depth).
    pub fn forward_flat(&self) -> Vec3 {
        Vec3::new(self.forward.x, 0.0, self.forward.z)
    }
}

/// Godot `Vector3::cross` in float32.
pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x)
}
