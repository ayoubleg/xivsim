//! Animation of the model instances (docs/tech/animation.md): every frame, each instance's clip is chosen from the
//! client's view and its events only, sampled on SIM time and written into its joint entities (Bevy then skins on the
//! GPU, natively and on WebGPU alike).
//!
//! What plays (first match wins):
//! 1. an action: an `ActionEffect` of this entity -> the action's end timeline (`[action] tmb_end` of the index) -> its
//!    first animation entry (C010 / C009, `xivsim_anim::timeline_animations`) -> the model's clip
//!    (`resolve_timeline_clip`: the pap `bt_common/<timeline key>.pap`, else that animation name), started at the event
//!    + the entry's frame / 30 s, played once;
//! 2. a cast: the NPC's `cast` of the view -> `[action] tmb_start` -> its animation entry (`cbbm_sp_c_1`) played once
//!    from the cast start, then the loop `<base>_2lp` (`cast_loop_name`, OPEN naming rule); a model without the start
//!    clip plays the loop from the cast start; a model with neither plays nothing special (logged once);
//! 3. a dead player: the model's death / dead-pose clips when it has them (players: none in the index, logged);
//! 4. moving (ground speed measured from the view's positions on sim time): run (players: forward / left / right run,
//!    back walk by the angle between motion and facing; a forced march `slide_walk`: walk), else walk;
//! 5. idle.
//! Clips are found by the game's names (`Roles::of`, the C# exporter's patterns), never by fight.
//!
//! Time: the phase clock of the view (`phase_tick` + the fraction of the interpolated host tick, the clock the effects
//! use). Pause holds the pose, speed scales it, a seek (new seek epoch) or a phase change drops the one-shot state and
//! the cross-fade and rebuilds everything from the new view (state clips are pure functions of the time).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use bevy::math::{Mat4, Quat, Vec3};
use bevy::prelude::*;
use xivsim_render::model::anim::player::{
    cast_loop_name, resolve_timeline_clip, timeline_animations, timeline_key, ClipLib, Mixer, Rig, Roles, Root, TimelineAnim, Track,
    Transform as Qs,
};
use xivsim_render::model::anim::{self as manim, AnimSet, AnimSpec, WeaponTables};
use xivsim_render::model::EmissionPlayer;
use xivsim_render::model::cpu::CpuJoint;
use xivsim_render::model::load::FileReader;
use xivsim_render::model::{JointPose, ModelAssets, ModelJoints};
use xivsim_xivformats::weapon::AttachState;
use xivsim_sim_core::geom::bearing_of;
use xivsim_sim_core::{EntityRef, ModelStateRec, SimEvent, Vec2 as GVec2};
use xivsim_xivformats::eid::EidFile;
use xivsim_xivformats::tmb::TmbFile;

use super::ghost::{DeathWatch, Ghost};
use super::index::{ActionTimelines, ModelKey, ModelStateEntry};
use super::pose::{ActorPose, ActorPoses, AttachPoint, BoneNames, GearFx};
use super::Models;
use crate::game::Shown;

/// Cross-fade between two clips, seconds. INHERITED, NOT A GAME VALUE, NOT VERIFIED: the blend time of the game is not
/// read. Checked: `xivformats` parses no blend field of a TMB (`tmb.rs`) and the havok `blendHint` (`havok/mod.rs`) is
/// only the normal / additive flag, so the duration is not in any file read so far. To read it: the animation-control
/// entries of the TMB (tracks of the actor timeline) and the game's animation blend code, by reverse of the executable.
pub const FADE_S: f64 = 0.25;
/// Moving / idle hysteresis, fractions of the full speed (`idle <-> move` from ground speed, 0.3 / 0.1 of full speed).
/// INHERITED, NOT A GAME VALUE, NOT VERIFIED: the game's locomotion state switch is not read.
const MOVE_ON: f64 = 0.3;
const MOVE_OFF: f64 = 0.1;
/// Full speed of an NPC for that rule (the view gives no NPC speed): the player run speed, 6 y/s. OPEN.
const NPC_FULL_SPEED: f64 = 6.0;
/// Authored speeds of the locomotion clips of a player (ModelSkeleton rows 20101..21801, reverse-31 / reverse-33 Q3 §5:
/// walk 2.4, run 6.0 y/s) and the clamp of the playback rate (0.66 .. 2.0). Game values; players only (a monster's row
/// is not collected: its locomotion plays at 1, OPEN).
const PLAYER_WALK_SPEED: f64 = 2.4;
const PLAYER_RUN_SPEED: f64 = 6.0;
const RATE_LO: f64 = 0.66;
const RATE_HI: f64 = 2.0;
/// Ground speed smoothing (time constant, sim seconds).
const SPEED_TAU: f64 = 0.12;
/// A jump longer than this in one frame is a teleport, not motion.
const TELEPORT_Y: f64 = 4.0;
/// TMB frames per second (the exporter's `TmbFps`, fx `FPS`).
const TMB_FPS: f64 = 30.0;

/// A joint's source in the rig pose.
#[derive(Clone, Debug)]
enum Drive {
    /// the rig bone of the same name
    Bone(usize),
    /// a joint the rig lacks: follows its nearest ancestor that the rig has, with its rest offset from it
    Via(usize, Mat4),
    /// neither: stays at rest
    Rest,
}

/// Movement clips by direction (players' `move_a` / `move_b` paps).
#[derive(Clone, Debug, Default)]
struct Strafe {
    left: Option<usize>,
    right: Option<usize>,
    back: Option<usize>,
}

/// A model's rig, clips and joint drives, shared by its instances.
pub struct AnimModel {
    pub rig: Rig,
    pub lib: ClipLib,
    pub roles: Roles,
    /// clips of `lib` that loop over every pose, on the bones they drive only (the index's `pap_overlay`, e.g. a boss's
    /// parts idle: the wheel's thorns, the blade); sim time 0 is their frame 0
    overlay: Vec<usize>,
    strafe: Strafe,
    drive: Vec<Drive>,
    /// rest matrix of each model joint
    rest: Vec<Mat4>,
    names: Arc<BoneNames>,
    attach: Arc<Vec<AttachPoint>>,
    base: Option<xivsim_xivformats::havok::Skeleton>,
    borrowed: HashSet<String>,
    /// the joint drives with the weapons in the hands (atch state 0), for a player whose weapon tables were read and
    /// whose export has weapon skins; the plain `drive` keeps the export's own placement (sheathed: back / hip)
    drawn_drive: Option<Vec<Drive>>,
    /// weapons placed by their own battle idle clip while the weapon is drawn (a floating weapon)
    weapon_anims: Vec<WeaponAnim>,
    /// what building the model found out (logged once)
    notes: Vec<String>,
    /// the looped effects of the worn pieces and the frames of the held weapons (published in [`ActorPose`])
    gear: Arc<Vec<GearFx>>,
    held: Arc<Vec<xivsim_render::model::HeldFrame>>,
    /// the model joint of each held weapon (`HeldFrame::joint`), `None` when the model has no such joint
    held_joint: Vec<Option<usize>>,
    /// per held weapon with clips of its own: (model joint, bone of the weapon's rig) of each joint its mesh is skinned to
    held_bones: Vec<Vec<(usize, usize)>>,
}

/// `XIVSIM_HELD_STATE=drawn|sheathed`: forces the weapons' attach states `(main, off)` of every player model (checks of the placement;
/// the game's own rule, the attach byte of the stance's rows, is the default).
fn held_override() -> Option<(usize, usize)> {
    match std::env::var("XIVSIM_HELD_STATE").as_deref() {
        Ok("drawn") => Some((0, 0)),
        Ok("sheathed") => Some((1, 1)),
        _ => None,
    }
}

/// The weapons' joints and frames for the attach states `(main hand, off hand)` of the weapon controllers
/// (docs/tech/chara-import.md section 33): each held weapon's joint takes `animated bone x offset` of the state, a state the race's
/// table does not have leaves the weapon where the model was loaded. Returns the frames of this moment (bone, offset, hidden) for
/// the effects.
fn place_held(m: &AnimModel, ms: &[[f32; 16]], states: (usize, usize), drawn: bool, now: f64, jp: &mut [Mat4]) -> Vec<xivsim_render::model::HeldFrame> {
    place_held_with(&m.held, &m.held_joint, &m.held_bones, &|n| m.rig.bone(n), ms, states, (drawn, now), jp)
}

/// `stance`: whether the owner is in combat (the weapon plays its battle clip, else its normal one) and the sim clock the weapon's
/// clip loops on. A weapon with clips of its own (`HeldFrame::play`) has one joint per bone of its skeleton: `attach matrix x skin
/// matrix of the bone` (the mesh is skinned to them), and the frames of its bones in `HeldFrame::points` are those of this moment, which
/// the effect's attach points are read from.
#[allow(clippy::too_many_arguments)]
fn place_held_with(
    held: &[xivsim_render::model::HeldFrame],
    held_joint: &[Option<usize>],
    held_bones: &[Vec<(usize, usize)>],
    bone: &dyn Fn(&str) -> Option<usize>,
    ms: &[[f32; 16]],
    states: (usize, usize),
    stance: (bool, f64),
    jp: &mut [Mat4],
) -> Vec<xivsim_render::model::HeldFrame> {
    held.iter()
        .zip(held_joint)
        .enumerate()
        .map(|(i, (h, joint))| {
            let mut f = h.clone();
            let want = if h.off_hand { states.1 } else { states.0 };
            if let Some(p) = h.states.get(want).and_then(|s| s.as_ref()) {
                f.bone = p.bone.clone();
                f.local = p.local;
                f.hidden = p.hidden;
                if let Some(b) = bone(&p.bone) {
                    let attach = Mat4::from_cols_array(&ms[b]) * p.local;
                    if let Some(slot) = joint.and_then(|j| jp.get_mut(j)) {
                        *slot = attach;
                    }
                    let pose = h.play.as_ref().and_then(|pl| pl.0.pose(stance.0, stance.1).map(|pose| (pl, pose)));
                    let skin = pose.as_ref().map(|(pl, pose)| pl.0.skin(pose));
                    for &(j, rb) in held_bones.get(i).map(Vec::as_slice).unwrap_or(&[]) {
                        if let Some(slot) = jp.get_mut(j) {
                            *slot = attach * skin.as_ref().and_then(|s| s.get(rb)).copied().unwrap_or(Mat4::IDENTITY);
                        }
                    }
                    if let Some((pl, pose)) = &pose {
                        f.points = Arc::new(pl.0.rig.names.iter().cloned().zip(pl.0.frames(pose)).collect());
                    }
                }
            }
            f
        })
        .collect()
}

/// A weapon of the export animated by its own skeleton's battle idle clip (`cbbw_id0`, docs/tech/animation.md §2): the pieces
/// (the sage's four nouliths) hang under the weapon's root joint and take the clip's pose relative to the weapon rig's root.
struct WeaponAnim {
    rig: Rig,
    clip: manim::player::Clip,
    /// the export's root joint of the weapon (`n_root_1`) and its bone in the weapon rig
    root: (usize, usize),
    /// the other joints of the weapon the clip drives: (model joint, weapon rig bone)
    joints: Vec<(usize, usize)>,
}

