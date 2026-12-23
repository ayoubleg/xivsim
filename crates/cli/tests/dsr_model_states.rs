//! DSR: the model states the replays record (packet 0x3f, `model_state` in the scripts) at the instants measured against the casts of the
//! pack's own timeline: Adelphel's pose during the Pure of Heart (P1 and the intermission), Haurchefant's, the twelve knights' and Thordan's in P2.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{ChoiceSetting, EntityRef, ModelStateRec, NpcId, RunConfig, RunMode, Sim, SimEvent, StampedEvent, Vec2};
use xivsim_sim_script::ScriptHost;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn technical_cube_carriers_keep_their_actors_and_orb_effects() {
    let loc = PackLoc::new(root().join("../../packs/dsr"), Some(root().join("../../packs/common")));
    let pack = loc.load().expect("mount DSR pack");
    let models = pack.file("models.toml").expect("DSR pack is missing models.toml");
    let rules: toml::Table = toml::from_str(models.text()).expect("parse DSR model rules");
    let npc_rules = rules["npc"].as_table().expect("DSR NPC model rules");
    let carriers = [
        ("tear", 0x330f), ("spear", 0x2e22), ("brightsphere", 0x330e),
        ("azure_full", 0x313f), ("gilded_full", 0x3140), ("scarletprice", 0x33b6),
    ];
    for (name, oid) in carriers {
        let script_name = if name == "scarletprice" { "scarlet_price" } else { name };
        assert_eq!(pack.ids.npcs.get(script_name).expect(script_name).oid, oid, "DSR NPC ID for {name}");
        let rule = npc_rules.get(name).and_then(toml::Value::as_table).expect(name);
        assert_eq!(rule.len(), 1, "{name} should only override draw");
        assert_eq!(rule.get("draw").and_then(toml::Value::as_bool), Some(false), "{name}");
    }

    // The renderer matches rules through the game index's NPC names, so keep both
    // IDs mapped and ensure no other indexed body picks up either name.
    let Some(index) = pack.file("game/index.toml") else { return };
    let index: toml::Table = toml::from_str(index.text()).expect("parse DSR game index");
    let npcs = index["npc"].as_table().expect("DSR NPC game index");
    for (name, oid) in carriers {
        let npc = npcs.get(oid.to_string().as_str()).expect(name);
        let names = npc["names"].as_array().expect(name);
        assert!(names.iter().any(|entry| entry.as_str() == Some(name)), "DSR game index name for NPC {oid}");
        if name != "spear" {
            assert!(!npc["model_vfx"].as_array().expect(name).is_empty());
        }
    }
    let hidden: BTreeSet<_> = npcs
        .iter()
        .filter(|(_, npc)| {
            npc.get("names")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(toml::Value::as_str)
                .any(|name| npc_rules.get(name).and_then(|rule| rule.get("draw")).and_then(toml::Value::as_bool) == Some(false))
        })
        .map(|(oid, _)| oid.parse::<u32>().expect("numeric DSR index NPC ID"))
        .collect();
    assert_eq!(hidden, BTreeSet::from(carriers.map(|(_, oid)| oid)));
}

fn run_mechanic(
    phase: &str, mechanic: &str, choices: &[(&str, u32)], mut observe: impl FnMut(&mut Sim),
) -> Option<Vec<ModelStateRec>> {
    let loc = PackLoc::new(root().join("../../packs/dsr"), Some(root().join("../../packs/common")));
    let pack = loc.load().ok()?;
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));
    let mut cfg = RunConfig::new(RunMode::Mechanic { phase: phase.into(), mechanic: mechanic.into() }, "lpdu");
    for &(key, value) in choices {
        cfg.choices.insert(key.into(), ChoiceSetting::Fixed(value));
    }
    let mut sim = Sim::start(defs, cfg, &mut host).unwrap();
    for _ in 0..20_000 {
        let r = sim.step(&[], &mut host);
        assert!(r.script_error.is_none(), "{:?}", r.script_error);
        observe(&mut sim);
        if sim.world.clock.end.is_some_and(|e| sim.world.clock.phase_tick >= e.tick) {
            break;
        }
    }
    Some(sim.world.model_states)
}

