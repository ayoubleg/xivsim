//! The pack's game index (`game/index.toml` of each layer, written by `tools/collect`, docs/tech/collect.md): what the
//! effect layer needs from it, read generically (no fight-specific key). Every path is relative to `game/`.

use std::collections::BTreeMap;

use toml::Value;

/// One action (`[action."<id>"]`): Action sheet values and the timelines' files.
#[derive(Clone, Debug, Default)]
pub struct ActionEntry {
    pub cast_type: i64,
    pub range: f64,
    pub width: f64,
    pub caster_model: Option<String>,
    /// Omen (`Action.Omen.Path`) and the inputs of CalculateOmenSize (unit time/14090d530).
    pub omen: Option<String>,
    pub omen_type: i64,
    pub omen_flag0: bool,
    pub omen_flag1: bool,
    pub omen_k: i64,
    pub target_area: bool,
    /// Cast effects (`Action.VFX`, `AnimationStart.VFX`, C012 of the start timeline).
    pub cast: Vec<String>,
    /// Hit effects of the end / hit timelines (paths only; placement comes from the TMB records).
    pub hit: Vec<String>,
    pub tmb_start: Option<String>,
    pub tmb_end: Option<String>,
    pub tmb_hit: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct StatusEntry {
    /// `Status.HitEffect` (one shot on the target when the status lands).
    pub hit: Option<String>,
    /// `Status.VFX` loops (for as long as the status is on).
    pub loops: Vec<String>,
    /// Statuses whose param names their loop (`ParamEffect` 28: the param is a `StatusLoopVFX` row; `tools/collect`
    /// writes `[status."<id>".loop_by_param."<param>"]`): param -> loops, played instead of nothing while the status
    /// carries that param.
    pub loops_by_param: BTreeMap<u32, Vec<String>>,
}

/// An actor (`[npc."<oid>"]`): its model files, scale, and the effects of its model / event object.
#[derive(Clone, Debug, Default)]
pub struct NpcEntry {
    /// `BNpcBase.Scale` (the draw scale of the model, binder bTSc).
    pub scale: f64,
    pub skeleton: Option<String>,
    pub eid: Option<String>,
    /// Effects of the model (imc VFX id -> `vm<NNNN>.avfx`) and of an event object's SGB (`vfx`), with the SGB
    /// instance scale of each (`vfx_scale`, missing = 1).
    pub effects: Vec<(String, f64)>,
    /// Effects named by the timeline (`.pap` TMLB section) of each resident clip, by clip name: they play, bound to the
    /// actor, for as long as that clip plays (`tools/collect`, ids.toml `clip_vfx`; docs/tech/pap-clip-vfx.md).
    pub clip_vfx: BTreeMap<String, Vec<String>>,
}

/// A player race (`[race."cXXXX"]` of packs/common/game/index.toml).
#[derive(Clone, Debug, Default)]
pub struct RaceEntry {
    pub skeleton: Option<String>,
    pub eid: Option<String>,
}

/// A territory (`[territory."<id>"]`): the layout layers of each phase, as `(lgb path, layer name)` (the same reading
/// as the arena, `game/arena/mod.rs` `plan_of`).
#[derive(Clone, Debug, Default)]
pub struct TerritoryEntry {
    pub phases: BTreeMap<String, Vec<(String, String)>>,
    /// layers of `[territory.<id>.layer.*]` with no `phase` key: present in every phase (the level's own effects
    /// such as the arena border's shared group are there)
    pub common: Vec<(String, String)>,
    /// the environment file of the territory (the `.envb` of `lvb_refs`): tone map and colour filter per weather id
    pub envb: Option<String>,
    /// sky volume texture (`sky_NNN.tex`) of each weather id (`[territory.<id>.weather.sky]`): the id of the sky of a weather is
    /// not in the ENVB file (fog-sky.md section 4), the pack index names it
    pub sky: BTreeMap<u32, String>,
    /// hour of the day (0..24) the sky volume of a weather is read at (`[territory.<id>.weather.sky_hour]`, weather id -> hour):
    /// a choice written in the pack. Absent for a weather = the hour of the ENVB key
    pub sky_hour: BTreeMap<u32, f32>,
    /// weather ids on which the level's distance fog pass (`Fog_GU`, docs/tech/decor-re/screen-fog.md) is drawn
    /// (`[territory.<id>.weather.screen_fog]`, weather id -> true): a choice written in the pack, absent = no pass
    pub screen_fog: std::collections::BTreeSet<u32>,
}

#[derive(Clone, Debug, Default)]
pub struct FxIndex {
    pub territories: BTreeMap<String, TerritoryEntry>,
    /// FieldMarker sheet row -> its field effect (`[marker."<row>"] avfx`); rows 1..8 = A B C D 1 2 3 4
    pub markers: BTreeMap<u32, String>,
    pub actions: BTreeMap<u32, ActionEntry>,
    pub statuses: BTreeMap<u32, StatusEntry>,
    pub tethers: BTreeMap<u32, String>,
    pub lockons: BTreeMap<u32, String>,
    pub npcs: BTreeMap<u32, NpcEntry>,
    pub races: BTreeMap<String, RaceEntry>,
    /// player export folder (party.toml `player`) -> race id
    pub player_race: BTreeMap<String, String>,
    /// Every effect file the index names (`[[effect]]` and the tables above), for the preload.
    pub effects: Vec<String>,
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(|x| x.as_str()).map(str::to_string)
}

fn f(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(|x| x.as_float().or_else(|| x.as_integer().map(|i| i as f64)))
}

fn i(v: &Value, k: &str) -> Option<i64> {
    v.get(k).and_then(|x| x.as_integer())
}

fn b(v: &Value, k: &str) -> bool {
    v.get(k).and_then(|x| x.as_bool()).unwrap_or(false)
}

fn list(v: &Value, k: &str) -> Vec<String> {
    match v.get(k) {
        Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        Some(Value::String(x)) => vec![x.clone()],
        _ => Vec::new(),
    }
}

fn floats(v: &Value, k: &str) -> Vec<f64> {
    match v.get(k) {
        Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_float().or_else(|| x.as_integer().map(|i| i as f64))).collect(),
        _ => Vec::new(),
    }
}

