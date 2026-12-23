//! Server-visible cues for the P4 / Rewind / P5 decor handoffs. The chosen
//! room and static level orders are resolved only by the graphical client.

use std::{path::PathBuf, sync::Arc};
use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{ChoiceSetting, EntityRef, RunConfig, RunMode, Sim, SimEvent, Slot, TICK_HZ};
use xivsim_sim_script::ScriptHost;

const EYES: [&str; 2] = ["eye_w", "eye_e"];
const EYE_TETHERS: [u32; 2] = [178, 179];
const SOUL_TETHER: u32 = 12;
const SOUL_ICONS: [u32; 2] = [286, 287];
const FANGBOUND: u32 = 51;
const CLAWBOUND: u32 = 52;
const PLANAR_PRISON: u32 = 25313;
const INCARNATION: u32 = 27526;

#[test]
fn dsr_phase_handoffs_keep_the_eyes_until_the_end_and_refresh_weather() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common")))
        .load()
        .unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));
    let p4 = defs.phase("p4").unwrap().1;
    let rewind = defs.phase("intermission").unwrap().1;
    let p5 = defs.phase("p5").unwrap().1;
    let eyes_die = p4
        .entries
        .iter()
        .find(|e| e.call == "eyes_die")
        .unwrap()
        .fire_tick;
    let cue = |call: &str| rewind.entries.iter().find(|e| e.call == call).unwrap().fire_tick;
    let bridge = cue("return_to_bridge");
    let hall = cue("incarnation_room");
    let inter_end = cue("inter_end");

    let mut cfg = RunConfig::new(RunMode::FullPull, "lpdu");
    cfg.seed = 42;
    cfg.choices
        .insert("inter_enrage".into(), ChoiceSetting::Fixed(0));
    let mut sim = Sim::start(defs.clone(), cfg, &mut host).unwrap();
    let mut eyes_seen = false;
    let mut eyes_retired = false;
    let mut prison_seen = false;
    let mut rewind_tail_seen = false;
    let mut incarnation_seen = false;

    let limit = defs
        .phases
        .iter()
        .take(usize::from(p5.index))
        .map(|p| p.last_entry_t() + 1.0)
        .sum::<f64>()
        + 5.0;
    for _ in 0..(limit * f64::from(TICK_HZ)).ceil() as usize {
        let step = sim.step(&[], &mut host);
        assert!(
            step.script_error.is_none(),
            "phase {}: {:?}",
            sim.world.clock.phase,
            step.script_error
        );
        let events = sim.drain_events();
        let phase = sim.world.clock.phase;
        let tick = sim.world.clock.phase_tick;

        if phase == p4.index {
            assert_eq!(sim.world.weather.unwrap().id, 3);
            if tick <= eyes_die + sim.world.clock.entry_lag {
                for key in EYES {
                    assert!(
                        sim.world.npc_by_key(key).is_some_and(|eye| eye.visible),
                        "{key} disappeared before the P4 death cue at tick {tick}"
                    );
                }
                eyes_seen = true;
            } else if EYES.iter().all(|key| sim.world.npc_id(key).is_none()) {
                eyes_retired = true;
            }
        } else if phase == rewind.index {
            assert!(
                eyes_seen && eyes_retired,
                "P4 eyes must retire before entering Rewind"
            );
            let weather = sim.world.weather.unwrap();
            let lag = sim.world.clock.entry_lag;
            if tick <= bridge + lag {
                assert_eq!(weather.id, 3);
            } else if tick <= hall + lag {
                assert_eq!((weather.id, weather.from, weather.transition_s), (2, Some(3), 0.0));
            } else {
                assert_eq!((weather.id, weather.from, weather.transition_s), (46, Some(2), 1.0));
            }
            assert!(EYES.iter().all(|key| sim.world.npc_id(key).is_none()));
            assert!(sim
                .world
                .tethers
                .iter()
                .all(|t| !EYE_TETHERS.contains(&t.tether)));
            assert!(sim.world.tethers.iter().all(|t| t.owner.phase != p4.index));
            assert!(sim
                .world
                .headmarkers
                .iter()
                .all(|m| m.owner.phase != p4.index));
            prison_seen |= events.iter().any(|e| {
                matches!(
                    e.ev,
                    SimEvent::ActionEffect {
                        aid: PLANAR_PRISON,
                        ..
                    }
                )
            });
            // Thordan is present before the P5 cast, still untargetable.
            if tick > inter_end + sim.world.clock.entry_lag {
                let thordan = sim.world.npc_by_key("thordan").unwrap();
                assert!(thordan.visible && !thordan.targetable);
                for key in ["charibert", "grinnaux", "zephirin", "spear", "haurchefant"] {
                    assert!(sim.world.npc_id(key).is_none(), "{key} survived inter_end");
                }
                rewind_tail_seen = true;
            }
        } else if phase == p5.index {
            assert!(
                prison_seen && rewind_tail_seen,
                "P5 began before the Rewind completed"
            );
            let weather = sim.world.weather.unwrap();
            assert_eq!(
                (weather.id, weather.from, weather.transition_s),
                (46, Some(2), 1.0)
            );
            assert!(sim
                .world
                .live_npcs()
                .all(|(_, npc)| npc.owner.phase == p5.index));
            assert!(sim.world.tethers.iter().all(|t| t.owner.phase == p5.index));
            incarnation_seen = events.iter().any(|e| {
                matches!(
                    e.ev,
                    SimEvent::CastStarted {
                        aid: INCARNATION,
                        ..
                    }
                )
            });
        }
        if incarnation_seen || step.ended {
            break;
        }
    }
    assert!(
        incarnation_seen,
        "the full pull did not reach P5 Incarnation"
    );
}

