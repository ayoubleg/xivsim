//! `net-sim`: one process plays a whole session through a relay (the native `xivsim-server`, the Cloudflare Worker
//! under `wrangler dev`, or either behind the link proxy of `tools/multi/linkproxy.mjs`): a headless host and N
//! simulated guests, then a scenario, then a verdict (`RESULT PASS` / `RESULT FAIL <why>`, exit code 0 / 1).
//!
//! The guests are plain `Client`s over `WsTransport`, the same code as the application's guest: they take seats and
//! move through the same commands as a human.
//!
//! Scenarios: `spectate` (all guests watch; with `--compare-solo` the host's journal must equal the solo run's),
//! `seat` (guest 1 takes T1 and moves; the host applies it, the others see it), `reconnect` (guest 1's link is cut
//! mid-run, comes back with its rejoin token and gets its seat and its place back), `kick` (the host kicks guest 1:
//! it is told, its seat goes back to a bot, and it cannot come back), `hostquit` (the host leaves: every guest is
//! told, the code is gone), `late` (the last guests arrive while the run is going).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clap::Args;
use xivsim_session::ws::{create_session, WsError, WsTransport};
use xivsim_session::{
    Client, ClientConfig, ClientHello, ClientStatus, Host, HostConfig, HostCtl, JournalSpec, PackVersion, RunRequest,
    TransportRole,
};
use xivsim_sim_core::journal::TextRenderer;
use xivsim_sim_core::{CommandKind, Slot, Vec2};

use crate::netcmd::DEFAULT_SERVER;
use crate::run::{build_config, fill_header, run_session, session_setup, PackLoc, RunSpec, Select};

#[derive(Args, Clone)]
pub struct NetSimArgs {
    pub pack: PathBuf,
    #[arg(long)]
    pub base: Option<PathBuf>,
    /// relay: `host:port`, `ws://...`, `wss://...`
    #[arg(long, default_value = DEFAULT_SERVER)]
    pub server: String,
    #[arg(long, default_value = "Hoster")]
    pub nickname: String,
    #[arg(long)]
    pub phase: String,
    #[arg(long)]
    pub mech: Option<String>,
    #[arg(long, default_value = "lpdu")]
    pub strat: String,
    #[arg(long, default_value_t = 0)]
    pub seed: u64,
    /// simulated guests
    #[arg(long, default_value_t = 7)]
    pub guests: usize,
    /// spectate | seat | reconnect | kick | hostquit | late
    #[arg(long, default_value = "spectate")]
    pub scenario: String,
    /// fixed interpolation delay of the guests, ms (default: from the measured round trip)
    #[arg(long)]
    pub interp_ms: Option<f64>,
    /// write the host's journal there
    #[arg(long)]
    pub journal: Option<PathBuf>,
    /// also play the same run solo and require the same journal
    #[arg(long)]
    pub compare_solo: bool,
    /// wall-clock pacing: 1 = real time, 0 = as fast as the machine goes
    #[arg(long, default_value_t = 1.0)]
    pub speed: f64,
    /// give up after this many seconds of wall clock
    #[arg(long, default_value_t = 180.0)]
    pub max_secs: f64,
    /// reconnect scenario: seconds the link stays down
    #[arg(long, default_value_t = 3.0)]
    pub down: f64,
    /// guests arriving late (`late` scenario)
    #[arg(long, default_value_t = 2)]
    pub late: usize,
    /// the host connects here (default: `--server`); the guests use `--server`, e.g. a link proxy
    #[arg(long)]
    pub host_server: Option<String>,
    /// reconnect scenario: instead of dropping guest 1 alone, GET this URL (the proxy's `/cut`: every guest's TCP
    /// connection dies) and let every guest find out by itself, then come back with its token
    #[arg(long)]
    pub cut_url: Option<String>,
    /// `change` scenario: phase of the second fight, in the same pack (the host moves the session there)
    #[arg(long, default_value = "p3")]
    pub change_phase: String,
    /// `change` scenario: mechanic of the second fight (default: the phase from its first start point)
    #[arg(long)]
    pub change_mech: Option<String>,
    /// `change` scenario: another pack folder for the third fight (e.g. packs/dsr); the last guest does not have it
    #[arg(long)]
    pub change_pack: Option<PathBuf>,
    #[arg(long, default_value = "p1")]
    pub change_pack_phase: String,
}

struct G {
    nick: String,
    /// what this guest tells the host it holds (its `Hello` packs, and its answer to a fight change)
    have: Vec<PackVersion>,
    /// the last fight change it answered
    acked: u32,
    client: Option<Client>,
    now: f64,
    token: Option<u64>,
    /// ticks seen, arrival gaps (s) between host frames, display motion per frame
    states: u64,
    last_tick: u64,
    last_arrival: Option<f64>,
    max_gap: f64,
    motion: Vec<f64>,
    prev_pos: Option<Vec<Vec2>>,
    rtt_max: f64,
}

