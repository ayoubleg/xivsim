//! Whole-run tests of sim-core with a native (Rust) script set: tick order, start/end sequences, journal format,
//! snapshot round-trip and determinism.

use std::collections::BTreeMap;
use std::sync::Arc;

use xivsim_sim_core::journal::{Header, JournalWriter, TextRenderer};
use xivsim_sim_core::world::consts::DEFAULT_COLOR;
use xivsim_sim_core::*;

// ---------------------------------------------------------------------------------------------------------------------
// Fixture
// ---------------------------------------------------------------------------------------------------------------------

fn entry(t: f64, call: &str, decl: u32, source: EntrySource) -> TimelineEntry {
    TimelineEntry::new(t, call, vec![], decl, source)
}

fn defs(pull_offset: f64) -> Arc<RunDefs> {
    let mut status_defs = BTreeMap::new();
    status_defs.insert("water_res_down".to_string(), StatusDef { ids: vec![1025], stackable: false });
    status_defs.insert("sprint".to_string(), StatusDef { ids: vec![50], stackable: false });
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
    let mut entries = vec![
        entry(0.05, "pull", 0, EntrySource::Phase),
        entry(0.5, "spread", 1, EntrySource::Phase),
        entry(0.8, "strat_only", 0, EntrySource::Strat),
        entry(1.0, "hit1", 2, EntrySource::Phase),
        entry(1.5, "kb", 3, EntrySource::Phase),
        entry(2.0, "mid", 4, EntrySource::Phase),
        entry(2.5, "hit2", 5, EntrySource::Phase),
        entry(3.5, "last", 6, EntrySource::Phase),
    ];
    defs::sort_entries(&mut entries);
    Arc::new(RunDefs {
        pack_id: "test".into(),
        logic_hash: [7; 32],
        phases: vec![PhaseDef {
            id: "p1".into(),
            index: 0,
            pull_offset,
            arena: ArenaDef::default(),
            starts: vec![
                StartPoint { key: "pull".into(), label: "s-pull".into(), t: 0.0, reach: StartReach::Script },
                StartPoint { key: "mid".into(), label: "s-mid".into(), t: 2.0, reach: StartReach::Script },
            ],
            mechanics: vec![
                MechanicDef { key: "opening".into(), label: "m1".into(), start: 0, end: Some(3.0), choices: vec![] },
                MechanicDef { key: "rest".into(), label: "m2".into(), start: 1, end: None, choices: vec![] },
            ],
            entries,
        }],
        choices: vec![ChoiceDecl {
            key: "north".into(),
            label: "c".into(),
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
        aggro: Default::default(),
        // R7: the Sprint action (game Action 3, Status 50, 10 s, recast 60 s), every seat
        actions: vec![xivsim_sim_core::ActionDef {
            key: "sprint".into(),
            id: 3,
            status: 50,
            duration: 10.0,
            recast: 60.0,
            effect: xivsim_sim_core::ActionEffectKind::Sprint,
        }],
        role_actions: Slot::ALL.iter().map(|s| (s.key().to_string(), vec!["sprint".to_string()])).collect(),
        hp_curves: Vec::new(),
        hp_gaps: Vec::new(),
        options: Vec::new(),
    })
}

/// A script set written in Rust against the World API, like a translated phase would be in Rhai.
#[derive(Default)]
struct TestScripts {
    /// name of a function that returns an error (error path test)
    fail_in: Option<String>,
    budget_resets: u32,
}

const MECH: &[&str] = &[
    "setup", "skip_to", "on_tick", "pull", "spread", "hit1", "kb", "mid", "hit2", "last", "late", "pick",
    "p2_go", "on_teardown",
];
const STRAT: &[&str] = &["setup", "spread", "strat_only"];

fn err(msg: &str) -> ScriptErrorInfo {
    ScriptErrorInfo { file: "test:mech.rhai".into(), line: 1, col: 1, function: None, message: msg.into() }
}

fn state_int(w: &World, k: &str) -> i64 {
    w.script.mech.as_map().and_then(|m| m.get(k)).and_then(|v| v.as_int()).unwrap_or(0)
}

fn set_state(w: &mut World, k: &str, v: Value) {
    if let Some(m) = w.script.mech.as_map_mut() {
        m.insert(k.into(), v);
    }
}

impl TestScripts {
    fn run(&mut self, w: &mut World, d: &RunDefs, target: ScriptTarget, name: &str, args: &[Value])
        -> Result<Value, ScriptErrorInfo> {
        if self.fail_in.as_deref() == Some(name) {
            return Err(err("boom"));
        }
        if w.clock.phase == 1 {
            // second phase of the full-pull fixture (the host picks the set from world.clock.phase, 02 §12)
            match (target, name) {
                (ScriptTarget::Mechanics, "setup") => {
                    set_state(w, "ticks", Value::Int(0));
                    w.spawn_npc(d, "liquid", "liquid", geom::CENTER, 0.0, &SpawnOpts::default())
                        .map_err(|e| e.to_script_error())?;
                    w.after(ScriptTarget::Mechanics, 0.2, "late", vec![Value::Int(5)]);
                }
                (ScriptTarget::Mechanics, "p2_go") => {
                    w.effect(EntityRef::Npc(NpcId { index: 2, gen: 0 }), 4242, vec![], None);
                }
                (ScriptTarget::Mechanics, "late") | (ScriptTarget::Mechanics, "on_tick") => {}
                (ScriptTarget::Strat, _) => {}
                _ => return Err(err(&format!("{name} not defined in p2"))),
            }
            if name == "late" {
                w.effect(EntityRef::Player(Slot::T1), 5555, vec![], None);
            }
            return Ok(Value::Unit);
        }
        let e = |r: Result<(), SimError>| r.map_err(|e| e.to_script_error());
        let boss = || EntityRef::Npc(NpcId { index: 0, gen: 0 });
        match (target, name) {
            (ScriptTarget::Mechanics, "setup") => {
                set_state(w, "ticks", Value::Int(0));
                let north = w.choice(d, "north").map_err(|e| e.to_script_error())?;
                set_state(w, "north", Value::Int(north as i64));
                w.spawn_npc(d, "liquid", "liquid", Vec2::new(100.02, 85.37), 180.0, &SpawnOpts::default())
                    .map_err(|e| e.to_script_error())?;
            }
            (ScriptTarget::Strat, "setup") => {
                let spots: Vec<(Slot, Vec2)> = Slot::ALL
                    .iter()
                    .map(|s| (*s, geom::rel(Vec2::new(0.0, -3.0), s.index() as f64 * 45.0, geom::CENTER)))
                    .collect();
                w.teleport_all(&spots);
            }
            (ScriptTarget::Mechanics, "skip_to") => {
                assert_eq!(args, &[Value::Str("mid".into())]);
                e(w.add_status(d, EntityRef::Player(Slot::T1), "water_res_down", 4.0, 1, 0))?;
                w.helper_cast(d, Vec2::new(95.0, 95.0), 300, 0.1);
            }
            (ScriptTarget::Mechanics, "on_tick") => {
                let n = state_int(w, "ticks") + 1;
                set_state(w, "ticks", Value::Int(n));
                // continuous check: anybody standing in the boss hitbox fails once (P1:716-753 style)
                if state_int(w, "touched") == 0 {
                    let bp = w.pos_of(boss()).unwrap_or(geom::CENTER);
                    let inside = w.roles_where(|p| geom::in_circle(p, bp, 0.2, 0.0));
                    if let Some(s) = inside.first() {
                        set_state(w, "touched", Value::Int(1));
                        w.fail(Text::with("test-touch", vec![("who", TextArg::Role(*s))]));
                    }
                }
            }
            (ScriptTarget::Mechanics, "pull") => {
                w.npc_goto("liquid", Vec2::new(100.0, 95.0));
                w.cast(boss(), 18466, 1.0, None, true);
                w.after(ScriptTarget::Mechanics, 0.3, "late", vec![Value::Int(1)]);
            }
            (ScriptTarget::Mechanics, "late") => {
                let aid = 1000 + state_int(w, "ticks") + args[0].as_int().unwrap_or(0);
                w.effect(boss(), aid as u32, vec![], None);
            }
            (ScriptTarget::Mechanics, "spread") => {
                for s in [Slot::M1, Slot::M2] {
                    e(w.add_status(d, EntityRef::Player(s), "water_res_down", 4.0, 1, 0))?;
                }
                let pick = ScriptCall { target: ScriptTarget::Mechanics, name: "pick".into(), args: vec![] };
                w.bait(Shape::Circle { r: 5.0 }, 1.0, pick, None, "bait");
            }
            (ScriptTarget::Strat, "spread") => {
                let north = state_int(w, "north") as f64 * 45.0;
                let spots: Vec<(Slot, Vec2)> = Slot::ALL
                    .iter()
                    .map(|s| (*s, geom::rel(Vec2::new(0.0, -8.0), north + s.index() as f64 * 45.0, geom::CENTER)))
                    .collect();
                w.move_all(&spots);
            }
            (ScriptTarget::Strat, "strat_only") => {
                w.add_avoid_zone("puddle", Vec2::new(100.0, 100.0), 3.0, false);
                w.move_to(Slot::H1, Vec2::new(100.0, 112.0));
            }
            (ScriptTarget::Mechanics, "pick") => return Ok(Value::Str("t1".into())),
            (ScriptTarget::Mechanics, "hit1") => {
                let bp = w.pos_of(boss()).unwrap();
                let inside = w.roles_where(|p| geom::in_cone(p, bp, 180.0, 30.0, 90.0, d.player_hitbox));
                let v = VulnSpec { key: "water_res_down".into(), secs: 4.0, status: Some("water_res_down".into()) };
                e(w.hit(d, &inside, Text::key("spell-a"), Some(&v)))?;
                w.check_overlaps(&[inside.clone(), inside.into_iter().take(1).collect()], Text::key("spell-a"), 1);
                w.helper_cast(d, Vec2::new(110.0, 100.0), 200, 0.5);
                w.show(Shape::Cone { r: 30.0, angle_deg: 90.0 }, bp, 180.0, 0.6, DEFAULT_COLOR, None);
            }
            (ScriptTarget::Mechanics, "kb") => {
                w.knockback(d, Slot::M1, 5.0, geom::CENTER, 0.5);
                w.tether(boss(), EntityRef::Player(Slot::T1), 17);
                w.headmarker(EntityRef::Player(Slot::R2), 65);
                e(w.use_action(d, Slot::R1, "sprint").map(|_| ()))?;
            }
            (ScriptTarget::Mechanics, "mid") => {
                w.yell(boss(), Text::key("test-yell"), 0.0);
                w.vfx(EntityRef::Player(Slot::H2), "vfx/lockon/eff/m0361trg_a1t.avfx");
            }
            (ScriptTarget::Mechanics, "hit2") => {
                let v = VulnSpec { key: "water_res_down".into(), secs: 4.0, status: Some("water_res_down".into()) };
                e(w.hit(d, &[Slot::M1, Slot::T1], Text::key("spell-b"), Some(&v)))?;
                e(w.remove_status(d, EntityRef::Player(Slot::M2), "water_res_down", None))?;
                w.untether(boss(), None);
            }
            (ScriptTarget::Mechanics, "on_teardown") => {
                w.vfx(EntityRef::Player(Slot::T1), "teardown");
            }
            (ScriptTarget::Mechanics, "last") => {
                w.show(Shape::Rect { length: 40.0, width: 6.0 }, geom::CENTER, 90.0, 0.6, DEFAULT_COLOR, None);
            }
            _ => return Err(err(&format!("{name} not defined in {target:?}"))),
        }
        Ok(Value::Unit)
    }
}

impl Scripts for TestScripts {
    fn call_hook(&mut self, w: &mut World, d: &RunDefs, name: &str, args: &[Value]) -> Result<(), ScriptErrorInfo> {
        for t in [ScriptTarget::Mechanics, ScriptTarget::Strat] {
            if self.defines(t, name) {
                self.run(w, d, t, name, args)?;
            }
        }
        Ok(())
    }
    fn call_fn(&mut self, w: &mut World, d: &RunDefs, t: ScriptTarget, name: &str, args: &[Value])
        -> Result<Value, ScriptErrorInfo> {
        self.run(w, d, t, name, args)
    }
    fn defines(&self, t: ScriptTarget, name: &str) -> bool {
        match t {
            ScriptTarget::Mechanics => MECH.contains(&name),
            ScriptTarget::Strat => STRAT.contains(&name),
        }
    }
    fn begin_tick(&mut self) {
        self.budget_resets += 1;
    }
}

/// English texts of the fixture (exact Godot sentences for the generic keys, 06 §3.1).
struct En;
impl TextRenderer for En {
    fn render(&self, lang: &str, t: &Text) -> String {
        let arg = |k: &str| t.arg(k).map(|a| self.arg(lang, a)).unwrap_or_default();
        match t.key.as_str() {
            "tea-npc-living-liquid" => "Living Liquid".into(),
            "npc-helper" => "Helper".into(),
            "end-clean" => "Mechanic clean.".into(),
            "end-over" => format!("Mechanic over: {} error(s).", arg("count")),
            "fail-death" => format!("DEATH: {}", arg("reason")),
            "fail-hit-with-vuln" => format!("{} (hit by {} with {})", arg("who"), arg("spell"), arg("vuln")),
            "fail-hit-by-n" => format!("{} hit by {} {}", arg("who"), arg("count"), arg("spell")),
            "role-t1" => "Tank 1".into(),
            "role-m1" => "Melee 1".into(),
            k => k.to_string(),
        }
    }
}
impl En {
    fn arg(&self, lang: &str, a: &TextArg) -> String {
        match a {
            TextArg::Int(i) => i.to_string(),
            TextArg::Raw(s) => s.clone(),
            TextArg::Role(s) => self.render(lang, &Text::key(format!("role-{}", s.key()))),
            TextArg::Text(t) => self.render(lang, t),
            TextArg::Num { value, decimals } => format!("{:.*}", *decimals as usize, value),
            TextArg::Game(g) => format!("{:?}#{}", g.sheet, g.id),
        }
    }
}

fn config(mode: RunMode) -> RunConfig {
    RunConfig::new(mode, "lpdu")
}

fn mech(m: &str) -> RunMode {
    RunMode::Mechanic { phase: "p1".into(), mechanic: m.into() }
}

fn phase_mode() -> RunMode {
    RunMode::Phase { phase: "p1".into(), start: "pull".into() }
}

/// Runs to the end; returns the journal and every world state after each step.
fn run_journal(defs: Arc<RunDefs>, cfg: RunConfig, scripts: &mut TestScripts) -> (String, Vec<World>, Vec<StampedEvent>) {
    let mut sim = Sim::start(defs, cfg.clone(), scripts).expect("start");
    let mut jw = JournalWriter::new(Vec::new(), Header::new("phase", &cfg.strat, cfg.seed));
    let mut all = Vec::new();
    let mut states = Vec::new();
    let ev = sim.drain_events();
    jw.events(&ev, &sim.world, &En).unwrap();
    all.extend(ev);
    for _ in 0..10_000 {
        let r = sim.step(&[], scripts);
        let ev = sim.drain_events();
        jw.events(&ev, &sim.world, &En).unwrap();
        all.extend(ev);
        states.push(sim.snapshot());
        if r.ended {
            break;
        }
        jw.tick(&sim.world, &En).unwrap();
    }
    jw.verdict(&sim.world).unwrap();
    (String::from_utf8(jw.into_inner()).unwrap(), states, all)
}

fn ev_named(evs: &[StampedEvent], f: impl Fn(&SimEvent) -> bool) -> Vec<&StampedEvent> {
    evs.iter().filter(|e| f(&e.ev)).collect()
}

// ---------------------------------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn tick_order_entries_timers_tweens() {
    let (_, states, evs) = run_journal(defs(0.0), config(mech("opening")), &mut TestScripts::default());
    // The fixture starts at the pull (t = 0, no AnimationPlayer seek): every entry fires one tick after fire_tick(t)
    // (Clock::entry_lag, measured on ORA p1/m1 and p1/phase__default).
    // entry at 0.05 fires at tick 3 + 1: cast_started stamped f = 4, t = 4/60
    let cast = ev_named(&evs, |e| matches!(e, SimEvent::CastStarted { aid: 18466, .. }));
    assert_eq!(cast.len(), 1);
    assert_eq!((cast[0].frame, cast[0].phase_tick), (4, 4));
    // timer 0.3 s (19 Godot timer passes) created by the entry of tick 4 runs at step 2 of tick 4 + 18 = 22: its
    // effect saw the 22 on_tick calls of ticks 0..=21 (aid = 1000 + 22 + arg 1), not the one of tick 22
    let late = ev_named(&evs, |e| matches!(e, SimEvent::ActionEffect { aid, .. } if *aid > 1000));
    assert_eq!(late.len(), 1);
    assert_eq!((late[0].frame, late[0].phase_tick), (22, 22));
    assert!(matches!(late[0].ev, SimEvent::ActionEffect { aid: 1023, .. }), "{:?}", late[0].ev);
    // npc_goto at tick 4: the tween makes its first step in the same tick (process_tweens after the deferred entry):
    // the boss moves for the first time in sample f = 4 (ORA m1 z 85.37 -> 85.47; ORA m2 bosses_center f = 660)
    let pos = |f: usize| states[f].npcs[0].npc.as_ref().unwrap().pos;
    assert_eq!(pos(3), Vec2::new(100.02, 85.37));
    assert!(pos(4).z > 85.37);
    // linear at NPC_SPEED_Y = 6 y/s (SEQ:248): 0.1 y per tick
    assert!((pos(4).distance(pos(3)) - 6.0 / 60.0).abs() < 1e-9);
    // an entry passes BEFORE the physics of its tick (review 08 n° 1): spread at 0.5 -> tick 31, bots walk in f = 31
    let m1 = |f: usize| states[f].players[Slot::M1.index()].pos;
    assert_eq!(m1(29), m1(30));
    assert_ne!(m1(30), m1(31));
    // strat-only entry (0.8 -> tick 49) only calls the strat set
    assert!(states[49].avoid_zones.iter().any(|z| z.key == "puddle"));
    assert!(states[48].avoid_zones.is_empty());
    // helper_cast at tick 61: helper spawned then effect 0.5 s later (31 passes: tick 61 + 30) and removed
    let helper_fx = ev_named(&evs, |e| matches!(e, SimEvent::ActionEffect { aid: 200, .. }));
    assert_eq!(helper_fx[0].phase_tick, 61 + 30);
    let removed = ev_named(&evs, |e| matches!(e, SimEvent::NpcRemoved { .. }));
    assert_eq!(removed[0].phase_tick, 91);
    // statuses posed at tick 31 count down on the run clock
    let st = &states[31].players[Slot::M1.index()].statuses[0];
    assert_eq!(st.rem(states[31].clock.run_tick), 4.0);
}

#[test]
fn mechanic_end_has_no_sample_and_a_summary() {
    let (journal, states, evs) = run_journal(defs(0.0), config(mech("opening")), &mut TestScripts::default());
    // end 3.0 -> tick 180, + 1 for a pull start (Clock::entry_lag): last sample f = 180, verdict f = 181, t = 3.0167
    // (ORA p1/m1, end 32.0 from the pull: last tick f 1920 t 32.0167, verdict f 1921 t 32.0167; with a seek, ORA
    // m3: last tick f 779, verdict f 780 t 76.0)
    let last = states.last().unwrap();
    assert_eq!(last.clock.phase_tick, 181);
    assert_eq!(last.frame, 181);
    assert!(matches!(last.run_state, RunState::Ended { .. }));
    let lines: Vec<&str> = journal.lines().collect();
    let last_tick = lines.iter().rev().find(|l| l.contains("\"type\":\"tick\"")).unwrap();
    assert!(last_tick.starts_with("{\"type\":\"tick\",\"f\":180,\"t\":3.0167,\"pt\":3.0167,\"phase\":1,"), "{last_tick}");
    let summary = ev_named(&evs, |e| matches!(e, SimEvent::EndSummary { .. }));
    assert_eq!((summary[0].frame, summary[0].phase_tick), (181, 181));
    let fin = ev_named(&evs, |e| matches!(e, SimEvent::SeqFinished { .. }));
    assert_eq!(fin.len(), 1);
    assert!(lines.last().unwrap().starts_with("{\"type\":\"verdict\",\"f\":181,\"t\":3.0167,\"pt\":3.0167,\"ended\":true,"));
    // the run stops everything (01 §15.3)
    assert!(last.timers.is_empty() && last.tweens.is_empty() && last.telegraphs.is_empty() && last.baits.is_empty());
    // bots were stopped where they stand (SEQ:152-157)
    for p in &last.players {
        assert!(p.nav.final_dest.is_none() && p.nav.via.is_none());
    }
}

#[test]
fn phase_end_is_after_the_clock_advance() {
    // Whole phase: last entry 3.5 + 0.5 = 4.0 -> tick 240. ORA p1/phase__default: seq_finished at t = 113.0167 after
    // the last sample at 113.0, no end_summary.
    let (journal, states, evs) = run_journal(defs(0.0), config(phase_mode()), &mut TestScripts::default());
    let fin = ev_named(&evs, |e| matches!(e, SimEvent::SeqFinished { .. }));
    assert_eq!(fin.len(), 1);
    assert_eq!((fin[0].frame, fin[0].phase_tick), (240, 241));
    assert!(ev_named(&evs, |e| matches!(e, SimEvent::EndSummary { .. })).is_empty());
    assert_eq!(states.last().unwrap().frame, 240);
    let lines: Vec<&str> = journal.lines().collect();
    assert!(lines.iter().any(|l| l.starts_with("{\"type\":\"tick\",\"f\":239,\"t\":4.0,")));
    assert!(lines.last().unwrap().starts_with("{\"type\":\"verdict\",\"f\":240,\"t\":4.0167,"));
}

#[test]
fn start_sequence_stamps_like_godot() {
    // 01 §15.1, ORA m3: setup events at t 0 / pt 0, phase_started t 0 / pt offset, skip_to events t = start /
    // pt = offset, first sample t = start + 1/60.
    let (journal, _, evs) = run_journal(defs(112.9), config(mech("rest")), &mut TestScripts::default());
    let all: Vec<&str> = journal.lines().collect();
    // schema 2: the draw of setup comes first (oracle/README.md rng_draw), checked apart
    assert!(all[1].starts_with(
        "{\"type\":\"event\",\"f\":0,\"t\":0.0,\"pt\":0.0,\"ev\":\"rng_draw\",\"i\":0,\"kind\":\"choice\",\"key\":\"north\",\"n\":8,\"options\":[\"o0\","
    ));
    assert!(all[1].ends_with(",\"source\":\"rng\",\"phase\":1}"));
    let lines: Vec<&str> = all.iter().copied().filter(|l| !l.contains("\"ev\":\"rng_draw\"")).collect();
    assert_eq!(
        lines[1],
        "{\"type\":\"event\",\"f\":0,\"t\":0.0,\"pt\":0.0,\"ev\":\"npc_spawned\",\"id\":\"2C47#0\",\"oid\":11335,\"name\":\"Living Liquid\",\"name_id\":0,\"hitbox\":3.5,\"visible\":true,\"targetable\":true,\"x\":100.02,\"z\":85.37,\"y\":0.0,\"face\":180.0}"
    );
    assert_eq!(lines[2], "{\"type\":\"event\",\"f\":0,\"t\":0.0,\"pt\":112.9,\"ev\":\"phase_started\",\"phase\":0}");
    assert_eq!(
        lines[3],
        "{\"type\":\"event\",\"f\":0,\"t\":2.0,\"pt\":112.9,\"ev\":\"status_added\",\"tgt\":\"t1\",\"sid\":1025,\"dur\":4.0,\"src\":null}"
    );
    assert!(lines[4].starts_with("{\"type\":\"event\",\"f\":0,\"t\":2.0,\"pt\":112.9,\"ev\":\"npc_spawned\",\"id\":\"233C#0\""));
    let first_tick = lines.iter().find(|l| l.contains("\"type\":\"tick\"")).unwrap();
    assert!(first_tick.starts_with("{\"type\":\"tick\",\"f\":0,\"t\":2.0167,\"pt\":114.9167,\"phase\":1,"));
    // status posed in skip_to: tick_left 0.9833 in the first sample (01 §8.3)
    assert!(first_tick.contains("{\"sid\":1025,\"name\":\"water_res_down\",\"stacks\":0,\"rem\":4.0,\"tick_left\":0.9833}"));
    // entries before the start are not played (seek update_only, SEQ:142-144); the one at the start is
    assert!(ev_named(&evs, |e| matches!(e, SimEvent::CastStarted { aid: 18466, .. })).is_empty());
    let yell = ev_named(&evs, |e| matches!(e, SimEvent::NpcYell { .. }));
    assert_eq!((yell[0].frame, yell[0].phase_tick), (0, 120));
    // helper of skip_to: 0.1 s -> 6 ticks, action_effect pos written as [x, z]
    assert!(lines.iter().any(|l| l.contains("\"ev\":\"action_effect\",\"src\":\"233C#0\",\"aid\":300,\"targets\":[],\"pos\":[95.0,95.0]")));
    // effect without position is written [100.0, 100.0] (SEQ:381)
    assert!(lines[0].starts_with("{\"type\":\"header\",\"schema\":2,"));
    // schema 2 header: draws summary in draw order (oracle/README.md)
    assert!(lines[0].contains("\"draws\":[{\"i\":0,\"t\":0.0,\"kind\":\"choice\",\"key\":\"north\",\"n\":8,\"result\":"));
}

#[test]
fn journal_line_shapes() {
    let (journal, _, _) = run_journal(defs(0.0), config(mech("opening")), &mut TestScripts::default());
    for l in journal.lines() {
        let v: serde_json::Value = serde_json::from_str(l).expect("valid JSON line");
        assert!(v.get("type").is_some());
    }
    // the vuln hit of 2.5 s kills: fail line text (SEQ:867, SEQ:882) and end_summary with the count
    assert!(journal.contains("\"ev\":\"fail\",\"text\":\"DEATH: Melee 1 (hit by spell-b with water_res_down)\""), "{journal}");
    assert!(journal.contains("\"ev\":\"end_summary\",\"text\":\"Mechanic over: "));
    assert!(journal.contains("\"ev\":\"tether_created\",\"src\":\"2C47#0\",\"tgt\":\"t1\",\"tether\":17"));
    assert!(journal.contains("\"ev\":\"tether_removed\",\"src\":\"2C47#0\",\"tgt\":\"t1\""));
    assert!(journal.contains("\"ev\":\"headmarker\",\"tgt\":\"r2\",\"icon\":65"));
    assert!(journal.contains("\"ev\":\"cast_started\",\"src\":\"2C47#0\",\"aid\":18466,\"cast\":1.0,\"tgt\":null"));
    assert!(journal.contains("\"pos\":[100.0,100.0]"));
    // sprint shows in the journal speed (SEQ:424, x1.25)
    assert!(journal.contains("{\"id\":\"r1\"") && journal.contains("\"speed\":7.7717"));
    // header rolled in draw order with the phase prefix (REC:320-323)
    let header = journal.lines().next().unwrap();
    assert!(header.contains("\"rolled\":{\"P1.north\":"), "{header}");
    // NPC tick entries: id, x, z, y, face, alive, visible, targetable, st
    assert!(journal.contains("{\"id\":\"2C47#0\",\"x\":100.02,\"z\":85.37,\"y\":0.0,\"face\":180.0,\"alive\":true,\"visible\":true,\"targetable\":true,\"st\":[]}"));
}

#[test]
fn determinism_two_runs_same_bytes() {
    let a = run_journal(defs(0.0), config(phase_mode()), &mut TestScripts::default()).0;
    let b = run_journal(defs(0.0), config(phase_mode()), &mut TestScripts::default()).0;
    assert_eq!(a, b);
    // another seed changes the draw, hence the journal
    let mut cfg = config(phase_mode());
    cfg.seed = 2;
    let mut seeds_differ = false;
    for seed in 2..10 {
        cfg.seed = seed;
        let c = run_journal(defs(0.0), cfg.clone(), &mut TestScripts::default()).0;
        if c != a {
            seeds_differ = true;
            break;
        }
    }
    assert!(seeds_differ);
}

#[test]
fn snapshot_roundtrip_gives_the_same_future() {
    let d = defs(0.0);
    let cfg = config(phase_mode());
    for split in [1u64, 25, 59, 100, 150, 200] {
        // Reference: one run, lines after the split.
        let mut s = TestScripts::default();
        let mut a = Sim::start(d.clone(), cfg.clone(), &mut s).unwrap();
        let mut ja = JournalWriter::new(Vec::new(), Header::new("phase", "lpdu", 1));
        a.drain_events();
        let mut b_world = None;
        for i in 0..10_000u64 {
            if i == split {
                // snapshot -> JSON -> restore (01 §4.2)
                let json = a.snapshot().to_json().unwrap();
                b_world = Some(World::from_json(&json).unwrap());
                ja = JournalWriter::new(Vec::new(), Header::new("phase", "lpdu", 1));
            }
            let r = a.step(&[], &mut s);
            let ev = a.drain_events();
            ja.events(&ev, &a.world, &En).unwrap();
            if r.ended {
                break;
            }
            ja.tick(&a.world, &En).unwrap();
        }
        ja.verdict(&a.world).unwrap();
        // Restored copy, run on a fresh Sim.
        let mut s2 = TestScripts::default();
        let mut c = Sim::start(d.clone(), cfg.clone(), &mut s2).unwrap();
        c.restore(b_world.expect("split reached"));
        let mut jc = JournalWriter::new(Vec::new(), Header::new("phase", "lpdu", 1));
        loop {
            let r = c.step(&[], &mut s2);
            let ev = c.drain_events();
            jc.events(&ev, &c.world, &En).unwrap();
            if r.ended {
                break;
            }
            jc.tick(&c.world, &En).unwrap();
        }
        jc.verdict(&c.world).unwrap();
        let (ja, jc) = (String::from_utf8(ja.into_inner()).unwrap(), String::from_utf8(jc.into_inner()).unwrap());
        assert!(ja.lines().count() > 2);
        assert_eq!(ja, jc, "split at {split}");
        // and the restored world is identical field by field
        assert_eq!(a.world.to_json().unwrap(), c.world.to_json().unwrap());
    }
}

#[test]
fn script_error_stops_the_run() {
    let mut s = TestScripts { fail_in: Some("hit1".into()), ..Default::default() };
    let d = defs(0.0);
    let mut sim = Sim::start(d, config(phase_mode()), &mut s).unwrap();
    let mut err_report = None;
    for _ in 0..1000 {
        let r = sim.step(&[], &mut s);
        if r.script_error.is_some() {
            err_report = Some(r);
            break;
        }
    }
    let r = err_report.expect("error raised");
    assert!(r.ended);
    assert_eq!(r.phase_tick, 61); // hit1 at 1.0 s: tick 60 + the entry lag of a pull start
    assert_eq!(sim.world.run_state, RunState::ScriptError);
    let evs = sim.drain_events();
    assert!(matches!(evs.last().unwrap().ev, SimEvent::ScriptError { .. }));
    assert!(sim.world.timers.is_empty());
    // further steps do nothing
    let before = sim.world.to_json().unwrap();
    sim.step(&[], &mut s);
    assert_eq!(before, sim.world.to_json().unwrap());
}

#[test]
fn human_seat_follows_commands_and_keeps_a_ghost() {
    let d = defs(0.0);
    let mut cfg = config(phase_mode());
    cfg.pilots[Slot::R1.index()] = Pilot::Human;
    let mut s = TestScripts::default();
    let mut sim = Sim::start(d, cfg, &mut s).unwrap();
    let start = sim.world.player(Slot::R1).pos;
    for t in 0..60 {
        let cmds = if t == 20 {
            vec![PlayerCommand { slot: Slot::R1, kind: CommandKind::Move { dir: Vec2::new(0.0, 1.0) } }]
        } else {
            vec![]
        };
        sim.step(&cmds, &mut s);
    }
    let p = sim.world.player(Slot::R1);
    assert!(p.pos.z > start.z + 1.0, "human walked south");
    // the strat's spread move (tick 30) became the ghost, the seat did not walk to it
    assert!(p.nav.ghost.is_some());
    assert_eq!(p.nav.target, None);
    // taking the seat back as a bot walks to the ghost (01 §6)
    sim.step(&[PlayerCommand { slot: Slot::R1, kind: CommandKind::SetPilot(Pilot::Bot) }], &mut s);
    let p = sim.world.player(Slot::R1);
    assert_eq!(p.nav.target, p.nav.ghost);
}

#[test]
fn two_sims_coexist() {
    // no globals (01 §4.2): two runs interleaved give the same journal as two runs in sequence
    let d = defs(0.0);
    let (mut s1, mut s2) = (TestScripts::default(), TestScripts::default());
    let mut a = Sim::start(d.clone(), config(phase_mode()), &mut s1).unwrap();
    let mut b = Sim::start(d.clone(), config(phase_mode()), &mut s2).unwrap();
    for _ in 0..300 {
        a.step(&[], &mut s1);
        b.step(&[], &mut s2);
    }
    assert_eq!(a.world.to_json().unwrap(), b.world.to_json().unwrap());
    assert!(a.world.run_state != RunState::Running);
}

#[test]
fn replay_start_reaches_the_start_with_bots() {
    // StartReach::Replay (03 §3.5): simulated from 0 with every seat on bots, then the pilots of the config.
    let mut d = (*defs(0.0)).clone();
    d.phases[0].starts[1].reach = StartReach::Replay;
    let mut cfg = config(mech("rest"));
    cfg.pilots[Slot::T1.index()] = Pilot::Human;
    let mut s = TestScripts::default();
    let sim = Sim::start(Arc::new(d), cfg, &mut s).unwrap();
    assert_eq!(sim.world.clock.phase_tick, 120);
    assert_eq!(sim.world.frame, 0);
    assert!(sim.world.pending_events.is_empty());
    assert_eq!(sim.world.player(Slot::T1).pilot, Pilot::Human);
    // the replay played the entries before the start (cast of 0.05)
    assert!(sim.world.choices.resolved.contains_key("north"));
}

#[test]
fn full_pull_chains_phases() {
    let mut d = (*defs(0.0)).clone();
    d.phases.push(PhaseDef {
        id: "p2".into(),
        index: 1,
        pull_offset: 10.0,
        arena: ArenaDef::default(),
        starts: vec![StartPoint { key: "pull".into(), label: "s".into(), t: 0.0, reach: StartReach::Script }],
        mechanics: vec![],
        entries: vec![entry(0.5, "p2_go", 0, EntrySource::Phase)],
    });
    let (journal, states, evs) = run_journal(Arc::new(d), config(RunMode::FullPull), &mut TestScripts::default());
    // p1 ends after the clock advance of tick 240 (3.5 + 0.5 s): seq_finished 1, teardown hook, its NPCs removed
    let fin = ev_named(&evs, |e| matches!(e, SimEvent::SeqFinished { .. }));
    assert_eq!(fin.len(), 2);
    assert!(matches!(fin[0].ev, SimEvent::SeqFinished { game_phase: 1, .. }));
    assert_eq!(fin[0].phase_tick, 241);
    let i_fin = evs.iter().position(|e| e == fin[0]).unwrap();
    assert!(matches!(&evs[i_fin + 1].ev, SimEvent::VfxSpawned { path, .. } if path == "teardown"));
    assert!(matches!(evs[i_fin + 2].ev, SimEvent::NpcRemoved { id: NpcId { index: 0, .. } }));
    // p2 setup events keep the p1 clock (setup runs before start_phase, SEQ:125-127), then phase_started 1 at
    // t 0 / pt 10
    let spawn2 = ev_named(&evs, |e| matches!(e, SimEvent::NpcSpawned { id: NpcId { index: 2, .. }, .. }));
    assert_eq!(spawn2[0].phase_tick, 241);
    assert!(journal.contains("\"ev\":\"npc_spawned\",\"id\":\"2C47#1\""));
    assert!(journal.contains("\"t\":0.0,\"pt\":10.0,\"ev\":\"phase_started\",\"phase\":1}"));
    // timer created in p2 setup counts from the p2 start: 0.2 s = 13 Godot timer passes -> tick 12 of p2
    let late = ev_named(&evs, |e| matches!(e, SimEvent::ActionEffect { aid: 5555, .. }));
    assert_eq!(late[0].phase_tick, 12);
    // p2 starts at t = 0 without a seek: its entries fire one tick late (Clock::entry_lag): 0.5 s -> tick 31
    let go = ev_named(&evs, |e| matches!(e, SimEvent::ActionEffect { aid: 4242, .. }));
    assert_eq!(go[0].phase_tick, 31);
    assert!(journal.contains("\"ev\":\"action_effect\",\"src\":\"2C47#1\",\"aid\":4242,"));
    // p2 ends at 0.5 + 0.5 = 1.0 s
    assert!(matches!(fin[1].ev, SimEvent::SeqFinished { game_phase: 2, fail_count: 0 }));
    assert_eq!(fin[1].phase_tick, 61);
    let last = states.last().unwrap();
    assert_eq!(last.clock.phase, 1);
    assert!(matches!(last.run_state, RunState::Ended { .. }));
    // statuses and deaths stay across phases (01 §15.3): the 2.5 s vuln hit killed M1 in p1
    assert!(last.player(Slot::M1).dead);
    // the chaining frame is sampled (REC:71-79) at the p2 start, then the p2 ticks follow; frames never repeat
    let ticks: Vec<&str> = journal.lines().filter(|l| l.contains("\"type\":\"tick\"")).collect();
    let p2_first = ticks.iter().find(|l| l.contains("\"phase\":2")).unwrap();
    assert!(p2_first.starts_with("{\"type\":\"tick\",\"f\":240,\"t\":0.0,\"pt\":10.0,\"phase\":2"), "{p2_first}");
    assert!(p2_first.contains("\"name\":\"water_res_down\""));
    for (i, l) in ticks.iter().enumerate() {
        assert!(l.starts_with(&format!("{{\"type\":\"tick\",\"f\":{i},")), "{l}");
    }
    // verdict: total fail count of the run
    assert!(journal.lines().last().unwrap().contains(&format!("\"fail_count\":{}", last.fail_count)));
}

// --- schema parity with the oracle journals (key names and order per line kind) -------------------------------------

/// Keys of the top-level object of a JSON text, in order.
fn top_keys(s: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let (mut depth, mut in_str, mut esc) = (0i32, false, false);
    let mut cur = String::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if in_str {
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
                if depth == 1 && chars.get(i + 1) == Some(&':') {
                    keys.push(cur.clone());
                }
            } else {
                cur.push(c);
            }
        } else {
            match c {
                '"' => {
                    in_str = true;
                    cur.clear();
                }
                '{' | '[' => depth += 1,
                '}' | ']' => depth -= 1,
                _ => {}
            }
        }
        i += 1;
    }
    keys
}

