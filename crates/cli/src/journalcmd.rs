//! `journal show` and `journal parity` (05 §2.5, §4.5).

use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{json, Value};

use crate::diff::{self, DiffOptions, Reader};
use crate::oracle::{divergence_exceptions, divergence_rules, replay};
use crate::par::{par_map, thread_count};
use crate::run::PackLoc;

// ---------------------------------------------------------------------------------------------------------------------
// show
// ---------------------------------------------------------------------------------------------------------------------

/// `journal show`: the header summary and verdict; with `frame`, the events and entities of that frame; with
/// `entity` and no frame, the entity's samples every `every` frames.
pub fn show(path: &Path, frame: Option<i64>, entity: Option<&str>, every: i64, out: &mut dyn Write) -> Result<(), String> {
    let mut r = Reader::open(path)?;
    let w = |e: std::io::Error| e.to_string();
    let h = &r.header;
    writeln!(out, "{}", path.display()).map_err(w)?;
    writeln!(
        out,
        "schema {} mode {} game_phase {} mechanic {} start {} strat {} seed {}",
        h["schema"], h["mode"], h["game_phase"], h["mechanic"]["name"], h["start"]["name"], h["strat"], h["seed"]
    )
    .map_err(w)?;
    if let Some(c) = h["choices"].as_array() {
        for x in c {
            writeln!(out, "  choice {} = {} ({})", x["key"], x["value"], x["option"]).map_err(w)?;
        }
    }
    let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
    let mut frames = 0usize;
    let mut last_f = 0;
    while let Some(fr) = r.next_frame()? {
        frames += 1;
        last_f = fr.f;
        for (_, e) in &fr.events {
            *counts.entry(e["ev"].as_str().unwrap_or("?").to_string()).or_default() += 1;
        }
        let want = frame == Some(fr.f);
        if want {
            writeln!(out, "-- frame {}", fr.f).map_err(w)?;
            for (ln, e) in &fr.events {
                writeln!(out, "  {ln:>7} {e}").map_err(w)?;
            }
            if let Some((ln, t)) = &fr.tick {
                writeln!(out, "  {ln:>7} tick t={} phase={}", t["t"], t["phase"]).map_err(w)?;
                for e in t["ents"].as_array().into_iter().flatten() {
                    if entity.map_or(true, |id| e["id"] == id) {
                        writeln!(out, "          {e}").map_err(w)?;
                    }
                }
            }
        } else if frame.is_none() {
            if let (Some(id), Some((_, t))) = (entity, &fr.tick) {
                if fr.f % every.max(1) == 0 {
                    if let Some(e) = t["ents"].as_array().and_then(|a| a.iter().find(|e| e["id"] == id)) {
                        writeln!(out, "f={:<6} t={:<9} {e}", fr.f, t["t"]).map_err(w)?;
                    }
                }
            }
        }
    }
    if frame.is_none() && entity.is_none() {
        writeln!(out, "{frames} frames (last f={last_f}); events:").map_err(w)?;
        for (k, n) in &counts {
            writeln!(out, "  {k:<18} {n}").map_err(w)?;
        }
    }
    if let Some((ln, v)) = &r.verdict {
        writeln!(out, "verdict (line {ln}): {v}").map_err(w)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------------
// parity
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
pub struct ParityRow {
    pub file: String,
    /// `identical` | `within_tol` | `DIFF` | `config_error` | `run_error` | `script_error` | `needs_hidden_rolls`
    pub parity: String,
    pub mechanic: String,
    pub choices: String,
    pub oracle_verdict: String,
    pub oracle_fail_count: i64,
    pub oracle_fails_listed: i64,
    pub oracle_dead: String,
    pub lines: usize,
    pub first_divergence: String,
    pub divergences: usize,
    pub max_pos: f64,
    pub note: String,
}

impl ParityRow {
    pub fn ok(&self) -> bool {
        self.parity == "identical" || self.parity == "within_tol" || self.parity == "approved_divergence"
    }
}

fn header_choices(h: &Value) -> String {
    h["choices"]
        .as_array()
        .map(|c| c.iter().map(|x| format!("{}={} ({})", x["key"].as_str().unwrap_or("?"), x["value"], x["option"].as_str().unwrap_or(""))).collect::<Vec<_>>().join(" | "))
        .unwrap_or_default()
}

fn one_row(pack: &xivsim_pack::Pack, path: &Path, opt: &DiffOptions, strat: Option<&str>, lang: &str) -> ParityRow {
    let file = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let mut row = ParityRow {
        file, parity: String::new(), mechanic: String::new(), choices: String::new(), oracle_verdict: String::new(), oracle_fail_count: 0,
        oracle_fails_listed: 0, oracle_dead: String::new(), lines: 0, first_divergence: String::new(), divergences: 0, max_pos: 0.0, note: String::new(),
    };
    // oracle verdict and header facts, read straight from the file
    if let Ok(text) = std::fs::read_to_string(path) {
        row.lines = text.lines().count();
        if let Some(v) = text.lines().last().and_then(|l| serde_json::from_str::<Value>(l).ok()) {
            if v["type"] == "verdict" {
                row.oracle_verdict = if v["clean"] == true { "CLEAN".into() } else { "FAILS".into() };
                row.oracle_fail_count = v["fail_count"].as_i64().unwrap_or(0);
                row.oracle_fails_listed = v["fails_listed"].as_i64().unwrap_or(0);
                row.oracle_dead = v["dead"].as_array().map(|d| d.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(",")).unwrap_or_default();
            }
        }
        if let Some(h) = text.lines().next().and_then(|l| serde_json::from_str::<Value>(l).ok()) {
            row.mechanic = h["mechanic"]["name"].as_str().or(h["mode"].as_str()).unwrap_or("").to_string();
            row.choices = header_choices(&h);
        }
    }
    match replay(pack, path, opt, strat, lang) {
        Err(e) => {
            row.parity = if e.contains("config mismatch") { "config_error".into() } else { "run_error".into() };
            row.note = e;
        }
        Ok(r) => {
            row.max_pos = r.report.max_pos_diff;
            row.divergences = r.report.total();
            if let Some(e) = &r.outcome.script_error {
                row.parity = "script_error".into();
                row.note = crate::run::fmt_script_error(e);
                return row;
            }
            row.parity = r.report.status.clone();
            if let Some(d) = r.report.divergences.iter().min_by_key(|d| d.f) {
                let field = d.diffs.first().map(|f| format!(" {}", f.field)).unwrap_or_default();
                row.first_divergence = format!("{} {} f={}{}{}", d.category, d.ev.clone().unwrap_or_default(), d.f, d.id.as_ref().map(|i| format!(" {i}")).unwrap_or_default(), field);
            }
            if !r.unforced_hidden.is_empty() && !r.report.is_identical() {
                row.parity = "needs_hidden_rolls".into();
                row.note = format!("hidden rolls drawn from our streams (oracle schema 1 does not record them): {}", r.unforced_hidden.join(", "));
            }
            if !r.report.unapproved.is_empty() {
                let u: Vec<String> = r.report.unapproved.iter().map(|x| x.label()).collect();
                row.note += &format!(" unapproved divergence rule(s): {}", u.join(", "));
            }
            if !r.report.approved.is_empty() {
                row.note += &format!(" approved exception(s): {}", r.report.approved.join(", "));
                if r.report.uncovered > 0 {
                    row.note += &format!(" ({} divergence(s) outside their scope", r.report.uncovered);
                    if let Some(u) = &r.report.first_uncovered {
                        row.note += &format!(", first: {} {} f={} {}", u["kind"].as_str().unwrap_or(""),
                            u["ev"].as_str().unwrap_or(""), u["f"], u["id"].as_str().unwrap_or(""));
                    }
                    row.note += ")";
                }
            }
        }
    }
    row
}

/// Runs every journal of `dir` (05 §4.5). Rows come back sorted by file name.
pub fn parity(loc: &PackLoc, dir: &Path, opt: &DiffOptions, threads: Option<usize>, strat: Option<&str>, lang: &str, filter: Option<&str>) -> Result<Vec<ParityRow>, String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map_or(false, |x| x == "jsonl"))
        .filter(|p| filter.map_or(true, |f| p.file_name().map_or(false, |n| n.to_string_lossy().contains(f))))
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(format!("no .jsonl journal in {}", dir.display()));
    }
    let pack0 = loc.load().map_err(|d| crate::run::fmt_diags(&d))?;
    let mut opt = opt.clone();
    if opt.ignore.is_empty() {
        opt.ignore = divergence_rules(&pack0, None)?;
    }
    if opt.exceptions.is_empty() {
        opt.exceptions = divergence_exceptions(&pack0, None)?;
    }
    drop(pack0);
    let n = thread_count(threads, files.len());
    let rows = par_map(files, n, || loc.load(), |state, path| match state {
        Ok(pack) => one_row(pack, &path, &opt, strat, lang),
        Err(d) => ParityRow {
            file: path.display().to_string(), parity: "run_error".into(), mechanic: String::new(), choices: String::new(), oracle_verdict: String::new(),
            oracle_fail_count: 0, oracle_fails_listed: 0, oracle_dead: String::new(), lines: 0, first_divergence: String::new(), divergences: 0, max_pos: 0.0,
            note: crate::run::fmt_diags(d),
        },
    });
    Ok(rows)
}

