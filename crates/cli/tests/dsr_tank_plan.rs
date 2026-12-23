//! LPDU mitigation sheet. Check actual hits, actions and instructions with
//! normal recasts, including the checkpoint and reversed tank jobs.

use std::{path::PathBuf, sync::Arc};
use xivsim_cli::run::PackLoc;
use xivsim_pack::{Pack, PARTY_JOBS};
use xivsim_session::{pack_run::PackFactory, RunFactory, RunRequest};
use xivsim_sim_core::{
    ActionEffectKind, CommandKind, EntityRef, OptionValue, Pilot, PlayerCommand, RunConfig,
    RunMode, RunState, Sim, SimEvent, Slot, TankOrder,
};
use xivsim_sim_script::ScriptHost;

const TANKS: [Slot; 2] = [Slot::T1, Slot::T2];
const JOBS: [(&str, u32); 4] = [("WAR", 43), ("DRK", 3638), ("PLD", 30), ("GNB", 16152)];

fn pack() -> Option<Pack> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    root.join("dsr/pack.toml").is_file().then(|| {
        PackLoc::new(root.join("dsr"), Some(root.join("common")))
            .load()
            .unwrap()
    })
}

fn start(pack: &Pack, mode: RunMode, host: &mut ScriptHost) -> Sim {
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut cfg = RunConfig::new(mode, "lpdu");
    cfg.seed = 42;
    Sim::start(defs, cfg, host).unwrap()
}

fn advance(sim: &mut Sim, host: &mut ScriptHost, t: f64) {
    while sim.world.now() < t {
        assert!(sim.world.is_running());
        let step = sim.step(&[], host);
        assert!(step.script_error.is_none(), "{:?}", step.script_error);
        sim.drain_events();
    }
}

fn equip(sim: &mut Sim, slot: Slot, job: Option<u8>) {
    sim.world.apply_command(
        &sim.defs,
        &PlayerCommand {
            slot,
            kind: CommandKind::SetJob(job),
        },
    );
}

#[test]
fn quaga_replay_uses_the_equipped_dark_knight_before_spending_the_opening_invuln() {
    let Some(pack) = pack() else { return };
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap();
    let mut cfg = RunConfig::new(
        RunMode::Phase {
            phase: "p2".into(),
            start: "quaga".into(),
        },
        "lpdu",
    );
    cfg.seed = 42;
    cfg.pilots[0] = Pilot::Human;
    cfg.options.insert(
        xivsim_sim_core::defs::EQUIPPED_JOBS.into(),
        OptionValue::Jobs([32, 0, 0, 0, 0, 0, 0, 0]),
    );
    let mut sim = Sim::start(Arc::new(pack.run_defs("lpdu").unwrap()), cfg, &mut host).unwrap();
    advance(&mut sim, &mut host, 77.8);
    assert!(sim.world.action_ready(&sim.defs, Slot::T1, "living_dead"));
    assert!(sim
        .world
        .tank_cues
        .iter()
        .any(|c| c.slot == Slot::T1 && matches!(c.order, TankOrder::Invuln(_))));
}

