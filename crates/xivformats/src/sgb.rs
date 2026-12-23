//! `.sgb` shared groups: a scene chunk (`SCN1`) holding layer groups, each with layers of instance objects (the same
//! records as `.lgb`, [`crate::layer`]). Shared groups nest: a `SharedGroup` instance inside an `.sgb` places another
//! `.sgb` (the caller recurses; the C# exporter stops at depth 8, `XivExport/Program.cs:737`).
//!
//! Origin: ported from Lumina 7.7.2 (MIT), `Lumina.Data.Files.SgbFile`, `Lumina.Data.Parsing.Scene.SceneChunk.Read`
//! and `Lumina.Data.Parsing.Layer.LayerGroup.Read`. Lumina names nine scene fields `Unknown10..Unknown30` (offsets
//! 0x10..0x30 of the chunk) and three after the housing offset; they are kept as stored ([`SgbFile::scene_unknown`], their meaning is not
//! established). The timelines of a shared group are embedded TMB blocks right after the scene header ([`SgbFile::timelines`])
//! and its state names are a string pool at the end of the file ([`SgbFile::state_names`]).
//!
//! Layer group `i` is read at `20 + group_offset + 4 i`, exactly as Lumina does (`br.Seek(position2 + num + i * 4)`
//! then `LayerGroup.Read`); for the first group (the only one in every TEA file, see the tests) this is the group
//! record itself.

use crate::layer::{Layer, Rd};
use crate::tmb::{TmbData, TmbFile};
use crate::{FormatError, Result};

const F: &str = "SGB";

#[derive(Clone, Debug)]
pub struct LayerGroup {
    pub offset: usize,
    pub layer_group_id: u32,
    pub name: String,
    pub layers: Vec<Layer>,
}

#[derive(Clone, Debug)]
pub struct SgbFile {
    /// `SGB1`
    pub file_id: [u8; 4],
    pub file_size: i32,
    pub total_chunk_count: i32,
    /// `SCN1`
    pub chunk_id: [u8; 4],
    pub chunk_size: i32,
    /// Offset of the layer groups, relative to the chunk data (20).
    pub layer_groups_offset: i32,
    /// `Unknown10..Unknown30` (9 values), as stored.
    pub scene_unknown: [i32; 9],
    /// Offset of the housing settings (0 = none), relative to the chunk data.
    pub housing_offset: i32,
    /// `Unknown38`, `Padding3C`, `Padding40`, `Padding44`.
    pub scene_tail: [i32; 4],
    pub layer_groups: Vec<LayerGroup>,
    /// Timelines embedded in the file (one TMB per state), in file order; see [`SgbFile::timelines`].
    pub timelines: Vec<TmbFile>,
    /// State names (`p4_sky_on`, ...); see [`state_names`]. Pairing with `timelines` is NOT proven.
    pub state_names: Vec<String>,
    pub raw: Vec<u8>,
}

/// Embedded TMB blocks: contiguous `TMLB` blocks from 0x60 (end of the scene chunk header), each followed by padding
/// to 16 bytes, up to the layer groups (docs/tech/decor-re/sgb-anim.md section 1). A block that does not parse ends the
/// run (the rest is then not timelines).
fn embedded_timelines(bytes: &[u8], end: usize) -> Vec<TmbFile> {
    let mut out = Vec::new();
    let mut pos = 0x60usize;
    let end = end.min(bytes.len());
    while pos + 12 <= end && &bytes[pos..pos + 4] == b"TMLB" {
        let size = i32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap());
        if size < 12 || pos + size as usize > end {
            break;
        }
        match TmbFile::parse(&bytes[pos..pos + size as usize]) {
            Ok(t) => out.push(t),
            Err(_) => break,
        }
        pos += (size as usize + 15) & !15;
    }
    out
}

/// The state-name pool: the NUL-separated strings at the very end of the file, after the last path (a string with a
/// `.` or `/`). Empty when the file has none (`ckb0`, files without states).
fn state_names(bytes: &[u8]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut end = bytes.len();
    while end > 0 && bytes[end - 1] == 0 {
        end -= 1;
    }
    // walk backwards string by string
    while end > 0 {
        let start = bytes[..end].iter().rposition(|&b| b == 0).map_or(0, |p| p + 1);
        let mut s = &bytes[start..end];
        // the pool is preceded by a stray byte (0xff) glued to its first name: keep the clean suffix, then stop
        let clean = s.iter().rposition(|&b| !(b.is_ascii_alphanumeric() || b == b'_')).map_or(0, |p| p + 1);
        let last = clean > 0;
        if last && s[..clean].iter().any(|b| b.is_ascii_graphic()) {
            break; // a path or text, not a name
        }
        s = &s[clean..];
        if s.is_empty() || !s.iter().any(|b| b.is_ascii_alphabetic()) {
            break;
        }
        names.push(String::from_utf8_lossy(s).into_owned());
        if last || start == 0 {
            break;
        }
        end = start - 1;
    }
    names.reverse();
    names
}

/// One key of an F-curve (`TMFC` data): frame, value, in / out tangent (slope per frame; 0 / 0 = straight segment).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FKey {
    pub time: f32,
    pub value: f32,
    pub tan_in: f32,
    pub tan_out: f32,
}

/// An animated channel of a `C013` item. Channels (low byte of the id, `0xff0000xx`): `0x40..=0x42` translation,
/// `0x43..=0x45` rotation in degrees (X, Y, Z), `0x47..=0x49` scale. [I]: the grouping is read off the values (see
/// docs/tech/decor-re/sgb-anim.md section 6), not from a source.
#[derive(Clone, Debug, PartialEq)]
pub struct FCurve {
    pub channel: u8,
    /// sorted by time
    pub keys: Vec<FKey>,
}

impl FCurve {
    /// Value at `frame`: before the first key and after the last, the nearest key's value; between keys a cubic Hermite
    /// segment when either tangent is non-zero, a straight line otherwise.
    pub fn at(&self, frame: f32) -> f32 {
        let k = &self.keys;
        let (Some(first), Some(last)) = (k.first(), k.last()) else { return 0.0 };
        if frame <= first.time {
            return first.value;
        }
        if frame >= last.time {
            return last.value;
        }
        let i = k.iter().rposition(|x| x.time <= frame).unwrap_or(0);
        let (a, b) = (k[i], k[i + 1]);
        let dt = b.time - a.time;
        let u = (frame - a.time) / dt;
        if a.tan_out == 0.0 && b.tan_in == 0.0 {
            return a.value + (b.value - a.value) * u;
        }
        let (u2, u3) = (u * u, u * u * u);
        (2.0 * u3 - 3.0 * u2 + 1.0) * a.value + (u3 - 2.0 * u2 + u) * dt * a.tan_out + (-2.0 * u3 + 3.0 * u2) * b.value + (u3 - u2) * dt * b.tan_in
    }
}

/// The part of a transform a channel belongs to: 1 translation (`0x40..=0x42`), 2 rotation (`0x43..=0x45`), 4 scale.
pub fn part_of(channel: u8) -> u8 {
    match channel {
        0x40..=0x42 => 1,
        0x43..=0x45 => 2,
        _ => 4,
    }
}

/// The curves of one `C013` item: they run from frame `start` of the timeline for `length` frames (the curve's frame 0
/// is `start`), on the parts of the transform the item drives.
#[derive(Clone, Debug, PartialEq)]
pub struct CurveSet {
    pub start: i16,
    pub length: u32,
    pub curves: Vec<FCurve>,
}

/// What one `TMAC` (actor) of a timeline animates: the transform curves of its `C013` items.
#[derive(Clone, Debug, PartialEq)]
pub struct ActorClip {
    /// `TMAC` time field (100, 101, ...): the actor slot.
    pub slot: i16,
    /// instance id (in this file's layer) the slot is bound to; `None` = the group itself (stored as -1)
    pub target: Option<u32>,
    /// every curve of the actor, all `C013` items together (to ask whether and what it animates)
    pub curves: Vec<FCurve>,
    /// what places the object over the timeline, by start frame: the curves per `C013` item, and the fixed poses (`C018`,
    /// as curves of one key, length 0; before a `C013` of the same frame)
    pub sets: Vec<CurveSet>,
    /// the visibility / VFX / controller items of the actor's tracks, by time
    pub items: Vec<TimedItem>,
}

