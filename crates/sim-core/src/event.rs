//! Output event bus (01 §7). Same names and payloads as `TeaEvents` (EVT:12-29) and the oracle journal (REC:47-66).

use serde::{Deserialize, Serialize};

use crate::script::ScriptErrorInfo;
use crate::types::{EntityRef, NpcId, Slot, Text, Vec2};
use crate::world::{DrawKind, DrawSource};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StampedEvent {
    pub frame: u64,
    pub phase_tick: u64,
    /// Journal `pt = pull_offset + t`, `t = phase_tick / 60`. During the start sequence the value is set so that `pt`
    /// equals Godot's `pull_time` at that moment (01 §15.1: setup at pt 0, skip_to at pt = phase pull_offset).
    pub pull_offset: f64,
    pub ev: SimEvent,
}

impl StampedEvent {
    pub fn t(&self) -> f64 {
        self.phase_tick as f64 / crate::TICK_HZ as f64
    }
    pub fn pt(&self) -> f64 {
        self.pull_offset + self.t()
    }
    /// An NPC's death (`NpcFx` `die`): a state a display needs for the whole phase, not only for a few seconds.
    pub fn is_death(&self) -> bool {
        matches!(&self.ev, SimEvent::NpcFx { fx, .. } if fx == "die")
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SimEvent {
    /// EVT phase_started (0-based)
    PhaseStarted { phase: u8 },
    NpcSpawned {
        id: NpcId,
        oid: u32,
        name_id: u32,
        name: Text,
        hitbox: f64,
        visible: bool,
        targetable: bool,
        pos: Vec2,
        y: f64,
        face: f64,
    },
    NpcRemoved { id: NpcId },
    CastStarted { src: EntityRef, aid: u32, cast_s: f64, tgt: Option<EntityRef> },
    ActionEffect { src: EntityRef, aid: u32, targets: Vec<EntityRef>, pos: Option<Vec2> },
    StatusAdded { tgt: EntityRef, sid: u32, dur: f64, src: Option<EntityRef> },
    /// P4 only (P4:1744)
    StatusParam { tgt: EntityRef, sid: u32, param: u32 },
    StatusRemoved { tgt: EntityRef, sid: u32 },
    TetherCreated { src: EntityRef, tgt: EntityRef, tether: u32 },
    /// `tgt` = None: Godot emitted `tether_removed(src, null)` (P4:1585 `npcs.get(key)` of a projection already gone)
    TetherRemoved { src: EntityRef, tgt: Option<EntityRef> },
    Headmarker { tgt: EntityRef, icon: u32 },
    VfxSpawned { tgt: EntityRef, path: String },
    /// declared, never emitted by TEA (EVT:26)
    DirectorUpdate { category: u32 },
    NpcYell { src: EntityRef, text: Text, ago: f64 },
    /// fail-list line (REC:165-171)
    Fail { text: Text },
    /// "Mechanic clean." / "over"
    EndSummary { text: Text },
    /// 1-based, REC:174-175
    SeqFinished { game_phase: u8, fail_count: u32 },
    /// A new draw (choice, hidden roll, shuffle round): oracle schema 2 `rng_draw` (oracle/README.md). `key` without
    /// the "_" of hidden rolls; `options` = i18n keys of a declared choice; `shuffle` = (shuffle key, round i).
    /// Not in 01 §7: added with the schema 2 of the oracle.
    RngDraw {
        i: u32,
        kind: DrawKind,
        key: String,
        n: u32,
        options: Vec<String>,
        result: u32,
        source: DrawSource,
        phase: u8,
        shuffle: Option<(String, u32)>,
    },
    /// The aggro holder of an NPC changed (`World::set_aggro`, user ruling 2026-12-02 R6). Journal `aggro`: an addition
    /// versus the Godot oracle (which has no aggro), written always, ignored by the journal diff.
    AggroChanged { id: NpcId, holder: Option<Slot> },
    /// An "expected HP" checkpoint reached (R8, user ruling 2026-12-02): journal `hp` {id, pct}. An addition versus
    /// the Godot oracle, written always, ignored by the journal diff.
    HpCheckpoint { id: NpcId, pct: f64 },
    /// An NPC appears / disappears or becomes targetable / untargetable (user ruling R22: a boss that leaves and comes
    /// back must be in the logs). Written only when `visible` or `targetable` actually changes.
    NpcState { id: NpcId, visible: bool, targetable: bool },
    /// A scripted teleport of an NPC (user ruling R22: the reappearance position of a boss is in the logs).
    NpcTeleported { id: NpcId, pos: Vec2 },
    // --- not in TeaEvents (journal diff ignores them by default, 05-cli.md §4.4) ---
    /// SPEC §12.7
    StatusExpired { tgt: EntityRef, sid: u32 },
    ScriptError { error: ScriptErrorInfo },
    /// Death counted but NOT in the fail list (P3:683-688 prints it to the console only). cli prints it as a FAIL line.
    SilentFail { text: Text },
    /// Silent removals made visible to clients (01 §8.1 replace_status_silently, §9 cast cleared). Not journaled.
    StatusReplaced { tgt: EntityRef, sid: u32 },
    CastCleared { src: EntityRef },
    /// Presentation only (02 §5.4): never read by any rule, ignored by the journal diff.
    NpcRekeyed { id: NpcId, key: String },
    NpcNameId { id: NpcId, name_id: u32 },
    /// tint (colour key, secs), rim (colour key), body_of (slot)
    NpcLook { id: NpcId, look: NpcLook },
    /// Presentation cue. For "timeline", step is the ActionTimeline sheet
    /// row sent by ActorControl 0x197, independent of the Action sheet.
    NpcFx { id: NpcId, fx: String, step: u32 },
}

/// Presentation-only look changes of an NPC (02 §5.4).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum NpcLook {
    Tint { color: String, secs: f64 },
    Rim { color: String },
    BodyOf { slot: Slot },
}

impl SimEvent {
    /// A one-shot actor timeline, separate from combat actions and idle states.
    pub fn npc_timeline(&self) -> Option<(NpcId, u32)> {
        match self {
            Self::NpcFx { id, fx, step } if fx == "timeline" => Some((*id, *step)),
            _ => None,
        }
    }

