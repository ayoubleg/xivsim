//! Client projection of the world (04 §5.1): what a display needs, never the script state nor the timers.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::types::{NpcId, Pilot, Slot, Text, Vec2};
use crate::world::{AvoidZone, BaitPreview, CastState, FailRecord, Headmarker, RunState, Status, Telegraph, Tether, TimeStop, VfxRecord, World};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorldView {
    pub phase: u8,
    pub phase_tick: u64,
    pub run_tick: u64,
    pub pull_offset: f64,
    pub frame: u64,
    pub run_state: RunState,
    pub players: Vec<PlayerView>,
    pub npcs: Vec<NpcView>,
    pub telegraphs: Vec<Telegraph>,
    pub baits: Vec<BaitPreview>,
    pub tethers: Vec<Tether>,
    pub headmarkers: Vec<Headmarker>,
    /// VFX played on actors with their spawn tick (`run_tick`), for display layers (an optional extension filters on them)
    #[serde(default)]
    pub vfx: Vec<VfxRecord>,
    /// debug layer
    pub avoid_zones: Vec<AvoidZone>,
    pub fails: Vec<FailRecord>,
    pub fail_count: u32,
    /// resolved choices (tokens): key -> value
    pub choices: BTreeMap<String, u32>,
    /// R9: the pack options in effect (id -> value), for the interface and the display aids
    #[serde(default)]
    pub options: BTreeMap<String, crate::defs::OptionValue>,
    /// R10 / R12: the practice settings of this run (prevented deaths of human-piloted seats / of bot seats) and how
    /// many deaths each prevented so far
    #[serde(default)]
    pub immortal_players: bool,
    #[serde(default)]
    pub immortal_bots: bool,
    #[serde(default)]
    pub prevented_deaths_players: u32,
    #[serde(default)]
    pub prevented_deaths_bots: u32,
    /// Time stops of the shown phase (`World::time_stops`): a display holds the level, the players and the actors that
    /// are not exempt still inside a window, with [`WorldView::held`] / [`WorldView::held_clock`]
    #[serde(default)]
    pub time_stops: Vec<TimeStop>,
    /// The weather the scripts set (`World::weather`): a display shows that entry of the territory's environment file
    #[serde(default)]
    pub weather: Option<crate::Weather>,
    /// The level orders the scripts sent (`World::map_orders`): a display merges them with the pack's own orders
    #[serde(default, deserialize_with = "crate::serde_util::tail")]
    pub map_orders: Vec<crate::MapOrderRec>,
    /// The model states the scripts set on NPCs (`World::model_states`), the ones a display still needs (`ModelStateRec::needed`): the
    /// display takes the state in force at its clock (`ModelStateRec::state_of`). The LAST field of the view.
    #[serde(default, deserialize_with = "crate::serde_util::tail")]
    pub model_states: Vec<crate::ModelStateRec>,
    /// The phase's deaths and last 20 s of actions and hidden helper spawns (`World::recent_actions`), carried by the full state only (the
    /// frames' deltas leave it as it was): what a display that has just been handed the state builds the hit effects and the
    /// actions' animations still going from. Appended the same way as `map_orders` and `model_states`.
    #[serde(default, deserialize_with = "crate::serde_util::tail")]
    pub recent_actions: Vec<crate::StampedEvent>,
    /// Current instructions from the strategy, including when taking over a bot.
    #[serde(default, deserialize_with = "crate::serde_util::tail")]
    pub tank_cues: Vec<crate::TankCue>,
    /// Active character jobs, separate from the pack's default seats.
    #[serde(default, deserialize_with = "crate::serde_util::tail")]
    pub personal_jobs: BTreeMap<Slot, u8>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerView {
    pub slot: Slot,
    pub pilot: Pilot,
    pub pos: Vec2,
    pub y: f64,
    pub face: Option<f64>,
    pub alive: bool,
    /// effective speed, yalms/s
    pub speed: f64,
    pub sliding: bool,
    /// the client animates a forced march with the walk cycle (01 §14.2)
    pub slide_walk: bool,
    pub statuses: Vec<Status>,
    /// strat ghost of a human seat
    pub ghost: Option<Vec2>,
    /// where a bot walks (detour target included)
    pub destination: Option<Vec2>,
    /// R7 player actions: action key -> `Clock::run_tick` at which its recast is over (`Player::recasts`), for the
    /// interface's action bar
    #[serde(default)]
    pub recasts: BTreeMap<String, u64>,
    /// R10 / R12: the prevented-deaths (training invulnerability) setting of this seat's pilot is on. The sim has no
    /// player HP, only alive / dead from fail rules.
    #[serde(default)]
    pub immortal: bool,
    /// R10 / R12: deaths of this seat prevented so far
    #[serde(default)]
    pub prevented_deaths: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NpcView {
    pub id: NpcId,
    pub key: String,
    pub def: String,
    pub oid: u32,
    pub name_id: u32,
    pub journal_id: String,
    pub pos: Vec2,
    pub y: f64,
    pub face: f64,
    pub hitbox: f64,
    pub visible: bool,
    pub targetable: bool,
    pub label: Option<Text>,
    pub label_tag: Option<String>,
    pub statuses: Vec<Status>,
    pub cast: Option<CastState>,
    pub body_of: Option<Slot>,
    /// persistent tint (`Npc::tint`): theme colour key
    #[serde(default)]
    pub tint: Option<String>,
    /// who holds this NPC's aggro (`Npc::aggro`), for the interface
    #[serde(default)]
    pub aggro: Option<Slot>,
    /// R8: the "expected HP" bar (None: no bar)
    #[serde(default)]
    pub hp: Option<HpBar>,
}

/// R8: an NPC's expected-HP bar as the interface shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HpBar {
    /// percent now
    pub pct: f64,
    /// max HP when the pack gives it (the bar can then show HP = pct * max / 100)
    pub max_hp: Option<u64>,
    /// the checkpoints, (phase tick, percent): a client recomputes `pct` from them and the clock
    pub points: Vec<(u64, f64)>,
}

impl HpBar {
    pub fn of(h: &crate::world::NpcHp, phase_tick: u64) -> HpBar {
        HpBar { pct: h.pct_at(phase_tick), max_hp: h.max_hp, points: h.points.clone() }
    }

    /// `pct` at another tick (same rule as `NpcHp::pct_at`)
    pub fn pct_at(&self, tick: u64) -> f64 {
        crate::world::NpcHp {
            curve: String::new(),
            points: self.points.clone(),
            max_hp: self.max_hp,
            next: 0,
            require: Vec::new(),
            args: Vec::new(),
        }
        .pct_at(tick)
    }
}

impl WorldView {
    pub fn of(w: &World) -> WorldView {
        let rt = w.clock.run_tick;
        let slides: Vec<_> = w
            .tweens
            .iter()
            .filter(|t| t.kind == crate::world::TweenKind::Slide)
            .map(|t| t.subject)
            .collect();
        WorldView {
            phase: w.clock.phase,
            phase_tick: w.clock.phase_tick,
            run_tick: rt,
            pull_offset: w.clock.pull_offset,
            frame: w.frame,
            run_state: w.run_state,
            players: w
                .players
                .iter()
                .map(|p| PlayerView {
                    slot: p.slot,
                    pilot: p.pilot,
                    pos: p.pos,
                    y: p.y,
                    face: p.face,
                    alive: !p.dead,
                    speed: p.speed(rt),
                    sliding: p.sliding,
                    slide_walk: slides.contains(&crate::types::EntityRef::Player(p.slot)),
                    statuses: p.statuses.clone(),
                    ghost: p.nav.ghost,
                    destination: p.nav.final_dest.or(p.nav.target),
                    recasts: p.recasts.clone(),
                    immortal: w.config.immortal_for(p.pilot),
                    prevented_deaths: p.prevented_deaths,
                })
                .collect(),
            npcs: w
                .live_npcs()
                .map(|(id, n)| NpcView {
                    id,
                    key: n.key.clone(),
                    def: n.def.clone(),
                    oid: n.oid,
                    name_id: n.name_id,
                    journal_id: n.journal_id.clone(),
                    pos: n.pos,
                    y: n.y,
                    face: n.face,
                    hitbox: n.hitbox,
                    visible: n.visible,
                    targetable: n.targetable,
                    label: n.label.clone(),
                    label_tag: n.label_tag.clone(),
                    // An NPC status ends at its duration in the world (`World::expire_statuses`, step 6 of every tick),
                    // so the view needs no filter of its own.
                    statuses: n.statuses.clone(),
                    cast: n.cast.clone(),
                    body_of: n.body_of,
                    tint: n.tint.clone(),
                    aggro: n.aggro,
                    hp: n.hp.as_ref().map(|h| HpBar::of(h, w.clock.phase_tick)),
                })
                .collect(),
            telegraphs: w.telegraphs.clone(),
            baits: w.baits.clone(),
            tethers: w.tethers.clone(),
            headmarkers: w.headmarkers.clone(),
            vfx: w.vfx_log.clone(),
            avoid_zones: w.avoid_zones.clone(),
            fails: w.fails.clone(),
            fail_count: w.fail_count,
            choices: w.choices.resolved.iter().map(|(k, r)| (k.clone(), r.value)).collect(),
            options: w.options.clone(),
            immortal_players: w.config.immortal_players,
            immortal_bots: w.config.immortal_bots,
            prevented_deaths_players: w.prevented_deaths_players,
            prevented_deaths_bots: w.prevented_deaths_bots,
            time_stops: w.time_stops.iter().filter(|s| s.phase == w.clock.phase).cloned().collect(),
            weather: w.weather,
            map_orders: w.map_orders.clone(),
            model_states: crate::ModelStateRec::needed(&w.model_states, w.clock.phase, w.clock.phase_tick),
            tank_cues: w.tank_cues.clone(),
            personal_jobs: w.personal_jobs.clone(),
            recent_actions: if w.recent_actions_phase == w.clock.phase { w.recent_actions.iter().filter(|e| e.is_death() || e.phase_tick + crate::world::RECENT_ACTION_TICKS >= w.clock.phase_tick).cloned().collect() } else { Vec::new() },
        }
    }

    /// The time stop holding the shown tick, if any.
    pub fn held(&self) -> Option<&TimeStop> {
        crate::world::window_at(&self.time_stops, self.phase, self.phase_tick)
    }

    /// Phase seconds `t` on the clock of what a time stop holds still (see [`crate::world::held_clock`]).
    pub fn held_clock(&self, t: f64) -> f64 {
        crate::world::held_clock(&self.time_stops, self.phase, t)
    }

    /// Whether the actor of NPC `key` (None: a player) is held by the time stop holding now.
    pub fn is_held(&self, npc_key: Option<&str>) -> bool {
        self.held().is_some_and(|s| npc_key.is_none_or(|k| !s.exempt.iter().any(|e| e == k)))
    }
}
