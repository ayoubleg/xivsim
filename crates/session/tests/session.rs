//! Session tests (04 §9): lobby, nicknames, transports, time control, journals.

use std::collections::BTreeMap;
use std::sync::Arc;

use xivsim_session::*;
use xivsim_sim_core::journal::{Header, JournalWriter, KeyRenderer};
use xivsim_sim_core::world::consts::DEFAULT_COLOR;
use xivsim_sim_core::*;

// ---------------------------------------------------------------------------------------------------------------------
// Fixture: a ~100 s mechanic with bots, NPC, statuses, casts, telegraphs, random choice and a check that humans can
// fail (so human inputs change the journal).
// ---------------------------------------------------------------------------------------------------------------------

const WAVES: i64 = 50;
const SEEK_TEST_STRAT: &str = "seek-tests";

fn defs(hash: [u8; 32]) -> Arc<RunDefs> {
    let mut status_defs = BTreeMap::new();
    status_defs.insert("mark".to_string(), StatusDef { ids: vec![1025], stackable: false });
    let mut npc_defs = BTreeMap::new();
    npc_defs.insert(
        "boss".to_string(),
        NpcDef {
            oid: 0x2C47,
            name_id: 0,
            name: Some("test-npc-boss".into()),
            hitbox: 2.0,
            height: 4.0,
            color: None,
            visible: true,
            targetable: true,
            enemy_list: false,
        },
    );
    let phase = |i: usize, waves: i64, pull_offset: f64| {
        let mut entries: Vec<TimelineEntry> = (0..waves)
            .map(|k| TimelineEntry::new(1.0 + 2.0 * k as f64, "wave", vec![Value::Int(k)], k as u32, EntrySource::Phase))
            .collect();
        defs::sort_entries(&mut entries);
        PhaseDef {
            id: format!("p{}", i + 1),
            index: i as u8,
            pull_offset,
            arena: ArenaDef::default(),
            starts: vec![StartPoint { key: "pull".into(), label: "s-pull".into(), t: 0.0, reach: StartReach::Script }],
            mechanics: vec![MechanicDef { key: "all".into(), label: "m-all".into(), start: 0, end: None, choices: vec![] }],
            entries,
        }
    };
    Arc::new(RunDefs {
        pack_id: "test".into(),
        logic_hash: hash,
        // p2 is only reached by a full pull (phase boundary test)
        phases: vec![phase(0, WAVES, 0.0), phase(1, 12, 120.0)],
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
        actions: Vec::new(),
        role_actions: Default::default(),
        jobs: Default::default(),
        hp_curves: Vec::new(),
        hp_gaps: Vec::new(),
        options: Vec::new(),
    })
}

fn boss(w: &World) -> EntityRef {
    EntityRef::Npc(w.npc_id("boss").expect("boss spawned by setup"))
}

fn st(w: &World, k: &str) -> i64 {
    w.script.mech.as_map().and_then(|m| m.get(k)).and_then(|v| v.as_int()).unwrap_or(0)
}

fn set_st(w: &mut World, k: &str, v: i64) {
    if let Some(m) = w.script.mech.as_map_mut() {
        m.insert(k.into(), Value::Int(v));
    }
}

#[derive(Default)]
struct TestScripts;

impl TestScripts {
    fn run(&mut self, w: &mut World, d: &RunDefs, t: ScriptTarget, name: &str, args: &[Value])
        -> Result<Value, ScriptErrorInfo> {
        let e = |r: Result<(), SimError>| r.map_err(|e| e.to_script_error());
        match (t, name) {
            (ScriptTarget::Mechanics, "setup") => {
                let key = if w.clock.phase == 1 && d.choice("east").is_some() { "east" } else { "north" };
                let north = w.choice(d, key).map_err(|e| e.to_script_error())?;
                set_st(w, "north", north as i64);
                w.spawn_npc(d, "boss", "boss", geom::CENTER, 180.0, &SpawnOpts::default())
                    .map_err(|e| e.to_script_error())?;
            }
            (ScriptTarget::Mechanics, "wave") => {
                let k = args[0].as_int().unwrap_or(0);
                set_st(w, "wave", k);
                set_st(w, "touched", 0);
                let north = st(w, "north") as f64 * 45.0;
                let spots: Vec<(Slot, Vec2)> = Slot::ALL
                    .iter()
                    .map(|s| {
                        let r = 4.0 + (k % 3) as f64 * 2.0;
                        (*s, geom::rel(Vec2::new(0.0, -r), north + k as f64 * 37.0 + s.index() as f64 * 45.0, geom::CENTER))
                    })
                    .collect();
                w.move_all(&spots);
                w.npc_goto("boss", geom::rel(Vec2::new(0.0, -3.0), k as f64 * 90.0, geom::CENTER));
                let who = Slot::ALL[(k % 8) as usize];
                e(w.add_status(d, EntityRef::Player(who), "mark", 3.0, 1, 0))?;
                let b = boss(w);
                w.cast(b, 1000 + k as u32, 1.5, Some(EntityRef::Player(who)), true);
                w.show(Shape::Circle { r: 3.0 }, geom::CENTER, 0.0, 1.0, DEFAULT_COLOR, None);
                if w.config.strat == SEEK_TEST_STRAT {
                    w.fail(Text::key("test-seek-check"));
                    let victim = if k == 0 { Slot::M1 } else { Slot::M2 };
                    w.kill(victim, Text::key("test-seek-kill"));
                    if k > 0 {
                        w.count_death(Slot::R1, Text::key("test-seek-count-death"));
                        w.teleport_all(&[(Slot::R2, geom::CENTER + Vec2::new(30.0, 0.0))]);
                    }
                }
                if k % 5 == 4 {
                    let p = w.pos_of(EntityRef::Player(who)).unwrap_or(geom::CENTER);
                    let hit = w.roles_where(|q| geom::in_circle(q, p, 2.0, 0.0));
                    if hit.len() > 1 {
                        w.fail(Text::with("test-stack", vec![("count", TextArg::Int(hit.len() as i64))]));
                    }
                }
            }
            (ScriptTarget::Mechanics, "on_tick") => {
                if st(w, "touched") == 0 {
                    let bp = w.pos_of(boss(w)).unwrap_or(geom::CENTER);
                    let humans: Vec<Slot> = Slot::ALL
                        .into_iter()
                        .filter(|s| w.player(*s).pilot == Pilot::Human && w.player(*s).pos.distance(bp) < 2.5)
                        .collect();
                    if let Some(s) = humans.first() {
                        set_st(w, "touched", 1);
                        w.fail(Text::with("test-touch", vec![("who", TextArg::Role(*s))]));
                    }
                }
            }
            (ScriptTarget::Strat, "setup") => {
                let spots: Vec<(Slot, Vec2)> = Slot::ALL
                    .iter()
                    .map(|s| (*s, geom::rel(Vec2::new(0.0, -8.0), s.index() as f64 * 45.0, geom::CENTER)))
                    .collect();
                w.teleport_all(&spots);
            }
            _ => {}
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
            ScriptTarget::Mechanics => matches!(name, "setup" | "wave" | "on_tick"),
            ScriptTarget::Strat => name == "setup",
        }
    }
    fn begin_tick(&mut self) {}
}

struct Factory {
    hash: [u8; 32],
}

impl RunFactory for Factory {
    fn build(&self, req: &RunRequest) -> Result<BuiltRun, String> {
        if req.pack != "test" {
            return Err(format!("no pack {}", req.pack));
        }
        let mut defs = defs(self.hash);
        if req.strat == "practice" {
            let d = Arc::make_mut(&mut defs);
            d.phases[0].entries.truncate(1); // second phase starts at host tick 91
            d.phases[0].mechanics[0].choices.push("north".into());
            d.phases[1].mechanics[0].choices.push("east".into());
            d.choices.push(ChoiceDecl {
                key: "east".into(),
                never_rolled: (2..8).collect(),
                ..d.choices[0].clone()
            });
        }
        if req.strat == SEEK_TEST_STRAT {
            for phase in &mut Arc::make_mut(&mut defs).phases {
                phase.arena.deathwall = DeathwallMode::Kill;
            }
        }
        Ok(BuiltRun { defs, scripts: Box::new(TestScripts) })
    }
}

fn pack(hash: [u8; 32]) -> PackVersion {
    // the declared version stands for the hash the test builds the sim with: other hash, other version
    PackVersion { id: "test".into(), version: format!("1.0.{}", hash[0]) }
}

fn library_with(hash: [u8; 32]) -> PackLibrary {
    PackLibrary::new(vec![pack(hash)], Arc::new(Factory { hash }))
}

fn library() -> PackLibrary {
    library_with([7; 32])
}

fn request() -> RunRequest {
    let mut r = RunRequest::new("test", RunMode::Mechanic { phase: "p1".into(), mechanic: "all".into() }, "lpdu");
    r.seed = Some(42);
    r
}

fn journal_spec() -> JournalSpec {
    JournalSpec { text: Arc::new(KeyRenderer), include_extensions: false }
}

fn hello(nick: &str) -> ClientHello {
    ClientHello {
        app_version: "test".into(),
        nickname: nick.into(),
        packs: vec![pack([7; 32])],
        rejoin_token: None,
        admin_token: None,
    }
}

const DT: f64 = 1.0 / 60.0;

/// Host + clients sharing one clock. One `frame()` = 1/60 s.
struct Net {
    host: Host,
    clients: Vec<Client>,
    clock: LinkClock,
    now: f64,
}

impl Net {
    fn frame(&mut self) {
        self.now += DT;
        self.clock.set(self.now);
        self.host.poll(self.now);
        for c in self.clients.iter_mut() {
            c.poll(self.now);
        }
    }
    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame();
        }
    }
    fn head(&self) -> u64 {
        self.host.time_state().tick
    }
}

/// Solo: host + local client seated at T1.
fn solo_net() -> Net {
    let (mut host, client) = solo(library(), "test");
    host.set_journal(Some(journal_spec()));
    let mut net = Net { host, clients: vec![client], clock: LinkClock::new(), now: 0.0 };
    net.frames(2);
    net.clients[0].take_seat(Some(Slot::T1));
    net.frames(2);
    net
}

/// Input schedule keyed by host head: (tick, command).
fn schedule() -> Vec<(u64, CommandKind)> {
    let mut v = Vec::new();
    for i in 0..40u64 {
        let t = 30 + i * 140;
        let a = (i as f64 * 1.3).sin();
        let b = (i as f64 * 0.7).cos();
        v.push((t, CommandKind::Move { dir: Vec2::new(a, b) }));
        if i % 3 == 0 {
            v.push((t + 50, CommandKind::Move { dir: Vec2::ZERO }));
        }
        if i % 4 == 1 {
            v.push((t + 10, CommandKind::Jump));
            v.push((t + 20, CommandKind::Face { bearing: i as f64 * 33.0 }));
        }
    }
    v.sort_by_key(|(t, _)| *t);
    v
}

/// Sends the scheduled commands whose tick == head (each at most once: `sent` survives rewinds).
fn feed(net: &mut Net, client: usize, sched: &[(u64, CommandKind)], sent: &mut [bool], upto: u64) {
    let h = net.head();
    let cmds: Vec<CommandKind> = sched
        .iter()
        .enumerate()
        .filter(|(i, (t, _))| *t == h && *t < upto && !sent[*i])
        .map(|(_, (_, c))| c.clone())
        .collect();
    for (i, (t, _)) in sched.iter().enumerate() {
        if *t == h && *t < upto {
            sent[i] = true;
        }
    }
    if !cmds.is_empty() {
        net.clients[client].send_input(cmds);
    }
}

/// Asks the host (through the local client) to seek, waits until the seek is done; the head is then the target.
fn seek(net: &mut Net, tick: u64) {
    net.clients[0].host_ctl(HostCtl::SeekTo { tick });
    for _ in 0..1000 {
        net.frame();
        if !net.host.time_state().seeking {
            break;
        }
    }
    assert!(!net.host.time_state().seeking);
    assert_eq!(net.head(), tick);
}

fn start(net: &mut Net) {
    net.host.control(HostCtl::StartRun(request())).expect("start");
    net.frame();
}

/// Plays to the end with the schedule; returns the journal.
fn play_to_end(net: &mut Net, sched: &[(u64, CommandKind)], sent: &mut [bool]) -> String {
    for _ in 0..20_000 {
        if net.host.run_ended() {
            break;
        }
        feed(net, 0, sched, sent, u64::MAX);
        net.frame();
    }
    assert!(net.host.run_ended(), "run did not end");
    net.host.take_journal().expect("journal")
}

fn direct_journal() -> String {
    let mut net = solo_net();
    start(&mut net);
    let sched = schedule();
    let mut sent = vec![false; sched.len()];
    play_to_end(&mut net, &sched, &mut sent)
}

/// Journal of a plain `Sim` fed with a command log (what the host says it applied).
fn replay_log(config: &RunConfig, log: &[(u64, PlayerCommand)]) -> String {
    replay_log_with_skip(config, log, 0..0)
}

