//! Audio packs (docs/tech/pack-format.md, "Audio packs"): a pack with `[pack] kind = "audio"` and `for = "<combat pack id>"`
//! holds sound files only, laid over a combat pack. `game/index.toml` lists which files the combat cites and how; the
//! `.scd` files themselves are the game's own bytes under `game/sound/...` (private, never in git, never in a public archive).
//!
//! The combat pack never depends on it: without an audio pack there is nothing to load, nothing to report. This module only
//! loads and validates (and decodes the parameter block of the scenery sounds, [`SoundParam`]); the playing is the app's.

use std::collections::BTreeSet;

use serde::Deserialize;

use crate::schema::PackManifest;
use crate::{Diagnostic, PackPath, PackSource, SUPPORTED_FORMATS};

/// `[pack].kind` of an audio pack.
pub const KIND: &str = "audio";

/// `game/index.toml`, written by `collect audio`. Fields whose meaning is not proven are kept raw (`*_raw`, `raw_*`).
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AudioIndex {
    pub format: u32,
    /// the combat pack this sound belongs to
    #[serde(rename = "for")]
    pub for_pack: String,
    /// every `.scd` the index cites (game path, lower case)
    #[serde(default)]
    pub file: Vec<FileRef>,
    /// TMB (timeline) -> sounds, in file order
    #[serde(default)]
    pub tmb: Vec<TmbSounds>,
    /// AVFX -> emitters that carry a sound
    #[serde(default)]
    pub avfx: Vec<AvfxSounds>,
    /// zone music: the table chain, the tracks, the assignment per phase with its level of proof
    #[serde(default)]
    pub music: Option<Music>,
    /// scenery ambience: Sound objects of the layout, the ESSB of the territory
    #[serde(default)]
    pub ambience: Option<Ambience>,
    /// what the game files prove about voices
    #[serde(default)]
    pub voice: Option<Voice>,
    /// the opening cutscene of the instance and the sound files it cites
    #[serde(default)]
    pub cutscene: Option<CutsceneSounds>,
}

/// Lanes a `[[file]]` can be cited by.
pub const LANES: [&str; 6] = ["tmb", "avfx", "music", "ambience", "essb", "cutscene"];

/// `[music]`: `TerritoryType.BGM` (raw) -> `BGMSituation` row ; `ContentFinderCondition` -> `InstanceContent` -> `BGM` / `WinBGM` -> table `BGM` (`File`).
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Music {
    pub territory: u32,
    pub territory_bgm_raw: u32,
    /// the `BGMSituation` row's day / night / battle BGM ids (1 = the null track)
    pub territory_situation_bgm: Vec<u32>,
    pub content_finder_condition: u32,
    pub instance_content: u32,
    pub instance_bgm: u32,
    pub win_bgm: u32,
    #[serde(default)]
    pub track: Vec<MusicTrack>,
    #[serde(default)]
    pub phase: Vec<MusicPhase>,
    /// changes of music inside a phase, dated by an entry of the phase's timeline
    #[serde(default)]
    pub event: Vec<MusicEvent>,
    #[serde(default)]
    pub maprange: Vec<MapRangeBgm>,
}

/// The proof levels of a music assignment, best first: `replay` (read in the packets of recorded runs), `table` (a game table),
/// `secondary` (a note or a public source, named in `source`), `none` (unknown: nothing is played for it).
pub const MUSIC_PROOFS: [&str; 4] = ["replay", "table", "secondary", "none"];

/// A change of music inside a phase: at the moment of the phase's timeline entry `at` (its `call`, read from the combat pack, which this
/// index does not copy) plus `after` seconds (may be negative: before the entry, so possibly before the phase's own start), the music
/// becomes `bgm`, or goes silent (`silence`: the game's null track, BGM row with no sound). Replaces what the phase's own row set.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MusicEvent {
    pub phase: String,
    /// `call` of an entry of the phase's `timeline.toml`
    pub at: String,
    /// seconds from that entry
    pub after: f64,
    /// BGM row id (the track must be in `[[music.track]]` unless `silence`)
    pub bgm: u32,
    #[serde(default)]
    pub silence: bool,
    pub proof: String,
    pub source: String,
}

