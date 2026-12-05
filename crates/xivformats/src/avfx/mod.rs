//! AVFX: the game's visual effect description ("Apricot" engine input).
//!
//! Two layers:
//! - [`chunk`]: the generic tree of 4-character-tag chunks. Complete and lossless (every tag of every file, known or
//!   not, with its raw bytes and padding; [`chunk::AvfxTree::to_bytes`] gives the file back).
//! - [`AvfxFile`]: the typed view used by the runtime, a port of `Waju-Sims/tools/XivExport/Vfx/Avfx/AvfxModel.cs`
//!   (field tags and layouts from VFXEditor, MIT, 0ceal0t, `Formats/AvfxFormat`: `AvfxMain.cs`,
//!   `Particle/AvfxParticle.cs`, `Particle/UvSet`, `Emitter/AvfxEmitter.cs`, `AvfxEmitterItem.cs`,
//!   `Timeline/Items/AvfxTimelineItem.cs`, `Scheduler/AvfxSchedulerItem.cs`, `Binder/AvfxBinder.cs`,
//!   `Effector/AvfxEffector.cs`, `Texture/AvfxTexture.cs`, `Model/*`).
//!
//! Every typed node keeps its source chunk in `raw`, so a field the typed view does not name yet is one
//! `node.raw.int("Tag")` away, and adding a typed field is a one-line change in the `read_*` function of its node.
//! Defaults for absent tags are the C# ones (cited per field).

pub mod chunk;
pub mod curve;
pub mod enums;
pub mod mesh;

use crate::bytes::{f32_at, i32_at};
use crate::Result;
use chunk::{ascii_trim_nul, AvfxTree, Chunk, ChunkList};
pub use curve::{Curve, Curve3, CurveColor, Key};
pub use mesh::{EmitVertex, Model, ModelVertex};
use std::collections::BTreeMap;

/// AVFX life, curve key times and timeline frames are in frames at this rate (AvfxJson.cs:9-10 "unverified").
pub const AVFX_FPS: u32 = 30;

/// Texture slot of a particle (`TC1`..`TC4`, `TN`, `TR`, `TD`, `TP`). AvfxModel.cs `AvfxTexSlot`.
#[derive(Clone, Debug, PartialEq)]
pub struct TexSlot {
    pub slot: String,
    /// `bEna` (false when absent).
    pub enabled: bool,
    /// `TxNo` when >= 0, else the first `TLst` byte; -1 = none. Index into [`AvfxFile::textures`].
    pub texture_index: i32,
    /// Raw `TxNo` (-1 when absent).
    pub txno: i32,
    /// First `TLst` byte (-1 when absent).
    pub mask: i32,
    /// `UvSN`: index into the particle's UV sets.
    pub uv_set: i32,
    /// `bC2A`: this layer's alpha comes from its colour brightness.
    pub color_to_alpha: bool,
    /// `TCCT`.
    pub calc_color: i32,
    /// `TCAT`.
    pub calc_alpha: i32,
    /// `TBUT`: 0 wrap, 1 mirror, 2 clamp, 3 border (AvfxModel.cs:19; see the brief §5 for the game meaning).
    pub border_u: i32,
    /// `TBVT`.
    pub border_v: i32,
    pub raw: Chunk,
}

/// One `UvSt` block: scroll / scale / rotation animation of a UV set.
#[derive(Clone, Debug, PartialEq)]
pub struct UvSet {
    pub scale: Option<Curve3>,
    pub scroll: Option<Curve3>,
    pub rot: Option<Curve>,
    pub raw: Chunk,
}

