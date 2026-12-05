//! The run factory every front end shares (feature `packs`): a mounted pack plus the Rhai script host build the runs
//! of a [`PackLibrary`]. Used by the cli (`run`, `host`) and by the application (solo session), so both start runs the
//! same way. Kept out of the default build: the session itself only needs the [`RunFactory`] trait.

use std::sync::Arc;

use xivsim_pack::Pack;
use xivsim_sim_core::ScriptErrorInfo;
use xivsim_sim_script::ScriptHost;

use crate::library::{BuiltRun, PackLibrary, RunFactory};
use crate::msg::{PackVersion, RunRequest};

/// Builds the runs of one mounted pack: `Pack::run_defs` + `ScriptHost::load` for the requested strat.
pub struct PackFactory {
    pub pack: Arc<Pack>,
}

fn fmt_script_error(e: &ScriptErrorInfo) -> String {
    let f = e.function.as_deref().map(|f| format!(" in {f}()")).unwrap_or_default();
    format!("{}:{}:{}{} {}", e.file, e.line, e.col, f, e.message)
}

impl RunFactory for PackFactory {
    fn build(&self, req: &RunRequest) -> Result<BuiltRun, String> {
        let defs = self
            .pack
            .run_defs(&req.strat)
            .map_err(|d| d.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("\n"))?;
        let host = ScriptHost::load(&self.pack, &req.strat)
            .map_err(|e| e.iter().map(fmt_script_error).collect::<Vec<_>>().join("\n"))?;
        Ok(BuiltRun { defs: Arc::new(defs), scripts: Box::new(host) })
    }
}

/// The version a host announces for a mounted pack (03 §6).
pub fn pack_version(pack: &Pack) -> PackVersion {
    PackVersion { id: pack.id().to_string(), version: pack.manifest.pack.version.clone(), logic_hash: pack.logic_hash }
}

/// A library offering one mounted pack.
pub fn library_of(pack: Arc<Pack>) -> PackLibrary {
    let version = pack_version(&pack);
    PackLibrary::new(vec![version], Arc::new(PackFactory { pack }))
}