/// Objects (as text) of the array value of `key` in a line.
fn array_objects<'a>(line: &'a str, key: &str) -> Vec<&'a str> {
    let Some(start) = line.find(&format!("\"{key}\":[")) else { return vec![] };
    let bytes = line.as_bytes();
    let mut i = start + key.len() + 4;
    let mut out = Vec::new();
    let (mut depth, mut in_str, mut esc, mut obj_start) = (0i32, false, false, 0usize);
    while i < bytes.len() {
        let c = bytes[i] as char;
        if in_str {
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
        } else {
            match c {
                '"' => in_str = true,
                '{' | '[' => {
                    if depth == 0 {
                        obj_start = i;
                    }
                    depth += 1;
                }
                '}' | ']' => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                    if depth == 0 {
                        out.push(&line[obj_start..=i]);
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    out
}

/// kind -> key list: "header", "tick", "verdict", "event:<ev>", "player", "npc", "player_st", "npc_st".
fn schema_of(lines: &[&str]) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    for l in lines {
        let keys = top_keys(l);
        let ty = l.split("\"type\":\"").nth(1).and_then(|r| r.split('"').next()).unwrap_or("");
        let kind = if ty == "event" {
            format!("event:{}", l.split("\"ev\":\"").nth(1).and_then(|r| r.split('"').next()).unwrap_or(""))
        } else {
            ty.to_string()
        };
        out.entry(kind).or_insert(keys);
        if ty == "tick" {
            for o in array_objects(l, "ents") {
                let k = if o.contains("\"visible\"") { "npc" } else { "player" };
                out.entry(k.to_string()).or_insert_with(|| top_keys(o));
                for s in array_objects(o, "st") {
                    out.entry(format!("{k}_st")).or_insert_with(|| top_keys(s));
                }
            }
        }
    }
    out
}

#[test]
fn journal_schema_matches_the_oracle_files() {
    // The oracle journals are not versioned (oracle/README.md): the test is skipped when they are absent.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../oracle");
    let files = [
        "p1/m3_protean_1__default.jsonl",
        "p1/m2_dolls_exhaust__p1_tornado1-1+p1_hand1-0.jsonl",
        "p1/m4_tank_tethers_drainage__default.jsonl",
        "p2/m1_limit_cut__default.jsonl",
        "p2/m3_missiles_enumeration__default.jsonl",
        "p1/phase__default.jsonl",
    ];
    let mut oracle = BTreeMap::new();
    for f in files {
        let Ok(text) = std::fs::read_to_string(root.join(f)) else { continue };
        let lines: Vec<&str> = text.lines().collect();
        for (k, v) in schema_of(&lines) {
            oracle.entry(k).or_insert(v);
        }
    }
    if oracle.is_empty() {
        eprintln!("oracle journals absent: schema comparison skipped");
        return;
    }
    let mut ours = BTreeMap::new();
    let mut d = (*defs(0.0)).clone();
    d.phases[0].pull_offset = 0.0;
    let d = Arc::new(d);
    for mode in [mech("opening"), phase_mode(), mech("rest")] {
        let (j, _, _) = run_journal(d.clone(), config(mode), &mut TestScripts::default());
        let lines: Vec<&str> = j.lines().collect();
        for (k, v) in schema_of(&lines) {
            ours.entry(k).or_insert(v);
        }
    }
    let mut compared = 0;
    for (kind, keys) in &ours {
        if let Some(o) = oracle.get(kind) {
            if kind == "event:rng_draw" || kind == "event:config_read" {
                // Godot-only fields (via, site, callers, stored...) are not produced: ours must be a subsequence.
                let mut it = o.iter();
                for k in keys {
                    assert!(it.any(|x| x == k), "{kind}: {k} missing or out of order in {o:?}");
                }
            } else if kind == "header" && !o.contains(&"draws".to_string()) {
                // schema 1 oracle file: same keys without the schema 2 additions
                let ours1: Vec<String> =
                    keys.iter().filter(|k| !["draws", "rng", "config"].contains(&k.as_str())).cloned().collect();
                assert_eq!(&ours1, o, "key order of {kind} (schema 1)");
            } else {
                assert_eq!(keys, o, "key order of {kind}");
            }
            compared += 1;
        }
    }
    eprintln!("compared {compared} line kinds with the oracle: {:?}", ours.keys().filter(|k| oracle.contains_key(*k)).collect::<Vec<_>>());
    assert!(compared >= 8, "too few common kinds: {compared}");
}

#[test]
fn unknown_selection_is_an_error() {
    let d = defs(0.0);
    let mut s = TestScripts::default();
    assert!(matches!(
        Sim::start(d.clone(), config(mech("nope")), &mut s),
        Err(SimError::UnknownSelection(_))
    ));
    assert!(matches!(
        Sim::start(d, config(RunMode::Phase { phase: "p9".into(), start: "pull".into() }), &mut s),
        Err(SimError::UnknownSelection(_))
    ));
}

#[test]
fn view_projects_the_world() {
    let d = defs(0.0);
    let mut s = TestScripts::default();
    let mut sim = Sim::start(d, config(phase_mode()), &mut s).unwrap();
    // hit1 (1.0 s) fires at tick 61 from a pull start (Clock::entry_lag)
    for _ in 0..62 {
        sim.step(&[], &mut s);
    }
    let v = sim.view();
    assert_eq!(v.players.len(), 8);
    assert_eq!(v.phase_tick, 62);
    assert!(v.npcs.iter().any(|n| n.journal_id == "2C47#0"));
    assert!(!v.telegraphs.is_empty()); // the cone of hit1 (0.6 s life)
    // serializable for the session
    let s = serde_json::to_string(&v).unwrap();
    assert!(s.contains("2C47#0"));
}
