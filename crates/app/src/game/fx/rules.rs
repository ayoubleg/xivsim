//! `fx.toml` of the pack (optional): effect display rules the client's game files cannot give, each with its source in
//! the pack file. Read generically: no fight-specific key here (docs/tech/vfx-in-fight.md section 5).
//!
//! ```toml
//! # Decorative sky planes in an event object's SGB. Only visible from below in the full room.
//! overhead_vfx = ["bg/.../sky.avfx"]
//! # Distance in yalms for bright beams that can pass through the eye in free camera.
//! camera_fade_vfx = { "chara/.../beam.avfx" = 1.5 }
//! level_obsets = true       # apply LGB object-set visibility by weather and game time
//!
//! # End timelines whose root Target Point uses the selected ground position.
//! target_point_on_ground = [204]
//!
//! # A placed VFX without IsAutoPlay. Omit trigger to run its own scheduler.
//! # Otherwise fire the given trigger record (FireTrigger(n + 1)).
//! [[level_start]]
//! avfx = "bg/.../b1724yuka1_u.avfx"
//! # phases = ["p1"]          # optional decor phases
//! # obset_phases = ["p2"]    # additional rooms only while their native switch is on
//! # layout_axes = true       # keep local X of authored scenery (actor hosts reverse it)
//! # instances = [1234]      # optional LGB/SGB instance IDs, not array positions
//! trigger = 3
//! hides_deathwall = true   # this effect IS the arena border: the placeholder death wall is hidden while it plays
//!
//! # event objects the game spawns together with an NPC (the sim does not model them): their effects (game/index.toml
//! # [npc."<eobj>"] vfx / vfx_scale) play at the NPC's feet for as long as it exists. Key = NPC OID (decimal).
//! [companions]
//! "11337" = [2005400]
//!
//! # One-shot actor-root effects from the cbbm_ded timeline of this NPC's PAP.
//! [death_clip_pap]
//! "11337" = "chara/.../resident/monster.pap"
//!
//! # Last seconds of a cast during which its omen can play. The game receives
//! # a delay at cast start. The action table alone does not give that time.
//! [omen_window]
//! "25556" = 3.0
//!
//! # Replace an action's cast or hit AVFX while keeping its timeline and attachment.
//! [action_vfx]
//! "vfx/.../cast.avfx" = "vfx/.../alternate.avfx"
//!
//! # Let the target point of a particular hit keep tracking the player beyond its binder cutoff.
//! [[follow_target]]
//! phase = "p1"
//! action = 42
//! avfx = "vfx/.../explosion.avfx"
//!
//! # model effect (IMC `vm####.avfx`) of an NPC that is NOT its body: not played at creation (R20: the bosses show no
//! # cast / shield / glow at rest, docs/tech/model-vfx-trigger.md section 5), played only from `after` seconds for
//! # `for` seconds after the start of a cast of `action`. An entry without `action` is "never played".
//! # An NPC with no entry keeps the looped model effect (its body, e.g. Liquid Rage).
//! [[model_vfx]]
//! npc = 11342
//! action = 18483
//! after = 5.04
//! for = 4.83
//! ```

use std::collections::BTreeMap;

use toml::Value;

/// One `[[model_vfx]]` entry (see the module doc).
#[derive(Clone, Debug)]
pub struct ModelVfx {
    pub npc: u32,
    pub action: Option<u32>,
    pub after: f64,
    pub for_s: f64,
}

#[derive(Clone, Debug)]
pub struct LevelStart {
    pub avfx: String,
    pub trigger: Option<i64>,
    phases: Vec<String>,
    obset_phases: Vec<String>,
    instances: Vec<u32>,
    pub hides_deathwall: bool,
    pub layout_axes: bool,
}

