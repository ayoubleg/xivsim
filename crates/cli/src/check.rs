//! `check` (05 §2.2): the static rules of `pack`, the script rules of `sim-script`, the dry runs R001 and the tests R002.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{json, Value};
use xivsim_pack::{Diagnostic, Pack, Severity};
use xivsim_sim_script::ScriptHost;

use crate::par::{par_map, thread_count};
use crate::run::{run_direct, PackLoc, RunSpec, Select};

#[derive(Clone, Debug)]
struct DryJob {
    phase: String,
    mechanic: String,
    strat: String,
    forced: Option<(String, u32)>,
}

impl DryJob {
    fn describe(&self) -> String {
        match &self.forced {
            Some((k, v)) => format!("strat {}, {}={}", self.strat, k, v),
            None => format!("strat {}, default choices, seed 0", self.strat),
        }
    }
}

/// Static diagnostics: pack mount warnings, `pack` rules, script rules; de-duplicated.
pub fn static_diagnostics(pack: &Pack) -> Vec<Diagnostic> {
    let mut all: Vec<Diagnostic> = pack.mount_warnings.clone();
    all.extend(pack.check_static());
    all.extend(ScriptHost::check(pack));
    all.extend(text_keys_of_data(pack));
    let mut seen = BTreeSet::new();
    all.retain(|d| seen.insert(d.to_string()));
    all
}

/// P012: the text keys named by pack data must exist in en.ftl: the labels / descriptions of the pack options (R9) and
/// the fail texts of the HP requirements (R8).
fn text_keys_of_data(pack: &Pack) -> Vec<Diagnostic> {
    let Ok(loc) = xivsim_pack::i18n::Localizer::new(pack, None) else { return Vec::new() };
    let mut out = Vec::new();
    for o in &pack.manifest.option {
        for k in [&o.label, &o.description] {
            if !loc.has_key("en", k) {
                out.push(Diagnostic::error("P012", "pack.toml", format!("option {}: text key {k:?} missing in en.ftl", o.id)));
            }
        }
    }
    for c in &pack.hp_curves {
        for r in &c.require {
            if !loc.has_key("en", &r.fail) {
                out.push(Diagnostic::error("P012", "hp.toml", format!("curve {}: fail key {:?} missing in en.ftl", c.key, r.fail)));
            }
        }
    }
    for g in &pack.hp_gaps {
        if !loc.has_key("en", &g.fail) {
            out.push(Diagnostic::error("P012", "hp.toml", format!("gap {} / {}: fail key {:?} missing in en.ftl", g.a, g.b, g.fail)));
        }
    }
    out
}

/// R001: every mechanic of every phase for every strat, all seats on bots, to the end, with no script error, no
/// exceeded budget and no text key missing at run time; then every option of every declared choice, one factor at a
/// time (`quick` = default run only).
pub fn dry_runs(loc: &PackLoc, pack: &Pack, quick: bool, threads: Option<usize>) -> Vec<Diagnostic> {
    let strats: Vec<String> = if pack.strats.is_empty() { vec![String::new()] } else { pack.strats.keys().cloned().collect() };
    let mut jobs: Vec<DryJob> = Vec::new();
    for p in &pack.phases {
        for m in &p.mechanics {
            for s in &strats {
                jobs.push(DryJob { phase: p.id.clone(), mechanic: m.key.clone(), strat: s.clone(), forced: None });
                if quick {
                    continue;
                }
                for ck in &m.choices {
                    let Some(d) = pack.choices.iter().find(|c| &c.key == ck) else { continue };
                    for v in 0..d.options.len() as u32 {
                        jobs.push(DryJob { phase: p.id.clone(), mechanic: m.key.clone(), strat: s.clone(), forced: Some((ck.clone(), v)) });
                    }
                }
            }
        }
    }
    let n = thread_count(threads, jobs.len());
    let results: Vec<Option<(DryJob, String)>> = par_map(
        jobs,
        n,
        || loc.load().ok(),
        |state, job| {
            let Some(pack) = state.as_ref() else { return Some((job, "the pack could not be mounted by the worker".to_string())) };
            let mut spec = RunSpec::new(&job.phase, Select::Mech(job.mechanic.clone()), &job.strat);
            spec.direct = true;
            if let Some((k, v)) = &job.forced {
                spec.choices.push((k.clone(), *v));
            }
            match run_direct(pack, &spec) {
                Err(e) => Some((job, e)),
                Ok(o) => {
                    if let Some(e) = &o.script_error {
                        Some((job, format!("script error {}", crate::run::fmt_script_error(e))))
                    } else if !o.ended {
                        Some((job, format!("the run did not end within {} s of game time", spec.max_s)))
                    } else if !o.missing_text.is_empty() {
                        Some((job, format!("text key(s) missing at run time: {}", o.missing_text.join(", "))))
                    } else {
                        None
                    }
                }
            }
        },
    );
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (job, msg) in results.into_iter().flatten() {
        let text = format!("{}/{} ({}): {msg}", job.phase, job.mechanic, job.describe());
        if seen.insert(text.clone()) {
            out.push(Diagnostic::error("R001", format!("{}:phases/{}", pack.id(), job.phase), text));
        }
    }
    out
}

/// R002: failing `tests/*.toml`.
pub fn test_diagnostics(pack: &Pack, pack_dir: &Path) -> Vec<Diagnostic> {
    let root = crate::testrun::guess_root(pack_dir);
    crate::testrun::run_tests(pack, None, &root, None)
        .into_iter()
        .filter(|r| !r.passed)
        .map(|r| Diagnostic::error("R002", format!("{}:{}", pack.id(), r.file), r.messages.join("; ")))
        .collect()
}

pub fn diagnostics_json(d: &[Diagnostic]) -> Value {
    Value::Array(
        d.iter()
            .map(|x| {
                json!({
                    "severity": match x.severity { Severity::Error => "error", Severity::Warn => "warn", Severity::Info => "info" },
                    "code": x.code, "file": x.file, "line": x.line, "col": x.col, "message": x.message,
                })
            })
            .collect(),
    )
}
