//! Wire compatibility of the session protocol (docs/tech/multiplayer.md, "Evolution des messages"): postcard frames of
//! every message, frozen per released version, must keep being read by the current code, and the current code must keep
//! emitting them as a prefix, so an older exe and a newer exe talk to each other in both directions.
//!
//! Rule under test: a message only grows at its END (last field of a variant, or last field of the last field...), with
//! a default for the field (`#[serde(default, deserialize_with = "xivsim_sim_core::serde_util::tail")]`); a new variant
//! goes after the others. A change that breaks it makes one of these tests fail.
//!
//! Adding a version: BEFORE changing a message, freeze the frames of the released version with
//! `cargo test -p xivsim-session --test wire -- --ignored print_current_frames --nocapture`, paste the lines in a new
//! `ERA_*` table below and list it in `ERAS`; then change the message and make `era_frames_are_read_with_defaults` pass.

use xivsim_session::delta::{ClockView, ViewDelta};
use xivsim_session::msg;
use xivsim_session::*;
use xivsim_sim_core::view::WorldView;
use xivsim_sim_core::*;

// ---------------------------------------------------------------------------------------------------------------------
// One value of every message variant (an exhaustive `match` in `*_name` stops the build when a variant is added: add it
// to the lists and freeze it at the next release)
// ---------------------------------------------------------------------------------------------------------------------

fn pack() -> PackVersion {
    PackVersion { id: "tea".into(), version: "1.2.3".into() }
}

fn request() -> RunRequest {
    let mut r = RunRequest::new("tea", RunMode::Mechanic { phase: "p1".into(), mechanic: "protean".into() }, "lpdu");
    r.choices.insert("north".into(), ChoiceSetting::Fixed(3));
    r.seed = Some(77);
    r.focus = Some(Slot::H1);
    r.options.insert("aid".into(), OptionValue::Bool(true));
    r.immortal_players = true;
    r.begin = Some(("p2".into(), "pull".into()));
    r
}

fn lobby() -> LobbyState {
    let mut l = LobbyState::default();
    l.seats[0] = Seat::Human(1);
    l.seats[1] = Seat::Bot;
    l.clients.push(ClientInfo { id: 1, nickname: "Ann".into(), is_host: true, seat: Some(Slot::T1), ping_ms: Some(12), admin: true, pack_ok: true });
    l.run = Some(request());
    l.locked = true;
    l
}

fn view() -> WorldView {
    WorldView {
        phase: 1,
        phase_tick: 600,
        run_tick: 700,
        pull_offset: 12.5,
        frame: 701,
        run_state: RunState::Running,
        players: Vec::new(),
        npcs: Vec::new(),
        telegraphs: Vec::new(),
        baits: Vec::new(),
        tethers: Vec::new(),
        headmarkers: Vec::new(),
        vfx: Vec::new(),
        avoid_zones: Vec::new(),
        fails: Vec::new(),
        fail_count: 2,
        choices: [("north".to_string(), 3)].into_iter().collect(),
        options: [("aid".to_string(), OptionValue::Bool(true))].into_iter().collect(),
        immortal_players: true,
        immortal_bots: false,
        prevented_deaths_players: 4,
        prevented_deaths_bots: 0,
        time_stops: vec![TimeStop { phase: 1, from: 10, to: 20, exempt: vec!["boss".into()] }],
        weather: Some(Weather { id: 7, from: Some(2), at_run_tick: 650, transition_s: 3.0 }),
        map_orders: Vec::new(),
        model_states: Vec::new(),
        recent_actions: Vec::new(),
        tank_cues: Vec::new(),
        personal_jobs: Default::default(),
    }
}

