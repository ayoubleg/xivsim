//! Animation player independent of the renderer (no Bevy, no file system): it works on parsed game files
//! (`xivsim_xivformats::{sklb, pap}`) and plain column-major matrices. docs/tech/animation.md.
//!
//! - [`Rig`]: one skeleton made of the game's skeleton parts (a monster has one `.sklb`; a player has the race base,
//!   face and hair parts). Parts are merged by bone name: a part's bones already in the rig (the bone it hangs from,
//!   which the part lists again) keep the rig's entry; new bones are appended after their parent.
//! - [`Clip`]: one Havok animation of a `.pap`, its tracks bound to rig bones BY NAME through the skeleton the pap was
//!   made for (`track -> bone of the source skeleton -> name -> rig bone`). That is what lets a race use a pap of
//!   another race (the index's `pap_fallback`), and parts share one binding scheme.
//! - Sampling: [`Clip::sample_into`] writes the clip's tracks over a local pose (bones it does not drive keep what is
//!   there, the reference pose by default), the same rule as `xivformats::anim::Clip::sample_local` and the C#
//!   exporter (`AnimExport.cs` `AddClip`).
//! - [`Mixer`]: the clip an entity plays and the one it fades out of, as a pure function of the time it is asked for
//!   (the caller passes SIM time: pause, speed and seeks of the session drive the animation the same way).

use std::collections::HashMap;
use std::sync::Arc;

use xivsim_xivformats::anim::{mat4_mul, quat_normalize, trs_matrix, Mat4, RootMotion, MAT4_IDENTITY};
use xivsim_xivformats::havok::{Animation, AnimationBinding, QsTransform, Skeleton};

pub use xivsim_xivformats::anim::RootMotion as Root;
pub use xivsim_xivformats::havok::QsTransform as Transform;

/// A skeleton made of one or more game skeleton parts, bones in parent-before-child order.
#[derive(Clone, Debug, Default)]
pub struct Rig {
    pub names: Vec<String>,
    /// parent bone index, -1 for a root
    pub parents: Vec<i32>,
    /// local reference pose (the `.sklb` reference pose of the part that brought the bone)
    pub reference: Vec<QsTransform>,
    index: HashMap<String, usize>,
}