#[test]
fn current_tank_job_selects_both_actions_and_cannot_refresh_them() {
    let Some(pack) = pack() else { return };
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap();
    let mut sim = start(
        &pack,
        RunMode::Phase {
            phase: "intermission".into(),
            start: "pull".into(),
        },
        &mut host,
    );
    advance(&mut sim, &mut host, 25.25);
    let initial = sim.snapshot();
    let kits = [
        (19, "hallowed_ground", "last_bastion", 30, 199),
        (21, "holmgang", "land_waker", 43, 4240),
        (32, "living_dead", "dark_force", 3638, 4241),
        (37, "superbolide", "gunmetal_soul", 16152, 17105),
    ];
    for seat in TANKS {
        for (row, inv, lb, inv_id, lb_id) in kits {
            sim.restore(initial.clone());
            equip(&mut sim, seat, Some(row));
            assert!(
                sim.world.personal_jobs.is_empty(),
                "a bot cannot send a job change"
            );
            sim.world.set_pilot(seat, Pilot::Human);
            equip(&mut sim, seat, Some(row));
            equip(&mut sim, seat, Some(42));
            assert_eq!(sim.view().personal_jobs.get(&seat), Some(&row));
            let other = if seat == Slot::T1 { Slot::T2 } else { Slot::T1 };
            assert_ne!(sim.defs.job_for(other, &sim.world.personal_jobs), Some(row));
            for (id, inv_key, lb_key, _, _) in kits {
                for key in [inv_key, lb_key] {
                    assert_eq!(sim.world.has_action(&sim.defs, seat, key), row == id);
                    assert_eq!(sim.world.action_ready(&sim.defs, seat, key), row == id);
                }
            }
            for action in [inv_id, lb_id] {
                sim.world.apply_command(
                    &sim.defs,
                    &PlayerCommand {
                        slot: seat,
                        kind: CommandKind::UseAction {
                            action,
                            target: None,
                        },
                    },
                );
            }
            assert!(sim.world.invulnerable(seat), "{inv}");
            let effects: Vec<_> = sim
                .drain_events()
                .into_iter()
                .filter_map(|ev| match ev.ev {
                    SimEvent::ActionEffect {
                        src: EntityRef::Player(slot),
                        aid,
                        ..
                    } if slot == seat => Some(aid),
                    _ => None,
                })
                .collect();
            assert_eq!(effects, [inv_id, lb_id], "{inv} {lb}");
            for (id, inv_key, lb_key, _, _) in kits {
                equip(&mut sim, seat, Some(id));
                assert!(!sim.world.action_ready(&sim.defs, seat, inv_key));
                assert!(!sim.world.action_ready(&sim.defs, seat, lb_key));
                assert!(!sim.world.action_ready(&sim.defs, other, lb_key));
            }
            sim.world.set_pilot(seat, Pilot::Bot);
            assert!(sim.view().personal_jobs.is_empty());
            assert!(!sim.world.action_ready(
                &sim.defs,
                seat,
                if seat == Slot::T1 {
                    "holmgang"
                } else {
                    "hallowed_ground"
                }
            ));
        }
    }
}

#[test]
fn dps_get_their_own_anti_knockback_and_meteor_lb_even_in_a_flex_slot() {
    let Some(pack) = pack() else { return };
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap();
    let mut sim = start(&pack, RunMode::FullPull, &mut host);
    let players = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs/dsr/players");
    for slot in Slot::ALL {
        let name = match slot {
            Slot::T1 => "mt",
            Slot::T2 => "ot",
            _ => slot.key(),
        };
        let model: serde_json::Value =
            serde_json::from_slice(&std::fs::read(players.join(format!("{name}.json"))).unwrap())
                .unwrap();
        let job = model["job"].as_str().unwrap();
        assert_eq!(
            pack.party_roles[slot.key()].job.as_deref(),
            Some(job),
            "{name}"
        );
    }
    for slot in [Slot::M1, Slot::M2, Slot::R1, Slot::R2] {
        let mage = matches!(slot, Slot::M2 | Slot::R2);
        assert_eq!(sim.world.has_action(&sim.defs, slot, "starstorm"), mage);
        sim.world.set_pilot(slot, Pilot::Human);
        for job in [25, 27, 35, 42, 20, 22, 23, 30, 31, 34, 38, 39, 41] {
            equip(&mut sim, slot, Some(job));
            let caster = matches!(job, 25 | 27 | 35 | 42);
            for (key, active) in [
                ("surecast", caster),
                ("starstorm", caster),
                ("arms_length", !caster),
                ("holmgang", false),
            ] {
                assert_eq!(
                    sim.world.has_action(&sim.defs, slot, key),
                    active,
                    "{slot:?} {job}: {key}"
                );
            }
        }
        equip(&mut sim, slot, None);
        assert_eq!(sim.world.has_action(&sim.defs, slot, "starstorm"), mage);
    }
}