fn delta() -> ViewDelta {
    ViewDelta {
        clock: ClockView {
            phase: 1,
            phase_tick: 600,
            run_tick: 700,
            pull_offset: 12.5,
            frame: 701,
            run_state: RunState::Ended { clean: true },
            immortal_players: true,
            immortal_bots: true,
            prevented_deaths_players: 1,
            prevented_deaths_bots: 2,
            time_stops: vec![TimeStop { phase: 1, from: 10, to: 20, exempt: Vec::new() }],
            weather: Some(Weather { id: 7, from: None, at_run_tick: 650, transition_s: 0.5 }),
        },
        moves: vec![delta::EntityMove { id: 3, x: -5, z: 9, y: 0, face: 1000, flags: delta::FLAG_HAS_FACE }],
        far: vec![delta::FarMove { id: 9, x: 100.0, z: -100.0, y: 1.0 }],
        players: None,
        npcs: None,
        telegraphs: None,
        baits: None,
        tethers: None,
        headmarkers: None,
        avoid_zones: None,
        fails: Some(delta::ListUpdate { version: 4, items: (Vec::new(), 1) }),
        choices: Some(delta::ListUpdate { version: 2, items: [("north".to_string(), 3)].into_iter().collect() }),
        options: Some(delta::ListUpdate { version: 1, items: [("aid".to_string(), OptionValue::Bool(false))].into_iter().collect() }),
        map_orders: Vec::new(),
        model_states: Vec::new(),
        tank_cues: Vec::new(),
        personal_jobs: Default::default(),
    }
}

fn client_msgs() -> Vec<ClientMsg> {
    vec![
        ClientMsg::Hello {
            protocol: PROTOCOL_VERSION,
            app_version: "0.1.4".into(),
            nickname: "Ann".into(),
            packs: vec![pack()],
            rejoin_token: Some(99),
            admin_token: Some("tok".into()),
        },
        ClientMsg::TakeSeat { slot: Some(Slot::M2) },
        ClientMsg::Input { seq: 9, cmds: vec![CommandKind::Move { dir: Vec2::new(0.5, -0.5) }, CommandKind::Jump] },
        ClientMsg::HostCtl(HostCtl::StartRun(request())),
        ClientMsg::Ack { last_tick: 55 },
        ClientMsg::Pong { nonce: 4 },
        ClientMsg::Rename { nickname: "Bob".into() },
        ClientMsg::Ping { nonce: 5 },
        ClientMsg::Bye,
        ClientMsg::FightReady { change: 2, packs: vec![pack()] },
        // appended after 0.1.4 (not in its frozen table)
        ClientMsg::Skin(vec![1, 2, 3]),
        ClientMsg::Signs { run_id: 3, seek_epoch: 2, signs: [1, 0, 6, 0, 0, 0, 0, 0] },
    ]
}

fn host_ctls() -> Vec<HostCtl> {
    vec![
        HostCtl::SetSeatPolicy(SeatPolicy::HostAssigns),
        HostCtl::AssignSeat { client: 2, slot: Some(Slot::R1) },
        HostCtl::FillBots,
        HostCtl::Kick { client: 2 },
        HostCtl::Ban { client: 3 },
        HostCtl::SetNickname { client: 2, nickname: "Cy".into() },
        HostCtl::SetAdmin { client: 2, admin: true },
        HostCtl::StartRun(request()),
        HostCtl::StopRun,
        HostCtl::Pause,
        HostCtl::Resume,
        HostCtl::SetSpeed { num: 1, den: 2 },
        HostCtl::SeekTo { tick: 1200 },
        HostCtl::SetChoice { key: "north".into(), setting: ChoiceSetting::Random },
        HostCtl::SetPartyOrder(Slot::ALL),
        HostCtl::SetImmortalPlayers(true),
        HostCtl::SetImmortalBots(true),
        HostCtl::Retry { new_seed: true, keep_log: false },
        HostCtl::LockLobby(true),
        HostCtl::SetOption { key: "aid".into(), value: OptionValue::Bool(true) },
        HostCtl::ChangeFight(request()),
    ]
}

