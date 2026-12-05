//! Strat layering (03 §3.8.1): `base = "<strat>"` resolves every key a strat does not define from its base, key by
//! key; provenance (inherited / overridden / new), G006 / G007 reports, bot chain, strat timeline, guide metadata and
//! the G008 / G009 errors. Fixture: `tests/fixtures/fight` (strat `a`), strats `b`, `c` added by each test.

use std::path::PathBuf;

use xivsim_pack::strat::Origin;
use xivsim_pack::{mount, Diagnostic, DirSource, Frame, MemorySource, Pack, PackSource, TableValue};
use xivsim_sim_core::{EntrySource, Value, Vec2};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn dir_mem(id: &str) -> MemorySource {
    let src = DirSource::new(fixtures().join(id));
    let mut m = MemorySource::new(id);
    for p in src.list().unwrap() {
        m.insert(p.as_str(), src.read(&p).unwrap());
    }
    m
}

const HEAD: &str = "[strat]\nkey = \"b\"\nlabel = \"fight-strat-a\"\nbase = \"a\"\nphases = [\"p1\"]\n";

/// The fixture pack with extra files and `strats = [..]` replaced.
fn build(strats: &[&str], files: &[(&str, &str)]) -> Result<Pack, Vec<Diagnostic>> {
    let common = dir_mem("common");
    let mut fight = dir_mem("fight");
    let manifest = std::fs::read_to_string(fixtures().join("fight/pack.toml")).unwrap();
    let list = strats.iter().map(|s| format!("\"{s}\"")).collect::<Vec<_>>().join(", ");
    fight.insert("pack.toml", manifest.replace("strats = [\"a\"]", &format!("strats = [{list}]")));
    for (p, t) in files {
        fight.insert(p, *t);
    }
    mount(Some(&common as &dyn PackSource), &fight)
}

fn ok(strats: &[&str], files: &[(&str, &str)]) -> Pack {
    build(strats, files).unwrap_or_else(|d| panic!("{d:#?}"))
}

fn errors(strats: &[&str], files: &[(&str, &str)]) -> Vec<Diagnostic> {
    match build(strats, files) {
        Ok(p) => p.check_static().into_iter().filter(Diagnostic::is_error).collect(),
        Err(d) => d,
    }
}

fn origin(p: &Pack, strat: &str, path: &str) -> Origin {
    p.strats[strat].origins.iter().find(|o| o.path() == path).unwrap_or_else(|| panic!("no key {path}")).origin.clone()
}

fn b_toml(body: &str) -> String {
    format!("{HEAD}{body}")
}

#[test]
fn a_strat_without_keys_resolves_everything_from_its_base() {
    let p = ok(&["a", "b"], &[("strats/b/strat.toml", HEAD)]);
    let (a, b) = (&p.strats["a"], &p.strats["b"]);
    assert_eq!(a.per_phase, b.per_phase, "resolved data equal");
    assert_eq!(b.base.as_deref(), Some("a"));
    assert_eq!(b.chain, ["a", "b"]);
    assert!(b.origins.iter().all(|o| matches!(o.origin, Origin::Inherited(ref s) if s == "a")), "{:?}", b.origins);
    // not a single key is defined by b
    assert!(!b.origins.is_empty());
    // the base itself is all Own
    assert!(a.origins.iter().all(|o| o.origin == Origin::Own));
}

