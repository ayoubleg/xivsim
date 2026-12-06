//! End to end through a real relay on 127.0.0.1: a host and guests over WebSocket (docs/tech/multiplayer.md).
//! The host plays the Protean 1 fixture of the cli tests with bots; guests are plain `Client`s.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::time::Duration;

use xivsim_cli::netcmd::{NetGuest, NetHost};
use xivsim_cli::run::{PackLoc, RunSpec, Select};
use xivsim_session::ws::{create_session, WsError, WsTransport};
use xivsim_session::{ClientStatus, PackVersion};
use xivsim_sim_core::{CommandKind, Slot, Vec2};

/// Starts the relay on a free port in its own thread; returns `127.0.0.1:port`.
/// `XIVSIM_RELAY=host:port` points the tests at another relay (the Cloudflare one under `wrangler dev`).
fn start_server() -> String {
    if let Ok(a) = std::env::var("XIVSIM_RELAY") {
        return a;
    }
    start_server_with(xivsim_server::Limits::default())
}

/// Same with other limits (the tests of the hardening).
fn start_server_with(limits: xivsim_server::Limits) -> String {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            tx.send(l.local_addr().unwrap().to_string()).unwrap();
            axum::serve(l, xivsim_server::app_with(limits).into_make_service_with_connect_info::<std::net::SocketAddr>()).await.unwrap();
        });
    });
    rx.recv().unwrap()
}

fn loc() -> PackLoc {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../crates/cli");
    PackLoc::new(root.join("tests/fixtures/tea"), Some(root.join("../../packs/common")))
}

fn spec() -> RunSpec {
    RunSpec::new("p1", Select::Mech("protean_1".into()), "lpdu")
}

fn packs() -> Vec<PackVersion> {
    xivsim_cli::run::session_setup(&loc()).unwrap().library.packs.clone()
}