#[derive(Clone, Debug, Default)]
pub struct FxRules {
    /// This pack emits every landed action. A finished cast is not an implicit hit,
    /// and an empty ActionEffect target list really means that nobody was hit.
    pub action_effects_only: bool,
    /// These NPCs have one facing per emitter, even for co-located simultaneous cones.
    pub oriented_helpers: Vec<u32>,
    pub level_obsets: bool,
    pub level_start: Vec<LevelStart>,
    pub omen_window: BTreeMap<u32, f64>,
    /// End timelines whose root Target Point binds to the ground selected by
    /// the caster. The caster and camera layers retain their original host.
    pub target_point_on_ground: Vec<u32>,
    action_vfx: BTreeMap<String, String>,
    /// Opt-in visual tracking for a phase, action and AVFX. Never moves damage or ground indicators.
    follow_target: Vec<(String, u32, String)>,
    /// `[[level_phases]] avfx = "..." phases = ["p1"]`: a level effect of a layer with no phase in the index that the
    /// pack restricts to some phases (the game turns it off by a server order the files do not carry)
    pub level_phases: BTreeMap<String, Vec<String>>,
    pub companions: BTreeMap<u32, Vec<u32>>,
    pub death_clip_pap: BTreeMap<u32, String>,
    overhead_vfx: Vec<String>,
    pub camera_fade_vfx: BTreeMap<String, f32>,
    /// `[companion_phases] "<OID>" = ["p1"]`: the phases whose NPC of that OID has its companions (no entry: every phase).
    /// R25: the clear's replay creates the Liquid Rage's VoidzoneLiquidRage 2005400 in P1 only (op 568, 3 objects at 50.26 s,
    /// none in P2 125-292 s), while P2 reuses the OID for its own Liquid Rage.
    pub companion_phases: BTreeMap<u32, Vec<String>>,
    pub model_vfx: Vec<ModelVfx>,
}