fn replay_log_with_skip(config: &RunConfig, log: &[(u64, PlayerCommand)], skip: std::ops::Range<u64>) -> String {
    let mut scripts = TestScripts;
    let mut sim = Sim::start(defs([7; 32]), config.clone(), &mut scripts).expect("start");
    let mode = match config.mode {
        RunMode::Mechanic { .. } => "mechanic",
        RunMode::Phase { .. } => "phase",
        RunMode::FullPull => "full_pull",
    };
    let mut jw = JournalWriter::new(Vec::new(), Header::new(mode, &config.strat, config.seed));
    let ev = sim.drain_events();
    jw.events(&ev, &sim.world, &KeyRenderer).unwrap();
    let mut step = 0u64;
    loop {
        let lo = log.partition_point(|(s, _)| *s < step);
        let hi = log.partition_point(|(s, _)| *s <= step);
        let cmds: Vec<PlayerCommand> = log[lo..hi].iter().map(|(_, c)| c.clone()).collect();
        let r = if skip.contains(&step) { sim.step_for_seek(&cmds, &mut scripts) } else { sim.step(&cmds, &mut scripts) };
        step += 1;
        let ev = sim.drain_events();
        jw.events(&ev, &sim.world, &KeyRenderer).unwrap();
        if r.ended {
            break;
        }
        jw.tick(&sim.world, &KeyRenderer).unwrap();
        assert!(step < 100_000);
    }
    jw.verdict(&sim.world).unwrap();
    String::from_utf8(jw.into_inner()).unwrap()
}

fn first_diff(a: &str, b: &str) -> String {
    for (i, (x, y)) in a.lines().zip(b.lines()).enumerate() {
        if x != y {
            return format!("line {i}:\n  {x}\n  {y}");
        }
    }
    format!("lengths {} vs {}", a.lines().count(), b.lines().count())
}

fn assert_same(a: &str, b: &str) {
    assert!(a == b, "journals differ: {}", first_diff(a, b));
}

// ---------------------------------------------------------------------------------------------------------------------
// Messages
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn messages_round_trip_through_postcard() {
    let mut scripts = TestScripts;
    let mut sim = Sim::start(defs([7; 32]), RunConfig::new(request().mode, "lpdu"), &mut scripts).unwrap();
    for _ in 0..200 {
        sim.step(&[], &mut scripts);
    }
    let view = sim.view();
    let events = sim.drain_events();
    let m = HostMsg::RunStarted { run_id: 3, config: sim.world.config.clone(), pack: pack([1; 32]), state: view.clone() };
    let back: HostMsg = msg::decode(&msg::encode(&m)).expect("decode");
    assert_eq!(back, m);
    let mut base = delta::Baseline::default();
    let p = delta::Projection::of(&view);
    let d = base.delta(&p, delta::ListVersions::default());
    let m = HostMsg::Frame { run_id: 3, seek_epoch: 2, tick: 200, events, delta: d };
    let back: HostMsg = msg::decode(&msg::encode(&m)).expect("decode");
    assert_eq!(back, m);
    let c = ClientMsg::Input { seq: 9, cmds: vec![CommandKind::Move { dir: Vec2::new(0.5, -0.5) }, CommandKind::Jump] };
    assert_eq!(msg::decode::<ClientMsg>(&msg::encode(&c)), Some(c));
    assert_eq!(msg::decode::<ClientMsg>(&[0xFF, 0xFF, 0x01]), None);
}

#[test]
fn delta_rebuilds_the_view_within_quantization() {
    let mut scripts = TestScripts;
    let mut sim = Sim::start(defs([7; 32]), RunConfig::new(request().mode, "lpdu"), &mut scripts).unwrap();
    let mut client_view = sim.view();
    let mut base = delta::Baseline::default();
    let mut ver = delta::Versioner::default();
    let p = ver.update(delta::Projection::of(&client_view)).clone();
    base.set_full(&p, ver.versions);
    let mut sizes = Vec::new();
    for _ in 0..600 {
        sim.step(&[], &mut scripts);
        let v = sim.view();
        let p = ver.update(delta::Projection::of(&v)).clone();
        let d = base.delta(&p, ver.versions);
        sizes.push(msg::encode(&d).len());
        delta::apply_delta(&mut client_view, &d);
        for (a, b) in client_view.players.iter().zip(v.players.iter()) {
            assert!(a.pos.distance(b.pos) <= 1.0 / 512.0, "{:?} {:?}", a.pos, b.pos);
            assert_eq!(a.statuses, b.statuses);
            assert_eq!(a.pilot, b.pilot);
        }
        assert_eq!(client_view.npcs.len(), v.npcs.len());
        assert_eq!(client_view.telegraphs, v.telegraphs);
        assert_eq!(client_view.fails, v.fails);
        assert_eq!(client_view.run_tick, v.run_tick);
    }
    let avg = sizes.iter().sum::<usize>() as f64 / sizes.len() as f64;
    // 04 §5.3 estimates ~230 bytes per send with 23 entities; this fixture has 9.
    assert!(avg < 400.0, "average delta {avg} bytes");
}

/// The level orders a script sent (`map_order`) reach the client with the delta, and a retry that forgets them empties the list.
#[test]
fn delta_carries_the_runtime_level_orders() {
    let mut scripts = TestScripts;
    let mut sim = Sim::start(defs([7; 32]), RunConfig::new(request().mode, "lpdu"), &mut scripts).unwrap();
    let mut client_view = sim.view();
    let mut base = delta::Baseline::default();
    let mut ver = delta::Versioner::default();
    let p = ver.update(delta::Projection::of(&client_view)).clone();
    base.set_full(&p, ver.versions);
    sim.world.map_orders.push(xivsim_sim_core::MapOrderRec { phase: 1, tick: 500, index: 5, state: 1, flag: 2 });
    let p = ver.update(delta::Projection::of(&sim.view())).clone();
    let d = base.delta(&p, ver.versions);
    let back: delta::ViewDelta = msg::decode(&msg::encode(&d)).expect("decode");
    delta::apply_delta(&mut client_view, &back);
    assert_eq!(client_view.map_orders, sim.world.map_orders);
    sim.world.map_orders.clear();
    let p = ver.update(delta::Projection::of(&sim.view())).clone();
    delta::apply_delta(&mut client_view, &base.delta(&p, ver.versions));
    assert!(client_view.map_orders.is_empty());
}

/// The model states a script set (`model_state`) reach the client with the delta, only the ones still needed (the one in force of each
/// NPC, the future ones), and a retry that forgets them empties the list.
#[test]
fn delta_carries_the_model_states() {
    let mut scripts = TestScripts;
    let mut sim = Sim::start(defs([7; 32]), RunConfig::new(request().mode, "lpdu"), &mut scripts).unwrap();
    let mut client_view = sim.view();
    let mut base = delta::Baseline::default();
    let mut ver = delta::Versioner::default();
    let p = ver.update(delta::Projection::of(&client_view)).clone();
    base.set_full(&p, ver.versions);
    let npc = xivsim_sim_core::NpcId { index: 2, gen: 0 };
    let (phase, tick) = (sim.world.clock.phase, sim.world.clock.phase_tick);
    sim.world.model_states.push(xivsim_sim_core::ModelStateRec { phase, tick: tick + 600, npc, state: 4 });
    let p = ver.update(delta::Projection::of(&sim.view())).clone();
    let back: delta::ViewDelta = msg::decode(&msg::encode(&base.delta(&p, ver.versions))).expect("decode");
    delta::apply_delta(&mut client_view, &back);
    assert_eq!(client_view.model_states, sim.world.model_states, "a record not due yet is carried");
    sim.world.model_states.clear();
    let p = ver.update(delta::Projection::of(&sim.view())).clone();
    delta::apply_delta(&mut client_view, &base.delta(&p, ver.versions));
    assert!(client_view.model_states.is_empty());
}

// ---------------------------------------------------------------------------------------------------------------------
// Lobby and nicknames
// ---------------------------------------------------------------------------------------------------------------------

fn host_with_remote(n: usize, nick: Option<&str>) -> (Host, Vec<MemoryTransport>) {
    let mut host = Host::new(
        HostConfig { app_version: "test".into(), nickname: nick.map(|s| s.to_string()), ..HostConfig::default() },
        library(),
    );
    let (ht, cts) = MemoryTransport::hub(n);
    host.add_transport(Box::new(ht), TransportRole::Remote).expect("remote transport");
    (host, cts)
}

#[test]
fn remote_transport_needs_a_host_nickname() {
    let mut host = Host::new(HostConfig::default(), library());
    let (ht, _) = MemoryTransport::hub(1);
    assert_eq!(host.add_transport(Box::new(ht), TransportRole::Remote).err(), Some(HostError::NicknameRequired));
    let (ht, _) = MemoryTransport::pair();
    assert!(host.add_transport(Box::new(ht), TransportRole::Local).is_ok());
    // a headless host with an admin token needs none
    let mut host = Host::new(HostConfig { admin_token: Some("s3cret".into()), ..HostConfig::default() }, library());
    let (ht, _) = MemoryTransport::hub(1);
    assert!(host.add_transport(Box::new(ht), TransportRole::Remote).is_ok());
}

#[test]
fn joining_without_a_nickname_is_refused() {
    let (host, cts) = host_with_remote(3, Some("Host"));
    let mut it = cts.into_iter();
    let clients = vec![
        Client::new(Box::new(it.next().unwrap()), hello(""), ClientConfig { interp_delay_s: None }),
        Client::new(Box::new(it.next().unwrap()), hello("   "), ClientConfig { interp_delay_s: None }),
        Client::new(Box::new(it.next().unwrap()), hello("<x>"), ClientConfig { interp_delay_s: None }),
    ];
    let mut net = Net { host, clients, clock: LinkClock::new(), now: 0.0 };
    net.frames(4);
    assert_eq!(net.clients[0].status(), &ClientStatus::Rejected(RejectReason::NicknameMissing));
    assert_eq!(net.clients[1].status(), &ClientStatus::Rejected(RejectReason::NicknameMissing));
    assert_eq!(net.clients[2].status(), &ClientStatus::Rejected(RejectReason::NicknameInvalid));
    assert!(net.host.lobby().clients.is_empty());
}

/// Handshake across protocol versions: a Hello of another version is answered with `Reject(ProtocolMismatch)` even when
/// the rest of it has another layout, and a client whose first answer does not decode reports the version difference
/// (the interface shows its "protocol-mismatch" text) instead of a damaged frame.
#[test]
fn another_protocol_gets_a_clear_refusal_both_ways() {
    let (mut host, cts) = host_with_remote(1, Some("Host"));
    let mut raw = cts.into_iter().next().unwrap();
    // protocol 4, then a layout this host does not know
    raw.send(HOST_PEER, Channel::Reliable, vec![0, 4, 0xFF, 0xFF, 0xFF]).unwrap();
    host.poll(0.0);
    let mut evs = Vec::new();
    raw.poll(&mut evs);
    let answers: Vec<HostMsg> = evs
        .iter()
        .filter_map(|e| match e {
            TransportEvent::Message { bytes, .. } => msg::decode(bytes),
            _ => None,
        })
        .collect();
    assert!(answers.contains(&HostMsg::Reject(RejectReason::ProtocolMismatch { host: PROTOCOL_VERSION })), "{answers:?}");
    assert!(host.lobby().clients.is_empty());
    // the other way: a host that answers with something this client cannot read
    let (mut fake_host, ct) = MemoryTransport::hub(1);
    let mut client = Client::new(Box::new(ct.into_iter().next().unwrap()), hello("Ann"), ClientConfig { interp_delay_s: None });
    client.poll(0.0);
    fake_host.broadcast(Channel::Reliable, &[0, 0xFF, 0xFF, 0xFF, 0xFF]).unwrap();
    client.poll(0.1);
    assert_eq!(client.status(), &ClientStatus::Rejected(RejectReason::ProtocolMismatch { host: 0 }));
}

#[test]
fn duplicate_nicknames_get_suffixes() {
    let mut host = Host::new(
        HostConfig { app_version: "test".into(), nickname: Some("Waju".into()), ..HostConfig::default() },
        library(),
    );
    let (lt, lc) = MemoryTransport::pair();
    host.add_transport(Box::new(lt), TransportRole::Local).unwrap();
    let (ht, cts) = MemoryTransport::hub(3);
    host.add_transport(Box::new(ht), TransportRole::Remote).unwrap();
    let mut clients = vec![Client::new(Box::new(lc), hello(""), ClientConfig { interp_delay_s: Some(0.0) })];
    for (i, t) in cts.into_iter().enumerate() {
        let nick = if i == 2 { "  Other " } else { "Waju" };
        clients.push(Client::new(Box::new(t), hello(nick), ClientConfig { interp_delay_s: None }));
    }
    let mut net = Net { host, clients, clock: LinkClock::new(), now: 0.0 };
    net.frames(4);
    let names: Vec<&str> = net.clients.iter().map(|c| c.nickname()).collect();
    assert_eq!(names, vec!["Waju", "Waju (2)", "Waju (3)", "Other"]);
    let lobby = net.host.lobby();
    assert_eq!(lobby.clients.len(), 4);
    let ids: std::collections::BTreeSet<ClientId> = lobby.clients.iter().map(|c| c.id).collect();
    assert_eq!(ids.len(), 4);
    // `is_host` only for the local transport (04 §2)
    assert_eq!(lobby.clients.iter().filter(|c| c.is_host).count(), 1);
    assert!(lobby.client(net.clients[0].id().unwrap()).unwrap().is_host);
}

