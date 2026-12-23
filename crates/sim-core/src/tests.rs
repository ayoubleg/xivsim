//! Unit tests of the rules, with the numbers of the GDScript sources, the spec and the oracle journals (cited).

use std::collections::BTreeMap;

use crate::config::{RunConfig, RunMode};
use crate::defs::*;
use crate::geom::{bearing_dir, CENTER};
use crate::journal::{fmt_float, snap};
use crate::types::*;
use crate::world::*;
use crate::{CommandKind, PlayerCommand};

pub(crate) fn defs() -> RunDefs {
    let mut status_defs = BTreeMap::new();
    status_defs.insert("water_res_down".to_string(), StatusDef { ids: vec![1025], stackable: false });
    status_defs.insert("nisi".to_string(), StatusDef { ids: vec![2222, 2223, 2137, 2138], stackable: false });
    status_defs.insert("stacky".to_string(), StatusDef { ids: vec![900], stackable: true });
    let mut npc_defs = BTreeMap::new();
    npc_defs.insert(
        "liquid".to_string(),
        NpcDef {
            oid: 0x2C47,
            name_id: 0,
            name: Some("tea-npc-living-liquid".into()),
            hitbox: 3.5,
            height: 6.0,
            color: None,
            visible: true,
            targetable: true,
            enemy_list: false,
        },
    );
    RunDefs {
        pack_id: "test".into(),
        logic_hash: [0; 32],
        phases: vec![PhaseDef {
            id: "p1".into(),
            index: 0,
            pull_offset: 0.0,
            arena: ArenaDef::default(),
            starts: vec![StartPoint { key: "pull".into(), label: "l".into(), t: 0.0, reach: StartReach::Script }],
            mechanics: vec![],
            entries: vec![],
        }],
        choices: vec![ChoiceDecl {
            key: "c8".into(),
            label: "l".into(),
            options: (0..8).map(|i| format!("o{i}")).collect(),
            default: ChoiceSetting::Random,
            hidden: false,
            never_rolled: Vec::new(),
        }],
        npc_defs,
        status_defs,
        arena: ArenaDef::default(),
        player_hitbox: 0.5,
        party: PartyDef::default(),
        aggro: AggroDef::default(),
        actions: Vec::new(),
        role_actions: BTreeMap::new(),
        jobs: Default::default(),
        hp_curves: Vec::new(),
        hp_gaps: Vec::new(),
        options: Vec::new(),
    }
}

pub(crate) fn world() -> World {
    let cfg = RunConfig::new(RunMode::Phase { phase: "p1".into(), start: "pull".into() }, "lpdu");
    let mut w = World::new(cfg, &PartyDef::default());
    w.init_choice_settings(&defs());
    w
}

fn close(a: f64, b: f64, eps: f64) -> bool {
    (a - b).abs() <= eps
}

// --- clock ------------------------------------------------------------------------------------------------------------

#[test]
fn fire_tick_matches_oracle_measurements() {
    // 01 §2.3 (measured on ORA p1 m1/m2/m3): entry T -> tick.
    assert_eq!(fire_tick(66.06), 3964); // protean_visible_cast (P1:227) -> t 66.0667
    assert_eq!(fire_tick(69.04), 4143); // protean_visible_hit -> t 69.05
    assert_eq!(fire_tick(71.14), 4269); // protean_invisible_a -> t 71.15
    assert_eq!(fire_tick(0.05), 3); // pull (P1:204): 0.05 * 60 = 3.0000000000000004
    assert_eq!(fire_tick(33.0), 1980); // dolls_go (P1:212)
    assert_eq!(fire_tick(63.5), 3810); // protean_stack (P1:226)
    assert_eq!(fire_tick(76.0), 4560); // end of Protean 1: verdict f = 780 = 4560 - 3780
    assert_eq!(fire_tick(0.0), 0);
    // SEQ:297-299: an entry moved to end - 0.01 fires on the end tick itself.
    assert_eq!(fire_tick(76.0 - 0.01), 4560);
}

#[test]
fn timer_passes_match_oracle() {
    // SceneTreeTimer: `time_left -= 1/60` per process_timers pass, fires on <= 0 (f64). ORA p1/m4: Splash timers
    // `i * 1.11` s (P1:640) created by the entry at f = 262 fire at f = 262, 328, 395, 461, 528, 595.
    let passes: Vec<u64> = (0..6).map(|i| timer_passes(i as f64 * 1.11)).collect();
    assert_eq!(passes, vec![1, 67, 134, 200, 267, 334]);
    assert_eq!(timer_passes(0.3), 19); // 0.3 - 18/60 > 0 in f64: ORA m3 bots move at f = 184 + 18
    assert_eq!(timer_passes(1.2), 72); // ORA m6: series 2 spread at f = 136 + 71 = 207
    let mut w = world();
    w.clock.phase_tick = 4822; // m4 `splash` entry (80.36 s, start 76.0)
    for i in 0..6 {
        w.after(crate::ScriptTarget::Mechanics, i as f64 * 1.11, "splash_hit", vec![]);
    }
    let ticks: Vec<u64> = w.timers.iter().map(|t| t.fire_tick - 4560).collect();
    assert_eq!(ticks, vec![262, 328, 395, 461, 528, 595]);
    // created by a timer callback: first pass on the next tick (scene_tree.cpp ignores timers added meanwhile)
    let mut w = world();
    w.clock.phase_tick = 100;
    w.timer_late = true;
    w.after(crate::ScriptTarget::Mechanics, 0.0, "a", vec![]);
    w.after(crate::ScriptTarget::Mechanics, 0.3, "b", vec![]);
    let ticks: Vec<u64> = w.timers.iter().map(|t| t.fire_tick).collect();
    assert_eq!(ticks, vec![101, 119]);
}

#[test]
fn countdown_batching_matches_the_stepwise_reference() {
    // Include exact tick boundaries, their direct neighbours, and crossings of powers of two.
    for n in 1..=600 {
        let seconds = n as f64 * crate::DT;
        for d in [seconds.next_down(), seconds, seconds.next_up(), n as f64 * 0.137] {
            let mut left = d;
            let mut expected = 0;
            while left > 0.0 {
                left -= crate::DT;
                expected += 1;
            }
            assert_eq!(timer_passes(d), expected, "{d}");
        }
    }
}

#[test]
fn distant_timer_does_not_wrap_or_block_the_queue() {
    let mut w = world();
    w.clock.phase_tick = 123;
    w.after(crate::ScriptTarget::Mechanics, f64::MAX, "distant", vec![]);
    w.after(crate::ScriptTarget::Mechanics, 0.0, "now", vec![]);
    w.rebase_created_since(0, 123, 456);
    w.clock.phase_tick = 456;
    assert_eq!(w.pop_due_timer().unwrap().seq, 1);
    assert_eq!(w.timers[0].fire_tick, u64::MAX);
    assert!(w.pop_due_timer().is_none());
}

#[test]
fn timer_quantization() {
    // 01 §2.4: 0.3 s timer created at f = 184 -> first move at f = 202 (ORA m3 h1).
    assert_eq!(delay_ticks(0.3), 18);
    assert_eq!(delay_ticks(0.0), 1);
    assert_eq!(delay_ticks(0.001), 1);
    assert_eq!(delay_ticks(10.0), 600);
    let mut w = world();
    w.clock.phase_tick = 3964;
    w.after(crate::ScriptTarget::Strat, 0.3, "x", vec![]);
    w.after(crate::ScriptTarget::Strat, 0.3, "y", vec![]);
    w.after(crate::ScriptTarget::Strat, 0.1, "z", vec![]);
    let order: Vec<_> = w.timers.iter().map(|t| (t.fire_tick, t.seq)).collect();
    assert_eq!(order, vec![(3970, 2), (3982, 0), (3982, 1)]);
    w.clock.phase_tick = 3982;
    assert!(w.pop_due_timer().is_some()); // z, overdue
    assert_eq!(w.pop_due_timer().map(|t| t.seq), Some(0));
    assert_eq!(w.pop_due_timer().map(|t| t.seq), Some(1));
    assert!(w.pop_due_timer().is_none());
}

#[test]
fn cancel_timer() {
    let mut w = world();
    let id = w.after(crate::ScriptTarget::Mechanics, 1.0, "x", vec![]);
    assert!(w.cancel(id));
    assert!(!w.cancel(id));
    assert!(w.timers.is_empty());
}

// --- statuses ---------------------------------------------------------------------------------------------------------

#[test]
fn status_countdown_matches_oracle() {
    // 01 §8.3 (ORA m3): water_res_down d = 4 posed at f = 489: rem 4 / tick_left 0.9833 in that sample (e = 1),
    // rem 3 / 1.0 at e = 60, rem 1 / 0.0167 at e = 239 (f = 727), gone at e = 240 (f = 728).
    let s = Status {
        sid: 1025,
        name: "water_res_down".into(),
        variant: 0,
        stacks: 0,
        duration: 4.0,
        applied_tick: 0,
        applied_run_tick: 1000,
        param: None,
        source: None,
        order: 0,
    };
    let at = |e: u64| 1000 + e;
    assert_eq!(fmt_float(s.rem(at(1))), "4.0");
    assert_eq!(fmt_float(s.tick_left(at(1))), "0.9833");
    assert_eq!(fmt_float(s.rem(at(2))), "4.0");
    assert_eq!(fmt_float(s.tick_left(at(2))), "0.9667");
    assert_eq!(fmt_float(s.rem(at(60))), "3.0");
    assert_eq!(fmt_float(s.tick_left(at(60))), "1.0");
    assert_eq!(fmt_float(s.rem(at(239))), "1.0");
    assert_eq!(fmt_float(s.tick_left(at(239))), "0.0167");
    assert!(!s.expired(at(239)));
    assert!(s.expired(at(240)));
    // Fractional duration (ORA p2 m3: dur 28.28 -> rem 28.28 at e = 1, 27.28 at e = 60, debuff.gd:87-90).
    let f = Status { duration: 28.28, ..s.clone() };
    assert_eq!(fmt_float(f.rem(at(1))), "28.28");
    assert_eq!(fmt_float(f.rem(at(59))), "28.28");
    assert_eq!(fmt_float(f.rem(at(60))), "27.28");
    assert!(!f.expired(at(29 * 60 - 1)));
    assert!(f.expired(at(29 * 60))); // ceil(28.28) ticks of the icon timer
    // Permanent (duration 0: timer stopped, debuff.gd:43-44)
    let p = Status { duration: 0.0, ..s };
    assert!(!p.expired(at(1_000_000)));
    assert_eq!(p.tick_left(at(5)), 0.0);
}

#[test]
fn add_and_remove_status_rules() {
    let d = defs();
    let mut w = world();
    let t1 = EntityRef::Player(Slot::T1);
    // A second add of the same name gives a duplicate (SPEC §3.7), stacks stored as 0 (journal "stacks":0).
    w.add_status(&d, t1, "water_res_down", 4.0, 1, 0).unwrap();
    w.add_status(&d, t1, "water_res_down", 4.0, 1, 0).unwrap();
    assert_eq!(w.statuses(t1).len(), 2);
    assert_eq!(w.statuses(t1)[0].stacks, 0);
    // remove: StatusRemoved then the FIRST of that name (SEQ:416-418)
    w.remove_status(&d, t1, "water_res_down", None).unwrap();
    assert_eq!(w.statuses(t1).len(), 1);
    // events: StatusAdded (src null) x2, StatusRemoved
    let evs: Vec<_> = w.pending_events.iter().map(|e| e.ev.clone()).collect();
    assert_eq!(evs.len(), 3);
    assert!(matches!(evs[0], crate::SimEvent::StatusAdded { sid: 1025, src: None, .. }));
    assert!(matches!(evs[2], crate::SimEvent::StatusRemoved { sid: 1025, .. }));
    // stacks > 1 on an existing stackable status: stacks added, no new status (member_container.gd:46-57)
    w.add_status(&d, t1, "stacky", 10.0, 2, 0).unwrap();
    w.add_status(&d, t1, "stacky", 10.0, 3, 0).unwrap();
    assert_eq!(w.status_stacks(t1, "stacky"), 5);
    assert_eq!(w.statuses(t1).iter().filter(|s| s.name == "stacky").count(), 1);
    // Variants: one name, several SIDs (01 §8.1); has_status ignores the variant
    w.add_status(&d, t1, "nisi", 30.0, 1, 2).unwrap();
    assert!(w.has_status(t1, "nisi"));
    assert_eq!(w.status_variant(t1, "nisi"), Some(2));
    assert_eq!(w.statuses(t1).last().unwrap().sid, 2137);
    // unknown status = error, no event
    let n = w.pending_events.len();
    assert!(w.add_status(&d, t1, "nope", 1.0, 1, 0).is_err());
    assert!(w.add_status(&d, t1, "nisi", 1.0, 1, 9).is_err());
    assert_eq!(w.pending_events.len(), n);
}

