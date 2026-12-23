//! `sim-core`: deterministic fight simulation (docs/design/01-sim-core.md).
//!
//! One [`World`] per run, advanced tick by tick (60 Hz) from [`PlayerCommand`]s only. No rendering, no scripting
//! language (the [`Scripts`] trait is implemented by `sim-script`), no globals: two `Sim` can live in one process.
//! Compiles for `wasm32-unknown-unknown`.

pub mod command;
pub mod config;
pub mod defs;
pub mod event;
pub mod geom;
pub mod journal;
pub mod rng;
pub mod rules;
pub mod script;
pub mod serde_util;
pub mod sim;
pub mod types;
pub mod view;
pub mod world;

#[cfg(test)]
mod tests;

pub use command::{CommandKind, InputState, PlayerCommand};
pub use config::{RunConfig, RunMode};
pub use defs::{
    fire_tick, ActionDef, ActionEffectKind, AggroDef, ArenaDef, ArenaShape, HpAt, HpCurveDef, HpGapDef, HpPointDef, HpRequireDef, HpWhen,
    OptionValue, PackOptionDef, ChoiceDecl, ChoiceSetting, DeathwallMode, EntrySource, MechanicDef, NpcDef,
    PartyDef, PhaseDef, RunDefs, StartPoint, StartReach, StatusDef, TimelineEntry,
};
pub use event::{NpcLook, SimEvent, StampedEvent};
pub use rules::{AimedHit, FailRule, TargetRule, VulnSpec};
pub use script::{NoScripts, ScriptCall, ScriptErrorInfo, ScriptTarget, Scripts};
pub use sim::{Sim, SimError, StepReport};
pub use types::{EntityRef, GameRef, GameSheet, NpcId, Pilot, Slot, Text, TextArg, Value, Vec2};
pub use world::{
    AvoidZone, BaitPreview, BotNav, CastState, ChoiceState, Clock, DrawKind, DrawSource, Ease, EndKind,
    EndMarker, FailRecord,
    Follow, Headmarker, MapOrderRec, ModelStateRec, Npc, NpcSlot, Owner, Player, ResolvedChoice, RunState, ScriptState, Shape, SpawnOpts, Status,
    TankCue, TankOrder, Telegraph, Tether, TimeStop, Timer, TimerAction, Tween, TweenKind, Via, VfxRecord, Weather, World,
};

/// Fixed simulation rate (01 §2.1): the oracle journals are recorded with `--fixed-fps 60`.
pub const TICK_HZ: u32 = 60;
/// One tick, seconds.
pub const DT: f64 = 1.0 / 60.0;