#[test]
fn keys_are_overridden_one_by_one() {
    let body = "\n[p1.points]\nCENTER_SPOT = [9.0, 9.0]\nBRAND_NEW = [1.0, 2.0]\n\n[p1.params]\nDELAY = 0.7\n\n[p1.lists]\nWAIT = [[1.0, 1.0]]\n";
    let p = ok(&["a", "b"], &[("strats/b/strat.toml", &b_toml(body))]);
    let b = &p.strats["b"].per_phase["p1"];
    let a = &p.strats["a"].per_phase["p1"];
    // overridden point, new point; START (which names CENTER_SPOT for t2) is parsed against the final points
    assert_eq!(b.points["CENTER_SPOT"], Vec2::new(9.0, 9.0));
    assert_eq!(b.points["BRAND_NEW"], Vec2::new(1.0, 2.0));
    assert_eq!(b.tables["START"].values["t2"], TableValue::Point(Vec2::new(9.0, 9.0)), "late binding of point names");
    assert_eq!(a.tables["START"].values["t2"], TableValue::Point(Vec2::new(0.0, -1.0)));
    // parameters: DELAY replaced, the others inherited
    assert_eq!(b.params["DELAY"], Value::Float(0.7));
    assert_eq!(b.params["NAMES"], a.params["NAMES"]);
    assert_eq!(b.lists["WAIT"], vec![Vec2::new(1.0, 1.0)]);
    // the step of the base reads sp::DELAY after the merge: it sees b's value
    assert_eq!(a.steps[0].delay, 0.3);
    assert_eq!(b.steps[0].delay, 0.7);
    // provenance
    assert_eq!(origin(&p, "b", "p1.points.CENTER_SPOT"), Origin::Overrides("a".into()));
    assert_eq!(origin(&p, "b", "p1.points.BRAND_NEW"), Origin::Own);
    assert_eq!(origin(&p, "b", "p1.tables.START"), Origin::Inherited("a".into()));
    assert_eq!(origin(&p, "b", "p1.params.DELAY"), Origin::Overrides("a".into()));
    assert_eq!(origin(&p, "b", "p1.params.NAMES"), Origin::Inherited("a".into()));
    assert_eq!(origin(&p, "b", "p1.lists.WAIT"), Origin::Overrides("a".into()));
    assert_eq!(origin(&p, "b", "p1.steps.first"), Origin::Inherited("a".into()));
    assert_eq!(origin(&p, "b", "p1.values.holder"), Origin::Inherited("a".into()));
}

#[test]
fn a_table_is_replaced_whole_and_keeps_the_frame_it_was_written_in() {
    let body = "\n[p1]\nframe = \"xiv\"\n\n[p1.tables.SOME]\nroles = [\"t2\"]\nt2 = [5.0, 5.0]\n\n[p1.tables.FRESH]\nt1 = [0,0]\nt2 = [0,0]\nh1 = [0,0]\nh2 = [0,0]\nm1 = [0,0]\nm2 = [0,0]\nr1 = [0,0]\nr2 = [0,0]\n";
    let p = ok(&["a", "b"], &[("strats/b/strat.toml", &b_toml(body))]);
    let b = &p.strats["b"].per_phase["p1"];
    // SOME of a had roles [t1, h1]: b's version replaces it, not merges
    assert_eq!(b.tables["SOME"].keys, vec!["t2"]);
    assert_eq!(b.tables["SOME"].frame, Frame::Xiv, "b's own table: b's phase frame");
    assert_eq!(b.tables["FRESH"].frame, Frame::Xiv);
    // a's tables stay in the frame of a ("rel")
    assert_eq!(b.tables["START"].frame, Frame::Rel);
    assert_eq!(b.frame, Some(Frame::Xiv));
    assert_eq!(origin(&p, "b", "p1.frame.frame"), Origin::Overrides("a".into()));
    // without a frame of its own, a table written by b takes the inherited phase frame
    let body = "\n[p1.tables.FRESH]\nroles = [\"t1\"]\nt1 = [0,0]\n";
    let p = ok(&["a", "b"], &[("strats/b/strat.toml", &b_toml(body))]);
    assert_eq!(p.strats["b"].per_phase["p1"].tables["FRESH"].frame, Frame::Rel);
}

#[test]
fn steps_are_replaced_by_their_on() {
    let body = "\n[[p1.step]]\non = \"first\"\ndelay = 1.5\ntable = \"SOME\"\n\n[[p1.step]]\non = \"second\"\ntable = \"START\"\n";
    let p = ok(&["a", "b"], &[("strats/b/strat.toml", &b_toml(body))]);
    let steps = &p.strats["b"].per_phase["p1"].steps;
    assert_eq!(steps.len(), 2, "{steps:?}");
    assert_eq!((steps[0].on.as_str(), steps[0].table.as_str(), steps[0].delay), ("first", "SOME", 1.5));
    assert!(steps[0].overrides.is_empty(), "the base step of `first` is gone, with its override");
    assert_eq!(steps[1].on, "second");
    assert_eq!(origin(&p, "b", "p1.steps.first"), Origin::Overrides("a".into()));
    assert_eq!(origin(&p, "b", "p1.steps.second"), Origin::Own);
    // a step table that no layer defines is still an error, reported at b's file
    let e = errors(&["a", "b"], &[("strats/b/strat.toml", &b_toml("\n[[p1.step]]\non = \"first\"\ntable = \"NOPE\"\n"))]);
    let g = e.iter().find(|d| d.code == "G005").unwrap();
    assert_eq!(g.file, "fight:strats/b/strat.toml");
}