#[test]
fn status_freed_this_tick_is_still_found_by_name() {
    // SEQ:869-873 `remove_debuff` + `add_status` for each hit; the Debuff freed by queue_free stays the first child of
    // that name until the end of the frame (member_container.gd:69-74, 124-130). Measured: ORA human journal P1 Protean 1
    // (oracle/human/p1_m3_protean_1__still.jsonl), six Protean hits on the standing seat in one frame leave FIVE icons.
    let d = defs();
    let mut w = world();
    let t1 = EntityRef::Player(Slot::T1);
    for _ in 0..6 {
        w.replace_status_silently(Slot::T1, "water_res_down");
        w.add_status(&d, t1, "water_res_down", 4.0, 1, 0).unwrap();
    }
    assert_eq!(w.statuses(t1).len(), 5);
    // same tick: the first child of that name is the node already freed, a removal frees it again
    w.remove_status(&d, t1, "water_res_down", None).unwrap();
    assert_eq!(w.statuses(t1).len(), 5);
    // next tick: the freed node is gone; a removal takes the oldest live one, which stays findable for this tick
    w.drop_queued_statuses();
    w.remove_status(&d, t1, "water_res_down", None).unwrap();
    assert_eq!(w.statuses(t1).len(), 4);
    w.remove_status(&d, t1, "water_res_down", None).unwrap();
    assert_eq!(w.statuses(t1).len(), 4);
    for _ in 0..4 {
        w.drop_queued_statuses();
        w.remove_status(&d, t1, "water_res_down", None).unwrap();
    }
    assert!(w.statuses(t1).is_empty());
    assert!(w.has_status(t1, "water_res_down"), "freed this tick, still a child of the container");
    w.drop_queued_statuses();
    assert!(!w.has_status(t1, "water_res_down"));
}

#[test]
fn a_seek_retains_the_heading_of_a_same_tick_hidden_caster() {
    use crate::{view::WorldView, SimEvent};
    let mut d = defs();
    let mut w = world();
    w.spawn_npc(&d, "visible", "liquid", CENTER, 0.0, &SpawnOpts::default()).unwrap();
    let helper = d.npc_defs.get_mut("liquid").unwrap();
    helper.visible = false;
    helper.targetable = false;
    let id = w.spawn_npc(&d, "cone", "liquid", CENTER, 167.5, &SpawnOpts::default()).unwrap();
    w.effect(EntityRef::Npc(id), 25369, vec![], Some(CENTER));
    w.remove_npc_id(id);
    let view = WorldView::of(&w);
    assert!(view.npcs.iter().all(|n| n.id != id));
    assert_eq!(view.recent_actions.len(), 2);
    assert!(matches!(view.recent_actions[0].ev, SimEvent::NpcSpawned { id: who, face, .. } if who == id && face == 167.5));
    assert!(matches!(view.recent_actions[1].ev, SimEvent::ActionEffect { src: EntityRef::Npc(who), .. } if who == id));
    w.clock.phase_tick += RECENT_ACTION_TICKS + 1;
    assert!(WorldView::of(&w).recent_actions.is_empty());
}

#[test]
fn npc_status_param_and_replace_by_sid() {
    let d = defs();
    let mut w = world();
    let id = w.spawn_npc(&d, "liquid", "liquid", CENTER, 180.0, &SpawnOpts::default()).unwrap();
    let e = EntityRef::Npc(id);
    w.status_param(&d, e, "water_res_down", 7, 0).unwrap();
    w.add_status(&d, e, "water_res_down", 9999.0, 1, 0).unwrap();
    assert_eq!(w.statuses(e)[0].param, Some(7));
    w.add_status(&d, e, "water_res_down", 5.0, 1, 0).unwrap();
    assert_eq!(w.statuses(e).len(), 1); // REC keeps NPC statuses per SID
    assert_eq!(w.statuses(e)[0].param, None);
    // an NPC status ends at its duration like a player's (replay: status 2195, 4.000 s, ref/p4_actlog/beta.md:22);
    // a duration of 0 never ends
    w.add_status(&d, e, "water_res_down", 4.0, 1, 0).unwrap();
    w.clock.run_tick += 239;
    w.expire_statuses();
    assert_eq!(w.statuses(e).len(), 1);
    w.clock.run_tick += 1;
    w.expire_statuses();
    assert!(w.statuses(e).is_empty());
    w.add_status(&d, e, "water_res_down", 0.0, 1, 0).unwrap();
    w.clock.run_tick += 100_000;
    w.expire_statuses();
    assert_eq!(w.statuses(e).len(), 1);
}

#[test]
fn player_status_expiry_is_silent() {
    let d = defs();
    let mut w = world();
    let t1 = EntityRef::Player(Slot::T1);
    w.add_status(&d, t1, "water_res_down", 4.0, 1, 0).unwrap();
    w.pending_events.clear();
    w.clock.run_tick += 239;
    w.expire_statuses();
    assert_eq!(w.statuses(t1).len(), 1);
    w.clock.run_tick += 1;
    w.expire_statuses();
    assert!(w.statuses(t1).is_empty());
    // no StatusRemoved (debuff.gd:85-90, SPEC §12.7), StatusExpired instead
    assert_eq!(w.pending_events.len(), 1);
    assert!(matches!(w.pending_events[0].ev, crate::SimEvent::StatusExpired { sid: 1025, .. }));
}

#[test]
fn expired_status_is_still_found_until_the_next_expiry_step() {
    // The party-list Debuff freed by queue_free is gone from the sample but `has_debuff` still finds it in the next
    // frame: ORA p4/m1, Final Word statuses absent at f = 1536, removed with status_removed by P4:867-868 at f = 1537.
    let d = defs();
    let mut w = world();
    let t1 = EntityRef::Player(Slot::T1);
    let t2 = EntityRef::Player(Slot::T2);
    w.add_status(&d, t1, "water_res_down", 4.0, 1, 0).unwrap();
    w.add_status(&d, t2, "water_res_down", 4.0, 1, 0).unwrap();
    w.clock.run_tick += 240;
    w.expire_statuses();
    assert!(w.statuses(t1).is_empty(), "not in the sample");
    assert!(w.has_status(t1, "water_res_down") && w.has_status(t2, "water_res_down"));
    w.pending_events.clear();
    w.remove_status(&d, t1, "water_res_down", None).unwrap();
    assert!(matches!(w.pending_events[0].ev, crate::SimEvent::StatusRemoved { sid: 1025, .. }));
    assert!(!w.has_status(t1, "water_res_down"));
    // one tick later the expiry step drops what was left
    w.clock.run_tick += 1;
    w.expire_statuses();
    assert!(!w.has_status(t2, "water_res_down"));
}

// --- fails ------------------------------------------------------------------------------------------------------------

#[test]
fn hit_with_vulnerability_kills_on_second_hit() {
    // SEQ:861-873: the 2nd hit while the vuln runs kills; the hit (re)applies the vuln for `secs`.
    let d = defs();
    let mut w = world();
    let v = VulnSpec { key: "water_res_down".into(), secs: 4.0, status: Some("water_res_down".into()) };
    let spell = Text::key("tea-spell-fluid-swing");
    w.hit(&d, &[Slot::M1], spell.clone(), Some(&v)).unwrap();
    assert!(w.has_vuln(Slot::M1, "water_res_down"));
    assert_eq!(w.fail_count, 0);
    w.clock.phase_tick += 239;
    assert!(w.has_vuln(Slot::M1, "water_res_down"));
    w.hit(&d, &[Slot::M1], spell.clone(), Some(&v)).unwrap();
    assert_eq!(w.fail_count, 1);
    assert!(w.player(Slot::M1).dead);
    // the old status was replaced silently: one status only
    assert_eq!(w.statuses(EntityRef::Player(Slot::M1)).len(), 1);
    let fail = w.fails.last().unwrap();
    assert_eq!(fail.text.key, keys::FAIL_DEATH);
    let Some(TextArg::Text(reason)) = fail.text.arg("reason") else { panic!() };
    assert_eq!(reason.key, keys::FAIL_HIT_WITH_VULN);
    assert_eq!(reason.arg("vuln"), Some(&TextArg::Raw("water_res_down".into())));
    assert_eq!(reason.arg("who"), Some(&TextArg::Role(Slot::M1)));
    // strict comparison: exactly at expiry the vuln is over (SEQ:866 `>`)
    w.clock.phase_tick += 240;
    assert!(!w.has_vuln(Slot::M1, "water_res_down"));
    w.hit(&d, &[Slot::M1], spell.clone(), Some(&v)).unwrap();
    assert_eq!(w.fail_count, 1);
    // duplicates in the list are processed twice -> death on the second
    w.hit(&d, &[Slot::H1, Slot::H1], spell, Some(&v)).unwrap();
    assert!(w.player(Slot::H1).dead);
    assert_eq!(w.fail_count, 2);
}

#[test]
fn hit_without_vuln_does_nothing() {
    let d = defs();
    let mut w = world();
    w.hit(&d, &[Slot::M1], Text::key("x"), None).unwrap();
    assert!(w.pending_events.is_empty());
    assert_eq!(w.fail_count, 0);
}

#[test]
fn check_overlaps_counts_in_first_appearance_order() {
    // SEQ:886-893.
    let mut w = world();
    let lists = vec![vec![Slot::R1, Slot::T1], vec![Slot::T1, Slot::H1], vec![Slot::R1]];
    w.check_overlaps(&lists, Text::key("spell"), 1);
    let killed: Vec<_> = w.fails.iter().map(|f| f.death_of).collect();
    assert_eq!(killed, vec![Some(Slot::R1), Some(Slot::T1)]);
    let Some(TextArg::Text(reason)) = w.fails[0].text.arg("reason") else { panic!() };
    assert_eq!(reason.key, keys::FAIL_HIT_BY_N);
    assert_eq!(reason.arg("count"), Some(&TextArg::Int(2)));
    // max_hits 0 = any hit kills (FailRules.cs MaxHits 0)
    let mut w = world();
    w.check_overlaps(&[vec![Slot::M2]], Text::key("spell"), 0);
    assert!(w.player(Slot::M2).dead);
}

#[test]
fn count_death_is_counted_not_listed() {
    // P3:683-688.
    let mut w = world();
    w.count_death(Slot::R2, Text::key("console"));
    assert_eq!(w.fail_count, 1);
    assert_eq!(w.fails_listed(), 0);
    assert!(w.player(Slot::R2).dead);
    assert!(matches!(w.pending_events[0].ev, crate::SimEvent::SilentFail { .. }));
}

#[test]
fn deathwall_listed_not_counted_two_ticks_later() {
    // tea_arena.gd:172-176: body leaves the cylinder (|p - c| > 20 + 0.3/2.3 for a bot), line TWO ticks later (measured on
    // the 5 crossings of oracle/human: exit sample f = c, fail line f = c + 2; 01 §11.2 said one), counter unchanged,
    // once per exit, re-armed on return.
    let d = defs();
    let mut w = world();
    w.player_mut(Slot::T1).pos = Vec2::new(100.0, 100.0 - 20.0 - 0.13);
    w.deathwall_detect(&d);
    assert!(!w.player(Slot::T1).wall_out); // 20.13 <= 20.1304: body still touching
    w.player_mut(Slot::T1).pos = Vec2::new(100.0, 100.0 - 20.2);
    w.deathwall_detect(&d);
    assert!(w.player(Slot::T1).wall_out);
    w.deathwall_flush(&d);
    assert!(w.fails.is_empty()); // not yet: two ticks later
    w.clock.phase_tick += 1;
    w.deathwall_detect(&d); // still out: no second line
    w.deathwall_flush(&d);
    assert!(w.fails.is_empty());
    w.clock.phase_tick += 1;
    w.deathwall_flush(&d);
    assert_eq!(w.fails.len(), 1);
    assert_eq!(w.fail_count, 0);
    assert_eq!(w.fails_listed(), 1);
    let Some(TextArg::Text(who)) = w.fails[0].text.arg("who") else { panic!() };
    assert_eq!(who.key, keys::NODE_NAME_BOT);
    w.clock.phase_tick += 1;
    w.deathwall_flush(&d);
    assert_eq!(w.fails.len(), 1);
    w.player_mut(Slot::T1).pos = CENTER;
    w.deathwall_detect(&d);
    assert!(!w.player(Slot::T1).wall_out);
}

