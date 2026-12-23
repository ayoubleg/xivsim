//! An overlap during Trinity is a placement failure, but all three hits still resolve.

use std::{path::PathBuf, sync::Arc};
use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{ChoiceSetting, EntityRef, RunConfig, RunMode, Shape, Sim, SimEvent, Slot, Vec2};
use xivsim_sim_script::ScriptHost;

#[test]
fn trinity_can_pick_a_tank_and_stacks_both_hits_on_every_splash_victim() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common")))
        .load()
        .unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));
    let mode = RunMode::Mechanic {
        phase: "p7".into(),
        mechanic: "exa1".into(),
    };
    let mut sim = Sim::start(defs, RunConfig::new(mode, "lpdu"), &mut host).unwrap();
    let tank = EntityRef::Player(Slot::T1);
    let off_tank = EntityRef::Player(Slot::T2);
    let melee = EntityRef::Player(Slot::M1);
    let mut swing = None;
    let mut warnings = Vec::new();
    let mut resolved = 0;
    let mut first_application = None;
    for _ in 0..1_500 {
        // Only change the formation after the self action. T1 should now be
        // both the first tank and the closest player. M1 shares both circles.
        if sim.world.now() >= 19.2 {
            for s in Slot::ALL {
                sim.world.player_mut(s).pos = match s {
                    Slot::T1 if resolved == 1 => Vec2::new(100., 110.),
                    Slot::M1 if resolved == 1 => Vec2::new(101., 110.),
                    Slot::M2 if resolved == 1 => Vec2::new(100., 100.),
                    Slot::T1 => Vec2::new(100., 100.),
                    Slot::M1 => Vec2::new(101., 100.),
                    Slot::T2 => Vec2::new(110., 100.),
                    _ => Vec2::new(90., 100.),
                };
            }
        }
        let step = sim.step(&[], &mut host);
        assert!(step.script_error.is_none(), "{:?}", step.script_error);
        let mut hits = Vec::new();
        for event in sim.drain_events() {
            let at = event.t();
            match event.ev {
                SimEvent::ActionEffect {
                    src,
                    aid: 28062,
                    targets,
                    ..
                } => {
                    assert_eq!(targets, [src]);
                    swing = Some(at);
                }
                SimEvent::ActionEffect {
                    aid: aid @ 28063..=28065,
                    targets,
                    ..
                } => {
                    assert!((at - swing.expect("Trinity swing") - 1.07).abs() < 0.02);
                    hits.push((aid, targets));
                }
                SimEvent::Fail { text } if text.key == "dsr-p7-fail-trinity-stacks" => {
                    warnings.push(text)
                }
                _ => {}
            }
        }
        if hits.is_empty() {
            continue;
        }
        resolved += 1;
        let third = if resolved == 1 {
            vec![tank, melee]
        } else {
            vec![EntityRef::Player(Slot::M2)]
        };
        assert_eq!(
            hits,
            [
                (28063, vec![tank, melee]),
                (28064, vec![off_tank]),
                (28065, third)
            ]
        );
        let tick = sim.world.clock.run_tick;
        let first = *first_application.get_or_insert(tick - 1);
        for victim in [tank, melee] {
            let effects = sim.world.statuses(victim);
            for name in ["trinity_dark", "trinity_light"] {
                let mut matching = effects.iter().filter(|e| e.name == name);
                let aura = matching.next().expect("Trinity resistance aura");
                assert!(matching.next().is_none(), "duplicate {name} aura");
                assert_eq!(aura.duration, 37.0);
                assert_eq!(
                    aura.stacks,
                    if name == "trinity_dark" {
                        resolved + 1
                    } else {
                        1
                    }
                );
                if name == "trinity_dark" {
                    assert_eq!(aura.applied_run_tick, tick - 1);
                    assert_eq!(aura.expired(first + 37 * 60), resolved == 1);
                } else {
                    assert_eq!(aura.applied_run_tick, first);
                    assert!(aura.expired(first + 37 * 60));
                }
            }
            assert!(sim.world.has_status(victim, "trinity_vuln"));
        }
        let off_tank_light = sim.world.statuses(off_tank).iter()
            .find(|e| e.name == "trinity_light").unwrap();
        assert_eq!(off_tank_light.stacks, resolved);
        assert_eq!(off_tank_light.applied_run_tick, tick - 1);
        assert!(!sim.world.has_status(off_tank, "trinity_vuln"));
        if resolved == 1 {
            assert!(warnings.is_empty());
        } else {
            // The second swing hits the tank and splash victim with a third
            // Dark stack each, while a different player takes the centre.
            assert_eq!(warnings.len(), 2, "{warnings:?}");
            assert_ne!(warnings[0], warnings[1]);
            return;
        }
    }
    panic!("Trinity pair did not resolve");
}

