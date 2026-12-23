//! All the dynamic state of a run (01 §4.2): serializable, clonable, no globals.
//!
//! The primitives of 01 §8-§14 are `pub fn` on [`World`]: this is the surface `sim-script` calls.

mod bots;
mod choice;
mod draw;
mod fails;
mod map_order;
mod model_state;
mod npc;
mod physics;
mod status;
mod time_stop;
mod timers;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use bots::{detour, waypoint_ok};
pub use fails::VulnSpec;
pub use map_order::MapOrderRec;
pub use model_state::ModelStateRec;
pub use npc::SpawnOpts;
pub use physics::{arrived_at_target, SlideDone, BOT_GRAVITY, BOT_SPEED, FLOOR_Y, HUMAN_GRAVITY, JUMP_SPEED};
pub use time_stop::{held_clock, window_at, TimeStop, Weather};

/// Constants of the generic behaviours.
pub mod consts {
    pub use super::bots::{ARMS_LENGTH_S, KNOCKBACK_S, SPRINT_S, VIA_REACH};
    pub use super::draw::{BAIT_COLOR, DEFAULT_COLOR, DEFAULT_LIFE, SNAPSHOT_FLASH_MAX_S};
    pub use super::fails::{BOT_BODY_RADIUS, HUMAN_BODY_RADIUS};
    pub use super::npc::{FACE_POINT_EPS2, NPC_DEFAULT_FACE, NPC_SPEED};
    pub use super::physics::{ARRIVE_DIST2, DASH_DIST, DASH_S, FACE_SLERP, SPRINT_MULT};
}

use crate::command::InputState;
use crate::config::RunConfig;
use crate::defs::ChoiceSetting;
use crate::event::{SimEvent, StampedEvent};
use crate::script::ScriptCall;
use crate::serde_util::pairs;
use crate::types::{EntityRef, NpcId, Pilot, Slot, Text, TextArg, Value, Vec2};
use crate::TICK_HZ;

// ---------------------------------------------------------------------------------------------------------------------
// World
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(crate) struct GroundCast {
    pub slot: Slot,
    pub action: u32,
    pub origin: Vec2,
    pub at: Vec2,
    pub radius: u16,
    pub resolve_tick: u64,
}