#[test]
fn bot_files_and_strat_timeline_follow_the_chain() {
    let p = ok(&["a", "b"], &[("strats/b/strat.toml", HEAD), ("strats/b/bots/p1.rhai", "fn x() {}\n")]);
    let chain: Vec<(&str, &str)> = p.strats["b"].bot_chain["p1"].iter().map(|(k, f)| (k.as_str(), f.as_str())).collect();
    assert_eq!(chain, [("a", "strats/a/bots/p1.rhai"), ("b", "strats/b/bots/p1.rhai")]);
    assert_eq!(p.strats["b"].bots["p1"].as_str(), "strats/b/bots/p1.rhai", "own file");
    assert_eq!(p.strats["a"].bot_chain["p1"].len(), 1);
    // without a bots file of its own: the base's only, and no G002
    let p = ok(&["a", "b"], &[("strats/b/strat.toml", HEAD)]);
    assert_eq!(p.strats["b"].bot_chain["p1"].len(), 1);
    assert!(p.strats["b"].bots.is_empty());
    assert!(!p.check_static().iter().any(|d| d.code == "G002"));
    // strat timeline: inherited whole, then replaced whole by an own file
    let a_calls = p.strats["a"].timeline["p1"].iter().map(|e| e.t).collect::<Vec<_>>();
    assert_eq!(p.strats["b"].timeline["p1"].iter().map(|e| e.t).collect::<Vec<_>>(), a_calls);
    assert_eq!(origin(&p, "b", "p1.timeline.timeline"), Origin::Inherited("a".into()));
    let p = ok(&["a", "b"], &[("strats/b/strat.toml", HEAD), ("strats/b/phases/p1/timeline.toml", "[[entry]]\nt = 2.0\ncall = \"strat_move\"\nargs = [2]\n")]);
    let tl = &p.strats["b"].timeline["p1"];
    assert_eq!(tl.len(), 1);
    assert_eq!((tl[0].t, tl[0].source), (2.0, EntrySource::Strat));
    assert_eq!(origin(&p, "b", "p1.timeline.timeline"), Origin::Overrides("a".into()));
    // run_defs: the entries of b are the phase's plus b's timeline
    let d = p.run_defs("b").unwrap();
    assert_eq!(d.phases[0].entries.iter().filter(|e| e.source == EntrySource::Strat).count(), 1);
}

#[test]
fn chains_of_three_resolve_from_the_nearest_definer() {
    let c = "[strat]\nkey = \"c\"\nlabel = \"fight-strat-a\"\nbase = \"b\"\nphases = [\"p1\"]\n\n[p1.params]\nDELAY = 0.9\n";
    let b = b_toml("\n[p1.points]\nCENTER_SPOT = [3.0, 3.0]\n[p1.params]\nDELAY = 0.5\n");
    let p = ok(&["a", "b", "c"], &[("strats/b/strat.toml", &b), ("strats/c/strat.toml", c)]);
    let cp = &p.strats["c"];
    assert_eq!(cp.chain, ["a", "b", "c"]);
    assert_eq!(cp.per_phase["p1"].points["CENTER_SPOT"], Vec2::new(3.0, 3.0), "b's value, c does not define it");
    assert_eq!(cp.per_phase["p1"].params["DELAY"], Value::Float(0.9));
    assert_eq!(origin(&p, "c", "p1.points.CENTER_SPOT"), Origin::Inherited("b".into()));
    assert_eq!(origin(&p, "c", "p1.params.DELAY"), Origin::Overrides("b".into()));
    assert_eq!(origin(&p, "c", "p1.tables.START"), Origin::Inherited("a".into()));
    assert_eq!(cp.per_phase["p1"].steps[0].delay, 0.9);
}