/// (NPC key, model state, phase time it comes due).
fn states_of(phase: &str, mechanic: &str, choices: &[(&str, u32)]) -> Option<Vec<(String, u16, f64)>> {
    let mut keys = std::collections::BTreeMap::new();
    let recs = run_mechanic(phase, mechanic, choices, |sim| {
        for s in &sim.world.npcs {
            if let Some(n) = &s.npc {
                keys.insert(sim.world.npc_id(&n.key), n.key.clone());
            }
        }
    })?;
    Some(recs.iter().map(|r| (keys.get(&Some(r.npc)).cloned().unwrap_or_default(), r.state, r.tick as f64 / 60.0)).collect())
}

fn at(v: &[(String, u16, f64)], key: &str, state: u16) -> f64 {
    v.iter().find(|r| r.0 == key && r.1 == state).unwrap_or_else(|| panic!("no state {state} for {key} in {v:?}")).2
}

#[test]
fn p1_adelphel_pose_follows_the_pure_of_heart_cast() {
    let Some(v) = states_of("p1", "pure_of_heart", &[]) else { return };
    // Pure of Heart begincast 127.44 (timeline.toml): + 0.13 s and + 32.38 s
    assert!((at(&v, "adelphel", 5) - 127.57).abs() < 0.05, "{v:?}");
    assert!((at(&v, "adelphel", 0) - 159.82).abs() < 0.05, "{v:?}");
}

#[test]
fn p2_knights_and_thordan_poses_follow_faith_unmoving_and_the_ultimate_end() {
    let Some(v) = states_of("p2", "ultimate_end", &[]) else { return };
    let knights: Vec<_> = v.iter().filter(|r| r.1 == 4).collect();
    assert_eq!(knights.len(), 12, "{v:?}");
    assert!(knights.iter().all(|r| r.0.starts_with("uk") && (r.2 - 157.02).abs() < 0.05), "{knights:?}");
    // Anchor to the return animation 25532, not the earlier Faith Unmoving cast.
    assert!((at(&v, "thordan", 27) - (151.96 - 0.091)).abs() < 0.05, "{v:?}");
    assert!((at(&v, "thordan", 28) - (151.96 + 13.563)).abs() < 0.05, "{v:?}");
}

#[test]
fn intermission_adelphel_pose_follows_the_pure_of_heart_cast() {
    let Some(v) = states_of("intermission", "rewind", &[("inter_enrage", 0)]) else { return };
    assert!((at(&v, "adelphel", 5) - 18.37).abs() < 0.05, "{v:?}");
    assert!((at(&v, "adelphel", 0) - 50.59).abs() < 0.05, "{v:?}");
}

const GUARD: u32 = 2193;
const CRACKS: u32 = 2056;
const SPEAR_IMPACT: u32 = 25314;
const PIERCE_SUCCESS: u32 = 25367;
const PIERCE: u32 = 26971;

struct HaurchefantRun {
    id: NpcId,
    events: Vec<StampedEvent>,
    states: Vec<(u16, f64)>,
}

