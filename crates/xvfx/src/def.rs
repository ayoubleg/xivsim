//! An AVFX prepared for the runtime: the typed nodes of `xivformats` plus every curve decoded once, and the few raw
//! tags the Godot sim reads from its JSON `raw` / `raw_f` dumps, read here with the same rules.
//!
//! Raw dump rules being reproduced (Waju-Sims `tools/XivExport/Vfx/AvfxJson.cs:78-120` `RawFill`): a leaf of 1 / 2 / 4
//! bytes is an integer (u8 / i16 / i32) in `raw`; a 4-byte leaf whose float reading is a NORMAL float is also written to
//! `raw_f` (so a float 0.0 or a small integer's bit pattern is ABSENT from `raw_f` and the reader's default applies).
//! Only the first chunk of a repeated tag is dumped.

use crate::curve::{ColorDef, Curve1Def, Curve3Def, KeyCurve};
use crate::draw::{texture_slots, RenderState, TextureSlot};
use std::sync::Arc;
use xivsim_xivformats::avfx::chunk::{Chunk, ChunkList};
use xivsim_xivformats::avfx::{AvfxFile, Curve, EmitItem, Emitter, Particle};

/// `raw.<tag>` of a node (AvfxJson `RawFill`): 1 byte -> u8, 2 bytes -> i16, 4 bytes -> i32; `None` when absent or of
/// another size.
pub fn raw_int(list: &(impl ChunkList + ?Sized), tag: &str) -> Option<i64> {
    let c = list.child(tag).filter(|c| c.is_leaf())?;
    let r = c.raw();
    match r.len() {
        1 => Some(i64::from(r[0])),
        2 => Some(i64::from(i16::from_le_bytes([r[0], r[1]]))),
        4 => Some(i64::from(i32::from_le_bytes([r[0], r[1], r[2], r[3]]))),
        _ => None,
    }
}

/// `raw_f.<tag>` of a node: the 4-byte leaf as f32 when it is a normal float, else `None` (AvfxJson.cs:100-104).
pub fn raw_f(list: &(impl ChunkList + ?Sized), tag: &str) -> Option<f64> {
    let c = list.child(tag).filter(|c| c.is_leaf() && c.raw().len() == 4)?;
    let r = c.raw();
    let f = f32::from_le_bytes([r[0], r[1], r[2], r[3]]);
    if f.is_normal() {
        Some(f64::from(f))
    } else {
        None
    }
}

/// A raw curve node (`raw.<tag>` is a curve object only when the node holds `Keys`, AvfxJson.cs:110).
pub fn raw_curve(list: &(impl ChunkList + ?Sized), tag: &str) -> Option<Curve> {
    let c = list.child(tag)?;
    if c.is_leaf() || c.child("Keys").is_none() {
        return None;
    }
    Some(Curve::from_node(c))
}

/// Record modes of the 5 colour rolls (RanR, RanG, RanB, RanA, RBri) as the sim reads them: from the RAW dump of the
/// `Col` group (`col_raw = raw.Col`, engine.gd:3252-3254 / 4299-4301), where a random node is a curve object only when
/// it holds `Keys` (AvfxJson.cs:110). A node without keys is a plain object there, so its mode reads 0 (one draw),
/// whatever its `RanT`; the typed curve would give `RanT`.
pub fn raw_color_modes(node: &Chunk, tag: &str) -> [i32; 5] {
    let col = node.child(tag).filter(|c| !c.is_leaf());
    let m = |t: &str| col.and_then(|c| raw_curve(c, t)).map(|c| c.random & 7).unwrap_or(0);
    [m("RanR"), m("RanG"), m("RanB"), m("RanA"), m("RBri")]
}

/// Life record of a node (`raw_f.Life` = {Val, ValR, Type}, engine.gd:4274 `child_life` reads it as floats).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LifeRec {
    pub val: f64,
    pub val_r: f64,
    /// The `Life/Type` int of the file (the random draw type of the life range). The Godot sim's 0 for every file
    /// (`int(raw_f.Life.Type)`, a denormal) is no longer reproduced (docs/tech/vfx-in-fight.md section 9).
    pub kind: i64,
}

