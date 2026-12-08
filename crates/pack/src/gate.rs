//! Version gate between a pack and the sim (PACK_GUIDE section 0 point 12, section 3 "Versions").
//!
//! `pack.toml` may hold two thresholds on the version of the sim (`SIM_VERSION`), both optional (absent = no threshold,
//! which is how every pack of the 0.1.3 release reads):
//! - `[pack].engine_min`: below it the sim cannot read the pack (P020, the only blocking case, kept for decided breaks);
//! - `[pack].engine_best`: between the minimum and this version the pack loads and plays in a degraded way (what the
//!   sim does not know is ignored: P014 / P015 / S-rules as warnings), P022 says so; from it on there is nothing to say.
//!
//! The messages are read by the interface, which shows them translated: the machine part of the text is the token in
//! square brackets (see [`needs_newer_sim`], [`pack_outdated`], [`degraded_for`]).

use crate::diag::Diagnostic;
use crate::{MIN_FORMAT, SIM_VERSION, SUPPORTED_FORMATS};

/// Token of P020 followed by the version the pack asks for (empty when the pack does not say).
const TOKEN_NEEDS: &str = "[needs-sim=";
/// Token of P021 followed by the oldest pack format this sim reads.
const TOKEN_OUTDATED: &str = "[pack-outdated-below-format=";
/// Token of P022 followed by the version the pack is made for.
const TOKEN_DEGRADED: &str = "[degraded-below-sim=";

fn parse_ver(s: &str) -> Option<semver::Version> {
    semver::Version::parse(s.trim()).ok()
}

/// What a `pack.toml` says about versions, read without the schema (so that a key unknown to this sim cannot hide it).
pub struct Probe {
    pub format: Option<u32>,
    pub engine_min: Option<String>,
    pub engine_best: Option<String>,
}

pub fn probe(text: &str) -> Probe {
    let doc = toml::from_str::<toml::Table>(text).unwrap_or_default();
    let pack = doc.get("pack").and_then(|p| p.as_table());
    let get = |k: &str| pack.and_then(|p| p.get(k)).and_then(|v| v.as_str()).map(str::to_string);
    Probe {
        format: doc.get("format").and_then(|f| f.as_integer()).and_then(|f| u32::try_from(f).ok()),
        engine_min: get("engine_min"),
        engine_best: get("engine_best"),
    }
}

/// Applies the gate to one `pack.toml`. `false` = the pack cannot be read (an error was pushed). Warnings (P016 for a
/// version that is not semver, P022 for a pack made for a newer sim) are pushed and the pack goes on.
pub fn check(file: &str, text: &str, diags: &mut Vec<Diagnostic>) -> bool {
    let p = probe(text);
    let sim = parse_ver(SIM_VERSION).expect("SIM_VERSION is semver");
    let max_format = SUPPORTED_FORMATS.iter().copied().max().unwrap_or(1);
    if let Some(f) = p.format {
        if f > max_format {
            diags.push(Diagnostic::error("P020", file, format!(
                "this pack is written for a newer sim (pack format {f}, this sim reads up to {max_format}; sim {SIM_VERSION}) {TOKEN_NEEDS}]"))
                .near(text, "format"));
            return false;
        }
        if f < MIN_FORMAT {
            diags.push(Diagnostic::error("P021", file, format!(
                "this pack must be updated (pack format {f}, this sim reads {MIN_FORMAT} and later) {TOKEN_OUTDATED}{MIN_FORMAT}]"))
                .near(text, "format"));
            return false;
        }
    }
    if let Some(m) = &p.engine_min {
        match parse_ver(m) {
            Some(v) if v > sim => {
                diags.push(Diagnostic::error("P020", file, format!(
                    "this pack needs sim version {v} or later (this sim is {SIM_VERSION}) {TOKEN_NEEDS}{v}]")).near(text, "engine_min"));
                return false;
            }
            Some(_) => {}
            None => diags.push(Diagnostic::warn("P016", file, format!("engine_min {m:?} is not a version (x.y.z): ignored")).near(text, "engine_min")),
        }
    }
    if let Some(b) = &p.engine_best {
        match parse_ver(b) {
            Some(v) if v > sim => diags.push(Diagnostic::warn("P022", file, format!(
                "this pack is made for sim version {v} or later (this sim is {SIM_VERSION}): some functions are missing {TOKEN_DEGRADED}{v}]"))
                .near(text, "engine_best")),
            Some(_) => {}
            None => diags.push(Diagnostic::warn("P016", file, format!("engine_best {b:?} is not a version (x.y.z): ignored")).near(text, "engine_best")),
        }
    }
    true
}

