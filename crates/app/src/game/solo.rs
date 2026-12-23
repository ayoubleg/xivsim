//! The solo session of the playable fight: a [`Host`] and one local [`Client`] over a `MemoryTransport` pair, the same
//! messages as a network session (04 §1). Rendering and input only ever touch the client: views come from
//! `Client::view_at`, intentions go out as `send_input` / `host_ctl`. The host owns the sim and steps it at 60 Hz from
//! the time it is polled with (`Host::poll` accumulator, 04 §6), independent of the frame rate.

use std::sync::Arc;

use xivsim_pack::Pack;

use super::args::GameArgs;
use xivsim_session::{
    Client, ClientConfig, ClientHello, ClientStatus, Host, HostConfig, HostCtl, MemoryTransport, ProtocolError,
    RunRequest, Transport, TransportRole,
};
use xivsim_sim_core::{Slot, StampedEvent};

/// Where the start sequence is.
#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    /// waiting for `Welcome`
    Connecting,
    /// seat asked, waiting for the lobby to show it
    Seating,
    /// `StartRun` sent, waiting for `RunStarted`
    Starting,
    Running,
    Failed(String),
}

pub struct Solo {
    /// the simulation's owner: this session's host (a solo fight, or the host of a relay session); None on a guest,
    /// which only shows what the host sends
    pub host: Option<Host>,
    pub client: Client,
    pub stage: Stage,
    req: RunRequest,
    seat: Option<Slot>,
    /// Selected class at connection, before a direct start runs its bot replay.
    pub equipped: Option<u8>,
    speed: (u16, u16),
    /// session clock of the last poll, s
    pub now: f64,
    /// the relay session this one is part of (code, hosting or not); None = a solo fight
    pub net: Option<super::net::NetInfo>,
    /// guest: what the `Hello` of a new connection is made of (nickname, packs, interpolation delay)
    guest_hello: Option<(String, Vec<xivsim_session::PackVersion>, Option<f64>)>,
    /// guest: the attempts to come back while the link is down
    pub retry: super::net::Reconnect,
    /// host: another fight asked from the menu, waiting for the session to announce it (`HostCtl::ChangeFight`); the
    /// window is rebuilt for it when the announcement comes back to the local client
    pub change: Option<(GameArgs, Arc<Pack>)>,
    /// why the last change was refused (shown in the log; the fight goes on)
    pub change_error: Option<String>,
    /// The run is paused in the same batch as its start, so no tick is played while the loading screen is up
    /// (`ui/fight/loading.rs` resumes it, `LoadHold`)
    pub hold_start: bool,
}

/// `xivsim-app <version>` as announced in `Hello` (04 §3.2).
pub const APP_VERSION: &str = concat!("xivsim-app ", env!("CARGO_PKG_VERSION"));

impl Solo {
    /// Same wiring as `xivsim_session::solo`, with the client's interpolation delay chosen by the caller (`solo` fixes
    /// it at 0: the view would then step at 60 Hz on a faster display). Only the tests build a plain solo this way; the
    /// app goes through [`Solo::hosted`].
    #[cfg(test)]
    pub fn new(pack: Arc<Pack>, req: RunRequest, seat: Option<Slot>, speed: (u16, u16), interp_delay_s: f64) -> Solo {
        Solo::hosted(pack, req, seat, speed, interp_delay_s, None, None)
    }

    /// The host of a relay session: `nick` is its own nickname and `relay` the transport that brings the guests in
    /// (a remote transport needs the host's nickname, 04 §3.1). Both None = a plain solo fight.
    pub fn hosted(
        pack: Arc<Pack>,
        req: RunRequest,
        seat: Option<Slot>,
        speed: (u16, u16),
        interp_delay_s: f64,
        nick: Option<String>,
        relay: Option<Box<dyn Transport>>,
    ) -> Solo {
        let library = xivsim_session::pack_run::library_of(pack);
        let (ht, ct) = MemoryTransport::pair();
        let mut host = Host::new(HostConfig {
            app_version: APP_VERSION.to_string(),
            nickname: nick,
            practice_rewinds: true,
            ..HostConfig::default()
        }, library.clone());
        host.add_transport(Box::new(ht), TransportRole::Local).expect("a local transport needs no nickname");
        if let Some(t) = relay {
            host.add_transport(t, TransportRole::Remote).expect("the host nickname was validated by the relay");
        }
        let hello = ClientHello {
            app_version: APP_VERSION.to_string(),
            nickname: String::new(),
            packs: library.packs.clone(),
            rejoin_token: None,
            admin_token: None,
        };
        let client = Client::new(Box::new(ct), hello, ClientConfig { interp_delay_s: Some(interp_delay_s) });
        Solo { host: Some(host), client, stage: Stage::Connecting, req, seat, equipped: None, speed, now: 0.0, net: None, guest_hello: None, retry: Default::default(), change: None, change_error: None, hold_start: false }
    }

