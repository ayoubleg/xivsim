//! Static data of one run (01 §4.1), built by `pack` + `sim-script` from a validated pack. Never mutated, never
//! serialized into snapshots.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::geom::YALM;
use crate::types::{Slot, Value, Vec2};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunDefs {
    pub pack_id: String,
    pub logic_hash: [u8; 32],
    /// pack.toml order; index = TeaEvents phase index (0-based)
    pub phases: Vec<PhaseDef>,
    /// choices.toml
    pub choices: Vec<ChoiceDecl>,
    /// ids.toml [npc.*]
    pub npc_defs: BTreeMap<String, NpcDef>,
    /// ids.toml [status.*]
    pub status_defs: BTreeMap<String, StatusDef>,
    /// per phase override possible (PhaseDef::arena)
    pub arena: ArenaDef,
    /// 0.5 y (SEQ:686)
    pub player_hitbox: f64,
    /// party.toml: spawn positions and height (01 §15.1 step 1). Not in the 01 §4.1 listing: added (see
    /// 09-implementation-notes, sim-core).
    pub party: PartyDef,
    /// pack.toml [aggro]: how an NPC chases its aggro holder (user ruling 2026-12-02, R6)
    #[serde(default)]
    pub aggro: AggroDef,
    /// pack.toml [[action]]: the player actions of the fight (user ruling 2026-12-02, R7: a bot is a player)
    #[serde(default)]
    pub actions: Vec<ActionDef>,
    /// pack.toml [actions]: role key -> the action keys that seat has (its job's kit for this fight)
    #[serde(default)]
    pub role_actions: BTreeMap<String, Vec<String>>,
    /// Valid job alternatives for a player who brings their own character.
    #[serde(default)]
    pub jobs: JobKits,
    /// hp.toml [curve.*]: the HP an entity should have to clear (user ruling 2026-12-02, R8)
    #[serde(default)]
    pub hp_curves: Vec<HpCurveDef>,
    /// hp.toml [[gap]]: HP gaps between two entities checked at timeline entries (user ruling 2026-12-02, R8 follow-up)
    #[serde(default)]
    pub hp_gaps: Vec<HpGapDef>,
    /// pack.toml [[option]]: the pack's own options (user ruling 2026-12-02, R9)
    #[serde(default)]
    pub options: Vec<PackOptionDef>,
}

/// An "expected HP" curve (R8): the HP % an entity should be at for the party to clear, as checkpoints; the engine
/// interpolates linearly between them (two points at the same time = a step), holds the first value before the first
/// point and the last after the last. The damage the party deals is not simulated: this is the bar the interface shows
/// and what requirements read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HpCurveDef {
    pub key: String,
    /// ids.toml npc definition this curve applies to automatically at spawn (None: only by `set_hp_curve`)
    pub npc: Option<String>,
    /// automatic attachment only in this phase (id) / only for this script key
    #[serde(default)]
    pub phase: Option<String>,
    #[serde(default)]
    pub npc_key: Option<String>,
    pub max_hp: Option<u64>,
    pub points: Vec<HpPointDef>,
    pub require: Vec<HpRequireDef>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HpPointDef {
    pub at: HpAt,
    /// percent
    pub hp: f64,
}

/// When a checkpoint is, in the phase of the entity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum HpAt {
    /// phase time, seconds
    T(f64),
    /// the `n`-th (1-based) timeline entry calling `call` in the phase, plus `offset` s (e.g. "before <attack>")
    Entry { call: String, n: u32, offset: f64 },
    /// when the curve is attached (the spawn)
    Spawn,
    /// the end of the phase (last entry + 0.5 s)
    PhaseEnd,
}

/// A requirement on the HP (R8): when `when` happens the HP must be at or below `at_most`, else a fail with the text
/// key `fail` (args: those given at `set_hp_curve`, plus `hp`, the HP % at one decimal).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HpRequireDef {
    pub when: HpWhen,
    pub at_most: f64,
    pub fail: String,
}

/// A requirement between two entities (R8 follow-up): at every timeline entry calling `entry` (+ `offset` s) in the
/// current phase, if a live NPC carries curve `a` and another curve `b`, the gap between their HP % must be at or below
/// `at_most` points, else a fail with the text key `fail` (args: `gap`, `a`, `b`, the HP % at one decimal).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HpGapDef {
    pub a: String,
    pub b: String,
    pub entry: String,
    #[serde(default)]
    pub offset: f64,
    pub at_most: f64,
    pub fail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HpWhen {
    /// the entity is removed (absorbed, despawned)
    Remove,
}

