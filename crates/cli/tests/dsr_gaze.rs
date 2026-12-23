//! Sanctity and Death of the Heavens exercise both Dragon's Gaze sources.

use std::{f64::consts::FRAC_1_SQRT_2, path::PathBuf, sync::Arc};
use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{
    geom::{bearing_dir, bearing_of, CENTER},
    ChoiceSetting, CommandKind, EntityRef, Pilot, PlayerCommand, RunConfig, RunMode, Sim, SimEvent,
    Slot, StampedEvent, Vec2, TICK_HZ,
};
use xivsim_sim_script::ScriptHost;

const DRAGONS_GAZE: u32 = 25553;
const HYSTERIA: u32 = 296;
const TEST_SEATS: [Slot; 2] = [Slot::T1, Slot::T2];

fn step(sim: &mut Sim, host: &mut ScriptHost, commands: &[PlayerCommand]) -> Vec<StampedEvent> {
    let report = sim.step(commands, host);
    assert!(report.script_error.is_none(), "{:?}", report.script_error);
    assert!(!report.ended, "ended before the gaze check was complete");
    sim.drain_events()
}

fn facing(pos: Vec2, heading: f64, source: Vec2) -> bool {
    bearing_dir(heading).dot((source - pos).normalized()) >= FRAC_1_SQRT_2
}

fn assert_safe(sim: &Sim, sources: [Vec2; 2]) {
    for slot in Slot::ALL {
        assert!(
            sim.world.alive(slot),
            "{slot:?} is missing from the gaze check"
        );
        let player = sim.world.player(slot);
        let heading = player.face.expect("bot has no model facing");
        for source in sources {
            assert!(
                !facing(player.pos, heading, source),
                "{slot:?} faces {source:?} at {:.3}s (position {:?}, heading {heading})",
                sim.phase_time(),
                player.pos,
            );
        }
    }
}

fn gaze_targets(events: &[StampedEvent]) -> Vec<Slot> {
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(
                event.ev,
                SimEvent::ActionEffect {
                    aid: DRAGONS_GAZE,
                    ..
                }
            ))
            .count(),
        1,
        "expected exactly one Dragon's Gaze impact",
    );
    let mut targets: Vec<_> = events
        .iter()
        .filter_map(|event| match event.ev {
            SimEvent::StatusAdded {
                tgt: EntityRef::Player(slot),
                sid: HYSTERIA,
                dur,
                ..
            } => {
                assert_eq!(dur, 7.0, "{slot:?} received the wrong Hysteria duration");
                Some(slot)
            }
            _ => None,
        })
        .collect();
    targets.sort();
    targets
}

fn check_gaze(
    phase: &str,
    mechanic: &str,
    hit_call: &str,
    eye_bearing: f64,
    choices: &[(&str, u32)],
    during_knockback: bool,
) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common")))
        .load()
        .unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));
    let mut config = RunConfig::new(
        RunMode::Mechanic {
            phase: phase.into(),
            mechanic: mechanic.into(),
        },
        "lpdu",
    );
    for &(key, value) in choices {
        config
            .choices
            .insert(key.into(), ChoiceSetting::Fixed(value));
    }
    let mut sim = Sim::start(defs, config, &mut host).unwrap();
    let clock = &sim.world.clock;
    let hit_tick = sim.defs.phases[clock.phase as usize]
        .entries
        .iter()
        .find(|entry| entry.call == hit_call)
        .expect("gaze timeline entry is missing")
        .fire_tick
        + clock.entry_lag;
    assert!(clock.phase_tick < hit_tick);
    let eye = CENTER + bearing_dir(eye_bearing) * 40.0;
    let sources = |sim: &Sim| {
        let thordan = sim.world.npc_id("thordan").unwrap();
        [sim.world.npc(thordan).unwrap().pos, eye]
    };

    let mut saw_slide_before_hit = false;
    let mut checked_sanctity_setup = false;
    while sim.world.clock.phase_tick < hit_tick {
        step(&mut sim, &mut host, &[]);
        // A late turn just before the snapshot would still pass the impact check.
        if phase == "p2" && !checked_sanctity_setup && sim.phase_time() >= 107.8 {
            assert_safe(&sim, sources(&sim));
            checked_sanctity_setup = true;
        }
        if during_knockback && Slot::ALL.iter().any(|&slot| sim.world.player(slot).sliding) {
            saw_slide_before_hit = true;
            assert_safe(&sim, sources(&sim));
        }
    }
    assert!(phase != "p2" || checked_sanctity_setup);
    let sources = sources(&sim);
    assert_safe(&sim, sources);
    if during_knockback {
        assert!(
            saw_slide_before_hit,
            "Faith Unmoving never pushed the bots before the gaze"
        );
        assert!(
            Slot::ALL.iter().all(|&slot| sim.world.player(slot).sliding),
            "gaze must hit mid-flight"
        );
    }

    let before_hit = sim.snapshot();
    let events = step(&mut sim, &mut host, &[]);
    assert!(
        gaze_targets(&events).is_empty(),
        "an LPDU bot received Hysteria"
    );
    let bot_impact_positions = sim.world.positions();
    if during_knockback {
        assert_safe(&sim, sources);
        for _ in 0..TICK_HZ {
            if Slot::ALL
                .iter()
                .all(|&slot| !sim.world.player(slot).sliding)
            {
                break;
            }
            step(&mut sim, &mut host, &[]);
            if Slot::ALL.iter().any(|&slot| sim.world.player(slot).sliding) {
                assert_safe(&sim, sources);
            }
        }
        assert!(
            Slot::ALL
                .iter()
                .all(|&slot| !sim.world.player(slot).sliding),
            "Faith Unmoving never landed"
        );
    }

    // Keep the placements identical, then take over two seats at the impact. Each
    // player looks at just one source, so either source being ignored fails this check.
    sim.restore(before_hit);
    let mut commands = Vec::new();
    for (index, slot) in TEST_SEATS.into_iter().enumerate() {
        let pos = sim.world.player(slot).pos;
        let heading = bearing_of(sources[index] - pos);
        assert!(facing(pos, heading, sources[index]));
        assert!(
            !facing(pos, heading, sources[1 - index]),
            "gaze sources overlap for {slot:?}"
        );
        commands.push(PlayerCommand {
            slot,
            kind: CommandKind::SetPilot(Pilot::Human),
        });
        commands.push(PlayerCommand {
            slot,
            kind: CommandKind::Face { bearing: heading },
        });
    }
    let events = step(&mut sim, &mut host, &commands);
    assert_eq!(
        gaze_targets(&events),
        TEST_SEATS,
        "each gaze must hit its own player"
    );
    if during_knockback {
        for slot in TEST_SEATS {
            let player = sim.world.player(slot);
            assert!(
                player.sliding,
                "Hysteria interrupted {slot:?}'s active knockback"
            );
            assert_eq!(
                player.pos,
                bot_impact_positions[slot.index()],
                "Hysteria displaced {slot:?} during the knockback"
            );
        }
    }
}

#[test]
fn sanctity_gazes_spare_bots_and_hit_each_looking_player() {
    check_gaze(
        "p2",
        "sanctity",
        "gaze_hit",
        180.0,
        &[("p2_sanctity_thordan", 0), ("p2_eye_offset", 3)],
        false,
    );
}

#[test]
fn death_gazes_keep_bots_safe_and_hit_each_looking_player_during_knockback() {
    check_gaze(
        "p5",
        "death",
        "death_gaze",
        135.0,
        &[
            ("p5_warrior", 0),
            ("p5_doom", 69),
            ("p5_thordan", 7),
            ("p5_eye", 3),
        ],
        true,
    );
}
