//! `xivsim-server`: the session relay (docs/tech/multiplayer.md).
//!
//! It knows only "session -> one host + guests". It creates sessions (short code), lets peers in over WebSocket and
//! relays binary frames host <-> guests without reading them. No secret, nothing persisted, nothing logged.
//! The Cloudflare Worker of `cloudflare/` speaks exactly the same protocol (docs/tech/cloudflare.md).
//!
//! Wire format (protocol version [`RELAY_PROTOCOL`]):
//! - `POST /sessions` -> `{"code":"K7M2QXPA"}`
//! - `GET /sessions/{code}/ws?role=host|guest&nick=NAME&v=1` upgrades to WebSocket (refused with an HTTP status
//!   before the upgrade when the version, role, nickname, session or host state is wrong).
//! - `GET /sessions/{code}` -> `{"code","v","peers","info"}`: what the session is (the host pushes `{"t":"info","info":{..}}`).
//! - text frames, server -> peer (JSON): `welcome`, `joined` / `left` (to the host), `closed` (to guests).
//! - binary frames: guest -> server = payload, delivered to the host as `[peer u32 LE][payload]`;
//!   host -> server = `[target u32 LE][payload]` (target [`BROADCAST`] = every guest), delivered raw to the guest(s).
//! - text frame from the host `{"t":"kick","peer":N}` drops a guest; with `"ban":true` the guest's address may not
//!   come back to this session.
//!
//! Limits ([`Limits`]): sessions and peers per session, frame size, idle time, per-connection rate, per-address
//! rate of session creation and of failed joins.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use rand::Rng;
use serde::Deserialize;
use tokio::sync::mpsc;

pub const RELAY_PROTOCOL: u32 = 1;
/// Target of a host frame meaning "every guest".
pub const BROADCAST: u32 = u32::MAX;
pub const DEFAULT_ADDR: &str = "127.0.0.1:8787";
pub const NICK_MIN: usize = 2;
pub const NICK_MAX: usize = 20;
/// Unambiguous alphabet: no 0/O, 1/I/L (31 symbols).
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
/// 31^8 = 8.5e11 codes, drawn from the OS-seeded CSPRNG; failed joins are rate-limited per address.
pub const CODE_LEN: usize = 8;

/// Messages per second and bytes per second a connection may send, with a burst of one second.
#[derive(Clone, Copy, Debug)]
pub struct Rate {
    pub msgs: f64,
    pub bytes: f64,
}

#[derive(Clone, Debug)]
pub struct Limits {
    /// sessions alive at once
    pub max_sessions: usize,
    /// the host plus its guests
    pub max_peers: usize,
    /// largest frame a host may send / a guest may send (bytes)
    pub host_frame: usize,
    pub guest_frame: usize,
    /// a connection that sent nothing (not even a pong) for this long is dropped
    pub idle: Duration,
    pub ping_every: Duration,
    pub host_rate: Rate,
    pub guest_rate: Rate,
    /// `POST /sessions` per address per minute
    pub create_per_min: u32,
    /// refused joins (unknown code, host absent) per address per minute
    pub join_fail_per_min: u32,
    /// `GET /sessions/{code}` (what is this session?) per address per minute; unknown codes also count as failed joins
    pub info_per_min: u32,
    /// largest session info (serialised JSON object) a host may publish, bytes
    pub info_max: usize,
    /// a session nobody hosted within this delay is dropped
    pub unclaimed_ttl: Duration,
    /// take the client address from `X-Forwarded-For` / `CF-Connecting-IP` (relay behind a proxy)
    pub trust_proxy: bool,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            max_sessions: 500,
            max_peers: 16,
            host_frame: 8 << 20,
            guest_frame: 256 << 10,
            idle: Duration::from_secs(90),
            ping_every: Duration::from_secs(30),
            host_rate: Rate { msgs: 4000.0, bytes: 24.0 * 1024.0 * 1024.0 },
            guest_rate: Rate { msgs: 400.0, bytes: 512.0 * 1024.0 },
            create_per_min: 20,
            join_fail_per_min: 30,
            info_per_min: 60,
            info_max: 4096,
            unclaimed_ttl: Duration::from_secs(120),
            trust_proxy: false,
        }
    }
}