impl LifeRec {
    fn read(node: &Chunk) -> LifeRec {
        let Some(l) = node.child("Life").filter(|l| !l.is_leaf()) else { return LifeRec::default() };
        LifeRec {
            val: raw_f(l, "Val").unwrap_or(0.0),
            val_r: raw_f(l, "ValR").unwrap_or(0.0),
            // the file's Type int (the engine reads the record's draw type, spawn/D3 `child_life`); the Godot sim read
            // it from the float dump, where a small int is a denormal and became 0 for every file (xvfx note 3)
            kind: raw_int(l, "Type").unwrap_or(0),
        }
    }
}

/// One emitter item (the unit's item record, emitter.gd:781 `_d1_item`) with the raw item tags the spawn reads.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemDef {
    /// true = ItEm (child emitter), false = ItPr (particle).
    pub is_emitter: bool,
    pub active: bool,
    /// `TgtB`: particle or emitter index.
    pub target: i64,
    /// `CrTm` = "kind": 0 periodic, 1 at start, 2 at stop.
    pub kind: i64,
    /// `CrCn`.
    pub cnt: i64,
    /// `CrPr` percent.
    pub pr: i64,
    /// `GenD`.
    pub gend: i64,
    /// `PICd` (raw, before the engine remap).
    pub pic: i32,
    /// `BIAX/Y/Z`.
    pub bia: [f32; 3],
    pub inf_pos: bool,
    pub inf_rot: bool,
    pub inf_scale: bool,
    /// Raw item tags (0 when absent): `bGD`, `PrLk` (-1 when absent), `IPbV`, `IPbL`, `bOvr`, `OvrV`, `OvrR`.
    pub bgd: i64,
    pub link: i64,
    pub ipbv: i64,
    pub ipbl: i64,
    pub bovr: i64,
    pub ovrv: i64,
    pub ovrr: i64,
}

impl ItemDef {
    fn new(it: &EmitItem, is_emitter: bool) -> ItemDef {
        let r = &it.raw;
        ItemDef {
            is_emitter,
            active: it.enabled,
            target: i64::from(it.target),
            kind: i64::from(it.create_time),
            cnt: i64::from(it.create_count),
            pr: i64::from(it.create_prob),
            gend: i64::from(it.gen_delay),
            pic: it.influence_mode,
            bia: it.base_angle,
            inf_pos: it.influence_position,
            inf_rot: it.influence_rotation,
            inf_scale: it.influence_scale,
            bgd: raw_int(r, "bGD").unwrap_or(0),
            link: raw_int(r, "PrLk").unwrap_or(-1),
            ipbv: raw_int(r, "IPbV").unwrap_or(0),
            ipbl: raw_int(r, "IPbL").unwrap_or(0),
            bovr: raw_int(r, "bOvr").unwrap_or(0),
            ovrv: raw_int(r, "OvrV").unwrap_or(0),
            ovrr: raw_int(r, "OvrR").unwrap_or(0),
        }
    }
}

/// Emitter shape data (D2): `raw.Data` of the emitter, curves by tag and the ints the generators read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShapeDef {
    /// `EVT` 1..5 (Cone, ConeModel, SphereModel, CylinderModel, Model); 0 = Point (no shape).
    pub cls: i64,
    /// `Data/ROT` when present, else the emitter's ROT (engine.gd:4356).
    pub order: i64,
    pub gemt: i64,
    pub divx: i64,
    pub divy: i64,
    pub mdno: i64,
    pub an: [KeyCurve; 3],
    pub ijs: KeyCurve,
    pub ija: KeyCurve,
    pub ins: KeyCurve,
    pub ous: KeyCurve,
    pub rad: KeyCurve,
    pub rads: KeyCurve,
    pub len: KeyCurve,
}

