//! TOML schemas of 03 §3. Every table denies unknown keys (P011). Fields that a fight layer may override key by key
//! (ids.toml, party.toml, theme.toml) are optional here: each layer file is validated alone (with positions), then the
//! merged table is checked for the required keys.

use std::collections::BTreeMap;

use serde::Deserialize;

// ---------------------------------------------------------------------------------------------------------------------
// pack.toml (03 §3.1)
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PackManifest {
    /// pack format version (03 §6)
    pub format: u32,
    pub pack: PackSection,
    #[serde(default)]
    pub phase: Vec<PhaseSection>,
    /// chase rule of NPCs that have an aggro holder (sim-core `AggroDef`); engine defaults when absent
    #[serde(default)]
    pub aggro: Option<AggroSection>,
    /// player actions (sim-core `ActionDef`, R7)
    #[serde(default)]
    pub action: Vec<ActionSection>,
    /// role key -> action keys of that seat
    #[serde(default)]
    pub actions: BTreeMap<String, Vec<String>>,
    /// the pack's own options (R9)
    #[serde(default)]
    pub option: Vec<OptionSection>,
}

/// pack.toml [[option]] (R9): an option of this pack only.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OptionSection {
    pub id: String,
    /// i18n keys
    pub label: String,
    pub description: String,
    /// "aid", "display", ...
    pub category: String,
    /// "bool" (the only type so far)
    #[serde(rename = "type")]
    pub kind: String,
    pub default: toml::Value,
}

/// hp.toml (R8): expected-HP curves.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct HpToml {
    #[serde(default)]
    pub curve: BTreeMap<String, HpCurveToml>,
    /// gap requirements between two curves, checked at timeline entries
    #[serde(default)]
    pub gap: Vec<HpGapToml>,
}

/// hp.toml `[[gap]]`: `|hp(a) - hp(b)| <= at_most` at every entry calling `entry` (+ `offset` s), else `fail`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct HpGapToml {
    /// the two curve keys
    pub curves: [String; 2],
    pub entry: String,
    #[serde(default)]
    pub offset: f64,
    pub at_most: f64,
    /// i18n key of the fail (args: gap, a, b, max)
    pub fail: String,
    /// where the rule comes from (documentation only)
    #[serde(default)]
    pub source: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct HpCurveToml {
    /// ids.toml npc definition: the curve is attached at its spawn
    #[serde(default)]
    pub npc: Option<String>,
    /// automatic attachment only in this phase / for this script key
    #[serde(default)]
    pub phase: Option<String>,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub max_hp: Option<u64>,
    pub points: Vec<HpPointToml>,
    #[serde(default)]
    pub require: Vec<HpRequireToml>,
    /// where the numbers come from (documentation only)
    #[serde(default)]
    pub source: String,
}

