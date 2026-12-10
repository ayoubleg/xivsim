//! Animation files of a model (docs/tech/animation.md): the skeleton rig (game `.sklb` parts merged by bone name) and
//! the clips of its `.pap` files, read raw through the [`FileReader`] in a task (native and web alike) and handed to
//! the renderer-independent player of `xivsim-anim`. The skinning side (joint entities, inverse binds) is in
//! [`super::cpu`] (joint entities, [`super::cpu::ModelJoints`]); the per-frame driver that writes joint transforms
//! from a rig pose belongs to the app (`crates/app/src/game/actors/animate.rs`).

use std::collections::BTreeMap;
use std::sync::Arc;

/// The renderer-independent player, re-exported for the app (one dependency path).
pub use xivsim_anim as player;
use xivsim_anim::{Clip, ClipLib, Rig};
use xivsim_xivformats::pap::PapFile;
use xivsim_xivformats::sklb::SklbFile;

use super::load::FileReader;

/// Files that animate a model (from the pack index).
#[derive(Clone, Debug, Default)]
pub struct AnimSpec {
    /// game paths of the skeleton parts, base first
    pub skeletons: Vec<String>,
    /// game paths of the paps, each with the game path of the skeleton it was made for when that is not the base
    /// part (a pap borrowed from another race: the index's `pap_fallback` / `pap_fallback_race`)
    pub paps: Vec<(String, Option<String>)>,
    /// game paths of paps (made for the base skeleton) whose clips play over the model's own pose, looping, on the bones
    /// they drive (the index's `pap_overlay`; docs/tech/parts-overlay.md)
    pub overlay: Vec<String>,
    /// players: the weapon tables the drawn placement of the weapons comes from
    pub weapons: Option<WeaponSpec>,
    /// players: the skeleton and own clips of each weapon that has a skeleton (`[[player.<id>.weapon_rig]]`)
    pub weapon_rigs: Vec<WeaponRigSpec>,
}

/// A weapon's own skeleton and clips (`chara/weapon/wNNNN/skeleton/..`, `.../animation/a0001/wp_common/resident/weapon.pap`).
#[derive(Clone, Debug, Default)]
pub struct WeaponRigSpec {
    /// model set id of the weapon (`w2701` -> 2701)
    pub set: u32,
    pub skeleton: String,
    pub pap: Option<String>,
}

/// A weapon's rig and its battle idle clip (`cbbw_id0`, the clip of the WeaponTimeline row `weapon/battle_idle`, which is what
/// the game plays on a weapon while its owner is in combat). A floating weapon (the sage's nouliths) is placed by it.
#[derive(Debug)]
pub struct WeaponRig {
    pub set: u32,
    pub rig: Rig,
    pub idle: Option<Clip>,
}

/// Where the game puts a player's weapons when they are drawn (reverse-32): the weapon type of each model set
/// (`attach.wtd`) and the race's placement table (`.atch`).
#[derive(Clone, Debug, Default)]
pub struct WeaponSpec {
    /// game path of `chara/xls/weapontype/attach.wtd`
    pub attach_types: String,
    /// game path of the race's `chara/xls/attachoffset/c<race>.atch`
    pub atch: String,
    /// model set ids of the export's weapons, main hand first
    pub sets: Vec<u32>,
}

/// The weapon tables as read, for the animator.
#[derive(Debug, Default)]
pub struct WeaponTables {
    pub types: xivsim_xivformats::weapon::WeaponTypes,
    pub atch: xivsim_xivformats::weapon::AttachTable,
    pub sets: Vec<u32>,
}

/// A rig and its clips, shared by every instance of a model.
#[derive(Debug, Default)]
pub struct AnimSet {
    pub rig: Rig,
    pub lib: ClipLib,
    /// clips of `lib` that play over the pose (the first clip of each `AnimSpec::overlay` pap)
    pub overlay: Vec<usize>,
    /// what was skipped (logged once)
    pub notes: Vec<String>,
    /// the base skeleton part as read (numeric checks against `xivformats::anim` sampling)
    pub base: Option<xivsim_xivformats::havok::Skeleton>,
    /// game paths of the paps made for another skeleton (`AnimSpec::paps` with a source skeleton)
    pub borrowed: Vec<String>,
    /// the player's weapon tables (`AnimSpec::weapons`), when they could be read
    pub weapons: Option<WeaponTables>,
    /// the weapons' own skeletons with their battle idle clip
    pub weapon_rigs: Vec<WeaponRig>,
}

/// Name of the animation in a weapon's `weapon.pap` that the WeaponTimeline row `weapon/battle_idle`
/// (`chara/action/weapon/battle_idle.tmb`, entry C010 `cbbw_id0`) plays.
pub const WEAPON_BATTLE_IDLE: &str = "cbbw_id0";