/// An emitter prepared for the runtime.
#[derive(Clone, Debug)]
pub struct EmitterDef {
    pub index: usize,
    /// `EVT`.
    pub kind: i64,
    /// `RBDT` (emitter billboard, `em.billboard`).
    pub billboard: i64,
    pub coord_order: i64,
    pub rot_order: i64,
    pub loop_start: f64,
    pub loop_end: f64,
    /// `Life/Val` in frames, -1 when absent (`em.life`).
    pub life: f64,
    pub life_rec: LifeRec,
    /// `ClCn` from the emitter's own tags (`raw.ClCn`, emitter.gd:911).
    pub child_limit: i64,
    pub scale: Curve3Def,
    pub rot: Curve3Def,
    pub pos: Curve3Def,
    pub color: ColorDef,
    /// Modes of the 5 colour ctor rolls, read from the raw `Col` dump ([`raw_color_modes`], engine.gd:4299-4301).
    pub color_modes: [i32; 5],
    /// Gravity, air resistance, velocity rotation and injection angles, in ctor order.
    pub motion_modes: [i32; 8],
    /// CrC / CrCR and CrI / CrIR (ED+0x50 and ED+0x68).
    pub crc: Curve1Def,
    pub cri: Curve1Def,
    /// Particle items first, then child emitter items (the unit's item array, emitter.gd:841-852).
    pub items: Vec<ItemDef>,
    pub n_pr: usize,
    pub shape: ShapeDef,
}

impl EmitterDef {
    fn new(e: &Emitter) -> EmitterDef {
        let raw = &e.raw;
        let data = raw.child("Data");
        let dc = |t: &str| KeyCurve::new(data.and_then(|d| raw_curve(d, t)).as_ref());
        let di = |t: &str| data.and_then(|d| raw_int(d, t));
        let kind = raw_int(raw, "EVT").unwrap_or(0);
        let mut items: Vec<ItemDef> = e.particles.iter().map(|i| ItemDef::new(i, false)).collect();
        let n_pr = items.len();
        items.extend(e.emitters.iter().map(|i| ItemDef::new(i, true)));
        let rot_order = i64::from(e.rot_order);
        EmitterDef {
            index: e.index,
            kind,
            billboard: i64::from(e.rot_base),
            coord_order: i64::from(e.coord_order),
            rot_order,
            loop_start: f64::from(e.loop_start),
            loop_end: f64::from(e.loop_end),
            life: f64::from(e.life),
            life_rec: LifeRec::read(raw),
            child_limit: raw_int(raw, "ClCn").unwrap_or(0),
            scale: Curve3Def::new(e.scale.as_ref()),
            rot: Curve3Def::new(e.rotation.as_ref()),
            pos: Curve3Def::new(e.position.as_ref()),
            color: ColorDef::new(e.color.as_ref()),
            color_modes: raw_color_modes(raw, "Col"),
            motion_modes: ["GraR", "ARsR", "VRXR", "VRYR", "VRZR", "IAXR", "IAYR", "IAZR"]
                .map(|tag| raw_curve(raw, tag).map_or(0, |c| c.random & 7)),
            crc: Curve1Def::new(raw_curve(raw, "CrC").as_ref(), raw_curve(raw, "CrCR").as_ref()),
            cri: Curve1Def::new(raw_curve(raw, "CrI").as_ref(), raw_curve(raw, "CrIR").as_ref()),
            items,
            n_pr,
            shape: ShapeDef {
                cls: if (1..=5).contains(&kind) { kind } else { 0 },
                order: di("ROT").unwrap_or(raw_int(raw, "ROT").unwrap_or(2)),
                gemt: di("GeMT").unwrap_or(0),
                divx: di("DivX").unwrap_or(0),
                divy: di("DivY").unwrap_or(0),
                mdno: di("MdNo").unwrap_or(-1),
                an: [dc("AnX"), dc("AnY"), dc("AnZ")],
                ijs: dc("IjS"),
                ija: dc("IjA"),
                ins: dc("InS"),
                ous: dc("OuS"),
                rad: dc("Rad"),
                rads: dc("Rads"),
                len: dc("Len"),
            },
        }
    }
}

