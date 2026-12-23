//! Death of the Heavens: Starstorm targets the ground and clears overlapping meteors.

use std::{path::PathBuf, sync::Arc};

use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{
    CommandKind, EntityRef, NpcId, Pilot, PlayerCommand, RunConfig, RunMode, Sim, SimEvent, Slot,
    StampedEvent, Vec2, TICK_HZ,
};
use xivsim_sim_script::ScriptHost;

const STARSTORM: u32 = 204;
const CASTER: Slot = Slot::R2;
const CENTER: Vec2 = Vec2::new(100.0, 100.0);
const NORTH: Vec2 = Vec2::new(100.0, 86.0);
const METEOR_FAIL: &str = "dsr-p5-fail-d-meteor-lb";
const METEOR_ENRAGE: u32 = 27544;
const METEOR_DEADLINE: f64 = 139.13;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scenario {
    Bots,
    Idle,
    Miss,
    Retry,
}

fn tick_at(seconds: f64) -> u64 {
    (seconds * f64::from(TICK_HZ)).round() as u64
}

fn meteor_ids(sim: &Sim) -> [NpcId; 8] {
    std::array::from_fn(|i| {
        sim.world
            .npc_id(&format!("meteor{i}"))
            .expect("all eight meteors spawned")
    })
}

fn meteor_death_ticks(ids: [NpcId; 8], events: &[StampedEvent]) -> [Option<u64>; 8] {
    // A scenery cleanup only emits NpcRemoved. A kill also emits NpcFx die.
    ids.map(|id| {
        events
            .iter()
            .find(|event| {
                matches!(&event.ev, SimEvent::NpcFx { id: npc, .. } if *npc == id)
                    && event.is_death()
            })
            .map(|death| {
                assert!(
                    events.iter().any(|event| {
                        event.phase_tick == death.phase_tick
                            && matches!(event.ev, SimEvent::NpcRemoved { id: npc } if npc == id)
                    }),
                    "meteor {id:?} did not leave the encounter when it died"
                );
                death.phase_tick
            })
    })
}

fn assert_meteor_wipe(
    sim: &Sim,
    ids: [NpcId; 8],
    killed: [Option<u64>; 8],
    events: &[StampedEvent],
    living_at_enrage: &[Slot],
) {
    let remaining: Vec<_> = ids
        .iter()
        .zip(killed)
        .filter_map(|(&id, death)| {
            death
                .is_none_or(|tick| tick >= tick_at(METEOR_DEADLINE))
                .then_some(EntityRef::Npc(id))
        })
        .collect();
    assert!(!remaining.is_empty(), "a wipe requires a remaining meteor");
    let mut enrage_sources = Vec::new();
    for event in events {
        if let SimEvent::ActionEffect {
            aid: METEOR_ENRAGE,
            src,
            targets,
            ..
        } = &event.ev
        {
            assert!((event.t() - METEOR_DEADLINE).abs() <= 0.04);
            assert!(remaining.contains(src) && !enrage_sources.contains(src));
            enrage_sources.push(*src);
            assert_eq!(targets.len(), living_at_enrage.len());
            for &slot in living_at_enrage {
                assert!(targets.contains(&EntityRef::Player(slot)));
            }
        }
    }
    assert_eq!(enrage_sources.len(), remaining.len());
    for &slot in living_at_enrage {
        assert!(
            sim.world.fails.iter().any(|fail| {
                fail.death_of == Some(slot)
                    && fail.phase_tick.abs_diff(tick_at(METEOR_DEADLINE + 0.42)) <= 2
            }),
            "{slot:?} survives the meteor enrage"
        );
    }
    assert!(Slot::ALL.iter().all(|&slot| sim.world.player(slot).dead));
    assert!(!sim.world.npc_by_key("thordan").unwrap().visible);
}

