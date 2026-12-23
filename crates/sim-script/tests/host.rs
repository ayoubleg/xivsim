//! sim-script tests: the fixture pack `tests/fixtures/fx` mounted over the real `packs/common`, every API group, the
//! journal end to end, snapshots, budget, errors and the static checks.

use std::path::PathBuf;
use std::sync::Arc;

use xivsim_pack::i18n::Localizer;
use xivsim_pack::{mount, DirSource, MemorySource, Pack, PackSource};
use xivsim_sim_core::journal::{Header, JournalWriter};
use xivsim_sim_core::{
    ChoiceSetting, EntityRef, RunConfig, RunDefs, RunMode, RunState, ScriptTarget, Scripts, SimEvent, Sim, Slot, Value,
    Vec2, World,
};
use xivsim_sim_script::ScriptHost;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn fixture_pack() -> Pack {
    let common = DirSource::new(root().join("../../packs/common"));
    let fx = DirSource::new(root().join("tests/fixtures/fx"));
    match mount(Some(&common), &fx) {
        Ok(p) => p,
        Err(d) => panic!("mount failed: {:#?}", d),
    }
}

fn mech(m: &str) -> RunConfig {
    RunConfig::new(RunMode::Mechanic { phase: "p1".into(), mechanic: m.into() }, "s1")
}

struct Run {
    journal: String,
    events: Vec<SimEvent>,
    world: World,
}

fn run(pack: &Pack, cfg: RunConfig) -> Run {
    let defs = Arc::new(pack.run_defs(&cfg.strat).expect("run defs"));
    let mut host = ScriptHost::load(pack, &cfg.strat).expect("load");
    let loc = Localizer::new(pack, None).expect("localizer");
    let mut sim = Sim::start(defs, cfg.clone(), &mut host).expect("start");
    let mut jw = JournalWriter::new(Vec::new(), Header::new("mechanic", &cfg.strat, cfg.seed));
    let mut events = Vec::new();
    let ev = sim.drain_events();
    jw.events(&ev, &sim.world, &loc).unwrap();
    events.extend(ev.into_iter().map(|e| e.ev));
    for _ in 0..10_000 {
        let r = sim.step(&[], &mut host);
        let ev = sim.drain_events();
        jw.events(&ev, &sim.world, &loc).unwrap();
        events.extend(ev.into_iter().map(|e| e.ev));
        if r.ended {
            break;
        }
        jw.tick(&sim.world, &loc).unwrap();
    }
    jw.verdict(&sim.world).unwrap();
    Run { journal: String::from_utf8(jw.into_inner()).unwrap(), events, world: sim.world }
}