/// A timeline reduced to what is understood: its length and the transform curves per actor.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    /// index in [`SgbFile::timelines`]
    pub index: usize,
    /// id of the timeline's record in the scene table ([`SgbFile::timeline_ids`]): what a `C082` item names
    pub id: Option<i32>,
    /// pool name at the same index when the counts agree (pairing NOT proven)
    pub name: Option<String>,
    /// `TMDH` length, frames (30 per second, [I])
    pub length: u16,
    pub actors: Vec<ActorClip>,
}

/// Playback flags in each 0x2c scene timeline record.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TimelinePlayback {
    /// Starts this timeline when the layout finishes loading.
    pub auto_play: bool,
    /// Repeats when played with the timeline's default mode.
    pub looping: bool,
}

impl ActorClip {
    /// The object's translation, rotation (degrees, X Y Z) and scale at `frame` of the timeline, each `None` while nothing
    /// drives that part: per part, the last set begun at or before `frame` that carries it, read at `frame - start` and
    /// held on its last frame once its length is over (a missing channel of a driven part reads 0, 1 for the scale).
    /// The values are the object's transform in its group ([P]: the instances' own placements are the last key or a
    /// frame of their curves, `gear0` z 12, `shaf1` z 7.3 / 17.4, `ac_alx00` X 37 deg; `C018` holds the same values).
    pub fn pose(&self, frame: f32) -> [Option<[f32; 3]>; 3] {
        let mut out = [None; 3];
        for (i, part) in [1u8, 2, 4].into_iter().enumerate() {
            let Some(s) = self.sets.iter().rev().find(|s| f32::from(s.start) <= frame && s.curves.iter().any(|c| part_of(c.channel) == part)) else { continue };
            let mut f = frame - f32::from(s.start);
            if s.length > 0 {
                f = f.min(s.length as f32);
            }
            let first = [0x40u8, 0x43, 0x47][i];
            let rest = if part == 4 { 1.0 } else { 0.0 };
            out[i] = Some(std::array::from_fn(|k| s.curves.iter().find(|c| c.channel == first + k as u8).map_or(rest, |c| c.at(f))));
        }
        out
    }
}

impl Clip {
    /// The timeline is a spin: its curves move, and only rotation channels move (`cgea1_loop` 0 -> 360 in 60 frames).
    /// A spin repeats; a timeline that moves a translation or a scale (Alexander's rise into
    /// place, `alx_on_a`: Y from -145 up to 0 over 420 frames) or that animates nothing (visibility / VFX items only)
    /// plays once. The files carry no loop flag per timeline (the 0x2c slot records and `TMDH` hold none, sgb-anim.md
    /// section 9) and the instance flag (+0x45) is 1 on every group read, so the curves are what the data says.
    pub fn is_cycle(&self) -> bool {
        let mut spin = false;
        for c in self.actors.iter().flat_map(|a| &a.curves) {
            let Some(first) = c.keys.first() else { continue };
            if c.keys.iter().any(|k| (k.value - first.value).abs() > 1e-3) {
                if !(0x43..=0x45).contains(&c.channel) {
                    return false;
                }
                spin = true;
            }
        }
        spin
    }
}

/// A controller state a `C138` item sets on its group (sgb-anim.md section 8): `value` is the 1-based (door, rotation) or
/// 0-based (colour) state number of the item, `ramp` the item's flag (rotation: accelerate / decelerate instead of
/// switching at once).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CtrlState {
    pub value: i32,
    pub ramp: bool,
}

/// What one `C138` item sets (a field is `Some` when the item's "active" byte for it is non-zero).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ControllerSet {
    /// door: item +20 active, +21 flag, +24 value 1..3
    pub door: Option<CtrlState>,
    /// rotation: +28 active, +29 flag, +32 value (1 = turns, 2 = stopped)
    pub rotation: Option<CtrlState>,
    /// colour: +52 active, +56 value 0..3 (no flag)
    pub color: Option<CtrlState>,
}

/// The timeline items whose meaning is proven (sgb-anim.md section 8), other than `C013` curves.
#[derive(Clone, Debug, PartialEq)]
pub enum TlItem {
    /// `C019`: show / hide the actor's object (+20 visible, +21 also the sub-objects). No fade.
    Show { visible: bool, children: bool },
    /// `C058`: start the VFX instance (+20 u32, +24 u8).
    VfxStart { arg: u32, flag: u8 },
    /// `C059`: FireTrigger(N) on the VFX instance (+20 u32 N): trigger record N - 1 of the effect; 1 is the end record (the
    /// effect is stopped). Every N of the seven TEA groups is in range of its target's records (sgb-anim.md section 9).
    VfxStop { arg: u32 },
    /// `C140`: stop the VFX instance if it runs.
    VfxCut,
    /// `C138`: set the group's controller states.
    Controllers(ControllerSet),
    /// `C082`: play a timeline of this or a nested shared group (p4-enrage-stasis-re.md A.2). Every value of the files
    /// read lands on an existing id. Item +20 `timeline` = the id of the timeline's 0x2c record ([`Clip::id`]), +21
    /// `instance` = the child group id (0 = this group), +22 `parent` (0 = the child is placed by this group,
    /// else it is placed by the child group `parent` of this group), +23 `nested` (1 = one level further down: `instance`
    /// is placed by a group that `parent` places; `05 02 01 01` in `cka0` = timeline 5 of `hand1` (2) in `cka2`, which
    /// `cka1` (1) places).
    Play { timeline: u8, instance: u8, parent: u8, nested: bool },
    /// `C133`: stop a timeline; same four bytes at +20 as `C082`, `instance` 0 = this group's own timeline ([I], from the
    /// values: `hand1` 6 (the hands' stop) is one `C133` `05 00` = its own `hand1_loop`; `cka1` `clock0_hide` carries
    /// `05 02 01 00` = `hand1_loop` of `hand1` (2) in `cka2` (1) and the same for the three gears; `cka0` `clock1_off`
    /// carries `07 00` = its own `clock1_on2_a`, `08 01` = `clock0_ani_s` of `cka1`, `09 04` = `show_a` of `shaf0`).
    Stop { timeline: u8, instance: u8, parent: u8, nested: bool },
    /// `C104`: fade of the actor's object over `frames` (+12), to visible when `show` (+20 = 1), to hidden otherwise
    /// ([I]: `cka1` `clock0_ani_s` = `C019` hidden then `C104` flag 1, `clock0_ani_h` = `C019` visible then `C104` flag 0).
    Fade { frames: u32, show: bool },
}

/// A [`TlItem`] with its time in the timeline (frames).
#[derive(Clone, Debug, PartialEq)]
pub struct TimedItem {
    pub time: i16,
    pub item: TlItem,
}

/// Instance ids a layer lists with enable 0 in its `ObSetEnable` table: those objects start hidden / stopped
/// (sgb-anim.md section 8; the BG, VFX and sound instances of `p4_boss0`, `p4_gear0`, `alx00`... are the cases in TEA).
pub fn disabled_instances(layer: &Layer) -> std::collections::BTreeSet<u32> {
    layer.ob_set_enable_referenced.iter().filter(|o| o.ob_set_enable == 0).map(|o| o.instance_id).collect()
}

/// A rotation controller record of a group (type 2 of the scene's controller list, sgb-anim.md section 8): the BG
/// instance `instance` (of this file's layer) turns about `axis` (0 X, 1 Y, 2 Z) once per `period` frames (negative =
/// the other way), speeding up over `ramp` frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rotation {
    pub instance: u32,
    pub axis: u8,
    pub period: f32,
    pub ramp: f32,
}

fn u32_lenient(d: &[u8], o: usize) -> u32 {
    let mut b = [0u8; 4];
    for (i, v) in b.iter_mut().enumerate() {
        *v = d.get(o + i).copied().unwrap_or(0);
    }
    u32::from_le_bytes(b)
}

