//! Heavenly Heel keeps its cast target. Slashing Resistance Down makes later
//! cleaves lethal to that tank, including after a Provoke, unless invulnerable.

use serde_json::Value;
use std::{path::PathBuf, sync::Arc};
use xivsim_cli::run::{run_direct, PackLoc, RunSpec, Select};
use xivsim_pack::{Pack, PackPath};
use xivsim_sim_core::Slot;

const HEEL: u64 = 25543;
const MIGHT: u64 = 25541;
const PROVOKE: u64 = 7533;
const HOLMGANG: u64 = 43;
const SLASHING_DOWN: u64 = 3130;
const BROAD_SWING_RL: u64 = 25536;
const BROAD_SWING_LR: u64 = 25537;
const BROAD_SWING_HIT: u64 = 25538;

fn load_dsr() -> Option<Pack> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    root.join("dsr/pack.toml").is_file().then(|| {
        PackLoc::new(root.join("dsr"), Some(root.join("common")))
            .load()
            .unwrap()
    })
}

fn journal_rows(journal: &str) -> Vec<Value> {
    journal
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn p2_cotank_takes_heel_then_warrior_provokes_unless_the_seat_is_human() {
    let Some(pack) = load_dsr() else { return };
    let mut spec = RunSpec::new("p2", Select::Mech("quaga_heel".into()), "lpdu");
    spec.seed = 42;

    for seat in [None, Some(Slot::T1), Some(Slot::T2)] {
        spec.still_seat = seat;
        let result = run_direct(&pack, &spec).unwrap();
        assert!(
            result.ended && result.script_error.is_none(),
            "{seat:?}: {:?}",
            result.script_error
        );
        let rows = journal_rows(&result.journal);
        let heel = rows
            .iter()
            .find(|row| row["ev"] == "action_effect" && row["aid"] == HEEL)
            .unwrap();
        let holder = if seat == Some(Slot::T2) { "t1" } else { "t2" };
        assert_eq!(heel["targets"], serde_json::json!([holder]), "{seat:?}");
        let vulnerability = rows
            .iter()
            .find(|row| row["ev"] == "status_added" && row["sid"] == SLASHING_DOWN)
            .unwrap();
        assert_eq!(vulnerability["tgt"], holder, "{seat:?}");
        assert_eq!(vulnerability["dur"].as_f64(), Some(15.0), "{seat:?}");

        let provokes: Vec<_> = rows
            .iter()
            .filter(|row| row["ev"] == "action_effect" && row["aid"] == PROVOKE)
            .collect();
        let cleaves: Vec<_> = rows
            .iter()
            .filter(|row| row["ev"] == "action_effect" && row["aid"] == MIGHT)
            .collect();
        let frame = |row: &Value| row["f"].as_u64().unwrap();
        if seat != Some(Slot::T2) {
            assert_eq!(provokes[0]["src"], "t2");
            assert_eq!(provokes[0]["targets"], serde_json::json!([heel["src"]]));
            assert!(frame(provokes[0]) < frame(heel));
        }
        if seat.is_none() {
            assert!(
                result.clean && result.dead.is_empty(),
                "{:?}",
                result.console
            );
            assert_eq!(provokes.len(), 2);
            assert_eq!(provokes[1]["src"], "t1");
            assert_eq!(provokes[1]["targets"], serde_json::json!([heel["src"]]));
            assert_eq!(cleaves.len(), 3);
            assert!(cleaves
                .iter()
                .all(|hit| hit["targets"] == serde_json::json!(["t1"])));
            assert!(frame(heel) < frame(provokes[1]) && frame(provokes[1]) < frame(cleaves[0]));
        } else {
            assert_eq!(provokes.len(), usize::from(seat == Some(Slot::T1)), "no automatic human Provoke");
            assert_eq!(cleaves.first().unwrap()["targets"][0], holder);
            assert_eq!(result.dead, [holder], "{:?}", result.console);
        }
    }
}

#[test]
fn p2_thordan_holds_position_and_facing_during_each_broad_swing() {
    let Some(pack) = load_dsr() else { return };
    let mut spec = RunSpec::new("p2", Select::Mech("broad_swing".into()), "lpdu");
    spec.seed = 42;
    let result = run_direct(&pack, &spec).unwrap();
    assert!(result.ended && result.clean, "{:?}", result.console);
    let rows = journal_rows(&result.journal);
    let casts: Vec<_> = rows
        .iter()
        .filter(|row| {
            row["ev"] == "cast_started"
                && matches!(row["aid"].as_u64(), Some(BROAD_SWING_RL | BROAD_SWING_LR))
        })
        .collect();
    let hits: Vec<_> = rows
        .iter()
        .filter(|row| row["ev"] == "action_effect" && row["aid"] == BROAD_SWING_HIT)
        .collect();
    assert_eq!(casts.len(), 2);
    assert_eq!(hits.len(), 6);

    let frame = |row: &Value| row["f"].as_u64().unwrap();
    for (cast, hits) in casts.into_iter().zip(hits.chunks_exact(3)) {
        assert!(frame(cast) < frame(hits[0]));
        let boss = cast["src"].as_str().unwrap();
        let ticks: Vec<_> = rows
            .iter()
            .filter(|row| {
                row["type"] == "tick" && (frame(cast)..=frame(hits[2])).contains(&frame(row))
            })
            .collect();
        assert_eq!(frame(ticks.first().unwrap()), frame(cast));
        assert_eq!(frame(ticks.last().unwrap()), frame(hits[2]));

        let (origin, facing) = entity_pose(ticks[0], boss);
        let (tank_start, _) = entity_pose(ticks[0], "t1");
        let mut tank_moved = false;
        for tick in ticks {
            assert_eq!(
                entity_pose(tick, boss),
                (origin, facing),
                "frame {}",
                frame(tick)
            );
            let ([x, z], _) = entity_pose(tick, "t1");
            tank_moved |= (x - tank_start[0]).hypot(z - tank_start[1]) > 1.0;
        }
        assert!(
            tank_moved,
            "the main tank must move during the tested sequence"
        );
    }
}

fn entity_pose(tick: &Value, id: &str) -> ([f64; 2], f64) {
    let entity = tick["ents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entity| entity["id"] == id)
        .unwrap();
    let [x, z, face] = ["x", "z", "face"].map(|key| entity[key].as_f64().unwrap());
    ([x, z], face)
}

struct TankCase {
    name: &'static str,
    hooks: &'static str,
    actions: &'static [u64],
    cleaves: &'static [&'static [&'static str]],
    dead: &'static [&'static str],
}

#[test]
fn p5_heel_target_and_slashing_resistance_down() {
    let Some(mut pack) = load_dsr() else { return };
    let bot_path = PackPath::new("strats/lpdu/bots/p5.rhai").unwrap();
    let bot_source = pack.files[&bot_path].text().to_owned();
    let (before_heel, heel_and_swap) = bot_source.split_once("fn heel_cast()").unwrap();
    let (_, after_heel) = heel_and_swap.split_once("fn tank_swap()").unwrap();
    let spec = RunSpec::new("p5", Select::Mech("quaga_heel".into()), "lpdu");

    for case in [
        TankCase {
            name: "early Provoke",
            hooks: r#"
fn heel_cast() { use_action("t2", "provoke", "thordan"); }
fn heel_hit() { move("t1", uptime_spot("h1")); }
"#,
            actions: &[PROVOKE, HEEL, MIGHT, MIGHT, MIGHT],
            cleaves: &[&["t2"], &["t2"], &["t2"]],
            dead: &[],
        },
        TankCase {
            name: "Holmgang without a swap",
            hooks: r#"fn heel_hit() { use_action("t1", "holmgang"); }"#,
            actions: &[HEEL, HOLMGANG, MIGHT, MIGHT, MIGHT],
            cleaves: &[&["t1", "t2"], &["t1", "t2"], &["t1", "t2"]],
            dead: &[],
        },
        TankCase {
            name: "no swap or invulnerability",
            hooks: "fn heel_hit() {}",
            actions: &[HEEL, MIGHT],
            cleaves: &[&["t1", "t2"]],
            dead: &["t1"],
        },
        TankCase {
            name: "swap with the debuffed tank still in the cone",
            hooks: r#"fn heel_hit() { after(0.5, "tank_swap"); }"#,
            actions: &[HEEL, PROVOKE, MIGHT, MIGHT, MIGHT],
            cleaves: &[&["t2", "t1"], &["t2"], &["t2"]],
            dead: &["t1"],
        },
    ] {
        let source = format!("{before_heel}{}\nfn tank_swap(){after_heel}", case.hooks);
        pack.files.get_mut(&bot_path).unwrap().bytes = Arc::from(source.into_bytes());
        let result = run_direct(&pack, &spec).unwrap();
        assert!(result.ended, "{}: {:?}", case.name, result.script_error);
        assert!(
            result.script_error.is_none(),
            "{}: {:?}",
            case.name,
            result.script_error
        );
        let dead: Vec<_> = result.dead.iter().map(String::as_str).collect();
        assert_eq!(dead.as_slice(), case.dead, "{}", case.name);
        assert_eq!(result.fail_count as usize, case.dead.len(), "{}", case.name);

        let events = journal_rows(&result.journal);
        let cast = events
            .iter()
            .find(|event| event["ev"] == "cast_started" && event["aid"] == HEEL)
            .unwrap();
        assert_eq!(cast["tgt"], "t1", "{}", case.name);
        let status = events
            .iter()
            .find(|event| event["ev"] == "status_added" && event["sid"] == SLASHING_DOWN)
            .unwrap();
        assert_eq!(status["tgt"], "t1", "{}", case.name);
        assert_eq!(status["dur"].as_f64(), Some(15.0), "{}", case.name);

        let effects: Vec<_> = events
            .iter()
            .filter(|event| event["ev"] == "action_effect")
            .collect();
        let heel = effects.iter().find(|event| event["aid"] == HEEL).unwrap();
        assert_eq!(heel["targets"], serde_json::json!(["t1"]), "{}", case.name);
        let actions: Vec<_> = effects
            .iter()
            .filter_map(|event| event["aid"].as_u64())
            .filter(|aid| matches!(*aid, HEEL | MIGHT | PROVOKE | HOLMGANG))
            .collect();
        assert_eq!(actions.as_slice(), case.actions, "{}", case.name);
        let cleaves: Vec<_> = effects
            .iter()
            .filter(|event| event["aid"] == MIGHT)
            .map(|event| {
                event["targets"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|target| target.as_str().unwrap())
                    .collect::<Vec<_>>()
            })
            .collect();
        let cleaves: Vec<_> = cleaves.iter().map(Vec::as_slice).collect();
        assert_eq!(cleaves.as_slice(), case.cleaves, "{}", case.name);
    }
}
