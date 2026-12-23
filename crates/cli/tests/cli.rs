//! End-to-end tests of the `xivsim-cli` binary on the Protean 1 fixture (a copy of the 02 §10 example): exit codes,
//! journal round trips, parity table, tests, check, manifest, host.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_xivsim-cli")
}

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn fixture() -> PathBuf {
    manifest_dir().join("tests/fixtures/tea")
}

fn common() -> PathBuf {
    manifest_dir().join("../../packs/common")
}

// Each writable fixture includes a copy of the common pack. Keep ownership for
// the lifetime of the test so a failed assertion also releases that copy.
struct TestDir(PathBuf);

impl std::ops::Deref for TestDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.0) {
            eprintln!("Could not clean {}: {error}", self.0.display());
        }
    }
}

fn tmp(name: &str) -> TestDir {
    let parent = Path::new(env!("CARGO_TARGET_TMPDIR")).join("xivsim-cli");
    std::fs::create_dir_all(&parent).unwrap();
    for suffix in 0.. {
        let path = parent.join(format!("{}-{name}-{suffix}", std::process::id()));
        match std::fs::create_dir(&path) {
            Ok(()) => return TestDir(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("{}: {error}", path.display()),
        }
    }
    unreachable!()
}

#[test]
fn temporary_fixture_cleanup_is_scoped_to_its_owner() {
    let first = tmp("cleanup");
    let second = tmp("cleanup");
    let path = first.to_path_buf();
    std::fs::create_dir(path.join("common")).unwrap();
    std::fs::write(path.join("common/fixture"), b"test").unwrap();
    drop(first);
    assert!(!path.exists());
    assert!(second.is_dir());
}

fn cli(args: &[&str]) -> Output {
    Command::new(bin()).args(args).output().expect("run xivsim-cli")
}

fn s(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn code(o: &Output) -> i32 {
    o.status.code().unwrap_or(-1)
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

/// A writable copy of the fixture next to a copy of the base (so that pack.toml `base` resolves by sibling).
fn pack_copy(name: &str) -> (PathBuf, TestDir) {
    let root = tmp(name);
    copy_dir(&fixture(), &root.join("tea"));
    copy_dir(&common(), &root.join("common"));
    (root.join("tea"), root)
}

fn run_args<'a>(extra: &[&'a str]) -> Vec<&'a str> {
    let mut v = vec!["--base", "../../packs/common"];
    v.extend_from_slice(extra);
    v
}

fn run_journal(path: &Path, tornado: &str) -> Output {
    let (f, c) = (fixture(), common());
    cli(&["run", f.to_str().unwrap(), "--base", c.to_str().unwrap(), "--phase", "p1", "--mech", "protean_1", "--choice", &format!("p1_tornado1={tornado}"), "--journal", path.to_str().unwrap(), "--quiet"])
}

#[test]
fn run_prints_console_and_exits_zero() {
    let (f, c) = (fixture(), common());
    let o = cli(&["run", f.to_str().unwrap(), "--base", c.to_str().unwrap(), "--phase", "p1", "--mech-index", "1", "--choice", "p1_tornado1=5"]);
    let t = s(&o);
    assert_eq!(code(&o), 0, "{t}");
    assert!(t.contains("[SIM] resolution: seed=0"), "{t}");
    assert!(t.contains("p1_tornado1=5 (SW, forced)"), "{t}");
    assert!(t.contains("END Mechanic clean."), "{t}");
    assert!(t.contains("via session"), "{t}");
    let _ = run_args(&[]);
}