/// The curves of the `TMFC` item `id` of a timeline. Layout (decor-re/sgb-anim.md section 6): item fields
/// (+12 offset from +12 to the table, +16 curve count); table of 16-byte records `[0, channel (0xff0000xx), offset from
/// the record + 8, key count]`; keys of 24 bytes `[rate, value, tan in, tan out, flag, next frame]`.
///
/// Key times [P, 04/12]: key 0 is at frame 0 and the last field of a record is the frame of the NEXT key (the end of the
/// segment the key opens); `rate` is `1 / (next frame - own frame)` and both are 0 on the last record, which has no
/// segment. Proofs: `al_alx00` `alx_on_a` (8 records, next-frame fields 104, 235, 300, 358, 387, 405, 420, 0; rates
/// 1/104, 1/131, 1/65...; the clip is 420 frames long): its `C018` start pose is (y -145, X 15 deg) = the values of the
/// FIRST records, the last record is (0, 37 deg) = the instance's own placement, and the stored tangents are the mean of
/// the two slopes around each key under this reading only (-92.5: 0.756 between 0.505 and 1.088). The earlier reading
/// (the field is the key's own frame, the last key at frame 0) played every curve shifted by one key.
fn tmfc_curves(t: &TmbFile, id: i16) -> Vec<FCurve> {
    let Some(item) = t.items.iter().find(|i| i.magic == "TMFC" && i.id == id) else { return Vec::new() };
    let d = &t.raw;
    let table = item.offset as i64 + 12 + u32_lenient(d, item.offset + 12) as i64;
    let n = u32_lenient(d, item.offset + 16) as usize;
    let mut out = Vec::new();
    if table < 0 || n > 64 {
        return out;
    }
    for k in 0..n {
        let rec = table as usize + 16 * k;
        let channel = u32_lenient(d, rec + 4);
        if channel & 0xffff_ff00 != 0xff00_0000 || rec + 16 > d.len() {
            return Vec::new();
        }
        let count = u32_lenient(d, rec + 12) as usize;
        let at = rec as i64 + 8 + u32_lenient(d, rec + 8) as i32 as i64;
        if at < 0 || count > 4096 {
            return Vec::new();
        }
        let f = |o: usize| f32::from_bits(u32_lenient(d, o));
        let mut keys: Vec<FKey> = (0..count)
            .map(|i| {
                let o = at as usize + 24 * i;
                // own frame = the "next frame" field of the record before; 0 for the first
                let time = if i == 0 { 0.0 } else { f(o - 24 + 20) };
                FKey { time, value: f(o + 4), tan_in: f(o + 8), tan_out: f(o + 12) }
            })
            .collect();
        keys.sort_by(|a, b| a.time.total_cmp(&b.time));
        out.push(FCurve { channel: (channel & 0xff) as u8, keys });
    }
    out
}


fn u8_at(d: &[u8], o: usize) -> u8 {
    d.get(o).copied().unwrap_or(0)
}

/// The typed reading of a timeline item (`None` for the codes that are not typed here).
fn typed_item(t: &TmbFile, i: &crate::tmb::TmbItem) -> Option<TimedItem> {
    let d = &t.raw;
    let o = i.offset;
    let state = |active: usize, flag: Option<usize>, value: usize| {
        (u8_at(d, o + active) != 0).then(|| CtrlState { value: u32_lenient(d, o + value) as i32, ramp: flag.is_some_and(|f| u8_at(d, o + f) != 0) })
    };
    let item = match i.magic.as_str() {
        "C019" => TlItem::Show { visible: u8_at(d, o + 20) != 0, children: u8_at(d, o + 21) != 0 },
        "C058" => TlItem::VfxStart { arg: u32_lenient(d, o + 20), flag: u8_at(d, o + 24) },
        "C059" => TlItem::VfxStop { arg: u32_lenient(d, o + 20) },
        "C140" => TlItem::VfxCut,
        "C082" => TlItem::Play { timeline: u8_at(d, o + 20), instance: u8_at(d, o + 21), parent: u8_at(d, o + 22), nested: u8_at(d, o + 23) != 0 },
        "C133" => TlItem::Stop { timeline: u8_at(d, o + 20), instance: u8_at(d, o + 21), parent: u8_at(d, o + 22), nested: u8_at(d, o + 23) != 0 },
        "C104" => TlItem::Fade { frames: u32_lenient(d, o + 12), show: u32_lenient(d, o + 20) != 0 },
        "C138" => TlItem::Controllers(ControllerSet { door: state(20, Some(21), 24), rotation: state(28, Some(29), 32), color: state(52, None, 56) }),
        _ => return None,
    };
    Some(TimedItem { time: i.time, item })
}

/// The rotation controllers of the scene (docs/tech/decor-re/sgb-anim.md section 8): the block is at `20 + [0x34]`,
/// its list `(offset, count)` at `block + [block + 0x20]`, each entry an offset (from the entry) to a record whose
/// type is the first dword (2 = rotation: +0x10 BG instance id, +0x14 axis, +0x18 period, +0x1c ramp). The byte +4 is
/// the "created" flag: a record without it is not made.
fn rotations(bytes: &[u8]) -> Vec<Rotation> {
    let mut out = Vec::new();
    let rd = |o: i64| -> Option<u32> {
        let o = usize::try_from(o).ok()?;
        Some(u32::from_le_bytes(bytes.get(o..o + 4)?.try_into().ok()?))
    };
    let Some(block) = rd(0x34).map(|v| 20 + v as i64) else { return out };
    let Some(list) = rd(block + 0x20).map(|v| block + v as i64) else { return out };
    let (Some(off), Some(count)) = (rd(list), rd(list + 4)) else { return out };
    if count > 64 {
        return out;
    }
    for k in 0..count as i64 {
        let entry = list + off as i64 + 4 * k;
        let Some(rel) = rd(entry) else { break };
        let rec = entry + rel as i64;
        let (Some(kind), Some(made), Some(inst), Some(axis), Some(period), Some(ramp)) = (rd(rec), rd(rec + 4), rd(rec + 0x10), rd(rec + 0x14), rd(rec + 0x18), rd(rec + 0x1c)) else { continue };
        if kind == 2 && made & 0xff != 0 {
            out.push(Rotation { instance: inst & 0xff, axis: axis as u8, period: f32::from_bits(period), ramp: f32::from_bits(ramp) });
        }
    }
    out
}

/// One track (translation) of a transform controller (type 5 of the scene's controller list, client class `14218c548`,
/// built by `14075a4d0` / `14075aab0`, updated by `14075af70` + `14075b430`): record of 0x24 bytes at `rec + [rec + 0x20]`:
/// +0 u8 enabled, +4 f32 x3 target, +0x10 f32 jitter (random share of the target, 0 = none), +0x14 i32 duration and
/// +0x18 i32 interval, both in frames (`frames * 1000 / 30` ms), +0x1c ease (0 linear, 1 cubic in-out, 2 cubic in,
/// 3 cubic out), +0x20 loop mode (0 once / repeat, 1 there and back, 2 there and back twice).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlideTrack {
    pub target: [f32; 3],
    pub jitter: f32,
    /// seconds: `(frames * 1000 / 30)` in integer milliseconds
    pub duration: f32,
    /// seconds, the ramp-up / ramp-down of the state change (0 = none)
    pub interval: f32,
    pub ease: u8,
    pub mode: u8,
}

/// A transform controller (type 5): the BG instances `instances` of the group move by `translation` from their own
/// position. `looping` = the record's byte +0x18 (`ctrl + 0x28` in the client).
#[derive(Clone, Debug, PartialEq)]
pub struct Slide {
    pub instances: Vec<u32>,
    pub looping: bool,
    pub translation: Option<SlideTrack>,
}