#[test]
fn p5_starstorm_uses_the_ground_target_and_respects_the_casters_input() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }

    for scenario in [
        Scenario::Bots,
        Scenario::Idle,
        Scenario::Miss,
        Scenario::Retry,
    ] {
        let mut pack = PackLoc::new(root.join("dsr"), Some(root.join("common")))
            .load()
            .expect("mount DSR pack");
        if scenario != Scenario::Bots {
            // A second eligible caster must not spend the human caster's charge.
            pack.party_roles.get_mut("r1").unwrap().job = Some("SMN".into());
        }
        let defs = Arc::new(pack.run_defs("lpdu").unwrap());
        let mut host = ScriptHost::load(&pack, "lpdu").unwrap();
        let mut cfg = RunConfig::new(
            RunMode::Mechanic {
                phase: "p5".into(),
                mechanic: "death".into(),
            },
            "lpdu",
        );
        cfg.seed = 0;
        let mut sim = Sim::start(defs, cfg, &mut host).unwrap();
        let mut events = Vec::new();
        let mut meteors = None;
        while sim.world.clock.phase_tick < tick_at(139.70) {
            let tick = sim.world.clock.phase_tick;
            if tick == tick_at(124.5) {
                meteors = Some(meteor_ids(&sim));
            }
            if tick == tick_at(127.0) {
                let ids = meteors.expect("all circles available");
                let east = sim.world.hp_pct(ids[2]).expect("east meteor has a bar");
                assert!((35.0..55.0).contains(&east), "expected group damage, got {east}%");
                assert_eq!(sim.world.hp_pct(ids[0]), Some(100.0));
                for npc in [
                    "guerrique",
                    "zephirin",
                    "darkscale",
                    "vedrfolnir",
                    "vidofnir",
                    "thordan",
                    "charibert",
                    "grinnaux",
                    "noudenet",
                ] {
                    let id = sim
                        .world
                        .npc_id(npc)
                        .expect("retained until Thordan returns");
                    assert!(
                        !sim.world.npc(id).unwrap().visible,
                        "{npc} must be offstage by 127s"
                    );
                }
            }
            if tick == tick_at(124.0) {
                if scenario != Scenario::Bots {
                    sim.world.set_pilot(CASTER, Pilot::Human);
                    sim.world.player_mut(CASTER).pos = if scenario == Scenario::Retry {
                        // 25.1 yalms from the northern target, both points inside the arena.
                        Vec2::new(100.0, 111.1)
                    } else {
                        CENTER
                    };
                }
            }
            let ground_action = |pos| {
                Some(CommandKind::UseGroundAction {
                    action: STARSTORM,
                    pos,
                })
            };
            let input = match scenario {
                // The idle caster waits through the bot's scheduled LB, then tries too late.
                Scenario::Idle if tick == tick_at(133.3) => ground_action(NORTH),
                Scenario::Miss if tick == tick_at(125.75) => ground_action(CENTER),
                Scenario::Retry if tick == tick_at(124.75) => ground_action(NORTH),
                Scenario::Retry if tick == tick_at(125.5) => {
                    sim.world.player_mut(CASTER).pos = CENTER;
                    ground_action(NORTH)
                }
                Scenario::Retry if tick == tick_at(126.0) => Some(CommandKind::Move {
                    dir: Vec2::new(1.0, 0.0),
                }),
                Scenario::Retry if tick == tick_at(126.25) => {
                    Some(CommandKind::Move { dir: Vec2::ZERO })
                }
                Scenario::Retry if tick == tick_at(126.75) => ground_action(NORTH),
                _ => None,
            };
            let command = input.map(|kind| PlayerCommand { slot: CASTER, kind });
            let step = sim.step(command.as_slice(), &mut host);
            assert!(
                step.script_error.is_none(),
                "{scenario:?}: {:?}",
                step.script_error
            );
            if meteors.is_some_and(|ids| ids.iter().any(|&id| sim.world.npc(id).is_some())) {
                assert!(
                    !sim.world.npc_by_key("thordan").unwrap().visible,
                    "{scenario:?}: Thordan returned with meteors still alive"
                );
            }
            events.extend(sim.drain_events());
            if step.ended {
                break;
            }
        }

        let meteors = meteors.expect("all eight meteors before Starstorm");
        let killed = meteor_death_ticks(meteors, &events);
        if scenario == Scenario::Bots {
            for (index, time) in [(2, 129.64), (4, 131.26), (5, 133.04), (6, 133.30), (3, 134.75)] {
                let ko = killed[index].expect("party must finish the five remaining circles");
                assert!(ko.abs_diff(tick_at(time)) <= 3, "circle {index} died at tick {ko}");
            }
        }
        let caster = EntityRef::Player(CASTER);
        let starts: Vec<_> = events
            .iter()
            .filter_map(|event| match event.ev {
                SimEvent::CastStarted {
                    src,
                    aid: STARSTORM,
                    ..
                } => Some((event.t(), src)),
                _ => None,
            })
            .collect();
        let expected_starts: &[f64] = match scenario {
            Scenario::Bots => &[125.60],
            Scenario::Idle => &[],
            Scenario::Miss => &[125.75],
            // The out-of-range click did not start a cast. The interrupted one was retryable.
            Scenario::Retry => &[125.5, 126.75],
        };
        assert_eq!(
            starts.len(),
            expected_starts.len(),
            "{scenario:?}: {starts:?}"
        );
        for (&(time, src), &expected) in starts.iter().zip(expected_starts) {
            assert_eq!(src, caster, "{scenario:?}");
            assert!(
                (time - expected).abs() <= 0.05,
                "{scenario:?}: cast at {time}"
            );
        }

        let hits: Vec<_> = events
            .iter()
            .filter_map(|event| match &event.ev {
                SimEvent::ActionEffect {
                    src,
                    aid: STARSTORM,
                    targets,
                    pos,
                } => Some((event.t(), *src, targets.as_slice(), *pos)),
                _ => None,
            })
            .collect();
        let failures: Vec<_> = events
            .iter()
            .filter_map(|event| match &event.ev {
                SimEvent::Fail { text } if text.key == METEOR_FAIL => Some(event.phase_tick),
                _ => None,
            })
            .collect();
        if scenario == Scenario::Miss {
            assert_meteor_wipe(&sim, meteors, killed, &events, &Slot::ALL);
        } else {
            assert!(
                killed
                    .iter()
                    .all(|death| death.is_some_and(|t| t < tick_at(METEOR_DEADLINE))),
                "{scenario:?}: all meteors must be killed before enraging, got {killed:?}"
            );
            assert!(Slot::ALL.iter().all(|&slot| !sim.world.player(slot).dead));
            assert!(!events.iter().any(|event| matches!(
                event.ev,
                SimEvent::ActionEffect {
                    aid: METEOR_ENRAGE,
                    ..
                }
            )));
            assert_ne!(
                killed.iter().min(),
                killed.iter().max(),
                "{scenario:?}: meteors should die progressively"
            );
            for i in 0..8 {
                assert!(sim.world.npc_id(&format!("meteor{i}_light")).is_none());
            }
        }
        if scenario == Scenario::Idle {
            assert!(
                hits.is_empty() && failures.is_empty(),
                "{scenario:?}: {hits:?}"
            );
            continue;
        }
        let [(time, src, targets, pos)] = hits.as_slice() else {
            panic!("{scenario:?}: expected exactly one Starstorm impact, got {hits:?}");
        };
        let expected_impact = match scenario {
            Scenario::Bots => 128.03,
            Scenario::Miss => 128.18,
            Scenario::Retry => 129.18,
            Scenario::Idle => unreachable!(),
        };
        assert!(
            (time - expected_impact).abs() <= 0.05,
            "{scenario:?}: impact at {time}"
        );
        assert_eq!(*src, caster, "{scenario:?}");
        if scenario == Scenario::Miss {
            assert_eq!(*pos, Some(CENTER));
            assert!(targets.is_empty());
            assert_eq!(failures, [tick_at(*time)]);
        } else {
            assert_eq!(*pos, Some(NORTH), "{scenario:?}");
            // The effect fixes the targets. The later HP/KO packet removes the orbs.
            assert_eq!(targets.len(), 3, "{scenario:?}: {targets:?}");
            for i in [7, 0, 1] {
                let id = meteors[i];
                assert!(
                    targets.contains(&EntityRef::Npc(id)),
                    "{scenario:?}: missing {id:?}"
                );
                let death = killed[i].expect("LB target must die");
                let delay = death as f64 / f64::from(TICK_HZ) - time;
                assert!((delay - 3.90).abs() <= 0.04, "{scenario:?}: delay {delay}");
                assert!(sim.world.npc_id(&format!("meteor{i}_light")).is_none());
            }
            assert!(failures.is_empty(), "{scenario:?}");
        }
    }
}

