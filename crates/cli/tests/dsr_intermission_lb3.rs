use std::path::PathBuf;
use std::sync::Arc;

use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{
    ChoiceSetting, CommandKind, EntityRef, Pilot, PlayerCommand, RunConfig, RunMode, Sim, SimEvent,
    Slot, StampedEvent, Text, TICK_HZ,
};
use xivsim_sim_script::ScriptHost;

const LAND_WAKER: u32 = 4240;
const GUNMETAL_SOUL: u32 = 17105;
const SHOCKWAVE: u32 = 25315;
const SHOCKWAVE_MITIGATED: u32 = 25368;
const SPEAR_IMPACT: u32 = 25314;
const PIERCE: u32 = 26971;
const PIERCE_SUCCESS: u32 = 25367;

#[derive(Clone, Copy, Debug)]
struct TankJob {
    code: &'static str,
    action: &'static str,
    aid: u32,
    sid: u32,
}

const TANK_JOBS: [TankJob; 4] = [
    TankJob {
        code: "WAR",
        action: "land_waker",
        aid: LAND_WAKER,
        sid: 863,
    },
    TankJob {
        code: "DRK",
        action: "dark_force",
        aid: 4241,
        sid: 864,
    },
    TankJob {
        code: "PLD",
        action: "last_bastion",
        aid: 199,
        sid: 196,
    },
    TankJob {
        code: "GNB",
        action: "gunmetal_soul",
        aid: GUNMETAL_SOUL,
        sid: 1931,
    },
];
const DEFAULT_JOBS: [TankJob; 2] = [TANK_JOBS[0], TANK_JOBS[3]];
const TANK_SLOTS: [Slot; 2] = [Slot::T1, Slot::T2];

fn config(phase: &str, start: &str, enrage: u32) -> RunConfig {
    let mode = RunMode::Phase {
        phase: phase.into(),
        start: start.into(),
    };
    let mut cfg = RunConfig::new(mode, "lpdu");
    cfg.choices
        .insert("inter_enrage".into(), ChoiceSetting::Fixed(enrage));
    cfg
}

fn run(cfg: RunConfig, action: Option<PlayerCommand>) -> (Vec<StampedEvent>, Vec<f64>) {
    run_party(cfg, DEFAULT_JOBS, action.as_slice(), None)
}

fn run_party(
    cfg: RunConfig,
    jobs: [TankJob; 2],
    commands: &[PlayerCommand],
    dead_tank: Option<Slot>,
) -> (Vec<StampedEvent>, Vec<f64>) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    let mut pack = PackLoc::new(root.join("dsr"), Some(root.join("common")))
        .load()
        .expect("mount DSR pack");
    for (slot, job) in TANK_SLOTS.into_iter().zip(jobs) {
        pack.party_roles.get_mut(slot.key()).unwrap().job = Some(job.code.into());
    }
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));
    let rewind = matches!(&cfg.mode, RunMode::Phase { phase, .. } if phase == "intermission");
    let mut sim = Sim::start(defs, cfg, &mut host).unwrap();
    let mut events = sim.drain_events();
    let mut hp_samples = Vec::new();
    for _ in 0..(200 * TICK_HZ) {
        let tick = sim.world.clock.phase_tick;
        let input = if rewind && tick == u64::from(25 * TICK_HZ + TICK_HZ / 4) {
            for (slot, job) in TANK_SLOTS.into_iter().zip(jobs) {
                assert!(
                    sim.world.action_ready(&sim.defs, slot, job.action),
                    "{slot:?} {job:?}"
                );
                for other in TANK_JOBS {
                    assert_eq!(
                        sim.world.has_action(&sim.defs, slot, other.action),
                        other.aid == job.aid,
                        "{slot:?} {job:?}"
                    );
                }
            }
            if let Some(slot) = dead_tank {
                sim.world
                    .kill(slot, Text::key("tank-dead-before-limit-break"));
            }
            commands
        } else {
            &[]
        };
        let report = sim.step(input, &mut host);
        assert!(report.script_error.is_none(), "{:?}", report.script_error);
        events.extend(sim.drain_events());
        if [56, 60, 65].map(|s| s * u64::from(TICK_HZ)).contains(&tick) {
            if let Some(hp) = sim
                .world
                .npc_id("spear")
                .and_then(|id| sim.world.hp_pct(id))
            {
                hp_samples.push(hp);
            }
        }
        if report.ended {
            return (events, hp_samples);
        }
    }
    panic!("phase did not end");
}