impl SlideTrack {
    /// Share of the target reached `elapsed` seconds after the controller started (state 0xc, `initial_transform_state` 0),
    /// with no interval ramp and no jitter. `14075af70`: the phase `t` grows by `dt / duration`; past 1: mode 0 repeats
    /// (`looping`) or holds 1; mode 1 / 2 restart at 0 flipping a "back" flag (pass `k` odd = back, value `1 - f(t)`), 2
    /// passes (mode 1) or 4 (mode 2) per cycle, then repeat (`looping`) or stop at 0.
    pub fn share(&self, elapsed: f32, looping: bool) -> f32 {
        let d = self.duration;
        if d <= 0.0 || elapsed <= 0.0 {
            return 0.0;
        }
        let passes: u64 = match self.mode {
            1 => 2,
            2 => 4,
            _ => 1,
        };
        let x = f64::from(elapsed) / f64::from(d);
        let mut k = x.floor() as u64;
        let t = (x - x.floor()) as f32;
        if k >= passes && !looping {
            return if self.mode == 0 { 1.0 } else { 0.0 };
        }
        k %= passes;
        let t = t.clamp(0.0, 1.0);
        let f = match self.ease {
            1 => {
                if t < 0.5 {
                    0.5 * (2.0 * t).powi(3)
                } else {
                    1.0 - 0.5 * (2.0 - 2.0 * t).powi(3)
                }
            }
            2 => t.powi(3),
            3 => 1.0 - (1.0 - t).powi(3),
            _ => t,
        };
        if k % 2 == 1 {
            1.0 - f
        } else {
            f
        }
    }

    pub fn offset(&self, elapsed: f32, looping: bool) -> [f32; 3] {
        let s = self.share(elapsed, looping);
        [self.target[0] * s, self.target[1] * s, self.target[2] * s]
    }
}

/// The transform controllers of the scene (type 5 records, same list as [`rotations`]).
fn slides(bytes: &[u8]) -> Vec<Slide> {
    let mut out = Vec::new();
    let rd = |o: i64| -> Option<u32> {
        let o = usize::try_from(o).ok()?;
        Some(u32::from_le_bytes(bytes.get(o..o + 4)?.try_into().ok()?))
    };
    let Some(block) = rd(0x34).map(|v| 20 + v as i64) else { return out };
    let Some(list) = rd(block + 0x20).map(|v| block + v as i64) else { return out };
    let (Some(off), Some(count)) = (rd(list), rd(list + 4)) else { return out };
    if count > 64 {
        return out;
    }
    let f = |o: i64| rd(o).map(f32::from_bits);
    // milliseconds are integer: `(frames * 1000) / 30`, then / 1000
    let secs = |frames: u32| (frames.wrapping_mul(1000) / 30) as f32 / 1000.0;
    for k in 0..count as i64 {
        let entry = list + off as i64 + 4 * k;
        let Some(rel) = rd(entry) else { break };
        let rec = entry + rel as i64;
        let (Some(kind), Some(made), Some(ids), Some(n)) = (rd(rec), rd(rec + 4), rd(rec + 0x10), rd(rec + 0x14)) else { continue };
        if kind != 5 || made & 0xff == 0 || n > 16 {
            continue;
        }
        let instances = (0..n as i64).filter_map(|i| bytes.get(usize::try_from(rec + ids as i64 + i).ok()?).map(|b| u32::from(*b))).collect();
        let looping = bytes.get(usize::try_from(rec + 0x18).unwrap_or(usize::MAX)).is_some_and(|b| *b != 0);
        let track = |o: i64| -> Option<SlideTrack> {
            let r = rec + rd(rec + o)? as i32 as i64;
            if *bytes.get(usize::try_from(r).ok()?)? == 0 {
                return None;
            }
            Some(SlideTrack {
                target: [f(r + 4)?, f(r + 8)?, f(r + 12)?],
                jitter: f(r + 0x10)?,
                duration: secs(rd(r + 0x14)?),
                interval: secs(rd(r + 0x18)?),
                ease: rd(r + 0x1c)? as u8,
                mode: rd(r + 0x20)? as u8,
            })
        };
        out.push(Slide { instances, looping, translation: track(0x20) });
    }
    out
}

/// `(slot, instance id)` pairs, one per `TMAC` of every timeline in order, stored at the end of the scene table that
/// ends at field 0x28 (-1 = the group itself). `None` when the table does not have exactly that shape.
fn actor_pairs(bytes: &[u8], table_end: i32, timelines: &[TmbFile]) -> Option<Vec<(i16, i32)>> {
    let n: usize = timelines.iter().map(|t| t.items.iter().filter(|i| i.magic == "TMAC").count()).sum();
    let end = usize::try_from(20 + table_end as i64).ok()?;
    let start = end.checked_sub(8 * n)?;
    let body = bytes.get(start..end)?;
    let pairs: Vec<(i16, i32)> = body.chunks_exact(8).map(|c| (i32::from_le_bytes(c[..4].try_into().unwrap()) as i16, i32::from_le_bytes(c[4..].try_into().unwrap()))).collect();
    // every slot must equal the TMAC time field, in order: the self-check that this is the table
    let times: Vec<i16> = timelines.iter().flat_map(|t| t.items.iter().filter(|i| i.magic == "TMAC").map(|i| i.time)).collect();
    (pairs.iter().map(|p| p.0).eq(times.iter().copied())).then_some(pairs)
}

impl SgbFile {
    pub fn parse(bytes: &[u8]) -> Result<SgbFile> {
        let r = Rd { d: bytes, format: F };
        let id = |o: usize| -> Result<[u8; 4]> {
            bytes.get(o..o + 4).map(|s| [s[0], s[1], s[2], s[3]]).ok_or_else(|| crate::layer::short(F, "chunk id", o, bytes.len()))
        };
        let file_id = id(0)?;
        if &file_id != b"SGB1" {
            return Err(FormatError::invalid(F, format!("magic {:?}, expected SGB1", String::from_utf8_lossy(&file_id))));
        }
        let base = 20usize;
        let layer_groups_offset = r.i32(20, "layer group offset")?;
        let count = r.i32(24, "layer group count")?;
        if !(0..=10_000).contains(&count) {
            return Err(FormatError::invalid(F, format!("layer group count {count}")));
        }
        let mut scene_unknown = [0i32; 9];
        for (k, v) in scene_unknown.iter_mut().enumerate() {
            *v = r.i32(28 + 4 * k, "scene field")?;
        }
        let housing_offset = r.i32(64, "housing offset")?;
        let mut scene_tail = [0i32; 4];
        for (k, v) in scene_tail.iter_mut().enumerate() {
            *v = r.i32(68 + 4 * k, "scene field")?;
        }
        let groups_at = r.rel(base, layer_groups_offset, "layer groups")?;
        let mut layer_groups = Vec::with_capacity(count as usize);
        for i in 0..count as usize {
            let pos = groups_at + 4 * i;
            let layer_group_id = r.u32(pos, "layer group id")?;
            let name = r.string_at(pos + 4, pos, "layer group name")?;
            let layers_off = r.i32(pos + 8, "layer offsets")?;
            let n = r.i32(pos + 12, "layer count")?;
            if !(0..=100_000).contains(&n) {
                return Err(FormatError::invalid(F, format!("layer group {i}: layer count {n}")));
            }
            let table = r.rel(pos, layers_off, "layer table")?;
            let mut layers = Vec::with_capacity(n as usize);
            for j in 0..n as usize {
                let o = r.i32(table + 4 * j, "layer offset")?;
                let at = r.rel(table, o, "layer")?;
                layers.push(Layer::read(&r, at)?);
            }
            layer_groups.push(LayerGroup { offset: pos, layer_group_id, name, layers });
        }
        Ok(SgbFile {
            file_id,
            file_size: r.i32(4, "file size")?,
            total_chunk_count: r.i32(8, "chunk count")?,
            chunk_id: id(12)?,
            chunk_size: r.i32(16, "chunk size")?,
            layer_groups_offset,
            scene_unknown,
            housing_offset,
            scene_tail,
            layer_groups,
            timelines: embedded_timelines(bytes, groups_at),
            state_names: state_names(bytes),
            raw: bytes.to_vec(),
        })
    }