fn p4_npc(sim: &Sim, key: &str) -> EntityRef {
    EntityRef::Npc(
        sim.world
            .npc_id(key)
            .unwrap_or_else(|| panic!("missing {key}")),
    )
}

fn assert_p4_eye_links(sim: &Sim) {
    let estinien = p4_npc(sim, "estinien");
    let mut links: Vec<_> = sim
        .world
        .tethers
        .iter()
        .filter(|t| EYE_TETHERS.contains(&t.tether))
        .map(|t| (t.tether, t.src, t.tgt))
        .collect();
    links.sort_unstable();
    assert_eq!(
        links,
        [
            (178, p4_npc(sim, "eye_e"), estinien),
            (179, p4_npc(sim, "eye_w"), estinien),
        ]
    );
}

fn p4_colours(sim: &Sim) -> Vec<Slot> {
    let west = p4_npc(sim, "eye_w");
    let east = p4_npc(sim, "eye_e");
    let colours: Vec<_> = sim
        .world
        .tethers
        .iter()
        .filter(|t| matches!(t.tether, FANGBOUND | CLAWBOUND))
        .collect();
    assert_eq!(colours.len(), Slot::ALL.len());
    let mut red = Vec::new();
    for seat in Slot::ALL {
        let player = EntityRef::Player(seat);
        let mut own = colours.iter().filter(|t| t.src == player);
        let link = own
            .next()
            .unwrap_or_else(|| panic!("missing link for {seat:?}"));
        assert!(own.next().is_none(), "duplicate link for {seat:?}");
        let is_red = link.tether == CLAWBOUND;
        assert_eq!(link.tgt, if is_red { east } else { west });
        assert_eq!(sim.world.has_status(player, "clawbound"), is_red);
        assert_eq!(sim.world.has_status(player, "fangbound"), !is_red);
        if is_red {
            red.push(seat);
        }
    }
    assert_eq!(red.len(), 4);
    red
}

fn advance_p4(sim: &mut Sim, host: &mut ScriptHost, time: f64) {
    while sim.world.now() < time {
        let step = sim.step(&[], host);
        assert!(step.script_error.is_none(), "{:?}", step.script_error);
        assert!(!step.ended, "P4 ended before {time}");
        sim.drain_events();
    }
}

