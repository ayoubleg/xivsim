//! `run` on the Protean 1 fixture (a copy of the 02 §10 example, not the real TEA pack): the session path and the
//! direct path must produce the same journal, and the journal is compared with the oracle when it is present.

use std::path::PathBuf;

use xivsim_cli::diff::{diff_texts, print_report, DiffOptions};
use xivsim_cli::run::{execute, PackLoc, RunSpec, Select};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn loc() -> PackLoc {
    PackLoc::new(root().join("tests/fixtures/tea"), Some(root().join("../../packs/common")))
}

fn spec(tornado1: u32) -> RunSpec {
    let mut s = RunSpec::new("p1", Select::Mech("protean_1".into()), "lpdu");
    s.choices.push(("p1_tornado1".into(), tornado1));
    s
}

#[test]
fn session_and_direct_paths_give_the_same_journal() {
    let mut a = spec(5);
    let s = execute(&loc(), &a).unwrap();
    a.direct = true;
    let d = execute(&loc(), &a).unwrap();
    assert!(s.used_session && !d.used_session);
    assert!(s.ended && d.ended);
    assert_eq!(s.fail_count, d.fail_count);
    assert_eq!(s.journal, d.journal, "session and direct journals differ");
    assert!(s.journal.lines().count() > 500);
    assert!(s.resolution.starts_with("[SIM] resolution: seed=0"), "{}", s.resolution);
    assert!(s.resolution.contains("p1_tornado1=5"), "{}", s.resolution);
}

#[test]
fn header_describes_the_selection() {
    let o = execute(&loc(), &spec(5)).unwrap();
    let h: serde_json::Value = serde_json::from_str(o.journal.lines().next().unwrap()).unwrap();
    assert_eq!(h["type"], "header");
    assert_eq!(h["mode"], "mechanic");
    assert_eq!(h["game_phase"], 1);
    assert_eq!(h["mechanic"]["index"], 1);
    assert_eq!(h["start"]["index"], 1);
    assert_eq!(h["choices"][0]["key"], "p1_tornado1");
    assert_eq!(h["choices"][0]["value"], 5);
    assert_eq!(h["choices"][0]["forced"], true);
}

#[test]
fn script_free_exit_codes_and_errors() {
    // unknown mechanic / choice / phase are usage errors, reported before anything runs
    let mut s = spec(5);
    s.select = Select::Mech("nope".into());
    assert!(execute(&loc(), &s).unwrap_err().contains("no mechanic"));
    let mut s = spec(5);
    s.choices.push(("zzz".into(), 1));
    assert!(execute(&loc(), &s).unwrap_err().contains("unknown choice"));
    let mut s = spec(9);
    s.choices[0].1 = 99;
    assert!(execute(&loc(), &s).unwrap_err().contains("out of range"));
    let mut s = spec(5);
    s.phase = "p9".into();
    assert!(execute(&loc(), &s).unwrap_err().contains("unknown phase"));
}

#[test]
fn timeout_stops_the_run() {
    let mut s = spec(5);
    s.max_s = 1.0;
    let o = execute(&loc(), &s).unwrap();
    assert!(o.timed_out);
    assert_eq!(o.exit_code(), 4);
}

#[test]
fn oracle_comparison_report() {
    let p = root().join("../../oracle/p1/m3_protean_1__p1_tornado1-5.jsonl");
    let Ok(oracle) = std::fs::read_to_string(&p) else { return };
    let o = execute(&loc(), &spec(5)).unwrap();
    // the fixture has one mechanic and two start points: the header indices differ from the full TEA pack
    let opt = DiffOptions { check_header: false, max_report: 5, ..Default::default() };
    let r = diff_texts(&o.journal, &oracle, &opt).unwrap();
    let mut out = Vec::new();
    print_report(&r, &mut out, true).unwrap();
    eprintln!("{}", String::from_utf8_lossy(&out));
}