fn actions(events: &[StampedEvent], action: u32) -> Vec<(f64, EntityRef)> {
    events
        .iter()
        .filter_map(|e| match e.ev {
            SimEvent::ActionEffect { src, aid, .. } if aid == action => Some((e.t(), src)),
            _ => None,
        })
        .collect()
}

fn tank_limit_breaks(events: &[StampedEvent]) -> Vec<(u32, f64, EntityRef)> {
    events
        .iter()
        .filter_map(|e| match e.ev {
            SimEvent::ActionEffect { src, aid, .. }
                if TANK_JOBS.iter().any(|job| job.aid == aid) =>
            {
                Some((aid, e.t(), src))
            }
            _ => None,
        })
        .collect()
}

fn status_targets(events: &[StampedEvent], status: u32) -> Vec<EntityRef> {
    events
        .iter()
        .filter_map(|e| match e.ev {
            SimEvent::StatusAdded { tgt, sid, .. } if sid == status => Some(tgt),
            _ => None,
        })
        .collect()
}

#[test]
fn rewind_tank_lb_priority_is_by_job_in_either_seat() {
    for (i, preferred) in TANK_JOBS.into_iter().enumerate() {
        for &lower in &TANK_JOBS[i + 1..] {
            for (jobs, caster) in [
                ([preferred, lower], Slot::T1),
                ([lower, preferred], Slot::T2),
            ] {
                let (events, _) = run_party(config("intermission", "pull", 0), jobs, &[], None);
                let [lb] = tank_limit_breaks(&events)[..] else {
                    panic!("expected one tank LB for {jobs:?}");
                };
                assert_eq!(
                    (lb.0, lb.2),
                    (preferred.aid, EntityRef::Player(caster)),
                    "{jobs:?}"
                );
                assert!((lb.1 - 25.8).abs() <= 0.05, "{jobs:?}: {lb:?}");
                assert_eq!(
                    status_targets(&events, preferred.sid),
                    Slot::ALL.map(EntityRef::Player),
                    "{jobs:?}"
                );
                assert_eq!(actions(&events, SHOCKWAVE_MITIGATED).len(), 27, "{jobs:?}");
            }
        }
    }
}

#[test]
fn rewind_tank_lb_falls_back_when_the_priority_tank_is_dead() {
    let jobs = [TANK_JOBS[3], TANK_JOBS[0]];
    let (events, _) = run_party(config("intermission", "pull", 0), jobs, &[], Some(Slot::T2));
    let [lb] = tank_limit_breaks(&events)[..] else {
        panic!("expected the surviving tank to use their LB");
    };
    assert_eq!((lb.0, lb.2), (GUNMETAL_SOUL, EntityRef::Player(Slot::T1)));
    assert!((lb.1 - 25.8).abs() <= 0.05);
    let targets = Slot::ALL
        .into_iter()
        .filter(|&slot| slot != Slot::T2)
        .map(EntityRef::Player)
        .collect::<Vec<_>>();
    assert_eq!(status_targets(&events, jobs[0].sid), targets);
    assert_eq!(actions(&events, SHOCKWAVE_MITIGATED).len(), 27);
}

#[test]
fn rewind_tank_lb_precedes_spear_impact_and_hp_falls_in_both_outcomes() {
    for (enrage, checkpoints) in [
        (0, &[100.0, 84.6, 66.0, 43.6, 20.5, 0.0][..]),
        (1, &[100.0, 84.0, 20.0][..]),
    ] {
        let (events, hp_samples) = run(config("intermission", "pull", enrage), None);
        let [lb] = actions(&events, LAND_WAKER)[..] else {
            panic!("expected one tank LB")
        };
        assert!((lb.0 - 25.8).abs() <= 0.05);
        assert_eq!(lb.1, EntityRef::Player(Slot::T1));
        assert!(actions(&events, GUNMETAL_SOUL).is_empty());
        assert!(lb.0 < actions(&events, SPEAR_IMPACT)[0].0);
        assert_eq!(actions(&events, SHOCKWAVE_MITIGATED).len(), 27);
        assert!(actions(&events, SHOCKWAVE).is_empty());
        assert_eq!(hp_samples.len(), 3);
        assert!(hp_samples.windows(2).all(|p| p[0] > p[1]), "{hp_samples:?}");

        let spear = events
            .iter()
            .find_map(|e| match e.ev {
                SimEvent::NpcSpawned { id, oid: 11810, .. } => Some(id),
                _ => None,
            })
            .expect("Spear of the Fury spawns");
        let logged_hp: Vec<_> = events
            .iter()
            .filter_map(|e| match e.ev {
                SimEvent::HpCheckpoint { id, pct } if id == spear => Some(pct),
                _ => None,
            })
            .collect();
        assert_eq!(logged_hp.as_slice(), checkpoints);
        assert_eq!(actions(&events, PIERCE).len(), enrage as usize);
        assert_eq!(
            actions(&events, PIERCE_SUCCESS).len(),
            (1 - enrage) as usize
        );
    }
}

