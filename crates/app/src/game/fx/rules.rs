//! `fx.toml` of the pack (optional): effect display rules the client's game files cannot give, each with its source in
//! the pack file. Read generically: no fight-specific key here (docs/tech/vfx-in-fight.md section 5).
//!
//! ```toml
//! # a level VFX instance without IsAutoPlay, started by firing one of its trigger records (FireTrigger(n + 1)); the
//! # shared-group timeline the server selects is not in the client files
//! [[level_start]]
//! avfx = "bg/.../b1724yuka1_u.avfx"
//! trigger = 3
//! hides_deathwall = true   # this effect IS the arena border: the placeholder death wall is hidden while it plays
//!
//! # event objects the game spawns together with an NPC (the sim does not model them): their effects (game/index.toml
//! # [npc."<eobj>"] vfx / vfx_scale) play at the NPC's feet for as long as it exists. Key = NPC OID (decimal).
//! [companions]
//! "11337" = [2005400]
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
    pub trigger: i64,
    pub hides_deathwall: bool,
}

#[derive(Clone, Debug, Default)]
pub struct FxRules {
    pub level_start: Vec<LevelStart>,
    /// `[[level_phases]] avfx = "..." phases = ["p1"]`: a level effect of a layer with no phase in the index that the
    /// pack restricts to some phases (the game turns it off by a server order the files do not carry)
    pub level_phases: BTreeMap<String, Vec<String>>,
    pub companions: BTreeMap<String, Vec<u32>>,
    /// `[companion_phases] "<OID>" = ["p1"]`: the phases whose NPC of that OID has its companions (no entry: every phase).
    /// R25: the clear's replay creates the Liquid Rage's VoidzoneLiquidRage 2005400 in P1 only (op 568, 3 objects at 50.26 s,
    /// none in P2 125-292 s), while P2 reuses the OID for its own Liquid Rage.
    pub companion_phases: BTreeMap<String, Vec<String>>,
    pub model_vfx: Vec<ModelVfx>,
}

impl FxRules {
    pub fn parse(text: &str) -> Result<FxRules, String> {
        let root: Value = toml::from_str(text).map_err(|e| e.to_string())?;
        let mut r = FxRules::default();
        for (k, l) in root.get("level_start").and_then(|v| v.as_array()).into_iter().flatten().enumerate() {
            let avfx = l.get("avfx").and_then(|v| v.as_str()).ok_or_else(|| format!("level_start[{k}]: no avfx"))?;
            let trigger = l.get("trigger").and_then(|v| v.as_integer()).ok_or_else(|| format!("level_start[{k}]: no trigger"))?;
            let hides_deathwall = l.get("hides_deathwall").and_then(|v| v.as_bool()).unwrap_or(false);
            r.level_start.push(LevelStart { avfx: avfx.to_ascii_lowercase().replace('\\', "/"), trigger, hides_deathwall });
        }
        for (k, l) in root.get("level_phases").and_then(|v| v.as_array()).into_iter().flatten().enumerate() {
            let avfx = l.get("avfx").and_then(|v| v.as_str()).ok_or_else(|| format!("level_phases[{k}]: no avfx"))?;
            let phases = l.get("phases").and_then(|v| v.as_array()).ok_or_else(|| format!("level_phases[{k}]: no phases"))?;
            r.level_phases.insert(avfx.to_ascii_lowercase().replace('\\', "/"), phases.iter().filter_map(|p| p.as_str().map(str::to_string)).collect());
        }
        for (k, v) in root.get("companions").and_then(|v| v.as_table()).into_iter().flatten() {
            let ids = v.as_array().ok_or_else(|| format!("companions.{k}: expected a list of ids"))?;
            r.companions.insert(k.clone(), ids.iter().filter_map(|x| x.as_integer()).filter_map(|x| u32::try_from(x).ok()).collect());
        }
        for (k, v) in root.get("companion_phases").and_then(|v| v.as_table()).into_iter().flatten() {
            let ps = v.as_array().ok_or_else(|| format!("companion_phases.{k}: expected a list of phase ids"))?;
            r.companion_phases.insert(k.clone(), ps.iter().filter_map(|x| x.as_str().map(str::to_string)).collect());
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

    /// Whether the model effect of NPC `oid` is gated by the pack (not played at creation).
    pub fn model_gated(&self, oid: u32) -> bool {
        self.model_vfx.iter().any(|m| m.npc == oid)
    }

    pub fn level_start(&self, path: &str) -> Option<&LevelStart> {
        self.level_start.iter().find(|l| l.avfx == path)
    }

    /// Whether the level effect `path` plays in phase `phase` (no rule: every phase its layer is in).
    pub fn level_in_phase(&self, path: &str, phase: &str) -> bool {
        self.level_phases.get(path).is_none_or(|p| p.iter().any(|x| x == phase))
    }

    pub fn companions_of(&self, oid: u32, phase: &str) -> &[u32] {
        if self.companion_phases.get(&oid.to_string()).is_some_and(|p| !p.iter().any(|x| x == phase)) {
            return &[];
        }
        self.companions.get(&oid.to_string()).map(|v| v.as_slice()).unwrap_or(&[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_rules() {
        let r = FxRules::parse(
            "[[level_start]]\navfx = \"BG/x\\\\b.avfx\"\ntrigger = 3\nhides_deathwall = true\n[companions]\n\"11337\" = [2005400]\n",
        )
        .unwrap();
        assert_eq!(r.level_start("bg/x/b.avfx").map(|l| (l.trigger, l.hides_deathwall)), Some((3, true)));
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