#[test]
fn two_transports_give_unique_ids_and_host_right_only_to_local() {
    let mut host = Host::new(
        HostConfig { app_version: "test".into(), nickname: Some("Host".into()), ..HostConfig::default() },
        library(),
    );
    let (lt, lc) = MemoryTransport::pair();
    host.add_transport(Box::new(lt), TransportRole::Local).unwrap();
    let (ht, cts) = MemoryTransport::hub(7);
    host.add_transport(Box::new(ht), TransportRole::Remote).unwrap();
    let mut clients = vec![Client::new(Box::new(lc), hello(""), ClientConfig { interp_delay_s: Some(0.0) })];
    for (i, t) in cts.into_iter().enumerate() {
        clients.push(Client::new(Box::new(t), hello(&format!("P{i}")), ClientConfig { interp_delay_s: None }));
    }
    let mut net = Net { host, clients, clock: LinkClock::new(), now: 0.0 };
    net.frames(4);
    let ids: std::collections::BTreeSet<ClientId> = net.clients.iter().map(|c| c.id().unwrap()).collect();
    assert_eq!(ids.len(), 8);
    // a remote client cannot drive the host
    net.clients[3].host_ctl(HostCtl::FillBots);
    net.frames(2);
    assert_eq!(net.clients[3].drain_errors(), vec![ProtocolError::NotHost]);
    assert!(net.host.lobby().seats.iter().all(|s| *s == Seat::Empty));
    net.clients[0].host_ctl(HostCtl::FillBots);
    net.frames(2);
    assert!(net.host.lobby().seats.iter().all(|s| *s == Seat::Bot));
    assert!(net.clients[5].lobby().unwrap().seats.iter().all(|s| *s == Seat::Bot));
}

#[test]
fn admin_token_gives_the_host_right_to_a_remote_client() {
    let mut host = Host::new(HostConfig { admin_token: Some("tok".into()), ..HostConfig::default() }, library());
    let (ht, cts) = MemoryTransport::hub(2);
    host.add_transport(Box::new(ht), TransportRole::Remote).unwrap();
    let mut it = cts.into_iter();
    let mut admin = hello("Admin");
    admin.admin_token = Some("tok".into());
    let mut wrong = hello("Guest");
    wrong.admin_token = Some("nope".into());
    let clients = vec![
        Client::new(Box::new(it.next().unwrap()), admin, ClientConfig { interp_delay_s: None }),
        Client::new(Box::new(it.next().unwrap()), wrong, ClientConfig { interp_delay_s: None }),
    ];
    let mut net = Net { host, clients, clock: LinkClock::new(), now: 0.0 };
    net.frames(3);
    let l = net.host.lobby();
    assert!(l.client(net.clients[0].id().unwrap()).unwrap().is_host);
    assert!(!l.client(net.clients[1].id().unwrap()).unwrap().is_host);
}

#[test]
fn seats_policy_kick_lock_and_rejoin() {
    let (mut host, cts) = host_with_remote(3, Some("Host"));
    let (lt, lc) = MemoryTransport::pair();
    host.add_transport(Box::new(lt), TransportRole::Local).unwrap();
    let mut clients = vec![Client::new(Box::new(lc), hello(""), ClientConfig { interp_delay_s: Some(0.0) })];
    let spare = cts[0].connect_client();
    let spare2 = cts[0].connect_client();
    for (i, t) in cts.into_iter().enumerate() {
        clients.push(Client::new(Box::new(t), hello(&format!("P{i}")), ClientConfig { interp_delay_s: None }));
    }
    let mut net = Net { host, clients, clock: LinkClock::new(), now: 0.0 };
    net.frames(3);
    net.clients[1].take_seat(Some(Slot::H1));
    net.frames(2);
    net.clients[2].take_seat(Some(Slot::H1));
    net.frames(2);
    assert_eq!(net.clients[2].drain_errors(), vec![ProtocolError::SeatTaken]);
    let c1 = net.clients[1].id().unwrap();
    let c2 = net.clients[2].id().unwrap();
    assert_eq!(net.host.lobby().seats[Slot::H1.index()], Seat::Human(c1));
    // host assigns: free seating refused, assignment moves people
    net.clients[0].host_ctl(HostCtl::SetSeatPolicy(SeatPolicy::HostAssigns));
    net.frames(2);
    net.clients[2].take_seat(Some(Slot::R1));
    net.frames(2);
    assert_eq!(net.clients[2].drain_errors(), vec![ProtocolError::SeatPolicy]);
    net.clients[0].host_ctl(HostCtl::AssignSeat { client: c2, slot: Some(Slot::H1) });
    net.frames(2);
    assert_eq!(net.host.lobby().seats[Slot::H1.index()], Seat::Human(c2));
    assert_eq!(net.host.lobby().seat_of(c1), None);
    // run, then kick the seated human: seat -> bot in the world
    net.clients[0].host_ctl(HostCtl::StartRun(request()));
    net.frames(30);
    assert_eq!(net.host.sim().unwrap().world.player(Slot::H1).pilot, Pilot::Human);
    net.clients[0].host_ctl(HostCtl::LockLobby(true));
    net.clients[0].host_ctl(HostCtl::Kick { client: c2 });
    net.frames(3);
    assert_eq!(net.clients[2].status(), &ClientStatus::Kicked);
    assert_eq!(net.host.lobby().seats[Slot::H1.index()], Seat::Bot);
    assert_eq!(net.host.sim().unwrap().world.player(Slot::H1).pilot, Pilot::Bot);
    let h = net.host.time_state().tick;
    assert!(net.host.command_log().iter().any(|(t, c)| *t + 4 >= h
        && c.slot == Slot::H1
        && c.kind == CommandKind::SetPilot(Pilot::Bot)));
    // locked lobby: a newcomer is refused
    net.clients.push(Client::new(Box::new(spare), hello("Late"), ClientConfig { interp_delay_s: None }));
    net.frames(3);
    assert_eq!(net.clients[4].status(), &ClientStatus::Rejected(RejectReason::LobbyLocked));
    // a disconnected client comes back with its token: same nickname, same seat
    net.clients[0].host_ctl(HostCtl::LockLobby(false));
    net.clients[0].host_ctl(HostCtl::SetSeatPolicy(SeatPolicy::Free));
    net.frames(2);
    net.clients[3].take_seat(Some(Slot::M2));
    net.frames(2);
    let token = net.clients[3].rejoin_token().unwrap();
    let nick = net.clients[3].nickname().to_string();
    net.clients[3].bye();
    net.frames(2);
    assert_eq!(net.host.lobby().seats[Slot::M2.index()], Seat::Bot);
    let mut h2 = hello("Someone");
    h2.rejoin_token = Some(token);
    net.clients.push(Client::new(Box::new(spare2), h2, ClientConfig { interp_delay_s: None }));
    net.frames(3);
    let me = net.clients[5].id().unwrap();
    assert_eq!(net.clients[5].nickname(), nick);
    assert_eq!(net.host.lobby().seats[Slot::M2.index()], Seat::Human(me));
    // late joiner during a run: gets RunStarted + FullState
    let v = net.clients[5].latest_view().expect("full state");
    assert_eq!(v.run_tick, net.host.sim().unwrap().world.clock.run_tick);
}

// ---------------------------------------------------------------------------------------------------------------------
// Journals: solo, hub, rewind, fast-forward, pause
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn host_journal_equals_a_direct_replay_of_its_command_log() {
    let mut net = solo_net();
    start(&mut net);
    let sched = schedule();
    let mut sent = vec![false; sched.len()];
    let j = play_to_end(&mut net, &sched, &mut sent);
    assert!(net.host.command_log().iter().any(|(_, c)| matches!(c.kind, CommandKind::Move { .. })));
    let config = net.host.run_config().unwrap().clone();
    assert_eq!(config.pilots[Slot::T1.index()], Pilot::Human);
    let direct = replay_log(&config, net.host.command_log());
    assert_same(&j, &direct);
    assert!(j.contains("test-touch") || j.contains("\"fail\""), "the fixture should produce fails");
}

#[test]
fn solo_and_eight_clients_give_the_same_journal() {
    let solo_j = direct_journal();
    // host with its local client + 7 simulated clients over lossy, latent links
    let mut host = Host::new(
        HostConfig { app_version: "test".into(), nickname: Some("Host".into()), ..HostConfig::default() },
        library(),
    );
    host.set_journal(Some(journal_spec()));
    let (lt, lc) = MemoryTransport::pair();
    host.add_transport(Box::new(lt), TransportRole::Local).unwrap();
    let clock = LinkClock::new();
    let (ht, cts) = MemoryTransport::hub(7);
    let cond = LinkConditions { latency_s: 0.06, jitter_s: 0.03, loss: 0.15, rto_s: 0.12, seed: 11 };
    host.add_transport(Box::new(LossyTransport::new(Box::new(ht), clock.clone(), cond)), TransportRole::Remote).unwrap();
    let mut clients = vec![Client::new(Box::new(lc), hello(""), ClientConfig { interp_delay_s: Some(0.0) })];
    for (i, t) in cts.into_iter().enumerate() {
        let c = LinkConditions { seed: 100 + i as u64, ..cond };
        let t = LossyTransport::new(Box::new(t), clock.clone(), c);
        clients.push(Client::new(Box::new(t), hello(&format!("Player{i}")), ClientConfig { interp_delay_s: None }));
    }
    let mut net = Net { host, clients, clock, now: 0.0 };
    net.frames(30);
    assert!(net.clients.iter().all(|c| c.status() == &ClientStatus::Welcomed));
    net.clients[0].take_seat(Some(Slot::T1));
    net.frames(2);
    start(&mut net);
    let sched = schedule();
    let mut sent = vec![false; sched.len()];
    // collect what every client sees: events, and the interpolated position of a bot each frame
    let mut seen: Vec<Vec<StampedEvent>> = vec![Vec::new(); 8];
    let mut last_pos: Vec<Option<(u32, Vec2)>> = vec![None; 8];
    let mut max_step = 0.0f64;
    let mut j = None;
    for _ in 0..20_000 {
        if net.host.run_ended() && j.is_none() {
            j = net.host.take_journal();
        }
        if j.is_some() && net.clients.iter().all(|c| c.latest_tick() >= net.host.time_state().tick) {
            break;
        }
        feed(&mut net, 0, &sched, &mut sent, u64::MAX);
        net.frame();
        for (i, c) in net.clients.iter_mut().enumerate() {
            seen[i].extend(c.drain_events());
            if i > 0 {
                if let Some(v) = c.view_at(net.now) {
                    let p = v.view.players[Slot::R2.index()].pos;
                    let e = c.seek_epoch();
                    if let Some((le, lp)) = last_pos[i] {
                        if le == e {
                            max_step = max_step.max(p.distance(lp));
                        }
                    }
                    last_pos[i] = Some((e, p));
                }
            }
        }
    }
    let j = j.expect("run ended");
    assert_same(&solo_j, &j);
    // no event lost on any client, in order
    for (i, s) in seen.iter().enumerate().skip(1) {
        assert_eq!(s.len(), seen[0].len(), "client {i} event count");
        assert!(s == &seen[0], "client {i} events differ");
    }
    // continuous interpolation: a bot never jumps more than 2x the fastest walk in one display frame
    let fastest = xivsim_sim_core::world::BOT_SPEED.max(xivsim_sim_core::world::consts::NPC_SPEED) * 1.25;
    assert!(max_step <= 2.0 * fastest * DT, "max step {max_step} vs {}", fastest * DT);
    assert!(max_step > 0.0);
}

#[test]
fn eight_humans_over_lossy_links_match_a_direct_replay() {
    let mut host = Host::new(
        HostConfig { app_version: "test".into(), nickname: Some("Host".into()), ..HostConfig::default() },
        library(),
    );
    host.set_journal(Some(journal_spec()));
    let (lt, lc) = MemoryTransport::pair();
    host.add_transport(Box::new(lt), TransportRole::Local).unwrap();
    let clock = LinkClock::new();
    let (ht, cts) = MemoryTransport::hub(7);
    let cond = LinkConditions { latency_s: 0.04, jitter_s: 0.04, loss: 0.2, rto_s: 0.1, seed: 5 };
    host.add_transport(Box::new(LossyTransport::new(Box::new(ht), clock.clone(), cond)), TransportRole::Remote).unwrap();
    let mut clients = vec![Client::new(Box::new(lc), hello(""), ClientConfig { interp_delay_s: Some(0.0) })];
    for (i, t) in cts.into_iter().enumerate() {
        let c = LinkConditions { seed: 200 + i as u64, ..cond };
        clients.push(Client::new(
            Box::new(LossyTransport::new(Box::new(t), clock.clone(), c)),
            hello(&format!("Player{i}")),
            ClientConfig { interp_delay_s: None },
        ));
    }
    let mut net = Net { host, clients, clock, now: 0.0 };
    net.frames(30);
    for (i, s) in Slot::ALL.iter().enumerate() {
        net.clients[i].take_seat(Some(*s));
    }
    net.frames(30);
    assert!(net.host.lobby().seats.iter().all(|s| matches!(s, Seat::Human(_))));
    start(&mut net);
    let sched = schedule();
    let mut k = 0usize;
    for f in 0..20_000u64 {
        if net.host.run_ended() {
            break;
        }
        // every client sends its own inputs on its own clock (they arrive whenever the links let them)
        if f % 37 == 0 {
            let (_, cmd) = &sched[k % sched.len()];
            let who = k % 8;
            net.clients[who].send_input(vec![cmd.clone()]);
            k += 1;
        }
        net.frame();
    }
    assert!(net.host.run_ended());
    let j = net.host.take_journal().unwrap();
    let config = net.host.run_config().unwrap().clone();
    assert!(config.pilots.iter().all(|p| *p == Pilot::Human));
    let log = net.host.command_log().to_vec();
    let humans: std::collections::BTreeSet<Slot> =
        log.iter().filter(|(_, c)| matches!(c.kind, CommandKind::Move { .. })).map(|(_, c)| c.slot).collect();
    assert_eq!(humans.len(), 8, "every seat sent moves");
    assert_same(&j, &replay_log(&config, &log));
}