#[test]
fn fixture_mounts_and_checks_clean() {
    let pack = fixture_pack();
    let mut d = pack.check_static();
    d.extend(ScriptHost::check(&pack));
    let errors: Vec<_> = d.iter().filter(|x| x.is_error()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    // layering: common keys are reachable, fx keys too
    let loc = Localizer::new(&pack, None).unwrap();
    assert_eq!(loc.render("en", &xivsim_sim_core::Text::key("role-t1")), "Tank 1");
    assert_eq!(loc.render("en", &xivsim_sim_core::Text::key("fx-wave")), "Wave");
}

#[test]
fn end_to_end_mechanic_journal() {
    let pack = fixture_pack();
    let r = run(&pack, mech("late"));
    let j = &r.journal;
    // header first, verdict last
    assert!(j.lines().next().unwrap().contains("\"header\""), "{}", &j[..200.min(j.len())]);
    assert!(j.lines().last().unwrap().contains("verdict"));
    // events produced by the scripts of the "late" mechanic (start "mid" at 2.0, reached by skip_to)
    let has = |s: &str| j.lines().any(|l| l.contains(s));
    assert!(has("\"ev\":\"npc_spawned\""));
    assert!(has("\"ev\":\"action_effect\""), "wave effect");
    assert!(has("\"ev\":\"status_added\""), "vuln / mark statuses");
    // the strat value names h2: the fail line is rendered from fx-fail-lightning with a role, an INT and a num()
    // num(1.25, 1) is "1.3": GDScript "%.1f" rounds a tie away from zero (sim-core journal::format_fixed)
    assert!(has("DEATH: Healer 2 took the lightning 2 times (1.3)"), "{j}");
    // script state: pulses from skip_to (-1) only: every repeat entry (1.0 .. 1.75) is before the start point 2.0
    let mech = r.world.script.mech.as_map().unwrap();
    assert_eq!(mech["pulses"], Value::Array(vec![Value::Int(-1)]));
    // generated choice: default index 0 of combinations(roles, 2) = [t1, t2]
    assert_eq!(mech["pair"], Value::Array(vec![Value::Str("t1".into()), Value::Str("t2".into())]));
    // add1 is spawned at 0.5, before the start point: remove_npc on a missing key is a no-op (SEQ:364-370)
    assert!(!r.events.iter().any(|e| matches!(e, SimEvent::NpcFx { .. })));
    assert!(matches!(r.world.run_state, RunState::Ended { .. }));
}

#[test]
fn opening_runs_timers_baits_steps_and_strat_timeline() {
    let pack = fixture_pack();
    let r = run(&pack, mech("opening"));
    let mech = r.world.script.mech.as_map().unwrap();
    // after(0.5, "late_cast", [2]) ran
    assert_eq!(mech["order"], Value::Array(vec![Value::Int(2)]));
    // repeat + anchors: pulse(0) 1.0, pulse_after(1) 1.25, pulse(1) 1.5, pulse_after(3) 1.75
    assert_eq!(mech["pulses"], Value::Array(vec![Value::Int(0), Value::Int(1), Value::Int(1), Value::Int(3)]));
    // strat timeline entry (strat_only(1) at 1.2) changed the strat state
    assert_eq!(r.world.script.strat.as_map().unwrap()["count"], Value::Int(1));
    // helper_cast: cast then effect at the spot, helper removed
    assert!(r.events.iter().any(|e| matches!(e, SimEvent::CastStarted { aid: 101, .. })));
    assert!(r.events.iter().any(|e| matches!(e, SimEvent::ActionEffect { aid: 101, pos: Some(p), .. } if *p == Vec2::new(100.0, 90.0))));
    assert!(r.events.iter().any(|e| matches!(e, SimEvent::TetherCreated { tether: 7, .. })));
    assert!(r.events.iter().any(|e| matches!(e, SimEvent::Headmarker { icon: 23, .. })));
    assert!(r.events.iter().any(|e| matches!(e, SimEvent::NpcYell { .. })));
    // remove_npc(.., #{ fx: "die", linger: 1.0 }) at 5.0: NpcFx die with linger 60 ticks, then the removal
    let fx = r.events.iter().position(|e| matches!(e, SimEvent::NpcFx { fx, step: 60, .. } if fx == "die")).expect("fx");
    assert!(matches!(r.events[fx + 1], SimEvent::NpcRemoved { .. }));
    // declarative step "spread" at 4.0 + 0.3 s: m1 overridden to FAR rotated by mech.side (default 1 -> 1 degree)
    let m1 = r.world.player(Slot::M1);
    let far = xivsim_sim_core::geom::rel(Vec2::new(0.0, 10.0), 1.0, Vec2::new(100.0, 100.0));
    assert!(m1.nav.target.is_some_and(|t| t.distance(far) < 1e-9) || m1.pos.distance(far) < 0.5,
        "m1 target {:?} pos {:?} far {far:?}", m1.nav.target, m1.pos);
}

#[test]
fn rewind_snapshot_replays_identically() {
    let pack = fixture_pack();
    let defs = Arc::new(pack.run_defs("s1").unwrap());
    let mut host = ScriptHost::load(&pack, "s1").unwrap();
    let mut sim = Sim::start(defs.clone(), mech("opening"), &mut host).unwrap();
    for _ in 0..80 {
        sim.step(&[], &mut host);
    }
    sim.drain_events();
    let snap = sim.snapshot();
    // serialized snapshot: the script state is part of it
    let json = snap.to_json().unwrap();
    assert!(json.contains("pulses"));
    let mut a = Vec::new();
    for _ in 0..200 {
        sim.step(&[], &mut host);
        a.push(sim.drain_events());
    }
    let end_a = sim.world.to_json().unwrap();
    sim.restore(World::from_json(&json).unwrap());
    let mut b = Vec::new();
    for _ in 0..200 {
        sim.step(&[], &mut host);
        b.push(sim.drain_events());
    }
    assert_eq!(a, b);
    assert_eq!(end_a, sim.world.to_json().unwrap());
}

// ---------------------------------------------------------------------------------------------------------------------
// Small in-memory packs for the error paths
// ---------------------------------------------------------------------------------------------------------------------

const COMMON_EN: &str = include_str!("../../../packs/common/locales/en.ftl");

fn common_mem() -> MemorySource {
    MemorySource::new("common")
        .with("pack.toml", "format = 1\n[pack]\nid = \"common\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n")
        .with("locales/en.ftl", COMMON_EN)
}

/// A one-phase pack whose mechanics are `mech` and strat `strat` (entries call `act` at 0.5; `go` is a reserved
/// keyword of Rhai).
fn mini(mech: &str, strat: &str, extra_entries: &str) -> MemorySource {
    MemorySource::new("mx")
        .with("pack.toml", "format = 1\n[pack]\nid = \"mx\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\nbase = \"common\"\n\
            default_strat = \"s\"\nstrats = [\"s\"]\n[[phase]]\nid = \"p1\"\ndir = \"phases/p1\"\nlabel = \"mx-p1\"\n")
        .with("ids.toml", "[status.st]\nid = 9\n[npc.boss]\noid = 1\nname = \"mx-boss\"\nhitbox = 1.0\n")
        .with("phases/p1/timeline.toml", format!("[[start]]\nkey = \"pull\"\nlabel = \"mx-start\"\nt = 0.0\n\
            [[mechanic]]\nkey = \"m\"\nlabel = \"mx-mech\"\nstart = \"pull\"\nend = 2.0\n\
            [[entry]]\nt = 0.5\ncall = \"act\"\n{extra_entries}"))
        .with("phases/p1/params.toml", "R = 5.0\nPROTEAN_R = 40.0\nPROTEAN_ANGLE = 30.0\n")
        .with("phases/p1/boss.rhai", mech)
        .with("strats/s/strat.toml", "[strat]\nkey = \"s\"\nlabel = \"mx-strat\"\nphases = [\"p1\"]\n[p1]\nvalues = [\"who\"]\n")
        .with("strats/s/bots/p1.rhai", strat)
        .with("locales/en.ftl", "mx-p1 = P\nmx-boss = B\nmx-start = S\nmx-mech = M\nmx-strat = St\nmx-hit = Hit\n")
}

fn mount_mini(mech: &str, strat: &str) -> Pack {
    let c = common_mem();
    let f = mini(mech, strat, "");
    mount(Some(&c as &dyn PackSource), &f).unwrap_or_else(|d| panic!("{d:#?}"))
}

fn run_mini(pack: &Pack) -> Run {
    run_cfg(pack, RunConfig::new(RunMode::Mechanic { phase: "p1".into(), mechanic: "m".into() }, "s"))
}

fn run_cfg(pack: &Pack, cfg: RunConfig) -> Run {
    run(pack, cfg)
}

fn script_error(r: &Run) -> xivsim_sim_core::ScriptErrorInfo {
    r.events
        .iter()
        .find_map(|e| match e {
            SimEvent::ScriptError { error } => Some(error.clone()),
            _ => None,
        })
        .expect("a script error")
}

const STRAT_OK: &str = "fn setup() { this.n = 0; }\nfn who() { \"h1\" }\n";

#[test]
fn remove_status_options_silent_and_sid() {
    // P2:766-767 an icon replaced without event (`silent`), P2:1629 status_removed with the SID the site passes (0).
    let mech = r#"
fn setup() { this.n = 0; }
fn act() {
    add_status("t1", "st", 5.0);
    remove_status("t1", "st", #{ silent: true });
    this.n = if has_status("t1", "st") { 1 } else { 0 };
    add_status("t2", "st", 5.0);
    remove_status("t2", "st", #{ sid: 0 });
}
"#;
    let pack = mount_mini(mech, STRAT_OK);
    let r = run_mini(&pack);
    // the removed icon is gone from the sample but still found by name in the same tick, like the Debuff node that
    // queue_free keeps until the end of the Godot frame (member_container.gd:69-74, 124-130; sim-core
    // `Player::queued_statuses`)
    assert_eq!(r.world.script.mech.as_map().unwrap()["n"], Value::Int(1));
    assert!(r.world.statuses(xivsim_sim_core::EntityRef::Player(xivsim_sim_core::Slot::T1)).is_empty());
    let removed: Vec<_> = r
        .events
        .iter()
        .filter_map(|e| match e {
            SimEvent::StatusRemoved { tgt, sid } => Some((*tgt, *sid)),
            _ => None,
        })
        .collect();
    assert_eq!(removed, vec![(xivsim_sim_core::EntityRef::Player(xivsim_sim_core::Slot::T2), 0)]);
    assert!(r.world.statuses(xivsim_sim_core::EntityRef::Player(xivsim_sim_core::Slot::T2)).is_empty());
}

/// 03 §3.8.1: strat `t` has `base = "s"`; its bot file replaces `who` and adds a helper, everything else (`setup`) runs
/// from `s`. The same mechanic gives "h1" with `s` and "t2" with `t`; no S003 for the replaced name, S003 when the
/// replacement has another number of parameters.
#[test]
fn a_strat_with_a_base_replaces_bot_functions_by_name() {
    let mech = "fn setup() { this.v = \"\"; }\nfn act() { this.v = strat_value(\"who\", []); }\n";
    let c = common_mem();
    let build = |t_bots: &str| {
        let f = mini(mech, STRAT_OK, "")
            .with("pack.toml", "format = 1\n[pack]\nid = \"mx\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\nbase = \"common\"\n\
                default_strat = \"s\"\nstrats = [\"s\", \"t\"]\n[[phase]]\nid = \"p1\"\ndir = \"phases/p1\"\nlabel = \"mx-p1\"\n")
            .with("strats/t/strat.toml", "[strat]\nkey = \"t\"\nlabel = \"mx-strat\"\nbase = \"s\"\nphases = [\"p1\"]\nexpects = [\"functions\"]\n")
            .with("strats/t/bots/p1.rhai", t_bots);
        mount(Some(&c as &dyn PackSource), &f).unwrap_or_else(|d| panic!("{d:#?}"))
    };
    let pack = build("fn who() { \"t2\" }\nfn extra() { 1 }\n");
    assert!(ScriptHost::check(&pack).iter().all(|d| !d.is_error()), "{:#?}", ScriptHost::check(&pack));
    let said = |strat: &str| {
        let r = run_cfg(&pack, RunConfig::new(RunMode::Mechanic { phase: "p1".into(), mechanic: "m".into() }, strat));
        r.world.script.mech.as_map().unwrap()["v"].clone()
    };
    assert_eq!(said("s"), Value::Str("h1".into()));
    assert_eq!(said("t"), Value::Str("t2".into()));
    // the inherited function is reported (G006 for `setup`, G007 summary), the replaced one is "overridden"
    let d = ScriptHost::check(&pack);
    let g7 = d.iter().find(|x| x.code == "G007" && x.message.contains("bots")).expect("G007");
    assert!(g7.message.contains("overridden [who]") && g7.message.contains("new [extra]") && g7.message.contains("1 inherited"), "{}", g7.message);
    assert!(d.iter().any(|x| x.code == "G006" && x.message.contains("functions setup")));
    // another number of parameters is an error
    let bad = build("fn who(a) { a }\n");
    assert!(ScriptHost::check(&bad).iter().any(|x| x.code == "S003" && x.message.contains("parameter")), "{:#?}", ScriptHost::check(&bad));
}

#[test]
fn p3_primitives_untether_silent_npc_step_dist_f32_index_of() {
    // P3:868-872 robots_leave: tether_controller.remove_tether without tether_removed; P3:1004-1009 the sphere chase in
    // float32; `index_of` with a string searches the value even when a script function has that name (it used to call
    // that function as a predicate: P3 start "inception_debuffs").
    let mech = r#"
fn setup() { this.n = 0; this.d = 0.0; this.i = -2; }
fn act() {
    spawn_npc("boss", v(100.0, 100.0), 0.0);
    tether("boss", "t1", 12);
    untether("boss", #{ silent: true });
    npc_step("boss", v(110.0, 100.0), 1.5);
    this.d = dist_f32(pos("boss"), v(110.0, 100.0));
    this.i = ["a", "act", "b"].index_of("act");
}
"#;
    let pack = mount_mini(mech, STRAT_OK);
    let r = run_mini(&pack);
    assert!(!r.events.iter().any(|e| matches!(e, SimEvent::TetherRemoved { .. })));
    assert!(r.events.iter().any(|e| matches!(e, SimEvent::TetherCreated { .. })));
    let m = r.world.script.mech.as_map().unwrap();
    assert_eq!(m["i"], Value::Int(1));
    let d = m["d"].as_f64().unwrap();
    assert!((d - 8.5).abs() < 1e-5, "{d}");
    let boss = r.world.npc(r.world.npc_id("boss").unwrap()).unwrap();
    assert!((boss.pos.x - 101.5).abs() < 1e-5 && boss.pos.z == 100.0, "{:?}", boss.pos);
}

#[test]
fn p4_primitives_tether_removed_event_offset_f32_exact_float_compare() {
    // P4:1585 tether_removed(pc(role), null): the event alone, with a null target; P4:814 / P4:821 destinations in
    // float32; GDScript compares doubles exactly where Rhai's built-in float operators use a relative epsilon.
    let mech = r#"
fn setup() { this.a = false; this.b = false; this.c = false; this.e = false; this.o = v(0.0, 0.0); }
fn act() {
    spawn_npc("boss", v(100.0, 100.0), 0.0);
    tether("t1", "boss", 98);
    emit_tether_removed("t1", ());
    emit_tether_removed("t1", "boss");
    this.o = offset_f32(v(100.0, 100.0), v(100.0, 100.0), v(103.0, 104.0), 10.0);
    let x = 0.1 + 0.2;
    this.a = x > 0.3;
    this.b = x == 0.3;
    this.c = 1 < 1.0000000000000002;
    this.e = 2.0 >= 2;
}
"#;
    let pack = mount_mini(mech, STRAT_OK);
    let r = run_mini(&pack);
    let removed: Vec<_> = r
        .events
        .iter()
        .filter_map(|e| match e {
            SimEvent::TetherRemoved { src, tgt } => Some((*src, tgt.is_some())),
            _ => None,
        })
        .collect();
    let t1 = xivsim_sim_core::EntityRef::Player(xivsim_sim_core::Slot::T1);
    assert_eq!(removed, vec![(t1, false), (t1, true)]);
    // the event leaves the tether in place (tether_controller.remove_tether is a separate call)
    assert_eq!(r.world.tethers.len(), 1);
    let m = r.world.script.mech.as_map().unwrap();
    assert_eq!(m["a"], Value::Bool(true), "0.1 + 0.2 > 0.3 exactly");
    assert_eq!(m["b"], Value::Bool(false));
    assert_eq!(m["c"], Value::Bool(true));
    assert_eq!(m["e"], Value::Bool(true));
    let o = m["o"].as_vec2().unwrap();
    assert!((o.x - 106.0).abs() < 1e-5 && (o.z - 108.0).abs() < 1e-5, "{o:?}");
}

#[test]
fn roles_where_closure_calls_natives_exact_expression() {
    // 02 §12: the exact expression of §10.6 must work (the closure calls in_cone while roles_where runs)
    let mech = r#"
fn setup() { this.hit = []; spawn_npc("boss", v(100.0, 100.0), 0.0); }
fn act() {
    let boss = pos("boss");
    let b = 0.0;
    this.hit = roles_where(|q| in_cone(q, boss, b, p::R * 8.0, 30.0));
    let lists = [];
    lists.push(roles_where(|q| in_cone(q, boss, b, p::PROTEAN_R, p::PROTEAN_ANGLE)));
    this.lists = lists;
    let far = roles_where(|q| dist(q, boss) > 0.0 && !in_circle(q, boss, 0.1) && exists("boss"));
    this.n = far.len();
}
"#;
    let pack = mount_mini(&mech.replace("this.hit = [];", "this.hit = []; this.n = 0; this.lists = [];"), STRAT_OK);
    let r = run_mini(&pack);
    let m = r.world.script.mech.as_map().unwrap();
    assert_eq!(m["lists"], Value::Array(vec![Value::Array(vec![Value::Str("t1".into())])]));
    // spawn positions (party_controller.gd:13-16): t1 (100, 97.83) and r1/r2 at z < 100 face north of the boss
    let hit = m["hit"].clone();
    assert_eq!(hit, Value::Array(vec![Value::Str("t1".into())]), "{hit:?}");
    assert_eq!(m["n"], Value::Int(8));
}

#[test]
fn strat_value_is_read_only_and_strat_cannot_fight() {
    let mech = "fn setup() { this.v = \"\"; }\nfn act() { this.v = strat_value(\"who\", []); }\n";
    let pack = mount_mini(mech, STRAT_OK);
    let r = run_mini(&pack);
    assert_eq!(r.world.script.mech.as_map().unwrap()["v"], Value::Str("h1".into()));

    let strat_bad = "fn setup() { this.n = 0; }\nfn who() { move(\"h1\", v(1.0, 1.0)); \"h1\" }\n";
    let r = run_mini(&mount_mini(mech, strat_bad));
    let e = script_error(&r);
    assert!(e.message.contains("not allowed in strat_value"), "{e:?}");

    let strat_fight = "fn setup() { this.n = 0; }\nfn who() { \"h1\" }\nfn act() { fail(t(\"mx-hit\")); }\n";
    let r = run_mini(&mount_mini("fn setup() {}\n", strat_fight));
    let e = script_error(&r);
    assert!(e.message.contains("not allowed in a strat script"), "{e:?}");
    assert_eq!(e.file, "mx:strats/s/bots/p1.rhai");
    assert_eq!(e.line, 3);
}

#[test]
fn errors_carry_file_line_and_function() {
    let mech = "fn setup() {}\n\nfn act() {\n    this.helper(1);\n}\n\nfn helper(x) {\n    let y = x;\n    pos(\"nobody\");\n}\n";
    let r = run_mini(&mount_mini(mech, STRAT_OK));
    let e = script_error(&r);
    assert_eq!(e.file, "mx:phases/p1/boss.rhai");
    assert_eq!(e.function.as_deref(), Some("helper"));
    assert_eq!(e.line, 9, "{e:?}");
    assert!(e.message.contains("unknown entity"), "{e:?}");
    assert_eq!(r.world.run_state, RunState::ScriptError);
}

/// Two-way compatibility: a function the sim does not have ends the run for a pack that says nothing, but only skips the
/// mechanic that calls it for a pack declaring it is made for a newer sim (`engine_best` above the sim).
#[test]
fn unknown_function_skips_the_mechanic_of_a_pack_made_for_a_newer_sim() {
    let mech = "fn setup() {}\nfn act() { function_of_the_future(1, 2); }\n";
    let manifest = |best: &str| {
        format!("format = 1\n[pack]\nid = \"mx\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\n{best}base = \"common\"\n\
            default_strat = \"s\"\nstrats = [\"s\"]\n[[phase]]\nid = \"p1\"\ndir = \"phases/p1\"\nlabel = \"mx-p1\"\n")
    };
    let mount_with = |best: &str| {
        let mut f = mini(mech, STRAT_OK, "");
        f.insert("pack.toml", manifest(best));
        mount(Some(&common_mem() as &dyn PackSource), &f).unwrap_or_else(|d| panic!("{d:#?}"))
    };
    let r = run_mini(&mount_with(""));
    assert_eq!(r.world.run_state, RunState::ScriptError, "no declaration: the error stays an error");
    assert!(script_error(&r).message.contains("function_of_the_future"));
    let r = run_mini(&mount_with("engine_best = \"9.0.0\"\n"));
    assert!(!r.events.iter().any(|e| matches!(e, SimEvent::ScriptError { .. })), "skipped, the run goes on");
    assert_ne!(r.world.run_state, RunState::ScriptError);
}

#[test]
fn text_parameters_refuse_strings_and_floats() {
    let r = run_mini(&mount_mini("fn setup() {}\nfn act() { fail(\"hard coded\"); }\n", STRAT_OK));
    assert!(script_error(&r).message.contains("text parameter needs t(\"key\")"));
    let r = run_mini(&mount_mini("fn setup() {}\nfn act() { fail(t(\"mx-hit\", #{ x: 1.5 })); }\n", STRAT_OK));
    assert!(script_error(&r).message.contains("num("));
}

#[test]
fn operation_budget_stops_the_run() {
    let r = run_mini(&mount_mini("fn setup() {}\nfn act() { let i = 0; loop { i += 1; } }\n", STRAT_OK));
    let e = script_error(&r);
    assert_eq!(e.message, "operation budget exceeded", "{e:?}");
    assert_eq!(r.world.run_state, RunState::ScriptError);
}

#[test]
fn closures_cannot_be_stored_and_state_must_serialize() {
    let r = run_mini(&mount_mini("fn setup() {}\nfn act() { after(1.0, |x| x); }\n", STRAT_OK));
    assert!(script_error(&r).message.contains("takes a function name"));
    // an error in setup() stops Sim::start
    let pack = mount_mini("fn setup() { this.t = t(\"mx-hit\"); }\nfn act() {}\n", STRAT_OK);
    let defs = Arc::new(pack.run_defs("s").unwrap());
    let mut host = ScriptHost::load(&pack, "s").unwrap();
    let cfg = RunConfig::new(RunMode::Mechanic { phase: "p1".into(), mechanic: "m".into() }, "s");
    match Sim::start(defs, cfg, &mut host) {
        Err(xivsim_sim_core::SimError::Script(e)) => {
            assert!(e.message.contains("cannot be kept in the script state"), "{e:?}");
            assert_eq!(e.function.as_deref(), Some("setup"));
        }
        other => panic!("expected a script error, got {:?}", other.map(|_| ())),
    }
    let r = run_mini(&mount_mini("fn setup() {}\nfn act() { let z = this.missing; }\n", STRAT_OK));
    let _ = script_error(&r);
}

#[test]
fn every_api_group_is_callable() {
    // reads, geometry, choices, text, bots, npcs, combat in one mechanic; the run must end without script error
    let mech = r#"
fn setup() {
    this.out = #{};
    spawn_npc("boss", v(100.0, 100.0), 0.0);
    spawn_npc("b2", "boss", v(100.0, 110.0), 90, #{ oid: 77, name_id: 5, body_of: "t2" });
}
fn act() {
    let o = #{};
    o.now = now(); o.pt = pull_time(); o.dt = dt(); o.dbg = debug_enabled("x");
    o.c = center(); o.rel = rel(v(0.0, -1.0), 90.0); o.rel3 = rel(v(0.0, -1.0), 90.0, v(0.0, 0.0));
    o.bo = bearing_of(v(1.0, 0.0)); o.bd = bearing_dir(90.0); o.roles = roles();
    o.pos = pos("t1"); o.face = face("boss"); o.h = height("t1"); o.vel = velocity("t1"); o.ms = move_speed("t1");
    o.at = at_target("t1"); o.wt = walk_target("t1"); o.hb = hitbox("boss"); o.ex = exists("nope");
    o.d = dist(v(0.0, 0.0), v(3.0, 4.0)); o.rbd = roles_by_distance(v(100.0, 100.0), ["t1", "r2"]);
    o.f1 = faces("t1", v(100.0, 100.0)); o.f2 = faces("t1", v(100.0, 100.0), 10.0);
    o.ic = in_circle(v(0.0, 0.0), v(0.0, 0.0), 1.0); o.ir = in_rect(v(0.0, 1.0), v(0.0, 0.0), 180.0, 2.0, 1.0);
    o.idn = in_donut(v(0.0, 3.0), v(0.0, 0.0), 2.0, 4.0); o.ac = arena_contains(v(100.0, 100.0));
    o.alive = alive("t1"); o.fc = fail_count(); o.hu = is_human("t1"); o.hs = has_status("t1", "st");
    o.sv = status_variant("t1", "st"); o.bdst = bot_destination("t1");
    o.roll = roll("r", 3); o.sh = roll_shuffle("s", [1, 2, 3]); o.two = two_random_roles("a", "b");
    o.cv = choice_value("a"); o.focus = focus_role(); o.strat = strat_id(); o.po = party_order();
    let v2 = v(1.0, 2.0); v2.x = 3; o.v2 = v2 + v(1.0, 1.0) * 2 - v(0.5, 0.5) / 2.0;
    o.len = v(3.0, 4.0).length(); o.nrm = v(3.0, 4.0).normalized(); o.rot = v(0.0, -1.0).rotated(90);
    o.tab = table("T"); o.sp = spot("T", "t1"); o.pt2 = point("P"); o.pts = points("L"); o.par = strat_param("X");
    o.fr = frame("T", 90.0); o.ms2 = mech_state().out.len();
    npc_goto("boss", v(101.0, 100.0)); npc_move("b2", v(100.0, 111.0), 1.0); teleport("boss", v(100.0, 100.0));
    set_bearing("boss", 45); face_point("boss", v(0.0, 0.0)); follow("boss", "t1", 3.0); stop_follow("boss");
    lock_facing("boss", true); set_label("boss", t("mx-hit")); set_label("boss", t("mx-hit"), #{ tag: "clone_text" });
    clear_label("boss"); set_visible("boss", false); set_targetable("boss", false); npc_tint("boss", "aoe");
    npc_tint("boss", "aoe", 0.5); npc_rim("boss", "aoe"); set_name_id("boss", 12); npc_fx("boss", "x", 1);
    rename_npc("b2", "b3"); remove_npc("b3");
    cast("boss", 1, 2.0); cast("boss", 1, 2.0, #{ bar: false, target: "t1" }); effect("boss", 1);
    effect("boss", 1, ["t1"]); effect("boss", 1, ["t1"], v(1.0, 1.0)); helper_cast(v(1.0, 1.0), 2, 0.2);
    yell("boss", t("mx-hit")); yell("boss", t("mx-hit"), 1.0);
    status_param("t1", "st", 3); add_status("t1", "st", 5.0); add_status("t1", "st", 5.0, #{ stacks: 2 });
    remove_status("t1", "st"); tether("boss", "t1", 1); untether("boss"); tether("boss", "t1", 1);
    untether("boss", "t1"); untether_all(); headmarker("t1", 5); clear_headmarker("t1", 5); marker("t1", "m");
    clear_marker("t1", "m"); vfx("t1", "vfx/x.avfx"); director_update(1);
    knockback("h1", 2.0, v(100.0, 100.0)); knockback("h2", 2.0, v(100.0, 100.0), 0.3); o.ar = action_ready("t1", "sprint");
    freeze("m1", true); freeze("m1", false); slide_to("m2", v(100.0, 105.0), 0.5);
    slide_to("r1", v(100.0, 105.0), 0.5, "done", [1]); set_facing("t2", 90.0); face_toward("t2", v(0.0, 0.0));
    set_speed_factor("r2", "slow", 0.5); clear_speed_factor("r2", "slow");
    hit(["t1"], t("mx-hit")); o.hv = has_vuln("t1", "x");
    check_overlaps([["h1"], ["h1"]], t("mx-hit"), 2); count_death("h2", t("mx-hit"));
    o.tg = targets(#{ furthest: 1 }, v(100.0, 100.0)); o.tg2 = targets(#{ roles: ["t1"] }, v(0.0, 0.0));
    o.tg3 = targets(#{ all: true }, v(0.0, 0.0)); o.tg4 = targets(#{ choice: "tc", pool: ["t1", "t2"] }, v(0.0, 0.0));
    show_circle(v(0.0, 0.0), 1.0); show_circle(v(0.0, 0.0), 1.0, 2.0); show_circle(v(0.0, 0.0), 1.0, "bait");
    show_donut(v(0.0, 0.0), 0.0, 2.0); show_donut(v(0.0, 0.0), 2.0, 3.0, 0.5);
    show_donut(v(0.0, 0.0), 2, 4, 2.0, "aoe"); show_donut(v(0.0, 0.0), 6.0, 12.0, 0.4, "aoe", #{ standin_of: "wave" });
    show_cone(v(0.0, 0.0), 0.0, 1.0, 30.0, 1.0, "aoe", #{ standin_of: "x" }); show_rect(v(0.0, 0.0), 0.0, 4.0, 2.0);
    bait_circle(1.0, "pick", ["t1"], 2.0, "bait"); bait_cone(1.0, "org", [], "pick", ["t2"], 5.0, 45.0);
    move("t1", v(100.0, 95.0)); move_all(#{ t2: v(100.0, 96.0) }); teleport_all(#{ h1: v(100.0, 99.0) });
    move_via("h2", [v(99.0, 99.0), v(98.0, 98.0)]); o.akb = anti_kb_action("m1"); add_avoid_zone("z", v(0.0, 0.0), 1.0);
    add_avoid_zone("z2", v(0.0, 0.0), 1.0, true); remove_avoid_zone("z"); set_detour_extra("t1", 0.5);
    hold_moves("t1", true); hold_moves("t1", false);
    move_step("T", 0.0); stop_all_bots();
    o.txt = t("mx-hit", #{ a: 1, b: "raw", c: role_ref("t1"), d: game_ref("Action", 1), e: num(1.0, 2), f: t("mx-hit") });
    o.txt = (); o.cancel = cancel(after(1.0, "done", [2]));
    this.out = o;
}
fn pick(r) { r }
fn org() { v(100.0, 100.0) }
fn done(x) {}
"#;
    let strat = "fn setup() { this.n = 0; }\nfn who() { \"h1\" }\n";
    let c = common_mem();
    let mut f = mini(mech, strat, "");
    f.insert("choices.toml", "[[choice]]\nkey = \"a\"\nlabel = \"mx-hit\"\noptions = \"roles\"\n[[choice]]\nkey = \"b\"\nlabel = \"mx-hit\"\noptions = \"roles\"\n\
        [[choice]]\nkey = \"tc_1\"\nlabel = \"mx-hit\"\noptions = [\"mx-hit\", \"mx-hit\"]\n");
    f.insert("strats/s/strat.toml", "[strat]\nkey = \"s\"\nlabel = \"mx-strat\"\nphases = [\"p1\"]\n[p1]\nvalues = [\"who\"]\n\
        [p1.points]\nP = [1.0, 2.0]\n[p1.lists]\nL = [[1.0, 1.0]]\n[p1.params]\nX = [1, 2]\n\
        [p1.tables.T]\nt1 = [0.0, 1.0]\nt2 = [0.0, 1.0]\nh1 = [0.0, 1.0]\nh2 = [0.0, 1.0]\nm1 = [0.0, 1.0]\nm2 = [0.0, 1.0]\nr1 = [0.0, 1.0]\nr2 = [0.0, 1.0]\n");
    let pack = mount(Some(&c as &dyn PackSource), &f).unwrap_or_else(|d| panic!("{d:#?}"));
    let mut cfg = RunConfig::new(RunMode::Mechanic { phase: "p1".into(), mechanic: "m".into() }, "s");
    cfg.choices.insert("a".into(), ChoiceSetting::Fixed(2));
    let r = run(&pack, cfg);
    let errors: Vec<_> = r.events.iter().filter(|e| matches!(e, SimEvent::ScriptError { .. })).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let o = r.world.script.mech.as_map().unwrap()["out"].as_map().unwrap().clone();
    assert_eq!(o["d"], Value::Float(5.0));
    assert_eq!(o["cv"], Value::Int(2));
    // the entry at 0.5 s of a phase started at t = 0 fires at tick 30 + 1 (sim-core Clock::entry_lag, measured on the
    // Godot oracle: an AnimationPlayer played from 0 without a seek runs one frame late)
    // now() is Godot's accumulated phase_time (EVT:47-49, sim-core Clock::phase_time): 31 additions of 1/60
    let mut elapsed = 0.0f64;
    for _ in 0..31 {
        elapsed += 1.0 / 60.0;
    }
    assert_eq!(o["now"], Value::Float(elapsed));
    assert_eq!(o["pt"], Value::Float(elapsed)); // pull_offset 0 + now()
    assert_eq!(o["v2"], Value::Vec2(Vec2::new(4.75, 3.75)));
    assert_eq!(o["strat"], Value::Str("s".into()));
    assert_eq!(o["tg2"], Value::Array(vec![Value::Str("t1".into())]));
    assert_eq!(o["ms2"], Value::Int(0));
    let rot = o["rot"].as_vec2().unwrap();
    assert!((rot.x - 1.0).abs() < 1e-12 && rot.z.abs() < 1e-12, "{rot:?}");
    assert_eq!(o["par"], Value::Array(vec![Value::Int(1), Value::Int(2)]));
    // events of the combat group reached the bus
    assert!(r.events.iter().any(|e| matches!(e, SimEvent::NpcSpawned { oid: 77, name_id: 5, .. })));
    assert!(r.events.iter().any(|e| matches!(e, SimEvent::StatusParam { sid: 9, param: 3, .. })));
    assert!(r.events.iter().any(|e| matches!(e, SimEvent::SilentFail { .. })));
    assert!(r.events.iter().any(|e| matches!(e, SimEvent::NpcRekeyed { .. })));
    let _ = EntityRef::Player(Slot::T1);
}

#[test]
fn rewind_across_a_phase_boundary_in_full_pull() {
    // 02 §12: no run state in the host; the set is chosen from world.clock.phase on every call
    let c = common_mem();
    let f = MemorySource::new("mx")
        .with("pack.toml", "format = 1\n[pack]\nid = \"mx\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\nbase = \"common\"\n\
            default_strat = \"s\"\nstrats = [\"s\"]\n[[phase]]\nid = \"p1\"\ndir = \"phases/p1\"\nlabel = \"mx-p1\"\n\
            [[phase]]\nid = \"p2\"\ndir = \"phases/p2\"\nlabel = \"mx-p1\"\npull_offset = 1.0\n")
        .with("ids.toml", "[npc.boss]\noid = 1\nname = \"mx-boss\"\nhitbox = 1.0\n")
        .with("phases/p1/timeline.toml", "[[start]]\nkey = \"pull\"\nlabel = \"mx-p1\"\nt = 0.0\n[[entry]]\nt = 0.5\ncall = \"act\"\n")
        .with("phases/p1/boss.rhai", "fn setup() { this.a = 1; spawn_npc(\"boss\", v(100.0, 100.0), 0.0); }\nfn act() { this.a += 1; cast(\"boss\", 1, 0.2); }\n")
        .with("phases/p2/timeline.toml", "[[start]]\nkey = \"pull\"\nlabel = \"mx-p1\"\nt = 0.0\n[[entry]]\nt = 0.25\ncall = \"act\"\n[[entry]]\nt = 0.75\ncall = \"act\"\n")
        .with("phases/p2/boss.rhai", "fn setup() { this.b = 10; spawn_npc(\"b2\", \"boss\", v(90.0, 100.0), 0.0); }\nfn act() { this.b += 1; effect(\"b2\", this.b); }\n")
        .with("strats/s/strat.toml", "[strat]\nkey = \"s\"\nlabel = \"mx-p1\"\nphases = [\"p1\", \"p2\"]\n")
        .with("strats/s/bots/p1.rhai", "fn setup() { this.n = 0; }\nfn act() { this.n += 1; move(\"t1\", v(100.0, 90.0)); }\n")
        .with("strats/s/bots/p2.rhai", "fn setup() { this.m = 5; }\n")
        .with("locales/en.ftl", "mx-p1 = P\nmx-boss = B\n");
    let pack = mount(Some(&c as &dyn PackSource), &f).unwrap_or_else(|d| panic!("{d:#?}"));
    let defs = Arc::new(pack.run_defs("s").unwrap());
    let mut host = ScriptHost::load(&pack, "s").unwrap();
    let mut sim = Sim::start(defs, RunConfig::new(RunMode::FullPull, "s"), &mut host).unwrap();
    sim.drain_events();
    for _ in 0..40 {
        sim.step(&[], &mut host);
    }
    assert_eq!(sim.world.clock.phase, 0);
    sim.drain_events();
    let snap = sim.snapshot();
    let run_to_end = |sim: &mut Sim, host: &mut ScriptHost| {
        let mut ev = Vec::new();
        for _ in 0..1000 {
            let r = sim.step(&[], host);
            ev.extend(sim.drain_events().into_iter().map(|e| e.ev));
            if r.ended {
                break;
            }
        }
        ev
    };
    let a = run_to_end(&mut sim, &mut host);
    assert_eq!(sim.world.clock.phase, 1, "the run reached phase 2");
    assert_eq!(sim.world.script.mech.as_map().unwrap()["b"], Value::Int(12));
    assert_eq!(sim.world.script.strat.as_map().unwrap()["m"], Value::Int(5));
    assert!(a.iter().any(|e| matches!(e, SimEvent::ActionEffect { aid: 12, .. })));
    let end_a = sim.world.to_json().unwrap();
    // rewind from phase 2 back to the phase 1 snapshot, replay: same events, same final world
    sim.restore(snap);
    let b = run_to_end(&mut sim, &mut host);
    assert_eq!(a, b);
    assert_eq!(end_a, sim.world.to_json().unwrap());
}

#[test]
fn debug_log_and_operation_profile() {
    let mech = "fn setup() {}\nfn act() {\n    let s = 0;\n    for i in 0..100 { s += i; }\n    if debug_enabled(\"x\") { debug(`sum ${s}`); }\n}\n";
    let pack = mount_mini(mech, STRAT_OK);
    let defs = Arc::new(pack.run_defs("s").unwrap());
    let mut host = ScriptHost::load(&pack, "s").unwrap();
    let mut cfg = RunConfig::new(RunMode::Mechanic { phase: "p1".into(), mechanic: "m".into() }, "s");
    cfg.debug_tags.insert("x".into());
    let mut sim = Sim::start(defs, cfg, &mut host).unwrap();
    let mut max_ops = 0;
    for _ in 0..60 {
        sim.step(&[], &mut host);
        max_ops = max_ops.max(host.max_ops_last_tick());
    }
    let log = host.take_log();
    // Rhai's debug() writes the debug form of its argument (a string is quoted)
    assert_eq!(log, vec!["DEBUG mx:phases/p1/boss.rhai:5 \"sum 4950\"".to_string()], "{log:?}");
    assert!(max_ops > 100, "{max_ops}");
}

#[test]
fn defines_answers_for_every_phase_and_steps() {
    let pack = fixture_pack();
    let host = ScriptHost::load(&pack, "s1").unwrap();
    assert!(host.defines(ScriptTarget::Mechanics, "wave"));
    assert!(host.defines(ScriptTarget::Strat, "strat_only"));
    assert!(host.defines(ScriptTarget::Strat, xivsim_sim_script::STEP_FN));
    assert!(!host.defines(ScriptTarget::Mechanics, "strat_only"));
    let _: &RunDefs = &pack.run_defs("s1").unwrap();
}

// ---------------------------------------------------------------------------------------------------------------------
// Static checks
// ---------------------------------------------------------------------------------------------------------------------

fn codes(pack: &Pack) -> Vec<(String, String, u32)> {
    ScriptHost::check(pack).into_iter().map(|d| (d.code.to_string(), d.message, d.line)).collect()
}

fn has_code(c: &[(String, String, u32)], code: &str) -> bool {
    c.iter().any(|(k, _, _)| k == code)
}

#[test]
fn static_checks_find_each_rule() {
    let mech = r#"let x = 1;
fn setup() { this.a = 1; this.init(); }
fn init() { this.b = 2; }
fn act() {
    let n = this.a + this.b + this.c;
    let l = [1, 2].filter(|r| r < this.a);
    after(1.0, |x| x);
    after(1.0, "nope");
    after(1.0, "two", [1]);
    let m = #{ a: 1 };
    let k = m.keys();
    let k2 = m.keys(); // sorted-ok
    debug("a debug text is fine");
    let s = "Displayed sentence";
    fail(t("mx-unknown-key"));
}
fn two(a, b) {}
fn skip_to(start) { if start == 3 {} }
fn on_tick(x) {}
"#;
    let strat = "fn setup() { this.n = 0; }\nfn who() { \"h1\" }\nfn act() { kill(\"t1\", t(\"mx-hit\")); }\n";
    let c = common_mem();
    let f = mini(mech, strat, "[[entry]]\nt = 1.0\ncall = \"missing_fn\"\n[[entry]]\nt = 1.0\ncall = \"two\"\n");
    let pack = mount(Some(&c as &dyn PackSource), &f).unwrap_or_else(|d| panic!("{d:#?}"));
    let c = codes(&pack);
    for code in ["S002", "S004", "S005", "S006", "S007", "S008", "S009", "S010", "S011", "T010", "T011", "T030", "L001"] {
        assert!(has_code(&c, code), "{code} not found in {c:#?}");
    }
    // S010 names `c` only (a, b assigned by setup and by the method it calls)
    let s010: Vec<_> = c.iter().filter(|x| x.0 == "S010").collect();
    assert_eq!(s010.len(), 1, "{s010:?}");
    assert!(s010[0].1.contains("this.c"));
    // S011: one warning (the second line is marked sorted-ok)
    assert_eq!(c.iter().filter(|x| x.0 == "S011").count(), 1);
    // S006 only for the displayed sentence (not for debug)
    let s006: Vec<_> = c.iter().filter(|x| x.0 == "S006").collect();
    assert_eq!(s006.len(), 1, "{s006:?}");
    assert_eq!(s006[0].2, 14);
}

#[test]
fn compile_errors_are_s001_with_position() {
    let c = common_mem();
    let f = mini("fn setup() {\n  let x = ;\n}\n", STRAT_OK, "");
    let pack = mount(Some(&c as &dyn PackSource), &f).unwrap();
    let d = ScriptHost::check(&pack);
    let s001 = d.iter().find(|x| x.code == "S001").expect("S001");
    assert_eq!(s001.file, "mx:phases/p1/boss.rhai");
    assert_eq!(s001.line, 2);
    let e = ScriptHost::load(&pack, "s").unwrap_err();
    assert_eq!(e[0].line, 2);
}

/// `map_order`: the index is computed in the script from a choice (each value of it), the three packets of the DSR eye come
/// due 8.25 / 17.73 / 18.64 s after the entry; the view carries them; a restored snapshot forgets what came after it.
#[test]
fn map_order_takes_its_index_from_a_choice_and_survives_a_rewind() {
    let mech = "fn setup() { this.i = choice(\"a\"); }\nfn act() {\n  map_order(this.i, 1, 2, 8.25);\n  map_order(this.i, 1, 16, 17.73);\n  map_order(this.i, 32, 64, 18.64);\n}\n";
    let mount_it = |mech: &str| {
        let mut f = mini(mech, STRAT_OK, "");
        f.insert("choices.toml", "[[choice]]\nkey = \"a\"\nlabel = \"mx-hit\"\noptions = \"roles\"\n");
        mount(Some(&common_mem() as &dyn PackSource), &f).unwrap_or_else(|d| panic!("{d:#?}"))
    };
    let pack = mount_it(mech);
    assert!(ScriptHost::check(&pack).iter().all(|d| !d.is_error()));
    for k in 0..8u32 {
        let mut cfg = RunConfig::new(RunMode::Mechanic { phase: "p1".into(), mechanic: "m".into() }, "s");
        cfg.choices.insert("a".into(), ChoiceSetting::Fixed(k));
        let r = run(&pack, cfg);
        assert!(!r.events.iter().any(|e| matches!(e, SimEvent::ScriptError { .. })), "{:?}", r.events);
        // the entry at 0.5 s is tick 30
        let got: Vec<_> = r.world.map_orders.iter().map(|o| (o.index, o.state, o.flag, o.tick)).collect();
        assert_eq!(got, vec![(k as u8, 1, 2, 30 + 495), (k as u8, 1, 16, 30 + 1064), (k as u8, 32, 64, 30 + 1118)], "choice {k}");
        assert_eq!(xivsim_sim_core::view::WorldView::of(&r.world).map_orders.len(), 3);
    }
    // rewind: the snapshot taken before the call holds no order; running on records them again, identically
    let defs = Arc::new(pack.run_defs("s").unwrap());
    let mut host = ScriptHost::load(&pack, "s").unwrap();
    let mut cfg = RunConfig::new(RunMode::Mechanic { phase: "p1".into(), mechanic: "m".into() }, "s");
    cfg.choices.insert("a".into(), ChoiceSetting::Fixed(5));
    let mut sim = Sim::start(defs, cfg, &mut host).unwrap();
    for _ in 0..10 {
        sim.step(&[], &mut host);
    }
    let snap = sim.world.to_json().unwrap();
    for _ in 0..60 {
        sim.step(&[], &mut host);
    }
    let first = sim.world.map_orders.clone();
    assert_eq!(first.len(), 3);
    sim.restore(World::from_json(&snap).unwrap());
    assert!(sim.world.map_orders.is_empty());
    for _ in 0..60 {
        sim.step(&[], &mut host);
    }
    assert_eq!(sim.world.map_orders, first);
    // out of range values are a script error; an old sim (no such function) only skips the call of a newer pack
    let bad = mount_it("fn setup() {}\nfn act() { map_order(300, 1, 2, 0.0); }\n");
    let r = run_mini(&bad);
    assert!(script_error(&r).message.contains("out of range"));
}

/// `model_state`: the state of a NPC comes due `after_s` seconds after the entry, the view carries it (only what is still needed), a
/// restored snapshot forgets what came after it, an unknown key and an out of range state are script errors.
#[test]
fn model_state_is_recorded_per_npc_and_survives_a_rewind() {
    let mech = "fn setup() { spawn_npc(\"boss\", v(0.0, 0.0), 0.0); }\nfn act() {\n  model_state(\"boss\", 5, 0.25);\n  model_state(\"boss\", 0, 30.0);\n}\n";
    let mount_it = |mech: &str| mount(Some(&common_mem() as &dyn PackSource), &mini(mech, STRAT_OK, "")).unwrap_or_else(|d| panic!("{d:#?}"));
    let pack = mount_it(mech);
    assert!(ScriptHost::check(&pack).iter().all(|d| !d.is_error()));
    let defs = Arc::new(pack.run_defs("s").unwrap());
    let mut host = ScriptHost::load(&pack, "s").unwrap();
    let cfg = RunConfig::new(RunMode::Mechanic { phase: "p1".into(), mechanic: "m".into() }, "s");
    let mut sim = Sim::start(defs, cfg, &mut host).unwrap();
    for _ in 0..10 {
        sim.step(&[], &mut host);
    }
    let snap = sim.world.to_json().unwrap();
    assert!(sim.world.model_states.is_empty());
    for _ in 0..60 {
        sim.step(&[], &mut host);
    }
    let first = sim.world.model_states.clone();
    // the entry at 0.5 s is tick 30
    assert_eq!(first.iter().map(|r| (r.state, r.tick)).collect::<Vec<_>>(), vec![(5, 30 + 15), (0, 30 + 1800)]);
    let npc = first[0].npc;
    assert_eq!(sim.world.npc_id("boss"), Some(npc), "the record names the spawned NPC");
    assert_eq!(xivsim_sim_core::ModelStateRec::state_of(&first, npc, first[0].phase, 60), 5);
    assert_eq!(xivsim_sim_core::view::WorldView::of(&sim.world).model_states.len(), 2, "the pose in force and the return still to come");
    sim.restore(World::from_json(&snap).unwrap());
    assert!(sim.world.model_states.is_empty());
    for _ in 0..60 {
        sim.step(&[], &mut host);
    }
    assert_eq!(sim.world.model_states, first);
    let bad = mount_it("fn setup() {}\nfn act() { model_state(\"nobody\", 5, 0.0); }\n");
    assert!(run_mini(&bad).events.iter().any(|e| matches!(e, SimEvent::ScriptError { .. })));
    let bad = mount_it("fn setup() { spawn_npc(\"boss\", v(0.0, 0.0), 0.0); }\nfn act() { model_state(\"boss\", 70000, 0.0); }\n");
    assert!(script_error(&run_mini(&bad)).message.contains("out of range"));
}

#[test]
fn hot_reload_keeps_old_version_on_error() {
    let c = common_mem();
    let good = mount(Some(&c as &dyn PackSource), &mini("fn setup() {}\nfn act() {}\n", STRAT_OK, "")).unwrap();
    let bad = mount(Some(&c as &dyn PackSource), &mini("fn setup( {}\n", STRAT_OK, "")).unwrap();
    let mut host = ScriptHost::load(&good, "s").unwrap();
    assert!(host.reload(&bad, "s").is_err());
    assert!(host.defines(ScriptTarget::Mechanics, "act"), "old version still active");
    let newer = mount(Some(&c as &dyn PackSource), &mini("fn setup() {}\nfn act2() {}\nfn act() {}\n", STRAT_OK, "")).unwrap();
    host.reload(&newer, "s").unwrap();
    assert!(host.defines(ScriptTarget::Mechanics, "act2"));
    assert_eq!(host.logic_hash(), newer.logic_hash);
}
