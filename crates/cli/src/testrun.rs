//! `tests/*.toml` of a pack (03 §3.12): run a mechanic with forced choices and check the expectations; with
//! `expect.oracle`, also diff the journal against the oracle file when it exists.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;
use xivsim_pack::schema::{ActionBeforeToml, ActionBeforeWho};
use xivsim_pack::Pack;

use crate::diff::{self, DiffOptions};
use crate::oracle::divergence_rules;
use crate::run::{run_direct, RunSpec, Select};

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct TestToml {
    run: RunSection,
    #[serde(default)]
    expect: ExpectSection,
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct RunSection {
    phase: Option<String>,
    mechanic: Option<String>,
    start: Option<String>,
    #[serde(default)]
    full_pull: bool,
    strat: Option<String>,
    seed: Option<u64>,
    #[serde(default)]
    choices: std::collections::BTreeMap<String, u32>,
    pilots: Option<String>,
    /// "you" seat (`RunConfig::focus`, a role key); the Godot oracle journals use `player_role` (header), r1 for P1.
    /// Added to 03 §3.12 (09-implementation-notes "tea-p1").
    focus: Option<String>,
}

#[derive(Deserialize, Debug, Default)]
#[serde(deny_unknown_fields)]
struct ExpectSection {
    clean: Option<bool>,
    fail_count: Option<u32>,
    dead: Option<Vec<String>>,
    fails: Option<Vec<String>>,
    oracle: Option<String>,
    #[serde(default)]
    action_before: Vec<ActionBeforeToml>,
}

/// Semantic checks of the `[[expect.action_before]]` entries, as `file:line: message` (line of the n-th table header).
fn action_before_problems(file: &str, text: &str, rules: &[ActionBeforeToml]) -> Vec<String> {
    let lines: Vec<usize> = text.lines().enumerate().filter(|(_, l)| l.trim_start().starts_with("[[expect.action_before]]")).map(|(i, _)| i + 1).collect();
    let mut out = Vec::new();
    for (i, r) in rules.iter().enumerate() {
        let line = lines.get(i).copied().unwrap_or(1);
        let mut bad = |m: &str| out.push(format!("{file}:{line}: expect.action_before: {m}"));
        if !r.lead_s.is_finite() || r.lead_s < 0.0 {
            bad(&format!("lead_s = {} must be a finite number >= 0", r.lead_s));
        }
        if let Some(t) = r.not_before_s.filter(|t| !t.is_finite() || *t < 0.0) {
            bad(&format!("not_before_s = {t} must be a finite number >= 0"));
        }
        if !r.tol_s.is_finite() || r.tol_s < 0.0 {
            bad(&format!("tol_s = {} must be a finite number >= 0", r.tol_s));
        }
    }
    out
}

/// Checks `[[expect.action_before]]` on a journal: for each `action_effect` with `aid = before` and each entity X it
/// touches (`targets`, or `src` with `who = "source"`), X's own `action_effect` (`src = X`, `aid = action`) closest to
/// `t - lead_s` must be within `tol_s` of it. Returns one message per violation (and one when nothing matched).
fn check_action_before(journal: &str, rules: &[ActionBeforeToml]) -> Vec<String> {
    let events: Vec<Value> = journal
        .lines()
        .filter(|l| l.contains("\"ev\":\"action_effect\""))
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .collect();
    let mut out = Vec::new();
    for r in rules {
        let mut seen = 0;
        for e in events.iter().filter(|e| e["aid"].as_u64() == Some(r.before)) {
            let t = e["t"].as_f64().unwrap_or(0.0);
            let who: Vec<String> = match r.who {
                ActionBeforeWho::Source => e["src"].as_str().map(|s| vec![s.to_string()]).unwrap_or_default(),
                ActionBeforeWho::Target => e["targets"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default(),
            };
            for x in who {
                seen += 1;
                let want = r.not_before_s.map_or(t - r.lead_s, |start| (t - r.lead_s).max(start));
                let best = events
                    .iter()
                    .filter(|u| u["aid"].as_u64() == Some(r.action) && u["src"].as_str() == Some(x.as_str()))
                    .filter_map(|u| u["t"].as_f64())
                    .min_by(|a, b| (a - want).abs().total_cmp(&(b - want).abs()));
                match best {
                    None => out.push(format!("action_before: {x} never used action {} (needed {} s before event {} at {t:.4} s)", r.action, r.lead_s, r.before)),
                    Some(u) if (u - want).abs() > r.tol_s + 1e-6 => {
                        out.push(format!("action_before: {x} used action {} at {u:.4} s before event {} at {t:.4} s (expected {want:.4} +- {})", r.action, r.before, r.tol_s))
                    }
                    Some(_) => {}
                }
            }
        }
        if seen == 0 {
            out.push(format!("action_before: no event {} touches any entity (nothing checked)", r.before));
        }
    }
    out
}

#[derive(Debug)]
pub struct TestResult {
    pub name: String,
    pub file: String,
    pub passed: bool,
    pub messages: Vec<String>,
    pub oracle_checked: bool,
}

/// `tests/*.toml` paths of the pack (the union of both layers, 03 §1), without the divergences file.
pub fn test_files(pack: &Pack) -> Vec<(String, String)> {
    pack.files
        .iter()
        .filter(|(p, _)| p.starts_with("tests/") && p.as_str().ends_with(".toml") && p.file_name() != "oracle_divergences.toml")
        .map(|(p, f)| (p.as_str().to_string(), f.text().to_string()))
        .collect()
}

/// The repository root used to resolve `expect.oracle`: the first ancestor of the pack folder with an `oracle` folder.
pub fn guess_root(pack_dir: &Path) -> PathBuf {
    let start = std::fs::canonicalize(pack_dir).unwrap_or_else(|_| pack_dir.to_path_buf());
    for a in start.ancestors() {
        if a.join("oracle").is_dir() {
            return a.to_path_buf();
        }
    }
    std::env::current_dir().unwrap_or_default()
}

fn fail_lines(journal: &str) -> Vec<String> {
    journal
        .lines()
        .filter(|l| l.contains("\"ev\":\"fail\""))
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|v| v["text"].as_str().map(String::from))
        .collect()
}

pub fn run_test(pack: &Pack, file: &str, text: &str, oracle_root: &Path, rules_file: Option<&Path>) -> TestResult {
    let name = Path::new(file).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| file.to_string());
    let mut res = TestResult { name, file: file.to_string(), passed: false, messages: Vec::new(), oracle_checked: false };
    let t: TestToml = match toml::from_str(text) {
        Ok(t) => t,
        Err(e) => {
            res.messages.push(format!("invalid test file: {e}"));
            return res;
        }
    };
    let problems = action_before_problems(file, text, &t.expect.action_before);
    if !problems.is_empty() {
        res.messages.extend(problems);
        return res;
    }
    if let Some(p) = &t.run.pilots {
        if p != "bots" {
            res.messages.push(format!("pilots = {p:?} is not supported (only \"bots\")"));
            return res;
        }
    }
    let strat = t.run.strat.clone().unwrap_or_else(|| crate::run::default_strat(pack));
    let select = match (&t.run.mechanic, &t.run.start, t.run.full_pull) {
        (_, _, true) => Select::FullPull,
        (Some(m), _, _) => Select::Mech(m.clone()),
        (None, Some(s), _) => Select::Start(s.clone()),
        (None, None, false) => Select::Phase,
    };
    let mut spec = RunSpec::new(t.run.phase.as_deref().unwrap_or("p1"), select, &strat);
    spec.seed = t.run.seed.unwrap_or(0);
    spec.direct = true;
    spec.choices = t.run.choices.iter().map(|(k, v)| (k.clone(), *v)).collect();
    if let Some(f) = &t.run.focus {
        match xivsim_sim_core::Slot::from_key(f) {
            Some(s) => spec.focus = Some(s),
            None => {
                res.messages.push(format!("focus = {f:?} is not a role key"));
                return res;
            }
        }
    }
    let out = match run_direct(pack, &spec) {
        Ok(o) => o,
        Err(e) => {
            res.messages.push(e);
            return res;
        }
    };
    let mut ok = true;
    macro_rules! bad {
        ($m:expr) => {{
            res.messages.push($m);
            ok = false;
        }};
    }
    if let Some(e) = &out.script_error {
        bad!(format!("script error: {}", crate::run::fmt_script_error(e)));
    }
    if !out.ended {
        bad!(format!("the run did not end (phase time {:.2} s)", out.phase_time));
    }
    if let Some(c) = t.expect.clean {
        if out.clean != c {
            bad!(format!("clean: expected {c}, got {}", out.clean));
        }
    }
    if let Some(n) = t.expect.fail_count {
        if out.fail_count != n {
            bad!(format!("fail_count: expected {n}, got {}", out.fail_count));
        }
    }
    if let Some(d) = &t.expect.dead {
        if &out.dead != d {
            bad!(format!("dead: expected {d:?}, got {:?}", out.dead));
        }
    }
    if let Some(f) = &t.expect.fails {
        let got = fail_lines(&out.journal);
        if &got != f {
            bad!(format!("fails: expected {f:?}, got {got:?}"));
        }
    }
    for m in check_action_before(&out.journal, &t.expect.action_before) {
        bad!(m);
    }
    if let Some(o) = &t.expect.oracle {
        let path = oracle_root.join(o);
        if path.is_file() {
            res.oracle_checked = true;
            let rules = divergence_rules(pack, rules_file).unwrap_or_default();
            let exceptions = crate::oracle::divergence_exceptions(pack, rules_file).unwrap_or_default();
            let opt = DiffOptions { ignore: rules, exceptions, ..Default::default() };
            let mut compare = || {
                let mut b = diff::Reader::open(&path)?;
                if crate::oracle::archived_physics(&b.header) {
                    let (_, report, notes) = crate::oracle::compare_recording(pack, &spec, &mut b, &opt)?;
                    res.messages.extend(notes);
                    return Ok(report);
                }
                diff::diff(&mut diff::Reader::from_text(&out.journal, "ours")?, &mut b, &opt)
            };
            match compare() {
                Ok(r) if r.is_identical() => res.messages.push(format!("oracle {o}: {}", r.status)),
                Ok(r) => {
                    let first = match &r.first_uncovered {
                        Some(d) => format!("first outside approved scope: {d}"),
                        None => r.divergences.first().map(|d| format!("first: {} f={} {}", d.category, d.f, d.ev.clone().unwrap_or_default())).unwrap_or_default(),
                    };
                    bad!(format!("oracle {o}: {} divergence(s); {first}", r.total()));
                }
                Err(e) => bad!(format!("oracle {o}: {e}")),
            }
        } else {
            res.messages.push(format!("oracle {o}: file absent, comparison skipped"));
        }
    }
    res.passed = ok;
    res
}