// --- physics ----------------------------------------------------------------------------------------------------------

#[test]
fn spawn_fall_matches_oracle() {
    // ORA p1 m1 (t1, f = 0..4): y = 0.4318, 0.4257, 0.4167, 0.4046, 0.3895 from y = 1/2.3 with gravity 25/2.3
    // (PCH:12, party_controller.gd:13-16), semi-implicit Euler.
    let mut w = world();
    w.config.focus = Slot::R1;
    // Focus selects player-dependent choices, never an additional physics controller.
    for expected in ["0.4318", "0.4257", "0.4167", "0.4046", "0.3895"] {
        w.step_physics();
        for p in &w.players {
            assert_eq!(fmt_float(p.y), expected);
        }
    }
    for _ in 5..16 {
        w.step_physics();
    }
    assert!(w.players.iter().all(|p| !p.on_floor));
    w.step_physics();
    assert!(w.players.iter().all(|p| p.on_floor && p.y == FLOOR_Y && p.vy == 0.0));
    // spawn facing: t1 at (100, 100 - 5/2.3) faces south (180), h1 faces east (90) (ORA m1 f = 0)
    let w = world();
    assert_eq!(w.player(Slot::T1).face.map(snap), Some(180.0));
    assert_eq!(w.player(Slot::H1).face.map(snap), Some(90.0));
    assert_eq!(w.player(Slot::R1).face.map(snap), Some(135.0));
    // journal speed 6.2174 (PCH:10, 14.3 / 2.3)
    assert_eq!(fmt_float(w.move_speed(Slot::T1)), "6.2174");
}

#[test]
fn bot_walk_step_and_arrival() {
    // 01 §14.3: one walk tick = speed * DT = 6.2174 / 60 = 0.1036 y (ORA m2 t1 f = 59 -> 60).
    let mut w = world();
    for p in w.players.iter_mut() {
        p.y = 0.0;
        p.on_floor = true;
    }
    let start = w.player(Slot::T1).pos;
    w.move_to(Slot::T1, start + Vec2::new(10.0, 0.0));
    w.step_physics();
    let p = w.player(Slot::T1);
    // positions are stored as Godot's float32 global_position (geom::f32_stored): exact to ~1e-6 y
    assert!(close(p.pos.x - start.x, 14.3 / 2.3 / 60.0, 1e-5));
    // turned 5 % towards east from 180 (PCH:194)
    assert!(close(p.face.unwrap(), 180.0 - 0.05 * 90.0, 1e-9));
    // arrival: 3D distance² < 0.1 sim² -> at_target, then faces the arena centre (PCH:178-185)
    let mut w = world();
    for p in w.players.iter_mut() {
        p.y = 0.0;
        p.on_floor = true;
    }
    let target = Vec2::new(110.0, 100.0);
    w.player_mut(Slot::T1).pos = Vec2::new(110.0 - 0.1, 100.0);
    w.move_to(Slot::T1, target);
    w.step_physics();
    let p = w.player(Slot::T1);
    assert!(p.nav.at_target);
    assert!(close(p.face.unwrap(), 270.0, 1e-6));
    w.step_physics();
    assert_eq!(w.player(Slot::T1).vel, Vec2::ZERO);
    // airborne bots do not walk
    let mut w = world();
    w.move_to(Slot::T1, CENTER);
    let before = w.player(Slot::T1).pos;
    w.step_physics();
    assert_eq!(w.player(Slot::T1).pos, before);
}

/// defs() with the player actions of R7: Arm's Length and Sprint for every seat but h1 (Surecast and Sprint).
fn defs_with_actions() -> RunDefs {
    let mut d = defs();
    let act = |key: &str, id, status, duration, recast, effect| ActionDef { key: key.into(), id, status, duration, recast, effect };
    d.actions = vec![
        act("arms_length", 7548, 1209, 6.0, 120.0, ActionEffectKind::KnockbackImmunity),
        act("surecast", 7559, 160, 6.0, 120.0, ActionEffectKind::KnockbackImmunity),
        act("sprint", 3, 50, 10.0, 60.0, ActionEffectKind::Sprint),
    ];
    for a in &d.actions {
        d.status_defs.insert(a.key.clone(), StatusDef { ids: vec![a.status], stackable: false });
    }
    for s in Slot::ALL {
        let kb = if s == Slot::H1 { "surecast" } else { "arms_length" };
        d.role_actions.insert(s.key().to_string(), vec!["sprint".into(), kb.into()]);
    }
    d
}

#[test]
fn actions_apply_a_status_and_respect_their_recast() {
    // R7 (user ruling 2026-12-02): an action applies its status (journaled like any other), starts its recast, and a
    // second use during the recast is refused; a seat without the action cannot use it; the same path for a human
    // command and a bot.
    let d = defs_with_actions();
    let mut w = world();
    let k = w.clock.run_tick;
    assert!(w.use_action(&d, Slot::T1, "sprint").unwrap());
    assert_eq!(w.player(Slot::T1).sprint_until, Some(k + 600));
    assert!(w.player(Slot::T1).statuses.iter().any(|s| s.sid == 50 && s.name == "sprint"));
    assert!(w.pending_events.iter().any(|e| matches!(e.ev, crate::SimEvent::ActionEffect { aid: 3, .. })));
    assert!(w.pending_events.iter().any(|e| matches!(e.ev, crate::SimEvent::StatusAdded { sid: 50, .. })));
    assert!(!w.use_action(&d, Slot::T1, "sprint").unwrap()); // on recast
    w.clock.run_tick += 3600;
    assert!(w.action_ready(&d, Slot::T1, "sprint"));
    assert!(!w.use_action(&d, Slot::H1, "arms_length").unwrap()); // h1 has Surecast, not Arm's Length
    assert!(w.use_action(&d, Slot::H1, "surecast").unwrap());
    assert!(w.use_action(&d, Slot::H1, "nope").is_err());
    // the human command goes through the same path
    w.set_pilot(Slot::M1, Pilot::Human);
    w.apply_command(&d, &PlayerCommand { slot: Slot::M1, kind: CommandKind::ArmsLength });
    assert!(w.kb_immune(&d, Slot::M1));
    assert!(!w.action_ready(&d, Slot::M1, "arms_length"));
    w.apply_command(&d, &PlayerCommand { slot: Slot::M1, kind: CommandKind::UseAction { action: 3, target: None } });
    assert!(w.player(Slot::M1).sprinting(w.clock.run_tick));
}

#[test]
fn bot_arrival_is_tested_in_float32_sim_units() {
    // PCH:178 `global_position.distance_squared_to(target) < 0.1` (Vector3 float32, sim units).
    let target = Vec2::new(86.1, 112.0);
    // ORA p3/m3 p3_inc_tethers-23: r1 at 0.1375 y, d2 = 0.0999886 sim² in float32 (arrived in our model)
    assert!(arrived_at_target(Vec2::new(85.9651947, 111.9785541), -0.0164, target));
    assert!(!arrived_at_target(Vec2::new(85.9, 111.9785541), -0.0164, target));
    assert!(arrived_at_target(target, -0.0164, target));
}

#[test]
fn float32_chase_step_and_distance() {
    // P3:1004-1009: npc.pos2().distance_to(target) and global_position += dir * step, float32 Vector2 in sim units.
    let a = Vec2::new(116.1412, 99.1546);
    let b = Vec2::new(117.9776, 99.9469);
    let d32 = crate::geom::distance_f32(a, b);
    assert!((d32 - a.distance(b)).abs() < 1e-5);
    assert_eq!(crate::geom::distance_f32(a, b), crate::geom::distance_f32(b, a));
    let s = crate::geom::step_toward_f32(a, b, 2.6 / 60.0);
    assert!((s.distance(a) - 2.6 / 60.0).abs() < 1e-5);
    // the result is a float32 sim position: converting it again changes nothing
    let (x, z) = crate::geom::to_sim_f32(s);
    assert_eq!(crate::geom::from_sim_f32(x, z), s);
    // a zero step leaves the float32 position
    let (ax, az) = crate::geom::to_sim_f32(a);
    assert_eq!(crate::geom::step_toward_f32(a, b, 0.0), crate::geom::from_sim_f32(ax, az));
}

#[test]
fn party_speed_combines_with_sprint_and_a_named_slow() {
    let mut d = defs_with_actions();
    d.party.movement.run_speed = 6.0;
    d.party.movement.sprint_multiplier = 1.3;
    let cfg = RunConfig::new(RunMode::Phase { phase: "p1".into(), start: "pull".into() }, "lpdu");
    let mut w = World::new(cfg, &d.party);
    for seat in Slot::ALL {
        assert_eq!(w.move_speed(seat), 6.0);
    }
    w.set_speed_factor(Slot::T1, "heavy", 0.9);
    assert!(close(w.move_speed(Slot::T1), 5.4, 1e-12));
    w.clear_speed_factor(Slot::T1, "heavy");
    w.use_action(&d, Slot::T1, "sprint").unwrap();
    assert!(close(w.move_speed(Slot::T1), 7.8, 1e-12));
    assert_eq!(w.move_speed(Slot::H1), 6.0);
}

#[test]
fn sprint_multiplies_speed_for_ten_seconds() {
    // SEQ:424-438: x1.25 for 10 s, through the Sprint action (R7).
    let d = defs_with_actions();
    let mut w = world();
    w.use_action(&d, Slot::T1, "sprint").unwrap();
    assert!(close(w.move_speed(Slot::T1), 14.3 / 2.3 * 1.25, 1e-12));
    w.clock.run_tick += 599;
    assert!(w.player(Slot::T1).sprinting(w.clock.run_tick));
    w.clock.run_tick += 1;
    assert!(close(w.move_speed(Slot::T1), 14.3 / 2.3, 1e-12));
    // speed factors multiply (tea_p3_slow_zones.gd:78-83)
    w.set_speed_factor(Slot::T2, "slow", 0.5);
    assert!(close(w.move_speed(Slot::T2), 14.3 / 2.3 * 0.5, 1e-12));
    w.clear_speed_factor(Slot::T2, "slow");
    assert!(close(w.move_speed(Slot::T2), 14.3 / 2.3, 1e-12));
}

#[test]
fn sprint_applies_to_the_same_last_step_for_both_pilots() {
    let d = defs_with_actions();
    let mut w = world();
    w.set_pilot(Slot::T2, Pilot::Human);
    for slot in [Slot::T1, Slot::T2] {
        let p = w.player_mut(slot);
        p.on_floor = true;
        p.y = 0.0;
        p.pos = CENTER;
        assert!(w.use_action(&d, slot, "sprint").unwrap());
    }
    w.move_to(Slot::T1, CENTER + Vec2::new(10.0, 0.0));
    w.player_mut(Slot::T2).input.dir = Vec2::new(1.0, 0.0);
    w.clock.run_tick += 599;
    for speed in [BOT_SPEED * 1.25, BOT_SPEED] {
        w.step_physics();
        for slot in [Slot::T1, Slot::T2] {
            assert!(close(w.player(slot).vel.x, speed, 1e-12));
        }
        w.clock.run_tick += 1;
    }
}

