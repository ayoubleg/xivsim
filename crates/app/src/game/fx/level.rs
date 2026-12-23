//! Effects placed in the level: the `VFX` instances of the current phase's layout layers (pack index
//! `[territory."<id>".phase.<phase>] layers`, the same layers the arena draws) and of the shared groups (`.sgb`) those
//! layers place, recursively (depth 8, the C# exporter's limit, `XivExport/Program.cs:737`).
//!
//! Only instances with `IsAutoPlay` set start by themselves; the others wait for a director / timeline event the sim
//! does not report (counted, logged once; OPEN in docs/design/09-implementation-notes.md), unless the pack's `fx.toml`
//! names the trigger record that starts one (`[[level_start]]`, rules.rs: the arena border of TEA).
//!
//! Frame: an instance's world matrix is in game coordinates; the arena root sits at `to_world(0, 0)` (game minus the
//! arena centre). Engine space mirrors Bevy's z; the host basis is `diag(1,1,-1) R diag(-1,1,1)`, the conversion an
//! actor root gets (`actors::root_frame`: a game facing becomes a proper turn about +Y in engine space, local +Z
//! forward). See docs/tech/vfx-in-fight.md section 2.

use std::{collections::{BTreeSet, HashMap}, sync::Arc};

use xivsim_xivformats::layer::{asset_type, mat_mul, Instance, InstanceKind, Mat4, IDENTITY};
use xivsim_xivformats::lgb::LgbFile;
use xivsim_xivformats::obsb::ObsbFile;
use xivsim_xivformats::sgb::{disabled_instances, SgbFile};
use xivsim_xvfx::math::{Basis, Vec3, Xform};

use super::actors::{engine_point, mat_xform};
use super::super::arena::{LevelSwitch, VfxKey};
use super::super::shapes::to_world;

/// Shared groups nest at most this deep (XivExport/Program.cs:737).
const MAX_DEPTH: u32 = 8;

/// Temporary decode results for one room. Multiple layers can reference
/// the same layout, and each placement of a group needs its own transform.
/// Drop all parsed files once the compact list of effects is complete.
#[derive(Default)]
pub struct Building {
    layouts: HashMap<String, Result<Arc<LgbFile>, String>>,
    groups: HashMap<String, Result<Arc<SgbFile>, String>>,
    obsets: HashMap<String, Result<Arc<ObsbFile>, String>>,
    waiting: BTreeSet<String>,
}

fn decoded<T, E: std::fmt::Display>(
    files: &mut HashMap<String, Result<Arc<T>, String>>,
    path: &str,
    raw: &mut dyn FnMut(&str) -> Raw,
    parse: impl FnOnce(&[u8]) -> Result<T, E>,
    waiting: &mut BTreeSet<String>,
    errors: &mut Vec<String>,
) -> Option<Arc<T>> {
    if !files.contains_key(path) {
        let value = match raw(path) {
            Raw::Ready(b) => parse(&b).map(Arc::new).map_err(|e| format!("{path}: {e}")),
            Raw::Loading => {
                waiting.insert(path.to_owned());
                return None;
            }
            Raw::Failed => Err(format!("{path}: not readable")),
        };
        files.insert(path.to_owned(), value);
    }
    match &files[path] {
        Ok(v) => Some(v.clone()),
        Err(e) => {
            errors.push(e.clone());
            None
        }
    }
}

/// A raw file as the level walk sees it.
pub enum Raw {
    Ready(std::sync::Arc<Vec<u8>>),
    Loading,
    Failed,
}

/// One `VFX` instance of the level.
#[derive(Clone, Debug)]
pub struct LevelVfx {
    pub path: String,
    pub host: Xform,
    pub key: VfxKey,
    /// `IsAutoPlay` is set
    pub auto_play: bool,
    /// not listed with enable 0 in the layer's `ObSetEnable` (sgb-anim.md section 8: "enable 0" objects start hidden)
    pub enabled: bool,
    /// asset path of the shared group that holds the instance (empty when the layer places it itself)
    pub group: String,
}