/// Particle (`Ptcl`).
#[derive(Clone, Debug, PartialEq)]
pub struct Particle {
    pub index: usize,
    /// `PrVT`: [`enums::PARTICLE_TYPE`].
    pub kind: i32,
    /// `DwPr`.
    pub draw_priority: i32,
    /// `DpOf` (float).
    pub depth_offset: f32,
    /// `DsDt`.
    pub depth_test: i32,
    /// `DsDw`.
    pub depth_write: i32,
    /// `DsSp`.
    pub depth_sort: i32,
    /// `bATM` != 0 ("Apply Tone Map", `REF/apricot_fields.md`; the exposure compensation of the brief §5). False when
    /// absent. Read as the Godot sim reads it: the raw-dump integer != 0 (`xiv_vfx_mesh_particle.gd:697`).
    pub apply_tone_map: bool,
    /// `RMT`: [`enums::DRAW_MODE`].
    pub draw_mode: i32,
    /// `RBDT`: [`enums::ROTATION_DIRECTION_BASE`].
    pub billboard: i32,
    /// `RoOT`.
    pub rot_order: i32,
    /// `CCOT`.
    pub coord_order: i32,
    /// `CulT`.
    pub culling: i32,
    pub loop_start: i32,
    pub loop_end: i32,
    /// `Life/Val` in frames, -1 when absent.
    pub life: f32,
    /// `ARs`.
    pub air: Option<Curve>,
    pub scale: Option<Curve3>,
    pub rotation: Option<Curve3>,
    pub position: Option<Curve3>,
    pub color: Option<CurveColor>,
    /// Disc `Data/CEI`, `Data/CEO`: inner / outer edge colours.
    pub disc_edge_in: Option<CurveColor>,
    pub disc_edge_out: Option<CurveColor>,
    /// Model `Data/ColB`, `Data/ColE`: the two fresnel colours.
    pub fres_color_b: Option<CurveColor>,
    pub fres_color_e: Option<CurveColor>,
    pub uv_sets: Vec<UvSet>,
    /// `bSCt` != 0.
    pub simple_enable: bool,
    /// `Smpl/Cols`: 4 x RGBA bytes (zeros when absent or short).
    pub simple_cols: [u8; 16],
    /// `Smpl/Frms`: 4 frames (i16).
    pub simple_frames: [i16; 4],
    /// Present texture slots, in the order TC1, TC2, TC3, TC4, TN, TR, TD, TP.
    pub textures: Vec<TexSlot>,
    /// First byte of `Data/MdNo` (Model, ModelSkin) or `Data/MNO` (LightModel), unsigned; -1 when absent.
    pub model_index: i32,
    /// Every byte of `Data/MdNo` / `Data/MNO` as signed (AvfxJson.cs:93-99: an AvfxIntList, one signed byte per model).
    pub model_list: Vec<i8>,
    /// Curve nodes of `Data` (a node holding `Keys`), by tag.
    pub data_curves: BTreeMap<String, Curve>,
    /// 4-byte leaves of `Data` as f32 / as i32.
    pub data: BTreeMap<String, f32>,
    pub data_int: BTreeMap<String, i32>,
    /// 4-byte leaves of `Smpl` as f32 (finite values only, AvfxModel.cs:340) / as i32.
    pub smpl: BTreeMap<String, f32>,
    pub smpl_int: BTreeMap<String, i32>,
    pub raw: Chunk,
}

/// Emitter child item (`ItPr` = particle to create, `ItEm` = child emitter to create).
#[derive(Clone, Debug, PartialEq)]
pub struct EmitItem {
    pub enabled: bool,
    /// `TgtB`: index into particles (ItPr) or emitters (ItEm); -1 when absent.
    pub target: i32,
    /// `LoDr`.
    pub local_dir: i32,
    /// `CrTm` (frames).
    pub create_time: i32,
    /// `PICd`, default 1: ParentInfluenceCoordOptions.
    pub influence_mode: i32,
    /// `GenD` (frames).
    pub gen_delay: i32,
    /// `CrCn`, default 1.
    pub create_count: i32,
    /// `CrPr` (percent), default 100.
    pub create_prob: i32,
    /// `ICbS`, `ICbR`, `ICbP` (default true).
    pub influence_scale: bool,
    pub influence_rotation: bool,
    pub influence_position: bool,
    /// `BIAX`, `BIAY`, `BIAZ` (radians).
    pub base_angle: [f32; 3],
    /// The item's chunks (cut out of the flat `ItPr` / `ItEm` list).
    pub raw: Vec<Chunk>,
}