fn host_msgs() -> Vec<HostMsg> {
    let mut v = vec![
        HostMsg::Welcome { client: 1, nickname: "Ann".into(), rejoin_token: 5, host_app_version: "0.1.4".into(), packs: vec![pack()], lobby: lobby() },
        HostMsg::Reject(RejectReason::ProtocolMismatch { host: PROTOCOL_VERSION }),
        HostMsg::Lobby(lobby()),
        HostMsg::PackMismatch { pack: "tea".into(), host: pack(), yours: None },
        HostMsg::RunStarted { run_id: 3, config: RunConfig::new(RunMode::FullPull, "lpdu"), pack: pack(), state: view() },
        HostMsg::Frame { run_id: 3, seek_epoch: 2, tick: 700, events: Vec::new(), delta: delta() },
        HostMsg::FullState { run_id: 3, seek_epoch: 2, tick: 700, state: view() },
        HostMsg::Time(TimeState { paused: true, speed_num: 1, speed_den: 1, tick: 700, seeking: false, seek_epoch: 2, branch_end: Some(900) }),
        HostMsg::Kicked,
        HostMsg::Banned,
        HostMsg::Ping { nonce: 8 },
        HostMsg::Pong { nonce: 8 },
        HostMsg::Error(ProtocolError::RunFailed { detail: "x".into() }),
        HostMsg::NewFight(FightChange {
            id: 2,
            pack: pack(),
            mode: RunMode::Phase { phase: "p2".into(), start: "pull".into() },
            strat: "lpdu".into(),
            timeout_s: 20.0,
        }),
    ];
    // appended after 0.1.4 (not in its frozen table)
    v.push(HostMsg::Skin(vec![1, 2, 3]));
    v.push(HostMsg::Signs([1, 0, 6, 0, 0, 0, 0, 0]));
    v
}

/// (name, bytes) of every frame, in a stable order. The name is the one of the frozen tables.
fn current_frames() -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    for m in client_msgs() {
        out.push((format!("c.{}", client_name(&m)), msg::encode(&m)));
    }
    for c in host_ctls() {
        out.push((format!("ctl.{}", ctl_name(&c)), msg::encode(&ClientMsg::HostCtl(c))));
    }
    for m in host_msgs() {
        out.push((format!("h.{}", host_name(&m)), msg::encode(&m)));
    }
    out
}

/// Exhaustive on purpose: a new variant must be added here, to the lists above and, at the next release, to a frozen table.
fn client_name(m: &ClientMsg) -> &'static str {
    match m {
        ClientMsg::Hello { .. } => "Hello",
        ClientMsg::TakeSeat { .. } => "TakeSeat",
        ClientMsg::Input { .. } => "Input",
        ClientMsg::HostCtl(_) => "HostCtl",
        ClientMsg::Ack { .. } => "Ack",
        ClientMsg::Pong { .. } => "Pong",
        ClientMsg::Rename { .. } => "Rename",
        ClientMsg::Ping { .. } => "Ping",
        ClientMsg::Bye => "Bye",
        ClientMsg::FightReady { .. } => "FightReady",
        ClientMsg::Skin(_) => "Skin",
        ClientMsg::Signs { .. } => "Signs",
    }
}

fn ctl_name(c: &HostCtl) -> &'static str {
    match c {
        HostCtl::SetSeatPolicy(_) => "SetSeatPolicy",
        HostCtl::AssignSeat { .. } => "AssignSeat",
        HostCtl::FillBots => "FillBots",
        HostCtl::Kick { .. } => "Kick",
        HostCtl::Ban { .. } => "Ban",
        HostCtl::SetNickname { .. } => "SetNickname",
        HostCtl::SetAdmin { .. } => "SetAdmin",
        HostCtl::StartRun(_) => "StartRun",
        HostCtl::StopRun => "StopRun",
        HostCtl::Pause => "Pause",
        HostCtl::Resume => "Resume",
        HostCtl::SetSpeed { .. } => "SetSpeed",
        HostCtl::SeekTo { .. } => "SeekTo",
        HostCtl::SetChoice { .. } => "SetChoice",
        HostCtl::SetPartyOrder(_) => "SetPartyOrder",
        HostCtl::SetImmortalPlayers(_) => "SetImmortalPlayers",
        HostCtl::SetImmortalBots(_) => "SetImmortalBots",
        HostCtl::Retry { .. } => "Retry",
        HostCtl::LockLobby(_) => "LockLobby",
        HostCtl::SetOption { .. } => "SetOption",
        HostCtl::ChangeFight(_) => "ChangeFight",
    }
}