enum Out {
    Text(String),
    Binary(Vec<u8>),
    Ping,
    Close,
    CloseWith(u16, &'static str),
}
type Tx = mpsc::UnboundedSender<Out>;

struct Peer {
    nick: String,
    tx: Tx,
    ip: IpAddr,
}

#[derive(Default)]
struct Session {
    host: Option<Tx>,
    guests: BTreeMap<u32, Peer>,
    host_nick: String,
    next_peer: u32,
    banned: HashSet<IpAddr>,
    /// the last session info the host published (a JSON object, at most `Limits::info_max` bytes), served as is
    info: Option<String>,
}

/// Counts events per key in a sliding one-minute window (coarse: reset when the window is over).
#[derive(Default)]
struct Window {
    map: HashMap<IpAddr, (Instant, u32)>,
}

impl Window {
    /// Registers one event; false when the address is over `max` in the current minute.
    fn hit(&mut self, ip: IpAddr, max: u32) -> bool {
        let now = Instant::now();
        let e = self.map.entry(ip).or_insert((now, 0));
        if now.duration_since(e.0) >= Duration::from_secs(60) {
            *e = (now, 0);
        }
        e.1 += 1;
        e.1 <= max
    }
    fn over(&self, ip: IpAddr, max: u32) -> bool {
        self.map.get(&ip).is_some_and(|(t, n)| t.elapsed() < Duration::from_secs(60) && *n >= max)
    }
    fn sweep(&mut self) {
        self.map.retain(|_, (t, _)| t.elapsed() < Duration::from_secs(60));
    }
}

#[derive(Clone)]
pub struct AppState {
    sessions: Arc<Mutex<HashMap<String, Session>>>,
    creates: Arc<Mutex<Window>>,
    fails: Arc<Mutex<Window>>,
    infos: Arc<Mutex<Window>>,
    limits: Arc<Limits>,
}

pub fn app() -> Router {
    app_with(Limits::default())
}

pub fn app_with(limits: Limits) -> Router {
    let st = AppState {
        sessions: Default::default(),
        creates: Default::default(),
        fails: Default::default(),
        infos: Default::default(),
        limits: Arc::new(limits),
    };
    let sweeper = st.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            sweeper.creates.lock().unwrap().sweep();
            sweeper.fails.lock().unwrap().sweep();
            sweeper.infos.lock().unwrap().sweep();
        }
    });
    Router::new()
        .route("/sessions", post(create_session))
        .route("/sessions/{code}", get(session_info))
        .route("/sessions/{code}/ws", get(ws_route))
        .route("/health", get(|| async { "ok" }))
        .layer(axum::middleware::from_fn(cors))
        .with_state(st)
}

/// The relay holds nothing private, so any page may call it: the browser client (`POST /sessions`, and the plain
/// `GET .../ws` it makes to learn why a WebSocket was refused) needs these headers from another origin.
async fn cors(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let preflight = req.method() == axum::http::Method::OPTIONS;
    let mut resp = if preflight { StatusCode::NO_CONTENT.into_response() } else { next.run(req).await };
    let h = resp.headers_mut();
    h.insert("access-control-allow-origin", axum::http::HeaderValue::from_static("*"));
    if preflight {
        h.insert("access-control-allow-methods", axum::http::HeaderValue::from_static("GET, POST, OPTIONS"));
        h.insert("access-control-allow-headers", axum::http::HeaderValue::from_static("*"));
    }
    resp
}

/// Validates and trims a nickname (same rules as the session crate, 04 §3.1).
pub fn validate_nick(raw: &str) -> Result<String, &'static str> {
    let n = raw.trim();
    if n.is_empty() {
        return Err("nickname_missing");
    }
    let len = n.chars().count();
    if !(NICK_MIN..=NICK_MAX).contains(&len) || !n.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.')) {
        return Err("nickname_invalid");
    }
    Ok(n.to_string())
}

fn new_code(taken: &HashMap<String, Session>) -> String {
    let mut rng = rand::thread_rng(); // ChaCha, seeded by the OS
    loop {
        let c: String = (0..CODE_LEN).map(|_| CODE_ALPHABET[rng.gen_range(0..CODE_ALPHABET.len())] as char).collect();
        if !taken.contains_key(&c) {
            return c;
        }
    }
}

fn client_ip(st: &AppState, headers: &HeaderMap, ext: &axum::http::Extensions) -> IpAddr {
    if st.limits.trust_proxy {
        let h = headers
            .get("cf-connecting-ip")
            .or_else(|| headers.get("x-forwarded-for"))
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(',').next())
            .and_then(|s| s.trim().parse::<IpAddr>().ok());
        if let Some(ip) = h {
            return ip;
        }
    }
    ext.get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip()).unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST))
}