/// The weapons of `set` whose own rig has a battle idle clip, matched to the export's weapon joints. The export names a weapon's
/// joints with the slot suffix of its root (`n_root_1`, `n_hara_1`), the weapon rig's bones have the bare names.
fn weapon_anims(rigs: Vec<manim::WeaponRig>, joints: &[CpuJoint], notes: &mut Vec<String>) -> Vec<WeaponAnim> {
    let mut out = Vec::new();
    for w in rigs {
        let Some(clip) = w.idle else { continue };
        let in_skin = |name: &str| joints.iter().any(|k| k.weapon == Some(w.set) && k.name == name);
        let Some(root) = joints.iter().position(|j| j.weapon == Some(w.set) && !j.ancestors.first().is_some_and(|p| in_skin(p))) else { continue };
        let suffix: String = {
            let n = &joints[root].name;
            let digits = n.chars().rev().take_while(|c| c.is_ascii_digit()).count();
            n[n.len() - digits - usize::from(digits > 0)..].to_string()
        };
        let bone = |name: &str| name.strip_suffix(&suffix).and_then(|b| w.rig.bone(b));
        let Some(root_bone) = bone(&joints[root].name) else {
            notes.push(format!("weapon set {}: root joint {} is not a bone of the weapon rig", w.set, joints[root].name));
            continue;
        };
        let driven: Vec<(usize, usize)> =
            joints.iter().enumerate().filter(|(i, j)| j.weapon == Some(w.set) && *i != root).filter_map(|(i, j)| bone(&j.name).map(|b| (i, b))).collect();
        notes.push(format!("weapon set {}: {} joints placed by {} ({:.2} s)", w.set, driven.len(), clip.name, clip.duration));
        out.push(WeaponAnim { rig: w.rig, clip, root: (root, root_bone), joints: driven });
    }
    out
}

/// Mirror image of an attach state (reverse-32 §3): z of the position and the x / y Euler angles flip, the bone is the
/// opposite side's (`_l` <-> `_r`).
fn mirrored(s: &AttachState) -> AttachState {
    let bone = match (s.bone.strip_suffix("_l"), s.bone.strip_suffix("_r")) {
        (Some(b), _) => format!("{b}_r"),
        (_, Some(b)) => format!("{b}_l"),
        _ => s.bone.clone(),
    };
    AttachState { bone, scale: s.scale, position: [s.position[0], s.position[1], -s.position[2]], euler: [-s.euler[0], -s.euler[1], s.euler[2]] }
}

/// `local = T(position) x R(Qz Qy Qx) x S(scale)` of an attach state (the glTF node convention of the exports, checked
/// by `anim_probe weapons`: the sheathed state of every captured weapon equals its node's translation / rotation / scale).
fn attach_local(s: &AttachState) -> Mat4 {
    let scale = if s.scale.abs() < 1.19e-7 { 1.0 } else { s.scale };
    Mat4::from_scale_rotation_translation(Vec3::splat(scale), Quat::from_array(s.quat_xyzw()), Vec3::from(s.position))
}

/// The joint drives with each weapon of the export re-parented to its DRAWN attach point (state 0 of the game's
/// `.atch`): the weapon's root joint takes the state's bone and offset, the joints below it keep their offsets from the
/// root. The game re-parents the weapon object the same way (reverse-32 §1: `local x bone matrix`).
fn drawn_weapon_drive(w: &WeaponTables, rig: &Rig, reference: &[Mat4], joints: &[CpuJoint], base: &[Drive], notes: &mut Vec<String>) -> Option<Vec<Drive>> {
    let mut out = base.to_vec();
    let mut any = false;
    for (n, set) in w.sets.iter().enumerate() {
        let in_skin = |name: &str| joints.iter().any(|k| k.weapon == Some(*set) && k.name == name);
        let Some(root) = joints.iter().position(|j| j.weapon == Some(*set) && !j.ancestors.first().is_some_and(|p| in_skin(p))) else {
            notes.push(format!("weapon set {set}: no skin joints in the export"));
            continue;
        };
        let code = w.types.stored_code(*set);
        let kind = w.types.folder_code(*set);
        let (Some(sheathed0), Some(drawn0)) = (w.atch.state(code, 1), w.atch.state(code, 0)) else {
            notes.push(format!("weapon set {set} (type {kind}): no entry in the race's attach table: it stays where the export has it"));
            continue;
        };
        // The hand slot is not in the export: the game mirrors a type by `bit(type) XOR (slot == 1)` (reverse-32 §3). The main
        // weapon is in slot 0 and the next ones in slot 1, but a weapon can sit in another slot (a third piece, rdf of the
        // dragoon): take the slot whose table states reproduce the export's capture (bone and offset), the order above first.
        let root_rest = joints[root].rest;
        let captured = joints[root].ancestors.iter().find_map(|a| rig.bone(a)).map(|b| (rig.names[b].clone(), reference[b].inverse() * root_rest));
        let matches = |s: &AttachState| {
            captured.as_ref().is_some_and(|(bone, m)| *bone == s.bone && (*m - attach_local(s)).to_cols_array().iter().all(|x| x.abs() < 2e-3))
        };
        let bit = w.atch.mirror_bit(code).unwrap_or(false);
        let order = if n == 0 { [0usize, 1] } else { [1, 0] };
        let mut chosen = None;
        for slot in order {
            let mirror = bit ^ (slot == 1);
            let (sh, dr) = if mirror { (mirrored(sheathed0), mirrored(drawn0)) } else { (sheathed0.clone(), drawn0.clone()) };
            if matches(&sh) || matches(&dr) {
                let state = if matches(&dr) { "drawn" } else { "sheathed" };
                chosen = Some((slot, mirror, sh, dr, state));
                break;
            }
        }
        let (slot, mirror, sheathed, drawn, state) = match chosen {
            Some((slot, mirror, sh, dr, st)) => (slot, mirror, sh, dr, st),
            None => {
                let slot = order[0];
                let mirror = bit ^ (slot == 1);
                let (sh, dr) = if mirror { (mirrored(sheathed0), mirrored(drawn0)) } else { (sheathed0.clone(), drawn0.clone()) };
                notes.push(format!(
                    "weapon set {set} (type {kind}): no slot of the table reproduces the export's placement ({:?}): slot {slot} assumed",
                    captured.as_ref().map(|c| &c.0)
                ));
                (slot, mirror, sh, dr, "unknown")
            }
        };
        let Some(bone) = rig.bone(&drawn.bone) else {
            notes.push(format!("weapon set {set} (type {kind}): drawn bone {} not in the rig: it stays where the export has it", drawn.bone));
            continue;
        };
        let local = attach_local(&drawn);
        let inv = root_rest.inverse();
        for (i, j) in joints.iter().enumerate() {
            if j.weapon == Some(*set) {
                out[i] = Drive::Via(bone, local * inv * j.rest);
            }
        }
        notes.push(format!(
            "weapon set {set} (type {kind}, slot {slot}{}): export captured {state}; drawn on {} (sheathed {})",
            if mirror { ", mirrored" } else { "" },
            drawn.bone,
            sheathed.bone
        ));
        any = true;
    }
    any.then_some(out)
}

enum AnimLoad {
    Loading,
    Raw(Box<AnimSet>, Vec<AttachPoint>),
    Ready(Arc<AnimModel>),
    Failed,
}

/// Fully read animation sets taken out of an [`AnimStore`] to outlive its fight.
#[derive(Default)]
pub(super) struct KeptAnims(Vec<(ModelKey, AnimLoad)>);

impl KeptAnims {
    pub(super) fn has(&self, key: &ModelKey) -> bool {
        self.0.iter().any(|(k, _)| k == key)
    }
}

type AnimInbox =Arc<Mutex<Vec<(ModelKey, Result<AnimSet, String>, Result<Vec<AttachPoint>, String>)>>>;
type TimelineInbox = Arc<Mutex<Vec<(String, Result<Vec<TimelineAnim>, String>)>>>;

/// Which timeline of an action.
#[derive(Clone, Copy)]
enum Which {
    Start,
    End,
}

/// Animation files of every model and the action timelines, loaded in tasks (native and web alike).
#[derive(Default)]
pub struct AnimStore {
    sets: BTreeMap<ModelKey, AnimLoad>,
    inbox: AnimInbox,
    /// timeline game path -> its animation entries (empty: unreadable)
    timelines: HashMap<String, Vec<TimelineAnim>>,
    /// timelines asked for (read or being read)
    tl_asked: HashSet<String>,
    tl_inbox: TimelineInbox,
    reader: Option<Arc<dyn FileReader>>,
    /// actions of the index by id
    actions: HashMap<u32, ActionTimelines>,
    npc_timelines: BTreeMap<(u32, u32), String>,
    /// `[motion.battle]` of the index: locomotion / death state -> game path of the timeline the game plays for it
    motion_battle: BTreeMap<String, String>,
    /// `[motion_attach.battle]` / `[motion_attach.normal]` of the index: the idle row's attach byte (the `ActionTimeline` byte at
    /// `+0xf`), `None` for a pack without the table
    attach_byte: [Option<u8>; 2],
    /// `[motion_attach.action."<id>"]` of the index: action id -> the attach bytes of its start / end timeline rows
    action_attach: BTreeMap<u32, (Option<u8>, Option<u8>)>,
    /// messages already logged
    said: HashSet<String>,
    /// the effects of the worn pieces of each model (`GameIndex::gear_fx`), set when the model is requested
    gear: BTreeMap<ModelKey, Arc<Vec<GearFx>>>,
    /// `[model_state]` of the index (`GameIndex::model_states`): state number -> (type, timeline key)
    model_states: BTreeMap<u16, (u8, String)>,
    model_state_entries: BTreeMap<(u32, u16), ModelStateEntry>,
}

fn say(said: &mut HashSet<String>, msg: String) {
    if said.insert(msg.clone()) {
        info!("XIVSIM_ANIM {msg}");
    }
}

fn eid_points(bytes: &[u8]) -> Result<Vec<AttachPoint>, String> {
    let f = EidFile::parse(bytes).map_err(|e| e.to_string())?;
    Ok(f
        .records
        .iter()
        .map(|r| {
            let [rx, ry, rz] = r.rotation_radians();
            let rot = Quat::from_rotation_z(rz) * Quat::from_rotation_y(ry) * Quat::from_rotation_x(rx);
            AttachPoint { id: r.id, bone: r.bone.clone(), local: Mat4::from_rotation_translation(rot, Vec3::from(r.position)) }
        })
        .collect())
}