fn host_name(m: &HostMsg) -> &'static str {
    match m {
        HostMsg::Welcome { .. } => "Welcome",
        HostMsg::Reject(_) => "Reject",
        HostMsg::Lobby(_) => "Lobby",
        HostMsg::PackMismatch { .. } => "PackMismatch",
        HostMsg::RunStarted { .. } => "RunStarted",
        HostMsg::Frame { .. } => "Frame",
        HostMsg::FullState { .. } => "FullState",
        HostMsg::Time(_) => "Time",
        HostMsg::Kicked => "Kicked",
        HostMsg::Banned => "Banned",
        HostMsg::Ping { .. } => "Ping",
        HostMsg::Pong { .. } => "Pong",
        HostMsg::Error(_) => "Error",
        HostMsg::NewFight(_) => "NewFight",
        HostMsg::Skin(_) => "Skin",
        HostMsg::Signs(_) => "Signs",
    }
}

/// Exhaustive too: the small enums of the handshake and of the errors.
fn reject_name(r: &RejectReason) -> &'static str {
    match r {
        RejectReason::ProtocolMismatch { .. } => "ProtocolMismatch",
        RejectReason::NicknameMissing => "NicknameMissing",
        RejectReason::NicknameInvalid => "NicknameInvalid",
        RejectReason::SessionFull => "SessionFull",
        RejectReason::Kicked => "Kicked",
        RejectReason::LobbyLocked => "LobbyLocked",
        RejectReason::Banned => "Banned",
    }
}

fn error_name(e: &ProtocolError) -> &'static str {
    match e {
        ProtocolError::NotHost => "NotHost",
        ProtocolError::BadMessage => "BadMessage",
        ProtocolError::SeatPolicy => "SeatPolicy",
        ProtocolError::SeatTaken => "SeatTaken",
        ProtocolError::UnknownClient => "UnknownClient",
        ProtocolError::NoRun => "NoRun",
        ProtocolError::BadSpeed => "BadSpeed",
        ProtocolError::RunFailed { .. } => "RunFailed",
        ProtocolError::Forbidden => "Forbidden",
        ProtocolError::NicknameInvalid => "NicknameInvalid",
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Frozen frames
// ---------------------------------------------------------------------------------------------------------------------

/// A frozen table: the frames a released version emits for the values above (hex).
struct Era {
    version: &'static str,
    frames: &'static str,
}

const ERAS: &[Era] = &[Era { version: "0.1.4", frames: ERA_0_1_4 }];

/// Frames of 0.1.4 (protocol 5), the last published version. Same values as `current_frames`; the only message that
/// changed since is `map_orders`, appended as the last field of `WorldView` and `ViewDelta` (one byte more at the end of
/// `h.RunStarted`, `h.Frame` and `h.FullState`).
const ERA_0_1_4: &str = "
c.Hello 000505302e312e3403416e6e010374656105312e322e3301630103746f6b
c.TakeSeat 010105
c.Input 02090200000000000000e03f000000000000e0bf02
c.HostCtl 030703746561000270310770726f7465616e046c70647501056e6f7274680103014d01020001020304050607010361696400010100010270320470756c6c
c.Ack 0437
c.Pong 0504
c.Rename 0603426f62
c.Ping 0705
c.Bye 08
c.FightReady 0902010374656105312e322e33
ctl.SetSeatPolicy 030001
ctl.AssignSeat 0301020106
ctl.FillBots 0302
ctl.Kick 030302
ctl.Ban 030403
ctl.SetNickname 030502024379
ctl.SetAdmin 03060201
ctl.StartRun 030703746561000270310770726f7465616e046c70647501056e6f7274680103014d01020001020304050607010361696400010100010270320470756c6c
ctl.StopRun 0308
ctl.Pause 0309
ctl.Resume 030a
ctl.SetSpeed 030b0102
ctl.SeekTo 030cb009
ctl.SetChoice 030d056e6f72746800
ctl.SetPartyOrder 030e0001020304050607
ctl.SetImmortalPlayers 030f01
ctl.SetImmortalBots 031001
ctl.Retry 03110100
ctl.LockLobby 031201
ctl.SetOption 0313036169640001
ctl.ChangeFight 031403746561000270310770726f7465616e046c70647501056e6f7274680103014d01020001020304050607010361696400010100010270320470756c6c
h.Welcome 000103416e6e0505302e312e34010374656105312e322e330000020101000000000000010103416e6e010100010c01010103746561000270310770726f7465616e046c70647501056e6f7274680103014d01020001020304050607010361696400010100010270320470756c6c01
h.Reject 010005
h.Lobby 020000020101000000000000010103416e6e010100010c01010103746561000270310770726f7465616e046c70647501056e6f7274680103014d01020001020304050607010361696400010100010270320470756c6c01
h.PackMismatch 03037465610374656105312e322e3300
h.RunStarted 040302046c7064750100000000000000000000000102030405060700000000000374656105312e322e3301d804bc050000000000002940bd05000000000000000000000201056e6f72746803010361696400010100040001010a140104626f7373010701028a050000000000000840
h.Frame 050302bc050001d804bc050000000000002940bd0501010101010201010a14000107008a05000000000000e03f0103091200e807010109000000000000594000000000000059c0000000000000f03f0000000000000001040001010201056e6f72746803010101036169640000
h.FullState 060302bc0501d804bc050000000000002940bd05000000000000000000000201056e6f72746803010361696400010100040001010a140104626f7373010701028a050000000000000840
h.Time 07010101bc050002018407
h.Kicked 08
h.Banned 09
h.Ping 0a08
h.Pong 0b08
h.Error 0c070178
h.NewFight 0d020374656105312e322e33010270320470756c6c046c7064750000000000003440
";

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex")).collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn era_lines(e: &Era) -> Vec<(&'static str, Vec<u8>)> {
    e.frames.lines().filter(|l| !l.trim().is_empty()).map(|l| {
        let (name, h) = l.split_once(' ').expect("name and hex");
        (name, unhex(h))
    }).collect()
}