impl LevelVfx {
    /// Running before any timeline touched it.
    pub fn default_on(&self) -> bool {
        self.auto_play && self.enabled
    }
}

/// The level effects of one phase once every file is read.
#[derive(Default, Clone)]
pub struct LevelSet {
    /// Direct LGB placements and effects inside weather-controlled groups.
    obsets: HashMap<VfxKey, Arc<ObsbFile>>,
    /// every VFX instance (the index is the effect's stable id for the run keys)
    pub all: Vec<LevelVfx>,
    /// (effect path, engine host) of the ones running by default (`IsAutoPlay` set and not `ObSetEnable` 0)
    pub effects: Vec<(String, Xform)>,
    /// VFX instances without IsAutoPlay (not started)
    pub not_auto: usize,
    pub not_auto_paths: Vec<String>,
    /// those instances with their engine host: the pack's `fx.toml [[level_start]]` may start one (rules.rs)
    pub manual: Vec<(String, Xform, VfxKey)>,
    /// files that failed to load or parse (the rest is still shown)
    pub errors: Vec<String>,
}

impl LevelSet {
    pub fn obset_count(&self) -> usize {
        self.obsets.len()
    }

    pub fn enabled_at(&self, key: &VfxKey, weather: u32, seconds: f32) -> Option<bool> {
        self.obsets.get(key)?.enabled_at(weather, seconds)
    }

    /// A room with no border switch has no interlock with the weather.
    /// Otherwise wait for at least one of its native border faces to be enabled.
    pub fn weather_matches_room(&self, rules: &super::rules::FxRules, phase: &str, state: impl Fn(&VfxKey) -> Option<bool>) -> bool {
        let mut matched = None;
        for (path, _, key) in &self.manual {
            if rules.level_start(path, phase, key.2, Some(true)).is_some_and(|s| s.hides_deathwall) {
                // A partly installed switch family could otherwise show both
                // floor variants at once, or neither. Use the room defaults together.
                let Some(on) = state(key) else { return false };
                matched = Some(matched.unwrap_or(false) || on);
            }
        }
        matched.unwrap_or(true)
    }

    /// The effects that run now: the default of each, overridden by what the timelines switched. `(index in
    /// [`LevelSet::all`], effect)`.
    pub fn live<'a>(&'a self, sw: Option<&'a LevelSwitch>) -> impl Iterator<Item = (usize, &'a LevelVfx)> {
        self.all.iter().enumerate().filter(move |(_, e)| {
            sw.map_or_else(|| e.default_on(), |s| s.enabled(&e.key, e.default_on(), false))
        })
    }
}

/// Game world matrix -> engine host (see the module comment).
pub fn engine_host(m: &Mat4) -> Xform {
    let p = engine_point(to_world(xivsim_sim_core::Vec2::new(f64::from(m[12]), f64::from(m[14])), f64::from(m[13])));
    Xform::new(local_host(m).basis, p)
}

/// A directional panorama is authored in the level axes. Undo the actor's
/// local X reversal, retaining the original origin, yaw and nonuniform scale.
pub fn layout_host(host: Xform) -> Xform {
    let b = host.basis;
    Xform::new(Basis::from_columns(-b.column(0), b.column(1), b.column(2)), host.origin)
}

/// Local scenes, e.g. the creator, are already centred on the origin.
pub(crate) fn local_host(m: &Mat4) -> Xform {
    let x = mat_xform(m);
    let flip = |v: Vec3| Vec3::new(v.x, v.y, -v.z);
    let b = &x.basis;
    // B = Mz R Mx: directions mirrored with the positions, the local X axis flipped so the basis stays proper (the
    // local +Z, an actor's forward, keeps its world direction): exactly root_frame's turn for a pure yaw
    let basis = Basis::from_columns(flip(b.column(0)).scale(-1.0), flip(b.column(1)), flip(b.column(2)));
    Xform::new(basis, flip(x.origin))
}