#[test]
fn all_twelve_pairs_follow_the_sheet_across_the_checkpoint_and_recasts() {
    let Some(pack) = pack() else { return };
    let factory = PackFactory {
        pack: Arc::new(pack),
    };
    let pairs = factory.pack.tank_pairs();
    assert_eq!(pairs.len(), 12);
    assert_eq!(pairs[0], ["WAR", "PLD"]);
    for mt in 0..4 {
        for ot in 0..4 {
            if mt == ot {
                continue;
            }
            let jobs = [JOBS[mt], JOBS[ot]];
            let mut req = RunRequest::new("dsr", RunMode::FullPull, "lpdu");
            let pair = jobs.map(|(job, _)| job.to_owned());
            assert!(pairs.contains(&pair));
            if let Some(jobs) = factory.pack.party_option(Some(&pair), None).unwrap() {
                req.options.insert(PARTY_JOBS.into(), jobs);
            }
            let mut run = factory.build(&req).unwrap();
            let mut cfg = RunConfig::new(RunMode::FullPull, "lpdu");
            cfg.seed = 42;
            cfg.options = req.options;
            let mut sim = Sim::start(run.defs, cfg, run.scripts.as_mut()).unwrap();
            for (s, (_, aid)) in TANKS.into_iter().zip(jobs) {
                let invulns: Vec<_> = sim
                    .defs
                    .actions
                    .iter()
                    .filter(|a| {
                        a.effect == ActionEffectKind::Invulnerability
                            && sim.world.has_action(&sim.defs, s, &a.key)
                    })
                    .map(|a| a.id)
                    .collect();
                assert_eq!(invulns, [aid], "{jobs:?} {s:?}");
            }
            let war = jobs.iter().position(|&(job, _)| job == "WAR");
            let mut invulns = Vec::new();
            let mut heels = Vec::new();
            let mut slashes = Vec::new();
            let mut p7 = Vec::new();
            let mut tethers = 0;
            let mut cauterizes = 0;
            let mut last_akh = 0;
            let defs = sim.defs.clone();
            for _ in 0..80_000 {
                let phase = defs.phases[sim.world.clock.phase as usize].id.as_str();
                let step = sim.step(&[], run.scripts.as_mut());
                assert!(
                    step.script_error.is_none(),
                    "{jobs:?}: {:?}",
                    step.script_error
                );
                for event in sim.drain_events() {
                    let t = event.t();
                    let SimEvent::ActionEffect {
                        src, aid, targets, ..
                    } = event.ev
                    else {
                        continue;
                    };
                    if let EntityRef::Player(slot) = src {
                        if JOBS.iter().any(|j| j.1 == aid) {
                            assert_eq!(aid, jobs[slot.index()].1);
                            assert!(sim.world.tank_cues.iter().any(|c| c.slot == slot && matches!(c.order, TankOrder::Invuln(_))
                                && c.at + 1 == sim.world.clock.run_tick), "{jobs:?} {phase} {t}: missing matching cue for {slot:?} at {} in {:?}", sim.world.clock.run_tick, sim.world.tank_cues);
                            invulns.push((phase, slot));
                        }
                        if phase == "p7" && matches!(aid, 7533 | 7537) {
                            p7.push((slot, aid));
                        }
                    }
                    match aid {
                        25543 => heels.push(targets[0]),
                        25541 => {
                            slashes.push(targets[0]);
                            if phase == "p2" && (war.is_some() == (t < 20.0))
                                || phase == "p5" && t < 80. && war.is_some()
                            {
                                let EntityRef::Player(tank) = targets[0] else {
                                    panic!()
                                };
                                assert!(
                                    sim.world.invulnerable(tank),
                                    "{jobs:?} {phase} {t}: cleave outside invuln"
                                );
                            }
                        }
                        26396 => {
                            assert_eq!(
                                targets.len(),
                                if war.is_some() { 2 } else { 1 },
                                "{jobs:?} {t} {targets:?}"
                            );
                            assert_eq!(targets[0], EntityRef::Player(TANKS[tethers]));
                            tethers += 1;
                        }
                        27966 | 27967 if phase == "p6" && t > 151.0 => {
                            cauterizes += 1;
                            assert!(
                                TANKS.into_iter().all(|s| sim.world.invulnerable(s)),
                                "{jobs:?} {t}"
                            );
                        }
                        29454 | 28055 if phase == "p7" && t > 190.0 => {
                            last_akh += 1;
                            if let Some(i) = war {
                                assert!(targets.contains(&EntityRef::Player(TANKS[i])));
                                assert!(
                                    sim.world.invulnerable(TANKS[i]),
                                    "{jobs:?} {t}: missed Akh Morn"
                                );
                            }
                        }
                        _ => {}
                    }
                }
                if step.ended {
                    break;
                }
            }
            assert_eq!(
                sim.world.run_state,
                RunState::Ended { clean: true },
                "{jobs:?}: {:?}",
                sim.world.fails
            );
            assert_eq!(tethers, 2);
            assert_eq!(cauterizes, 2);
            assert_eq!(last_akh, 7);
            let mut expected = vec![
                ("p1", Slot::T1),
                ("p1", Slot::T2),
                ("p2", TANKS[war.unwrap_or(0)]),
            ];
            if war.is_some() {
                expected.push(("p3", Slot::T1));
            }
            expected.push(("p3", Slot::T2));
            if let Some(i) = war {
                expected.push(("p5", TANKS[i]));
            }
            expected.extend([("p6", Slot::T1), ("p6", Slot::T2)]);
            if let Some(i) = war {
                expected.push(("p7", TANKS[i]));
            }
            assert_eq!(invulns, expected, "{jobs:?}");
            let tank = |i: usize| EntityRef::Player(TANKS[i]);
            let first = usize::from(mt > ot);
            let second = if war.is_none() && [mt, ot].contains(&1) {
                first
            } else {
                1 - first
            };
            assert_eq!(
                heels,
                [tank(war.map_or(0, |i| 1 - i)), tank(first), tank(second)],
                "{jobs:?}"
            );
            let busters = [
                war.unwrap_or(0),
                war.unwrap_or(0),
                war.unwrap_or(1 - first),
                1 - second,
            ];
            assert_eq!(slashes, busters.map(|i| [tank(i); 3]).concat(), "{jobs:?}");
            let mut opening = vec![(Slot::T1, 7533), (Slot::T2, 7537)];
            opening.extend((1..=7).map(|i| (TANKS[i % 2], 7533)));
            assert_eq!(p7, opening, "{jobs:?}");
        }
    }
}