fn haurchefant_run(phase: &str, mechanic: &str, choices: &[(&str, u32)], guard_end: f64) -> Option<HaurchefantRun> {
    let mut id = None;
    let mut events = Vec::new();
    let mut saw_guard = false;
    let mut saw_cracks = false;
    let recs = run_mechanic(phase, mechanic, choices, |sim| {
        let t = sim.world.clock.phase_tick as f64 / 60.0;
        if let Some(current) = sim.world.npc_id("haurchefant") {
            assert_eq!(current, *id.get_or_insert(current), "{phase}: actor replaced at {t:.2}");
            let npc = sim.world.npc(current).expect("Haurchefant");
            assert_eq!(npc.pos, Vec2::new(100.0, 100.0), "{phase}: anchor at {t:.2}");
            assert_eq!(npc.face, 90.0, "{phase}: facing at {t:.2}");
            for status in &npc.statuses {
                match status.sid {
                    GUARD => {
                        assert_eq!(status.param, Some(294));
                        saw_guard = true;
                    }
                    CRACKS => {
                        assert_eq!(status.param, Some(295));
                        saw_cracks = true;
                    }
                    _ => {}
                }
            }
        }
        if t >= guard_end + 0.05 {
            assert!(
                sim.world.npcs.iter().filter_map(|s| s.npc.as_ref()).all(|n| n.statuses.iter().all(|s| s.sid != GUARD)),
                "{phase}: guard remains after its end at {t:.2}",
            );
        }
        events.extend(sim.drain_events());
    })?;
    assert!(saw_guard && saw_cracks, "{phase}: Haurchefant must receive guarding and cracks");
    let id = id.expect("Haurchefant appears");
    let states = recs.iter().filter(|r| r.npc == id).map(|r| (r.state, r.tick as f64 / 60.0)).collect();
    Some(HaurchefantRun { id, events, states })
}

impl HaurchefantRun {
    fn event_at(&self, label: &str, expected: f64, mut matches: impl FnMut(&SimEvent) -> bool) -> (usize, f64) {
        let mut found = self.events.iter().enumerate().filter(|(_, event)| matches(&event.ev));
        let (index, event) = found.next().unwrap_or_else(|| panic!("missing {label}"));
        assert!(found.next().is_none(), "{label} repeated");
        assert!((event.t() - expected).abs() < 0.05, "{label}: expected {expected:.2}, got {:.2}", event.t());
        (index, event.t())
    }

    fn assert_states(&self, expected: &[(u16, f64)]) {
        assert_eq!(self.states.len(), expected.len(), "states = {:?}", self.states);
        for (&(state, t), &(expected_state, expected_t)) in self.states.iter().zip(expected) {
            assert_eq!(state, expected_state);
            assert!((t - expected_t).abs() < 0.05, "state {state}: expected {expected_t:.2}, got {t:.2}");
        }
    }

    fn assert_guard_sequence(&self, targetable: f64, impact: f64, guard: f64, cracks: f64) {
        let who = EntityRef::Npc(self.id);
        self.event_at("Haurchefant enters", self.states[0].1, |e| {
            matches!(e, SimEvent::NpcSpawned { id, oid: 13117, targetable: false, .. } if *id == self.id)
        });
        self.event_at("Haurchefant becomes targetable", targetable, |e| {
            matches!(e, SimEvent::NpcState { id, targetable: true, .. } if *id == self.id)
        });
        self.event_at("spear impact", impact, |e| {
            let SimEvent::ActionEffect { src: EntityRef::Npc(src), aid: SPEAR_IMPACT, targets, .. } = e else { return false };
            assert_eq!(targets.as_slice(), &[who]);
            assert!(self.events.iter().any(|e| matches!(e.ev, SimEvent::NpcSpawned { id, oid: 12592, .. } if id == *src)));
            true
        });
        for (sid, param, t) in [(GUARD, 294, guard), (CRACKS, 295, cracks)] {
            self.event_at("shield status parameter", t, |e| {
                matches!(e, SimEvent::StatusParam { tgt, sid: s, param: p } if *tgt == who && *s == sid && *p == param)
            });
            self.event_at("shield status application", t, |e| {
                matches!(e, SimEvent::StatusAdded { tgt, sid: s, .. } if *tgt == who && *s == sid)
            });
        }
    }
}