/// Collects the effects of `layers` (lgb path, layer name). `raw` reads a file (requesting it when needed). `None`
/// while a file is still loading.
pub fn collect(layers: &[(String, String)], raw: &mut dyn FnMut(&str) -> Raw, cache: &mut Building, use_obsets: bool) -> Option<LevelSet> {
    // All the known dependencies are needed for a complete traversal. Wait
    // for the outstanding batch before looking for newly reachable groups.
    cache.waiting.retain(|p| matches!(raw(p), Raw::Loading));
    if !cache.waiting.is_empty() {
        return None;
    }
    let mut out = LevelSet::default();
    for (lgb, name) in layers {
        let Some(file) = decoded(&mut cache.layouts, lgb, raw, LgbFile::parse, &mut cache.waiting, &mut out.errors) else { continue };
        let Some(layer) = file.layer(name) else {
            out.errors.push(format!("{lgb}: no layer {name:?}"));
            continue;
        };
        let first = out.all.len();
        walk(&layer.name, &layer.instances, &disabled_instances(layer), &mut Vec::new(), &IDENTITY, 0, "", raw, &mut out, cache);
        if use_obsets {
            // ObSetReferenced controls visibility. It does not fire an AVFX scheduler
            // or override a timeline stop, even on a change of weather.
            for entry in &layer.ob_set_referenced {
                let mut placements = out.all[first..].iter().filter(|e| match entry.asset_type {
                    asset_type::VFX => e.key.1.is_empty() && e.key.2 == entry.instance_id,
                    asset_type::SHARED_GROUP => e.key.1.first() == Some(&entry.instance_id),
                    _ => false,
                }).peekable();
                if placements.peek().is_none() { continue; }
                let path = entry.ob_set_asset_path.to_ascii_lowercase().replace('\\', "/");
                if !path.ends_with(".obsb") { continue; }
                if let Some(obsb) = decoded(&mut cache.obsets, &path, raw, ObsbFile::parse, &mut cache.waiting, &mut out.errors) {
                    for vfx in placements {
                        out.obsets.insert(vfx.key.clone(), obsb.clone());
                    }
                }
            }
        }
    }
    out.effects = out.all.iter().filter(|e| e.default_on()).map(|e| (e.path.clone(), e.host)).collect();
    cache.waiting.is_empty().then_some(out)
}