#[test]
fn two_casters_share_one_lb_and_two_meteors_are_one_short() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }

    // Both clients confirm in the same tick, in reverse slot order. The host
    // considers R1 first. R2's simultaneous and later clicks must do nothing.
    for (r1, r2, at, expected) in [
        ("BLM", "RDM", Vec2::new(105., 88.), 2),
        ("SMN", "PCT", Vec2::new(114., 100.), 3),
    ] {
        let mut pack = PackLoc::new(root.join("dsr"), Some(root.join("common")))
            .load()
            .unwrap();
        pack.party_roles.get_mut("r1").unwrap().job = Some(r1.into());
        pack.party_roles.get_mut("r2").unwrap().job = Some(r2.into());
        let defs = Arc::new(pack.run_defs("lpdu").unwrap());
        let mut host = ScriptHost::load(&pack, "lpdu").unwrap();
        let mut cfg = RunConfig::new(
            RunMode::Phase {
                phase: "p5".into(),
                start: "meteors".into(),
            },
            "lpdu",
        );
        for slot in [Slot::R1, Slot::R2] {
            cfg.pilots[slot.index()] = Pilot::Human;
        }
        let mut sim = Sim::start(defs.clone(), cfg, &mut host).unwrap();
        for slot in [Slot::R1, Slot::R2] {
            assert!(sim.world.has_action(&defs, slot, "starstorm"));
            sim.world.player_mut(slot).pos = CENTER;
        }
        let mut failures = 0;
        let mut casts = Vec::new();
        let mut hits = Vec::new();
        let click = |slot, pos| PlayerCommand {
            slot,
            kind: CommandKind::UseGroundAction {
                action: STARSTORM,
                pos,
            },
        };
        let commands = [click(Slot::R2, CENTER), click(Slot::R1, at)];
        while sim.world.clock.phase_tick < tick_at(135.9) {
            let tick = sim.world.clock.phase_tick;
            let inputs = if tick == tick_at(126.) {
                &commands[..]
            } else if tick == tick_at(130.5) {
                &commands[..1]
            } else {
                &[]
            };
            let step = sim.step(inputs, &mut host);
            assert!(step.script_error.is_none() && !step.ended, "{step:?}");
            for event in sim.drain_events() {
                match event.ev {
                    SimEvent::CastStarted {
                        aid: STARSTORM,
                        src,
                        ..
                    } => casts.push(src),
                    SimEvent::ActionEffect {
                        aid: STARSTORM,
                        src,
                        targets,
                        pos,
                    } => {
                        hits.push((src, targets.len(), pos));
                    }
                    SimEvent::Fail { text } if text.key == METEOR_FAIL => failures += 1,
                    _ => {}
                }
            }
        }
        assert_eq!(casts, [EntityRef::Player(Slot::R1)]);
        assert_eq!(hits, [(casts[0], expected, Some(at))]);
        assert_eq!(failures, usize::from(expected < 3));
    }
}

