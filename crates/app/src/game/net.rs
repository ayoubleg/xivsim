//! Multiplayer through the session relay (`xivsim-server`, docs/tech/multiplayer.md): the options of `--host` /
//! `--join`, the connection (made on a thread so the window never freezes on an unreachable server) and the error
//! tokens the home board turns into plain sentences. Natively the connection runs on a thread; in the browser it is
//! an `async` task (the page's WebSocket, `xivsim_session::ws`), picked up by `take_web` each frame.

#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, Mutex};


/// Relay address when none is given.
/// The local relay: the default when no other is built in or set, and the value a saved setting must differ from to count
/// as a choice (a saved setting equal to it, or empty, is "no choice": the default applies).
pub const OLD_DEFAULT_SERVER: &str = "ws://127.0.0.1:8787";

/// The relay of the build: `XIVSIM_DEFAULT_SERVER` read at compile time (build.rs reruns when it changes), else the
/// local relay.
fn built_in_server() -> &'static str {
    match option_env!("XIVSIM_DEFAULT_SERVER") {
        Some(s) if !s.trim().is_empty() => s.trim(),
        _ => OLD_DEFAULT_SERVER,
    }
}
/// Length of a session code (the relay draws 8 symbols).
pub const CODE_LEN: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub enum NetRole {
    /// creates a session on the relay, runs the fight, serves the guests
    Host,
    /// joins the session with this code (no local simulation)
    Guest { code: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct NetArgs {
    pub role: NetRole,
    pub nick: String,
    /// `ws://host:port` (or bare `host:port`)
    pub server: String,
}

/// What the screens know of the session they are in.
#[derive(Clone, Debug, PartialEq)]
pub struct NetInfo {
    pub code: String,
    pub host: bool,
    /// 0 = the link is up; n = the n-th attempt to come back (a guest whose link dropped, `Reconnect`)
    pub reconnecting: u32,
    /// the relay address the session was made on (as given: `wss://host`, `ws://host:port`, `host:port`)
    pub server: String,
}

impl NetInfo {
    pub fn new(code: String, host: bool, server: String) -> NetInfo {
        NetInfo { code, host, reconnecting: 0, server }
    }
}

/// The page of a session in the browser build, for a native player: the relay `wss://<host>` is served by the hosted
/// site, whose `/play/` page is on the same origin (`https://<host>/play/?join=<CODE>`; `ws://` gives `http://`). None
/// when the relay is not a named host with a scheme (bare `host:port`, an IP address, `localhost`, a LAN name): no
/// page is known to be served there, so no link is made.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub fn web_invite_link(server: &str, code: &str) -> Option<String> {
    let s = server.trim();
    let (scheme, rest) = if let Some(r) = s.strip_prefix("wss://") {
        ("https", r)
    } else if let Some(r) = s.strip_prefix("ws://") {
        ("http", r)
    } else {
        return None;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit_once(':').map_or(authority, |(h, p)| if p.chars().all(|c| c.is_ascii_digit()) { h } else { authority });
    let named = host.contains('.')
        && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
        && host.chars().any(|c| c.is_ascii_alphabetic())
        && !host.ends_with(".local")
        && !host.ends_with(".localhost")
        && !host.ends_with(".lan")
        && !host.ends_with(".home");
    let code = clean_code(code);
    (named && !code.is_empty()).then(|| format!("{scheme}://{authority}/play/?join={code}"))
}

/// The `pack=` of an invitation link: the archive the host's page was opened on, when it is on the page's own origin
/// (a path from the root, or an address of that origin), percent-encoded. Any other location (a folder, a relative
/// path, another site) is not handed on: the guest opens the public folders of the site.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn invite_pack_param(pack: &str, origin: &str) -> Option<String> {
    let same_origin = (pack.starts_with('/') && !pack.starts_with("//")) || pack.strip_prefix(origin).is_some_and(|r| r.starts_with('/'));
    if !same_origin || !xivsim_pack::xpk::is_xpk_location(pack) {
        return None;
    }
    let mut s = String::new();
    for b in pack.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    Some(s)
}

/// The invitation link of the session shown: in the browser the page's own address (origin and path) with the host's
/// `pack=` when it is an archive of the same origin ([`invite_pack_param`]), then `join=<CODE>`, plus `&server=` when the
/// session is not on this page's default relay; natively [`web_invite_link`] of the session's relay.
pub fn invite_link(n: &NetInfo) -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    {
        let l = web_sys::window()?.location();
        let origin = l.origin().ok()?;
        let pack = super::load::page_archive().and_then(|p| invite_pack_param(&p, &origin)).map(|p| format!("pack={p}&")).unwrap_or_default();
        let mut u = format!("{origin}{}?{pack}join={}", l.pathname().ok()?, clean_code(&n.code));
        if !n.server.is_empty() && n.server != default_server() {
            u.push_str("&server=");
            for b in n.server.bytes() {
                if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
                    u.push(b as char);
                } else {
                    u.push_str(&format!("%{b:02X}"));
                }
            }
        }
        Some(u)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        web_invite_link(&n.server, &n.code)
    }
}