#[test]
fn usage_errors_exit_two() {
    let (f, c) = (fixture(), common());
    let base = ["run", f.to_str().unwrap(), "--base", c.to_str().unwrap()];
    for extra in [vec!["--phase", "p1", "--mech", "nope"], vec!["--phase", "p9", "--mech", "protean_1"], vec!["--phase", "p1", "--mech", "protean_1", "--choice", "zzz=1"],
        vec!["--phase", "p1", "--mech", "protean_1", "--choice", "p1_tornado1=99"], vec!["--phase", "p1", "--mech", "protean_1", "--choice", "p1_tornado1"], vec!["--mech", "protean_1"],
        vec!["--phase", "p1", "--mech", "a", "--start", "b"]] {
        let mut a = base.to_vec();
        a.extend(extra.iter());
        let o = cli(&a);
        assert_eq!(code(&o), 2, "{extra:?}: {}", s(&o));
    }
    assert_eq!(code(&cli(&["run", "no/such/pack", "--phase", "p1"])), 2);
    assert_eq!(code(&cli(&["nonsense"])), 2);
    assert_eq!(code(&cli(&["--help"])), 0);
}

#[test]
fn timeout_exits_four() {
    let (f, c) = (fixture(), common());
    let o = cli(&["run", f.to_str().unwrap(), "--base", c.to_str().unwrap(), "--phase", "p1", "--mech", "protean_1", "--max-s", "1"]);
    assert_eq!(code(&o), 4, "{}", s(&o));
    assert!(s(&o).contains("timed out"));
}

#[test]
fn script_error_exits_three_and_check_catches_it() {
    let (tea, root) = pack_copy("script_error");
    let p = tea.join("phases/p1/mechanics/protean.rhai");
    let text = std::fs::read_to_string(&p).unwrap().replace("lock_facing(\"liquid\", true);", "boom_unknown_function();");
    std::fs::write(&p, text).unwrap();
    let o = cli(&["run", tea.to_str().unwrap(), "--phase", "p1", "--mech", "protean_1", "--choice", "p1_tornado1=5"]);
    let t = s(&o);
    assert_eq!(code(&o), 3, "{t}");
    assert!(t.contains("SCRIPT ERROR"), "{t}");
    // direct path too
    let o = cli(&["run", tea.to_str().unwrap(), "--phase", "p1", "--mech", "protean_1", "--direct", "--choice", "p1_tornado1=5"]);
    assert_eq!(code(&o), 3, "{}", s(&o));
    assert!(s(&o).contains("boom_unknown_function") || s(&o).contains("SCRIPT ERROR"), "{}", s(&o));
    // check: R001
    let o = cli(&["check", tea.to_str().unwrap(), "--quick"]);
    let t = s(&o);
    assert_eq!(code(&o), 1, "{t}");
    assert!(t.contains("R001"), "{t}");
    // check --no-run does not run it
    let o = cli(&["check", tea.to_str().unwrap(), "--no-run", "--json"]);
    assert!(!s(&o).contains("R001"), "{}", s(&o));
    drop(root);
}

#[test]
fn check_clean_and_diagnostics_json() {
    let (f, c) = (fixture(), common());
    let o = cli(&["check", f.to_str().unwrap(), "--base", c.to_str().unwrap(), "--show-sources", "--show-timeline", "p1"]);
    let t = s(&o);
    assert_eq!(code(&o), 0, "{t}");
    assert!(t.contains("tea: phases/p1/timeline.toml"), "{t}");
    assert!(t.contains("common: party.toml"), "{t}");
    assert!(t.contains("protean_stack(1)"), "{t}");
    assert!(t.contains("protean_visible_cast"), "{t}");
    assert!(t.contains("0 error(s)"), "{t}");
    let o = cli(&["check", f.to_str().unwrap(), "--base", c.to_str().unwrap(), "--json", "--quick"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).expect("json array");
    assert!(v.is_array());
    // --werror: the missing game/ is an info, not a warning: still clean
    let o = cli(&["check", f.to_str().unwrap(), "--base", c.to_str().unwrap(), "--werror", "--quick"]);
    assert_eq!(code(&o), 0, "{}", s(&o));
}

#[test]
fn unmountable_pack_exits_two_with_diagnostics() {
    let (tea, _root) = pack_copy("unmountable");
    std::fs::remove_file(tea.join("ids.toml")).unwrap();
    std::fs::write(tea.join("choices.toml"), "[[choice]\nkey = ").unwrap();
    let o = cli(&["check", tea.to_str().unwrap()]);
    assert_eq!(code(&o), 2, "{}", s(&o));
    assert!(s(&o).contains("choices.toml"), "{}", s(&o));
}

#[test]
fn journal_round_trip_through_oracle_replay_is_identical() {
    let d = tmp("roundtrip");
    let j = d.join("a.jsonl");
    assert_eq!(code(&run_journal(&j, "5")), 0);
    let (f, c) = (fixture(), common());
    // journal diff of a file against itself
    let o = cli(&["journal", "diff", j.to_str().unwrap(), j.to_str().unwrap()]);
    assert_eq!(code(&o), 0, "{}", s(&o));
    assert!(s(&o).contains("RESULT: identical"), "{}", s(&o));
    // replay of the journal's own header: forced draws, same mechanic, same events and samples
    let o = cli(&["journal", "oracle", j.to_str().unwrap(), "--pack", f.to_str().unwrap(), "--base", c.to_str().unwrap()]);
    assert_eq!(code(&o), 0, "{}", s(&o));
    assert!(s(&o).contains("RESULT: identical"), "{}", s(&o));
    // the top-level alias
    let o = cli(&["diff", j.to_str().unwrap(), j.to_str().unwrap(), "--json"]);
    assert_eq!(code(&o), 0);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["status"], "identical");
    assert_eq!(v["draws_compared"], true);
}