/// A music file and the fields of its `.scd` entry that a player needs (Vorbis: loop = byte offsets in the stream).
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MusicTrack {
    pub bgm: u32,
    /// "instance" (InstanceContent.BGM), "win" (WinBGM), "phase" (named by a secondary source), "maprange"
    pub role: String,
    pub path: String,
    pub size: u64,
    pub encoding: String,
    pub channels: u32,
    pub frequency: u32,
    pub stream_bytes: u64,
    pub loop_start_byte: u64,
    pub loop_end_byte: u64,
}

/// The music of a phase of the combat pack, from the start of the phase. `proof`: "replay" (read in recorded runs), "table" (read from a
/// game table), "secondary" (a note of ours or a public source, not proven by the game files; `source` names it), "none" (unknown, `bgm` = 0).
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MusicPhase {
    pub phase: String,
    pub bgm: u32,
    pub proof: String,
    pub source: String,
}

/// A `MapRange` instance of the layout (it has a BGM field and an enable flag).
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MapRangeBgm {
    pub layer: String,
    pub chain: String,
    pub instance_id: u32,
    pub bgm: u32,
    pub bgm_enabled: bool,
    pub bgm_zone_in_only: bool,
    pub shape: i32,
    pub priority: i32,
    pub position: [f32; 3],
    pub scale: [f32; 3],
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Ambience {
    pub objects: u32,
    /// Layers whose objects are eligible for playback only with an explicit phase assignment.
    #[serde(default)]
    pub phase_bound_layers: Vec<String>,
    #[serde(default)]
    pub object: Vec<AmbienceObject>,
    #[serde(default)]
    pub essb: Option<Essb>,
}

/// A Sound instance (layout asset type 7). `chain` = `path#instance id` of each shared group, outermost first (`#eobj` = an event
/// object's own group); `position` = world position; `param_hex` = `SEParam.Binaries`, raw (the meaning is not proven).
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AmbienceObject {
    pub layer: String,
    pub phases: Vec<String>,
    pub chain: Vec<String>,
    pub instance_id: u32,
    pub name: String,
    pub scd: String,
    pub position: [f32; 3],
    pub local_position: [f32; 3],
    pub local_rotation: [f32; 3],
    pub local_scale: [f32; 3],
    /// `SEParam.SoundEffectType` (3 point, 4 point + direction, 5 line, 6 poly line, 7 surface, 8 to 12 obstruction, 13 controller, 14 polygon)
    pub effect_type: i32,
    pub auto_play: u8,
    pub no_far_clip: u8,
    pub point_selection_raw: u32,
    pub param_hex: String,
}

/// Shape of a scenery sound (`SEParam` type, docs/tech/audio-re/separam.md §1, §2.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundShape {
    Point,
    Line,
    PolyLine,
    Surface,
    Polygon,
}

/// The parameters of a scenery sound that the client's attenuation reads, decoded from `SEParam` and its `Binaries`
/// (docs/tech/audio-re/separam.md, proven in the client for the point: `r0`, `r1`, `range_volume`, `volume`; same offsets
/// per shape in §2.3). The raw hex stays in the index; this is the one decoder.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoundParam {
    pub shape: SoundShape,
    /// starts on its own when the instance is placed (the trigger of the others is unknown)
    pub auto_play: bool,
    /// `IsNoFarClip`: effect not followed
    pub no_far_clip: bool,
    /// inner radius: full volume up to it
    pub r0: f32,
    /// outer radius: silence beyond (the value for `d >= r1` is not written by the client's function: not proven)
    pub r1: f32,
    /// gain at the inner radius ("RangeVolume", RV)
    pub range_volume: f32,
    /// final multiplier of the object
    pub volume: f32,
}

impl SoundParam {
    /// Gain at distance `d` (yalms), the client's law of the point (`0x141ee2530`, separam.md §3 items 3 and 4):
    /// `d < r0`: `RV + (1 - RV) (1 - d / r0)`; `r0 <= d < r1`: `RV (1 - (d - r0) / (r1 - r0))`; then times the volume.
    /// `d >= r1`: **0, an engine choice, not proven** (the function writes nothing there). Not applied here, not proven:
    /// proximity fade (inactive in all 66 objects), occlusion, slope limiter, the `k` factor of item 2 (taken as 1).
    pub fn gain(&self, d: f32) -> f32 {
        if d >= self.r1 {
            return 0.0;
        }
        let rv = self.range_volume;
        let g = if d < self.r0 { rv + (1.0 - rv) * (1.0 - d / self.r0) } else { rv * (1.0 - (d - self.r0) / (self.r1 - self.r0)) };
        g * self.volume
    }
}