/// Reads every animation file of a model: skeleton parts, paps, the skeletons of borrowed paps (retargeting) and the `.eid`. The
/// one reading the app does for a model (`AnimStore::start`) and the collector lists for the assembled players.
pub(super) async fn read_set(reader: &dyn FileReader, anim: AnimSpec, eid: Option<String>) -> (Result<AnimSet, String>, Result<Vec<AttachPoint>, String>) {
    let borrowed: Vec<(String, String)> = anim.paps.iter().filter_map(|(p, s)| s.clone().map(|s| (p.clone(), s))).collect();
    let mut set = manim::load(reader, anim).await;
    // a pap borrowed from another race: retarget its translations onto this race's bones
    // the source skeletons and the `.eid` are read together (one request wait on the web, perf.md)
    let game = |p: &str| format!("game/{}", p.trim_start_matches('/'));
    let mut extra: Vec<String> = borrowed.iter().map(|(_, src)| game(src)).collect();
    extra.extend(eid.iter().map(|p| game(p)));
    let mut extra = xivsim_render::model::load::read_many(reader, &extra).await.into_iter();
    let mut skel_reads: Vec<_> = extra.by_ref().take(borrowed.len()).collect();
    skel_reads.reverse();
    if let Ok(s) = set.as_mut() {
        for (pap, src) in &borrowed {
            let parsed = skel_reads.pop().and_then(|r| r.ok()).and_then(|b| xivsim_xivformats::sklb::SklbFile::parse(&b).ok());
            let Some(sk) = parsed else {
                s.notes.push(format!("{pap}: source skeleton {src} unreadable: the clips keep the source race's bone offsets"));
                continue;
            };
            let sk = sk.skeleton();
            let rig = s.rig.clone();
            if std::env::var_os("XIVSIM_NO_RETARGET").is_some() {
                continue; // debugging: the old behaviour, to compare
            }
            for c in s.lib.clips.iter_mut().filter(|c| &c.pap == pap) {
                c.retarget(&sk.bone_names, &sk.reference_pose, &rig);
            }
        }
    }
    let attach = match eid {
        Some(p) => extra.next().unwrap_or_else(|| Err("eid not read".into())).and_then(|b| eid_points(&b).map_err(|e| format!("{p}: {e}"))),
        None => Err("no eid in the index".into()),
    };
    (set, attach)
}

impl AnimStore {
    /// Only actual reads hold up a pull. Raw data can wait indefinitely for a missing model.
    pub fn reading(&self) -> bool {
        self.tl_asked.len() > self.timelines.len() || self.sets.values().any(|s| matches!(s, AnimLoad::Loading))
    }

    /// Some animation file or timeline is still being read (or waits for its model): the web load pacing (`game/pace.rs`).
    #[cfg(target_arch = "wasm32")]
    pub fn pending(&self) -> bool {
        self.tl_asked.len() > self.timelines.len() || self.sets.values().any(|s| matches!(s, AnimLoad::Loading | AnimLoad::Raw(..)))
    }

    /// The looped effects of the worn pieces of a model (published with its pose, played by the effect layer).
    pub fn set_gear(&mut self, key: &ModelKey, gear: Vec<GearFx>) {
        if !gear.is_empty() {
            self.gear.insert(key.clone(), Arc::new(gear));
        }
    }

    /// Starts loading the animation files of a model (skeleton parts, paps, `.eid`).
    pub fn start(&mut self, reader: Arc<dyn FileReader>, key: &ModelKey, anim: Option<AnimSpec>, eid: Option<String>) {
        if self.sets.contains_key(key) {
            return;
        }
        let Some(anim) = anim else {
            say(&mut self.said, format!("{key}: no skeleton / paps in the index: static model"));
            self.sets.insert(key.clone(), AnimLoad::Failed);
            return;
        };
        self.sets.insert(key.clone(), AnimLoad::Loading);
        let reader = super::reader::SceneReader::new(reader, &self.inbox);
        let key = key.clone();
        let task = async move {
            if reader.cancelled() {
                return;
            }
            let (set, attach) = read_set(&reader, anim, eid).await;
            if let Some(inbox) = reader.inbox.upgrade() {
                inbox.lock().unwrap_or_else(|e| e.into_inner()).push((key, set, attach));
            }
        };
        super::spawn_load("anim-load", task);
    }

    /// Reads every action timeline the index lists once (their animation entries).
    pub fn start_timelines(&mut self, reader: Arc<dyn FileReader>, actions: Vec<ActionTimelines>, npc_timelines: BTreeMap<(u32, u32), String>, motion_battle: BTreeMap<String, String>) {
        let mut paths: Vec<String> = actions.iter().flat_map(|a| [a.start.clone(), a.end.clone()]).flatten().collect();
        paths.extend(npc_timelines.values().cloned());
        self.npc_timelines = npc_timelines;
        paths.extend(motion_battle.values().cloned());
        paths.sort();
        paths.dedup();
        self.motion_battle = motion_battle;
        self.actions = actions.into_iter().map(|a| (a.aid, a)).collect();
        self.reader = Some(reader);
        self.read_timelines(paths);
    }

    /// Keeps the game's `ModelState` table (`GameIndex::model_states`).
    pub fn set_model_states(&mut self, table: BTreeMap<u16, (u8, String)>) {
        self.model_states = table;
    }

    pub(super) fn set_model_state_entries(&mut self, entries: BTreeMap<(u32, u16), ModelStateEntry>) {
        self.model_state_entries = entries;
    }

    /// Keeps the attach bytes of the battle and normal locomotion rows (`GameIndex::motion_attach`): what the weapons do at rest.
    pub fn set_motion_attach(&mut self, battle: &BTreeMap<String, u8>, normal: &BTreeMap<String, u8>) {
        self.attach_byte = [battle.get("idle").copied(), normal.get("idle").copied()];
        info!(
            "XIVSIM_ANIM attach bytes of the idle rows: battle {:?} -> states {:?}, normal {:?} -> states {:?}",
            self.attach_byte[0],
            self.rest_states(true),
            self.attach_byte[1],
            self.rest_states(false)
        );
    }

    /// Keeps the attach bytes of the player actions' timeline rows (`GameIndex::action_attach`).
    pub fn set_action_attach(&mut self, table: BTreeMap<u32, (Option<u8>, Option<u8>)>) {
        self.action_attach = table;
    }

    /// The attach states an action puts the weapons in when its timelines start: the start row's byte, then the end row's (what plays at
    /// the effect), each through `weapon::states_of_start_attach` (a byte without a state leaves it as it was). `None`: the action
    /// does not touch the weapons (no table, unknown action, bytes 0).
    pub fn action_states(&self, aid: u32) -> Option<(usize, usize)> {
        let (start, end) = self.action_attach.get(&aid).copied()?;
        [start, end].into_iter().flatten().filter_map(xivsim_xivformats::weapon::states_of_start_attach).last()
    }

    /// The attach states (main hand, off hand) of a player's weapons while its locomotion rows play: the game's rule for the start of
    /// a timeline (`weapon::states_of_start_attach`) on the idle row of the stance, `battle` in a fight, `normal` out of combat. A pack
    /// without the table gives the weapons in the hands (the state before this rule).
    pub fn rest_states(&self, battle: bool) -> (usize, usize) {
        self.attach_byte[usize::from(!battle)].and_then(xivsim_xivformats::weapon::states_of_start_attach).unwrap_or((0, 0))
    }

    fn read_timelines(&mut self, paths: Vec<String>) {
        let Some(reader) = self.reader.clone() else { return };
        let paths: Vec<String> = paths.into_iter().filter(|p| self.tl_asked.insert(p.clone())).collect();
        if paths.is_empty() {
            return;
        }
        // one task per file: on the web every request is in flight together (reading them one after the other cost one
        // wait behind the page's other requests per file, docs/tech/perf.md); the results are independent of the order
        for p in paths {
            let reader = reader.clone();
            let inbox = Arc::downgrade(&self.tl_inbox);
            let task = async move {
                if inbox.strong_count() == 0 {
                    return;
                }
                let r = reader.read(&format!("game/{p}")).await.and_then(|b| TmbFile::parse(&b).map(|t| timeline_animations(&t)).map_err(|e| e.to_string()));
                if let Some(inbox) = inbox.upgrade() {
                    inbox.lock().unwrap_or_else(|e| e.into_inner()).push((p, r));
                }
            };
            bevy::tasks::AsyncComputeTaskPool::get().spawn(task).detach();
        }
    }

    /// Game path of an action's timeline as THIS model plays it: the index names the caster's (`[SKL_ID]` replaced by
    /// `caster_model` by the collector); another model casting the same action uses its own id there (the game's
    /// `[SKL_ID]` substitution; the C# exporter's per-model action table did the same). A path not read yet is
    /// requested (it is then `None` until it arrives).
    fn timeline(&mut self, aid: u32, which: Which, model_id: Option<&str>) -> Option<String> {
        let a = self.actions.get(&aid)?;
        let p = match which {
            Which::Start => a.start.clone(),
            Which::End => a.end.clone(),
        }?;
        let p = match (model_id, a.caster_model.as_deref()) {
            (Some(m), Some(c)) if m != c && p.contains(&format!("/{c}/")) => p.replace(&format!("/{c}/"), &format!("/{m}/")),
            _ => p,
        };
        if !self.tl_asked.contains(&p) {
            self.read_timelines(vec![p.clone()]);
        }
        Some(p)
    }

    /// Receives finished loads; builds the shared model once its joints are known too.
    fn receive(&mut self, models: &BTreeMap<ModelKey, super::ModelState>) {
        for (key, set, attach) in std::mem::take(&mut *self.inbox.lock().unwrap_or_else(|e| e.into_inner())) {
            match set {
                Ok(s) => {
                    for n in &s.notes {
                        say(&mut self.said, format!("{key} note: {n}"));
                    }
                    let attach = attach.unwrap_or_else(|e| {
                        say(&mut self.said, format!("{key}: attach points not loaded ({e})"));
                        Vec::new()
                    });
                    self.sets.insert(key, AnimLoad::Raw(Box::new(s), attach));
                }
                Err(e) => {
                    warn!("XIVSIM_ANIM_FAIL {key}: {e}; the model stays in its rest pose");
                    self.sets.insert(key, AnimLoad::Failed);
                }
            }
        }
        for (p, r) in std::mem::take(&mut *self.tl_inbox.lock().unwrap_or_else(|e| e.into_inner())) {
            match r {
                Ok(a) => {
                    self.timelines.insert(p, a);
                }
                Err(e) => {
                    say(&mut self.said, format!("timeline {p} not read: {e}"));
                    self.timelines.insert(p, Vec::new());
                }
            }
        }
        let keys: Vec<ModelKey> = self.sets.iter().filter(|(_, s)| matches!(s, AnimLoad::Raw(..))).map(|(k, _)| k.clone()).collect();
        for key in keys {
            let Some(super::ModelState::Ready(assets)) = models.get(&key) else { continue };
            let Some(AnimLoad::Raw(set, attach)) = self.sets.remove(&key) else { continue };
            let mut m = build(*set, attach, assets);
            m.gear = self.gear.get(&key).cloned().unwrap_or_default();
            for n in &m.notes {
                say(&mut self.said, format!("{key}: {n}"));
            }
            let r = &m.roles;
            let name = |c: Option<usize>| c.and_then(|i| m.lib.get(i)).map(|c| c.name.clone()).unwrap_or_else(|| "-".into());
            let driven = m.drive.iter().filter(|d| !matches!(d, Drive::Rest)).count();
            say(
                &mut self.said,
                format!(
                    "{key}: rig {} bones, {} clips; idle {} walk {} run {} death {} dead {}; strafe l {} r {} back {}; {driven}/{} joints driven; {} attach points",
                    m.rig.len(),
                    m.lib.clips.len(),
                    name(r.idle),
                    name(r.walk),
                    name(r.run),
                    name(r.death),
                    name(r.dead_pose),
                    name(m.strafe.left),
                    name(m.strafe.right),
                    name(m.strafe.back),
                    m.drive.len(),
                    m.attach.len()
                ),
            );
            self.sets.insert(key, AnimLoad::Ready(Arc::new(m)));
        }
    }