impl Rig {
    /// Merges skeleton parts in order (first = base). Returns the rig and one note per part bone whose parent is
    /// missing (attached as a root).
    pub fn from_parts(parts: &[&Skeleton]) -> (Rig, Vec<String>) {
        let mut rig = Rig::default();
        let mut notes = Vec::new();
        for (pi, s) in parts.iter().enumerate() {
            for (i, name) in s.bone_names.iter().enumerate() {
                if rig.index.contains_key(name) {
                    continue;
                }
                let p = s.parents.get(i).copied().unwrap_or(-1);
                let parent = if p >= 0 {
                    match s.bone_names.get(p as usize).and_then(|n| rig.index.get(n)) {
                        Some(&r) => r as i32,
                        None => {
                            notes.push(format!("part {pi} bone {name}: parent {p} not in the rig: root"));
                            -1
                        }
                    }
                } else {
                    -1
                };
                rig.index.insert(name.clone(), rig.names.len());
                rig.names.push(name.clone());
                rig.parents.push(parent);
                rig.reference.push(s.reference_pose.get(i).copied().unwrap_or(QsTransform::IDENTITY));
            }
        }
        (rig, notes)
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    pub fn bone(&self, name: &str) -> Option<usize> {
        self.index.get(name).copied()
    }

    /// Model-space matrices of a local pose: `M[i] = M[parent] * T * R * S` (column vectors), as
    /// `xivformats::anim::model_space`.
    pub fn model_space(&self, local: &[QsTransform], out: &mut Vec<Mat4>) {
        out.clear();
        for (i, t) in local.iter().enumerate().take(self.len()) {
            let m = trs_matrix(t);
            let p = self.parents[i];
            out.push(if p >= 0 && (p as usize) < i { mat4_mul(&out[p as usize], &m) } else { m });
        }
    }

    /// Model-space matrices of the reference pose.
    pub fn reference_model_space(&self) -> Vec<Mat4> {
        let mut out = Vec::new();
        self.model_space(&self.reference, &mut out);
        out
    }
}

/// One clip bound to a rig.
#[derive(Clone, Debug)]
pub struct Clip {
    /// animation name in its pap (`cbbm_id0`)
    pub name: String,
    /// game path of the pap
    pub pap: String,
    pub duration: f32,
    /// blendHint additive (not layered yet: such clips are refused by [`ClipLib::add`])
    pub additive: bool,
    binding: Arc<AnimationBinding>,
    /// rig bone of each track (None: a bone the rig does not have)
    track_bone: Vec<Option<usize>>,
    /// tracks that drive rig bone 0 (root motion rule)
    pub mapped_tracks: usize,
    /// per track, for a pap made for another race's skeleton: (size ratio rig bone / source bone, the source bone's
    /// reference translation). `None` for a clip of the rig's own skeleton.
    retarget: Vec<Option<(f32, [f32; 3])>>,
}

impl Clip {
    /// Makes the clip a retargeted one: it was authored for the skeleton `source` (names are `source_names`), and the
    /// rig is another race's. A track's translation is the rig bone's reference translation plus the clip's offset from
    /// the source bone's reference, scaled by the ratio of the two bones' lengths (a small race keeps small steps, never
    /// the source's offsets: those stretch its legs and torso).
    pub fn retarget(&mut self, source_names: &[String], source_ref: &[QsTransform], rig: &Rig) {
        let len = |t: [f32; 3]| (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
        let n = self.track_bone.len();
        self.retarget = (0..n)
            .map(|t| {
                let b = self.track_bone[t]?;
                let sb = self.binding.bone_of_track(t, source_names.len())?;
                let src = source_ref.get(sb)?.translation;
                let (ls, lr) = (len(src), len(rig.reference.get(b)?.translation));
                let k = if ls > 1e-4 && lr > 1e-4 { lr / ls } else { 1.0 };
                Some((k, src))
            })
            .collect();
    }

    /// For a skin whose rig reference was rebased onto the model's own bone lengths (`skinfit`, proportion-preserving mode):
    /// every track's translation becomes the rig's (model) reference plus the clip's offset from the `original` (race)
    /// reference, scaled by the ratio of the two bone lengths, so the clip never writes the race's bone lengths back (long
    /// necks, stretched legs). Rotations are untouched.
    pub fn keep_reference_lengths(&mut self, original: &[Transform], rig: &Rig) {
        let len = |t: [f32; 3]| (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
        let before = std::mem::take(&mut self.retarget);
        self.retarget = (0..self.track_bone.len())
            .map(|t| {
                let b = self.track_bone[t]?;
                let src = original.get(b)?.translation;
                let (ls, lr) = (len(src), len(rig.reference.get(b)?.translation));
                let k = if ls > 1e-4 && lr > 1e-4 { lr / ls } else { 1.0 };
                // a pap borrowed from another race was already retargeted onto the race's rig: compose the two ratios
                match before.get(t).copied().flatten() {
                    Some((k1, s1)) => Some((k1 * k, s1)),
                    None => Some((k, src)),
                }
            })
            .collect();
    }

    /// Binds `binding` (made for a skeleton whose bone names are `source_names`) to `rig` by bone name.
    pub fn new(name: &str, pap: &str, binding: Arc<AnimationBinding>, source_names: &[String], rig: &Rig) -> Result<Clip, String> {
        let Animation::SplineCompressed(a) = &binding.animation else {
            return Err(format!("{pap} {name}: animation class '{}' has no decoder", binding.animation.class_name()));
        };
        let tracks = a.number_of_transform_tracks;
        let track_bone: Vec<Option<usize>> = (0..tracks)
            .map(|t| binding.bone_of_track(t, source_names.len()).and_then(|b| rig.bone(&source_names[b])))
            .collect();
        let mapped_tracks = track_bone.iter().filter(|b| b.is_some()).count();
        Ok(Clip { name: name.to_string(), pap: pap.to_string(), duration: a.duration, additive: binding.additive, binding, track_bone, mapped_tracks, retarget: Vec::new() })
    }

    /// The pap binding the clip samples (numeric checks against `xivformats::anim`).
    pub fn binding(&self) -> &AnimationBinding {
        &self.binding
    }

    /// Writes the clip's tracks at `time` seconds (clamped to the clip) over `pose` (rig local pose).
    /// `RemoveHorizontal`: rig bone 0 keeps its reference X / Z (root motion: the entity's position comes from the sim).
    pub fn sample_into(&self, time: f32, rig: &Rig, root: RootMotion, pose: &mut [QsTransform]) -> Result<(), String> {
        let Animation::SplineCompressed(a) = &self.binding.animation else { return Ok(()) };
        let t = time.clamp(0.0, self.duration.max(0.0));
        let samples = a.sample(t).map_err(|e| format!("{} {}: {e}", self.pap, self.name))?;
        for (i, s) in samples.into_iter().enumerate() {
            let Some(Some(b)) = self.track_bone.get(i) else { continue };
            let Some(slot) = pose.get_mut(*b) else { continue };
            let mut t = QsTransform { translation: s.translation, rotation: quat_normalize(s.rotation), scale: s.scale };
            if let Some(Some((k, src))) = self.retarget.get(i) {
                let r = rig.reference.get(*b).map(|r| r.translation).unwrap_or(t.translation);
                t.translation = [0, 1, 2].map(|c| r[c] + (s.translation[c] - src[c]) * k);
            }
            if *b == 0 && root == RootMotion::RemoveHorizontal {
                let rest = rig.reference[0].translation;
                t.translation = [rest[0], t.translation[1], rest[2]];
            }
            *slot = t;
        }
        Ok(())
    }
}

/// The clips of one model, by name and by pap.
#[derive(Clone, Debug, Default)]
pub struct ClipLib {
    pub clips: Vec<Clip>,
    by_name: HashMap<String, usize>,
    by_pap: HashMap<String, usize>,
}

impl ClipLib {
    /// Adds a clip. The first clip of a name wins (a race's own pap is added before its fallback). Face and additive
    /// clips are refused (no layering yet: docs/tech/animation.md, OPEN).
    pub fn add(&mut self, clip: Clip) -> Result<usize, String> {
        if clip.additive {
            return Err(format!("{} {}: additive clip (not layered yet)", clip.pap, clip.name));
        }
        if clip.mapped_tracks == 0 {
            return Err(format!("{} {}: no track drives a bone of this rig", clip.pap, clip.name));
        }
        let i = self.clips.len();
        self.by_name.entry(clip.name.clone()).or_insert(i);
        self.by_pap.entry(clip.pap.clone()).or_insert(i);
        self.clips.push(clip);
        Ok(i)
    }

    pub fn by_name(&self, name: &str) -> Option<usize> {
        self.by_name.get(name).copied()
    }

    /// First clip of a pap (action paps hold one animation).
    pub fn by_pap(&self, pap: &str) -> Option<usize> {
        self.by_pap.get(pap).copied()
    }

    pub fn get(&self, i: usize) -> Option<&Clip> {
        self.clips.get(i)
    }
}

/// Blends `b` into `a` with weight `w` (0 = a, 1 = b): translation and scale linear, rotation normalised lerp on the
/// shorter arc.
pub fn blend(a: &mut [QsTransform], b: &[QsTransform], w: f32) {
    if w <= 0.0 {
        return;
    }
    if w >= 1.0 {
        a.copy_from_slice(&b[..a.len()]);
        return;
    }
    for (x, y) in a.iter_mut().zip(b) {
        for k in 0..3 {
            x.translation[k] += (y.translation[k] - x.translation[k]) * w;
            x.scale[k] += (y.scale[k] - x.scale[k]) * w;
        }
        let d = x.rotation[0] * y.rotation[0] + x.rotation[1] * y.rotation[1] + x.rotation[2] * y.rotation[2] + x.rotation[3] * y.rotation[3];
        let s = if d < 0.0 { -1.0 } else { 1.0 };
        let mut q = [0.0; 4];
        for k in 0..4 {
            q[k] = x.rotation[k] * (1.0 - w) + y.rotation[k] * s * w;
        }
        x.rotation = quat_normalize(q);
    }
}

/// What an entity plays: a clip started at a sim time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track {
    pub clip: usize,
    /// sim time (seconds) of the clip's frame 0
    pub start: f64,
    pub looping: bool,
}

impl Track {
    /// Clip-local time at sim time `now`: looping clips wrap, others hold their last (or first) frame.
    pub fn local_time(&self, now: f64, duration: f32) -> f32 {
        let t = now - self.start;
        let d = duration as f64;
        if self.looping && d > 1e-6 {
            t.rem_euclid(d) as f32
        } else {
            t.clamp(0.0, d.max(0.0)) as f32
        }
    }
}

/// Current track plus the one it fades out of. Everything is a function of the sim time passed in.
#[derive(Clone, Debug, Default)]
pub struct Mixer {
    pub current: Option<Track>,
    /// previous track and the sim time its fade-out starts
    pub previous: Option<(Track, f64)>,
    /// cross-fade length, seconds
    pub fade: f64,
}

impl Mixer {
    pub fn new(fade: f64) -> Mixer {
        Mixer { fade, ..Default::default() }
    }