/// Emitter (`Emit`).
#[derive(Clone, Debug, PartialEq)]
pub struct Emitter {
    pub index: usize,
    /// `EVT`: [`enums::EMITTER_TYPE`].
    pub kind: i32,
    /// `RBDT`.
    pub rot_base: i32,
    /// `CCOT`.
    pub coord_order: i32,
    /// `ROT`.
    pub rot_order: i32,
    pub loop_start: i32,
    pub loop_end: i32,
    /// `ClCn`.
    pub child_limit: i32,
    /// `EfNo`, -1 when absent.
    pub effector_index: i32,
    /// `Life/Val`, -1 when absent.
    pub life: f32,
    pub create_count: Option<Curve>,
    pub create_interval: Option<Curve>,
    pub gravity: Option<Curve>,
    pub air_resistance: Option<Curve>,
    pub position: Option<Curve3>,
    pub rotation: Option<Curve3>,
    pub scale: Option<Curve3>,
    pub color: Option<CurveColor>,
    /// `VRX`, `VRXR`, `VRY`, `VRYR`, `VRZ`, `VRZR`: velocity rotation curves (AvfxJson.cs `VelRot`).
    pub vel_rot: BTreeMap<String, Curve>,
    /// 4-byte leaves of `Data` as f32 / i32, and its curve nodes.
    pub data: BTreeMap<String, f32>,
    pub data_int: BTreeMap<String, i32>,
    pub data_curves: BTreeMap<String, Curve>,
    /// `ItPr` items (last `ItPr` chunk).
    pub particles: Vec<EmitItem>,
    /// `ItEm` items after the placeholders (last `ItEm` chunk).
    pub emitters: Vec<EmitItem>,
    pub raw: Chunk,
}

/// Timeline item.
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineItem {
    pub enabled: bool,
    /// `StTm`, `EdTm` (frames).
    pub start: i32,
    pub end: i32,
    /// `BdNo`, `EfNo`, `EmNo`, `ClNo`: -1 when absent.
    pub binder: i32,
    pub effector: i32,
    pub emitter: i32,
    /// `Plfm`.
    pub platform: i32,
    pub clip: i32,
    pub raw: Vec<Chunk>,
}

/// A `Clip` node of a timeline (AvfxJson.cs `ClipsOf`, unit time/1403be1e0: 0xa4 bytes, dword 0 = tag stored
/// byte-reversed, then dwords +4 +8 +0xc +0x10 and floats +0x14 +0x18 +0x1c).
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    /// The 4 tag characters (bytes 3, 2, 1, 0), empty when the clip is shorter than 4 bytes.
    pub tag: String,
    /// The 7 dwords at +4..+0x20 as i32 (fewer when the clip is shorter).
    pub ints: Vec<i32>,
    pub raw: Chunk,
}

impl Clip {
    /// The same dwords as f32.
    pub fn floats(&self) -> Vec<f32> {
        self.ints.iter().map(|i| f32::from_bits(*i as u32)).collect()
    }
}

/// Timeline (`TmLn`).
#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    pub index: usize,
    pub loop_start: i32,
    pub loop_end: i32,
    /// `BnNo`, -1 when absent.
    pub binder_index: i32,
    pub items: Vec<TimelineItem>,
    pub clips: Vec<Clip>,
    pub raw: Chunk,
}

/// Scheduler item or trigger: (`bEna`, `StTm`, `TlNo`).
#[derive(Clone, Debug, PartialEq)]
pub struct SchedulerItem {
    pub enabled: bool,
    pub start: i32,
    /// -1 when absent.
    pub timeline: i32,
}

/// Scheduler (`Schd`).
#[derive(Clone, Debug, PartialEq)]
pub struct Scheduler {
    pub items: Vec<SchedulerItem>,
    /// The last 12 triples of the last `Trgr` chunk (VFXEditor keeps 12).
    pub triggers: Vec<SchedulerItem>,
    pub raw: Chunk,
}