fn hex_bytes(s: &str) -> Result<Vec<u8>, String> {
    if s.len() % 2 != 0 || !s.is_ascii() {
        return Err("param_hex: odd length or not ASCII".into());
    }
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).map_err(|_| format!("param_hex: bad digit at {}", 2 * i))).collect()
}

impl AmbienceObject {
    /// Decodes `param_hex` (the `Binaries`) with `effect_type`, `auto_play` and `no_far_clip` of the object.
    pub fn param(&self) -> Result<SoundParam, String> {
        let b = hex_bytes(&self.param_hex)?;
        // (shape, size of the entry, offsets of r0, r1, range volume, volume), separam.md §2.2 / §2.3
        let (shape, size, r0, rv): (SoundShape, usize, usize, usize) = match self.effect_type {
            3 => (SoundShape::Point, 0x80, 0x30, 0x40),
            5 => (SoundShape::Line, 0x70, 0x40, 0x50),
            6 => (SoundShape::PolyLine, 0x150, 0x120, 0x130),
            7 => (SoundShape::Surface, 0xa0, 0x60, 0x70),
            14 => (SoundShape::Polygon, 0x260, 0x20, 0x30),
            t => return Err(format!("effect type {t}: not a shape of separam.md")),
        };
        if b.len() != size || u16::from_le_bytes([b[0], b[1]]) as usize != size {
            return Err(format!("Binaries: {} bytes, header says {}, shape {shape:?} has {size}", b.len(), u16::from_le_bytes([b[0], b[1]])));
        }
        let f = |at: usize| f32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        let p = SoundParam {
            shape,
            auto_play: self.auto_play != 0,
            no_far_clip: self.no_far_clip != 0,
            r0: f(r0),
            r1: f(r0 + 4),
            range_volume: f(rv),
            volume: f(rv + 4),
        };
        if !(p.r0.is_finite() && p.r1.is_finite() && p.range_volume.is_finite() && p.volume.is_finite()) || p.r0 < 0.0 || p.r1 < p.r0 {
            return Err(format!("Binaries: radii {} / {} are not 0 <= r0 <= r1", p.r0, p.r1));
        }
        Ok(p)
    }
}

/// The ESSB the territory's LVB names: one entry per weather id, sound arrays of 5 string slots.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Essb {
    pub file: String,
    #[serde(default)]
    pub weather: Vec<EssbWeather>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct EssbWeather {
    pub id: u32,
    pub slots: Vec<Vec<String>>,
    pub record_offsets_raw: [u32; 3],
    pub tail_f32_raw: [f32; 3],
}

