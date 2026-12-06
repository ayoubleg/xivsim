//! WebSocket transport through the session relay, browser build (feature `ws`, wasm32; docs/tech/multiplayer.md).
//!
//! Same wire protocol and the same `Transport` as the native `ws.rs`; the page's own `WebSocket` does the work, so the
//! only difference is that connecting is `async` (`await` the welcome) and that `server` is a full relay address
//! (`ws://h:p`, `wss://h`, bare `h:p`). The browser hides the HTTP status of a refused upgrade: when the socket fails
//! before the welcome, the same URL is fetched over plain HTTP, where the relay answers with the refusal token.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, VecDeque};
use std::rc::Rc;

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{BinaryType, CloseEvent, MessageEvent, WebSocket};

use crate::relay_url::{bases, pct};
use crate::transport::{Channel, PeerId, Transport, TransportError, TransportEvent, HOST_PEER};

/// Version of the relay framing (must match `xivsim-server`).
pub const RELAY_PROTOCOL: u32 = 1;
/// Relay target meaning "every guest".
const BROADCAST: u32 = u32::MAX;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WsError {
    #[error("io: {0}")]
    Io(String),
    /// The relay refused before the upgrade: HTTP status and reason token (`nickname_missing`, `host_taken`...).
    #[error("refused by the relay ({status}): {reason}")]
    Refused { status: u16, reason: String },
    #[error("relay protocol: {0}")]
    Protocol(String),
}

/// What the relay said about us in its `welcome`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayInfo {
    pub code: String,
    /// The nickname after the relay's own duplicate suffixing.
    pub nick: String,
    pub peer: PeerId,
}

fn js_err(e: JsValue) -> WsError {
    WsError::Io(e.as_string().or_else(|| js_sys::JSON::stringify(&e).ok().and_then(|s| s.as_string())).unwrap_or_else(|| "js error".into()))
}

async fn fetch(url: &str, post: bool) -> Result<(u16, String), WsError> {
    let init = web_sys::RequestInit::new();
    if post {
        init.set_method("POST");
    }
    init.set_mode(web_sys::RequestMode::Cors);
    let req = web_sys::Request::new_with_str_and_init(url, &init).map_err(js_err)?;
    let win = web_sys::window().ok_or_else(|| WsError::Io("no window".into()))?;
    let resp: web_sys::Response = JsFuture::from(win.fetch_with_request(&req)).await.map_err(js_err)?.dyn_into().map_err(js_err)?;
    let text = JsFuture::from(resp.text().map_err(js_err)?).await.map_err(js_err)?.as_string().unwrap_or_default();
    Ok((resp.status(), text))
}

/// `POST /sessions` on the relay at `server`: the new session code.
pub async fn create_session(server: &str) -> Result<String, WsError> {
    let (_, http) = bases(server);
    let (status, body) = fetch(&format!("{http}/sessions"), true).await?;
    if status != 200 {
        return Err(WsError::Protocol(format!("unexpected answer: {status}")));
    }
    let v: serde_json::Value = serde_json::from_str(&body).map_err(|e| WsError::Protocol(e.to_string()))?;
    v["code"].as_str().map(str::to_string).ok_or_else(|| WsError::Protocol("no code in answer".into()))
}

/// `GET /sessions/{code}`: what the session is, asked with the code alone (nobody is registered). Refusals come back as
/// `WsError::Refused` with the relay's token (`session_not_found`, `host_absent`, `rate_limited`...).
pub async fn fetch_session_info(server: &str, code: &str) -> Result<crate::info::RelayAnswer, WsError> {
    let (_, http) = bases(server);
    let code: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let (status, body) = fetch(&format!("{http}/sessions/{code}"), false).await?;
    if status != 200 {
        let body = body.trim().to_string();
        return Err(if !body.is_empty() && !body.contains('<') && body.len() < 64 {
            WsError::Refused { status, reason: body }
        } else {
            WsError::Protocol(format!("unexpected answer: {status}"))
        });
    }
    crate::info::RelayAnswer::parse(&body).ok_or_else(|| WsError::Protocol("bad session info".into()))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Host,
    Guest,
}

enum Incoming {
    Binary(Vec<u8>),
    Text(String),
    Closed,
}

/// State the browser callbacks write and `poll` reads.
struct Shared {
    inbox: RefCell<VecDeque<Incoming>>,
    welcomed: Cell<bool>,
    /// `resolve` / `reject` of the promise `connect` awaits, until the welcome (or a failure) settles it
    settle: RefCell<Option<(js_sys::Function, js_sys::Function)>>,
}

impl Shared {
    fn finish(&self, ok: bool, v: JsValue) {
        if let Some((res, rej)) = self.settle.borrow_mut().take() {
            let _ = if ok { res.call1(&JsValue::NULL, &v) } else { rej.call1(&JsValue::NULL, &v) };
        }
    }
}