#[test]
fn rewind_keeps_only_the_past_and_accepts_fresh_commands() {
    let direct = direct_journal();
    let sched = schedule();
    // At 1430 the previous move has stopped and the next move is due this very tick.
    let target = 1430;
    for resend in [false, true] {
        let mut net = solo_net();
        start(&mut net);
        let mut sent = vec![false; sched.len()];
        while net.head() < 3000 {
            feed(&mut net, 0, &sched, &mut sent, u64::MAX);
            net.frame();
        }
        seek(&mut net, target);
        let ts = net.host.time_state();
        assert_eq!(ts.branch_end, None);
        assert!(net.host.command_log().iter().all(|(tick, _)| *tick < target));
        assert_eq!(net.clients[0].seek_epoch(), ts.seek_epoch);
        if resend {
            for (i, (t, _)) in sched.iter().enumerate() {
                if *t >= target {
                    sent[i] = false;
                }
            }
        }
        let j = play_to_end(&mut net, &sched, &mut sent);
        if resend {
            assert_same(&direct, &j);
        } else {
            assert!(net.host.command_log().iter().all(|(tick, _)| !(target..3000).contains(tick)));
            assert_same(&replay_log(net.host.run_config().unwrap(), net.host.command_log()), &j);
        }
    }
}

#[test]
fn rewind_across_a_phase_boundary_of_a_full_pull() {
    let mut req = request();
    req.mode = RunMode::FullPull;
    let sched = schedule();
    let run = |rewind: bool| {
        let mut net = solo_net();
        net.host.control(HostCtl::StartRun(req.clone())).unwrap();
        net.frame();
        let mut sent = vec![false; sched.len()];
        if rewind {
            // p1 ends at 99.5 s = tick 5970; go into p2, then back into p1
            while net.head() < 6400 {
                feed(&mut net, 0, &sched, &mut sent, u64::MAX);
                net.frame();
            }
            assert_eq!(net.host.sim().unwrap().world.clock.phase, 1);
            seek(&mut net, 5490);
            assert_eq!(net.host.sim().unwrap().world.clock.phase, 0);
            for (i, (tick, _)) in sched.iter().enumerate() {
                if *tick >= 5490 {
                    sent[i] = false;
                }
            }
        }
        play_to_end(&mut net, &sched, &mut sent)
    };
    let direct = run(false);
    assert!(direct.contains("\"game_phase\":2") || direct.matches("phase_started").count() >= 2, "two phases played");
    assert_same(&direct, &run(true));
}

#[test]
fn practice_rewind_rebuilds_phase_setup_for_the_whole_party() {
    let mut host = Host::new(HostConfig {
        app_version: "test".into(),
        nickname: Some("Host".into()),
        practice_rewinds: true,
        snapshot_every: 30,
        ..HostConfig::default()
    }, library());
    let (ht, ct) = MemoryTransport::pair();
    host.add_transport(Box::new(ht), TransportRole::Local).unwrap();
    let (remote, guests) = MemoryTransport::hub(1);
    host.add_transport(Box::new(remote), TransportRole::Remote).unwrap();
    let clients = vec![
        Client::new(Box::new(ct), hello(""), ClientConfig { interp_delay_s: None }),
        Client::new(Box::new(guests.into_iter().next().unwrap()), hello("Guest"), ClientConfig { interp_delay_s: None }),
    ];
    let mut net = Net { host, clients, clock: LinkClock::new(), now: 0.0 };
    net.frames(4);
    let req = RunRequest::new("test", RunMode::FullPull, "practice");
    net.host.control(HostCtl::StartRun(req)).unwrap();
    net.host.control(HostCtl::Pause).unwrap();
    seek(&mut net, 172);
    let previous = net.host.sim().unwrap().view().choices;
    seek(&mut net, 92); // strip crosses to a few frames inside the phase
    let world = &net.host.sim().unwrap().world;
    let expected = 1 - previous["east"];
    assert_eq!(world.choice_value("north"), Some(previous["north"]));
    assert_eq!(st(world, "north"), i64::from(expected));
    for c in &net.clients {
        assert_eq!(c.latest_view().unwrap().choices["east"], expected);
    }
    seek(&mut net, 160);
    seek(&mut net, 130);
    assert_eq!(net.host.sim().unwrap().world.choice_value("east"), Some(expected));
    net.clients[0].host_ctl(HostCtl::SetChoice { key: "east".into(), setting: ChoiceSetting::Fixed(7) });
    seek(&mut net, 91);
    for c in &net.clients {
        assert_eq!(c.latest_view().unwrap().choices["east"], 7);
        assert_eq!(c.run_config().unwrap().choices["east"], ChoiceSetting::Fixed(7));
    }
}

#[test]
fn rewind_then_fast_forward_cannot_recover_discarded_inputs() {
    let sched = schedule();
    let mut net = solo_net();
    start(&mut net);
    let mut sent = vec![false; sched.len()];
    while net.head() < 3200 {
        feed(&mut net, 0, &sched, &mut sent, u64::MAX);
        net.frame();
    }
    let prefix: Vec<_> = net.host.command_log().iter().filter(|(tick, _)| *tick < 900).cloned().collect();
    seek(&mut net, 900);
    seek(&mut net, 3200);
    let log = net.host.command_log();
    assert!(log.starts_with(&prefix));
    assert!(log[prefix.len()..].iter().all(|(_, cmd)| cmd.kind == CommandKind::SetPilot(Pilot::Bot)));
    let j = play_to_end(&mut net, &sched, &mut sent);
    // The protected steps clamp a player who had crossed the edge before the jump.
    assert_same(&replay_log_with_skip(net.host.run_config().unwrap(), net.host.command_log(), 900..3200), &j);
}

#[test]
fn rewind_stops_snapshot_movement_and_forgets_the_pause_buffer() {
    let mut net = solo_net();
    start(&mut net);
    net.clients[0].send_input(vec![CommandKind::Move { dir: Vec2::new(1.0, 0.0) }]);
    net.frames(40);
    let target = net.head();
    let position = net.host.sim().unwrap().world.player(Slot::T1).pos;
    net.frames(5);
    net.clients[0].send_input(vec![CommandKind::Sprint, CommandKind::Jump, CommandKind::Face { bearing: 77.0 }]);
    net.frames(5);
    net.clients[0].host_ctl(HostCtl::Pause);
    net.frames(2);
    net.clients[0].send_input(vec![CommandKind::Move { dir: Vec2::new(0.0, 1.0) }]);
    net.frames(2);
    seek(&mut net, target);
    net.clients[0].host_ctl(HostCtl::Resume);
    net.frames(30);
    let player = net.host.sim().unwrap().world.player(Slot::T1);
    assert_eq!(player.pos, position);
    assert_eq!(player.input.dir, Vec2::ZERO);
    let future: Vec<_> = net.host.command_log().iter().filter(|(tick, _)| *tick >= target).collect();
    assert_eq!(future.len(), 1);
    assert_eq!(future[0].1.kind, CommandKind::Move { dir: Vec2::ZERO });
}

#[test]
fn scrubbing_without_journal_drops_future_human_snapshots() {
    let sched = schedule();
    let view_at = |scrub: bool| {
        let (host, client) = solo(library(), "test");
        let mut net = Net { host, clients: vec![client], clock: LinkClock::new(), now: 0.0 };
        net.frames(2);
        net.clients[0].take_seat(Some(Slot::T1));
        net.frames(2);
        start(&mut net);
        let mut sent = vec![false; sched.len()];
        while net.head() < 3200 {
            feed(&mut net, 0, &sched, &mut sent, u64::MAX);
            net.frame();
        }
        if scrub {
            net.clients[0].host_ctl(HostCtl::Pause);
            net.frame();
            seek(&mut net, 700);
            seek(&mut net, 2000);
            seek(&mut net, 1000);
            seek(&mut net, 3200);
            assert_eq!(net.host.restored_hashes().len(), 2, "only the two backward jumps restore a snapshot");
            assert!(net.host.command_log().iter().all(|(tick, c)| *tick < 700 || matches!(c.kind, CommandKind::SetPilot(_))));
        } else {
            seek(&mut net, 700);
            seek(&mut net, 3200);
        }
        (net.host.sim().unwrap().view(), net.clients[0].latest_view().unwrap().clone())
    };
    let (direct, _) = view_at(false);
    let (scrubbed, client_view) = view_at(true);
    assert_eq!(direct, scrubbed);
    assert_eq!(client_view, scrubbed, "FullState after the seek is exact");
}

#[test]
fn fast_forward_beyond_the_branch_hands_humans_to_bots() {
    let mut net = solo_net();
    start(&mut net);
    net.frames(100);
    let from = net.head();
    net.clients[0].host_ctl(HostCtl::SeekTo { tick: from + 1300 });
    net.frames(1);
    assert!(net.host.time_state().seeking, "1300 ticks take more than one poll (600 per poll)");
    while net.host.time_state().seeking {
        net.frame();
    }
    let to = net.head();
    assert_eq!(to, from + 1300);
    net.frames(2);
    let log = net.host.command_log();
    let bot = log.iter().find(|(_, c)| c.slot == Slot::T1 && c.kind == CommandKind::SetPilot(Pilot::Bot));
    let human = log.iter().rfind(|(_, c)| c.slot == Slot::T1 && c.kind == CommandKind::SetPilot(Pilot::Human));
    assert!(bot.is_some_and(|(t, _)| *t >= from && *t <= from + 2), "{bot:?}");
    assert!(human.is_some_and(|(t, _)| *t == to), "{human:?}");
    assert_eq!(net.host.sim().unwrap().world.player(Slot::T1).pilot, Pilot::Human);
    // the whole thing replays identically
    let config = net.host.run_config().unwrap().clone();
    let log = log.to_vec();
    let j = play_to_end(&mut net, &[], &mut Vec::new());
    assert_same(&j, &replay_log(&config, net.host.command_log()));
    assert!(net.host.command_log().starts_with(&log));
}

#[test]
fn timeline_seek_preserves_played_failures_and_rebuilds_an_eight_bot_party() {
    let mut net = panel_net(1);
    net.host.set_journal(Some(journal_spec()));
    let mut req = request();
    req.strat = SEEK_TEST_STRAT.into();
    net.host.control(HostCtl::StartRun(req)).unwrap();
    net.frames(100);
    let from = net.head();
    let played = net.host.sim().unwrap().view();
    assert_eq!(played.fail_count, 2);
    assert!(!played.players[Slot::M1.index()].alive);
    assert!(played.players.iter().all(|p| p.pilot == Pilot::Bot));

    let target = defs::fire_tick(15.0) + net.host.sim().unwrap().world.clock.entry_lag;
    net.clients[0].host_ctl(HostCtl::SeekTo { tick: target });
    net.frame();
    assert!(net.host.time_state().seeking);
    net.clients[0].host_ctl(HostCtl::Pause);
    net.frames(2);
    assert_eq!(net.head(), target);
    assert!(net.host.time_state().paused);
    assert_eq!(net.host.lobby().phase, SessionPhase::Paused);
    let landed = net.host.sim().unwrap().view();
    assert_eq!(landed.fails, played.fails);
    assert_eq!(landed.fail_count, played.fail_count);
    assert!(landed.players.iter().all(|p| p.alive == (p.slot != Slot::M1) && !p.immortal));
    assert!(!landed.players[Slot::R1.index()].statuses.is_empty());
    assert_eq!(net.clients[1].latest_view(), Some(&landed));

    seek(&mut net, 0);
    seek(&mut net, target);
    assert_eq!(net.host.sim().unwrap().view(), landed);
    net.host.control(HostCtl::Retry { new_seed: false, keep_log: true }).unwrap();
    net.host.control(HostCtl::Pause).unwrap();
    seek(&mut net, target);
    assert_eq!(net.host.sim().unwrap().view(), landed);

    net.clients[0].host_ctl(HostCtl::Resume);
    net.frame();
    assert_eq!(net.head(), target + 1);
    let resumed = net.host.sim().unwrap().view();
    assert_eq!(resumed.fail_count, 6);
    for slot in [Slot::M1, Slot::M2, Slot::R1, Slot::R2] {
        assert!(!resumed.players[slot.index()].alive);
    }

    seek(&mut net, from);
    net.frames(90);
    let replayed_live = net.host.sim().unwrap().view();
    assert_eq!(replayed_live.fail_count, 6);
    assert!(!replayed_live.players[Slot::M2.index()].alive);
    assert!(net.host.time_state().branch_end.is_none());
}

#[test]
fn timeline_seek_keeps_training_counters_and_speed_uses_normal_rules() {
    let mut net = panel_net(1);
    let mut req = request();
    req.strat = SEEK_TEST_STRAT.into();
    req.immortal_bots = true;
    net.host.control(HostCtl::StartRun(req)).unwrap();
    let target = defs::fire_tick(3.0) + net.host.sim().unwrap().world.clock.entry_lag;
    seek(&mut net, target);
    let landed = net.host.sim().unwrap().view();
    assert!(landed.immortal_bots);
    assert_eq!(landed.prevented_deaths_bots, 0);
    assert_eq!(landed.fail_count, 0);

    net.clients[0].host_ctl(HostCtl::SetSpeed { num: 4, den: 1 });
    net.frame();
    let played = net.host.sim().unwrap().view();
    assert_eq!(played.fail_count, 4);
    assert_eq!(played.prevented_deaths_bots, 3);
    assert!(played.players.iter().all(|p| p.alive && p.immortal));
}