/// Prints the table of the current frames (to freeze a released version, see the header of this file).
#[test]
#[ignore]
fn print_current_frames() {
    for (name, bytes) in current_frames() {
        println!("{name} {}", hex(&bytes));
    }
}

/// An older exe talks to a newer one: every frame the newer one emits starts with the bytes the older one emitted for
/// the same value, so the older reader (which stops after its last field) reads the same thing.
#[test]
fn current_frames_extend_every_era_frame() {
    let now = current_frames();
    for era in ERAS {
        for (name, old) in era_lines(era) {
            let cur = &now.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("{name} no longer exists (a variant moved or was removed)")).1;
            assert!(cur.starts_with(&old), "{} {name}: the frame of {} is not a prefix of today's ({} vs {} bytes): a field was added in the middle, a variant moved, or an encoding changed", era.version, era.version, old.len(), cur.len());
            assert!(cur.len() - old.len() <= 16, "{name}: {} bytes appended since {}", cur.len() - old.len(), era.version);
        }
    }
}

/// A newer exe talks to an older one: a frame of an older version (it ends before the fields added since) is read, the
/// added fields take their default, the rest is what was sent.
#[test]
fn era_frames_are_read_with_defaults() {
    for era in ERAS {
        for (name, old) in era_lines(era) {
            let now_value = |n: &str| current_frames().into_iter().find(|(k, _)| k == n).unwrap().1;
            // today's frame of the same value, whose appended fields hold their defaults: reading the old frame must give the same
            let want = now_value(name);
            let (kind, _) = name.split_once('.').unwrap();
            match kind {
                "h" => assert_eq!(msg::decode::<HostMsg>(&old), msg::decode::<HostMsg>(&want), "{} {name}", era.version),
                _ => assert_eq!(msg::decode::<ClientMsg>(&old), msg::decode::<ClientMsg>(&want), "{} {name}", era.version),
            }
            let ok = match kind {
                "h" => msg::decode::<HostMsg>(&old).is_some(),
                _ => msg::decode::<ClientMsg>(&old).is_some(),
            };
            assert!(ok, "{} {name}: the frame of that version no longer decodes (a field was added without a default at the end)", era.version);
        }
    }
}