/// Particle simulation and draw data prepared from the AVFX.
#[derive(Clone, Debug)]
pub struct ParticleDef {
    pub index: usize,
    /// `PrVT`.
    pub kind: i32,
    /// `Life/Val` frames, -1 = infinite (`p.life`).
    pub life: f64,
    pub life_rec: LifeRec,
    pub loop_start: f64,
    pub loop_end: f64,
    pub rot_order: i64,
    pub coord_order: i64,
    pub scale: Curve3Def,
    pub rot: Curve3Def,
    pub pos: Curve3Def,
    pub color: ColorDef,
    /// Record modes of the 17 base rolls in draw order (`_ptcl_modes`, engine.gd:3247): TC1.TxNR, TP.POfR, ARsR
    /// (-1 = no draw: neither ARs nor ARsR present), Col RanR..RanA, RBri, then rx ry rz of scale, rot, pos.
    pub base_modes: [i32; 17],
    /// `ARs` with `ARsR` (air resistance, engine.gd:3430 `ptcl_air`).
    pub air: Curve1Def,
    /// UV sets (`UvSt`): scale, scroll, rotation curves.
    pub uv_sets: Vec<UvSetDef>,
    /// `TD/DPow` of an enabled TD slot (`TD/bEna` != 0): the distortion strength curve (unit
    /// constbuf/td_distortion_and_default_textures section 1). `None` = no distortion.
    pub dpow: Option<KeyCurve>,
    /// TP/POff and its random amplitude TP/POfR.
    pub palette_offset: Curve1Def,
    /// `TD/bT1..bT4` as bits 0..3: the UV sets whose colour textures the distortion shifts (shader key
    /// TextureDistortion_UvSet0..3, unit constbuf/1403a96d0 row 40..43 and TD parse line 73; decalring
    /// apricot_decal_ring_ps_variants section 7.2 "the offset is added to the UV of every UV SET whose bit is enabled").
    pub td_uv_sets: u8,
    pub textures: Arc<[TextureSlot]>,
    /// AVFX Data.DDTT (terrain type) for Decal and DecalRing.
    pub decal_terrain: i64,
    pub render_state: RenderState,
    pub src: Particle,
}

/// One `UvSt` block decoded.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UvSetDef {
    pub scale: Curve3Def,
    pub scroll: Curve3Def,
    pub rot: KeyCurve,
}

impl ParticleDef {
    fn new(file: &AvfxFile, p: &Particle, soft_range: f32) -> ParticleDef {
        let raw = &p.raw;
        let sub_mode = |slot: &str, tag: &str| -> i32 {
            raw.child(slot).and_then(|s| raw_curve(s, tag)).map(|c| c.random & 7).unwrap_or(0)
        };
        let ars = raw_curve(raw, "ARs");
        let arsr = raw_curve(raw, "ARsR");
        let present = |c: &Option<Curve>| c.as_ref().map(|c| !c.keys.is_empty()).unwrap_or(false);
        let ars_mode = if present(&ars) || present(&arsr) { arsr.as_ref().map(|c| c.random & 7).unwrap_or(0) } else { -1 };
        let scale = Curve3Def::new(p.scale.as_ref());
        let rot = Curve3Def::new(p.rotation.as_ref());
        let pos = Curve3Def::new(p.position.as_ref());
        // `I["col_raw"] = raw.Col`: the colour group read from the raw dump (same node as `p.color`).
        let color = ColorDef::new(p.color.as_ref());
        let mut m = [0i32; 17];
        m[0] = sub_mode("TC1", "TxNR");
        m[1] = sub_mode("TP", "POfR");
        m[2] = ars_mode;
        m[3..8].copy_from_slice(&raw_color_modes(raw, "Col"));
        m[8..11].copy_from_slice(&scale.rand_modes());
        m[11..14].copy_from_slice(&rot.rand_modes());
        m[14..17].copy_from_slice(&pos.rand_modes());
        ParticleDef {
            index: p.index,
            kind: p.kind,
            life: f64::from(p.life),
            life_rec: LifeRec::read(raw),
            loop_start: f64::from(p.loop_start),
            loop_end: f64::from(p.loop_end),
            rot_order: i64::from(p.rot_order),
            coord_order: i64::from(p.coord_order),
            scale,
            rot,
            pos,
            color,
            base_modes: m,
            air: Curve1Def::new(ars.as_ref(), arsr.as_ref()),
            uv_sets: p
                .uv_sets
                .iter()
                .map(|u| UvSetDef {
                    scale: Curve3Def::new(u.scale.as_ref()),
                    scroll: Curve3Def::new(u.scroll.as_ref()),
                    rot: KeyCurve::new(u.rot.as_ref()),
                })
                .collect(),
            // engine.gd:1902-1904 / mesh_particle.gd:654-671: the raw `TD` record with `bEna` and a `DPow` curve
            dpow: raw
                .child("TD")
                .filter(|td| raw_int(*td, "bEna").unwrap_or(0) != 0)
                .and_then(|td| raw_curve(td, "DPow"))
                .map(|c| KeyCurve::new(Some(&c))),
            palette_offset: raw.child("TP").filter(|tp| raw_int(*tp, "bEna").unwrap_or(0) != 0).map_or_else(
                Curve1Def::default,
                |tp| Curve1Def::new(raw_curve(tp, "POff").as_ref(), raw_curve(tp, "POfR").as_ref()),
            ),
            td_uv_sets: raw.child("TD").map_or(0, |td| {
                (0..4).filter(|k| raw_int(td, &format!("bT{}", k + 1)).unwrap_or(0) != 0).fold(0u8, |m, k| m | (1 << k))
            }),
            textures: texture_slots(file, p),
            decal_terrain: raw.child("Data").and_then(|d| raw_int(d, "DDTT")).unwrap_or(0),
            render_state: RenderState::of(file, p, soft_range),
            src: p.clone(),
        }
    }
}