#[test]
fn dsr_p4_eye_and_soul_links_follow_the_pull_and_practice_starts() {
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
                phase: "p4".into(),
                start: start.into(),
            },
            "lpdu",
        );
        cfg.seed = 0;
        cfg.choices
            .insert("p4_soul".into(), ChoiceSetting::Fixed(0));
        cfg.choices.insert("p4_red".into(), ChoiceSetting::Fixed(9));
        cfg
    };

    let mut pull = Sim::start(defs.clone(), config("pull"), &mut host).unwrap();
    assert_p4_eye_links(&pull);
    assert!(pull.world.tethers.iter().all(|t| t.tether != SOUL_TETHER));
    advance_p4(&mut pull, &mut host, 2.95);
    assert_p4_eye_links(&pull);
    let marked = EntityRef::Player(Slot::T1);
    let alphinaud = p4_npc(&pull, "alphinaud");
    let mut souls: Vec<_> = pull
        .world
        .tethers
        .iter()
        .filter(|t| t.tether == SOUL_TETHER)
        .map(|t| (t.src, t.tgt))
        .collect();
    souls.sort_unstable();
    let mut expected = [
        (p4_npc(&pull, "haurchefant"), marked),
        (p4_npc(&pull, "ysayle"), alphinaud),
    ];
    expected.sort_unstable();
    assert_eq!(souls, expected);
    let mut marks: Vec<_> = pull
        .world
        .headmarkers
        .iter()
        .filter_map(|m| {
            m.icon
                .filter(|id| SOUL_ICONS.contains(id))
                .map(|id| (id, m.tgt))
        })
        .collect();
    marks.sort_unstable();
    assert_eq!(marks, [(286, marked), (287, alphinaud)]);

    advance_p4(&mut pull, &mut host, 3.15);
    assert_p4_eye_links(&pull);
    assert!(pull.world.tethers.iter().all(|t| t.tether != SOUL_TETHER));
    assert!(pull.world.headmarkers.iter().all(|m| m.icon != Some(287)));
    advance_p4(&mut pull, &mut host, 19.50);
    assert_p4_eye_links(&pull);
    assert_eq!(p4_colours(&pull), [Slot::T1, Slot::T2, Slot::M1, Slot::M2]);
    advance_p4(&mut pull, &mut host, 41.50);
    let red_after_trade = p4_colours(&pull);
    assert_eq!(red_after_trade, [Slot::H1, Slot::H2, Slot::R1, Slot::R2]);
    assert_p4_eye_links(&pull);

    advance_p4(&mut pull, &mut host, 69.25);
    assert_p4_eye_links(&pull);
    advance_p4(&mut pull, &mut host, 69.50);
    assert!(pull.world.tethers.is_empty());
    assert!(pull.world.headmarkers.iter().all(|m| m.icon != Some(287)));
    // The eyes retire here. Both witnesses stay until their own Rewind exits.
    for key in ["estinien", "alphinaud"] {
        assert!(pull.world.npc_by_key(key).is_some_and(|npc| npc.visible), "{key} left before Rewind");
    }

    for start in ["orbs", "dives", "steep"] {
        let mut checkpoint = Sim::start(defs.clone(), config(start), &mut host).unwrap();
        assert_p4_eye_links(&checkpoint);
        assert!(checkpoint
            .world
            .tethers
            .iter()
            .all(|t| t.tether != SOUL_TETHER));
        assert!(checkpoint
            .world
            .headmarkers
            .iter()
            .all(|m| m.icon != Some(287)));
        if start == "orbs" {
            assert_eq!(checkpoint.world.tethers.len(), 2);
        } else {
            let red = p4_colours(&checkpoint);
            if start == "dives" {
                assert_eq!(red, red_after_trade);
            } else {
                advance_p4(&mut checkpoint, &mut host, 69.50);
                assert!(checkpoint.world.tethers.is_empty());
            }
        }
    }
}

#[test]
fn dsr_decor_cues_rebuild_at_the_practice_starts() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common")))
        .load()
        .unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));
    let config = |phase: &str, start: &str| {
        let mut cfg = RunConfig::new(
            RunMode::Phase {
                phase: phase.into(),
                start: start.into(),
            },
            "lpdu",
        );
        cfg.seed = 42;
        cfg.choices
            .insert("inter_enrage".into(), ChoiceSetting::Fixed(0));
        cfg.choices.insert("p5_eye".into(), ChoiceSetting::Fixed(6));
        cfg
    };

    let steep = Sim::start(defs.clone(), config("p4", "steep"), &mut host).unwrap();
    assert_eq!(steep.view().weather.unwrap().id, 3);
    for key in EYES {
        assert!(
            steep
                .world
                .npc_by_key(key)
                .is_some_and(|eye| eye.visible && eye.targetable),
            "{key} is missing from the late P4 start"
        );
    }

    let pierce = Sim::start(defs.clone(), config("intermission", "pierce"), &mut host).unwrap();
    assert_eq!(pierce.view().weather.unwrap().id, 2);
    assert!(EYES.iter().all(|key| pierce.world.npc_id(key).is_none()));
    assert!(pierce.world.npc_id("haurchefant").is_some() && pierce.world.npc_id("spear").is_some());
    assert!(pierce
        .view()
        .tethers
        .iter()
        .all(|t| !EYE_TETHERS.contains(&t.tether)));

    let mut death = Sim::start(defs, config("p5", "death"), &mut host).unwrap();
    let view = death.view();
    assert_eq!(view.weather.unwrap().id, 46);
    assert!(
        view.map_orders.is_empty(),
        "the Death checkpoint is before its wall-eye cast"
    );
    // Sample the dynamically scheduled orders as they become due, through the
    // close. Earlier phases must not leave new orders due in this local run.
    let mut due = Vec::new();
    for _ in 0..(40 * TICK_HZ) {
        let step = death.step(&[], &mut host);
        assert!(step.script_error.is_none(), "{:?}", step.script_error);
        death.drain_events();
        let tick = death.world.clock.phase_tick;
        due = death
            .world
            .map_orders
            .iter()
            .filter(|o| o.tick <= tick)
            .copied()
            .collect();
        if due.len() >= 3 || step.ended {
            break;
        }
    }
    assert!(due.iter().all(|o| o.phase == view.phase));
    let received: Vec<_> = due.iter().map(|o| (o.index, o.state, o.flag)).collect();
    assert_eq!(received, [(6, 1, 2), (6, 1, 16), (6, 32, 64)]);
    assert!(due.windows(2).all(|pair| pair[0].tick < pair[1].tick));
}