impl G {
    fn new(nick: &str) -> G {
        G {
            nick: nick.into(),
            have: Vec::new(),
            acked: 0,
            client: None,
            now: 0.0,
            token: None,
            states: 0,
            last_tick: 0,
            last_arrival: None,
            max_gap: 0.0,
            motion: vec![],
            prev_pos: None,
            rtt_max: 0.0,
        }
    }

    fn connect(&mut self, server: &str, code: &str, packs: &[PackVersion], interp: Option<f64>) -> Result<(), WsError> {
        let t = WsTransport::connect_guest(server, code, &self.nick)?;
        self.have = packs.to_vec();
        self.client = Some(Client::new(
            Box::new(t),
            ClientHello {
                app_version: "xivsim-cli".into(),
                nickname: self.nick.clone(),
                packs: packs.to_vec(),
                rejoin_token: self.token,
                admin_token: None,
            },
            ClientConfig { interp_delay_s: interp },
        ));
        Ok(())
    }

    fn step(&mut self, dt: f64) {
        self.now += dt;
        let Some(c) = self.client.as_mut() else { return };
        c.poll(self.now);
        if let Some(t) = c.rejoin_token() {
            self.token = Some(t);
        }
        // the application's guest does the same once it has loaded the announced fight: it says what it holds
        if let (true, Some(f)) = (c.loading(), c.fight().map(|f| f.id)) {
            if self.acked != f {
                self.acked = f;
                c.fight_ready(self.have.clone());
            }
        }
        let tick = c.latest_tick();
        if tick != self.last_tick {
            if let Some(prev) = self.last_arrival {
                self.max_gap = self.max_gap.max(self.now - prev);
            }
            self.last_arrival = Some(self.now);
            self.last_tick = tick;
            self.states += 1;
        }
        if let Some(r) = c.rtt_s() {
            self.rtt_max = self.rtt_max.max(r);
        }
        // what the screen would show this frame
        if let Some(v) = c.view_at(self.now) {
            let pos: Vec<Vec2> = v.view.players.iter().map(|p| p.pos).collect();
            if let Some(prev) = &self.prev_pos {
                let m: f64 = pos.iter().zip(prev).map(|(a, b)| ((a.x - b.x).powi(2) + (a.z - b.z).powi(2)).sqrt()).sum();
                self.motion.push(m);
            }
            self.prev_pos = Some(pos);
        }
    }

    fn welcomed(&self) -> bool {
        self.client.as_ref().is_some_and(|c| c.status() == &ClientStatus::Welcomed)
    }

    fn status(&self) -> Option<ClientStatus> {
        self.client.as_ref().map(|c| c.status().clone())
    }

    /// Frames where the display stood still although it was moving around that frame (a judder measure), and the
    /// longest run of them.
    fn freezes(&self) -> (usize, usize) {
        let m = &self.motion;
        let (mut n, mut run, mut best) = (0, 0, 0);
        for i in 0..m.len() {
            let lo = i.saturating_sub(6);
            let hi = (i + 7).min(m.len());
            let avg = m[lo..hi].iter().sum::<f64>() / (hi - lo) as f64;
            if m[i] < 1e-9 && avg > 0.002 {
                n += 1;
                run += 1;
                best = best.max(run);
            } else {
                run = 0;
            }
        }
        (n, best)
    }
}

fn fail(msg: impl Into<String>) -> i32 {
    println!("RESULT FAIL {}", msg.into());
    1
}

pub fn net_sim(a: NetSimArgs) -> i32 {
    match run(&a) {
        Ok(code) => code,
        Err(e) => fail(e),
    }
}