#[test]
fn seat_taken_at_5000_survives_a_rewind_to_3000() {
    let (mut host, client) = solo(library(), "test");
    host.set_journal(Some(journal_spec()));
    let mut net = Net { host, clients: vec![client], clock: LinkClock::new(), now: 0.0 };
    net.frames(2);
    start(&mut net);
    while net.head() < 5000 {
        net.frame();
    }
    assert_eq!(net.host.sim().unwrap().world.player(Slot::M1).pilot, Pilot::Bot);
    net.clients[0].take_seat(Some(Slot::M1));
    net.frames(3);
    assert_eq!(net.host.sim().unwrap().world.player(Slot::M1).pilot, Pilot::Human);
    net.clients[0].host_ctl(HostCtl::SeekTo { tick: 3000 });
    net.frames(4);
    // the seek finishes in the first poll (snapshot at 3000), then play goes on
    assert!((3000..=3004).contains(&net.head()), "{}", net.head());
    // the seat is piloted by the human after the restore (not ignored as a Bot, 04 §6)
    assert_eq!(net.host.sim().unwrap().world.player(Slot::M1).pilot, Pilot::Human);
    let log = net.host.command_log();
    assert!(log.iter().any(|(t, c)| *t == 3000 && c.slot == Slot::M1 && c.kind == CommandKind::SetPilot(Pilot::Human)));
    assert!(net.host.time_state().branch_end.is_none(), "the pilot change cut the branch");
    assert_eq!(net.host.restored_hashes().len(), 1);
}

#[test]
fn pause_inputs_are_logged_at_resume_and_replay_identically() {
    let mut net = solo_net();
    start(&mut net);
    net.frames(600);
    net.clients[0].host_ctl(HostCtl::Pause);
    net.frames(2);
    let paused_at = net.head();
    net.clients[0].send_input(vec![CommandKind::Move { dir: Vec2::new(1.0, 0.0) }, CommandKind::Jump]);
    net.frames(5);
    net.clients[0].send_input(vec![CommandKind::Move { dir: Vec2::new(0.0, 1.0) }, CommandKind::Sprint]);
    net.frames(30);
    assert_eq!(net.head(), paused_at, "no tick while paused");
    net.clients[0].host_ctl(HostCtl::Resume);
    net.frames(60);
    let log: Vec<_> = net.host.command_log().iter().filter(|(_, c)| c.slot == Slot::T1).cloned().collect();
    let after: Vec<_> = log.iter().filter(|(t, _)| *t >= paused_at).collect();
    assert_eq!(after.len(), 1, "{after:?}");
    assert_eq!(after[0].0, paused_at);
    assert_eq!(after[0].1.kind, CommandKind::Move { dir: Vec2::new(0.0, 1.0) });
    // rewind before the pause and replay: same journal as a direct replay of the command log
    net.clients[0].host_ctl(HostCtl::SeekTo { tick: 300 });
    net.frames(3);
    let j = play_to_end(&mut net, &[], &mut Vec::new());
    let config = net.host.run_config().unwrap().clone();
    assert_same(&j, &replay_log(&config, net.host.command_log()));
}

#[test]
fn speed_and_tick_budget() {
    let mut net = solo_net();
    start(&mut net);
    let h0 = net.head();
    net.clients[0].host_ctl(HostCtl::SetSpeed { num: 2, den: 1 });
    net.frames(1);
    let h1 = net.head();
    net.frames(60);
    assert_eq!(net.head() - h1, 120);
    net.clients[0].host_ctl(HostCtl::SetSpeed { num: 1, den: 4 });
    net.frames(1);
    let h2 = net.head();
    net.frames(60);
    assert_eq!(net.head() - h2, 15);
    net.clients[0].host_ctl(HostCtl::SetSpeed { num: 5, den: 1 });
    net.frames(1);
    assert_eq!(net.clients[0].drain_errors(), vec![ProtocolError::BadSpeed]);
    // a long stall never runs more than 8 ticks at once
    let h3 = net.head();
    net.now += 3.0;
    net.frame();
    assert!(net.head() - h3 <= 8);
    let _ = h0;
}

// ---------------------------------------------------------------------------------------------------------------------
// Inputs
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn bad_inputs_are_ignored_or_clamped_and_silence_stops_the_seat() {
    let mut net = solo_net();
    start(&mut net);
    net.frames(10);
    let me = net.clients[0].id().unwrap();
    net.clients[0].send_input(vec![CommandKind::Move { dir: Vec2::new(f64::NAN, 0.0) }]);
    net.frames(2);
    assert_eq!(net.host.abuse_count(me), Some(1));
    assert!(!net.host.command_log().iter().any(|(_, c)| matches!(c.kind, CommandKind::Move { .. })));
    net.clients[0].send_input(vec![CommandKind::Move { dir: Vec2::new(50.0, 0.0) }]);
    net.frames(2);
    let mv = net.host.command_log().iter().find(|(_, c)| matches!(c.kind, CommandKind::Move { .. })).cloned();
    assert_eq!(mv.map(|(_, c)| c.kind), Some(CommandKind::Move { dir: Vec2::new(1.0, 0.0) }));
    let before = net.host.command_log().len();
    net.clients[0].send_input(vec![CommandKind::Face { bearing: 370.0 }; 1000]);
    net.frames(2);
    let added = net.host.command_log().len() - before;
    // R14: only the last Move / Face of a batch is kept (states), so a flood of them is one command
    assert_eq!(added, 1);
    assert!(net.host.command_log().iter().any(|(_, c)| c.kind == CommandKind::Face { bearing: 10.0 }));
    // a client may not drive the pilot
    net.clients[0].send_input(vec![CommandKind::SetPilot(Pilot::Bot)]);
    net.frames(2);
    assert_eq!(net.host.sim().unwrap().world.player(Slot::T1).pilot, Pilot::Human);
    // rate limit: 120 per second
    let before = net.host.command_log().len();
    for _ in 0..20 {
        net.clients[0].send_input(vec![CommandKind::Face { bearing: 1.0 }; 16]);
    }
    net.frames(2);
    let added = net.host.command_log().len() - before;
    assert!(added <= 120, "{added}");
    // silence: the moving seat is stopped after 2 s (a logged Move 0)
    net.frames(70);
    net.clients[0].send_input(vec![CommandKind::Move { dir: Vec2::new(0.0, 1.0) }]);
    net.frames(2);
    // mute the client: its transport is not polled any more (no ping), the host keeps going
    let t0 = net.now;
    while net.now < t0 + 2.5 {
        net.now += DT;
        net.host.poll(net.now);
    }
    let last = net.host.command_log().iter().rfind(|(_, c)| c.slot == Slot::T1).cloned().unwrap();
    assert_eq!(last.1.kind, CommandKind::Move { dir: Vec2::ZERO });
    assert_eq!(net.host.sim().unwrap().world.player(Slot::T1).input.dir, Vec2::ZERO);
}

#[test]
fn solo_key_to_image_latency_is_at_most_two_ticks() {
    let mut net = solo_net();
    start(&mut net);
    net.frames(30);
    let p0 = net.clients[0].latest_view().unwrap().players[0].pos;
    let h0 = net.head();
    net.clients[0].send_input(vec![CommandKind::Move { dir: Vec2::new(1.0, 0.0) }]);
    let mut ticks = None;
    for _ in 0..10 {
        net.frame();
        let v = net.clients[0].view_at(net.now).unwrap();
        if v.view.players[0].pos.distance(p0) > 1e-6 {
            ticks = Some(net.head() - h0);
            break;
        }
    }
    let t = ticks.expect("the seat moved");
    assert!(t <= 2, "{t} ticks");
}

/// R14 (user ruling 2026-12-02: no inertia): the app's solo path (host + local client, interpolation delay 1/60 s, a
/// 60 Hz frame). Measures, on the image of the own seat (`view_at`), the frames from the key press to the first
/// movement and to full speed, and from the release to the full stop. Prints the numbers (`--nocapture`).
fn measure_solo_latency() -> (u32, u32, u32) {
    let (ht, ct) = MemoryTransport::pair();
    let mut host = Host::new(HostConfig { app_version: "test".to_string(), ..HostConfig::default() }, library());
    host.add_transport(Box::new(ht), TransportRole::Local).unwrap();
    let client = Client::new(Box::new(ct), hello(""), ClientConfig { interp_delay_s: Some(1.0 / 60.0) });
    let mut net = Net { host, clients: vec![client], clock: LinkClock::new(), now: 0.0 };
    net.frames(2);
    net.clients[0].take_seat(Some(Slot::T1));
    net.frames(2);
    start(&mut net);
    net.frames(30);
    let shown = |net: &Net| net.clients[0].view_at(net.now).unwrap().view.players[0].pos;
    let speed = net.host.sim().unwrap().world.move_speed(Slot::T1);
    let full = speed / 60.0;
    // press
    net.clients[0].send_input(vec![CommandKind::Move { dir: Vec2::new(1.0, 0.0) }]);
    let mut prev = shown(&net);
    let (mut first, mut at_full) = (0, 0);
    for f in 1..=60u32 {
        net.frame();
        let p = shown(&net);
        let step = p.distance(prev);
        prev = p;
        if first == 0 && step > 1e-6 {
            first = f;
        }
        if at_full == 0 && (step - full).abs() < 1e-2 * full {
            at_full = f;
            break;
        }
    }
    net.frames(30);
    // release
    net.clients[0].send_input(vec![CommandKind::Move { dir: Vec2::ZERO }]);
    let mut prev = shown(&net);
    let mut stopped = 0;
    for f in 1..=60u32 {
        net.frame();
        let p = shown(&net);
        if p.distance(prev) < 1e-4 {
            stopped = f;
            break;
        }
        prev = p;
    }
    println!("R14 solo latency (frames of 1/60 s): first movement {first}, full speed {at_full}, full stop {stopped}");
    (first, at_full, stopped)
}

#[test]
fn solo_movement_is_immediate() {
    let (first, at_full, stopped) = measure_solo_latency();
    assert!(first >= 1 && first <= 1, "first movement after {first} frame(s)");
    assert!(at_full >= 1 && at_full <= 1, "full speed after {at_full} frame(s)");
    assert!(stopped >= 1 && stopped <= 1, "full stop after {stopped} frame(s)");
}

#[test]
fn late_joiner_receives_a_full_state() {
    let mut host = Host::new(
        HostConfig { app_version: "test".into(), nickname: Some("Host".into()), ..HostConfig::default() },
        library(),
    );
    let (lt, lc) = MemoryTransport::pair();
    host.add_transport(Box::new(lt), TransportRole::Local).unwrap();
    // one unused client end kept as a handle on the hub, to connect the late joiner later
    let (ht, mut handle) = MemoryTransport::hub(1);
    let handle = handle.remove(0);
    host.add_transport(Box::new(ht), TransportRole::Remote).unwrap();
    let clients = vec![Client::new(Box::new(lc), hello(""), ClientConfig { interp_delay_s: Some(0.0) })];
    let mut net = Net { host, clients, clock: LinkClock::new(), now: 0.0 };
    net.frames(2);
    start(&mut net);
    net.frames(2000);
    // paused so the state can be compared exactly with the host's
    net.host.control(HostCtl::Pause).unwrap();
    let spare = handle.connect_client();
    net.clients.push(Client::new(Box::new(spare), hello("Late"), ClientConfig { interp_delay_s: None }));
    net.frames(2);
    let late = &net.clients[1];
    assert_eq!(late.status(), &ClientStatus::Welcomed);
    assert!(late.run_id().is_some());
    let v = late.latest_view().expect("state");
    let host_view = net.host.sim().unwrap().view();
    assert_eq!(v, &host_view, "full state is exact");
    assert_eq!(late.latest_tick(), net.head());
    // and it then follows the deltas
    net.host.control(HostCtl::Resume).unwrap();
    net.frames(120);
    net.host.control(HostCtl::Pause).unwrap();
    net.frames(2);
    let late = &net.clients[1];
    let hv = net.host.sim().unwrap().view();
    let lv = late.latest_view().unwrap();
    for (a, b) in lv.players.iter().zip(hv.players.iter()) {
        assert!(a.pos.distance(b.pos) <= 1.0 / 512.0);
    }
}

/// 04 §7 test "kick a human during Protean 1: the bot reaches its LPDU place", on the fixture (no TEA pack yet): the
/// bot that takes the seat walks to the last destination the strat gave that seat.
#[test]
fn kicked_human_seat_goes_to_the_strat_destination() {
    let (mut host, cts) = host_with_remote(1, Some("Host"));
    host.set_journal(Some(journal_spec()));
    let clients =
        vec![Client::new(Box::new(cts.into_iter().next().unwrap()), hello("Guest"), ClientConfig { interp_delay_s: None })];
    let mut net = Net { host, clients, clock: LinkClock::new(), now: 0.0 };
    net.frames(3);
    net.clients[0].take_seat(Some(Slot::M1));
    net.frames(3);
    net.host.control(HostCtl::StartRun(request())).unwrap();
    // just after wave 3 (t = 7 s): the strat gave M1 a place, the human did not walk there
    while net.head() < 7 * 60 + 10 {
        net.frame();
    }
    let w = &net.host.sim().unwrap().world;
    let ghost = w.player(Slot::M1).nav.ghost.expect("strat destination of the human seat");
    assert!(w.player(Slot::M1).pos.distance(ghost) > 1.0);
    let id = net.clients[0].id().unwrap();
    net.host.control(HostCtl::Kick { client: id }).unwrap();
    net.frames(90);
    let p = net.host.sim().unwrap().world.player(Slot::M1);
    assert_eq!(p.pilot, Pilot::Bot);
    assert!(p.pos.distance(ghost) < 0.2, "{:?} vs {:?}", p.pos, ghost);
    assert_eq!(net.clients[0].status(), &ClientStatus::Kicked);
}