    /// Switches to `track` (no-op when it is already the current one). The fade starts at `max(now, track.start)`.
    pub fn set(&mut self, track: Track, now: f64) {
        if self.current == Some(track) {
            return;
        }
        if let Some(c) = self.current {
            self.previous = Some((c, now.max(track.start)));
        }
        self.current = Some(track);
    }

    /// Forgets everything (seek / rebuild): the next `set` shows its clip at once.
    pub fn reset(&mut self) {
        self.current = None;
        self.previous = None;
    }

    /// Local pose at sim time `now` (reference pose when nothing plays). Errors of a clip are returned once the pose is
    /// written (the bones that clip drives keep the reference pose).
    pub fn pose(&self, now: f64, lib: &ClipLib, rig: &Rig, root: RootMotion, out: &mut Vec<QsTransform>, scratch: &mut Vec<QsTransform>) -> Result<(), String> {
        out.clear();
        out.extend_from_slice(&rig.reference);
        let Some(cur) = self.current else { return Ok(()) };
        let mut err = Ok(());
        let w = match self.previous {
            Some((_, from)) if self.fade > 0.0 => ((now - from) / self.fade).clamp(0.0, 1.0) as f32,
            _ => 1.0,
        };
        if let (Some((prev, _)), true) = (self.previous, w < 1.0) {
            if let Some(c) = lib.get(prev.clip) {
                if let Err(e) = c.sample_into(prev.local_time(now, c.duration), rig, root, out) {
                    err = Err(e);
                }
            }
            scratch.clear();
            scratch.extend_from_slice(&rig.reference);
            if let Some(c) = lib.get(cur.clip) {
                if let Err(e) = c.sample_into(cur.local_time(now, c.duration), rig, root, scratch) {
                    err = Err(e);
                }
            }
            blend(out, scratch, w);
        } else if let Some(c) = lib.get(cur.clip) {
            err = c.sample_into(cur.local_time(now, c.duration), rig, root, out);
        }
        err
    }
}

/// Locomotion and state clips of a model, found by the game's clip naming (the same patterns as the C# exporter's
/// `MonsterAnim.RolePatterns`, ANIM.md "Clip naming and roles": first match in pap order). Names are conventions of
/// the game files, not per-fight choices: `cbbm_*` battle monster, `cbnm_*` battle normal (humans, demihumans).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Roles {
    pub idle: Option<usize>,
    pub walk: Option<usize>,
    pub run: Option<usize>,
    /// death (one-shot) and the pose held after it
    pub death: Option<usize>,
    pub dead_pose: Option<usize>,
}

impl Roles {
    pub fn of(lib: &ClipLib) -> Roles {
        let names: Vec<&str> = lib.clips.iter().map(|c| c.name.as_str()).collect();
        Roles::of_names(&names)
    }