impl FxRules {
    pub fn parse(text: &str) -> Result<FxRules, String> {
        let root: Value = toml::from_str(text).map_err(|e| e.to_string())?;
        let mut r = FxRules::default();
        if let Some(value) = root.get("level_obsets") {
            r.level_obsets = value.as_bool().ok_or("level_obsets: expected a boolean")?;
        }
        if let Some(only) = root.get("action_effects_only") {
            r.action_effects_only = only.as_bool().ok_or("action_effects_only: expected a boolean")?;
        }
        if let Some(ids) = root.get("oriented_helpers") {
            for id in ids.as_array().ok_or("oriented_helpers: expected an array")? {
                r.oriented_helpers.push(id.as_integer().and_then(|i| u32::try_from(i).ok()).filter(|i| *i != 0)
                    .ok_or("oriented_helpers: expected a positive NPC id")?);
            }
        }
        if let Some(actions) = root.get("target_point_on_ground") {
            for value in actions.as_array().ok_or("target_point_on_ground: expected an array")? {
                r.target_point_on_ground.push(value.as_integer().and_then(|id| u32::try_from(id).ok())
                    .filter(|id| *id != 0).ok_or("target_point_on_ground: expected a positive action id")?);
            }
        }
        if let Some(paths) = root.get("overhead_vfx") {
            for path in paths.as_array().ok_or("overhead_vfx: expected an array")? {
                let p = path.as_str().filter(|s| !s.is_empty()).ok_or("overhead_vfx: expected a file name")?;
                r.overhead_vfx.push(p.to_ascii_lowercase().replace('\\', "/"));
            }
        }
        if let Some(fades) = root.get("camera_fade_vfx") {
            for (file, value) in fades.as_table().ok_or("camera_fade_vfx: expected a table")? {
                let path = super::norm(file);
                if !path.ends_with(".avfx") {
                    return Err(format!("camera_fade_vfx.{file}: expected an AVFX path"));
                }
                let distance = value.as_float().or_else(|| value.as_integer().map(|n| n as f64))
                    .map(|n| n as f32).filter(|n| n.is_finite() && *n > 0.0)
                    .ok_or_else(|| format!("camera_fade_vfx.{file}: expected a positive distance"))?;
                r.camera_fade_vfx.insert(path, distance);
            }
        }
        if let Some(replacements) = root.get("action_vfx") {
            for (from, to) in replacements.as_table().ok_or("action_vfx: expected a table")? {
                let from = super::norm(from);
                let to = to.as_str().map(super::norm).filter(|path| path.ends_with(".avfx"))
                    .ok_or_else(|| format!("action_vfx.{from}: expected an AVFX path"))?;
                if !from.ends_with(".avfx") {
                    return Err(format!("action_vfx.{from}: expected an AVFX path as key"));
                }
                r.action_vfx.insert(from, to);
            }
        }
        if let Some(paps) = root.get("death_clip_pap") {
            for (id, value) in paps.as_table().ok_or("death_clip_pap: expected a table")? {
                let id = id.parse::<u32>().ok().filter(|id| *id != 0)
                    .ok_or("death_clip_pap: expected a positive NPC id")?;
                let path = value.as_str().map(super::norm).filter(|path| path.ends_with(".pap"))
                    .ok_or("death_clip_pap: expected a PAP path")?;
                r.death_clip_pap.insert(id, path);
            }
        }
        if let Some(entries) = root.get("follow_target") {
            for entry in entries.as_array().ok_or("follow_target: expected an array of tables")? {
                let phase = entry.get("phase").and_then(Value::as_str).filter(|s| !s.is_empty())
                    .ok_or("follow_target: missing phase")?;
                let action = entry.get("action").and_then(Value::as_integer).and_then(|n| u32::try_from(n).ok()).filter(|n| *n != 0)
                    .ok_or("follow_target: expected a positive action id")?;
                let path = entry.get("avfx").and_then(Value::as_str).filter(|s| !s.is_empty())
                    .ok_or("follow_target: missing effect path")?;
                r.follow_target.push((phase.to_owned(), action, path.to_ascii_lowercase().replace('\\', "/")));
            }
        }
        if let Some(window) = root.get("omen_window") {
            for (id, value) in window.as_table().ok_or("omen_window: expected a table")? {
                let aid = id.parse::<u32>().map_err(|_| format!("omen_window.{id}: expected an action id"))?;
                let secs = value.as_float().or_else(|| value.as_integer().map(|n| n as f64))
                    .filter(|s| s.is_finite() && *s > 0.0).ok_or_else(|| format!("omen_window.{id}: expected positive seconds"))?;
                r.omen_window.insert(aid, secs);
            }
        }
        for (k, l) in root.get("level_start").and_then(|v| v.as_array()).into_iter().flatten().enumerate() {
            let avfx = l.get("avfx").and_then(|v| v.as_str()).ok_or_else(|| format!("level_start[{k}]: no avfx"))?;
            let trigger = l.get("trigger").map(|v| v.as_integer().filter(|n| *n >= 0)
                .ok_or_else(|| format!("level_start[{k}]: expected nonnegative trigger"))).transpose()?;
            let array = |name: &str| l.get(name).map(|v| v.as_array().filter(|a| !a.is_empty())
                .ok_or_else(|| format!("level_start[{k}]: expected nonempty {name} list"))).transpose();
            let rooms = |name| array(name)?.into_iter().flatten().map(|v| {
                v.as_str().filter(|s| !s.is_empty()).map(str::to_owned).ok_or_else(|| format!("level_start[{k}]: invalid phase"))
            }).collect::<Result<Vec<_>, _>>();
            let phases = rooms("phases")?;
            let obset_phases = rooms("obset_phases")?;
            if !obset_phases.is_empty() && !r.level_obsets {
                return Err(format!("level_start[{k}]: obset_phases requires level_obsets"));
            }
            let instances = array("instances")?.into_iter().flatten().map(|v| {
                v.as_integer().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| format!("level_start[{k}]: invalid instance id"))
            }).collect::<Result<Vec<_>, _>>()?;
            let hides_deathwall = l.get("hides_deathwall").and_then(|v| v.as_bool()).unwrap_or(false);
            let layout_axes = l.get("layout_axes").map(|v| v.as_bool().ok_or_else(|| format!("level_start[{k}]: expected boolean layout_axes")))
                .transpose()?.unwrap_or(false);
            r.level_start.push(LevelStart { avfx: avfx.to_ascii_lowercase().replace('\\', "/"), trigger, phases, obset_phases, instances, hides_deathwall, layout_axes });
        }
        for (k, l) in root.get("level_phases").and_then(|v| v.as_array()).into_iter().flatten().enumerate() {
            let avfx = l.get("avfx").and_then(|v| v.as_str()).ok_or_else(|| format!("level_phases[{k}]: no avfx"))?;
            let phases = l.get("phases").and_then(|v| v.as_array()).ok_or_else(|| format!("level_phases[{k}]: no phases"))?;
            r.level_phases.insert(avfx.to_ascii_lowercase().replace('\\', "/"), phases.iter().filter_map(|p| p.as_str().map(str::to_string)).collect());
        }
        for (k, v) in root.get("companions").and_then(|v| v.as_table()).into_iter().flatten() {
            let ids = v.as_array().ok_or_else(|| format!("companions.{k}: expected a list of ids"))?;
            let id = k.parse().map_err(|_| format!("companions.{k}: expected an NPC id"))?;
            r.companions.insert(id, ids.iter().filter_map(|x| x.as_integer()).filter_map(|x| u32::try_from(x).ok()).collect());
        }
        for (k, v) in root.get("companion_phases").and_then(|v| v.as_table()).into_iter().flatten() {
            let ps = v.as_array().ok_or_else(|| format!("companion_phases.{k}: expected a list of phase ids"))?;
            let id = k.parse().map_err(|_| format!("companion_phases.{k}: expected an NPC id"))?;
            r.companion_phases.insert(id, ps.iter().filter_map(|x| x.as_str().map(str::to_string)).collect());
        }
        for (k, l) in root.get("model_vfx").and_then(|v| v.as_array()).into_iter().flatten().enumerate() {
            let npc = l.get("npc").and_then(|v| v.as_integer()).and_then(|x| u32::try_from(x).ok()).ok_or_else(|| format!("model_vfx[{k}]: no npc"))?;
            let action = l.get("action").and_then(|v| v.as_integer()).and_then(|x| u32::try_from(x).ok());
            let num = |key: &str| l.get(key).and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)));
            let (after, for_s) = (num("after"), num("for"));
            if action.is_some() && (after.is_none() || for_s.is_none()) {
                return Err(format!("model_vfx[{k}]: `action` needs `after` and `for` (seconds)"));
            }
            r.model_vfx.push(ModelVfx { npc, action, after: after.unwrap_or(0.0), for_s: for_s.unwrap_or(0.0) });
        }
        Ok(r)
    }

    pub fn follows_target(&self, phase: &str, action: u32, path: &str) -> bool {
        self.follow_target.iter().any(|(p, a, file)| *a == action && p == phase && file == path)
    }

    pub fn action_vfx_path<'a>(&'a self, path: &'a str) -> &'a str {
        self.action_vfx.get(path).map(String::as_str).unwrap_or(path)
    }

    /// Whether the model effect of NPC `oid` is gated by the pack (not played at creation).
    pub fn model_gated(&self, oid: u32) -> bool {
        self.model_vfx.iter().any(|m| m.npc == oid)
    }

    pub fn level_start(&self, path: &str, phase: &str, instance: u32, obset: Option<bool>) -> Option<&LevelStart> {
        if obset == Some(false) { return None; }
        self.level_start.iter().find(|l| {
            l.avfx == path && ((l.phases.is_empty() && l.obset_phases.is_empty()) || l.phases.iter().any(|p| p == phase)
                || (obset == Some(true) && l.obset_phases.iter().any(|p| p == phase)))
                && (l.instances.is_empty() || l.instances.contains(&instance))
                && self.level_in_phase(path, phase)
        })
    }

    /// Whether the level effect `path` plays in phase `phase` (no rule: every phase its layer is in).
    pub fn level_in_phase(&self, path: &str, phase: &str) -> bool {
        self.level_phases.get(path).is_none_or(|p| p.iter().any(|x| x == phase))
    }

    /// The sky is above the fight. A spectator above the plane must still see the ground.
    pub fn obscures_floor(&self, path: &str, arena_only: bool, height: f64, camera_y: f64) -> bool {
        (arena_only || camera_y > height) && self.overhead_vfx.iter().any(|p| p == path)
    }

    pub fn companions_of(&self, oid: u32, phase: &str) -> &[u32] {
        if self.companion_phases.get(&oid).is_some_and(|p| !p.iter().any(|x| x == phase)) {
            return &[];
        }
        self.companions.get(&oid).map(|v| v.as_slice()).unwrap_or(&[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_hit_rules_are_opt_in_and_checked() {
        let old = FxRules::parse("").unwrap();
        assert!(!old.action_effects_only);
        assert!(old.oriented_helpers.is_empty());
        let explicit = FxRules::parse("action_effects_only = true\noriented_helpers = [0x233C, 41]").unwrap();
        assert!(explicit.action_effects_only);
        assert_eq!(explicit.oriented_helpers, [9020, 41]);
        for bad in ["action_effects_only=1", "oriented_helpers=3", "oriented_helpers=[-1]", "oriented_helpers=[0]", "oriented_helpers=[4294967296]"] {
            assert!(FxRules::parse(bad).is_err());
        }
    }

    #[test]
    fn following_a_target_is_limited_to_the_exact_hit_in_one_phase() {
        let r = FxRules::parse("[[follow_target]]\nphase='first'\naction=42\navfx='VFX/Impact.avfx'").unwrap();
        assert!(r.follows_target("first", 42, "vfx/impact.avfx"));
        assert!(!r.follows_target("later", 42, "vfx/impact.avfx"));
        assert!(!r.follows_target("first", 43, "vfx/impact.avfx"));
        assert!(!r.follows_target("first", 42, "vfx/trail.avfx"));
        for bad in ["follow_target = true", "[[follow_target]]\naction=42", "[[follow_target]]\nphase='first'\naction=0\navfx='fx'"] {
            assert!(FxRules::parse(bad).is_err());
        }
    }

    #[test]
    fn action_vfx_replacements_are_applied_once() {
        let r = FxRules::parse("[action_vfx]\n'VFX/a.avfx' = 'vfx/b.avfx'\n'vfx/b.avfx' = 'vfx/a.avfx'").unwrap();
        assert_eq!(r.action_vfx_path("vfx/a.avfx"), "vfx/b.avfx");
        assert_eq!(r.action_vfx_path("vfx/b.avfx"), "vfx/a.avfx");
        assert_eq!(r.action_vfx_path("vfx/c.avfx"), "vfx/c.avfx");
        assert!(FxRules::parse("[action_vfx]\n'vfx/a.avfx' = 'vfx/b.pap'").is_err());
    }

    #[test]
    fn target_point_ground_placement_is_enabled_per_action() {
        let r = FxRules::parse("target_point_on_ground = [204]").unwrap();
        assert_eq!(r.target_point_on_ground, [204]);
        assert!(FxRules::default().target_point_on_ground.is_empty());
        for bad in ["true", "[0]", "[-1]", "['204']"] {
            assert!(FxRules::parse(&format!("target_point_on_ground = {bad}")).is_err());
        }
    }

    #[test]
    fn late_omen_window_is_measured_in_positive_seconds() {
        let r = FxRules::parse("[omen_window]\n'25556' = 3.0").unwrap();
        assert_eq!(r.omen_window.get(&25556), Some(&3.0));
        for bad in ["omen_window = 1", "[omen_window]\n'1' = -1", "[omen_window]\n'1' = nan", "[omen_window]\nwrong = 3"] {
            assert!(FxRules::parse(bad).is_err());
        }
    }

    #[test]
    fn camera_fade_applies_only_to_the_declared_beam() {
        let r = FxRules::parse("camera_fade_vfx = { 'CHARA/Beam.avfx' = 1.5 }").unwrap();
        assert_eq!(r.camera_fade_vfx.get("chara/beam.avfx"), Some(&1.5));
        assert!(!r.camera_fade_vfx.contains_key("other/beam.avfx"));
        for bad in ["-1", "0", "nan", "inf", "true"] {
            assert!(FxRules::parse(&format!("camera_fade_vfx = {{ 'x.avfx' = {bad} }}")).is_err());
        }
    }

    #[test]
    fn only_a_declared_sky_plane_can_hide_from_high_cameras() {
        let r = FxRules::parse("overhead_vfx = ['BG/x/sky.avfx']").unwrap();
        assert!(!r.obscures_floor("bg/x/sky.avfx", false, 20., 12.));
        assert!(r.obscures_floor("bg/x/sky.avfx", false, 20., 45.));
        assert!(r.obscures_floor("bg/x/sky.avfx", true, 20., 12.));
        assert!(!r.obscures_floor("bg/x/meteor.avfx", true, 30., 45.));
        assert!(FxRules::parse("overhead_vfx = [1]").is_err());
    }

    #[test]
    fn manual_level_effect_can_use_its_own_scheduler_in_a_single_room() {
        let text = "[[level_start]]\navfx = 'bg/local.avfx'\nphases = ['p3', 'p4']\ninstances = [701, 703]";
        let r = FxRules::parse(text).unwrap();
        assert_eq!(r.level_start("bg/local.avfx", "p3", 701, None).unwrap().trigger, None);
        assert!(r.level_start("bg/local.avfx", "p4", 703, None).is_some());
        assert!(r.level_start("bg/local.avfx", "p4", 702, None).is_none());
        assert!(r.level_start("bg/local.avfx", "p5", 701, None).is_none());
        for invalid in ["trigger = -1", "trigger = false", "phases = []", "phases = [1]", "instances = [-2]", "instances = 'all'"] {
            assert!(FxRules::parse(&format!("[[level_start]]\navfx = 'bg/local.avfx'\n{invalid}")).is_err());
        }
    }

    #[test]
    fn dsr_native_borders_follow_the_decor_room() {
        let pack = xivsim_pack::mount_dir(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/dsr"),
        )
        .unwrap();
        let fx = pack.file("fx.toml").unwrap();
        let rules = FxRules::parse(std::str::from_utf8(&fx.bytes).unwrap()).unwrap();
        let defs = pack.run_defs("lpdu").unwrap();
        let (_, rewind) = defs.phase("intermission").unwrap();
        let rewind_room = super::super::level_phase(&defs.phases, rewind.index, Some("p1")).unwrap();
        assert_eq!(rewind_room.id, "p1");

        let borders: [(&str, u32, bool, &[&str]); 7] = [
            ("dmg2a", 9_158_766, true, &["p1", "p3", "p4", "p6"]),
            ("dmg2b", 9_158_767, true, &["p1", "p3", "p4", "p6"]),
            ("dmgf2", 9_068_445, true, &["p1", "p3", "p4", "p6"]),
            ("crst2", 9_090_397, true, &["p2", "p5", "p7"]),
            ("crst3", 9_090_398, true, &["p2", "p5", "p7"]),
            ("dmgf1", 9_068_444, true, &["p5", "p7"]),
            ("dmgf3", 9_158_422, true, &["p2"]),
        ];
        for (name, id, hides_deathwall, rooms) in borders {
            let path = format!("bg/ffxiv/roc_r1/common/vfx/eff/b2416{name}_h1.avfx");
            let instances = [id];
            for room in [rewind_room.id.as_str(), "p2", "p3", "p4", "p5", "p6", "p7", rewind.id.as_str()] {
                let expected = rooms.contains(&room).then_some((None, hides_deathwall, instances.as_slice()));
                let actual = rules.level_start(&path, room, id, None)
                    .map(|rule| (rule.trigger, rule.hides_deathwall, rule.instances.as_slice()));
                assert_eq!(actual, expected, "{name} instance {id} in decor room {room}");
                assert!(rules.level_start(&path, room, id, Some(false)).is_none());
                assert_eq!(rules.level_start(&path, room, id, Some(true)).is_some(),
                    rooms.contains(&room) || (room == "p2" && name == "dmgf1")
                    || (room == "p6" && matches!(name, "crst2" | "crst3" | "dmgf1")));
            }
        }
    }

    #[test]
    fn reads_rules() {
        let r = FxRules::parse(
            "[[level_start]]\navfx = \"BG/x\\\\b.avfx\"\ntrigger = 3\nhides_deathwall = true\n[companions]\n\"11337\" = [2005400]\n",
        )
        .unwrap();
        assert_eq!(r.level_start("bg/x/b.avfx", "p2", 7, None).map(|l| (l.trigger, l.hides_deathwall)), Some((Some(3), true)));
        assert_eq!(r.companions_of(11337, "p2"), &[2005400]);
        assert!(r.companions_of(1, "p1").is_empty());
        let r = FxRules::parse("[companions]\n\"11337\" = [2005400]\n[companion_phases]\n\"11337\" = [\"p1\"]\n").unwrap();
        assert_eq!(r.companions_of(11337, "p1"), &[2005400]);
        assert!(r.companions_of(11337, "p2").is_empty());
        let r = FxRules::parse("[[model_vfx]]\nnpc = 5\naction = 7\nafter = 5.04\nfor = 4.83\n[[model_vfx]]\nnpc = 6\n").unwrap();
        assert!(r.model_gated(5) && r.model_gated(6) && !r.model_gated(7));
        assert_eq!((r.model_vfx[0].action, r.model_vfx[0].after, r.model_vfx[0].for_s), (Some(7), 5.04, 4.83));
        assert_eq!(r.model_vfx[1].action, None);
        let r = FxRules::parse("[[level_phases]]\navfx = \"bg/x/bolt.avfx\"\nphases = [\"p1\"]\n").unwrap();
        assert!(r.level_in_phase("bg/x/bolt.avfx", "p1") && !r.level_in_phase("bg/x/bolt.avfx", "p2"));
        assert!(r.level_in_phase("bg/x/other.avfx", "p3"));
    }
}