/// One short-lived instruction per seat. The strategy issues it even when a
/// bot owns the seat, so taking control, spectating and rewinding agree.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TankCue {
    pub slot: Slot,
    pub order: TankOrder,
    /// Absolute run ticks, independent of playback speed and phase offsets.
    pub at: u64,
    pub until: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TankOrder {
    Aggro(NpcId),
    SwapIn(NpcId),
    SwapOut(NpcId),
    Provoke(NpcId),
    Shirk(Slot),
    Invuln(Text),
    Tether(Text),
    LimitBreak(Text),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct World {
    /// §13.4 ; immutable during the run
    pub config: RunConfig,
    pub clock: Clock,
    /// journal `f` (§2.6): number of `tick` samples already produced
    pub frame: u64,
    pub run_state: RunState,
    /// index = Slot::index()
    pub players: [Player; 8],
    /// spawn-ordered list, slots never reused (journal order, REC:223-250)
    pub npcs: Vec<NpcSlot>,
    pub npc_keys: BTreeMap<String, NpcId>,
    /// OID -> spawns so far (journal ids, §5.3)
    pub oid_spawns: BTreeMap<u32, u32>,
    pub tethers: Vec<Tether>,
    /// game headmarkers and visual-only markers
    pub headmarkers: Vec<Headmarker>,
    /// VFX played on actors, for the display layers (no effect on the rules)
    #[serde(default)]
    pub vfx_log: Vec<VfxRecord>,
    /// visual only (§10.1)
    pub telegraphs: Vec<Telegraph>,
    /// visual only (§10.2)
    pub baits: Vec<BaitPreview>,
    /// insertion order matters (SEQ:511-545)
    pub avoid_zones: Vec<AvoidZone>,
    /// sorted by (fire_tick, seq)
    pub timers: Vec<Timer>,
    /// The pending party charge belongs to the world, so restoring a seek restores its target.
    #[serde(default)]
    pub(crate) ground_cast: Option<GroundCast>,
    pub tweens: Vec<Tween>,
    /// (slot, vuln key) -> expiry phase_tick (SEQ:855)
    #[serde(with = "pairs")]
    pub vulns: BTreeMap<(Slot, String), u64>,
    pub fails: Vec<FailRecord>,
    pub fail_count: u32,
    /// R10 / R12: deaths prevented by `RunConfig::immortal_players` (human-piloted seats) and `immortal_bots` (bot
    /// seats), each still counted in `fail_count`
    #[serde(default)]
    pub prevented_deaths_players: u32,
    #[serde(default)]
    pub prevented_deaths_bots: u32,
    /// Time stops opened by the scripts (`time_stop`): windows in which the players cannot move and the display holds
    #[serde(default)]
    pub time_stops: Vec<TimeStop>,
    /// The weather the scripts set (`weather`), `None` until a script sets one
    #[serde(default)]
    pub weather: Option<Weather>,
    /// Level orders the scripts sent (`map_order`), in call order (world/map_order.rs)
    #[serde(default)]
    pub map_orders: Vec<MapOrderRec>,
    pub choices: ChoiceState,
    /// R9: the pack options in effect (declared defaults, overridden by `RunConfig::options`)
    #[serde(default)]
    pub options: BTreeMap<String, crate::defs::OptionValue>,
    pub script: ScriptState,
    /// monotonic id for timers / tweens / telegraphs
    pub next_seq: u64,
    /// `status_param` announced before its `add_status` (REC:55-57, REC:125-126): (target, sid) -> param.
    #[serde(with = "pairs")]
    pub pending_params: BTreeMap<(EntityRef, u32), u32>,
    /// True while due timers and finished tweens run their callbacks (steps 2-3 of the tick): a timer created there
    /// gets its first Godot `process_timers` pass on the next tick (scene_tree.cpp ignores timers added during the
    /// traversal), so it fires one tick later than one created by a timeline entry (see `World::add_timer`).
    #[serde(default)]
    pub timer_late: bool,
    /// Only set while executing a protected timeline step.
    #[serde(skip)]
    pub(crate) seek_protection: bool,
    /// drained by the caller after each step
    #[serde(skip)]
    pub pending_events: Vec<StampedEvent>,
    /// Model states the scripts set on NPCs (`model_state`), in call order (world/model_state.rs)
    #[serde(default)]
    pub model_states: Vec<ModelStateRec>,
    /// Action effects and hidden helper spawns of the last [`RECENT_ACTION_TICKS`] of the current phase,
    /// plus every NPC death (`NpcFx` `die`) of it, for a display that is handed the state
    /// at once (a jump in the timeline, a guest joining): it builds again what the actions' animations and hit effects still
    /// show. Kept by [`World::emit`]; no rule reads it.
    #[serde(default)]
    pub recent_actions: Vec<StampedEvent>,
    /// the phase `recent_actions` belong to
    #[serde(default)]
    pub recent_actions_phase: u8,
    #[serde(default)]
    pub tank_cues: Vec<TankCue>,
    #[serde(default)]
    pub personal_jobs: BTreeMap<Slot, u8>,
}

/// How far back (ticks of the phase) the actions' events stay in [`World::recent_actions`]: the longest hit effect a display
/// still draws, 20 s.
pub const RECENT_ACTION_TICKS: u64 = 1200;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Clock {
    pub phase: u8,
    pub phase_tick: u64,
    /// Added to `phase_tick / 60` to give the journal `pt` (Godot `pull_time`). Equal to the phase `pull_offset`
    /// while the timeline runs; adjusted during the start sequence (01 §15.1).
    pub pull_offset: f64,
    pub paused_by_end: bool,
    /// End of the current phase / mechanic (01 §15.2), computed at phase start. Not in 01 §4.2: added.
    pub end: Option<EndMarker>,
    /// Ticks simulated since the run started (never reset, advanced with `phase_tick` at step 4). Not in 01 §4.2:
    /// added for status countdowns across phases.
    pub run_tick: u64,
    /// Ticks added to every timeline entry (and the mechanic end marker) of the current phase: 1 when the phase
    /// timeline starts at t = 0, 0 when it starts at a later point. Godot plays the AnimationPlayer from 0 without a
    /// seek in the first case and seeks it in the second (SEQ:142-144); measured: from the pull every entry fires one
    /// frame after `fire_tick(t)` (ORA p1/phase__default.jsonl, m1: Fluid Swing 10.53 s at f = 633, Protean 66.06 s
    /// at f = 3965) and with a seek exactly at `fire_tick(t)` (ORA m2, m3, m6). 09-implementation-notes "tea-p1".
    #[serde(default)]
    pub entry_lag: u64,
    /// Godot's `TeaEvents.phase_time` as the scripts read it: set to the start point when the phase starts
    /// (SEQ:132-135), then `+= delta` once per frame in double precision (EVT:47-49, `delta` = 1/60 with
    /// `--fixed-fps 60`). It drifts from `phase_tick / 60` by a few 1e-14 s, which decides strict comparisons made
    /// exactly at a boundary (measured on ORA p2/m4: a Nisi ending at 69.3 + 36 s is still held in the f = 77 sample
    /// of a start at 104 s, 105.3 = 6318 / 60). 09-implementation-notes "tea-p2". Valid while `phase_time_tick ==
    /// phase_tick`; [`World::now`] falls back to `phase_tick / 60` otherwise (a clock moved by hand).
    #[serde(default)]
    pub phase_time: f64,
    #[serde(default)]
    pub phase_time_tick: u64,
}

impl Clock {
    /// Sets the phase clock to `tick`, with Godot's phase time `t` (start of a phase, SEQ:127-135).
    pub fn set_phase_time(&mut self, tick: u64, t: f64) {
        self.phase_tick = tick;
        self.phase_time = t;
        self.phase_time_tick = tick;
    }

    /// One frame of `TeaEvents.advance(delta)` (EVT:47-49) with the tick counter (step 4).
    pub fn advance(&mut self) {
        if self.phase_time_tick == self.phase_tick {
            self.phase_time += 1.0 / crate::TICK_HZ as f64;
            self.phase_time_tick += 1;
        }
        self.phase_tick += 1;
    }
}

/// Where and how the current sequence ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndMarker {
    pub tick: u64,
    pub kind: EndKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EndKind {
    /// `_mechanic_end` (SEQ:148-163): after the entries of step 2, no physics, no clock advance, no sample.
    Mechanic,
    /// Whole phase: `animation_finished` (SEQ:311-313), after the clock advance (step 4), no sample (measured on
    /// ORA `p1/phase__default.jsonl`: last `tick` t = 113.0, `seq_finished` t = 113.0167, no `end_summary`).
    Phase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunState {
    Running,
    Ended { clean: bool },
    ScriptError,
}

/// Script-owned state (mechanics `this` map and strat `this` map), stored here so a snapshot is complete.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScriptState {
    pub mech: Value,
    pub strat: Value,
}

// ---------------------------------------------------------------------------------------------------------------------
// Players
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Player {
    pub slot: Slot,
    pub pilot: Pilot,
    /// ground position (x, z), yalms
    pub pos: Vec2,
    /// height, yalms
    pub y: f64,
    /// vertical speed, yalms/s
    pub vy: f64,
    pub on_floor: bool,
    /// compass deg; None = no model (REC:274-281 writes null)
    pub face: Option<f64>,
    /// horizontal movement velocity this tick in yalms/s, zero while idle or locked
    pub vel: Vec2,
    /// Base movement in yalms/s and the pack's Sprint multiplier.
    pub move_speed: f64,
    #[serde(default = "default_sprint_multiplier")]
    pub sprint_multiplier: f64,
    /// keyed multipliers (P3 heavy slow zones, tea_p3_slow_zones.gd:78-83)
    pub speed_factors: Vec<(String, f64)>,
    /// death-wall edge state (§11.2)
    pub wall_out: bool,
    /// tick at which a pending death-wall line is written (one tick after the exit, §11.2). Not in 01 §5.2: added.
    pub wall_fail_at: Option<u64>,
    /// killed by the death wall (`DeathwallMode::Kill`): out of the fight, later kills of this seat are ignored
    #[serde(default)]
    pub wall_dead: bool,
    /// bot steering state (§14)
    pub nav: BotNav,
    /// knockback / slide in progress (PCH:38)
    pub sliding: bool,
    /// Sprint x1.25 (SEQ:424-438): the end of the Sprint status applied by the Sprint action (R7, `World::use_action`),
    /// in `Clock::run_tick` units; set nowhere else. (Knockback immunity has no such field: it is read from the
    /// statuses, `World::kb_immune`.)
    pub sprint_until: Option<u64>,
    /// R26: the end of a tank invulnerability (Holmgang, Superbolide...) applied by the action (`World::use_action`), in
    /// `Clock::run_tick` units. While it runs the seat takes no hit and no damage death (`World::invulnerable`).
    #[serde(default)]
    pub invuln_until: Option<u64>,
    /// R7: action key -> `Clock::run_tick` at which its recast is over
    #[serde(default)]
    pub recasts: BTreeMap<String, u64>,
    /// P3 Temporal Stasis freeze (player.gd:83-111)
    pub frozen: bool,
    /// ordered by application (party-list order)
    pub statuses: Vec<Status>,
    /// Statuses whose icon timer ran out at step 6 of the previous tick: gone from the sample (REC skips a Debuff
    /// queued for deletion) but still found by `has_status` / `remove_status` until step 6 of this tick, like the
    /// party-list Debuff node that `queue_free` keeps until the end of its Godot frame (measured: ORA p4/m1 status
    /// absent from the sample f = 1536, removed with `status_removed` by P4:867-868 at f = 1537). Not in 01 §8: added.
    #[serde(default)]
    pub expired_statuses: Vec<Status>,
    /// Statuses removed during this tick (`remove_debuff` = `queue_free` of the party-list Debuff, member_container.gd:69-74):
    /// gone from the sample (REC skips a node queued for deletion) but still a child of the aura container until the
    /// end of the Godot frame, so `get_aura` (first child with that name, member_container.gd:124-130) still finds them
    /// and a second `remove_debuff` of the same name in that frame frees the same node again. Measured: ORA human
    /// journal P1 Protean 1 (oracle/human), six Protean hits on the seat in one frame (SEQ:869-873 remove + add each
    /// time) leave FIVE icons. Emptied at the start of the next tick. Not in 01 §8: added.
    #[serde(default)]
    pub queued_statuses: Vec<Status>,
    /// last human input (§6)
    pub input: InputState,
    /// SEQ:856 ; a dead player keeps playing (SPEC §3.4)
    pub dead: bool,
    /// R10 / R12: deaths of this seat prevented so far (`die_or_prevent`)
    #[serde(default)]
    pub prevented_deaths: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) flee: Option<Flee>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Flee {
    pub heading_deg: f64,
    pub until_tick: u64,
}

fn default_sprint_multiplier() -> f64 {
    physics::SPRINT_MULT
}

impl Player {
    /// Effective speed (journal "speed", script move_speed()) = move_speed * sprint_multiplier if sprinting * product(factors).
    pub fn speed(&self, run_tick: u64) -> f64 {
        let mut s = self.move_speed;
        if self.sprinting(run_tick) {
            s *= self.sprint_multiplier;
        }
        for (_, f) in &self.speed_factors {
            s *= f;
        }
        s
    }

    pub fn sprinting(&self, run_tick: u64) -> bool {
        self.sprint_until.is_some_and(|t| run_tick < t)
    }

    pub(crate) fn fleeing(&self, run_tick: u64) -> bool {
        self.flee.is_some_and(|f| run_tick < f.until_tick)
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// NPCs
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NpcSlot {
    pub gen: u32,
    pub npc: Option<Npc>,
    /// journal id, kept after removal so late readers (journal after a restore) can still name the NPC.
    /// Not in 01 §5.3: added.
    pub journal_id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Npc {
    /// script key ("liquid", "rage0"); empty for anonymous NPCs (helpers)
    pub key: String,
    /// ids.toml [npc.<def>]
    pub def: String,
    pub oid: u32,
    /// BNpcName id, 0 = unknown (journal "name_id")
    pub name_id: u32,
    /// format!("{:X}#{}", oid, n) (REC:87-104)
    pub journal_id: String,
    pub pos: Vec2,
    pub y: f64,
    /// compass deg, default 180 (NPC:19)
    pub face: f64,
    /// yalms (SEQ:353-354)
    pub hitbox: f64,
    pub visible: bool,
    pub targetable: bool,
    /// text above the NPC (set_label)
    pub label: Option<Text>,
    /// client filter tag of the label (02 §5.4 `#{ tag }`)
    pub label_tag: Option<String>,
    /// SEQ:252-280
    pub follow: Option<Follow>,
    /// Who holds this NPC's aggro (user ruling 2026-12-02, R6). Every NPC has it; default `None` = nobody: the NPC
    /// chases no one (most NPCs are placed by scripts). Set by the pack (`set_aggro`); a later Provoke action will call
    /// [`World::set_aggro`] too. While it is set the NPC walks to its holder (see [`World::update_aggro_chase`]).
    #[serde(default)]
    pub aggro: Option<Slot>,
    /// The pack pins this NPC in place (`set_stationary`): it keeps its aggro holder but does not walk.
    #[serde(default)]
    pub stationary: bool,
    /// R8: the "expected HP" bar (None: no bar)
    #[serde(default)]
    pub hp: Option<NpcHp>,
    pub facing_locked: bool,
    pub statuses: Vec<Status>,
    pub cast: Option<CastState>,
    /// the NPC wears the model of this seat (display only, P4:1043-1046)
    pub body_of: Option<Slot>,
    /// persistent tint of the NPC (`npc_tint`, R23: the True Heart turns gold after the 4 crystals): the theme colour key
    /// (`theme.toml`), None = the model's own colours
    #[serde(default)]
    pub tint: Option<String>,
    pub owner: Owner,
}

/// R8: an NPC's "expected HP" curve, resolved in phase ticks when attached (`World::set_hp_curve`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NpcHp {
    /// `HpCurveDef::key`
    pub curve: String,
    /// (phase tick, percent), sorted by tick
    pub points: Vec<(u64, f64)>,
    pub max_hp: Option<u64>,
    /// next checkpoint to journal
    pub next: usize,
    /// requirements: (when, at most, fail text key)
    pub require: Vec<(crate::defs::HpWhen, f64, String)>,
    /// text args of the requirements' fail messages (given at `set_hp_curve`)
    pub args: Vec<(String, TextArg)>,
}

impl NpcHp {
    /// HP % at `tick`: linear between checkpoints, the first value before the first, the last after the last.
    pub fn pct_at(&self, tick: u64) -> f64 {
        let p = &self.points;
        let Some(first) = p.first() else { return 100.0 };
        if tick <= first.0 {
            // several points at the first tick: the last of them (a step)
            return p.iter().take_while(|x| x.0 == first.0).last().map_or(first.1, |x| x.1);
        }
        for w in p.windows(2) {
            let (a, b) = (w[0], w[1]);
            if tick >= a.0 && tick < b.0 {
                let f = (tick - a.0) as f64 / (b.0 - a.0) as f64;
                return a.1 + (b.1 - a.1) * f;
            }
        }
        p.last().map_or(100.0, |x| x.1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Follow {
    pub slot: Slot,
    /// yalms
    pub dist: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CastState {
    pub aid: u32,
    pub start_tick: u64,
    pub cast_s: f64,
    pub target: Option<EntityRef>,
    pub bar: bool,
}

// ---------------------------------------------------------------------------------------------------------------------
// Statuses
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub sid: u32,
    /// logical key (has/remove by name, SEQ:410-418) ; journal "name"
    pub name: String,
    /// index into StatusDef::ids (0 for single-id statuses), e.g. Nisi alpha..delta (P2:59-60)
    pub variant: u8,
    /// 0 = not stackable (journal "stacks":0, measured)
    pub stacks: u32,
    /// seconds ; 0 = permanent ; >= 3600 = "until resolved" (debuff.gd:14, 42-46)
    pub duration: f64,
    /// phase_tick of application
    pub applied_tick: u64,
    /// `Clock::run_tick` of application: icon timers keep running across a phase change (statuses stay, 01 §15.3),
    /// so the countdown uses the run clock. Not in 01 §8: added.
    pub applied_run_tick: u64,
    pub param: Option<u32>,
    pub source: Option<EntityRef>,
    /// Insertion order among the statuses of the world (`World::next_seq`): the child order of the aura container,
    /// which decides the "first status of that name" when removed or expired ones are still found (`Player::queued_statuses`).
    #[serde(default)]
    pub order: u64,
}

impl Status {
    /// Ticks elapsed since application, as the party-list icon timer sees them at a sample taken with the clock at
    /// `run_tick` (already advanced): `e = run_tick - applied_run_tick` (measured, see `rem`). 01 §8.3 writes
    /// `phase_tick - applied_tick + 1` with the clock BEFORE the advance: same value.
    pub fn elapsed(&self, run_tick: u64) -> u64 {
        run_tick.saturating_sub(self.applied_run_tick)
    }

    /// Journal `rem`: `duration - floor(e / 60)` (debuff.gd:87-90: `remaining -= 1` each second). Measured on ORA
    /// `p2/m3_missiles_enumeration__default.jsonl` (`dur` 28.28 -> `rem` 28.28 at e = 1, 27.28 at e = 60): 01 §8.3
    /// writes `ceil(d) - floor(e / 60)`, only equal for whole durations. 0 for a permanent status (timer stopped,
    /// debuff.gd:43-44).
    pub fn rem(&self, run_tick: u64) -> f64 {
        if self.duration <= 0.0 {
            return self.duration;
        }
        self.duration - (self.elapsed(run_tick) / TICK_HZ as u64) as f64
    }

    /// Journal `tick_left`: time before the next decrement, `1 - (e mod 60) / 60` (REC:265-269); 0 when permanent.
    pub fn tick_left(&self, run_tick: u64) -> f64 {
        if self.duration <= 0.0 {
            return 0.0;
        }
        1.0 - (self.elapsed(run_tick) % TICK_HZ as u64) as f64 / TICK_HZ as f64
    }

    /// The status disappears at step 6 of the tick where `e = ceil(duration) * 60` (debuff.gd:87-92). Durations
    /// >= 3600 s also count down (the timer runs, only the label is hidden, debuff.gd:32-34, 46).
    pub fn expired(&self, run_tick: u64) -> bool {
        self.duration > 0.0 && self.elapsed(run_tick) >= self.duration.ceil() as u64 * TICK_HZ as u64
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Visuals, markers, tethers
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Shape {
    Circle { r: f64 },
    Cone { r: f64, angle_deg: f64 },
    /// from origin along bearing, full width
    Rect { length: f64, width: f64 },
    /// Concentric radii, matching the mechanical test `geom::in_donut`.
    Donut { inner: f64, outer: f64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Telegraph {
    pub seq: u64,
    pub shape: Shape,
    pub origin: Vec2,
    pub bearing: f64,
    pub spawned_tick: u64,
    pub life_s: f64,
    /// theme key (03-pack-format.md, theme.toml), never an RGBA literal in scripts
    pub color: String,
    /// life < 1.0 s : "snapshot flash", hidden when the viewer turns snapshots off (SEQ:821-824)
    pub flash: bool,
    /// stand-in of a game effect: the client hides it when it has that effect (02 §5.4)
    pub standin_of: Option<String>,
    pub owner: Owner,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BaitPreview {
    pub seq: u64,
    pub shape: Shape,
    pub duration_s: f64,
    pub start_tick: u64,
    pub pick: ScriptCall,
    pub origin: Option<ScriptCall>,
    pub color: String,
    pub owner: Owner,
    pub last_pick: Option<Slot>,
    pub last_origin: Option<Vec2>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tether {
    pub src: EntityRef,
    pub tgt: EntityRef,
    /// game tether id
    pub tether: u32,
    pub owner: Owner,
}

/// A game headmarker (`icon`, `Headmarker` event) or a visual-only marker without game id (`marker`, Waju `LC_1`…).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Headmarker {
    pub tgt: EntityRef,
    pub icon: Option<u32>,
    pub marker: Option<String>,
    pub owner: Owner,
    /// `Clock::run_tick` at which it was put (for a display's "age")
    #[serde(default)]
    pub tick: u64,
}

/// A VFX played on an actor (`vfx(who, path)`), kept until the owner phase ends (a per-actor VFX list for display layers: the
/// game path and when it spawned). One record per (actor, path): a new spawn replaces the older one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VfxRecord {
    pub tgt: EntityRef,
    pub path: String,
    /// `Clock::run_tick` of the (latest) spawn
    pub tick: u64,
    pub owner: Owner,
}

/// Phase that created an object; used by the automatic stop at phase end (01 §10.4, §15.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owner {
    pub phase: u8,
}

// ---------------------------------------------------------------------------------------------------------------------
// Timers and tweens
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Timer {
    pub seq: u64,
    pub fire_tick: u64,
    pub action: TimerAction,
    pub owner: Owner,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TimerAction {
    /// `after(delay, fn, args)` (02 §5.1)
    Script(ScriptCall),
    /// End of `helper_cast` (SEQ:397-401): effect at `pos`, then the helper is removed.
    HelperCastEnd { npc: NpcId, aid: u32, pos: Vec2 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tween {
    pub seq: u64,
    pub subject: EntityRef,
    pub from: Option<Vec2>,
    pub to: Vec2,
    pub to_y: Option<f64>,
    pub duration_s: f64,
    pub elapsed_ticks: u32,
    pub ease: Ease,
    pub owner: Owner,
    pub kind: TweenKind,
    pub on_done: Option<ScriptCall>,
    /// height at the first step (captured with `from`)
    pub from_y: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TweenKind {
    NpcMove,
    Knockback,
    /// slide_to (§14.2)
    Slide,
    /// human Dash (PMC:268-275): cubic out, does not set `sliding`
    Dash,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ease {
    Linear,
    CubicOut,
}

impl Ease {
    /// Godot Tween: TRANS_LINEAR, TRANS_CUBIC + EASE_OUT = (t - 1)^3 + 1.
    pub fn apply(self, t: f64) -> f64 {
        match self {
            Ease::Linear => t,
            Ease::CubicOut => {
                let u = t - 1.0;
                u * u * u + 1.0
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Fails, choices, bots
// ---------------------------------------------------------------------------------------------------------------------

/// counted: adds to fail_count ; listed: has a fail-list line (Fail event, journal `fail`).
/// fail/kill: counted + listed ; death wall (ListedNotCounted): listed only ; count_death: counted only.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FailRecord {
    pub phase_tick: u64,
    pub text: Text,
    pub counted: bool,
    pub listed: bool,
    pub death_of: Option<Slot>,
    /// phase index (per-sequence `fail_count` of `seq_finished`, REC:174-175). Not in 01 §11: added.
    pub phase: u8,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ChoiceState {
    /// per run, displayed in the UI and in the journal header
    pub seed: u64,
    /// user tokens: fixed value or die (decl defaults overridden by RunConfig::choices)
    pub settings: BTreeMap<String, ChoiceSetting>,
    /// everything drawn in this run (tokens on the timeline)
    pub resolved: BTreeMap<String, ResolvedChoice>,
    /// `ChoiceDecl::never_rolled` per key (only keys that have some): a draw skips these options.
    #[serde(default)]
    pub never_rolled: BTreeMap<String, Vec<u32>>,
    /// Random outcomes selected on a practice rewind, replayed even if setup draws them early.
    /// Separate from user settings so the next attempt can roll them again.
    #[serde(default)]
    pub practice_rolls: BTreeMap<String, u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ResolvedChoice {
    pub value: u32,
    pub count: u32,
    pub drawn: bool,
    pub at_tick: u64,
    /// draw order in the run (journal header `rolled` keeps it, REC:320-323). Not in 01 §13.2: added.
    pub order: u32,
    /// phase index at the draw (header key `P<phase>.<key>`, REC:323). Not in 01 §13.2: added.
    pub phase: u8,
    /// how the key was drawn (journal schema 2 `draws[].kind`). Not in 01 §13.2: added.
    #[serde(default)]
    pub kind: DrawKind,
    /// where the value came from (journal schema 2 `draws[].source`). Not in 01 §13.2: added.
    #[serde(default)]
    pub source: DrawSource,
}

/// Kind of a draw, as the oracle schema 2 names it (`rng_draw.kind`, oracle/README.md).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DrawKind {
    /// menu choice (`choice`)
    #[default]
    Choice,
    /// hidden roll (`roll`)
    Roll,
    /// one round of `roll_shuffle`
    RollShuffle,
    /// menu choice declared with a fixed default (`choice_or`, SEQ:658-666): forced, it is a config read then a
    /// draw (oracle `config_read` + `rng_draw` kind "choice_or"); not forced, the fixed default (no draw).
    ChoiceOr,
}

/// Origin of a drawn value (`rng_draw.source`): `Rng` = drawn from the key's stream, `Forced` = user token
/// (`--choice`), `Default` = fixed default of the declaration (Godot `choice_or` default: a `config_read` with
/// outcome `default` in the oracle, no draw).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DrawSource {
    #[default]
    Rng,
    Forced,
    Default,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BotNav {
    /// current walk target (waypoint or final), PCH:44
    pub target: Option<Vec2>,
    /// PCH:45
    pub at_target: bool,
    /// set when detouring (SEQ:473-486 `_final_dest`)
    pub final_dest: Option<Vec2>,
    /// move_via route (SEQ:447-470)
    pub via: Option<Via>,
    /// y, SEQ:505-507
    pub detour_extra: f64,
    /// last destination ordered for a HUMAN slot (strat ghost, PLAN "Fantôme")
    pub ghost: Option<Vec2>,
    /// destination parked by hold_moves (generic P4:714-719)
    pub held: Option<Vec2>,
    pub hold: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Via {
    pub cur: Vec2,
    pub rest: Vec<Vec2>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AvoidZone {
    pub key: String,
    pub center: Vec2,
    pub r: f64,
    pub soft: bool,
    pub owner: Owner,
}

// ---------------------------------------------------------------------------------------------------------------------
// Construction and basic accessors
// ---------------------------------------------------------------------------------------------------------------------

impl Player {
    /// A party member at its spawn point (01 §15.1 step 1): height `party.height`, falling, facing the arena centre
    /// (`look_at_direction(look_direction = ZERO)` in `_ready`, PCH:46, PCH:164).
    pub fn spawn(slot: Slot, pilot: Pilot, pos: Vec2, height: f64) -> Player {
        let to_center = crate::geom::CENTER - pos;
        // A human seat's model is not turned: `look_at_direction` returns at once for a keyboard-driven player
        // (PCH:242-243), the model keeps its scene rotation, north (measured: ORA human journals, the seat without
        // --spectate has face 0.0 from f = 0; oracle/human).
        let face = if pilot == Pilot::Human {
            0.0
        } else if to_center.length_squared() > 0.0 {
            crate::geom::bearing_of(to_center)
        } else {
            0.0
        };
        Player {
            slot,
            pilot,
            pos,
            y: height,
            vy: 0.0,
            on_floor: false,
            face: Some(face),
            vel: Vec2::ZERO,
            move_speed: BOT_SPEED,
            sprint_multiplier: default_sprint_multiplier(),
            speed_factors: Vec::new(),
            wall_out: false,
            wall_fail_at: None,
            wall_dead: false,
            nav: BotNav { target: None, at_target: true, ..BotNav::default() },
            sliding: false,
            sprint_until: None,
            invuln_until: None,
            recasts: BTreeMap::new(),
            frozen: false,
            statuses: Vec::new(),
            expired_statuses: Vec::new(),
            queued_statuses: Vec::new(),
            input: InputState::default(),
            dead: false,
            prevented_deaths: 0,
            flee: None,
        }
    }
}

impl World {
    /// An empty world for `config`, players at the party spawn points. `Sim::start` builds it; tests may too.
    pub fn new(config: RunConfig, party: &crate::defs::PartyDef) -> World {
        let players = Slot::ALL.map(|s| {
            let mut player = Player::spawn(s, config.pilots[s.index()], party.spawn[s.index()], party.height);
            player.move_speed = party.movement.run_speed;
            player.sprint_multiplier = party.movement.sprint_multiplier;
            player
        });
        let seed = config.seed;
        World {
            config,
            clock: Clock {
                phase: 0,
                phase_tick: 0,
                pull_offset: 0.0,
                paused_by_end: false,
                end: None,
                run_tick: 0,
                entry_lag: 0,
                phase_time: 0.0,
                phase_time_tick: 0,
            },
            frame: 0,
            run_state: RunState::Running,
            players,
            npcs: Vec::new(),
            npc_keys: BTreeMap::new(),
            oid_spawns: BTreeMap::new(),
            tethers: Vec::new(),
            headmarkers: Vec::new(),
            vfx_log: Vec::new(),
            telegraphs: Vec::new(),
            baits: Vec::new(),
            avoid_zones: Vec::new(),
            timers: Vec::new(),
            ground_cast: None,
            tweens: Vec::new(),
            vulns: BTreeMap::new(),
            fails: Vec::new(),
            fail_count: 0,
            prevented_deaths_players: 0,
            prevented_deaths_bots: 0,
            time_stops: Vec::new(),
            weather: None,
            map_orders: Vec::new(),
            choices: ChoiceState { seed, ..Default::default() },
            options: BTreeMap::new(),
            script: ScriptState { mech: Value::empty_map(), strat: Value::empty_map() },
            next_seq: 0,
            pending_params: BTreeMap::new(),
            timer_late: false,
            seek_protection: false,
            pending_events: Vec::new(),
            model_states: Vec::new(),
            recent_actions: Vec::new(),
            recent_actions_phase: 0,
            tank_cues: Vec::new(),
            personal_jobs: BTreeMap::new(),
        }
    }

    /// Phase time in seconds as Godot's scripts read it (01 §2.2: `phase_tick / 60`, accumulated like
    /// `TeaEvents.phase_time`, see [`Clock::phase_time`]).
    pub fn now(&self) -> f64 {
        if self.clock.phase_time_tick == self.clock.phase_tick {
            self.clock.phase_time
        } else {
            self.clock.phase_tick as f64 / TICK_HZ as f64
        }
    }

    /// Godot `pull_time` (EVT:31-35).
    pub fn pull_time(&self) -> f64 {
        self.clock.pull_offset + self.now()
    }

    pub fn owner(&self) -> Owner {
        Owner { phase: self.clock.phase }
    }

    pub fn is_running(&self) -> bool {
        self.run_state == RunState::Running
    }

    pub(crate) fn next_seq(&mut self) -> u64 {
        let s = self.next_seq;
        self.next_seq += 1;
        s
    }

    /// Pushes an event stamped with the current frame and clock.
    pub fn emit(&mut self, ev: SimEvent) {
        let ev = StampedEvent {
            frame: self.frame,
            phase_tick: self.clock.phase_tick,
            pull_offset: self.clock.pull_offset,
            ev,
        };
        // A hidden caster can disappear in the same tick as its hit. A client
        // rebuilding that hit after a seek still needs its original heading.
        if matches!(ev.ev, SimEvent::ActionEffect { .. } | SimEvent::NpcSpawned { visible: false, targetable: false, .. })
            || ev.is_death() || ev.ev.npc_timeline().is_some() {
            // (the log is a few records: the window is cut here, the view takes the ones in it)
            if self.recent_actions_phase != self.clock.phase {
                self.recent_actions.clear();
                self.recent_actions_phase = self.clock.phase;
            }
            let now = self.clock.phase_tick;
            self.recent_actions.retain(|e| e.is_death() || e.phase_tick + RECENT_ACTION_TICKS >= now);
            self.recent_actions.push(ev.clone());
        }
        self.pending_events.push(ev);
    }

    pub fn player(&self, slot: Slot) -> &Player {
        &self.players[slot.index()]
    }

    pub fn player_mut(&mut self, slot: Slot) -> &mut Player {
        &mut self.players[slot.index()]
    }

    pub fn npc(&self, id: NpcId) -> Option<&Npc> {
        self.npcs.get(id.index as usize).filter(|s| s.gen == id.gen).and_then(|s| s.npc.as_ref())
    }

    pub fn npc_mut(&mut self, id: NpcId) -> Option<&mut Npc> {
        self.npcs.get_mut(id.index as usize).filter(|s| s.gen == id.gen).and_then(|s| s.npc.as_mut())
    }

    /// NPC currently bound to a script key.
    pub fn npc_id(&self, key: &str) -> Option<NpcId> {
        self.npc_keys.get(key).copied().filter(|id| self.npc(*id).is_some())
    }

    pub fn npc_by_key(&self, key: &str) -> Option<&Npc> {
        self.npc_id(key).and_then(|id| self.npc(id))
    }

    /// Live NPCs in spawn order.
    pub fn live_npcs(&self) -> impl Iterator<Item = (NpcId, &Npc)> {
        self.npcs.iter().enumerate().filter_map(|(i, s)| {
            s.npc.as_ref().map(|n| (NpcId { index: i as u32, gen: s.gen }, n))
        })
    }

    /// Resolves a script designation: role key "t1".."r2" or NPC script key (02 §4).
    pub fn entity(&self, who: &str) -> Option<EntityRef> {
        if let Some(s) = Slot::from_key(who) {
            return Some(EntityRef::Player(s));
        }
        self.npc_id(who).map(EntityRef::Npc)
    }

    /// Ground position of an entity (`pos_of`, SEQ:349-350). None for a removed NPC.
    pub fn pos_of(&self, e: EntityRef) -> Option<Vec2> {
        match e {
            EntityRef::Player(s) => Some(self.player(s).pos),
            EntityRef::Npc(id) => self.npc(id).map(|n| n.pos),
        }
    }

    /// Facing of an entity in compass degrees (None for a player without model or a removed NPC).
    pub fn face_of(&self, e: EntityRef) -> Option<f64> {
        match e {
            EntityRef::Player(s) => self.player(s).face,
            EntityRef::Npc(id) => self.npc(id).map(|n| n.face),
        }
    }

    pub fn height_of(&self, e: EntityRef) -> Option<f64> {
        match e {
            EntityRef::Player(s) => Some(self.player(s).y),
            EntityRef::Npc(id) => self.npc(id).map(|n| n.y),
        }
    }

    pub fn alive(&self, slot: Slot) -> bool {
        !self.player(slot).dead
    }

    /// R12: the prevented-deaths setting of this seat's current pilot is on.
    pub fn immortal(&self, slot: Slot) -> bool {
        self.config.immortal_for(self.player(slot).pilot)
    }

    /// R10 / R12: deaths prevented so far, both kinds.
    pub fn prevented_deaths(&self) -> u32 {
        self.prevented_deaths_players + self.prevented_deaths_bots
    }

    /// R12: records a prevented death of this seat (by its current pilot).
    fn count_prevented(&mut self, slot: Slot) {
        self.player_mut(slot).prevented_deaths += 1;
        if self.player(slot).pilot == Pilot::Human {
            self.prevented_deaths_players += 1;
        } else {
            self.prevented_deaths_bots += 1;
        }
    }

    /// R10 / R12: the seat dies, or (practice setting of its pilot) the death is prevented and counted.
    pub(crate) fn die_or_prevent(&mut self, slot: Slot) {
        if self.immortal(slot) {
            self.count_prevented(slot);
        } else {
            self.player_mut(slot).dead = true;
        }
    }

    pub fn is_human(&self, slot: Slot) -> bool {
        self.player(slot).pilot == Pilot::Human
    }

    /// Positions of the 8 seats, dead included (`roles_where` reads them all, SEQ:741-742).
    pub fn positions(&self) -> [Vec2; 8] {
        Slot::ALL.map(|s| self.player(s).pos)
    }

    /// Seats (seat order, dead included) whose position passes `test` (SEQ:741-742).
    pub fn roles_where(&self, mut test: impl FnMut(Vec2) -> bool) -> Vec<Slot> {
        Slot::ALL.into_iter().filter(|s| test(self.player(*s).pos)).collect()
    }

    /// Effective speed of a seat, yalms/s (journal "speed", 02 §5.3 `move_speed`).
    pub fn move_speed(&self, slot: Slot) -> f64 {
        self.player(slot).speed(self.clock.run_tick)
    }

    /// `bot_destination` (02 §5.3, P2:1278): `final_dest` when detouring, else the walk target.
    /// R13: where the bot finally means to go: its detour destination, else the end of its route, else its guide point.
    pub fn walk_goal(&self, slot: Slot) -> Option<Vec2> {
        let nav = &self.player(slot).nav;
        if let Some(d) = nav.final_dest {
            return Some(d);
        }
        if let Some(v) = &nav.via {
            return Some(v.rest.last().copied().unwrap_or(v.cur));
        }
        nav.target
    }

    pub fn bot_destination(&self, slot: Slot) -> Option<Vec2> {
        let nav = &self.player(slot).nav;
        nav.final_dest.or(nav.target)
    }

    /// `faces(role, point, half_deg)` (SEQ:703-712).
    pub fn faces(&self, slot: Slot, point: Vec2, half_deg: f64) -> bool {
        let p = self.player(slot);
        crate::geom::faces(p.pos, p.face, point, half_deg)
    }

    /// Fail count of the current phase only (Godot per-sequence `fail_count`, REC:174-175).
    pub fn phase_fail_count(&self) -> u32 {
        let phase = self.clock.phase;
        self.fails.iter().filter(|f| f.counted && f.phase == phase).count() as u32
    }

    /// Lines written in the fail list (journal verdict `fails_listed`).
    pub fn fails_listed(&self) -> u32 {
        self.fails.iter().filter(|f| f.listed).count() as u32
    }

    /// Snapshot as JSON (tests, debugging, 01 §4.2). Floats round-trip exactly (`float_roundtrip`).
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Restores a snapshot written by [`World::to_json`]; `pending_events` comes back empty.
    pub fn from_json(s: &str) -> Result<World, serde_json::Error> {
        serde_json::from_str(s)
    }

    /// `debug_enabled(tag)` (02 §5.1).
    pub fn debug_enabled(&self, tag: &str) -> bool {
        self.config.debug_tags.contains(tag)
    }
}
