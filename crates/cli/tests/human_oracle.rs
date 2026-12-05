//! Human-seat oracle journals (`oracle/human`, Godot without --spectate and scripted keys, oracle/human/README.md):
//! the replay drives the seat with the journal's `input` events and matches Godot's fails. The journals are not
//! versioned: each test is skipped (with a message) when its file is absent.

use std::path::PathBuf;

use xivsim_cli::diff::DiffOptions;
use xivsim_cli::oracle::{divergence_exceptions, divergence_rules, input_commands, replay};
use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{CommandKind, Slot};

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

fn replay_named(name: &str) -> Option<xivsim_cli::oracle::OracleResult> {
    let path = journal(name)?;
    let pack = loc().load().unwrap_or_else(|d| panic!("{d:#?}"));
    let opt = DiffOptions {
        ignore: divergence_rules(&pack, None).unwrap(),
        exceptions: divergence_exceptions(&pack, None).unwrap(),
        ..Default::default()
    };
    Some(replay(&pack, &path, &opt, None, "en").unwrap_or_else(|e| panic!("{name}: {e}")))
}

/// Within tolerance, with the oracle's fails (deaths of the standing seat, death-wall lines).
fn assert_within_tol(name: &str, fails: usize) {
    let Some(r) = replay_named(name) else { return };
    // P1 journals: approved divergence R6 (the bosses follow their aggro holder, user ruling 2026-12-02)
    assert!(r.report.is_identical(), "{name}: {} ({} divergences)", r.report.status, r.report.total());
    assert_eq!(r.outcome.console.iter().filter(|l| l.contains("FAIL")).count(), fails, "{name}: {:?}", r.outcome.console);
}

#[test]
fn standing_seat_dies_like_in_godot() {
    // six Protean hits in one frame: five icons (sim-core Player::queued_statuses), 8 fail lines
    assert_within_tol("p1_m3_protean_1__still", 8);
    assert_within_tol("p3_m1_temporal_stasis__still", 10);
}

#[test]
fn walking_seat_dies_at_the_wall_on_the_crossing_tick() {
    // User ruling 2026-12-02 (pack.toml deathwall = "kill"): r1 walks east out of the arena and dies on the tick it
    // crosses the edge (Godot listed the line four frames later and let r1 walk on, hit twice by the mechanic). R14
    // (no inertia on a human seat) makes r1 reach the edge two frames sooner (f 184). The journal differs from Godot
    // only inside the approved scopes R5-deathwall-kill and R14-no-inertia.
    let Some(r) = replay_named("p2_m3_missiles_enumeration__walk") else { return };
    assert_eq!(r.report.status, "approved_divergence", "{:?} uncovered {}", r.report.approved, r.report.uncovered);
    let fails: Vec<&String> = r.outcome.console.iter().filter(|l| l.contains("FAIL")).collect();
    assert_eq!(fails.len(), 1, "{fails:?}");
    assert!(fails[0].contains("DEATH: Player hit deathwall."), "{fails:?}");
    // R14: only r1's position differs from Godot's smoothed walk, no fail line
    let Some(r) = replay_named("p3_m2_chastening_heat_divine_spear__walk") else { return };
    assert_eq!(r.report.status, "approved_divergence", "{:?} uncovered {}", r.report.approved, r.report.uncovered);
    // (and R6-aggro-p2-p4: Alexander follows the MT, user ruling 2026-12-02 extended to P3)
    // R22-boss-presence (approved by R23) and R23-pull-offset (P3 pull_offset follows the longer P1 / P2) also apply now.
    // R25-heart-gold-status: the True Heart bears the game's status 2147 param 369 (its gold look), absent from Godot.
    // R35-chakram-untargetable (user 2026-12-04): the Steam Chakrams of the P3 wormhole are not targetable, Godot had them so.
    assert_eq!(
        r.report.approved,
        ["R14-no-inertia", "R6-aggro-p2-p4", "R22-boss-presence", "R23-pull-offset", "R25-heart-gold-status", "R24-provoke", "R35-chakram-untargetable"]
            .map(String::from)
            .to_vec()
    );
    assert_eq!(r.outcome.console.iter().filter(|l| l.contains("FAIL")).count(), 0, "{:?}", r.outcome.console);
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