fn pump(host: &mut NetHost, guests: &mut [&mut NetGuest], iters: usize) {
    for _ in 0..iters {
        host.step();
        for g in guests.iter_mut() {
            g.step();
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn pos_of(g: &NetGuest, s: Slot) -> Option<Vec2> {
    g.client.latest_view().map(|v| v.players[s.index()].pos)
}

#[test]
fn host_and_guest_play_through_the_relay() {
    let addr = start_server();
    let mut host = NetHost::open(&addr, &loc(), &spec(), "Hoster").unwrap();
    assert_eq!(host.code.len(), 8);
    let mut a = NetGuest::join(&addr, &host.code, "Waju", packs()).unwrap();
    let mut b = NetGuest::join(&addr, &host.code, "Waju", packs()).unwrap();
    for _ in 0..400 {
        pump(&mut host, &mut [&mut a, &mut b], 1);
        if host.welcomed_clients() == 2 {
            break;
        }
    }
    assert_eq!(host.welcomed_clients(), 2);
    pump(&mut host, &mut [&mut a, &mut b], 30);
    assert_eq!(a.client.status(), &ClientStatus::Welcomed);
    assert_eq!(b.client.status(), &ClientStatus::Welcomed);
    // two identical nicknames are told apart
    assert_ne!(a.client.nickname(), b.client.nickname());
    assert!(a.client.nickname().starts_with("Waju") && b.client.nickname().starts_with("Waju"));

    host.start_run().unwrap();
    a.client.take_seat(Some(Slot::T1));
    pump(&mut host, &mut [&mut a, &mut b], 120);
    let t1 = a.client.latest_tick();
    assert!(t1 > 0, "no state received");
    assert_eq!(a.client.seat(), Some(Slot::T1));
    let before = pos_of(&a, Slot::T1).expect("state with the seat");
    pump(&mut host, &mut [&mut a, &mut b], 60);
    assert!(a.client.latest_tick() > t1, "states do not advance");
    assert_eq!(pos_of(&a, Slot::T1), Some(before), "a seat nobody moves stays put");

    // the guest moves its seat: the host applies it and the next states carry the new position
    a.client.send_input(vec![CommandKind::Move { dir: Vec2::new(1.0, 0.0) }]);
    pump(&mut host, &mut [&mut a, &mut b], 120);
    let after = pos_of(&a, Slot::T1).unwrap();
    assert_ne!(after, before, "the move was not applied");
    // the other guest sees the same seat moved
    assert_ne!(pos_of(&b, Slot::T1).unwrap(), before);

    // the host leaves: the session is closed for everybody and its code is gone
    let code = host.code.clone();
    drop(host);
    for _ in 0..200 {
        a.step();
        b.step();
        std::thread::sleep(Duration::from_millis(2));
        if a.client.status() == &ClientStatus::Disconnected && b.client.status() == &ClientStatus::Disconnected {
            break;
        }
    }
    assert_eq!(a.client.status(), &ClientStatus::Disconnected);
    assert_eq!(b.client.status(), &ClientStatus::Disconnected);
    match WsTransport::connect_guest(&addr, &code, "Late") {
        Err(WsError::Refused { status: 404, .. }) => {}
        other => panic!("{:?}", other.err()),
    }
}

#[test]
fn nickname_and_version_are_checked_at_the_door() {
    let addr = start_server();
    let code = create_session(&addr).unwrap();
    assert!(code.chars().all(|c| "ABCDEFGHJKMNPQRSTUVWXYZ23456789".contains(c)));
    let _host = WsTransport::connect_host(&addr, &code, "Hoster").unwrap();
    for bad in ["", "   ", "a", "bad<nick>", "xxxxxxxxxxxxxxxxxxxxx"] {
        match WsTransport::connect_guest(&addr, &code, bad) {
            Err(WsError::Refused { status: 400, reason }) => assert!(reason.starts_with("nickname_"), "{reason}"),
            other => panic!("nick {bad:?}: {:?}", other.err()),
        }
    }
    // a second host is refused
    assert!(matches!(WsTransport::connect_host(&addr, &code, "Other"), Err(WsError::Refused { status: 409, .. })));
    // wrong relay protocol version: refused before the upgrade (raw request)
    let mut s = TcpStream::connect(&addr).unwrap();
    write!(
        s,
        "GET /sessions/{code}/ws?role=guest&nick=Abc&v=99 HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
    )
    .unwrap();
    let mut buf = [0u8; 64];
    let n = s.read(&mut buf).unwrap();
    assert!(String::from_utf8_lossy(&buf[..n]).starts_with("HTTP/1.1 426"), "{}", String::from_utf8_lossy(&buf[..n]));
}

/// Raw HTTP exchange: status line + headers (lower-cased) + body.
fn http(addr: &str, req: &str) -> (String, String) {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(s, "{req}\r\nHost: x\r\nConnection: close\r\n\r\n").unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    (out.lines().next().unwrap_or("").to_string(), out.to_ascii_lowercase())
}

/// What the browser client relies on: CORS headers, and a plain GET (no upgrade) that names the refusal without
/// registering anybody.
#[test]
fn browser_helpers_cors_and_plain_check() {
    let addr = start_server();
    let (status, full) = http(&addr, "POST /sessions HTTP/1.1\r\nOrigin: http://example.test\r\nContent-Length: 0");
    assert!(status.contains("200"), "{status}");
    assert!(full.contains("access-control-allow-origin: *"), "{full}");
    let (status, full) = http(&addr, "OPTIONS /sessions HTTP/1.1\r\nOrigin: http://example.test\r\nAccess-Control-Request-Method: POST");
    assert!(status.contains("204"), "{status}");
    assert!(full.contains("access-control-allow-methods"), "{full}");
    let (st, body) = http(&addr, "GET /sessions/ZZZZZZ/ws?role=guest&nick=Abc&v=1 HTTP/1.1");
    assert!(st.contains("404") && body.ends_with("session_not_found"), "{st} {body}");
    let code = create_session(&addr).unwrap();
    // nobody hosts yet: a guest is told so, the check did not take the host seat
    let (st, body) = http(&addr, &format!("GET /sessions/{code}/ws?role=guest&nick=Abc&v=1 HTTP/1.1"));
    assert!(st.contains("409") && body.ends_with("host_absent"), "{st} {body}");
    let (st, _) = http(&addr, &format!("GET /sessions/{code}/ws?role=host&nick=Abc&v=1 HTTP/1.1"));
    assert!(st.contains("200"), "{st}");
    let _host = WsTransport::connect_host(&addr, &code, "Hoster").unwrap();
    let (st, body) = http(&addr, &format!("GET /sessions/{code}/ws?role=host&nick=Abc&v=1 HTTP/1.1"));
    assert!(st.contains("409") && body.ends_with("host_taken"), "{st} {body}");
    let (st, body) = http(&addr, &format!("GET /sessions/{code}/ws?role=guest&nick=a&v=1 HTTP/1.1"));
    assert!(st.contains("400") && body.ends_with("nickname_invalid"), "{st} {body}");
}

// ---------------------------------------------------------------------------------------------------------------------
// Hardening: limits of the relay
// ---------------------------------------------------------------------------------------------------------------------

use std::time::Instant;
use xivsim_session::{Channel, Transport, TransportEvent};

fn polled(t: &mut WsTransport, secs: f64, mut stop: impl FnMut(&TransportEvent) -> bool) -> Vec<TransportEvent> {
    let end = Instant::now() + Duration::from_secs_f64(secs);
    let mut all = Vec::new();
    while Instant::now() < end {
        let mut evs = Vec::new();
        t.poll(&mut evs);
        let done = evs.iter().any(&mut stop);
        all.extend(evs);
        if done {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    all
}

fn host_and_guest(addr: &str) -> (WsTransport, WsTransport, String) {
    let code = create_session(addr).unwrap();
    let mut host = WsTransport::connect_host(addr, &code, "Hoster").unwrap();
    let mut guest = WsTransport::connect_guest(addr, &code, "Guest").unwrap();
    polled(&mut host, 2.0, |e| matches!(e, TransportEvent::Connected(_)));
    polled(&mut guest, 0.2, |_| false);
    (host, guest, code)
}

#[test]
fn session_and_peer_counts_are_capped() {
    let addr = start_server_with(xivsim_server::Limits { max_sessions: 2, max_peers: 2, ..Default::default() });
    let c1 = create_session(&addr).unwrap();
    let _c2 = create_session(&addr).unwrap();
    assert!(matches!(create_session(&addr), Err(WsError::Refused { status: 503, .. })), "third session");
    let _h = WsTransport::connect_host(&addr, &c1, "Hoster").unwrap();
    let _g = WsTransport::connect_guest(&addr, &c1, "Guest").unwrap();
    match WsTransport::connect_guest(&addr, &c1, "Third") {
        Err(WsError::Refused { status: 409, reason }) => assert_eq!(reason, "session_full"),
        other => panic!("{:?}", other.err()),
    }
}

#[test]
fn creation_and_failed_joins_are_rate_limited_per_address() {
    let addr = start_server_with(xivsim_server::Limits { create_per_min: 3, join_fail_per_min: 4, ..Default::default() });
    for _ in 0..3 {
        create_session(&addr).unwrap();
    }
    assert!(matches!(create_session(&addr), Err(WsError::Refused { status: 429, .. })));
    // guessing codes: the first misses are 404, then the address is cut off
    let mut last = 0;
    for _ in 0..8 {
        if let Err(WsError::Refused { status, .. }) = WsTransport::connect_guest(&addr, "AAAAAAAA", "Guesser") {
            last = status;
        }
    }
    assert_eq!(last, 429);
}

#[test]
fn oversized_frames_cut_the_sender() {
    let addr = start_server_with(xivsim_server::Limits { guest_frame: 4096, ..Default::default() });
    let (mut host, mut guest, _) = host_and_guest(&addr);
    guest.send(0, Channel::Reliable, vec![7u8; 100]).unwrap();
    let evs = polled(&mut host, 1.0, |e| matches!(e, TransportEvent::Message { .. }));
    assert!(evs.iter().any(|e| matches!(e, TransportEvent::Message { bytes, .. } if bytes.len() == 100)));
    guest.send(0, Channel::Reliable, vec![7u8; 10_000]).unwrap();
    let g = polled(&mut guest, 2.0, |e| matches!(e, TransportEvent::Disconnected(_)));
    assert!(g.iter().any(|e| matches!(e, TransportEvent::Disconnected(_))), "guest not cut");
    let h = polled(&mut host, 2.0, |e| matches!(e, TransportEvent::Disconnected(_)));
    assert!(h.iter().any(|e| matches!(e, TransportEvent::Disconnected(_))), "host not told");
}

#[test]
fn a_flooding_guest_is_cut_but_the_host_stays() {
    let rate = xivsim_server::Rate { msgs: 50.0, bytes: 1e9 };
    let addr = start_server_with(xivsim_server::Limits { guest_rate: rate, ..Default::default() });
    let (mut host, mut guest, _) = host_and_guest(&addr);
    for _ in 0..400 {
        let _ = guest.send(0, Channel::Reliable, vec![1u8; 8]);
        let mut e = Vec::new();
        guest.poll(&mut e);
    }
    let h = polled(&mut host, 2.0, |e| matches!(e, TransportEvent::Disconnected(_)));
    assert!(h.iter().any(|e| matches!(e, TransportEvent::Disconnected(_))), "flood not cut");
    // the host's own link still works: a new guest can come in
    let _g2 = WsTransport::connect_guest(&addr, &host_code(&host), "Again").unwrap();
}

fn host_code(h: &WsTransport) -> String {
    h.info().code.clone()
}

#[test]
fn a_silent_connection_is_dropped_after_the_idle_delay() {
    let addr = start_server_with(xivsim_server::Limits {
        idle: Duration::from_millis(400),
        ping_every: Duration::from_millis(100),
        ..Default::default()
    });
    let (mut host, _guest_never_polled, _) = host_and_guest(&addr);
    // the guest neither reads (no pong) nor writes; the host keeps polling (answers pings)
    let h = polled(&mut host, 4.0, |e| matches!(e, TransportEvent::Disconnected(_)));
    assert!(h.iter().any(|e| matches!(e, TransportEvent::Disconnected(_))), "idle guest kept");
}

#[test]
fn a_banned_address_cannot_come_back() {
    let addr = start_server();
    let (mut host, _guest, code) = host_and_guest(&addr);
    host.ban(1);
    std::thread::sleep(Duration::from_millis(200));
    match WsTransport::connect_guest(&addr, &code, "Again") {
        Err(WsError::Refused { status: 403, reason }) => assert_eq!(reason, "banned"),
        other => panic!("{:?}", other.err()),
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Session info: "what is this session?" with the code alone
// ---------------------------------------------------------------------------------------------------------------------

fn body_of(full: &str) -> &str {
    full.split_once("\r\n\r\n").map(|x| x.1).unwrap_or("")
}

/// The raw (not lowercased) answer of a GET.
fn get_raw(addr: &str, path: &str) -> (String, String) {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    (out.lines().next().unwrap_or("").to_string(), body_of(&out).trim().to_string())
}

/// Sends a raw text frame as the host (what `WsTransport::publish_info` does).
fn publish(host: &mut WsTransport, json: &str) {
    Transport::publish_info(host, json);
    polled(host, 0.3, |_| false);
}

#[test]
fn the_code_alone_tells_what_the_session_is() {
    let addr = start_server();
    let (st, body) = get_raw(&addr, "/sessions/ZZZZZZZZ");
    assert!(st.contains("404") && body == "session_not_found", "{st} {body}");
    let code = create_session(&addr).unwrap();
    // created, nobody hosts: the visitor is told the host is absent
    let (st, body) = get_raw(&addr, &format!("/sessions/{code}"));
    assert!(st.contains("409") && body == "host_absent", "{st} {body}");
    let mut host = WsTransport::connect_host(&addr, &code, "Hoster").unwrap();
    // hosted, nothing published yet: info is null and the peer count is the host
    let a = xivsim_session::ws::fetch_session_info(&addr, &code).unwrap();
    assert_eq!((a.peers, a.info.is_none()), (1, true));
    let info = xivsim_session::SessionInfo {
        schema: xivsim_session::INFO_SCHEMA,
        protocol: xivsim_session::PROTOCOL_VERSION,
        app_version: "t".into(),
        max_clients: 8,
        pack: Some(PackVersion { id: "tea".into(), version: "1".into() }),
        base: None,
        fight: None,
        state: xivsim_session::SessionPhase::Lobby,
        locked: false,
        people: vec![xivsim_session::PersonInfo { nick: "Hoster".into(), role: xivsim_session::PersonRole::Host, seat: Some(Slot::R1) }],
        seats: vec![xivsim_session::SeatKind::Bot; 8],
    };
    publish(&mut host, &info.to_json().unwrap());
    let a = xivsim_session::ws::fetch_session_info(&addr, &code.to_ascii_lowercase()).unwrap();
    assert_eq!(a.peers, 1);
    assert_eq!(a.info, Some(info.clone()));
    // a guest comes in: the count follows, the info stays the host's
    let _g = WsTransport::connect_guest(&addr, &code, "Guest").unwrap();
    assert_eq!(xivsim_session::ws::fetch_session_info(&addr, &code).unwrap().peers, 2);
    // not a JSON object, or over the cap: ignored, the last good one stays
    publish(&mut host, "[1,2]");
    let big = format!("{{\"pad\":\"{}\"}}", "x".repeat(5000));
    Transport::publish_info(&mut host, &big);
    polled(&mut host, 0.3, |_| false);
    assert_eq!(xivsim_session::ws::fetch_session_info(&addr, &code).unwrap().info, Some(info));
    // the host leaves: the session is gone
    drop(host);
    std::thread::sleep(Duration::from_millis(300));
    assert!(matches!(xivsim_session::ws::fetch_session_info(&addr, &code), Err(WsError::Refused { status: 404, .. })));
}

#[test]
fn session_info_reads_are_rate_limited_and_guessing_is_cut_off() {
    let addr = start_server_with(xivsim_server::Limits { info_per_min: 5, join_fail_per_min: 4, ..Default::default() });
    let code = create_session(&addr).unwrap();
    let _host = WsTransport::connect_host(&addr, &code, "Hoster").unwrap();
    let mut last = 0;
    for _ in 0..8 {
        if let Err(WsError::Refused { status, .. }) = xivsim_session::ws::fetch_session_info(&addr, &code) {
            last = status;
        }
    }
    assert_eq!(last, 429, "over the per-minute reads");
    // a second address would be fine; here the same one: guessing codes is cut off by the failed-join limit too
    let addr2 = start_server_with(xivsim_server::Limits { info_per_min: 100, join_fail_per_min: 4, ..Default::default() });
    let mut last = 0;
    for _ in 0..8 {
        if let Err(WsError::Refused { status, .. }) = xivsim_session::ws::fetch_session_info(&addr2, "AAAAAAAA") {
            last = status;
        }
    }
    assert_eq!(last, 429);
}