/// Does the pack that declares `engine_best` follow the rules that appeared in sim version `since`? A pack without
/// `engine_best` is an old pack: the rules newer than its time are warnings for it (see `Pack::relax`).
pub fn declares_at_least(engine_best: Option<&str>, since: &str) -> bool {
    match (engine_best.and_then(parse_ver), parse_ver(since)) {
        (Some(b), Some(s)) => b >= s,
        _ => false,
    }
}

fn token_value<'a>(diags_text: &'a str, token: &str) -> Option<&'a str> {
    let i = diags_text.find(token)? + token.len();
    let rest = &diags_text[i..];
    Some(&rest[..rest.find(']')?])
}

/// The version a refused pack asks for, read from the error text a failed mount gives (`Some("")` = it asks for a newer
/// sim without naming the version).
pub fn needs_newer_sim(error_text: &str) -> Option<&str> {
    token_value(error_text, TOKEN_NEEDS)
}

/// The oldest pack format this sim reads, when the error says the pack must be updated.
pub fn pack_outdated(error_text: &str) -> Option<&str> {
    token_value(error_text, TOKEN_OUTDATED)
}

/// The version the pack is made for, when a warning text (or a list of them) says it is loaded in a degraded way.
pub fn degraded_for(warning_text: &str) -> Option<&str> {
    token_value(warning_text, TOKEN_DEGRADED)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> (bool, Vec<Diagnostic>) {
        let mut d = Vec::new();
        let ok = check("p:pack.toml", text, &mut d);
        (ok, d)
    }

    #[test]
    fn no_threshold_reads_as_an_old_pack() {
        let (ok, d) = run("format = 1\n[pack]\nid = \"x\"\n");
        assert!(ok && d.is_empty());
        assert!(!declares_at_least(None, "0.1.4"));
    }

    #[test]
    fn minimum_above_the_sim_refuses_with_the_version() {
        let (ok, d) = run("format = 1\n[pack]\nengine_min = \"9.0.0\"\nengine_best = \"9.0.0\"\n");
        assert!(!ok);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].code, "P020");
        assert_eq!(needs_newer_sim(&d[0].to_string()), Some("9.0.0"));
    }

    #[test]
    fn best_above_the_sim_only_warns() {
        let (ok, d) = run("format = 1\n[pack]\nengine_min = \"0.1.3\"\nengine_best = \"9.1.0\"\n");
        assert!(ok);
        assert_eq!(d.len(), 1);
        assert!(!d[0].is_error() && d[0].code == "P022");
        assert_eq!(degraded_for(&d[0].to_string()), Some("9.1.0"));
    }

    #[test]
    fn thresholds_at_or_below_the_sim_say_nothing() {
        let t = format!("format = 1\n[pack]\nengine_min = \"0.1.3\"\nengine_best = \"{SIM_VERSION}\"\n");
        let (ok, d) = run(&t);
        assert!(ok && d.is_empty());
        assert!(declares_at_least(Some(SIM_VERSION), "0.1.4"));
    }

    #[test]
    fn newer_format_is_a_newer_sim_and_older_format_is_a_pack_to_update() {
        let (ok, d) = run("format = 99\n[pack]\nid = \"x\"\n");
        assert!(!ok && d[0].code == "P020" && needs_newer_sim(&d[0].to_string()) == Some(""));
        // MIN_FORMAT is 1 today: nothing is older; the branch is exercised through the token reader
        assert_eq!(pack_outdated(&format!("x {TOKEN_OUTDATED}2] y")), Some("2"));
    }

    #[test]
    fn a_key_unknown_to_this_sim_cannot_hide_the_minimum() {
        let (ok, d) = run("format = 1\nfuture_key = 1\n[pack]\nengine_min = \"9.0.0\"\nfuture = true\n");
        assert!(!ok && d[0].code == "P020");
    }
}
