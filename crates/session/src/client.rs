//! A client (04 §8): sends intentions, receives state and events, interpolates for display. It never runs the sim.

use std::collections::{BTreeMap, VecDeque};

use xivsim_sim_core::view::WorldView;
use xivsim_sim_core::{CommandKind, RunConfig, Slot, StampedEvent, Vec2, TICK_HZ};

use crate::delta::apply_delta;
use crate::msg::{
    decode, encode, ClientId, ClientMsg, FightChange, HostCtl, HostMsg, LobbyState, PackVersion, ProtocolError,
    RejectReason, TimeState, PROTOCOL_VERSION,
};
use crate::transport::{Channel, Transport, TransportEvent, HOST_PEER};

/// Ping period, s (RTT measure and liveness, 04 §4.1: the host drops a client silent for 10 s).
pub const PING_EVERY_S: f64 = 1.0;
/// Initial interpolation delay of a remote client: 100 ms (04 §5.2, §10.2).
pub const REMOTE_DELAY_S: f64 = 0.1;
/// Play clock correction gain, 1/s (how fast the display clock catches up with the target; chosen, not measured).
const CLOCK_GAIN: f64 = 1.0;
/// Display clock further than this from its target (ticks) jumps instead of catching up (chosen, not measured).
const CLOCK_SNAP_TICKS: f64 = 30.0;

#[derive(Clone, Debug, PartialEq)]
pub struct ClientHello {
    pub app_version: String,
    /// Required for a network session (04 §3.1); empty only for the host's local UI.
    pub nickname: String,
    pub packs: Vec<PackVersion>,
    pub rejoin_token: Option<u64>,
    pub admin_token: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClientConfig {
    /// None = from RTT (remote) ; Some(0.0) = local
    pub interp_delay_s: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientStatus {
    Connecting,
    Welcomed,
    Rejected(RejectReason),
    Kicked,
    /// removed for good by the host (`HostMsg::Banned`)
    Banned,
    Disconnected,
}

/// R14 (user ruling 2026-12-02: movement is immediate, as in FFXIV): what this client last commanded for its own
/// seat, known the instant it is sent, without waiting for the host or the interpolation. The animation cuts to idle
/// the frame `moving` turns false.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalMotion {
    pub slot: Slot,
    /// a direction is held
    pub moving: bool,
    /// the held direction, unit length (zero when not moving)
    pub dir: Vec2,
    /// the last commanded facing (compass degrees), if any
    pub face: Option<f64>,
}

/// What the application draws: the view at a display time, positions and bearings interpolated.
#[derive(Clone, Debug, PartialEq)]
pub struct InterpolatedView {
    /// host tick shown (fractional between two frames)
    pub tick: f64,
    pub view: WorldView,
}

pub struct Client {
    transport: Box<dyn Transport>,
    hello: ClientHello,
    config: ClientConfig,
    status: ClientStatus,
    hello_sent: bool,
    id: Option<ClientId>,
    nickname: String,
    rejoin_token: Option<u64>,
    host_packs: Vec<PackVersion>,
    lobby: Option<LobbyState>,
    time: Option<TimeState>,
    run_id: Option<u32>,
    run_config: Option<RunConfig>,
    pack: Option<PackVersion>,
    pack_mismatch: Option<(String, PackVersion, Option<PackVersion>)>,
    seek_epoch: u32,
    state: Option<WorldView>,
    latest_tick: u64,
    buffer: VecDeque<(u64, WorldView)>,
    events: Vec<StampedEvent>,
    errors: Vec<ProtocolError>,
    seq: u32,
    ping_nonce: u32,
    last_ping: Option<f64>,
    pings: BTreeMap<u32, f64>,
    rtt: Option<f64>,
    /// average tick gap between two frames (send period)
    frame_gap: f64,
    play_tick: Option<f64>,
    last_poll: Option<f64>,
    acked: u64,
    /// R14: the commanded movement of the own seat (direction, facing)
    cmd_dir: Vec2,
    cmd_face: Option<f64>,
    /// R14: when the latest frame arrived (poll clock, s)
    latest_at: f64,
    /// last `NewFight` of the host, and whether its run has started yet
    fight: Option<FightChange>,
    loading: bool,
    /// the skin protocol version the host announced in `Welcome.host_app_version` (none = an old host: it gets no skin frame)
    host_skin: Option<u16>,
    /// skin frames received and not yet taken by the application (`take_skin`)
    skin_in: VecDeque<xivsim_skinshare::SkinMsg>,
    /// the host shares the party signs (`signs/1`)
    host_signs: bool,
    signs: crate::signs::Signs,
    /// last request sent: run, seek epoch, signs
    signs_sent: Option<(u32, u32, crate::signs::Signs)>,
}

/// Skin frames kept for the application at most (an application that never drains them does not grow without bound).
const SKIN_INBOX: usize = 128;

impl Client {
    pub fn new(transport: Box<dyn Transport>, hello: ClientHello, config: ClientConfig) -> Client {
        Client {
            transport,
            hello,
            config,
            status: ClientStatus::Connecting,
            hello_sent: false,
            id: None,
            nickname: String::new(),
            rejoin_token: None,
            host_packs: Vec::new(),
            lobby: None,
            time: None,
            run_id: None,
            run_config: None,
            pack: None,
            pack_mismatch: None,
            seek_epoch: 0,
            state: None,
            latest_tick: 0,
            buffer: VecDeque::new(),
            events: Vec::new(),
            errors: Vec::new(),
            seq: 0,
            ping_nonce: 0,
            last_ping: None,
            pings: BTreeMap::new(),
            rtt: None,
            frame_gap: 2.0,
            play_tick: None,
            last_poll: None,
            acked: 0,
            cmd_dir: Vec2::ZERO,
            cmd_face: None,
            latest_at: 0.0,
            fight: None,
            loading: false,
            host_skin: None,
            skin_in: VecDeque::new(),
            host_signs: false,
            signs: [0; 8],
            signs_sent: None,
        }
    }