    /// `of`, on the clip names in pap order.
    pub fn of_names(names: &[&str]) -> Roles {
        // The `_swu_` variants (`cbnm_swu_id0`, `cbnm_swu_02f_lp0` of the demihumans) are the airborne stance of the model (it
        // leans forward and its feet leave the ground): they never stand for the ground states while a ground clip exists.
        let airborne = |n: &str| n.contains("_swu_");
        let find = |f: &dyn Fn(&str) -> bool| names.iter().position(|n| f(n) && !airborne(n));
        let find_any = |f: &dyn Fn(&str) -> bool| find(f).or_else(|| names.iter().position(|n| f(n)));
        let walk = find_any(&|n| n.contains("walk") || n.contains("_01f_lp") || n.contains("move"));
        // no ground run clip but a ground walk (the demihumans': `cbnm_01f_lp0` only): the walk is the ground locomotion
        let run = find(&|n| n.contains("run") || n.contains("_02f_lp"))
            .or_else(|| if walk.is_some_and(|w| !airborne(names[w])) { None } else { find_any(&|n| n.contains("run") || n.contains("_02f_lp")) });
        Roles {
            idle: find(&|n| n == "cbbm_id0" || n == "cbnm_id0").or_else(|| find_any(&|n| n.contains("id0"))),
            walk,
            run,
            death: find(&|n| n.ends_with("_ded")),
            dead_pose: find(&|n| n.ends_with("_dedpose")),
        }
    }
}

/// Action key of a timeline path: `chara/action/mon_sp/m0300/mon_sp015.tmb` -> `mon_sp/m0300/mon_sp015` (the part the
/// model's `bt_common/<key>.pap` repeats).
pub fn timeline_key(tmb_path: &str) -> &str {
    let p = tmb_path.trim_start_matches('/');
    let p = p.strip_prefix("chara/action/").unwrap_or(p);
    p.strip_suffix(".tmb").unwrap_or(p)
}

/// The clip a timeline animation entry plays on a model: the animation `name` of the pap `bt_common/<key>.pap` when the
/// model has it, else the first clip of that pap, else a clip of that name anywhere (resident paps: `cbbm_sp_a_1`).
pub fn resolve_timeline_clip(lib: &ClipLib, key: &str, name: &str) -> Option<usize> {
    let suffix = format!("/bt_common/{key}.pap");
    let in_pap: Vec<usize> = lib.clips.iter().enumerate().filter(|(_, c)| c.pap.ends_with(&suffix)).map(|(i, _)| i).collect();
    in_pap
        .iter()
        .copied()
        .find(|&i| lib.clips[i].name == name)
        .or_else(|| in_pap.first().copied())
        .or_else(|| lib.by_name(name))
}

/// Loop clip that follows a cast-start clip: `<base>_1` -> `<base>_2lp` (the game's `_1` start / `_2lp` loop / `_3`
/// end naming of the resident paps, e.g. m0260 `monster.pap` has `cbbm_sp_a_2lp`). OPEN: the game's own link from the
/// start timeline to the loop (ActionTimeline columns) is not read; this naming rule stands in for it.
pub fn cast_loop_name(start: &str) -> Option<String> {
    start.strip_suffix("_1").map(|b| format!("{b}_2lp"))
}

/// An animation entry of an action timeline (`.tmb`): which animation it starts and when.
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineAnim {
    /// magic of the item (`C010`, or `C009` of older timelines)
    pub magic: String,
    /// start, in timeline frames (30 per second)
    pub frame: i16,
    /// duration field, frames
    pub duration: i32,
    /// animation name looked up in the actor's paps (`cbbm_sp_a_1`, `cbbm_sp10`)
    pub name: String,
}

/// Animation entries of a timeline. `C009` is read by `xivformats::tmb` (path at +20). `C010` (the animation entry of
/// every TEA timeline seen) is kept raw there; its layout read from the TEA files (dump of `anim_probe tmb`, e.g.
/// `battle/mon_sp_a_start.tmb`): i32 duration +12 (= the TMDH length), i32 +16, f32 +20, f32 +24, f32 +28 (= duration as
/// a float), i32 offset of the animation name +32 (relative to item start + 8, like every TMB offset). Only +12 and
/// +32 are used; the floats are not interpreted (OPEN: VFXEditor names them, not checked here).
pub fn timeline_animations(t: &xivsim_xivformats::tmb::TmbFile) -> Vec<TimelineAnim> {
    use xivsim_xivformats::tmb::TmbData;
    let mut out = Vec::new();
    for it in &t.items {
        match &it.data {
            TmbData::Animation { duration, path, .. } => {
                out.push(TimelineAnim { magic: it.magic.clone(), frame: it.time, duration: *duration, name: path.clone() });
            }
            TmbData::Raw if it.magic == "C010" => {
                let r = &it.raw;
                let i32_at = |o: usize| r.get(o..o + 4).map(|s| i32::from_le_bytes([s[0], s[1], s[2], s[3]]));
                let (Some(duration), Some(off)) = (i32_at(12), i32_at(32)) else { continue };
                if off <= 0 {
                    continue;
                }
                let at = it.offset + 8 + off as usize;
                let Some(s) = t.raw.get(at..) else { continue };
                let end = s.iter().position(|&b| b == 0).unwrap_or(s.len());
                let name = String::from_utf8_lossy(&s[..end]).into_owned();
                if !name.is_empty() {
                    out.push(TimelineAnim { magic: it.magic.clone(), frame: it.time, duration, name });
                }
            }
            _ => {}
        }
    }
    out
}

/// Inverse of an affine column-major matrix (general 4x4 inverse; returns identity when singular).
pub fn mat4_inverse(m: &Mat4) -> Mat4 {
    let a = m;
    let mut inv = [0f32; 16];
    inv[0] = a[5] * a[10] * a[15] - a[5] * a[11] * a[14] - a[9] * a[6] * a[15] + a[9] * a[7] * a[14] + a[13] * a[6] * a[11] - a[13] * a[7] * a[10];
    inv[4] = -a[4] * a[10] * a[15] + a[4] * a[11] * a[14] + a[8] * a[6] * a[15] - a[8] * a[7] * a[14] - a[12] * a[6] * a[11] + a[12] * a[7] * a[10];
    inv[8] = a[4] * a[9] * a[15] - a[4] * a[11] * a[13] - a[8] * a[5] * a[15] + a[8] * a[7] * a[13] + a[12] * a[5] * a[11] - a[12] * a[7] * a[9];
    inv[12] = -a[4] * a[9] * a[14] + a[4] * a[10] * a[13] + a[8] * a[5] * a[14] - a[8] * a[6] * a[13] - a[12] * a[5] * a[10] + a[12] * a[6] * a[9];
    inv[1] = -a[1] * a[10] * a[15] + a[1] * a[11] * a[14] + a[9] * a[2] * a[15] - a[9] * a[3] * a[14] - a[13] * a[2] * a[11] + a[13] * a[3] * a[10];
    inv[5] = a[0] * a[10] * a[15] - a[0] * a[11] * a[14] - a[8] * a[2] * a[15] + a[8] * a[3] * a[14] + a[12] * a[2] * a[11] - a[12] * a[3] * a[10];
    inv[9] = -a[0] * a[9] * a[15] + a[0] * a[11] * a[13] + a[8] * a[1] * a[15] - a[8] * a[3] * a[13] - a[12] * a[1] * a[11] + a[12] * a[3] * a[9];
    inv[13] = a[0] * a[9] * a[14] - a[0] * a[10] * a[13] - a[8] * a[1] * a[14] + a[8] * a[2] * a[13] + a[12] * a[1] * a[10] - a[12] * a[2] * a[9];
    inv[2] = a[1] * a[6] * a[15] - a[1] * a[7] * a[14] - a[5] * a[2] * a[15] + a[5] * a[3] * a[14] + a[13] * a[2] * a[7] - a[13] * a[3] * a[6];
    inv[6] = -a[0] * a[6] * a[15] + a[0] * a[7] * a[14] + a[4] * a[2] * a[15] - a[4] * a[3] * a[14] - a[12] * a[2] * a[7] + a[12] * a[3] * a[6];
    inv[10] = a[0] * a[5] * a[15] - a[0] * a[7] * a[13] - a[4] * a[1] * a[15] + a[4] * a[3] * a[13] + a[12] * a[1] * a[7] - a[12] * a[3] * a[5];
    inv[14] = -a[0] * a[5] * a[14] + a[0] * a[6] * a[13] + a[4] * a[1] * a[14] - a[4] * a[2] * a[13] - a[12] * a[1] * a[6] + a[12] * a[2] * a[5];
    inv[3] = -a[1] * a[6] * a[11] + a[1] * a[7] * a[10] + a[5] * a[2] * a[11] - a[5] * a[3] * a[10] - a[9] * a[2] * a[7] + a[9] * a[3] * a[6];
    inv[7] = a[0] * a[6] * a[11] - a[0] * a[7] * a[10] - a[4] * a[2] * a[11] + a[4] * a[3] * a[10] + a[8] * a[2] * a[7] - a[8] * a[3] * a[6];
    inv[11] = -a[0] * a[5] * a[11] + a[0] * a[7] * a[9] + a[4] * a[1] * a[11] - a[4] * a[3] * a[9] - a[8] * a[1] * a[7] + a[8] * a[3] * a[5];
    inv[15] = a[0] * a[5] * a[10] - a[0] * a[6] * a[9] - a[4] * a[1] * a[10] + a[4] * a[2] * a[9] + a[8] * a[1] * a[6] - a[8] * a[2] * a[5];
    let det = a[0] * inv[0] + a[1] * inv[4] + a[2] * inv[8] + a[3] * inv[12];
    if det.abs() < 1e-20 || !det.is_finite() {
        return MAT4_IDENTITY;
    }
    inv.map(|x| x / det)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skel(names: &[&str], parents: &[i32]) -> Skeleton {
        Skeleton {
            name: None,
            bone_names: names.iter().map(|s| s.to_string()).collect(),
            parents: parents.to_vec(),
            reference_pose: names.iter().map(|_| QsTransform { translation: [0.0, 1.0, 0.0], ..QsTransform::IDENTITY }).collect(),
        }
    }

    #[test]
    fn merge_parts_by_name() {
        let base = skel(&["n_root", "j_kosi", "j_kao"], &[-1, 0, 1]);
        let face = skel(&["j_kao", "j_ago"], &[-1, 0]);
        let (rig, notes) = Rig::from_parts(&[&base, &face]);
        assert!(notes.is_empty());
        assert_eq!(rig.names, vec!["n_root", "j_kosi", "j_kao", "j_ago"]);
        assert_eq!(rig.parents, vec![-1, 0, 1, 2]);
        let m = rig.reference_model_space();
        assert!((m[3][13] - 4.0).abs() < 1e-6);
    }

    #[test]
    fn inverse_and_blend() {
        let t = QsTransform { translation: [1.0, 2.0, 3.0], rotation: quat_normalize([0.2, 0.3, 0.1, 0.9]), scale: [2.0, 2.0, 2.0] };
        let m = trs_matrix(&t);
        let i = mat4_inverse(&m);
        let p = mat4_mul(&m, &i);
        for (k, v) in p.iter().enumerate() {
            assert!((v - MAT4_IDENTITY[k]).abs() < 1e-5);
        }
        let mut a = vec![QsTransform::IDENTITY];
        blend(&mut a, &[t], 0.5);
        assert!((a[0].translation[0] - 0.5).abs() < 1e-6 && (a[0].scale[0] - 1.5).abs() < 1e-6);
    }

    #[test]
    fn roles_keep_the_ground_clips() {
        // Jagd Doll (d1007): demihuman.pap lists the airborne `swu` clips before idle.pap's ground idle
        let r = Roles::of_names(&["cbbm_sp_a_2lp", "cbnm_01f_lp0", "cbnm_swu_01f_lp0", "cbnm_swu_02f_lp0", "cbnm_swu_id0", "cbnm_id0"]);
        assert_eq!((r.idle, r.walk, r.run), (Some(5), Some(1), None));
        // a monster: unchanged
        let m = Roles::of_names(&["cbbm_id0", "cbbm_01f_lp0", "cbbm_02f_lp0", "cbbm_ded"]);
        assert_eq!((m.idle, m.walk, m.run, m.death), (Some(0), Some(1), Some(2), Some(3)));
        // only airborne clips: they are still used
        let s = Roles::of_names(&["cbnm_swu_id0", "cbnm_swu_02f_lp0"]);
        assert_eq!((s.idle, s.run), (Some(0), Some(1)));
    }

    #[test]
    fn track_time() {
        let tr = Track { clip: 0, start: 10.0, looping: true };
        assert!((tr.local_time(12.5, 2.0) - 0.5).abs() < 1e-6);
        let once = Track { looping: false, ..tr };
        assert_eq!(once.local_time(15.0, 2.0), 2.0);
        assert_eq!(once.local_time(9.0, 2.0), 0.0);
    }
}