/// Binder (`Bind`).
#[derive(Clone, Debug, PartialEq)]
pub struct Binder {
    pub index: usize,
    /// `BnVr`: [`enums::BINDER_TYPE`].
    pub kind: i32,
    /// `Life` (frames), -1 when absent.
    pub life: i32,
    /// `RoTp`.
    pub rot_type: i32,
    /// `PrpS/BPT` (0 Caster, 1 Target), `PrpS/BPTP`, `PrpS/BPID`, `PrpS/GenD`.
    pub bind_point: i32,
    pub bind_target_point: i32,
    pub bind_id: i32,
    pub gen_delay: i32,
    pub b_fto: bool,
    pub b_tsc: bool,
    pub b_vsc: bool,
    pub b_vsd: bool,
    pub b_vsi: bool,
    pub b_tsd: bool,
    pub b_tsi: bool,
    pub b_stg: bool,
    pub b_dse: bool,
    pub b_ats: bool,
    /// `bVSb`, default 1.
    pub b_vsb: f32,
    /// 4-byte leaves of `Data` as f32.
    pub data: BTreeMap<String, f32>,
    pub raw: Chunk,
}

/// Effector (`Efct`).
#[derive(Clone, Debug, PartialEq)]
pub struct Effector {
    pub index: usize,
    /// `EfVT`: [`enums::EFFECTOR_TYPE`].
    pub kind: i32,
    pub rot_order: i32,
    pub coord_order: i32,
    pub loop_start: i32,
    pub loop_end: i32,
    pub color: Option<CurveColor>,
    pub data: BTreeMap<String, f32>,
    pub raw: Chunk,
}

/// File-level fields with a known meaning (the rest: `AvfxFile::root().int("Tag")`).
#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    /// `Ver`.
    pub version: i32,
    /// `DwLy`: draw layer 0..9 (`REF/apricot_port/constbuf/post_chain_order_and_effect_brightness.md:34`; header word
    /// bits 10-14, `REF/apricot_engine.md:183`). 0 when absent.
    pub draw_layer: i32,
    /// `DwOT`: draw order type (`REF/apricot_engine.md:183`). 0 when absent.
    pub draw_order_type: i32,
    /// `ZBMs`, `ZBMd` (float): depth bias max scale / max distance (`REF/apricot_engine.md:183`). 0 when absent.
    pub zbias_max_scale: f32,
    pub zbias_max_distance: f32,
}

/// A whole `.avfx`, read into typed lists. Each list keeps the file's order, which is the index other nodes use.
#[derive(Clone, Debug)]
pub struct AvfxFile {
    pub tree: AvfxTree,
    pub header: Header,
    /// Game paths (`vfx/.../*.atex`), in `Tex` order.
    pub textures: Vec<String>,
    pub models: Vec<Model>,
    pub schedulers: Vec<Scheduler>,
    pub timelines: Vec<Timeline>,
    pub emitters: Vec<Emitter>,
    pub particles: Vec<Particle>,
    pub effectors: Vec<Effector>,
    pub binders: Vec<Binder>,
}

impl AvfxFile {
    /// Parses a `.avfx` file.
    pub fn parse(bytes: &[u8]) -> Result<AvfxFile> {
        let tree = Chunk::parse_file(bytes)?;
        let root = &tree.root;
        let header = Header {
            version: root.int("Ver").unwrap_or(0),
            draw_layer: root.int("DwLy").unwrap_or(0),
            draw_order_type: root.int("DwOT").unwrap_or(0),
            zbias_max_scale: root.float("ZBMs").unwrap_or(0.0),
            zbias_max_distance: root.float("ZBMd").unwrap_or(0.0),
        };
        let textures = root.all("Tex").map(|c| ascii_trim_nul(c.raw())).collect();
        let models = root.all("Modl").map(Model::from_chunk).collect();
        let schedulers = root.all("Schd").map(read_scheduler).collect();
        let timelines = root.all("TmLn").enumerate().map(|(i, c)| read_timeline(c, i)).collect();
        let emitters = root.all("Emit").enumerate().map(|(i, c)| read_emitter(c, i)).collect();
        let particles = root.all("Ptcl").enumerate().map(|(i, c)| read_particle(c, i)).collect();
        let effectors = root.all("Efct").enumerate().map(|(i, c)| read_effector(c, i)).collect();
        let binders = root.all("Bind").enumerate().map(|(i, c)| read_binder(c, i)).collect();
        Ok(AvfxFile { header, textures, models, schedulers, timelines, emitters, particles, effectors, binders, tree })
    }