#[test]
fn forced_movement_cannot_be_cancelled_by_a_dash_or_queue_a_jump() {
    let d = defs();
    let mut w = world();
    let slot = Slot::R1;
    w.set_pilot(slot, Pilot::Human);
    let dest = Vec2::new(110.0, 100.0);
    w.slide_to(slot, dest, crate::DT, None);
    for kind in [CommandKind::Dash { bearing: 90.0 }, CommandKind::Jump] {
        w.apply_command(&d, &PlayerCommand { slot, kind });
    }
    assert!(!w.player(slot).input.jump_queued);
    assert_eq!(w.step_tweens(), vec![SlideDone { slot, on_done: None }]);
    assert_eq!(w.player(slot).pos, dest);
    assert!(!w.player(slot).sliding);
    w.hold_moves(slot, false);
    w.knockback(&d, slot, 5.0, CENTER, crate::DT);
    w.apply_command(&d, &PlayerCommand { slot, kind: CommandKind::Dash { bearing: 270.0 } });
    w.step_tweens();
    assert_eq!(w.player(slot).pos, Vec2::new(115.0, 100.0));
    assert!(!w.player(slot).sliding);
}

#[test]
fn freeze_between_input_and_physics_discards_jump_and_suspends_fall() {
    let mut w = world();
    let slot = Slot::R1;
    w.set_pilot(slot, Pilot::Human);
    w.apply_command(&defs(), &PlayerCommand { slot, kind: CommandKind::Jump });
    let y = w.player(slot).y;
    let pos = w.player(slot).pos;
    let dash = PlayerCommand { slot, kind: CommandKind::Dash { bearing: 90.0 } };
    w.apply_command(&defs(), &dash);
    assert_eq!(w.tweens.len(), 1);
    w.freeze(slot, true);
    w.step_tweens();
    assert!(w.tweens.is_empty());
    assert_eq!(w.player(slot).pos, pos);
    w.apply_command(&defs(), &dash);
    w.step_physics();
    let p = w.player(slot);
    assert!(!p.input.jump_queued && w.tweens.is_empty());
    assert_eq!((p.y, p.vy), (y, 0.0));
}

#[test]
fn knockback_cubic_out_and_resist() {
    // PCH:98-110: cubic out to pos + normalize(pos - from) * dist in 0.5 s; ignored ONLY with an anti-knockback
    // status on (R7).
    let d = defs_with_actions();
    let mut w = world();
    w.player_mut(Slot::T1).pos = Vec2::new(100.0, 90.0);
    w.knockback(&d, Slot::T1, 10.0, CENTER, 0.5);
    assert!(w.player(Slot::T1).sliding);
    w.step_tweens();
    let t = 1.0 / 30.0; // 1 tick of 30
    let k = 1.0 + (t - 1.0f64).powi(3);
    assert!(close(w.player(Slot::T1).pos.z, 90.0 - 10.0 * k, 1e-9));
    for _ in 0..29 {
        w.step_tweens();
    }
    assert!(close(w.player(Slot::T1).pos.z, 80.0, 1e-9));
    assert!(!w.player(Slot::T1).sliding);
    assert!(w.tweens.is_empty());
    w.use_action(&d, Slot::T2, "arms_length").unwrap();
    let before = w.player(Slot::T2).pos;
    w.knockback(&d, Slot::T2, 10.0, CENTER, 0.5);
    assert!(w.tweens.is_empty() && w.player(Slot::T2).pos == before);
    // the status is the only immunity: removed, the next knockback applies
    w.player_mut(Slot::T2).statuses.clear();
    w.knockback(&d, Slot::T2, 10.0, CENTER, 0.5);
    assert!(!w.tweens.is_empty());
}

#[test]
fn slide_to_holds_moves_and_reports_the_end() {
    // P4:776-797 (01 §14.2): linear, sliding, ignores kb resistance, y kept, moves held during the march.
    let mut w = world();
    w.player_mut(Slot::M1).pos = CENTER;
    w.player_mut(Slot::M1).y = 0.25;
    w.use_action(&defs_with_actions(), Slot::M1, "arms_length").unwrap();
    let call = crate::ScriptCall { target: crate::ScriptTarget::Mechanics, name: "oob".into(), args: vec![] };
    w.slide_to(Slot::M1, Vec2::new(106.0, 100.0), 0.5, Some(call.clone()));
    assert!(w.player(Slot::M1).sliding);
    w.move_to(Slot::M1, Vec2::new(90.0, 90.0)); // parked
    assert_eq!(w.player(Slot::M1).nav.held, Some(Vec2::new(90.0, 90.0)));
    let first = w.step_tweens();
    assert!(first.is_empty());
    assert!(close(w.player(Slot::M1).pos.x, 100.0 + 6.0 / 30.0, 1e-9)); // linear: 1/30 of the way
    assert_eq!(w.player(Slot::M1).y, 0.25);
    let mut done = Vec::new();
    for _ in 0..29 {
        done.extend(w.step_tweens());
    }
    assert_eq!(done, vec![SlideDone { slot: Slot::M1, on_done: Some(call) }]);
    let p = w.player(Slot::M1);
    assert!(!p.sliding && p.nav.at_target && p.vel == Vec2::ZERO);
    assert!(close(p.pos.x, 106.0, 1e-12));
    // the Sim then calls on_done and replays the held move, after the physics of that tick (Sim::finish_slides: the
    // bot walks from the next tick, ORA p4/m5; covered by the pack test p4_fate_beta)
    w.hold_moves(Slot::M1, false);
    assert_eq!(w.player(Slot::M1).nav.target, Some(Vec2::new(90.0, 90.0)));
}

#[test]
fn flee_keeps_the_knockback_and_resumes_player_control_at_the_deadline() {
    let d = defs_with_actions();
    let mut w = world();
    let slot = Slot::T1;
    let start = CENTER + Vec2::new(1.0, 0.0);
    w.set_pilot(slot, Pilot::Human);
    w.player_mut(slot).pos = start;
    w.player_mut(slot).on_floor = true;

    w.seek_protection = true;
    assert!(!w.flee(slot, 0.0, 4.0 * crate::DT));
    w.seek_protection = false;
    w.player_mut(Slot::T2).dead = true;
    assert!(!w.flee(Slot::T2, 0.0, 4.0 * crate::DT));

    w.knockback(&d, slot, 2.0, CENTER, 2.0 * crate::DT);
    assert!(w.flee(slot, 0.0, 4.0 * crate::DT));
    assert!(w.flee(Slot::M1, 0.0, 4.0 * crate::DT));
    assert!(!w.use_action(&d, Slot::M1, "arms_length").unwrap());
    w.apply_command(&d, &PlayerCommand { slot, kind: CommandKind::ArmsLength });
    assert!(!w.kb_immune(&d, slot));
    w.apply_command(&d, &PlayerCommand { slot, kind: CommandKind::Move { dir: Vec2::new(-1.0, 0.0) } });

    w.step_tweens();
    w.step_physics();
    assert_eq!(w.player(slot).pos, start + Vec2::new(1.75, 0.0));
    assert_eq!(w.player(slot).vel, Vec2::ZERO);
    w.clock.run_tick += 1;

    // The pending direction and deadline survive a checkpoint taken during the knockback.
    w = World::from_json(&w.to_json().unwrap()).unwrap();
    let step = w.player(slot).move_speed * crate::DT;
    for _ in 1..4 {
        w.step_tweens();
        let face = w.player(slot).face;
        w.apply_command(&d, &PlayerCommand { slot, kind: CommandKind::Face { bearing: 90.0 } });
        w.apply_command(&d, &PlayerCommand { slot, kind: CommandKind::Dash { bearing: 270.0 } });
        w.apply_command(&d, &PlayerCommand { slot, kind: CommandKind::Jump });
        assert_eq!(w.player(slot).face, face);
        assert!(w.tweens.is_empty());
        assert!(!w.player(slot).input.jump_queued);
        w.step_physics();
        assert_eq!(w.player(slot).face, Some(0.0));
        assert_eq!(w.player(slot).vel, Vec2::new(0.0, -w.player(slot).move_speed));
        w.clock.run_tick += 1;
    }
    assert!(close(w.player(slot).pos.x, start.x + 2.0, 1e-12));
    assert!(close(w.player(slot).pos.z, start.z - 3.0 * step, 1e-12));

    w.step_physics();
    assert!(close(w.player(slot).pos.x, start.x + 2.0 - step, 1e-12));
    assert_eq!(w.player(slot).vel, Vec2::new(-w.player(slot).move_speed, 0.0));
    w.apply_command(&d, &PlayerCommand { slot, kind: CommandKind::ArmsLength });
    assert!(w.kb_immune(&d, slot));
    assert!(w.use_action(&d, Slot::M1, "arms_length").unwrap());
}

#[test]
fn npc_goto_is_linear_at_six_yalms_per_second() {
    // SEQ:677-681: duration max(dist / 6, 0.05).
    let d = defs();
    let mut w = world();
    w.spawn_npc(&d, "liquid", "liquid", CENTER, 180.0, &SpawnOpts::default()).unwrap();
    w.npc_goto("liquid", Vec2::new(106.0, 100.0)); // 1 s = 60 ticks
    w.step_tweens();
    assert!(close(w.npc_by_key("liquid").unwrap().pos.x, 100.1, 1e-9));
    for _ in 0..59 {
        w.step_tweens();
    }
    assert!(close(w.npc_by_key("liquid").unwrap().pos.x, 106.0, 1e-12));
    assert!(w.tweens.is_empty());
    // unknown key: no-op (SEQ:678-679)
    w.npc_goto("nobody", CENTER);
    assert!(w.tweens.is_empty());
}

#[test]
fn human_input_is_immediate_and_blocked_when_frozen() {
    // R14 (user ruling 2026-12-02): vel = dir * speed at once (Godot PMC:123-128 lerped it by 20 * DT).
    let mut w = world();
    for p in w.players.iter_mut() {
        p.y = 0.0;
        p.on_floor = true;
    }
    w.apply_command(&defs(), &PlayerCommand { slot: Slot::R1, kind: CommandKind::SetPilot(Pilot::Human) });
    w.apply_command(&defs(), &PlayerCommand { slot: Slot::R1, kind: CommandKind::Move { dir: Vec2::new(3.0, 0.0) } });
    assert_eq!(w.player(Slot::R1).input.dir, Vec2::new(1.0, 0.0)); // clamped to |dir| <= 1 (01 §6)
    let x0 = w.player(Slot::R1).pos.x;
    w.step_physics();
    let v1 = 14.3 / 2.3;
    assert!(close(w.player(Slot::R1).vel.x, v1, 1e-12));
    assert!(close(w.player(Slot::R1).pos.x - x0, v1 / 60.0, 1e-12));
    // NaN commands are ignored
    w.apply_command(&defs(), &PlayerCommand { slot: Slot::R1, kind: CommandKind::Move { dir: Vec2::new(f64::NAN, 0.0) } });
    assert_eq!(w.player(Slot::R1).input.dir, Vec2::new(1.0, 0.0));
    // frozen: no movement at all (PMC:113)
    w.freeze(Slot::R1, true);
    let p = w.player(Slot::R1).pos;
    w.step_physics();
    assert_eq!(w.player(Slot::R1).pos, p);
    assert_eq!(w.player(Slot::R1).vel, Vec2::ZERO);
    // commands of a bot seat are ignored
    w.apply_command(&defs(), &PlayerCommand { slot: Slot::T1, kind: CommandKind::Move { dir: Vec2::new(1.0, 0.0) } });
    assert_eq!(w.player(Slot::T1).input.dir, Vec2::ZERO);
}

#[test]
fn set_pilot_bot_resumes_the_ghost() {
    // 01 §6 / review 08 n° 31.
    let mut w = world();
    w.set_pilot(Slot::M1, Pilot::Human);
    w.move_to(Slot::M1, Vec2::new(90.0, 90.0));
    assert_eq!(w.player(Slot::M1).nav.ghost, Some(Vec2::new(90.0, 90.0)));
    assert_eq!(w.player(Slot::M1).nav.target, None); // a human seat does not walk
    w.set_pilot(Slot::M1, Pilot::Bot);
    let nav = &w.player(Slot::M1).nav;
    assert_eq!(nav.target, Some(Vec2::new(90.0, 90.0)));
    assert!(!nav.at_target);
}

// --- bots -------------------------------------------------------------------------------------------------------------