/// Runs every test of the pack whose name contains `filter`.
pub fn run_tests(pack: &Pack, filter: Option<&str>, oracle_root: &Path, rules_file: Option<&Path>) -> Vec<TestResult> {
    test_files(pack)
        .into_iter()
        .filter(|(f, _)| filter.map_or(true, |s| f.contains(s)))
        .map(|(f, t)| run_test(pack, &f, &t, oracle_root, rules_file))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(t: f64, src: &str, aid: u64, targets: &[&str]) -> String {
        let tg: Vec<String> = targets.iter().map(|x| format!("\"{x}\"")).collect();
        format!("{{\"type\":\"event\",\"t\":{t},\"ev\":\"action_effect\",\"src\":\"{src}\",\"aid\":{aid},\"targets\":[{}]}}", tg.join(","))
    }

    fn rule(lead_s: f64, tol_s: f64) -> ActionBeforeToml {
        ActionBeforeToml { action: 3, before: 100, lead_s, not_before_s: None, tol_s, who: ActionBeforeWho::Target }
    }

    #[test]
    fn action_before_respects_reveal_and_keeps_later_leads() {
        let r = ActionBeforeToml { not_before_s: Some(2.23), ..rule(10.0, 0.0167) };
        let lines = |first| [ev(first, "t1", 3, &["t1"]), ev(11.6, "boss", 100, &["t1"]),
            ev(6.26, "h1", 3, &["h1"]), ev(16.26, "boss", 100, &["h1"])].join("\n");
        assert!(check_action_before(&lines(2.23), std::slice::from_ref(&r)).is_empty());
        assert_eq!(check_action_before(&lines(1.6), &[r]).len(), 1);
    }

    #[test]
    fn action_before_green() {
        let j = [ev(1.6167, "m1", 3, &["m1"]), ev(3.0833, "r2", 3, &["r2"]), ev(11.6167, "boss", 100, &["m1"]), ev(13.0833, "boss", 100, &["r2"])].join("\n");
        assert!(check_action_before(&j, &[rule(10.0, 0.02)]).is_empty());
    }

    #[test]
    fn action_before_red() {
        // r2 pressed 0.5 s late, t1 never pressed, and an event nobody is hit by
        let j = [ev(1.6167, "m1", 3, &["m1"]), ev(3.5833, "r2", 3, &["r2"]), ev(11.6167, "boss", 100, &["m1"]), ev(13.0833, "boss", 100, &["r2", "t1"])].join("\n");
        let m = check_action_before(&j, &[rule(10.0, 0.02)]);
        assert_eq!(m.len(), 2, "{m:?}");
        assert!(m.iter().any(|s| s.contains("r2 used action 3")));
        assert!(m.iter().any(|s| s.contains("t1 never used")));
        assert_eq!(check_action_before(&ev(1.0, "m1", 3, &["m1"]), &[rule(10.0, 0.02)]).len(), 1);
    }

    #[test]
    fn action_before_toml_and_validation() {
        let text = "[run]\nphase = \"p2\"\n[expect]\nclean = true\n\n[[expect.action_before]]\naction = 3\nbefore = 18484\nlead_s = -1.0\n";
        let t: TestToml = toml::from_str(text).expect("parses");
        assert_eq!(t.expect.action_before[0].tol_s, 0.02);
        let p = action_before_problems("tests/x.toml", text, &t.expect.action_before);
        assert_eq!(p.len(), 1);
        assert!(p[0].starts_with("tests/x.toml:6:"), "{p:?}");
        assert!(toml::from_str::<TestToml>("[run]\n[[expect.action_before]]\naction = 3\nbefore = 1\nlead_s = 1.0\nwho = \"nobody\"\n").is_err());
    }
}