/// One checkpoint: exactly one of `t`, `entry` or `at`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct HpPointToml {
    /// phase time, seconds
    #[serde(default)]
    pub t: Option<f64>,
    /// timeline call name (its `n`-th entry, 1-based, default 1) plus `offset` seconds
    #[serde(default)]
    pub entry: Option<String>,
    #[serde(default)]
    pub n: Option<u32>,
    #[serde(default)]
    pub offset: Option<f64>,
    /// "spawn" | "phase_end"
    #[serde(default)]
    pub at: Option<String>,
    pub hp: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct HpRequireToml {
    /// "remove"
    pub when: String,
    pub at_most: f64,
    /// i18n key of the fail
    pub fail: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ActionSection {
    pub key: String,
    /// game Action id
    pub id: u32,
    /// game Status id it applies
    pub status: u32,
    /// seconds
    pub duration: f64,
    /// seconds
    pub recast: f64,
    /// The effect identifier, validated when the pack is loaded.
    pub effect: String,
    /// Grant this action to seats with one of these party jobs. Appearance overrides are cosmetic.
    #[serde(default)]
    pub jobs: Vec<String>,
    /// Required for a limit break. Times are phase-relative, in seconds.
    #[serde(default)]
    pub window: Option<ActionWindow>,
    #[serde(default)]
    pub ground: Option<GroundTarget>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GroundTarget {
    pub range: u16,
    pub radius: u16,
    /// Measured delay to the action effect. The displayed cast time is `duration`.
    pub resolve: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ActionWindow {
    pub phase: String,
    pub from: f64,
    pub until: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AggroSection {
    /// yalms/s
    pub speed: f64,
    /// yalms between the hitbox edges when the NPC stops
    pub melee_gap: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PackSection {
    pub id: String,
    /// i18n key
    #[serde(default)]
    pub name: Option<String>,
    pub version: String,
    /// semver requirement on the script API version
    pub engine: String,
    /// Oldest sim version that can read the pack (x.y.z). Below it the sim refuses the pack with a clear message (P020);
    /// reserved to decided breaks. Absent: no threshold (docs/PACK_GUIDE.md, "Versions").
    #[serde(default)]
    pub engine_min: Option<String>,
    /// Sim version the pack is made for (x.y.z). Between `engine_min` and this version the pack plays in a degraded way
    /// (P022, a warning); from it on there is nothing to say. Absent: no threshold, and the check rules that appeared
    /// after 0.1.3 are warnings for this pack (`Pack::relax`).
    #[serde(default)]
    pub engine_best: Option<String>,
    #[serde(default)]
    pub base: Option<String>,
    #[serde(default)]
    pub territory: Option<u32>,
    /// level the content syncs the party to (ContentFinderCondition `ClassJobLevelSync`); the party list shows it as `Lv<n>`.
    /// Without it no level is shown.
    #[serde(default)]
    pub level: Option<u8>,
    #[serde(default)]
    pub default_strat: Option<String>,
    #[serde(default)]
    pub strats: Vec<String>,
    /// `"audio"`: a pack that holds sound files only, laid over a combat pack (docs/tech/pack-format.md, "Audio packs").
    /// Absent: a combat pack.
    #[serde(default)]
    pub kind: Option<String>,
    /// audio packs: id of the combat pack the sound belongs to
    #[serde(default, rename = "for")]
    pub for_pack: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PhaseSection {
    pub id: String,
    pub dir: String,
    /// Names in mechanics/ shared by several phases, in declaration order.
    #[serde(default)]
    pub shared_mechanics: Vec<String>,
    pub label: String,
    /// SEQ:42-43 default 0
    #[serde(default)]
    pub pull_offset: f64,
    #[serde(default)]
    pub arena: Option<ArenaToml>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ArenaToml {
    /// "circle" requires radius and "square" requires half_width (yalms).
    pub shape: String,
    #[serde(default)]
    pub radius: Option<f64>,
    #[serde(default)]
    pub half_width: Option<f64>,
    /// "listed_not_counted" | "counted" | "kill" | "off"
    #[serde(default)]
    pub deathwall: Option<String>,
    /// [x, z]; default (100, 100) (GLO:12)
    #[serde(default)]
    pub center: Option<[f64; 2]>,
}

// ---------------------------------------------------------------------------------------------------------------------
// ids.toml (03 §3.3)
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct IdsToml {
    #[serde(default)]
    pub action: BTreeMap<String, i64>,
    #[serde(default)]
    pub tether: BTreeMap<String, i64>,
    #[serde(default)]
    pub icon: BTreeMap<String, i64>,
    #[serde(default)]
    pub misc: BTreeMap<String, i64>,
    #[serde(default)]
    pub status: BTreeMap<String, StatusToml>,
    #[serde(default)]
    pub npc: BTreeMap<String, NpcToml>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StatusToml {
    #[serde(default)]
    pub id: Option<u32>,
    #[serde(default)]
    pub ids: Option<Vec<u32>>,
    #[serde(default)]
    pub stackable: Option<bool>,
    /// Params the fight gives this status (rows of the sheet its `ParamEffect` names: a loop effect, a transformation).
    /// Read by `tools/collect` only (it follows them to the game files); the rules do not use it.
    #[serde(default)]
    pub params: Option<Vec<u32>>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct NpcToml {
    #[serde(default)]
    pub oid: Option<u32>,
    #[serde(default)]
    pub name_id: Option<u32>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub hitbox: Option<f64>,
    #[serde(default)]
    pub height: Option<f64>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub visible: Option<bool>,
    #[serde(default)]
    pub targetable: Option<bool>,
    /// Absent: targetable or casting. True: always listed. False: never in
    /// the enmity list or hostile tab cycle, even while targetable.
    #[serde(default)]
    pub enemy_list: Option<bool>,
    /// `tools/collect` only: also collect the effects named by the timelines of the model's resident clips (`.pap`
    /// TMLB sections) and list them in the index as `[npc."<oid>".clip_vfx."<clip>"]`. The rules do not use it.
    #[serde(default)]
    pub clip_vfx: Option<bool>,
    /// `tools/collect` only: game paths of paps the engine plays over the model's own pose, looping, on the bones they
    /// drive; collected and listed in the index as `pap_overlay` (docs/tech/parts-overlay.md). The rules do not use it.
    #[serde(default)]
    pub pap_overlay: Vec<String>,
}

// ---------------------------------------------------------------------------------------------------------------------
// party.toml (03 §3.2)
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PartyToml {
    #[serde(default)]
    pub movement: xivsim_sim_core::defs::MovementDef,
    #[serde(default)]
    pub spawn: Option<SpawnToml>,
    #[serde(default)]
    pub role: BTreeMap<String, RoleToml>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SpawnToml {
    /// yalms
    #[serde(default)]
    pub height: Option<f64>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RoleToml {
    /// ClassJob abbreviation
    #[serde(default)]
    pub job: Option<String>,
    /// folder under players/
    #[serde(default)]
    pub player: Option<String>,
    /// R13: who adjusts first (lower first: physical ranged 0, melee / tanks 1, casters / healers 2)
    #[serde(default)]
    pub mobility: Option<u8>,
    /// R13: attack range in yalms from the target's hitbox edge (melee 3)
    #[serde(default)]
    pub reach: Option<f64>,
    /// party list display (user ruling 2026-12-04): maximum HP / MP shown under the gauges; the sim has no HP model
    #[serde(default)]
    pub hp: Option<u32>,
    #[serde(default)]
    pub mp: Option<u32>,
}

// ---------------------------------------------------------------------------------------------------------------------
// choices.toml (03 §3.4)
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ChoicesToml {
    #[serde(default)]
    pub choice: Vec<ChoiceToml>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ChoiceToml {
    pub key: String,
    pub label: String,
    pub options: OptionsToml,
    #[serde(default)]
    pub item_label: Option<ItemLabelToml>,
    #[serde(default)]
    pub default: Option<DefaultToml>,
    /// Refused (C003): an attribution choice covers every role, never "the player" (docs/PACK_GUIDE.md section 7). The
    /// field stays declared so that an old pack gets that message instead of an unknown-field error.
    #[serde(default)]
    pub player_dependent: bool,
    /// Option indexes a die never lands on (only fixed by hand), e.g. a bot that fails on purpose.
    #[serde(default)]
    pub never_rolled: Vec<i64>,
    /// The roles this choice's slots or ranks stand for, read from other choices (the four roles of `p2_lc_low`...):
    /// one choice key or several. Each parent designates roles by its value (its role items, or its ranks into its own
    /// axis, or its option when that is a role).
    #[serde(default)]
    pub axis_from: Option<AxisFromToml>,
    /// The axis is the roles the parents do NOT designate (inside the axis of the first parent when it has one, else
    /// among all the roles), in role order.
    #[serde(default)]
    pub axis_rest: bool,
    /// What the axis labels: "slots" (default: the positions of each item tuple) or "items" (the items are ranks 1..n
    /// into the axis).
    #[serde(default)]
    pub axis_on: Option<String>,
    /// This choice (a combination of roles: the roles holding the first ranks) and the `ranks` choices (permutations of the
    /// ranks over the roles, in role order: first the roles of this choice, then the others) are one attribution of the
    /// ranks to the roles: the window may show them as ONE grid (roles x ranks) with `label` (an i18n key) as its title.
    #[serde(default)]
    pub numbers_grid: Option<NumbersGridToml>,
    /// Another choice with the very same options (a declared list): the two cannot be the same option, the game or the
    /// script draws the second again on a clash (`_two_roles`). The window refuses to fix a clash; `check` refuses defaults
    /// that clash. Declare it on one of the two, it holds both ways.
    #[serde(default)]
    pub differs_from: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct NumbersGridToml {
    pub label: String,
    pub ranks: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum AxisFromToml {
    One(String),
    Many(Vec<String>),
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum OptionsToml {
    /// "roles"
    Word(String),
    /// i18n keys
    List(Vec<String>),
    Generator(GeneratorToml),
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GeneratorToml {
    #[serde(default)]
    pub permutations: Option<ItemsToml>,
    #[serde(default)]
    pub combinations: Option<CombinationsToml>,
    #[serde(default)]
    pub ordered_pairs: Option<ItemsToml>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CombinationsToml {
    pub of: ItemsToml,
    pub k: i64,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum ItemsToml {
    /// "roles"
    Word(String),
    List(Vec<String>),
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ItemLabelToml {
    #[serde(default)]
    pub join: Option<String>,
    /// "role" | "role-short" | "raw"
    #[serde(default)]
    pub item: Option<String>,
    /// i18n key receiving the items as $a, $b, ...
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum DefaultToml {
    Index(i64),
    /// "random"
    Word(String),
}

// ---------------------------------------------------------------------------------------------------------------------
// phases/<p>/timeline.toml and strats/<s>/phases/<p>/timeline.toml (03 §3.5)
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TimelineToml {
    #[serde(default)]
    pub start: Vec<StartToml>,
    #[serde(default)]
    pub mechanic: Vec<MechanicToml>,
    #[serde(default)]
    pub entry: Vec<EntryToml>,
}

/// phases/<p>/hud_timeline.toml: the rows of the HUD Timeline widget (docs/PACK_GUIDE.md "hud_timeline.toml"). Display
/// data only, never read by the sim.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct HudTimelineToml {
    #[serde(default)]
    pub row: Vec<HudRowToml>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct HudRowToml {
    /// snapshot of the action (the zero of the row), phase seconds
    pub t: f64,
    /// Action id the row is named after (game name in the interface language)
    pub aid: u32,
    /// other Action ids the same row may stand for (a choice picks one): the label joins the names with "/"
    #[serde(default)]
    pub alt: Vec<u32>,
    /// base id (oid) of the caster
    #[serde(default)]
    pub source: u32,
    /// seconds of cast before the snapshot (0 = instant)
    #[serde(default)]
    pub cast_s: f64,
    /// shown only when the game has no name for `aid` in the locale files
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StartToml {
    pub key: String,
    pub label: String,
    pub t: f64,
    /// "script" | "replay" (default replay)
    #[serde(default)]
    pub reach: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MechanicToml {
    pub key: String,
    pub label: String,
    pub start: String,
    #[serde(default)]
    pub end: Option<f64>,
    #[serde(default)]
    pub choices: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct EntryToml {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub t: Option<NumOrRef>,
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub offset: Option<f64>,
    #[serde(default)]
    pub repeat: Option<RepeatToml>,
    pub call: String,
    #[serde(default)]
    pub args: Vec<toml::Value>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum NumOrRef {
    Num(f64),
    Int(i64),
    /// "p::NAME" (or "sp::NAME" in strat steps)
    Ref(String),
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RepeatToml {
    #[serde(default)]
    pub k: Option<[i64; 2]>,
    #[serde(default)]
    pub t0: Option<f64>,
    #[serde(default)]
    pub every: Option<f64>,
    #[serde(default)]
    pub ts: Option<Vec<f64>>,
}

// ---------------------------------------------------------------------------------------------------------------------
// strats/<s>/strat.toml (03 §3.8)
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StratHeaderToml {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub phases: Vec<String>,
    #[serde(default)]
    pub source: Option<String>,
    /// Key of another strat of the same pack: every key this strat does not define resolves from it (03 §3.8.1).
    #[serde(default)]
    pub base: Option<String>,
    /// Kinds of key this strat is expected to define when it has a `base` (`points`, `tables`, `lists`, `params`,
    /// `steps`, `values`, `functions`); inheriting one of them is reported as warning G006. Default: positions and
    /// steps (`points`, `tables`, `lists`, `steps`).
    #[serde(default)]
    pub expects: Option<Vec<String>>,
    /// Full key paths (`p1.tables.POS_PULL`, `p2.functions.setup`) a strat deliberately inherits: no G006 for them.
    #[serde(default)]
    pub shared: Vec<String>,
}

/// One step of the optional human-written guide of a phase (`[[<p>.guide]]`, 03 §3.8.2): metadata for a web guide
/// page generated without running scripts. Nothing here reaches the simulation.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GuideToml {
    /// Stable name of the step; a strat that has a `base` replaces the base step of the same id.
    pub id: String,
    /// `[[mechanic]]` key of the phase timeline this step belongs to.
    #[serde(default)]
    pub mechanic: Option<String>,
    /// i18n key of the step title.
    pub title: String,
    /// i18n key of the description shown to every role.
    #[serde(default)]
    pub text: Option<String>,
    /// Names of `[<p>.tables.*]`, `[<p>.points]` or `[<p>.lists]` entries the page draws for this step.
    #[serde(default)]
    pub show: Vec<String>,
    /// Role key -> i18n key of the text specific to that role.
    #[serde(default)]
    pub roles: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StratPhaseToml {
    /// "rel" | "xiv"
    #[serde(default)]
    pub frame: Option<String>,
    #[serde(default)]
    pub values: Vec<String>,
    #[serde(default)]
    pub points: BTreeMap<String, [f64; 2]>,
    #[serde(default)]
    pub tables: BTreeMap<String, toml::Table>,
    #[serde(default)]
    pub lists: BTreeMap<String, Vec<[f64; 2]>>,
    #[serde(default)]
    pub params: toml::Table,
    #[serde(default)]
    pub step: Vec<StepToml>,
    #[serde(default)]
    pub guide: Vec<GuideToml>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StepToml {
    pub on: String,
    #[serde(default)]
    pub when: Option<WhenToml>,
    #[serde(default)]
    pub delay: Option<NumOrRef>,
    pub table: String,
    #[serde(default)]
    pub north: Option<NumOrRef>,
    #[serde(default)]
    pub roles: Option<Vec<String>>,
    #[serde(default, rename = "override")]
    pub override_: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct WhenToml {
    #[serde(default)]
    pub phase_time_le: Option<NumOrRef>,
    #[serde(default)]
    pub phase_time_gt: Option<NumOrRef>,
}

// ---------------------------------------------------------------------------------------------------------------------
// theme.toml (03 §3.9)
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ThemeToml {
    #[serde(default)]
    pub telegraph: BTreeMap<String, Vec<f64>>,
    #[serde(default)]
    pub npc: BTreeMap<String, Vec<f64>>,
}

// ---------------------------------------------------------------------------------------------------------------------
// rules.toml: declarative fail rules read by `resolve(rule_key, ...)` (02 §5.6, 01 §11.1). Not in 03 §3: added
// (09-implementation-notes, pack).
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RulesToml {
    #[serde(default)]
    pub rule: BTreeMap<String, RuleToml>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RuleToml {
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub max_hits: Option<u32>,
    #[serde(default)]
    pub vuln: Option<RuleVulnToml>,
    #[serde(default)]
    pub kill_if_status: Option<String>,
    #[serde(default)]
    pub min_stack: Option<u32>,
    #[serde(default)]
    pub foreign_kills: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RuleVulnToml {
    pub key: String,
    pub secs: f64,
    #[serde(default)]
    pub status: Option<String>,
}

// ---------------------------------------------------------------------------------------------------------------------
// tests/*.toml (03 §3.12)
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TestToml {
    pub run: TestRunToml,
    #[serde(default)]
    pub expect: TestExpectToml,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TestRunToml {
    pub phase: Option<String>,
    #[serde(default)]
    pub mechanic: Option<String>,
    #[serde(default)]
    pub start: Option<String>,
    #[serde(default)]
    pub full_pull: bool,
    pub strat: Option<String>,
    #[serde(default)]
    pub seed: Option<u64>,
    #[serde(default)]
    pub choices: BTreeMap<String, i64>,
    #[serde(default)]
    pub pilots: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TestExpectToml {
    #[serde(default)]
    pub clean: Option<bool>,
    #[serde(default)]
    pub fail_count: Option<u32>,
    #[serde(default)]
    pub dead: Option<Vec<String>>,
    #[serde(default)]
    pub fails: Option<Vec<String>>,
    #[serde(default)]
    pub oracle: Option<String>,
    /// `[[expect.action_before]]`: an action used a given time before an event that touches the same entity.
    #[serde(default)]
    pub action_before: Vec<ActionBeforeToml>,
}

/// `[[expect.action_before]]` (03 §3.12): for every entity X that the journal event `before` (an `action_effect` with that
/// `aid`) touches, X itself used the action `action` `lead_s` seconds (± `tol_s`) before that event.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ActionBeforeToml {
    /// `aid` of the action X uses (an `action_effect` whose `src` is X)
    pub action: u64,
    /// `aid` of the event that touches X
    pub before: u64,
    /// seconds between the two (>= 0)
    pub lead_s: f64,
    /// Optional earliest valid action time in phase seconds (e.g. the first visible marker).
    #[serde(default)]
    pub not_before_s: Option<f64>,
    /// tolerance in seconds (>= 0); default 0.02 (one 60 Hz tick plus journal rounding)
    #[serde(default = "default_action_before_tol")]
    pub tol_s: f64,
    /// who is "X": `target` (every entry of `targets` of the `before` event, default) or `source` (its `src`)
    #[serde(default)]
    pub who: ActionBeforeWho,
}

fn default_action_before_tol() -> f64 {
    0.02
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ActionBeforeWho {
    #[default]
    Target,
    Source,
}

// ---------------------------------------------------------------------------------------------------------------------
// placeholders.toml / placeholders.colors.toml: what the engine draws when the game's own effect or icon is missing
// (public pack without the game files). No game content: ids, sizes and `#rrggbb` values.
// ---------------------------------------------------------------------------------------------------------------------

/// Both files share this schema. `placeholders.toml` is written by hand (`indicator`, `companion`); the colour tables of
/// `placeholders.colors.toml` are written by `tools/placeholder-colors` from the game's files (an id -> `#rrggbb`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PlaceholdersToml {
    /// what the pack declares as carrying information: drawn above its holder while it lasts
    #[serde(default)]
    pub indicator: Vec<IndicatorToml>,
    /// event objects of an NPC drawn as a ground zone
    #[serde(default)]
    pub companion: Vec<CompanionToml>,
    /// status id -> colour
    #[serde(default)]
    pub status: BTreeMap<String, String>,
    /// tether id -> colour
    #[serde(default)]
    pub tether: BTreeMap<String, String>,
    /// head marker (lock-on) icon id -> colour
    #[serde(default)]
    pub lockon: BTreeMap<String, String>,
    /// event object id -> colour
    #[serde(default)]
    pub eobj: BTreeMap<String, String>,
    /// `[[zone]]`: a ground zone around the holder of a head marker
    #[serde(default)]
    pub zone: Vec<ZoneToml>,
    /// pack options (`pack.toml` `[[option]]`, bool) that are ON by default while the game files are missing (the display aid
    /// replaces what the game's effects show); an option the player set is not touched
    #[serde(default)]
    pub options: BTreeMap<String, bool>,
}

/// `[[zone]]`: a disc of `radius` (y) on the ground, centred on the entity that holds the head marker `icon` (game id) or
/// the visual marker `marker` (exact name), for as long as it holds it, or `life_s` seconds at most (a game head marker has
/// no removal event: the game's effect ends by itself). Colour: `color` (a theme.toml `[telegraph]` key, its RGB), else the
/// lock-on colour of `color_icon` (default `icon`). With `inner_radius` the zone is a donut from `inner_radius` to `radius`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ZoneToml {
    #[serde(default)]
    pub icon: Option<u32>,
    #[serde(default)]
    pub marker: Option<String>,
    pub radius: f64,
    #[serde(default)]
    pub inner_radius: Option<f64>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub life_s: Option<f64>,
    #[serde(default)]
    pub color_icon: Option<u32>,
}

/// `[[indicator]]`: exactly one of `status` (logical name of ids.toml), `icon` (head marker icon id), `marker`
/// (prefix of a visual marker name; the rest of the name is the text). A `status` indicator with a `param` only matches the
/// status carrying that parameter (several indicators for one status, one per parameter), and `color` (a theme.toml `[npc]`
/// key) gives the pastille its colour in place of the status icon's.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct IndicatorToml {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub icon: Option<u32>,
    #[serde(default)]
    pub marker: Option<String>,
    #[serde(default)]
    pub param: Option<u32>,
    /// an NPC label with this tag (`set_label(.., #{ tag })`): its text is the pastille's (the words a projection reveals)
    #[serde(default)]
    pub label_tag: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    /// message key of the pack (all four languages) of a short label, shown in place of the game's name of the status when
    /// that name is too long for pastilles side by side in a group
    #[serde(default)]
    pub short: Option<String>,
    /// a head marker (`icon`) is drawn for this many seconds at most from the moment it was put (the game has no removal
    /// event for it: the game's effect ends by itself)
    #[serde(default)]
    pub life_s: Option<f64>,
    /// text of the pastille by variant of the status (`glyphs[variant]`), or one text for all
    #[serde(default)]
    pub glyphs: Vec<String>,
    /// show the game's name of the status next to the pastille (localised)
    #[serde(default)]
    pub name: bool,
    /// for a `marker` whose name ends in a number N and has no id of its own: its colour is the one of head marker icon
    /// `color_icon_base + N`
    #[serde(default)]
    pub color_icon_base: Option<u32>,
}

/// `[[companion]]`: the ground zone of event object `eobj` (declared in fx.toml `[companions]`) while the game's effect is
/// missing: a disc of `radius` (y) under the NPC that carries it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CompanionToml {
    pub eobj: u32,
    pub radius: f64,
}
