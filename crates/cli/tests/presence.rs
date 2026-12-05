//! Boss presence of the TEA pack (user ruling R22, docs/night/user-rulings.md): when a boss is targetable, when it is
//! away, where it comes back. Instants are those of the replay `2026.12.02 23.12.50` (op 373 category 0x36 = targetable,
//! op 681 = shown / hidden), converted to phase time with the cast starts the pack's timelines share with the replay.
//! The run is the spectator one (eight bots); the checks read the `npc_state` / `npc_teleport` events the engine writes.

use std::path::PathBuf;
use std::sync::Arc;

use xivsim_pack::i18n::Localizer;
use xivsim_sim_core::{RunConfig, RunMode, Sim, SimEvent, Vec2};
use xivsim_sim_script::ScriptHost;

use xivsim_cli::run::PackLoc;

#[derive(Debug, Clone)]
enum Ev {
    State { t: f64, id: String, targetable: bool, visible: bool },
    Teleport { t: f64, id: String, pos: Vec2 },
    Removed { t: f64, id: String },
}

fn run_phase(phase: &str, start: &str, choices: &[(&str, u32)]) -> (Vec<Ev>, Sim) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let loc = PackLoc::new(root.join("../../packs/tea"), Some(root.join("../../packs/common")));
    let pack = loc.load().unwrap_or_else(|d| panic!("{d:#?}"));
    let mut cfg = RunConfig::new(RunMode::Phase { phase: phase.into(), start: start.into() }, "lpdu");
    for (k, v) in choices {
        cfg.choices.insert((*k).into(), xivsim_sim_core::ChoiceSetting::Fixed(*v));
    }
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));
    let mut sim = Sim::start(defs, cfg, &mut host).unwrap();
    let _ = Localizer::new(&pack, None).unwrap();
    let mut out = Vec::new();
    let mut names = std::collections::HashMap::new();
    loop {
        let r = sim.step(&[], &mut host);
        assert!(r.script_error.is_none(), "{:?}", r.script_error);
        for e in sim.drain_events() {
            let t = e.phase_tick as f64 / 60.0;
            match e.ev {
                SimEvent::NpcState { id, targetable, visible } => {
                    let j = sim.world.npc(id).map(|n| n.journal_id.clone()).unwrap_or_default();
                    names.insert(id, j.clone());
                    out.push(Ev::State { t, id: j, targetable, visible });
                }
                SimEvent::NpcTeleported { id, pos } => {
                    let j = sim.world.npc(id).map(|n| n.journal_id.clone()).unwrap_or_default();
                    out.push(Ev::Teleport { t, id: j, pos });
                }
                SimEvent::NpcRemoved { id } => {
                    if let Some(j) = names.get(&id) {
                        out.push(Ev::Removed { t, id: j.clone() });
                    }
                }
                _ => {}
            }
        }
        if r.ended {
            break;
        }
    }
    (out, sim)
}

/// Times at which `prefix` (an oid, e.g. "2C53") became targetable (`true`) or untargetable (`false`); an NPC spawns
/// targetable, repeated values (a visibility change) are not changes.
fn targetable_changes(evs: &[Ev], prefix: &str) -> Vec<(f64, bool)> {
    let mut last = std::collections::HashMap::new();
    let mut out = Vec::new();
    for e in evs {
        if let Ev::State { t, id, targetable, .. } = e {
            if id.starts_with(prefix) {
                let prev = last.insert(id.clone(), *targetable).unwrap_or(true);
                if prev != *targetable {
                    out.push((*t, *targetable));
                }
            }
        }
    }
    out
}

