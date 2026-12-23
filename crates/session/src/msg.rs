//! Messages host <-> client (04 §4). Encoding: postcard, one frame = one message.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use xivsim_sim_core::view::WorldView;
use xivsim_sim_core::{ChoiceSetting, CommandKind, RunConfig, RunMode, Slot, StampedEvent};

use crate::delta::ViewDelta;
use crate::signs::Signs;

/// `PROTOCOL_VERSION` (04 §3.2). 2: `CommandKind::UseAction` carries the player's target (R26; postcard has no field
/// defaults, so the frame layout changed). 3: the host can change the fight inside a live session (`HostCtl::ChangeFight`,
/// `HostMsg::NewFight`, `ClientMsg::FightReady`, `SessionPhase::Loading`). 4: `RunRequest::begin`, the start point chosen at
/// launch that a retry goes back to (R38; the frame layout changed). 5: multiplayer panel: `HostCtl::{Ban, SetNickname, SetAdmin}`, `HostMsg::{Banned, Ping}`, `ClientMsg::Pong`, `RejectReason::Banned`, `ClientInfo::{admin, ping_ms: Option}`; `PackVersion` is the pack id and its declared version only (no content hash), still 5 as 5 was not published. Evolution rule (docs/tech/multiplayer.md, frozen by `tests/wire.rs`): a message only grows at its end, with `serde_util::tail` as default reader; a variant goes after the others; anything else raises this number.
pub const PROTOCOL_VERSION: u16 = 5;

/// How long the host waits for the seated guests to load a new fight before it starts it anyway, s. 20 s covers a
/// pack read from a slow disk or downloaded by the browser; a guest that is not ready then watches (its seat goes to a
/// bot until it answers).
pub const FIGHT_LOAD_TIMEOUT_S: f64 = 20.0;

/// Session-wide id of a connected client, independent of the per-transport `PeerId` (04 §2).
pub type ClientId = u32;

/// 03 §6: pack id and its declared version (`[pack].version` of `pack.toml`). Two copies of a pack are compatible when
/// both are equal, whatever the form they come in (folder, public archive, full archive; with or without the game
/// files). The version is raised by us with every change of the simulation result or of the message decoding
/// (docs/tech/pack-format.md).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackVersion {
    pub id: String,
    pub version: String,
}