#[test]
fn human_tanks_control_the_shared_limit_break() {
    for (jobs, seat) in [
        (DEFAULT_JOBS, Slot::T1),
        ([DEFAULT_JOBS[1], DEFAULT_JOBS[0]], Slot::T2),
    ] {
        let mut cfg = config("intermission", "pull", 0);
        cfg.pilots[seat.index()] = Pilot::Human;
        let (events, _) = run_party(cfg, jobs, &[], None);
        assert!(tank_limit_breaks(&events).is_empty());
        assert!(actions(&events, SHOCKWAVE_MITIGATED).is_empty());
        assert_eq!(actions(&events, SHOCKWAVE).len(), 27);
        let failures = events
            .iter()
            .filter(
                |e| matches!(&e.ev, SimEvent::Fail { text } if text.key == "dsr-inter-fail-tank-lb3"),
            )
            .collect::<Vec<_>>();
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].t(), actions(&events, SHOCKWAVE)[0].0);
    }

    let mut off_tank = config("intermission", "pull", 0);
    off_tank.pilots[Slot::T2.index()] = Pilot::Human;
    let command = PlayerCommand {
        slot: Slot::T2,
        kind: CommandKind::UseAction {
            action: GUNMETAL_SOUL,
            target: None,
        },
    };
    let (events, _) = run(off_tank, Some(command));
    assert_eq!(
        actions(&events, GUNMETAL_SOUL),
        [(25.25, EntityRef::Player(Slot::T2))]
    );
    assert!(actions(&events, LAND_WAKER).is_empty());
    assert_eq!(actions(&events, SHOCKWAVE_MITIGATED).len(), 27);
}

#[test]
fn simultaneous_human_tank_lbs_spend_a_single_charge() {
    let mut cfg = config("intermission", "pull", 0);
    let jobs = [TANK_JOBS[1], TANK_JOBS[2]];
    for slot in TANK_SLOTS {
        cfg.pilots[slot.index()] = Pilot::Human;
    }
    let commands = TANK_SLOTS
        .into_iter()
        .zip(jobs)
        .map(|(slot, job)| PlayerCommand {
            slot,
            kind: CommandKind::UseAction {
                action: job.aid,
                target: None,
            },
        })
        .collect::<Vec<_>>();
    let (events, _) = run_party(cfg, jobs, &commands, None);
    assert_eq!(tank_limit_breaks(&events).len(), 1);
    assert_eq!(actions(&events, SHOCKWAVE_MITIGATED).len(), 27);
}

#[test]
fn rewind_wings_checkpoint_retains_mitigation_from_its_warmup() {
    let (events, _) = run(config("intermission", "wings", 0), None);
    assert!(actions(&events, LAND_WAKER).is_empty());
    assert!(actions(&events, SHOCKWAVE).is_empty());
    assert_eq!(actions(&events, SHOCKWAVE_MITIGATED).len(), 23);
}

#[test]
fn p1_does_not_inherit_the_rewind_limit_break_or_spear_hp() {
    let (events, _) = run(config("p1", "intermission", 0), None);
    assert!(actions(&events, LAND_WAKER).is_empty());
    assert!(actions(&events, GUNMETAL_SOUL).is_empty());
    assert!(actions(&events, SHOCKWAVE_MITIGATED).is_empty());
    assert!(!actions(&events, SHOCKWAVE).is_empty());
    assert!(!events
        .iter()
        .any(|e| matches!(e.ev, SimEvent::HpCheckpoint { .. })));
}