#[test]
fn p1_haurchefant_guards_and_falls_at_the_arena_anchor() {
    let Some(run) = haurchefant_run("p1", "pure_of_heart", &[], 145.64) else { return };
    run.assert_states(&[(27, 133.94)]);
    run.assert_guard_sequence(136.00, 136.88, 127.44 + 10.21, 127.44 + 14.92);
    let (guard_end, _) = run.event_at("guard removed", 145.64, |e| {
        matches!(e, SimEvent::StatusRemoved { tgt: EntityRef::Npc(id), sid: GUARD } if *id == run.id)
    });
    let (death, _) = run.event_at("Haurchefant falls", 145.64, |e| {
        matches!(e, SimEvent::NpcFx { id, fx, step: 0 } if *id == run.id && fx == "die")
    });
    assert!(guard_end < death, "the star is removed before the death presentation");
    run.event_at("Haurchefant becomes untargetable", 147.54, |e| {
        matches!(e, SimEvent::NpcState { id, targetable: false, .. } if *id == run.id)
    });
}

#[test]
fn intermission_haurchefant_recovers_only_if_the_spear_is_destroyed() {
    for (choice, end) in [(0, 69.19), (1, 69.29)] {
        let Some(run) = haurchefant_run("intermission", "rewind", &[("inter_enrage", choice)], end) else { return };
        let who = EntityRef::Npc(run.id);
        let spear = run.events.iter().find_map(|e| match e.ev {
            SimEvent::NpcSpawned { id, oid: 11810, .. } => Some(id),
            _ => None,
        }).expect("Spear of the Fury spawns");
        run.assert_guard_sequence(26.72, 27.58, 18.15 + 10.21, 18.15 + 36.51);
        run.event_at("Pierce cast", 58.29, |e| {
            matches!(e, SimEvent::CastStarted { src: EntityRef::Npc(id), aid: PIERCE, tgt: Some(target), .. } if *id == spear && *target == who)
        });
        if choice == 0 {
            run.assert_states(&[(27, 24.75), (28, 69.19 + 0.975)]);
            let (spear_death, _) = run.event_at("spear death", end, |e| {
                matches!(e, SimEvent::NpcFx { id, fx, step: 0 } if *id == spear && fx == "die")
            });
            let (spear_removed, _) = run.event_at("spear destroyed", end, |e| {
                matches!(e, SimEvent::NpcRemoved { id } if *id == spear)
            });
            let (guard_removed, _) = run.event_at("guard removed", end, |e| {
                matches!(e, SimEvent::StatusRemoved { tgt, sid: GUARD } if *tgt == who)
            });
            let (success, success_t) = run.event_at("Pierce Success", end + 0.17, |e| {
                let SimEvent::ActionEffect { src, aid: PIERCE_SUCCESS, targets, .. } = e else { return false };
                assert_eq!((*src, targets.as_slice()), (who, &[who][..]));
                true
            });
            assert!(spear_death < spear_removed && spear_removed < guard_removed);
            assert!(guard_removed < success && success_t < run.states[1].1);
            assert!(!run.events.iter().any(|e| match &e.ev {
                SimEvent::ActionEffect { aid: PIERCE, .. } => true,
                SimEvent::NpcFx { id, fx, .. } => *id == run.id && fx == "die",
                _ => false,
            }));
        } else {
            run.assert_states(&[(27, 24.75)]);
            let (pierce, _) = run.event_at("Pierce lands", end, |e| {
                let SimEvent::ActionEffect { src, aid: PIERCE, targets, .. } = e else { return false };
                assert_eq!((*src, targets.as_slice()), (EntityRef::Npc(spear), &[who][..]));
                true
            });
            let (death, _) = run.event_at("Haurchefant dies", end, |e| {
                matches!(e, SimEvent::NpcFx { id, fx, step: 0 } if *id == run.id && fx == "die")
            });
            let (removed, _) = run.event_at("Haurchefant removed", end, |e| {
                matches!(e, SimEvent::NpcRemoved { id } if *id == run.id)
            });
            assert!(pierce < death && death < removed);
            assert!(!run.events.iter().any(|e| matches!(e.ev, SimEvent::ActionEffect { aid: PIERCE_SUCCESS, .. })));
        }
    }
}
