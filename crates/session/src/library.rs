//! What the host needs from packs and scripts. The `pack` and `sim-script` crates do not exist yet: the session only
//! depends on sim-core and on this small factory trait, which the cli / app implement with the mounted packs and the
//! Rhai script host (the `Scripts` object is "the thing that drives scripts each tick").

use std::sync::Arc;

use xivsim_sim_core::{RunDefs, Scripts};

use crate::msg::{PackVersion, RunRequest};

/// One run ready to start: the definitions and a fresh script host for them.
pub struct BuiltRun {
    pub defs: Arc<RunDefs>,
    pub scripts: Box<dyn Scripts>,
}

/// Builds runs for the host. Called at every `StartRun`, `Retry` and hot reload. Must be deterministic for a given
/// request: two builds of the same request give the same `RunDefs` and scripts that behave the same.
pub trait RunFactory {
    fn build(&self, req: &RunRequest) -> Result<BuiltRun, String>;
}

/// The packs a host offers (04 §8: id -> mounted pack, shared by Arc).
#[derive(Clone)]
pub struct PackLibrary {
    pub packs: Vec<PackVersion>,
    pub factory: Arc<dyn RunFactory>,
}

impl PackLibrary {
    pub fn new(packs: Vec<PackVersion>, factory: Arc<dyn RunFactory>) -> PackLibrary {
        PackLibrary { packs, factory }
    }

    pub fn version(&self, id: &str) -> Option<&PackVersion> {
        self.packs.iter().find(|p| p.id == id)
    }

    /// An empty library (lobby-only hosts and tests): every run fails to build.
    pub fn empty() -> PackLibrary {
        struct NoRuns;
        impl RunFactory for NoRuns {
            fn build(&self, req: &RunRequest) -> Result<BuiltRun, String> {
                Err(format!("no pack {}", req.pack))
            }
        }
        PackLibrary { packs: Vec::new(), factory: Arc::new(NoRuns) }
    }
}

/// Id of the shared base pack whose logic hash is also compared (04 §3.2).
pub const COMMON_PACK: &str = "common";
