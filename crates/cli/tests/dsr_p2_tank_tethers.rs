//! Holy Shield Bash in Strength of the Ward. Each tank takes one knight's
//! tether, crosses with the other tank, and takes the original buster alone.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc};
use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{
    geom::segment_distance, ChoiceSetting, EntityRef, RunConfig, RunMode, Sim, SimEvent, Slot, Vec2,
};
use xivsim_sim_script::ScriptHost;

const KNIGHTS: [&str; 2] = ["adelphel", "janlenoux"];
const TANKS: [Slot; 2] = [Slot::T1, Slot::T2];
const TETHER: u32 = 84;
const BASH: u32 = 25297;
const BLADEDANCE: u32 = 25299;
const INTERCEPTION_RADIUS: f64 = 1.5;
const MIN_BASH_LENGTH: f64 = 20.0;

#[test]
fn p2_tanks_cross_without_trading_tethers_and_take_one_buster_each() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common")))
        .load()
        .unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));

    for bearing in 0..8u32 {
        for pair in 0..6u32 {
            // Cross every ordered tether pair with every orientation. Rotate the
            // other choices so all 20 defamation trios and all three stack
            // targets appear without multiplying equivalent stack geometry.
            let defam = (bearing * 6 + pair) % 20;
            let stack = (bearing + pair) % 3;
            let case =
                format!("bearing {bearing}, pair {pair}, defamations {defam}, stack {stack}");
            let mut cfg = RunConfig::new(
                RunMode::Mechanic {
                    phase: "p2".into(),
                    mechanic: "strength".into(),
                },
                "lpdu",
            );
            cfg.seed = 42;
            for (key, index) in [
                ("p2_thordan_bearing", bearing),
                ("p2_bash_holders", pair),
                ("p2_defamations", defam),
                ("p2_stack_target", stack),
            ] {
                cfg.choices.insert(key.into(), ChoiceSetting::Fixed(index));
            }
            let mut sim = Sim::start(defs.clone(), cfg, &mut host).unwrap();
            let mut initial: [Option<Slot>; 2] = [None; 2];
            let mut intercepted = [false; 2];
            let mut crossed_other_beam = [false; 2];
            let mut bashes = [0; 2];
            let mut blades = BTreeMap::<u64, [u32; 2]>::new();

            // The mechanic starts at 24.95 s. Check every live tick through
            // the four Bladedance volleys (last at 63.66 s).
            for _ in 0..2_500 {
                let before = Slot::ALL.map(|s| sim.world.player(s).pos);
                let knight_before = KNIGHTS.map(|k| sim.world.npc_by_key(k).map(|n| n.pos));
                let step = sim.step(&[], &mut host);
                assert!(
                    step.script_error.is_none(),
                    "{case}: {:?}",
                    step.script_error
                );
                let sources = KNIGHTS.map(|k| sim.world.npc_id(k).map(EntityRef::Npc));
                let knight = |src| sources.iter().position(|&s| s == Some(src));

                for event in sim.drain_events() {
                    let at = event.t();
                    match event.ev {
                        SimEvent::TetherCreated {
                            tether: TETHER,
                            src,
                            tgt: EntityRef::Player(holder),
                        } => {
                            let Some(i) = knight(src) else { continue };
                            if let Some(first) = initial[i] {
                                assert_eq!(
                                    holder, TANKS[i],
                                    "{case} at {at}: {} changed to the wrong holder",
                                    KNIGHTS[i]
                                );
                                assert!(
                                    !intercepted[i],
                                    "{case} at {at}: {} tether was taken twice",
                                    KNIGHTS[i]
                                );
                                let source = knight_before[i]
                                    .expect("the tether source exists before interception");
                                let holder_at = before[first.index()];
                                let tank_at = before[holder.index()];
                                let distance = segment_distance(source, holder_at, tank_at);
                                assert!(distance <= INTERCEPTION_RADIUS + 0.02,
                                    "{case} at {at}: {holder:?} was {distance:.3} from {}'s original link", KNIGHTS[i]);
                                assert!(
                                    tank_at.distance(source) < holder_at.distance(source),
                                    "{case} at {at}: {holder:?} was behind the initial holder"
                                );
                                intercepted[i] = true;
                            } else {
                                assert!(
                                    !TANKS.contains(&holder),
                                    "{case} at {at}: {} started on a tank",
                                    KNIGHTS[i]
                                );
                                assert_ne!(
                                    initial[1 - i],
                                    Some(holder),
                                    "{case} at {at}: the knights shared an initial holder"
                                );
                                initial[i] = Some(holder);
                            }
                        }
                        SimEvent::ActionEffect {
                            src,
                            aid: BASH,
                            targets,
                            ..
                        } => {
                            let i = knight(src)
                                .expect("Holy Shield Bash comes from one of the knights");
                            assert!(
                                intercepted[i],
                                "{case} at {at}: no interception for {}",
                                KNIGHTS[i]
                            );
                            assert_eq!(
                                targets,
                                [EntityRef::Player(TANKS[i])],
                                "{case} at {at}: wrong Bash victim"
                            );
                            let source = knight_before[i].expect("the knight exists before Bash");
                            let length = before[TANKS[i].index()].distance(source);
                            assert!(
                                length >= MIN_BASH_LENGTH,
                                "{case} at {at}: {} Bash stretched only {length:.3}",
                                KNIGHTS[i]
                            );
                            // Compare the actual segments immediately before either knight charges.
                            if bashes == [0, 0] {
                                let [a, b] = knight_before.map(Option::unwrap);
                                let [c, d] = TANKS.map(|s| before[s.index()]);
                                let side = |u: Vec2, v: Vec2, p: Vec2| {
                                    (v.x - u.x) * (p.z - u.z) - (v.z - u.z) * (p.x - u.x)
                                };
                                assert!(
                                    side(a, c, b) * side(a, c, d) < 0.0
                                        && side(b, d, a) * side(b, d, c) < 0.0,
                                    "{case}: Bash tethers did not form an X"
                                );
                            }
                            bashes[i] += 1;
                        }
                        SimEvent::ActionEffect {
                            aid: BLADEDANCE,
                            targets,
                            ..
                        } => {
                            let [EntityRef::Player(victim)] = targets.as_slice() else {
                                panic!("{case} at {at}: Bladedance hit {targets:?}");
                            };
                            let i = TANKS.iter().position(|t| t == victim).unwrap_or_else(|| {
                                panic!("{case} at {at}: Bladedance hit {victim:?}")
                            });
                            blades.entry(event.phase_tick).or_default()[i] += 1;
                        }
                        _ => {}
                    }
                }

                let positions = TANKS.map(|s| sim.world.player(s).pos);
                for i in 0..2 {
                    if !intercepted[i] || bashes[i] != 0 {
                        continue;
                    }
                    let at = sim.world.now();
                    assert!(
                        sim.world.tethers.iter().any(|t| t.tether == TETHER
                            && Some(t.src) == sources[i]
                            && t.tgt == EntityRef::Player(TANKS[i])),
                        "{case} at {at}: {:?} lost its link before Bash",
                        TANKS[i]
                    );
                    if intercepted[1 - i] && bashes[1 - i] == 0 {
                        let other_source = sim.world.npc_by_key(KNIGHTS[1 - i]).unwrap().pos;
                        let clearance =
                            segment_distance(other_source, positions[1 - i], positions[i]);
                        // Exercise the pass radius for real. A holder is ineligible
                        // even when closer to the other paladin than its own tank.
                        crossed_other_beam[i] |= clearance <= INTERCEPTION_RADIUS
                            && positions[i].distance(positions[1 - i]) > 0.5
                            && positions[i].distance(other_source)
                                < positions[1 - i].distance(other_source);
                    }
                }
                if sim.world.now() >= 65.0 || step.ended {
                    break;
                }
            }

            assert_eq!(intercepted, [true; 2], "{case}");
            assert_eq!(crossed_other_beam, [true; 2], "{case}");
            assert_eq!(bashes, [1; 2], "{case}");
            assert_eq!(
                blades.values().copied().collect::<Vec<_>>(),
                vec![[1, 1]; 4],
                "{case}"
            );
        }
    }
}

