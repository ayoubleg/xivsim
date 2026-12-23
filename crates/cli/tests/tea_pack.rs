//! The real TEA pack (`packs/tea` over `packs/common`): static and script checks are clean, every `tests/*.toml`
//! passes (with the oracle diff when `oracle/` is present), and the session and direct paths agree on a whole phase.

use std::path::PathBuf;

use xivsim_cli::run::{execute, PackLoc, RunSpec, Select};
use xivsim_cli::testrun::{guess_root, run_tests};
use xivsim_sim_core::Slot;
use xivsim_sim_script::ScriptHost;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn loc() -> PackLoc {
    PackLoc::new(root().join("../../packs/tea"), Some(root().join("../../packs/common")))
}

#[test]
fn tea_pack_checks_clean() {
    let pack = loc().load().unwrap_or_else(|d| panic!("{d:#?}"));
    let mut d = pack.check_static();
    d.extend(ScriptHost::check(&pack));
    let errors: Vec<String> = d.iter().filter(|x| x.is_error()).map(|x| x.to_string()).collect();
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

/// The Liquid Rage tornadoes cannot be targeted (user report 2026-12-04: they could be clicked); the interface reads this
/// flag of the sim's entity (`NpcView.targetable`) for the click, Tab, the enmity list and the nameplates alike.
#[test]
fn tea_liquid_rage_is_not_targetable() {
    let pack = loc().load().unwrap_or_else(|d| panic!("{d:#?}"));
    assert!(!pack.ids.npcs.get("rage").expect("[npc.rage]").targetable);
    assert!(pack.ids.npcs.get("hand").expect("[npc.hand]").targetable, "Liquid Hand stays targetable");
}

/// Independent of the retired renderer's journals. ACT 2026-11-30, six films of each kind
/// (ref/p4_actlog/alpha.md sections 2 and 5, beta.md sections 1 and 6). A projection can
/// stop moving and lose its tether well before its actor vanishes from the arena.
#[test]
fn tea_p4_projection_events_match_recordings() {
    use std::{collections::BTreeSet, sync::Arc};
    use xivsim_sim_core::{ChoiceSetting, EntityRef, RunConfig, RunMode, Sim, SimEvent};

    let pack = loc().load().unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    // The full phase includes both films and shifts its first tick by one frame.
    for case in ["fate_alpha", "fate_beta", "fate_beta_long_holds", "phase"] {
        let path = root().join(format!("../../packs/tea/tests/p4_{case}.toml"));
        let spec: toml::Value = toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let run = &spec["run"];
        let mode = match run.get("mechanic").and_then(toml::Value::as_str) {
            Some(m) => RunMode::Mechanic { phase: "p4".into(), mechanic: m.into() },
            None => RunMode::Phase { phase: "p4".into(), start: "final_word".into() },
        };
        let mut cfg = RunConfig::new(mode, "lpdu");
        cfg.seed = 0;
        cfg.focus = Slot::from_key(run["focus"].as_str().unwrap()).unwrap();
        for (k, v) in run["choices"].as_table().unwrap() {
            cfg.choices.insert(k.clone(), ChoiceSetting::Fixed(v.as_integer().unwrap().try_into().unwrap()));
        }
        let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));
        let mut sim = Sim::start(defs.clone(), cfg, &mut host).unwrap();
        let mut bodies = BTreeSet::new();
        let mut links = BTreeSet::new();
        let mut colours = BTreeSet::new();
        let mut alpha = Vec::new();
        let mut beta = Vec::new();
        let mut num_links = 0;
        let mut colour_count = 0;
        let mut beta_casts = 0;
        let has_alpha = matches!(case, "phase" | "fate_alpha");
        let has_beta = case != "fate_alpha";
        let last = if has_beta { 179.0 } else { 94.0 };
        for _ in 0..11_000 {
            let step = sim.step(&[], &mut host);
            assert!(step.script_error.is_none(), "{case}: {:?}", step.script_error);
            for event in sim.drain_events() {
                let t = event.t();
                if !(64.0..94.0).contains(&t) && !(140.0..179.0).contains(&t) {
                    continue;
                }
                match event.ev {
                    SimEvent::NpcSpawned { id, oid: 0x2C56, .. } => assert!(bodies.insert(id)),
                    SimEvent::NpcRemoved { id } if bodies.remove(&id) => {
                        let entity = EntityRef::Npc(id);
                        assert!(!links.iter().any(|&(a, b)| a == entity || b == entity), "{case} {t}: orphan link");
                        if t < 94.0 { alpha.push(t); } else { beta.push(t); }
                    }
                    SimEvent::CastStarted { aid: 0x4B14, cast_s, .. } => {
                        assert!((cast_s - 34.7).abs() < 0.0001);
                        beta_casts += 1;
                    }
                    SimEvent::StatusAdded { tgt: EntityRef::Npc(id), sid: 2195, dur, .. } => {
                        assert!((t - 152.6).abs() < 0.04 && (dur - 4.0).abs() < 0.0001);
                        assert!(bodies.contains(&id) && colours.insert(id));
                        colour_count += 1;
                    }
                    SimEvent::StatusExpired { tgt: EntityRef::Npc(id), sid: 2195 } => {
                        assert!((t - 156.6).abs() < 0.04 && colours.remove(&id));
                    }
                    SimEvent::TetherCreated { src, tgt, .. } => {
                        assert!(links.insert((src, tgt)), "{case} {t}: duplicate link");
                        num_links += 1;
                    }
                    SimEvent::TetherRemoved { src, tgt } => {
                        let tgt = tgt.expect("a projection link has a destination");
                        assert!(links.remove(&(src, tgt)), "{case} {t}: spurious link removal");
                    }
                    _ => {}
                }
            }
            if sim.world.now() >= last || step.ended {
                break;
            }
        }
        assert!(bodies.is_empty() && links.is_empty() && colours.is_empty(), "{case}");
        assert_eq!(num_links, 8 * usize::from(has_alpha) + 10 * usize::from(has_beta));
        assert_eq!(colour_count, 8 * usize::from(has_beta));
        assert_eq!(beta_casts, usize::from(has_beta));
        if has_alpha {
            let times = [90.41, 90.87, 90.87, 90.87, 92.56, 92.56, 92.56, 92.56];
            assert_eq!(alpha.len(), times.len());
            assert!(alpha.iter().zip(times).all(|(&t, expected)| (t - expected).abs() < 0.04), "{case} {alpha:?}");
        }
        if has_beta {
            // The alternate branches can keep their tether pair until the film ends.
            let times = match case {
                "fate_beta" => [164.63, 165.47, 165.57, 165.58, 166.63, 168.30, 175.17, 175.17],
                "fate_beta_long_holds" => [165.52, 165.57, 166.63, 168.30, 175.17, 175.17, 177.6, 177.6],
                _ => [164.63, 165.58, 168.30, 175.17, 175.17, 177.6, 177.6, 177.6],
            };
            assert_eq!(beta.len(), times.len());
            assert!(beta.iter().zip(times).all(|(&t, expected)| (t - expected).abs() < 0.04), "{case} {beta:?}");
        }
    }
}