/// `none` for every voice route that was searched and found empty.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Voice {
    pub npc_yell: String,
    pub content_talk: String,
    pub tmb: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CutsceneSounds {
    pub row: u32,
    pub path: String,
    pub file: String,
    pub scd: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FileRef {
    pub path: String,
    /// size of the file in the game
    pub size: u64,
    /// which lanes cite it: "tmb", "avfx"
    pub via: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TmbSounds {
    pub path: String,
    pub c063: Vec<C063Ref>,
}

/// One `C063` entry of a TMB.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct C063Ref {
    /// frame of the entry (field +10 of the item)
    pub delay: i32,
    pub scd: String,
    /// field +28 of the item, not interpreted
    pub raw_u32_28: u32,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AvfxSounds {
    pub path: String,
    pub emitter: Vec<EmitterSound>,
}

/// An AVFX emitter that carries a sound.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct EmitterSound {
    /// rank of the `Emit` chunk in the file
    pub index: u32,
    pub scd: String,
    /// `SdNo`: index in the sound table of the `.scd`
    pub sound_no: i32,
    /// `LpSt` / `LpEd`, raw: the unit and the meaning are not proven
    pub lp_st_raw: i32,
    pub lp_ed_raw: i32,
}

/// A loaded audio pack.
#[derive(Clone, Debug)]
pub struct AudioPack {
    pub id: String,
    pub version: String,
    /// id of the combat pack it complements
    pub for_pack: String,
    pub index: AudioIndex,
    /// Game paths available to the decoder. A browser reading the local game checks the
    /// indexed candidates on demand, so a missing file there is discovered at first play.
    pub present: BTreeSet<String>,
    /// non-fatal findings (a pack whose files are not shipped, for example)
    pub notes: Vec<Diagnostic>,
    /// Where the `.scd` files are read from: `<root>/game/<path>`, for `xpk::read_file` (native) or `xpk_remote::read_virtual`
    /// (web). A folder, or `<archive>#xpk/fight` for an archive. Empty when the pack was loaded from a bare source.
    pub root: String,
}

impl AudioPack {
    /// True when the `.scd` is in this pack.
    pub fn has_file(&self, game_path: &str) -> bool {
        self.present.contains(&game_path.to_ascii_lowercase())
    }

    /// The `C063` sounds of a timeline (game path), if the index has it.
    pub fn tmb(&self, tmb_path: &str) -> Option<&[C063Ref]> {
        let p = tmb_path.to_ascii_lowercase();
        self.index.tmb.iter().find(|t| t.path == p).map(|t| t.c063.as_slice())
    }

    /// The emitter sounds of an AVFX (game path), if the index has it.
    pub fn avfx(&self, avfx_path: &str) -> Option<&[EmitterSound]> {
        let p = avfx_path.to_ascii_lowercase();
        self.index.avfx.iter().find(|t| t.path == p).map(|t| t.emitter.as_slice())
    }

    /// The music track the index assigns to a phase (`None`: no `[music]`, unknown phase, or no music proven or named for it).
    pub fn music_for_phase(&self, phase: &str) -> Option<(&MusicTrack, &MusicPhase)> {
        let m = self.index.music.as_ref()?;
        let p = m.phase.iter().find(|p| p.phase == phase && p.bgm != 0)?;
        Some((m.track.iter().find(|t| t.bgm == p.bgm)?, p))
    }

    /// Number of files of the index that are not in the pack.
    pub fn missing(&self) -> usize {
        self.index.file.iter().filter(|f| !self.present.contains(&f.path)).count()
    }
}

/// Reads `pack.toml` far enough to know whether it is an audio pack (`None`: no readable manifest).
pub fn is_audio_manifest(text: &str) -> bool {
    text.parse::<toml::Table>()
        .ok()
        .and_then(|t| t.get("pack")?.get("kind")?.as_str().map(|k| k == KIND))
        .unwrap_or(false)
}

/// True when the folder holds an audio pack.
#[cfg(not(target_arch = "wasm32"))]
pub fn is_audio_dir(dir: impl AsRef<std::path::Path>) -> bool {
    std::fs::read_to_string(dir.as_ref().join("pack.toml")).map(|t| is_audio_manifest(&t)).unwrap_or(false)
}

/// Loads and validates an audio pack folder (`xivsim-cli check` on it).
#[cfg(not(target_arch = "wasm32"))]
pub fn load_dir(dir: impl AsRef<std::path::Path>) -> Result<AudioPack, Vec<Diagnostic>> {
    let mut p = load(&crate::DirSource::new(dir.as_ref()))?;
    p.root = dir.as_ref().to_string_lossy().replace('\\', "/");
    Ok(p)
}

/// The audio pack of a combat pack folder (see [`for_combat_loc`]).
#[cfg(not(target_arch = "wasm32"))]
pub fn for_combat_dir(dir: &std::path::Path, combat_id: &str) -> (Option<AudioPack>, Vec<Diagnostic>) {
    for_combat_loc(&dir.to_string_lossy(), combat_id)
}

/// Loads and validates an audio pack: `pack.toml` (`kind = "audio"`, `for`, no combat content) and `game/index.toml`.
/// A `.scd` named by the index that is not in the source is not an error (the game files are not in git, a pack can be
/// checked without them): it is counted in [`AudioPack::missing`] and noted.
pub fn load(src: &dyn PackSource) -> Result<AudioPack, Vec<Diagnostic>> {
    let hint = src.id_hint();
    let mut diags = Vec::new();
    let manifest_path = PackPath::new("pack.toml").expect("static path");
    let file = format!("{hint}:pack.toml");
    let all: BTreeSet<PackPath> = match src.list() {
        Ok(l) => l.into_iter().collect(),
        Err(e) => return Err(vec![Diagnostic::error("P001", format!("{hint}:"), format!("cannot list the pack: {e}"))]),
    };
    if !all.contains(&manifest_path) {
        return Err(vec![Diagnostic::error("P001", file, "pack.toml is missing")]);
    }
    let text = match src.read(&manifest_path) {
        Ok(b) => String::from_utf8_lossy(&b).into_owned(),
        Err(e) => return Err(vec![Diagnostic::error("P001", file, format!("cannot read pack.toml: {e}"))]),
    };
    // version gate (same as a combat pack): a pack for a newer sim is refused here, the callers turn that into "no sound"
    if !crate::gate::check(&file, &text, &mut diags) {
        return Err(diags);
    }
    // unknown keys are a warning (P014), not an error: a newer pack stays readable (PACK_GUIDE section 0, point 12)
    let Some(manifest) = crate::tolerant::parse::<PackManifest>(&file, &text, &mut diags) else {
        return Err(diags);
    };
    if !SUPPORTED_FORMATS.contains(&manifest.format) {
        return Err(vec![Diagnostic::error("P001", &file, format!("format {} is not supported (known: {SUPPORTED_FORMATS:?})", manifest.format))
            .near(&text, "format")]);
    }
    let p = &manifest.pack;
    if p.id != hint {
        diags.push(Diagnostic::error("P002", &file, format!("[pack].id {:?} differs from the folder name {hint:?}", p.id)).near(&text, "id"));
    }
    if p.kind.as_deref() != Some(KIND) {
        diags.push(Diagnostic::error("P013", &file, format!("not an audio pack: [pack].kind must be {KIND:?}")).near(&text, "[pack]"));
    }
    let for_pack = p.for_pack.clone().unwrap_or_default();
    if for_pack.is_empty() {
        diags.push(Diagnostic::error("P013", &file, "an audio pack names the combat pack it is for: [pack].for").near(&text, "[pack]"));
    }
    if semver::Version::parse(&p.version).is_err() {
        diags.push(Diagnostic::error("P011", &file, format!("version {:?} is not semver", p.version)).near(&text, "version"));
    }
    let combat_keys = p.base.is_some()
        || p.territory.is_some()
        || p.level.is_some()
        || p.default_strat.is_some()
        || !p.strats.is_empty()
        || !manifest.phase.is_empty()
        || manifest.aggro.is_some()
        || !manifest.action.is_empty()
        || !manifest.actions.is_empty()
        || !manifest.option.is_empty();
    if combat_keys {
        diags.push(Diagnostic::error("P013", &file, "an audio pack holds no combat content (base, territory, strats, phases, actions, options)").near(&text, "[pack]"));
    }
    // the index
    let ifile = format!("{hint}:game/index.toml");
    let ipath = PackPath::new("game/index.toml").expect("static path");
    let mut index = None;
    if !all.contains(&ipath) {
        diags.push(Diagnostic::error("P013", &ifile, "game/index.toml is missing (written by `collect audio`)"));
    } else {
        match src.read(&ipath) {
            Ok(b) => {
                let t = String::from_utf8_lossy(&b).into_owned();
                index = crate::tolerant::parse::<AudioIndex>(&ifile, &t, &mut diags);
            }
            Err(e) => diags.push(Diagnostic::error("P001", &ifile, format!("cannot read: {e}"))),
        }
    }
    let mut present = BTreeSet::new();
    let mut notes = Vec::new();
    if let Some(i) = &index {
        if !SUPPORTED_FORMATS.contains(&i.format) {
            diags.push(Diagnostic::error("P001", &ifile, format!("index format {} is not supported", i.format)));
        }
        if i.for_pack != for_pack {
            diags.push(Diagnostic::error("P013", &ifile, format!("index is for {:?}, pack.toml for {for_pack:?}", i.for_pack)));
        }
        let listed: BTreeSet<&str> = i.file.iter().map(|f| f.path.as_str()).collect();
        let mut cited = i
            .tmb
            .iter()
            .flat_map(|t| t.c063.iter().map(|c| c.scd.as_str()))
            .chain(i.avfx.iter().flat_map(|a| a.emitter.iter().map(|e| e.scd.as_str())))
            .collect::<Vec<_>>();
        // the other lanes: music, scenery ambience, the ESSB sound arrays, the cutscene
        if let Some(m) = &i.music {
            cited.extend(m.track.iter().map(|t| t.path.as_str()));
            for p in &m.phase {
                if !MUSIC_PROOFS.contains(&p.proof.as_str()) {
                    diags.push(Diagnostic::error("P013", &ifile, format!("[[music.phase]] {:?}: proof {:?} is not replay, table, secondary or none", p.phase, p.proof)));
                }
                if (p.proof == "none") != (p.bgm == 0) {
                    diags.push(Diagnostic::error("P013", &ifile, format!("[[music.phase]] {:?}: proof {:?} and bgm {} disagree (none <=> 0)", p.phase, p.proof, p.bgm)));
                }
                if p.bgm != 0 && !m.track.iter().any(|t| t.bgm == p.bgm) {
                    diags.push(Diagnostic::error("P013", &ifile, format!("[[music.phase]] {:?}: bgm {} has no [[music.track]]", p.phase, p.bgm)));
                }
            }
            for e in &m.event {
                if !MUSIC_PROOFS.contains(&e.proof.as_str()) || e.proof == "none" {
                    diags.push(Diagnostic::error("P013", &ifile, format!("[[music.event]] {:?} at {:?}: proof {:?} is not replay, table or secondary", e.phase, e.at, e.proof)));
                }
                if e.silence == m.track.iter().any(|t| t.bgm == e.bgm) {
                    diags.push(Diagnostic::error("P013", &ifile, format!("[[music.event]] {:?} at {:?}: bgm {} must be a [[music.track]] unless silence = true (and not both)", e.phase, e.at, e.bgm)));
                }
                if !e.after.is_finite() || e.at.is_empty() || e.source.is_empty() {
                    diags.push(Diagnostic::error("P013", &ifile, format!("[[music.event]] {:?} at {:?}: needs a finite `after`, an `at` entry and a `source`", e.phase, e.at)));
                }
            }
            for t in &m.track {
                if t.loop_end_byte > t.stream_bytes || t.loop_start_byte > t.loop_end_byte {
                    diags.push(Diagnostic::error("P013", &ifile, format!("[[music.track]] bgm {}: loop {}..{} is outside the stream ({} bytes)", t.bgm, t.loop_start_byte, t.loop_end_byte, t.stream_bytes)));
                }
            }
        }
        if let Some(a) = &i.ambience {
            cited.extend(a.object.iter().filter(|o| !o.scd.is_empty()).map(|o| o.scd.as_str()));
            if a.objects as usize != a.object.len() {
                diags.push(Diagnostic::error("P013", &ifile, format!("[ambience] objects = {} but {} [[ambience.object]]", a.objects, a.object.len())));
            }
            if let Some(e) = &a.essb {
                cited.extend(e.weather.iter().flat_map(|w| w.slots.iter().flatten()).filter(|s| !s.is_empty()).map(|s| s.as_str()));
            }
        }
        if let Some(c) = &i.cutscene {
            cited.extend(c.scd.iter().map(|s| s.as_str()));
        }
        cited.sort_unstable();
        cited.dedup();
        for s in cited {
            if !listed.contains(s) {
                diags.push(Diagnostic::error("P013", &ifile, format!("{s:?} is cited but not listed in [[file]]")));
            }
        }
        for f in &i.file {
            if let Some(bad) = f.via.iter().find(|v| !LANES.contains(&v.as_str())) {
                diags.push(Diagnostic::error("P013", &ifile, format!("[[file]] {:?}: unknown lane {bad:?} in via", f.path)));
            }
        }
        for f in &i.file {
            match PackPath::new(&format!("game/{}", f.path)) {
                Some(pp) if f.path.ends_with(".scd") && f.path == f.path.to_ascii_lowercase() => {
                    if all.contains(&pp) {
                        present.insert(f.path.clone());
                    }
                }
                _ => diags.push(Diagnostic::error("P013", &ifile, format!("[[file]] {:?}: expected a lower-case game path ending in .scd", f.path))),
            }
        }
        let missing = i.file.len() - present.len();
        if missing > 0 {
            notes.push(Diagnostic::info(
                "P013",
                &ifile,
                format!("{missing} of {} sound files are not in this pack (the game files are not shipped with the sources: run `collect audio`); those sounds stay silent", i.file.len()),
            ));
        }
    }
    if diags.iter().any(|d| d.is_error()) {
        diags.extend(notes);
        return Err(diags);
    }
    // the warnings (P014 for a key this sim does not know) stay visible as notes
    notes.extend(diags);
    Ok(AudioPack { id: p.id.clone(), version: p.version.clone(), for_pack, index: index.expect("index loaded when no error"), present, notes, root: String::new() })
}

/// True when the archive is the archive of an audio pack (its `pack.toml` says `kind = "audio"`): such an archive is not a fight.
pub fn is_audio_archive(a: &crate::xpk::Archive) -> bool {
    a.read(&format!("{}/pack.toml", crate::xpk::PREFIX_FIGHT)).ok().and_then(|b| String::from_utf8(b).ok()).is_some_and(|t| is_audio_manifest(&t))
}

/// Folder of a public archive that holds the sound index: `audio/pack.toml` and `audio/game/index.toml` (the lists only, never
/// a `.scd`). The sounds themselves are read from the installed game ([`crate::fallback`]).
pub const PREFIX_AUDIO: &str = "audio";

/// A marker for the local web reader. Never an HTTP URL.
pub const WEB_GAME_ROOT: &str = "local-sqpack";

/// Only used after the browser has mounted the user's installation. The public
/// archive contains the index, while the actual SCDs stay in the local SqPack.
pub async fn from_public_remote(a: &crate::xpk_remote::RemoteArchive, combat_id: &str) -> Result<Option<AudioPack>, String> {
    let manifest = format!("{PREFIX_AUDIO}/pack.toml");
    let index = format!("{PREFIX_AUDIO}/game/index.toml");
    if !a.has(&manifest) || !a.has(&index) {
        return Ok(None);
    }
    let mut src = crate::MemorySource::new(format!("{combat_id}-audio"));
    src.insert("pack.toml", a.read(&manifest).await?);
    src.insert("game/index.toml", a.read(&index).await?);
    public_web_index(&src, combat_id).map(Some)
}

fn public_web_index(src: &dyn PackSource, combat_id: &str) -> Result<AudioPack, String> {
    let mut p = load(src).map_err(|d| d.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("\n"))?;
    if p.for_pack != combat_id {
        return Err(format!("audio index for {:?}, expected {combat_id:?}", p.for_pack));
    }
    // Do not fetch every sound and music track to check presence at startup.
    p.present = p.index.file.iter().map(|f| f.path.clone()).collect();
    p.notes.clear();
    p.root = WEB_GAME_ROOT.to_string();
    Ok(p)
}

#[test]
fn web_installation_loads_only_the_sound_index_and_checks_the_combat() {
    let mut src = crate::MemorySource::new("fight-audio".to_string());
    src.insert("pack.toml", br#"format = 1
[pack]
id = "fight-audio"
version = "0.1.0"
engine = "^0.1"
kind = "audio"
for = "fight"
"#.to_vec());
    src.insert("game/index.toml", br#"format = 1
for = "fight"
[[file]]
path = "sound/vfx/example.scd"
size = 4
via = ["tmb"]
"#.to_vec());
    let p = public_web_index(&src, "fight").unwrap();
    assert_eq!(p.root, WEB_GAME_ROOT);
    assert!(p.has_file("sound/vfx/example.scd"));
    assert!(public_web_index(&src, "another").is_err());
}

/// The sound of a public archive, played from the installed game (native): the index of [`PREFIX_AUDIO`], with `present` = the
/// files the installation serves and `root` = the last layer root of the pack (so `<root>/game/<path>` falls back to the game).
/// `None` when the archive has no index (an older public archive: no sound, no message), when no game is installed or when the
/// installation has none of the files. A full audio pack on disk is looked for first by the caller and wins.
#[cfg(not(target_arch = "wasm32"))]
pub fn from_public_archive(a: &std::sync::Arc<crate::xpk::Archive>, combat_id: &str, last_root: &str) -> Option<AudioPack> {
    if !crate::fallback::active() || !a.has(&format!("{PREFIX_AUDIO}/pack.toml")) || !a.has(&format!("{PREFIX_AUDIO}/game/index.toml")) {
        return None;
    }
    let mut p = load(&a.layer(PREFIX_AUDIO, &format!("{combat_id}-audio"))).ok()?;
    if p.for_pack != combat_id {
        return None;
    }
    p.present = p.index.file.iter().filter(|f| crate::xpk::file_exists(&format!("{last_root}/game/{}", f.path))).map(|f| f.path.clone()).collect();
    if p.present.is_empty() {
        return None;
    }
    p.notes.clear();
    p.root = last_root.to_string();
    Some(p)
}

/// Loads the audio pack of an `.xpk` (native): the archive built by `xivsim-cli pack build <audio pack folder>`, its files read one
/// at a time from the archive (`root` = `<archive>#xpk/fight`).
#[cfg(not(target_arch = "wasm32"))]
pub fn load_xpk(path: impl AsRef<std::path::Path>) -> Result<AudioPack, Vec<Diagnostic>> {
    let loc = path.as_ref().to_string_lossy().replace('\\', "/");
    let a = crate::xpk::open_cached(&loc).map_err(|e| vec![Diagnostic::error("P001", loc.clone(), e)])?;
    let mut p = load(&a.layer(crate::xpk::PREFIX_FIGHT, &a.meta.id))?;
    p.root = format!("{loc}{}{}", crate::xpk::VIRTUAL_MARK, crate::xpk::PREFIX_FIGHT);
    Ok(p)
}

/// Loads the audio pack of an archive read over HTTP (web): `pack.toml` and `game/index.toml` are downloaded, the `.scd` files are
/// only listed by name (they are read later, one by one, from `root` = `<url>#xpk/fight`, which must be [`xpk_remote::register`]ed).
pub async fn load_remote(a: &crate::xpk_remote::RemoteArchive) -> Result<AudioPack, String> {
    let fight = format!("{}/", crate::xpk::PREFIX_FIGHT);
    let mut src = crate::MemorySource::new(a.meta.id.clone());
    for name in ["pack.toml", "game/index.toml"] {
        src.insert(name, a.read(&format!("{fight}{name}")).await?);
    }
    for (name, _) in a.dir.names() {
        if let Some(rel) = name.strip_prefix(&fight).filter(|r| r.starts_with("game/") && r.ends_with(".scd")) {
            if crate::PackPath::new(rel).is_some() {
                src.insert(rel, []);
            }
        }
    }
    let mut p = load(&src).map_err(|d| d.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("\n"))?;
    p.root = format!("{}{}{}", a.url, crate::xpk::VIRTUAL_MARK, crate::xpk::PREFIX_FIGHT);
    Ok(p)
}

/// Both loose and archived audio packs are supported beside the fight and beside the executable.
/// At each location prefer the same format as the fight. An embedded fight has a virtual parent.
#[cfg(not(target_arch = "wasm32"))]
pub fn candidates(loc: &str, combat_id: &str) -> Vec<String> {
    let exe = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_string_lossy().replace('\\', "/")));
    candidates_in(loc, combat_id, exe.as_deref())
}

#[cfg(not(target_arch = "wasm32"))]
fn candidates_in(loc: &str, combat_id: &str, exe: Option<&str>) -> Vec<String> {
    let l = loc.trim_end_matches(['/', '\\']);
    let parent = l.rsplit_once(['/', '\\']).map_or(".", |(p, _)| p);
    let mut paths = Vec::new();
    for dir in std::iter::once(parent).chain(exe.filter(|d| *d != parent)) {
        let folder = format!("{dir}/{combat_id}-audio");
        let archive = format!("{folder}.xpk");
        if crate::xpk::is_xpk_location(l) {
            paths.extend([archive, folder]);
        } else {
            paths.extend([folder, archive]);
        }
    }
    paths
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn sound_lookup_supports_a_loose_pack_next_to_the_program() {
    assert_eq!(
        candidates_in("embedded/tea-public.xpk", "tea", Some("bin")),
        ["embedded/tea-audio.xpk", "embedded/tea-audio", "bin/tea-audio.xpk", "bin/tea-audio"]
    );
    assert_eq!(
        candidates_in("packs/dsr", "dsr", Some("packs")),
        ["packs/dsr-audio", "packs/dsr-audio.xpk"]
    );
}

/// The audio pack of the combat pack at `loc` (folder or archive): the first of [`candidates`] that exists. `None` when there is
/// none (no message of any kind); an audio pack that does not load is reported in the second part and left out.
#[cfg(not(target_arch = "wasm32"))]
pub fn for_combat_loc(loc: &str, combat_id: &str) -> (Option<AudioPack>, Vec<Diagnostic>) {
    for c in candidates(loc, combat_id) {
        let p = std::path::Path::new(&c);
        let found = if crate::xpk::is_xpk_location(&c) { p.is_file() } else { p.join("pack.toml").is_file() };
        if !found {
            continue;
        }
        let r = if crate::xpk::is_xpk_location(&c) { load_xpk(p) } else { load_dir(p) };
        return match r {
            Ok(a) if a.for_pack == combat_id => (Some(a), Vec::new()),
            Ok(a) => (None, vec![Diagnostic::warn("P013", format!("{}:pack.toml", a.id), format!("audio pack ignored: it is for {:?}, not {combat_id:?}", a.for_pack))]),
            Err(d) => (None, d.into_iter().map(|mut x| {
                x.severity = crate::Severity::Warn;
                x.message = format!("audio pack ignored: {}", x.message);
                x
            }).collect()),
        };
    }
    (None, Vec::new())
}