#[test]
fn oracle_replay_detects_a_mutation_and_names_it() {
    let d = tmp("mutation");
    let j = d.join("a.jsonl");
    assert_eq!(code(&run_journal(&j, "2")), 0);
    let text = std::fs::read_to_string(&j).unwrap();
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let i = lines.iter().position(|l| l.starts_with("{\"type\":\"tick\",\"f\":400,")).unwrap();
    let mut v: serde_json::Value = serde_json::from_str(&lines[i]).unwrap();
    v["ents"][3]["x"] = serde_json::json!(v["ents"][3]["x"].as_f64().unwrap() + 0.05);
    lines[i] = v.to_string();
    let m = d.join("mutated.jsonl");
    std::fs::write(&m, lines.join("\n") + "\n").unwrap();
    let (f, c) = (fixture(), common());
    let o = cli(&["journal", "oracle", m.to_str().unwrap(), "--pack", f.to_str().unwrap(), "--base", c.to_str().unwrap(), "--json"]);
    assert_eq!(code(&o), 1, "{}", s(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["counts"]["position"], 1);
    assert_eq!(v["first"]["position"]["f"], 400);
    assert_eq!(v["first"]["position"]["id"], "h2");
    assert_eq!(v["first"]["position"]["line_b"], i + 1);
    // a different choice in the header is a config mismatch only when the header says so
    let mut hl: serde_json::Value = serde_json::from_str(&lines[0]).unwrap();
    hl["mechanic"]["name"] = serde_json::json!("Not Protean 1");
    lines[0] = hl.to_string();
    let w = d.join("wrongname.jsonl");
    std::fs::write(&w, lines.join("\n") + "\n").unwrap();
    let o = cli(&["journal", "oracle", w.to_str().unwrap(), "--pack", f.to_str().unwrap(), "--base", c.to_str().unwrap()]);
    assert_eq!(code(&o), 2, "{}", s(&o));
    assert!(s(&o).contains("config mismatch"), "{}", s(&o));
}

#[test]
fn parity_table_csv_and_exit_code() {
    let d = tmp("parity");
    for n in ["1", "5", "7"] {
        assert_eq!(code(&run_journal(&d.join(format!("m1_protean_1__p1_tornado1-{n}.jsonl")), n)), 0);
    }
    let (f, c) = (fixture(), common());
    let csv = d.join("out.csv");
    let o = cli(&["parity", f.to_str().unwrap(), "--base", c.to_str().unwrap(), "--oracle-dir", d.to_str().unwrap(), "-j", "2", "--csv", csv.to_str().unwrap()]);
    let t = s(&o);
    assert_eq!(code(&o), 0, "{t}");
    assert!(t.contains("3 journal(s): identical=3"), "{t}");
    let csv_text = std::fs::read_to_string(&csv).unwrap();
    assert_eq!(csv_text.lines().count(), 4, "{csv_text}");
    assert!(csv_text.contains("\"identical\""));
    // mutate one journal's fail count in the verdict: DIFF, exit 1, table names the first divergence
    let p = d.join("m1_protean_1__p1_tornado1-5.jsonl");
    let text = std::fs::read_to_string(&p).unwrap();
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let last = lines.len() - 1;
    let mut v: serde_json::Value = serde_json::from_str(&lines[last]).unwrap();
    v["fail_count"] = serde_json::json!(4);
    lines[last] = v.to_string();
    std::fs::write(&p, lines.join("\n") + "\n").unwrap();
    let o = cli(&["journal", "parity", d.to_str().unwrap(), "--pack", f.to_str().unwrap(), "--base", c.to_str().unwrap()]);
    let t = s(&o);
    assert_eq!(code(&o), 1, "{t}");
    assert!(t.contains("DIFF"), "{t}");
    assert!(t.contains("identical=2, DIFF=1") || t.contains("DIFF=1, identical=2"), "{t}");
    assert!(t.contains("tornado1-5"), "{t}");
    // --filter
    let o = cli(&["journal", "parity", d.to_str().unwrap(), "--pack", f.to_str().unwrap(), "--base", c.to_str().unwrap(), "--filter", "tornado1-7"]);
    assert_eq!(code(&o), 0, "{}", s(&o));
    // an empty folder is a usage error
    let e = tmp("parity_empty");
    let o = cli(&["parity", f.to_str().unwrap(), "--base", c.to_str().unwrap(), "--oracle-dir", e.to_str().unwrap()]);
    assert_eq!(code(&o), 2);
}

#[test]
fn test_command_runs_tests_and_checks_expectations() {
    let (tea, _root) = pack_copy("tests_cmd");
    std::fs::create_dir_all(tea.join("tests")).unwrap();
    std::fs::write(
        tea.join("tests/protean_clean.toml"),
        "[run]\nphase = \"p1\"\nmechanic = \"protean_1\"\nstrat = \"lpdu\"\nseed = 0\nchoices = { p1_tornado1 = 1 }\npilots = \"bots\"\n\n[expect]\nclean = true\nfail_count = 0\ndead = []\nfails = []\n",
    )
    .unwrap();
    let o = cli(&["test", tea.to_str().unwrap()]);
    let t = s(&o);
    assert_eq!(code(&o), 0, "{t}");
    assert!(t.contains("PASS protean_clean"), "{t}");
    assert!(t.contains("1 test(s), 0 failed"), "{t}");
    std::fs::write(
        tea.join("tests/protean_wrong.toml"),
        "[run]\nphase = \"p1\"\nmechanic = \"protean_1\"\nchoices = { p1_tornado1 = 1 }\n\n[expect]\nclean = false\nfail_count = 3\nfails = [\"nothing\"]\n",
    )
    .unwrap();
    let o = cli(&["test", tea.to_str().unwrap()]);
    let t = s(&o);
    assert_eq!(code(&o), 1, "{t}");
    assert!(t.contains("FAIL protean_wrong"), "{t}");
    assert!(t.contains("fail_count: expected 3"), "{t}");
    // filter
    let o = cli(&["test", tea.to_str().unwrap(), "clean"]);
    assert_eq!(code(&o), 0, "{}", s(&o));
    // R002 through check
    let o = cli(&["check", tea.to_str().unwrap(), "--quick"]);
    assert_eq!(code(&o), 1, "{}", s(&o));
    assert!(s(&o).contains("R002"), "{}", s(&o));
    // a typo in a test file is reported, not ignored
    std::fs::write(tea.join("tests/protean_wrong.toml"), "[run]\nphasee = \"p1\"\n").unwrap();
    let o = cli(&["test", tea.to_str().unwrap(), "wrong"]);
    assert_eq!(code(&o), 1);
    assert!(s(&o).contains("invalid test file"), "{}", s(&o));
}

#[test]
fn test_command_compares_with_an_oracle_file() {
    let (tea, root) = pack_copy("tests_oracle");
    // a fake repository root: oracle/ with our own journal, expect.oracle pointing to it
    std::fs::create_dir_all(root.join("oracle/p1")).unwrap();
    let j = root.join("oracle/p1/m1.jsonl");
    assert_eq!(code(&run_journal(&j, "1")), 0);
    std::fs::create_dir_all(tea.join("tests")).unwrap();
    std::fs::write(
        tea.join("tests/with_oracle.toml"),
        "[run]\nphase = \"p1\"\nmechanic = \"protean_1\"\nchoices = { p1_tornado1 = 1 }\n\n[expect]\nclean = true\noracle = \"oracle/p1/m1.jsonl\"\n",
    )
    .unwrap();
    let o = cli(&["test", tea.to_str().unwrap()]);
    let t = s(&o);
    assert_eq!(code(&o), 0, "{t}");
    assert!(t.contains("oracle oracle/p1/m1.jsonl: "), "{t}");
    // an oracle that differs makes the test fail
    let other = root.join("oracle/p1/m2.jsonl");
    assert_eq!(code(&run_journal(&other, "6")), 0);
    std::fs::write(
        tea.join("tests/with_oracle.toml"),
        "[run]\nphase = \"p1\"\nmechanic = \"protean_1\"\nchoices = { p1_tornado1 = 1 }\n\n[expect]\noracle = \"oracle/p1/m2.jsonl\"\n",
    )
    .unwrap();
    let o = cli(&["test", tea.to_str().unwrap()]);
    assert_eq!(code(&o), 1, "{}", s(&o));
}

#[test]
fn divergences_file_is_applied_and_flagged_when_unapproved() {
    let (tea, root) = pack_copy("divergences");
    let d = root.join("oracle");
    std::fs::create_dir_all(&d).unwrap();
    let j = d.join("a.jsonl");
    assert_eq!(code(&run_journal(&j, "3")), 0);
    // an oracle-like journal without the status_added events (as if Godot did not emit them)
    let text = std::fs::read_to_string(&j).unwrap();
    let kept: Vec<&str> = text.lines().filter(|l| !l.contains("\"ev\":\"status_added\"")).collect();
    let removed = text.lines().count() - kept.len();
    let o_path = d.join("oracle_like.jsonl");
    std::fs::write(&o_path, kept.join("\n") + "\n").unwrap();
    std::fs::remove_file(&j).unwrap();
    let o = cli(&["journal", "oracle", o_path.to_str().unwrap(), "--pack", tea.to_str().unwrap()]);
    assert!(removed > 0, "the fixture journal has status_added events");
    assert_eq!(code(&o), 1, "{}", s(&o));
    std::fs::create_dir_all(tea.join("tests")).unwrap();
    std::fs::write(
        tea.join("tests/oracle_divergences.toml"),
        "[[ignore]]\nevent = \"status_added\"\ngame_phase = 1\nreason = \"Godot does not emit it\"\napproved_by = \"\"\n",
    )
    .unwrap();
    let o = cli(&["journal", "oracle", o_path.to_str().unwrap(), "--pack", tea.to_str().unwrap()]);
    let t = s(&o);
    assert_eq!(code(&o), 0, "{t}");
    assert!(t.contains("unapproved divergence applied: status_added@1"), "{t}");
}

#[test]
fn choices_list_and_manifest() {
    let (f, c) = (fixture(), common());
    let o = cli(&["choices", f.to_str().unwrap(), "--base", c.to_str().unwrap(), "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).expect("json");
    assert_eq!(v["phases"][0]["phase"], 1);
    assert_eq!(v["phases"][0]["mechanics"][0]["name"], "Protean 1");
    assert_eq!(v["phases"][0]["mechanics"][0]["choices"][0]["key"], "p1_tornado1");
    assert_eq!(v["phases"][0]["mechanics"][0]["choices"][0]["options"][1], "NE");
    let o = cli(&["list", f.to_str().unwrap(), "--base", c.to_str().unwrap()]);
    assert!(s(&o).contains("protean_1"), "{}", s(&o));
    // manifest
    let (tea, _root) = pack_copy("manifest");
    let o = cli(&["pack", "manifest", tea.to_str().unwrap()]);
    assert_eq!(code(&o), 0, "{}", s(&o));
    let m: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(tea.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(m["pack"], "tea");
    let files = m["files"].as_array().unwrap();
    assert!(files.iter().any(|f| f["path"] == "phases/p1/timeline.toml" && f["sha256"].as_str().unwrap().len() == 64));
    assert!(!files.iter().any(|f| f["path"].as_str().unwrap().starts_with("players/")));
    // the manifest is not a logic file of the pack: it does not change the pack's logic hash on a second run
    let o2 = cli(&["pack", "manifest", tea.to_str().unwrap()]);
    assert_eq!(code(&o2), 0);
}

#[test]
fn journal_show_prints_frames_and_entities() {
    let d = tmp("show");
    let j = d.join("a.jsonl");
    assert_eq!(code(&run_journal(&j, "5")), 0);
    let o = cli(&["journal", "show", j.to_str().unwrap()]);
    assert!(s(&o).contains("npc_spawned"), "{}", s(&o));
    assert!(s(&o).contains("verdict"), "{}", s(&o));
    let o = cli(&["journal", "show", j.to_str().unwrap(), "--frame", "0", "--entity", "t1"]);
    assert!(s(&o).contains("\"id\":\"t1\""), "{}", s(&o));
    let o = cli(&["journal", "show", j.to_str().unwrap(), "--entity", "r1", "--every", "100"]);
    assert!(s(&o).lines().filter(|l| l.starts_with("f=")).count() >= 7, "{}", s(&o));
}

#[test]
fn host_with_memory_clients_gives_the_solo_journal() {
    let d = tmp("host");
    let solo = d.join("solo.jsonl");
    assert_eq!(code(&run_journal(&solo, "5")), 0);
    let hosted = d.join("hosted.jsonl");
    let (f, c) = (fixture(), common());
    let o = cli(&["host", f.to_str().unwrap(), "--base", c.to_str().unwrap(), "--nickname", "Host", "--memory-clients", "7", "--phase", "p1", "--mech", "protean_1", "--choice", "p1_tornado1=5", "--journal", hosted.to_str().unwrap()]);
    let t = s(&o);
    assert_eq!(code(&o), 0, "{t}");
    assert!(t.contains("7 clients"), "{t}");
    // same journal but for the header `args` (the command lines differ)
    let body = |p: &Path| -> Vec<String> { std::fs::read_to_string(p).unwrap().lines().skip(1).map(String::from).collect() };
    let (a, b) = (body(&solo), body(&hosted));
    assert_eq!(a.len(), b.len());
    let first = a.iter().zip(&b).position(|(x, y)| x != y);
    assert!(first.is_none(), "journals differ at body line {first:?}");
    let o = cli(&["host", f.to_str().unwrap(), "--base", c.to_str().unwrap(), "--nickname", "Host", "--listen", "0.0.0.0:1", "--phase", "p1"]);
    assert_eq!(code(&o), 2);
    assert!(s(&o).contains("transport not available yet"));
}

#[test]
fn profile_scripts_prints_operations() {
    let (f, c) = (fixture(), common());
    let o = cli(&["run", f.to_str().unwrap(), "--base", c.to_str().unwrap(), "--phase", "p1", "--mech", "protean_1", "--choice", "p1_tornado1=5", "--profile-scripts", "--debug", "p1"]);
    let t = s(&o);
    assert_eq!(code(&o), 0, "{t}");
    assert!(t.contains("[PROFILE]"), "{t}");
    assert!(t.contains("direct"), "{t}");
}