    /// Reads and parses a file from a game source.
    pub fn load(source: &impl crate::GameSource, game_path: &str) -> Result<AvfxFile> {
        AvfxFile::parse(&source.read(game_path)?)
    }

    /// The root chunk (every top-level tag).
    pub fn root(&self) -> &Chunk {
        &self.tree.root
    }
}

/// The integer the C# raw dump writes for a leaf (AvfxJson.cs `RawFill`: 1 byte -> u8, 2 bytes -> i16, 4 bytes ->
/// i32; other sizes are hex strings, read here as "not an integer"). `None` when absent or not an integer.
pub fn raw_leaf_int(node: &Chunk, tag: &str) -> Option<i64> {
    let c = node.child(tag).filter(|c| c.is_leaf())?;
    let r = c.raw();
    match r.len() {
        1 => Some(r[0] as i64),
        2 => crate::bytes::i16_at(r, 0).map(|v| v as i64),
        4 => i32_at(r, 0).map(|v| v as i64),
        _ => None,
    }
}

/// `raw.<tag> != 0` as the Godot sim tests it (`int(raw.get(tag, 0)) != 0`).
fn raw_nonzero(node: &Chunk, tag: &str) -> bool {
    raw_leaf_int(node, tag).unwrap_or(0) != 0
}

/// 4-byte leaves of a node as f32 (AvfxModel.cs `Leaves`; a later duplicate tag wins).
fn leaves_f32(data: Option<&Chunk>) -> BTreeMap<String, f32> {
    let mut d = BTreeMap::new();
    if let Some(data) = data {
        for c in data.kids() {
            if c.is_leaf() && c.len == 4 {
                d.insert(c.name(), f32_at(c.raw(), 0).unwrap_or(0.0));
            }
        }
    }
    d
}

fn leaves_i32(data: Option<&Chunk>) -> BTreeMap<String, i32> {
    let mut d = BTreeMap::new();
    if let Some(data) = data {
        for c in data.kids() {
            if c.is_leaf() && c.len == 4 {
                d.insert(c.name(), i32_at(c.raw(), 0).unwrap_or(0));
            }
        }
    }
    d
}

/// Curve nodes (nodes holding `Keys`) directly under `data`, by tag (first node of a tag wins, as `AvfxCurve.From`).
fn curves_under(data: Option<&Chunk>) -> BTreeMap<String, Curve> {
    let mut d = BTreeMap::new();
    if let Some(data) = data {
        for c in data.kids() {
            if !c.is_leaf() && c.child("Keys").is_some() {
                // AvfxCurve.From(data, tag) reads the FIRST node with that tag
                let name = c.name();
                if let std::collections::btree_map::Entry::Vacant(slot) = d.entry(name) {
                    if let Some(curve) = Curve::from(Some(data), slot.key()) {
                        slot.insert(curve);
                    }
                }
            }
        }
    }
    d
}

fn read_emit_item(c: &[Chunk]) -> EmitItem {
    EmitItem {
        enabled: c.flag("bEnb").unwrap_or(false),
        target: c.int("TgtB").unwrap_or(-1),
        local_dir: c.int("LoDr").unwrap_or(0),
        create_time: c.int("CrTm").unwrap_or(0),
        gen_delay: c.int("GenD").unwrap_or(0),
        influence_mode: c.int("PICd").unwrap_or(1),
        create_count: c.int("CrCn").unwrap_or(1),
        create_prob: c.int("CrPr").unwrap_or(100),
        influence_scale: c.flag("ICbS").unwrap_or(false),
        influence_rotation: c.flag("ICbR").unwrap_or(false),
        influence_position: c.flag("ICbP").unwrap_or(true),
        base_angle: [c.float("BIAX").unwrap_or(0.0), c.float("BIAY").unwrap_or(0.0), c.float("BIAZ").unwrap_or(0.0)],
        raw: c.to_vec(),
    }
}