    /// Host: moves the whole session to another fight (pack, phase, start point, strat, mode). `pack` is mounted
    /// already; `req` is what the selectors built. Everybody keeps their connection, name and seat; the host announces
    /// it and starts it once the guests are ready (`Host` applies `ChangeFight`).
    pub fn begin_change(&mut self, args: GameArgs, pack: Arc<Pack>, req: RunRequest) {
        let Some(h) = self.host.as_mut() else { return };
        h.set_library(xivsim_session::pack_run::library_of(pack.clone()));
        self.req = req.clone();
        self.client.host_ctl(HostCtl::ChangeFight(req));
        self.change = Some((args, pack));
    }

    /// The pack versions this window holds now, said in the next `Hello` of a reconnection.
    pub fn set_packs(&mut self, packs: Vec<xivsim_session::PackVersion>) {
        if let Some(g) = self.guest_hello.as_mut() {
            g.1 = packs;
        }
    }

    /// A guest of a relay session: no simulation here, the host's states come through `relay`. `seat`: sits there as
    /// soon as the host has welcomed it (None = watches).
    pub fn guest(pack: Arc<Pack>, relay: Box<dyn Transport>, nick: &str, seat: Option<Slot>, interp_delay_s: Option<f64>) -> Solo {
        let library = xivsim_session::pack_run::library_of(pack);
        let hello = ClientHello {
            app_version: APP_VERSION.to_string(),
            nickname: nick.to_string(),
            packs: library.packs.clone(),
            rejoin_token: None,
            admin_token: None,
        };
        let guest_hello = Some((nick.to_string(), hello.packs.clone(), interp_delay_s));
        let client = Client::new(relay, hello, ClientConfig { interp_delay_s });
        // `req` is never sent by a guest (the host starts the run)
        let req = RunRequest::new("", xivsim_sim_core::RunMode::FullPull, "");
        Solo { host: None, client, stage: Stage::Connecting, req, seat, equipped: None, speed: (1, 1), now: 0.0, net: None, guest_hello, retry: Default::default(), change: None, change_error: None, hold_start: false }
    }

    /// A guest whose link dropped without the host leaving: worth trying to come back (the relay closes the session
    /// by itself when the host goes, and a kick or a refusal is not a link failure).
    pub fn link_lost(&self) -> bool {
        self.is_guest()
            && *self.client.status() == ClientStatus::Disconnected
            && self.client.transport_reason().as_deref() != Some("host_left")
            && self.retry.attempt < super::net::MAX_ATTEMPTS
    }

    /// Replaces the dead connection by a new one: same nickname, and the rejoin token of the old welcome, which gives
    /// the seat back (the host keeps it for the person who left).
    pub fn reattach(&mut self, relay: Box<dyn Transport>) {
        let Some((nick, packs, interp)) = self.guest_hello.clone() else { return };
        let hello = ClientHello {
            app_version: APP_VERSION.to_string(),
            nickname: nick,
            packs,
            rejoin_token: self.client.rejoin_token(),
            admin_token: None,
        };
        self.client = Client::new(relay, hello, ClientConfig { interp_delay_s: interp });
        // the host puts the seat back itself; do not ask for the first one again
        self.seat = None;
        self.stage = Stage::Connecting;
    }

    /// The host gave this client the admin rights (read from the lobby the host publishes).
    pub fn is_admin(&self) -> bool {
        match (self.client.lobby(), self.client.id()) {
            (Some(l), Some(id)) => l.client(id).is_some_and(|c| c.admin),
            _ => false,
        }
    }

    pub fn is_guest(&self) -> bool {
        self.host.is_none()
    }

    /// The host (solo fight or relay host); a guest has none.
    #[cfg(test)]
    fn host(&self) -> &Host {
        self.host.as_ref().expect("not a guest")
    }