#[allow(clippy::too_many_arguments)]
fn walk(layer: &str, instances: &[Instance], disabled: &BTreeSet<u32>, path: &mut Vec<u32>, parent: &Mat4, depth: u32, group: &str, raw: &mut dyn FnMut(&str) -> Raw, out: &mut LevelSet, cache: &mut Building) {
    for inst in instances {
        let m = mat_mul(parent, &inst.transform.matrix());
        match &inst.kind {
            InstanceKind::Vfx(v) if !v.asset_path.is_empty() => {
                let p = v.asset_path.to_ascii_lowercase().replace('\\', "/");
                let host = engine_host(&m);
                let e = LevelVfx { path: p.clone(), host, key: (layer.to_string(), path.clone(), inst.instance_id), auto_play: v.is_auto_play != 0, enabled: !disabled.contains(&inst.instance_id), group: group.to_string() };
                let key = e.key.clone();
                out.all.push(e);
                if v.is_auto_play == 0 {
                    out.not_auto += 1;
                    out.not_auto_paths.push(v.asset_path.clone());
                    out.manual.push((p, host, key));
                }
            }
            InstanceKind::SharedGroup(s) if depth < MAX_DEPTH && !s.asset_path.is_empty() => {
                let Some(sg) = decoded(&mut cache.groups, &s.asset_path, raw, SgbFile::parse, &mut cache.waiting, &mut out.errors) else { continue };
                path.push(inst.instance_id);
                for l in sg.layers() {
                    walk(layer, &l.instances, &disabled_instances(l), path, &m, depth + 1, &s.asset_path, raw, out, cache);
                }
                path.pop();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_sim_core::geom::CENTER;
    use xivsim_xivformats::layer::Transform;

    #[test]
    fn a_weather_change_before_the_room_does_not_drop_the_entire_border() {
        let rules = super::super::rules::FxRules::parse(
            "level_obsets = true\n[[level_start]]\navfx = 'rim.avfx'\nphases = ['a']\nhides_deathwall = true",
        ).unwrap();
        let mut set = LevelSet::default();
        for id in [1, 2] {
            set.manual.push(("rim.avfx".into(), Xform::IDENTITY, ("wall".into(), Vec::new(), id)));
        }
        assert!(!set.weather_matches_room(&rules, "a", |_| None));
        assert!(!set.weather_matches_room(&rules, "a", |key| (key.2 == 1).then_some(true)));
        assert!(!set.weather_matches_room(&rules, "a", |_| Some(false)));
        assert!(set.weather_matches_room(&rules, "a", |key| Some(key.2 == 2)));
        assert!(set.weather_matches_room(&rules, "b", |_| Some(false)));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn installed_dsr_border_uses_the_layouts_own_weather_tracks() {
        use std::path::Path;
        let Some(dir) = std::env::var_os("XIVSIM_GAME_DIR") else { return };
        let game = xivsim_extract::Game::open_plain(Some(Path::new(&dir))).unwrap();
        let rules = super::super::rules::FxRules::parse(include_str!("../../../../../packs/dsr/fx.toml")).unwrap();
        let layers = [("bg/ffxiv/roc_r1/fld/r1fz/level/vfx.lgb".to_string(), "VFX_001".to_string())];
        let mut read = |p: &str| Raw::Ready(Arc::new(game.sqpack.read(p).unwrap()));
        let set = collect(&layers, &mut read, &mut Building::default(), rules.level_obsets).unwrap();
        assert!(set.errors.is_empty(), "{:?}", set.errors);
        let placement = |id| set.manual.iter().position(|(_, _, key)| key.2 == id).unwrap();
        assert!(placement(9_068_444) < placement(9_090_397));
        assert!(placement(9_068_444) < placement(9_090_398));
        for (room, id, only) in [("p2", 9_064_490, 44), ("p6", 9_234_887, 170)] {
            let (path, _, key) = &set.manual[placement(id)];
            for weather in [2, 3, 44, 45, 46, 47, 66, 170] {
                let state = set.enabled_at(key, weather, 57_600.);
                let active = rules.level_start(path, room, id, state).is_some();
                assert_eq!(active, weather == only, "placement {id} in weather {weather}");
            }
            assert!(rules.level_start(path, room, id, None).is_none());
        }
        let border = |room, weather| {
            let state = |key: &VfxKey| set.enabled_at(key, weather, 57_600.);
            assert!(set.weather_matches_room(&rules, room, state), "{room}, weather {weather}");
            set.manual.iter().filter_map(|(path, _, key)| {
                let rule = rules.level_start(path, room, key.2, state(key))?;
                if !rule.hides_deathwall { return None; }
                assert_eq!(state(key), Some(true), "missing OBSB on {path}");
                Some(key.2)
            }).collect::<BTreeSet<_>>()
        };
        for (room, weather) in [("p1", 2), ("p3", 66), ("p4", 3), ("p6", 3), ("p6", 170)] {
            assert_eq!(border(room, weather), BTreeSet::from([9_158_766, 9_158_767, 9_068_445]));
        }
        for (room, weather, base) in [("p2", 45, 9_158_422), ("p2", 44, 9_068_444), ("p5", 46, 9_068_444), ("p6", 47, 9_068_444), ("p7", 47, 9_068_444)] {
            let mut ids = BTreeSet::from([9_090_397, 9_090_398, base]);
            ids.extend([9_161_227, 9_161_228, 9_161_230, 9_161_231, 9_161_232, 9_161_233, 9_161_236, 9_161_237]);
            assert_eq!(border(room, weather), ids);
        }
    }

    #[test]
    fn shared_files_are_decoded_once_and_unready_files_are_retried() {
        let mut files = HashMap::new();
        let mut waiting = BTreeSet::new();
        let mut errors = Vec::new();
        let mut attempts = 0;
        let mut read = |_: &str| {
            attempts += 1;
            if attempts == 1 { Raw::Loading } else { Raw::Ready(Arc::new(vec![42])) }
        };
        let parse = |b: &[u8]| Ok::<_, String>(b[0]);
        assert!(decoded(&mut files, "room", &mut read, parse, &mut waiting, &mut errors).is_none());
        assert!(waiting.remove("room"));
        let a = decoded(&mut files, "room", &mut read, parse, &mut waiting, &mut errors).unwrap();
        let b = decoded(&mut files, "room", &mut read, parse, &mut waiting, &mut errors).unwrap();
        assert_eq!((*a, attempts), (42, 2));
        assert!(Arc::ptr_eq(&a, &b));
        assert!(errors.is_empty());
    }

    #[test]
    fn finishing_a_room_keeps_earlier_errors_and_stops_waiting_for_missing_files() {
        let mut cache = Building::default();
        let layers = [("a".to_owned(), "first".to_owned()), ("b".to_owned(), "second".to_owned())];
        let first = collect(&layers, &mut |p| if p == "a" { Raw::Failed } else { Raw::Loading }, &mut cache, true);
        assert!(first.is_none());
        assert!(collect(&layers, &mut |_| Raw::Loading, &mut cache, true).is_none());
        let next = collect(&layers, &mut |p| {
            assert_eq!(p, "b");
            Raw::Failed
        }, &mut cache, true).unwrap();
        assert!(cache.waiting.is_empty());
        assert_eq!(next.errors, ["a: not readable", "b: not readable"]);
    }

    #[test]
    fn switch_overrides_the_default_of_an_effect() {
        let v = |auto, enabled, id| LevelVfx { path: "a.avfx".into(), host: Xform::default(), key: ("l".into(), vec![1], id), auto_play: auto, enabled, group: String::new() };
        let set = LevelSet { all: vec![v(true, true, 1), v(true, false, 2), v(false, true, 3)], ..Default::default() };
        let ids = |sw: Option<&LevelSwitch>| set.live(sw).map(|(k, _)| k).collect::<Vec<_>>();
        assert_eq!(ids(None), vec![0]);
        let mut sw = LevelSwitch::default();
        sw.on.insert(("l".into(), vec![1], 2), true); // C058 starts the one that began hidden
        sw.on.insert(("l".into(), vec![1], 1), false); // C059 stops the running one
        assert_eq!(ids(Some(&sw)), vec![1]);
        let key = &set.all[1].key;
        sw.off_platform.insert(key.clone());
        assert!(ids(Some(&sw)).is_empty());
        // A border remains even when its mesh extends past the platform.
        // A real stop from a group timeline still takes priority.
        assert!(sw.enabled(key, true, true));
        sw.on.insert(key.clone(), false);
        assert!(!sw.enabled(key, true, true));
        sw.on.remove(key);
        assert!(sw.enabled(key, true, true));
        assert!(!sw.enabled(key, true, false));
    }

    #[test]
    fn game_matrix_to_engine_host() {
        // an instance 10 y south of the centre (game +z), turned 90 degrees about +Y in the game's frame
        let t = Transform { translation: [CENTER.x as f32, 2.0, CENTER.z as f32 + 10.0], rotation: [0.0, std::f32::consts::FRAC_PI_2, 0.0], scale: [1.0, 1.0, 1.0] };
        let h = engine_host(&t.matrix());
        // position: engine z = -(game z - centre z)
        assert!((h.origin.x).abs() < 1e-4 && (h.origin.y - 2.0).abs() < 1e-4 && (h.origin.z + 10.0).abs() < 1e-4);
        // a proper rotation (no mirror left in the basis)
        assert!((h.basis.determinant() - 1.0).abs() < 1e-4);
        // the game's local +Z (turned to game +X) stays +X: x is not mirrored
        let f = h.basis.xform(Vec3::new(0.0, 0.0, 1.0));
        assert!((f.x - 1.0).abs() < 1e-4, "{f:?}");
    }
}