fn table_by_id<'a>(root: &'a Value, name: &str) -> impl Iterator<Item = (u32, &'a Value)> {
    root.get(name)
        .and_then(|t| t.as_table())
        .into_iter()
        .flat_map(|t| t.iter())
        .filter_map(|(k, v)| k.parse::<u32>().ok().map(|id| (id, v)))
}

impl FxIndex {
    /// Merges one layer's `game/index.toml` (base first, then the fight: a later layer replaces an entry by id).
    pub fn add_layer(&mut self, text: &str) -> Result<(), String> {
        let root: Value = toml::from_str(text).map_err(|e| e.to_string())?;
        for (id, v) in table_by_id(&root, "action") {
            let e = ActionEntry {
                cast_type: i(v, "cast_type").unwrap_or(0),
                range: f(v, "range").unwrap_or(0.0),
                width: f(v, "width").unwrap_or(0.0),
                caster_model: s(v, "caster_model"),
                omen: s(v, "omen"),
                omen_type: i(v, "omen_type").unwrap_or(0),
                omen_flag0: b(v, "omen_flag0"),
                omen_flag1: b(v, "omen_flag1"),
                omen_k: i(v, "omen_k").unwrap_or(0),
                target_area: b(v, "target_area"),
                cast: list(v, "cast"),
                hit: list(v, "hit"),
                tmb_start: s(v, "tmb_start"),
                tmb_end: s(v, "tmb_end"),
                tmb_hit: s(v, "tmb_hit"),
            };
            self.effects.extend(e.cast.iter().cloned());
            self.effects.extend(e.hit.iter().cloned());
            self.effects.extend(e.omen.iter().cloned());
            self.actions.insert(id, e);
        }
        for (id, v) in table_by_id(&root, "status") {
            let loops_by_param: BTreeMap<u32, Vec<String>> =
                table_by_id(v, "loop_by_param").map(|(p, t)| (p, list(t, "loop"))).collect();
            let e = StatusEntry { hit: s(v, "hit"), loops: list(v, "loop"), loops_by_param };
            self.effects.extend(e.hit.iter().cloned());
            self.effects.extend(e.loops.iter().cloned());
            self.effects.extend(e.loops_by_param.values().flatten().cloned());
            self.statuses.insert(id, e);
        }
        for (id, v) in table_by_id(&root, "tether") {
            if let Some(p) = s(v, "avfx") {
                self.effects.push(p.clone());
                self.tethers.insert(id, p);
            }
        }
        for (id, v) in table_by_id(&root, "lockon") {
            if let Some(p) = s(v, "avfx") {
                self.effects.push(p.clone());
                self.lockons.insert(id, p);
            }
        }
        for (id, v) in table_by_id(&root, "marker") {
            if let Some(p) = s(v, "avfx") {
                self.effects.push(p.clone());
                self.markers.insert(id, p);
            }
        }
        for (id, v) in table_by_id(&root, "npc") {
            let mut effects: Vec<(String, f64)> = list(v, "model_vfx").into_iter().map(|p| (p, 1.0)).collect();
            let scales = floats(v, "vfx_scale");
            for (k, p) in list(v, "vfx").into_iter().enumerate() {
                effects.push((p, scales.get(k).copied().unwrap_or(1.0)));
            }
            self.effects.extend(effects.iter().map(|(p, _)| p.clone()));
            // `[npc."<oid>".clip_vfx."<clip>"] loop = [..]`: effects of the pap timeline of a resident clip
            let clip_vfx: BTreeMap<String, Vec<String>> = v
                .get("clip_vfx")
                .and_then(|t| t.as_table())
                .into_iter()
                .flatten()
                .map(|(clip, t)| (clip.clone(), list(t, "loop")))
                .collect();
            self.effects.extend(clip_vfx.values().flatten().cloned());
            self.npcs.insert(
                id,
                NpcEntry {
                    scale: f(v, "scale").unwrap_or(1.0),
                    skeleton: s(v, "skeleton"),
                    eid: s(v, "eid"),
                    effects,
                    clip_vfx,
                },
            );
        }
        if let Some(t) = root.get("race").and_then(|t| t.as_table()) {
            for (k, v) in t {
                let skeleton = list(v, "skeletons").into_iter().next();
                self.races.insert(k.clone(), RaceEntry { skeleton, eid: s(v, "eid") });
            }
        }
        if let Some(t) = root.get("player").and_then(|t| t.as_table()) {
            for (k, v) in t {
                if let Some(r) = s(v, "race") {
                    self.player_race.insert(k.clone(), r);
                }
            }
        }
        if let Some(t) = root.get("territory").and_then(|t| t.as_table()) {
            for (tid, tv) in t {
                let lgbs = list(tv, "lgb");
                let layer_tables = tv.get("layer").and_then(|v| v.as_table());
                let mut entry = TerritoryEntry { envb: list(tv, "lvb_refs").into_iter().find(|p| p.ends_with(".envb")), ..Default::default() };
                let sky = tv.get("weather").and_then(|w| w.get("sky")).and_then(|s| s.as_table());
                for (id, path) in sky.into_iter().flatten() {
                    if let (Ok(id), Some(path)) = (id.parse::<u32>(), path.as_str()) {
                        entry.sky.insert(id, path.to_string());
                    }
                }
                let hours = tv.get("weather").and_then(|w| w.get("sky_hour")).and_then(|s| s.as_table());
                for (id, h) in hours.into_iter().flatten() {
                    let h = h.as_float().or_else(|| h.as_integer().map(|i| i as f64));
                    if let (Ok(id), Some(h)) = (id.parse::<u32>(), h) {
                        entry.sky_hour.insert(id, h as f32);
                    }
                }
                let screen = tv.get("weather").and_then(|w| w.get("screen_fog")).and_then(|s| s.as_table());
                for (id, on) in screen.into_iter().flatten() {
                    if let (Ok(id), Some(true)) = (id.parse::<u32>(), on.as_bool()) {
                        entry.screen_fog.insert(id);
                    }
                }
                for (pid, pv) in tv.get("phase").and_then(|v| v.as_table()).into_iter().flatten() {
                    let mut layers = Vec::new();
                    for k in list(pv, "layers") {
                        let Some((file, name)) = k.split_once(':') else { continue };
                        let lgb = layer_tables
                            .and_then(|l| l.get(&k))
                            .and_then(|l| s(l, "lgb"))
                            .or_else(|| lgbs.iter().find(|p| p.rsplit('/').next() == Some(file)).cloned());
                        if let Some(lgb) = lgb {
                            layers.push((lgb, name.to_string()));
                        }
                    }
                    entry.phases.insert(pid.clone(), layers);
                }
                for (k, lv) in layer_tables.into_iter().flatten() {
                    if lv.get("phase").is_some() {
                        continue;
                    }
                    let Some((file, name)) = k.split_once(':') else { continue };
                    let lgb = s(lv, "lgb").or_else(|| lgbs.iter().find(|p| p.rsplit('/').next() == Some(file)).cloned());
                    if let Some(lgb) = lgb {
                        entry.common.push((lgb, name.to_string()));
                    }
                }
                self.territories.insert(tid.clone(), entry);
            }
        }
        if let Some(Value::Array(a)) = root.get("effect") {
            for e in a {
                if let Some(p) = s(e, "avfx") {
                    self.effects.push(p);
                }
            }
        }
        self.effects.sort();
        self.effects.dedup();
        Ok(())
    }