/// Reads the skeleton parts (game paths, base first) and merges them into one rig by bone name. Returns the rig and
/// the base part (the skeleton the race's own paps were made for).
pub async fn load_rig(reader: &dyn FileReader, skeletons: &[String], notes: &mut Vec<String>) -> Result<(Rig, xivsim_xivformats::havok::Skeleton), String> {
    if skeletons.is_empty() {
        return Err("no skeleton in the index".into());
    }
    let reads = super::load::read_many(reader, &super::monster::game_paths(skeletons)).await;
    rig_from_reads(skeletons, reads, notes)
}

/// [`load_rig`] on skeleton files already read (same order as `skeletons`).
fn rig_from_reads(skeletons: &[String], reads: Vec<Result<Vec<u8>, String>>, notes: &mut Vec<String>) -> Result<(Rig, xivsim_xivformats::havok::Skeleton), String> {
    if skeletons.is_empty() {
        return Err("no skeleton in the index".into());
    }
    let mut parts = Vec::new();
    for (p, read) in skeletons.iter().zip(reads) {
        match read.and_then(|b| SklbFile::parse(&b).map_err(|e| format!("{p}: {e}"))) {
            Ok(s) => parts.push(s),
            Err(e) if parts.is_empty() => return Err(format!("base skeleton: {e}")),
            Err(e) => notes.push(format!("skeleton part {p} not loaded ({e}): its bones stay out of the rig")),
        }
    }
    let skels: Vec<&xivsim_xivformats::havok::Skeleton> = parts.iter().map(|s| s.skeleton()).collect();
    let (rig, merge_notes) = Rig::from_parts(&skels);
    notes.extend(merge_notes);
    Ok((rig, skels[0].clone()))
}

/// Skinning convention of the renderer (docs/tech/animation.md): a joint's rest transform is its bone's model-space
/// matrix in the rig's REFERENCE pose, its inverse bind is the inverse of that matrix. Returns, for a bone name, the
/// rest matrix and the names of its ancestors (nearest first). `None` when the rig has no such bone.
pub fn reference_rest(rig: &Rig, reference_ms: &[[f32; 16]], name: &str) -> Option<(bevy::math::Mat4, Vec<String>)> {
    let b = rig.bone(name)?;
    let rest = bevy::math::Mat4::from_cols_array(reference_ms.get(b)?);
    let mut ancestors = Vec::new();
    let mut p = rig.parents.get(b).copied().unwrap_or(-1);
    while p >= 0 && ancestors.len() < rig.len() {
        ancestors.push(rig.names[p as usize].clone());
        p = rig.parents[p as usize];
    }
    Some((rest, ancestors))
}

/// Makes the rig's reference pose the model's rest pose: every rig bone that is a model joint gets the joint's rest
/// matrix as its reference model-space matrix, and the local reference of every bone is recomputed from those
/// (`local = inverse(parent model space) x model space`). Bones the clips do not drive then keep the model's own rest
/// instead of the rig's. Needed for players: a race's index lists several face / hair skeleton parts (c1401: two faces),
/// merged by name the first one wins, while the player's glTF was exported with its own face (`anim_probe glbcmp`:
/// face bones differ by up to 0.14 for c1401 f0003, body bones are equal to 1e-7). For monsters the rest IS the
/// reference, so this changes nothing. Returns how many rig bones took a joint's rest.
pub fn rebase_reference(rig: &mut Rig, joints: &[super::cpu::CpuJoint]) -> usize {
    use bevy::math::Mat4;
    let mut ms: Vec<Mat4> = rig.reference_model_space().iter().map(Mat4::from_cols_array).collect();
    let mut n = 0;
    for j in joints {
        if let Some(b) = rig.bone(&j.name) {
            ms[b] = j.rest;
            n += 1;
        }
    }
    for b in 0..rig.len() {
        let p = rig.parents[b];
        let local = if p >= 0 { ms[p as usize].inverse() * ms[b] } else { ms[b] };
        let (s, r, t) = local.to_scale_rotation_translation();
        rig.reference[b] = xivsim_anim::Transform { translation: t.to_array(), rotation: r.normalize().to_array(), scale: s.to_array() };
    }
    n
}