    pub fn read(src: &impl crate::GameSource, game_path: &str) -> Result<SgbFile> {
        Self::parse(&src.read(game_path)?)
    }

    /// The timelines reduced to their transform curves per actor (`C013` items with a `TMFC` curve set), actors bound
    /// to instance ids. Empty when the actor table does not check out (see [`actor_pairs`]).
    pub fn clips(&self) -> Vec<Clip> {
        let Some(pairs) = actor_pairs(&self.raw, self.scene_unknown[3], &self.timelines) else { return Vec::new() };
        let mut next = pairs.into_iter();
        let ids = self.timeline_ids();
        self.timelines
            .iter()
            .enumerate()
            .map(|(index, t)| {
                let mut actors = Vec::new();
                for ac in t.items.iter().filter(|i| i.magic == "TMAC") {
                    let (slot, target) = next.next().expect("counted");
                    let TmbData::Actor { tracks } = &ac.data else { continue };
                    let mut curves = Vec::new();
                    let mut sets = Vec::new();
                    let mut items = Vec::new();
                    for tr in t.items.iter().filter(|i| i.magic == "TMTR" && tracks.contains(&i.id)) {
                        let TmbData::Track { entries } = &tr.data else { continue };
                        items.extend(t.items.iter().filter(|i| entries.contains(&i.id)).filter_map(|i| typed_item(t, i)));
                        // C018: a fixed pose of the object, +20 translation, +32 rotation (radians), +44 scale (`alx_on_a`
                        // opens on (y -145, X 0.2618 rad = 15 deg), the first values of its curves; `shaf1` timelines 2 / 4
                        // are the shaft pulled in / pushed out, the two ends of `shaf1_ani`): kept as curves of one key
                        for c in t.items.iter().filter(|i| i.magic == "C018" && entries.contains(&i.id)) {
                            let f = |k: usize| f32::from_bits(u32_lenient(&t.raw, c.offset + 20 + 4 * k));
                            let key = |channel: u8, value: f32| FCurve { channel, keys: vec![FKey { time: 0.0, value, tan_in: 0.0, tan_out: 0.0 }] };
                            let set: Vec<FCurve> = (0..3).map(|k| key(0x40 + k as u8, f(k))).chain((0..3).map(|k| key(0x43 + k as u8, f(3 + k).to_degrees()))).chain((0..3).map(|k| key(0x47 + k as u8, f(6 + k)))).collect();
                            sets.push(CurveSet { start: c.time, length: 0, curves: set });
                        }
                        for c in t.items.iter().filter(|i| i.magic == "C013" && entries.contains(&i.id)) {
                            // C013 +20: id of its TMFC item; +24: which parts of the transform it drives, bit 0 the
                            // translation, bit 1 the rotation ([I] from the values: 2 on the spins (`cgea1_loop`), 3 on
                            // `alx_on_a` (moves and leans), and the two C013 of `gear0` in `cka0` `clock1_on3_a` are 1
                            // (only Y moves) and 2 (only the rotation moves), each carrying the other part at rest);
                            // bit 2 = scale is assumed (no file sets it); 0 = all
                            let fc = u32_lenient(&t.raw, c.offset + 20) as i16;
                            let mask = u32_lenient(&t.raw, c.offset + 24);
                            let set: Vec<FCurve> = tmfc_curves(t, fc).into_iter().filter(|k| mask == 0 || mask & u32::from(part_of(k.channel)) != 0).collect();
                            curves.extend(set.iter().cloned());
                            // C013 +12: its length in frames (241 for the ring of `clock1_on3_a`, 420 for `alx_on_a`)
                            sets.push(CurveSet { start: c.time, length: u32_lenient(&t.raw, c.offset + 12), curves: set });
                        }
                    }
                    items.sort_by_key(|i| i.time);
                    // by start frame; a pose (length 0) before the curves that begin on the same frame, whatever their tracks' order
                    sets.sort_by_key(|s| (s.start, s.length != 0));
                    actors.push(ActorClip { slot, target: (target >= 0).then_some(target as u32), curves, sets, items });
                }
                let name = (self.state_names.len() == self.timelines.len()).then(|| self.state_names[index].clone());
                Clip { index, id: ids.as_ref().map(|v| v[index]), name, length: t.length, actors }
            })
            .collect()
    }

    /// The id of each timeline (file order): the first word of its 0x2c record in the scene table (see
    /// [`SgbFile::slots`]). `None` when the table does not fit.
    pub fn timeline_ids(&self) -> Option<Vec<i32>> {
        let b = &self.raw;
        let at = |o: usize| b.get(o..o + 4).map(|s| i32::from_le_bytes(s.try_into().unwrap()));
        let head = usize::try_from(20 + i64::from(self.scene_unknown[2])).ok()?;
        let n = self.timelines.len();
        if at(head + 4)? as usize != n {
            return None;
        }
        (0..n).map(|i| at(head + 8 + 0x2c * i)).collect()
    }

    /// The slot table of the group: element `k` is the index (in [`SgbFile::timelines`]) of the timeline that bit `k` of a
    /// `PlayMapEffectTimeline` mask runs, `None` for a bit without timeline. Read from the scene table: field 0x24 points at
    /// `[slot count 8, timeline count]` then one 0x2c record per timeline starting with its id; the 16 bytes at
    /// `table_end (field 0x28) + 5` give the record id per bit (0 = none; several bits may share a timeline: the `p4_*`
    /// groups' `off_a` bit runs `off`). Checked on the seven TEA groups: `p3_bos00` gives on / on_a / off / off_a / move /
    /// move_a / stop / stop_a = file timelines [6, 0, 4, 5, -, 3, 2, 1]. `None` when the table does not fit.
    pub fn slots(&self) -> Option<[Option<usize>; 16]> {
        let b = &self.raw;
        let at = |o: usize| b.get(o..o + 4).map(|s| i32::from_le_bytes(s.try_into().unwrap()));
        let head = usize::try_from(20 + i64::from(self.scene_unknown[2])).ok()?;
        let end = usize::try_from(20 + i64::from(self.scene_unknown[3])).ok()?;
        let n = self.timelines.len();
        if at(head + 4)? as usize != n {
            return None;
        }
        let ids: Vec<i32> = (0..n).map(|i| at(head + 8 + 0x2c * i)).collect::<Option<_>>()?;
        let bytes = b.get(end + 5..end + 21)?;
        let mut out = [None; 16];
        for (k, &v) in bytes.iter().enumerate() {
            if v != 0 {
                out[k] = Some(ids.iter().position(|&id| id == i32::from(v))?);
            }
        }
        Some(out)
    }

    /// The first two bytes at +0x20 of each record are independent playback flags. Layout initialization copies
    /// them to bits 0 and 1 (R32 0x1407369c0). Finishing the layout starts timelines with bit 0 set (0x14071ed70)
    /// and uses bit 1 for the loop mode, as does a C082 request with playback mode -1 (0x140751ee0).
    pub fn timeline_playback(&self) -> Option<Vec<TimelinePlayback>> {
        let b = &self.raw;
        let head = usize::try_from(20 + i64::from(self.scene_unknown[2])).ok()?;
        let n = self.timelines.len();
        let count = u32::from_le_bytes(b.get(head + 4..head + 8)?.try_into().ok()?);
        if count as usize != n {
            return None;
        }
        (0..n).map(|i| {
            let at = head + 8 + 0x2c * i + 0x20;
            let flags = b.get(at..at + 2)?;
            Some(TimelinePlayback { auto_play: flags[0] != 0, looping: flags[1] != 0 })
        }).collect()
    }