    /// The animation sets of these keys that are fully read, taken out of the store (they outlive the fight that asked for them,
    /// see `Models::take_warm`); the others stay and go with it.
    pub(super) fn take_ready(&mut self, keys: &[ModelKey]) -> KeptAnims {
        let mut out = Vec::new();
        for k in keys {
            if matches!(self.sets.get(k), Some(AnimLoad::Ready(_))) {
                if let Some(s) = self.sets.remove(k) {
                    out.push((k.clone(), s));
                }
            }
        }
        KeptAnims(out)
    }

    /// Puts back what [`AnimStore::take_ready`] took.
    pub(super) fn restore(&mut self, kept: KeptAnims) {
        self.sets.extend(kept.0);
    }

    /// Forgets the animation set of a key (its look changed).
    pub(super) fn forget(&mut self, key: &ModelKey) {
        self.sets.remove(key);
    }

    fn ready(&self, key: &ModelKey) -> Option<Arc<AnimModel>> {
        match self.sets.get(key) {
            Some(AnimLoad::Ready(m)) => Some(m.clone()),
            _ => None,
        }
    }

    /// The first animation entry of a timeline (lowest frame), `None` while timelines load or when it has none.
    fn first_anim(&self, tmb: &str) -> Option<&TimelineAnim> {
        self.timelines.get(tmb)?.iter().min_by_key(|a| a.frame)
    }

    /// The clips of the battle rows in `lib`: for each state of `[motion.battle]`, the clip named by the first animation
    /// entry of the row's timeline (`battle/run` -> `cbbm_02f_lp0`). `None` while a timeline is still being read.
    fn locomotion(&self, lib: &ClipLib) -> Option<Locomotion> {
        if self.motion_battle.is_empty() || self.motion_battle.values().any(|p| !self.timelines.contains_key(p)) {
            return None;
        }
        let clip = |state: &str| self.motion_battle.get(state).and_then(|p| self.first_anim(p)).and_then(|a| lib.by_name(&a.name));
        Some(Locomotion {
            idle: clip("idle"),
            walk: [clip("walk"), clip("walk_l"), clip("walk_r"), clip("walk_b")],
            run: [clip("run"), clip("run_l"), clip("run_r")],
            sprint: clip("sprint"),
            dead: clip("dead"),
            dead_pose: clip("dead_pose"),
        })
    }
}

/// Clips of the game's locomotion and death rows for a stance (`ActionTimeline` rows 34 idle, 41..44 walk f / l / r / b,
/// 50..52 run f / l / r, 58 sprint, 72 / 73 dead / dead pose in battle; reverse-33 Q3).
#[derive(Clone, Debug, Default)]
struct Locomotion {
    idle: Option<usize>,
    /// forward, left, right, back
    walk: [Option<usize>; 4],
    /// forward, left, right
    run: [Option<usize>; 3],
    sprint: Option<usize>,
    dead: Option<usize>,
    dead_pose: Option<usize>,
}

/// The state record in force supplies both the loop ID and the original start of its optional entry clip.
fn model_state_record(v: &xivsim_sim_core::view::WorldView, who: &EntityRef) -> Option<ModelStateRec> {
    let EntityRef::Npc(id) = who else { return None };
    v.model_states.iter()
        .filter(|r| r.npc == *id && (r.phase, r.tick) <= (v.phase, v.phase_tick))
        .max_by_key(|r| (r.phase, r.tick))
        .copied()
}

/// The state's ActionTimeline key names the model's PAP at `bt_common/<key>.pap`.
fn clip_of_state(table: &BTreeMap<u16, (u8, String)>, lib: &ClipLib, state: u16) -> Option<usize> {
    let (_, key) = table.get(&state)?;
    let suffix = format!("/bt_common/{key}.pap");
    lib.clips.iter().position(|c| c.pap.ends_with(&suffix))
}

/// This action track drives the body. Facial entries may share its first frame but need their own layer.
fn action_body_animation(entries: &[TimelineAnim], mut resolve: impl FnMut(&TimelineAnim) -> Option<usize>) -> Option<(&TimelineAnim, usize)> {
    entries
        .iter()
        .filter(|a| !a.name.starts_with("cfxf_"))
        .filter_map(|a| resolve(a).map(|clip| (a, clip)))
        .min_by_key(|(a, _)| a.frame)
}

fn dur_of(lib: &ClipLib, c: usize) -> f32 {
    lib.get(c).map(|c| c.duration).unwrap_or(0.0)
}

fn find_clip(lib: &ClipLib, pat: &str) -> Option<usize> {
    lib.clips.iter().position(|c| c.name.contains(pat))
}

fn build(mut set: AnimSet, attach: Vec<AttachPoint>, assets: &ModelAssets) -> AnimModel {
    let mut rig = set.rig;
    // a skin made by `skinfit` in proportion-preserving mode carries a marker joint: the model keeps its own bone lengths, so the
    // clips' translations are scaled onto them (docs/tech/skinfit.md) instead of writing the race's lengths over the skin
    let keep_lengths = assets.joints.iter().any(|j| j.name == "xivsim_keep_proportions");
    let race_reference = if keep_lengths { rig.reference.clone() } else { Vec::new() };
    manim::rebase_reference(&mut rig, &assets.joints);
    if keep_lengths {
        for c in set.lib.clips.iter_mut() {
            c.keep_reference_lengths(&race_reference, &rig);
        }
    }
    let reference: Vec<Mat4> = rig.reference_model_space().iter().map(Mat4::from_cols_array).collect();
    let drive: Vec<Drive> = assets
        .joints
        .iter()
        .map(|j| match rig.bone(&j.name) {
            Some(b) => Drive::Bone(b),
            None => match j.ancestors.iter().find_map(|a| rig.bone(a)) {
                Some(b) => Drive::Via(b, reference[b].inverse() * j.rest),
                None => Drive::Rest,
            },
        })
        .collect();
    let roles = Roles::of(&set.lib);
    let overlay = set.overlay;
    let strafe = Strafe { left: find_clip(&set.lib, "_02l_lp"), right: find_clip(&set.lib, "_02r_lp"), back: find_clip(&set.lib, "_01b_lp") };
    let names = Arc::new(BoneNames::new(rig.names.clone()));
    let rest = assets.joints.iter().map(|j| j.rest).collect();
    let mut notes = Vec::new();
    let drawn_drive = set.weapons.as_ref().and_then(|w| drawn_weapon_drive(w, &rig, &reference, &assets.joints, &drive, &mut notes));
    let weapon_anims = weapon_anims(set.weapon_rigs, &assets.joints, &mut notes);
    AnimModel {
        rig,
        weapon_anims,
        lib: set.lib,
        roles,
        overlay,
        strafe,
        drive,
        rest,
        names,
        attach: Arc::new(attach),
        base: set.base,
        borrowed: set.borrowed.into_iter().collect(),
        drawn_drive,
        notes,
        gear: Arc::default(),
        held: assets.held.clone(),
        held_joint: assets.held.iter().map(|h| assets.joints.iter().position(|j| j.name == h.joint)).collect(),
        held_bones: assets.held.iter().map(|h| h.bone_joints.iter().filter_map(|(n, rb)| assets.joints.iter().position(|j| j.name == *n).map(|j| (j, *rb))).collect()).collect(),
    }
}

/// What an instance plays: on its root entity (spawned with the instance).
#[derive(Component)]
pub struct AnimRun {
    pub who: EntityRef,
    pub key: ModelKey,
    /// the model's skeleton id (`m0300`) for the action keys' `[SKL_ID]`; `None` for players
    pub model_id: Option<String>,
    model: Option<Arc<AnimModel>>,
    mixer: Mixer,
    epoch: Option<(u32, u8)>,
    last: Option<(f64, GVec2)>,
    speed: f64,
    vel: (f64, f64),
    moving: bool,
    action: Option<Track>,
    jump: Option<Jump>,
    cast_seen: Option<(u32, u64)>,
    /// phase time the death was seen (-inf: already dead when first seen)
    dead_since: Option<f64>,
    /// weapon drawn: the fight is combat, so a player model plays the battle rows' clips (`cbbm_*`) and holds its weapons
    /// in the hands (the game's `Character+0xd7e` bit 6, reverse-32 / reverse-33 Q3); a monster has no such state
    drawn: bool,
    /// the clips of the battle locomotion / death rows (`[motion.battle]` of the index) in this model's library; `None`
    /// while their timelines load, or for a model without the table
    loco: Option<Locomotion>,
    /// an NPC that died and left the view: this instance plays its death on a root of its own until `until`
    pub ghost: Option<Ghost>,
    logged_clip: Option<usize>,
    /// the attach states (main hand, off hand) an action of this player's put its weapons in (the attach byte of the action's
    /// timeline rows, `Store::action_attach`); the next locomotion row that starts puts them back to the stance's rest states
    held_states: Option<(usize, usize)>,
    pose: Vec<Qs>,
    scratch: Vec<Qs>,
    ms: Vec<[f32; 16]>,
    /// (clip, clip-local time) when this frame's pose is one clip without blend (numeric check)
    single: Option<(usize, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Jump {
    Flight(f64),
    Landing(f64),
}

impl Jump {
    fn advance(previous: Option<Self>, airborne: bool, now: f64, landing_duration: f64) -> Option<Self> {
        match (previous, airborne) {
            (Some(Self::Flight(_)), true) => previous,
            (_, true) => Some(Self::Flight(now)),
            (Some(Self::Flight(_)), false) => Some(Self::Landing(now)),
            (Some(Self::Landing(start)), false) if now < start + landing_duration => previous,
            _ => None,
        }
    }
}

impl AnimRun {
    pub fn new(who: EntityRef, key: ModelKey, model_id: Option<String>) -> AnimRun {
        // the local player's own look (an appearance of the library) fights like a player model
        // (and a shared look of another player, `skinshare`: a key from `FIGURE_OID_BASE` up)
        let own_look = key.npc_oid().is_some_and(super::is_figure_oid);
        let drawn = matches!(key, ModelKey::Player(_)) || own_look;
        AnimRun {
            who,
            key,
            model_id,
            model: None,
            mixer: Mixer::new(FADE_S),
            epoch: None,
            last: None,
            speed: 0.0,
            vel: (0.0, 0.0),
            moving: false,
            action: None,
            jump: None,
            cast_seen: None,
            dead_since: None,
            drawn,
            loco: None,
            ghost: None,
            logged_clip: None,
            held_states: None,
            pose: Vec::new(),
            scratch: Vec::new(),
            ms: Vec::new(),
            single: None,
        }
    }
}

impl AnimRun {
    /// What this instance plays at phase time `now`, as a line of text (the check `XIVSIM_FX_DUMP`, `fx/seektest.rs`): the
    /// current clip with its local time, the one it blends from.
    pub fn dump(&self, now: f64) -> Option<String> {
        let m = self.model.as_ref()?;
        let cur = self.mixer.current?;
        let name = |c: usize| m.lib.get(c).map(|c| c.name.clone()).unwrap_or_default();
        let dur = m.lib.get(cur.clip).map_or(0.0, |c| c.duration);
        let from = self.mixer.previous.map_or(String::new(), |(t, at)| format!(" from {:?} (blend began {:.2})", name(t.clip), at));
        Some(format!("actor {:?} clip {:?} start {:.2} looping {} local {:.2}{from}", self.who, name(cur.clip), cur.start, cur.looping, cur.local_time(now, dur)))
    }
}

/// Facts of the view about one entity this frame.
struct Seen {
    pos: GVec2,
    face: Option<f64>,
    alive: bool,
    full_speed: f64,
    slide_walk: bool,
    /// carries the Sprint status (game status 50): the run is the sprint row's clip
    sprint: bool,
    airborne: bool,
    cast: Option<(u32, u64)>,
}

/// Status id of Sprint (game `Status` sheet row 50, applied by action 3).
const SPRINT_STATUS: u32 = 50;

fn seen(v: &xivsim_sim_core::view::WorldView, who: &EntityRef, ghost: Option<&Ghost>, watch: &DeathWatch) -> Option<Seen> {
    if let Some(g) = ghost {
        // gone from the view: dead, standing where it was last shown
        return Some(Seen { pos: g.pos, face: Some(g.face), alive: false, full_speed: NPC_FULL_SPEED, slide_walk: false, airborne: false, sprint: false, cast: None });
    }
    match who {
        EntityRef::Player(s) => v.players.iter().find(|p| p.slot == *s).map(|p| Seen {
            pos: p.pos,
            face: p.face,
            alive: p.alive,
            full_speed: if p.speed > 0.1 { p.speed } else { NPC_FULL_SPEED },
            slide_walk: p.slide_walk,
            // Compare the same quantized heights on local and network views.
            airborne: p.pilot == xivsim_sim_core::Pilot::Human && {
                let scale = xivsim_session::delta::POS_SCALE;
                (p.y * scale).round() > (xivsim_sim_core::world::FLOOR_Y * scale).round()
            },
            sprint: p.statuses.iter().any(|s| s.sid == SPRINT_STATUS),
            cast: None,
        }),
        EntityRef::Npc(id) => v.npcs.iter().find(|n| n.id == *id).map(|n| Seen {
            pos: n.pos,
            face: Some(n.face),
            // `NpcFx die` (the sim's "this NPC dies now"): the death clip, the NPC stays where it is
            alive: watch.died(*id).is_none(),
            full_speed: NPC_FULL_SPEED,
            slide_walk: false,
            airborne: false,
            sprint: false,
            cast: n.cast.as_ref().map(|c| (c.aid, c.start_tick)),
        }),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cue {
    Action(u32),
    Timeline(u32),
}

impl std::fmt::Display for Cue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Action(id) => write!(f, "action {id}"),
            Self::Timeline(id) => write!(f, "timeline {id}"),
        }
    }
}

/// A live action may arrive before the interpolated view reveals its caster, or while
/// the model is loading. Keep its original phase tick for the first pose of that NPC.
/// This is animation-only. Never re-send an action to the sim, VFX or sound systems.
#[derive(Default)]
struct NpcActionHistory {
    epoch: Option<(Option<u32>, u32, u8)>,
    actions: Vec<(u64, EntityRef, Cue)>,
}

impl NpcActionHistory {
    fn begin_frame(&mut self, epoch: (Option<u32>, u32, u8), tick: u64) {
        if self.epoch != Some(epoch) {
            self.actions.clear();
            self.epoch = Some(epoch);
        }
        let oldest = tick.saturating_sub(xivsim_sim_core::world::RECENT_ACTION_TICKS);
        self.actions.retain(|(at, _, _)| *at >= oldest);
    }