/// The old reference recordings conflate cast duration and effect delay. Check both
/// independently, including the 25 distinct helpers and a non-tank stack on each visit.
/// See docs/tech/simulant-2026-12-15.md for the two replay samples per pull.
#[test]
fn tea_p4_judgment_casts_match_recordings() {
    use std::{collections::BTreeMap, sync::Arc};
    use xivsim_sim_core::{ChoiceSetting, EntityRef, RunConfig, RunMode, Sim, SimEvent};

    let pack = loc().load().unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    for (visit, seat) in [(1, Slot::H1), (2, Slot::R1)] {
        let mode = RunMode::Mechanic { phase: "p4".into(), mechanic: format!("almighty_judgment_{visit}") };
        let mut cfg = RunConfig::new(mode, "lpdu");
        cfg.choices.insert(format!("p4_ig{visit}_target"), ChoiceSetting::Fixed(seat.index() as u32));
        let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));
        let mut sim = Sim::start(defs.clone(), cfg, &mut host).unwrap();
        let mut started = BTreeMap::new();
        let mut counts = [0; 3];
        for _ in 0..1_500 {
            let step = sim.step(&[], &mut host);
            assert!(step.script_error.is_none(), "{:?}", step.script_error);
            for event in sim.drain_events() {
                let t = event.t();
                match event.ev {
                    SimEvent::CastStarted { src, aid, cast_s, tgt } if matches!(aid, 18574 | 18575 | 18580) => {
                        let (bar, target) = match aid {
                            18574 => (2.7, src),
                            18575 => (1.2, src),
                            _ => (4.7, EntityRef::Player(seat)),
                        };
                        assert!((cast_s - bar).abs() < 0.0001, "{visit} / {aid}: {cast_s}");
                        assert_eq!(tgt, Some(target));
                        assert!(started.insert((src, aid), t).is_none());
                    }
                    SimEvent::ActionEffect { src, aid, targets, pos } if matches!(aid, 18574 | 18575 | 18580) => {
                        let (index, delay) = match aid {
                            18574 => (0, 3.0),
                            18575 => (1, 1.5),
                            _ => {
                                assert_eq!(pos, Some(sim.world.player(seat).pos));
                                assert!(Slot::ALL.iter().all(|&s| targets.contains(&EntityRef::Player(s))));
                                (2, 5.0)
                            }
                        };
                        let elapsed = t - started.remove(&(src, aid)).expect("effect without a matching cast");
                        assert!((elapsed - delay).abs() < 0.02, "{visit} / {aid}: {elapsed}");
                        counts[index] += 1;
                    }
                    _ => {}
                }
            }
        }
        assert!(started.is_empty());
        assert_eq!(counts, [1, 25, 1]);
    }
}

#[test]
fn tea_pack_tests_pass() {
    let pack = loc().load().unwrap_or_else(|d| panic!("{d:#?}"));
    let oracle_root = guess_root(&root().join("../../packs/tea"));
    let results = run_tests(&pack, None, &oracle_root, None);
    assert!(results.len() >= 9, "{} test file(s)", results.len());
    let failed: Vec<String> =
        results.iter().filter(|r| !r.passed).map(|r| format!("{}: {}", r.name, r.messages.join("; "))).collect();
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// Runs P1 "Dolls / Exhaust" with `who` driven by a human input that walks to `goal(world)` and stays there; returns the
/// fail lines rendered in English.
fn human_walk(who: Slot, goal: impl Fn(&xivsim_sim_core::World) -> Option<xivsim_sim_core::Vec2>, until_s: f64) -> Vec<String> {
    use std::sync::Arc;
    use xivsim_pack::i18n::Localizer;
    use xivsim_sim_core::{ChoiceSetting, CommandKind, Pilot, PlayerCommand, RunConfig, RunMode, Sim, Vec2};
    let pack = loc().load().unwrap_or_else(|d| panic!("{d:#?}"));
    let mut cfg = RunConfig::new(RunMode::Mechanic { phase: "p1".into(), mechanic: "dolls_exhaust".into() }, "lpdu");
    for (k, v) in [("p1_tornado1", 0), ("p1_embolus1", 0)] {
        cfg.choices.insert(k.into(), ChoiceSetting::Fixed(v));
    }
    cfg.pilots[who.index()] = Pilot::Human;
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));
    let mut sim = Sim::start(defs, cfg, &mut host).unwrap();
    while sim.world.now() < until_s {
        let here = sim.world.player(who).pos;
        let dir = match goal(&sim.world) {
            Some(g) if g.distance(here) > 0.3 => (g - here).normalized(),
            _ => Vec2::ZERO,
        };
        let r = sim.step(&[PlayerCommand { slot: who, kind: CommandKind::Move { dir } }], &mut host);
        assert!(r.script_error.is_none(), "{:?}", r.script_error);
        if r.ended {
            break;
        }
    }
    let text = Localizer::new(&pack, None).unwrap();
    sim.world.fails.iter().filter(|f| f.listed).map(|f| text.render("en", &f.text)).collect()
}

#[test]
fn tea_p1_contact_fails_fire_with_the_godot_sentences() {
    // Never triggered by the LPDU bots of the oracle journals: a human r2 walks into the south tornado (rage1, P1:286
    // with north 0) and stays: void zone after 1 s (P1:741-753), then the Embolus that Pressurize leaves there at
    // 40.77 s (P1:478-487, embolus1 = 0 skips the west one) touches it (P1:727-731). Sentences P1:751, P1:729.
    // (Its straight walk from the dolls spot also crosses another tornado's zone for more than 1 s: one warning per
    // tornado key, `role + key`, P1:746-750.)
    let fails = human_walk(Slot::R2, |w| w.npc_by_key("rage1").map(|n| n.pos), 42.0);
    let void = "Ranged 2 stood in a Liquid Rage void zone.".to_string();
    let touch = "Ranged 2 touched an Embolus (Outburst).".to_string();
    assert_eq!(fails.iter().filter(|f| **f == void).count(), 2, "{fails:#?}");
    assert_eq!(fails.iter().filter(|f| **f == touch).count(), 1, "{fails:#?}");
    assert!(fails.iter().position(|f| *f == void) < fails.iter().position(|f| *f == touch));
}