#[test]
fn detour_goes_round_a_zone() {
    // SEQ:511-545: a straight walk through a zone gets a waypoint 50° round the circle, on the destination side.
    let zones = vec![AvoidZone { key: "z".into(), center: CENTER, r: 4.0, soft: false, owner: Owner { phase: 0 } }];
    let from = Vec2::new(100.0, 90.0);
    let to = Vec2::new(100.5, 110.0);
    let w = detour(&zones, from, to, 0.0).expect("blocked path");
    let r = 4.0 + 0.6;
    // radius max(r * 1.1, |from - c|) = 10
    assert!(close(w.distance(CENTER), (r * 1.1f64).max(10.0), 1e-9));
    assert!(waypoint_ok(&zones, from, w));
    // turned towards the destination side (east, since `to` is slightly east)
    assert!(w.x > 100.0);
    // clear path: none ; start inside the zone: none (go straight)
    assert!(detour(&zones, Vec2::new(90.0, 90.0), Vec2::new(110.0, 90.0), 0.0).is_none());
    assert!(detour(&zones, Vec2::new(100.0, 99.0), to, 0.0).is_none());
    // destination next to the zone, the way there does not cut the lethal radius: none
    assert!(detour(&zones, Vec2::new(100.0, 90.0), Vec2::new(100.0, 95.2), 0.0).is_none());
    // soft zone with the destination inside the walk margin (4 + 0.6): none (SEQ:520-526)
    let soft = vec![AvoidZone { soft: true, ..zones[0].clone() }];
    assert!(detour(&soft, from, Vec2::new(100.0, 104.5), 0.0).is_none());
    // ... but a soft zone is still walked round when the destination is beyond the margin (SEQ:495-496)
    assert!(detour(&soft, from, Vec2::new(100.0, 104.8), 0.0).is_some());
}

#[test]
fn move_uses_final_dest_and_detours() {
    let mut w = world();
    w.add_avoid_zone("z", CENTER, 4.0, false);
    w.player_mut(Slot::T1).pos = Vec2::new(100.0, 90.0);
    w.move_to(Slot::T1, Vec2::new(100.5, 110.0));
    let nav = &w.player(Slot::T1).nav;
    assert_eq!(nav.final_dest, Some(Vec2::new(100.5, 110.0)));
    assert_ne!(nav.target, nav.final_dest);
    // an existing key is replaced in place (insertion order kept)
    w.add_avoid_zone("a", Vec2::new(90.0, 90.0), 2.0, false);
    w.add_avoid_zone("z", Vec2::new(95.0, 95.0), 3.0, true);
    assert_eq!(w.avoid_zones.iter().map(|z| z.key.as_str()).collect::<Vec<_>>(), vec!["z", "a"]);
    assert!(w.avoid_zones[0].soft);
    // move_all goes in seat order; stop_all_bots drops detours
    w.stop_all_bots();
    assert!(w.player(Slot::T1).nav.final_dest.is_none());
    assert_eq!(w.player(Slot::T1).nav.target, Some(w.player(Slot::T1).pos));
}

#[test]
fn via_route_and_hold() {
    let mut w = world();
    w.move_via(Slot::H1, &[Vec2::new(90.0, 100.0), Vec2::new(90.0, 110.0), Vec2::new(100.0, 110.0)]);
    assert_eq!(w.player(Slot::H1).nav.target, Some(Vec2::new(90.0, 100.0)));
    // within 0.8 y of the guide point: next leg (SEQ:445, SEQ:463)
    w.player_mut(Slot::H1).pos = Vec2::new(90.5, 100.0);
    w.update_via();
    assert_eq!(w.player(Slot::H1).nav.target, Some(Vec2::new(90.0, 110.0)));
    assert_eq!(w.player(Slot::H1).nav.via.as_ref().unwrap().rest, vec![Vec2::new(100.0, 110.0)]);
    // a move cancels the route
    w.move_to(Slot::H1, CENTER);
    assert!(w.player(Slot::H1).nav.via.is_none());
    // hold_moves parks the move, false replays it (P4:714-719)
    w.hold_moves(Slot::H1, true);
    w.move_to(Slot::H1, Vec2::new(80.0, 80.0));
    assert_eq!(w.player(Slot::H1).nav.target, Some(CENTER));
    w.hold_moves(Slot::H1, false);
    assert_eq!(w.player(Slot::H1).nav.target, Some(Vec2::new(80.0, 80.0)));
}

// --- choices ----------------------------------------------------------------------------------------------------------

#[test]
fn choices_fixed_random_and_cached() {
    let d = defs();
    let mut w = world();
    let v = w.choice(&d, "c8").unwrap();
    assert_eq!(v, crate::rng::draw_index(1, "c8", 8));
    assert_eq!(w.choice(&d, "c8").unwrap(), v); // cached
    // Fixed in range wins, out of range falls back to the draw (SAV:95-115)
    let mut w = world();
    w.choices.settings.insert("c8".into(), ChoiceSetting::Fixed(5));
    assert_eq!(w.choice(&d, "c8").unwrap(), 5);
    let mut w = world();
    w.choices.settings.insert("c8".into(), ChoiceSetting::Fixed(9));
    assert_eq!(w.choice(&d, "c8").unwrap(), crate::rng::draw_index(1, "c8", 8));
    // hidden roll keys are "_" + key (SEQ:643-644), count mismatch is an error
    let r = w.roll("x", 3).unwrap();
    assert_eq!(w.choices.resolved["_x"].value, r);
    assert!(w.roll("x", 4).is_err());
    // roll_shuffle = Fisher-Yates of rolls "key_i" (SEQ:648-653)
    let mut items = vec![1, 2, 3, 4];
    w.roll_shuffle("s", &mut items).unwrap();
    let mut sorted = items.clone();
    sorted.sort();
    assert_eq!(sorted, vec![1, 2, 3, 4]);
    assert!(w.choices.resolved.contains_key("_s_3") && w.choices.resolved.contains_key("_s_1"));
    // forced hidden roll through the settings, like --choice=_k=v
    let mut w = world();
    w.choices.settings.insert("_x".into(), ChoiceSetting::Fixed(2));
    assert_eq!(w.roll("x", 3).unwrap(), 2);
}

#[test]
fn two_random_roles_reroll_on_clash() {
    // SEQ:694-699: b = (a + 1 + roll(key2 + "_alt", 7)) % 8 when equal.
    let mut d = defs();
    d.choices.push(ChoiceDecl { key: "c8b".into(), ..d.choices[0].clone() });
    let mut w = world();
    w.choices.settings.insert("c8".into(), ChoiceSetting::Fixed(3));
    w.choices.settings.insert("c8b".into(), ChoiceSetting::Fixed(3));
    w.choices.settings.insert("_c8b_alt".into(), ChoiceSetting::Fixed(6));
    let [a, b] = w.two_random_roles(&d, "c8", "c8b").unwrap();
    assert_eq!(a, Slot::H2);
    assert_eq!(b, Slot::from_index((3 + 1 + 6) % 8).unwrap());
}

#[test]
fn never_rolled_options_only_come_from_a_fixed_setting() {
    // choices.toml `never_rolled` (user ruling 2026-12-02): a die never lands on them, a fixed value still does.
    let mut d = defs();
    d.choices[0].never_rolled = vec![1, 5];
    let mut seen = [0u32; 8];
    for seed in 0..400u64 {
        let mut w = world();
        w.config.seed = seed;
        w.init_choice_settings(&d);
        w.choices.settings.insert("c8".into(), ChoiceSetting::Random);
        seen[w.choice(&d, "c8").unwrap() as usize] += 1;
    }
    assert_eq!((seen[1], seen[5]), (0, 0), "{seen:?}");
    assert!(seen.iter().enumerate().filter(|(i, _)| *i != 1 && *i != 5).all(|(_, n)| *n > 0), "{seen:?}");
    let mut w = world();
    w.init_choice_settings(&d);
    w.choices.settings.insert("c8".into(), ChoiceSetting::Fixed(5));
    assert_eq!(w.choice(&d, "c8").unwrap(), 5);
}

#[test]
fn provoke_and_shirk_move_the_aggro_head() {
    // R24: Provoke takes the nearest held, targetable NPC in range (25 y edge to edge), recast 30 s; Shirk gives what the
    // user holds to the other tank. Both can also reinforce the current holder's lead.
    let mut d = defs();
    let act = |key: &str, id, recast, effect| ActionDef { key: key.into(), id, status: 0, duration: 0.0, recast, effect };
    d.actions = vec![act("provoke", 7533, 30.0, ActionEffectKind::Provoke), act("shirk", 7537, 120.0, ActionEffectKind::Shirk)];
    for s in [Slot::T1, Slot::T2] {
        d.role_actions.insert(s.key().to_string(), vec!["provoke".into(), "shirk".into()]);
    }
    let mut w = world();
    let mut def = NpcDef::builtin_helper();
    def.hitbox = 3.5;
    let id = w.spawn_npc_from(&def, "boss", "boss", Vec2::new(100.0, 80.0), 0.0, &crate::world::SpawnOpts::default());
    {
        let n = w.npc_mut(id).unwrap();
        n.targetable = true;
        n.visible = true;
    }
    w.player_mut(Slot::T1).pos = Vec2::new(100.0, 90.0);
    w.player_mut(Slot::T2).pos = Vec2::new(100.0, 90.0);
    assert!(!w.use_action(&d, Slot::T2, "provoke").unwrap()); // nobody holds it
    w.set_aggro(id, Some(Slot::T1));
    assert!(w.use_action(&d, Slot::T2, "provoke").unwrap());
    assert_eq!(w.npc(id).unwrap().aggro, Some(Slot::T2));
    assert!(!w.use_action(&d, Slot::T2, "provoke").unwrap()); // already holds it (and on recast)
    assert!(w.use_action(&d, Slot::T2, "shirk").unwrap());
    assert_eq!(w.npc(id).unwrap().aggro, Some(Slot::T1));
    w.player_mut(Slot::T2).pos = Vec2::new(100.0, 140.0); // out of range
    w.set_aggro(id, Some(Slot::T1));
    w.clock.run_tick += 30 * crate::TICK_HZ as u64;
    assert!(!w.use_action(&d, Slot::T2, "provoke").unwrap());
    w.clock.run_tick += 90 * crate::TICK_HZ as u64;
    assert!(!w.use_action(&d, Slot::T2, "shirk").unwrap(), "co-tank out of range");
    w.player_mut(Slot::T2).pos = Vec2::new(100.0, 90.0);
    assert!(w.use_action(&d, Slot::T2, "shirk").unwrap(), "reinforce the MT");
    assert!(w.use_action_on(&d, Slot::T1, "provoke", Some(EntityRef::Npc(id))).unwrap());
    assert_eq!(w.npc(id).unwrap().aggro, Some(Slot::T1));
    assert!(!w.use_action(&d, Slot::T2, "shirk").unwrap(), "Shirk on recast");
}