    fn remember(&mut self, events: &[xivsim_sim_core::StampedEvent]) {
        self.actions.extend(action_clips(events).filter(|(_, src, _)| matches!(src, EntityRef::Npc(_))));
    }
}

fn action_clips(events: &[xivsim_sim_core::StampedEvent]) -> impl Iterator<Item = (u64, EntityRef, Cue)> + '_ {
    events.iter().filter_map(|ev| match &ev.ev {
        SimEvent::ActionEffect { src, aid, .. } => Some((ev.phase_tick, *src, Cue::Action(*aid))),
        _ => ev.ev.npc_timeline().map(|(id, row)| (ev.phase_tick, EntityRef::Npc(id), Cue::Timeline(row))),
    })
}

/// Reusable pose storage. A seek or a disappearing actor cannot leave a pose in the published map.
#[derive(Default)]
pub struct PoseBuffers {
    history: NpcActionHistory,
    bones: Vec<Vec<Mat4>>,
    joints: Vec<Mat4>,
    local: Vec<Qs>,
    world: Vec<[f32; 16]>,
}

/// Chooses, samples and writes this frame's pose of every animated instance; publishes [`ActorPoses`].
#[allow(clippy::too_many_arguments)]
pub fn animate(
    mut commands: Commands,
    shown: Res<Shown>,
    watch: Res<DeathWatch>,
    mut models: ResMut<Models>,
    mut poses: ResMut<ActorPoses>,
    mut buffers: Local<PoseBuffers>,
    mut runs: Query<(Entity, &mut AnimRun, &mut JointPose, &ChildOf, Option<&mut EmissionPlayer>)>,
    tfs: Query<&Transform>,
    vis: Query<&Visibility>,
) {
    let models = &mut *models;
    let store = &mut models.anims;
    store.receive(&models.states);
    let buffers = &mut *buffers;
    buffers.bones.extend(poses.0.drain().map(|(_, p)| p.bones));
    let Some(v) = &shown.view else { return };
    let forced = held_override();
    let check_pose = std::env::var_os("XIVSIM_POSE_CHECK").is_some();
    let now = (v.phase_tick as f64 + shown.tick.fract()) / 60.0;
    let epoch = (shown.seek_epoch, v.phase);
    buffers.history.begin_frame((shown.run_id, shown.seek_epoch, v.phase), v.phase_tick);
    for (e, mut run, mut jp, child_of, emission) in runs.iter_mut() {
        let run = &mut *run;
        if run.model.is_none() {
            run.model = store.ready(&run.key);
        }
        if let Some(g) = run.ghost {
            // a removed NPC's corpse: gone after its linger, a seek or a phase change
            if now >= g.until || g.epoch != epoch {
                info!("XIVSIM_ANIM_PLAY t={now:.2} ghost {:?} gone (until {:.2}{})", run.who, g.until, if g.epoch != epoch { ", seek / phase change" } else { "" });
                commands.entity(child_of.parent()).despawn();
                continue;
            }
        }
        // Time stop (R18): a player and every NPC the stop does not exempt keep the pose they had when it began: their clock
        // stands at its start for the whole window (a function of the sim's time, so pause, speed and seeks follow).
        let now = match (v.held(), &run.who) {
            (Some(stop), EntityRef::Player(_)) => stop.from as f64 / 60.0,
            (Some(stop), EntityRef::Npc(id)) if v.npcs.iter().any(|n| n.id == *id && !stop.exempt.contains(&n.key)) => stop.from as f64 / 60.0,
            _ => now,
        };
        let Some(m) = run.model.clone() else { continue };
        let Some(s) = seen(v, &run.who, run.ghost.as_ref(), &watch) else { continue };
        if run.drawn && run.loco.is_none() {
            run.loco = store.locomotion(&m.lib);
            if let Some(l) = &run.loco {
                let nm = |c: Option<usize>| c.and_then(|i| m.lib.get(i)).map(|c| c.name.clone()).unwrap_or_else(|| "-".into());
                say(
                    &mut store.said,
                    format!(
                        "{}: battle rows -> idle {} walk {} / {} / {} / {} run {} / {} / {} sprint {} dead {} dead pose {}",
                        run.key,
                        nm(l.idle),
                        nm(l.walk[0]),
                        nm(l.walk[1]),
                        nm(l.walk[2]),
                        nm(l.walk[3]),
                        nm(l.run[0]),
                        nm(l.run[1]),
                        nm(l.run[2]),
                        nm(l.sprint),
                        nm(l.dead),
                        nm(l.dead_pose)
                    ),
                );
            }
        }
        let fresh = run.epoch != Some(epoch);
        // after a jump the state handed over carries the actions of its last seconds (`WorldView::recent_actions`): the one whose
        // animation is still going is played from where it stands. (Not at a plain phase change: the list is the jump's.)
        let jumped = fresh && run.epoch.is_none_or(|e| e.0 != epoch.0);
        if fresh {
            // seek or phase change: one-shot state dropped, everything rebuilt from this view
            run.epoch = Some(epoch);
            run.dead_since = None;
            run.jump = None;
            run.mixer.reset();
            run.action = None;
            run.last = None;
            run.speed = 0.0;
            run.moving = false;
        }
        if let Some(g) = run.ghost {
            // the collapse starts when it died, not when the ghost was first drawn
            run.dead_since.get_or_insert(g.died);
        }
        // ground speed on sim time
        let mut frame_dt = 0.0;
        if let Some((t0, p0)) = run.last {
            let dt = now - t0;
            if dt > 1e-6 {
                frame_dt = dt;
                let (dx, dz) = (s.pos.x - p0.x, s.pos.z - p0.z);
                let d = (dx * dx + dz * dz).sqrt();
                if d < TELEPORT_Y {
                    let a = (dt / SPEED_TAU).min(1.0);
                    run.speed += (d / dt - run.speed) * a;
                    run.vel.0 += (dx / dt - run.vel.0) * a;
                    run.vel.1 += (dz / dt - run.vel.1) * a;
                }
                run.last = Some((now, s.pos));
            } else if dt < 0.0 {
                run.last = Some((now, s.pos));
            }
        } else {
            run.last = Some((now, s.pos));
        }
        run.moving = if run.moving { run.speed > MOVE_OFF * s.full_speed } else { run.speed > MOVE_ON * s.full_speed };
        // actions of this frame
        let replay: &[xivsim_sim_core::StampedEvent] = if jumped { &v.recent_actions } else { &[] };
        // Full views contain the actions up to the last seek. Frame deltas do not refresh that
        // list, so a newly attached NPC also needs the live actions of the intervening frames.
        let missed = if fresh && matches!(run.who, EntityRef::Npc(_)) { buffers.history.actions.as_slice() } else { &[] };
        for (tick, src, cue) in action_clips(replay).chain(missed.iter().copied()).chain(action_clips(&shown.events)) {
            if src != run.who {
                continue;
            }
            // the weapons' attach state of the action's timelines, whether or not a clip plays (the rule is the client's at the start of a timeline)
            let tmb = match cue {
                Cue::Action(aid) => {
                    if let (true, Some(states)) = (run.drawn, store.action_states(aid)) {
                        if run.held_states != Some(states) {
                            info!("XIVSIM_ANIM_ATTACH t={now:.2} {:?} {cue}: weapons -> states {states:?}", run.who);
                        }
                        run.held_states = Some(states);
                    }
                    store.timeline(aid, Which::End, run.model_id.as_deref())
                }
                Cue::Timeline(row) => run.key.npc_oid().and_then(|oid| store.npc_timelines.get(&(oid, row))).cloned(),
            };
            let Some(tmb) = tmb else {
                say(&mut store.said, format!("{}: {cue}: no timeline in the index", run.key));
                continue;
            };
            // Direct timelines may carry only sound, VFX and visibility.
            if matches!(cue, Cue::Timeline(_)) && store.timelines.get(&tmb).is_some_and(Vec::is_empty) {
                continue;
            }
            let Some(entries) = store.timelines.get(&tmb).filter(|entries| !entries.is_empty()) else {
                say(&mut store.said, format!("{}: {cue}: {tmb} has no animation entry (or is not read yet)", run.key));
                continue;
            };
            let key = timeline_key(&tmb);
            let Some((a, c)) = action_body_animation(entries, |entry| resolve_timeline_clip(&m.lib, key, &entry.name)) else {
                say(&mut store.said, format!("{}: {cue}: no body clip of {tmb} in the model's paps", run.key));
                continue;
            };
            let start = tick as f64 / 60.0 + a.frame as f64 / TMB_FPS;
            run.action = Some(Track { clip: c, start, looping: false });
            info!("XIVSIM_ANIM_PLAY t={now:.2} {:?} {cue} clip {} from t={start:.2} ({:.2} s)", run.who, a.name, dur_of(&m.lib, c));
            say(&mut store.said, format!("{}: {cue} -> {} ({}) at +{} frames", run.key, a.name, m.lib.clips[c].pap, a.frame));
        }
        // what plays now
        let lib = &m.lib;
        let dur = |c: usize| lib.get(c).map(|c| c.duration as f64).unwrap_or(0.0);
        let mut want: Option<Track> = None;
        if let Some(a) = run.action {
            if now >= a.start + dur(a.clip) {
                run.action = None;
            } else if now >= a.start {
                want = Some(a);
            }
        }
        // death: seen happening -> the collapse from that moment; already dead when first seen (seek, spawn) -> its end
        if s.alive {
            run.dead_since = None;
        } else if run.dead_since.is_none() {
            run.dead_since = Some(if fresh { f64::NEG_INFINITY } else { now });
            info!("XIVSIM_ANIM_PLAY t={now:.2} {:?} death at ({:.1}, {:.1})", run.who, s.pos.x, s.pos.z);
        }
        if want.is_none() && !s.alive {
            let since = run.dead_since.unwrap_or(now);
            // NPCs without a locomotion table can still have the battle death clips in their resident PAP.
            // Prefer those exact names before the generic contents-action fallback.
            let npc_battle = matches!(&run.who, EntityRef::Npc(_));
            let npc_death = npc_battle.then(|| lib.by_name("cbbm_ded")).flatten();
            let npc_dead_pose = npc_battle.then(|| lib.by_name("cbbm_dedpose")).flatten();
            let death = run.loco.as_ref().and_then(|l| l.dead).or(npc_death).or(m.roles.death);
            let dead_pose = run.loco.as_ref().and_then(|l| l.dead_pose).or(npc_dead_pose).or(m.roles.dead_pose);
            want = match (death, dead_pose) {
                (Some(d), _) if now < since + dur(d) || dead_pose.is_none() => {
                    Some(Track { clip: d, start: if since.is_finite() { since } else { -1.0e6 }, looping: false })
                }
                (_, Some(p)) => {
                    let start = match npc_death {
                        Some(d) if death == Some(d) && npc_dead_pose == Some(p) && since.is_finite() => since + dur(d),
                        _ => 0.0,
                    };
                    Some(Track { clip: p, start, looping: true })
                }
                _ => {
                    say(&mut store.said, format!("{}: no death clip in the model's paps: a dead actor keeps its idle", run.key));
                    None
                }
            };
        }
        if want.is_none() {
            if let Some((aid, start_tick)) = s.cast {
                want = cast_track(store, &m, &run.key, run.model_id.as_deref(), aid, start_tick as f64 / 60.0, now);
                if run.cast_seen != s.cast {
                    // the end timeline as this model plays it, read before the action lands
                    let _ = store.timeline(aid, Which::End, run.model_id.as_deref());
                    let clip = want.map(|t| lib.clips[t.clip].name.clone()).unwrap_or_else(|| "-".into());
                    info!("XIVSIM_ANIM_PLAY t={now:.2} {:?} cast {aid} from t={:.2}: {clip}", run.who, start_tick as f64 / 60.0);
                }
            }
        }
        run.cast_seen = s.cast;
        // A pack can play one visual clip at the start of a model state. The record's tick keeps playback
        // reproducible after a seek or a late model load. A state carried over from a previous phase only loops.
        let state = model_state_record(v, &run.who);
        let state_entry = state.filter(|r| r.phase == v.phase).and_then(|r| {
            let entry = store.model_state_entries.get(&(run.key.npc_oid()?, r.state))?;
            let clip = lib.clips.iter().position(|c| c.pap == entry.pap && c.name == entry.clip)?;
            Some(Track { clip, start: r.tick as f64 / 60.0, looping: false })
        });
        if want.is_none() && s.alive {
            want = state_entry.filter(|t| t.start <= now && now < t.start + dur(t.clip));
        }
        // The weapon-specific move_a PAP contains the three battle jump clips.
        // Advance even while an action owns the pose so it cannot delay landing.
        if s.alive && (s.airborne || run.jump.is_some()) {
            let clips = |names: [&str; 3]| {
                let [up, air, down] = names.map(|name| lib.by_name(name));
                Some((up?, air?, down?))
            };
            let battle = ["cbbm_jump_1", "cbbm_jump_2", "cbbm_jump_3"];
            let normal = ["cbnm_jump_1", "cbnm_jump_2", "cbnm_jump_3"];
            if let Some((up, air, down)) = clips(battle).or_else(|| clips(normal)) {
                run.jump = Jump::advance(run.jump, s.airborne, now, dur(down));
                if want.is_none() {
                    want = run.jump.map(|jump| match jump {
                        Jump::Flight(start) if now < start + dur(up) => Track { clip: up, start, looping: false },
                        Jump::Flight(start) => Track { clip: air, start: start + dur(up), looping: false },
                        Jump::Landing(start) => Track { clip: down, start, looping: false },
                    });
                }
            }
        } else {
            run.jump = None;
        }
        // The three PAP sections are consecutive. Do not cross-fade through
        // the short takeoff or delay the impact by a locomotion blend.
        run.mixer.fade = if run.jump.is_some() && run.action.is_none() { 0.0 } else { FADE_S };
        // playback rate of a locomotion clip (reverse-31 §1, §5): R = clamp(S / (a x scale), lo, hi), S the actual ground
        // speed, a the authored speed of the mode (player rows 20101..21801: run 6.0, walk 2.4 y/s), lo 0.66, hi 2.0
        let mut rate = None;
        if want.is_none() && run.moving {
            if run.drawn {
                let a = if s.slide_walk { PLAYER_WALK_SPEED } else { PLAYER_RUN_SPEED };
                let scale = tfs.get(e).map(|t| t.scale.x as f64).unwrap_or(1.0);
                rate = Some((run.speed / (a * scale)).clamp(RATE_LO, RATE_HI));
            }
            let r = &m.roles;
            // the family the game picks: walk when forced to march (the walk mode), else run; sprint with the Sprint status.
            // A model with the battle rows' clips plays those, any other the clips found by name pattern.
            let (fwd, left, right, back) = match &run.loco {
                Some(l) if s.slide_walk => (l.walk[0], l.walk[1], l.walk[2], l.walk[3]),
                Some(l) => (if s.sprint { l.sprint.or(l.run[0]) } else { l.run[0] }, l.run[1], l.run[2], l.walk[3]),
                None => (None, None, None, None),
            };
            let forward = fwd.or(if s.slide_walk { r.walk.or(r.run) } else { r.run.or(r.walk) });
            let mut clip = forward;
            if let (Some(face), EntityRef::Player(_)) = (s.face, &run.who) {
                let mb = bearing_of(GVec2::new(run.vel.0, run.vel.1));
                let rel = (mb - face + 540.0).rem_euclid(360.0) - 180.0;
                clip = if rel.abs() <= 45.0 {
                    forward
                } else if rel.abs() >= 135.0 {
                    back.or(m.strafe.back).or(forward)
                } else if rel > 0.0 {
                    right.or(m.strafe.right).or(forward)
                } else {
                    left.or(m.strafe.left).or(forward)
                };
            }
            want = clip.map(|c| Track { clip: c, start: 0.0, looping: true });
        }
        if want.is_none() {
            // the model state the scripts set (`model_state`, the game's `SetModelState`): its clip replaces the rest
            let clip = state.and_then(|r| clip_of_state(&store.model_states, lib, r.state));
            want = clip.map(|c| Track { clip: c, start: state_entry.map_or(0.0, |t| t.start + dur(t.clip)), looping: true });
        }
        if want.is_none() {
            want = run.loco.as_ref().and_then(|l| l.idle).or(m.roles.idle).map(|c| Track { clip: c, start: 0.0, looping: true });
        }
        if let Some(t) = want {
            // a state clip (idle / locomotion loop from time 0) stays the current one although its start was moved by the
            // playback rate below; everything else is switched to by `Mixer::set` as before
            let state_clip = t.looping && t.start == 0.0;
            let same = state_clip && run.mixer.current.is_some_and(|c| c.clip == t.clip && c.looping && c.start <= 0.0);
            if !same {
                run.mixer.set(t, now);
                if state_clip {
                    // a locomotion row starts: its own attach byte puts the weapons back to the stance's rest states
                    run.held_states = None;
                }
            }
        }
        if let Some(cur) = run.mixer.current {
            // Trace the players' battle clips and the death clips chosen for NPCs.
            if (run.drawn || !s.alive) && run.logged_clip != Some(cur.clip) {
                run.logged_clip = Some(cur.clip);
                let n = lib.get(cur.clip).map(|c| c.name.as_str()).unwrap_or("?");
                debug!("XIVSIM_ANIM_CLIP t={now:.2} {:?} {n}{}", run.who, rate.map(|r| format!(" rate {r:.2}")).unwrap_or_default());
            }
        }
        if let (Some(r), Some(cur)) = (rate, run.mixer.current.as_mut()) {
            // the clip advances R times faster than the sim clock: its start moves back by dt x (R - 1)
            if cur.looping && cur.start <= 0.0 {
                cur.start -= frame_dt * (r - 1.0);
            }
        }
        let rest_attach = forced.unwrap_or_else(|| run.held_states.unwrap_or_else(|| store.rest_states(true)));
        if let Some(mut player) = emission {
            player.set_time(forced.map_or(run.drawn, |s| s.0 == 0), now);
        }
        let held_now;
        {
            let AnimRun { mixer, pose, scratch, ms, single, key, drawn, .. } = &mut *run;
            if let Err(err) = mixer.pose(now, lib, &m.rig, Root::RemoveHorizontal, pose, scratch) {
                say(&mut store.said, format!("{key}: sampling: {err}"));
            }
            let local = |c: Track| c.local_time(now, lib.get(c.clip).map(|x| x.duration).unwrap_or(0.0));
            *single = match (mixer.current, mixer.previous) {
                (Some(c), None) => Some((c.clip, local(c))),
                (Some(c), Some((_, from))) if now - from >= mixer.fade => Some((c.clip, local(c))),
                _ => None,
            };
            // parts overlay: each clip writes only the bones it drives, over whatever the state clips left there
            for &c in &m.overlay {
                let Some(clip) = lib.get(c) else { continue };
                let t = Track { clip: c, start: 0.0, looping: true }.local_time(now, clip.duration);
                if let Err(err) = clip.sample_into(t, &m.rig, Root::RemoveHorizontal, pose) {
                    say(&mut store.said, format!("{key}: overlay sampling: {err}"));
                }
            }
            m.rig.model_space(pose, ms);
            // joints: model-space matrices, placed by `xivsim_render::model::cpu::write_joints` after propagation
            let rest = |i: usize| m.rest.get(i).copied().unwrap_or(Mat4::IDENTITY);
            // weapons in the hands while the weapon is drawn (the plain drive keeps the sheathed capture)
            let drive = if *drawn { m.drawn_drive.as_ref().unwrap_or(&m.drive) } else { &m.drive };
            // built aside and written only when it differs: a standing actor (a paused fight) keeps the pose component unchanged,
            // so the joint writer and the skinning that read its change flag have nothing to redo
            let mut pose_now = std::mem::take(&mut buffers.joints);
            pose_now.clear();
            pose_now.extend(drive.iter().enumerate().map(|(i, d)| match d {
                Drive::Bone(b) => Mat4::from_cols_array(&ms[*b]),
                Drive::Via(b, off) => Mat4::from_cols_array(&ms[*b]) * *off,
                Drive::Rest => rest(i),
            }));
            // held weapons (assembled humans): the attach state of the stance the locomotion rows belong to; a monster-like NPC
            // human keeps the hands (it has no player battle rows)
            let states = if *drawn { rest_attach } else { (0, 0) };
            held_now = place_held(&m, ms, states, *drawn, now, &mut pose_now);
            if *drawn {
                for w in &m.weapon_anims {
                    buffers.local.clone_from(&w.rig.reference);
                    let t = Track { clip: 0, start: 0.0, looping: true }.local_time(now, w.clip.duration);
                    if w.clip.sample_into(t, &w.rig, Root::Keep, &mut buffers.local).is_err() {
                        continue;
                    }
                    let wms = &mut buffers.world;
                    w.rig.model_space(&buffers.local, wms);
                    let root_world = pose_now[w.root.0] * Mat4::from_cols_array(&wms[w.root.1]).inverse();
                    for (j, b) in &w.joints {
                        pose_now[*j] = root_world * Mat4::from_cols_array(&wms[*b]);
                    }
                }
            }
            if jp.0 != pose_now {
                std::mem::swap(&mut jp.0, &mut pose_now);
            }
            buffers.joints = pose_now;
            // `XIVSIM_POSE_CHECK=1`: height of the joints' bounding box (model space, before the draw scale) in the pose vs at rest
            if check_pose {
                // stretch: length of the leg chain (hip, knee, ankle) and of the spine chain (pelvis .. head) in the pose
                // over the same at rest; bending changes the height but never these lengths (1.000 = not stretched)
                let rrest = m.rig.reference_model_space();
                let chain = |names: &[&str], at: &dyn Fn(usize) -> [f32; 16]| {
                    let p: Vec<Vec3> = names.iter().filter_map(|n| m.rig.bone(n)).map(|b| Vec3::new(at(b)[12], at(b)[13], at(b)[14])).collect();
                    p.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>()
                };
                let legs = ["j_asi_a_l", "j_asi_b_l", "j_asi_c_l"];
                let spine = ["j_kosi", "j_sebo_a", "j_sebo_b", "j_sebo_c", "j_kubi", "j_kao"];
                let (lp, lr) = (chain(&legs, &|b| ms[b]), chain(&legs, &|b| rrest[b]));
                let (sp, sr) = (chain(&spine, &|b| ms[b]), chain(&spine, &|b| rrest[b]));
                static SEEN: std::sync::Mutex<BTreeSet<String>> = std::sync::Mutex::new(BTreeSet::new());
                let cname = mixer.current.and_then(|c| lib.get(c.clip)).map(|c| c.name.clone()).unwrap_or_default();
                if SEEN.lock().unwrap_or_else(|e| e.into_inner()).insert(format!("{key}:{cname}")) {
                    info!("XIVSIM_POSE_CHECK {key} clip {cname}: leg chain {lp:.3} / rest {lr:.3} = {:.3}; spine chain {sp:.3} / rest {sr:.3} = {:.3}", lp / lr, sp / sr);
                }
            }
        }
        // the published pose
        let root = tfs.get(child_of.parent()).map(|t| t.to_matrix()).unwrap_or(Mat4::IDENTITY);
        let inst = tfs.get(e).map(|t| t.to_matrix()).unwrap_or(Mat4::IDENTITY);
        let clip_name = |t: Option<Track>| t.and_then(|t| lib.get(t.clip)).map(|c| c.name.clone());
        let mut bones = buffers.bones.pop().unwrap_or_default();
        bones.clear();
        bones.extend(run.ms.iter().map(Mat4::from_cols_array));
        poses.0.insert(
            run.who,
            ActorPose {
                model_to_world: root * inst,
                scale: tfs.get(e).map(|t| t.scale.x).unwrap_or(1.0),
                names: m.names.clone(),
                bones,
                attach: m.attach.clone(),
                gear: m.gear.clone(),
                held: Arc::new(held_now),
                drawn: !vis.get(e).is_ok_and(|v| *v == Visibility::Hidden),
                clips: (clip_name(run.mixer.current), clip_name(run.mixer.previous.map(|p| p.0))),
            },
        );
    }
    // Record after the loop so an actor attached in this frame sees its action exactly once.
    buffers.history.remember(&shown.events);
}