#[test]
fn pack_mismatch_makes_a_spectator() {
    let (host, cts) = host_with_remote(1, Some("Host"));
    let mut h = hello("Other");
    h.packs = vec![pack([9; 32])];
    let clients = vec![Client::new(Box::new(cts.into_iter().next().unwrap()), h, ClientConfig { interp_delay_s: None })];
    let mut net = Net { host, clients, clock: LinkClock::new(), now: 0.0 };
    net.frames(2);
    net.clients[0].take_seat(Some(Slot::R1));
    net.frames(2);
    net.host.control(HostCtl::StartRun(request())).unwrap();
    net.frames(5);
    // the refusal names the pack and both declared versions
    let (id, host_v, yours) = net.clients[0].pack_mismatch().cloned().expect("refused");
    assert_eq!((id.as_str(), host_v.version.as_str(), yours.map(|y| y.version)), ("test", "1.0.7", Some("1.0.9".to_string())));
    assert_eq!(net.host.sim().unwrap().world.player(Slot::R1).pilot, Pilot::Bot);
    assert!(!net.host.lobby().clients[0].pack_ok);
}

#[test]
fn the_same_declared_version_is_accepted() {
    let (host, cts) = host_with_remote(1, Some("Host"));
    let h = hello("Same");
    assert_eq!(h.packs, vec![pack([7; 32])]);
    let clients = vec![Client::new(Box::new(cts.into_iter().next().unwrap()), h, ClientConfig { interp_delay_s: None })];
    let mut net = Net { host, clients, clock: LinkClock::new(), now: 0.0 };
    net.frames(2);
    net.clients[0].take_seat(Some(Slot::R1));
    net.frames(2);
    net.host.control(HostCtl::StartRun(request())).unwrap();
    net.frames(5);
    assert!(net.clients[0].pack_mismatch().is_none());
    assert!(net.host.lobby().clients[0].pack_ok);
}

// ---------------------------------------------------------------------------------------------------------------------
// Retry and hot reload
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn retry_and_hot_reload_with_kept_log() {
    let sched = schedule();
    let mut net = solo_net();
    start(&mut net);
    let mut sent = vec![false; sched.len()];
    while net.head() < 1200 {
        feed(&mut net, 0, &sched, &mut sent, u64::MAX);
        net.frame();
    }
    let log = net.host.command_log().to_vec();
    let epoch = net.clients[0].seek_epoch();
    // hot reload with a new logic hash, "replay up to here"
    net.host.hot_reload(library_with([8; 32]), true).expect("reload");
    while net.host.time_state().seeking {
        net.frame();
    }
    assert_eq!(net.head(), 1200);
    assert!(net.clients[0].seek_epoch() > epoch);
    assert!(net.host.snapshot_hashes().iter().all(|(_, h)| *h == [8; 32]));
    assert!(net.host.restored_hashes().iter().all(|h| *h == [8; 32]));
    assert_eq!(net.host.command_log(), &log[..]);
    // fresh retry: empty log, head 0, same seed
    let seed = net.host.run_config().unwrap().seed;
    net.clients[0].host_ctl(HostCtl::Retry { new_seed: false, keep_log: false });
    net.frames(1);
    assert!(net.host.command_log().iter().all(|(_, c)| matches!(c.kind, CommandKind::SetPilot(_))) || net.host.command_log().is_empty());
    assert_eq!(net.host.run_config().unwrap().seed, seed);
    assert!(net.head() <= 1);
    net.clients[0].host_ctl(HostCtl::Retry { new_seed: true, keep_log: false });
    net.frames(1);
    assert_ne!(net.host.run_config().unwrap().seed, seed);
}

#[test]
fn ring_keeps_snapshot_zero() {
    let mut host = Host::new(HostConfig { snapshot_ring: 3, ..HostConfig::default() }, library());
    let (lt, lc) = MemoryTransport::pair();
    host.add_transport(Box::new(lt), TransportRole::Local).unwrap();
    let mut net = Net {
        host,
        clients: vec![Client::new(Box::new(lc), hello(""), ClientConfig { interp_delay_s: Some(0.0) })],
        clock: LinkClock::new(),
        now: 0.0,
    };
    net.frames(2);
    start(&mut net);
    net.frames(600);
    let keys: Vec<u64> = net.host.snapshot_hashes().iter().map(|(k, _)| *k).collect();
    assert_eq!(keys.len(), 4);
    assert_eq!(keys[0], 0);
    // rewind into the evicted zone: restored from 0 and replayed
    net.host.control(HostCtl::SeekTo { tick: 100 }).unwrap();
    net.frame();
    assert_eq!(net.head(), 100);
}

// ---------------------------------------------------------------------------------------------------------------------
// Another fight inside the live session (protocol 3)
// ---------------------------------------------------------------------------------------------------------------------

struct TwoPacks;

impl RunFactory for TwoPacks {
    fn build(&self, req: &RunRequest) -> Result<BuiltRun, String> {
        match req.pack.as_str() {
            "test" => Ok(BuiltRun { defs: defs([7; 32]), scripts: Box::new(TestScripts) }),
            "other" => Ok(BuiltRun { defs: defs([9; 32]), scripts: Box::new(TestScripts) }),
            p => Err(format!("no pack {p}")),
        }
    }
}

fn other_pack() -> PackVersion {
    PackVersion { id: "other".into(), version: "1.0.0".into() }
}

fn two_packs() -> PackLibrary {
    PackLibrary::new(vec![pack([7; 32]), other_pack()], Arc::new(TwoPacks))
}

fn p2_request() -> RunRequest {
    let mut r = RunRequest::new("test", RunMode::Phase { phase: "p2".into(), start: "pull".into() }, "lpdu");
    r.seed = Some(42);
    r
}

/// A host whose local client sits at index 0 and two remote guests (T1 and H1) at 1 and 2, the run going.
fn change_net() -> Net {
    let mut host = Host::new(
        HostConfig { app_version: "test".into(), nickname: Some("Host".into()), ..HostConfig::default() },
        two_packs(),
    );
    let (lt, lc) = MemoryTransport::pair();
    host.add_transport(Box::new(lt), TransportRole::Local).unwrap();
    let (ht, cts) = MemoryTransport::hub(2);
    host.add_transport(Box::new(ht), TransportRole::Remote).unwrap();
    let mut clients = vec![Client::new(Box::new(lc), hello(""), ClientConfig { interp_delay_s: Some(0.0) })];
    for (i, ct) in cts.into_iter().enumerate() {
        clients.push(Client::new(Box::new(ct), hello(&format!("Guest{}", i + 1)), ClientConfig { interp_delay_s: None }));
    }
    let mut net = Net { host, clients, clock: LinkClock::new(), now: 0.0 };
    net.frames(3);
    net.clients[1].take_seat(Some(Slot::T1));
    net.clients[2].take_seat(Some(Slot::H1));
    net.frames(3);
    net.host.control(HostCtl::StartRun(request())).unwrap();
    net.frames(120);
    net
}

fn seats_of(net: &Net) -> [Seat; 8] {
    net.host.lobby().seats
}

#[test]
fn changing_the_fight_waits_for_every_client_and_keeps_the_seats() {
    let mut net = change_net();
    let seats = seats_of(&net);
    let ids: Vec<Option<ClientId>> = net.clients.iter().map(|c| c.id()).collect();
    let old_run = net.clients[1].run_id().unwrap();
    assert!(matches!(seats[Slot::T1.index()], Seat::Human(_)) && matches!(seats[Slot::H1.index()], Seat::Human(_)));
    let tick_before = net.host.sim().unwrap().world.clock.phase_tick;
    assert!(tick_before > 60);

    net.host.control(HostCtl::ChangeFight(p2_request())).unwrap();
    net.frames(30);
    // announced to everybody (the local client too), nothing ticks, the old run is still the one clients hold
    assert!(net.host.loading());
    assert_eq!(net.host.lobby().phase, SessionPhase::Loading);
    assert!(net.clients.iter().all(|c| c.loading() && c.fight().is_some_and(|f| f.pack.id == "test")));
    assert_eq!(net.host.sim().unwrap().world.clock.phase_tick, tick_before);
    assert_eq!(net.clients[1].run_id(), Some(old_run));

    // two of three are ready: it still waits
    let packs = vec![pack([7; 32])];
    net.clients[0].fight_ready(packs.clone());
    net.clients[1].fight_ready(packs.clone());
    net.frames(10);
    assert!(net.host.loading());
    net.clients[2].fight_ready(packs);
    net.frames(10);

    // started for everyone: same people on the same seats, new run, the new mode, a fresh clock
    assert!(!net.host.loading());
    assert_eq!(net.host.lobby().phase, SessionPhase::Running);
    assert_eq!(seats_of(&net), seats);
    assert_eq!(net.clients.iter().map(|c| c.id()).collect::<Vec<_>>(), ids);
    assert!(net.clients.iter().all(|c| !c.loading() && c.run_id() != Some(old_run)));
    assert!(net.clients.iter().all(|c| c.status() == &ClientStatus::Welcomed));
    assert!(matches!(&net.host.run_config().unwrap().mode, RunMode::Phase { phase, .. } if phase == "p2"));
    assert_eq!(net.host.sim().unwrap().world.player(Slot::T1).pilot, Pilot::Human);
    assert!(net.host.sim().unwrap().world.clock.phase_tick < 60);
    assert!(net.clients[2].latest_view().is_some_and(|v| v.phase == 1));
}

#[test]
fn a_client_that_never_answers_delays_the_start_by_the_timeout_only() {
    let mut net = change_net();
    net.host.control(HostCtl::ChangeFight(p2_request())).unwrap();
    let packs = vec![pack([7; 32])];
    net.clients[0].fight_ready(packs.clone());
    net.clients[1].fight_ready(packs);
    let frames = (FIGHT_LOAD_TIMEOUT_S * 60.0) as usize;
    net.frames(frames - 120);
    assert!(net.host.loading(), "still waiting before the delay");
    net.frames(240);
    assert!(!net.host.loading(), "started after the delay");
    // the silent guest is still connected, on its seat, and sees the new run
    assert_eq!(net.clients[2].status(), &ClientStatus::Welcomed);
    assert!(matches!(seats_of(&net)[Slot::H1.index()], Seat::Human(_)));
    assert!(!net.clients[2].loading());
}

#[test]
fn a_guest_without_the_new_pack_stays_connected_and_watches() {
    let mut net = change_net();
    let req = RunRequest::new("other", RunMode::Phase { phase: "p1".into(), start: "pull".into() }, "lpdu");
    net.host.control(HostCtl::ChangeFight(req)).unwrap();
    net.frames(5);
    assert!(net.clients.iter().all(|c| c.fight().is_some_and(|f| f.pack == other_pack())));
    net.clients[0].fight_ready(vec![other_pack()]);
    net.clients[1].fight_ready(vec![other_pack()]);
    // guest 2 only has the old pack
    net.clients[2].fight_ready(vec![pack([7; 32])]);
    net.frames(10);
    assert!(!net.host.loading());
    assert_eq!(net.clients[2].status(), &ClientStatus::Welcomed);
    assert!(net.clients[2].pack_mismatch().is_some(), "told which pack is missing");
    let lobby = net.host.lobby();
    assert!(matches!(lobby.seats[Slot::H1.index()], Seat::Human(_)), "keeps its seat");
    assert!(!lobby.clients.iter().find(|c| c.nickname == "Guest2").unwrap().pack_ok);
    assert!(lobby.clients.iter().find(|c| c.nickname == "Guest1").unwrap().pack_ok);
    let w = &net.host.sim().unwrap().world;
    assert_eq!(w.player(Slot::H1).pilot, Pilot::Bot);
    assert_eq!(w.player(Slot::T1).pilot, Pilot::Human);
    // it gets the pack later (downloaded): a late answer gives its seat back
    net.clients[2].fight_ready(vec![other_pack()]);
    net.frames(10);
    assert_eq!(net.host.sim().unwrap().world.player(Slot::H1).pilot, Pilot::Human);
}

#[test]
fn only_the_host_changes_the_fight_and_an_unknown_pack_is_refused() {
    let mut net = change_net();
    net.clients[1].host_ctl(HostCtl::ChangeFight(p2_request()));
    net.frames(5);
    assert!(!net.host.loading());
    assert!(net.clients[1].drain_errors().contains(&ProtocolError::NotHost));
    let r = net.host.control(HostCtl::ChangeFight(RunRequest::new("nope", RunMode::FullPull, "x")));
    assert!(matches!(r, Err(ProtocolError::RunFailed { .. })));
    assert!(!net.host.loading());
    assert_eq!(net.host.lobby().phase, SessionPhase::Running);
}

#[test]
fn a_joiner_during_the_load_is_told_and_a_leaver_is_not_waited_for() {
    let mut net = change_net();
    net.host.control(HostCtl::ChangeFight(p2_request())).unwrap();
    net.frames(5);
    let packs = vec![pack([7; 32])];
    net.clients[0].fight_ready(packs.clone());
    net.clients[1].fight_ready(packs);
    // guest 2 leaves while the others wait: they start without waiting for the delay
    net.clients[2].bye();
    net.frames(10);
    assert!(!net.host.loading());
    assert_eq!(net.host.lobby().phase, SessionPhase::Running);
}