    /// The signs everybody sees. `None` when the host does not share them (older program): each client shows its own.
    pub fn signs(&self) -> Option<crate::signs::Signs> {
        (self.host_signs && self.status == ClientStatus::Welcomed).then_some(self.signs)
    }

    /// The signs this client places now, called every frame: only a change is sent. A restart or a rewind empties the host's
    /// board, so what is still placed is sent again.
    pub fn place_signs(&mut self, signs: crate::signs::Signs) {
        let Some(run) = self.run_id.filter(|_| self.signs().is_some() && !self.loading) else { return };
        let known = self.signs_sent.filter(|(r, e, _)| (*r, *e) == (run, self.seek_epoch)).map_or([0; 8], |(_, _, s)| s);
        if known != signs {
            self.signs_sent = Some((run, self.seek_epoch, signs));
            self.send(&ClientMsg::Signs { run_id: run, seek_epoch: self.seek_epoch, signs });
        }
    }

    /// True once the host announced it speaks `skin/1`: only then may `send_skin` do anything.
    pub fn skin_capable(&self) -> bool {
        self.host_skin.is_some() && self.status == ClientStatus::Welcomed
    }

    /// Sends a skin frame to the host; nothing is sent to a host that did not announce the capability (an old host would
    /// answer `BadMessage`). Returns whether it was sent.
    pub fn send_skin(&mut self, m: &xivsim_skinshare::SkinMsg) -> bool {
        if !self.skin_capable() {
            return false;
        }
        self.send(&ClientMsg::Skin(xivsim_skinshare::encode(m)));
        true
    }

    /// The skin frames the host sent since the last call.
    pub fn take_skin(&mut self) -> Vec<xivsim_skinshare::SkinMsg> {
        self.skin_in.drain(..).collect()
    }

    fn send(&mut self, m: &ClientMsg) {
        let _ = self.transport.send(HOST_PEER, Channel::Reliable, encode(m));
    }

    fn send_hello(&mut self) {
        if self.hello_sent {
            return;
        }
        self.hello_sent = true;
        let h = self.hello.clone();
        self.send(&ClientMsg::Hello {
            protocol: PROTOCOL_VERSION,
            app_version: crate::signs::with_capability(&xivsim_skinshare::with_capability(&h.app_version)),
            nickname: h.nickname,
            packs: h.packs,
            rejoin_token: h.rejoin_token,
            admin_token: h.admin_token,
        });
    }

