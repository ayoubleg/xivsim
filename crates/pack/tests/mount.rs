//! pack tests: layering of `tests/fixtures/fight` over `tests/fixtures/common`, schema validation errors with
//! positions, static checks, logic hash, locales.

use std::collections::BTreeSet;
use std::path::PathBuf;

use xivsim_pack::i18n::Localizer;
use xivsim_pack::{mount, mount_dir, Diagnostic, DirSource, MemorySource, Pack, PackSource, TableValue};
use xivsim_sim_core::{ChoiceSetting, EntrySource, GameRef, GameSheet, StartReach, Text, Value, Vec2};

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

fn mount_mem(common: &MemorySource, fight: &MemorySource) -> Result<Pack, Vec<Diagnostic>> {
    mount(Some(common as &dyn PackSource), fight)
}

fn ok_pack() -> Pack {
    mount_dir(fixtures().join("fight")).unwrap_or_else(|d| panic!("{d:#?}"))
}

/// Mount errors of a modified fixture (fight files replaced or added).
fn errors_with(changes: &[(&str, &str)]) -> Vec<Diagnostic> {
    let c = dir_mem("common");
    let mut f = dir_mem("fight");
    for (p, t) in changes {
        f.insert(p, t);
    }
    match mount_mem(&c, &f) {
        Ok(p) => p.check_static().into_iter().filter(Diagnostic::is_error).collect(),
        Err(d) => d,
    }
}

/// Warnings of a modified fixture (the pack must mount).
fn warnings_with(changes: &[(&str, &str)]) -> Vec<Diagnostic> {
    let c = dir_mem("common");
    let mut f = dir_mem("fight");
    for (p, t) in changes {
        f.insert(p, t);
    }
    // a later error of the fixture (the replaced file may drop what others name) leaves the warnings in the list too
    match mount_mem(&c, &f) {
        Ok(p) => p.mount_warnings,
        Err(d) => d,
    }
}

fn find<'a>(d: &'a [Diagnostic], code: &str) -> &'a Diagnostic {
    d.iter().find(|x| x.code == code).unwrap_or_else(|| panic!("{code} expected in {d:#?}"))
}