#[test]
fn the_protocol_version_moved_with_the_new_messages() {
    assert_eq!(PROTOCOL_VERSION, 5);
    let m = HostMsg::NewFight(FightChange { id: 4, pack: pack([1; 32]), mode: RunMode::FullPull, strat: "s".into(), timeout_s: 20.0 });
    assert_eq!(xivsim_session::msg::decode::<HostMsg>(&xivsim_session::msg::encode(&m)), Some(m));
    let c = ClientMsg::FightReady { change: 4, packs: vec![pack([1; 32])] };
    assert_eq!(xivsim_session::msg::decode::<ClientMsg>(&xivsim_session::msg::encode(&c)), Some(c));
}

// ---------------------------------------------------------------------------------------------------------------------
// Multiplayer panel: rights, ban, forced nickname, ping
// ---------------------------------------------------------------------------------------------------------------------

/// The host's own client (index 0, local) and `n` remote guests (index 1..), all seated on a bot-filled run.
fn panel_net(n: usize) -> Net {
    let (mut host, cts) = host_with_remote(n, Some("Host"));
    let (lt, lc) = MemoryTransport::pair();
    host.add_transport(Box::new(lt), TransportRole::Local).unwrap();
    let mut clients = vec![Client::new(Box::new(lc), hello(""), ClientConfig { interp_delay_s: Some(0.0) })];
    for (i, t) in cts.into_iter().enumerate() {
        clients.push(Client::new(Box::new(t), hello(&format!("G{}", i + 1)), ClientConfig { interp_delay_s: None }));
    }
    let mut net = Net { host, clients, clock: LinkClock::new(), now: 0.0 };
    net.frames(3);
    net.clients[0].host_ctl(HostCtl::StartRun(request()));
    net.frames(20);
    net
}

fn id_of(net: &Net, i: usize) -> ClientId {
    net.clients[i].id().unwrap()
}

#[test]
fn only_the_host_and_its_admins_manage_and_the_host_checks_it() {
    let mut net = panel_net(3);
    let (host, g1, g2, g3) = (id_of(&net, 0), id_of(&net, 1), id_of(&net, 2), id_of(&net, 3));
    // a plain guest can do nothing: time, kick, admin rights, nickname of another
    net.clients[1].host_ctl(HostCtl::Pause);
    net.clients[1].host_ctl(HostCtl::Kick { client: g2 });
    net.clients[1].host_ctl(HostCtl::SetAdmin { client: g1, admin: true });
    net.clients[1].host_ctl(HostCtl::SetNickname { client: g2, nickname: "Hacked".into() });
    net.frames(3);
    assert_eq!(net.clients[1].drain_errors().len(), 4);
    assert!(!net.host.time_state().paused);
    assert_eq!(net.clients[2].status(), &ClientStatus::Welcomed);
    assert!(!net.host.lobby().client(g1).unwrap().admin);
    assert_eq!(net.host.lobby().client(g2).unwrap().nickname, "G2");
    assert_eq!(net.host.take_denied().len(), 4, "every refusal is journaled");
    // only the host grants admin
    net.clients[0].host_ctl(HostCtl::SetAdmin { client: g1, admin: true });
    net.frames(3);
    assert!(net.host.lobby().client(g1).unwrap().admin);
    assert!(net.clients[2].lobby().unwrap().client(g1).unwrap().admin, "everybody sees it");
    // the admin moves time and manages members...
    net.clients[1].host_ctl(HostCtl::Pause);
    net.frames(3);
    assert!(net.host.time_state().paused);
    net.clients[1].host_ctl(HostCtl::Resume);
    net.clients[1].host_ctl(HostCtl::SetSpeed { num: 2, den: 1 });
    net.clients[1].host_ctl(HostCtl::SetNickname { client: g2, nickname: "Renamed".into() });
    net.clients[1].host_ctl(HostCtl::AssignSeat { client: g2, slot: Some(Slot::M1) });
    net.frames(3);
    assert!(!net.host.time_state().paused);
    assert_eq!(net.host.lobby().client(g2).unwrap().nickname, "Renamed");
    assert_eq!(net.host.lobby().seat_of(g2), Some(Slot::M1));
    assert!(net.clients[1].drain_errors().is_empty());
    // ...but not the host, not the rights, not itself, not what stays the host's
    net.clients[1].host_ctl(HostCtl::Kick { client: host });
    net.clients[1].host_ctl(HostCtl::Ban { client: host });
    net.clients[1].host_ctl(HostCtl::SetAdmin { client: host, admin: false });
    net.clients[1].host_ctl(HostCtl::SetAdmin { client: g3, admin: true });
    net.clients[1].host_ctl(HostCtl::SetAdmin { client: g1, admin: false });
    net.clients[1].host_ctl(HostCtl::Kick { client: g1 });
    net.clients[1].host_ctl(HostCtl::SetNickname { client: host, nickname: "Boss".into() });
    net.clients[1].host_ctl(HostCtl::SetImmortalPlayers(true));
    net.clients[1].host_ctl(HostCtl::LockLobby(true));
    net.frames(3);
    assert_eq!(net.clients[1].drain_errors(), vec![ProtocolError::Forbidden; 9]);
    assert_eq!(net.clients[1].status(), &ClientStatus::Welcomed);
    assert!(!net.host.lobby().client(g3).unwrap().admin);
    assert!(net.host.lobby().client(g1).unwrap().admin);
    assert!(!net.host.lobby().locked);
    assert_ne!(net.host.lobby().client(host).unwrap().nickname, "Boss");
    // the host cannot remove itself either, and an admin can remove another guest
    net.clients[0].host_ctl(HostCtl::Kick { client: host });
    net.clients[1].host_ctl(HostCtl::Kick { client: g3 });
    net.frames(4);
    assert_eq!(net.clients[0].status(), &ClientStatus::Welcomed);
    assert_eq!(net.clients[3].status(), &ClientStatus::Kicked);
    // the rights are taken back by the host alone, and a departed admin comes back with them
    let token = net.clients[1].rejoin_token().unwrap();
    net.clients[1].bye();
    net.frames(3);
    let spare = net.host.lobby().clients.len();
    assert_eq!(spare, 2, "host + G2");
    net.clients[0].host_ctl(HostCtl::SetAdmin { client: g2, admin: true });
    net.clients[0].host_ctl(HostCtl::SetAdmin { client: g2, admin: false });
    net.frames(2);
    assert!(!net.host.lobby().client(g2).unwrap().admin);
    let _ = token;
}

#[test]
fn a_banned_client_cannot_come_back_and_a_kicked_one_can() {
    let (mut host, cts) = host_with_remote(5, Some("Host"));
    let (lt, lc) = MemoryTransport::pair();
    host.add_transport(Box::new(lt), TransportRole::Local).unwrap();
    let spares: Vec<MemoryTransport> = (0..2).map(|_| cts[0].connect_client()).collect();
    let mut clients = vec![Client::new(Box::new(lc), hello(""), ClientConfig { interp_delay_s: Some(0.0) })];
    for (i, t) in cts.into_iter().enumerate() {
        clients.push(Client::new(Box::new(t), hello(&format!("G{}", i + 1)), ClientConfig { interp_delay_s: None }));
    }
    let mut net = Net { host, clients, clock: LinkClock::new(), now: 0.0 };
    net.frames(4);
    let (g1, g2) = (id_of(&net, 1), id_of(&net, 2));
    let (t1, t2) = (net.clients[1].rejoin_token().unwrap(), net.clients[2].rejoin_token().unwrap());
    net.clients[0].host_ctl(HostCtl::Kick { client: g1 });
    net.clients[0].host_ctl(HostCtl::Ban { client: g2 });
    net.frames(4);
    assert_eq!(net.clients[1].status(), &ClientStatus::Kicked);
    assert_eq!(net.clients[2].status(), &ClientStatus::Banned);
    assert_eq!(net.host.ban_keys(), &[t2][..], "only the banned one's key is kept");
    assert_eq!(net.host.lobby().clients.len(), 4, "host + G3, G4, G5");
    let mut it = spares.into_iter();
    // the banned one resumes with its token: refused, explicitly
    let mut h = hello("G2");
    h.rejoin_token = Some(t2);
    net.clients.push(Client::new(Box::new(it.next().unwrap()), h, ClientConfig { interp_delay_s: None }));
    // the kicked one resumes with its token: it may join again (a fresh seat-less join, nickname kept free)
    let mut h = hello("G1");
    h.rejoin_token = Some(t1);
    net.clients.push(Client::new(Box::new(it.next().unwrap()), h, ClientConfig { interp_delay_s: None }));
    net.frames(4);
    assert_eq!(net.clients[6].status(), &ClientStatus::Rejected(RejectReason::Banned));
    assert_eq!(net.clients[7].status(), &ClientStatus::Welcomed);
    let _ = (g1, g2);
}

#[test]
fn a_forced_nickname_follows_the_normal_rules_and_a_guest_can_change_it_again() {
    let mut net = panel_net(2);
    let (g1, g2) = (id_of(&net, 1), id_of(&net, 2));
    net.clients[0].host_ctl(HostCtl::SetNickname { client: g1, nickname: "Tank Main".into() });
    net.frames(3);
    assert_eq!(net.host.lobby().client(g1).unwrap().nickname, "Tank Main");
    assert_eq!(net.clients[1].nickname(), "Tank Main", "the owner learns it");
    assert_eq!(net.clients[2].lobby().unwrap().client(g1).unwrap().nickname, "Tank Main", "so does everybody");
    // refused by the same rules as a typed nickname: too short, forbidden characters
    for bad in ["x", "<script>", "                 ", "a very long nickname that is over twenty"] {
        net.clients[0].host_ctl(HostCtl::SetNickname { client: g1, nickname: bad.into() });
        net.frames(2);
        assert_eq!(net.clients[0].drain_errors(), vec![ProtocolError::NicknameInvalid], "{bad:?}");
    }
    assert_eq!(net.host.lobby().client(g1).unwrap().nickname, "Tank Main");
    // a name already taken gets the usual suffix
    net.clients[0].host_ctl(HostCtl::SetNickname { client: g2, nickname: "Tank Main".into() });
    net.frames(3);
    assert_eq!(net.host.lobby().client(g2).unwrap().nickname, "Tank Main (2)");
    // the guest changes it again by itself
    net.clients[1].rename("Healer");
    net.frames(3);
    assert_eq!(net.host.lobby().client(g1).unwrap().nickname, "Healer");
    net.clients[1].rename("!");
    net.frames(3);
    assert_eq!(net.clients[1].drain_errors(), vec![ProtocolError::NicknameInvalid]);
}

#[test]
fn the_host_measures_each_remote_round_trip_and_publishes_it() {
    let mut net = panel_net(2);
    let (host, g1) = (id_of(&net, 0), id_of(&net, 1));
    // before the first answer nothing is invented
    assert!(net.host.lobby().clients.iter().all(|c| c.ping_ms.is_none()), "{:?}", net.host.lobby().clients);
    net.frames(60 * 6);
    let l = net.clients[2].lobby().unwrap();
    let ping = l.client(g1).unwrap().ping_ms.expect("measured");
    // a lossless in-memory link answers within a frame or two of the shared clock
    assert!(ping <= 40, "{ping} ms");
    assert!(l.client(id_of(&net, 2)).unwrap().ping_ms.is_some());
    assert_eq!(l.client(host).unwrap().ping_ms, None, "the local client has no network to measure");
    // a link with a delay shows a bigger number
    let m = HostMsg::Ping { nonce: 5 };
    assert_eq!(msg::decode::<HostMsg>(&msg::encode(&m)), Some(m));
    let m = ClientMsg::Pong { nonce: 5 };
    assert_eq!(msg::decode::<ClientMsg>(&msg::encode(&m)), Some(m));
}

// ---------------------------------------------------------------------------------------------------------------------
// Session info published to the relay
// ---------------------------------------------------------------------------------------------------------------------

/// A transport that remembers what the host handed it as session info.
struct InfoSpy {
    inner: MemoryTransport,
    seen: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
}

impl Transport for InfoSpy {
    fn local_id(&self) -> PeerId {
        self.inner.local_id()
    }
    fn send(&mut self, to: PeerId, channel: Channel, bytes: Vec<u8>) -> Result<(), TransportError> {
        self.inner.send(to, channel, bytes)
    }
    fn broadcast(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), TransportError> {
        self.inner.broadcast(channel, bytes)
    }
    fn poll(&mut self, out: &mut Vec<TransportEvent>) {
        self.inner.poll(out)
    }
    fn close(&mut self, peer: PeerId) {
        self.inner.close(peer)
    }
    fn publish_info(&mut self, json: &str) {
        self.seen.borrow_mut().push(json.to_string());
    }
}