/// A pack option (R9): a setting of this fight only, shown under the pack by the interface, read by the scripts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PackOptionDef {
    pub id: String,
    /// i18n keys
    pub label: String,
    pub description: String,
    /// "aid", "display", ...
    pub category: String,
    pub default: OptionValue,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum OptionValue {
    Bool(bool),
    /// ClassJob rows in Slot::ALL order, verified by the pack on the host.
    Jobs([u8; 8]),
}

/// A player action (R7): used through `CommandKind::UseAction` (human) or the bot API (`use_action`), same rules for
/// both. The living seat must own the action and be off recast within its window. Status actions normally affect
/// the user for `duration` seconds. Tank limit breaks affect all living players and spend a shared charge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActionDef {
    /// script key, also the status name ("arms_length")
    pub key: String,
    /// game Action id
    pub id: u32,
    /// game Status id of the status it applies
    pub status: u32,
    /// status duration, seconds
    pub duration: f64,
    /// recast, seconds
    pub recast: f64,
    pub effect: ActionEffectKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionEffectKind {
    /// while the status is on, knockbacks do nothing (forced marches still apply)
    KnockbackImmunity,
    /// while the status is on, movement speed x `SPRINT_FACTOR`
    Sprint,
    /// Provoke (Action 7533, range 25 y): the nearest targetable NPC in range held by another seat is now held by the user
    /// (R24, `World::use_action`); no status. The target the player selected is sent (R26, `CommandKind::UseAction`); with
    /// none, the nearest stands in for it.
    Provoke,
    /// Shirk (Action 7537, range 25 y): what the user holds goes to the other tank (R24: the enmity head only, not the 25 %
    /// of a real enmity table); no status.
    Shirk,
    /// Tank invulnerability (R26: Holmgang 43, Superbolide 16152): for `duration` s the user takes no hit (`World::hit`: no
    /// vulnerability, no fail) and cannot die of damage (`World::kill`). The game differences (Holmgang holds HP at 1,
    /// Superbolide takes half the HP first) are not modelled: the sim has no HP.
    Invulnerability,
    /// One shared charge for the party, available during a pack-defined phase window.
    /// The two jobs may use different actions, but consuming either locks both.
    TankLimitBreak { phase: u8, from: u64, until: u64 },
    /// A shared charge aimed at a fixed point. Range and radius are in yalms.
    GroundLimitBreak { phase: u8, from: u64, until: u64, range: u16, radius: u16, resolve_ticks: u64 },
}

impl ActionEffectKind {
    /// The HUD and the authoritative simulation use the same half-open interval, in phase ticks.
    pub fn available_at(self, phase: u8, tick: u64) -> bool {
        match self {
            Self::TankLimitBreak { phase: p, from, until }
            | Self::GroundLimitBreak { phase: p, from, until, .. } => p == phase && (from..until).contains(&tick),
            _ => true,
        }
    }
}

/// Range of Provoke and Shirk, yalms (Action sheet, `Range` = 25, v2.xivapi.com version a6763f1ad063eb10).
pub const PROVOKE_RANGE_Y: f64 = 25.0;

/// Chase rule of an NPC that has an aggro holder: it walks at `speed` toward the holder and stops when the
/// centre-to-centre distance is `npc hitbox + player hitbox + melee_gap` (it does not back off when the holder walks
/// closer), facing the holder. Casting pauses automatic movement and turning. A scripted move (`npc_goto` / move
/// tween) or `stationary` pauses automatic movement.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AggroDef {
    /// yalms/s
    pub speed: f64,
    /// yalms between the two hitbox edges when the NPC stops
    pub melee_gap: f64,
}

impl Default for AggroDef {
    /// Values measured on TEA P1 (ACT log of 30/11/2026, docs/night/user-rulings.md R6): 9.0 y/s, gap 2.0 y.
    fn default() -> AggroDef {
        AggroDef { speed: 9.0, melee_gap: 2.0 }
    }
}

/// The host seeds equipped jobs before setup or a direct-start replay. Zero
/// means that the seat uses its ordinary kit from the selected party.
pub const EQUIPPED_JOBS: &str = "_equipped_jobs";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct JobKits {
    /// Pack defaults including the MT / OT selection of this attempt.
    pub defaults: BTreeMap<Slot, u8>,
    /// ClassJob id to ordered action keys, only for compatible seats.
    pub actions: BTreeMap<Slot, BTreeMap<u8, Vec<String>>>,
}