fn run(a: &NetSimArgs) -> Result<i32, String> {
    if a.scenario == "change" {
        return run_change(a);
    }
    let loc = PackLoc::new(&a.pack, a.base.clone());
    let s = session_setup(&loc)?;
    let select = match &a.mech {
        Some(m) => Select::Mech(m.clone()),
        None => Select::Phase,
    };
    let mut spec = RunSpec::new(&a.phase, select, &a.strat);
    spec.seed = a.seed;
    let cfg = build_config(&s.pack, &spec)?;
    let packs = s.library.packs.clone();
    let interp = a.interp_ms.map(|m| m / 1000.0);

    // --- the host, on the relay
    let hs = a.host_server.clone().unwrap_or_else(|| a.server.clone());
    let code = create_session(&hs).map_err(|e| format!("create session: {e}"))?;
    let t = WsTransport::connect_host(&hs, &code, &a.nickname).map_err(|e| format!("host connect: {e}"))?;
    let mut host = Host::new(
        HostConfig { app_version: "xivsim-cli".into(), nickname: Some(a.nickname.clone()), ..HostConfig::default() },
        s.library,
    );
    host.set_journal(Some(JournalSpec { text: s.text.clone() as Arc<dyn TextRenderer>, include_extensions: true }));
    host.add_transport(Box::new(t), TransportRole::Remote).map_err(|e| format!("{e:?}"))?;
    let mut req = RunRequest::new(s.pack.id(), cfg.mode.clone(), &spec.strat);
    req.choices = cfg.choices.clone();
    req.seed = Some(spec.seed);
    println!("SESSION {code}");

    let late = if a.scenario == "late" { a.late.min(a.guests) } else { 0 };
    let early = a.guests - late;
    let mut gs: Vec<G> = (1..=a.guests).map(|i| G::new(&format!("Guest{i}"))).collect();
    for g in gs.iter_mut().take(early) {
        g.connect(&a.server, &code, &packs, interp).map_err(|e| format!("{}: {e}", g.nick))?;
    }

    let dt = 1.0 / 60.0;
    let wall = Instant::now();
    let mut now = 0.0f64;
    let pace = |now: f64| {
        if a.speed > 0.0 {
            if let Some(d) = Duration::from_secs_f64(now / a.speed).checked_sub(wall.elapsed()) {
                std::thread::sleep(d);
            }
        }
    };
    let tick = |host: &mut Host, gs: &mut [G], now: &mut f64| {
        *now += dt;
        host.poll(*now);
        for g in gs.iter_mut() {
            g.step(dt);
        }
    };
    let timeout = |wall: &Instant| wall.elapsed().as_secs_f64() > a.max_secs;

    // --- everybody in
    while host.lobby().clients.len() < early || gs.iter().take(early).any(|g| !g.welcomed()) {
        tick(&mut host, &mut gs, &mut now);
        pace(now);
        if timeout(&wall) {
            let st: Vec<String> = gs.iter().take(early).map(|g| format!("{}={:?}", g.nick, g.status())).collect();
            return Err(format!("guests not all welcomed ({} known to the host): {}", host.lobby().clients.len(), st.join(" ")));
        }
    }
    println!("[SIM] {early} guests welcomed");
    host.control(HostCtl::StartRun(req)).map_err(|e| format!("{e:?}"))?;
    host.control(HostCtl::FillBots).map_err(|e| format!("{e:?}"))?;
    let t_run = now;

    // --- scenario
    let (mut sat, mut moved, mut cut_at, mut back_at, mut joined_late, mut kicked, mut quit) = (false, false, None::<f64>, None::<f64>, false, false, false);
    let (mut pos_before_cut, mut seat_after_back, mut moved_after_back) = (None::<Vec2>, None::<Option<Slot>>, false);
    let mut notes: Vec<String> = vec![];
    let mut problems: Vec<String> = vec![];
    let mut kick_check_at = None::<f64>;
    let mut kicked_client = None;
    let mut host_alive = true;
    let mut late_done_at = None::<f64>;

    while host_alive && !host.run_ended() {
        tick(&mut host, &mut gs, &mut now);
        pace(now);
        if timeout(&wall) {
            return Err("timeout".into());
        }
        let t = now - t_run;
        match a.scenario.as_str() {
            "seat" | "reconnect" | "kick" => {
                if !sat && t > 1.0 && gs[0].welcomed() {
                    sat = true;
                    gs[0].client.as_mut().unwrap().take_seat(Some(Slot::T1));
                }
                if sat && !moved && t > 2.0 && gs[0].client.as_ref().is_some_and(|c| c.seat() == Some(Slot::T1)) {
                    moved = true;
                    gs[0].client.as_mut().unwrap().send_input(vec![CommandKind::Move { dir: Vec2::new(1.0, 0.0) }]);
                }
            }
            _ => {}
        }
        match a.scenario.as_str() {
            "reconnect" => {
                if moved && cut_at.is_none() && t > 5.0 {
                    pos_before_cut = host_pos(&host, Slot::T1);
                    cut_at = Some(t);
                    match &a.cut_url {
                        Some(u) => println!("[SIM] t={t:.1}s link cut by {u}: {}", http_get(u)),
                        None => {
                            gs[0].client = None; // the link drops (socket closed without a goodbye message)
                            println!("[SIM] t={t:.1}s guest 1 link cut (token {:?})", gs[0].token.is_some());
                        }
                    }
                }
                if let (Some(c), None) = (cut_at, back_at) {
                    if t > c + a.down {
                        back_at = Some(t);
                        let mut n = 0;
                        for g in gs.iter_mut() {
                            if g.client.is_none() || g.status() == Some(ClientStatus::Disconnected) {
                                g.connect(&a.server, &code, &packs, interp).map_err(|e| format!("{} reconnect refused: {e}", g.nick))?;
                                n += 1;
                            }
                        }
                        println!("[SIM] t={t:.1}s {n} guest(s) reconnect with their rejoin token");
                    }
                }
                if let Some(b) = back_at {
                    if seat_after_back.is_none() && t > b + 1.5 {
                        let c = gs[0].client.as_ref().unwrap();
                        seat_after_back = Some(c.seat());
                        println!("[SIM] after reconnect: status={:?} seat={:?} nick={}", c.status(), c.seat(), c.nickname());
                        if c.status() != &ClientStatus::Welcomed {
                            problems.push(format!("not welcomed after reconnect: {:?}", c.status()));
                        }
                        if c.seat() != Some(Slot::T1) {
                            problems.push(format!("seat not given back: {:?}", c.seat()));
                        }
                        if c.nickname() != "Guest1" {
                            problems.push(format!("nickname changed: {}", c.nickname()));
                        }
                        for g in gs.iter().skip(1) {
                            if !g.welcomed() {
                                problems.push(format!("{} not welcomed after the cut: {:?}", g.nick, g.status()));
                            }
                        }
                    }
                    if seat_after_back.is_some() && !moved_after_back && t > b + 2.0 {
                        moved_after_back = true;
                        pos_before_cut = host_pos(&host, Slot::T1);
                        gs[0].client.as_mut().unwrap().send_input(vec![CommandKind::Move { dir: Vec2::new(0.0, 1.0) }]);
                    }
                }
            }
            "kick" => {
                if moved && !kicked && t > 4.0 {
                    kicked = true;
                    let id = gs[0].client.as_ref().and_then(|c| c.id());
                    kicked_client = id;
                    if let Some(id) = id {
                        host.control(HostCtl::Kick { client: id }).map_err(|e| format!("{e:?}"))?;
                    }
                    kick_check_at = Some(t + 1.5);
                }
                if let Some(at) = kick_check_at {
                    if t > at {
                        kick_check_at = None;
                        let st = gs[0].status();
                        println!("[SIM] after kick: guest 1 status={st:?}");
                        if st != Some(ClientStatus::Kicked) && st != Some(ClientStatus::Disconnected) {
                            problems.push(format!("kicked guest still {st:?}"));
                        }
                        let seat_back = host.lobby().seats.iter().all(|s| !matches!(s, xivsim_session::Seat::Human(_)));
                        if !seat_back {
                            problems.push("kicked guest's seat not freed".into());
                        }
                        match WsTransport::connect_guest(&hs, &code, "Guest1") {
                            Err(WsError::Refused { status: 403, reason }) => println!("[SIM] coming back refused: 403 {reason}"),
                            Err(e) => problems.push(format!("coming back refused oddly: {e}")),
                            Ok(_) => problems.push("kicked guest could come back".into()),
                        }
                        notes.push(format!("kicked client {kicked_client:?}"));
                    }
                }
            }
            "late" => {
                if !joined_late && t > 3.0 {
                    joined_late = true;
                    for g in gs.iter_mut().skip(early) {
                        g.connect(&a.server, &code, &packs, interp).map_err(|e| format!("{}: {e}", g.nick))?;
                    }
                    late_done_at = Some(t);
                    println!("[SIM] t={t:.1}s {late} guests join the running session");
                }
            }
            "hostquit" => {
                if t > 5.0 && !quit {
                    quit = true;
                    println!("[SIM] t={t:.1}s the host leaves");
                    host_alive = false;
                }
            }
            _ => {}
        }
    }
    let ended_at = now - t_run;

    if a.scenario == "hostquit" {
        drop(host);
        let mut c = 0;
        while c < 120 && gs.iter().any(|g| g.status() != Some(ClientStatus::Disconnected)) {
            for g in gs.iter_mut() {
                g.step(dt);
            }
            std::thread::sleep(Duration::from_millis(10));
            c += 1;
        }
        for g in &gs {
            if g.status() != Some(ClientStatus::Disconnected) {
                problems.push(format!("{} not told the host left: {:?}", g.nick, g.status()));
            }
        }
        match WsTransport::connect_guest(&hs, &code, "Late") {
            Err(WsError::Refused { status: 404, .. }) => println!("[SIM] the code is gone (404)"),
            other => problems.push(format!("code still alive after the host left: {:?}", other.err())),
        }
        return finish(a, problems, &gs, ended_at, None);
    }

    // a few more frames so the last states arrive
    for _ in 0..90 {
        tick(&mut host, &mut gs, &mut now);
        pace(now);
    }
    let host_tick = host.sim().map(|s| s.world.clock.phase_tick).unwrap_or(0);

    // --- checks
    let up: Vec<&G> = gs.iter().filter(|g| g.client.is_some()).collect();
    for g in &up {
        if g.states < 100 {
            problems.push(format!("{} saw only {} states", g.nick, g.states));
        }
    }
    if a.scenario == "seat" || a.scenario == "reconnect" {
        if !moved {
            problems.push("the guest never got to move (seat not granted)".into());
        } else if a.scenario == "seat" {
            let log = host.command_log();
            if !log.iter().any(|(_, c)| matches!(c.kind, CommandKind::Move { .. })) {
                problems.push("the host never applied a Move".into());
            }
            let (mine, others) = (gs[0].prev_pos.as_ref().map(|p| p[Slot::T1.index()]), gs[1].prev_pos.as_ref().map(|p| p[Slot::T1.index()]));
            if mine != others {
                notes.push(format!("T1 differs between guest 1 {mine:?} and guest 2 {others:?} (end of run frame)"));
            }
            if mine.map(|p| p.x) == Some(100.0) {
                problems.push("T1 did not move".into());
            }
        }
    }
    if a.scenario == "reconnect" {
        let now_pos = host_pos(&host, Slot::T1);
        if pos_before_cut == now_pos {
            problems.push("T1 did not move after the reconnect".into());
        }
    }
    if a.scenario == "late" {
        for g in gs.iter().skip(early) {
            if g.states < 50 {
                problems.push(format!("late guest {} saw only {} states", g.nick, g.states));
            }
        }
        notes.push(format!("late guests joined at t={:.1}s", late_done_at.unwrap_or(0.0)));
    }

    // --- journal
    let mut verdict_journal = None;
    let mut world = host.sim().map(|s| s.world.clone());
    if let (Some(h), Some(w)) = (host.journal_header_mut(), world.as_ref()) {
        fill_header(h, &s.pack, &cfg, w, &s.text, &spec.lang, &spec.args);
    }
    let journal = host.take_journal().unwrap_or_default();
    if let Some(p) = &a.journal {
        crate::run::write_journal(p, &journal)?;
        println!("[SIM] journal written: {}", p.display());
    }
    if a.compare_solo {
        let solo = run_session(&loc, &spec)?;
        let same = solo.journal == journal;
        println!("[SIM] solo journal {} lines, net journal {} lines: {}", solo.journal.lines().count(), journal.lines().count(), if same { "IDENTICAL" } else { "DIFFERENT" });
        if !same {
            let first = solo.journal.lines().zip(journal.lines()).enumerate().find(|(_, (x, y))| x != y);
            if let Some((i, (x, y))) = first {
                println!("[SIM] first difference line {}:\n  solo: {x}\n  net:  {y}", i + 1);
            }
            problems.push("host journal differs from the solo run".into());
        }
        verdict_journal = Some(same);
    }
    world.take();
    println!("[SIM] host phase tick {host_tick}; run ended at t={ended_at:.1}s");
    for n in notes {
        println!("[SIM] {n}");
    }
    finish(a, problems, &gs, ended_at, verdict_journal)
}