/// Model viewer: an instance of `key` that plays one clip.
#[derive(Component)]
pub struct ViewerAnim(pub ModelKey);

/// Model viewer options: `--anim <clip name>` (else the model's idle), `--anim-t <s>` (frozen at that clip time; else
/// looping on real time).
#[derive(Resource, Clone, Default)]
pub struct ViewerClip {
    pub clip: Option<String>,
    pub at: Option<f64>,
}

pub fn viewer_animate(
    mut models: ResMut<Models>, vc: Res<ViewerClip>, real: Res<Time<Real>>,
    mut studio: Option<ResMut<crate::game::studio::motion::Motion>>,
    mut q: Query<(&ViewerAnim, &mut JointPose, Option<&mut EmissionPlayer>)>,
) {
    let models = &mut *models;
    let store = &mut models.anims;
    store.receive(&models.states);
    let (mut pose, mut ms) = (Vec::new(), Vec::new());
    for (va, mut jp, emission) in &mut q {
        let Some(m) = store.ready(&va.0) else { continue };
        let gesture = studio.as_deref_mut().and_then(|motion| {
            // The lobby targets the root-relative EID markers, independent of
            // bounding boxes that would include a long staff, hair or a hat.
            motion.camera_targets = match models.states.get(&va.0) {
                Some(super::ModelState::Ready(a)) => {
                    let height = |id| m.attach.iter().find(|p| p.id == id && p.bone == "n_root")
                        .map(|p| a.scale * p.local.w_axis.y).filter(|y| y.is_finite() && *y > 0.0);
                    height(48).zip(height(51)).map(|(body, face)| [body, face])
                }
                _ => None,
            };
            motion.sample(real.delta_secs_f64(), |n| m.lib.get(m.lib.by_name(n)?).map(|c| c.duration))
        });
        let name = gesture.map(|(name, _)| name).or(vc.clip.as_deref());
        let clip = name.and_then(|n| m.lib.by_name(n)).or(m.roles.idle);
        let Some(c) = clip.and_then(|c| m.lib.get(c)) else { continue };
        let t = match vc.at.or_else(|| gesture.map(|(_, at)| f64::from(at))) {
            Some(t) => t as f32,
            None => Track { clip: 0, start: 0.0, looping: true }.local_time(real.elapsed_secs_f64(), c.duration),
        };
        say(&mut store.said, format!("viewer {}: clip {} ({:.2} s){}", va.0, c.name, c.duration, vc.at.map(|t| format!(" at t={t}")).unwrap_or_default()));
        pose.clear();
        pose.extend_from_slice(&m.rig.reference);
        let _ = c.sample_into(t, &m.rig, Root::RemoveHorizontal, &mut pose);
        m.rig.model_space(&pose, &mut ms);
        jp.0 = m
            .drive
            .iter()
            .enumerate()
            .map(|(i, d)| match d {
                Drive::Bone(b) => Mat4::from_cols_array(&ms[*b]),
                Drive::Via(b, off) => Mat4::from_cols_array(&ms[*b]) * *off,
                Drive::Rest => m.rest.get(i).copied().unwrap_or(Mat4::IDENTITY),
            })
            .collect();
        // the viewer shows a character out of combat (the `normal` rows' attach byte: sheathed); `XIVSIM_HELD_STATE=drawn|sheathed`
        // forces a state (checks of the weapons' placement)
        let forced = held_override();
        let states = forced.unwrap_or_else(|| store.rest_states(false));
        let time = vc.at.map_or_else(|| real.elapsed_secs_f64(), |v| v as f64);
        let drawn = forced.is_some_and(|s| s.0 == 0);
        if let Some(mut player) = emission { player.set_time(drawn, time); }
        place_held(&m, &ms, states, drawn, time, &mut jp.0);
    }
}