#[test]
fn session_refuses_duplicate_unknown_or_invalid_tank_jobs() {
    let Some(pack) = pack() else { return };
    let factory = PackFactory {
        pack: Arc::new(pack),
    };
    for jobs in [
        OptionValue::Jobs([21, 21, 33, 40, 41, 42, 31, 25]),
        OptionValue::Jobs([32, 35, 33, 40, 41, 42, 31, 25]),
        OptionValue::Jobs([21, 19, 33, 40, 22, 22, 31, 25]),
        OptionValue::Jobs([21, 19, 33, 40, 22, 255, 31, 25]),
        OptionValue::Bool(true),
    ] {
        let mut req = RunRequest::new("dsr", RunMode::FullPull, "lpdu");
        req.options.insert(PARTY_JOBS.into(), jobs);
        assert!(factory.build(&req).is_err());
    }
}

#[test]
fn p3_keeps_each_tether_on_its_tank_across_tower_patterns() {
    let Some(pack) = pack() else { return };
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap();
    for jobs in [["WAR", "GNB"], ["DRK", "PLD"]] {
        let mut defs = pack.run_defs("lpdu").unwrap();
        let option = pack
            .party_option(Some(&jobs.map(String::from)), None)
            .unwrap()
            .unwrap();
        pack.apply_jobs(&mut defs, Some(&option)).unwrap();
        let defs = Arc::new(defs);
        for seed in 0..48 {
            let mode = RunMode::Mechanic {
                phase: "p3".into(),
                mechanic: "towers4".into(),
            };
            let mut cfg = RunConfig::new(mode, "lpdu");
            cfg.seed = seed;
            cfg.options.insert(PARTY_JOBS.into(), option.clone());
            let mut sim = Sim::start(defs.clone(), cfg, &mut host).unwrap();
            let mut hits = vec![];
            let mut last_holders = std::collections::HashMap::new();
            while sim.world.now() < 84.2 && sim.world.is_running() {
                let step = sim.step(&[], &mut host);
                assert!(step.script_error.is_none(), "{:?}", step.script_error);
                let mut links = sim.world.tethers.iter().filter(|t| t.tether == 84);
                if let (Some(boss), Some(drake)) = (links.next(), links.next()) {
                    assert_ne!(boss.tgt, drake.tgt, "two links on one player at {}s, seed {seed}", sim.world.now());
                    last_holders.insert(boss.src, boss.tgt);
                    last_holders.insert(drake.src, drake.tgt);
                }
                for event in sim.drain_events() {
                    if let SimEvent::ActionEffect {
                        aid: 26396,
                        src,
                        targets,
                        ..
                    } = event.ev
                    {
                        assert_eq!(
                            targets.len(),
                            if jobs[0] == "WAR" { 2 } else { 1 },
                            "{jobs:?}, seed {seed}: {targets:?}"
                        );
                        assert_eq!(last_holders.remove(&src), Some(targets[0]), "{jobs:?}, seed {seed}");
                        hits.push(targets[0]);
                    }
                }
            }
            // Either tank can have intercepted the first beam while crossing.
            assert_eq!(hits.len(), 2);
            assert!(last_holders.is_empty());
            for tank in TANKS {
                assert!(hits.contains(&EntityRef::Player(tank)), "{jobs:?}, seed {seed}: {hits:?}");
            }
            assert_eq!(
                sim.world.fail_count, 0,
                "{jobs:?}, seed {seed}: {:?}",
                sim.world.fails
            );
        }
    }
}