pub struct WsTransport {
    sock: WebSocket,
    role: Role,
    info: RelayInfo,
    shared: Rc<Shared>,
    pending: VecDeque<TransportEvent>,
    guests: BTreeSet<PeerId>,
    closed: bool,
    reason: Option<String>,
    _keep: (Closure<dyn FnMut(MessageEvent)>, Closure<dyn FnMut(JsValue)>, Closure<dyn FnMut(CloseEvent)>),
}

impl WsTransport {
    /// Host end of session `code` (created with [`create_session`]).
    pub async fn connect_host(server: &str, code: &str, nick: &str) -> Result<WsTransport, WsError> {
        WsTransport::connect(server, code, nick, Role::Host).await
    }

    /// Guest end of session `code`.
    pub async fn connect_guest(server: &str, code: &str, nick: &str) -> Result<WsTransport, WsError> {
        WsTransport::connect(server, code, nick, Role::Guest).await
    }

    async fn connect(server: &str, code: &str, nick: &str, role: Role) -> Result<WsTransport, WsError> {
        let (ws_base, http_base) = bases(server);
        let r = if role == Role::Host { "host" } else { "guest" };
        let path = format!("/sessions/{code}/ws?role={r}&nick={}&v={RELAY_PROTOCOL}", pct(nick));
        let sock = WebSocket::new(&format!("{ws_base}{path}")).map_err(js_err)?;
        sock.set_binary_type(BinaryType::Arraybuffer);
        let shared = Rc::new(Shared { inbox: RefCell::new(VecDeque::new()), welcomed: Cell::new(false), settle: RefCell::new(None) });
        let sh = shared.clone();
        let on_msg = Closure::<dyn FnMut(MessageEvent)>::new(move |e: MessageEvent| {
            let d = e.data();
            if let Some(t) = d.as_string() {
                if !sh.welcomed.get() {
                    // the relay's first frame is the welcome; anything else before it is ignored
                    if serde_json::from_str::<serde_json::Value>(&t).is_ok_and(|v| v["t"] == "welcome") {
                        sh.welcomed.set(true);
                        sh.finish(true, JsValue::from_str(&t));
                    }
                } else {
                    sh.inbox.borrow_mut().push_back(Incoming::Text(t));
                }
            } else if let Ok(buf) = d.dyn_into::<js_sys::ArrayBuffer>() {
                sh.inbox.borrow_mut().push_back(Incoming::Binary(js_sys::Uint8Array::new(&buf).to_vec()));
            }
        });
        let sh = shared.clone();
        let on_err = Closure::<dyn FnMut(JsValue)>::new(move |_e: JsValue| {
            if !sh.welcomed.get() {
                sh.finish(false, JsValue::from_str("socket error"));
            }
        });
        let sh = shared.clone();
        let on_close = Closure::<dyn FnMut(CloseEvent)>::new(move |_e: CloseEvent| {
            if sh.welcomed.get() {
                sh.inbox.borrow_mut().push_back(Incoming::Closed);
            } else {
                sh.finish(false, JsValue::from_str("closed before welcome"));
            }
        });
        sock.set_onmessage(Some(on_msg.as_ref().unchecked_ref()));
        sock.set_onerror(Some(on_err.as_ref().unchecked_ref()));
        sock.set_onclose(Some(on_close.as_ref().unchecked_ref()));

        let sh = shared.clone();
        let promise = js_sys::Promise::new(&mut |res, rej| {
            *sh.settle.borrow_mut() = Some((res, rej));
        });
        let welcome = match JsFuture::from(promise).await {
            Ok(v) => v.as_string().unwrap_or_default(),
            Err(_) => {
                // the browser says nothing about why: ask the relay over HTTP (it answers the same refusals as text)
                let reason = match fetch(&format!("{http_base}{path}"), false).await {
                    Ok((200, _)) => WsError::Io("websocket refused".into()),
                    Ok((status, body)) => WsError::Refused { status, reason: body.trim().to_string() },
                    Err(e) => e,
                };
                sock.set_onmessage(None);
                sock.set_onerror(None);
                sock.set_onclose(None);
                return Err(reason);
            }
        };
        let v: serde_json::Value = serde_json::from_str(&welcome).map_err(|e| WsError::Protocol(e.to_string()))?;
        let info = RelayInfo {
            code: v["code"].as_str().unwrap_or(code).to_string(),
            nick: v["nick"].as_str().unwrap_or(nick).to_string(),
            peer: v["peer"].as_u64().unwrap_or(0) as PeerId,
        };
        let mut pending = VecDeque::new();
        if role == Role::Guest {
            pending.push_back(TransportEvent::Connected(HOST_PEER));
        }
        Ok(WsTransport { sock, role, info, shared, pending, guests: BTreeSet::new(), closed: false, reason: None, _keep: (on_msg, on_err, on_close) })
    }