#[test]
fn tea_p1_doll_fed_early_fails() {
    // A human m1 walks onto Living Liquid right after the doll tethers (35.65 s): its doll follows at 0.3 y
    // (P1:405) and touches the boss once feeding is allowed (40 s, P1:734-739); Reducible Complexity 1.07 s later is
    // before the melee's 44 s (P1:763-768).
    let fails = human_walk(Slot::M1, |w| if w.now() > 35.7 { w.npc_by_key("liquid").map(|n| n.pos) } else { None }, 43.0);
    let early = "Doll of Melee 1 fed above 25% HP (Reducible Complexity).".to_string();
    assert_eq!(fails.iter().filter(|f| **f == early).count(), 1, "{fails:#?}");
}

/// Runs one P2 mechanic with `who` driven by a human input walking to `goal(world)` (None = stand still) until phase
/// time `until_s`, all the listed choices forced; returns the fail lines rendered in English.
fn p2_human_walk(mechanic: &str, choices: &[(&str, u32)], who: Slot,
    goal: impl Fn(&xivsim_sim_core::World) -> Option<xivsim_sim_core::Vec2>, until_s: f64) -> Vec<String> {
    use std::sync::Arc;
    use xivsim_pack::i18n::Localizer;
    use xivsim_sim_core::{ChoiceSetting, CommandKind, Pilot, PlayerCommand, RunConfig, RunMode, Sim, Vec2};
    let pack = loc().load().unwrap_or_else(|d| panic!("{d:#?}"));
    let mut cfg = RunConfig::new(RunMode::Mechanic { phase: "p2".into(), mechanic: mechanic.into() }, "lpdu");
    for (k, v) in choices {
        cfg.choices.insert((*k).into(), ChoiceSetting::Fixed(*v));
    }
    cfg.pilots[who.index()] = Pilot::Human;
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));
    let mut sim = Sim::start(defs, cfg, &mut host).unwrap();
    while sim.world.now() < until_s {
        let here = sim.world.player(who).pos;
        let dir = match goal(&sim.world) {
            Some(g) if g.distance(here) > 0.3 => (g - here).normalized(),
            _ => Vec2::ZERO,
        };
        let r = sim.step(&[PlayerCommand { slot: who, kind: CommandKind::Move { dir } }], &mut host);
        assert!(r.script_error.is_none(), "{:?}", r.script_error);
        if r.ended {
            break;
        }
    }
    let text = Localizer::new(&pack, None).unwrap();
    sim.world.fails.iter().filter(|f| f.listed).map(|f| text.render("en", &f.text)).collect()
}

/// The menu choices of the oracle's seed-1 default run (header `draws`). The Limit Cut numbers are the attribution the
/// Godot-era run gave with the player on T1 (the focus seat of `p2_human_walk`), written for every role
/// (p2_lc_low / p2_lc_low_order / p2_lc_high_order).
const P2_DEFAULT: &[(&str, u32)] = &[("p2_lc_low", 20), ("p2_lc_low_order", 9), ("p2_lc_high_order", 1),
    ("p2_blaster_axis", 3), ("p2_nisi_initial", 1), ("p2_chakram_axis", 1), ("p2_chakram_t1", 6), ("p2_chakram_t2", 2),
    ("p2_ice_tank", 1), ("p2_enum", 3), ("p2_lightning_dps", 1), ("p2_water_healer", 0)];

#[test]
fn tea_p2_hawk_blaster_kills_a_player_left_in_the_middle() {
    // A human r1 never leaves its Limit Cut start spot (P_START r1 = 98.1, 101.9, 2.3 y from the centre): the centre
    // salvo k = 4 (4.13 + 2.2 * 4 = 12.93 s, P2:218-219, P2:561) kills it; radius 10 - 0.2 (P2:567-568). Sentence P2:569.
    let fails = p2_human_walk("limit_cut", P2_DEFAULT, Slot::R1, |_| None, 13.2);
    let hawk = "DEATH: Ranged 1 was hit by Hawk Blaster.".to_string();
    assert_eq!(fails.iter().filter(|f| **f == hawk).count(), 1, "{fails:#?}");
}

#[test]
fn tea_p2_human_walking_onto_a_bearer_of_another_letter_is_a_deadly_contact() {
    // R13 (user ruling 2026-12-02): no push between players. A human t1 (4 supports hold a Nisi at the start, one
    // letter each) walks onto the position of h1, which holds another letter: the contact is mortal, one line per seat.
    let fails = p2_human_walk("nisi_chakrams_water_lightning_1", P2_DEFAULT, Slot::T1,
        |w| Some(w.player(Slot::H1).pos), 90.0);
    let touched: Vec<&String> = fails.iter().filter(|f| f.contains("touched with different Nisi")).collect();
    assert!(!touched.is_empty(), "{fails:#?}");
    assert!(touched.iter().all(|f| f.contains("Tank 1") || f.contains("Healer 1")), "{touched:#?}");
}

#[test]
fn tea_p2_walking_into_the_liquid_rage_wipes() {
    // Missiles start (84 s, skip_to(4)): the 1st tornado stands on waymark D (P2:404, 86.238, 100.036); a human r1 on
    // its missile spot (103.3, 117.4) walks into it before the Ice freezes it (96.78 s + 2 s): one wipe line, the
    // tornado reported once (P2:1739-1764).
    let fails = p2_human_walk("missiles_enumeration", P2_DEFAULT, Slot::R1, |w| w.npc_by_key("rage0").map(|n| n.pos), 90.0);
    let wipe = "WIPE: Ranged 1 walked into the Liquid Rage tornado.".to_string();
    assert_eq!(fails.iter().filter(|f| **f == wipe).count(), 1, "{fails:#?}");
}

/// Like `p2_human_walk`, for any phase; the human seat is also the focus seat (the seat of "you", Godot `player_role_key`).
fn human_walk_in(phase: &str, mechanic: &str, choices: &[(&str, u32)], who: Slot,
    goal: impl Fn(&xivsim_sim_core::World) -> Option<xivsim_sim_core::Vec2>, until_s: f64) -> Vec<String> {
    use std::sync::Arc;
    use xivsim_pack::i18n::Localizer;
    use xivsim_sim_core::{ChoiceSetting, CommandKind, Pilot, PlayerCommand, RunConfig, RunMode, Sim, Vec2};
    let pack = loc().load().unwrap_or_else(|d| panic!("{d:#?}"));
    let mut cfg = RunConfig::new(RunMode::Mechanic { phase: phase.into(), mechanic: mechanic.into() }, "lpdu");
    for (k, v) in choices {
        cfg.choices.insert((*k).into(), ChoiceSetting::Fixed(*v));
    }
    cfg.pilots[who.index()] = Pilot::Human;
    cfg.focus = who;
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));
    let mut sim = Sim::start(defs, cfg, &mut host).unwrap();
    while sim.world.now() < until_s {
        let here = sim.world.player(who).pos;
        let dir = match goal(&sim.world) {
            Some(g) if g.distance(here) > 0.3 => (g - here).normalized(),
            _ => Vec2::ZERO,
        };
        let r = sim.step(&[PlayerCommand { slot: who, kind: CommandKind::Move { dir } }], &mut host);
        assert!(r.script_error.is_none(), "{:?}", r.script_error);
        if r.ended {
            break;
        }
    }
    let text = Localizer::new(&pack, None).unwrap();
    sim.world.fails.iter().filter(|f| f.listed).map(|f| text.render("en", &f.text)).collect()
}

