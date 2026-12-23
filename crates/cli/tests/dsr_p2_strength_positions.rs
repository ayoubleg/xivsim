//! Strength of the Ward steps 10–11, from the Skyward Leap markers to Dragon's Rage.

use std::{collections::BTreeSet, path::PathBuf, sync::Arc};
use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{
    geom::{bearing_dir, CENTER},
    ChoiceSetting, EntityRef, RunConfig, RunMode, Sim, SimEvent, Slot, Vec2,
};
use xivsim_sim_script::ScriptHost;

const LEAP_MARKER: u32 = 330;
const COLLAPSE: u32 = 25564;
const LEAP: u32 = 25565;
const RAGE_CAST: u32 = 25550;
const RAGE_HIT: u32 = 25551;
const TANKS: [Slot; 2] = [Slot::T1, Slot::T2];
const GUIDES: [&str; 2] = ["adelphel", "janlenoux"];
const DEFAMATIONS: &str = "p2_defamations";
const RANDOM_SEEDS: [u64; 3] = [7, 42, 137];

fn projection(p: Vec2, axis: Vec2) -> f64 {
    p.x * axis.x + p.z * axis.z
}

fn bit(slot: Slot) -> u8 {
    1 << slot.index()
}

#[test]
fn p2_strength_positions_follow_the_markers_and_rotate_with_thordan() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common")))
        .load()
        .unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let options = &pack.choice_info[DEFAMATIONS].items;
    assert_eq!(options.len(), 20);
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));

    for bearing in 0..8u32 {
        let axis = bearing_dir(f64::from(bearing) * 45.0);
        let side = bearing_dir(f64::from(bearing) * 45.0 + 90.0);
        let mut trios = BTreeSet::new();
        let forced = (0..20u32).map(|trio| (Some(trio), 42));
        let random = RANDOM_SEEDS.get(bearing as usize).map(|&seed| (None, seed));
        for (trio, seed) in forced.chain(random) {
            let case = format!("bearing {bearing}, defamation option {trio:?}, seed {seed}");
            let mut cfg = RunConfig::new(
                RunMode::Mechanic {
                    phase: "p2".into(),
                    mechanic: "strength".into(),
                },
                "lpdu",
            );
            cfg.seed = seed;
            cfg.choices
                .insert("p2_thordan_bearing".into(), ChoiceSetting::Fixed(bearing));
            if let Some(trio) = trio {
                cfg.choices
                    .insert(DEFAMATIONS.into(), ChoiceSetting::Fixed(trio));
                cfg.choices.insert(
                    "p2_stack_target".into(),
                    ChoiceSetting::Fixed((bearing + trio) % 3),
                );
            }
            let mut sim = Sim::start(defs.clone(), cfg, &mut host).unwrap();
            let mut marked = 0u8;
            let mut leaps = 0u8;
            let mut puddles = BTreeSet::new();
            let mut guide_check_at = None;
            let mut guides_checked = false;
            let mut rage_checked = false;

            for _ in 0..2_200 {
                let before = sim.world.positions();
                let step = sim.step(&[], &mut host);
                assert!(
                    step.script_error.is_none(),
                    "{case}: {:?}",
                    step.script_error
                );

                for event in sim.drain_events() {
                    let at = event.t();
                    match event.ev {
                        SimEvent::Headmarker {
                            tgt,
                            icon: LEAP_MARKER,
                        } => {
                            let EntityRef::Player(slot) = tgt else {
                                panic!("{case} at {at}: Leap marked an NPC");
                            };
                            assert!(!TANKS.contains(&slot), "{case} at {at}: marked a tank");
                            assert_eq!(marked & bit(slot), 0, "{case} at {at}: repeat marker");
                            marked |= bit(slot);
                        }
                        SimEvent::CastStarted { aid: COLLAPSE, .. } => {
                            assert_eq!(
                                marked.count_ones(),
                                3,
                                "{case} at {at}: markers before puddles"
                            );
                        }
                        SimEvent::CastStarted { aid: RAGE_CAST, .. } => {
                            // Let the tanks finish approaching their knights. They
                            // start the next movement about a second into this cast.
                            guide_check_at = Some(at + 0.9);
                        }
                        SimEvent::ActionEffect {
                            aid: COLLAPSE,
                            pos,
                            targets,
                            ..
                        } => {
                            let pos = pos.expect("Collapse has an explicit ground position");
                            let i = (0..8)
                                .find(|&i| {
                                    let rel = f64::from(i) * 45.0;
                                    let radius = if i % 2 == 0 { 9.0 } else { 18.0 };
                                    pos.distance(
                                        CENTER
                                            + bearing_dir(f64::from(bearing) * 45.0 + rel) * radius,
                                    ) < 0.05
                                })
                                .unwrap_or_else(|| {
                                    panic!("{case} at {at}: unexpected puddle at {pos:?}")
                                });
                            assert!(puddles.insert(i), "{case} at {at}: duplicate puddle {i}");
                            assert!(targets.is_empty(), "{case} at {at}: puddle hit {targets:?}");
                        }
                        SimEvent::ActionEffect {
                            aid: LEAP, targets, ..
                        } => {
                            let [EntityRef::Player(slot)] = targets.as_slice() else {
                                panic!("{case} at {at}: Leap targets {targets:?}");
                            };
                            assert_ne!(
                                marked & bit(*slot),
                                0,
                                "{case} at {at}: Leap hit an unmarked player"
                            );
                            assert_eq!(leaps & bit(*slot), 0, "{case} at {at}: repeated Leap");
                            leaps |= bit(*slot);
                        }
                        SimEvent::ActionEffect {
                            aid: RAGE_HIT,
                            targets,
                            ..
                        } => {
                            assert_eq!(puddles.len(), 8, "{case}: missing Collapse puddles");
                            assert_eq!(marked.count_ones(), 3, "{case}: missing Leap markers");
                            assert_eq!(leaps, marked, "{case}: missing Leap impacts");
                            let thordan = sim
                                .world
                                .npc_by_key("thordan")
                                .expect("Thordan at Rage")
                                .pos;
                            let expected: Vec<_> = Slot::ALL
                                .into_iter()
                                .filter(|&slot| marked & bit(slot) == 0)
                                .map(EntityRef::Player)
                                .collect();
                            assert_eq!(
                                targets.len(),
                                expected.len(),
                                "{case}: Rage targets {targets:?}"
                            );
                            assert!(
                                expected.iter().all(|target| targets.contains(target)),
                                "{case}: Rage targets {targets:?}"
                            );

                            let mut sectors = [0; 3];
                            for slot in Slot::ALL.into_iter().filter(|s| !TANKS.contains(s)) {
                                let pos = before[slot.index()];
                                if marked & bit(slot) == 0 {
                                    assert!(
                                        pos.distance(thordan) < 5.0,
                                        "{case}: {slot:?} did not stack under Thordan"
                                    );
                                } else {
                                    let offset = pos - CENTER;
                                    assert!(
                                        (18.5..=21.5).contains(&offset.length()),
                                        "{case}: {slot:?} did not spread at the wall"
                                    );
                                    let forward = projection(offset, axis);
                                    let lateral = projection(offset, side);
                                    if forward < -15.0 && lateral.abs() < 7.0 {
                                        sectors[1] += 1;
                                    } else if forward.abs() < 8.0 && lateral < -15.0 {
                                        sectors[0] += 1;
                                    } else if forward.abs() < 8.0 && lateral > 15.0 {
                                        sectors[2] += 1;
                                    } else {
                                        panic!("{case}: {slot:?} is outside the three spread sectors at {pos:?}");
                                    }
                                }
                            }
                            assert_eq!(sectors, [1, 1, 1], "{case}: spread sectors");
                            let [a, b] = TANKS.map(|slot| {
                                let pos = before[slot.index()];
                                assert!(
                                    pos.distance(thordan) < 9.0,
                                    "{case}: {slot:?} too far from the stack"
                                );
                                projection(pos - thordan, side)
                            });
                            assert!(
                                a * b < -4.0,
                                "{case}: tanks do not flank the stack ({a:.2}, {b:.2})"
                            );
                            rage_checked = true;
                        }
                        _ => {}
                    }
                }

                if !guides_checked && guide_check_at.is_some_and(|at| sim.world.now() >= at) {
                    let guides = GUIDES.map(|name| {
                        sim.world
                            .npc_by_key(name)
                            .expect("guide knight during Collapse")
                            .pos
                    });
                    for (i, slot) in TANKS.into_iter().enumerate() {
                        let pos = sim.world.player(slot).pos;
                        let distance = pos.distance(guides[i]);
                        assert!(
                            distance < 3.0 && distance < pos.distance(guides[1 - i]),
                            "{case}: {slot:?} was {distance:.2} from {}",
                            GUIDES[i]
                        );
                    }
                    guides_checked = true;
                }
                if rage_checked {
                    break;
                }
            }

            assert!(guides_checked && rage_checked, "{case}: missed a snapshot");
            let resolved = &sim.world.choices.resolved[DEFAMATIONS];
            assert_eq!(resolved.drawn, trio.is_none(), "{case}: choice source");
            let option = trio.unwrap_or(resolved.value);
            assert_eq!(resolved.value, option, "{case}: resolved option");
            let roles = &options[option as usize];
            let expected = roles.iter().fold(0, |mask, role| {
                mask | bit(Slot::from_key(role).expect("defamation option contains a player role"))
            });
            assert_eq!(marked, expected, "{case}: expected markers on {roles:?}");
            if trio.is_some() {
                assert!(trios.insert(marked), "{case}: duplicate marker trio");
            }
        }
        assert_eq!(trios.len(), 20, "bearing {bearing}: marker trios");
    }
}