#[test]
fn inherited_expected_keys_are_g006_and_overridden_ones_are_reported_g007() {
    let body = "\n[p1.points]\nCENTER_SPOT = [9.0, 9.0]\n";
    let p = ok(&["a", "b"], &[("strats/b/strat.toml", &b_toml(body))]);
    let d = p.check_static();
    // default expectation: points, tables, lists, steps
    let g6 = d.iter().find(|x| x.code == "G006").expect("G006");
    assert!(g6.severity == xivsim_pack::Severity::Warn);
    assert!(g6.message.contains("tables KEYED, SOME, START"), "{}", g6.message);
    assert!(g6.message.contains("lists WAIT") && g6.message.contains("steps first"), "{}", g6.message);
    assert!(!g6.message.contains("CENTER_SPOT"), "overridden: not a to-do, {}", g6.message);
    assert!(!g6.message.contains("params"), "{}", g6.message);
    let g7 = d.iter().find(|x| x.code == "G007").expect("G007");
    assert!(g7.message.contains("points: 0 inherited, overridden [CENTER_SPOT]"), "{}", g7.message);
    assert!(g7.message.contains("tables: 3 inherited"), "{}", g7.message);
    assert_eq!(g7.file, "fight:strats/b/strat.toml");
    // the base has no G006 / G007
    assert!(d.iter().all(|x| !x.message.starts_with("strat a ")));
    // `shared` silences a key, `expects` narrows the kinds
    let hdr = "[strat]\nkey = \"b\"\nlabel = \"fight-strat-a\"\nbase = \"a\"\nphases = [\"p1\"]\nexpects = [\"tables\", \"params\"]\nshared = [\"p1.tables.START\"]\n";
    let p = ok(&["a", "b"], &[("strats/b/strat.toml", hdr)]);
    let g6 = p.check_static().into_iter().find(|x| x.code == "G006").unwrap();
    assert!(g6.message.contains("tables KEYED, SOME;") || g6.message.contains("tables KEYED, SOME"), "{}", g6.message);
    assert!(!g6.message.contains("START") && !g6.message.contains("points") && g6.message.contains("params DELAY"), "{}", g6.message);
    // everything expected is defined: no G006 at all
    let hdr = "[strat]\nkey = \"b\"\nlabel = \"fight-strat-a\"\nbase = \"a\"\nphases = [\"p1\"]\nexpects = [\"timeline\"]\n";
    let p = ok(&["a", "b"], &[("strats/b/strat.toml", hdr), ("strats/b/phases/p1/timeline.toml", "[[entry]]\nt = 2.0\ncall = \"strat_move\"\nargs = [2]\n")]);
    assert!(!p.check_static().iter().any(|x| x.code == "G006"));
}

#[test]
fn base_errors_are_g008() {
    // base not declared in `strats`
    let d = errors(&["b"], &[("strats/b/strat.toml", HEAD)]);
    assert!(d.iter().any(|x| x.code == "G008" && x.message.contains("not in the pack's `strats`")), "{d:#?}");
    // cycle
    let a = std::fs::read_to_string(fixtures().join("fight/strats/a/strat.toml")).unwrap().replace("phases = [\"p1\"]", "phases = [\"p1\"]\nbase = \"b\"");
    let d = errors(&["a", "b"], &[("strats/a/strat.toml", &a), ("strats/b/strat.toml", HEAD)]);
    assert!(d.iter().any(|x| x.code == "G008" && x.message.contains("cycle")), "{d:#?}");
    // unknown kind in `expects`
    let hdr = "[strat]\nkey = \"b\"\nlabel = \"fight-strat-a\"\nbase = \"a\"\nexpects = [\"nope\"]\n";
    let d = errors(&["a", "b"], &[("strats/b/strat.toml", hdr)]);
    assert!(d.iter().any(|x| x.code == "G008" && x.message.contains("expects")), "{d:#?}");
    // an error in a base is reported once, not once per strat that inherits it
    let a = std::fs::read_to_string(fixtures().join("fight/strats/a/strat.toml")).unwrap().replace("t2 = \"CENTER_SPOT\"", "t2 = \"NOWHERE\"");
    let c = HEAD.replace("key = \"b\"", "key = \"c\"");
    let d = errors(&["a", "b", "c"], &[("strats/a/strat.toml", &a), ("strats/b/strat.toml", HEAD), ("strats/c/strat.toml", &c)]);
    // (the one wrong name gives two G001 messages, the unknown point and the incomplete table; three strats must not
    // make it six)
    assert_eq!(d.iter().filter(|x| x.code == "G001").count(), 2, "{d:#?}");
    assert_eq!(d.iter().filter(|x| x.code == "G005").count(), 1, "{d:#?}");
    assert!(d.iter().all(|x| x.file == "fight:strats/a/strat.toml"), "{d:#?}");
}