    pub fn poll(&mut self, now_s: f64) {
        let dt = self.last_poll.map(|l| (now_s - l).max(0.0)).unwrap_or(0.0);
        self.last_poll = Some(now_s);
        let mut evs = Vec::new();
        self.transport.poll(&mut evs);
        for e in evs {
            match e {
                TransportEvent::Connected(_) => self.send_hello(),
                TransportEvent::Disconnected(_) => {
                    if matches!(self.status, ClientStatus::Connecting | ClientStatus::Welcomed) {
                        self.status = ClientStatus::Disconnected;
                    }
                }
                TransportEvent::Message { bytes, .. } => match decode::<HostMsg>(&bytes) {
                    Some(m) => self.on_message(m, now_s),
                    // the first answer of a host whose protocol has another layout does not decode: that is a version
                    // difference (host 0 = unknown), not a damaged frame
                    None if self.status == ClientStatus::Connecting => {
                        self.status = ClientStatus::Rejected(RejectReason::ProtocolMismatch { host: 0 })
                    }
                    None => self.errors.push(ProtocolError::BadMessage),
                },
            }
        }
        if self.status == ClientStatus::Welcomed {
            if self.last_ping.is_none_or(|t| now_s - t >= PING_EVERY_S) {
                self.last_ping = Some(now_s);
                self.ping_nonce = self.ping_nonce.wrapping_add(1);
                self.pings.insert(self.ping_nonce, now_s);
                if self.pings.len() > 16 {
                    let first = *self.pings.keys().next().expect("non-empty");
                    self.pings.remove(&first);
                }
                let nonce = self.ping_nonce;
                self.send(&ClientMsg::Ping { nonce });
            }
            if self.latest_tick > self.acked {
                self.acked = self.latest_tick;
                self.send(&ClientMsg::Ack { last_tick: self.latest_tick });
            }
        }
        self.advance_play_clock(dt);
    }

    fn on_message(&mut self, m: HostMsg, now_s: f64) {
        match m {
            HostMsg::Skin(bytes) => {
                // a frame of a newer version or kind, or one that does not decode: ignored
                if let xivsim_skinshare::Decoded::Msg(m) = xivsim_skinshare::decode(&bytes) {
                    if self.skin_in.len() >= SKIN_INBOX {
                        self.skin_in.pop_front();
                    }
                    self.skin_in.push_back(m);
                }
            }
            HostMsg::Signs(s) => self.signs = s,
            HostMsg::Welcome { client, nickname, rejoin_token, host_app_version, packs, lobby } => {
                self.host_skin = xivsim_skinshare::parse_capability(&host_app_version);
                self.host_signs = crate::signs::has_capability(&host_app_version);
                self.status = ClientStatus::Welcomed;
                self.id = Some(client);
                self.nickname = nickname;
                self.rejoin_token = Some(rejoin_token);
                self.host_packs = packs;
                self.lobby = Some(lobby);
            }
            HostMsg::Reject(r) => self.status = ClientStatus::Rejected(r),
            HostMsg::Lobby(l) => {
                // a nickname the host changed (or de-duplicated) is the one this client is known by now
                if let Some(c) = self.id.and_then(|id| l.client(id)) {
                    self.nickname = c.nickname.clone();
                }
                self.lobby = Some(l)
            }
            HostMsg::PackMismatch { pack, host, yours } => self.pack_mismatch = Some((pack, host, yours)),
            HostMsg::RunStarted { run_id, config, pack, state } => {
                self.run_id = Some(run_id);
                self.run_config = Some(config);
                self.pack = Some(pack);
                self.pack_mismatch = None;
                self.loading = false;
                self.events.clear();
                self.reset_view(0, state);
            }
            HostMsg::Frame { run_id, seek_epoch, tick, events, delta } => {
                if Some(run_id) != self.run_id || seek_epoch < self.seek_epoch {
                    return;
                }
                self.adopt_epoch(seek_epoch);
                let Some(state) = self.state.as_mut() else { return };
                apply_delta(state, &delta);
                if tick > self.latest_tick {
                    let gap = (tick - self.latest_tick) as f64;
                    self.frame_gap = 0.9 * self.frame_gap + 0.1 * gap.min(60.0);
                }
                self.latest_tick = tick;
                self.latest_at = now_s;
                let snapshot = state.clone();
                self.buffer.push_back((tick, snapshot));
                self.events.extend(events);
                self.trim_buffer();
            }
            HostMsg::FullState { run_id, seek_epoch, tick, state } => {
                if Some(run_id) != self.run_id || seek_epoch < self.seek_epoch {
                    return;
                }
                self.adopt_epoch(seek_epoch);
                self.reset_view(tick, state);
            }
            HostMsg::Time(t) => {
                self.adopt_epoch(t.seek_epoch);
                self.time = Some(t);
            }
            HostMsg::Kicked => self.status = ClientStatus::Kicked,
            HostMsg::Banned => self.status = ClientStatus::Banned,
            HostMsg::Ping { nonce } => self.send(&ClientMsg::Pong { nonce }),
            HostMsg::Pong { nonce } => {
                if let Some(sent) = self.pings.remove(&nonce) {
                    let rtt = now_s - sent;
                    self.rtt = Some(match self.rtt {
                        Some(r) => 0.8 * r + 0.2 * rtt,
                        None => rtt,
                    });
                }
            }
            HostMsg::Error(e) => self.errors.push(e),
            HostMsg::NewFight(f) => {
                self.fight = Some(f);
                self.loading = true;
                self.pack_mismatch = None;
            }
        }
    }