async fn create_session(State(st): State<AppState>, headers: HeaderMap, req: axum::extract::Request) -> Response {
    let ip = client_ip(&st, &headers, req.extensions());
    if !st.creates.lock().unwrap().hit(ip, st.limits.create_per_min) {
        return refuse(StatusCode::TOO_MANY_REQUESTS, "rate_limited");
    }
    let code = {
        let mut s = st.sessions.lock().unwrap();
        if s.len() >= st.limits.max_sessions {
            return refuse(StatusCode::SERVICE_UNAVAILABLE, "server_full");
        }
        let code = new_code(&s);
        s.insert(code.clone(), Session::default());
        code
    };
    let (st2, code2) = (st.clone(), code.clone());
    tokio::spawn(async move {
        tokio::time::sleep(st2.limits.unclaimed_ttl).await;
        let mut s = st2.sessions.lock().unwrap();
        if s.get(&code2).is_some_and(|x| x.host.is_none()) {
            s.remove(&code2);
        }
    });
    Json(serde_json::json!({ "code": code })).into_response()
}

/// `GET /sessions/{code}`: what the session is, for somebody who only has its code. `{"code","v","peers","info"}` where
/// `info` is the last JSON object the host published (null until it did). Same refusals as a join (`session_not_found`
/// and `host_absent` count as failed joins of the address, over the limit: `429 rate_limited`), plus its own rate.
async fn session_info(State(st): State<AppState>, Path(code): Path<String>, headers: HeaderMap, req: axum::extract::Request) -> Response {
    let ip = client_ip(&st, &headers, req.extensions());
    if st.fails.lock().unwrap().over(ip, st.limits.join_fail_per_min) || !st.infos.lock().unwrap().hit(ip, st.limits.info_per_min) {
        return refuse(StatusCode::TOO_MANY_REQUESTS, "rate_limited");
    }
    let code = code.to_ascii_uppercase();
    let map = st.sessions.lock().unwrap();
    let missed = |reason: &'static str, status: StatusCode| {
        st.fails.lock().unwrap().hit(ip, st.limits.join_fail_per_min);
        refuse(status, reason)
    };
    match map.get(&code) {
        None => missed("session_not_found", StatusCode::NOT_FOUND),
        Some(s) if s.host.is_none() => missed("host_absent", StatusCode::CONFLICT),
        Some(s) => {
            let info = s.info.as_deref().unwrap_or("null");
            let body = format!("{{\"code\":\"{code}\",\"v\":{RELAY_PROTOCOL},\"peers\":{},\"info\":{info}}}", 1 + s.guests.len());
            ([("content-type", "application/json"), ("cache-control", "no-store")], body).into_response()
        }
    }
}

#[derive(Deserialize)]
struct WsQuery {
    role: Option<String>,
    nick: Option<String>,
    v: Option<u32>,
}

fn refuse(status: StatusCode, reason: &'static str) -> Response {
    (status, reason).into_response()
}