/// Bytes per emitter item; the first size that divides the chunk size wins (AvfxModel.cs:236,
/// `AvfxEmitterItemContainer.ValidSizes`).
const EMIT_ITEM_SIZES: [usize; 4] = [312, 300, 288, 276];

/// Splits a flat item list into groups of `per_item` children (the children are 12-byte leaves). AvfxModel.cs `SplitEvery`.
fn split_every(last: Option<&Chunk>, per_item: usize) -> Vec<&[Chunk]> {
    match last.and_then(|c| c.children.as_deref()) {
        Some(kids) if per_item > 0 => kids.chunks_exact(per_item).collect(),
        _ => Vec::new(),
    }
}

fn split_emit_items(last: Option<&Chunk>) -> Vec<&[Chunk]> {
    let Some(last) = last else { return Vec::new() };
    for size in EMIT_ITEM_SIZES {
        if last.len % size == 0 {
            return split_every(Some(last), size / 12);
        }
    }
    Vec::new()
}

fn sched_item(c: &[Chunk]) -> SchedulerItem {
    SchedulerItem {
        enabled: c.flag("bEna").unwrap_or(false),
        start: c.int("StTm").unwrap_or(0),
        timeline: c.int("TlNo").unwrap_or(-1),
    }
}

fn read_scheduler(c: &Chunk) -> Scheduler {
    let items = split_every(c.last("Item"), 3).into_iter().map(sched_item).collect();
    let trg = split_every(c.last("Trgr"), 3);
    let skip = trg.len().saturating_sub(12);
    let triggers = trg.into_iter().skip(skip).map(sched_item).collect();
    Scheduler { items, triggers, raw: c.clone() }
}

fn read_timeline(c: &Chunk, index: usize) -> Timeline {
    // Items of the last `Item` chunk, cut before each `bEna` (AvfxTimelineItemContainer); leaves before the first
    // `bEna` belong to no item (they stay in `raw`).
    let mut groups: Vec<Vec<Chunk>> = Vec::new();
    for k in c.last("Item").map(|i| i.kids()).unwrap_or(&[]) {
        if k.is("bEna") {
            groups.push(Vec::new());
        }
        if let Some(g) = groups.last_mut() {
            g.push(k.clone());
        }
    }
    let items = groups
        .into_iter()
        .map(|g| TimelineItem {
            enabled: g.flag("bEna").unwrap_or(false),
            start: g.int("StTm").unwrap_or(0),
            end: g.int("EdTm").unwrap_or(0),
            binder: g.int("BdNo").unwrap_or(-1),
            effector: g.int("EfNo").unwrap_or(-1),
            emitter: g.int("EmNo").unwrap_or(-1),
            platform: g.int("Plfm").unwrap_or(0),
            clip: g.int("ClNo").unwrap_or(-1),
            raw: g,
        })
        .collect();
    let clips = c
        .all("Clip")
        .map(|cl| {
            let r = cl.raw();
            if r.len() < 4 {
                return Clip { tag: String::new(), ints: Vec::new(), raw: cl.clone() };
            }
            let tag = [r[3], r[2], r[1], r[0]].iter().map(|b| *b as char).collect();
            let end = r.len().min(0x20);
            let ints = (4..).step_by(4).take_while(|o| o + 4 <= end).map(|o| i32_at(r, o).unwrap_or(0)).collect();
            Clip { tag, ints, raw: cl.clone() }
        })
        .collect();
    Timeline {
        index,
        loop_start: c.int("LpSt").unwrap_or(0),
        loop_end: c.int("LpEd").unwrap_or(0),
        binder_index: c.int("BnNo").unwrap_or(-1),
        items,
        clips,
        raw: c.clone(),
    }
}

