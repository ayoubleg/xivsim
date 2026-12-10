//! Two-way compatibility between the sim and the packs (PACK_GUIDE section 0 point 12): an old pack is read by this sim,
//! a key or a value this sim does not know is a warning, a pack that asks for a newer sim gets one clear message.
//! No game file is read: the fixtures under tests/fixtures only.

use std::path::PathBuf;

use xivsim_pack::{gate, mount, Diagnostic, DirSource, MemorySource, Pack, PackSource, SIM_VERSION};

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

/// Mounts the fixture with `edit` applied to the text of its pack.toml and `files` added to the fight layer.
fn mount_with(edit: impl Fn(&str) -> String, files: &[(&str, &str)]) -> Result<Pack, Vec<Diagnostic>> {
    let common = dir_mem("common");
    let mut fight = dir_mem("fight");
    let original = String::from_utf8(fight.read(&xivsim_pack::PackPath::new("pack.toml").unwrap()).unwrap()).unwrap();
    fight.insert("pack.toml", edit(&original));
    // a file of `files` is added to the fixture's file of the same name (choices.toml keeps the choices the phases name)
    for (p, t) in files {
        let old = fight.read(&xivsim_pack::PackPath::new(p).unwrap()).map(|b| String::from_utf8(b).unwrap()).unwrap_or_default();
        fight.insert(p, format!("{old}\n{t}"));
    }
    mount(Some(&common as &dyn PackSource), &fight)
}

fn declare(extra: &'static str) -> impl Fn(&str) -> String {
    move |t| t.replace("engine = \"^0.1\"", &format!("engine = \"^0.1\"\n{extra}"))
}

fn code_of<'a>(d: &'a [Diagnostic], code: &str) -> Vec<&'a Diagnostic> {
    d.iter().filter(|x| x.code == code).collect()
}

const PLAYER_DEPENDENT: &str = "[[choice]]\nkey = \"mine\"\nlabel = \"fight-choice-north\"\noptions = [\"compass-n\", \"compass-e\"]\nplayer_dependent = true\n";

/// An old pack (no threshold) keeps its `player_dependent` choice: a warning, the choice exists and rolls like any other.
#[test]
fn old_pack_with_player_dependent_choice_is_read() {
    let p = mount_with(|t| t.to_string(), &[("choices.toml", PLAYER_DEPENDENT)]).unwrap_or_else(|d| panic!("{d:#?}"));
    assert!(p.choices.iter().any(|c| c.key == "mine"), "the choice is built");
    let w = code_of(&p.mount_warnings, "C003");
    assert_eq!(w.len(), 1, "{:#?}", p.mount_warnings);
    assert!(!w[0].is_error());
}

/// The same pack declaring the current format gets the strict rule.
#[test]
fn current_format_pack_refuses_player_dependent() {
    let d = mount_with(declare("engine_best = \"0.1.4\""), &[("choices.toml", PLAYER_DEPENDENT)]).unwrap_err();
    assert!(code_of(&d, "C003").iter().all(|x| x.is_error()) && !code_of(&d, "C003").is_empty(), "{d:#?}");
}

/// Check rules that appeared after 0.1.3 are warnings for an old pack and errors for a pack that declares them.
#[test]
fn new_rules_are_warnings_for_an_old_pack() {
    let old = mount_with(|t| t.to_string(), &[]).unwrap();
    let mut d = vec![Diagnostic::error("S012", "fight:x.rhai", "focus_role() in a mechanics script")];
    old.relax(&mut d);
    assert!(!d[0].is_error(), "{d:?}");
    let new = mount_with(declare("engine_best = \"0.1.4\""), &[]).unwrap();
    let mut d = vec![Diagnostic::error("S012", "fight:x.rhai", "focus_role() in a mechanics script")];
    new.relax(&mut d);
    assert!(d[0].is_error());
    // a rule that is not in the table stays an error for everyone
    let mut d = vec![Diagnostic::error("S001", "fight:x.rhai", "syntax")];
    old.relax(&mut d);
    assert!(d[0].is_error());
}

/// A key, a table and a list entry this sim does not know are warnings; the rest of the pack is read.
#[test]
fn unknown_key_table_and_variant_are_tolerated() {
    let p = mount_with(
        |t| {
            let t = t.replace("format = 1", "format = 1\nfuture_top_key = 1").replace("engine = \"^0.1\"", "engine = \"^0.1\"\nfuture_pack_key = \"x\"");
            format!("{t}\n[future_table]\nx = 1\n")
        },
        &[("choices.toml", "future_choice_key = true\n")],
    )
    .unwrap_or_else(|d| panic!("{d:#?}"));
    assert!(p.choices.iter().any(|c| c.key == "north"), "the choices are read");
    let w = code_of(&p.mount_warnings, "P014");
    assert!(w.len() >= 3, "{:#?}", p.mount_warnings);
    assert!(w.iter().all(|x| !x.is_error() && x.line > 0));
}