async fn ws_route(
    State(st): State<AppState>,
    Path(code): Path<String>,
    Query(q): Query<WsQuery>,
    headers: HeaderMap,
    ws: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>,
    req_ext: axum::extract::Request,
) -> Response {
    let ip = client_ip(&st, &headers, req_ext.extensions());
    if q.v != Some(RELAY_PROTOCOL) {
        return refuse(StatusCode::UPGRADE_REQUIRED, "protocol_version");
    }
    let host = match q.role.as_deref() {
        Some("host") => true,
        Some("guest") => false,
        _ => return refuse(StatusCode::BAD_REQUEST, "role_invalid"),
    };
    let nick = match validate_nick(q.nick.as_deref().unwrap_or("")) {
        Ok(n) => n,
        Err(e) => return refuse(StatusCode::BAD_REQUEST, e),
    };
    if st.fails.lock().unwrap().over(ip, st.limits.join_fail_per_min) {
        return refuse(StatusCode::TOO_MANY_REQUESTS, "rate_limited");
    }
    let code = code.to_ascii_uppercase();
    let fail = |status: StatusCode, reason: &'static str| {
        if matches!(reason, "session_not_found" | "host_absent") {
            st.fails.lock().unwrap().hit(ip, st.limits.join_fail_per_min);
        }
        refuse(status, reason)
    };
    // Not an upgrade (a browser asking why its WebSocket was refused): same checks, no registration.
    let Ok(ws) = ws else {
        let map = st.sessions.lock().unwrap();
        return match map.get(&code) {
            None => fail(StatusCode::NOT_FOUND, "session_not_found"),
            Some(s) if host && s.host.is_some() => fail(StatusCode::CONFLICT, "host_taken"),
            Some(s) if !host && s.host.is_none() => fail(StatusCode::CONFLICT, "host_absent"),
            Some(s) if !host && s.banned.contains(&ip) => fail(StatusCode::FORBIDDEN, "banned"),
            Some(s) if !host && 1 + s.guests.len() >= st.limits.max_peers => fail(StatusCode::CONFLICT, "session_full"),
            Some(_) => (StatusCode::OK, "ok").into_response(),
        };
    };
    let (tx, rx) = mpsc::unbounded_channel::<Out>();
    // Register before the upgrade so a refusal is a plain HTTP status and the registration cannot race.
    let (peer, welcome) = {
        let mut map = st.sessions.lock().unwrap();
        let Some(s) = map.get_mut(&code) else { return fail(StatusCode::NOT_FOUND, "session_not_found") };
        if host {
            if s.host.is_some() {
                return fail(StatusCode::CONFLICT, "host_taken");
            }
            s.host = Some(tx.clone());
            s.host_nick = nick.clone();
            (0, welcome_json(&code, "host", 0, &nick))
        } else {
            if s.host.is_none() {
                return fail(StatusCode::CONFLICT, "host_absent");
            }
            if s.banned.contains(&ip) {
                return fail(StatusCode::FORBIDDEN, "banned");
            }
            if 1 + s.guests.len() >= st.limits.max_peers {
                return fail(StatusCode::CONFLICT, "session_full");
            }
            let final_nick = dedupe(&nick, std::iter::once(s.host_nick.as_str()).chain(s.guests.values().map(|g| g.nick.as_str())));
            s.next_peer += 1;
            let peer = s.next_peer;
            s.guests.insert(peer, Peer { nick: final_nick.clone(), tx: tx.clone(), ip });
            if let Some(h) = &s.host {
                let _ = h.send(Out::Text(serde_json::json!({"t":"joined","peer":peer,"nick":final_nick}).to_string()));
            }
            (peer, welcome_json(&code, "guest", peer, &final_nick))
        }
    };
    let _ = tx.send(Out::Text(welcome));
    let frame = if peer == 0 { st.limits.host_frame } else { st.limits.guest_frame };
    ws.max_message_size(frame)
        .max_frame_size(frame)
        .on_upgrade(move |sock| run_socket(st, code, peer, sock, tx, rx))
}

fn welcome_json(code: &str, role: &str, peer: u32, nick: &str) -> String {
    serde_json::json!({"t":"welcome","code":code,"role":role,"peer":peer,"nick":nick,"v":RELAY_PROTOCOL}).to_string()
}

fn dedupe<'a>(base: &str, taken: impl Iterator<Item = &'a str> + Clone) -> String {
    let free = |c: &str| !taken.clone().any(|t| t == c);
    if free(base) {
        return base.to_string();
    }
    (2u32..).map(|i| format!("{base} ({i})")).find(|c| free(c)).unwrap()
}

/// Token bucket: `rate` per second, burst of one second.
struct Bucket {
    tokens: f64,
    rate: f64,
    last: Instant,
}

impl Bucket {
    fn new(rate: f64) -> Bucket {
        Bucket { tokens: rate, rate, last: Instant::now() }
    }
    fn take(&mut self, n: f64) -> bool {
        let now = Instant::now();
        self.tokens = (self.tokens + now.duration_since(self.last).as_secs_f64() * self.rate).min(self.rate);
        self.last = now;
        self.tokens -= n;
        self.tokens >= -self.rate // one more second of debt before the cut: a burst is not an attack
    }
}