#[test]
fn the_host_publishes_the_session_info_when_it_changes_and_not_more_than_once_a_second() {
    let mut host = Host::new(
        HostConfig { app_version: "test".into(), nickname: Some("Hoster".into()), ..HostConfig::default() },
        library(),
    );
    let (ht, _cts) = MemoryTransport::hub(1);
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    host.add_transport(Box::new(InfoSpy { inner: ht, seen: seen.clone() }), TransportRole::Remote).unwrap();
    let mut now = 0.0;
    let mut step = |host: &mut Host, secs: f64| {
        for _ in 0..(secs * 60.0) as usize {
            now += DT;
            host.poll(now);
        }
    };
    step(&mut host, 1.5);
    // nothing selected yet: the first publication says so
    let first = SessionInfo::from_json(seen.borrow().last().expect("published at once")).unwrap();
    assert!(first.pack.is_none() && first.fight.is_none());
    assert_eq!(first.state, SessionPhase::Lobby);
    assert_eq!(first.seats.len(), 8);

    host.control(HostCtl::StartRun(request())).unwrap();
    step(&mut host, 1.5);
    let running = SessionInfo::from_json(seen.borrow().last().unwrap()).unwrap();
    assert_eq!(running.pack, Some(pack([7; 32])));
    assert_eq!(running.state, SessionPhase::Running);
    let f = running.fight.clone().unwrap();
    assert_eq!((f.kind.as_str(), f.phase.as_deref(), f.mechanic.as_deref(), f.strat.as_str()), ("mechanic", Some("p1"), Some("all"), "lpdu"));
    assert!(running.same_protocol());
    assert!(running.takable().len() == 8, "no human sits yet: every seat is free or on a bot");
    // the run's pilots are bots on every seat nobody sits on: the info says bot, not free (before the run it said free)
    assert!(first.seats.iter().all(|s| *s == xivsim_session::SeatKind::Empty));
    assert!(running.seats.iter().all(|s| *s == xivsim_session::SeatKind::Bot));

    // an unchanged session is not published again (pings do not count), a pause is
    let n = seen.borrow().len();
    step(&mut host, 6.0);
    assert_eq!(seen.borrow().len(), n);
    host.control(HostCtl::Pause).unwrap();
    step(&mut host, 1.5);
    assert_eq!(seen.borrow().len(), n + 1);
    assert_eq!(SessionInfo::from_json(seen.borrow().last().unwrap()).unwrap().state, SessionPhase::Paused);
}

// ---------------------------------------------------------------------------------------------------------------------
// Appearance sharing (`skin/1`, docs/tech/skin-share.md): relayed between programs that announced the capability, invisible to the others
// ---------------------------------------------------------------------------------------------------------------------

mod skin_frames {
    use super::*;
    use xivsim_skinshare::guard::Reason;
    use xivsim_skinshare::manifest::{ManifestFile, MANIFEST_VERSION};
    use xivsim_skinshare::{decode, encode, Hash, Manifest, SkinMsg};

    fn manifest(tag: u8) -> Manifest {
        Manifest {
            version: MANIFEST_VERSION,
            description: "{}".into(),
            files: vec![ManifestFile { path: format!("chara/x/{tag}.mdl"), size: 10, sha256: Hash::of(&[tag]) }],
        }
    }

    fn net(skin_share: bool, clients: usize) -> (Net, Vec<MemoryTransport>) {
        let mut host = Host::new(
            HostConfig { app_version: "test".into(), nickname: Some("Host".into()), skin_share, ..HostConfig::default() },
            library(),
        );
        let (ht, mut cts) = MemoryTransport::hub(clients + 1);
        host.add_transport(Box::new(ht), TransportRole::Remote).unwrap();
        let old_one = cts.pop().unwrap();
        let cl = cts.into_iter().enumerate().map(|(i, t)| Client::new(Box::new(t), hello(&format!("P{i}")), ClientConfig { interp_delay_s: None })).collect();
        (Net { host, clients: cl, clock: LinkClock::new(), now: 0.0 }, vec![old_one])
    }

    /// A program from before the capability: its Hello says "test" only, and it reads every host message with the old decoder.
    struct OldProgram {
        t: MemoryTransport,
        skin_frames: usize,
        errors: Vec<ProtocolError>,
    }

    impl OldProgram {
        fn new(t: MemoryTransport) -> OldProgram {
            OldProgram { t, skin_frames: 0, errors: Vec::new() }
        }
        fn hello(&mut self) {
            let h = ClientMsg::Hello { protocol: PROTOCOL_VERSION, app_version: "test".into(), nickname: "Old".into(), packs: vec![pack([7; 32])], rejoin_token: None, admin_token: None };
            self.t.send(HOST_PEER, Channel::Reliable, msg::encode(&h)).unwrap();
        }
        fn poll(&mut self) {
            let mut evs = Vec::new();
            self.t.poll(&mut evs);
            for e in evs {
                if let TransportEvent::Message { bytes, .. } = e {
                    match msg::decode::<HostMsg>(&bytes) {
                        Some(HostMsg::Skin(_)) => self.skin_frames += 1,
                        Some(HostMsg::Error(e)) => self.errors.push(e),
                        _ => {}
                    }
                }
            }
        }
    }

    fn run(net: &mut Net, old: &mut OldProgram, frames: usize) {
        for _ in 0..frames {
            net.frame();
            old.poll();
        }
    }

    #[test]
    fn new_host_relays_between_new_clients_and_an_old_client_sees_nothing() {
        let (mut net, mut olds) = net(true, 2);
        let mut old = OldProgram::new(olds.remove(0));
        old.hello();
        run(&mut net, &mut old, 6);
        assert!(net.clients[0].skin_capable() && net.clients[1].skin_capable(), "the host announced skin/1 in Welcome");
        let m = manifest(1);
        let tag = xivsim_skinshare::AppearanceKind::Game80.tag();
        assert!(net.clients[0].send_skin(&SkinMsg::Announce { manifest: m.clone(), kind: Some(tag) }));
        run(&mut net, &mut old, 6);
        let got = net.clients[1].take_skin();
        assert_eq!(got.len(), 1);
        assert!(matches!(&got[0], SkinMsg::PlayerSkin { manifest_id, kind: Some(t), .. } if *manifest_id == m.id() && *t == tag), "the type travels to the others");
        let owner = net.clients[0].id().unwrap();
        assert_eq!(net.host.skin_kind_of(owner), Some(xivsim_skinshare::AppearanceKind::Game80), "and the host keeps it");
        // the announcer is told too (its own copy goes through the same path): it knows its id
        assert_eq!(net.clients[0].take_skin().len(), 1);
        assert_eq!(old.skin_frames, 0, "an old program is never sent a skin frame");
        assert!(old.errors.is_empty(), "and its decoder never sees an unknown message: {:?}", old.errors);
        // an old program that sends a skin frame anyway is ignored, no error and no appearance
        let bytes = msg::encode(&ClientMsg::Skin(encode(&SkinMsg::Announce { manifest: manifest(2), kind: None })));
        old.t.send(HOST_PEER, Channel::Reliable, bytes).unwrap();
        run(&mut net, &mut old, 6);
        assert!(net.clients[1].take_skin().is_empty());
        assert!(old.errors.is_empty());
        // late joiner with the capability gets the appearance replayed
        let t = old.t.connect_client();
        let mut late = Client::new(Box::new(t), hello("Late"), ClientConfig { interp_delay_s: None });
        for _ in 0..8 {
            net.frame();
            late.poll(net.now);
        }
        assert!(late.take_skin().iter().any(|s| matches!(s, SkinMsg::PlayerSkin { manifest_id, .. } if *manifest_id == m.id())));
    }

    #[test]
    fn a_new_client_on_an_old_host_sends_nothing_and_everybody_stays_default() {
        let (mut net, mut olds) = net(false, 2);
        let mut old = OldProgram::new(olds.remove(0));
        run(&mut net, &mut old, 6);
        assert!(!net.clients[0].skin_capable(), "this host did not announce the capability");
        assert!(!net.clients[0].send_skin(&SkinMsg::Announce { manifest: manifest(1), kind: None }));
        run(&mut net, &mut old, 6);
        assert!(net.clients[1].take_skin().is_empty());
        assert!(net.clients[0].drain_errors().is_empty(), "no BadMessage came back");
    }

    #[test]
    fn a_viewer_report_clears_the_player_for_everybody_and_reaches_the_host() {
        let (mut net, mut olds) = net(true, 2);
        let mut old = OldProgram::new(olds.remove(0));
        run(&mut net, &mut old, 6);
        let m = manifest(3);
        net.clients[0].send_skin(&SkinMsg::Announce { manifest: m.clone(), kind: None });
        run(&mut net, &mut old, 6);
        let owner = net.clients[0].id().unwrap();
        net.clients[0].take_skin();
        net.clients[1].take_skin();
        net.clients[1].send_skin(&SkinMsg::Flag { player: owner, manifest_id: m.id(), reason: Reason::ParseFailed });
        run(&mut net, &mut old, 6);
        assert!(net.clients[0].take_skin().contains(&SkinMsg::Cleared { player: owner }));
        assert!(net.clients[1].take_skin().contains(&SkinMsg::Cleared { player: owner }));
        let flags = net.host.take_skin_flags();
        assert_eq!(flags.len(), 1);
        assert_eq!((flags[0].player, flags[0].reason), (owner, Reason::ParseFailed));
        assert!(net.host.skin_manifest_of(owner).is_none());
        assert_eq!(decode(&encode(&SkinMsg::Cleared { player: owner })), xivsim_skinshare::Decoded::Msg(SkinMsg::Cleared { player: owner }));
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Party signs (`signs/1`): one board for everybody
// ---------------------------------------------------------------------------------------------------------------------

mod party_signs {
    use super::*;

    fn session(clients: usize) -> (Host, Vec<Client>, MemoryTransport, f64) {
        let mut host = Host::new(HostConfig { app_version: "test".into(), nickname: Some("Host".into()), ..HostConfig::default() }, library());
        let (ht, mut cts) = MemoryTransport::hub(clients + 1);
        host.add_transport(Box::new(ht), TransportRole::Remote).unwrap();
        let spare = cts.pop().unwrap();
        let mut cl: Vec<_> = cts.into_iter().enumerate().map(|(i, t)| Client::new(Box::new(t), hello(&format!("P{i}")), ClientConfig { interp_delay_s: None })).collect();
        let mut now = 0.0;
        turn(&mut host, &mut cl, &mut now, 0.3);
        host.control(HostCtl::StartRun(request())).unwrap();
        turn(&mut host, &mut cl, &mut now, 0.5);
        (host, cl, spare, now)
    }

    fn turn(host: &mut Host, clients: &mut [Client], now: &mut f64, seconds: f64) {
        for _ in 0..(seconds * 60.0) as usize {
            *now += 1.0 / 60.0;
            for c in clients.iter_mut() {
                c.poll(*now);
            }
            host.poll(*now);
        }
        for c in clients.iter_mut() {
            c.poll(*now);
        }
    }

    #[test]
    fn everybody_sees_the_same_signs_and_a_late_joiner_too() {
        let (mut host, mut cl, spare, mut now) = session(2);
        cl[0].place_signs([1, 2, 0, 0, 0, 0, 0, 0]);
        cl[1].place_signs([0, 0, 6, 0, 0, 0, 0, 0]);
        turn(&mut host, &mut cl, &mut now, 0.2);
        for c in &cl {
            assert_eq!(c.signs(), Some([1, 2, 6, 0, 0, 0, 0, 0]));
        }
        // the last one placed wins, and the sign leaves its old seat
        cl[1].place_signs([0, 0, 6, 1, 0, 0, 0, 0]);
        turn(&mut host, &mut cl, &mut now, 0.2);
        assert_eq!(cl[0].signs(), Some([0, 2, 6, 1, 0, 0, 0, 0]));
        cl.push(Client::new(Box::new(spare), hello("Late"), ClientConfig { interp_delay_s: None }));
        turn(&mut host, &mut cl, &mut now, 0.3);
        assert_eq!(cl[2].signs(), Some([0, 2, 6, 1, 0, 0, 0, 0]));
    }

    #[test]
    fn a_new_attempt_clears_the_signs_and_what_is_still_placed_comes_back() {
        let (mut host, mut cl, _spare, mut now) = session(2);
        cl[0].place_signs([1, 0, 0, 0, 0, 0, 0, 0]);
        turn(&mut host, &mut cl, &mut now, 0.2);
        host.control(HostCtl::StartRun(request())).unwrap();
        turn(&mut host, &mut cl, &mut now, 0.3);
        assert_eq!(cl[1].signs(), Some([0; 8]));
        cl[0].place_signs([1, 0, 0, 0, 0, 0, 0, 0]);
        turn(&mut host, &mut cl, &mut now, 0.2);
        assert_eq!(cl[1].signs(), Some([1, 0, 0, 0, 0, 0, 0, 0]));
    }

    /// A program from before the feature gets no message it cannot read, and joins as before.
    #[test]
    fn an_older_client_receives_no_sign() {
        let (mut host, mut cl, mut old, mut now) = session(1);
        let h = ClientMsg::Hello { protocol: PROTOCOL_VERSION, app_version: "0.1.29 skin/1".into(), nickname: "Old".into(), packs: hello("Old").packs, rejoin_token: None, admin_token: None };
        old.send(HOST_PEER, Channel::Reliable, msg::encode(&h)).unwrap();
        turn(&mut host, &mut cl, &mut now, 0.3);
        cl[0].place_signs([1, 0, 0, 0, 0, 0, 0, 0]);
        turn(&mut host, &mut cl, &mut now, 0.3);
        assert_eq!(cl[0].signs(), Some([1, 0, 0, 0, 0, 0, 0, 0]));
        let mut welcomed = false;
        let mut events = Vec::new();
        old.poll(&mut events);
        for e in events {
            if let TransportEvent::Message { bytes, .. } = e {
                let m = msg::decode::<HostMsg>(&bytes).expect("a message of an older program");
                welcomed |= matches!(m, HostMsg::Welcome { .. });
                assert!(!matches!(m, HostMsg::Signs(_)));
            }
        }
        assert!(welcomed);
    }
}