fn read_emitter(c: &Chunk, index: usize) -> Emitter {
    let data = c.child("Data");
    let particles: Vec<EmitItem> = split_emit_items(c.last("ItPr")).into_iter().map(read_emit_item).collect();
    // ItEm holds as many placeholder items as there are particles first; the rest are the child emitters
    let emitters = split_emit_items(c.last("ItEm")).into_iter().skip(particles.len()).map(read_emit_item).collect();
    let mut vel_rot = BTreeMap::new();
    for t in ["VRX", "VRXR", "VRY", "VRYR", "VRZ", "VRZR"] {
        if let Some(curve) = Curve::from(Some(c), t) {
            vel_rot.insert(t.to_string(), curve);
        }
    }
    Emitter {
        index,
        kind: c.int("EVT").unwrap_or(0),
        rot_base: c.int("RBDT").unwrap_or(0),
        coord_order: c.int("CCOT").unwrap_or(0),
        rot_order: c.int("ROT").unwrap_or(0),
        loop_start: c.int("LpSt").unwrap_or(0),
        loop_end: c.int("LpEd").unwrap_or(0),
        child_limit: c.int("ClCn").unwrap_or(0),
        effector_index: c.int("EfNo").unwrap_or(-1),
        life: c.child("Life").map(|l| l.float("Val").unwrap_or(-1.0)).unwrap_or(-1.0),
        create_count: Curve::from(Some(c), "CrC"),
        create_interval: Curve::from(Some(c), "CrI"),
        gravity: Curve::from(Some(c), "Gra"),
        air_resistance: Curve::from(Some(c), "ARs"),
        position: Curve3::from(Some(c), "Pos"),
        rotation: Curve3::from(Some(c), "Rot"),
        scale: Curve3::from(Some(c), "Scl"),
        color: CurveColor::from(Some(c), "Col"),
        vel_rot,
        data: leaves_f32(data),
        data_int: leaves_i32(data),
        data_curves: curves_under(data),
        particles,
        emitters,
        raw: c.clone(),
    }
}

/// Texture slot tags, in the order the C# reader lists them (AvfxModel.cs:336).
pub const TEX_SLOTS: [&str; 8] = ["TC1", "TC2", "TC3", "TC4", "TN", "TR", "TD", "TP"];

fn read_tex_slot(slot: &str, t: &Chunk) -> TexSlot {
    let tlst = t.child("TLst").map(|c| c.raw());
    let first = tlst.and_then(|r| r.first().copied()).map(|b| b as i32);
    let txno = t.int("TxNo").unwrap_or(-1);
    TexSlot {
        slot: slot.to_string(),
        enabled: t.flag("bEna").unwrap_or(false),
        uv_set: t.int("UvSN").unwrap_or(0),
        texture_index: if txno >= 0 { txno } else { first.unwrap_or(-1) },
        txno,
        mask: first.unwrap_or(-1),
        calc_color: t.int("TCCT").unwrap_or(0),
        calc_alpha: t.int("TCAT").unwrap_or(0),
        color_to_alpha: t.flag("bC2A").unwrap_or(false),
        border_u: t.int("TBUT").unwrap_or(0),
        border_v: t.int("TBVT").unwrap_or(0),
        raw: t.clone(),
    }
}