    /// The timeline marked in the slot table: word +0x20 of its 0x2c record is 1 (on exactly one timeline in 5 of the 7 TEA
    /// groups, always the "off" state: `p3_stg_off`, `falx_off`, `alx_off`, `p4_sky_off`, `p4_stg_off`; on none in `b1724`
    /// and `b1745`; mapeffect-index.md). Read from the data and backed by the in-game observation (the far Alexander is
    /// absent before its order). This retains the arena's single pose convention. For the client's general playback
    /// flags, see [`SgbFile::timeline_playback`].
    pub fn default_timeline(&self) -> Option<usize> {
        let b = &self.raw;
        let at = |o: usize| b.get(o..o + 4).map(|s| i32::from_le_bytes(s.try_into().unwrap()));
        let head = usize::try_from(20 + i64::from(self.scene_unknown[2])).ok()?;
        let n = self.timelines.len();
        if at(head + 4)? as usize != n {
            return None;
        }
        let mut marked = (0..n).filter(|&i| at(head + 8 + 0x2c * i + 0x20) == Some(1));
        let first = marked.next()?;
        marked.next().is_none().then_some(first)
    }

    /// The rotation controllers of the group (the turning gears of P3: `p3_gea01` has one, instance 6, axis Y, 720
    /// frames per turn, ramp 15). Empty for a group without controllers (every P4 group).
    pub fn rotations(&self) -> Vec<Rotation> {
        rotations(&self.raw)
    }

    /// The transform controllers of the group (type 5; only `d2az_a4_pip01` has one in TEA).
    pub fn slides(&self) -> Vec<Slide> {
        slides(&self.raw)
    }

