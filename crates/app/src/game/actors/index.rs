//! Which model for which entity, from the pack only (never from the fight's name): `game/index.toml`
//! (`[npc."<oid>"]`: kind, mdl, materials, scale, imc attribute mask; `[player."<folder>"]`: export folder and source)
//! and `party.toml` (`[role.<slot>] player = "<folder>"`).

use std::collections::BTreeMap;

use xivsim_pack::Pack;
use xivsim_render::model::anim::{WeaponRigSpec, WeaponSpec};
use xivsim_render::model::load::{AnimSpec, MonsterSpec, PlayerSpec};
use xivsim_sim_core::Slot;

/// A loadable model: the same model serves every entity with this key (8 dolls load once).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ModelKey {
    /// `[npc."<oid>"]` of the index
    Npc(u32),
    /// The same NPC while it bears a status whose param names a `Transformation` row (`Status.ParamEffect` 2:
    /// `[status."<status>".transform."<param>"]` of the index, written by `tools/collect`): the model that row gives
    /// (True Heart: status 2147 param 369 = ModelChara 2808 = its gold material variant).
    NpcAs { oid: u32, status: u32, param: u32 },
    /// `[player."<folder>"]` of the index (`players/<folder>`)
    Player(String),
}

impl std::fmt::Display for ModelKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ModelKey::Npc(o) => write!(f, "npc {o} ({o:#X})"),
            ModelKey::NpcAs { oid, status, param } => write!(f, "npc {oid} ({oid:#X}) transformed by status {status} param {param}"),
            ModelKey::Player(p) => write!(f, "player {p}"),
        }
    }
}

/// The timelines of one action of the index.
#[derive(Clone, Debug, Default)]
pub struct ActionTimelines {
    pub aid: u32,
    pub start: Option<String>,
    pub end: Option<String>,
    pub caster_model: Option<String>,
}

impl ModelKey {
    /// The NPC oid of the key (transformed or not).
    pub fn npc_oid(&self) -> Option<u32> {
        match self {
            ModelKey::Npc(o) | ModelKey::NpcAs { oid: o, .. } => Some(*o),
            ModelKey::Player(_) => None,
        }
    }
}

pub enum Spec {
    Monster(MonsterSpec),
    Player(PlayerSpec),
}

/// The merged `game/index.toml` of the mounted pack (base + fight, `xivsim_pack::merge`).
pub struct GameIndex {
    root: toml::Table,
    /// optional `models.toml` of the pack: display rules the game files cannot give (`[npc.<key>] draw = false`)
    rules: toml::Table,
}

fn strs(v: Option<&toml::Value>) -> Vec<String> {
    v.and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default()
}

impl GameIndex {
    pub fn of(pack: &Pack) -> Result<GameIndex, String> {
        let f = pack.file("game/index.toml").ok_or("the pack has no game/index.toml")?;
        let root: toml::Table = toml::from_str(f.text()).map_err(|e| format!("game/index.toml: {e}"))?;
        let rules = match pack.file("models.toml") {
            Some(f) => toml::from_str(f.text()).map_err(|e| format!("models.toml: {e}"))?,
            None => toml::Table::new(),
        };
        Ok(GameIndex { root, rules })
    }

    /// `models.toml` `[npc.<key>] draw = false` for any pack npc key the index lists under this oid.
    fn drawn(&self, oid: u32) -> bool {
        let Some(npc) = self.rules.get("npc").and_then(|v| v.as_table()) else { return true };
        let names = self.table("npc", &oid.to_string()).map(|t| strs(t.get("names"))).unwrap_or_default();
        !names.iter().any(|n| npc.get(n).and_then(|t| t.get("draw")).and_then(|d| d.as_bool()) == Some(false))
    }

    /// `models.toml` `[npc.<key>] emissive = <f>`: the `m_EmissiveColor` of that model (render `MonsterSpec`).
    fn emissive(&self, oid: u32) -> Option<f32> {
        let npc = self.rules.get("npc").and_then(|v| v.as_table())?;
        let names = self.table("npc", &oid.to_string()).map(|t| strs(t.get("names"))).unwrap_or_default();
        names.iter().find_map(|n| {
            let v = npc.get(n)?.get("emissive")?;
            v.as_float().or_else(|| v.as_integer().map(|i| i as f64)).map(|f| f as f32)
        })
    }