    /// One frame: messages both ways, the host's fixed-step clock, the start sequence. `now` = monotonic seconds.
    pub fn poll(&mut self, now: f64) {
        self.now = now.max(self.now);
        // client first: its inputs of this frame reach the host before the host steps
        self.client.poll(self.now);
        if let Some(h) = &mut self.host {
            h.poll(self.now);
            for d in h.take_denied() {
                bevy::log::warn!("XIVSIM_NET management command refused: {d}");
            }
            self.client.poll(self.now);
        }
        self.advance_stage();
    }

    fn advance_stage(&mut self) {
        for e in self.client.drain_errors() {
            if let ProtocolError::RunFailed { detail } = e {
                // a refused change leaves the fight that is running alone
                if self.change.take().is_some() || self.host.is_none() {
                    self.change_error = Some(detail);
                } else {
                    self.stage = Stage::Failed(detail);
                }
            }
        }
        match self.client.status() {
            ClientStatus::Rejected(r) => self.stage = Stage::Failed(format!("{r:?}")),
            // a guest whose link dropped keeps its screen while it tries to come back (`Solo::reattach`)
            ClientStatus::Disconnected if self.link_lost() => {}
            ClientStatus::Disconnected | ClientStatus::Kicked | ClientStatus::Banned => {
                // a guest whose host is gone has nothing left to show
                if self.stage != Stage::Running || self.host.is_none() {
                    self.stage = Stage::Failed(format!("{:?}", self.client.status()));
                }
            }
            _ => {}
        }
        if self.stage == Stage::Connecting && *self.client.status() == ClientStatus::Welcomed {
            if let Some(job) = self.equipped {
                self.client.send_input(vec![xivsim_sim_core::CommandKind::SetJob(Some(job))]);
            }
        }
        match self.stage {
            // a guest: the host starts the run; it only sits where it asked and waits for the run
            Stage::Connecting if self.host.is_none() && *self.client.status() == ClientStatus::Welcomed => {
                if let Some(s) = self.seat {
                    self.client.take_seat(Some(s));
                }
                self.stage = Stage::Starting;
            }
            Stage::Connecting if *self.client.status() == ClientStatus::Welcomed => {
                if let Some(s) = self.seat {
                    self.client.take_seat(Some(s));
                    self.stage = Stage::Seating;
                } else {
                    self.start();
                }
            }
            Stage::Seating => {
                let seated = match (self.client.lobby(), self.client.id()) {
                    (Some(l), Some(id)) => l.seat_of(id) == self.seat,
                    _ => false,
                };
                if seated {
                    self.start();
                }
            }
            Stage::Starting if self.client.run_id().is_some() => self.stage = Stage::Running,
            _ => {}
        }
    }

    fn start(&mut self) {
        if self.speed != (1, 1) {
            self.client.host_ctl(HostCtl::SetSpeed { num: self.speed.0, den: self.speed.1 });
        }
        self.client.host_ctl(HostCtl::StartRun(self.req.clone()));
        if self.hold_start {
            self.client.host_ctl(HostCtl::Pause);
        }
        self.stage = Stage::Starting;
    }