    /// A new seek epoch: drop the interpolation buffer and the unread events (04 §4.2).
    fn adopt_epoch(&mut self, e: u32) {
        if e > self.seek_epoch {
            self.seek_epoch = e;
            self.buffer.clear();
            self.events.clear();
            self.play_tick = None;
        }
    }

    fn reset_view(&mut self, tick: u64, state: WorldView) {
        self.buffer.clear();
        self.latest_tick = tick;
        self.acked = self.acked.min(tick);
        self.buffer.push_back((tick, state.clone()));
        self.state = Some(state);
        self.play_tick = None;
    }

    fn trim_buffer(&mut self) {
        let keep_from = self.play_tick.unwrap_or(self.latest_tick as f64);
        while self.buffer.len() > 2 && self.buffer.get(1).is_some_and(|(t, _)| (*t as f64) <= keep_from) {
            self.buffer.pop_front();
        }
        while self.buffer.len() > 240 {
            self.buffer.pop_front();
        }
    }

    /// Interpolation delay now: fixed by the config, else 100 ms then from the RTT (at least 1.5 send periods).
    pub fn interp_delay_s(&self) -> f64 {
        if let Some(d) = self.config.interp_delay_s {
            return d.max(0.0);
        }
        let period = self.frame_gap / TICK_HZ as f64;
        match self.rtt {
            // Half a round trip of jitter margin plus one send period; never under 1.5 periods (04 §5.2, §10.9).
            Some(rtt) => (0.5 * rtt + period).max(1.5 * period),
            None => REMOTE_DELAY_S,
        }
    }

    fn speed(&self) -> f64 {
        match &self.time {
            Some(t) if t.paused || t.seeking => 0.0,
            Some(t) => t.speed_num as f64 / t.speed_den.max(1) as f64,
            None => 1.0,
        }
    }

    fn advance_play_clock(&mut self, dt: f64) {
        if self.state.is_none() {
            return;
        }
        let delay_ticks = self.interp_delay_s() * TICK_HZ as f64 * self.speed().max(0.25);
        let latest = self.latest_tick as f64;
        let target = (latest - delay_ticks).max(self.buffer.front().map(|(t, _)| *t as f64).unwrap_or(latest));
        let rate = self.speed() * TICK_HZ as f64;
        let p = match self.play_tick {
            None => target,
            Some(p) if (p - target).abs() > CLOCK_SNAP_TICKS.max(2.0 * delay_ticks) => target,
            Some(p) => {
                let p = p + dt * rate;
                p + (target - p) * (dt * CLOCK_GAIN).min(1.0)
            }
        };
        self.play_tick = Some(p.min(latest));
        self.trim_buffer();
    }

    // -----------------------------------------------------------------------------------------------------------------
    // API
    // -----------------------------------------------------------------------------------------------------------------

    /// Inputs for the seat the host gave this client.
    pub fn send_input(&mut self, cmds: Vec<CommandKind>) {
        if self.status != ClientStatus::Welcomed || cmds.is_empty() {
            return;
        }
        // R14: the own seat's commanded motion, known now (the release is sent at once, in this same message)
        for k in &cmds {
            match k {
                CommandKind::Move { dir } if dir.x.is_finite() && dir.z.is_finite() => self.cmd_dir = dir.normalized(),
                CommandKind::Face { bearing } if bearing.is_finite() => self.cmd_face = Some(bearing.rem_euclid(360.0)),
                _ => {}
            }
        }
        self.seq = self.seq.wrapping_add(1);
        let seq = self.seq;
        self.send(&ClientMsg::Input { seq, cmds });
    }

    /// The seat the host gave this client, if any.
    pub fn seat(&self) -> Option<Slot> {
        match (self.lobby.as_ref(), self.id) {
            (Some(l), Some(id)) => l.seat_of(id),
            _ => None,
        }
    }