// ---------------------------------------------------------------------------------------------------------------------
// Client -> host
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClientMsg {
    Hello {
        protocol: u16,
        app_version: String,
        nickname: String,
        packs: Vec<PackVersion>,
        rejoin_token: Option<u64>,
        admin_token: Option<String>,
    },
    /// Free seating: ask for a seat (None = stand up / spectate).
    TakeSeat { slot: Option<Slot> },
    /// Inputs for the seat the host gave this client. `seq` increases by 1 per message.
    Input { seq: u32, cmds: Vec<CommandKind> },
    /// Host-only messages are rejected (`Error(NotHost)`) when sent by a non-host client.
    HostCtl(HostCtl),
    Ack { last_tick: u64 },
    /// Answer to `HostMsg::Ping` (the host measures the round trip of every client).
    Pong { nonce: u32 },
    /// The client changes its own nickname (checked like a typed one, de-duplicated against the others).
    Rename { nickname: String },
    Ping { nonce: u32 },
    Bye,
    /// Answer to `HostMsg::NewFight`: this client has done what it can for fight change `change` (mounted the pack when
    /// it has it, built its screen). `packs` = the pack versions it holds now; when they do not match the host's it
    /// stays connected and watches.
    FightReady { change: u32, packs: Vec<PackVersion> },
    /// A frame of the appearance sharing (`xivsim_skinshare::msg`, docs/tech/skin-share.md). Added LAST (the wire numbers of
    /// the variants above do not move) and only ever sent to a host that announced `skin/1` in `Welcome.host_app_version`.
    Skin(Vec<u8>),
    /// The party signs this client places now (`signs.rs`), for the run and the seek epoch it sees: the host drops a request made
    /// before a restart or a rewind. Added LAST, only sent to a host that announced `signs/1`.
    Signs { run_id: u32, seek_epoch: u32, signs: Signs },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum HostCtl {
    SetSeatPolicy(SeatPolicy),
    AssignSeat { client: ClientId, slot: Option<Slot> },
    /// every empty seat -> Bot
    FillBots,
    /// the client is removed; it may come back
    Kick { client: ClientId },
    /// the client is removed and cannot join this session again (see `Host::ban_keys`)
    Ban { client: ClientId },
    /// the host (or an admin) gives the client another nickname, checked like a typed one; the client may change it later
    SetNickname { client: ClientId, nickname: String },
    /// only the host: gives or takes the admin rights (time control and member management)
    SetAdmin { client: ClientId, admin: bool },
    /// fight / mechanic / start point / strat / choice tokens
    StartRun(RunRequest),
    /// back to the lobby
    StopRun,
    Pause,
    Resume,
    /// 1/4 .. 4/1
    SetSpeed { num: u16, den: u16 },
    /// rewind or fast-forward (§6)
    SeekTo { tick: u64 },
    /// token for the NEXT attempt
    SetChoice { key: String, setting: ChoiceSetting },
    /// party-list order of the NEXT attempt (RunConfig::party_order, 01 §13.4)
    SetPartyOrder([Slot; 8]),
    /// R10 / R12: prevented deaths (practice) of the human-piloted seats for the NEXT attempt
    /// (RunConfig::immortal_players); the same for every client. Old name `SetImmortal` accepted.
    #[serde(alias = "SetImmortal")]
    SetImmortalPlayers(bool),
    /// R12: prevented deaths of the bot seats for the NEXT attempt (RunConfig::immortal_bots)
    SetImmortalBots(bool),
    /// Restart the current run (same tokens), optionally new seed. keep_log = true: the command log is kept and
    /// replayed (hot reload, "replay up to here", §6) ; false: a fresh attempt (user retry).
    Retry { new_seed: bool, keep_log: bool },
    /// Not in 04 §4.1 (added): 04 §7 says the host can lock the lobby (`Reject(LobbyLocked)`) but names no message.
    LockLobby(bool),
    /// R9: a pack option for the NEXT attempt (`RunRequest::options`, read by the scripts through `option(id)`). Added
    /// last so the earlier variants keep their wire numbers.
    SetOption { key: String, value: xivsim_sim_core::OptionValue },
    /// Another fight / phase / start point / strat / mode inside the live session (protocol 3): nobody leaves, seats and
    /// nicknames stay, the choices go back to the request's. The host announces it (`HostMsg::NewFight`), waits for the
    /// guests' `FightReady` (at most `FIGHT_LOAD_TIMEOUT_S`) and then starts it like `StartRun`.
    ChangeFight(RunRequest),
}

// ---------------------------------------------------------------------------------------------------------------------
// Host -> client
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)]
pub enum HostMsg {
    Welcome {
        client: ClientId,
        nickname: String,
        rejoin_token: u64,
        host_app_version: String,
        packs: Vec<PackVersion>,
        lobby: LobbyState,
    },
    Reject(RejectReason),
    Lobby(LobbyState),
    PackMismatch { pack: String, host: PackVersion, yours: Option<PackVersion> },
    /// New run (start, retry, mechanic switch, hot reload). Clients reset their view.
    RunStarted { run_id: u32, config: RunConfig, pack: PackVersion, state: WorldView },
    /// One batch per send period (§5): events of every simulated tick since the last batch + the state delta.
    Frame { run_id: u32, seek_epoch: u32, tick: u64, events: Vec<StampedEvent>, delta: ViewDelta },
    /// Full state after a seek (rewind / fast-forward), a resync request, or a late join.
    FullState { run_id: u32, seek_epoch: u32, tick: u64, state: WorldView },
    Time(TimeState),
    Kicked,
    /// removed for good: `Banned` is what the client shows (and what a new `Hello` gets as `Reject(Banned)`)
    Banned,
    /// round trip probe: the client answers `ClientMsg::Pong` with the same nonce
    Ping { nonce: u32 },
    Pong { nonce: u32 },
    Error(ProtocolError),
    /// The host changes the fight (protocol 3): load it, then answer `FightReady`. Until the next `RunStarted` the old
    /// run is over for everyone.
    NewFight(FightChange),
    /// A frame of the appearance sharing, added LAST; only sent to a client that announced `skin/1` in `Hello.app_version`.
    Skin(Vec<u8>),
    /// The party signs everybody sees (`signs.rs`). Added LAST, only sent to a client that announced `signs/1`.
    Signs(Signs),
}

/// What a client needs to get ready for the host's next fight.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FightChange {
    /// grows with every change of the session; the answer quotes it
    pub id: u32,
    /// the host's version of the pack (id, version, logic hash)
    pub pack: PackVersion,
    /// fight / phase / start point / mechanic
    pub mode: RunMode,
    pub strat: String,
    /// the host starts anyway after this many seconds
    pub timeout_s: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RejectReason {
    ProtocolMismatch { host: u16 },
    NicknameMissing,
    NicknameInvalid,
    SessionFull,
    Kicked,
    LobbyLocked,
    /// the host banned this client (or the connection it resumes) from the session
    Banned,
}

/// Errors answered to one client. Not detailed in 04 (only `NotHost` is named, §4.1): the list is ours.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProtocolError {
    /// host-only message from a non-host client
    NotHost,
    /// message before `Welcome`, or undecodable
    BadMessage,
    /// `TakeSeat` while the policy is `HostAssigns`
    SeatPolicy,
    /// seat already held by a human
    SeatTaken,
    UnknownClient,
    /// time control or retry without a run
    NoRun,
    /// speed outside 1/4 .. 4
    BadSpeed,
    /// the run could not start (unknown pack / selection, script error at start). `detail` = technical message for
    /// the log; the interface shows its own i18n text.
    RunFailed { detail: String },
    /// a management command from a client without the right (or aimed at someone it may not touch); nothing was done
    Forbidden,
    /// `SetNickname` with a nickname the normal rules refuse
    NicknameInvalid,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeState {
    pub paused: bool,
    pub speed_num: u16,
    pub speed_den: u16,
    pub tick: u64,
    pub seeking: bool,
    pub seek_epoch: u32,
    /// last tick of the kept future branch, §6
    pub branch_end: Option<u64>,
}