    /// Every layer of every group, in file order.
    pub fn layers(&self) -> impl Iterator<Item = &Layer> {
        self.layer_groups.iter().flat_map(|g| g.layers.iter())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(name: &str) -> Option<SgbFile> {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/tea/game/bg/ex1/02_dra_d2/shared/for_bg").join(name);
        SgbFile::parse(&std::fs::read(p).ok()?).ok()
    }

    #[test]
    fn timeline_playback_reads_the_two_independent_flags() {
        let head = 0x60;
        let mut bytes = vec![0; head + 8 + 0x2c * 2];
        bytes[..4].copy_from_slice(b"SGB1");
        bytes[12..16].copy_from_slice(b"SCN1");
        bytes[0x24..0x28].copy_from_slice(&(head as i32 - 20).to_le_bytes());
        bytes[head + 4..head + 8].copy_from_slice(&2_i32.to_le_bytes());
        bytes[head + 8 + 0x21] = 1;
        bytes[head + 8 + 0x2c + 0x20] = 1;
        let mut file = SgbFile::parse(&bytes).unwrap();
        let timeline = TmbFile { declared_size: 0, items: Vec::new(), length: 0, raw: Vec::new() };
        file.timelines = vec![timeline; 2];
        assert_eq!(file.timeline_playback(), Some(vec![
            TimelinePlayback { auto_play: false, looping: true },
            TimelinePlayback { auto_play: true, looping: false },
        ]));
        file.raw.truncate(head + 8 + 0x2c + 0x21);
        assert_eq!(file.timeline_playback(), None);
    }

    #[test]
    fn sky0_has_nine_timelines_and_nine_names() {
        let Some(s) = load("sgbg_d2az_p4_sky0.sgb") else { return };
        assert_eq!(s.timelines.len(), 9);
        assert_eq!(s.state_names.len(), 9);
        assert_eq!(s.state_names[0], "p4_sky_on");
        assert_eq!(s.state_names[8], "p4_sky_off_cut");
        // first block: TMDH + TMAL + 2 TMAC + 15 TMTR + 14 C082 + 1 C019 (sgb-anim.md section 1)
        let t = &s.timelines[0];
        assert_eq!(t.items.iter().filter(|i| i.magic == "C082").count(), 14);
        assert_eq!(t.items.iter().filter(|i| i.magic == "TMTR").count(), 15);
    }

    #[test]
    fn bos00_has_seven() {
        let Some(s) = load("sgbg_d2az_p3_bos00.sgb") else { return };
        assert_eq!(s.timelines.len(), 7);
        assert_eq!(s.state_names.len(), 7);
        assert_eq!(s.state_names[0], "p3_stg_on_a");
    }

    /// The slot table names, bit by bit, the state each mask bit runs (the state names are the file's own).
    #[test]
    fn slot_table_names_the_states() {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/tea/game/bg/ex1/02_dra_d2/shared");
        let none = "-";
        let cases: [(&str, Vec<&str>); 7] = [
            ("for_bg/sgbg_d2az_p3_bos00.sgb", vec!["p3_stg_on", "p3_stg_on_a", "p3_stg_off", "p3_stg_off_a", none, "p3_stg_move_a", "p3_stg_stop", "p3_stg_stop_a"]),
            ("for_vfx/sgvf_d2az_b1724.sgb", vec!["line_on", "line_on_a", "line_off", "line_off_a", "line_stop", "line_stop_a", "line_fast", "line_fast_a"]),
            ("for_bg/sgbg_d2a0_ac_alx00.sgb", vec!["falx_off", "falx_on2off", "falx_on", "falx_off2on"]),
            ("for_bg/sgbg_d2az_al_alx00.sgb", vec!["alx_on", "alx_on_a", "alx_off", "alx_off_a"]),
            ("for_bg/sgbg_d2az_p4_sky0.sgb", vec!["p4_sky_on", "p4_sky_on_a", "p4_sky_off", "p4_sky_off", none, "p4_sky_normal_a", "p4_sky_fast", "p4_sky_fast_a", "p4_sky_stop", "p4_sky_stop_a", none, none, none, none, none, "p4_sky_off_cut"]),
            ("for_bg/sgbg_d2az_p4_boss0.sgb", vec!["p4_stg_on", "p4_stg_on_a", "p4_stg_off", "p4_stg_off", none, "p4_stg_normal_a", "p4_stg_fast", "p4_stg_fast_a", "p4_stg_stop", "p4_stg_stop_a"]),
            ("for_vfx/sgvf_d2az_b1745.sgb", vec!["changevfx_off", "changevfx_anim", "changevfx_off", "changevfx_off"]),
        ];
        for (file, want) in cases {
            let Some(s) = std::fs::read(base.join(file)).ok().and_then(|b| SgbFile::parse(&b).ok()) else { continue };
            let slots = s.slots().unwrap_or_else(|| panic!("{file}: no slot table"));
            for (k, slot) in slots.iter().enumerate() {
                let got = slot.map_or(none, |i| s.state_names[i].as_str());
                assert_eq!(got, want.get(k).copied().unwrap_or(none), "{file} bit {k}");
            }
        }
        // p3_bos00: file timeline -> bit, the inverse the issue asked for
        if let Some(s) = load("sgbg_d2az_p3_bos00.sgb") {
            let slots = s.slots().unwrap();
            let inv: Vec<usize> = (0..7).map(|t| slots.iter().position(|x| *x == Some(t)).unwrap()).collect();
            assert_eq!(inv, [1, 7, 6, 5, 2, 3, 0]);
        }
    }

    /// The marked timeline is the "off" state in 5 groups, none in the two effect groups.
    #[test]
    fn default_timeline_is_the_off_state() {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/tea/game/bg/ex1/02_dra_d2/shared");
        let cases = [
            ("for_vfx/sgvf_d2az_b1724.sgb", None),
            ("for_bg/sgbg_d2az_p3_bos00.sgb", Some("p3_stg_off")),
            ("for_bg/sgbg_d2a0_ac_alx00.sgb", Some("falx_off")),
            ("for_bg/sgbg_d2az_al_alx00.sgb", Some("alx_off")),
            ("for_bg/sgbg_d2az_p4_sky0.sgb", Some("p4_sky_off")),
            ("for_bg/sgbg_d2az_p4_boss0.sgb", Some("p4_stg_off")),
            ("for_vfx/sgvf_d2az_b1745.sgb", None),
        ];
        for (file, want) in cases {
            let Some(s) = std::fs::read(base.join(file)).ok().and_then(|b| SgbFile::parse(&b).ok()) else { continue };
            let got = s.default_timeline().map(|i| s.state_names[i].as_str());
            assert_eq!(got, want, "{file}");
        }
    }

    /// Which timelines are spins, over every group of the pack (the names are only printed): Alexander's backdrop and the
    /// stage timelines are one-shot, the turning gears' are cycles.
    #[test]
    fn only_rotation_timelines_are_cycles() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/tea/game/bg/ex1/02_dra_d2/shared/for_bg");
        let Ok(rd) = std::fs::read_dir(&dir) else { return };
        let mut cycles = Vec::new();
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(s) = load(&name) else { continue };
            for c in s.clips() {
                if c.is_cycle() {
                    cycles.push(format!("{name}:{}", c.name.clone().unwrap_or_default()));
                }
                if name.contains("alx0") {
                    assert!(!c.is_cycle(), "{name} {:?}", c.name);
                }
            }
        }
        println!("cycles: {cycles:?}");
        for must in ["sgbg_d2az_p4_cgea1.sgb:cgea1_loop", "sgbg_d2az_p4_shaf0.sgb:shaf0_loop", "sgbg_d2az_p4_hand1.sgb:hand1_loop"] {
            assert!(cycles.iter().any(|c| c == must) || cycles.is_empty(), "{must} not a cycle");
        }
    }

    /// Raw `TMDH` / `TMAL` items of every timeline of the groups named in `SURVEY` (comma list of `.sgb` file names):
    /// `SURVEY=sgbg_d2az_al_alx00.sgb cargo test -p xivsim-xivformats --lib survey_tmdh -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn survey_tmdh() {
        for f in std::env::var("SURVEY").unwrap_or_default().split(',').filter(|f| !f.is_empty()) {
            let Some(s) = load(f) else { continue };
            println!("== {f}");
            for (i, t) in s.timelines.iter().enumerate() {
                let hex = |m: &str| t.items.iter().filter(|x| x.magic == m).map(|x| x.raw.iter().map(|b| format!("{b:02x}")).collect::<String>()).collect::<Vec<_>>().join(" ");
                println!(" tl {i} {:?} len {} TMDH {} | TMAL {}", s.state_names.get(i), t.length, hex("TMDH"), hex("TMAL"));
            }
        }
    }

    /// Raw 0x2c records of the slot table, the 16 slot bytes and the text around them:
    /// `cargo test -p xivsim-xivformats --target-dir target-ui survey_slot_records -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn survey_slot_records() {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/tea/game/bg/ex1/02_dra_d2/shared");
        for file in ["for_vfx/sgvf_d2az_b1724", "for_bg/sgbg_d2az_p3_bos00", "for_bg/sgbg_d2a0_ac_alx00", "for_bg/sgbg_d2az_p4_sky0", "for_bg/sgbg_d2az_p4_boss0", "for_bg/sgbg_d2az_al_alx00", "for_vfx/sgvf_d2az_b1745"] {
            let Some(s) = std::fs::read(base.join(format!("{file}.sgb"))).ok().and_then(|b| SgbFile::parse(&b).ok()) else { continue };
            let b = &s.raw;
            let head = 20 + s.scene_unknown[2] as usize;
            let end = 20 + s.scene_unknown[3] as usize;
            println!("== {file}: scene_unknown {:?} head {head:#x} end {end:#x}", s.scene_unknown);
            println!(" head words {:?}", (0..2).map(|i| i32::from_le_bytes(b[head + 4 * i..head + 4 * i + 4].try_into().unwrap())).collect::<Vec<_>>());
            for i in 0..s.timelines.len() {
                let r = &b[head + 8 + 0x2c * i..head + 8 + 0x2c * (i + 1)];
                let w: Vec<String> = r.chunks(4).map(|c| format!("{:08x}", u32::from_le_bytes(c.try_into().unwrap()))).collect();
                println!(" rec {i} ({:?}) {}", s.state_names.get(i), w.join(" "));
            }
            println!(" end..+0x30: {:02x?}", &b[end..end + 0x30]);
        }
    }

    #[test]
    fn cgea1_loop_is_a_full_turn_about_z() {
        let Some(s) = load("sgbg_d2az_p4_cgea1.sgb") else { return };
        let clips = s.clips();
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].name.as_deref(), Some("cgea1_loop"));
        assert_eq!(clips[0].length, 60);
        let a = &clips[0].actors[0];
        assert_eq!((a.slot, a.target), (100, Some(2)));
        let rz = a.curves.iter().find(|c| c.channel == 0x45).unwrap();
        assert_eq!(rz.keys.len(), 2);
        assert_eq!((rz.at(0.0), rz.at(30.0), rz.at(60.0)), (0.0, 180.0, 360.0));
        // the stop state carries no curve
        assert!(clips[1].actors[0].curves.is_empty());
    }

    /// Key times: key 0 at frame 0, each record carries the frame of the next key. `alx_on_a` starts on its `C018` pose
    /// (y -145, X 15 deg) and ends on the instance's own placement (0, 37 deg) at its last frame, 420.
    #[test]
    fn alx_on_a_rises_from_its_start_pose_to_its_placement() {
        let Some(s) = load("sgbg_d2az_al_alx00.sgb") else { return };
        let c = s.clips().into_iter().find(|c| c.name.as_deref() == Some("alx_on_a")).unwrap();
        assert_eq!(c.length, 420);
        let a = c.actors.iter().find(|a| !a.curves.is_empty()).unwrap();
        let ch = |n: u8| a.curves.iter().find(|k| k.channel == n).unwrap();
        assert_eq!((ch(0x41).at(0.0), ch(0x41).at(104.0), ch(0x41).at(420.0)), (-145.0, -92.5, 0.0));
        assert_eq!((ch(0x43).at(0.0), ch(0x43).at(200.0), ch(0x43).at(420.0)), (15.0, 5.0, 37.0));
        // the C018 pose of frame 0 does not outlive the curves that start on the same frame
        assert_eq!(a.pose(0.0), [Some([0.0, -145.0, 0.0]), Some([15.0, 0.0, 0.0]), Some([1.0; 3])]);
        assert_eq!(a.pose(420.0), [Some([0.0, 0.0, 0.0]), Some([37.0, 0.0, 0.0]), Some([1.0; 3])]);
    }

    /// `cka0` (a P4 clock): the nested timelines its own timelines play (`C082`), and the notched ring's descent.
    #[test]
    fn cka0_plays_the_timelines_of_its_children() {
        let Some(s) = load("sgbg_d2az_p4_cka0.sgb") else { return };
        let clips = s.clips();
        let plays = |n: &str| -> Vec<(i16, u8, u8, u8, bool)> {
            let c = clips.iter().find(|c| c.name.as_deref() == Some(n)).unwrap();
            let mut v: Vec<_> = c
                .actors
                .iter()
                .flat_map(|a| a.items.iter())
                .filter_map(|t| match t.item {
                    TlItem::Play { timeline, instance, parent, nested } => Some((t.time, timeline, instance, parent, nested)),
                    _ => None,
                })
                .collect();
            v.sort();
            v
        };
        // the default state hides the dial (`cka1` 7 = clock0_hide), the shaft (`shaf0` 8 = hide) and the ring (`gear0` 3)
        assert_eq!(plays("clock1_off"), vec![(0, 3, 5, 0, false), (0, 7, 1, 0, false), (0, 8, 4, 0, false)]);
        // Temporal Prison - 3.13 s: the dial fades in (8 = clock0_ani_s), hands and gears start 70 frames later
        let on2 = plays("clock1_on2_a");
        assert!(on2.contains(&(0, 8, 1, 0, false)) && on2.contains(&(70, 5, 2, 1, true)), "{on2:?}");
        // the ring is shown (2 = gear0_show) by the timeline that lowers it
        assert_eq!(plays("clock1_on3_a"), vec![(0, 2, 5, 0, false)]);
        // the hands and the three gears are stopped (their timeline 6)
        let stop = plays("clock1_stop_a");
        for inst in [2, 4, 5, 6] {
            assert!(stop.contains(&(0, 6, inst, 1, true)), "{stop:?}");
        }
        let on3 = clips.iter().find(|c| c.name.as_deref() == Some("clock1_on3_a")).unwrap();
        let ring = on3.actors.iter().find(|a| a.target == Some(5)).unwrap();
        let ch = |n: u8| ring.curves.iter().find(|k| k.channel == n).unwrap();
        // one curve per channel: the translation of the first C013, the rotation of the second
        assert_eq!(ring.curves.iter().filter(|k| k.channel == 0x44).count(), 1);
        assert_eq!((ch(0x41).at(0.0), ch(0x41).at(240.0), ch(0x42).at(0.0)), (20.0, 0.0, 12.0));
        assert!((ch(0x41).at(220.0) - 1.2133).abs() < 1e-3 && (ch(0x41).at(237.0) - 0.6222).abs() < 1e-3);
        assert_eq!((ch(0x44).at(0.0), ch(0x44).at(241.0)), (0.0, 720.0));
        assert!((ch(0x44).at(220.0) - 695.96).abs() < 0.01);
        // ids of the nested groups' timelines
        let ids = |f: &str| load(f).map(|s| s.clips().iter().map(|c| (c.id.unwrap(), c.name.clone().unwrap())).collect::<Vec<_>>()).unwrap();
        assert!(ids("sgbg_d2az_p4_cka1.sgb").contains(&(7, "clock0_hide".to_string())));
        assert!(ids("sgbg_d2az_p4_cka1.sgb").contains(&(8, "clock0_ani_s".to_string())));
        assert!(ids("sgbg_d2az_p4_gear0.sgb").contains(&(2, "gear0_show".to_string())));
        // clock0_ani_s: hidden, then the fade to visible over 60 frames
        let cka1 = load("sgbg_d2az_p4_cka1.sgb").unwrap().clips();
        let ani: Vec<TlItem> = cka1.iter().find(|c| c.name.as_deref() == Some("clock0_ani_s")).unwrap().actors[0].items.iter().map(|t| t.item.clone()).collect();
        let stop = |instance: u8| TlItem::Stop { timeline: 5, instance, parent: 1, nested: false };
        // ... after stopping the loops of the hands (2) and the three gears (4, 5, 6) of `cka2` (C133)
        assert_eq!(ani, vec![TlItem::Show { visible: false, children: true }, stop(2), stop(4), stop(5), stop(6), TlItem::Fade { frames: 60, show: true }]);
        // the hands' own stop (6) stops their loop (5)
        let hand = load("sgbg_d2az_p4_hand1.sgb").unwrap().clips();
        let h6 = hand.iter().find(|c| c.id == Some(6)).unwrap();
        assert!(h6.actors.iter().flat_map(|a| a.items.iter()).all(|t| t.item == TlItem::Stop { timeline: 5, instance: 0, parent: 0, nested: false }));
        // 18 turns of the long hand (60 frames each, one after the other) for one of the short hand (1080 frames)
        let h5 = hand.iter().find(|c| c.id == Some(5)).unwrap();
        let long = h5.actors.iter().find(|a| a.target == Some(2)).unwrap();
        assert_eq!(long.sets.iter().map(|s| (s.start, s.length)).collect::<Vec<_>>(), (0..18).map(|k| (60 * k, 60)).collect::<Vec<_>>());
        assert_eq!(long.pose(90.0)[1], Some([0.0, 0.0, 180.0]));
    }

    /// Placement of every animated instance against the first and last values of its curves:
    /// `cargo test -p xivsim-xivformats --lib survey_curve_bases -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn survey_curve_bases() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/tea/game/bg/ex1/02_dra_d2/shared/for_bg");
        let Ok(rd) = std::fs::read_dir(&dir) else { return };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(s) = load(&name) else { continue };
            for c in s.clips() {
                for a in c.actors.iter().filter(|a| !a.curves.is_empty()) {
                    let base = a.target.and_then(|id| s.layers().flat_map(|l| l.instances.iter()).find(|i| i.instance_id == id)).map(|i| (i.transform.translation, i.transform.rotation.map(f32::to_degrees), i.transform.scale));
                    let v: Vec<String> = a.curves.iter().map(|k| format!("{:02x}:{}..{}", k.channel, k.at(0.0), k.at(f32::from(c.length as i16)))).collect();
                    println!("{name} {:?} len {} target {:?} base {base:?} curves {}", c.name, c.length, a.target, v.join(" "));
                }
            }
        }
    }

    #[test]
    fn shaf0_binds_to_its_child() {
        let Some(s) = load("sgbg_d2az_p4_shaf0.sgb") else { return };
        let c = s.clips();
        assert_eq!(c[1].name.as_deref(), Some("shaf0_loop"));
        assert_eq!(c[1].actors[0].target, Some(1));
        assert!(c[1].actors[0].curves.iter().any(|k| k.channel == 0x45 && k.keys.len() == 2));
    }

    #[test]
    fn gear0_show_and_hide_items() {
        let Some(s) = load("sgbg_d2az_p4_gear0.sgb") else { return };
        let c = s.clips();
        assert_eq!((c[0].name.as_deref(), c[1].name.as_deref()), (Some("gear0_show"), Some("gear0_hide")));
        let on = |i: usize, slot: i16| c[i].actors.iter().find(|a| a.slot == slot).map(|a| (a.target, a.items.iter().map(|t| t.item.clone()).collect::<Vec<_>>())).unwrap();
        // slot 100 -> instance 1 (the wheel): C019 visible + sub-objects; slot 101 -> instance 5 (the VFX): C058
        assert_eq!(on(0, 100), (Some(1), vec![TlItem::Show { visible: true, children: true }]));
        assert_eq!(on(0, 101), (Some(5), vec![TlItem::VfxStart { arg: 0, flag: 0 }]));
        assert_eq!(on(1, 100), (Some(1), vec![TlItem::Show { visible: false, children: true }]));
        assert_eq!(on(1, 101), (Some(5), vec![TlItem::VfxStop { arg: 1 }]));
        // no rotation controller (P4 turns by C013)
        assert!(s.rotations().is_empty());
    }

    #[test]
    fn pip01_has_a_translation_controller() {
        let Some(s) = load("sgbg_d2az_a4_pip01.sgb") else { return };
        let sl = s.slides();
        assert_eq!(sl.len(), 1);
        assert_eq!(sl[0].instances, vec![1, 3]);
        assert!(sl[0].looping);
        let t = sl[0].translation.unwrap();
        assert_eq!((t.target, t.ease, t.mode), ([0.0, -4.0, 0.0], 1, 1));
        assert!((t.duration - 0.333).abs() < 1e-6, "10 frames = 333 ms");
        // there and back, repeated, cubic in-out: half way at 1/2 of a pass, back at 0 after two
        assert_eq!(t.share(0.0, true), 0.0);
        assert!((t.share(t.duration * 0.5, true) - 0.5).abs() < 1e-5);
        assert!((t.share(t.duration * 1.5, true) - 0.5).abs() < 1e-5);
        assert!(t.share(t.duration * 2.0, true).abs() < 1e-5);
        assert!((t.share(t.duration * 0.25, true) - 0.5 * 0.125).abs() < 1e-5);
        assert_eq!(t.share(t.duration * 3.0, false), 0.0);
    }

    #[test]
    fn p3_gears_have_a_rotation_controller_and_c138_states() {
        let Some(s) = load("sgbg_d2az_p3_gea01.sgb") else { return };
        assert_eq!(s.rotations(), vec![Rotation { instance: 6, axis: 1, period: 720.0, ramp: 15.0 }]);
        let rot = |name: &str| {
            let c = s.clips().into_iter().find(|c| c.name.as_deref() == Some(name)).unwrap();
            c.actors.iter().flat_map(|a| a.items.iter()).find_map(|i| match &i.item {
                TlItem::Controllers(k) => Some(*k),
                _ => None,
            })
        };
        let k = |value, ramp| Some(ControllerSet { door: None, rotation: Some(CtrlState { value, ramp }), color: None });
        assert_eq!(rot("g1_stop_ani_"), k(2, true));
        assert_eq!(rot("g1_loop"), k(1, false));
        assert_eq!(rot("g1_loop_ani"), k(1, true));
        assert_eq!(rot("g1_stop"), k(2, false));
        let Some(g4) = load("sgbg_d2az_p3_gea04.sgb") else { return };
        assert_eq!(g4.rotations(), vec![Rotation { instance: 1, axis: 1, period: 180.0, ramp: 15.0 }]);
    }
}
