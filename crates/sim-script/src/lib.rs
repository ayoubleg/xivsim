//! `sim-script`: the Rhai host of xivsim (docs/design/02-sim-script-rhai-api.md).
//!
//! [`ScriptHost`] compiles the `.rhai` files of a mounted pack (two sets per phase: mechanics, strat), implements
//! `sim_core::Scripts`, and exposes the primitives of `sim-core` to the scripts (02 §5). Scripts keep no hidden state:
//! their `this` maps live in `World::script`, so a world snapshot is enough to rewind. Compiles for
//! `wasm32-unknown-unknown`.

pub mod api;
pub mod check;
pub mod convert;
pub mod ctx;
pub mod host;

pub use host::{ScriptHost, SETUP_OPS_BUDGET, STEP_FN, TICK_OPS_BUDGET};
pub use xivsim_sim_core::ScriptErrorInfo;

/// Version of the script API (`[pack].engine` is a semver requirement on it, P003). A function added = minor, a
/// function removed or changed = major (03 §6).
pub const API_VERSION: &str = xivsim_pack::ENGINE_API_VERSION;

impl ScriptHost {
    /// Static checks used by `cli check`: S001-S011, T010, T011, T015, T030, G003, L001 for `t("…")` literals (03 §5).
    pub fn check(pack: &xivsim_pack::Pack) -> Vec<xivsim_pack::Diagnostic> {
        check::check(pack)
    }
}