/// The session code in what was pasted: a bare code, or an invitation link (its `join=` parameter, whatever the other
/// parameters). Anything else that looks like an address, or has no letters or digits, gives an empty code.
pub fn extract_code(text: &str) -> String {
    let t = text.trim();
    if let Some(i) = t.find("join=") {
        let v = &t[i + 5..];
        let end = v.find(|c: char| matches!(c, '&' | '#') || c.is_whitespace()).unwrap_or(v.len());
        return clean_code(&v[..end]);
    }
    let line = t.lines().next().unwrap_or("").trim();
    if line.contains("://") || line.contains('/') || line.contains('?') {
        return String::new();
    }
    clean_code(line)
}

/// Longest nickname shown in a list (the relay accepts 20; a host that does not obey gets cut here).
pub const NICK_SHOWN: usize = 20;

/// A nickname of another player, made fit to draw: it is untrusted, so it is shown as plain text only (never run
/// through a message format), control and bidirectional-override characters are dropped, and it is cut to
/// [`NICK_SHOWN`] characters.
pub fn display_nick(raw: &str) -> String {
    let clean: String = raw
        .chars()
        .filter(|c| !c.is_control() && !matches!(*c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}'))
        .collect();
    let clean = clean.trim();
    if clean.chars().count() > NICK_SHOWN {
        let mut s: String = clean.chars().take(NICK_SHOWN - 1).collect();
        s.push('\u{2026}');
        s
    } else {
        clean.to_string()
    }
}

/// One line of the session's participant list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    /// the session's client id; 0 for a bot (bots are no clients)
    pub id: u32,
    /// already through [`display_nick`]; empty for a bot
    pub nick: String,
    pub host: bool,
    /// holds the admin rights the host gave
    pub admin: bool,
    /// a bot seat: no person, nothing to manage
    pub bot: bool,
    /// the seat (role); None = spectator
    pub seat: Option<xivsim_sim_core::Slot>,
    /// the local client
    pub me: bool,
    /// round trip measured by the host, ms; None = not measured yet (the host's own line, bots)
    pub ping_ms: Option<u32>,
}

/// The participant list of a lobby: the host first, then the other people in join order, then the bot seats in seat
/// order. A client that left is no longer in the lobby (the host gives its seat to a bot and keeps it for its return),
/// so every person here is connected.
pub fn roster(lobby: &xivsim_session::LobbyState, me: Option<u32>) -> Vec<Peer> {
    let mut v: Vec<Peer> = lobby
        .clients
        .iter()
        .map(|c| Peer {
            id: c.id,
            nick: display_nick(&c.nickname),
            host: c.is_host,
            admin: c.admin,
            bot: false,
            seat: lobby.seat_of(c.id),
            me: Some(c.id) == me,
            ping_ms: c.ping_ms,
        })
        .collect();
    v.sort_by_key(|p| !p.host);
    for s in xivsim_sim_core::Slot::ALL {
        if lobby.seats[s.index()] == xivsim_session::Seat::Bot {
            v.push(Peer { id: 0, nick: String::new(), host: false, admin: false, bot: true, seat: Some(s), me: false, ping_ms: None });
        }
    }
    v
}