    fn table(&self, section: &str, key: &str) -> Option<&toml::Table> {
        self.root.get(section)?.as_table()?.get(key)?.as_table()
    }

    /// Every NPC oid of the index whose kind has a model (viewer listing).
    pub fn npc_oids(&self) -> Vec<(u32, Vec<String>, String)> {
        let Some(t) = self.root.get("npc").and_then(|v| v.as_table()) else { return Vec::new() };
        t.iter()
            .filter_map(|(k, v)| {
                let o: u32 = k.parse().ok()?;
                let v = v.as_table()?;
                Some((o, strs(v.get("names")), v.get("kind")?.as_str()?.to_string()))
            })
            .collect()
    }

    /// The oid whose `names` lists this pack npc key (viewer: `--model alex`).
    pub fn oid_of_name(&self, name: &str) -> Option<u32> {
        self.npc_oids().into_iter().find(|(_, names, _)| names.iter().any(|n| n == name)).map(|(o, _, _)| o)
    }

    /// `[action."<id>"]` timelines: action id, `tmb_start` / `tmb_end` game paths and `caster_model` (the model id the
    /// collector put in place of the game's `[SKL_ID]` in the timeline keys).
    pub fn action_timelines(&self) -> Vec<ActionTimelines> {
        let Some(t) = self.root.get("action").and_then(|v| v.as_table()) else { return Vec::new() };
        t.iter()
            .filter_map(|(k, v)| {
                let v = v.as_table()?;
                let s = |f: &str| v.get(f).and_then(|x| x.as_str()).map(String::from);
                Some(ActionTimelines { aid: k.parse().ok()?, start: s("tmb_start"), end: s("tmb_end"), caster_model: s("caster_model") })
            })
            .collect()
    }

    /// `[npc."<oid>"] model` (`m0300`): the skeleton id the game puts in an action key's `[SKL_ID]`.
    pub fn model_id(&self, oid: u32) -> Option<String> {
        self.table("npc", &oid.to_string())?.get("model")?.as_str().map(String::from)
    }

    /// Game path of the attach-point table (`.eid`) of a model: `[npc."<oid>"] eid`, or the race's `eid` for a player.
    pub fn eid(&self, key: &ModelKey) -> Option<String> {
        let t = match key {
            ModelKey::Npc(oid) | ModelKey::NpcAs { oid, .. } => self.table("npc", &oid.to_string())?,
            ModelKey::Player(folder) => {
                let race = self.table("player", folder)?.get("race")?.as_str()?;
                self.table("race", race)?
            }
        };
        t.get("eid").and_then(|v| v.as_str()).map(String::from)
    }

    /// `[race."cXXXX"]` of the base index: skeleton parts (base, face, hair...), the race's resident paps (`pap_idle`,
    /// `pap_move_a`, `pap_move_b`, made for its base skeleton) and the paps it borrows (`pap_fallback`, made for the base
    /// skeleton of `pap_fallback_race`). Face paps are not listed: face clips are additive (not layered yet, OPEN).
    pub fn race_anim(&self, race: &str) -> Option<AnimSpec> {
        let t = self.table("race", race)?;
        let skeletons = strs(t.get("skeletons"));
        if skeletons.is_empty() {
            return None;
        }
        let mut paps: Vec<(String, Option<String>)> = ["pap_idle", "pap_move_a", "pap_move_b", "pap_death"]
            .iter()
            .filter_map(|k| t.get(*k).and_then(|v| v.as_str()).map(|p| (p.to_string(), None)))
            .collect();
        let fb_race = t.get("pap_fallback_race").and_then(|v| v.as_str());
        let fb_skel = fb_race.and_then(|r| self.table("race", r)).and_then(|r| strs(r.get("skeletons")).into_iter().next());
        for p in strs(t.get("pap_fallback")) {
            paps.push((p, fb_skel.clone()));
        }
        Some(AnimSpec { skeletons, paps, overlay: Vec::new(), weapons: None, weapon_rigs: Vec::new() })
    }