    pub fn info(&self) -> &RelayInfo {
        &self.info
    }

    /// Guests currently known (host end).
    pub fn guests(&self) -> &BTreeSet<PeerId> {
        &self.guests
    }

    fn write_bin(&mut self, f: &[u8]) {
        if !self.closed && self.sock.send_with_u8_array(f).is_err() {
            self.fail();
        }
    }

    fn fail(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        match self.role {
            Role::Guest => self.pending.push_back(TransportEvent::Disconnected(HOST_PEER)),
            Role::Host => {
                for g in std::mem::take(&mut self.guests) {
                    self.pending.push_back(TransportEvent::Disconnected(g));
                }
            }
        }
    }

    fn control(&mut self, text: &str) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else { return };
        match v["t"].as_str() {
            Some("joined") if self.role == Role::Host => {
                if let Some(p) = v["peer"].as_u64() {
                    self.guests.insert(p as PeerId);
                    self.pending.push_back(TransportEvent::Connected(p as PeerId));
                }
            }
            Some("left") if self.role == Role::Host => {
                if let Some(p) = v["peer"].as_u64() {
                    if self.guests.remove(&(p as PeerId)) {
                        self.pending.push_back(TransportEvent::Disconnected(p as PeerId));
                    }
                }
            }
            Some("closed") => {
                self.reason = Some("host_left".into());
                self.fail()
            }
            _ => {}
        }
    }
}

impl Transport for WsTransport {
    fn local_id(&self) -> PeerId {
        self.info.peer
    }

    fn send(&mut self, to: PeerId, _channel: Channel, bytes: Vec<u8>) -> Result<(), TransportError> {
        match self.role {
            Role::Host => {
                if !self.guests.contains(&to) {
                    return Err(TransportError::NotConnected(to));
                }
                let mut f = Vec::with_capacity(4 + bytes.len());
                f.extend_from_slice(&to.to_le_bytes());
                f.extend_from_slice(&bytes);
                self.write_bin(&f);
            }
            Role::Guest => {
                if to != HOST_PEER || self.closed {
                    return Err(TransportError::NotConnected(to));
                }
                self.write_bin(&bytes);
            }
        }
        Ok(())
    }

    fn broadcast(&mut self, _channel: Channel, bytes: &[u8]) -> Result<(), TransportError> {
        match self.role {
            Role::Host => {
                if !self.guests.is_empty() {
                    let mut f = Vec::with_capacity(4 + bytes.len());
                    f.extend_from_slice(&BROADCAST.to_le_bytes());
                    f.extend_from_slice(bytes);
                    self.write_bin(&f);
                }
                Ok(())
            }
            Role::Guest => self.send(HOST_PEER, Channel::Reliable, bytes.to_vec()),
        }
    }

    fn poll(&mut self, out: &mut Vec<TransportEvent>) {
        let incoming: Vec<Incoming> = self.shared.inbox.borrow_mut().drain(..).collect();
        for m in incoming {
            if self.closed {
                break;
            }
            match m {
                Incoming::Binary(b) => match self.role {
                    Role::Guest => self.pending.push_back(TransportEvent::Message { from: HOST_PEER, channel: Channel::Reliable, bytes: b }),
                    Role::Host if b.len() >= 4 => {
                        let from = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                        if self.guests.contains(&from) {
                            self.pending.push_back(TransportEvent::Message { from, channel: Channel::Reliable, bytes: b[4..].to_vec() });
                        }
                    }
                    Role::Host => {}
                },
                Incoming::Text(t) => self.control(&t),
                Incoming::Closed => self.fail(),
            }
        }
        out.extend(self.pending.drain(..));
    }

    fn close(&mut self, peer: PeerId) {
        self.drop_peer(peer, false);
    }

    fn close_reason(&self) -> Option<String> {
        self.reason.clone()
    }

    fn ban(&mut self, peer: PeerId) {
        self.drop_peer(peer, true);
    }

    fn publish_info(&mut self, json: &str) {
        if self.role == Role::Host && !self.closed {
            let _ = self.sock.send_with_str(&format!("{{\"t\":\"info\",\"info\":{json}}}"));
        }
    }
}

impl WsTransport {
    fn drop_peer(&mut self, peer: PeerId, ban: bool) {
        match self.role {
            Role::Host => {
                if self.guests.remove(&peer) {
                    let _ = self.sock.send_with_str(&serde_json::json!({"t": "kick", "peer": peer, "ban": ban}).to_string());
                }
            }
            Role::Guest => {
                if !self.closed {
                    let _ = self.sock.close();
                    self.closed = true;
                }
            }
        }
    }
}

impl Drop for WsTransport {
    fn drop(&mut self) {
        self.sock.set_onmessage(None);
        self.sock.set_onerror(None);
        self.sock.set_onclose(None);
        if !self.closed {
            let _ = self.sock.close();
        }
    }
}