    /// R14: what this client last commanded for its own seat (None without a seat).
    pub fn local_motion(&self) -> Option<LocalMotion> {
        let slot = self.seat()?;
        let moving = self.cmd_dir.length_squared() > 0.0;
        Some(LocalMotion { slot, moving, dir: if moving { self.cmd_dir } else { Vec2::ZERO }, face: self.cmd_face })
    }

    /// Window lost focus / tab hidden: stop moving (04 §4.1).
    pub fn focus_lost(&mut self) {
        self.send_input(vec![CommandKind::Move { dir: Vec2::ZERO }]);
    }

    pub fn host_ctl(&mut self, ctl: HostCtl) {
        if self.status == ClientStatus::Welcomed {
            self.send(&ClientMsg::HostCtl(ctl));
        }
    }

    /// Asks the host for another nickname for this client (same rules as the typed one; the host de-duplicates).
    pub fn rename(&mut self, nickname: &str) {
        if self.status == ClientStatus::Welcomed {
            self.send(&ClientMsg::Rename { nickname: nickname.to_string() });
        }
    }

    /// Free seating (04 §7): None = stand up.
    pub fn take_seat(&mut self, slot: Option<Slot>) {
        if self.status == ClientStatus::Welcomed {
            self.send(&ClientMsg::TakeSeat { slot });
        }
    }

    /// Leaves the session.
    pub fn bye(&mut self) {
        if self.status == ClientStatus::Welcomed {
            self.send(&ClientMsg::Bye);
        }
        self.transport.close(HOST_PEER);
        self.status = ClientStatus::Disconnected;
    }

    /// What the app draws. The own seat (R14) is not delayed: it is drawn from the latest host state, moved on by the
    /// commanded direction for the time since that state arrived (local prediction, at most 2 ticks ahead, corrected
    /// by every new host frame), and faces the commanded bearing. The other entities are interpolated.
    pub fn view_at(&self, now_s: f64) -> Option<InterpolatedView> {
        let state = self.state.as_ref()?;
        let delay = self.interp_delay_s();
        let mut out = if delay <= 0.0 || self.buffer.len() < 2 {
            InterpolatedView { tick: self.latest_tick as f64, view: state.clone() }
        } else {
            let extra = self.last_poll.map(|l| (now_s - l).max(0.0)).unwrap_or(0.0) * self.speed() * TICK_HZ as f64;
            let r = (self.play_tick.unwrap_or(self.latest_tick as f64) + extra).min(self.latest_tick as f64);
            let i = self.buffer.iter().rposition(|(t, _)| (*t as f64) <= r).unwrap_or(0);
            let (ta, a) = &self.buffer[i];
            match self.buffer.get(i + 1) {
                None => InterpolatedView { tick: *ta as f64, view: a.clone() },
                Some((tb, b)) => {
                    let w = ((r - *ta as f64) / (*tb as f64 - *ta as f64)).clamp(0.0, 1.0);
                    InterpolatedView { tick: r.max(*ta as f64), view: interpolate(a, b, w) }
                }
            }
        };
        self.predict_own_seat(state, &mut out.view, now_s);
        Some(out)
    }

    /// R14: the own seat from the latest host state plus the commanded motion since it arrived.
    fn predict_own_seat(&self, latest: &WorldView, view: &mut WorldView, now_s: f64) {
        let Some(m) = self.local_motion() else { return };
        let Some(src) = latest.players.iter().find(|p| p.slot == m.slot) else { return };
        let Some(dst) = view.players.iter_mut().find(|p| p.slot == m.slot) else { return };
        if src.pilot != xivsim_sim_core::Pilot::Human || !src.alive {
            return;
        }
        dst.pos = src.pos;
        dst.y = src.y;
        dst.face = src.face;
        if src.sliding {
            return;
        }
        if m.moving && src.speed > 0.0 {
            let lead = ((now_s - self.latest_at).max(0.0) * self.speed()).min(2.0 / TICK_HZ as f64);
            dst.pos = src.pos + m.dir * (src.speed * lead);
        }
        if let Some(f) = m.face {
            dst.face = Some(f);
        }
    }

    /// Events received since the last call (HUD, fail list, debrief, overlays).
    pub fn drain_events(&mut self) -> Vec<StampedEvent> {
        std::mem::take(&mut self.events)
    }

    /// Changes on every restore (§4.2).
    pub fn seek_epoch(&self) -> u32 {
        self.seek_epoch
    }