#[test]
fn fast_human_swap_is_not_reversed_and_rewinding_restores_the_countdown() {
    let Some(pack) = pack() else { return };
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap();
    let mode = RunMode::Mechanic {
        phase: "p7".into(),
        mechanic: "akh1".into(),
    };
    let mut sim = start(&pack, mode, &mut host);
    sim.world.set_pilot(Slot::T2, Pilot::Human);
    let before = sim.snapshot();
    let boss = sim.world.npc_id("thordan").unwrap();
    let view = sim.view();
    assert!(view
        .tank_cues
        .iter()
        .any(|c| c.slot == Slot::T2 && c.order == TankOrder::SwapIn(boss) && c.at > view.run_tick));
    advance(&mut sim, &mut host, 25.35);
    let cmd = PlayerCommand {
        slot: Slot::T2,
        kind: CommandKind::UseAction {
            action: 7533,
            target: Some(EntityRef::Npc(boss)),
        },
    };
    sim.step(&[cmd], &mut host);
    advance(&mut sim, &mut host, 26.0);
    assert_eq!(sim.world.npc(boss).unwrap().aggro, Some(Slot::T2));
    sim.restore(before);
    assert_eq!(sim.view(), view);
    advance(&mut sim, &mut host, 26.0);
    assert_eq!(
        sim.world.npc(boss).unwrap().aggro,
        Some(Slot::T1),
        "human has not provoked"
    );
    advance(&mut sim, &mut host, 30.0);
    assert!(sim.view().tank_cues.is_empty());
}

#[test]
fn missing_the_first_p5_holmgang_is_not_hidden_by_a_bot_swap() {
    let Some(pack) = pack() else { return };
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap();
    let mut sim = start(
        &pack,
        RunMode::Mechanic {
            phase: "p5".into(),
            mechanic: "quaga_heel".into(),
        },
        &mut host,
    );
    advance(&mut sim, &mut host, 68.0);
    sim.world.set_pilot(Slot::T1, Pilot::Human);
    assert!(sim
        .view()
        .tank_cues
        .iter()
        .any(|c| c.slot == Slot::T1 && matches!(c.order, TankOrder::Invuln(_))));
    let snap = sim.snapshot();
    advance(&mut sim, &mut host, 75.0);
    assert!(sim.world.player(Slot::T1).dead);
    sim.restore(snap);
    advance(&mut sim, &mut host, 70.5);
    sim.step(
        &[PlayerCommand {
            slot: Slot::T1,
            kind: CommandKind::UseAction {
                action: 43,
                target: None,
            },
        }],
        &mut host,
    );
    advance(&mut sim, &mut host, 79.0);
    assert_eq!(sim.world.fail_count, 0);
    assert!(!sim.world.player(Slot::T1).dead);
}
