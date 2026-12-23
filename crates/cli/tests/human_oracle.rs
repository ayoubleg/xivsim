//! Human-seat oracle journals (`oracle/human`, Godot without --spectate and scripted keys, oracle/human/README.md):
//! the replay drives the seat with the journal's `input` events and matches Godot's fails. The journals are not
//! versioned: each test is skipped (with a message) when its file is absent.

use std::path::{Path, PathBuf};

use xivsim_cli::diff::{DiffOptions, Exception, Frame, Reader};
use xivsim_cli::oracle::{divergence_exceptions, divergence_rules, input_commands, replay, OracleResult};
use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{CommandKind, Slot, Vec2};

const PROTEAN: &str = "p1_m3_protean_1__still";
const STASIS: &str = "p3_m1_temporal_stasis__still";
const CHASTENING: &str = "p3_m2_chastening_heat_divine_spear__walk";
const LPDU: &str = "LPDU-v019a-human-placement";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn loc() -> PackLoc {
    PackLoc::new(root().join("packs/tea"), Some(root().join("packs/common")))
}

fn journal(name: &str) -> Option<PathBuf> {
    let p = root().join("oracle/human").join(format!("{name}.jsonl"));
    if p.exists() {
        Some(p)
    } else {
        eprintln!("skipped: {} absent (oracle/human/generate_human.ps1)", p.display());
        None
    }
}