/// The seat after the one `id` holds, for the "change role" button: seats no other person holds in seat order, then
/// "spectator" (None), then round again. None when nothing else is possible.
pub fn next_seat(peers: &[Peer], id: u32) -> Option<Option<xivsim_sim_core::Slot>> {
    let cur = peers.iter().find(|p| !p.bot && p.id == id)?.seat;
    let order: Vec<Option<xivsim_sim_core::Slot>> = xivsim_sim_core::Slot::ALL.into_iter().map(Some).chain([None]).collect();
    let at = order.iter().position(|s| *s == cur)?;
    (1..order.len())
        .map(|k| order[(at + k) % order.len()])
        .find(|s| s.is_none_or(|s| !peers.iter().any(|p| !p.bot && p.id != id && p.seat == Some(s))))
}

/// Relay address to propose when nothing was typed or kept: natively the environment variable `XIVSIM_DEFAULT_SERVER`
/// if set, else the one built into the binary (same variable at compile time), else the local relay; in the browser the
/// page's own host on the relay's port (`ws://<host>:8787`, or `wss://<host>` when the page is secure), with the same
/// fallback. `--server` wins over all.
pub fn default_server() -> String {
    #[cfg(not(target_arch = "wasm32"))]
    if let Ok(s) = std::env::var("XIVSIM_DEFAULT_SERVER") {
        if !s.trim().is_empty() {
            return s.trim().to_string();
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(l) = web_sys::window().map(|w| w.location()) {
            let secure = l.protocol().is_ok_and(|p| p == "https:");
            if let Ok(h) = if secure { l.host() } else { l.hostname() } {
                if !h.is_empty() {
                    return if secure { format!("wss://{h}") } else { format!("ws://{h}:8787") };
                }
            }
        }
    }
    built_in_server().to_string()
}

/// A session code as typed: upper case, no spaces.
pub fn clean_code(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_uppercase()
}

/// Why a connection failed, as a token the home board has a sentence for (`ui-net-err-<token>`).
#[derive(Clone, Debug, PartialEq)]
pub struct NetError {
    pub token: String,
    pub detail: String,
}

impl NetError {
    pub fn new(token: &str, detail: impl Into<String>) -> NetError {
        NetError { token: token.to_string(), detail: detail.into() }
    }
}

/// The home-board token of a pack the host has in another version: `pack-version:<pack>:<host>:<yours>` (`yours` empty
/// when this copy has no such pack), for the sentence `ui-net-err-pack-version`.
pub fn pack_version_token(pack: &str, host: &str, yours: Option<&str>) -> String {
    format!("pack-version:{pack}:{host}:{}", yours.unwrap_or(""))
}

/// The pack, the host's version and this copy's of a [`pack_version_token`] (`"?"` for a missing version).
pub fn split_pack_version_token(token: &str) -> Option<[String; 3]> {
    let mut it = token.strip_prefix("pack-version:")?.splitn(3, ':');
    let mut next = || it.next().filter(|s| !s.is_empty()).unwrap_or("?").to_string();
    Some([next(), next(), next()])
}

/// The tokens that have a sentence of their own; anything else shows as `other`.
pub const KNOWN: [&str; 18] = [ // `code-missing` is the home board's own
    "unreachable",
    "host-left",
    "nickname-missing",
    "nickname-invalid",
    "session-not-found",
    "host-taken",
    "host-absent",
    "protocol-version",
    "pack-mismatch",
    "kicked",
    "banned",
    "session-full",
    "lobby-locked",
    "protocol-mismatch",
    "connection-lost",
    "rate-limited",
    "server-full",
    "other",
];

/// The home-board token of a session that ended for this reason (`Stage::Failed` detail of the session layer).
pub fn failure_token(detail: &str, link_lost: bool) -> &'static str {
    let has = |s: &str| detail.contains(s);
    if has("Banned") {
        "banned"
    } else if has("Kicked") {
        "kicked"
    } else if has("NicknameInvalid") {
        "nickname-invalid"
    } else if has("NicknameMissing") {
        "nickname-missing"
    } else if has("SessionFull") {
        "session-full"
    } else if has("LobbyLocked") {
        "lobby-locked"
    } else if has("ProtocolMismatch") {
        "protocol-mismatch"
    } else if has("Disconnected") {
        if link_lost {
            "connection-lost"
        } else {
            "host-left"
        }
    } else {
        "other"
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Coming back after a dropped link
// ---------------------------------------------------------------------------------------------------------------------

/// Attempts before giving up, and the wait before each (s): about 25 s in all.
pub const MAX_ATTEMPTS: u32 = 8;
const BACKOFF: [f64; 8] = [0.5, 1.0, 2.0, 3.0, 4.0, 5.0, 5.0, 5.0];

pub enum Retry {
    Waiting,
    /// a new transport to the same session; the client built on it says its rejoin token in `Hello`
    Ready(Box<dyn xivsim_session::Transport>),
    /// the session cannot be reached any more: the home-board token to show
    GiveUp(&'static str),
}

/// A guest's attempts to come back to its session, driven once a frame (`step`) while its link is down.
#[derive(Default)]
pub struct Reconnect {
    pub attempt: u32,
    next_at: Option<f64>,
    busy: bool,
    #[cfg(not(target_arch = "wasm32"))]
    inbox: Option<Arc<Mutex<Option<Result<native::Linked, NetError>>>>>,
}

/// Errors that more attempts will not cure.
fn terminal(token: &str) -> Option<&'static str> {
    ["session-not-found", "banned", "nickname-invalid", "nickname-missing", "protocol-version", "host-taken"]
        .into_iter()
        .find(|t| *t == token)
        .map(|t| if t == "session-not-found" { "host-left" } else { t })
}

impl Reconnect {
    pub fn step(&mut self, now: f64, args: &NetArgs) -> Retry {
        if !self.busy {
            if self.attempt >= MAX_ATTEMPTS {
                return Retry::GiveUp("connection-lost");
            }
            let at = *self.next_at.get_or_insert(now + BACKOFF[self.attempt as usize]);
            if now < at {
                return Retry::Waiting;
            }
            self.attempt += 1;
            self.busy = true;
            self.next_at = None;
            #[cfg(not(target_arch = "wasm32"))]
            {
                let inbox = Arc::new(Mutex::new(None));
                connect(args.clone(), inbox.clone());
                self.inbox = Some(inbox);
            }
            #[cfg(target_arch = "wasm32")]
            connect_web(args.clone());
            return Retry::Waiting;
        }
        #[cfg(not(target_arch = "wasm32"))]
        let r = self.inbox.as_ref().and_then(|i| i.lock().unwrap().take());
        #[cfg(target_arch = "wasm32")]
        let r = take_web();
        match r {
            None => Retry::Waiting,
            Some(Ok(l)) => {
                self.busy = false;
                Retry::Ready(Box::new(l.transport))
            }
            Some(Err(e)) => {
                self.busy = false;
                match terminal(&e.token) {
                    Some(t) => Retry::GiveUp(t),
                    None => Retry::Waiting,
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// "What is this session?": the lobby screen asks the relay with the code alone
// ---------------------------------------------------------------------------------------------------------------------

/// What the relay says of a session (`GET /sessions/{code}`): the peer count and the host's published `SessionInfo`.
pub type InfoResult = Result<xivsim_session::RelayAnswer, NetError>;

/// The home-board token of a relay refusal or failure (`ui-net-err-<token>`).
fn map_ws(e: xivsim_session::ws::WsError) -> NetError {
    use xivsim_session::ws::WsError;
    match e {
        WsError::Refused { reason, .. } => NetError::new(&reason.trim().replace('_', "-"), reason),
        WsError::Io(d) => NetError::new("unreachable", d),
        WsError::Protocol(d) => NetError::new("other", d),
    }
}

/// Asks the relay what session `code` is (one request in flight is enough: the lobby screen asks again only when the
/// answer is in and a few seconds went by). The answer is picked up by [`take_info`]; it carries the code it was for.
#[cfg(not(target_arch = "wasm32"))]
pub fn request_info(server: &str, code: &str) {
    let (server, code) = (server.trim().to_string(), clean_code(code));
    std::thread::spawn(move || {
        let r = xivsim_session::ws::fetch_session_info(&server, &code).map_err(map_ws);
        *INFO_INBOX.lock().unwrap_or_else(|e| e.into_inner()) = Some((code, r));
    });
}

#[cfg(not(target_arch = "wasm32"))]
static INFO_INBOX: std::sync::Mutex<Option<(String, InfoResult)>> = std::sync::Mutex::new(None);

#[cfg(not(target_arch = "wasm32"))]
pub fn take_info() -> Option<(String, InfoResult)> {
    INFO_INBOX.lock().unwrap_or_else(|e| e.into_inner()).take()
}

#[cfg(target_arch = "wasm32")]
pub fn request_info(server: &str, code: &str) {
    let (server, code) = (server.trim().to_string(), clean_code(code));
    wasm_bindgen_futures::spawn_local(async move {
        let r = xivsim_session::ws::fetch_session_info(&server, &code).await.map_err(map_ws);
        INFO_WEB.with(|c| *c.borrow_mut() = Some((code, r)));
    });
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static INFO_WEB: std::cell::RefCell<Option<(String, InfoResult)>> = const { std::cell::RefCell::new(None) };
}

#[cfg(target_arch = "wasm32")]
pub fn take_info() -> Option<(String, InfoResult)> {
    INFO_WEB.with(|c| c.borrow_mut().take())
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
/// Layout on a plain server with no catalog. On a hosted page the archive
/// selected by the board is authoritative, also for public packs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackVariant {
    Full,
    Public,
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn requested_variant(raw: &[String]) -> Option<PackVariant> {
    match raw.windows(2).find(|a| a[0] == "--packs").map(|a| a[1].to_ascii_lowercase()).as_deref() {
        Some("full") => Some(PackVariant::Full),
        Some("public") => Some(PackVariant::Public),
        _ => super::load::archive_arg(raw).map(|p| {
            let path = p.split(['?', '#']).next().unwrap_or(&p);
            if path.to_ascii_lowercase().ends_with("-public.xpk") { PackVariant::Public } else { PackVariant::Full }
        }),
    }
}

/// A plain join code requests the public copy. Opening the normal home board
/// without an invitation keeps its preference for the full archive.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn prefers_public(raw: &[String]) -> bool {
    requested_variant(raw).map_or_else(|| raw.iter().any(|a| a == "--join"), |v| v == PackVariant::Public)
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn session_archives(site: &[(String, String)], page: Option<(&str, &str)>, origin: &str) -> Vec<(String, String)> {
    // Only the site and the already mounted pack can name a location. A relay
    // message supplies an id, never an address. The page wins for its own id.
    page.into_iter().map(|(loc, id)| (id.to_string(), loc.to_string()))
        .chain(site.iter().cloned())
        .filter(|(_, loc)| !loc.contains('\\') && invite_pack_param(loc, origin).is_some())
        .collect()
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static PAGE_PACKS: std::cell::RefCell<Vec<(String, String)>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(target_arch = "wasm32")]
pub fn remember_archives(site: &[(String, String)], page: Option<(&str, &str)>) {
    let Some(origin) = web_sys::window().and_then(|w| w.location().origin().ok()) else { return };
    PAGE_PACKS.with(|c| *c.borrow_mut() = session_archives(site, page, &origin));
}

#[cfg(target_arch = "wasm32")]
pub fn session_location(id: &str) -> Option<String> {
    let mounted = PAGE_PACKS.with(|c| c.borrow().iter().find(|(k, _)| k == id).map(|(_, url)| url.clone()));
    mounted.or_else(|| web_pack_location(requested_variant(&super::args::raw_args()).unwrap_or(PackVariant::Public), id))
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
/// Where the browser reads pack `id` from for `variant`: always the page's own origin, never another host. None for an
/// id that is not a plain pack name.
pub fn web_pack_location(variant: PackVariant, id: &str) -> Option<String> {
    let plain = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'));
    plain.then(|| match variant {
        PackVariant::Full => format!("/files/{id}.xpk"),
        PackVariant::Public => format!("../packs/{id}"),
    })
}

/// Where this window reads the pack of the fight the host moved the session to: in the browser from the page's own
/// origin by variant ([`web_pack_location`]), natively the pack of that id next to the current one (the folder of
/// `packs/`, or the archive beside the current archive). A pack that is not there (or in another version) leaves the
/// guest connected on the "you need this pack" window.
pub fn announced_pack_location(current: &str, id: &str) -> String {
    #[cfg(target_arch = "wasm32")]
    if let Some(l) = session_location(id) {
        return l;
    }
    super::sibling_pack_dir(current, id)
}

#[cfg(not(target_arch = "wasm32"))]
pub use native::{connect, Linked};

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::*;
    use xivsim_session::ws::{create_session, WsError, WsTransport};

    /// A connected end: the transport, the session code and the nickname the relay kept.
    pub struct Linked {
        pub transport: WsTransport,
        pub code: String,
        pub nick: String,
    }

    fn map(e: WsError) -> NetError {
        match e {
            WsError::Refused { reason, .. } => NetError::new(&reason.trim().replace('_', "-"), reason),
            WsError::Io(d) => NetError::new("unreachable", d),
            WsError::Protocol(d) => NetError::new("other", d),
        }
    }

    fn link(a: &NetArgs) -> Result<Linked, NetError> {
        let addr = a.server.trim().to_string(); // any spelling: ws://, wss://, http(s)://, bare host:port
        let (code, t) = match &a.role {
            NetRole::Host => {
                let code = create_session(&addr).map_err(map)?;
                let t = WsTransport::connect_host(&addr, &code, &a.nick).map_err(map)?;
                (code, t)
            }
            NetRole::Guest { code } => {
                let t = WsTransport::connect_guest(&addr, code, &a.nick).map_err(map)?;
                (code.clone(), t)
            }
        };
        let nick = t.info().nick.clone();
        Ok(Linked { transport: t, code, nick })
    }

    /// Connects on a thread; the result lands in `inbox`.
    pub fn connect(a: NetArgs, inbox: Arc<Mutex<Option<Result<Linked, NetError>>>>) {
        std::thread::spawn(move || {
            let r = link(&a);
            *inbox.lock().unwrap() = Some(r);
        });
    }
}

#[cfg(target_arch = "wasm32")]
pub use web::{connect_web, take_web};

#[cfg(target_arch = "wasm32")]
mod web {
    use super::*;
    use std::cell::RefCell;
    use xivsim_session::ws::{create_session, WsError, WsTransport};

    pub struct Linked {
        pub transport: WsTransport,
        pub code: String,
        pub nick: String,
    }

    thread_local! {
        /// the task's result (the transport holds the page's WebSocket: not `Send`, so no Mutex in a resource)
        static RESULT: RefCell<Option<Result<Linked, NetError>>> = const { RefCell::new(None) };
    }

    fn map(e: WsError) -> NetError {
        match e {
            WsError::Refused { reason, .. } => NetError::new(&reason.trim().replace('_', "-"), reason),
            WsError::Io(d) => NetError::new("unreachable", d),
            WsError::Protocol(d) => NetError::new("other", d),
        }
    }

    async fn link(a: NetArgs) -> Result<Linked, NetError> {
        let (code, t) = match &a.role {
            NetRole::Host => {
                let code = create_session(&a.server).await.map_err(map)?;
                let t = WsTransport::connect_host(&a.server, &code, &a.nick).await.map_err(map)?;
                (code, t)
            }
            NetRole::Guest { code } => {
                let t = WsTransport::connect_guest(&a.server, code, &a.nick).await.map_err(map)?;
                (code.clone(), t)
            }
        };
        let nick = t.info().nick.clone();
        Ok(Linked { transport: t, code, nick })
    }

    /// Starts the connection task; the result is picked up by [`take_web`].
    pub fn connect_web(a: NetArgs) {
        wasm_bindgen_futures::spawn_local(async move {
            let r = link(a).await;
            RESULT.with(|c| *c.borrow_mut() = Some(r));
        });
    }

    pub fn take_web() -> Option<Result<Linked, NetError>> {
        RESULT.with(|c| c.borrow_mut().take())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_codes() {
        assert_eq!(clean_code(" k7m 2qx\n"), "K7M2QX");
    }

    #[test]
    fn pasted_code_or_invitation_link() {
        assert_eq!(extract_code("k7m2qx"), "K7M2QX");
        assert_eq!(extract_code("  K7M2QX\n"), "K7M2QX");
        assert_eq!(extract_code("https://example.org/play/?join=K7M2QX"), "K7M2QX");
        assert_eq!(extract_code("https://example.org/play/?pack=../packs/dsr&join=k7m2qx&nick=Waju#x"), "K7M2QX");
        assert_eq!(extract_code("http://localhost:8080/play/?join=ABCD2345&server=ws%3A%2F%2Fa"), "ABCD2345");
        assert_eq!(extract_code("https://example.org/play/"), "");
        assert_eq!(extract_code("!!! ???"), "");
        assert_eq!(extract_code(""), "");
    }

    #[test]
    fn the_pack_version_token_names_the_pack_and_both_versions() {
        let t = pack_version_token("tea", "12", Some("11"));
        assert_eq!(t, "pack-version:tea:12:11");
        assert_eq!(split_pack_version_token(&t), Some(["tea".into(), "12".into(), "11".into()]));
        assert_eq!(split_pack_version_token(&pack_version_token("tea", "12", None)), Some(["tea".into(), "12".into(), "?".into()]));
        assert_eq!(split_pack_version_token("pack-mismatch"), None);
    }

    #[test]
    fn the_invitation_carries_the_archive_of_the_same_origin_only() {
        let o = "https://sim.example.org";
        assert_eq!(invite_pack_param("/files/tea.xpk", o).as_deref(), Some("%2Ffiles%2Ftea.xpk"));
        assert_eq!(invite_pack_param("https://sim.example.org/files/tea.xpk", o).as_deref(), Some("https%3A%2F%2Fsim.example.org%2Ffiles%2Ftea.xpk"));
        assert_eq!(invite_pack_param("https://other.example.org/files/tea.xpk", o), None);
        assert_eq!(invite_pack_param("//other.example.org/tea.xpk", o), None);
        assert_eq!(invite_pack_param("../packs/tea", o), None);
        assert_eq!(invite_pack_param("/packs/tea", o), None);
    }

    #[test]
    fn native_invitation_link_needs_a_named_relay() {
        assert_eq!(web_invite_link("wss://sim.example.org", "k7m2qx").as_deref(), Some("https://sim.example.org/play/?join=K7M2QX"));
        assert_eq!(web_invite_link("ws://sim.example.org:8080/", "K7M2QX").as_deref(), Some("http://sim.example.org:8080/play/?join=K7M2QX"));
        for no in ["ws://127.0.0.1:8787", "wss://192.168.1.4", "ws://localhost:8787", "sim.example.org:8787", "", "wss://pc.local", "wss://[::1]"] {
            assert_eq!(web_invite_link(no, "K7M2QX"), None, "{no}");
        }
        assert_eq!(web_invite_link("wss://sim.example.org", ""), None);
    }

    #[test]
    fn the_browser_reads_packs_from_its_own_origin_only() {
        assert_eq!(web_pack_location(PackVariant::Full, "tea").as_deref(), Some("/files/tea.xpk"));
        assert_eq!(web_pack_location(PackVariant::Public, "dsr").as_deref(), Some("../packs/dsr"));
        for bad in ["", "../x", "a/b", "http://evil.test/x", "a b", "x.xpk"] {
            assert_eq!(web_pack_location(PackVariant::Full, bad), None, "{bad}");
            assert_eq!(web_pack_location(PackVariant::Public, bad), None, "{bad}");
        }
    }

    #[test]
    fn public_archives_and_code_only_invites_use_the_catalog() {
        let args = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        assert!(prefers_public(&args("xivsim --join A12345")));
        assert!(prefers_public(&args("xivsim --pack /files/tea-public.xpk --join A12345")));
        assert!(prefers_public(&args("xivsim --pack /files/tea.xpk --packs public")));
        assert!(!prefers_public(&args("xivsim --join A12345 --packs full")));
        assert!(!prefers_public(&args("xivsim --pack /files/tea.xpk")));
        assert!(!prefers_public(&args("xivsim")));
        let site = vec![("tea".into(), "/files/tea-public.xpk".into()), ("dsr".into(), "/files/dsr-public.xpk".into())];
        let origin = "https://sim.test";
        assert_eq!(session_archives(&site, None, origin), site);
        let explicit = session_archives(&site, Some(("/files/event.xpk", "dsr")), origin);
        assert_eq!(explicit.iter().find(|(id, _)| id == "dsr").unwrap().1, "/files/event.xpk");
        for bad in ["https://else.test/tea.xpk", "//else.test/tea.xpk", "/\\else.test/tea.xpk", "../packs/tea"] {
            assert_eq!(session_archives(&site, Some((bad, "tea")), origin), site);
        }
    }

    #[test]
    fn untrusted_nicknames_are_cut_and_cleaned() {
        assert_eq!(display_nick("  Ayo\u{202E}un\n"), "Ayoun");
        let long = "x".repeat(60);
        let s = display_nick(&long);
        assert_eq!(s.chars().count(), NICK_SHOWN);
        assert!(s.ends_with('\u{2026}'));
        assert_eq!(display_nick("{ $role } -> {x}"), "{ $role } -> {x}");
    }

    #[test]
    fn roster_lists_the_host_first_then_the_people_then_the_bots() {
        use xivsim_session::{ClientInfo, LobbyState};
        use xivsim_sim_core::Slot;
        let mut l = LobbyState::default();
        let info = |id, nick: &str, host, seat, ping| ClientInfo { id, nickname: nick.into(), is_host: host, seat, ping_ms: ping, admin: id == 2, pack_ok: true };
        l.clients = vec![info(2, "Bea", false, Some(Slot::H1), Some(31)), info(1, "Hote", true, Some(Slot::T1), None), info(3, "Spec", false, None, None)];
        l.seats = [xivsim_session::Seat::Bot; 8];
        l.seats[Slot::T1.index()] = xivsim_session::Seat::Human(1);
        l.seats[Slot::H1.index()] = xivsim_session::Seat::Human(2);
        let r = roster(&l, Some(2));
        assert_eq!(r.iter().take(3).map(|p| p.id).collect::<Vec<_>>(), vec![1, 2, 3]);
        assert!(r[1].me && !r[0].me && r[1].admin && r[1].ping_ms == Some(31) && r[0].ping_ms.is_none());
        assert_eq!(r[2].seat, None);
        assert_eq!(r.len(), 3 + 6, "six bot seats");
        assert!(r[3..].iter().all(|p| p.bot && p.seat.is_some() && p.id == 0));
        // the role button walks the free seats, then spectator, then round again; never onto another person's seat
        assert_eq!(next_seat(&r, 3), Some(Some(Slot::T2)));
        assert_eq!(next_seat(&r, 2), Some(Some(Slot::H2)));
        let mut last = r.clone();
        last.iter_mut().find(|p| p.id == 3).unwrap().seat = Some(Slot::R2);
        assert_eq!(next_seat(&last, 3), Some(None));
        last.iter_mut().find(|p| p.id == 2).unwrap().seat = Some(Slot::R2);
        assert_eq!(next_seat(&last, 2), Some(None));
    }

    #[test]
    fn a_session_that_ends_says_why() {
        // the host closes: the relay says so, the guest is not "disconnected by accident"
        assert_eq!(failure_token("Disconnected", false), "host-left");
        assert_eq!(failure_token("Disconnected", true), "connection-lost");
        assert_eq!(failure_token("Kicked", false), "kicked");
        assert_eq!(failure_token("Banned", false), "banned");
        assert_eq!(failure_token("Rejected(Banned)", false), "banned");
        for t in ["host-left", "kicked", "banned", "connection-lost"] {
            assert!(KNOWN.contains(&t));
        }
    }
}