fn near(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

fn assert_changes(got: &[(f64, bool)], want: &[(f64, bool)], what: &str) {
    assert_eq!(got.len(), want.len(), "{what}: {got:?} vs {want:?}");
    for (g, w) in got.iter().zip(want) {
        assert!(g.1 == w.1 && near(g.0, w.0, 0.1), "{what}: {got:?} vs {want:?}");
    }
}

#[test]
fn p3_alexander_prime_is_targetable_only_in_the_windows_of_the_replay() {
    let (evs, _) = run_phase("p3", "temporal_stasis", &[]);
    // [replay 23.12.50 op 373 0x36 - 291.36] 318.08 / 348.00 / 407.54 / 439.34 / 481.15 / (512.86 / 514.02 blink) -> the
    // pack follows the Divine Judgment cast for the last return (222.7); the Summon part is the Godot vanish.
    let got: Vec<(f64, bool)> = targetable_changes(&evs, "2C53");
    let want = [
        (0.02, false),
        (26.72, true),
        (56.57, false),
        (116.18, true),
        (147.98, false),
        (189.79, true),
        (215.53, false),
        (222.7, true),
    ];
    // the first entry (spawn) is at tick 0 or 1
    assert_changes(&got, &want, "alexander prime");
}

#[test]
fn p3_alexander_prime_comes_back_to_the_middle_after_the_enumerations() {
    let (evs, _) = run_phase("p3", "temporal_stasis", &[]);
    // [replay] MOVE (100 ; 100) at 481.95 = 190.59, after the enumeration hit (190.3) and 3.95 s before Mega Holy.
    let tp: Vec<&Ev> = evs
        .iter()
        .filter(|e| matches!(e, Ev::Teleport { id, pos, t } if id.starts_with("2C53") && *t > 150.0 && *t < 200.0 && pos.distance(Vec2::new(100.0, 100.0)) < 0.5))
        .collect();
    assert_eq!(tp.len(), 1, "{tp:?}");
    match tp[0] {
        Ev::Teleport { t, .. } => assert!(near(*t, 190.59, 0.1), "{t}"),
        _ => unreachable!(),
    }
    // it was untargetable and on the edge until then: no teleport to the middle between 150 and 190
    assert!(!evs.iter().any(|e| matches!(e, Ev::Teleport { id, pos, t } if id.starts_with("2C53") && *t > 150.0 && *t < 190.0
        && pos.distance(Vec2::new(100.0, 100.0)) < 5.0)));
}

#[test]
fn p3_stasis_inception_and_wormhole_pairs_are_never_targetable_but_the_adds_are_for_a_while() {
    let (evs, _) = run_phase("p3", "temporal_stasis", &[]);
    // [replay] no 0x36 = 1 on Brute Justice / Cruise Chaser between 297.86 and 514.02; 1 at 514.02 (CC) / 514.99 (BJ),
    // 0 at 535.04 / 553.77 (= 222.66 / 223.63 and 243.68 / 262.41 in phase time).
    let cc = targetable_changes(&evs, "2C4E");
    assert!(cc.iter().all(|(t, tg)| !*tg || *t > 222.0), "{cc:?}");
    assert!(cc.iter().any(|(t, tg)| *tg && near(*t, 222.7, 0.1)), "{cc:?}");
    assert!(cc.iter().any(|(t, tg)| !*tg && near(*t, 243.68, 0.1)), "{cc:?}");
    let bj = targetable_changes(&evs, "2C4C");
    assert!(bj.iter().all(|(t, tg)| !*tg || *t > 222.0), "{bj:?}");
}

/// Instants at which the pair (oid prefix) goes from hidden to drawn (`true`) or back (`false`), in phase time.
fn visible_changes(evs: &[Ev], prefix: &str) -> Vec<(f64, bool)> {
    let mut last = std::collections::HashMap::new();
    let mut out = Vec::new();
    for e in evs {
        match e {
            Ev::State { t, id, visible, .. } if id.starts_with(prefix) => {
                let prev = last.insert(id.clone(), *visible).unwrap_or(true);
                if prev != *visible {
                    out.push((*t, *visible));
                }
            }
            // removal = the end of the presence (`robot_leave`)
            Ev::Removed { t, id } if id.starts_with(prefix) => {
                last.insert(id.clone(), true);
                out.push((*t, false));
            }
            _ => {}
        }
    }
    out
}

#[test]
fn p3_pair_is_drawn_at_the_replay_instants_not_at_the_formation() {
    let (evs, _) = run_phase("p3", "temporal_stasis", &[]);
    // [replay 23.12.50, op 681 on 0x4000c0a8 / c0a9; phase time = replay - 291.36, the Formation casts start at 340.93 / 432.24
    // = 49.57 / 140.88] shown at 352.13 / 442.97 = 60.77 / 151.61 (the Formations land at 53.5 / 144.8, so 7.3 / 6.8 s earlier),
    // hidden at 408.26 (CC) / 411.32 (BJ) = 116.90 / 119.96 and 474.80 / 477.81 = 183.44 / 186.45.
    for (oid, leave1, leave2) in [("2C4E", 116.90, 183.44), ("2C4C", 119.96, 186.45)] {
        let ch = visible_changes(&evs, oid);
        let shows: Vec<f64> = ch.iter().filter(|c| c.1 && c.0 < 200.0).map(|c| c.0).collect();
        assert!(shows.iter().any(|t| near(*t, 60.77, 0.1)), "{oid}: {ch:?}");
        assert!(shows.iter().any(|t| near(*t, 151.61, 0.1)), "{oid}: {ch:?}");
        assert!(!shows.iter().any(|t| *t > 53.0 && *t < 60.6), "{oid}: {ch:?}");
        assert!(!shows.iter().any(|t| *t > 144.0 && *t < 151.5), "{oid}: {ch:?}");
        for l in [leave1, leave2] {
            assert!(ch.iter().any(|c| !c.1 && near(c.0, l, 0.1)), "{oid} {l}: {ch:?}");
        }
    }
}

#[test]
fn p2_bosses_become_targetable_3_s_after_the_limit_cut_and_go_down_at_the_replay_instants() {
    let (evs, _) = run_phase("p2", "limit_cut", &[]);
    // [replay] 128.25 (= 33.2) on. Off: R23 moved the deaths to 0.1 s before the end of each enrage cast (BJ Final Sentence 213.85,
    // CC Eternal Darkness 223.85, cactbot 413.7 / 423.7); the replay kills (CC 280.86, BJ 291.41 = 185.8 / 196.35) no longer apply.
    for (oid, off) in [("2C4E", 223.75), ("2C4C", 213.75)] {
        let ch = targetable_changes(&evs, oid);
        let on = ch.iter().find(|(_, tg)| *tg).map(|c| c.0).unwrap();
        assert!(near(on, 33.2, 0.8), "{oid}: {ch:?}");
        let down = ch.iter().rev().find(|(_, tg)| !*tg).map(|c| c.0).unwrap();
        assert!(near(down, off, 0.1), "{oid}: {ch:?}");
    }
}

#[test]
fn p2_cruise_chaser_is_gone_between_the_limit_cut_dashes() {
    let (evs, _) = run_phase("p2", "limit_cut", &[]);
    // R27. [replay 23.12.50, Cruise Chaser 0x4000c0a9, phase time = replay - 95.065 (J Kick 125.235 = 30.17)] set in place
    // (op 939, then timeline 7747) at 105.398 / 110.069 / 114.723 / 119.378 and, with Brute Justice, at 125.108; Super
    // Blassty Charge hits at 108.135 / 112.726 / 117.352 / 122.019, its action timeline (hide/mon_sp002.tmb, C094) has the
    // model fully faded 21 frames = 0.70 s later. No presence packet (op 681) in between.
    let shows = [105.398, 110.069, 114.723, 119.378, 125.108].map(|t| t - 95.065);
    let hides = [108.135, 112.726, 117.352, 122.019].map(|t| t - 95.065 + 0.70);
    let ch: Vec<(f64, bool)> = visible_changes(&evs, "2C4E").into_iter().filter(|c| c.0 < 31.0).collect();
    let mut want = vec![(0.05, false)];
    for i in 0..4 {
        want.push((shows[i], true));
        want.push((hides[i], false));
    }
    want.push((shows[4], true));
    assert_changes(&ch, &want, "cruise chaser");
    // each return is a teleport at the same instant; the last one is the middle pair of the J Kick
    for (i, s) in shows.iter().enumerate() {
        let tp = evs.iter().find_map(|e| match e {
            Ev::Teleport { t, id, pos } if id.starts_with("2C4E") && near(*t, *s, 0.1) => Some(*pos),
            _ => None,
        });
        let pos = tp.unwrap_or_else(|| panic!("no teleport at {s}: {evs:?}"));
        if i == 4 {
            assert!(pos.distance(Vec2::new(104.0, 100.0)) < 0.01, "{pos:?}");
        }
    }
    // Brute Justice is drawn from the same instant (op 939 at 125.108), not before
    let bj: Vec<(f64, bool)> = visible_changes(&evs, "2C4C").into_iter().filter(|c| c.0 < 31.0).collect();
    assert_changes(&bj, &[(0.05, false), (shows[4], true)], "brute justice");
}

#[test]
fn p4_perfect_alexander_is_untargetable_while_it_is_away() {
    let (evs, _) = run_phase("p4", "final_word", &[]);
    // [replay] 0 at 721.73 / 809.53, 1 at 735.92 / 835.69 = 92.36 / 180.16 / 106.55 / 206.32; the pack's own timeline
    // (Godot) is 0.1 to 0.7 s later.
    let ch = targetable_changes(&evs, "2C55#0");
    let want = [(92.67, false), (107.0, true), (180.7, false), (207.0, true)];
    assert_changes(&ch, &want, "perfect alexander");
    for (g, r) in ch.iter().zip([92.36, 106.55, 180.16, 206.32]) {
        assert!(near(g.0, r, 0.8), "{g:?} vs replay {r}");
    }
}