#[test]
fn p2_human_tank_only_gets_bash_if_they_intercept() {
    use xivsim_sim_core::{CommandKind, Pilot, PlayerCommand};

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common")))
        .load()
        .unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));

    for intercept in [false, true] {
        let mut cfg = RunConfig::new(
            RunMode::Mechanic {
                phase: "p2".into(),
                mechanic: "strength".into(),
            },
            "lpdu",
        );
        cfg.seed = 42;
        cfg.pilots[Slot::T1.index()] = Pilot::Human;
        // Keep the idle player available through the mechanics before the grab.
        cfg.immortal_players = true;
        for key in ["p2_thordan_bearing", "p2_bash_holders", "p2_defamations", "p2_stack_target"] {
            cfg.choices.insert(key.into(), ChoiceSetting::Fixed(0));
        }
        let mut sim = Sim::start(defs.clone(), cfg, &mut host).unwrap();
        let mut holders: [Vec<Slot>; 2] = [Vec::new(), Vec::new()];
        let mut bashes: [Vec<Vec<EntityRef>>; 2] = [Vec::new(), Vec::new()];
        let mut wrong_bash_holder = 0;
        let mut ot_entered_other_beam = false;

        for _ in 0..2_500 {
            let positions = sim.world.positions();
            let guides = KNIGHTS.map(|key| sim.world.npc_by_key(key).map(|npc| npc.pos));
            if let (Some(source), Some(holder), Some(&Slot::T2)) =
                (guides[0], holders[0].last(), holders[1].last())
            {
                let holder = positions[holder.index()];
                let ot = positions[Slot::T2.index()];
                ot_entered_other_beam |= segment_distance(source, holder, ot) <= INTERCEPTION_RADIUS
                    && ot.distance(source) < holder.distance(source)
                    && ot.distance(holder) > 0.5;
            }
            let mut dir = Vec2::ZERO;
            // Cross the outstanding link only after the other tank already
            // owns one. Input travels through the same command path as a client.
            if intercept
                && !holders[0].is_empty()
                && !holders[0].contains(&Slot::T1)
                && holders[1].last() == Some(&Slot::T2)
            {
                let source = guides[0].expect("Adelphel is visible while his tether is live");
                let holder = positions[holders[0].last().unwrap().index()];
                let crossing = source + (holder - source) * 0.45;
                dir = (crossing - positions[Slot::T1.index()]).normalized();
            }
            let step = sim.step(
                &[PlayerCommand {
                    slot: Slot::T1,
                    kind: CommandKind::Move { dir },
                }],
                &mut host,
            );
            assert!(step.script_error.is_none(), "{:?}", step.script_error);
            let sources = KNIGHTS.map(|key| sim.world.npc_id(key).map(EntityRef::Npc));
            let knight = |src| sources.iter().position(|&id| id == Some(src));
            for event in sim.drain_events() {
                match event.ev {
                    SimEvent::TetherCreated {
                        tether: TETHER,
                        src,
                        tgt: EntityRef::Player(seat),
                    } => {
                        let Some(i) = knight(src) else { continue };
                        if let Some(&previous) = holders[i].last() {
                            let source = guides[i].expect("the knight exists before interception");
                            let holder = positions[previous.index()];
                            let interceptor = positions[seat.index()];
                            assert!(
                                segment_distance(source, holder, interceptor) <= INTERCEPTION_RADIUS + 0.02,
                                "{seat:?} took {}'s link without crossing it", KNIGHTS[i]
                            );
                            assert!(interceptor.distance(source) < holder.distance(source));
                            assert!(interceptor.distance(holder) > 0.5);
                            assert_ne!(holders[1 - i].last(), Some(&seat), "a player must not take a second link");
                        }
                        if seat == Slot::T1 {
                            assert!(intercept && i == 0 && holders[1].last() == Some(&Slot::T2));
                        }
                        holders[i].push(seat);
                    }
                    SimEvent::ActionEffect { src, aid: BASH, targets, .. } => {
                        bashes[knight(src).expect("one Bash per knight")].push(targets);
                    }
                    SimEvent::Fail { text } if text.key == "dsr-p2-fail-bash-holder" => {
                        wrong_bash_holder += 1;
                    }
                    _ => {}
                }
            }
            if bashes.iter().all(|hits| !hits.is_empty()) || step.ended {
                break;
            }
        }

        let [adelphel, janlenoux] = &holders;
        assert_eq!(janlenoux.as_slice(), [Slot::R1, Slot::T2]);
        assert_eq!(bashes[1], [vec![EntityRef::Player(Slot::T2)]]);
        if intercept {
            assert_eq!(adelphel.as_slice(), [Slot::M2, Slot::T1]);
            assert_eq!(bashes[0], [vec![EntityRef::Player(Slot::T1)]]);
            assert_eq!(wrong_bash_holder, 0);
        } else {
            // R2 stacks with M2. T2 crosses Adelphel's beam while still holding Janlenoux's link.
            assert!(ot_entered_other_beam, "exercise the exclusive-link rule while MT misses");
            assert_eq!(adelphel.as_slice(), [Slot::M2]);
            assert_eq!(bashes[0], [vec![EntityRef::Player(Slot::M2)]]);
            assert_eq!(wrong_bash_holder, 1, "the party must be able to miss the interception");
        }
    }
}