/// The tolerant reading never turns garbage or a frame cut inside a field of an earlier part into a message.
#[test]
fn damaged_frames_are_still_refused() {
    assert_eq!(msg::decode::<ClientMsg>(&[0xFF, 0xFF, 0x01]), None);
    assert_eq!(msg::decode::<HostMsg>(&[]), None);
    let full = msg::encode(&HostMsg::Time(TimeState { paused: true, speed_num: 1, speed_den: 1, tick: 700, seeking: false, seek_epoch: 2, branch_end: Some(900) }));
    assert!(msg::decode::<HostMsg>(&full[..full.len() - 3]).is_none());
    let f = msg::encode(&HostMsg::Frame { run_id: 3, seek_epoch: 2, tick: 700, events: Vec::new(), delta: delta() });
    assert!(msg::decode::<HostMsg>(&f[..6]).is_none(), "cut inside the header of the frame");
}

/// The small enums of the handshake keep their wire numbers (a reject must stay readable by every version).
#[test]
fn reject_and_error_numbers_are_frozen() {
    let rejects = [
        RejectReason::ProtocolMismatch { host: 5 },
        RejectReason::NicknameMissing,
        RejectReason::NicknameInvalid,
        RejectReason::SessionFull,
        RejectReason::Kicked,
        RejectReason::LobbyLocked,
        RejectReason::Banned,
    ];
    for (i, r) in rejects.iter().enumerate() {
        let b = msg::encode(&HostMsg::Reject(r.clone()));
        assert_eq!(b[..2], [1, i as u8], "{}", reject_name(r));
    }
    let errors = [
        ProtocolError::NotHost,
        ProtocolError::BadMessage,
        ProtocolError::SeatPolicy,
        ProtocolError::SeatTaken,
        ProtocolError::UnknownClient,
        ProtocolError::NoRun,
        ProtocolError::BadSpeed,
        ProtocolError::RunFailed { detail: String::new() },
        ProtocolError::Forbidden,
        ProtocolError::NicknameInvalid,
    ];
    for (i, e) in errors.iter().enumerate() {
        let b = msg::encode(&HostMsg::Error(e.clone()));
        assert_eq!(b[..2], [12, i as u8], "{}", error_name(e));
    }
}

/// A field that the frame does carry is read, not replaced by the default.
#[test]
fn appended_fields_are_read_when_present() {
    let mut d = delta();
    d.tank_cues = vec![TankCue { slot: Slot::T2, order: TankOrder::Shirk(Slot::T1), at: 400, until: 520 }];
    d.personal_jobs.insert(Slot::T2, 32);
    d.map_orders = vec![MapOrderRec { phase: 1, tick: 500, index: 5, state: 1, flag: 2 }];
    d.model_states = vec![ModelStateRec { phase: 2, tick: 900, npc: NpcId { index: 3, gen: 0 }, state: 27 }];
    let m = HostMsg::Frame { run_id: 1, seek_epoch: 0, tick: 1, events: Vec::new(), delta: d };
    assert_eq!(msg::decode::<HostMsg>(&msg::encode(&m)), Some(m));
    let mut v = view();
    v.tank_cues = vec![TankCue { slot: Slot::T1, order: TankOrder::Invuln(Text::key("hit")), at: 700, until: 790 }];
    v.personal_jobs.insert(Slot::T1, 21);
    v.map_orders = vec![MapOrderRec { phase: 1, tick: 500, index: 5, state: 1, flag: 2 }];
    v.model_states = vec![ModelStateRec { phase: 2, tick: 900, npc: NpcId { index: 3, gen: 0 }, state: 27 }];
    let m = HostMsg::FullState { run_id: 1, seek_epoch: 0, tick: 1, state: v };
    assert_eq!(msg::decode::<HostMsg>(&msg::encode(&m)), Some(m));
}

