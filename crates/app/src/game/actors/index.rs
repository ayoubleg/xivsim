//! Which model for which entity, from the pack only (never from the fight's name): `game/index.toml`
//! (`[npc."<oid>"]`: kind, mdl, materials, scale, imc attribute mask; `[player."<folder>"]`: export folder and source)
//! and `party.toml` (`[role.<slot>] player = "<folder>"`).

use std::collections::BTreeMap;

use xivsim_pack::Pack;
use xivsim_render::model::anim::{WeaponRigSpec, WeaponSpec};
use xivsim_render::model::{JointTweak, JointTweakKind};
use xivsim_render::model::load::{AnimSpec, ColorSpec, DeformSpec, HeldSpec, MonsterSpec, PlayerSpec, WornSpec};
use xivsim_sim_core::Slot;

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
    #[cfg(not(target_arch = "wasm32"))]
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
        let mut mdl = Vec::new();
        let mut part_masks = Vec::new();
        let mut from = Vec::new();
        let mut part_dyes: Vec<[u8; 2]> = Vec::new();
        let mut materials: Vec<String> = Vec::new();
        let mut held_parts: Vec<(usize, u32, bool)> = Vec::new();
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
        let mut slots = Vec::new();
        for &p in &parts {
            let Some(path) = p.get("mdl").and_then(|v| v.as_str()) else { continue };
            if body_replaced && kind_of(p) == "body" {
                continue;
            }
            if kind_of(p) == "weapon" {
                // held: drawn on the attach bone of the race's `.atch` (render `HeldSpec`); the slot says which hand
                held_parts.push((mdl.len(), p.get("set").and_then(|v| v.as_integer()).unwrap_or(0) as u32, slot_of(p) == "off_hand"));
            }
            slots.push(slot_of(p));
            mdl.push(path.to_string());
            from.push(p.get("race_code").and_then(|v| v.as_str()).and_then(race_number));
            part_masks.push(p.get("imc_attribute_mask").and_then(|v| v.as_integer()).map(|m| m as u16));
            let dye = |k: &str| p.get(k).and_then(|v| v.as_integer()).unwrap_or(0).clamp(0, 255) as u8;
            part_dyes.push([dye("dye"), dye("dye2")]);
            for m in strs(p.get("materials")) {
                if !materials.contains(&m) {
                    materials.push(m);
                }
            }
        }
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
                // the 8.0 bytes 26..55 (`Ext26`..`Ext55`), present only when the figure takes the extended branch
                ext: xivsim_xivformats::chara_ext::bytes_from_columns(col),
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
        let held = match (t.get("attach_types").and_then(|v| v.as_str()), held_parts.is_empty()) {
            (Some(types), false) => Some(HeldSpec {
                attach_types: types.to_string(),
                atch: t.get("atch").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                state: 0,
                parts: held_parts.clone(),
                // `weapon_rest`: dressed by their own skeleton, posed by `cbbw_id0` frame 0 (the assembled players; the NPCs keep rigid weapons)
                rigs: if t.get("weapon_rest").and_then(|v| v.as_bool()).unwrap_or(false) {
                    let mut sets: Vec<u32> = held_parts.iter().map(|p| p.1).collect();
                    sets.sort_unstable();
                    sets.dedup();
                    sets.into_iter().map(weapon_rig_spec).collect()
                } else {
                    Vec::new()
                },
            }),
            _ => None,
        };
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
        for (bone, deg) in ["j_ex_met_va", "j_ex_met_vb", "j_ex_met_vc"].into_iter().zip(floats("visor_degrees")) {
            if deg != 0.0 {
                joint_tweaks.push(JointTweak { bone: bone.into(), kind: JointTweakKind::RotateZ(deg.to_radians()) });
            }
        }
        Ok(Spec::Monster(MonsterSpec {
            joint_tweaks,
            hide_attributes: strs(t.get("hide_attributes")),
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
            ..Default::default()
        }))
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
                    part_attribute_masks: Vec::new(),
                    part_slots: Vec::new(),
                    part_dyes: Vec::new(),
                    dye_templates: Vec::new(),
                    worn: None,
                    colors: None,
                    held: None,
                    deform: None,
                    // optional (generic schema extension, see docs/tech/render-models.md): attributes the game hides
                    hide_attributes: strs(t.get("hide_attributes")),
                    scale: t.get("scale").and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64))).unwrap_or(1.0) as f32,
                    anim,
                    hide_body,
                    emissive_color: self.emissive(*oid),
                    joint_tweaks: Vec::new(),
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
pap_resident = ["idle.pap"]
pap_fallback = ["move_b.pap"]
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
        assert_eq!(a.paps, vec![("idle.pap".to_string(), None), ("move_b.pap".to_string(), Some("base101.sklb".to_string()))]);
        assert!(ix.human_spec(1, &toml::Table::new()).is_err());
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