    /// The race's clips plus the drawn-weapon (`cbbm_*`) paps of a player (`pap_battle`: made for the race's base skeleton;
    /// `pap_battle_fallback`: the c0101 files of the same animation folder, made for the fallback race's skeleton) and the
    /// weapon tables the drawn placement of the weapons comes from (`[weapons]`, the race's `atch`, `weapon_sets`).
    fn player_anim(&self, player: &toml::Table) -> Option<AnimSpec> {
        let race = player.get("race")?.as_str()?;
        let mut anim = self.race_anim(race)?;
        let rt = self.table("race", race)?;
        anim.paps.extend(strs(player.get("pap_battle")).into_iter().map(|p| (p, None)));
        let fb_race = rt.get("pap_fallback_race").and_then(|v| v.as_str());
        let fb_skel = fb_race.and_then(|r| self.table("race", r)).and_then(|r| strs(r.get("skeletons")).into_iter().next());
        anim.paps.extend(strs(player.get("pap_battle_fallback")).into_iter().map(|p| (p, fb_skel.clone())));
        let sets: Vec<u32> = player.get("weapon_sets").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_integer().map(|i| i as u32)).collect()).unwrap_or_default();
        let attach_types = self.root.get("weapons").and_then(|w| w.get("attach_types")).and_then(|v| v.as_str());
        if let (Some(types), Some(atch), false) = (attach_types, rt.get("atch").and_then(|v| v.as_str()), sets.is_empty()) {
            anim.weapons = Some(WeaponSpec { attach_types: types.to_string(), atch: atch.to_string(), sets });
        }
        // `[[player.<id>.weapon_rig]]`: the weapons' own skeletons and clips (`collect players`)
        for r in player.get("weapon_rig").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|v| v.as_table()) {
            let (Some(set), Some(skeleton)) = (r.get("set").and_then(|v| v.as_integer()), r.get("skeleton").and_then(|v| v.as_str())) else { continue };
            anim.weapon_rigs.push(WeaponRigSpec { set: set as u32, skeleton: skeleton.to_string(), pap: r.get("pap").and_then(|v| v.as_str()).map(String::from) });
        }
        Some(anim)
    }

    /// `[motion.<stance>]` of the base index: state name (`idle`, `run`, `walk_l`, `dead` ...) -> game path of the
    /// ActionTimeline the game plays for it (rows 34 / 41.. of the sheet in battle, reverse-33 Q3), `stance` = `battle`
    /// (weapon drawn) or `normal`.
    pub fn motion_timelines(&self, stance: &str) -> BTreeMap<String, String> {
        let Some(t) = self.root.get("motion").and_then(|m| m.get(stance)).and_then(|v| v.as_table()) else { return BTreeMap::new() };
        t.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect()
    }

    /// `[status."<id>".transform."<param>"]`: the model a status' param turns its bearer into.
    fn transform(&self, status: u32, param: u32) -> Option<&toml::Table> {
        self.table("status", &status.to_string())?.get("transform")?.as_table()?.get(&param.to_string())?.as_table()
    }

    /// The model key of an NPC with these statuses: transformed when one of them carries a param the index follows to a
    /// `Transformation` row (the first such status), plain otherwise.
    pub fn npc_key(&self, oid: u32, statuses: &[xivsim_sim_core::Status]) -> ModelKey {
        statuses
            .iter()
            .find_map(|s| s.param.filter(|p| self.transform(s.sid, *p).is_some()).map(|param| ModelKey::NpcAs { oid, status: s.sid, param }))
            .unwrap_or(ModelKey::Npc(oid))
    }

    pub fn spec(&self, pack: &Pack, key: &ModelKey) -> Result<Spec, String> {
        match key {
            ModelKey::NpcAs { oid, status, param } => {
                // the NPC's own entry (skeleton, paps, scale) with the model files of the Transformation row
                let Spec::Monster(mut m) = self.spec(pack, &ModelKey::Npc(*oid))? else { return Err("not a monster".into()) };
                let t = self.transform(*status, *param).ok_or_else(|| format!("no [status.\"{status}\".transform.\"{param}\"] in game/index.toml"))?;
                let model = t.get("model").and_then(|v| v.as_str()).unwrap_or("?");
                if self.model_id(*oid).as_deref() != Some(model) {
                    // another skeleton: its animation files are not collected for a transformation
                    return Err(format!("transformation to another model ({model}) is not handled"));
                }
                let base = t.get("base").and_then(|v| v.as_str()).unwrap_or("?");
                let variant = t.get("variant").and_then(|v| v.as_integer()).unwrap_or(0);
                m.name = format!("{model} {base} v{variant}");
                m.mdl = strs(t.get("mdl"));
                m.materials = strs(t.get("materials"));
                m.attribute_mask = t.get("imc_attribute_mask").and_then(|v| v.as_integer()).map(|m| m as u16);
                Ok(Spec::Monster(m))
            }
            ModelKey::Npc(oid) => {
                let t = self.table("npc", &oid.to_string()).ok_or_else(|| format!("no [npc.\"{oid}\"] in game/index.toml"))?;
                let kind = t.get("kind").and_then(|v| v.as_str()).unwrap_or("none");
                if kind != "monster" && kind != "demihuman" {
                    let note = t.get("note").and_then(|v| v.as_str()).unwrap_or("");
                    return Err(format!("kind {kind:?} has no character model {note}"));
                }
                // models.toml draw = false: the game does not draw this body mesh (its look is its model effect);
                // the model still loads, hidden, for its joints (bone-bound effects, docs/tech/animation.md)
                let hide_body = !self.drawn(*oid);
                let mdl = strs(t.get("mdl"));
                if mdl.is_empty() {
                    return Err("no mdl listed".into());
                }
                // animation files (docs/tech/animation.md): skeleton, resident and action paps of the model
                let anim = t.get("skeleton").and_then(|v| v.as_str()).map(|sk| AnimSpec {
                    skeletons: vec![sk.to_string()],
                    paps: strs(t.get("pap_resident")).into_iter().chain(strs(t.get("pap_action"))).map(|p| (p, None)).collect(),
                    overlay: strs(t.get("pap_overlay")),
                    weapons: None,
                    weapon_rigs: Vec::new(),
                });
                let model = t.get("model").and_then(|v| v.as_str()).unwrap_or("?");
                let base = t.get("base").and_then(|v| v.as_str()).unwrap_or("?");
                let variant = t.get("variant").and_then(|v| v.as_integer()).unwrap_or(0);
                Ok(Spec::Monster(MonsterSpec {
                    name: format!("{model} {base} v{variant}"),
                    mdl,
                    materials: strs(t.get("materials")),
                    attribute_mask: t.get("imc_attribute_mask").and_then(|v| v.as_integer()).map(|m| m as u16),
                    // optional (generic schema extension, see docs/tech/render-models.md): attributes the game hides
                    hide_attributes: strs(t.get("hide_attributes")),
                    scale: t.get("scale").and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64))).unwrap_or(1.0) as f32,
                    anim,
                    hide_body,
                    emissive_color: self.emissive(*oid),
                }))
            }
            ModelKey::Player(folder) => {
                let t = self.table("player", folder).ok_or_else(|| format!("no [player.\"{folder}\"] in game/index.toml"))?;
                let dir = t.get("folder").and_then(|v| v.as_str()).map(String::from).unwrap_or_else(|| format!("players/{folder}"));
                // export stem: the source folder name after "<role>_", then the folder name (the r1 export is r1_*)
                let mut names = Vec::new();
                if let Some(src) = t.get("source").and_then(|v| v.as_str()) {
                    if let Some((_, n)) = src.split_once('_') {
                        names.push(n.to_string());
                    }
                }
                names.push(dir.rsplit('/').next().unwrap_or(folder).to_string());
                let _ = pack;
                let anim = self.player_anim(t);
                Ok(Spec::Player(PlayerSpec { folder: dir, names, anim }))
            }
        }
    }
}

/// `party.toml` role of a seat -> its player folder key.
pub fn player_of(pack: &Pack, slot: Slot) -> Option<String> {
    pack.party_roles.get(slot.key()).and_then(|r| r.player.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index(models: &str) -> GameIndex {
        let root: toml::Table = toml::from_str("[npc.\"11342\"]\nnames = [\"cc\"]\n[npc.\"11340\"]\nnames = [\"bj\"]\n").unwrap();
        GameIndex { root, rules: toml::from_str(models).unwrap() }
    }

    #[test]
    fn emissive_is_read_per_pack_key() {
        let i = index("[npc.cc]\nemissive = 0.0\n");
        assert_eq!(i.emissive(11342), Some(0.0));
        assert_eq!(i.emissive(11340), None);
        assert_eq!(index("[npc.cc]\nemissive = 1\n").emissive(11342), Some(1.0));
        assert_eq!(index("").emissive(11342), None);
    }
}
