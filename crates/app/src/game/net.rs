//! Multiplayer through the session relay (`xivsim-server`, docs/tech/multiplayer.md): the options of `--host` /
//! `--join`, the connection (made on a thread so the window never freezes on an unreachable server) and the error
//! tokens the home board turns into plain sentences. Natively the connection runs on a thread; in the browser it is
//! an `async` task (the page's WebSocket, `xivsim_session::ws`), picked up by `take_web` each frame.

#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, Mutex};


/// Relay address when none is given.
pub const DEFAULT_SERVER: &str = "ws://127.0.0.1:8787";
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
}

impl NetInfo {
    pub fn new(code: String, host: bool) -> NetInfo {
        NetInfo { code, host, reconnecting: 0 }
    }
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

/// One line of the session's player list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub id: u32,
    /// already through [`display_nick`]
    pub nick: String,
    pub host: bool,
    /// the seat (role); None = spectator
    pub seat: Option<xivsim_sim_core::Slot>,
    /// the local client
    pub me: bool,
}

/// The player list of a lobby: the host first, then the others in join order. A client that left is no longer in the
/// lobby (the host gives its seat to a bot and keeps it for its return), so every line here is connected.
pub fn roster(lobby: &xivsim_session::LobbyState, me: Option<u32>) -> Vec<Peer> {
    let mut v: Vec<Peer> = lobby
        .clients
        .iter()
        .map(|c| Peer { id: c.id, nick: display_nick(&c.nickname), host: c.is_host, seat: lobby.seat_of(c.id), me: Some(c.id) == me })
        .collect();
    v.sort_by_key(|p| !p.host);
    v
}

/// The first seat no person holds (a bot or nobody), for the host to give to a spectator.
pub fn free_seat(peers: &[Peer]) -> Option<xivsim_sim_core::Slot> {
    xivsim_sim_core::Slot::ALL.into_iter().find(|s| !peers.iter().any(|p| p.seat == Some(*s)))
}

/// Relay address to propose when nothing was typed or kept: natively the local relay; in the browser the page's own
/// host on the relay's port (`ws://<host>:8787`, or `wss://<host>` when the page is secure).
pub fn default_server() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(l) = web_sys::window().map(|w| w.location()) {
            let secure = l.protocol().is_ok_and(|p| p == "https:");
            if let Ok(h) = l.hostname() {
                if !h.is_empty() {
                    return if secure { format!("wss://{h}") } else { format!("ws://{h}:8787") };
                }
            }
        }
    }
    DEFAULT_SERVER.to_string()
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
    if has("Kicked") {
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
    fn untrusted_nicknames_are_cut_and_cleaned() {
        assert_eq!(display_nick("  Ayo\u{202E}un\n"), "Ayoun");
        let long = "x".repeat(60);
        let s = display_nick(&long);
        assert_eq!(s.chars().count(), NICK_SHOWN);
        assert!(s.ends_with('\u{2026}'));
        assert_eq!(display_nick("{ $role } -> {x}"), "{ $role } -> {x}");
    }

    #[test]
    fn roster_lists_the_host_first_and_the_free_seat() {
        use xivsim_session::{ClientInfo, LobbyState};
        use xivsim_sim_core::Slot;
        let mut l = LobbyState::default();
        let info = |id, nick: &str, host, seat| ClientInfo { id, nickname: nick.into(), is_host: host, seat, ping_ms: 0, pack_ok: true };
        l.clients = vec![info(2, "Bea", false, Some(Slot::H1)), info(1, "Hote", true, Some(Slot::T1)), info(3, "Spec", false, None)];
        l.seats[Slot::T1.index()] = xivsim_session::msg::Seat::Human(1);
        l.seats[Slot::H1.index()] = xivsim_session::msg::Seat::Human(2);
        let r = roster(&l, Some(2));
        assert_eq!(r.iter().map(|p| p.id).collect::<Vec<_>>(), vec![1, 2, 3]);
        assert!(r[1].me && !r[0].me);
        assert_eq!(r[2].seat, None);
        assert_ne!(free_seat(&r), Some(Slot::T1));
        assert_ne!(free_seat(&r), Some(Slot::H1));
    }
}