const GUIDE_A: &str = "\n[[p1.guide]]\nid = \"g1\"\nmechanic = \"m\"\ntitle = \"fight-guide-g1\"\ntext = \"fight-guide-g1-text\"\nshow = [\"START\", \"CENTER_SPOT\", \"WAIT\"]\nroles = { t1 = \"fight-guide-g1-t1\" }\n\n[[p1.guide]]\nid = \"g2\"\ntitle = \"fight-guide-g2\"\n";
const GUIDE_FTL: &str = "fight-guide-g1 = One\nfight-guide-g1-text = Stand here\nfight-guide-g1-t1 = Tank 1 stands there\nfight-guide-g2 = Two\nfight-guide-g1b = One bis\n";

fn with_guide_keys() -> String {
    let mut ftl = std::fs::read_to_string(fixtures().join("fight/locales/en.ftl")).unwrap();
    ftl.push_str(GUIDE_FTL);
    ftl
}

#[test]
fn guide_steps_are_optional_metadata_merged_by_id() {
    let a = std::fs::read_to_string(fixtures().join("fight/strats/a/strat.toml")).unwrap() + GUIDE_A;
    let b = b_toml("\n[[p1.guide]]\nid = \"g1\"\ntitle = \"fight-guide-g1b\"\n");
    let ftl = with_guide_keys();
    let p = ok(&["a", "b"], &[("strats/a/strat.toml", &a), ("strats/b/strat.toml", &b), ("locales/en.ftl", &ftl)]);
    let ga = &p.strats["a"].per_phase["p1"].guide;
    assert_eq!(ga.iter().map(|g| g.id.as_str()).collect::<Vec<_>>(), ["g1", "g2"]);
    assert_eq!(ga[0].mechanic.as_deref(), Some("m"));
    assert_eq!(ga[0].show, ["START", "CENTER_SPOT", "WAIT"]);
    assert_eq!(ga[0].roles["t1"], "fight-guide-g1-t1");
    let gb = &p.strats["b"].per_phase["p1"].guide;
    assert_eq!(gb.iter().map(|g| (g.id.as_str(), g.title.as_str())).collect::<Vec<_>>(), [("g1", "fight-guide-g1b"), ("g2", "fight-guide-g2")]);
    assert_eq!(origin(&p, "b", "p1.guide.g1"), Origin::Overrides("a".into()));
    assert_eq!(origin(&p, "b", "p1.guide.g2"), Origin::Inherited("a".into()));
    // the guide does not change the simulation: same logic hash up to the strat file text, same entries
    assert!(p.check_static().iter().all(|d| !d.is_error()), "{:#?}", p.check_static());
    assert_eq!(p.strats["a"].per_phase["p1"].tables, p.strats["b"].per_phase["p1"].tables);
}

#[test]
fn guide_errors_are_g009_and_missing_texts_l001() {
    let ftl = with_guide_keys();
    let base = std::fs::read_to_string(fixtures().join("fight/strats/a/strat.toml")).unwrap();
    // unknown drawn name
    let a = base.clone() + &GUIDE_A.replace("\"WAIT\"", "\"NOPE\"");
    let d = errors(&["a"], &[("strats/a/strat.toml", &a), ("locales/en.ftl", &ftl)]);
    assert!(d.iter().any(|x| x.code == "G009" && x.message.contains("NOPE")), "{d:#?}");
    // unknown mechanic
    let a = base.clone() + &GUIDE_A.replace("mechanic = \"m\"", "mechanic = \"zz\"");
    let d = errors(&["a"], &[("strats/a/strat.toml", &a), ("locales/en.ftl", &ftl)]);
    assert!(d.iter().any(|x| x.code == "G009" && x.message.contains("zz")), "{d:#?}");
    // unknown role
    let a = base.clone() + &GUIDE_A.replace("{ t1 =", "{ boss =");
    let d = errors(&["a"], &[("strats/a/strat.toml", &a), ("locales/en.ftl", &ftl)]);
    assert!(d.iter().any(|x| x.code == "G009" && x.message.contains("not a role")), "{d:#?}");
    // i18n keys that do not exist in en.ftl
    let a = base + GUIDE_A;
    let d = errors(&["a"], &[("strats/a/strat.toml", &a)]);
    assert!(d.iter().filter(|x| x.code == "L001").count() >= 3, "{d:#?}");
}