    pub fn events(&mut self) -> Vec<StampedEvent> {
        self.client.drain_events()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_sim_core::{RunMode, RunState};

    /// The session the app starts is the run a direct `Sim::start` with the cli's config gives (`xivsim-cli run
    /// --seat r1 --direct`): same world after the start sequence, seat r1 human from the first tick.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn solo_start_equals_the_direct_start() {
        use xivsim_session::RunFactory;
        let Ok(pack) = super::super::load::load_native(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/tea")) else { return };
        let pack = Arc::new(pack);
        let mut req = RunRequest::new("tea", RunMode::Mechanic { phase: "p2".into(), mechanic: "limit_cut".into() }, "lpdu");
        req.seed = Some(0);
        req.focus = Some(Slot::R1);
        let mut cfg = xivsim_sim_core::RunConfig::new(req.mode.clone(), "lpdu");
        cfg.seed = 0;
        cfg.pilots[Slot::R1.index()] = xivsim_sim_core::Pilot::Human;
        cfg.focus = Slot::R1;
        let mut built = xivsim_session::pack_run::PackFactory { pack: pack.clone() }.build(&req).ok().unwrap();
        let direct = xivsim_sim_core::Sim::start(built.defs.clone(), cfg.clone(), &mut *built.scripts).ok().unwrap();
        let mut s = Solo::new(pack, req, Some(Slot::R1), (1, 1), 1.0 / 60.0);
        let mut now = 0.0;
        while s.host().sim().is_none() && now < 1.0 {
            now += 0.004;
            s.poll(now);
        }
        let hosted = s.host().sim().expect("run started");
        assert_eq!(s.host().run_config(), Some(&cfg));
        assert_eq!(hosted.world.clock.phase_tick, 0);
        assert_eq!(hosted.world.players, direct.world.players);
        assert!(s.host().command_log().is_empty());
    }

    /// The time keys' messages (P, `]`, Left arrow) through the local client: pause, speed, rewind.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn time_control_through_the_client() {
        let Ok(pack) = super::super::load::load_native(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/tea")) else { return };
        let mut req = RunRequest::new("tea", RunMode::Mechanic { phase: "p1".into(), mechanic: "protean_1".into() }, "lpdu");
        req.seed = Some(0);
        let mut s = Solo::new(Arc::new(pack), req, None, (1, 1), 0.0);
        let mut now = 0.0;
        let mut step = |s: &mut Solo, secs: f64| {
            for _ in 0..(secs * 60.0) as u32 {
                now += 1.0 / 60.0;
                s.poll(now);
            }
        };
        step(&mut s, 5.0);
        assert_eq!(s.stage, Stage::Running);
        let t5 = s.client.latest_view().unwrap().phase_tick;
        s.client.host_ctl(HostCtl::Pause);
        step(&mut s, 1.0);
        assert!(s.client.time().unwrap().paused);
        let paused_at = s.client.latest_view().unwrap().phase_tick;
        step(&mut s, 1.0);
        assert_eq!(s.client.latest_view().unwrap().phase_tick, paused_at);
        s.client.host_ctl(HostCtl::Resume);
        s.client.host_ctl(HostCtl::SetSpeed { num: 2, den: 1 });
        step(&mut s, 1.0);
        let t = s.client.time().unwrap().clone();
        assert!(!t.paused && t.speed_num == 2);
        // rewind 5 s of protocol ticks
        let head = t.tick;
        s.client.host_ctl(HostCtl::SeekTo { tick: head.saturating_sub(300) });
        step(&mut s, 0.5);
        let after = s.client.latest_view().unwrap().phase_tick;
        assert!(after < paused_at.max(t5), "rewind: {after} vs {paused_at}");
    }

    /// Hot seat: a spectator takes a seat in mid-run (the seat's pilot becomes human), then gives it back (bot again).
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn spectator_takes_and_gives_back_a_seat() {
        let Ok(pack) = super::super::load::load_native(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/tea")) else { return };
        let mut req = RunRequest::new("tea", RunMode::Mechanic { phase: "p1".into(), mechanic: "protean_1".into() }, "lpdu");
        req.seed = Some(0);
        let mut s = Solo::new(Arc::new(pack), req, None, (1, 1), 0.0);
        let mut now = 0.0;
        let mut step = |s: &mut Solo, secs: f64| {
            for _ in 0..(secs * 60.0) as u32 {
                now += 1.0 / 60.0;
                s.poll(now);
            }
        };
        step(&mut s, 3.0);
        assert_eq!(s.stage, Stage::Running);
        let seat = |s: &Solo| match (s.client.lobby(), s.client.id()) {
            (Some(l), Some(id)) => l.seat_of(id),
            _ => None,
        };
        assert_eq!(seat(&s), None);
        s.client.take_seat(Some(Slot::M2));
        step(&mut s, 1.0);
        assert_eq!(seat(&s), Some(Slot::M2));
        assert_eq!(s.host().sim().unwrap().world.player(Slot::M2).pilot, xivsim_sim_core::Pilot::Human);
        s.client.take_seat(None);
        step(&mut s, 1.0);
        assert_eq!(seat(&s), None);
        assert_eq!(s.host().sim().unwrap().world.player(Slot::M2).pilot, xivsim_sim_core::Pilot::Bot);
    }

    /// The app's start sequence on the repository pack: a seated local client, a fixed 60 Hz host polled at an
    /// irregular frame rate, the run reaches its end with the same verdict as the host's own world.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn solo_runs_protean_1_to_the_end() {
        let Ok(pack) = super::super::load::load_native(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/tea")) else { return };
        let pack = Arc::new(pack);
        let mut req = RunRequest::new("tea", RunMode::Mechanic { phase: "p1".into(), mechanic: "protean_1".into() }, "lpdu");
        req.seed = Some(0);
        req.focus = Some(Slot::R1);
        let mut s = Solo::new(pack, req, Some(Slot::R1), (4, 1), 1.0 / 60.0);
        let mut now = 0.0;
        let mut frames = 0;
        // frame times of 7 ms and 23 ms alternating: the host keeps its own 60 Hz steps
        while frames < 20_000 {
            now += if frames % 2 == 0 { 0.007 } else { 0.023 };
            s.poll(now);
            frames += 1;
            if s.host().run_ended() {
                break;
            }
            assert!(!matches!(s.stage, Stage::Failed(_)), "{:?}", s.stage);
        }
        assert_eq!(s.stage, Stage::Running);
        assert!(s.host().run_ended(), "run did not end");
        // the seat is human and never moved by input: the world says Human for r1
        let w = s.host().sim().unwrap().world.clone();
        assert_eq!(w.player(Slot::R1).pilot, xivsim_sim_core::Pilot::Human);
        // a few more polls deliver the last frame; the client's view agrees with the host's world
        for _ in 0..5 {
            now += 0.016;
            s.poll(now);
        }
        let v = s.client.latest_view().unwrap();
        assert_eq!(v.run_state, w.run_state);
        assert_eq!(v.fail_count, w.fail_count);
        assert!(matches!(v.run_state, RunState::Ended { .. }));
    }
}

#[cfg(test)]
mod change_tests {
    use super::*;
    use xivsim_sim_core::RunMode;

    /// The host's own window moves its session to another phase: the session announces it to the local client, waits
    /// for its answer, then starts the new run (a new run id, the new mode); a refused change leaves the run alone.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn the_host_moves_its_session_to_another_phase_and_back_refused_leaves_it_alone() {
        let Ok(pack) = super::super::load::load_native(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/tea")) else { return };
        let pack = Arc::new(pack);
        let mut req = RunRequest::new("tea", RunMode::Mechanic { phase: "p1".into(), mechanic: "protean_1".into() }, "lpdu");
        req.seed = Some(0);
        let mut s = Solo::new(pack.clone(), req, Some(Slot::R1), (1, 1), 0.0);
        let mut now = 0.0;
        let mut step = |s: &mut Solo, n: usize| {
            for _ in 0..n {
                now += 1.0 / 60.0;
                s.poll(now);
            }
        };
        step(&mut s, 120);
        assert_eq!(s.stage, Stage::Running);
        let old_run = s.client.run_id().unwrap();
        let args = GameArgs::from_list(&["x".into(), "--pack".into(), "packs/tea".into(), "--phase".into(), "3".into(), "--mech".into(), "temporal_stasis".into()]).unwrap();
        let ask = super::super::load::run_request(&pack, &args).unwrap();
        s.begin_change(args, pack.clone(), ask);
        step(&mut s, 5);
        // announced: the old run is over for this client, the host waits for its answer
        assert!(s.client.loading());
        assert!(s.change.is_some());
        assert_eq!(s.client.fight().map(|f| f.mode.clone()), Some(RunMode::Mechanic { phase: "p3".into(), mechanic: "temporal_stasis".into() }));
        assert_eq!(s.client.run_id(), Some(old_run));
        assert_eq!(crate::game::fight_key(&s.client).map(|k| k.pack), Some("tea".to_string()));
        s.client.fight_ready(xivsim_session::pack_run::pack_versions(&pack));
        step(&mut s, 5);
        assert!(!s.client.loading());
        assert_ne!(s.client.run_id(), Some(old_run));
        assert_eq!(s.client.run_config().map(|c| c.mode.clone()), Some(RunMode::Mechanic { phase: "p3".into(), mechanic: "temporal_stasis".into() }));
        assert_eq!(s.client.seat(), Some(Slot::R1), "the seat is kept");
        assert_eq!(s.stage, Stage::Running);

        // a change the host cannot build is refused: the fight goes on, the window is not asked to rebuild
        let run = s.client.run_id();
        let bad = RunRequest::new("nope", RunMode::FullPull, "x");
        let args = GameArgs::from_list(&["x".into(), "--pack".into(), "packs/tea".into(), "--phase".into(), "1".into(), "--mech".into(), "protean_1".into()]).unwrap();
        s.begin_change(args, pack, bad);
        step(&mut s, 10);
        assert!(s.change.is_none() && s.change_error.is_some());
        assert!(!s.client.loading());
        assert_eq!(s.client.run_id(), run);
        assert_eq!(s.stage, Stage::Running);
    }

    /// R38: Retry goes back to the starting point chosen at launch (phase + start point), not to P1 nor to the
    /// beginning of the phase, even when the strip was moved by hand meanwhile.
    fn retry_returns_to(req: RunRequest, phase: u8, from_t: f64) {
        let Ok(pack) = super::super::load::load_native(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/tea")) else { return };
        let mut s = Solo::new(Arc::new(pack), req.clone(), Some(Slot::R1), (1, 1), 0.0);
        let now = std::cell::Cell::new(0.0_f64);
        // polls until the run sits in `phase`, past `from_t` seconds of it, and is no longer seeking
        let settle = |s: &mut Solo, run: Option<u32>| {
            for _ in 0..20000 {
                now.set(now.get() + 1.0 / 60.0);
                s.poll(now.get());
                let seeking = s.client.time().is_some_and(|t| t.seeking);
                if let (Some(sim), false) = (s.host().sim(), seeking) {
                    if s.client.run_id() != run && sim.world.clock.phase == phase && sim.world.clock.phase_tick as f64 / 60.0 >= from_t {
                        return;
                    }
                }
            }
            panic!("the run never reached phase {phase} at {from_t} s");
        };
        settle(&mut s, None);
        let first = s.client.run_id();
        let t0 = s.host().sim().unwrap().world.clock.phase_tick;
        assert!(t0 as f64 / 60.0 < from_t + 5.0, "launch lands on the start point, not later: {t0}");
        // play on for a while, then the user drags the strip back to the very beginning of the fight
        for _ in 0..600 {
            now.set(now.get() + 1.0 / 60.0);
            s.poll(now.get());
        }
        assert!(s.host().sim().unwrap().world.clock.phase_tick > t0);
        s.client.host_ctl(HostCtl::SeekTo { tick: 0 });
        for _ in 0..600 {
            now.set(now.get() + 1.0 / 60.0);
            s.poll(now.get());
        }
        // a choice fixed by hand before the retry stays fixed after it
        s.client.host_ctl(HostCtl::SetChoice { key: "p1_hand1".into(), setting: xivsim_sim_core::ChoiceSetting::Fixed(1) });
        for _ in 0..60 {
            now.set(now.get() + 1.0 / 60.0);
            s.poll(now.get());
        }
        s.client.host_ctl(HostCtl::Retry { new_seed: false, keep_log: false });
        settle(&mut s, first);
        assert_eq!(s.host().run_config().and_then(|c| c.choices.get("p1_hand1").cloned()), Some(xivsim_sim_core::ChoiceSetting::Fixed(1)), "retry keeps the fixed choice");
        let sim = s.host().sim().unwrap();
        assert_eq!(sim.world.clock.phase, phase, "retry keeps the phase");
        let t1 = sim.world.clock.phase_tick;
        assert!(t1 as f64 / 60.0 >= from_t && t1 as f64 / 60.0 < from_t + 5.0, "retry lands on the start point: {t1}");
        assert_eq!(s.host().run_config().map(|c| c.mode.clone()), Some(req.mode.clone()));
        assert_eq!(s.client.seat(), Some(Slot::R1), "the seat is kept");
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn retry_of_a_p4_start_goes_back_to_that_start() {
        let mut req = RunRequest::new("tea", RunMode::Phase { phase: "p4".into(), start: "fate_calibration_alpha".into() }, "lpdu");
        req.seed = Some(0);
        retry_returns_to(req, 3, 55.0);
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn retry_of_a_chained_p4_start_goes_back_to_that_start() {
        let mut req = RunRequest::new("tea", RunMode::FullPull, "lpdu");
        req.seed = Some(0);
        req.begin = Some(("p4".into(), "fate_calibration_alpha".into()));
        retry_returns_to(req, 3, 55.0);
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn retry_of_a_p1_start_goes_back_to_p1() {
        let mut req = RunRequest::new("tea", RunMode::FullPull, "lpdu");
        req.seed = Some(0);
        retry_returns_to(req, 0, 0.0);
    }
}
