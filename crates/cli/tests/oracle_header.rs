//! Translation of an oracle header into a run (05 §4.1), on the fixture pack. The header shapes are those of the real
//! schema 1 and schema 2 journals of oracle/p1 (field names read from them).

use std::path::PathBuf;

use serde_json::json;
use xivsim_cli::oracle::spec_from_header;
use xivsim_cli::run::{PackLoc, Select};

fn pack() -> xivsim_pack::Pack {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    PackLoc::new(root.join("tests/fixtures/tea"), Some(root.join("../../packs/common"))).load().unwrap()
}

fn header() -> serde_json::Value {
    json!({
        "type": "header", "schema": 2, "game_phase": 1, "mode": "mechanic",
        "mechanic": {"index": 1, "name": "Protean 1", "end": 76.0},
        "start": {"index": 1, "name": "Protean 1", "t": 63.0}, "seed": 1, "strat": "LPDU",
        "choices": [{"key": "p1_tornado1", "label": "x", "value": 5, "option": "SW", "forced": true}],
        "rolled": {"P1.p1_tornado1": 5, "P1.p1_tornado2": 1, "P1.p1_throttle_a": 4},
        "draws": [
            {"i": 0, "t": 0.0, "kind": "config_read", "key": "cam_mode", "n": null, "result": null, "source": null},
            {"i": 1, "t": 0.0, "kind": "choice", "key": "p1_tornado1", "n": 8, "result": 5, "source": "forced"},
            {"i": 2, "t": 0.0, "kind": "choice", "key": "p1_tornado2", "n": 8, "result": 1, "source": "rng"},
            {"i": 3, "t": 0.0, "kind": "config_read", "key": "p1_hand1", "n": null, "result": 0, "source": "default"},
            {"i": 4, "t": 1.0, "kind": "roll", "key": "p1_throttle_b2", "n": 7, "result": 3, "source": "rng"},
            {"i": 5, "t": 1.0, "kind": "roll_shuffle", "key": "p2_lc_4", "n": 5, "result": 2, "source": "rng"},
            {"i": 6, "t": 1.0, "kind": "choice", "key": "godot_only_key", "n": 2, "result": 1, "source": "rng"}
        ],
    })
}

#[test]
fn schema_2_header_forces_every_draw_including_hidden_rolls() {
    let r = spec_from_header(&pack(), &header(), None).unwrap();
    assert_eq!(r.spec.select, Select::Mech("protean_1".into()));
    assert_eq!(r.spec.phase, "p1");
    assert_eq!(r.spec.strat, "lpdu");
    assert_eq!(r.schema, 2);
    let c: std::collections::BTreeMap<_, _> = r.spec.choices.iter().cloned().collect();
    assert_eq!(c["p1_tornado1"], 5);
    assert_eq!(c["p1_tornado2"], 1);
    assert_eq!(c["_p1_throttle_b2"], 3);
    assert_eq!(c["_p2_lc_4"], 2);
    // config reads (cam_mode, p1_hand1 default) are not draws; Godot-only keys are reported, not forced
    assert!(!c.contains_key("cam_mode") && !c.contains_key("p1_hand1") && !c.contains_key("godot_only_key"));
    assert!(r.notes.iter().any(|n| n.contains("godot_only_key")), "{:?}", r.notes);
}

#[test]
fn schema_1_header_forces_the_rolled_menu_choices_only() {
    let mut h = header();
    h["schema"] = json!(1);
    h.as_object_mut().unwrap().remove("draws");
    let r = spec_from_header(&pack(), &h, None).unwrap();
    let c: std::collections::BTreeMap<_, _> = r.spec.choices.iter().cloned().collect();
    assert_eq!(c["p1_tornado1"], 5);
    assert_eq!(c["p1_tornado2"], 1);
    // p1_throttle_a is declared in the fixture too
    assert_eq!(c["p1_throttle_a"], 4);
    assert!(!c.keys().any(|k| k.starts_with('_')));
}

#[test]
fn mismatches_are_errors_not_silent() {
    let p = pack();
    let mut h = header();
    h["mechanic"]["name"] = json!("Opening + Tornadoes 1");
    let e = spec_from_header(&p, &h, None).unwrap_err();
    assert!(e.contains("config mismatch") && e.contains("Protean 1"), "{e}");
    let mut h = header();
    h["mechanic"]["index"] = json!(3);
    assert!(spec_from_header(&p, &h, None).unwrap_err().contains("does not exist"));
    let mut h = header();
    h["game_phase"] = json!(3);
    assert!(spec_from_header(&p, &h, None).unwrap_err().contains("game phase 3"));
    let mut h = header();
    h["mode"] = json!("weird");
    assert!(spec_from_header(&p, &h, None).unwrap_err().contains("unknown mode"));
}

#[test]
fn phase_mode_uses_the_start_index() {
    let mut h = header();
    h["mode"] = json!("phase");
    h["mechanic"] = serde_json::Value::Null;
    h["start"] = json!({"index": 1, "name": "Protean 1", "t": 63.0});
    let r = spec_from_header(&pack(), &h, None).unwrap();
    assert_eq!(r.spec.select, Select::Start("protean_1".into()));
    h["start"]["name"] = json!("Pull");
    assert!(spec_from_header(&pack(), &h, None).unwrap_err().contains("config mismatch"));
    let mut h = header();
    h["mode"] = json!("full_pull");
    assert_eq!(spec_from_header(&pack(), &h, None).unwrap().spec.select, Select::FullPull);
}
