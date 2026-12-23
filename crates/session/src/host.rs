//! The authoritative host (04 §1, §6, §7, §8): owns the `Sim` and its scripts, applies the clients' intentions,
//! controls time and broadcasts state. Driven by `poll(now_s)`; no thread, no clock of its own.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use xivsim_sim_core::view::WorldView;
use xivsim_sim_core::{CommandKind, Pilot, PhaseDef, PlayerCommand, RunConfig, RunMode, Scripts, Sim, Slot, StampedEvent, Vec2, World};

use crate::delta::{Baseline, Projection, Versioner};
use crate::library::{PackLibrary, COMMON_PACK};
use crate::msg::{
    decode, encode, peek_hello_protocol, ClientId, ClientInfo, ClientMsg, FightChange, HostCtl, HostMsg, LobbyState,
    PackVersion, ProtocolError, RejectReason, RunRequest, Seat, SeatPolicy, SessionPhase, TimeState, FIGHT_LOAD_TIMEOUT_S,
    PROTOCOL_VERSION,
};
use crate::nick::{dedupe_nickname, validate_nickname};
use crate::record::{JournalRecorder, JournalSpec};
use crate::transport::{Channel, PeerId, Transport, TransportEvent, TransportRole};

mod practice;

// ---------------------------------------------------------------------------------------------------------------------
// Constants (04 §4.1, §6; values chosen without measurement, 04 §10)
// ---------------------------------------------------------------------------------------------------------------------

/// Most commands in one `Input` (04 §4.1, §10.8).
pub const MAX_CMDS_PER_INPUT: usize = 16;
/// Most commands per second and per client (04 §4.1, §10.8).
pub const MAX_CMDS_PER_SECOND: u32 = 120;
/// Silence after which the seat's `Move` is reset (04 §4.1).
pub const SILENCE_ZERO_S: f64 = 2.0;
/// Silence after which the client is treated as disconnected (04 §4.1).
pub const SILENCE_DROP_S: f64 = 10.0;
/// Most ticks per `poll` in normal play (04 §6).
pub const MAX_TICKS_PER_POLL: u32 = 8;
/// Ticks per `poll` while seeking (04 §6).
pub const SEEK_TICKS_PER_POLL: u32 = 600;
/// Period of the host's round trip probe of each remote client, s. The result is published to everybody in the lobby state.
pub const PING_EVERY_S: f64 = 2.0;
/// Most refusals of management commands the host keeps for the log (the application drains them each frame).
const DENIED_KEPT: usize = 64;

#[derive(Clone, Debug)]
pub struct HostConfig {
    pub app_version: String,
    /// The host's own nickname: required to accept remote players (04 §3.1), unless headless (`admin_token`).
    pub nickname: Option<String>,
    pub max_clients: u8,
    /// 2 (30 Hz)
    pub send_every_ticks_remote: u32,
    /// 1
    pub send_every_ticks_local: u32,
    /// headless host only, §2
    pub admin_token: Option<String>,
    /// Option of 04 §6: keep humans still (`Move { dir: 0 }`) instead of handing them to the bots during a
    /// fast-forward beyond the kept branch.
    pub ff_keep_humans_still: bool,
    /// Interactive training: draw again on crossing a mechanic's start backwards.
    /// Exact replay tools and headless journal comparisons keep this off.
    pub practice_rewinds: bool,
    /// World snapshot period in ticks: 60 (04 §6, §10.4).
    pub snapshot_every: u64,
    /// Most snapshots kept besides the pinned snapshot 0: 1800 = 30 min (04 §6, §10.4).
    pub snapshot_ring: usize,
    /// Accept and relay personal appearances (`skin/1`): announced to the clients in the version text. Default on.
    pub skin_share: bool,
}