    /// Journal event name (`ev`), None for events that are not written to the oracle journal schema.
    pub fn journal_name(&self) -> Option<&'static str> {
        Some(match self {
            SimEvent::PhaseStarted { .. } => "phase_started",
            SimEvent::NpcSpawned { .. } => "npc_spawned",
            SimEvent::NpcRemoved { .. } => "npc_removed",
            SimEvent::CastStarted { .. } => "cast_started",
            SimEvent::ActionEffect { .. } => "action_effect",
            SimEvent::StatusAdded { .. } => "status_added",
            SimEvent::StatusParam { .. } => "status_param",
            SimEvent::StatusRemoved { .. } => "status_removed",
            SimEvent::TetherCreated { .. } => "tether_created",
            SimEvent::TetherRemoved { .. } => "tether_removed",
            SimEvent::Headmarker { .. } => "headmarker",
            SimEvent::VfxSpawned { .. } => "vfx_spawned",
            SimEvent::DirectorUpdate { .. } => "director_update",
            SimEvent::NpcYell { .. } => "npc_yell",
            SimEvent::Fail { .. } => "fail",
            SimEvent::EndSummary { .. } => "end_summary",
            SimEvent::SeqFinished { .. } => "seq_finished",
            SimEvent::RngDraw { .. } => "rng_draw",
            SimEvent::AggroChanged { .. } => "aggro",
            SimEvent::HpCheckpoint { .. } => "hp",
            SimEvent::NpcState { .. } => "npc_state",
            SimEvent::NpcTeleported { .. } => "npc_teleport",
            // Extensions (05 §4.4 ignores them by default); written with these names when requested.
            SimEvent::StatusExpired { .. } => "status_expired",
            SimEvent::ScriptError { .. } => "script_error",
            SimEvent::SilentFail { .. } => "silent_fail",
            SimEvent::StatusReplaced { .. }
            | SimEvent::CastCleared { .. }
            | SimEvent::NpcRekeyed { .. }
            | SimEvent::NpcNameId { .. }
            | SimEvent::NpcLook { .. }
            | SimEvent::NpcFx { .. } => return None,
        })
    }

    /// True for the events of the oracle schema 1 (TeaEvents + fail/end_summary/seq_finished).
    pub fn in_oracle_schema(&self) -> bool {
        !matches!(
            self,
            SimEvent::StatusExpired { .. }
                | SimEvent::ScriptError { .. }
                | SimEvent::SilentFail { .. }
                | SimEvent::StatusReplaced { .. }
                | SimEvent::CastCleared { .. }
                | SimEvent::NpcRekeyed { .. }
                | SimEvent::NpcNameId { .. }
                | SimEvent::NpcLook { .. }
                | SimEvent::NpcFx { .. }
        )
    }
}