/// The menu choices of the P3 oracle's seed-1 default run (header `draws`), without the Wormhole numbers: the Godot run
/// gave them around the player (a hidden shuffle, the player's number swapped onto the focus seat), so the same
/// attribution is written for every role per test (`p3_choices`).
const P3_DEFAULT: &[(&str, u32)] = &[("p3_stasis_cc", 1), ("p3_stasis_sup", 0), ("p3_stasis_dps", 13), ("p3_inc_alex", 0),
    ("p3_inc_tethers", 19), ("p3_inc_spheres", 17), ("p3_heart_dir", 5), ("p3_inc_descend", 1), ("p3_inc_tank", 1),
    ("p3_inc_dps", 11), ("p3_wh_bj", 1), ("p3_wh_layout", 0), ("p3_ih_target", 1), ("p3_enum", 2), ("p3_chakram_t1", 0),
    ("p3_chakram_t2", 0), ("_p3_chakram_t2_alt", 2)];

/// `P3_DEFAULT` with the Wormhole numbers (p3_wh_low, p3_wh_low_order, p3_wh_high_order).
fn p3_choices(wh: [u32; 3]) -> Vec<(&'static str, u32)> {
    let mut out = P3_DEFAULT.to_vec();
    out.extend([("p3_wh_low", wh[0]), ("p3_wh_low_order", wh[1]), ("p3_wh_high_order", wh[2])]);
    out
}

#[test]
fn tea_p3_restraining_order_too_short_kills_both() {
    // Temporal Stasis, default debuffs: Restraining Order on t1 (supports perm 0) and r1 (DPS perm 13), P3:492-498. A
    // human t1 never leaves its start spot (P_START 106.1, 114.0): the tether is under 30 y at Surety (18.5 s), both
    // die with the sentence of P3:820.
    let fails = human_walk_in("p3", "temporal_stasis", &p3_choices([62, 1, 6]), Slot::T1, |_| None, 19.0);
    for who in ["Tank 1", "Ranged 1"] {
        let p = format!("DEATH: {who}: Restraining Order tether too short (");
        assert_eq!(fails.iter().filter(|f| f.starts_with(&p) && f.ends_with(" y < 30).")).count(), 1, "{fails:#?}");
    }
}

#[test]
fn tea_p3_unsoaked_wormhole_is_a_confession_wipe() {
    // Wormhole, default: the human r1 is number 6 (p3_wh_low = 23, p3_wh_low_order = 7, p3_wh_high_order = 3: the
    // attribution of the Godot run with the player on r1) and should soak the east hole at Repentance 1 (171.2 s,
    // WH_SOAKERS P3:196). Standing still in the middle, nobody soaks it: the wipe line of P3:1777.
    let fails = human_walk_in("p3", "wormhole", &p3_choices([23, 7, 3]), Slot::R1, |_| None, 171.5);
    let wipe = "WIPE: Confession (wormhole east not soaked at Repentance 1).".to_string();
    assert_eq!(fails.iter().filter(|f| **f == wipe).count(), 1, "{fails:#?}");
}

#[test]
fn tea_p3_incinerating_heat_alone_fails() {
    // Incinerating Heat on the OT (p3_ih_target = 1): a human t2 walks to the north edge, the 7 others stack in the
    // middle (P3:1905): 1/8 in the stack (P3:1921) and its own death (P3:1923).
    let fails = human_walk_in("p3", "incinerating_heat_enumeration", &p3_choices([23, 7, 8]), Slot::T2,
        |_| Some(xivsim_sim_core::Vec2::new(100.0, 84.0)), 186.0);
    assert!(fails.contains(&"Incinerating Heat on Tank 2: 1/8 players in the stack.".to_string()), "{fails:#?}");
    assert!(fails.contains(&"DEATH: Tank 2: Incinerating Heat shared by only 1 players.".to_string()), "{fails:#?}");
}

/// The values of the P4 oracle's seed-1 default run (oracle/parity/p4_schema2 header `draws`), without the three deals
/// (Final Word, Fate alpha, Fate beta): the Godot run dealt them with a hidden shuffle and the player's role swapped in,
/// so the same attribution is written for every role per test (`p4_choices`).
const P4_DEFAULT: &[(&str, u32)] = &[("p4_fw_light", 1), ("p4_fw_dark", 0),
    ("p4_opt_order", 1), ("p4_opt_t1", 3), ("p4_opt_t2", 1), ("p4_alpha_ss", 6), ("p4_alpha_def", 2),
    ("p4_alpha_safe", 1),
    ("p4_alpha_ord1", 1), ("p4_alpha_ord2", 0), ("p4_beta_db", 5), ("p4_beta_lb", 7),
    ("p4_beta_mech", 0), ("p4_beta_jumper", 1),
    ("p4_beta_donut", 2), ("p4_beta_light_arrow", 0), ("p4_aj1_order", 4), ("p4_aj2_order", 3)];