    pub fn lobby(&self) -> Option<&LobbyState> {
        self.lobby.as_ref()
    }

    pub fn status(&self) -> &ClientStatus {
        &self.status
    }

    pub fn id(&self) -> Option<ClientId> {
        self.id
    }

    /// Nickname given by the host (with its ` (2)` suffix when needed).
    pub fn nickname(&self) -> &str {
        &self.nickname
    }

    pub fn rejoin_token(&self) -> Option<u64> {
        self.rejoin_token
    }

    pub fn time(&self) -> Option<&TimeState> {
        self.time.as_ref()
    }

    pub fn run_id(&self) -> Option<u32> {
        self.run_id
    }

    pub fn run_config(&self) -> Option<&RunConfig> {
        self.run_config.as_ref()
    }

    pub fn host_packs(&self) -> &[PackVersion] {
        &self.host_packs
    }

    pub fn pack_mismatch(&self) -> Option<&(String, PackVersion, Option<PackVersion>)> {
        self.pack_mismatch.as_ref()
    }

    /// The host's last announced fight change (protocol 3), kept after the run started.
    pub fn fight(&self) -> Option<&FightChange> {
        self.fight.as_ref()
    }

    /// A fight change was announced and its run has not started yet: what `view_at` and `run_config` still hold is the
    /// old fight's and must not be shown with the new one's pack.
    pub fn loading(&self) -> bool {
        self.loading
    }

    /// The pack version the host announced for the run the client holds (`RunStarted`).
    pub fn run_pack(&self) -> Option<&PackVersion> {
        self.pack.as_ref()
    }

    /// Answers the announced fight change: this client is ready, holding `packs` (a client without the pack, or with
    /// another version, says so here and stays connected as a spectator). Without an announced change (a client that
    /// came back after it) it only tells the host which packs it holds now (change 0 matches no change).
    pub fn fight_ready(&mut self, packs: Vec<PackVersion>) {
        let change = self.fight.as_ref().filter(|_| self.loading).map(|f| f.id).unwrap_or(0);
        if self.status == ClientStatus::Welcomed {
            self.send(&ClientMsg::FightReady { change, packs });
        }
    }

    /// Latest state received (not delayed).
    pub fn latest_view(&self) -> Option<&WorldView> {
        self.state.as_ref()
    }

    pub fn latest_tick(&self) -> u64 {
        self.latest_tick
    }

    /// Why the carrier ended, when it said (`host_left`: the relay closed the session; see `Transport::close_reason`).
    pub fn transport_reason(&self) -> Option<String> {
        self.transport.close_reason()
    }

    pub fn rtt_s(&self) -> Option<f64> {
        self.rtt
    }

    pub fn drain_errors(&mut self) -> Vec<ProtocolError> {
        std::mem::take(&mut self.errors)
    }
}

/// Shortest-path angular interpolation of compass degrees.
fn lerp_deg(a: f64, b: f64, w: f64) -> f64 {
    let d = (b - a + 540.0).rem_euclid(360.0) - 180.0;
    (a + d * w).rem_euclid(360.0)
}

/// `a` with positions, heights and bearings moved towards `b` (entities present in both).
fn interpolate(a: &WorldView, b: &WorldView, w: f64) -> WorldView {
    let mut v = a.clone();
    for p in v.players.iter_mut() {
        if let Some(q) = b.players.iter().find(|q| q.slot == p.slot) {
            p.pos = p.pos.lerp(q.pos, w);
            p.y += (q.y - p.y) * w;
            p.face = match (p.face, q.face) {
                (Some(x), Some(y)) => Some(lerp_deg(x, y, w)),
                (x, y) => x.or(y),
            };
        }
    }
    for n in v.npcs.iter_mut() {
        if let Some(q) = b.npcs.iter().find(|q| q.id == n.id) {
            n.pos = n.pos.lerp(q.pos, w);
            n.y += (q.y - n.y) * w;
            n.face = lerp_deg(n.face, q.face, w);
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::lerp_deg;

    #[test]
    fn angles_take_the_short_way() {
        assert!((lerp_deg(350.0, 10.0, 0.5) - 0.0).abs() < 1e-9 || (lerp_deg(350.0, 10.0, 0.5) - 360.0).abs() < 1e-9);
        assert!((lerp_deg(10.0, 350.0, 0.25) - 5.0).abs() < 1e-9);
        assert!((lerp_deg(90.0, 180.0, 0.5) - 135.0).abs() < 1e-9);
    }
}