/// `GET url` (plain http, a test helper): the answer's first line.
fn http_get(url: &str) -> String {
    use std::io::{Read, Write};
    let rest = url.trim_start_matches("http://");
    let (auth, path) = rest.split_once('/').unwrap_or((rest, ""));
    let Ok(mut s) = std::net::TcpStream::connect(auth) else { return "unreachable".into() };
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = write!(s, "GET /{path} HTTP/1.1\r\nHost: {auth}\r\nConnection: close\r\n\r\n");
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    out.lines().next().unwrap_or("").to_string()
}

fn host_pos(host: &Host, s: Slot) -> Option<Vec2> {
    host.sim().and_then(|x| x.world.players.get(s.index()).map(|p| p.pos))
}

fn finish(_a: &NetSimArgs, problems: Vec<String>, gs: &[G], _t: f64, _same: Option<bool>) -> Result<i32, String> {
    for g in gs {
        let (n, run) = g.freezes();
        println!(
            "[SIM] {}: states={} max_gap={:.0}ms rtt_max={:.0}ms freezes={} (longest {} frames) status={:?}",
            g.nick,
            g.states,
            g.max_gap * 1000.0,
            g.rtt_max * 1000.0,
            n,
            run,
            g.status()
        );
    }
    if problems.is_empty() {
        println!("RESULT PASS");
        Ok(0)
    } else {
        Ok(fail(problems.join("; ")))
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// `change`: the host moves the live session to another phase, then to another pack
// ---------------------------------------------------------------------------------------------------------------------

/// Two (or more) packs behind one library: the host of a session that can change its fight to another pack.
struct MultiFactory(Vec<(String, Arc<dyn xivsim_session::RunFactory>)>);

impl xivsim_session::RunFactory for MultiFactory {
    fn build(&self, req: &RunRequest) -> Result<xivsim_session::BuiltRun, String> {
        match self.0.iter().find(|(id, _)| *id == req.pack) {
            Some((_, f)) => f.build(req),
            None => Err(format!("no pack {}", req.pack)),
        }
    }
}

fn request_of(pack_id: &str, cfg: &xivsim_sim_core::RunConfig, spec: &RunSpec) -> RunRequest {
    let mut r = RunRequest::new(pack_id, cfg.mode.clone(), &spec.strat);
    r.choices = cfg.choices.clone();
    r.seed = Some(spec.seed);
    r
}

/// The run a host would play if it had been started directly at this point, with these seats taken by guests that
/// never move: the journal a change of fight must reproduce.
fn direct_run(s: &crate::run::SessionSetup, spec: &RunSpec, cfg: &xivsim_sim_core::RunConfig, seats: &[Slot]) -> Result<String, String> {
    let mut host = Host::new(HostConfig { app_version: "xivsim-cli".into(), nickname: Some("Hoster".into()), ..HostConfig::default() }, s.library.clone());
    host.set_journal(Some(JournalSpec { text: s.text.clone() as Arc<dyn TextRenderer>, include_extensions: true }));
    let (ht, cts) = xivsim_session::MemoryTransport::hub(seats.len());
    host.add_transport(Box::new(ht), TransportRole::Remote).map_err(|e| format!("{e:?}"))?;
    let mut clients: Vec<Client> = cts
        .into_iter()
        .enumerate()
        .map(|(i, ct)| {
            Client::new(
                Box::new(ct),
                ClientHello { app_version: "xivsim-cli".into(), nickname: format!("Guest{}", i + 1), packs: s.library.packs.clone(), rejoin_token: None, admin_token: None },
                ClientConfig { interp_delay_s: Some(0.0) },
            )
        })
        .collect();
    let mut now = 0.0;
    let mut frames = |host: &mut Host, clients: &mut [Client], n: usize| {
        for _ in 0..n {
            now += 1.0 / 60.0;
            host.poll(now);
            for c in clients.iter_mut() {
                c.poll(now);
            }
        }
    };
    frames(&mut host, &mut clients, 4);
    for (c, slot) in clients.iter_mut().zip(seats) {
        c.take_seat(Some(*slot));
    }
    frames(&mut host, &mut clients, 4);
    host.control(HostCtl::StartRun(request_of(s.pack.id(), cfg, spec))).map_err(|e| format!("{e:?}"))?;
    host.control(HostCtl::FillBots).map_err(|e| format!("{e:?}"))?;
    let mut n = 0;
    while !host.run_ended() && n < 200_000 {
        frames(&mut host, &mut clients, 1);
        n += 1;
    }
    let world = host.sim().map(|x| x.world.clone()).ok_or("direct run: no run")?;
    if let Some(h) = host.journal_header_mut() {
        fill_header(h, &s.pack, cfg, &world, &s.text, &spec.lang, &spec.args);
    }
    Ok(host.take_journal().unwrap_or_default())
}

fn run_change(a: &NetSimArgs) -> Result<i32, String> {
    let loc = PackLoc::new(&a.pack, a.base.clone());
    let s = session_setup(&loc)?;
    let sel1 = match &a.mech {
        Some(m) => Select::Mech(m.clone()),
        None => Select::Phase,
    };
    let mut spec1 = RunSpec::new(&a.phase, sel1, &a.strat);
    spec1.seed = a.seed;
    let cfg1 = build_config(&s.pack, &spec1)?;
    let sel2 = match &a.change_mech {
        Some(m) => Select::Mech(m.clone()),
        None => Select::Phase,
    };
    let mut spec2 = RunSpec::new(&a.change_phase, sel2, &a.strat);
    spec2.seed = a.seed;
    let cfg2 = build_config(&s.pack, &spec2)?;
    // the other pack, if any: the host can start it, the guests 1 and 2 hold it, the last guest does not
    let other = match &a.change_pack {
        Some(p) => {
            let o = session_setup(&PackLoc::new(p, a.base.clone()))?;
            let mut spec3 = RunSpec::new(&a.change_pack_phase, Select::Phase, &spec1.strat);
            spec3.strat = crate::run::default_strat(&o.pack);
            spec3.seed = a.seed;
            let cfg3 = build_config(&o.pack, &spec3)?;
            Some((o, spec3, cfg3))
        }
        None => None,
    };
    let mut versions = s.library.packs.clone();
    let mut factories: Vec<(String, Arc<dyn xivsim_session::RunFactory>)> = vec![(s.pack.id().to_string(), s.library.factory.clone())];
    if let Some((o, _, _)) = &other {
        versions.extend(o.library.packs.clone());
        factories.push((o.pack.id().to_string(), o.library.factory.clone()));
    }
    let library = xivsim_session::PackLibrary::new(versions.clone(), Arc::new(MultiFactory(factories)));

    let hs = a.host_server.clone().unwrap_or_else(|| a.server.clone());
    let code = create_session(&hs).map_err(|e| format!("create session: {e}"))?;
    let t = WsTransport::connect_host(&hs, &code, &a.nickname).map_err(|e| format!("host connect: {e}"))?;
    let mut host = Host::new(HostConfig { app_version: "xivsim-cli".into(), nickname: Some(a.nickname.clone()), ..HostConfig::default() }, library);
    host.set_journal(Some(JournalSpec { text: s.text.clone() as Arc<dyn TextRenderer>, include_extensions: true }));
    host.add_transport(Box::new(t), TransportRole::Remote).map_err(|e| format!("{e:?}"))?;
    println!("SESSION {code}");

    let seats = [Slot::T1, Slot::H1, Slot::R1, Slot::M1, Slot::M2, Slot::R2, Slot::H2];
    let n = a.guests.clamp(1, seats.len());
    let mut gs: Vec<G> = (1..=n).map(|i| G::new(&format!("Guest{i}"))).collect();
    let interp = a.interp_ms.map(|m| m / 1000.0);
    for (i, g) in gs.iter_mut().enumerate() {
        // the last guest lacks the other pack
        let have = if i + 1 == n && other.is_some() { s.library.packs.clone() } else { versions.clone() };
        g.connect(&a.server, &code, &have, interp).map_err(|e| format!("{}: {e}", g.nick))?;
    }
    let dt = 1.0 / 60.0;
    let wall = Instant::now();
    let mut now = 0.0f64;
    let mut problems: Vec<String> = vec![];
    macro_rules! frames {
        ($n:expr) => {
            for _ in 0..$n {
                now += dt;
                host.poll(now);
                for g in gs.iter_mut() {
                    g.step(dt);
                }
                if a.speed > 0.0 {
                    if let Some(d) = Duration::from_secs_f64(now / a.speed).checked_sub(wall.elapsed()) {
                        std::thread::sleep(d);
                    }
                }
                if wall.elapsed().as_secs_f64() > a.max_secs {
                    return Err("timeout".into());
                }
            }
        };
    }
    macro_rules! until {
        ($cond:expr, $what:expr) => {
            let mut guard = 0u32;
            while !$cond {
                frames!(1);
                guard += 1;
                if guard > 200_000 {
                    return Err(format!("never: {}", $what));
                }
            }
        };
    }
    until!(gs.iter().all(|g| g.welcomed()) && host.lobby().clients.len() >= n, "everybody welcomed");
    println!("[SIM] {n} guests welcomed");
    host.control(HostCtl::StartRun(request_of(s.pack.id(), &cfg1, &spec1))).map_err(|e| format!("{e:?}"))?;
    for (g, slot) in gs.iter_mut().zip(seats) {
        g.client.as_mut().unwrap().take_seat(Some(slot));
    }
    host.control(HostCtl::FillBots).map_err(|e| format!("{e:?}"))?;
    frames!(180);
    let seats_before = host.lobby().seats;
    let ids: Vec<_> = gs.iter().map(|g| g.client.as_ref().and_then(|c| c.id())).collect();
    for (g, slot) in gs.iter().zip(seats) {
        if g.client.as_ref().and_then(|c| c.seat()) != Some(slot) {
            problems.push(format!("{} not seated on {slot:?} before the change", g.nick));
        }
    }
    println!("[SIM] first fight {:?}: seats taken, t={:.1}s", cfg1.mode, host.sim().map(|x| x.world.clock.phase_tick as f64 / 60.0).unwrap_or(0.0));

    // --- 1. another phase of the same pack
    host.control(HostCtl::ChangeFight(request_of(s.pack.id(), &cfg2, &spec2))).map_err(|e| format!("change refused: {e:?}"))?;
    if !host.loading() && host.lobby().phase != xivsim_session::SessionPhase::Running {
        problems.push("change: neither loading nor started".into());
    }
    until!(!host.loading(), "the change starts");
    frames!(30);
    for (i, g) in gs.iter().enumerate() {
        let c = g.client.as_ref().unwrap();
        if c.status() != &ClientStatus::Welcomed {
            problems.push(format!("{} not welcomed after the change: {:?}", g.nick, c.status()));
        }
        if c.seat() != Some(seats[i]) || c.id() != ids[i] {
            problems.push(format!("{}: seat or id changed by the change ({:?} {:?})", g.nick, c.seat(), c.id()));
        }
        if c.loading() || c.run_config().map(|r| &r.mode) != Some(&cfg2.mode) {
            problems.push(format!("{} does not hold the new fight: {:?}", g.nick, c.run_config().map(|r| &r.mode)));
        }
    }
    if host.lobby().seats != seats_before {
        problems.push("the seats of the lobby changed".into());
    }
    println!("[SIM] changed to {:?}: all {n} guests connected, same seats", cfg2.mode);
    until!(host.run_ended(), "the second fight ends");
    frames!(90);
    let world = host.sim().map(|x| x.world.clone()).ok_or("no run after the change")?;
    if let Some(h) = host.journal_header_mut() {
        fill_header(h, &s.pack, &cfg2, &world, &s.text, &spec2.lang, &spec2.args);
    }
    let net_journal = host.take_journal().unwrap_or_default();
    let direct = direct_run(&s, &spec2, &cfg2, &seats[..n])?;
    let same = net_journal == direct;
    println!("[SIM] journal after the change {} lines, run started directly at that point {} lines: {}", net_journal.lines().count(), direct.lines().count(), if same { "IDENTICAL" } else { "DIFFERENT" });
    if !same {
        if let Some((i, (x, y))) = net_journal.lines().zip(direct.lines()).enumerate().find(|(_, (x, y))| x != y) {
            println!("[SIM] first difference line {}:\n  change: {x}\n  direct: {y}", i + 1);
        }
        problems.push("the journal after the change differs from a run started at that point".into());
    }
    if let Some(p) = &a.journal {
        crate::run::write_journal(p, &net_journal)?;
    }

    // --- 2. another pack; the last guest does not have it
    if let Some((o, spec3, cfg3)) = &other {
        host.control(HostCtl::ChangeFight(request_of(o.pack.id(), cfg3, spec3))).map_err(|e| format!("pack change refused: {e:?}"))?;
        until!(!host.loading(), "the pack change starts");
        frames!(60);
        let lobby = host.lobby().clone();
        for (i, g) in gs.iter().enumerate() {
            let c = g.client.as_ref().unwrap();
            let last = i + 1 == n;
            if c.status() != &ClientStatus::Welcomed || c.seat() != Some(seats[i]) {
                problems.push(format!("{} left or lost its seat after the pack change: {:?} {:?}", g.nick, c.status(), c.seat()));
            }
            let info = lobby.clients.iter().find(|x| Some(x.id) == c.id());
            if info.map(|x| x.pack_ok) != Some(!last) {
                problems.push(format!("{}: pack_ok {:?}, expected {}", g.nick, info.map(|x| x.pack_ok), !last));
            }
            if last != c.pack_mismatch().is_some() {
                problems.push(format!("{}: message about the missing pack {:?} (expected {last})", g.nick, c.pack_mismatch().map(|m| &m.0)));
            }
            if c.run_pack().map(|p| p.id.as_str()) != Some(o.pack.id()) {
                problems.push(format!("{} holds the run of {:?}, not {}", g.nick, c.run_pack().map(|p| &p.id), o.pack.id()));
            }
            let pilot = host.sim().map(|x| x.world.player(seats[i]).pilot);
            let want = if last { xivsim_sim_core::Pilot::Bot } else { xivsim_sim_core::Pilot::Human };
            if pilot != Some(want) {
                problems.push(format!("{}: pilot {pilot:?}, expected {want:?}", g.nick));
            }
        }
        println!("[SIM] changed to pack {}: {} guests still connected on their seats; {} (no pack) watches with the message", o.pack.id(), n, gs[n - 1].nick);

        // --- 3. a guest comes back after the change: it finds the current fight, not the one of the creation
        let who = 0;
        gs[who].client = None;
        frames!(120);
        let packs = versions.clone();
        gs[who].connect(&a.server, &code, &packs, interp).map_err(|e| format!("reconnect refused: {e}"))?;
        frames!(180);
        for g in gs.iter().skip(1) {
            if !g.welcomed() {
                problems.push(format!("{} lost its link while {} came back: {:?}", g.nick, gs[who].nick, g.status()));
            }
        }
        let c = gs[who].client.as_ref().unwrap();
        println!("[SIM] after reconnect: status={:?} seat={:?} fight pack={:?} mode={:?}", c.status(), c.seat(), c.run_pack().map(|p| p.id.clone()), c.run_config().map(|r| r.mode.clone()));
        if c.status() != &ClientStatus::Welcomed || c.seat() != Some(seats[who]) {
            problems.push(format!("reconnect: {:?} seat {:?}", c.status(), c.seat()));
        }
        if c.run_pack().map(|p| p.id.as_str()) != Some(o.pack.id()) || c.run_config().map(|r| &r.mode) != Some(&cfg3.mode) {
            problems.push("reconnect: the guest did not get the current fight".into());
        }
        if host.sim().map(|x| x.world.player(seats[who]).pilot) != Some(xivsim_sim_core::Pilot::Human) {
            problems.push("reconnect: the seat is not piloted by its person again".into());
        }
    }
    finish(a, problems, &gs, now, Some(same))
}