/// `P4_DEFAULT` with the deals `[p4_fw_light_followers, p4_alpha_assault, p4_beta_light_ranks, p4_beta_light_kinds,
/// p4_beta_dark_kinds]` and the `extra` values (which replace the defaults).
fn p4_choices(deals: [u32; 5], extra: &[(&'static str, u32)]) -> Vec<(&'static str, u32)> {
    let mut out: Vec<(&str, u32)> = P4_DEFAULT.iter().filter(|(k, _)| !extra.iter().any(|(e, _)| e == k)).copied().collect();
    out.extend_from_slice(extra);
    out.extend([("p4_fw_light_followers", deals[0]), ("p4_alpha_assault", deals[1]), ("p4_beta_light_ranks", deals[2]),
        ("p4_beta_light_kinds", deals[3]), ("p4_beta_dark_kinds", deals[4])]);
    out
}

#[test]
fn tea_p4_standing_still_under_ordained_motion_kills() {
    // Final Word, Motion first (p4_fw_ordained = 1): a human t1 (the dark beacon, p4_fw_dark = 0) never moves; the
    // check at 21.4 s (FW_SNAP, P4:362) finds its smoothed speed under 1 y/s (P4:743-756) and kills it with the
    // sentence of P4:755.
    let fails = human_walk_in("p4", "final_word", &p4_choices([6, 4, 5, 5, 5], &[("p4_fw_ordained", 1)]), Slot::T1, |_| None, 22.0);
    let death = "DEATH: Tank 1 stood still during Final Word (Ordained Motion).".to_string();
    assert_eq!(fails.iter().filter(|f| **f == death).count(), 1, "{fails:#?}");
    assert_eq!(fails.len(), 1, "{fails:#?}");
}

#[test]
fn tea_p4_light_follower_starting_on_the_beacon_dies() {
    // Final Word, Stillness first: the human r1 is a light follower (p4_fw_light_followers = 18: ranks 3, 5, 6 of the six
    // non-beacons, r1 is the 5th; the attribution of the Godot run with the player forced to a light follower) and
    // stands next to the light beacon (OT on FW_LB, 100, 83) instead of 18 y away: Divine Retribution at the forced march
    // (25.6 s, P4:811-813).
    let fails = human_walk_in("p4", "final_word", &p4_choices([18, 10, 6, 0, 5], &[("p4_fw_ordained", 0)]), Slot::R1,
        |_| Some(xivsim_sim_core::Vec2::new(100.0, 85.0)), 26.0);
    let p = "DEATH: Ranged 1 started the forced march ";
    assert_eq!(fails.iter().filter(|f| f.starts_with(p) && f.ends_with(" y from the light beacon (>= 18 needed).")).count(), 1,
        "{fails:#?}");
}

#[test]
fn tea_p4_irresistible_grace_missed_fails() {
    // With order 1 > 4 > S, R2 can dodge all waves by moving from the south
    // cell to an already exploded cell after the first wave. Stay away from
    // the stack on T1 to isolate the placement error from a death to Judgment.
    use xivsim_sim_core::Vec2;
    let choices = p4_choices([6, 17, 5, 0, 5], &[("p4_aj1_order", 0), ("p4_ig1_target", 0)]);
    let fails = human_walk_in("p4", "almighty_judgment_1", &choices, Slot::R2, |world| {
        let z = if world.now() < 245.8 { 116.0 } else { 108.0 };
        Some(Vec2::new(92.0, z))
    }, 251.0);
    assert_eq!(fails, ["Ranged 2 missed the Irresistible Grace stack 1."]);

    // Staying south kills R2 on wave three. A KO must not generate a
    // second, misleading stack failure at the Grace impact.
    let dead = human_walk_in("p4", "almighty_judgment_1", &choices, Slot::R2,
        |_| Some(Vec2::new(92.0, 116.0)), 251.0);
    assert_eq!(dead, ["DEATH: Ranged 2 was hit by Almighty Judgment (wave 3)."]);
}

/// All-bot run of one mechanic with the listed choices fixed, stepped to phase time `until_s`; the sim is returned so the
/// test can read the world (markers, statuses, projections).
fn bots_until(phase: &str, mechanic: &str, choices: &[(&str, u32)], until_s: f64) -> xivsim_sim_core::Sim {
    use std::sync::Arc;
    use xivsim_sim_core::{ChoiceSetting, RunConfig, RunMode, Sim};
    let pack = loc().load().unwrap_or_else(|d| panic!("{d:#?}"));
    let mut cfg = RunConfig::new(RunMode::Mechanic { phase: phase.into(), mechanic: mechanic.into() }, "lpdu");
    for (k, v) in choices {
        cfg.choices.insert((*k).into(), ChoiceSetting::Fixed(*v));
    }
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));
    let mut sim = Sim::start(defs, cfg, &mut host).unwrap();
    while sim.world.now() < until_s {
        let r = sim.step(&[], &mut host);
        assert!(r.script_error.is_none(), "{:?}", r.script_error);
        if r.ended {
            break;
        }
    }
    sim
}

/// The Limit Cut number shown on each seat (marker `limit_cut_<n>`), in role order; 0 = none.
fn lc_markers_by_role(w: &xivsim_sim_core::World) -> Vec<u32> {
    use xivsim_sim_core::EntityRef;
    Slot::ALL.iter().map(|s| {
        w.headmarkers.iter().filter(|m| m.tgt == EntityRef::Player(*s))
            .filter_map(|m| m.marker.as_deref()?.strip_prefix("limit_cut_")?.parse::<u32>().ok()).next().unwrap_or(0)
    }).collect()
}

/// The roles (role order) bearing the status `name`.
fn bearers(w: &xivsim_sim_core::World, name: &str) -> Vec<&'static str> {
    use xivsim_sim_core::EntityRef;
    Slot::ALL.iter().filter(|s| w.has_status(EntityRef::Player(**s), name)).map(|s| s.key()).collect()
}

#[test]
fn tea_p2_limit_cut_numbers_follow_the_fixed_attribution_of_every_role() {
    // p2_lc_low = the four roles with 1 to 4 (combination 0 = t1 t2 h1 h2), p2_lc_low_order / p2_lc_high_order = their
    // numbers in role order (permutation 0 = 1 2 3 4 / 5 6 7 8).
    let ch = |low, lo, hi| -> Vec<(&'static str, u32)> {
        let mut c: Vec<_> = P2_DEFAULT.iter().filter(|(k, _)| !k.starts_with("p2_lc_")).copied().collect();
        c.extend([("p2_lc_low", low), ("p2_lc_low_order", lo), ("p2_lc_high_order", hi)]);
        c
    };
    let sim = bots_until("p2", "limit_cut", &ch(0, 0, 0), 3.0);
    assert_eq!(lc_markers_by_role(&sim.world), vec![1, 2, 3, 4, 5, 6, 7, 8]);
    // the last combination (m1 m2 r1 r2 low) and the last permutations (4 3 2 1 / 8 7 6 5)
    let sim = bots_until("p2", "limit_cut", &ch(69, 23, 23), 3.0);
    assert_eq!(lc_markers_by_role(&sim.world), vec![8, 7, 6, 5, 4, 3, 2, 1]);
}

#[test]
fn tea_p3_wormhole_numbers_follow_the_fixed_attribution_of_every_role() {
    let ch = |low, lo, hi| p3_choices([low, lo, hi]);
    let sim = bots_until("p3", "wormhole", &ch(0, 0, 0), 157.5);
    assert_eq!(lc_markers_by_role(&sim.world), vec![1, 2, 3, 4, 5, 6, 7, 8]);
    let sim = bots_until("p3", "wormhole", &ch(69, 23, 23), 157.5);
    assert_eq!(lc_markers_by_role(&sim.world), vec![8, 7, 6, 5, 4, 3, 2, 1]);
}

