//! Hooks for the script host (01 §17, 02 §12). sim-core never sees Rhai.

use serde::{Deserialize, Serialize};

use crate::defs::RunDefs;
use crate::types::Value;
use crate::world::World;

/// Implemented by sim-script. sim-core never sees Rhai.
pub trait Scripts {
    /// Calls `name` in the mechanics set then in the strat set (each only if defined). Error stops the run.
    fn call_hook(&mut self, world: &mut World, defs: &RunDefs, name: &str, args: &[Value]) -> Result<(), ScriptErrorInfo>;
    /// Calls one script function (timer callback, bait pick, may_overlap). `target` says which set.
    fn call_fn(&mut self, world: &mut World, defs: &RunDefs, target: ScriptTarget, name: &str, args: &[Value])
        -> Result<Value, ScriptErrorInfo>;
    fn defines(&self, target: ScriptTarget, name: &str) -> bool;
    /// Start of a tick: resets the per-tick operation budget (02 §6).
    fn begin_tick(&mut self);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ScriptTarget {
    Mechanics,
    Strat,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScriptErrorInfo {
    pub file: String,
    pub line: u32,
    pub col: u32,
    pub function: Option<String>,
    pub message: String,
}

impl ScriptErrorInfo {
    /// Error raised by the engine itself (bad argument of a primitive, unknown key...), without a script position.
    pub fn engine(message: impl Into<String>) -> ScriptErrorInfo {
        ScriptErrorInfo { file: String::new(), line: 0, col: 0, function: None, message: message.into() }
    }
}

/// A deferred call of a named script function (timers, bait previews, slide_to callbacks). Plain data: it clones,
/// serializes and survives a hot reload or a restore on another host (01 §10.2, review 08 n° 22 and 26).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScriptCall {
    pub target: ScriptTarget,
    pub name: String,
    pub args: Vec<Value>,
}

/// A script set that defines nothing (useful for tests and for runs driven by commands only).
#[derive(Clone, Copy, Debug, Default)]
pub struct NoScripts;

impl Scripts for NoScripts {
    fn call_hook(&mut self, _: &mut World, _: &RunDefs, _: &str, _: &[Value]) -> Result<(), ScriptErrorInfo> {
        Ok(())
    }
    fn call_fn(&mut self, _: &mut World, _: &RunDefs, _: ScriptTarget, name: &str, _: &[Value])
        -> Result<Value, ScriptErrorInfo> {
        Err(ScriptErrorInfo::engine(format!("function {name} not defined")))
    }
    fn defines(&self, _: ScriptTarget, _: &str) -> bool {
        false
    }
    fn begin_tick(&mut self) {}
}
