//! `net-host` and `net-join`: a session through the relay server (`xivsim-server`, docs/tech/multiplayer.md).
//! No display. The host plays a run with every seat on a bot; the guest is a spectator or sits on a seat and sends a
//! scripted movement. Both are plain `Host` / `Client` over a [`WsTransport`], so the same code runs in-process in tests.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clap::Args;
use xivsim_session::ws::{create_session, WsTransport};
use xivsim_session::{
    Client, ClientConfig, ClientHello, ClientStatus, Host, HostConfig, HostCtl, JournalSpec, PackVersion, RunRequest,
    TransportRole,
};
use xivsim_sim_core::journal::TextRenderer;
use xivsim_sim_core::{CommandKind, Slot, Vec2};

use crate::run::{build_config, session_setup, PackLoc, RunSpec, Select};

pub const DEFAULT_SERVER: &str = "127.0.0.1:8787";

#[derive(Args, Clone)]
pub struct NetHostArgs {
    pub pack: PathBuf,
    #[arg(long)]
    pub base: Option<PathBuf>,
    /// relay address host:port
    #[arg(long, default_value = DEFAULT_SERVER)]
    pub server: String,
    #[arg(long)]
    pub nickname: String,
    #[arg(long)]
    pub phase: String,
    #[arg(long)]
    pub mech: Option<String>,
    #[arg(long)]
    pub strat: Option<String>,
    #[arg(long, default_value_t = 0)]
    pub seed: u64,
    /// wait for this many guests before starting the run
    #[arg(long, default_value_t = 1)]
    pub guests: usize,
    /// seconds to wait for them
    #[arg(long, default_value_t = 60.0)]
    pub wait: f64,
}

#[derive(Args, Clone)]
pub struct NetJoinArgs {
    /// session code printed by `net-host`
    pub code: String,
    #[arg(long)]
    pub nick: String,
    /// the same pack as the host (its versions are checked at the door)
    #[arg(long)]
    pub pack: PathBuf,
    #[arg(long)]
    pub base: Option<PathBuf>,
    #[arg(long, default_value = DEFAULT_SERVER)]
    pub server: String,
    /// sit on this seat (T1 T2 H1 H2 M1 M2 R1 R2); without it the guest only watches
    #[arg(long)]
    pub seat: Option<String>,
    /// scripted movement "x,z" (world space, sent once the first state is in)
    #[arg(long, name = "X,Z")]
    pub r#move: Option<String>,
    /// stay this long (seconds) at most
    #[arg(long, default_value_t = 10.0)]
    pub secs: f64,
}

pub fn parse_slot(s: &str) -> Result<Slot, String> {
    Slot::ALL
        .iter()
        .copied()
        .find(|x| format!("{x:?}").eq_ignore_ascii_case(s))
        .ok_or_else(|| format!("unknown seat {s:?} (T1 T2 H1 H2 M1 M2 R1 R2)"))
}

pub fn parse_move(s: &str) -> Result<Vec2, String> {
    let (a, b) = s.split_once(',').ok_or("--move expects x,z")?;
    let p = |v: &str| v.trim().parse::<f64>().map_err(|e| format!("--move: {e}"));
    Ok(Vec2::new(p(a)?, p(b)?))
}

/// A host on the relay.
pub struct NetHost {
    pub code: String,
    pub host: Host,
    pub request: RunRequest,
    now: f64,
}

impl NetHost {
    /// Creates the session on `server`, connects as host and builds the (not started) run.
    pub fn open(server: &str, loc: &PackLoc, spec: &RunSpec, nickname: &str) -> Result<NetHost, String> {
        let s = session_setup(loc)?;
        let cfg = build_config(&s.pack, spec)?;
        let code = create_session(server).map_err(|e| e.to_string())?;
        let t = WsTransport::connect_host(server, &code, nickname).map_err(|e| e.to_string())?;
        let mut host = Host::new(
            HostConfig { app_version: "xivsim-cli".into(), nickname: Some(nickname.to_string()), ..HostConfig::default() },
            s.library,
        );
        host.set_journal(Some(JournalSpec { text: s.text.clone() as Arc<dyn TextRenderer>, include_extensions: true }));
        host.add_transport(Box::new(t), TransportRole::Remote).map_err(|e| format!("{e:?}"))?;
        let mut request = RunRequest::new(s.pack.id(), cfg.mode.clone(), &spec.strat);
        request.choices = cfg.choices.clone();
        request.seed = Some(spec.seed);
        Ok(NetHost { code, host, request, now: 0.0 })
    }

    /// One 60 Hz step of simulated time (the caller paces it).
    pub fn step(&mut self) {
        self.now += 1.0 / 60.0;
        self.host.poll(self.now);
    }

    pub fn now(&self) -> f64 {
        self.now
    }

    /// Starts the run with every empty seat on a bot.
    pub fn start_run(&mut self) -> Result<(), String> {
        self.host.control(HostCtl::StartRun(self.request.clone())).map_err(|e| format!("{e:?}"))?;
        self.host.control(HostCtl::FillBots).map_err(|e| format!("{e:?}"))
    }

    pub fn welcomed_clients(&self) -> usize {
        self.host.lobby().clients.len()
    }
}

/// A guest on the relay.
pub struct NetGuest {
    pub client: Client,
    now: f64,
}