async fn run_socket(st: AppState, code: String, peer: u32, sock: WebSocket, tx: Tx, mut rx: mpsc::UnboundedReceiver<Out>) {
    let (mut sink, mut stream) = sock.split();
    let writer = tokio::spawn(async move {
        while let Some(o) = rx.recv().await {
            let m = match o {
                Out::Text(t) => Message::Text(t.into()),
                Out::Binary(b) => Message::Binary(b.into()),
                Out::Ping => Message::Ping(Vec::new().into()),
                Out::Close => {
                    let _ = sink.send(Message::Close(Some(CloseFrame { code: 1000, reason: "closed".into() }))).await;
                    break;
                }
                Out::CloseWith(code, reason) => {
                    let _ = sink.send(Message::Close(Some(CloseFrame { code, reason: reason.into() }))).await;
                    break;
                }
            };
            if sink.send(m).await.is_err() {
                break;
            }
        }
    });
    let rate = if peer == 0 { st.limits.host_rate } else { st.limits.guest_rate };
    let (mut msgs, mut bytes) = (Bucket::new(rate.msgs), Bucket::new(rate.bytes));
    let mut tick = tokio::time::interval(st.limits.ping_every);
    let mut last_rx = Instant::now();
    loop {
        tokio::select! {
            m = stream.next() => {
                let Some(Ok(msg)) = m else { break };
                last_rx = Instant::now();
                let len = match &msg {
                    Message::Binary(b) => b.len(),
                    Message::Text(t) => t.len(),
                    _ => 0,
                };
                if !msgs.take(1.0) || !bytes.take(len as f64) {
                    let _ = tx.send(Out::CloseWith(1008, "rate_limited"));
                    break;
                }
                match msg {
                    Message::Binary(b) => relay(&st, &code, peer, &b),
                    Message::Text(t) if peer == 0 => {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&t) {
                            if v["t"] == "kick" {
                                if let Some(p) = v["peer"].as_u64() {
                                    kick(&st, &code, p as u32, v["ban"] == true);
                                }
                            } else if v["t"] == "info" && v["info"].is_object() {
                                // kept as serialised text, served as is; anything bigger than the cap is dropped
                                let text = v["info"].to_string();
                                if text.len() <= st.limits.info_max {
                                    if let Some(s) = st.sessions.lock().unwrap().get_mut(&code) {
                                        s.info = Some(text);
                                    }
                                }
                            }
                        }
                    }
                    Message::Close(_) => break,
                    _ => {}
                }
            }
            _ = tick.tick() => {
                if last_rx.elapsed() > st.limits.idle {
                    let _ = tx.send(Out::CloseWith(1001, "idle"));
                    // let the writer flush the close frame
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    break;
                }
                let _ = tx.send(Out::Ping);
            }
        }
    }
    leave(&st, &code, peer);
    writer.abort();
}

fn relay(st: &AppState, code: &str, from: u32, b: &[u8]) {
    let map = st.sessions.lock().unwrap();
    let Some(s) = map.get(code) else { return };
    if from == 0 {
        if b.len() < 4 {
            return;
        }
        let target = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let payload = &b[4..];
        if target == BROADCAST {
            for g in s.guests.values() {
                let _ = g.tx.send(Out::Binary(payload.to_vec()));
            }
        } else if let Some(g) = s.guests.get(&target) {
            let _ = g.tx.send(Out::Binary(payload.to_vec()));
        }
    } else if let Some(h) = &s.host {
        let mut f = Vec::with_capacity(4 + b.len());
        f.extend_from_slice(&from.to_le_bytes());
        f.extend_from_slice(b);
        let _ = h.send(Out::Binary(f));
    }
}

fn kick(st: &AppState, code: &str, peer: u32, ban: bool) {
    let mut map = st.sessions.lock().unwrap();
    if let Some(s) = map.get_mut(code) {
        if let Some(g) = s.guests.remove(&peer) {
            if ban {
                s.banned.insert(g.ip);
            }
            let _ = g.tx.send(Out::Close);
        }
    }
}

fn leave(st: &AppState, code: &str, peer: u32) {
    let mut map = st.sessions.lock().unwrap();
    if peer == 0 {
        // The host left: the session ends.
        if let Some(s) = map.remove(code) {
            for g in s.guests.values() {
                let _ = g.tx.send(Out::Text(serde_json::json!({"t":"closed"}).to_string()));
                let _ = g.tx.send(Out::Close);
            }
        }
    } else if let Some(s) = map.get_mut(code) {
        if s.guests.remove(&peer).is_some() {
            if let Some(h) = &s.host {
                let _ = h.send(Out::Text(serde_json::json!({"t":"left","peer":peer}).to_string()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nick_rules() {
        assert_eq!(validate_nick("  Waju "), Ok("Waju".into()));
        assert_eq!(validate_nick(""), Err("nickname_missing"));
        assert_eq!(validate_nick("a"), Err("nickname_invalid"));
        assert_eq!(validate_nick("x<y"), Err("nickname_invalid"));
    }

    #[test]
    fn suffixes_and_codes() {
        assert_eq!(dedupe("Waju", ["Waju", "Waju (2)"].into_iter()), "Waju (3)");
        let c = new_code(&HashMap::new());
        assert_eq!(c.len(), CODE_LEN);
        assert!(c.bytes().all(|b| CODE_ALPHABET.contains(&b)));
    }

    #[test]
    fn windows_and_buckets() {
        let mut w = Window::default();
        let ip: IpAddr = "10.0.0.1".parse().unwrap();
        assert!((0..3).all(|_| w.hit(ip, 3)));
        assert!(!w.hit(ip, 3));
        assert!(w.over(ip, 3));
        let mut b = Bucket::new(10.0);
        assert!((0..20).all(|_| b.take(1.0)), "one second of burst plus one of debt");
        assert!(!b.take(1.0));
    }
}