#[test]
fn old_frames_default_to_no_cues_and_current_deltas_clear_them() {
    for msg in [
        HostMsg::Frame { run_id: 1, seek_epoch: 0, tick: 1, events: Vec::new(), delta: delta() },
        HostMsg::FullState { run_id: 1, seek_epoch: 0, tick: 1, state: view() },
    ] {
        let bytes = msg::encode(&msg);
        assert_eq!(msg::decode::<HostMsg>(&bytes[..bytes.len() - 1]), Some(msg));
    }

    let mut local = view();
    let mut remote = local.clone();
    let mut base = delta::Baseline::default();
    let npc = NpcId { index: 3, gen: 0 };
    local.tank_cues = vec![TankCue { slot: Slot::T2, order: TankOrder::SwapIn(npc), at: 230, until: 360 }];
    local.personal_jobs.insert(Slot::T2, 19);
    for _ in 0..2 {
        let frame = base.delta(&delta::Projection::of(&local), Default::default());
        delta::apply_delta(&mut remote, &frame);
        assert_eq!(remote.tank_cues, local.tank_cues);
        assert_eq!(remote.personal_jobs, local.personal_jobs);
        local.personal_jobs.clear();
        local.tank_cues.clear();
    }
}

#[test]
fn lobby_includes_the_ordered_party_jobs() {
    let mut r = request();
    r.options.insert("_party_jobs".into(), OptionValue::Jobs([19, 32, 24, 40, 20, 42, 31, 25]));
    assert_eq!(msg::decode::<RunRequest>(&msg::encode(&r)), Some(r));
}

/// A frame of 0.1.5 (it holds `map_orders` and ends before `model_states`, appended after it) is read by this exe: the new list is empty
/// and `map_orders` is kept; and the frame this exe writes for the same value starts with those bytes (an older exe stops before the new field).
#[test]
fn a_frame_that_ends_before_the_model_states_is_read_with_an_empty_list() {
    let mut d = delta();
    d.map_orders = vec![MapOrderRec { phase: 1, tick: 500, index: 5, state: 1, flag: 2 }];
    let m = HostMsg::Frame { run_id: 1, seek_epoch: 0, tick: 1, events: Vec::new(), delta: d };
    let new = msg::encode(&m);
    // Model states, tank cues and personal jobs were absent. Each takes one byte when empty.
    let old = &new[..new.len() - 3];
    assert_eq!(msg::decode::<HostMsg>(old), Some(m.clone()));
    let mut with = m;
    if let HostMsg::Frame { delta, .. } = &mut with {
        delta.model_states = vec![ModelStateRec { phase: 2, tick: 900, npc: NpcId { index: 3, gen: 0 }, state: 27 }];
    }
    assert!(msg::encode(&with).starts_with(old), "a field added in the middle");
}

/// A full state that predates recent actions, tank cues and personal jobs defaults them to
/// empty lists and keeps the rest. A full state that carries the events
/// reads them back and starts with the bytes of the shorter one.
#[test]
fn a_full_state_that_ends_before_the_recent_actions_is_read_with_an_empty_list() {
    let mut v = view();
    v.model_states = vec![ModelStateRec { phase: 2, tick: 900, npc: NpcId { index: 3, gen: 0 }, state: 27 }];
    let m = HostMsg::FullState { run_id: 1, seek_epoch: 0, tick: 1, state: v.clone() };
    let new = msg::encode(&m);
    let old = &new[..new.len() - 3];
    assert_eq!(msg::decode::<HostMsg>(old), Some(m));
    v.recent_actions = vec![StampedEvent {
        frame: 5,
        phase_tick: 640,
        pull_offset: 0.0,
        ev: SimEvent::ActionEffect { src: EntityRef::Npc(NpcId { index: 1, gen: 0 }), aid: 18581, targets: vec![EntityRef::Player(Slot::ALL[0])], pos: None },
    }];
    let with = HostMsg::FullState { run_id: 1, seek_epoch: 0, tick: 1, state: v };
    assert!(msg::encode(&with).starts_with(old), "a field added in the middle");
    assert_eq!(msg::decode::<HostMsg>(&msg::encode(&with)), Some(with));
}