impl Default for HostConfig {
    fn default() -> HostConfig {
        HostConfig {
            app_version: String::new(),
            nickname: None,
            max_clients: 8,
            send_every_ticks_remote: 2,
            send_every_ticks_local: 1,
            admin_token: None,
            ff_keep_humans_still: false,
            practice_rewinds: false,
            snapshot_every: 60,
            snapshot_ring: 1800,
            skin_share: true,
        }
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum HostError {
    /// 04 §3.1: nobody can host a network session without a nickname.
    #[error("a valid host nickname (or an admin token for a headless host) is required to accept remote players")]
    NicknameRequired,
}

/// Result of [`Host::run_to_end`].
#[derive(Clone, Debug, PartialEq)]
pub struct RunSummary {
    pub ended: bool,
    pub clean: bool,
    pub fail_count: u32,
    pub ticks: u64,
    pub script_error: bool,
}

// ---------------------------------------------------------------------------------------------------------------------
// Internal state
// ---------------------------------------------------------------------------------------------------------------------

struct TransportSlot {
    t: Box<dyn Transport>,
    role: TransportRole,
}

struct ClientRec {
    id: ClientId,
    transport: usize,
    peer: PeerId,
    local: bool,
    welcomed: bool,
    nickname: String,
    is_host: bool,
    packs: Vec<PackVersion>,
    rejoin_token: u64,
    last_heard: f64,
    last_seq: Option<u32>,
    /// Remember the player's class between attempts and during the lobby.
    equipped: Option<u8>,
    rate_window: f64,
    rate_count: u32,
    /// rejected messages (non-finite values, forbidden commands, flooding)
    abuse: u32,
    move_zeroed: bool,
    send_every: u32,
    ticks_since_send: u32,
    events: Vec<StampedEvent>,
    baseline: Baseline,
    last_ack: u64,
    pack_ok: bool,
    /// holds the admin rights the host gave (`HostCtl::SetAdmin`)
    admin: bool,
    /// the probe in flight: (nonce, host clock when sent)
    ping_out: Option<(u32, f64)>,
    ping_nonce: u32,
    /// smoothed round trip, ms; None until the first answer (never for the local client: no network)
    rtt_ms: Option<f64>,
    /// host clock of the last probe
    ping_at: f64,
    /// it announced `signs/1`
    signs: bool,
}

/// A client that left: its token gives back its nickname and seat (04 §7).
struct Departed {
    token: u64,
    nickname: String,
    seat: Option<Slot>,
    admin: bool,
}

struct Snapshot {
    world: World,
    logic_hash: [u8; 32],
    journal: Option<xivsim_sim_core::journal::JournalMark>,
}

struct RunCtx {
    run_id: u32,
    req: RunRequest,
    config: RunConfig,
    pack: PackVersion,
    sim: Sim,
    scripts: Box<dyn Scripts>,
    /// Steps done since the start = tick of the protocol (`Frame::tick`, `SeekTo`, command log).
    head: u64,
    /// Furthest step simulated on the current branch; > head = kept future branch (04 §6).
    frontier: u64,
    /// (step, command): applied by the step that goes from `step` to `step + 1`. Sorted by step.
    log: Vec<(u64, PlayerCommand)>,
    /// Contiguous ranges originally run as timeline jumps, so rebuilding them produces the same state.
    skipped_steps: Vec<Range<u64>>,
    /// step -> snapshot of the world after that many steps. 0 is pinned.
    snapshots: BTreeMap<u64, Snapshot>,
    ended: bool,
    script_error: bool,
    recorder: Option<JournalRecorder>,
    /// A rewind applied new user settings to some dice. Refresh the clients' active config on arrival.
    choices_changed: bool,
}

impl RunCtx {
    fn logged_at(&self, step: u64) -> Vec<PlayerCommand> {
        let lo = self.log.partition_point(|(s, _)| *s < step);
        let hi = self.log.partition_point(|(s, _)| *s <= step);
        self.log[lo..hi].iter().map(|(_, c)| c.clone()).collect()
    }

    fn head_was_skipped(&self) -> bool {
        let next = self.skipped_steps.partition_point(|range| range.end <= self.head);
        self.skipped_steps.get(next).is_some_and(|range| range.contains(&self.head))
    }

    fn record_skipped_step(&mut self) {
        if let Some(last) = self.skipped_steps.last_mut().filter(|range| range.end == self.head) {
            last.end += 1;
        } else {
            self.skipped_steps.push(self.head..self.head + 1);
        }
    }

    /// A divergence at the head: the kept future branch is cut (04 §6).
    fn cut_branch(&mut self) {
        self.cut_branch_at(self.head);
    }

    fn cut_branch_at(&mut self, h: u64) {
        if self.frontier > h {
            self.log.retain(|(s, _)| *s < h);
            self.skipped_steps.retain(|range| range.start < h);
            if let Some(last) = self.skipped_steps.last_mut() {
                last.end = last.end.min(h);
            }
            self.snapshots.retain(|s, _| *s <= h);
            self.frontier = h;
        }
    }

    fn branch_end(&self) -> Option<u64> {
        (self.frontier > self.head).then_some(self.frontier)
    }
}

/// A fight change announced (`HostCtl::ChangeFight`) and waiting for the clients to load it.
struct FightWait {
    announce: FightChange,
    req: RunRequest,
    /// session clock after which the run starts anyway
    deadline: f64,
    ready: BTreeSet<ClientId>,
}

/// Branch history carried over by `Retry { keep_log: true }`.
struct KeptLog {
    seed: u64,
    practice_rolls: BTreeMap<String, u32>,
    commands: Vec<(u64, PlayerCommand)>,
    skipped_steps: Vec<Range<u64>>,
    frontier: u64,
}

#[derive(Clone, Copy)]
enum StepKind {
    Live,
    Replay,
    Seek,
}

struct SeekState {
    target: u64,
    /// Release any movement present in the historical snapshot before the next live step.
    release_movement: bool,
    /// phase to go back to when the seek is done
    resume: SessionPhase,
    /// first live step of a fast-forward beyond the kept branch already done
    ff_started: bool,
}

/// Keep the latest continuous inputs and equipped class. Never replay a
/// one-shot action that was pressed while paused.
#[derive(Default, Clone)]
struct HeldInput {
    mv: Option<CommandKind>,
    face: Option<CommandKind>,
    job: Option<CommandKind>,
}

impl HeldInput {
    fn remember(&mut self, kind: CommandKind) {
        match kind {
            CommandKind::Move { .. } => self.mv = Some(kind),
            CommandKind::Face { .. } => self.face = Some(kind),
            CommandKind::SetJob(_) => self.job = Some(kind),
            _ => {}
        }
    }
}

pub struct Host {
    config: HostConfig,
    packs: PackLibrary,
    transports: Vec<TransportSlot>,
    clients: Vec<ClientRec>,
    peer_map: BTreeMap<(usize, PeerId), ClientId>,
    next_client: ClientId,
    departed: Vec<Departed>,
    lobby: LobbyState,
    run: Option<RunCtx>,
    next_run_id: u32,
    paused: bool,
    speed: (u16, u16),
    acc: f64,
    last_now: Option<f64>,
    now: f64,
    seek_epoch: u32,
    seeking: Option<SeekState>,
    /// commands for the next step (live play)
    pending: Vec<PlayerCommand>,
    held: [HeldInput; 8],
    versioner: Versioner,
    lobby_dirty: bool,
    time_dirty: bool,
    seed_counter: u64,
    seed_source: Option<Box<dyn FnMut() -> u64>>,
    journal: Option<JournalSpec>,
    token_counter: u64,
    /// logic hashes of the snapshots restored so far (tests of the hot reload rule, 04 §9)
    restored_hashes: Vec<[u8; 32]>,
    /// a fight change waiting for the clients (the run is over, nothing ticks)
    change: Option<FightWait>,
    next_change: u32,
    /// rejoin tokens of the clients the host banned: a `Hello` that resumes one of them is refused (`ban_keys`)
    banned: Vec<u64>,
    /// management commands refused (who, what, why), waiting for the application to log them
    denied: Vec<String>,
    /// host clock of the last lobby publication caused by new ping measures
    ping_published: f64,
    ping_dirty: bool,
    /// the session info (what a visitor with the code sees) may have changed; the last JSON pushed to the transports
    info_dirty: bool,
    info_sent: Option<String>,
    info_at: f64,
    /// who announced which appearance, who speaks `skin/1` (docs/tech/skin-share.md section 2)
    skin: xivsim_skinshare::HostBook,
    /// party signs of the attempt (`signs/1`)
    signs: crate::signs::Board,
    signs_dirty: bool,
}

fn splitmix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn is_finite_cmd(k: &CommandKind) -> bool {
    match k {
        CommandKind::Move { dir } => dir.is_finite(),
        CommandKind::Face { bearing } | CommandKind::Dash { bearing } => bearing.is_finite(),
        _ => true,
    }
}

impl Host {
    pub fn new(config: HostConfig, packs: PackLibrary) -> Host {
        let skin_share = config.skin_share;
        Host {
            config,
            packs,
            transports: Vec::new(),
            clients: Vec::new(),
            peer_map: BTreeMap::new(),
            next_client: 1,
            departed: Vec::new(),
            lobby: LobbyState::default(),
            run: None,
            next_run_id: 1,
            paused: false,
            speed: (1, 1),
            acc: 0.0,
            last_now: None,
            now: 0.0,
            seek_epoch: 0,
            seeking: None,
            pending: Vec::new(),
            held: Default::default(),
            versioner: Versioner::default(),
            lobby_dirty: false,
            time_dirty: false,
            seed_counter: 0,
            seed_source: None,
            journal: None,
            token_counter: 0,
            restored_hashes: Vec::new(),
            change: None,
            next_change: 1,
            banned: Vec::new(),
            denied: Vec::new(),
            ping_published: 0.0,
            ping_dirty: false,
            info_dirty: true,
            info_sent: None,
            info_at: f64::NEG_INFINITY,
            skin: xivsim_skinshare::HostBook::new(xivsim_skinshare::Limits::default(), skin_share),
            signs: Default::default(),
            signs_dirty: false,
        }
    }

    /// The reports of the viewers who refused somebody's appearance since the last call (the application shows them to the
    /// host; each one already sent that player back to the default character for everybody).
    pub fn take_skin_flags(&mut self) -> Vec<xivsim_skinshare::FlagReport> {
        self.skin.take_flags()
    }

    /// The appearance (manifest) a client announced, if the host holds one.
    pub fn skin_manifest_of(&self, client: ClientId) -> Option<&xivsim_skinshare::Manifest> {
        self.skin.manifest_of(client)
    }

    /// The type and version of the appearance a player announced (what the host shows next to the player).
    pub fn skin_kind_of(&self, client: ClientId) -> Option<xivsim_skinshare::AppearanceKind> {
        self.skin.kind_of(client)
    }

    /// Sends what the skin book decided: `to: None` = every welcomed client that announced the capability.
    fn send_skin_outs(&mut self, outs: Vec<xivsim_skinshare::Out>) {
        for o in outs {
            let msg = HostMsg::Skin(xivsim_skinshare::encode(&o.msg));
            match o.to {
                Some(c) => {
                    if self.skin.may_receive(c) {
                        self.send_to(c, &msg);
                    }
                }
                None => {
                    let ids: Vec<ClientId> = self.clients.iter().filter(|c| c.welcomed).map(|c| c.id).collect();
                    for c in ids {
                        if self.skin.may_receive(c) {
                            self.send_to(c, &msg);
                        }
                    }
                }
            }
        }
    }

    /// Replaces the packs the host can start runs from (the application mounted another fight before a
    /// `HostCtl::ChangeFight` to it). The running fight is untouched.
    pub fn set_library(&mut self, packs: PackLibrary) {
        self.packs = packs;
        self.lobby_dirty = true;
    }

    /// A fight change is waiting for the clients to load it.
    pub fn loading(&self) -> bool {
        self.change.is_some()
    }

    /// Adds a transport; peers are mapped to unique ClientIds. Several transports per host (§2).
    /// Not exactly 04 §8 (which returns `usize`): a `Remote` transport is refused without a valid host nickname
    /// (04 §3.1) unless the host is headless (`admin_token`).
    pub fn add_transport(&mut self, transport: Box<dyn Transport>, role: TransportRole) -> Result<usize, HostError> {
        if role == TransportRole::Remote && self.config.admin_token.is_none() {
            let ok = self.config.nickname.as_deref().map(|n| validate_nickname(n).is_ok()).unwrap_or(false);
            if !ok {
                return Err(HostError::NicknameRequired);
            }
        }
        self.transports.push(TransportSlot { t: transport, role });
        if role == TransportRole::Remote {
            self.info_dirty = true;
            self.info_sent = None;
        }
        Ok(self.transports.len() - 1)
    }

    /// Replaces the source of fresh seeds (default: derived from the caller's clock and a counter, since a wasm tab
    /// has no OS entropy without extra crates). The seed is always shown and journaled (04 §7).
    pub fn set_seed_source(&mut self, f: Box<dyn FnMut() -> u64>) {
        self.seed_source = Some(f);
    }

    /// Journal of every run from now on (None = off).
    pub fn set_journal(&mut self, spec: Option<JournalSpec>) {
        self.journal = spec;
    }

    pub fn lobby(&self) -> &LobbyState {
        &self.lobby
    }

    pub fn command_log(&self) -> &[(u64, PlayerCommand)] {
        self.run.as_ref().map(|r| r.log.as_slice()).unwrap_or(&[])
    }

    pub fn time_state(&self) -> TimeState {
        TimeState {
            paused: self.paused,
            speed_num: self.speed.0,
            speed_den: self.speed.1,
            tick: self.run.as_ref().map(|r| r.head).unwrap_or(0),
            seeking: self.seeking.is_some(),
            seek_epoch: self.seek_epoch,
            branch_end: self.run.as_ref().and_then(|r| r.branch_end()),
        }
    }

    /// The running simulation (read only).
    pub fn sim(&self) -> Option<&Sim> {
        self.run.as_ref().map(|r| &r.sim)
    }

    pub fn run_config(&self) -> Option<&RunConfig> {
        self.run.as_ref().map(|r| &r.config)
    }

    pub fn run_ended(&self) -> bool {
        self.run.as_ref().map(|r| r.ended).unwrap_or(false)
    }

    /// Journal of the current run's branch, header and verdict included; stops the journal of this run.
    pub fn take_journal(&mut self) -> Option<String> {
        let r = self.run.as_mut()?;
        let rec = r.recorder.take()?;
        Some(rec.finish(&r.sim.world))
    }

    /// Journal header of the current run, for the caller to fill (mechanic, labels, args...).
    pub fn journal_header_mut(&mut self) -> Option<&mut xivsim_sim_core::journal::Header> {
        self.run.as_mut()?.recorder.as_mut().map(|r| r.header_mut())
    }

    /// (step, logic hash) of the snapshots held.
    pub fn snapshot_hashes(&self) -> Vec<(u64, [u8; 32])> {
        self.run.as_ref().map(|r| r.snapshots.iter().map(|(k, s)| (*k, s.logic_hash)).collect()).unwrap_or_default()
    }

    /// Logic hashes of the snapshots restored so far.
    pub fn restored_hashes(&self) -> &[[u8; 32]] {
        &self.restored_hashes
    }

    /// Rejected messages counted for a client (04 §4.1 "compteur d'abus").
    pub fn abuse_count(&self, client: ClientId) -> Option<u32> {
        self.clients.iter().find(|c| c.id == client).map(|c| c.abuse)
    }

    // -----------------------------------------------------------------------------------------------------------------
    // Poll
    // -----------------------------------------------------------------------------------------------------------------

    /// Processes messages, advances time, sends frames. `now_s`: monotonic seconds from the caller.
    pub fn poll(&mut self, now_s: f64) {
        let dt = match self.last_now {
            Some(l) => (now_s - l).max(0.0),
            None => 0.0,
        };
        self.last_now = Some(now_s);
        self.now = now_s;
        self.process_transports();
        self.liveness();
        self.probe_pings();
        self.finish_change();
        if self.seeking.is_some() {
            self.seek_chunk(SEEK_TICKS_PER_POLL as u64);
        } else if self.lobby.phase == SessionPhase::Running && !self.paused && self.run.as_ref().is_some_and(|r| !r.ended)
        {
            self.acc += dt * self.speed.0 as f64 / self.speed.1 as f64 * xivsim_sim_core::TICK_HZ as f64;
            let mut n = (self.acc + 1e-9).floor() as u32;
            if n > MAX_TICKS_PER_POLL {
                n = MAX_TICKS_PER_POLL;
                self.acc = 0.0;
            } else {
                self.acc = (self.acc - n as f64).max(0.0);
            }
            for _ in 0..n {
                if !self.live_tick() {
                    break;
                }
            }
        }
        self.send_frames();
        self.flush_dirty();
        self.publish_info();
    }

    /// Headless helper (cli, tests): runs as fast as possible until the run ends (no clock, no message processing
    /// besides the frames sent to connected clients).
    pub fn run_to_end(&mut self) -> RunSummary {
        let mut ticks = 0;
        if self.run.is_some() {
            self.seeking = None;
            if self.lobby.phase != SessionPhase::Lobby {
                self.lobby.phase = SessionPhase::Running;
            }
            self.paused = false;
            // A full pull lasts ~18 min (1e5 ticks); the bound only stops a run without end marker.
            while self.run.as_ref().is_some_and(|r| !r.ended) && ticks < 10_000_000 {
                if !self.live_tick() {
                    break;
                }
                ticks += 1;
                self.send_frames();
            }
            self.flush_dirty();
        }
        let r = self.run.as_ref();
        let w = r.map(|r| &r.sim.world);
        RunSummary {
            ended: r.is_some_and(|r| r.ended),
            clean: w.is_some_and(|w| matches!(w.run_state, xivsim_sim_core::RunState::Ended { clean: true })),
            fail_count: w.map(|w| w.fail_count).unwrap_or(0),
            ticks,
            script_error: r.is_some_and(|r| r.script_error),
        }
    }

    /// Hot reload (02 §8): new library, new `RunStarted` with the same tokens and the command log kept; with
    /// `replay_to_here` the host then seeks back to the current head ("replay up to here", 04 §6).
    /// Err = the new code could not start the run (the old run is kept).
    pub fn hot_reload(&mut self, packs: PackLibrary, replay_to_here: bool) -> Result<(), String> {
        self.packs = packs;
        let Some(head) = self.run.as_ref().map(|r| r.head) else { return Ok(()) };
        if let Some(e) = self.retry(false, true) {
            return Err(e);
        }
        if replay_to_here {
            self.start_seek(head);
        }
        self.flush_dirty();
        Ok(())
    }

    // -----------------------------------------------------------------------------------------------------------------
    // Transport and messages
    // -----------------------------------------------------------------------------------------------------------------

    fn process_transports(&mut self) {
        let mut evs = Vec::new();
        for ti in 0..self.transports.len() {
            evs.clear();
            self.transports[ti].t.poll(&mut evs);
            for e in evs.drain(..) {
                match e {
                    TransportEvent::Connected(peer) => self.on_connect(ti, peer),
                    TransportEvent::Disconnected(peer) => {
                        if let Some(cid) = self.peer_map.get(&(ti, peer)).copied() {
                            self.drop_client(cid, false);
                        }
                    }
                    TransportEvent::Message { from, bytes, .. } => {
                        if !self.peer_map.contains_key(&(ti, from)) {
                            self.on_connect(ti, from);
                        }
                        let cid = self.peer_map[&(ti, from)];
                        match decode::<ClientMsg>(&bytes) {
                            Some(m) => self.on_message(cid, m),
                            None => {
                                // a Hello of another protocol may have another layout: say why instead of "bad message"
                                if peek_hello_protocol(&bytes).is_some_and(|p| p != PROTOCOL_VERSION) {
                                    self.reject(cid, RejectReason::ProtocolMismatch { host: PROTOCOL_VERSION });
                                } else {
                                    if let Some(c) = self.client_mut(cid) {
                                        c.abuse += 1;
                                    }
                                    self.send_to(cid, &HostMsg::Error(ProtocolError::BadMessage));
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fn on_connect(&mut self, ti: usize, peer: PeerId) {
        if self.peer_map.contains_key(&(ti, peer)) {
            return;
        }
        let id = self.next_client;
        self.next_client += 1;
        let local = self.transports[ti].role == TransportRole::Local;
        self.peer_map.insert((ti, peer), id);
        self.clients.push(ClientRec {
            id,
            transport: ti,
            peer,
            local,
            welcomed: false,
            nickname: String::new(),
            is_host: false,
            packs: Vec::new(),
            rejoin_token: 0,
            last_heard: self.now,
            last_seq: None,
            equipped: None,
            rate_window: self.now,
            rate_count: 0,
            abuse: 0,
            move_zeroed: false,
            send_every: if local { self.config.send_every_ticks_local } else { self.config.send_every_ticks_remote }
                .max(1),
            ticks_since_send: 0,
            events: Vec::new(),
            baseline: Baseline::default(),
            last_ack: 0,
            pack_ok: true,
            admin: false,
            ping_out: None,
            ping_nonce: 0,
            rtt_ms: None,
            ping_at: self.now,
            signs: false,
        });
    }

    fn client(&self, id: ClientId) -> Option<&ClientRec> {
        self.clients.iter().find(|c| c.id == id)
    }

    fn client_mut(&mut self, id: ClientId) -> Option<&mut ClientRec> {
        self.clients.iter_mut().find(|c| c.id == id)
    }

    fn send_to(&mut self, id: ClientId, msg: &HostMsg) {
        let Some((ti, peer)) = self.client(id).map(|c| (c.transport, c.peer)) else { return };
        let _ = self.transports[ti].t.send(peer, Channel::Reliable, encode(msg));
    }

    fn send_all(&mut self, msg: &HostMsg) {
        let bytes = encode(msg);
        let targets: Vec<(usize, PeerId)> =
            self.clients.iter().filter(|c| c.welcomed).map(|c| (c.transport, c.peer)).collect();
        for (ti, peer) in targets {
            let _ = self.transports[ti].t.send(peer, Channel::Reliable, bytes.clone());
        }
    }

    fn on_message(&mut self, cid: ClientId, m: ClientMsg) {
        let welcomed = self.client(cid).is_some_and(|c| c.welcomed);
        let now = self.now;
        if let Some(c) = self.client_mut(cid) {
            if matches!(m, ClientMsg::Input { .. } | ClientMsg::Ping { .. } | ClientMsg::Pong { .. }) {
                c.last_heard = now;
                c.move_zeroed = false;
            }
        }
        match m {
            ClientMsg::Hello { protocol, app_version, nickname, packs, rejoin_token, admin_token } => {
                if !welcomed {
                    self.on_hello(cid, protocol, app_version, nickname, packs, rejoin_token, admin_token);
                }
            }
            _ if !welcomed => self.send_to(cid, &HostMsg::Error(ProtocolError::BadMessage)),
            ClientMsg::Skin(bytes) => match xivsim_skinshare::decode(&bytes) {
                xivsim_skinshare::Decoded::Msg(m) => {
                    let outs = self.skin.on_message(cid, m);
                    self.send_skin_outs(outs);
                }
                // a newer frame, or someone else's: ignored, not an abuse
                xivsim_skinshare::Decoded::Unknown { .. } | xivsim_skinshare::Decoded::NotSkin => {}
                xivsim_skinshare::Decoded::Malformed => {
                    if let Some(c) = self.client_mut(cid) {
                        c.abuse += 1;
                    }
                }
            },
            ClientMsg::Signs { run_id, seek_epoch, signs } => {
                if !crate::signs::valid(&signs) {
                    if let Some(c) = self.client_mut(cid) {
                        c.abuse += 1;
                    }
                } else if seek_epoch == self.seek_epoch && self.run.as_ref().is_some_and(|r| r.run_id == run_id) {
                    self.signs_dirty |= self.signs.place(cid, signs);
                }
            }
            ClientMsg::TakeSeat { slot } => {
                if self.lobby.seat_policy != SeatPolicy::Free {
                    self.send_to(cid, &HostMsg::Error(ProtocolError::SeatPolicy));
                    return;
                }
                if let Some(s) = slot {
                    if matches!(self.lobby.seats[s.index()], Seat::Human(o) if o != cid) {
                        self.send_to(cid, &HostMsg::Error(ProtocolError::SeatTaken));
                        return;
                    }
                }
                self.seat_client(cid, slot);
            }
            ClientMsg::Input { seq, cmds } => self.on_input(cid, seq, cmds),
            ClientMsg::HostCtl(ctl) => {
                // every right is checked here, on the host, whatever the client's interface shows
                if let Err(e) = self.authorize(cid, &ctl) {
                    self.deny(cid, &ctl, &e);
                    self.send_to(cid, &HostMsg::Error(e));
                    return;
                }
                if let Err(e) = self.apply_ctl(ctl) {
                    self.send_to(cid, &HostMsg::Error(e));
                }
            }
            ClientMsg::Rename { nickname } => {
                if let Err(e) = self.rename(cid, &nickname) {
                    self.send_to(cid, &HostMsg::Error(e));
                }
            }
            ClientMsg::Pong { nonce } => {
                let now = self.now;
                if let Some(c) = self.client_mut(cid) {
                    if let Some((n, sent)) = c.ping_out {
                        if n == nonce {
                            c.ping_out = None;
                            let ms = ((now - sent) * 1000.0).max(0.0);
                            c.rtt_ms = Some(match c.rtt_ms {
                                Some(r) => 0.7 * r + 0.3 * ms,
                                None => ms,
                            });
                            self.ping_dirty = true;
                        }
                    }
                }
            }
            ClientMsg::Ack { last_tick } => {
                if let Some(c) = self.client_mut(cid) {
                    c.last_ack = c.last_ack.max(last_tick);
                }
            }
            ClientMsg::Ping { nonce } => self.send_to(cid, &HostMsg::Pong { nonce }),
            ClientMsg::Bye => self.drop_client(cid, true),
            ClientMsg::FightReady { change, packs } => {
                // what the client holds now decides whether it can pilot the new fight (04 §3.2); a late answer, after
                // the run started without it, gives it its seat back through the same check
                if let Some(c) = self.client_mut(cid) {
                    c.packs = packs;
                }
                let waited = match self.change.as_mut().filter(|w| w.announce.id == change) {
                    Some(w) => {
                        w.ready.insert(cid);
                        true
                    }
                    None => false,
                };
                self.lobby_dirty = true;
                if waited {
                    self.finish_change();
                } else if self.change.is_none() {
                    self.refresh_pack_ok();
                    self.send_pack_mismatch(cid);
                }
            }
        }
    }

    fn reject(&mut self, cid: ClientId, r: RejectReason) {
        self.send_to(cid, &HostMsg::Reject(r));
        if let Some((ti, peer)) = self.client(cid).map(|c| (c.transport, c.peer)) {
            self.transports[ti].t.close(peer);
            self.peer_map.remove(&(ti, peer));
        }
        self.clients.retain(|c| c.id != cid);
    }

    fn on_hello(
        &mut self,
        cid: ClientId,
        protocol: u16,
        app_version: String,
        nickname: String,
        packs: Vec<PackVersion>,
        rejoin_token: Option<u64>,
        admin_token: Option<String>,
    ) {
        if protocol != PROTOCOL_VERSION {
            return self.reject(cid, RejectReason::ProtocolMismatch { host: PROTOCOL_VERSION });
        }
        let local = self.client(cid).is_some_and(|c| c.local);
        // a banned client that resumes with its old token is refused, whatever the lock or the room left
        if rejoin_token.is_some_and(|t| self.banned.contains(&t)) {
            return self.reject(cid, RejectReason::Banned);
        }
        let departed = rejoin_token.and_then(|t| self.departed.iter().position(|d| d.token == t));
        if self.lobby.locked && !local && departed.is_none() {
            return self.reject(cid, RejectReason::LobbyLocked);
        }
        let welcomed_count = self.clients.iter().filter(|c| c.welcomed).count();
        if welcomed_count >= self.config.max_clients as usize {
            return self.reject(cid, RejectReason::SessionFull);
        }
        // The local UI (solo, the host's own window) needs no nickname (04 §1); it takes the host's one if any.
        let wanted = if local && nickname.trim().is_empty() {
            Ok(self.config.nickname.clone().unwrap_or_default().trim().to_string())
        } else {
            validate_nickname(&nickname)
        };
        let base = match wanted {
            Ok(n) => n,
            Err(r) => return self.reject(cid, r),
        };
        let (base, seat_back, admin_back) = match departed {
            Some(i) => {
                let d = self.departed.remove(i);
                (d.nickname, d.seat, d.admin)
            }
            None => (base, None, false),
        };
        let nick = if base.is_empty() {
            base
        } else {
            let taken: Vec<String> =
                self.clients.iter().filter(|c| c.welcomed && c.id != cid).map(|c| c.nickname.clone()).collect();
            dedupe_nickname(&base, taken.iter().map(|s| s.as_str()))
        };
        self.token_counter += 1;
        let token = splitmix(self.token_counter ^ (self.now.to_bits()) ^ ((cid as u64) << 32));
        let is_host = local
            || (self.config.admin_token.is_some() && admin_token.is_some() && self.config.admin_token == admin_token);
        let pack_ok = self.pack_ok_for(&packs);
        let now = self.now;
        if let Some(c) = self.client_mut(cid) {
            c.welcomed = true;
            c.nickname = nick.clone();
            c.is_host = is_host;
            c.admin = admin_back && !is_host;
            c.packs = packs;
            c.rejoin_token = token;
            c.last_heard = now;
            c.pack_ok = pack_ok;
            c.signs = crate::signs::has_capability(&app_version);
        }
        if let Some(s) = seat_back {
            if !matches!(self.lobby.seats[s.index()], Seat::Human(_)) {
                self.lobby.seats[s.index()] = Seat::Human(cid);
            }
        }
        self.refresh_lobby_clients();
        let welcome = HostMsg::Welcome {
            client: cid,
            nickname: nick,
            rejoin_token: token,
            host_app_version: crate::signs::with_capability(&if self.config.skin_share {
                xivsim_skinshare::with_capability(&self.config.app_version)
            } else {
                self.config.app_version.clone()
            }),
            packs: self.packs.packs.clone(),
            lobby: self.lobby.clone(),
        };
        self.send_to(cid, &welcome);
        // the appearances already announced (only for a client that announced the capability; an old program gets nothing)
        let outs = self.skin.join(cid, &app_version);
        self.send_skin_outs(outs);
        if self.signs.signs() != [0; 8] && self.client(cid).is_some_and(|c| c.signs) {
            self.send_to(cid, &HostMsg::Signs(self.signs.signs()));
        }
        // A fight change is being loaded: the joiner loads it with the others (it answers `FightReady` too).
        if let Some(announce) = self.change.as_ref().map(|w| w.announce.clone()) {
            self.send_to(cid, &HostMsg::Time(self.time_state()));
            self.send_to(cid, &HostMsg::NewFight(announce));
        // Mid-session join: RunStarted + FullState right away (04 §7).
        } else if self.run.is_some() {
            self.send_to(cid, &HostMsg::Time(self.time_state()));
            self.send_run_started(cid);
            self.send_full_state(cid);
            self.send_pack_mismatch(cid);
        }
    }

    // -----------------------------------------------------------------------------------------------------------------
    // Lobby
    // -----------------------------------------------------------------------------------------------------------------

    /// Pack of the running fight, else of the lobby selection.
    fn current_pack(&self) -> Option<String> {
        self.change
            .as_ref()
            .map(|w| w.req.pack.clone())
            .or_else(|| self.run.as_ref().map(|r| r.req.pack.clone()))
            .or_else(|| self.lobby.run.as_ref().map(|r| r.pack.clone()))
    }

    fn pack_ok_for(&self, client_packs: &[PackVersion]) -> bool {
        self.mismatched_pack(client_packs).is_none()
    }

    fn mismatched_pack(&self, client_packs: &[PackVersion]) -> Option<(PackVersion, Option<PackVersion>)> {
        self.mismatched_in(&self.current_pack()?, client_packs)
    }

    /// First pack (`pack`, then `common`) whose declared version the client does not share, or does not have (04 §3.2).
    /// Nothing else is compared: not the content, not the files (a client without the game files is compatible).
    fn mismatched_in(&self, pack: &str, client_packs: &[PackVersion]) -> Option<(PackVersion, Option<PackVersion>)> {
        for id in [pack, COMMON_PACK] {
            let Some(hv) = self.packs.version(id) else { continue };
            let yours = client_packs.iter().find(|p| p.id == id);
            if yours.map(|y| &y.version) != Some(&hv.version) {
                return Some((hv.clone(), yours.cloned()));
            }
        }
        None
    }

    fn send_pack_mismatch(&mut self, cid: ClientId) {
        let Some(c) = self.client(cid) else { return };
        if let Some((host, yours)) = self.mismatched_pack(&c.packs) {
            self.send_to(cid, &HostMsg::PackMismatch { pack: host.id.clone(), host, yours });
        }
    }

    fn refresh_pack_ok(&mut self) {
        let oks: Vec<bool> = self.clients.iter().map(|c| self.pack_ok_for(&c.packs)).collect();
        for (c, ok) in self.clients.iter_mut().zip(oks) {
            c.pack_ok = ok;
        }
    }

    fn refresh_lobby_clients(&mut self) {
        let infos: Vec<ClientInfo> = self
            .clients
            .iter()
            .filter(|c| c.welcomed)
            .map(|c| ClientInfo {
                id: c.id,
                nickname: c.nickname.clone(),
                is_host: c.is_host,
                seat: self.lobby.seat_of(c.id),
                ping_ms: c.rtt_ms.map(|r| r.round() as u32),
                admin: c.admin,
                pack_ok: c.pack_ok,
            })
            .collect();
        self.lobby.clients = infos;
        self.lobby_dirty = true;
    }

    /// Moves a client to a seat (None = stands up). The seat it leaves goes to a bot (04 §7). A human already on
    /// the target seat (host assignment) stands up.
    fn seat_client(&mut self, cid: ClientId, slot: Option<Slot>) {
        for s in Slot::ALL {
            if self.lobby.seats[s.index()] == Seat::Human(cid) && Some(s) != slot {
                self.clear_seat_inputs(s);
                self.lobby.seats[s.index()] = Seat::Bot;
            }
        }
        if let Some(s) = slot {
            if self.lobby.seats[s.index()] != Seat::Human(cid) {
                self.clear_seat_inputs(s);
            }
            self.lobby.seats[s.index()] = Seat::Human(cid);
        }
        self.refresh_lobby_clients();
    }

    fn clear_seat_inputs(&mut self, slot: Slot) {
        self.held[slot.index()] = HeldInput::default();
        self.pending.retain(|c| c.slot != slot);
        // A direct hand-off can occur without a tick as a bot in between.
        if self.run.as_ref().is_some_and(|r| r.sim.world.personal_jobs.contains_key(&slot)) {
            self.queue_command(PlayerCommand { slot, kind: CommandKind::SetJob(None) });
        }
    }

    /// Who should pilot each seat now: the lobby is the authority (04 §6). A human whose pack does not match is a
    /// spectator for this fight (04 §3.2).
    fn desired_pilots(&self, ff_bots: bool) -> [Pilot; 8] {
        let mut out = [Pilot::Bot; 8];
        for s in Slot::ALL {
            if let Seat::Human(c) = self.lobby.seats[s.index()] {
                if !ff_bots && self.client(c).is_some_and(|c| c.welcomed && c.pack_ok) {
                    out[s.index()] = Pilot::Human;
                }
            }
        }
        out
    }

    fn drop_client(&mut self, cid: ClientId, close: bool) {
        let Some(c) = self.client(cid) else { return };
        let (ti, peer, welcomed) = (c.transport, c.peer, c.welcomed);
        let seat = self.lobby.seat_of(cid);
        if welcomed {
            self.departed.push(Departed { token: c.rejoin_token, nickname: c.nickname.clone(), seat, admin: c.admin });
        }
        if close {
            self.transports[ti].t.close(peer);
        }
        self.peer_map.remove(&(ti, peer));
        self.clients.retain(|c| c.id != cid);
        if let Some(s) = seat {
            self.clear_seat_inputs(s);
            self.lobby.seats[s.index()] = Seat::Bot;
        }
        self.signs_dirty |= self.signs.leave(cid);
        let outs = self.skin.leave(cid);
        self.send_skin_outs(outs);
        self.refresh_lobby_clients();
    }

    /// Removes a client: it hears `Kicked` (or `Banned`) first, then its connection closes. A kicked client may join
    /// again; a banned one may not (`ban_keys`). Either way it keeps no seat to come back to.
    fn kick(&mut self, cid: ClientId, ban: bool) {
        self.send_to(cid, &if ban { HostMsg::Banned } else { HostMsg::Kicked });
        let token = self.client(cid).map(|c| c.rejoin_token);
        if let Some((ti, peer)) = self.client(cid).map(|c| (c.transport, c.peer)) {
            if ban {
                // the relay also remembers the address of this connection for the session
                self.transports[ti].t.ban(peer);
            } else {
                self.transports[ti].t.close(peer);
            }
        }
        self.drop_client(cid, false);
        if let Some(t) = token {
            self.departed.retain(|d| d.token != t);
            if ban && !self.banned.contains(&t) {
                self.banned.push(t);
            }
        }
    }

    /// What this host remembers to keep a banned client out: the rejoin tokens it was given (`Hello::rejoin_token`
    /// of a resumed connection), on top of the relay's own ban of the connection's network address. A fresh
    /// connection with no token from another address cannot be told apart: the protocol has no other stable identity.
    pub fn ban_keys(&self) -> &[u64] {
        &self.banned
    }

    /// Refusals of management commands since the last call (for the application's log).
    pub fn take_denied(&mut self) -> Vec<String> {
        std::mem::take(&mut self.denied)
    }

    fn deny(&mut self, from: ClientId, ctl: &HostCtl, why: &ProtocolError) {
        let nick = self.client(from).map(|c| c.nickname.clone()).unwrap_or_default();
        let what = format!("{ctl:?}");
        let what: String = what.chars().take(80).collect();
        if self.denied.len() >= DENIED_KEPT {
            self.denied.remove(0);
        }
        self.denied.push(format!("client {from} ({nick}) refused: {what} ({why:?})"));
    }

    /// Who may send this command, and to whom. The host does everything; an admin the time controls and the member
    /// management (never against the host, never the admin rights themselves); anybody else nothing.
    fn authorize(&self, from: ClientId, ctl: &HostCtl) -> Result<(), ProtocolError> {
        let Some(me) = self.client(from).filter(|c| c.welcomed) else { return Err(ProtocolError::NotHost) };
        if me.is_host {
            // the host cannot remove or demote itself; the rest is its own business
            return match ctl {
                HostCtl::Kick { client } | HostCtl::Ban { client } | HostCtl::SetAdmin { client, .. }
                    if self.client(*client).is_some_and(|t| t.is_host) =>
                {
                    Err(ProtocolError::Forbidden)
                }
                _ => Ok(()),
            };
        }
        if !me.admin {
            return Err(ProtocolError::NotHost);
        }
        let target_ok = |client: &ClientId, self_ok: bool| {
            self.client(*client).is_some_and(|t| !t.is_host && (self_ok || t.id != from))
        };
        match ctl {
            HostCtl::Pause
            | HostCtl::Resume
            | HostCtl::SetSpeed { .. }
            | HostCtl::SeekTo { .. }
            | HostCtl::Retry { .. }
            | HostCtl::ChangeFight(_) => Ok(()),
            HostCtl::Kick { client } | HostCtl::Ban { client } if target_ok(client, false) => Ok(()),
            // the host's own seat is not an admin's to take
            HostCtl::AssignSeat { slot: Some(s), .. }
                if matches!(self.lobby.seats[s.index()], Seat::Human(h) if self.client(h).is_some_and(|c| c.is_host)) =>
            {
                Err(ProtocolError::Forbidden)
            }
            HostCtl::AssignSeat { client, .. } | HostCtl::SetNickname { client, .. } if target_ok(client, true) => Ok(()),
            // an unknown target is answered by the command itself (`UnknownClient`)
            HostCtl::Kick { client } | HostCtl::Ban { client } | HostCtl::AssignSeat { client, .. } | HostCtl::SetNickname { client, .. }
                if self.client(*client).is_none() =>
            {
                Ok(())
            }
            _ => Err(ProtocolError::Forbidden),
        }
    }

    /// A client changes its own nickname, or the host / an admin changes another's: the same rules as a typed one.
    fn rename(&mut self, cid: ClientId, raw: &str) -> Result<(), ProtocolError> {
        let base = validate_nickname(raw).map_err(|_| ProtocolError::NicknameInvalid)?;
        let taken: Vec<String> =
            self.clients.iter().filter(|c| c.welcomed && c.id != cid).map(|c| c.nickname.clone()).collect();
        let nick = dedupe_nickname(&base, taken.iter().map(|s| s.as_str()));
        let c = self.client_mut(cid).filter(|c| c.welcomed).ok_or(ProtocolError::UnknownClient)?;
        c.nickname = nick;
        self.refresh_lobby_clients();
        Ok(())
    }

    /// One probe per client and period (never the local client: no network between it and the host). The measured
    /// round trips reach everybody in the lobby state, at most once per period.
    fn probe_pings(&mut self) {
        let now = self.now;
        let mut sends = Vec::new();
        for c in self.clients.iter_mut().filter(|c| c.welcomed && !c.local) {
            if now - c.ping_at >= PING_EVERY_S {
                c.ping_at = now;
                c.ping_nonce = c.ping_nonce.wrapping_add(1);
                c.ping_out = Some((c.ping_nonce, now));
                sends.push((c.id, c.ping_nonce));
            }
        }
        for (id, nonce) in sends {
            self.send_to(id, &HostMsg::Ping { nonce });
        }
        if self.ping_dirty && now - self.ping_published >= PING_EVERY_S {
            self.ping_dirty = false;
            self.ping_published = now;
            self.lobby_dirty = true;
        }
    }

    fn liveness(&mut self) {
        let now = self.now;
        let running = self.run.as_ref().is_some_and(|r| !r.ended);
        let mut zero = Vec::new();
        let mut drop = Vec::new();
        // A connection that never says Hello is closed after the same delay.
        for c in self.clients.iter().filter(|c| !c.welcomed && !c.local) {
            if now - c.last_heard > SILENCE_DROP_S {
                drop.push(c.id);
            }
        }
        for c in self.clients.iter_mut().filter(|c| c.welcomed) {
            let silent = now - c.last_heard;
            if silent > SILENCE_ZERO_S && !c.move_zeroed {
                c.move_zeroed = true;
                if let Some(s) = self.lobby.seats.iter().position(|x| *x == Seat::Human(c.id)) {
                    zero.push(Slot::ALL[s]);
                }
            }
            // The local UI shares the host's thread: a hidden tab stops both, never drop it.
            if silent > SILENCE_DROP_S && !c.local {
                drop.push(c.id);
            }
        }
        if running {
            for s in zero {
                let moving = self.run.as_ref().is_some_and(|r| {
                    let p = r.sim.world.player(s);
                    p.pilot == Pilot::Human && p.input.dir != Vec2::ZERO
                });
                if moving {
                    self.queue_command(PlayerCommand { slot: s, kind: CommandKind::Move { dir: Vec2::ZERO } });
                }
            }
        }
        for c in drop {
            self.drop_client(c, true);
        }
    }

    // -----------------------------------------------------------------------------------------------------------------
    // Inputs
    // -----------------------------------------------------------------------------------------------------------------

    fn on_input(&mut self, cid: ClientId, seq: u32, mut cmds: Vec<CommandKind>) {
        let now = self.now;
        let seat = self.lobby.seat_of(cid);
        let Some(c) = self.client_mut(cid) else { return };
        if c.last_seq.is_some_and(|l| seq <= l) {
            return; // duplicate or late
        }
        c.last_seq = Some(seq);
        if cmds.iter().any(|k| !is_finite_cmd(k) || matches!(k, CommandKind::SetPilot(_))) {
            c.abuse += 1;
            return;
        }
        // R14 (user ruling 2026-12-02, no stuck input): only the last Move and the last Face of a batch matter (they
        // are states applied in order before the same step); keep just those, so the limits below can never drop a
        // release (a zero Move).
        let last_move = cmds.iter().rposition(|k| matches!(k, CommandKind::Move { .. }));
        let last_face = cmds.iter().rposition(|k| matches!(k, CommandKind::Face { .. }));
        let mut i = 0;
        cmds.retain(|k| {
            let keep = match k {
                CommandKind::Move { .. } => Some(i) == last_move,
                CommandKind::Face { .. } => Some(i) == last_face,
                _ => true,
            };
            i += 1;
            keep
        });
        // states first: a truncation below only ever drops one-shot commands
        cmds.sort_by_key(|k| !matches!(k, CommandKind::Move { .. } | CommandKind::Face { .. }));
        let states = cmds.iter().filter(|k| matches!(k, CommandKind::Move { .. } | CommandKind::Face { .. })).count();
        if cmds.len() > MAX_CMDS_PER_INPUT {
            c.abuse += 1;
            cmds.truncate(MAX_CMDS_PER_INPUT);
        }
        if now - c.rate_window >= 1.0 {
            c.rate_window = now;
            c.rate_count = 0;
        }
        // the rate limit counts the one-shot commands; the Move / Face states always pass (R14)
        let room = MAX_CMDS_PER_SECOND.saturating_sub(c.rate_count) as usize + states;
        if cmds.len() > room {
            c.abuse += 1;
            cmds.truncate(room);
        }
        c.rate_count += cmds.len() as u32;
        for kind in &cmds {
            if let CommandKind::SetJob(job) = kind {
                c.equipped = *job;
            }
        }
        let pack_ok = c.pack_ok;
        let Some(slot) = seat else { return };
        if !pack_ok || self.run.as_ref().is_none_or(|r| r.ended) {
            return;
        }
        for k in cmds {
            if let Some(kind) = k.sanitized() {
                self.queue_command(PlayerCommand { slot, kind });
            }
        }
    }

    /// Keep persistent inputs when paused or seeking (04 §6).
    fn queue_command(&mut self, cmd: PlayerCommand) {
        if self.paused || self.seeking.is_some() || self.lobby.phase != SessionPhase::Running {
            self.held[cmd.slot.index()].remember(cmd.kind);
        } else {
            self.pending.push(cmd);
        }
    }

    /// Held inputs go to the first step after `Resume` (04 §6).
    fn release_held(&mut self) {
        for s in Slot::ALL {
            let h = std::mem::take(&mut self.held[s.index()]);
            for k in [h.job, h.mv, h.face].into_iter().flatten() {
                self.pending.push(PlayerCommand { slot: s, kind: k });
            }
        }
    }

    // -----------------------------------------------------------------------------------------------------------------
    // Host controls
    // -----------------------------------------------------------------------------------------------------------------

    fn apply_ctl(&mut self, ctl: HostCtl) -> Result<(), ProtocolError> {
        let needs_run = matches!(
            ctl,
            HostCtl::Pause | HostCtl::Resume | HostCtl::SeekTo { .. } | HostCtl::Retry { .. }
        );
        if needs_run && self.run.is_none() {
            return Err(ProtocolError::NoRun);
        }
        // Time belongs to the new fight while the clients load it: nothing of the old run can be paused, rewound or
        // restarted (a retry would start the old fight behind the guests' backs).
        if self.change.is_some() && needs_run {
            return Ok(());
        }
        match ctl {
            HostCtl::ChangeFight(req) => {
                if self.packs.version(&req.pack).is_none() {
                    return Err(ProtocolError::RunFailed { detail: format!("unknown pack {}", req.pack) });
                }
                // the same checks as the start, so that nobody loads a fight that cannot run
                if let Err(detail) = self.packs.factory.build(&req) {
                    return Err(ProtocolError::RunFailed { detail });
                }
                let pack = self.packs.version(&req.pack).cloned().expect("checked above");
                let id = self.next_change;
                self.next_change += 1;
                let announce = FightChange {
                    id,
                    pack,
                    mode: req.mode.clone(),
                    strat: req.strat.clone(),
                    timeout_s: FIGHT_LOAD_TIMEOUT_S,
                };
                self.lobby.run = Some(req.clone());
                self.lobby.phase = SessionPhase::Loading;
                self.seeking = None;
                self.paused = false;
                self.acc = 0.0;
                self.pending.clear();
                self.held = Default::default();
                self.change = Some(FightWait {
                    announce: announce.clone(),
                    req,
                    deadline: self.now + FIGHT_LOAD_TIMEOUT_S,
                    ready: BTreeSet::new(),
                });
                self.lobby_dirty = true;
                self.time_dirty = true;
                self.send_all(&HostMsg::Time(self.time_state()));
                self.send_all(&HostMsg::NewFight(announce));
                self.finish_change();
            }
            HostCtl::SetSeatPolicy(p) => {
                self.lobby.seat_policy = p;
                self.lobby_dirty = true;
            }
            HostCtl::AssignSeat { client, slot } => {
                if self.client(client).is_none_or(|c| !c.welcomed) {
                    return Err(ProtocolError::UnknownClient);
                }
                if let Some(s) = slot {
                    if let Seat::Human(o) = self.lobby.seats[s.index()] {
                        if o != client {
                            self.lobby.seats[s.index()] = Seat::Empty;
                        }
                    }
                }
                self.seat_client(client, slot);
            }
            HostCtl::FillBots => {
                for s in self.lobby.seats.iter_mut() {
                    if *s == Seat::Empty {
                        *s = Seat::Bot;
                    }
                }
                self.lobby_dirty = true;
            }
            HostCtl::Kick { client } => {
                if self.client(client).is_none() {
                    return Err(ProtocolError::UnknownClient);
                }
                self.kick(client, false);
            }
            HostCtl::Ban { client } => {
                if self.client(client).is_none() {
                    return Err(ProtocolError::UnknownClient);
                }
                self.kick(client, true);
            }
            HostCtl::SetNickname { client, nickname } => {
                if self.client(client).is_none_or(|c| !c.welcomed) {
                    return Err(ProtocolError::UnknownClient);
                }
                self.rename(client, &nickname)?;
            }
            HostCtl::SetAdmin { client, admin } => {
                match self.client_mut(client).filter(|c| c.welcomed && !c.is_host) {
                    Some(c) => c.admin = admin,
                    None => return Err(ProtocolError::UnknownClient),
                }
                self.refresh_lobby_clients();
            }
            HostCtl::StartRun(req) => {
                self.change = None;
                self.lobby.run = Some(req.clone());
                self.lobby_dirty = true;
                self.start_run(req, None).map_err(|detail| ProtocolError::RunFailed { detail })?;
            }
            HostCtl::StopRun => {
                self.change = None;
                self.run = None;
                self.signs_dirty |= self.signs.clear();
                self.seeking = None;
                self.paused = false;
                self.pending.clear();
                self.lobby.phase = SessionPhase::Lobby;
                self.lobby_dirty = true;
                self.time_dirty = true;
            }
            HostCtl::Pause => self.pause(),
            HostCtl::Resume => self.resume(),
            HostCtl::SetSpeed { num, den } => {
                // 1/4 .. 4 (04 §6)
                let ok = num > 0 && den > 0 && (num as u32) * 4 >= den as u32 && (num as u32) <= 4 * den as u32;
                if !ok {
                    return Err(ProtocolError::BadSpeed);
                }
                self.speed = (num, den);
                self.time_dirty = true;
            }
            HostCtl::SeekTo { tick } => {
                if self.config.practice_rewinds && self.run.as_ref().is_some_and(|r| tick < r.head) {
                    let seed = self.fresh_seed();
                    let run = self.run.as_mut().expect("checked");
                    run.prepare_practice_rewind(tick, seed, self.lobby.run.as_ref(), self.journal.as_ref())
                        .map_err(|detail| ProtocolError::RunFailed { detail })?;
                }
                self.start_seek(tick);
            }
            HostCtl::SetChoice { key, setting } => {
                let r = self.lobby.run.as_mut().ok_or(ProtocolError::NoRun)?;
                r.choices.insert(key, setting);
                self.lobby_dirty = true;
            }
            HostCtl::SetImmortalPlayers(on) => {
                let r = self.lobby.run.as_mut().ok_or(ProtocolError::NoRun)?;
                r.immortal_players = on;
                self.lobby_dirty = true;
            }
            HostCtl::SetImmortalBots(on) => {
                let r = self.lobby.run.as_mut().ok_or(ProtocolError::NoRun)?;
                r.immortal_bots = on;
                self.lobby_dirty = true;
            }
            HostCtl::SetPartyOrder(order) => {
                let mut seen = [false; 8];
                for s in order {
                    seen[s.index()] = true;
                }
                if !seen.iter().all(|x| *x) {
                    return Err(ProtocolError::BadMessage);
                }
                let r = self.lobby.run.as_mut().ok_or(ProtocolError::NoRun)?;
                r.party_order = order;
                self.lobby_dirty = true;
            }
            HostCtl::Retry { new_seed, keep_log } => {
                if let Some(detail) = self.retry(new_seed, keep_log) {
                    return Err(ProtocolError::RunFailed { detail });
                }
            }
            HostCtl::LockLobby(b) => {
                self.lobby.locked = b;
                self.lobby_dirty = true;
            }
            HostCtl::SetOption { key, value } => {
                let r = self.lobby.run.as_mut().ok_or(ProtocolError::NoRun)?;
                r.options.insert(key, value);
                self.lobby_dirty = true;
            }
        }
        Ok(())
    }

    /// Direct host control (the cli and tests drive a headless host without a client). Same code path as a
    /// `HostCtl` from a client with the host right.
    pub fn control(&mut self, ctl: HostCtl) -> Result<(), ProtocolError> {
        let r = self.apply_ctl(ctl);
        self.flush_dirty();
        r
    }

    fn pause(&mut self) {
        if let Some(seek) = self.seeking.as_mut() {
            seek.resume = SessionPhase::Paused;
        } else if self.lobby.phase == SessionPhase::Running {
            self.lobby.phase = SessionPhase::Paused;
        }
        if !self.paused {
            // Commands not applied yet follow the same pause rule.
            for c in std::mem::take(&mut self.pending) {
                self.held[c.slot.index()].remember(c.kind);
            }
        }
        self.paused = true;
        self.lobby_dirty = true;
        self.time_dirty = true;
    }

    fn resume(&mut self) {
        self.paused = false;
        self.acc = 0.0;
        if let Some(seek) = self.seeking.as_mut() {
            seek.resume = SessionPhase::Running;
        } else {
            if self.lobby.phase == SessionPhase::Paused {
                self.lobby.phase = SessionPhase::Running;
            }
            self.release_held();
        }
        self.lobby_dirty = true;
        self.time_dirty = true;
    }

    fn fresh_seed(&mut self) -> u64 {
        if let Some(f) = self.seed_source.as_mut() {
            return f();
        }
        self.seed_counter += 1;
        splitmix(self.now.to_bits() ^ self.seed_counter.rotate_left(32))
    }

    /// Starts a run, optionally keeping the branch history of a `Retry { keep_log: true }`.
    fn start_run(&mut self, req: RunRequest, mut keep: Option<KeptLog>) -> Result<(), String> {
        let Some(pack) = self.packs.version(&req.pack).cloned() else {
            return Err(format!("unknown pack {}", req.pack));
        };
        let built = self.packs.factory.build(&req)?;
        self.refresh_pack_ok_for_pack(&req.pack);
        let seed = match (&keep, req.seed) {
            (Some(history), _) => history.seed,
            (None, Some(s)) => s,
            (None, None) => self.fresh_seed(),
        };
        let host_seat = self.clients.iter().find(|c| c.is_host).and_then(|c| self.lobby.seat_of(c.id));
        let mut config = RunConfig {
            mode: req.mode.clone(),
            strat: req.strat.clone(),
            seed,
            choices: req.choices.clone(),
            pilots: self.desired_pilots(false),
            focus: req.focus.or(host_seat).unwrap_or(Slot::T1),
            party_order: req.party_order,
            rule_overrides: BTreeMap::new(),
            debug_tags: Default::default(),
            options: req.options.clone(),
            immortal_players: req.immortal_players,
            immortal_bots: req.immortal_bots,
        };
        // Only the owner of a seat can supply its equipped job. Keep these
        // rows in the config so a practice rewind rebuilds the same opening.
        let key = xivsim_sim_core::defs::EQUIPPED_JOBS;
        config.options.remove(key);
        let mut equipped = [0; 8];
        for s in Slot::ALL {
            let Seat::Human(cid) = self.lobby.seats[s.index()] else { continue };
            if config.pilots[s.index()] != Pilot::Human { continue; }
            if let Some(job) = self.client(cid).and_then(|c| c.equipped)
                .filter(|j| built.defs.jobs.actions.get(&s).is_some_and(|variants| variants.contains_key(j))) {
                equipped[s.index()] = job;
            }
        }
        if equipped != [0; 8] {
            config.options.insert(key.into(), xivsim_sim_core::OptionValue::Jobs(equipped));
        }
        let mut scripts = built.scripts;
        let rolls = keep.as_mut().map(|k| std::mem::take(&mut k.practice_rolls)).unwrap_or_default();
        let mut sim = Sim::start_with_practice_rolls(built.defs, config.clone(), &mut *scripts, rolls)
            .map_err(|e| e.to_string())?;
        let start_events = sim.drain_events();
        let mut recorder = self.journal.as_ref().map(|j| JournalRecorder::new(j, &config.mode, &config.strat, seed));
        if let Some(r) = recorder.as_mut() {
            r.start(&sim.world, &start_events);
        }
        let logic_hash = sim.defs.logic_hash;
        let mut snapshots = BTreeMap::new();
        snapshots.insert(
            0,
            Snapshot { world: sim.snapshot(), logic_hash, journal: recorder.as_ref().map(|r| r.mark()) },
        );
        let (log, skipped_steps, frontier) = match keep {
            Some(history) => (history.commands, history.skipped_steps, history.frontier),
            None => (Vec::new(), Vec::new(), 0),
        };
        let run_id = self.next_run_id;
        self.next_run_id += 1;
        self.run = Some(RunCtx {
            run_id,
            req,
            config,
            pack,
            sim,
            scripts,
            head: 0,
            frontier,
            log,
            skipped_steps,
            snapshots,
            ended: false,
            script_error: false,
            recorder,
            choices_changed: false,
        });
        self.seek_epoch += 1;
        self.signs_dirty |= self.signs.clear();
        self.seeking = None;
        self.paused = false;
        self.acc = 0.0;
        self.pending.clear();
        self.held = Default::default();
        self.lobby.phase = SessionPhase::Running;
        self.refresh_lobby_clients();
        self.versioner.reset();
        // Time first (new epoch: clients drop what they buffered), then the run.
        self.send_all(&HostMsg::Time(self.time_state()));
        let ids: Vec<ClientId> = self.clients.iter().filter(|c| c.welcomed).map(|c| c.id).collect();
        for id in &ids {
            if let Some(c) = self.client_mut(*id) {
                c.events.clear();
                c.ticks_since_send = 0;
            }
            self.send_run_started(*id);
            if let Some(c) = self.client_mut(*id) {
                c.events.extend(start_events.iter().cloned());
            }
            self.send_pack_mismatch(*id);
        }
        if let Some(tick) = self.begin_tick() {
            self.start_seek(tick);
        }
        Ok(())
    }

    /// Host tick of the starting point the player chose for a full pull (`RunRequest::begin`), None for any other
    /// run or a point the pack does not have. Same arithmetic as the strip: a phase lasts its timeline's length, and
    /// a jump across a phase change keeps clear of the ends of the phase it lands in.
    fn begin_tick(&self) -> Option<u64> {
        let r = self.run.as_ref()?;
        if r.req.mode != RunMode::FullPull || r.head != 0 || r.frontier != 0 {
            return None;
        }
        let (phase, key) = r.req.begin.as_ref()?;
        let phases = &r.sim.defs.phases;
        let at = phases.iter().position(|p| &p.id == phase)?;
        let t = phases[at].start(key)?.1.t;
        let len = |p: &PhaseDef| (p.last_entry_t() + 0.5).max(1.0);
        let before: f64 = phases[..at].iter().map(len).sum();
        let t = if at > 0 { t.clamp(0.05, (len(&phases[at]) - 0.05).max(0.05)) } else { t };
        let tick = ((before + t) * 60.0) as u64;
        (tick > 0).then_some(tick)
    }

    fn refresh_pack_ok_for_pack(&mut self, pack: &str) {
        let oks: Vec<bool> = self.clients.iter().map(|c| self.mismatched_in(pack, &c.packs).is_none()).collect();
        for (c, ok) in self.clients.iter_mut().zip(oks) {
            c.pack_ok = ok;
        }
    }

    /// Starts the announced fight once every client in the session answered `FightReady`, or when the delay is up
    /// (`FIGHT_LOAD_TIMEOUT_S`; a client that did not answer keeps its connection and its seat, a bot pilots it until it
    /// does). A client that left meanwhile is no longer waited for.
    fn finish_change(&mut self) {
        let Some(w) = self.change.as_ref() else { return };
        let all = self.clients.iter().filter(|c| c.welcomed).all(|c| w.ready.contains(&c.id));
        if !all && self.now < w.deadline {
            return;
        }
        let Some(w) = self.change.take() else { return };
        if let Err(detail) = self.start_run(w.req, None) {
            // announced after a successful build: only a script that fails at its first tick gets here
            self.run = None;
            self.lobby.phase = SessionPhase::Lobby;
            self.lobby_dirty = true;
            self.time_dirty = true;
            let hosts: Vec<ClientId> = self.clients.iter().filter(|c| c.is_host).map(|c| c.id).collect();
            for h in hosts {
                self.send_to(h, &HostMsg::Error(ProtocolError::RunFailed { detail: detail.clone() }));
            }
        }
    }

    /// `Retry` (04 §6): same tokens (the lobby selection, which holds the `SetChoice` / `SetPartyOrder` of the next
    /// attempt), new or same seed; `keep_log` keeps the command log as a future branch replayed from snapshot 0.
    fn retry(&mut self, new_seed: bool, keep_log: bool) -> Option<String> {
        let fresh = if new_seed { Some(self.fresh_seed()) } else { None };
        let r = self.run.as_ref()?;
        let mut req = self.lobby.run.clone().unwrap_or_else(|| r.req.clone());
        let seed = fresh.unwrap_or(r.config.seed);
        req.seed = Some(seed);
        let keep = if keep_log {
            let frontier = r.frontier.max(r.log.last().map(|(s, _)| s + 1).unwrap_or(0));
            let practice_rolls = if new_seed { BTreeMap::new() } else { r.sim.world.choices.practice_rolls.clone() };
            Some(KeptLog { seed, practice_rolls, commands: r.log.clone(), skipped_steps: r.skipped_steps.clone(), frontier })
        } else {
            None
        };
        self.start_run(req, keep).err()
    }

    // -----------------------------------------------------------------------------------------------------------------
    // Ticks
    // -----------------------------------------------------------------------------------------------------------------

    /// One step of normal play. Returns false when nothing can run.
    fn live_tick(&mut self) -> bool {
        let desired = self.desired_pilots(false);
        let Some(r) = self.run.as_mut() else { return false };
        if r.ended {
            return false;
        }
        // Reconciliation: the lobby is the authority on pilots (04 §6, §7).
        let mut cmds: Vec<PlayerCommand> = Slot::ALL
            .into_iter()
            .filter(|s| r.sim.world.player(*s).pilot != desired[s.index()])
            .map(|s| PlayerCommand { slot: s, kind: CommandKind::SetPilot(desired[s.index()]) })
            .collect();
        cmds.append(&mut self.pending);
        if r.head < r.frontier {
            // A previously skipped step has to be played under normal rules when reached in live play.
            if cmds.is_empty() && !r.head_was_skipped() {
                let replay = r.logged_at(r.head);
                return self.do_step(replay, StepKind::Replay);
            }
            r.cut_branch();
        }
        self.do_step(cmds, StepKind::Live)
    }

    fn do_step(&mut self, cmds: Vec<PlayerCommand>, kind: StepKind) -> bool {
        let seeking = self.seeking.is_some();
        let every = self.config.snapshot_every.max(1);
        let ring = self.config.snapshot_ring;
        let Some(r) = self.run.as_mut() else { return false };
        if !matches!(kind, StepKind::Replay) {
            let h = r.head;
            r.log.extend(cmds.iter().map(|c| (h, c.clone())));
        }
        let protected = match kind {
            StepKind::Live => false,
            StepKind::Replay => r.head_was_skipped(),
            StepKind::Seek => {
                r.record_skipped_step();
                true
            }
        };
        let report = if protected {
            r.sim.step_for_seek(&cmds, &mut *r.scripts)
        } else {
            r.sim.step(&cmds, &mut *r.scripts)
        };
        let events = r.sim.drain_events();
        if let Some(rec) = r.recorder.as_mut() {
            rec.step(&r.sim.world, &events, report.ended);
        }
        r.head += 1;
        r.frontier = r.frontier.max(r.head);
        if report.script_error.is_some() {
            r.script_error = true;
        }
        if r.head % every == 0 && !r.snapshots.contains_key(&r.head) {
            let journal = r.recorder.as_ref().map(|j| j.mark());
            let logic_hash = r.sim.defs.logic_hash;
            r.snapshots.insert(r.head, Snapshot { world: r.sim.snapshot(), logic_hash, journal });
            while r.snapshots.len() > ring + 1 {
                let oldest = r.snapshots.keys().copied().find(|k| *k > 0);
                match oldest {
                    Some(k) => {
                        r.snapshots.remove(&k);
                    }
                    None => break,
                }
            }
        }
        let ended = report.ended;
        if ended {
            r.ended = true;
        }
        if !seeking {
            for c in self.clients.iter_mut().filter(|c| c.welcomed) {
                c.events.extend(events.iter().cloned());
            }
        }
        for c in self.clients.iter_mut() {
            c.ticks_since_send += 1;
        }
        if ended && !seeking {
            self.lobby.phase = SessionPhase::Lobby;
            self.lobby_dirty = true;
            self.time_dirty = true;
        }
        !ended
    }

    // -----------------------------------------------------------------------------------------------------------------
    // Seek (04 §6)
    // -----------------------------------------------------------------------------------------------------------------

    fn start_seek(&mut self, target: u64) {
        let resume = match self.lobby.phase {
            SessionPhase::Seeking => self.seeking.as_ref().map(|s| s.resume).unwrap_or(SessionPhase::Paused),
            SessionPhase::Lobby => SessionPhase::Paused,
            p => p,
        };
        let seated = self.desired_pilots(false).contains(&Pilot::Human);
        let Some(r) = self.run.as_mut() else { return };
        // Restore the exact past up to the requested point. Never run old player commands
        // beyond it, even when another seek arrives before this one finishes.
        let rewinding = target < r.head || self.seeking.as_ref().is_some_and(|s| s.release_movement && target <= r.frontier);
        let release_movement = rewinding && (seated
            || r.sim.world.players.iter().any(|p| p.pilot == Pilot::Human)
            || r.log.iter().rev().take_while(|(tick, _)| *tick >= target).any(|(_, cmd)| !matches!(cmd.kind, CommandKind::SetPilot(Pilot::Bot))));
        if release_movement {
            r.cut_branch_at(target);
        }
        // Restore when going back, or when a kept snapshot is closer to the target than the head.
        let best = r
            .snapshots
            .range(..=target)
            .rev()
            .find(|(_, s)| s.logic_hash == r.sim.defs.logic_hash)
            .map(|(k, _)| *k);
        // A forward jump to a kept snapshot skips the steps in between: not allowed while journaling (the journal
        // lines of the kept branch were dropped by the rewind), the branch is then replayed step by step.
        let restore = match best {
            Some(k) => target < r.head || (k > r.head && k <= r.frontier && r.recorder.is_none()),
            None => false,
        };
        if restore {
            let k = best.expect("checked");
            let snap = &r.snapshots[&k];
            let mut world = snap.world.clone();
            // A snapshot before the changed phase predates its new dice. Keep the current
            // branch's rolls and settings, leaving the snapshot's already resolved values alone.
            if self.config.practice_rewinds {
                world.choices.practice_rolls.clone_from(&r.sim.world.choices.practice_rolls);
                world.choices.settings.clone_from(&r.sim.world.choices.settings);
                world.config.choices.clone_from(&r.config.choices);
            }
            r.sim.restore(world);
            if let (Some(rec), Some(m)) = (r.recorder.as_mut(), snap.journal.as_ref()) {
                rec.rewind_to(m);
            }
            self.restored_hashes.push(snap.logic_hash);
            r.head = k;
            r.ended = !r.sim.world.is_running();
        }
        // Inputs of the old head do not carry over.
        self.pending.clear();
        self.held = Default::default();
        self.seeking = Some(SeekState { target, resume, release_movement, ff_started: false });
        self.lobby.phase = SessionPhase::Seeking;
        self.lobby_dirty = true;
        self.time_dirty = true;
    }

    fn seek_chunk(&mut self, budget: u64) {
        let mut n = 0;
        loop {
            let Some(r) = self.run.as_ref() else {
                self.seeking = None;
                return;
            };
            let target = self.seeking.as_ref().map(|s| s.target).unwrap_or(r.head);
            if r.head >= target || r.ended {
                self.finish_seek();
                return;
            }
            if n >= budget {
                return;
            }
            n += 1;
            if r.head < r.frontier {
                let replay = r.logged_at(r.head);
                self.do_step(replay, StepKind::Replay);
            } else {
                // Fast-forward beyond the kept branch: humans on bots by default (04 §6, §10.10).
                let still = self.config.ff_keep_humans_still;
                let desired = self.desired_pilots(!still);
                let first = !self.seeking.as_ref().is_some_and(|s| s.ff_started);
                if let Some(s) = self.seeking.as_mut() {
                    s.ff_started = true;
                }
                let r = self.run.as_ref().expect("checked");
                let mut cmds: Vec<PlayerCommand> = Slot::ALL
                    .into_iter()
                    .filter(|s| r.sim.world.player(*s).pilot != desired[s.index()])
                    .map(|s| PlayerCommand { slot: s, kind: CommandKind::SetPilot(desired[s.index()]) })
                    .collect();
                if still && first {
                    for s in Slot::ALL {
                        if desired[s.index()] == Pilot::Human {
                            cmds.push(PlayerCommand { slot: s, kind: CommandKind::Move { dir: Vec2::ZERO } });
                        }
                    }
                }
                self.do_step(cmds, StepKind::Seek);
            }
        }
    }

    fn finish_seek(&mut self) {
        let Some(s) = self.seeking.take() else { return };
        if let Some(r) = self.run.as_ref().filter(|_| s.release_movement) {
            // Log the release like a normal input so subsequent seeks reproduce this branch.
            // A fresh direction received during the seek takes precedence on resume.
            for slot in Slot::ALL {
                let player = r.sim.world.player(slot);
                if player.pilot == Pilot::Human && player.input.dir != Vec2::ZERO {
                    self.pending.push(PlayerCommand { slot, kind: CommandKind::Move { dir: Vec2::ZERO } });
                }
            }
        }
        let ended = self.run.as_ref().is_some_and(|r| r.ended);
        self.lobby.phase = if ended && s.resume == SessionPhase::Running { SessionPhase::Lobby } else { s.resume };
        if self.lobby.phase == SessionPhase::Paused {
            self.paused = true;
        } else if self.lobby.phase == SessionPhase::Running {
            self.release_held();
        }
        self.acc = 0.0;
        self.seek_epoch += 1;
        self.signs_dirty |= self.signs.clear();
        self.versioner.reset();
        self.lobby_dirty = true;
        self.send_all(&HostMsg::Time(self.time_state()));
        self.time_dirty = false;
        let refresh_choices = self.run.as_mut().is_some_and(|r| std::mem::take(&mut r.choices_changed));
        let ids: Vec<ClientId> = self.clients.iter().filter(|c| c.welcomed).map(|c| c.id).collect();
        for id in ids {
            if let Some(c) = self.client_mut(id) {
                c.events.clear();
                c.ticks_since_send = 0;
            }
            if refresh_choices {
                self.send_run_started(id);
            }
            self.send_full_state(id);
        }
    }

    // -----------------------------------------------------------------------------------------------------------------
    // Broadcast
    // -----------------------------------------------------------------------------------------------------------------

    /// `RunStarted` with the current state (a late joiner then also gets a `FullState`, 04 §7).
    fn send_run_started(&mut self, cid: ClientId) {
        let Some(r) = self.run.as_ref() else { return };
        let state: WorldView = r.sim.view();
        let proj = Projection::of(&state);
        let msg = HostMsg::RunStarted { run_id: r.run_id, config: r.config.clone(), pack: r.pack.clone(), state };
        let proj = self.versioner.update(proj).clone();
        let versions = self.versioner.versions;
        if let Some(c) = self.client_mut(cid) {
            c.baseline.set_full(&proj, versions);
        }
        self.send_to(cid, &msg);
    }

    fn send_full_state(&mut self, cid: ClientId) {
        let Some(r) = self.run.as_ref() else { return };
        let view = r.sim.view();
        let (run_id, tick) = (r.run_id, r.head);
        let proj = self.versioner.update(Projection::of(&view)).clone();
        let versions = self.versioner.versions;
        if let Some(c) = self.client_mut(cid) {
            c.baseline.set_full(&proj, versions);
            c.events.clear();
            c.ticks_since_send = 0;
        }
        let msg = HostMsg::FullState { run_id, seek_epoch: self.seek_epoch, tick, state: view };
        self.send_to(cid, &msg);
    }

    fn send_frames(&mut self) {
        if self.seeking.is_some() || self.change.is_some() {
            return;
        }
        let Some(r) = self.run.as_ref() else { return };
        // When time stops (pause, end of the run), what is left of the period goes out now.
        let idle = self.paused || r.ended || self.lobby.phase != SessionPhase::Running;
        let due: Vec<ClientId> = self
            .clients
            .iter()
            .filter(|c| c.welcomed && (c.ticks_since_send >= c.send_every || (idle && c.ticks_since_send > 0)))
            .map(|c| c.id)
            .collect();
        if due.is_empty() {
            return;
        }
        let (run_id, tick) = (r.run_id, r.head);
        let view = r.sim.view();
        let proj = self.versioner.update(Projection::of(&view)).clone();
        let versions = self.versioner.versions;
        let epoch = self.seek_epoch;
        for id in due {
            let Some(c) = self.client_mut(id) else { continue };
            let delta = c.baseline.delta(&proj, versions);
            let events = std::mem::take(&mut c.events);
            c.ticks_since_send = 0;
            self.send_to(id, &HostMsg::Frame { run_id, seek_epoch: epoch, tick, events, delta });
        }
    }

    /// What a visitor who only has the session's code may learn (`SessionInfo`): the fight, its pack versions, who is
    /// here and where the free seats are. Ids and versions only.
    pub fn session_info(&self) -> crate::info::SessionInfo {
        use crate::info::{FightInfo, PersonInfo, PersonRole, SeatKind, SessionInfo, INFO_SCHEMA};
        let req = self.change.as_ref().map(|w| &w.req).or(self.lobby.run.as_ref());
        SessionInfo {
            schema: INFO_SCHEMA,
            protocol: PROTOCOL_VERSION,
            app_version: self.config.app_version.clone(),
            max_clients: self.config.max_clients,
            pack: req.and_then(|r| self.packs.version(&r.pack).cloned()),
            base: self.packs.version(COMMON_PACK).cloned(),
            fight: req.map(FightInfo::of),
            state: self.lobby.phase,
            locked: self.lobby.locked,
            people: self
                .lobby
                .clients
                .iter()
                .map(|c| PersonInfo {
                    nick: c.nickname.clone(),
                    role: if c.is_host {
                        PersonRole::Host
                    } else if c.admin {
                        PersonRole::Admin
                    } else {
                        PersonRole::Guest
                    },
                    seat: c.seat,
                })
                .collect(),
            // while a run is on, a seat nobody sits on is played by a bot (`desired_pilots`): it is a bot a newcomer may take,
            // not a free seat; before the run it is free
            seats: {
                let run_on = matches!(self.lobby.phase, SessionPhase::Running | SessionPhase::Paused | SessionPhase::Seeking);
                self.lobby
                    .seats
                    .iter()
                    .map(|s| match s {
                        Seat::Empty if run_on => SeatKind::Bot,
                        Seat::Empty => SeatKind::Empty,
                        Seat::Bot => SeatKind::Bot,
                        Seat::Human(_) => SeatKind::Human,
                    })
                    .collect()
            },
        }
    }

    /// Pushes the session info to the remote transports (the relay keeps the last one) when it changed, at most once a
    /// second.
    fn publish_info(&mut self) {
        if !self.info_dirty || self.now - self.info_at < 1.0 || !self.transports.iter().any(|t| t.role == TransportRole::Remote) {
            return;
        }
        self.info_dirty = false;
        self.info_at = self.now;
        let Some(json) = self.session_info().to_json() else { return };
        if self.info_sent.as_deref() == Some(json.as_str()) {
            return;
        }
        for t in self.transports.iter_mut().filter(|t| t.role == TransportRole::Remote) {
            t.t.publish_info(&json);
        }
        self.info_sent = Some(json);
    }

    fn flush_dirty(&mut self) {
        if std::mem::take(&mut self.signs_dirty) {
            let msg = HostMsg::Signs(self.signs.signs());
            let ids: Vec<ClientId> = self.clients.iter().filter(|c| c.welcomed && c.signs).map(|c| c.id).collect();
            for id in ids {
                self.send_to(id, &msg);
            }
        }
        if self.lobby_dirty {
            self.info_dirty = true;
            self.refresh_pack_ok();
            self.refresh_lobby_clients();
            self.lobby_dirty = false;
            self.send_all(&HostMsg::Lobby(self.lobby.clone()));
        }
        if self.time_dirty {
            self.time_dirty = false;
            self.info_dirty = true;
            self.send_all(&HostMsg::Time(self.time_state()));
        }
    }
}

/// Solo: host + one local client over a MemoryTransport pair added with TransportRole::Local (no nickname, send
/// every tick, interpolation delay 0).
pub fn solo(packs: PackLibrary, app_version: &str) -> (Host, crate::client::Client) {
    let (ht, ct) = crate::transport::MemoryTransport::pair();
    let mut host = Host::new(HostConfig { app_version: app_version.to_string(), ..HostConfig::default() }, packs.clone());
    host.add_transport(Box::new(ht), TransportRole::Local).expect("a local transport needs no nickname");
    let hello = crate::client::ClientHello {
        app_version: app_version.to_string(),
        nickname: String::new(),
        packs: packs.packs.clone(),
        rejoin_token: None,
        admin_token: None,
    };
    let client = crate::client::Client::new(Box::new(ct), hello, crate::client::ClientConfig { interp_delay_s: Some(0.0) });
    (host, client)
}