    pub fn npc_effect_count(&self) -> usize {
        self.npcs.values().map(|n| n.effects.len()).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_tables() {
        let mut ix = FxIndex::default();
        ix.add_layer(
            r#"
format = 1
[[effect]]
id = "omen/x"
avfx = "vfx/omen/eff/x.avfx"
[action."18466"]
cast_type = 13
range = 40
width = 0
omen = "vfx/omen/eff/x.avfx"
omen_flag0 = true
hit = ["vfx/common/eff/a.avfx"]
tmb_end = "chara/action/x.tmb"
[status."1796"]
hit = "vfx/common/eff/h.avfx"
loop = ["vfx/common/eff/l.avfx"]
[status."2056".loop_by_param."134"]
loop = ["vfx/common/eff/cage.avfx"]
[tether."3"]
avfx = "vfx/channeling/eff/c.avfx"
[lockon."62"]
avfx = "vfx/lockon/eff/k.avfx"
[npc."2007519"]
vfx = ["a.avfx", "b.avfx"]
vfx_scale = [1.0, 0.5]
[npc."11347".clip_vfx."cbbm_sp_a_2lp"]
loop = ["vfx/monster/m0354/eff/lp.avfx"]
[race."c0101"]
skeletons = ["s.sklb"]
eid = "e.eid"
[player."mt"]
race = "c0101"
[territory."887"]
lgb = ["bg/x/level/bg.lgb", "bg/x/level/vfx.lgb"]
[territory."887".phase.p1]
layers = ["bg.lgb:boss1", "vfx.lgb:VFX_002"]
[territory."887".layer."bg.lgb:boss1"]
lgb = "bg/y/level/bg.lgb"
[territory."887".weather.sky]
"1" = "bgcommon/nature/sky/texture/sky_001.tex"
"2" = "bgcommon/nature/sky/texture/sky_002.tex"
[territory."887".weather.sky_hour]
"1" = 18
[territory."887".weather.screen_fog]
"2" = true
"1" = false
"#,
        )
        .unwrap();
        // the distance fog pass: only the weathers set to true
        assert_eq!(ix.territories["887"].screen_fog.iter().collect::<Vec<_>>(), vec![&2]);
        // sky hour: present for weather 1 only (the others keep the hour of the ENVB key)
        assert_eq!(ix.territories["887"].sky_hour.get(&1), Some(&18.0));
        assert_eq!(ix.territories["887"].sky_hour.get(&2), None);
        assert_eq!(ix.territories["887"].sky.len(), 2);
        assert_eq!(
            ix.territories["887"].phases["p1"],
            vec![("bg/y/level/bg.lgb".to_string(), "boss1".to_string()), ("bg/x/level/vfx.lgb".to_string(), "VFX_002".to_string())]
        );
        let a = &ix.actions[&18466];
        assert_eq!((a.cast_type, a.range, a.omen_flag0), (13, 40.0, true));
        assert_eq!(ix.statuses[&1796].loops, vec!["vfx/common/eff/l.avfx".to_string()]);
        assert_eq!(ix.statuses[&2056].loops_by_param[&134], vec!["vfx/common/eff/cage.avfx".to_string()]);
        assert!(ix.effects.contains(&"vfx/common/eff/cage.avfx".to_string()));
        assert_eq!(ix.tethers[&3], "vfx/channeling/eff/c.avfx");
        assert_eq!(ix.npcs[&2007519].effects, vec![("a.avfx".into(), 1.0), ("b.avfx".into(), 0.5)]);
        assert_eq!(ix.npcs[&11347].clip_vfx["cbbm_sp_a_2lp"], vec!["vfx/monster/m0354/eff/lp.avfx".to_string()]);
        assert!(ix.effects.contains(&"vfx/monster/m0354/eff/lp.avfx".to_string()));
        assert_eq!(ix.races["c0101"].eid.as_deref(), Some("e.eid"));
        assert_eq!(ix.player_race["mt"], "c0101");
        assert!(ix.effects.contains(&"vfx/omen/eff/x.avfx".to_string()));
    }
}