fn replay_journal(path: &Path, placement: impl IntoIterator<Item = Exception>) -> OracleResult {
    let pack = loc().load().unwrap_or_else(|d| panic!("{d:#?}"));
    let opt = DiffOptions {
        ignore: divergence_rules(&pack, None).unwrap(),
        exceptions: divergence_exceptions(&pack, None).unwrap().into_iter().chain(placement).collect(),
        ..Default::default()
    };
    replay(&pack, path, &opt, None, "en").unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

// Match the recorded LPDU differences only in these tests. The assertions below check the actual events and paths.
fn lpdu_scope(name: &str, category: &str, event: &str, frames: [i64; 2]) -> Exception {
    Exception {
        id: LPDU.into(),
        journals: vec![format!("oracle/human/{name}")],
        categories: vec![category.into()],
        entities: vec![],
        events: vec![event.into()],
        fields: vec![],
        frames: Some(frames),
        max_delta: None,
        min_delta: None,
        strip_sids: vec![],
        strip_aids: vec![],
        reason: "LPDU v0.1.9a stack placements".into(),
        approved_by: "checked by this replay test".into(),
    }
}

fn sample_scope(name: &str, category: &str, roles: &[&str], frames: [i64; 2], max: f64) -> Exception {
    let mut scope = lpdu_scope(name, category, "tick", frames);
    scope.entities = roles.iter().map(|role| (*role).into()).collect();
    scope.fields = if category == "position" { vec!["x".into(), "z".into()] } else { vec!["face".into()] };
    scope.max_delta = Some(max);
    scope
}

fn frames(mut reader: Reader) -> Vec<Frame> {
    std::iter::from_fn(|| reader.next_frame().unwrap()).collect()
}

fn failures(frames: &[Frame]) -> Vec<(i64, &str)> {
    frames.iter().flat_map(|frame| {
        frame.events.iter().filter(|(_, event)| event["ev"] == "fail")
            .map(move |(_, event)| (frame.f, event["text"].as_str().unwrap()))
    }).collect()
}

fn ground(frame: &Frame, role: &str) -> Vec2 {
    let player = frame.tick.as_ref().unwrap().1["ents"].as_array().unwrap().iter()
        .find(|e| e["id"] == role).unwrap();
    Vec2::new(player["x"].as_f64().unwrap(), player["z"].as_f64().unwrap())
}

fn assert_replay(result: &OracleResult, fail_count: usize) {
    assert!(result.report.is_identical(), "{}: {:?}, {} uncovered", result.report.b,
        result.report.first_uncovered, result.report.uncovered);
    assert_eq!(result.outcome.console.iter().filter(|l| l.contains("FAIL")).count(), fail_count, "{:?}", result.outcome.console);
}

#[test]
fn standing_seat_dies_like_in_godot() {
    if let Some(path) = journal(PROTEAN) {
        let result = replay_journal(&path, [489, 673].map(|f| lpdu_scope(PROTEAN, "timing", "fail", [f, f])));
        assert_replay(&result, 8);
        assert!(input_commands(&path).unwrap().is_empty());
        let actual = frames(Reader::from_text(&result.outcome.journal, "ours").unwrap());
        let reference = frames(Reader::open(&path).unwrap());
        assert_eq!(failures(&actual), failures(&reference));
        let moved_fail_lines: Vec<_> = result.report.divergences.iter()
            .filter(|d| d.category == "timing" && d.ev.as_deref() == Some("fail"))
            .map(|d| (d.f, d.kind, d.shift_frames)).collect();
        assert_eq!(moved_fail_lines, [(489, "reordered", Some(0)), (673, "reordered", Some(0))]);
    }

    if let Some(path) = journal(STASIS) {
        let mut tether = lpdu_scope(STASIS, "event", "fail", [1111, 1111]);
        tether.fields = vec!["pt".into(), "text".into()];
        tether.min_delta = Some(46.489);
        tether.max_delta = Some(46.491);
        let result = replay_journal(&path, [
            sample_scope(STASIS, "position", &["h1"], [445, 1110], 1.480),
            sample_scope(STASIS, "position", &["r2"], [445, 1110], 0.495),
            sample_scope(STASIS, "facing", &["h1", "r2"], [448, 996], 164.322),
            sample_scope(STASIS, "position", &["h2", "m2"], [1537, 1572], 0.494),
            tether,
        ]);
        assert_replay(&result, 10);
        assert!(input_commands(&path).unwrap().is_empty());
        let actual = frames(Reader::from_text(&result.outcome.journal, "ours").unwrap());
        let reference = frames(Reader::open(&path).unwrap());
        let actual_fails = failures(&actual);
        let reference_fails = failures(&reference);
        for (failures, distance) in [(&reference_fails, "15.7"), (&actual_fails, "15.5")] {
            for ((tick, text), victim) in failures[..2].iter().zip(["Tank 1", "Ranged 1"]) {
                assert_eq!(*tick, 1111);
                assert_eq!(*text, format!("DEATH: {victim}: Restraining Order tether too short ({distance} y < 30)."));
            }
        }
        assert_eq!(actual_fails[2..], reference_fails[2..]);
        for (actual, reference) in actual.iter().zip(&reference).filter(|(actual, _)| actual.tick.is_some()) {
            assert_eq!(actual.f, reference.f);
            assert_eq!(ground(actual, "r1"), ground(reference, "r1"), "frame {}", actual.f);
        }
    }
}

#[test]
fn walking_seat_dies_at_the_wall_on_the_crossing_tick() {
    // User ruling 2026-12-02 (pack.toml deathwall = "kill"): r1 walks east out of the arena and dies on the tick it
    // crosses the edge (Godot listed the line four frames later and let r1 walk on, hit twice by the mechanic). R14
    // (no inertia on a human seat) makes r1 reach the edge two frames sooner (f 184). The journal differs from Godot
    // only inside the approved scopes R5-deathwall-kill and R14-no-inertia.
    let Some(path) = journal("p2_m3_missiles_enumeration__walk") else { return };
    let r = replay_journal(&path, []);
    assert_eq!(r.report.status, "approved_divergence", "{:?} uncovered {}", r.report.approved, r.report.uncovered);
    let fails: Vec<&String> = r.outcome.console.iter().filter(|l| l.contains("FAIL")).collect();
    assert_eq!(fails.len(), 1, "{fails:?}");
    assert!(fails[0].contains("DEATH: Player hit deathwall."), "{fails:?}");
}

#[test]
fn chastening_walk_preserves_input_and_resolution() {
    let Some(path) = journal(CHASTENING) else { return };
    // R1 also starts at the party point. Its initial X translation is checked independently of the bots.
    let mut initial_human = sample_scope(CHASTENING, "position", &["r1"], [0, 108], 1.5);
    initial_human.fields = vec!["x".into()];
    initial_human.min_delta = Some(1.5);
    let r = replay_journal(&path, [
        sample_scope(CHASTENING, "position", &["h1", "h2", "m1", "m2", "r2"], [0, 1247], 1.501),
        sample_scope(CHASTENING, "facing", &["h1", "h2", "m2", "r2"], [1158, 1247], 20.3441),
        initial_human,
    ]);
    assert_replay(&r, 0);
    assert_eq!(r.report.status, "approved_divergence", "{:?} uncovered {}", r.report.approved, r.report.uncovered);
    // (and R6-aggro-p2-p4: Alexander follows the MT, user ruling 2026-12-02 extended to P3)
    // R22-boss-presence (approved by R23) and R23-pull-offset (P3 pull_offset follows the longer P1 / P2) also apply now.
    // R25-heart-gold-status: the True Heart bears the game's status 2147 param 369 (its gold look), absent from Godot.
    // R35-chakram-untargetable (user 2026-12-04): the Steam Chakrams of the P3 wormhole are not targetable, Godot had them so.
    let approved: Vec<_> = r.report.approved.iter().map(String::as_str).filter(|&id| id != LPDU).collect();
    assert_eq!(
        approved,
        ["R14-no-inertia", "R6-aggro-p2-p4", "R22-boss-presence", "R23-pull-offset", "R25-heart-gold-status", "R24-provoke", "R35-chakram-untargetable"]
    );
    let mut moves = Vec::new();
    let mut faces = Vec::new();
    for (tick, cmd) in input_commands(&path).unwrap() {
        assert_eq!(cmd.slot, Slot::R1);
        match cmd.kind {
            CommandKind::Move { dir } => moves.push((tick, dir)),
            CommandKind::Face { .. } => faces.push(tick),
            other => panic!("unexpected Chastening input at {tick}: {other:?}"),
        }
    }
    assert_eq!(moves, [(109, Vec2::new(-0.7071, -0.7071).normalized()), (181, Vec2::ZERO)]);
    assert!(faces.into_iter().eq(109..=1248));

    let actual = frames(Reader::from_text(&r.outcome.journal, "ours").unwrap());
    let reference = frames(Reader::open(&path).unwrap());
    let tol = DiffOptions::default().pos_tol;
    for (actual, reference) in actual.iter().zip(&reference).filter(|(actual, _)| actual.tick.is_some()) {
        let f = actual.f;
        assert_eq!(f, reference.f);
        for (role, dx, dz) in [
            ("h1", -1.5, 0.0), ("h2", -1.0607, -1.0607), ("m1", 0.0, -1.5),
            ("m2", 1.0607, -1.0607), ("r2", 1.0607, 1.0607),
        ] {
            let delta = ground(actual, role) - ground(reference, role);
            assert!(delta.distance(Vec2::new(dx, dz)) <= tol, "frame {f} {role}: {delta:?}");
        }
        let displacement = (f - 108).clamp(0, 72) as f64 * 5.2756 / 72.0;
        let expected = Vec2::new(100.0 - displacement, 108.5 - displacement);
        assert!(ground(actual, "r1").distance(expected) <= tol, "frame {f}: R1 walk");
    }
}

#[test]
fn input_events_become_move_and_face_commands() {
    let Some(path) = journal("p1_m5_throttle__walk") else { return };
    let cmds = input_commands(&path).unwrap();
    let moves: Vec<_> = cmds.iter().filter(|(_, c)| matches!(c.kind, CommandKind::Move { .. })).collect();
    assert_eq!(moves.len(), 3, "W, S, release");
    assert!(cmds.iter().all(|(_, c)| c.slot == Slot::R1));
    // W then S: the model turns towards the back (PMC:142-143 offset 180) by lerp_angle 0.15 per frame
    let last_face = cmds.iter().rev().find_map(|(_, c)| match c.kind {
        CommandKind::Face { bearing } => Some(bearing),
        _ => None,
    });
    assert!(last_face.is_some_and(|b| (b - 180.0).abs() < 0.01), "{last_face:?}");
}