fn read_particle(c: &Chunk, index: usize) -> Particle {
    let data = c.child("Data");
    let smpl = c.child("Smpl");
    let mut simple_cols = [0u8; 16];
    let mut simple_frames = [0i16; 4];
    if let Some(s) = smpl {
        if let Some(cr) = s.child("Cols").map(|x| x.raw()).filter(|r| r.len() >= 16) {
            simple_cols.copy_from_slice(&cr[..16]);
        }
        if let Some(fr) = s.child("Frms").map(|x| x.raw()).filter(|r| r.len() >= 8) {
            for (i, f) in simple_frames.iter_mut().enumerate() {
                *f = crate::bytes::i16_at(fr, i * 2).unwrap_or(0);
            }
        }
    }
    let md = data.and_then(|d| d.child("MdNo").or_else(|| d.child("MNO")));
    let model_index = md.and_then(|m| m.raw().first()).map(|b| *b as i32).unwrap_or(-1);
    let model_list = md.map(|m| m.raw().iter().map(|b| *b as i8).collect()).unwrap_or_default();
    let mut smpl_f = leaves_f32(smpl);
    smpl_f.retain(|_, v| v.is_finite());
    Particle {
        index,
        kind: c.int("PrVT").unwrap_or(0),
        draw_mode: c.int("RMT").unwrap_or(0),
        billboard: c.int("RBDT").unwrap_or(0),
        rot_order: c.int("RoOT").unwrap_or(0),
        coord_order: c.int("CCOT").unwrap_or(0),
        culling: c.int("CulT").unwrap_or(0),
        loop_start: c.int("LpSt").unwrap_or(0),
        loop_end: c.int("LpEd").unwrap_or(0),
        draw_priority: c.int("DwPr").unwrap_or(0),
        depth_offset: c.float("DpOf").unwrap_or(0.0),
        depth_test: c.int("DsDt").unwrap_or(0),
        depth_write: c.int("DsDw").unwrap_or(0),
        depth_sort: c.int("DsSp").unwrap_or(0),
        apply_tone_map: raw_nonzero(c, "bATM"),
        life: c.child("Life").map(|l| l.float("Val").unwrap_or(-1.0)).unwrap_or(-1.0),
        air: Curve::from(Some(c), "ARs"),
        scale: Curve3::from(Some(c), "Scl"),
        rotation: Curve3::from(Some(c), "Rot"),
        position: Curve3::from(Some(c), "Pos"),
        color: CurveColor::from(Some(c), "Col"),
        fres_color_b: CurveColor::from(data, "ColB"),
        fres_color_e: CurveColor::from(data, "ColE"),
        disc_edge_in: CurveColor::from(data, "CEI"),
        disc_edge_out: CurveColor::from(data, "CEO"),
        uv_sets: c
            .all("UvSt")
            .map(|uv| UvSet {
                scale: Curve3::from(Some(uv), "Scl"),
                scroll: Curve3::from(Some(uv), "Scr"),
                rot: Curve::from(Some(uv), "Rot"),
                raw: uv.clone(),
            })
            .collect(),
        simple_enable: c.int("bSCt").unwrap_or(0) != 0,
        simple_cols,
        simple_frames,
        textures: TEX_SLOTS.iter().filter_map(|s| c.child(s).map(|t| read_tex_slot(s, t))).collect(),
        model_index,
        model_list,
        data_curves: curves_under(data),
        data: leaves_f32(data),
        data_int: leaves_i32(data),
        smpl: smpl_f,
        smpl_int: leaves_i32(smpl),
        raw: c.clone(),
    }
}

fn read_effector(c: &Chunk, index: usize) -> Effector {
    Effector {
        index,
        kind: c.int("EfVT").unwrap_or(0),
        rot_order: c.int("RoOT").unwrap_or(0),
        coord_order: c.int("CCOT").unwrap_or(0),
        loop_start: c.int("LpSt").unwrap_or(0),
        loop_end: c.int("LpEd").unwrap_or(0),
        color: CurveColor::from(Some(c), "Col"),
        data: leaves_f32(c.child("Data")),
        raw: c.clone(),
    }
}

fn read_binder(c: &Chunk, index: usize) -> Binder {
    let props = c.child("PrpS");
    let p = |t: &str| props.and_then(|p| p.int(t)).unwrap_or(0);
    let f = |t: &str| c.flag(t).unwrap_or(false);
    Binder {
        index,
        kind: c.int("BnVr").unwrap_or(0),
        life: c.int("Life").unwrap_or(-1),
        rot_type: c.int("RoTp").unwrap_or(0),
        bind_point: p("BPT"),
        bind_target_point: p("BPTP"),
        bind_id: p("BPID"),
        gen_delay: p("GenD"),
        b_fto: f("bFTO"),
        b_tsc: f("bTSc"),
        b_vsc: f("bVSc"),
        b_vsd: f("bVSd"),
        b_vsi: f("bVSi"),
        b_tsd: f("bTSd"),
        b_tsi: f("bTSi"),
        b_stg: f("bStG"),
        b_dse: f("bDSE"),
        b_ats: f("bATS"),
        b_vsb: c.float("bVSb").unwrap_or(1.0),
        data: leaves_f32(c.child("Data")),
        raw: c.clone(),
    }
}