/// The cast clip of action `aid` at `now`: the start entry of its `tmb_start` once from the cast start, then its loop.
fn cast_track(store: &mut AnimStore, m: &AnimModel, key: &ModelKey, model_id: Option<&str>, aid: u32, cast_start: f64, now: f64) -> Option<Track> {
    let tmb = store.timeline(aid, Which::Start, model_id)?;
    let Some(a) = store.first_anim(&tmb).cloned() else {
        say(&mut store.said, format!("{key}: cast {aid}: {tmb} has no animation entry (or is not read yet)"));
        return None;
    };
    let start = resolve_timeline_clip(&m.lib, timeline_key(&tmb), &a.name);
    let looped = cast_loop_name(&a.name).and_then(|n| m.lib.by_name(&n));
    let t0 = cast_start + a.frame as f64 / TMB_FPS;
    let pick = match (start, looped) {
        (Some(s), Some(l)) => {
            let d = m.lib.get(s).map(|c| c.duration as f64).unwrap_or(0.0);
            if now < t0 + d { Some(Track { clip: s, start: t0, looping: false }) } else { Some(Track { clip: l, start: t0 + d, looping: true }) }
        }
        (Some(s), None) => Some(Track { clip: s, start: t0, looping: false }),
        (None, Some(l)) => Some(Track { clip: l, start: t0, looping: true }),
        (None, None) => None,
    };
    let nm = |c: Option<usize>| c.and_then(|i| m.lib.get(i)).map(|c| c.name.clone()).unwrap_or_else(|| "-".into());
    say(&mut store.said, format!("{key}: cast {aid} ({tmb} entry {}): start {} loop {}", a.name, nm(start), nm(looped)));
    pick
}

