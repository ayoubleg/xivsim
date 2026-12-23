//! The Incarnation dragons are visible corpses that carry the opening links.
//! Their retirement must leave Thordan's fight and later practice starts intact.

use std::{path::PathBuf, sync::Arc};
use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{EntityRef, RunConfig, RunMode, Sim, SimEvent, Slot};
use xivsim_sim_script::ScriptHost;

const DRAGONS: [(&str, u32); 2] = [("darkscalevisual", 12647), ("vidofnirvisual", 12648)];
const INCARNATION_LINK: u32 = 165;
const INCARNATION: u32 = 27526;
const DRAGONS_EYE: u32 = 27527;
const AUTO_ATTACK: u32 = 25531;
const KNIGHTS_OF_THE_ROUND: u32 = 25581;
const WRATH: u32 = 27529;

#[test]
fn p5_incarnation_dragons_retire_without_changing_the_opening() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common")))
        .load()
        .unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));
    let config = |start: &str| {
        let mut cfg = RunConfig::new(
            RunMode::Phase {
                phase: "p5".into(),
                start: start.into(),
            },
            "lpdu",
        );
        cfg.seed = 42;
        cfg
    };

    let mut sim = Sim::start(defs.clone(), config("pull"), &mut host).unwrap();
    let boss = sim.world.npc_id("thordan").unwrap();
    let dragons = DRAGONS.map(|(key, oid)| {
        let id = sim.world.npc_id(key).expect("opening dragon is missing");
        let npc = sim.world.npc(id).unwrap();
        assert_eq!(npc.oid, oid, "{key} must have its own Incarnation model");
        (id, npc.pos)
    });
    assert_ne!(dragons[0].0, dragons[1].0);
    assert_ne!(dragons[0].1, dragons[1].1);
    let is_dragon = |id| dragons.iter().position(|&(dragon, _)| id == dragon);
    let mut deaths = [0; 2];
    for event in sim.drain_events() {
        if let SimEvent::NpcFx { id, fx, step: 0 } = event.ev {
            if let Some(i) = is_dragon(id).filter(|_| fx == "die") {
                deaths[i] += 1;
            }
        }
    }
    assert_eq!(
        deaths, [1; 2],
        "each dragon starts in the death presentation state"
    );

    let mut incarnation = None;
    let mut eye_cast = None;
    let mut eye_hit = None;
    let mut first_auto = None;
    let mut knights = None;
    let mut wrath = None;
    let mut linked = [None; 2];
    let mut unlinked = [None; 2];
    let mut removed = [None; 2];

    for _ in 0..1_800 {
        let step = sim.step(&[], &mut host);
        assert!(step.script_error.is_none(), "{:?}", step.script_error);
        for event in sim.drain_events() {
            let tick = event.phase_tick;
            match event.ev {
                SimEvent::TetherCreated {
                    tether: INCARNATION_LINK,
                    src: EntityRef::Npc(id),
                    tgt,
                } => {
                    let i = is_dragon(id).expect("Incarnation link starts at an opening dragon");
                    assert_eq!(tgt, EntityRef::Npc(boss));
                    assert!(linked[i].replace(tick).is_none());
                }
                SimEvent::TetherRemoved {
                    src: EntityRef::Npc(id),
                    tgt,
                } => {
                    if let Some(i) = is_dragon(id) {
                        assert_eq!(tgt, Some(EntityRef::Npc(boss)));
                        assert!(unlinked[i].replace(tick).is_none());
                    }
                }
                SimEvent::NpcRemoved { id } => {
                    if let Some(i) = is_dragon(id) {
                        assert_eq!(
                            unlinked[i],
                            Some(tick),
                            "unlink the dragon before removing it"
                        );
                        assert!(removed[i].replace(tick).is_none());
                    }
                }
                SimEvent::CastStarted {
                    src: EntityRef::Npc(id),
                    aid,
                    ..
                } if id == boss => match aid {
                    INCARNATION => incarnation = Some(tick),
                    DRAGONS_EYE => eye_cast = Some(tick),
                    WRATH => wrath = Some(tick),
                    _ => {}
                },
                SimEvent::ActionEffect {
                    src: EntityRef::Npc(id),
                    aid,
                    targets,
                    ..
                } if id == boss => match aid {
                    DRAGONS_EYE => eye_hit = Some(tick),
                    AUTO_ATTACK if first_auto.is_none() => {
                        assert_eq!(targets, [EntityRef::Player(Slot::T1)]);
                        first_auto = Some(tick);
                    }
                    KNIGHTS_OF_THE_ROUND => knights = Some(tick),
                    _ => {}
                },
                _ => {}
            }
        }

        for (i, &(id, start)) in dragons.iter().enumerate() {
            if removed[i].is_some() {
                assert!(sim.world.npc(id).is_none());
            } else {
                let npc = sim
                    .world
                    .npc(id)
                    .expect("opening dragon vanished without retirement");
                assert!(
                    npc.visible && !npc.targetable,
                    "{} must remain visible and untargetable",
                    npc.key
                );
                assert_eq!(npc.pos, start, "{} moved", npc.key);
                assert_eq!(npc.aggro, None, "{} acquired aggro", npc.key);
            }
            let links = sim
                .world
                .tethers
                .iter()
                .filter(|t| t.src == EntityRef::Npc(id));
            assert_eq!(
                links.count(),
                usize::from(linked[i].is_some() && removed[i].is_none())
            );
        }
        if incarnation.is_some() && first_auto.is_none() {
            assert_eq!(sim.world.npc(boss).unwrap().aggro, Some(Slot::T1));
        }
        if wrath.is_some() || step.ended {
            break;
        }
    }

    let incarnation = incarnation.expect("Thordan casts Incarnation");
    assert_eq!(linked, [Some(incarnation); 2]);
    let retired = removed[0].expect("the opening dragons retire");
    assert_eq!(removed, [Some(retired); 2]);
    let events = [
        incarnation,
        eye_cast.unwrap(),
        retired,
        eye_hit.unwrap(),
        first_auto.unwrap(),
        knights.unwrap(),
        wrath.unwrap(),
    ];
    assert!(
        events.windows(2).all(|pair| pair[0] < pair[1]),
        "opening event order: {events:?}"
    );

    let mut late = Sim::start(defs, config("wrath"), &mut host).unwrap();
    let boss = late.world.npc_id("thordan").unwrap();
    let mut late_wrath = None;
    for _ in 0..120 {
        for (key, _) in DRAGONS {
            assert!(late.world.npc_id(key).is_none(), "late start kept {key}");
        }
        assert!(late
            .world
            .tethers
            .iter()
            .all(|t| t.tether != INCARNATION_LINK));
        assert_eq!(late.world.npc(boss).unwrap().aggro, Some(Slot::T1));
        let step = late.step(&[], &mut host);
        assert!(step.script_error.is_none(), "{:?}", step.script_error);
        for event in late.drain_events() {
            if let SimEvent::CastStarted {
                src: EntityRef::Npc(id),
                aid,
                ..
            } = event.ev
            {
                assert!(
                    !matches!(aid, INCARNATION | DRAGONS_EYE),
                    "late start replayed an opening cast"
                );
                if id == boss && aid == WRATH {
                    late_wrath = Some(event.phase_tick);
                }
            }
        }
        if late_wrath.is_some() || step.ended {
            break;
        }
    }
    assert_eq!(
        late_wrath, wrath,
        "Wrath begins at the same tick from either start"
    );
}