#[test]
fn tea_p4_final_word_debuffs_follow_the_fixed_attribution_of_every_role() {
    // beacons: p4_fw_light = t1, p4_fw_dark = r2; the six others (t2 h1 h2 m1 m2 r1) are ranks 1 to 6, combination 0 =
    // light followers 1 2 3 (t2 h1 h2).
    let sim = bots_until("p4", "final_word", &p4_choices([0, 10, 6, 0, 5], &[("p4_fw_light", 0), ("p4_fw_dark", 7)]), 16.0);
    assert_eq!(bearers(&sim.world, "contact_regulation"), vec!["t1"]);
    assert_eq!(bearers(&sim.world, "escape_detection"), vec!["r2"]);
    assert_eq!(bearers(&sim.world, "contact_prohibition"), vec!["t2", "h1", "h2"]);
    assert_eq!(bearers(&sim.world, "escape_prohibition"), vec!["m1", "m2", "r1"]);
    // beacons m1 / m2 (a second equal choice moves to the next role); last combination = ranks 4 5 6 of
    // (t1 t2 h1 h2 r1 r2) = h2 r1 r2 light
    let sim = bots_until("p4", "final_word", &p4_choices([19, 10, 6, 0, 5], &[("p4_fw_light", 4), ("p4_fw_dark", 4)]), 16.0);
    assert_eq!(bearers(&sim.world, "contact_regulation"), vec!["m1"]);
    assert_eq!(bearers(&sim.world, "escape_detection"), vec!["m2"]);
    assert_eq!(bearers(&sim.world, "contact_prohibition"), vec!["h2", "r1", "r2"]);
    assert_eq!(bearers(&sim.world, "escape_prohibition"), vec!["t1", "t2", "h1"]);
}

#[test]
fn tea_p4_fate_alpha_assault_follows_the_fixed_attribution_of_every_role() {
    // Shared Sentence t1, Defamation r2, Aggravated Assault = ranks 1 2 3 of the six others (t2 h1 h2): at 91 s the
    // projections of the Shared Sentence and of the Assaults are gone (they all stand at 70 s, before the reveals), the
    // others stand.
    let alive = |sim: &xivsim_sim_core::Sim| -> Vec<&'static str> {
        Slot::ALL.iter().filter(|s| sim.world.npc_by_key(&format!("proj_{}", s.key())).is_some()).map(|s| s.key()).collect()
    };
    let ch = p4_choices([6, 0, 5, 0, 5], &[("p4_alpha_ss", 0), ("p4_alpha_def", 7)]);
    assert_eq!(alive(&bots_until("p4", "fate_calibration_alpha", &ch, 70.0)), Slot::ALL.map(|s| s.key()).to_vec());
    assert_eq!(alive(&bots_until("p4", "fate_calibration_alpha", &ch, 91.5)), vec!["m1", "m2", "r1", "r2"]);
    // last combination: ranks 4 5 6 of (t1 t2 h1 h2 r1 r2)... with ss = m1, def = m2: the assaults are h2 r1 r2
    let ch = p4_choices([6, 19, 5, 0, 5], &[("p4_alpha_ss", 4), ("p4_alpha_def", 5)]);
    assert_eq!(alive(&bots_until("p4", "fate_calibration_alpha", &ch, 91.5)), vec!["t1", "t2", "h1", "m2"]);
}

#[test]
fn tea_p4_fate_beta_tethers_follow_the_fixed_attribution_of_every_role() {
    // dark beacon t1 (index 0), light beacon r2 (index 1); light followers = ranks 1 2 3 of (t2 h1 h2) with the kinds
    // 1 2 3 (indices 3 5 7 = t2 h1 h2), dark followers m1 m2 r1 with the kinds 3 2 1 (indices 2 4 6 = r1 m2 m1). The
    // short pair (5 4) is h1 m2, the long pair (7 6) is h2 m1.
    let ch = p4_choices([6, 4, 0, 0, 5], &[("p4_beta_db", 0), ("p4_beta_lb", 7)]);
    let sim = bots_until("p4", "fate_calibration_beta", &ch, 183.0);
    assert_eq!(bearers(&sim.world, "escape_detection_ordained"), vec!["t1"]);
    assert_eq!(bearers(&sim.world, "contact_regulation_ordained"), vec!["r2"]);
    assert_eq!(bearers(&sim.world, "contact_prohibition_ordained"), vec!["t2", "h1", "h2"]);
    assert_eq!(bearers(&sim.world, "escape_prohibition_ordained"), vec!["m1", "m2", "r1"]);
    assert_eq!(bearers(&sim.world, "house_arrest"), vec!["h1", "m2"]);
    assert_eq!(bearers(&sim.world, "restraining_order"), vec!["h2", "m1"]);
}

#[test]
fn tea_attribution_choices_cover_every_attribution_exactly_once() {
    // The default (random) draw is uniform over the options of each choice (`draw_index`), so the attribution is uniform
    // over all the full attributions when the product of the options of its choices is their number, each once: the
    // numbers 1 to 8 on the 8 roles (4 + 4 split: 70 * 24 * 24 = 8!), the 3 / 3 splits of the six non-beacons (20), the
    // six indices of the Fate beta (20 * 6 * 6 = 6!).
    let pack = loc().load().unwrap_or_else(|d| panic!("{d:#?}"));
    let n = |k: &str| {
        let items = &pack.choice_info[k].items;
        let mut sorted = items.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), items.len(), "{k}: duplicate options");
        items.len()
    };
    assert_eq!(n("p2_lc_low") * n("p2_lc_low_order") * n("p2_lc_high_order"), 40320);
    assert_eq!(n("p3_wh_low") * n("p3_wh_low_order") * n("p3_wh_high_order"), 40320);
    assert_eq!(n("p4_fw_light_followers"), 20);
    assert_eq!(n("p4_alpha_assault"), 20);
    assert_eq!(n("p4_beta_light_ranks") * n("p4_beta_light_kinds") * n("p4_beta_dark_kinds"), 720);
}

#[test]
fn tea_p1_session_and_direct_paths_agree() {
    // the whole phase, Prayer case (clean since the user ruling R1 of 2026-12-02: the healers wait out Fluid Strike),
    // focus r1 as in the oracle
    let mut a = RunSpec::new("p1", Select::Phase, "lpdu");
    a.choices = vec![("p1_tornado1".into(), 2), ("p1_tornado2".into(), 5), ("p1_hand1".into(), 1), ("p1_embolus1".into(), 1),
        ("p1_throttle_a".into(), 6), ("p1_throttle_b".into(), 3)];
    a.focus = Some(Slot::R1);
    let s = execute(&loc(), &a).unwrap();
    a.direct = true;
    let d = execute(&loc(), &a).unwrap();
    assert!(s.used_session && !d.used_session);
    assert!(s.ended && d.ended);
    assert_eq!((s.fail_count, d.fail_count), (0, 0));
    assert_eq!(s.journal, d.journal, "session and direct journals differ");
}