/// Numeric check of the GPU path (`XIVSIM_ANIM_CHECK=1`): once per (model, clip), the joint matrices Bevy skins with
/// (propagated `GlobalTransform` of each joint relative to the instance root) against
/// `xivsim_xivformats::anim::Clip::sample_local` + `model_space` on the base skeleton at the same clip time.
pub fn check_pose(
    mut done: Local<HashSet<(String, usize)>>,
    runs: Query<(Entity, &AnimRun, &ModelJoints)>,
    gts: Query<&GlobalTransform>,
) {
    use xivsim_xivformats::anim::{model_space, Clip as FClip, RootMotion};
    for (e, run, joints) in &runs {
        let Some(m) = &run.model else { continue };
        let Some((clip, t)) = run.single else { continue };
        let tag = (run.key.to_string(), clip);
        if done.contains(&tag) {
            continue;
        }
        let (Some(base), Some(c)) = (&m.base, m.lib.get(clip)) else { continue };
        let Ok(fclip) = FClip::new(c.binding()) else { continue };
        let Ok(local) = fclip.sample_local(base, t, RootMotion::RemoveHorizontal) else { continue };
        let fms = model_space(base, &local);
        let Ok(root) = gts.get(e) else { continue };
        let inv = root.to_matrix().inverse();
        if m.borrowed.contains(&c.pap) {
            // a pap made for another race's skeleton: its track indices are not the base skeleton's
            continue;
        }
        let (mut worst, mut at, mut n) = (0.0f32, String::new(), 0);
        // what a `Transform` (no shear) can hold of the reference matrices: the part of the error that is not sampling
        let mut shear = 0.0f32;
        for (i, (name, je)) in joints.iter().enumerate() {
            if !matches!(m.drive.get(i), Some(Drive::Bone(_))) {
                continue;
            }
            let (Some(b), Ok(g)) = (base.bone_index(name), gts.get(je)) else { continue };
            let gpu = inv * g.to_matrix();
            let want = Mat4::from_cols_array(&fms[b]);
            let err = (gpu - want).to_cols_array().iter().fold(0.0f32, |a, x| a.max(x.abs()));
            let held = Transform::from_matrix(want).to_matrix();
            shear = shear.max((held - want).to_cols_array().iter().fold(0.0f32, |a, x| a.max(x.abs())));
            n += 1;
            if err > worst {
                worst = err;
                at = name.to_string();
            }
        }
        if n == 0 {
            continue;
        }
        done.insert(tag);
        info!("XIVSIM_ANIM_CHECK {} clip {} t={t:.3}: {n} joints, GPU-path joint matrices vs xivformats sampling max abs {worst:.2e} (at {at}); a Transform holds those reference matrices to {shear:.2e}", run.key, c.name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jump_uses_sim_time_and_can_restart_during_landing() {
        let flight = Jump::advance(None, true, 1.0, 0.3);
        assert_eq!(Jump::advance(flight, true, 1.4, 0.3), Some(Jump::Flight(1.0)));
        let landing = Jump::advance(flight, false, 1.7, 0.3);
        assert_eq!(Jump::advance(landing, false, 1.7, 0.3), Some(Jump::Landing(1.7)));
        assert_eq!(Jump::advance(landing, true, 1.8, 0.3), Some(Jump::Flight(1.8)));
        assert_eq!(Jump::advance(landing, false, 2.1, 0.3), None);
    }

    #[test]
    fn action_uses_the_earliest_resolvable_body_entry() {
        let entry = |name: &str, frame| TimelineAnim { magic: "C010".into(), frame, duration: 60, name: name.into() };
        let entries = [
            entry("cfxf_scowl", 0),
            entry("cbbm_missing", 0),
            entry("cbbm_later", 12),
            entry("cbbm_sp02", 0),
        ];
        let resolve = |a: &TimelineAnim| match a.name.as_str() {
            "cfxf_scowl" => Some(1),
            "cbbm_later" => Some(2),
            "cbbm_sp02" => Some(3),
            _ => None,
        };
        let (anim, clip) = action_body_animation(&entries, resolve).unwrap();
        assert_eq!((anim.name.as_str(), anim.frame, clip), ("cbbm_sp02", 0, 3));
        assert!(action_body_animation(&entries[..2], resolve).is_none());
    }

    /// The index's `[model_state]` table gives the rows of the game's `ModelState` sheet (type 1 replaces the rest, type 2 loops, row 0
    /// and a row the table does not hold play the normal rest); a model without the state's pap shows the normal rest too.
    #[test]
    fn model_state_rows_come_from_the_index_and_state_zero_is_the_normal_rest() {
        let root: toml::Table = toml::from_str(
            "[model_state.\"4\"]\ntype = 1\ntimeline = \"idle_sp/idle_sp_1\"\n[model_state.\"28\"]\ntype = 2\ntimeline = \"idle_sp/idle_sp_2\"\n[model_state.\"x\"]\ntype = 1\ntimeline = \"a\"\n",
        )
        .unwrap();
        let table = super::super::index::GameIndex::from_root(root).model_states();
        assert_eq!(table.len(), 2, "a key that is not a number is skipped");
        assert_eq!(table.get(&4), Some(&(1, "idle_sp/idle_sp_1".to_string())));
        assert_eq!(table.get(&28), Some(&(2, "idle_sp/idle_sp_2".to_string())));
        let lib = ClipLib::default();
        for state in [0u16, 4, 28, 99] {
            assert_eq!(clip_of_state(&table, &lib, state), None, "state {state}: no clip in an empty library");
        }
        assert!(super::super::index::GameIndex::from_root(toml::Table::new()).model_states().is_empty(), "an index without the table");
    }

    fn state(bone: &str, scale: f32, position: [f32; 3], euler: [f32; 3]) -> AttachState {
        AttachState { bone: bone.into(), scale, position, euler }
    }

    #[test]
    fn rest_states_follow_the_attach_byte_of_the_stance() {
        // the game's bytes: battle rows 1 (drawn), normal rows 2 (sheathed); no table: the weapons stay in the hands
        let mut s = AnimStore::default();
        assert_eq!((s.rest_states(true), s.rest_states(false)), ((0, 0), (0, 0)));
        let one = |b: u8| BTreeMap::from([("idle".to_string(), b), ("run".to_string(), b)]);
        s.set_motion_attach(&one(1), &one(2));
        assert_eq!((s.rest_states(true), s.rest_states(false)), ((0, 0), (1, 1)));
        // a table the game does not map (0) leaves them where they were: the hands
        s.set_motion_attach(&one(0), &one(0));
        assert_eq!((s.rest_states(true), s.rest_states(false)), ((0, 0), (0, 0)));
    }

    #[test]
    fn the_index_gives_the_attach_bytes_and_tolerates_their_absence() {
        let root: toml::Table = toml::from_str("[motion_attach.battle]\nidle = 1\nrun = 1\n[motion_attach.normal]\nidle = 2\n").unwrap();
        let ix = super::super::index::GameIndex::from_root(root);
        assert_eq!(ix.motion_attach("battle").get("idle"), Some(&1));
        assert_eq!(ix.motion_attach("normal").get("idle"), Some(&2));
        assert!(super::super::index::GameIndex::from_root(toml::Table::new()).motion_attach("battle").is_empty());
    }

    /// An action puts the weapons in the state of the attach byte of its timeline rows (the end row's last), a byte without a state or an
    /// unknown action leaves them; the table is read from `[motion_attach.action."<id>"]`.
    #[test]
    fn an_action_sets_the_weapon_states_from_the_attach_byte_of_its_rows() {
        let root: toml::Table = toml::from_str("[motion_attach.action.\"3\"]\nstart = 0\nend = 0\n[motion_attach.action.\"7\"]\nstart = 2\n[motion_attach.action.\"8\"]\nstart = 2\nend = 1\n").unwrap();
        let ix = super::super::index::GameIndex::from_root(root);
        let table = ix.action_attach();
        assert_eq!(table.get(&7), Some(&(Some(2), None)));
        assert!(ix.motion_attach("battle").is_empty() && ix.motion_attach("action").is_empty());
        let mut s = AnimStore::default();
        assert_eq!(s.action_states(7), None, "no table: nothing changes");
        s.set_action_attach(table);
        assert_eq!(s.action_states(3), None, "bytes 0 leave the state");
        assert_eq!(s.action_states(7), Some((1, 1)), "start byte 2 = sheathed");
        assert_eq!(s.action_states(8), Some((0, 0)), "the end row's byte comes last");
        assert_eq!(s.action_states(99), None);
        assert!(super::super::index::GameIndex::from_root(toml::Table::new()).action_attach().is_empty());
    }

    #[test]
    fn held_weapon_takes_the_pose_of_its_state_and_hides_on_a_zero_scale() {
        use xivsim_render::model::{HeldFrame, HeldPose};
        let pose = |bone: &str, x: f32, hidden: bool| Some(HeldPose { bone: bone.into(), local: Mat4::from_translation(Vec3::new(x, 0.0, 0.0)), hidden });
        let h = HeldFrame {
            set: 401,
            off_hand: false,
            bone: "n_buki_r".into(),
            local: Mat4::IDENTITY,
            hidden: false,
            joint: "held:1".into(),
            states: Arc::new(vec![pose("n_buki_r", 1.0, false), pose("j_buki_sebo_r", 2.0, false), None, None, None, pose("n_buki_l", 0.0, true)]),
            points: Default::default(),
            elements: Default::default(),
            play: None,
            bone_joints: Default::default(),
        };
        let names = ["n_buki_r", "j_buki_sebo_r", "n_buki_l"];
        let bone = |n: &str| names.iter().position(|x| *x == n);
        let ms: Vec<[f32; 16]> = (0..3).map(|i| Mat4::from_translation(Vec3::new(0.0, 10.0 * (i + 1) as f32, 0.0)).to_cols_array()).collect();
        let held = [h];
        let mut jp = vec![Mat4::IDENTITY];
        // drawn: bone 0 (y 10) x offset x 1
        let place = |states: (usize, usize), jp: &mut Vec<Mat4>| place_held_with(&held, &[Some(0)], &[], &bone, &ms, states, (true, 0.0), jp);
        let f = place((0, 0), &mut jp);
        assert_eq!((jp[0].w_axis.x, jp[0].w_axis.y, f[0].bone.as_str(), f[0].hidden), (1.0, 10.0, "n_buki_r", false));
        // sheathed: the back bone (y 20), offset 2
        let f = place((1, 1), &mut jp);
        assert_eq!((jp[0].w_axis.x, jp[0].w_axis.y, f[0].bone.as_str()), (2.0, 20.0, "j_buki_sebo_r"));
        // a state the table lacks leaves the joint and the frame as they were
        let before = jp[0];
        let f = place((2, 2), &mut jp);
        assert_eq!((jp[0], f[0].bone.as_str()), (before, "n_buki_r"));
        // state 5: a hidden pose
        assert!(place((5, 5), &mut jp)[0].hidden);
    }

    #[test]
    fn mirroring_flips_the_side_and_three_components() {
        let m = mirrored(&state("j_buki_sebo_l", 0.9, [0.1, 0.2, 0.3], [0.4, 0.5, 0.6]));
        assert_eq!((m.bone.as_str(), m.position, m.euler), ("j_buki_sebo_r", [0.1, 0.2, -0.3], [-0.4, -0.5, 0.6]));
        assert_eq!(mirrored(&state("n_throw", 1.0, [0.0; 3], [0.0; 3])).bone, "n_throw");
    }

    #[test]
    fn attach_local_is_translation_rotation_scale() {
        // the sheathed 2ax of c0101 (reverse-32 §3): scale 0.9, pos (-0.23, 0, 0.05), euler (pi, 0.1745, 1.5708)
        let s = state("j_buki_sebo_r", 0.9, [-0.23, 0.0, 0.05], [std::f32::consts::PI, 0.174_533, 1.570_796]);
        let m = attach_local(&s);
        let (sc, rot, tr) = m.to_scale_rotation_translation();
        assert!((sc - Vec3::splat(0.9)).abs().max_element() < 1e-5);
        assert!((tr - Vec3::new(-0.23, 0.0, 0.05)).abs().max_element() < 1e-6);
        assert!((rot.length() - 1.0).abs() < 1e-5);
        // a zero scale falls back to 1 (reverse-32: |s| < 1.19e-7 -> 1.0)
        let z = attach_local(&state("n_buki_r", 0.0, [0.0; 3], [0.0; 3]));
        assert!((z.x_axis.length() - 1.0).abs() < 1e-6);
    }
}