pub fn print_table(rows: &[ParityRow], out: &mut dyn Write) -> std::io::Result<()> {
    let mut counts: std::collections::BTreeMap<&str, usize> = Default::default();
    for r in rows {
        *counts.entry(r.parity.as_str()).or_default() += 1;
        let first = if r.first_divergence.is_empty() { String::new() } else { format!("  first: {}", r.first_divergence) };
        let note = if r.note.is_empty() { String::new() } else { format!("  [{}]", r.note) };
        writeln!(out, "{:<19} {:<46} {}{}{}", r.parity, r.file.trim_end_matches(".jsonl"), r.choices, first, note)?;
    }
    let s: Vec<String> = counts.iter().map(|(k, n)| format!("{k}={n}")).collect();
    writeln!(out, "\n{} journal(s): {}", rows.len(), s.join(", "))
}

pub fn csv(rows: &[ParityRow]) -> String {
    fn q(s: &str) -> String {
        format!("\"{}\"", s.replace('"', "\"\""))
    }
    let mut s = String::from("\"file\";\"parity\";\"verdict\";\"fail_count\";\"fails_listed\";\"dead\";\"lines\";\"choices\";\"first_divergence\";\"divergences\";\"max_pos\";\"note\"\n");
    for r in rows {
        s += &format!(
            "{};{};{};{};{};{};{};{};{};{};{};{}\n",
            q(&r.file), q(&r.parity), q(&r.oracle_verdict), q(&r.oracle_fail_count.to_string()), q(&r.oracle_fails_listed.to_string()), q(&r.oracle_dead),
            q(&r.lines.to_string()), q(&r.choices), q(&r.first_divergence), q(&r.divergences.to_string()), q(&format!("{:.6}", r.max_pos)), q(&r.note)
        );
    }
    s
}

pub fn rows_json(rows: &[ParityRow]) -> Value {
    json!({"journals": rows.len(), "identical": rows.iter().filter(|r| r.ok()).count(), "rows": rows})
}

#[allow(unused)]
pub fn diff_summary_line(r: &diff::Report) -> String {
    format!("{} ({} divergence(s))", r.status, r.total())
}