impl NetGuest {
    pub fn join(server: &str, code: &str, nick: &str, packs: Vec<PackVersion>) -> Result<NetGuest, String> {
        let t = WsTransport::connect_guest(server, code, nick).map_err(|e| e.to_string())?;
        let client = Client::new(
            Box::new(t),
            ClientHello { app_version: "xivsim-cli".into(), nickname: nick.to_string(), packs, rejoin_token: None, admin_token: None },
            ClientConfig { interp_delay_s: Some(0.0) },
        );
        Ok(NetGuest { client, now: 0.0 })
    }

    pub fn step(&mut self) {
        self.now += 1.0 / 60.0;
        self.client.poll(self.now);
    }

    pub fn now(&self) -> f64 {
        self.now
    }
}

fn pack_versions(loc: &PackLoc) -> Result<Vec<PackVersion>, String> {
    Ok(session_setup(loc)?.library.packs.clone())
}

fn run_spec(a: &NetHostArgs) -> RunSpec {
    let select = match &a.mech {
        Some(m) => Select::Mech(m.clone()),
        None => Select::Phase,
    };
    let strat = a.strat.clone().unwrap_or_else(|| "lpdu".to_string());
    let mut s = RunSpec::new(&a.phase, select, &strat);
    s.seed = a.seed;
    s
}

/// `net-host`: prints `SESSION <code>`, waits for the guests, plays the run in real time, returns an exit code.
pub fn net_host(a: NetHostArgs) -> i32 {
    let loc = PackLoc::new(&a.pack, a.base.clone());
    let mut h = match NetHost::open(&a.server, &loc, &run_spec(&a), &a.nickname) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("error: {e}");
            return 2;
        }
    };
    println!("SESSION {}", h.code);
    println!("[NET] host {} waiting for {} guest(s) on {}", a.nickname, a.guests, a.server);
    let t0 = Instant::now();
    let pace = |h: &mut NetHost, t0: Instant| {
        h.step();
        let target = Duration::from_secs_f64(h.now());
        if let Some(d) = target.checked_sub(t0.elapsed()) {
            std::thread::sleep(d);
        }
    };
    while h.welcomed_clients() < a.guests {
        if t0.elapsed().as_secs_f64() > a.wait {
            eprintln!("error: nobody joined within {} s", a.wait);
            return 1;
        }
        pace(&mut h, t0);
    }
    for c in &h.host.lobby().clients {
        println!("[NET] joined: {}", c.nickname);
    }
    if let Err(e) = h.start_run() {
        eprintln!("error: {e}");
        return 1;
    }
    println!("[NET] run started");
    let mut next_report = 5.0;
    while !h.host.run_ended() {
        pace(&mut h, t0);
        if h.now() >= next_report {
            next_report += 5.0;
            println!("[NET] t={:.0}s clients={}", h.now(), h.welcomed_clients());
        }
    }
    for _ in 0..30 {
        pace(&mut h, t0);
    }
    let w = h.host.sim().map(|s| s.world.clone());
    println!("[NET] run ended; fails={}", w.map(|w| w.fail_count).unwrap_or(0));
    0
}

/// `net-join`: joins, reports the states it receives, optionally sits and moves; returns an exit code.
pub fn net_join(a: NetJoinArgs) -> i32 {
    let loc = PackLoc::new(&a.pack, a.base.clone());
    let seat = match a.seat.as_deref().map(parse_slot).transpose() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e}");
            return 2;
        }
    };
    let mv = match a.r#move.as_deref().map(parse_move).transpose() {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error: {e}");
            return 2;
        }
    };
    let packs = match pack_versions(&loc) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: {e}");
            return 2;
        }
    };
    let mut g = match NetGuest::join(&a.server, &a.code, &a.nick, packs) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("error: {e}");
            return 1;
        }
    };
    let t0 = Instant::now();
    let (mut sat, mut moved) = (false, false);
    let mut states = 0u64;
    let mut first_pos: Option<Vec2> = None;
    let mut last_pos: Option<Vec2> = None;
    let mut next_report = 1.0;
    while t0.elapsed().as_secs_f64() < a.secs {
        g.step();
        std::thread::sleep(Duration::from_millis(16));
        match g.client.status() {
            ClientStatus::Disconnected | ClientStatus::Rejected(_) => {
                println!("[NET] session closed ({:?})", g.client.status());
                break;
            }
            _ => {}
        }
        if g.client.status() != &ClientStatus::Welcomed {
            continue;
        }
        if !sat {
            sat = true;
            if let Some(s) = seat {
                g.client.take_seat(Some(s));
            }
        }
        if let Some(v) = g.client.latest_view() {
            states += 1;
            let slot = g.client.seat();
            if let Some(p) = slot.and_then(|s| v.players.get(s.index())).map(|p| p.pos) {
                first_pos.get_or_insert(p);
                last_pos = Some(p);
                if !moved {
                    if let Some(d) = mv {
                        moved = true;
                        g.client.send_input(vec![CommandKind::Move { dir: d }]);
                    }
                }
            }
        }
        if t0.elapsed().as_secs_f64() >= next_report {
            next_report += 1.0;
            println!("[NET] tick={} seat={:?} pos={:?}", g.client.latest_tick(), g.client.seat(), last_pos);
        }
    }
    println!(
        "[NET] guest {}: welcomed={} states={} tick={} first={:?} last={:?}",
        g.client.nickname(),
        matches!(g.client.status(), ClientStatus::Welcomed),
        states,
        g.client.latest_tick(),
        first_pos,
        last_pos
    );
    if states > 0 {
        0
    } else {
        1
    }
}