impl RunDefs {
    /// Keep a distinct bot partner when a player's actual tank job occupies
    /// the other seat's kit. Two human players always retain their own jobs.
    pub fn job_for(&self, slot: Slot, personal: &BTreeMap<Slot, u8>) -> Option<u8> {
        if let Some(job) = personal.get(&slot) { return Some(*job); }
        let default = self.jobs.defaults.get(&slot).copied()?;
        let other = match slot {
            Slot::T1 => Slot::T2,
            Slot::T2 => Slot::T1,
            _ => return Some(default),
        };
        if personal.get(&other) == Some(&default) {
            return self.jobs.defaults.get(&other).copied();
        }
        Some(default)
    }

    pub fn actions_for(&self, slot: Slot, personal: &BTreeMap<Slot, u8>) -> Option<&Vec<String>> {
        if !personal.is_empty() {
            if let Some(job) = self.job_for(slot, personal) {
                if let Some(keys) = self.jobs.actions.get(&slot).and_then(|m| m.get(&job)) {
                    return Some(keys);
                }
            }
        }
        self.role_actions.get(slot.key())
    }

    pub fn phase(&self, id: &str) -> Option<(usize, &PhaseDef)> {
        self.phases.iter().enumerate().find(|(_, p)| p.id == id)
    }
    pub fn choice(&self, key: &str) -> Option<&ChoiceDecl> {
        self.choices.iter().find(|c| c.key == key)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PhaseDef {
    /// "p1"
    pub id: String,
    /// 0..=3 for TEA
    pub index: u8,
    /// seconds
    pub pull_offset: f64,
    pub arena: ArenaDef,
    /// timeline.toml [[start]]
    pub starts: Vec<StartPoint>,
    /// timeline.toml [[mechanic]]
    pub mechanics: Vec<MechanicDef>,
    /// phase timeline + strat timeline, expanded (repeat, anchors, p::), then sorted by
    /// (fire_tick, source, declaration index) (03 §3.5). Use [`sort_entries`] to sort.
    pub entries: Vec<TimelineEntry>,
}

impl PhaseDef {
    pub fn start(&self, key: &str) -> Option<(usize, &StartPoint)> {
        self.starts.iter().enumerate().find(|(_, s)| s.key == key)
    }
    pub fn mechanic(&self, key: &str) -> Option<(usize, &MechanicDef)> {
        self.mechanics.iter().enumerate().find(|(_, m)| m.key == key)
    }
    /// Godot `_length` (SEQ:290-306): time of the last entry, 0 when empty.
    pub fn last_entry_t(&self) -> f64 {
        self.entries.iter().map(|e| e.t).fold(0.0, f64::max)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimelineEntry {
    pub t: f64,
    pub fire_tick: u64,
    pub call: String,
    pub args: Vec<Value>,
    pub decl: u32,
    pub source: EntrySource,
}

impl TimelineEntry {
    /// Entry with its `fire_tick` computed by [`fire_tick`].
    pub fn new(t: f64, call: impl Into<String>, args: Vec<Value>, decl: u32, source: EntrySource) -> TimelineEntry {
        TimelineEntry { t, fire_tick: fire_tick(t), call: call.into(), args, decl, source }
    }
}

/// strat entries call the Strat set only (03 §3.5, T015)
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EntrySource {
    Phase,
    Strat,
}

/// Tick at which a timeline entry at `t` seconds fires: `ceil(t * 60 - 1e-6)` (01 §2.3, measured).
pub fn fire_tick(t: f64) -> u64 {
    let v = (t * crate::TICK_HZ as f64 - 1e-6).ceil();
    if v <= 0.0 {
        0
    } else {
        v as u64
    }
}

/// Number of ticks of a delay (timers, 01 §2.4): `max(1, ceil(d * 60 - 1e-6))`.
pub fn delay_ticks(d: f64) -> u64 {
    fire_tick(d).max(1)
}

/// Number of countdown passes before a script timer expires. The measured contract is repeated
/// f64 subtraction of DT until the remaining time is nonpositive (P1/m3: 0.3 s takes 19 passes).
/// A direct ceil would change pack timings. Batch equal decrements within each binary exponent
/// so a large script delay cannot stall the simulation, even if DT is below half an ulp.
pub fn timer_passes(mut left: f64) -> u64 {
    if !left.is_finite() || left <= 0.0 {
        return 1;
    }
    const FRACTION: u64 = (1 << 52) - 1;
    let mut passes = 0u64;
    while left > 0.0 {
        let next = left - crate::DT;
        if next == left {
            return delay_ticks(left).saturating_add(passes);
        }
        let bits = left.to_bits();
        if next > 0.0 && bits >> 52 == next.to_bits() >> 52 {
            // Within one exponent the f64 grid is uniform. Skip only steps strictly above
            // the lower boundary, where the spacing changes. Take the crossing normally.
            let stride = bits - next.to_bits();
            let count = ((bits & FRACTION) - 1) / stride;
            if count > 1 {
                left = f64::from_bits(bits - count * stride);
                passes += count;
                continue;
            }
        }
        left = next;
        passes += 1;
    }
    passes
}

/// Sort entries by (fire_tick, source, declaration index) (03 §3.5, 01 §2.3).
pub fn sort_entries(entries: &mut [TimelineEntry]) {
    entries.sort_by_key(|e| (e.fire_tick, e.source, e.decl));
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StartPoint {
    pub key: String,
    /// i18n key
    pub label: String,
    pub t: f64,
    pub reach: StartReach,
}

/// How a start point > 0 is reached (03 §3.5): `Script` calls skip_to(key) (TEA, needed for oracle parity),
/// `Replay` simulates from the phase start with every seat on bots, as fast as possible (default for new packs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartReach {
    Script,
    Replay,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MechanicDef {
    pub key: String,
    pub label: String,
    /// index into PhaseDef::starts
    pub start: usize,
    /// seconds ; None = end of phase (last entry + 0.5 s, SEQ:292-295)
    pub end: Option<f64>,
    pub choices: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChoiceDecl {
    pub key: String,
    /// i18n key
    pub label: String,
    /// i18n keys (or the "roles" shorthand expanded to role keys)
    pub options: Vec<String>,
    /// Random, or Fixed(i) (= choice_or default, SEQ:658-666)
    pub default: ChoiceSetting,
    /// roll()/roll_shuffle() keys, prefix "_" (SEQ:643-653)
    pub hidden: bool,
    /// Option indexes a draw never produces (choices.toml `never_rolled`): they only happen when a user or a test
    /// fixes them by hand (e.g. a scripted bot failing on purpose). Empty for most choices.
    #[serde(default)]
    pub never_rolled: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChoiceSetting {
    Random,
    Fixed(u32),
}

/// ids.toml [npc.<def>] (03 §3.3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NpcDef {
    pub oid: u32,
    /// BNpcName id; 0 = unknown -> `name` key is used (06 §6.3)
    pub name_id: u32,
    /// i18n key, required when name_id = 0
    pub name: Option<String>,
    /// yalms
    pub hitbox: f64,
    /// visual height
    pub height: f64,
    /// theme.toml [npc] key
    pub color: Option<String>,
    pub visible: bool,
    pub targetable: bool,
    /// ids.toml `enemy_list`: shown in the enmity list even when not targetable and not casting (interface only)
    #[serde(default)]
    pub enemy_list: bool,
}

impl NpcDef {
    /// Built-in helper used when the pack does not declare `[npc.helper]`: OID 0x233C, hitbox 0.5, invisible, not
    /// targetable, height 0.1 (SEQ:387-401).
    pub fn builtin_helper() -> NpcDef {
        NpcDef {
            oid: 0x233C,
            name_id: 0,
            name: Some(crate::types::keys::NPC_HELPER.to_string()),
            hitbox: 0.5,
            height: 0.1,
            color: None,
            visible: false,
            targetable: false,
            enemy_list: false,
        }
    }
}

/// ids.toml [status.<name>] (03 §3.3). `ids[variant]` = game SID.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StatusDef {
    pub ids: Vec<u32>,
    /// Declared in ids.toml; NOT used by the rules: Godot decides stacking from `stacks > 1` (SEQ:413,
    /// member_container.gd:46-57).
    pub stackable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ArenaDef {
    pub center: Vec2,
    pub shape: ArenaShape,
    pub deathwall: DeathwallMode,
}

impl Default for ArenaDef {
    /// `arena.setup(20.0)` in the 4 TEA phases (P1:124-125 …), death wall listed but not counted (tea_arena.gd:172-176).
    fn default() -> ArenaDef {
        ArenaDef {
            center: crate::geom::CENTER,
            shape: ArenaShape::Circle { r: 20.0 },
            deathwall: DeathwallMode::ListedNotCounted,
        }
    }
}

impl ArenaDef {
    /// The edge itself is playable for both shapes.
    pub fn contains(&self, p: Vec2) -> bool {
        self.shape.extent_of(p - self.center) <= self.shape.half_extent()
    }

    /// Nearest point of the playable area. Clamping in the normal direction
    /// leaves an immortal player free to slide along the side of a square.
    pub(crate) fn clamp(&self, p: Vec2) -> Vec2 {
        let v = p - self.center;
        match self.shape {
            ArenaShape::Circle { r } => {
                let d = v.length();
                if d > r { self.center + v / d * r } else { p }
            }
            ArenaShape::Square { half_width: h } => self.center + Vec2::new(v.x.clamp(-h, h), v.z.clamp(-h, h)),
        }
    }

    pub(crate) fn overlaps_body(&self, p: Vec2, body: f64) -> bool {
        match self.shape {
            ArenaShape::Circle { r } => p.distance(self.center) <= r + body,
            ArenaShape::Square { .. } => self.clamp(p).distance_squared(p) <= body * body,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum ArenaShape {
    Circle { r: f64 },
    Square { half_width: f64 },
}

impl ArenaShape {
    /// Half the north-up bounding box width (also the distance to a cardinal edge).
    pub fn half_extent(self) -> f64 {
        match self {
            Self::Circle { r } => r,
            Self::Square { half_width } => half_width,
        }
    }

    pub fn extent_of(self, offset: Vec2) -> f64 {
        match self {
            Self::Circle { .. } => offset.length(),
            Self::Square { .. } => offset.x.abs().max(offset.z.abs()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeathwallMode {
    /// Godot: fail-list line, counter unchanged (tea_arena.gd:172-176).
    ListedNotCounted,
    Counted,
    /// The seat dies on the tick its centre crosses the arena edge (`fail-death` { `fail-deathwall` }, counted), and
    /// stays where it crossed (frozen): no fall, no walk further out. User ruling 2026-12-02 (docs/night/user-rulings.md).
    Kill,
    /// No death wall.
    Off,
}

/// party.toml `[spawn]` + spawn positions (01 §15.1 step 1).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PartyDef {
    #[serde(default)]
    pub movement: MovementDef,
    /// Ground position of each seat at creation, ROLE_KEYS order.
    pub spawn: [Vec2; 8],
    /// Spawn height in yalms (party_controller.gd:13-16: y = 1 sim unit).
    pub height: f64,
    /// party.toml `[role.*] mobility` (user ruling 2026-12-02, R13): who adjusts first when someone has to move,
    /// lower first (physical ranged 0, melee / tanks 1, casters / healers 2). ROLE_KEYS order. Default 1.
    #[serde(default = "default_mobility")]
    pub mobility: [u8; 8],
    /// party.toml `[role.*] reach` (R13): range of the seat's attack in yalms, from the target's hitbox edge
    /// (melee 3). ROLE_KEYS order. Default 3.
    #[serde(default = "default_reach")]
    pub reach: [f64; 8],
}

fn default_mobility() -> [u8; 8] {
    [1; 8]
}

fn default_reach() -> [f64; 8] {
    [3.0; 8]
}

/// Base running speed in yalms per second, before buffs and debuffs.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MovementDef {
    pub run_speed: f64,
    pub sprint_multiplier: f64,
}

impl Default for MovementDef {
    fn default() -> Self {
        Self { run_speed: crate::world::BOT_SPEED, sprint_multiplier: crate::world::consts::SPRINT_MULT }
    }
}

impl Default for PartyDef {
    /// `PartyController.SPAWN_POSITIONS` (party_controller.gd:13-16), sim units converted to game yalms.
    fn default() -> PartyDef {
        let sim = |x: f64, z: f64| Vec2::new(100.0 + x / YALM, 100.0 + z / YALM);
        let mut spawn = [Vec2::ZERO; 8];
        for s in Slot::ALL {
            spawn[s.index()] = match s {
                Slot::T1 => sim(0.0, -5.0),
                Slot::T2 => sim(0.0, 5.0),
                Slot::H1 => sim(-5.0, 0.0),
                Slot::H2 => sim(5.0, 0.0),
                Slot::M1 => sim(-5.0, 5.0),
                Slot::M2 => sim(5.0, 5.0),
                Slot::R1 => sim(-5.0, -5.0),
                Slot::R2 => sim(5.0, -5.0),
            };
        }
        PartyDef { movement: MovementDef::default(), spawn, height: 1.0 / YALM, mobility: default_mobility(), reach: default_reach() }
    }
}