// ---------------------------------------------------------------------------------------------------------------------
// Lobby
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LobbyState {
    pub phase: SessionPhase,
    pub seat_policy: SeatPolicy,
    /// Slot order
    pub seats: [Seat; 8],
    pub clients: Vec<ClientInfo>,
    /// selected fight / mechanic / strat / tokens
    pub run: Option<RunRequest>,
    /// Not in 04 §4.3 (added with `HostCtl::LockLobby`).
    pub locked: bool,
}

impl Default for LobbyState {
    fn default() -> LobbyState {
        LobbyState {
            phase: SessionPhase::Lobby,
            seat_policy: SeatPolicy::Free,
            seats: [Seat::Empty; 8],
            clients: Vec::new(),
            run: None,
            locked: false,
        }
    }
}

impl LobbyState {
    pub fn seat_of(&self, client: ClientId) -> Option<Slot> {
        Slot::ALL.into_iter().find(|s| self.seats[s.index()] == Seat::Human(client))
    }
    pub fn client(&self, client: ClientId) -> Option<&ClientInfo> {
        self.clients.iter().find(|c| c.id == client)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionPhase {
    Lobby,
    Running,
    Paused,
    Seeking,
    /// the host changed the fight and waits for the guests to load it (`HostCtl::ChangeFight`)
    Loading,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SeatPolicy {
    Free,
    HostAssigns,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Seat {
    Empty,
    Bot,
    Human(ClientId),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientInfo {
    pub id: ClientId,
    pub nickname: String,
    pub is_host: bool,
    pub seat: Option<Slot>,
    /// round trip measured by the host (ms); None until the first answer
    pub ping_ms: Option<u32>,
    /// holds the admin rights given by the host
    pub admin: bool,
    pub pack_ok: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunRequest {
    pub pack: String,
    /// 01 §13.4
    pub mode: RunMode,
    pub strat: String,
    /// tokens
    pub choices: BTreeMap<String, ChoiceSetting>,
    /// None = new seed drawn by the host, shown to all
    pub seed: Option<u64>,
    /// "your" slot; default = host's seat, else T1
    pub focus: Option<Slot>,
    /// -> RunConfig::party_order ; default seat order (saved_variables.gd:42)
    pub party_order: [Slot; 8],
    /// -> RunConfig::options: values of the pack's own options (R9, `RunDefs::options`); left out = default
    #[serde(default)]
    pub options: BTreeMap<String, xivsim_sim_core::OptionValue>,
    /// -> RunConfig::immortal_players / immortal_bots (R10 / R12, practice: prevented deaths of the human-piloted
    /// seats / of the bot seats)
    #[serde(default, alias = "immortal")]
    pub immortal_players: bool,
    #[serde(default)]
    pub immortal_bots: bool,
    /// Starting point of a `FullPull` the player chose at launch: (phase id, start key). The host seeks there right
    /// after every start of the run, Retry included (R38), whatever the strip was moved to meanwhile. Ignored for
    /// the other modes (they start at their own point).
    #[serde(default)]
    pub begin: Option<(String, String)>,
}

impl RunRequest {
    pub fn new(pack: impl Into<String>, mode: RunMode, strat: impl Into<String>) -> RunRequest {
        RunRequest {
            pack: pack.into(),
            mode,
            strat: strat.into(),
            choices: BTreeMap::new(),
            seed: None,
            focus: None,
            party_order: Slot::ALL,
            options: BTreeMap::new(),
            immortal_players: false,
            immortal_bots: false,
            begin: None,
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Encoding
// ---------------------------------------------------------------------------------------------------------------------

pub fn encode<T: Serialize>(msg: &T) -> Vec<u8> {
    // postcard only fails on unsupported serde features (none in these types) or a full fixed buffer (not used).
    postcard::to_allocvec(msg).expect("session message is postcard-encodable")
}

pub fn decode<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Option<T> {
    postcard::from_bytes(bytes).ok()
}

/// The protocol version announced by a `ClientMsg::Hello` frame, read without decoding the rest of it: `Hello` is the
/// first variant and `protocol` its first field, so every version of the protocol writes them the same way. Lets the
/// host answer a client of another protocol with `Reject(ProtocolMismatch)` even when the rest of its Hello has another
/// layout. `None` when the frame is not a Hello.
pub fn peek_hello_protocol(bytes: &[u8]) -> Option<u16> {
    match postcard::take_from_bytes::<(u32, u16)>(bytes) {
        Ok(((0, protocol), _)) => Some(protocol),
        _ => None,
    }
}
