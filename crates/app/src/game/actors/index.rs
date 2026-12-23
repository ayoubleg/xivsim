//! Which model for which entity, from the pack only (never from the fight's name): `game/index.toml`
//! (`[npc."<oid>"]`: kind, mdl, materials, scale, imc attribute mask; `[player."<folder>"]`: export folder and source)
//! and `party.toml` (`[role.<slot>] player = "<folder>"`).

use std::collections::BTreeMap;

use xivsim_pack::Pack;
use xivsim_render::model::anim::{WeaponRigSpec, WeaponSpec};
use xivsim_render::model::{JointTweak, JointTweakKind};
use xivsim_render::model::load::{AnimSpec, ColorSpec, DeformSpec, HeldSpec, MonsterSpec, PlayerSpec, WornSpec};
use xivsim_sim_core::Slot;
use xivsim_xivformats::chara_files::hidden_facial_features;

pub use super::pose::GearFx;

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

/// A visual clip played once on entry to a model state, before its regular loop.
#[derive(Clone, Debug)]
pub(super) struct ModelStateEntry {
    pub pap: String,
    pub clip: String,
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

/// `c0501` -> 501 (the code as the `human.pbd` ids write it).
fn race_number(code: &str) -> Option<u16> {
    code.strip_prefix('c')?.parse().ok()
}

/// The skeleton and the resident `weapon.pap` of a weapon model set (`w2701`: `skl_w2701b0001.sklb`, `wp_common/resident/weapon.pap`).
fn weapon_rig_spec(set: u32) -> WeaponRigSpec {
    WeaponRigSpec {
        set,
        skeleton: format!("chara/weapon/w{set:04}/skeleton/base/b0001/skl_w{set:04}b0001.sklb"),
        pap: Some(format!("chara/weapon/w{set:04}/animation/a0001/wp_common/resident/weapon.pap")),
    }
}

fn strs(v: Option<&toml::Value>) -> Vec<String> {
    v.and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default()
}

/// The weapons an NPC holds, drawn by the one rule of the players and the dressed humans: the weapon type table (`attach_types`) and the
/// model's own `.atch` (`atch`: the race's for a human, `chara/xls/attachoffset/d<model>.atch` for a demihuman) place each weapon
/// (`parts`: index in the model's `mdl`, weapon set, held in the off hand). State 0 (drawn): which state the game shows for these NPCs is not
/// established (the players' rule reads the action timeline's start-attach byte): OPEN, docs/tech/render-models.md "Humains".
fn held_spec(t: &toml::Table, parts: &[(usize, u32, bool)]) -> Option<HeldSpec> {
    let types = t.get("attach_types").and_then(|v| v.as_str())?;
    if parts.is_empty() {
        return None;
    }
    Some(HeldSpec {
        attach_types: types.to_string(),
        atch: t.get("atch").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        state: 0,
        parts: parts.to_vec(),
        material_paps: t.get("part").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|p| {
            if p.get("kind")?.as_str()? != "weapon" { return None }
            let set = u16::try_from(p.get("set")?.as_integer()?).ok()?;
            if !parts.iter().any(|&(_, s, _)| s == u32::from(set)) { return None }
            let id = u8::try_from(p.get("material_animation")?.as_integer()?).ok()? & 0x0f;
            if id == 0 { return None }
            let pap = format!("chara/weapon/w{set:04}/animation/s{id:04}/body/material.pap");
            Some((pap, strs(p.get("materials"))))
        }).collect(),
        // `weapon_rest`: dressed by their own skeleton, posed by `cbbw_id0` frame 0 (the assembled players; the NPCs keep rigid weapons)
        rigs: if t.get("weapon_rest").and_then(|v| v.as_bool()).unwrap_or(false) {
            let mut sets: Vec<u32> = parts.iter().map(|p| p.1).collect();
            sets.sort_unstable();
            sets.dedup();
            sets.into_iter().map(weapon_rig_spec).collect()
        } else {
            Vec::new()
        },
    })
}

/// What the `[[npc."<oid>".part]]` entries that carry a model give to a spec, in the order of the entries: the model files, the slot, the race
/// code the piece was made for (`from`), the IMC attribute mask, the two dyes and the materials of each (without repeats); weapons are also
/// listed as `(index in mdl, set, off hand)` for the held-weapon placement.
struct PartsGathered {
    mdl: Vec<String>,
    slots: Vec<String>,
    from: Vec<Option<u16>>,
    masks: Vec<Option<u16>>,
    dyes: Vec<[u8; 2]>,
    materials: Vec<String>,
    held: Vec<(usize, u32, bool)>,
}

/// One rule for the parts of a dressed human and of a demihuman's armour and weapons (the entries share their keys).
fn gather_parts(parts: &[&toml::Table]) -> PartsGathered {
    let mut g = PartsGathered { mdl: Vec::new(), slots: Vec::new(), from: Vec::new(), masks: Vec::new(), dyes: Vec::new(), materials: Vec::new(), held: Vec::new() };
    for p in parts {
        let Some(path) = p.get("mdl").and_then(|v| v.as_str()) else { continue };
        let slot = p.get("slot").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if p.get("kind").and_then(|v| v.as_str()) == Some("weapon") {
            // held: drawn on the attach bone of the race's `.atch` (render `HeldSpec`); the slot says which hand
            g.held.push((g.mdl.len(), p.get("set").and_then(|v| v.as_integer()).unwrap_or(0) as u32, slot == "off_hand"));
        }
        g.slots.push(slot);
        g.mdl.push(path.to_string());
        g.from.push(p.get("race_code").and_then(|v| v.as_str()).and_then(race_number));
        g.masks.push(p.get("imc_attribute_mask").and_then(|v| v.as_integer()).map(|m| m as u16));
        let dye = |k: &str| p.get(k).and_then(|v| v.as_integer()).unwrap_or(0).clamp(0, 255) as u8;
        g.dyes.push([dye("dye"), dye("dye2")]);
        for m in strs(p.get("materials")) {
            if !g.materials.contains(&m) {
                g.materials.push(m);
            }
        }
    }
    g
}