/// Reads the skeleton parts and the paps into a rig and a clip library. Clips that cannot be used (face / additive
/// clips, other animation classes, placeholder paps) are listed in the notes.
pub async fn load(reader: &dyn FileReader, spec: AnimSpec) -> Result<AnimSet, String> {
    let mut notes = Vec::new();
    // every file this model needs, read at once (web: one request wait instead of one per file); parsed below in the
    // same order as before
    let mut want: Vec<String> = Vec::new();
    {
        let mut add = |p: &String| {
            if !want.contains(p) {
                want.push(p.clone());
            }
        };
        spec.skeletons.iter().for_each(&mut add);
        spec.paps.iter().filter_map(|(_, s)| s.as_ref()).for_each(&mut add);
        spec.paps.iter().map(|(p, _)| p).for_each(&mut add);
        spec.overlay.iter().for_each(&mut add);
        if let Some(w) = &spec.weapons {
            add(&w.attach_types);
            add(&w.atch);
        }
        for w in &spec.weapon_rigs {
            add(&w.skeleton);
            w.pap.iter().for_each(&mut add);
        }
    }
    let got: BTreeMap<String, Result<Vec<u8>, String>> = {
        let reads = super::load::read_many(reader, &super::monster::game_paths(&want)).await;
        want.into_iter().zip(reads).collect()
    };
    let cached = |p: &String| got.get(p).cloned().unwrap_or_else(|| Err(format!("{p}: not prefetched")));
    let sk_reads: Vec<_> = spec.skeletons.iter().map(&cached).collect();
    let (rig, base) = rig_from_reads(&spec.skeletons, sk_reads, &mut notes)?;
    let base_names = base.bone_names.clone();
    let mut other_names: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut lib = ClipLib::default();
    let mut refused = Vec::new();
    let mut overlay: Vec<usize> = Vec::new();
    let own_skeleton: Option<String> = None;
    let listed = spec.paps.iter().map(|(p, s)| (p, s, false)).chain(spec.overlay.iter().map(|p| (p, &own_skeleton, true)));
    for (pap_path, src, over) in listed {
        let names = match src {
            None => base_names.clone(),
            Some(s) => {
                if !other_names.contains_key(s) {
                    match cached(s).and_then(|b| SklbFile::parse(&b).map_err(|e| format!("{s}: {e}"))) {
                        Ok(k) => {
                            other_names.insert(s.clone(), k.skeleton().bone_names.clone());
                        }
                        Err(e) => {
                            notes.push(format!("{pap_path}: source skeleton {e}: pap skipped"));
                            continue;
                        }
                    }
                }
                other_names[s].clone()
            }
        };
        let pap = match cached(pap_path).and_then(|b| PapFile::parse(&b).map_err(|e| format!("{pap_path}: {e}"))) {
            Ok(p) => p,
            Err(e) => {
                notes.push(format!("pap not loaded: {e}"));
                continue;
            }
        };
        if pap.animations.is_empty() {
            notes.push(format!("{pap_path}: placeholder pap (no animation)"));
        }
        for a in &pap.animations {
            if a.face {
                refused.push(format!("{} (face)", a.name));
                continue;
            }
            let binding = Arc::new(pap.binding(a).clone());
            match Clip::new(&a.name, pap_path, binding, &names, &rig).and_then(|c| lib.add(c)) {
                Ok(i) if over => {
                    // one clip per overlay pap (a parts pap holds one animation)
                    if !overlay.iter().any(|&o| lib.clips[o].pap == *pap_path) {
                        overlay.push(i);
                    }
                }
                Ok(_) => {}
                Err(e) => refused.push(e),
            }
        }
    }
    if !refused.is_empty() {
        notes.push(format!("clips not used ({}): {}", refused.len(), refused.join("; ")));
    }
    if lib.clips.is_empty() {
        notes.push("no usable clip: the model stays in its rest pose".into());
    }
    let borrowed = spec.paps.iter().filter(|(_, s)| s.is_some()).map(|(p, _)| p.clone()).collect();
    let weapons = match &spec.weapons {
        Some(w) => {
            let types = cached(&w.attach_types).and_then(|b| xivsim_xivformats::weapon::WeaponTypes::parse(&b).map_err(|e| format!("{}: {e}", w.attach_types)));
            let atch = cached(&w.atch).and_then(|b| xivsim_xivformats::weapon::AttachTable::parse(&b).map_err(|e| format!("{}: {e}", w.atch)));
            match (types, atch) {
                (Ok(types), Ok(atch)) => Some(WeaponTables { types, atch, sets: w.sets.clone() }),
                (t, a) => {
                    for e in [t.err(), a.err()].into_iter().flatten() {
                        notes.push(format!("weapon tables not loaded ({e}): the weapons stay where the export captured them"));
                    }
                    None
                }
            }
        }
        None => None,
    };
    let mut weapon_rigs = Vec::new();
    for w in &spec.weapon_rigs {
        let mut wnotes = Vec::new();
        let Ok((wrig, wbase)) = rig_from_reads(std::slice::from_ref(&w.skeleton), vec![cached(&w.skeleton)], &mut wnotes) else {
            notes.push(format!("weapon {}: skeleton {} not loaded", w.set, w.skeleton));
            continue;
        };
        notes.extend(wnotes);
        let mut idle = None;
        if let Some(p) = &w.pap {
            match cached(p).and_then(|b| PapFile::parse(&b).map_err(|e| format!("{p}: {e}"))) {
                Ok(pap) => {
                    if let Some(a) = pap.animations.iter().find(|a| a.name == WEAPON_BATTLE_IDLE) {
                        match Clip::new(&a.name, p, Arc::new(pap.binding(a).clone()), &wbase.bone_names, &wrig) {
                            Ok(c) => idle = Some(c),
                            Err(e) => notes.push(format!("weapon {}: clip {}: {e}", w.set, a.name)),
                        }
                    } else {
                        notes.push(format!("weapon {}: {p} has no {WEAPON_BATTLE_IDLE}", w.set));
                    }
                }
                Err(e) => notes.push(format!("weapon {}: pap not loaded: {e}", w.set)),
            }
        }
        weapon_rigs.push(WeaponRig { set: w.set, rig: wrig, idle });
    }
    Ok(AnimSet { rig, lib, overlay, notes, base: Some(base), borrowed, weapons, weapon_rigs })
}

