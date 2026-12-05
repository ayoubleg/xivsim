//! `host` (05 §2.7): a host and `n` simulated clients on an in-memory hub, one mechanic played to the end.

use std::sync::Arc;

use xivsim_session::{
    Client, ClientConfig, ClientHello, ClientStatus, Host, HostConfig, HostCtl, JournalSpec, MemoryTransport, RunRequest,
    TransportRole,
};
use xivsim_sim_core::journal::TextRenderer;
use xivsim_sim_core::RunState;

use crate::run::{build_config, session_setup, PackLoc, RunSpec};

#[derive(Debug)]
pub struct ClientStat {
    pub nickname: String,
    pub welcomed: bool,
    pub run_id: Option<u32>,
    pub events: usize,
    pub latest_tick: u64,
}

#[derive(Debug)]
pub struct HostReport {
    pub ended: bool,
    pub clean: bool,
    pub fail_count: u32,
    pub ticks: u64,
    pub clients: Vec<ClientStat>,
    pub journal: String,
}

/// Plays `spec` on a host with `n` clients (all seats on bots, the clients watch). Every client must be welcomed,
/// receive the run and see the same events as the host's journal carries.
pub fn run_host(loc: &PackLoc, spec: &RunSpec, nickname: &str, n: usize) -> Result<HostReport, String> {
    let s = session_setup(loc)?;
    let cfg = build_config(&s.pack, spec)?;
    let packs = s.library.packs.clone();
    let mut host = Host::new(
        HostConfig { app_version: "xivsim-cli".into(), nickname: Some(nickname.to_string()), ..HostConfig::default() },
        s.library,
    );
    host.set_journal(Some(JournalSpec { text: s.text.clone() as Arc<dyn TextRenderer>, include_extensions: true }));
    let (ht, cts) = MemoryTransport::hub(n);
    host.add_transport(Box::new(ht), TransportRole::Remote).map_err(|e| format!("{e:?}"))?;
    let mut clients: Vec<Client> = cts
        .into_iter()
        .enumerate()
        .map(|(i, t)| {
            Client::new(
                Box::new(t),
                ClientHello { app_version: "xivsim-cli".into(), nickname: format!("sim{}", i + 1), packs: packs.clone(), rejoin_token: None, admin_token: None },
                ClientConfig { interp_delay_s: Some(0.0) },
            )
        })
        .collect();
    let dt = 1.0 / 60.0;
    let mut now = 0.0;
    let step = |host: &mut Host, clients: &mut Vec<Client>, now: &mut f64| {
        *now += dt;
        host.poll(*now);
        for c in clients.iter_mut() {
            c.poll(*now);
        }
    };
    for _ in 0..10 {
        step(&mut host, &mut clients, &mut now);
    }
    if let Some(c) = clients.iter().find(|c| !matches!(c.status(), ClientStatus::Welcomed)) {
        return Err(format!("client {} was not welcomed: {:?}", c.nickname(), c.status()));
    }
    let mut req = RunRequest::new(s.pack.id(), cfg.mode.clone(), &spec.strat);
    req.choices = cfg.choices.clone();
    req.seed = Some(spec.seed);
    host.control(HostCtl::StartRun(req)).map_err(|e| format!("{e:?}"))?;
    let max_ticks = (spec.max_s * 60.0) as u64;
    let mut ticks = 0u64;
    let mut counts = vec![0usize; clients.len()];
    while !host.run_ended() && ticks < max_ticks + 10_000 {
        step(&mut host, &mut clients, &mut now);
        for (i, c) in clients.iter_mut().enumerate() {
            counts[i] += c.drain_events().len();
        }
        ticks += 1;
    }
    // a few more polls so the last frames reach the clients
    for _ in 0..30 {
        step(&mut host, &mut clients, &mut now);
        for (i, c) in clients.iter_mut().enumerate() {
            counts[i] += c.drain_events().len();
        }
    }
    let w = host.sim().map(|s| s.world.clone()).ok_or("no run")?;
    let journal = host.take_journal().unwrap_or_default();
    let stats = clients
        .iter()
        .enumerate()
        .map(|(i, c)| ClientStat {
            nickname: c.nickname().to_string(),
            welcomed: matches!(c.status(), ClientStatus::Welcomed),
            run_id: c.run_id(),
            events: counts[i],
            latest_tick: c.latest_tick(),
        })
        .collect();
    Ok(HostReport {
        ended: matches!(w.run_state, RunState::Ended { .. }),
        clean: matches!(w.run_state, RunState::Ended { clean: true }),
        fail_count: w.fail_count,
        ticks,
        clients: stats,
        journal,
    })
}