#[test]
fn provoke_takes_the_target_the_player_sent() {
    // R26: with a target, Provoke takes that NPC (not the nearest one); refused out of range, on a player or an
    // untargetable NPC; the command carries the target.
    let mut d = defs();
    d.actions = vec![ActionDef { key: "provoke".into(), id: 7533, status: 0, duration: 0.0, recast: 30.0, effect: ActionEffectKind::Provoke }];
    d.role_actions.insert(Slot::T2.key().to_string(), vec!["provoke".into()]);
    let mut w = world();
    let mut def = NpcDef::builtin_helper();
    def.hitbox = 1.0;
    let near = w.spawn_npc_from(&def, "near", "near", Vec2::new(100.0, 85.0), 0.0, &crate::world::SpawnOpts::default());
    let far = w.spawn_npc_from(&def, "far", "far", Vec2::new(100.0, 105.0), 0.0, &crate::world::SpawnOpts::default());
    for id in [near, far] {
        let n = w.npc_mut(id).unwrap();
        n.targetable = true;
        n.visible = true;
    }
    w.set_aggro(near, Some(Slot::T1));
    w.set_aggro(far, Some(Slot::T1));
    w.player_mut(Slot::T2).pos = Vec2::new(100.0, 90.0);
    assert!(!w.use_action_on(&d, Slot::T2, "provoke", Some(EntityRef::Player(Slot::T1))).unwrap());
    w.npc_mut(far).unwrap().targetable = false;
    assert!(!w.use_action_on(&d, Slot::T2, "provoke", Some(EntityRef::Npc(far))).unwrap());
    w.npc_mut(far).unwrap().targetable = true;
    w.set_pilot(Slot::T2, Pilot::Human);
    w.apply_command(&d, &PlayerCommand { slot: Slot::T2, kind: CommandKind::UseAction { action: 7533, target: Some(EntityRef::Npc(far)) } });
    assert_eq!(w.npc(far).unwrap().aggro, Some(Slot::T2));
    assert_eq!(w.npc(near).unwrap().aggro, Some(Slot::T1)); // the nearest was not touched
    let j = serde_json::to_string(&CommandKind::UseAction { action: 1, target: Some(EntityRef::Npc(far)) }).unwrap();
    assert!(matches!(serde_json::from_str::<CommandKind>(&j).unwrap(), CommandKind::UseAction { target: Some(_), .. }));
    // an old client's command (no `target`) still parses
    assert!(matches!(serde_json::from_str::<CommandKind>(r#"{"UseAction":{"action":3}}"#).unwrap(), CommandKind::UseAction { target: None, .. }));
}

#[test]
fn tank_limit_break_has_one_party_charge_within_its_phase_window() {
    let mut d = defs();
    let effect = ActionEffectKind::TankLimitBreak { phase: 1, from: 100, until: 220 };
    for (slot, key, id) in [(Slot::T1, "lb_mt", 900), (Slot::T2, "lb_ot", 901)] {
        d.actions.push(ActionDef { key: key.into(), id, status: id, duration: 8., recast: 1., effect });
        d.role_actions.insert(slot.key().into(), vec![key.into()]);
        d.status_defs.insert(key.into(), crate::StatusDef { ids: vec![id], stackable: false });
    }
    let mut w = world();
    for (phase, tick) in [(0, 100), (1, 99), (1, 220), (2, 101)] {
        w.clock.phase = phase;
        w.clock.phase_tick = tick;
        assert!(!w.use_action(&d, Slot::T1, "lb_mt").unwrap());
    }
    w.clock.phase = 1;
    w.clock.phase_tick = 100;
    w.clock.run_tick = 1_000;
    w.player_mut(Slot::M1).dead = true;
    w.player_mut(Slot::T2).dead = true;
    assert!(!w.use_action(&d, Slot::T2, "lb_ot").unwrap());
    w.player_mut(Slot::T2).dead = false;
    assert!(!w.use_action(&d, Slot::T2, "lb_mt").unwrap());
    assert!(w.use_action(&d, Slot::T2, "lb_ot").unwrap());
    assert!(!w.use_action(&d, Slot::T1, "lb_mt").unwrap());
    for s in Slot::ALL {
        assert_eq!(w.has_status(EntityRef::Player(s), "lb_ot"), s != Slot::M1);
        assert!(!w.has_status(EntityRef::Player(s), "lb_mt"));
        assert!(!w.invulnerable(s));
    }
    // Even a shorter job recast must not restore the shared charge.
    w.clock.phase_tick = 219;
    w.clock.run_tick += 119;
    w.player_mut(Slot::T2).dead = true;
    assert!(!w.use_action(&d, Slot::T1, "lb_mt").unwrap());
}

#[test]
fn tank_invulnerability_cancels_hits_and_damage_deaths_for_its_duration() {
    // R26: while the status runs a hit does nothing (no vulnerability, so no second-hit death) and `kill` is ignored; the
    // death wall still kills; after 10 s the seat is vulnerable again; recast 240 s.
    let mut d = defs();
    d.actions = vec![ActionDef { key: "holmgang".into(), id: 43, status: 409, duration: 10.0, recast: 240.0, effect: ActionEffectKind::Invulnerability }];
    d.role_actions.insert(Slot::T1.key().to_string(), vec!["holmgang".into()]);
    d.status_defs.insert("holmgang".into(), crate::StatusDef { ids: vec![409], stackable: false });
    let mut w = world();
    let spec = VulnSpec { key: "water_res_down".into(), secs: 20.0, status: None };
    assert!(w.use_action(&d, Slot::T1, "holmgang").unwrap());
    assert!(w.has_status(EntityRef::Player(Slot::T1), "holmgang"));
    assert!(w.invulnerable(Slot::T1));
    for _ in 0..2 {
        w.hit(&d, &[Slot::T1], Text::key("x"), Some(&spec)).unwrap();
    }
    w.kill(Slot::T1, Text::key("x"));
    assert!(!w.player(Slot::T1).dead && !w.has_vuln(Slot::T1, "water_res_down"));
    assert_eq!(w.fail_count, 0);
    assert!(!w.use_action(&d, Slot::T1, "holmgang").unwrap()); // recast
    w.clock.run_tick += 10 * crate::TICK_HZ as u64;
    assert!(!w.invulnerable(Slot::T1));
    for _ in 0..2 {
        w.hit(&d, &[Slot::T1], Text::key("x"), Some(&spec)).unwrap();
    }
    assert!(w.player(Slot::T1).dead);
}

#[test]
fn npc_chases_its_aggro_holder_and_stops_at_melee_range() {
    // User ruling 2026-12-02 (R6): 9 y/s, stops at hitbox + 0.5 + 2.0 (3.5 -> 6.0 y), faces the holder; no chase
    // without a holder, while stationary, while casting; set_aggro reports each change once.
    let d = defs();
    let mut w = world();
    let mut def = NpcDef::builtin_helper();
    def.hitbox = 3.5;
    let id = w.spawn_npc_from(&def, "boss", "boss", Vec2::new(100.0, 80.0), 0.0, &crate::world::SpawnOpts::default());
    w.player_mut(Slot::T1).pos = Vec2::new(100.0, 100.0);
    w.pending_events.clear();
    w.update_aggro_chase(&d);
    assert_eq!(w.npc(id).unwrap().pos, Vec2::new(100.0, 80.0)); // default: nobody holds it
    w.set_aggro(id, Some(Slot::T1));
    w.set_aggro(id, Some(Slot::T1));
    assert_eq!(w.pending_events.iter().filter(|e| matches!(e.ev, crate::SimEvent::AggroChanged { .. })).count(), 1);
    w.update_aggro_chase(&d);
    let p = w.npc(id).unwrap().pos;
    assert!((p.z - (80.0 + 9.0 / 60.0)).abs() < 1e-9, "{p:?}");
    assert!((w.npc(id).unwrap().face - 180.0).abs() < 1e-6);
    for _ in 0..600 {
        w.update_aggro_chase(&d);
    }
    assert!((w.npc(id).unwrap().pos.distance(Vec2::new(100.0, 100.0)) - 6.0).abs() < 1e-9);
    // the holder walks closer: the boss does not back off
    w.player_mut(Slot::T1).pos = Vec2::new(100.0, 97.0);
    w.update_aggro_chase(&d);
    assert!((w.npc(id).unwrap().pos.z - 94.0).abs() < 1e-9);
    // Being stationary prevents movement while an explicit facing lock also prevents turning.
    w.player_mut(Slot::T1).pos = Vec2::new(100.0, 110.0);
    w.set_stationary(id, true);
    w.lock_facing(id, true);
    w.set_npc_bearing(id, 0.0);
    w.update_aggro_chase(&d);
    assert!((w.npc(id).unwrap().pos.z - 94.0).abs() < 1e-9);
    assert_eq!(w.npc(id).unwrap().face, 0.0);
    w.set_stationary(id, false);
    w.lock_facing(id, false);

    // A cast holds position and bearing even through an aggro swap. An explicit script can still turn the boss.
    let before_cast = w.npc(id).unwrap().pos;
    w.cast(crate::types::EntityRef::Npc(id), 1, 3.0, None, true);
    w.player_mut(Slot::T2).pos = before_cast + Vec2::new(12.0, 0.0);
    w.set_aggro(id, Some(Slot::T2));
    w.update_aggro_chase(&d);
    assert_eq!(w.npc(id).unwrap().pos, before_cast);
    assert_eq!(w.npc(id).unwrap().face, 0.0);
    w.set_npc_bearing(id, 45.0);
    w.clock.phase_tick += 3 * crate::TICK_HZ as u64 - 1;
    w.update_aggro_chase(&d);
    assert_eq!(w.npc(id).unwrap().pos, before_cast);
    assert_eq!(w.npc(id).unwrap().face, 45.0);

    // On the expiry tick the chase resumes toward the new holder, even before cast cleanup.
    w.clock.phase_tick += 1;
    w.update_aggro_chase(&d);
    assert!((w.npc(id).unwrap().pos.x - (before_cast.x + 9.0 / 60.0)).abs() < 1e-9);
    assert_eq!(w.npc(id).unwrap().pos.z, before_cast.z);
    assert!((w.npc(id).unwrap().face - 90.0).abs() < 1e-6);
}

#[test]
fn hp_rate_changes_remain_continuous_and_reject_invalid_targets() {
    let mut d = defs();
    d.hp_curves = vec![HpCurveDef {
        key: "meteor".into(),
        npc: None,
        phase: None,
        npc_key: None,
        max_hp: Some(116948),
        points: vec![HpPointDef { at: HpAt::T(0.), hp: 100. }],
        require: vec![],
    }];
    let mut w = world();
    let id = w.spawn_npc_from(&NpcDef::builtin_helper(), "m", "helper", CENTER, 0., &Default::default());
    assert!(w.hp_to(id, 0., 10.).is_err());
    w.set_hp_curve(&d, id, "meteor", vec![]).unwrap();
    w.hp_to(id, 0., 10.).unwrap();
    w.clock.phase_tick = 300;
    assert_eq!(w.hp_pct(id), Some(50.));
    w.hp_to(id, 0., 2.).unwrap();
    assert_eq!(w.hp_pct(id), Some(50.));
    for (pct, seconds) in [(f64::NAN, 1.), (101., 1.), (-1., 1.), (0., -1.), (0., f64::INFINITY)] {
        assert!(w.hp_to(id, pct, seconds).is_err());
    }
    w.clock.phase_tick += 60;
    assert_eq!(w.hp_pct(id), Some(25.));
    w.hp_to(id, 0., 0.).unwrap();
    assert_eq!(w.hp_pct(id), Some(0.));
    w.pending_events.clear();
    w.update_hp();
    w.update_hp();
    assert_eq!(w.pending_events.iter().filter(|e| matches!(e.ev, crate::SimEvent::HpCheckpoint { .. })).count(), 1);
}

#[test]
fn party_wipe_respects_seek_and_training_but_bypasses_tank_mitigation() {
    let mut w = world();
    w.player_mut(Slot::T1).invuln_until = Some(100);
    w.player_mut(Slot::R1).dead = true;
    w.clock.end = Some(EndMarker { tick: 1000, kind: EndKind::Phase });
    w.seek_protection = true;
    w.wipe_party(Text::key("enrage"));
    assert!(w.fails.is_empty());
    assert_eq!(w.clock.end.unwrap().kind, EndKind::Phase);
    assert_eq!(w.players.iter().filter(|p| p.dead).count(), 1);
    w.seek_protection = false;
    w.wipe_party(Text::key("enrage"));
    w.wipe_party(Text::key("enrage"));
    assert!(w.players.iter().all(|p| p.dead));
    assert_eq!(w.fails.len(), 7);
    assert_eq!(w.clock.end.unwrap().kind, EndKind::Mechanic);
    assert_eq!(w.clock.end.unwrap().tick, 120);
    let mut practice = world();
    practice.config.immortal_bots = true;
    practice.config.immortal_players = true;
    practice.wipe_party(Text::key("enrage"));
    assert!(practice.players.iter().all(|p| !p.dead));
    assert!(practice.clock.end.is_none());
    assert_eq!(practice.fails.len(), 8);
}

#[test]
fn hp_curve_interpolates_journals_checkpoints_and_checks_requirements() {
    // R8: linear between checkpoints, a step when two share a time, checkpoints journaled once, the requirement on
    // removal (strictly above `at_most` fails, with the args and the hp).
    let mut d = defs();
    d.hp_curves = vec![HpCurveDef {
        key: "doll".into(),
        npc: None,
        phase: None,
        npc_key: None,
        max_hp: Some(43540),
        points: vec![
            HpPointDef { at: HpAt::T(0.0), hp: 100.0 },
            HpPointDef { at: HpAt::T(10.0), hp: 24.9 },
            HpPointDef { at: HpAt::T(10.0), hp: 20.0 },
            HpPointDef { at: HpAt::T(20.0), hp: 0.0 },
        ],
        require: vec![HpRequireDef { when: HpWhen::Remove, at_most: 24.9, fail: "fed".into() }],
    }];
    let mut w = world();
    let id = w.spawn_npc_from(&NpcDef::builtin_helper(), "d", "helper", CENTER, 0.0, &crate::world::SpawnOpts::default());
    w.set_hp_curve(&d, id, "doll", vec![("who".into(), TextArg::Role(Slot::M1))]).unwrap();
    w.clock.phase_tick = 300;
    assert!(close(w.hp_pct(id).unwrap(), 100.0 - 75.1 / 2.0, 1e-9));
    w.clock.phase_tick = 600;
    assert!(close(w.hp_pct(id).unwrap(), 20.0, 1e-9)); // the step
    w.pending_events.clear();
    w.update_hp();
    let n = w.pending_events.iter().filter(|e| matches!(e.ev, crate::SimEvent::HpCheckpoint { .. })).count();
    assert_eq!(n, 3); // 100, 24.9, 20 (not yet 0)
    w.update_hp();
    assert_eq!(w.pending_events.iter().filter(|e| matches!(e.ev, crate::SimEvent::HpCheckpoint { .. })).count(), 3);
    // removed at 20 %: no fail; another one removed at 9 s (> 24.9 %): the fail
    w.remove_npc("d");
    assert!(w.fails.is_empty());
    let id2 = w.spawn_npc_from(&NpcDef::builtin_helper(), "e", "helper", CENTER, 0.0, &crate::world::SpawnOpts::default());
    w.set_hp_curve(&d, id2, "doll", vec![("who".into(), TextArg::Role(Slot::M1))]).unwrap();
    w.clock.phase_tick = 599;
    w.remove_npc("e");
    assert_eq!(w.fails.len(), 1);
    assert_eq!(w.fails[0].text.key, "fed");
    assert!(w.fails[0].text.arg("who").is_some() && w.fails[0].text.arg("hp").is_some());
}

#[test]
fn hp_gap_requirement_fails_only_above_its_limit_on_the_entry_tick() {
    // R8 follow-up (hp.toml [[gap]]): |hp(a) - hp(b)| <= at_most on the tick of each entry calling `entry`
    let mut d = defs();
    let curve = |key: &str, end: f64| HpCurveDef {
        key: key.into(),
        npc: None,
        phase: None,
        npc_key: None,
        max_hp: None,
        points: vec![HpPointDef { at: HpAt::T(0.0), hp: 100.0 }, HpPointDef { at: HpAt::T(20.0), hp: end }],
        require: Vec::new(),
    };
    d.hp_curves = vec![curve("a", 0.0), curve("b", 10.0)];
    d.hp_gaps = vec![crate::HpGapDef {
        a: "a".into(),
        b: "b".into(),
        entry: "pain".into(),
        offset: 0.0,
        at_most: 5.0,
        fail: "gap".into(),
    }];
    // gap 2.5 at 5 s, 7.5 at 15 s
    d.phases[0].entries = vec![
        crate::TimelineEntry::new(5.0, "pain", Vec::new(), 0, crate::EntrySource::Phase),
        crate::TimelineEntry::new(15.0, "pain", Vec::new(), 1, crate::EntrySource::Phase),
    ];
    let mut w = world();
    let opts = crate::world::SpawnOpts::default();
    let ia = w.spawn_npc_from(&NpcDef::builtin_helper(), "a", "helper", CENTER, 0.0, &opts);
    let ib = w.spawn_npc_from(&NpcDef::builtin_helper(), "b", "helper", CENTER, 0.0, &opts);
    w.set_hp_curve(&d, ia, "a", Vec::new()).unwrap();
    w.set_hp_curve(&d, ib, "b", Vec::new()).unwrap();
    for tick in 0..=1200 {
        w.clock.phase_tick = tick;
        w.check_hp_gaps(&d);
    }
    assert_eq!(w.fails.len(), 1);
    assert_eq!(w.fails[0].phase_tick, 900);
    assert_eq!(w.fails[0].text.key, "gap");
    assert!(w.fails[0].text.arg("gap").is_some());
}

#[test]
fn square_arena_corners_clamp_and_rearm_on_the_nearest_side() {
    let a = ArenaDef { shape: ArenaShape::Square { half_width: 21.0 }, deathwall: DeathwallMode::Kill, ..Default::default() };
    let mut d = defs();
    d.arena = a;
    for p in &mut d.phases {
        p.arena = a;
    }
    let mut w = world();
    let seat = Slot::T1;
    let corner = Vec2::new(121.0, 79.0);
    assert!(a.contains(corner));
    assert!(!a.contains(Vec2::new(121.001, 79.0)));
    assert!(a.overlaps_body(Vec2::new(121.3, 78.7), 0.5));
    assert!(!a.overlaps_body(Vec2::new(121.4, 78.6), 0.5));
    w.player_mut(seat).pos = corner;
    w.deathwall_detect(&d);
    assert!(!w.player(seat).dead);
    w.config.immortal_bots = true;
    w.player_mut(seat).pos = Vec2::new(122.0, 81.0);
    w.deathwall_detect(&d);
    assert_eq!(w.player(seat).pos, Vec2::new(121.0, 81.0));
    w.player_mut(seat).pos = Vec2::new(122.0, 78.0);
    w.deathwall_detect(&d);
    assert_eq!(w.player(seat).pos, corner);
    assert_eq!(w.prevented_deaths(), 1);
    w.player_mut(seat).pos = Vec2::new(120.0, 80.0);
    w.deathwall_detect(&d);
    w.player_mut(seat).pos = Vec2::new(120.0, 78.0);
    w.deathwall_detect(&d);
    assert_eq!(w.prevented_deaths(), 2);
    w.config.immortal_bots = false;
    w.player_mut(Slot::M1).pos = Vec2::new(100.0, 78.0);
    w.deathwall_detect(&d);
    assert!(w.player(Slot::M1).dead && w.player(Slot::M1).frozen);
}

#[test]
fn immortal_records_deaths_but_keeps_the_seat_alive() {
    // R10: same fail line, counted and listed, the seat alive; the death wall holds the seat on the edge, one line per
    // crossing (re-armed 0.5 y inside); off: today's behaviour.
    let mut d = defs();
    d.arena.deathwall = DeathwallMode::Kill;
    for p in &mut d.phases {
        p.arena.deathwall = DeathwallMode::Kill;
    }
    // R12: the bots' setting covers the seats on a bot (all of them in `world()`)
    let mut w = world();
    w.config.immortal_bots = true;
    w.kill(Slot::M1, Text::key("hit"));
    assert!(!w.player(Slot::M1).dead);
    assert_eq!((w.fail_count, w.fails_listed(), w.prevented_deaths_bots, w.prevented_deaths_players), (1, 1, 1, 0));
    assert_eq!(w.fails[0].death_of, Some(Slot::M1));
    w.player_mut(Slot::T1).pos = Vec2::new(100.0, 100.0 - 20.3);
    w.deathwall_detect(&d);
    assert_eq!((w.fail_count, w.prevented_deaths()), (2, 2));
    assert!(!w.player(Slot::T1).dead && !w.player(Slot::T1).frozen);
    assert!(close(w.player(Slot::T1).pos.distance(CENTER), 20.0, 1e-9)); // held on the edge
    w.player_mut(Slot::T1).pos = Vec2::new(100.0, 100.0 - 20.2);
    w.deathwall_detect(&d);
    assert_eq!(w.fail_count, 2); // still the same crossing
    w.player_mut(Slot::T1).pos = Vec2::new(100.0, 100.0 - 19.0);
    w.deathwall_detect(&d);
    w.player_mut(Slot::T1).pos = Vec2::new(100.0, 100.0 - 20.3);
    w.deathwall_detect(&d);
    assert_eq!(w.fail_count, 3); // a new crossing
    // off
    let mut w = world();
    w.kill(Slot::M1, Text::key("hit"));
    assert!(w.player(Slot::M1).dead);
    assert_eq!(w.prevented_deaths(), 0);
}

#[test]
fn immortal_follows_the_current_pilot_of_the_seat() {
    // R12: players' setting only -> a bot seat dies, a human seat survives; after a pilot change the seat follows the
    // setting of its new pilot.
    let d = defs();
    let mut w = world();
    w.config.immortal_players = true;
    w.apply_command(&d, &PlayerCommand { slot: Slot::R1, kind: CommandKind::SetPilot(Pilot::Human) });
    w.kill(Slot::R1, Text::key("hit"));
    w.kill(Slot::M1, Text::key("hit"));
    assert!(!w.player(Slot::R1).dead && w.player(Slot::M1).dead);
    assert_eq!((w.prevented_deaths_players, w.prevented_deaths_bots), (1, 0));
    // the interface's view: per-seat immortal flag and prevented count
    let v = crate::view::WorldView::of(&w);
    let pv = |s: Slot| v.players.iter().find(|p| p.slot == s).unwrap().clone();
    assert!(pv(Slot::R1).immortal && pv(Slot::R1).alive && pv(Slot::R1).prevented_deaths == 1);
    assert!(!pv(Slot::M1).immortal && !pv(Slot::M1).alive && pv(Slot::M1).prevented_deaths == 0);
    w.apply_command(&d, &PlayerCommand { slot: Slot::R1, kind: CommandKind::SetPilot(Pilot::Bot) });
    w.kill(Slot::R1, Text::key("hit"));
    assert!(w.player(Slot::R1).dead);
    assert_eq!(w.fail_count, 3);
}

#[test]
fn a_human_seat_has_no_inertia() {
    // R14 (user ruling 2026-12-02): full speed on the first tick after the command, no displacement on the tick after
    // the release (Godot lerped the velocity by 20 * delta, PMC:125-128).
    let d = defs();
    let mut w = world();
    w.apply_command(&d, &PlayerCommand { slot: Slot::R1, kind: CommandKind::SetPilot(Pilot::Human) });
    for _ in 0..30 {
        w.step_physics(); // land on the floor
    }
    let speed = w.move_speed(Slot::R1);
    let p0 = w.player(Slot::R1).pos;
    w.apply_command(&d, &PlayerCommand { slot: Slot::R1, kind: CommandKind::Move { dir: Vec2::new(1.0, 0.0) } });
    w.step_physics();
    let p1 = w.player(Slot::R1).pos;
    assert!(close(p1.distance(p0), speed / 60.0, 1e-9), "{} vs {}", p1.distance(p0), speed / 60.0);
    w.apply_command(&d, &PlayerCommand { slot: Slot::R1, kind: CommandKind::Move { dir: Vec2::ZERO } });
    w.step_physics();
    assert_eq!(w.player(Slot::R1).pos, p1);
}

#[test]
fn a_dead_seat_does_not_move_turn_or_act() {
    // R11 (user ruling 2026-12-02): a dead bot ignores strat moves and facing and stops walking; a dead human ignores
    // its move / face / jump / action commands and stops where it died.
    let d = defs_with_actions();
    let mut w = world();
    w.move_to(Slot::M1, Vec2::new(110.0, 100.0));
    w.step_physics();
    let p0 = w.player(Slot::M1).pos;
    w.kill(Slot::M1, Text::key("hit"));
    w.step_physics();
    assert_eq!(w.player(Slot::M1).pos, p0, "the dead bot stopped where it died");
    w.move_to(Slot::M1, Vec2::new(90.0, 100.0));
    w.face_toward(Slot::M1, Vec2::new(90.0, 100.0));
    let face = w.player(Slot::M1).face;
    for _ in 0..30 {
        w.step_physics();
    }
    assert_eq!((w.player(Slot::M1).pos, w.player(Slot::M1).face), (p0, face));
    // human
    w.apply_command(&d, &PlayerCommand { slot: Slot::R1, kind: CommandKind::SetPilot(Pilot::Human) });
    w.apply_command(&d, &PlayerCommand { slot: Slot::R1, kind: CommandKind::Move { dir: Vec2::new(1.0, 0.0) } });
    for _ in 0..10 {
        w.step_physics();
    }
    let h0 = w.player(Slot::R1).pos;
    w.kill(Slot::R1, Text::key("hit"));
    w.step_physics();
    assert_eq!(w.player(Slot::R1).pos, h0, "the dead human stopped where it died");
    let face = w.player(Slot::R1).face;
    for kind in [
        CommandKind::Move { dir: Vec2::new(0.0, 1.0) },
        CommandKind::Face { bearing: 123.0 },
        CommandKind::Jump,
        CommandKind::Dash { bearing: 90.0 },
        CommandKind::Sprint,
    ] {
        w.apply_command(&d, &PlayerCommand { slot: Slot::R1, kind });
    }
    for _ in 0..30 {
        w.step_physics();
    }
    assert_eq!((w.player(Slot::R1).pos, w.player(Slot::R1).face), (h0, face));
    assert!(w.player(Slot::R1).statuses.is_empty() && w.tweens.is_empty());
}

#[test]
fn deathwall_kill_on_the_crossing_tick() {
    // User ruling 2026-12-02: the fail comes on the tick the centre crosses the edge, the seat dies and is frozen.
    let mut d = defs();
    d.arena.deathwall = DeathwallMode::Kill;
    for p in &mut d.phases {
        p.arena.deathwall = DeathwallMode::Kill;
    }
    let mut w = world();
    w.player_mut(Slot::T1).pos = Vec2::new(100.0, 100.0 - 19.99);
    w.deathwall_detect(&d);
    assert!(w.fails.is_empty());
    w.player_mut(Slot::T1).pos = Vec2::new(100.0, 100.0 - 20.01);
    w.deathwall_detect(&d);
    assert_eq!((w.fails.len(), w.fail_count, w.fails_listed()), (1, 1, 1));
    assert_eq!(w.fails[0].text.key, keys::FAIL_DEATH);
    assert_eq!(w.fails[0].death_of, Some(Slot::T1));
    assert!(w.player(Slot::T1).dead && w.player(Slot::T1).frozen);
    w.clock.phase_tick += 1;
    w.deathwall_detect(&d);
    w.deathwall_flush(&d);
    assert_eq!(w.fails.len(), 1); // once
    w.kill(Slot::T1, Text::key("later hit"));
    assert_eq!((w.fails.len(), w.fail_count), (1, 1)); // out of the fight: no second death line
}

// --- targeting --------------------------------------------------------------------------------------------------------

#[test]
fn target_rules() {
    use crate::rules::{pick_targets, slots_by_distance, TargetRule};
    let mut w = world();
    for s in Slot::ALL {
        w.player_mut(s).pos = CENTER + bearing_dir(0.0) * (s.index() as f64 + 1.0);
    }
    // equal distances: seat order (stable sort, 01 §12)
    w.player_mut(Slot::R2).pos = w.player(Slot::T1).pos;
    let by = slots_by_distance(&w, CENTER, &Slot::ALL);
    assert_eq!(&by[..3], &[Slot::T1, Slot::R2, Slot::T2]);
    assert_eq!(pick_targets(&w, &TargetRule::Closest { count: 2 }, CENTER, true), vec![Slot::T1, Slot::R2]);
    assert_eq!(pick_targets(&w, &TargetRule::Furthest { count: 1 }, CENTER, true), vec![Slot::R1]);
    w.player_mut(Slot::R1).dead = true;
    assert_eq!(pick_targets(&w, &TargetRule::Furthest { count: 1 }, CENTER, false), vec![Slot::M2]);
    assert_eq!(pick_targets(&w, &TargetRule::All, CENTER, false).len(), 7);
    let rule = TargetRule::Choice { key: "ice".into(), pool: vec![Slot::T1, Slot::T2], count: 1 };
    let preview = pick_targets(&w, &rule, CENTER, true);
    let picked = w.pick_targets(&rule, CENTER, true).unwrap();
    assert_eq!(preview, picked);
    assert_eq!(picked.len(), 1);
    assert!(w.choices.resolved.contains_key("ice_1"));
}

#[test]
fn resolve_rule_order() {
    use crate::rules::{resolve, AimedHit, FailRule};
    let d = defs();
    let mut w = world();
    let rule = FailRule {
        key: "p1.tornado".into(),
        enabled: true,
        max_hits: 1,
        vuln: None,
        kill_if_status: None,
        min_stack: 0,
        foreign_kills: true,
    };
    let hits = vec![
        AimedHit { aimed_at: Some(Slot::T1), slots: vec![Slot::T1, Slot::H1] },
        AimedHit { aimed_at: Some(Slot::T2), slots: vec![Slot::T2, Slot::H1] },
    ];
    resolve(&mut w, &d, &rule, &hits, Text::key("spell")).unwrap();
    // foreign kills first (H1 twice), then overlaps (H1 hit by 2)
    let deaths: Vec<_> = w.fails.iter().map(|f| f.death_of).collect();
    assert_eq!(deaths, vec![Some(Slot::H1), Some(Slot::H1), Some(Slot::H1)]);
    // disabled through the run configuration
    let mut w = world();
    w.config.rule_overrides.insert("p1.tornado".into(), false);
    resolve(&mut w, &d, &rule, &hits, Text::key("spell")).unwrap();
    assert!(w.fails.is_empty());
    // min stack
    let mut w = world();
    let stack = FailRule { key: "s".into(), min_stack: 3, foreign_kills: false, max_hits: 9, ..rule };
    resolve(&mut w, &d, &stack, &[AimedHit { aimed_at: None, slots: vec![Slot::M1, Slot::M2] }], Text::key("x"))
        .unwrap();
    assert!(w.player(Slot::M1).dead && w.player(Slot::M2).dead);
}

// --- npcs -------------------------------------------------------------------------------------------------------------

#[test]
fn npc_journal_ids_and_key_overwrite() {
    // REC:87-104: "<OID hex>#<n>", n counted over the run; SEQ:359: a reused key leaves the old NPC alive.
    let d = defs();
    let mut w = world();
    let a = w.spawn_npc(&d, "liquid", "liquid", CENTER, 180.0, &SpawnOpts::default()).unwrap();
    let b = w.spawn_npc(&d, "liquid", "liquid", CENTER, 0.0, &SpawnOpts::default()).unwrap();
    assert_eq!(w.npc(a).unwrap().journal_id, "2C47#0");
    assert_eq!(w.npc(b).unwrap().journal_id, "2C47#1");
    assert_eq!(w.npc_id("liquid"), Some(b));
    assert_eq!(w.live_npcs().count(), 2);
    let h = w.helper_cast(&d, Vec2::new(90.0, 90.0), 18865, 3.0);
    assert_eq!(w.npc(h).unwrap().journal_id, "233C#0");
    assert!(!w.npc(h).unwrap().visible);
    let c = w.npc(h).unwrap().cast.as_ref().expect("a helper's omen is part of the view");
    assert_eq!((c.aid, c.start_tick, c.cast_s, c.bar), (18865, w.clock.phase_tick, 3.0, false));
    assert!(w.remove_npc("liquid"));
    assert!(w.npc(b).is_none() && w.npc(a).is_some());
    assert!(!w.remove_npc("liquid"));
    // follow: step min(d - dist, 6 * DT) towards the seat, facing it (SEQ:267-280)
    w.player_mut(Slot::T1).pos = Vec2::new(100.0, 110.0);
    w.teleport_npc(a, CENTER);
    w.follow(a, Slot::T1, 2.0);
    w.update_followers();
    assert!(close(w.npc(a).unwrap().pos.z, 100.0 + 0.1, 1e-12));
    assert!(close(w.npc(a).unwrap().face, 180.0, 1e-9));
}

#[test]
fn tethers_and_markers() {
    let mut w = world();
    let (t1, t2, h1) = (EntityRef::Player(Slot::T1), EntityRef::Player(Slot::T2), EntityRef::Player(Slot::H1));
    w.tether(t1, t2, 17);
    w.tether(t1, h1, 17);
    assert!(w.untether(t1, None)); // first tether of the source (tether_controller.gd:49-50)
    assert_eq!(w.tethers.len(), 1);
    assert_eq!(w.tethers[0].tgt, h1);
    w.untether_all();
    assert!(w.tethers.is_empty());
    let n_removed = w.pending_events.iter().filter(|e| matches!(e.ev, crate::SimEvent::TetherRemoved { .. })).count();
    assert_eq!(n_removed, 2);
    w.headmarker(t1, 65);
    w.marker(t2, "LC_1");
    assert_eq!(w.headmarkers.len(), 2);
    w.clear_headmarker(t1, 65);
    w.clear_marker(t2, "LC_1");
    assert!(w.headmarkers.is_empty());
    // the VFX log (display layers): one record per (actor, path), latest spawn wins, shown in the client view
    w.vfx(t1, "vfx/lockon/eff/m0361trg_a1t.avfx");
    w.vfx(t2, "vfx/lockon/eff/m0361trg_a1t.avfx");
    w.vfx(t1, "vfx/lockon/eff/m0361trg_a1t.avfx");
    assert_eq!(w.vfx_log.len(), 2);
    assert_eq!(crate::view::WorldView::of(&w).vfx.len(), 2);
    w.headmarker(t1, 79);
    assert_eq!(w.headmarkers[0].tick, w.clock.run_tick);
}

// --- journal number format --------------------------------------------------------------------------------------------

#[test]
fn journal_number_format() {
    // REC:295-299: snappedf(v, 0.0001), "-0.0" -> "0.0"; Godot JSON keeps ".0" on whole floats (ORA "x":100.0).
    assert_eq!(fmt_float(100.0), "100.0");
    assert_eq!(fmt_float(63.0 + 1.0 / 60.0), "63.0167");
    assert_eq!(fmt_float(-0.00001), "0.0");
    assert_eq!(fmt_float(14.3 / 2.3), "6.2174");
    assert_eq!(fmt_float(1.0 / 2.3 - 25.0 / 2.3 / 3600.0), "0.4318");
    assert_eq!(fmt_float(-0.0164), "-0.0164");
    assert_eq!(fmt_float(0.00005), "0.0001"); // floor(x + 0.5)
    assert_eq!(fmt_float(89.39339999), "89.3934");
}

#[test]
fn format_fixed_rounds_ties_away_from_zero() {
    // P2:1414 "%.0f" % 22.5 -> "23" in the oracle (ORA p2/m4 shield fail); Rust's "{:.0}" gives "22".
    assert_eq!(crate::journal::format_fixed(22.5, 0), "23");
    assert_eq!(crate::journal::format_fixed(-22.5, 0), "-23");
    assert_eq!(crate::journal::format_fixed(35.0, 0), "35");
    assert_eq!(crate::journal::format_fixed(1.25, 1), "1.3");
    assert_eq!(crate::journal::format_fixed(7.04, 1), "7.0");
}

// --- phase clock ------------------------------------------------------------------------------------------------------

#[test]
fn phase_time_accumulates_fixed_steps() {
    // EVT:47-49 phase_time += delta: from a start at 104.0 s, 78 frames later Godot reads 105.29999999999993, below a
    // Nisi end of 69.3 + 36 = 105.3 (ORA p2/m4: still held, r2 and h2 not pushed apart in that sample).
    let mut w = world();
    w.clock.set_phase_time(6240, 104.0);
    for _ in 0..78 {
        w.clock.advance();
    }
    assert_eq!(w.clock.phase_tick, 6318);
    assert!(w.now() < 69.3 + 36.0);
    assert!(w.now() > 105.29);
    // a clock moved by hand falls back to phase_tick / 60
    w.clock.phase_tick += 1;
    assert_eq!(w.now(), 6319.0 / 60.0);
}

#[test]
fn players_walk_through_each_other_and_step_aside_resumes() {
    // R13 (user ruling 2026-12-02): no push between players; `step_aside` goes through a point then resumes the walk.
    let mut w = world();
    for s in Slot::ALL {
        w.player_mut(s).pos = Vec2::new(60.0 + s.index() as f64 * 4.0, 60.0);
    }
    w.player_mut(Slot::T1).pos = Vec2::new(100.0, 100.0);
    w.player_mut(Slot::T2).pos = Vec2::new(100.2, 100.0);
    for _ in 0..30 {
        w.step_physics();
    }
    assert_eq!(w.player(Slot::T1).pos, Vec2::new(100.0, 100.0));
    assert_eq!(w.player(Slot::T2).pos, Vec2::new(100.2, 100.0));
    w.move_to(Slot::M1, Vec2::new(60.0, 80.0));
    w.step_aside(Slot::M1, Vec2::new(70.0, 60.0));
    assert_eq!(w.player(Slot::M1).nav.target, Some(Vec2::new(70.0, 60.0)));
    assert_eq!(w.player(Slot::M1).nav.via.as_ref().map(|v| v.rest.clone()), Some(vec![Vec2::new(60.0, 80.0)]));
}