#[test]
fn p7_akh_towers_stay_visible_for_each_pulse() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common"))).load().unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    for (mechanic, pulses) in [("akh1", 4), ("akh2", 5), ("akh3", 6)] {
        let mut host = ScriptHost::load(&pack, "lpdu").unwrap();
        let mode = RunMode::Mechanic {
            phase: "p7".into(),
            mechanic: mechanic.into(),
        };
        let mut sim = Sim::start(defs.clone(), RunConfig::new(mode, "lpdu"), &mut host).unwrap();
        let mut casts = Vec::new();
        let mut visuals = Vec::new();
        let mut opening = Vec::new();
        let mut hits = Vec::new();
        let mut tower_shapes = Vec::new();

        for _ in 0..2_000 {
            let step = sim.step(&[], &mut host);
            assert!(step.script_error.is_none(), "{mechanic}: {:?}", step.script_error);
            for event in sim.drain_events() {
                let at = event.t();
                match event.ev {
                    SimEvent::CastStarted { aid: aid @ 29452..=29454, .. } => casts.push((at, aid)),
                    SimEvent::ActionEffect { aid: aid @ 28052..=28053, .. } => visuals.push((at, aid)),
                    SimEvent::ActionEffect { aid: aid @ 29452..=29454, .. } => opening.push((at, aid)),
                    SimEvent::ActionEffect { aid: aid @ 28054..=28055, .. } => hits.push((at, aid)),
                    _ => {}
                }
            }
            if !casts.is_empty() && hits.len() < pulses * 3 {
                let current: Vec<_> = sim.world.telegraphs.iter()
                    .filter_map(|t| match t.shape {
                        Shape::Circle { r: 4.0 } => Some(t.seq),
                        _ => None,
                    })
                    .collect();
                assert_eq!(current.len(), 3, "{mechanic} lost a tower at {}", sim.world.now());
                if tower_shapes.is_empty() {
                    tower_shapes = current;
                } else {
                    assert_eq!(current, tower_shapes, "{mechanic} respawned a tower between hits");
                }
            }
            if step.ended {
                break;
            }
        }

        for wave in [&casts, &opening] {
            assert_eq!(wave.len(), 3, "{mechanic}");
            assert_eq!(wave.iter().map(|&(_, aid)| aid).collect::<Vec<_>>(), [29453, 29452, 29454]);
            assert!(wave.iter().all(|&(at, _)| at == wave[0].0));
        }
        assert_eq!(visuals.len(), pulses, "{mechanic}");
        assert_eq!(hits.len(), 3 * pulses, "{mechanic}");
        for (i, ((visual_at, visual), wave)) in visuals.into_iter().zip(hits.chunks_exact(3)).enumerate() {
            let last = i + 1 == pulses;
            assert_eq!(visual, if last { 28053 } else { 28052 });
            let lead = if last { 0.85 } else { 0.78 };
            assert!((wave[0].0 - visual_at - lead).abs() < 0.03, "{mechanic} visual lead");
            assert_eq!(wave, [(wave[0].0, 28054), (wave[0].0, 28054), (wave[0].0, 28055)]);
        }
    }
}

#[test]
fn p7_morn_releases_the_opening_towers_once() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common"))).load().unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap();
    let mode = RunMode::Mechanic {
        phase: "p7".into(),
        mechanic: "morn".into(),
    };
    let mut config = RunConfig::new(mode, "lpdu");
    config.choices.insert("p7_enrage".into(), ChoiceSetting::Fixed(1));
    let mut sim = Sim::start(defs, config, &mut host).unwrap();
    let mut cast_time = None;
    let mut effects = Vec::new();
    for _ in 0..800 {
        let step = sim.step(&[], &mut host);
        assert!(step.script_error.is_none(), "{:?}", step.script_error);
        for event in sim.drain_events() {
            let at = event.t();
            match event.ev {
                SimEvent::CastStarted { aid: 28206, .. } => cast_time = Some(at),
                SimEvent::ActionEffect { aid: aid @ (28206..=28209 | 29455..=29457), .. } => effects.push((at, aid)),
                _ => {}
            }
        }
        if step.ended {
            let cast_time = cast_time.expect("Morn Afah cast");
            assert_eq!(effects.iter().map(|&(_, aid)| aid).collect::<Vec<_>>(), [28206, 29456, 29455, 29457]);
            assert!((effects[0].0 - cast_time - 9.97).abs() < 0.02);
            assert!(effects[1..].iter().all(|&(at, _)| (at - cast_time - 10.7).abs() < 0.02));
            return;
        }
    }
    panic!("Morn Afah did not end after the first wave");
}