#[test]
fn a_short_handed_party_wipes_when_meteors_are_still_alive() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common")))
        .load()
        .unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap();
    let cfg = RunConfig::new(
        RunMode::Phase {
            phase: "p5".into(),
            start: "meteors".into(),
        },
        "lpdu",
    );
    for late_lb in [false, true] {
        let survivor = if late_lb { CASTER } else { Slot::T1 };
        let mut sim = Sim::start(defs.clone(), cfg.clone(), &mut host).unwrap();
        assert_eq!(sim.world.clock.phase_tick, tick_at(123.0));
        let mut events = Vec::new();
        let mut meteors = None;
        while sim.world.clock.phase_tick < tick_at(139.70) {
            let tick = sim.world.clock.phase_tick;
            if tick == tick_at(124.5) {
                meteors = Some(meteor_ids(&sim));
                for slot in Slot::ALL {
                    assert!(!sim.world.player(slot).dead);
                    if slot != survivor {
                        sim.world.player_mut(slot).dead = true;
                    }
                }
                if late_lb {
                    sim.world.set_pilot(CASTER, Pilot::Human);
                    sim.world.player_mut(CASTER).pos = CENTER;
                }
            }
            let input = (late_lb && tick == tick_at(133.0)).then_some(PlayerCommand {
                slot: CASTER,
                kind: CommandKind::UseGroundAction {
                    action: STARSTORM,
                    pos: Vec2::new(114., 100.),
                },
            });
            let step = sim.step(input.as_slice(), &mut host);
            assert!(step.script_error.is_none(), "{step:?}");
            events.extend(sim.drain_events());
            if step.ended {
                break;
            }
        }
        let meteors = meteors.expect("meteors spawned");
        let killed = meteor_death_ticks(meteors, &events);
        assert_meteor_wipe(&sim, meteors, killed, &events, &[survivor]);

        while sim.world.clock.phase_tick < tick_at(142.0) {
            let step = sim.step(&[], &mut host);
            assert!(step.script_error.is_none(), "{step:?}");
            if step.ended {
                break;
            }
        }
        assert_eq!(
            sim.world.run_state,
            xivsim_sim_core::RunState::Ended { clean: false },
            "a wiped party must not wait through the tank swap"
        );

        if late_lb {
            let cast = events.iter().find(|event| matches!(&event.ev,
                SimEvent::ActionEffect { aid: STARSTORM, targets, .. } if !targets.is_empty()
            )).expect("late Starstorm resolves before the enrage");
            let impact = cast.t();
            assert!(impact < METEOR_DEADLINE && impact + 3.90 > METEOR_DEADLINE);
        }
    }
}