/// French texts: no key of en falls back, the placeholders are the same, fail messages and NPC names render in French.
#[test]
fn tea_french_texts_are_complete_and_render() {
    use xivsim_pack::i18n::Localizer;
    use xivsim_sim_core::{GameRef, GameSheet, Text, TextArg};
    let pack = loc().load().unwrap_or_else(|d| panic!("{d:#?}"));
    let l = Localizer::new(&pack, None).unwrap();
    assert_eq!(l.missing_keys("fr"), Vec::<String>::new(), "keys of en.ftl without a French text");
    let who = |s: &str| ("who", TextArg::Raw(s.into()));
    assert_eq!(l.render("fr", &Text::with("tea-p1-fail-fluid-swing", vec![who("Tank 1")])), "Tank 1 s'est pris Coup fluide.");
    assert_eq!(l.render("en", &Text::with("tea-p1-fail-fluid-swing", vec![who("Tank 1")])), "Tank 1 was hit by Fluid Swing.");
    let death = Text::with("fail-death", vec![("reason", TextArg::Text(Box::new(Text::with("tea-p1-fail-fluid-strike", vec![who("MT")]))))]);
    assert_eq!(l.render("fr", &death), "MORT : MT s'est pris Frappe fluide.");
    // an NPC named by its BNpcName id (ids.toml name_id), in each language
    let npc = Text::with(xivsim_sim_core::types::keys::GAME_NAME, vec![("name", TextArg::Game(GameRef { sheet: GameSheet::BNpcName, id: 9211 }))]);
    assert_eq!(l.render("en", &npc), "Living Liquid");
    assert_eq!(l.render("fr", &npc), "Liquide vivant");
    assert_eq!(l.render("ja", &npc), "リビングリキッド");
}

/// Game names by id (06 §6): `packs/*/locales/game.<lang>.toml` are generated by `tools/names` (and committed).
#[test]
fn tea_game_names_follow_the_language_with_the_english_fallback() {
    use xivsim_pack::i18n::Localizer;
    use xivsim_sim_core::{GameRef, GameSheet, Text, TextArg};
    let pack = loc().load().unwrap_or_else(|d| panic!("{d:#?}"));
    if !pack.locales.game.contains_key("fr") {
        eprintln!("skip: packs/*/locales/game.fr.toml not generated (python tools/names/gen_names.py packs/common packs/tea)");
        return;
    }
    let l = Localizer::new(&pack, None).unwrap();
    let name = |lang: &str, sheet, id| l.game_name(lang, GameRef { sheet, id });
    // Action 18864 (i18n-sources.md 4.6), then statuses, NPC name (NameID 9042), place and jobs
    assert_eq!(name("en", GameSheet::Action, 18864), "Fluid Swing");
    assert_eq!(name("fr", GameSheet::Action, 18864), "Coup fluide");
    assert_eq!(name("de", GameSheet::Action, 18864), "Flüssiger Schwung");
    assert_eq!(name("ja", GameSheet::Action, 18864), "フルイドスイング");
    assert_eq!(name("en", GameSheet::Status, 700), "Throttle");
    assert_eq!(name("fr", GameSheet::Status, 700), "Suffocation");
    assert_eq!(name("fr", GameSheet::Status, 2142), "Compression aqueuse");
    assert_eq!(name("fr", GameSheet::BNpcName, 9042), "Alexander parfait");
    assert_eq!(name("fr", GameSheet::TerritoryType, 887), "Univers différentiel");
    assert_eq!(name("fr", GameSheet::PlaceName, 3017), "Univers différentiel");
    assert_eq!(name("fr", GameSheet::ClassJob, 21), "guerrier", "ClassJob 21 = WAR, from packs/common");
    // an id the game gives no name (empty in every language) ends the chain on the visible placeholder
    assert_eq!(name("fr", GameSheet::Action, 18545), "Action#18545");
    // a language without a file reads English
    assert_eq!(name("es", GameSheet::Action, 18864), "Fluid Swing");
    // rendered through a Text, as the UI and the journal do
    let t = Text::with(xivsim_sim_core::types::keys::GAME_NAME, vec![("name", TextArg::Game(GameRef { sheet: GameSheet::Action, id: 18864 }))]);
    assert_eq!(l.render("fr", &t), "Coup fluide");
    assert_eq!(l.render("en", &t), "Fluid Swing");
}

/// The NAUR and JP strats are skeletons that inherit everything from LPDU (03 §3.8.1): the same run gives the same
/// journal, for one mechanic of each of the four phases and for a whole phase.
#[test]
fn tea_skeleton_strats_run_exactly_like_their_base() {
    let cases: [(&str, Select, &[(&str, u32)]); 5] = [
        ("p1", Select::Mech("protean_1".into()), &[("p1_tornado1", 5), ("p1_tornado2", 1)]),
        ("p2", Select::Mech("limit_cut".into()), &[]),
        ("p3", Select::Mech("wormhole".into()), &[]),
        ("p4", Select::Mech("almighty_judgment_1".into()), &[]),
        ("p1", Select::Phase, &[("p1_tornado1", 2), ("p1_hand1", 1)]),
    ];
    let pack = loc().load().unwrap_or_else(|d| panic!("{d:#?}"));
    for key in ["naur", "jp"] {
        assert_eq!(pack.strats[key].base.as_deref(), Some("lpdu"));
    }
    let mut compared = 0;
    for (phase, sel, choices) in cases {
        let run = |strat: &str| {
            let mut a = RunSpec::new(phase, sel.clone(), strat);
            a.choices = choices.iter().map(|(k, v)| (k.to_string(), *v)).collect();
            a.focus = Some(Slot::R1);
            execute(&loc(), &a)
        };
        let Ok(base) = run("lpdu") else { continue };
        assert!(!base.journal.is_empty());
        for key in ["naur", "jp"] {
            let r = run(key).unwrap_or_else(|e| panic!("{key} {phase}: {e:?}"));
            // the header names the strat (and the logic hash covers the strat files it reads); every event is the same
            let (rh, bh) = (r.journal.lines().next().unwrap(), base.journal.lines().next().unwrap());
            assert!(rh.contains(&format!("\"strat\":\"{key}\"")) && bh.contains("\"strat\":\"lpdu\""));
            assert!(r.journal.lines().skip(1).eq(base.journal.lines().skip(1)), "{key} {phase}: events differ from lpdu");
            assert_eq!((r.fail_count, r.ended), (base.fail_count, base.ended));
        }
        compared += 1;
    }
    assert!(compared >= 3, "only {compared} case(s) could be run");
}