/// The assembled players (docs/tech/chara-import.md 21.8) are a file `players/<folder>.json` beside the export folder, chosen by
/// `XIVSIM_PLAYERS`: the pack mounts as before and the role keeps its export folder (an older program ignores the file). No role key
/// was added to `party.toml`, because the role table refuses a key it does not know (P011): such a key would break the older program.
#[test]
fn a_look_file_beside_the_export_leaves_the_party_unchanged() {
    let p = mount_with(|t| t.to_string(), &[("players/mt.json", "{}")]).unwrap_or_else(|d| panic!("{d:#?}"));
    assert_eq!(p.party_roles["t1"].player.as_deref(), Some("mt"));
    let refused = mount_with(|t| t.to_string(), &[("party.toml", "[role.t1]\nlook = \"players/mt.json\"\n")]);
    assert!(refused.is_err_and(|d| d.iter().any(|x| x.code == "P011" && x.is_error())), "the role table does not take a new key");
}

/// lobby.toml with a key and a table this sim does not know: read, with a P014 warning each; a wrong type stays an error.
#[test]
fn lobby_toml_tolerates_unknown_keys() {
    let ok = "[scene]\nphase = \"p3\"\nat = 1.0\nfuture_key = 1\n[camera]\npos = [0, 0, 0]\nlook_at = [1, 0, 0]\nfov_deg = 40\n[future_table]\nx = 1\n";
    let mut d = Vec::new();
    let f = xivsim_pack::lobby::parse("lobby.toml", ok, &mut d).expect("the scene is read");
    assert_eq!(f.scene.phase, "p3");
    let w = code_of(&d, "P014");
    assert_eq!(w.len(), 2, "{d:#?}");
    assert!(w.iter().all(|x| !x.is_error() && x.line > 0 && x.file == "lobby.toml"));
    let bad = ok.replace("at = 1.0", "at = \"x\"");
    let mut d = Vec::new();
    assert!(xivsim_pack::lobby::parse("lobby.toml", &bad, &mut d).is_none());
    assert!(d.iter().any(|x| x.code == "P011" && x.is_error()), "{d:#?}");
}

/// engine_min above the sim: refused with the version in the message, never a list of validation errors.
#[test]
fn pack_asking_for_a_newer_sim_gets_one_message() {
    let d = mount_with(declare("engine_min = \"9.0.0\"\nengine_best = \"9.0.0\"\nfuture_key = 1"), &[("choices.toml", "not toml {{")]).unwrap_err();
    assert_eq!(d.len(), 1, "{d:#?}");
    assert_eq!(d[0].code, "P020");
    assert_eq!(gate::needs_newer_sim(&d[0].to_string()), Some("9.0.0"));
}

/// engine_best above the sim (minimum below): the pack loads, one warning says it plays in a degraded way.
#[test]
fn pack_made_for_a_newer_sim_loads_with_a_warning() {
    let p = mount_with(declare("engine_min = \"0.1.3\"\nengine_best = \"9.0.0\""), &[]).unwrap_or_else(|d| panic!("{d:#?}"));
    let w = code_of(&p.mount_warnings, "P022");
    assert_eq!(w.len(), 1);
    assert_eq!(gate::degraded_for(&w[0].to_string()), Some("9.0.0"));
}

/// Thresholds at or below the sim: nothing to say.
#[test]
fn pack_at_the_current_version_says_nothing() {
    let extra: &'static str = Box::leak(format!("engine_min = \"0.1.3\"\nengine_best = \"{SIM_VERSION}\"").into_boxed_str());
    let p = mount_with(declare(extra), &[]).unwrap();
    assert!(code_of(&p.mount_warnings, "P022").is_empty() && code_of(&p.mount_warnings, "P020").is_empty());
}

/// A pack format newer than the sim reads is "needs a newer sim" (no version named).
#[test]
fn newer_format_is_refused_as_a_newer_sim() {
    let d = mount_with(|t| t.replace("format = 1", "format = 99"), &[]).unwrap_err();
    assert_eq!(d[0].code, "P020");
    assert_eq!(gate::needs_newer_sim(&d[0].to_string()), Some(""));
}