/// A binder prepared for the runtime.
#[derive(Clone, Debug)]
pub struct BinderDef {
    pub index: usize,
    /// `BnVr`: 0 Point, 1 Linear, 2 Spline, 3 Camera, 4 LinearAdjust (xivformats `enums::BINDER_TYPE`).
    pub kind: i32,
    /// `PrpS/BPT`: 0 Caster, 1 Target (`bind_point_name`).
    pub bind_point: i32,
    /// `PrpS/BPTP` (`target_point`).
    pub target_point: i32,
    pub bind_id: i32,
    pub b_fto: bool,
    pub b_tsc: bool,
    pub b_vsc: bool,
    pub b_vsd: bool,
    pub b_vsb: f32,
    pub rot_type: i32,
    /// `PrpS/Pos` as a 3-axis group (instance.gd:205 `pos_curve`).
    pub pos_s: Curve3Def,
    /// `PrpS/CoUF` (-1 = always update).
    pub couf_s: f64,
    /// Goal properties of a Linear / LinearAdjust binder (unit binder/1403c2d40, xiv_vfx_instance.gd:819
    /// `_follow_linear_eng`): `PrpG/Pos`, `PrpG/CoUF`, `PrpG/BPTP`, `PrpG/BPID`.
    pub pos_g: Curve3Def,
    pub couf_g: f64,
    pub goal_point: i32,
    pub goal_id: i32,
    /// `bStG` (B[0x28] & 1): the linear frame looks from start to goal (engine.gd:3897 `linear_matrix`).
    pub b_stg: bool,
    /// `Data/COF`: the linear interpolation factor curve (roll 0, xiv_vfx_instance.gd:852).
    pub cof: crate::curve::Curve1Def,
    pub src: xivsim_xivformats::avfx::Binder,
}

/// A binder property block's `Pos` group (`PrpS/Pos`, `PrpG/Pos`) as a 3-axis curve (instance.gd:205 `pos_curve`).
fn prop_pos(prop: Option<&xivsim_xivformats::avfx::chunk::Chunk>) -> Option<xivsim_xivformats::avfx::Curve3> {
    prop.and_then(|p| p.child("Pos")).map(|pos| xivsim_xivformats::avfx::Curve3 {
        tag: "Pos".into(),
        axis_connect: raw_int(pos, "ACT").unwrap_or(0) as i32,
        axis_connect_random: raw_int(pos, "ACTR").unwrap_or(0) as i32,
        x: raw_curve(pos, "X"),
        y: raw_curve(pos, "Y"),
        z: raw_curve(pos, "Z"),
        rx: raw_curve(pos, "XR"),
        ry: raw_curve(pos, "YR"),
        rz: raw_curve(pos, "ZR"),
    })
}