/// R10 / R12 (user rulings 2026-12-02): with the bots' practice setting, the OT bot hit by Spin Crusher
/// (p2_ot_cleave = 1) survives: the same death line is recorded and counted, the seat is not dead, the verdict says
/// "completed with prevented deaths" (a bot's) and is not clean. The players' setting alone does not cover a bot seat.
/// Off, the journal has no trace of the settings and the OT dies as before.
#[test]
fn tea_immortal_prevents_the_death_but_records_it() {
    let mut a = RunSpec::new("p2", Select::Mech("nisi_chakrams_water_lightning_1".into()), "lpdu");
    a.choices = vec![("p2_ot_cleave".into(), 1), ("p2_nisi_initial".into(), 1)];
    let off = execute(&loc(), &a).unwrap();
    a.immortal_players = true;
    let players_only = execute(&loc(), &a).unwrap();
    assert_eq!(players_only.dead, vec!["t2".to_string()], "the players' setting does not cover a bot");
    a.immortal_players = false;
    a.immortal_bots = true;
    let on = execute(&loc(), &a).unwrap();
    assert_eq!((off.fail_count, on.fail_count), (1, 1));
    assert_eq!(off.dead, vec!["t2".to_string()]);
    assert!(on.dead.is_empty(), "{:?}", on.dead);
    assert_eq!((on.prevented_deaths_players, on.prevented_deaths_bots), (0, 1));
    assert!(!on.clean && !off.clean);
    let verdict = |j: &str| j.lines().last().unwrap().to_string();
    assert!(verdict(&on.journal).contains(
        "\"outcome\":\"completed_with_prevented_deaths\",\"prevented_deaths\":1,\"prevented_deaths_players\":0,\"prevented_deaths_bots\":1"
    ), "{}", verdict(&on.journal));
    assert!(verdict(&on.journal).contains("\"dead\":[]"));
    assert!(!off.journal.contains("prevented_deaths") && !off.journal.contains("\"immortal"));
    assert!(on.journal.lines().next().unwrap().contains("\"immortal_bots\":true"));
    // the same death line in both
    let fails = |j: &str| j.lines().filter(|l| l.contains("\"ev\":\"fail\"")).map(|l| l.split("\"text\":").nth(1).unwrap_or("").to_string()).collect::<Vec<_>>();
    assert_eq!(fails(&on.journal), fails(&off.journal));
}

/// R10: party seats only: the P4 Fate projections / clones (NPCs) come and go exactly as without the setting.
#[test]
fn tea_immortal_leaves_the_p4_clones_alone() {
    let mut a = RunSpec::new("p4", Select::Mech("fate_calibration_alpha".into()), "lpdu");
    let off = execute(&loc(), &a).unwrap();
    a.immortal_players = true;
    a.immortal_bots = true;
    let on = execute(&loc(), &a).unwrap();
    let npc_lines = |j: &str| j.lines().filter(|l| l.contains("\"ev\":\"npc_removed\"") || l.contains("\"ev\":\"npc_spawned\"")).map(|s| s.to_string()).collect::<Vec<_>>();
    let removed = npc_lines(&off.journal);
    assert!(removed.iter().any(|l| l.contains("npc_removed")), "the mechanic removes NPCs");
    assert_eq!(npc_lines(&on.journal), removed);
}

/// R18: Temporal Stasis opens a time stop from the cast + 9.07 s to + 18.05 s (the two decor orders of `decor.toml`, the
/// replays' own instants); no seat walks inside it, a human holding a key or a bot (R7: the same rule) alike, and both walk
/// outside it.
#[test]
fn tea_p3_time_stop_holds_every_seat_between_the_decor_orders() {
    use std::sync::Arc;
    use xivsim_sim_core::{ChoiceSetting, CommandKind, Pilot, PlayerCommand, RunConfig, RunMode, Sim, Vec2};
    let pack = loc().load().unwrap_or_else(|d| panic!("{d:#?}"));
    let mut cfg = RunConfig::new(RunMode::Mechanic { phase: "p3".into(), mechanic: "temporal_stasis".into() }, "lpdu");
    for (k, v) in P3_DEFAULT {
        cfg.choices.insert((*k).into(), ChoiceSetting::Fixed(*v));
    }
    cfg.pilots[Slot::R1.index()] = Pilot::Human;
    cfg.focus = Slot::R1;
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let cast = defs.phases[2].entries.iter().find(|e| e.call == "stasis_cast").unwrap().fire_tick;
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));
    let mut sim = Sim::start(defs, cfg, &mut host).unwrap();
    let (from, to) = (cast + (9.07 * 60.0f64).round() as u64, cast + (18.05 * 60.0f64).round() as u64);
    // positions by phase tick of the human and of two bots; the human holds "east" from half a second before the window
    let mut seen: std::collections::BTreeMap<u64, [Vec2; 3]> = Default::default();
    while sim.world.now() < 27.0 {
        let w = &sim.world;
        seen.insert(w.clock.phase_tick, [w.player(Slot::R1).pos, w.player(Slot::M1).pos, w.player(Slot::H2).pos]);
        let r = sim.step(&[PlayerCommand { slot: Slot::R1, kind: CommandKind::Move { dir: Vec2::new(if sim.world.clock.phase_tick + 30 >= from { 1.0 } else { 0.0 }, 0.0) } }], &mut host);
        assert!(r.script_error.is_none(), "{:?}", r.script_error);
        if r.ended {
            break;
        }
    }
    // the window is the one of the decor orders: 9.07 s and 18.05 s after the cast's entry
    let stops: Vec<_> = sim.world.time_stops.iter().map(|s| (s.from, s.to, s.exempt.clone())).collect();
    assert_eq!(stops, vec![(from, to, vec!["alex".to_string(), "bj".to_string(), "cc".to_string()])]);
    // inside: not a step (from the first tick of the window to its last one)
    for who in 0..3 {
        for t in from + 1..to {
            assert_eq!(seen[&t][who], seen[&(from + 1)][who], "seat {who} moved at tick {t}");
        }
    }
    // outside: the human walks right up to the window (it is not held by the debuff alone), and the bots walk again after it
    // (the strat's `stasis_unfreeze` move; the human is dead by then: Restraining Order too short)
    assert_ne!(seen[&(from - 5)][0], seen[&(from + 1)][0], "the human was held before the window");
    assert!((1..3).any(|w| seen[&(to + 5)][w] != seen[seen.keys().last().unwrap()][w]), "the bots are still held after the window");
}