/// The pose a drawn weapon has at rest, by bone name: the weapon rig's reference and the first frame of its battle idle clip
/// (`cbbw_id0`), both in the weapon's model space, and the root bone (the first bone without parent). The skinning matrix of a
/// bone is `root(pose)^-1 x pose x reference^-1`: a rigid weapon has the identity, a floating one (the sage's nouliths, the
/// pictomancer's wings) has its pieces where the game puts them. Same placement as `WeaponAnim` in the app, at clip time 0.
#[derive(Clone, Debug, Default)]
pub struct WeaponRest {
    pub names: Vec<String>,
    pub pose: Vec<xivsim_xivformats::anim::Mat4>,
    pub reference: Vec<xivsim_xivformats::anim::Mat4>,
    pub root: usize,
}

/// Reads one weapon's skeleton and `weapon.pap` and poses it at `cbbw_id0` frame 0; `None` (with a note) when a file or the clip
/// is missing: the weapon then stays in the model's reference pose.
pub async fn load_weapon_rest(reader: &dyn FileReader, w: &WeaponRigSpec, notes: &mut Vec<String>) -> Option<WeaponRest> {
    let Some(pap_path) = &w.pap else {
        notes.push(format!("weapon {}: no weapon.pap listed: reference pose", w.set));
        return None;
    };
    let mut reads = super::load::read_many(reader, &super::monster::game_paths(&[w.skeleton.clone(), pap_path.clone()])).await;
    let pap = reads.pop()?;
    let skl = reads.pop()?;
    let mut wnotes = Vec::new();
    let Ok((rig, base)) = rig_from_reads(std::slice::from_ref(&w.skeleton), vec![skl], &mut wnotes) else {
        notes.push(format!("weapon {}: skeleton {} not loaded: reference pose", w.set, w.skeleton));
        return None;
    };
    let pap = match pap.and_then(|b| PapFile::parse(&b).map_err(|e| format!("{pap_path}: {e}"))) {
        Ok(p) => p,
        Err(e) => {
            notes.push(format!("weapon {}: pap not loaded ({e}): reference pose", w.set));
            return None;
        }
    };
    let Some(a) = pap.animations.iter().find(|a| a.name == WEAPON_BATTLE_IDLE) else {
        notes.push(format!("weapon {}: {pap_path} has no {WEAPON_BATTLE_IDLE}: reference pose", w.set));
        return None;
    };
    let clip = match Clip::new(&a.name, pap_path, Arc::new(pap.binding(a).clone()), &base.bone_names, &rig) {
        Ok(c) => c,
        Err(e) => {
            notes.push(format!("weapon {}: clip {}: {e}", w.set, a.name));
            return None;
        }
    };
    let mut local = rig.reference.clone();
    if let Err(e) = clip.sample_into(0.0, &rig, xivsim_anim::Root::Keep, &mut local) {
        notes.push(format!("weapon {}: clip {} not sampled ({e}): reference pose", w.set, a.name));
        return None;
    }
    let mut pose = Vec::new();
    rig.model_space(&local, &mut pose);
    let root = rig.parents.iter().position(|p| *p < 0).unwrap_or(0);
    notes.push(format!("weapon {}: at rest as {} frame 0 ({} bones)", w.set, a.name, rig.len()));
    Some(WeaponRest { names: rig.names.clone(), pose, reference: rig.reference_model_space(), root })
}