#[test]
fn shared_mechanics_are_explicit_and_never_resolve_outside_their_directory() {
    let source = include_str!("fixtures/fight/pack.toml");
    let manifest = |names: &str| source.replace("[[phase]]", &format!("[[phase]]\nshared_mechanics = [{names}]"));
    let common = dir_mem("common");
    let mut fight = dir_mem("fight");
    fight.insert("mechanics/one.rhai", "fn shared_one() {}");
    fight.insert("mechanics/unused.rhai", "fn unused() {}");
    fight.insert("pack.toml", manifest(r#""one""#));
    let pack = mount_mem(&common, &fight).unwrap();
    let scripts: Vec<_> = pack.phase("p1").unwrap().scripts.iter().map(|p| p.as_str()).collect();
    assert_eq!(scripts, ["phases/p1/boss.rhai", "mechanics/one.rhai", "phases/p1/mechanics/a.rhai", "phases/p1/mechanics/b.rhai"]);
    fight.insert("mechanics/one.rhai", "fn shared_one() { let x = 1; }");
    assert_ne!(pack.logic_hash, mount_mem(&common, &fight).unwrap().logic_hash);
    for bad in [r#""missing""#, r#""../phases/p1/boss""#, r#""one", "one""#] {
        fight.insert("pack.toml", manifest(bad));
        let errors = mount_mem(&common, &fight).err().unwrap();
        assert!(find(&errors, "P011").message.contains("shared mechanic"));
    }
}

#[test]
fn movement_uses_the_party_layer_and_rejects_invalid_speeds() {
    let common = dir_mem("common");
    let mut fight = dir_mem("fight");
    fight.insert("party.toml", "[movement]\nrun_speed = 6.0\nsprint_multiplier = 1.3\n");
    let pack = mount_mem(&common, &fight).unwrap();
    assert_eq!(pack.party.movement.run_speed, 6.0);
    assert_eq!(pack.party.movement.sprint_multiplier, 1.3);
    for spec in ["run_speed = 0.0", "run_speed = nan", "sprint_multiplier = 0.9", "sprint_multiplier = inf"] {
        let errors = errors_with(&[("party.toml", &format!("[movement]\n{spec}"))]);
        assert!(find(&errors, "P011").message.contains("[movement]"));
    }
}

#[test]
fn arena_dimensions_must_match_the_shape() {
    let manifest = include_str!("fixtures/fight/pack.toml");
    let change = |spec: &str| manifest.replace(r#"shape = "circle", radius = 20.0"#, spec);
    let common = dir_mem("common");
    let mut fight = dir_mem("fight");
    fight.insert("pack.toml", change(r#"shape = "square", half_width = 21.0"#).as_str());
    let defs = mount_mem(&common, &fight).unwrap().run_defs("a").unwrap();
    assert!(defs.phases[0].arena.contains(Vec2::new(121.0, 121.0)));
    assert!(!defs.phases[0].arena.contains(Vec2::new(121.1, 100.0)));
    for spec in [
        r#"shape = "circle", radius = -1.0"#,
        r#"shape = "square", radius = 22.0"#,
        r#"shape = "square", half_width = nan"#,
        r#"shape = "circle", radius = 21.0, half_width = 22.0"#,
    ] {
        let d = errors_with(&[("pack.toml", &change(spec))]);
        assert!(d.iter().any(|e| e.code == "P011"), "{d:?}");
    }
}

#[test]
fn enemy_list_distinguishes_automatic_forced_and_friendly() {
    let c = dir_mem("common");
    let mut f = dir_mem("fight");
    let ids = include_str!("fixtures/fight/ids.toml");
    for (setting, forced, excluded) in [("", false, false), ("enemy_list=true", true, false), ("enemy_list=false", false, true)] {
        f.insert("ids.toml", format!("{ids}\n{setting}\n"));
        let p = mount_mem(&c, &f).unwrap();
        assert_eq!(p.ids.npcs["boss"].enemy_list, forced);
        assert_eq!(p.ids.off_enemy_list.contains("boss"), excluded);
        assert!(p.ids.npcs["boss"].targetable);
    }
}

#[test]
fn layering_overrides_and_merges() {
    let p = ok_pack();
    assert_eq!(p.base_id.as_deref(), Some("common"));
    // ids.toml merged key by key: SHARED overridden, both layers' keys present
    assert_eq!(p.ids.consts["SHARED"], 20);
    assert_eq!(p.ids.consts["A_COMMON"], 1);
    assert_eq!(p.ids.consts["A_FIGHT"], 2);
    assert_eq!(p.ids.consts["T_ONE"], 3);
    assert!(p.ids.npcs.contains_key("helper") && p.ids.npcs.contains_key("boss"));
    assert_eq!(p.ids.npcs["boss"].height, 6.0, "default height (SEQ:354)");
    assert!(p.ids.npcs["boss"].visible);
    assert_eq!(p.ids.statuses["nisi"].ids, vec![2222, 2223]);
    assert_eq!(p.file("ids.toml").unwrap().layer, "common+fight");
    // party: subset override
    assert_eq!(p.party_roles["t1"].job.as_deref(), Some("PLD"));
    assert_eq!(p.party_roles["t1"].player.as_deref(), Some("mt"), "key not overridden stays");
    assert_eq!(p.party_roles["t2"].job.as_deref(), Some("GNB"));
    assert_eq!(p.party.height, 0.5);
    // theme: tables merged
    assert!(p.theme.telegraph.contains_key("aoe") && p.theme.telegraph.contains_key("fight_cone"));
    assert_eq!(p.theme.npc["boss"], [0.3, 0.55, 1.0, 1.0]);
    // folder lists: union, fight wins path by path
    assert_eq!(p.file("tests/base_only.toml").unwrap().layer, "common");
    assert_eq!(p.file("tests/fight.toml").unwrap().layer, "fight");
    assert_eq!(p.file("pack.toml").unwrap().layer, "fight");
    let sources: Vec<_> = p.sources().map(|(p, l)| (p.as_str().to_string(), l.to_string())).collect();
    assert!(sources.contains(&("locales/game.en.toml".to_string(), "common+fight".to_string())));
}

#[test]
fn locales_merge_and_fallback() {
    let p = ok_pack();
    let l = Localizer::new(&p, None).unwrap();
    assert_eq!(l.render("en", &Text::key("shared-msg")), "From fight");
    assert_eq!(l.render("fr", &Text::key("role-t1")), "Tank 1 (fr)");
    assert_eq!(l.render("fr", &Text::key("fight-boss")), "Boss");
    assert_eq!(l.render("de", &Text::key("nope")), "nope");
    assert_eq!(l.game_name("en", GameRef { sheet: GameSheet::Action, id: 1 }), "Common Action");
    assert_eq!(l.game_name("en", GameRef { sheet: GameSheet::Action, id: 2 }), "Fight Action");
    assert_eq!(l.languages(), vec!["en".to_string(), "fr".to_string()]);
    assert!(l.missing_keys("fr").contains(&"fight-boss".to_string()));
}

#[test]
fn phases_timelines_choices_strats() {
    let p = ok_pack();
    let ph = p.phase("p1").unwrap();
    assert_eq!(ph.pull_offset, 3.5);
    assert_eq!(ph.starts[1].reach, StartReach::Script);
    assert_eq!(ph.starts[0].reach, StartReach::Replay);
    assert_eq!(ph.params["SPOT"], Value::Vec2(Vec2::new(100.0, 90.0)));
    // scripts: boss.rhai then mechanics/*.rhai alphabetical
    let s: Vec<&str> = ph.scripts.iter().map(|x| x.as_str()).collect();
    assert_eq!(s, ["phases/p1/boss.rhai", "phases/p1/mechanics/a.rhai", "phases/p1/mechanics/b.rhai"]);
    // p:: / ids:: substitution
    let late = ph.entries.iter().find(|e| e.call == "late").unwrap();
    assert_eq!(late.t, 9.5);
    assert_eq!(late.args, vec![Value::Float(5.0), Value::Int(20), Value::Vec2(Vec2::new(100.0, 90.0))]);
    // run defs: phase + strat entries sorted by (fire_tick, source, decl)
    let d = p.run_defs("a").unwrap();
    let e: Vec<(&str, EntrySource)> = d.phases[0].entries.iter().map(|e| (e.call.as_str(), e.source)).collect();
    assert_eq!(e, [("strat_move", EntrySource::Strat), ("first", EntrySource::Phase), ("second", EntrySource::Phase),
        ("strat_move", EntrySource::Strat), ("late", EntrySource::Phase)]);
    assert_eq!(d.logic_hash, p.logic_hash);
    // choices
    assert_eq!(d.choices[1].options.len(), 8);
    assert_eq!(d.choices[1].default, ChoiceSetting::Fixed(3));
    assert_eq!(d.choices[2].options.len(), 6);
    assert_eq!(p.choice_info["spheres"].items[1], vec!["WN", "EN", "WF"]);
    // strat data
    let sp = &p.strats["a"].per_phase["p1"];
    assert_eq!(sp.tables["START"].values["t2"], TableValue::Point(Vec2::new(0.0, -1.0)));
    assert_eq!(sp.tables["SOME"].keys, vec!["t1", "h1"]);
    assert_eq!(sp.tables["KEYED"].keys, vec!["1", "2"]);
    assert!(matches!(sp.tables["KEYED"].values["2"], TableValue::List(ref l) if l.len() == 2));
    assert_eq!(sp.steps[0].delay, 0.3);
    assert_eq!(sp.values, vec!["holder"]);
    assert!(p.strats["a"].bots.contains_key("p1"));
    assert!(p.run_defs("zz").is_err());
}

#[test]
fn generated_options_are_labelled_with_their_item_label() {
    let p = ok_pack();
    let loc = Localizer::new(&p, None).unwrap_or_else(|d| panic!("{d:#?}"));
    // permutations of ["WN", "WF", "EN"] in _perms order, item_label { join = ", ", item = "raw" } (P3:289-290 style)
    assert_eq!(loc.option_label(&p, "en", "spheres", 1).as_deref(), Some("WN, EN, WF"));
    assert_eq!(loc.generated_label("en", "spheres", 5).as_deref(), Some("EN, WF, WN"));
    assert_eq!(loc.option_label(&p, "en", "spheres", 6), None);
    // a declared option is still its message
    assert_eq!(loc.generated_label("en", "north", 0), None);
    assert_eq!(loc.option_label(&p, "en", "north", 0), Some(loc.render("en", &Text::key("compass-n"))));
    // the journal (rng_draw options) goes through the same labels
    use xivsim_sim_core::journal::TextRenderer;
    assert_eq!(loc.choice_option("en", "spheres", 1, "WN+EN+WF"), "WN, EN, WF");
}

#[test]
fn static_checks_pass_on_the_fixture() {
    let p = ok_pack();
    let d = p.check_static();
    let errors: Vec<_> = d.iter().filter(|x| x.is_error()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    // A002: no game/ files
    assert!(d.iter().any(|x| x.code == "A002"));
}

#[test]
fn logic_hash_ignores_locales_but_not_logic() {
    let c = dir_mem("common");
    let f = dir_mem("fight");
    let h0 = mount_mem(&c, &f).unwrap().logic_hash;
    let mut f2 = f.clone();
    f2.insert("locales/en.ftl", "fight-name = Changed\n");
    assert_eq!(mount_mem(&c, &f2).unwrap().logic_hash, h0);
    let mut f3 = f.clone();
    f3.insert("phases/p1/boss.rhai", "fn setup() { }\n");
    assert_ne!(mount_mem(&c, &f3).unwrap().logic_hash, h0);
    let mut c2 = c.clone();
    c2.insert("ids.toml", "[action]\nA_COMMON = 5\nSHARED = 10\n");
    assert_ne!(mount_mem(&c2, &f).unwrap().logic_hash, h0);
}

#[test]
fn game_paths_resolve_by_layer() {
    let mut c = dir_mem("common");
    c.insert("game/vfx/common/a.avfx", [0u8]);
    let mut f = dir_mem("fight");
    f.insert("game/vfx/common/a.avfx", [1u8]);
    f.insert("game/vfx/fight/b.avfx", [1u8]);
    f.insert("game/index.toml", "[[effect]]\nid = \"x\"\navfx = \"vfx/fight/b.avfx\"\n[[effect]]\nid = \"y\"\navfx = \"vfx/missing.avfx\"\n");
    let p = mount_mem(&c, &f).unwrap();
    assert_eq!(p.resolve_game_path("vfx/common/a.avfx").unwrap().0, "fight");
    assert!(p.resolve_game_path("vfx/nope.avfx").is_none());
    assert!(!p.files.keys().any(|k| k.as_str().ends_with(".avfx")), "game files are never loaded");
    let d = p.check_static();
    let a = find(&d, "A001");
    assert!(a.message.contains("vfx/missing.avfx"));
    assert_eq!(a.line, 6);
}

#[test]
fn game_check_uses_installation_only_for_missing_supported_paths() {
    let mut c = dir_mem("common");
    let mut f = dir_mem("fight");
    f.insert("game/index.toml", r#"paths = ["vfx/from_pack.avfx", "vfx/from_game.avfx", "vfx/missing.avfx", "players/unserved.avfx"]"#);
    let p = mount_mem(&c, &f).unwrap();
    assert!(p.check_static().iter().any(|d| d.code == "A002"));
    let diags = xivsim_pack::check::check_static_with_game(&p, Some(&mut |_| false));
    assert_eq!(diags.iter().filter(|d| d.code == "A001").count(), 4);

    c.insert("game/vfx/from_pack.avfx", [0u8]);
    let p = mount_mem(&c, &f).unwrap();
    let mut probed = BTreeSet::new();
    let mut has_file = |path: &str| {
        probed.insert(path.to_owned());
        path == "vfx/from_game.avfx"
    };
    let diags = xivsim_pack::check::check_static_with_game(&p, Some(&mut has_file));
    assert_eq!(probed, BTreeSet::from(["vfx/from_game.avfx".into(), "vfx/missing.avfx".into()]));
    let missing: Vec<_> = diags.iter().filter(|d| d.code == "A001").collect();
    assert_eq!(missing.len(), 2);
    assert!(missing.iter().any(|d| d.message.contains("vfx/missing.avfx")));
    assert!(missing.iter().any(|d| d.message.contains("players/unserved.avfx")));
}

// ---------------------------------------------------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn p001_p002_p003_p010_p011() {
    let c = dir_mem("common");
    let mut f = dir_mem("fight");
    f.files.retain(|k, _| k.as_str() != "pack.toml");
    assert_eq!(mount_mem(&c, &f).unwrap_err()[0].code, "P001");

    let d = errors_with(&[("pack.toml", "format = 2\n[pack]\nid = \"fight\"\nversion = \"1.0.0\"\nengine = \"^0.1\"\n")]);
    // a format newer than the sim reads is "this pack needs a newer sim" (P020)
    assert_eq!(find(&d, "P020").line, 1);

    let d = errors_with(&[("pack.toml", "format = 1\n[pack]\nid = \"other\"\nversion = \"1.0.0\"\nengine = \"^0.1\"\nbase = \"common\"\n")]);
    assert_eq!(find(&d, "P002").line, 3);

    let manifest = std::fs::read_to_string(fixtures().join("fight/pack.toml")).unwrap();
    let d = errors_with(&[("pack.toml", &manifest.replace("engine = \"^0.1\"", "engine = \"^2\""))]);
    assert_eq!(find(&d, "P003").line, 8);

    let d = errors_with(&[("phases/p1/Boss.rhai", "fn x() {}\n")]);
    find(&d, "P010");
    // also across layers
    let mut c2 = dir_mem("common");
    c2.insert("Theme.toml", "");
    assert_eq!(mount_mem(&c2, &dir_mem("fight")).unwrap_err()[0].code, "P010");

    // unknown key: a warning (P014, two-way compatibility), with its line and column
    let d = warnings_with(&[("ids.toml", "[action]\nA = 1\n\n[npc.boss]\noid = 1\nhitbox = 1.0\nname = \"fight-boss\"\nhitbx = 2.0\n")]);
    let e = find(&d, "P014");
    assert_eq!((e.file.as_str(), e.line, e.col, e.is_error()), ("fight:ids.toml", 8, 1, false), "{e:?}");
    // invalid TOML
    let d = errors_with(&[("choices.toml", "[[choice]\nkey = 1\n")]);
    assert_eq!(find(&d, "P011").line, 1);
}

#[test]
fn ids_errors() {
    let d = errors_with(&[("ids.toml", "[action]\nX = 1\n[misc]\nX = 2\n[npc.a]\nname = \"fight-boss\"\nhitbox = 1.0\n[npc.b]\noid = 2\nhitbox = 1.0\n")]);
    find(&d, "I001");
    assert_eq!(d.iter().filter(|x| x.code == "I002").count(), 2, "{d:#?}");
}

#[test]
fn choice_errors() {
    let d = errors_with(&[("choices.toml", "[[choice]]\nkey = \"_x\"\nlabel = \"fight-name\"\noptions = [\"compass-n\", \"compass-e\"]\n")]);
    find(&d, "C001");
    let d = errors_with(&[("choices.toml", "[[choice]]\nkey = \"x\"\nlabel = \"fight-name\"\noptions = [\"compass-n\", \"compass-e\"]\ndefault = 2\n")]);
    assert_eq!(find(&d, "C001").line, 2);
    let d = errors_with(&[("choices.toml", "[[choice]]\nkey = \"x\"\nlabel = \"fight-name\"\noptions = { combinations = { of = \"roles\", k = 9 } }\n")]);
    find(&d, "C002");
    let d = errors_with(&[("choices.toml", "[[choice]]\nkey = \"x\"\nlabel = \"fight-name\"\noptions = [\"compass-n\", \"compass-e\"]\n[[choice]]\nkey = \"x\"\nlabel = \"fight-name\"\noptions = [\"compass-n\", \"compass-e\"]\n")]);
    find(&d, "C001");
}

const TL_HEAD: &str = "[[start]]\nkey = \"pull\"\nlabel = \"fight-start-pull\"\nt = 0.0\n";

/// phases/<p>/hud_timeline.toml: loaded and sorted by snapshot, kept out of the logic hash, errors with file:line.
#[test]
fn hud_timeline_loads_sorted_and_reports_errors() {
    let c = dir_mem("common");
    let f = dir_mem("fight");
    let h0 = mount_mem(&c, &f).unwrap().logic_hash;
    assert!(mount_mem(&c, &f).unwrap().phase("p1").unwrap().hud_timeline.is_empty(), "no file: no rows");
    let mut f2 = f.clone();
    let good = "row = [\n  { t = 20.5, aid = 7, alt = [8], source = 0x2C47, cast_s = 4.0 },\n  { t = 3.0, aid = 9, name = \"Fallback\" },\n]\n";
    f2.insert("phases/p1/hud_timeline.toml", good);
    let p = mount_mem(&c, &f2).unwrap();
    let rows = &p.phase("p1").unwrap().hud_timeline;
    assert_eq!(rows.iter().map(|r| r.aid).collect::<Vec<_>>(), vec![9, 7], "sorted by snapshot");
    assert_eq!((rows[1].alt.clone(), rows[1].source, rows[1].cast_s), (vec![8], 0x2C47, 4.0));
    assert_eq!((rows[0].cast_s, rows[0].name.as_deref()), (0.0, Some("Fallback")));
    assert_eq!(p.logic_hash, h0, "display data is not logic");
    // an unknown key, a cast longer than the time it ends at, a bad type: errors carry the file and the line
    let d = warnings_with(&[("phases/p1/hud_timeline.toml", "row = [\n  { t = 1.0, aid = 7, bogus = 1 },\n]\n")]);
    assert_eq!(find(&d, "P014").line, 2);
    let d = errors_with(&[("phases/p1/hud_timeline.toml", "row = [\n  { t = 1.0, aid = 7 },\n  { t = 2.0, aid = 8, cast_s = 5.0 },\n]\n")]);
    let e = find(&d, "H001");
    assert_eq!(e.line, 3);
    assert!(e.file.ends_with("phases/p1/hud_timeline.toml"));
}

#[test]
fn timeline_errors() {
    let d = errors_with(&[("phases/p1/timeline.toml", "[[start]]\nkey = \"pull\"\nlabel = \"fight-start-pull\"\nt = 1.0\n")]);
    find(&d, "T001");
    let d = errors_with(&[("phases/p1/timeline.toml", &format!("{TL_HEAD}[[start]]\nkey = \"b\"\nlabel = \"fight-start-pull\"\nt = 1.01\n"))]);
    assert_eq!(find(&d, "T020").line, 6);
    let d = errors_with(&[("phases/p1/timeline.toml", &format!("{TL_HEAD}[[mechanic]]\nkey = \"m\"\nlabel = \"fight-mech-m\"\nstart = \"nope\"\n"))]);
    find(&d, "T001");
    let d = errors_with(&[("phases/p1/timeline.toml", &format!("{TL_HEAD}[[entry]]\nt = \"p::NOPE\"\ncall = \"first\"\n"))]);
    assert_eq!(find(&d, "T013").line, 6);
    let d = errors_with(&[("phases/p1/timeline.toml", &format!("{TL_HEAD}[[entry]]\nt = \"p::NAME\"\ncall = \"first\"\n"))]);
    assert!(find(&d, "T013").message.contains("not a number"));
    let d = errors_with(&[("phases/p1/timeline.toml", &format!("{TL_HEAD}[[entry]]\nt = 1.0\ncall = \"late\"\nargs = [\"ids::NOPE\", 1, 2]\n"))]);
    assert_eq!(find(&d, "T012").line, 8);
    let d = errors_with(&[("phases/p1/timeline.toml", &format!("{TL_HEAD}[[entry]]\nat = \"none\"\ncall = \"first\"\n"))]);
    find(&d, "T014");
    let d = errors_with(&[("phases/p1/timeline.toml", &format!("{TL_HEAD}[[entry]]\nt = 1.0\ncall = \"first\"\nargs = [\"$q\"]\n"))]);
    find(&d, "T014");
}

#[test]
fn strat_errors() {
    let base = std::fs::read_to_string(fixtures().join("fight/strats/a/strat.toml")).unwrap();
    // G001: a role table without its 8 roles
    let bad = base.replace("r2 = [3.0, -3.0]\n", "");
    find(&errors_with(&[("strats/a/strat.toml", &bad)]), "G001");
    // G001: unknown point name
    let bad = base.replace("t2 = \"CENTER_SPOT\"", "t2 = \"NOWHERE\"");
    find(&errors_with(&[("strats/a/strat.toml", &bad)]), "G001");
    // G004: role -> role map with a non-role value
    let bad = base.replace("r2 = \"h2\" }", "r2 = \"boss\" }");
    find(&errors_with(&[("strats/a/strat.toml", &bad)]), "G004");
    // G005: step on a call no entry makes
    let bad = base.replace("on = \"first\"", "on = \"never\"");
    let d = errors_with(&[("strats/a/strat.toml", &bad)]);
    assert!(find(&d, "G005").line > 0);
    // unknown key inside a phase table (flattened: position found by name)
    let bad = base.replace("frame = \"rel\"\nvalues", "frame = \"rel\"\nvalus = 1\nvalues");
    let e = errors_with(&[("strats/a/strat.toml", &bad)]);
    assert_eq!(find(&e, "P011").line, 9, "{e:#?}");
    // G002 warning: a phase without bots/<p>.rhai
    let c = dir_mem("common");
    let mut f = dir_mem("fight");
    f.files.retain(|k, _| k.as_str() != "strats/a/bots/p1.rhai");
    let p = mount_mem(&c, &f).unwrap();
    assert!(p.check_static().iter().any(|x| x.code == "G002"));
}

#[test]
fn locale_and_theme_errors() {
    // L001: a label key absent from en.ftl
    let d = errors_with(&[("locales/en.ftl", "fight-name = Fight\n")]);
    assert!(d.iter().any(|x| x.code == "L001" && x.message.contains("fight-p1")), "{d:#?}");
    // L002: key without the pack prefix; invalid Fluent
    let en = std::fs::read_to_string(fixtures().join("fight/locales/en.ftl")).unwrap();
    let d = errors_with(&[("locales/en.ftl", &format!("{en}stray = x\n"))]);
    assert_eq!(find(&d, "L002").line, 12);
    let d = errors_with(&[("locales/en.ftl", &format!("{en}fight-bad = {{ $\n"))]);
    find(&d, "L002");
    // H001: colour out of range (mount error, with its line)
    let d = errors_with(&[("theme.toml", "[npc]\nboss = [1.0, 2.0, 0.0, 1.0]\n")]);
    assert_eq!(find(&d, "H001").line, 2);
    // H001: an NPC colour key missing from the theme (static check)
    let d = errors_with(&[("theme.toml", "[npc]\nother = [1.0, 1.0, 0.0, 1.0]\n")]);
    assert!(find(&d, "H001").message.contains("color \"boss\""));
}

#[test]
fn dir_fingerprint_changes_with_logic_files_only() {
    let base = std::env::temp_dir().join(format!("xivsim-pack-fp-{}", std::process::id()));
    let dir = base.join("fp");
    std::fs::create_dir_all(dir.join("game/vfx")).unwrap();
    std::fs::write(dir.join("pack.toml"), "a").unwrap();
    let src = DirSource::new(&dir);
    let f0 = src.fingerprint().unwrap();
    std::fs::write(dir.join("game/vfx/x.avfx"), "game file").unwrap();
    assert_eq!(src.fingerprint().unwrap(), f0, "game files are not logic files");
    std::fs::write(dir.join("ids.toml"), "[action]\n").unwrap();
    assert_ne!(src.fingerprint().unwrap(), f0);
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn common_pack_of_the_repo_mounts() {
    // packs/common alone (tracked files) is a valid base: pack.toml, party.toml, locales
    let common = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs/common");
    let p = mount_dir(&common).unwrap_or_else(|d| panic!("{d:#?}"));
    assert_eq!(p.party_roles.len(), 8);
    let d = p.check_static();
    let errors: Vec<_> = d.iter().filter(|x| x.is_error()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let l = Localizer::new(&p, None).unwrap();
    let t = Text::with("fail-hit-by-n", vec![
        ("who", xivsim_sim_core::TextArg::Role(xivsim_sim_core::Slot::M1)),
        ("count", xivsim_sim_core::TextArg::Int(2)),
        ("spell", xivsim_sim_core::TextArg::Text(Box::new(Text::key("compass-n")))),
    ]);
    assert_eq!(l.render("en", &t), "Melee 1 hit by 2 N");
}