impl BinderDef {
    fn new(b: &xivsim_xivformats::avfx::Binder) -> BinderDef {
        let prps = b.raw.child("PrpS");
        let prpg = b.raw.child("PrpG");
        let pos = prop_pos(prps);
        let data = b.raw.child("Data");
        BinderDef {
            pos_g: Curve3Def::new(prop_pos(prpg).as_ref()),
            couf_g: prpg.and_then(|p| raw_int(p, "CoUF")).map(|v| v as f64).unwrap_or(-1.0),
            goal_point: prpg.and_then(|p| raw_int(p, "BPTP")).unwrap_or(0) as i32,
            goal_id: prpg.and_then(|p| raw_int(p, "BPID")).unwrap_or(0) as i32,
            b_stg: raw_int(&b.raw, "bStG").unwrap_or(0) != 0 || b.b_stg,
            cof: crate::curve::Curve1Def::new(data.and_then(|d| raw_curve(d, "COF")).as_ref(), None),
            index: b.index,
            kind: b.kind,
            bind_point: b.bind_point,
            target_point: b.bind_target_point,
            bind_id: b.bind_id,
            b_fto: b.b_fto,
            b_tsc: b.b_tsc,
            b_vsc: b.b_vsc,
            b_vsd: b.b_vsd,
            b_vsb: b.b_vsb,
            rot_type: b.rot_type,
            pos_s: Curve3Def::new(pos.as_ref()),
            couf_s: prps.and_then(|p| raw_int(p, "CoUF")).map(|v| v as f64).unwrap_or(-1.0),
            src: b.clone(),
        }
    }

    /// `bind_point_name == "Target"`.
    pub fn is_target(&self) -> bool {
        self.bind_point == 1
    }
    /// `type_name == "Point"`.
    pub fn is_point(&self) -> bool {
        binder_kind_name(self.kind) == "Point"
    }
}

/// Binder type names as the exporter writes them (`AvfxEnums.BinderType`), read from xivformats' enum table so the two
/// never disagree.
pub fn binder_kind_name(kind: i32) -> String {
    xivsim_xivformats::avfx::enums::name(xivsim_xivformats::avfx::enums::BINDER_TYPE, kind)
}

/// A whole effect prepared once and shared by every playing instance.
#[derive(Clone, Debug)]
pub struct EffectDef {
    pub file: AvfxFile,
    pub emitters: Vec<EmitterDef>,
    pub particles: Vec<ParticleDef>,
    /// An ordinary decal may need to distinguish level pixels from models.
    pub needs_level_depth: bool,
    pub binders: Vec<BinderDef>,
    pub(crate) owner_lights: crate::owner_light::OwnerLights,
    /// Header root transform (`header_f` RvSx/y/z default 1, RvPx/y/z default 0: instance.gd:79, engine.gd:1130).
    pub rvs: [f64; 3],
    pub rvp: [f64; 3],
    pub rvr: [f64; 3],
}

impl EffectDef {
    pub fn new(file: AvfxFile) -> Arc<EffectDef> {
        let root = file.root();
        let hf = |t: &str, d: f64| raw_f(root, t).unwrap_or(d);
        let emitters = file.emitters.iter().map(EmitterDef::new).collect();
        let soft_range = hf("SPFR", 0.0) as f32;
        let particles: Vec<_> = file.particles.iter().map(|p| ParticleDef::new(&file, p, soft_range)).collect();
        let binders = file.binders.iter().map(BinderDef::new).collect();
        let owner_lights = crate::owner_light::OwnerLights::new(&file);
        Arc::new(EffectDef {
            rvs: [hf("RvSx", 1.0), hf("RvSy", 1.0), hf("RvSz", 1.0)],
            rvp: [hf("RvPx", 0.0), hf("RvPy", 0.0), hf("RvPz", 0.0)],
            rvr: [hf("RvRx", 0.0), hf("RvRy", 0.0), hf("RvRz", 0.0)],
            emitters,
            needs_level_depth: particles.iter().any(|p| {
                use crate::kinds::prvt;
                matches!(p.kind, prvt::DECAL | prvt::DECAL_RING) && matches!(p.decal_terrain, 0..=2)
            }),
            particles,
            binders,
            owner_lights,
            file,
        })
    }

    /// Inputs this runtime cannot honour yet, by name (empty = fully supported by the core).
    pub fn blockers(&self) -> Vec<String> {
        let b = Vec::new();
        b
    }

    /// The binder of a timeline item: its own `BdNo`, else its timeline's `BnNo` (instance.gd:680 `normalize_binders`).
    pub fn item_binder(&self, timeline: usize, item: usize) -> Option<&BinderDef> {
        let tl = self.file.timelines.get(timeline)?;
        let it = tl.items.get(item)?;
        let b = if it.binder >= 0 { it.binder } else { tl.binder_index };
        if b >= 0 {
            self.binders.get(b as usize)
        } else {
            None
        }
    }
}