impl GameIndex {
    /// An index built in memory (a character read from a `.chara` file: `chara.rs`; the shared look of another player:
    /// `skinshare`), without display rules.
    pub fn from_root(root: toml::Table) -> GameIndex {
        GameIndex { root, rules: toml::Table::new() }
    }

    /// Adds `[player."<key>"]` for a Meddle export read as it is (the viewer's `--meddle`): `folder` is where the blob and glb are (read
    /// through the extra root of the reader), `stem` their file name, `role` the pack player whose animation data (race, battle paps,
    /// weapon rigs) it borrows. `Err` when the pack has no such player.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_meddle_player(mut self, key: &str, folder: &str, stem: &str, role: &str) -> Result<GameIndex, String> {
        let mut t = self.table("player", role).cloned().ok_or_else(|| format!("no [player.\"{role}\"] in the pack index"))?;
        t.insert("folder".into(), toml::Value::String(folder.to_string()));
        t.insert("source".into(), toml::Value::String(format!("x_{stem}")));
        let players = self.root.entry("player").or_insert_with(|| toml::Value::Table(toml::Table::new()));
        players.as_table_mut().ok_or("[player] is not a table")?.insert(key.to_string(), toml::Value::Table(t));
        Ok(self)
    }

    /// The index as text: what a player who shares its look gives as the description of the appearance.
    pub fn root_text(&self) -> String {
        toml::to_string(&self.root).unwrap_or_default()
    }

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

    pub(super) fn table(&self, section: &str, key: &str) -> Option<&toml::Table> {
        self.root.get(section)?.as_table()?.get(key)?.as_table()
    }

    /// These objects are drawn by the level/particle renderer. They have no
    /// character skeleton, and must never enter the character load queue.
    pub(super) fn event_objects(&self) -> std::collections::BTreeSet<u32> {
        self.root.get("npc").and_then(|v| v.as_table()).into_iter().flatten()
            .filter(|(_, row)| row.get("kind").and_then(|k| k.as_str()) == Some("eobj"))
            .filter_map(|(id, _)| id.parse().ok())
            .collect()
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

    /// ActorControl 0x197 uses ActionTimeline rows, which can resolve to
    /// different TMBs on two actors in the same scene.
    pub fn npc_timelines(&self) -> BTreeMap<(u32, u32), String> {
        let mut out = BTreeMap::new();
        for (k, npc) in self.root.get("npc").and_then(|v| v.as_table()).into_iter().flatten() {
            let Ok(oid) = k.parse() else { continue };
            for (row, path) in npc.get("timeline").and_then(|v| v.as_table()).into_iter().flatten() {
                if let (Ok(row), Some(path)) = (row.parse(), path.as_str()) {
                    out.insert((oid, row), path.to_string());
                }
            }
        }
        out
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

    /// Limit breaks have their own non-resident body clips, named by the end timelines.
    /// An assembled character has a separate index, so these come from the encounter's
    /// action table, not from the appearance. A figure can move between seats.
    pub(super) fn add_limit_break_clips(&self, anim: &mut AnimSpec, actions: impl Iterator<Item = u32>) {
        let race = xivsim_xivformats::chara_files::FALLBACK_RACE;
        let Some(base) = anim.skeletons.first() else { return };
        let source = format!("chara/human/{race}/skeleton/base/b0001/skl_{race}b0001.sklb");
        let borrowed = (base != &source).then_some(source);
        for id in actions {
            let Some(name) = self.table("action", &id.to_string())
                .and_then(|row| row.get("tmb_end")).and_then(|v| v.as_str())
                .and_then(|p| p.strip_prefix("chara/action/limitbreak/"))
                .and_then(|p| p.strip_suffix(".tmb"))
                .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
            else { continue };
            let suffix = format!("/bt_common/limitbreak/{name}.pap");
            if !anim.paps.iter().any(|(path, _)| path.ends_with(&suffix)) {
                anim.paps.push((format!("chara/human/{race}/animation/a0001{suffix}"), borrowed.clone()));
            }
        }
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

    /// `[motion_attach.action."<id>"]` of the base index (`start` / `end`): the attach bytes of the timeline rows of the player actions
    /// the pack declares (`[[action]]` of `pack.toml`; `collect players`). Empty for a pack collected before the table.
    pub fn action_attach(&self) -> BTreeMap<u32, (Option<u8>, Option<u8>)> {
        let Some(t) = self.root.get("motion_attach").and_then(|m| m.get("action")).and_then(|v| v.as_table()) else { return BTreeMap::new() };
        let byte = |t: &toml::Table, k: &str| t.get(k).and_then(|v| v.as_integer()).and_then(|i| u8::try_from(i).ok());
        t.iter().filter_map(|(k, v)| Some((k.parse().ok()?, (byte(v.as_table()?, "start"), byte(v.as_table()?, "end"))))).collect()
    }

    /// `[motion_attach.<stance>]` of the base index: state name -> the byte of the row's `ActionTimeline` at `+0xf` (1 drawn,
    /// 2 sheathed: the weapons' attach state at the start of the timeline). Empty for a pack collected before the table.
    pub fn motion_attach(&self, stance: &str) -> BTreeMap<String, u8> {
        let Some(t) = self.root.get("motion_attach").and_then(|m| m.get(stance)).and_then(|v| v.as_table()) else { return BTreeMap::new() };
        t.iter().filter_map(|(k, v)| Some((k.clone(), u8::try_from(v.as_integer()?).ok()?))).collect()
    }

    /// `[model_state."<row>"]` of the index (the game's `ModelState` sheet, written by `tools/collect`): state number -> (type, key of the
    /// `ActionTimeline` row whose clip the state plays, `idle_sp/idle_sp_1`). Type 1 = that clip replaces the rest, type 2 = it plays in
    /// a loop. Empty for a pack collected before the table (no state is shown, the normal rest plays).
    pub fn model_states(&self) -> BTreeMap<u16, (u8, String)> {
        let Some(t) = self.root.get("model_state").and_then(|v| v.as_table()) else { return BTreeMap::new() };
        t.iter()
            .filter_map(|(k, v)| {
                let v = v.as_table()?;
                let ty = u8::try_from(v.get("type")?.as_integer()?).ok()?;
                Some((k.parse().ok()?, (ty, v.get("timeline")?.as_str()?.to_string())))
            })
            .collect()
    }

    pub(super) fn model_state_entries(&self) -> BTreeMap<(u32, u16), ModelStateEntry> {
        let Some(npcs) = self.root.get("npc").and_then(|v| v.as_table()) else { return BTreeMap::new() };
        let mut entries = BTreeMap::new();
        for (oid, npc) in npcs {
            let Ok(oid) = oid.parse() else { continue };
            let Some(rows) = npc.get("model_state_entry").and_then(|v| v.as_array()) else { continue };
            entries.extend(rows.iter().filter_map(|row| {
                let state = u16::try_from(row.get("state")?.as_integer()?).ok()?;
                let pap = row.get("pap")?.as_str()?;
                let clip = row.get("clip")?.as_str()?;
                (state != 0 && !pap.is_empty() && !clip.is_empty())
                    .then(|| ((oid, state), ModelStateEntry { pap: pap.to_owned(), clip: clip.to_owned() }))
            }));
        }
        entries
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

    /// A dressed human NPC (`kind = "human"`, docs/tech/collect.md "PNJ humains"): every `[[npc."<oid>".part]]` that has a
    /// model (body, face, hair, equipment) on the one skeleton list of the race. Each part keeps its own IMC attribute
    /// mask. Weapons are parts too, drawn rigidly on the attach bone of the race's `.atch` (`HeldSpec`).
    pub(super) fn human_spec(&self, oid: u32, t: &toml::Table) -> Result<Spec, String> {
        let parts: Vec<&toml::Table> = t.get("part").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|v| v.as_table()).collect();
        let slot_of = |p: &toml::Table| p.get("slot").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let kind_of = |p: &toml::Table| p.get("kind").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let set_of = |slot: &str| {
            parts
                .iter()
                .find(|p| kind_of(p) == "equipment" && slot_of(p) == slot)
                .and_then(|p| p.get("set").and_then(|v| v.as_integer()))
                .unwrap_or(0) as u32
        };
        // a slot draws one model: the piece worn in it where there is one, the body's own model otherwise (rule of the public
        // XIViewer `character` module). The collected body model (`b0001` `top`) is the body slot's: a worn body piece replaces it.
        let body_replaced = parts.iter().any(|p| kind_of(p) == "equipment" && slot_of(p) == "body" && p.get("mdl").is_some());
        let kept: Vec<&toml::Table> = parts.iter().copied().filter(|p| !(body_replaced && kind_of(p) == "body")).collect();
        let PartsGathered { mdl, slots, from, masks: part_masks, dyes: part_dyes, materials, held: held_parts } = gather_parts(&kept);
        if mdl.is_empty() {
            return Err("no part with a model listed".into());
        }
        let race = t.get("race").and_then(|v| v.as_str()).unwrap_or("?");
        let skeletons = strs(t.get("skeleton"));
        let anim = if skeletons.is_empty() {
            None
        } else {
            // the race's own paps are made for its base skeleton; the borrowed ones for the fallback race's (as for players)
            let fb_skel = t
                .get("pap_fallback_race")
                .and_then(|v| v.as_str())
                .and_then(|r| self.table("race", r))
                .and_then(|r| strs(r.get("skeletons")).into_iter().next());
            let mut paps: Vec<(String, Option<String>)> = strs(t.get("pap_resident")).into_iter().map(|p| (p, None)).collect();
            paps.extend(strs(t.get("pap_fallback")).into_iter().map(|p| (p, fb_skel.clone())));
            Some(AnimSpec { skeletons, paps, overlay: Vec::new(), weapons: None, weapon_rigs: Vec::new() })
        };
        // body deformation: the wearer's race and the file that holds the deformers (collect: `deformer`)
        let deform = match (t.get("deformer").and_then(|v| v.as_str()), race_number(race)) {
            (Some(pbd), Some(to)) => Some(DeformSpec { pbd: pbd.to_string(), to, from }),
            _ => None,
        };
        let customize = t.get("bnpc_customize").and_then(|v| v.as_integer()).unwrap_or(0);
        let worn = t.get("equipment_parameter").and_then(|v| v.as_str()).map(|eqp| WornSpec {
            eqp: eqp.to_string(),
            race: t.get("customize").and_then(|c| c.get("Race")).and_then(|v| v.as_integer()).unwrap_or(0) as u8,
            body: set_of("body"),
            legs: set_of("legs"),
            hands: set_of("hands"),
            feet: set_of("feet"),
            head: set_of("head"),
        });
        // customise colours: `[npc.customize]` indices into the palettes of the `color_table` file (`human.cmp`)
        let cust = t.get("customize").and_then(|v| v.as_table());
        let col = |k: &str| cust.and_then(|c| c.get(k)).and_then(|v| v.as_integer());
        let facial_features = col("FacialFeature").and_then(|value| u8::try_from(value).ok());
        let mut hide_attributes = strs(t.get("hide_attributes"));
        if let Some(features) = facial_features {
            // Collected NPCs can supply the feature byte without a list of hidden submeshes.
            for name in hidden_facial_features(features) {
                if !hide_attributes.contains(&name) {
                    hide_attributes.push(name);
                }
            }
        }
        let colors = match (t.get("color_table").and_then(|v| v.as_str()), col("Tribe"), col("Gender")) {
            (Some(cmp), Some(tribe), Some(gender)) => Some(ColorSpec {
                cmp: cmp.to_string(),
                tribe: tribe as u8,
                gender: gender as u8,
                skin: col("SkinColor").unwrap_or(0) as u8,
                hair: col("HairColor").unwrap_or(0) as u8,
                highlight: (col("HairHighlight").unwrap_or(0) != 0).then(|| col("HairHighlightColor").unwrap_or(0) as u8),
                eyes: col("EyeColor").unwrap_or(0) as u8,
                lip: col("LipColor").unwrap_or(0) as u8,
                feature: col("FacialFeatureColor").unwrap_or(0) as u8,
                // a character file gives each eye its own colour (`eyes_by_side`); a collected NPC keeps one colour for both
                eyes_right: t.get("eyes_by_side").and_then(|v| v.as_bool()).filter(|b| *b).and_then(|_| col("EyeHeterochromia")).map(|v| v as u8),
                paint: (col("FacePaint").unwrap_or(0) & 0x7F) as u8,
                paint_color: col("FacePaintColor").unwrap_or(0) as u8,
                paint_reversed: col("FacePaint").unwrap_or(0) & 0x80 != 0,
                paint_decal: match col("FacePaint").unwrap_or(0) & 0x7F {
                    0 => String::new(),
                    n => format!("chara/common/texture/decal_face/_decal_{n}.tex"),
                },
                race: col("Race").unwrap_or(0) as u8,
                face: col("Face").unwrap_or(0) as u8,
                facial_feature: facial_features.unwrap_or(0),
                mouth: col("Mouth").map(|v| v as u8),
                // the 8.0 bytes 26..55 (`Ext26`..`Ext55`), present only when the figure takes the extended branch
                ext: xivsim_xivformats::chara_ext::bytes_from_columns(col),
                // byte 21 (`BustOrTone1` in the index's columns)
                // (given to races 1 and 5 only: it is `HumanColors::muscle`'s input, and the others take nothing from it)
                muscle_size: col("BustOrTone1").filter(|_| matches!(col("Race"), Some(1 | 5))).map(|v| v as u8),
                // `[npc.direct_colors]`: colours the shaders take as they are (a character made from a Meddle export)
                direct: t.get("direct_colors").and_then(|v| v.as_table()).map(|d| {
                    let v = |k: &str| -> Vec<f32> { d.get(k).and_then(|x| x.as_array()).into_iter().flatten().filter_map(|x| x.as_float().or_else(|| x.as_integer().map(|i| i as f64))).map(|x| x as f32).collect() };
                    let c3 = |k: &str| <[f32; 3]>::try_from(v(k)).ok();
                    let c4 = |k: &str| <[f32; 4]>::try_from(v(k)).ok();
                    xivsim_xivformats::chara::DirectColors { skin: c3("skin"), lip: c4("lip"), hair: c3("hair"), highlight: c3("highlight"), feature: c3("feature"), eye_left: c3("eye_left"), eye_right: c3("eye_right"), paint: c4("paint") }
                }),
            }),
            _ => None,
        };
        // weapons: state 0 (drawn) of the race's attach table. Which state the game shows for these NPCs is not established
        // (the players' rule reads the action timeline's start-attach byte): OPEN, docs/tech/render-models.md "Humains"
        let held = held_spec(t, &held_parts);
        // dyes: only when a part carries one (the collected NPCs carry none: their specs stay as they were)
        let dyed = part_dyes.iter().any(|d| *d != [0, 0]);
        // bone tweaks of a figure made from a character file: the chest scale, a toggled visor (docs/tech/chara-import.md section 7, 12)
        let floats = |k: &str| -> Vec<f32> { t.get(k).and_then(|v| v.as_array()).into_iter().flatten().filter_map(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64))).map(|x| x as f32).collect() };
        let mut joint_tweaks = Vec::new();
        if let [x, y, z] = floats("bust_scale")[..] {
            for bone in ["j_mune_l", "j_mune_r"] {
                joint_tweaks.push(JointTweak { bone: bone.into(), kind: JointTweakKind::Scale(bevy::math::Vec3::new(x, y, z)) });
            }
        }
        if let [s] = floats("ear_scale")[..] {
            for bone in ["j_mimi_l", "j_mimi_r"] {
                joint_tweaks.push(JointTweak { bone: bone.into(), kind: JointTweakKind::Scale(bevy::math::Vec3::new(s, 1.0, 1.0)) });
            }
        }
        if let [s, all] = floats("tail_scale")[..] {
            let scale = if all > 0.5 { bevy::math::Vec3::splat(s) } else { bevy::math::Vec3::new(s, 1.0, 1.0) };
            joint_tweaks.push(JointTweak { bone: "n_sippo_b".into(), kind: JointTweakKind::LerpFromParent { s, scale } });
        }
        for (bone, deg) in ["j_ex_met_va", "j_ex_met_vb", "j_ex_met_vc"].into_iter().zip(floats("visor_degrees")) {
            if deg != 0.0 {
                joint_tweaks.push(JointTweak { bone: bone.into(), kind: JointTweakKind::RotateZ(deg.to_radians()) });
            }
        }
        Ok(Spec::Monster(MonsterSpec {
            joint_tweaks,
            hide_attributes,
            part_slots: slots,
            part_dyes: if dyed { part_dyes } else { Vec::new() },
            dye_templates: if dyed { strs(t.get("dye_templates")) } else { Vec::new() },
            worn,
            colors,
            name: format!("human {race} customize {customize} ({} parts, {} weapons held)", mdl.len(), held_parts.len()),
            held,
            mdl,
            materials,
            part_attribute_masks: part_masks,
            deform,
            scale: t.get("scale").and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64))).unwrap_or(1.0) as f32,
            anim,
            hide_body: !self.drawn(oid),
            // the face's shape keys the appearance bytes turn on (docs/tech/chara-import.md section 11.8); a collected NPC has the same bytes
            face_shapes: xivsim_xivformats::face_shapes::from_columns(col),
            ..Default::default()
        }))
    }

    /// What decides the job a dressed human is shown with (docs/tech/pack-format.md section 11): the job its look forces (`job`, a
    /// `ClassJob` abbreviation) and the model (`set`, weapon type) of its main-hand weapon.
    pub fn job_sources(&self, oid: u32) -> (Option<String>, Option<(u16, u16)>) {
        let Some(t) = self.table("npc", &oid.to_string()) else { return (None, None) };
        let forced = t.get("job").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(String::from);
        let main = t.get("part").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|v| v.as_table()).find(|p| {
            p.get("kind").and_then(|v| v.as_str()) == Some("weapon") && p.get("slot").and_then(|v| v.as_str()) == Some("main_hand")
        });
        let model = main.and_then(|p| {
            let int = |k: &str| p.get(k).and_then(|v| v.as_integer()).and_then(|i| u16::try_from(i).ok());
            Some((int("set")?, int("type")?))
        });
        (forced, model)
    }

    /// The looped effects of the worn pieces of a dressed human (docs/tech/chara-import.md section 32): each `[[npc.part]]` that names
    /// its effect (`vfx`, what the assembler writes) or only its `.imc` id (`imc_vfx_id`, what the collector writes: the file is then
    /// the one the rule of `chara_files` names). Empty for any other model.
    pub fn gear_fx(&self, key: &ModelKey) -> Vec<GearFx> {
        use xivsim_xivformats::chara_files::{piece_vfx_path, weapon_vfx_path};
        let Some(t) = key.npc_oid().and_then(|oid| self.table("npc", &oid.to_string())) else { return Vec::new() };
        if t.get("kind").and_then(|v| v.as_str()) != Some("human") {
            return Vec::new();
        }
        let mut out = Vec::new();
        for p in t.get("part").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|v| v.as_table()) {
            let int = |k: &str| p.get(k).and_then(|v| v.as_integer()).map(|i| i as u32);
            let (kind, slot) = (p.get("kind").and_then(|v| v.as_str()).unwrap_or(""), p.get("slot").and_then(|v| v.as_str()).unwrap_or(""));
            let id = int("imc_vfx_id").unwrap_or(0).min(255) as u8;
            let derived = match (kind, int("set"), int("type")) {
                _ if id == 0 => None,
                ("weapon", Some(set), Some(ty)) => Some(weapon_vfx_path(set, ty, id)),
                ("equipment", Some(set), _) => Some(piece_vfx_path("equipment", 'e', set, id)),
                ("accessory", Some(set), _) => Some(piece_vfx_path("accessory", 'a', set, id)),
                _ => None,
            };
            let Some(path) = p.get("vfx").and_then(|v| v.as_str()).map(String::from).or(derived) else { continue };
            let weapon = (kind == "weapon").then(|| (int("set").unwrap_or(0), slot == "off_hand"));
            out.push(GearFx { path, slot: slot.to_string(), weapon });
        }
        out
    }

    pub fn spec(&self, pack: &Pack, key: &ModelKey) -> Result<Spec, String> {
        let _ = pack;
        self.spec_of(key)
    }

    /// The spec of a model key, from the index alone (the pack is not read).
    pub(super) fn spec_of(&self, key: &ModelKey) -> Result<Spec, String> {
        match key {
            ModelKey::NpcAs { oid, status, param } => {
                // the NPC's own entry (skeleton, paps, scale) with the model files of the Transformation row
                let Spec::Monster(mut m) = self.spec_of(&ModelKey::Npc(*oid))? else { return Err("not a monster".into()) };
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
                if kind == "human" {
                    return self.human_spec(*oid, t);
                }
                if kind != "monster" && kind != "demihuman" {
                    let note = t.get("note").and_then(|v| v.as_str()).unwrap_or("");
                    return Err(format!("kind {kind:?} has no character model {note}"));
                }
                // models.toml draw = false: the game does not draw this body mesh (its look is its model effect);
                // the model still loads, hidden, for its joints (bone-bound effects, docs/tech/animation.md)
                let hide_body = !self.drawn(*oid);
                if strs(t.get("mdl")).is_empty() {
                    return Err("no mdl listed".into());
                }
                // the `[[npc.part]]` of the pack (same keys as a dressed human's): the armour of its NpcEquip row (`equipment`: one set and
                // variant per slot, each with its own IMC mask, materials and dyes) and its weapons (drawn on the attach bone of the model's
                // `.atch`). Armour present = the model is those pieces, not the ModelChara base set; a pack collected before them has none.
                let listed: Vec<&toml::Table> = t.get("part").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|v| v.as_table()).collect();
                let worn = listed.iter().any(|p| p.get("kind").and_then(|v| v.as_str()) == Some("equipment") && p.get("mdl").is_some());
                let wanted: Vec<&toml::Table> = listed
                    .into_iter()
                    .filter(|p| match p.get("kind").and_then(|v| v.as_str()) {
                        Some("weapon") => t.get("attach_types").is_some(),   // a weapon nothing places is not drawn
                        Some("equipment") => worn,
                        _ => false,
                    })
                    .collect();
                let (mut mdl, attribute_mask, mut materials) = match worn {
                    true => (Vec::new(), None, Vec::new()),
                    false => (strs(t.get("mdl")), t.get("imc_attribute_mask").and_then(|v| v.as_integer()).map(|m| m as u16), strs(t.get("materials"))),
                };
                let body_parts = mdl.len();
                let g = gather_parts(&wanted);
                let held = held_spec(t, &g.held.iter().map(|h| (h.0 + body_parts, h.1, h.2)).collect::<Vec<_>>());
                let (mut part_slots, mut part_masks, mut part_dyes) = (g.slots, g.masks, g.dyes);
                mdl.extend(g.mdl);
                for m in g.materials {
                    if !materials.contains(&m) {
                        materials.push(m);
                    }
                }
                if held.is_some() || worn {
                    // per-part tables aligned with `mdl`: the body parts keep the model's mask, no slot, no dye
                    part_slots.splice(0..0, std::iter::repeat_n(String::new(), body_parts));
                    part_masks.splice(0..0, std::iter::repeat_n(attribute_mask, body_parts));
                    part_dyes.splice(0..0, std::iter::repeat_n([0u8, 0u8], body_parts));
                } else {
                    (mdl.truncate(body_parts), part_slots.clear(), part_masks.clear(), part_dyes.clear());
                    materials = strs(t.get("materials"));
                }
                let dyed = part_dyes.iter().any(|d| *d != [0, 0]);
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
                    materials,
                    attribute_mask,
                    part_attribute_masks: part_masks,
                    part_slots,
                    part_dyes: if dyed { part_dyes } else { Vec::new() },
                    dye_templates: if dyed { strs(t.get("dye_templates")) } else { Vec::new() },
                    worn: None,
                    colors: None,
                    held,
                    deform: None,
                    // optional (generic schema extension, see docs/tech/render-models.md): attributes the game hides
                    hide_attributes: strs(t.get("hide_attributes")),
                    scale: t.get("scale").and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64))).unwrap_or(1.0) as f32,
                    anim,
                    hide_body,
                    emissive_color: self.emissive(*oid),
                    joint_tweaks: Vec::new(),
                    face_shapes: Vec::new(),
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
    fn limit_break_clips_follow_the_pack_and_retarget_only_borrowed_animations() {
        let ix = GameIndex::from_root(toml::from_str(r#"
            [action."10"]
            tmb_end = "chara/action/limitbreak/lbk_test.tmb"
            [action."11"]
            tmb_end = "chara/action/limitbreak/../invalid.tmb"
        "#).unwrap());
        let source = "chara/human/c0101/skeleton/base/b0001/skl_c0101b0001.sklb";
        for (base, expected) in [(source, None), ("another.sklb", Some(source))] {
            let mut anim = AnimSpec { skeletons: vec![base.into()], ..Default::default() };
            ix.add_limit_break_clips(&mut anim, [10, 10, 11, 12].into_iter());
            assert_eq!(anim.paps.len(), 1);
            assert_eq!(anim.paps[0].0, "chara/human/c0101/animation/a0001/bt_common/limitbreak/lbk_test.pap");
            assert_eq!(anim.paps[0].1.as_deref(), expected);
        }
    }

    /// The 14 demi-human NPCs of DSR (docs/tech/animation.md, "Repos des demi-humains"): the `bt_common` resident paps hold no clip, the rest comes
    /// from the weapon stance folder `anim_folder` (`bt_<main>_<off>`), whose `resident/idle.pap` is listed among their paps; a monster entry has none.
    #[test]
    fn dsr_demihumans_list_the_idle_of_their_weapon_stance() {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/dsr/game/index.toml")).unwrap();
        let ix = GameIndex::from_root(toml::from_str(&text).unwrap());
        for oid in [12592, 12601, 12602, 12603, 12604, 12611, 12632, 12633, 12634, 12635, 12636, 12637, 12638, 12639] {
            let t = ix.table("npc", &oid.to_string()).unwrap_or_else(|| panic!("npc {oid}"));
            assert_eq!(t.get("kind").and_then(|v| v.as_str()), Some("demihuman"));
            let folder = t.get("anim_folder").and_then(|v| v.as_str()).unwrap_or_else(|| panic!("npc {oid}: no anim_folder"));
            let model = t.get("model").and_then(|v| v.as_str()).unwrap();
            let idle = format!("chara/demihuman/{model}/animation/a0001/{folder}/resident/idle.pap");
            assert!(strs(t.get("pap_resident")).contains(&idle), "npc {oid}: {idle} not listed");
            // with the game files of the pack at hand (they are not in git): the battle idle is in that pap
            let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/dsr/game").join(&idle);
            if let Ok(bytes) = std::fs::read(&file) {
                let pap = xivsim_xivformats::pap::PapFile::parse(&bytes).unwrap();
                assert!(pap.animation("cbbm_id0").is_some(), "npc {oid}: no cbbm_id0 in {idle}");
            }
        }
        for (_, t) in ix.root.get("npc").and_then(|v| v.as_table()).unwrap() {
            if t.get("kind").and_then(|v| v.as_str()) == Some("monster") {
                assert!(t.get("anim_folder").is_none());
            }
        }
    }

    /// The armour of a DSR demi-human is the equipment set and variant of each slot of its NpcEquip row, not the ModelChara base set: the
    /// robe of Charibert (set 4 in head and body, legs of set 1 variant 10), a knight's variant 3, Thordan's body piece alone (his model has no
    /// other piece). Each part keeps the materials of its own variant and its own IMC mask; the weapons come after the armour.
    #[test]
    fn dsr_demihumans_wear_the_equipment_of_their_npc_equip_row() {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/dsr/game/index.toml")).unwrap();
        let ix = GameIndex::from_root(toml::from_str(&text).unwrap());
        let Spec::Monster(chari) = ix.spec_of(&ModelKey::Npc(12603)).unwrap() else { panic!("not a monster") };
        let files: Vec<&str> = chari.mdl.iter().map(|m| m.rsplit('/').next().unwrap()).collect();
        assert_eq!(files, ["d1054e0004_met.mdl", "d1054e0004_top.mdl", "d1054e0001_dwn.mdl", "w1001b0014.mdl"]);
        assert_eq!(chari.part_slots, ["head", "body", "legs", "main_hand"]);
        assert_eq!(chari.part_attribute_masks[2], Some(1022), "the legs' own imc entry (variant 10), not the base set's");
        assert!(chari.materials.iter().any(|m| m.ends_with("e0001/material/v0010/mt_d1054e0001_dwn_a.mtrl")));
        assert!(chari.materials.iter().any(|m| m.ends_with("e0004/material/v0001/mt_d1054e0004_top_a.mtrl")));
        assert!(chari.held.is_some_and(|h| h.parts == vec![(3, 1001, false)]), "the staff keeps its place after the three armour parts");
        let Spec::Monster(knight) = ix.spec_of(&ModelKey::Npc(12632)).unwrap() else { panic!("not a monster") };
        assert!(knight.materials.iter().any(|m| m.ends_with("e0001/material/v0003/mt_d1054e0001_top_a.mtrl")));
        let Spec::Monster(other) = ix.spec_of(&ModelKey::Npc(12601)).unwrap() else { panic!("not a monster") };
        assert!(other.materials.iter().any(|m| m.ends_with("e0001/material/v0002/mt_d1054e0001_top_a.mtrl")), "the same model file, another variant");
        let Spec::Monster(thordan) = ix.spec_of(&ModelKey::Npc(12604)).unwrap() else { panic!("not a monster") };
        assert_eq!(thordan.part_slots[0], "body");
        assert!(thordan.mdl[0].ends_with("d1053e0001_top.mdl") && !thordan.mdl.iter().any(|m| m.contains("_met")));
    }

    /// The effects of worn pieces (docs/tech/chara-import.md section 32): a part that names its file keeps it, one that only has the `.imc` id
    /// gets the path of the rule, one without an id has none; a weapon says its set and hand, a piece of the body none.
    #[test]
    fn gear_effects_come_from_the_parts_of_a_human() {
        let root: toml::Table = toml::from_str(
            r#"
[npc."5"]
kind = "human"
[[npc."5".part]]
slot = "main_hand"
kind = "weapon"
set = 401
type = 96
imc_vfx_id = 1
vfx = "chara/weapon/w0401/obj/body/b0096/vfx/eff/vw0001.avfx"
[[npc."5".part]]
slot = "off_hand"
kind = "weapon"
set = 101
type = 9
imc_vfx_id = 2
[[npc."5".part]]
slot = "body"
kind = "equipment"
set = 15
imc_vfx_id = 3
[[npc."5".part]]
slot = "legs"
kind = "equipment"
set = 15
[npc."6"]
kind = "monster"
"#,
        )
        .unwrap();
        let ix = GameIndex::from_root(root);
        let g = ix.gear_fx(&ModelKey::Npc(5));
        let seen: Vec<(&str, &str, Option<(u32, bool)>)> = g.iter().map(|g| (g.slot.as_str(), g.path.as_str(), g.weapon)).collect();
        assert_eq!(
            seen,
            vec![
                ("main_hand", "chara/weapon/w0401/obj/body/b0096/vfx/eff/vw0001.avfx", Some((401, false))),
                ("off_hand", "chara/weapon/w0101/obj/body/b0009/vfx/eff/vw0002.avfx", Some((101, true))),
                ("body", "chara/equipment/e0015/vfx/eff/ve0003.avfx", None),
            ]
        );
        assert!(ix.gear_fx(&ModelKey::Npc(6)).is_empty() && ix.gear_fx(&ModelKey::Npc(7)).is_empty());
    }

    #[test]
    fn a_human_npc_loads_every_part_and_holds_its_weapons() {
        let root: toml::Table = toml::from_str(
            r#"
[npc."13117"]
kind = "human"
race = "c0501"
bnpc_customize = 327
deformer = "chara/xls/bonedeformer/human.pbd"
color_table = "human.cmp"
atch = "c0501.atch"
attach_types = "attach.wtd"
skeleton = ["a.sklb"]
pap_resident = ["idle.pap", "original.pap"]
pap_fallback = ["move_b.pap", "ded.pap"]
pap_fallback_race = "c0101"
[npc."13117".customize]
Tribe = 3
Gender = 0
SkinColor = 5
HairColor = 154
HairHighlight = 1
HairHighlightColor = 25
EyeColor = 146
LipColor = 0
FacialFeatureColor = 6
[[npc."13117".part]]
kind = "body"
mdl = "body.mdl"
race_code = "c0101"
materials = ["m1.mtrl"]
[[npc."13117".part]]
kind = "equipment"
mdl = "top.mdl"
race_code = "c0101"
imc_attribute_mask = 1023
materials = ["m2.mtrl", "m1.mtrl"]
[[npc."13117".part]]
kind = "weapon"
mdl = "sword.mdl"
race_code = "w0202"
set = 202
slot = "main_hand"
[race.c0101]
skeletons = ["base101.sklb"]
"#,
        )
        .unwrap();
        let ix = GameIndex { root, rules: toml::Table::new() };
        let t = ix.table("npc", "13117").unwrap();
        let Spec::Monster(m) = ix.human_spec(13117, t).unwrap() else { panic!("not a monster spec") };
        assert_eq!(m.mdl, vec!["body.mdl", "top.mdl", "sword.mdl"]);
        assert_eq!(m.materials, vec!["m1.mtrl", "m2.mtrl"]);
        assert_eq!(m.part_attribute_masks, vec![None, Some(1023), None]);
        let h = m.held.unwrap();
        assert_eq!((h.attach_types.as_str(), h.atch.as_str(), h.state, h.parts.clone()), ("attach.wtd", "c0501.atch", 0, vec![(2, 202, false)]));
        assert!(h.rigs.is_empty(), "an NPC keeps rigid weapons unless the index asks for the rest pose");
        let mut with_rest = ix.root.clone();
        with_rest["npc"]["13117"].as_table_mut().unwrap().insert("weapon_rest".into(), toml::Value::Boolean(true));
        let ix2 = GameIndex { root: with_rest, rules: toml::Table::new() };
        let Spec::Monster(m2) = ix2.human_spec(13117, ix2.table("npc", "13117").unwrap()).unwrap() else { panic!("not a monster spec") };
        let rig = &m2.held.unwrap().rigs[0];
        assert_eq!((rig.set, rig.skeleton.as_str()), (202, "chara/weapon/w0202/skeleton/base/b0001/skl_w0202b0001.sklb"));
        assert_eq!(rig.pap.as_deref(), Some("chara/weapon/w0202/animation/a0001/wp_common/resident/weapon.pap"));
        let c = m.colors.unwrap();
        assert_eq!((c.cmp.as_str(), c.tribe, c.gender, c.skin, c.hair, c.highlight, c.eyes, c.lip, c.feature), ("human.cmp", 3, 0, 5, 154, Some(25), 146, 0, 6));
        let d = m.deform.unwrap();
        assert_eq!((d.to, d.from), (501, vec![Some(101), Some(101), None]));
        let a = m.anim.unwrap();
        assert_eq!(a.paps, vec![
            ("idle.pap".to_string(), None),
            ("original.pap".to_string(), None),
            ("move_b.pap".to_string(), Some("base101.sklb".to_string())),
            ("ded.pap".to_string(), Some("base101.sklb".to_string())),
        ]);
        assert!(ix.human_spec(1, &toml::Table::new()).is_err());
    }

    #[test]
    fn a_human_face_takes_its_feature_mask_from_customize() {
        use xivsim_xivformats::imc::submesh_filter;

        let ix = index("");
        let mut human: toml::Table = toml::from_str(
            r#"
hide_attributes = ["atr_vsr", "atr_fv_a"]
[customize]
FacePaint = 0
[[part]]
kind = "face"
slot = "face"
mdl = "face.mdl"
"#,
        )
        .unwrap();
        let attrs = ["atr_fv_c", "atr_fv_a", "atr_fv_g", "atr_fv_f", "atr_vsr"].map(String::from);
        let cases = [
            (None, [true, false, true, true, false]),
            (Some(0), [false; 5]),
            (Some(0x60), [false, false, true, true, false]),
        ];
        for (features, expected) in cases {
            if let Some(features) = features {
                human["customize"].as_table_mut().unwrap().insert("FacialFeature".into(), toml::Value::Integer(features));
            }
            let Spec::Monster(spec) = ix.human_spec(1, &human).unwrap() else { panic!("not a human spec") };
            let hidden: Vec<&str> = spec.hide_attributes.iter().map(String::as_str).collect();
            assert_eq!(hidden.iter().filter(|&&name| name == "atr_fv_a").count(), 1);
            let keep = submesh_filter(&attrs, u16::MAX, &hidden);
            assert_eq!([0, 1, 2, 3, 4].map(|bit| keep(1 << bit)), expected);
            assert!(keep(0));
        }
    }

    #[test]
    fn a_worn_body_piece_replaces_the_body_model_and_the_sets_go_to_the_loader() {
        let root: toml::Table = toml::from_str(
            r#"
[npc."1"]
kind = "human"
race = "c0501"
equipment_parameter = "chara/xls/equipmentparameter/equipmentparameter.eqp"
[npc."1".customize]
Race = 2
[[npc."1".part]]
slot = "body"
kind = "body"
mdl = "body.mdl"
[[npc."1".part]]
slot = "hair"
kind = "hair"
mdl = "hair.mdl"
[[npc."1".part]]
slot = "body"
kind = "equipment"
set = 15
mdl = "top.mdl"
[[npc."1".part]]
slot = "head"
kind = "equipment"
set = 9105
mdl = "met.mdl"
"#,
        )
        .unwrap();
        let ix = GameIndex { root, rules: toml::Table::new() };
        let Spec::Monster(m) = ix.human_spec(1, ix.table("npc", "1").unwrap()).unwrap() else { panic!("not a monster spec") };
        assert_eq!(m.mdl, vec!["hair.mdl", "top.mdl", "met.mdl"]);
        assert_eq!(m.part_slots, vec!["hair", "body", "head"]);
        let w = m.worn.unwrap();
        assert_eq!((w.race, w.body, w.head, w.legs), (2, 15, 9105, 0));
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
