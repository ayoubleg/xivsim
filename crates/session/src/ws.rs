//! WebSocket transport through the session relay (feature `ws`, native only; docs/tech/multiplayer.md).
//!
//! The relay (`xivsim-server`, or the Cloudflare Worker: same protocol) carries opaque binary frames between the host
//! and its guests. This transport is non-blocking after the handshake and driven by `poll` like the memory one: no
//! thread, no async runtime. The host end sees guests as peers 1.., a guest end sees the host as peer 0.
//! `ws://` is plain TCP; `wss://` (and `https://`) goes through rustls with the Mozilla roots, plus the PEM roots of
//! `XIVSIM_TLS_CA` when that variable names a file (local tests with a self-signed certificate).

use std::collections::{BTreeSet, VecDeque};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

use tungstenite::{Error as WsErr, Message, WebSocket};

use crate::relay_url::pct;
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

impl From<std::io::Error> for WsError {
    fn from(e: std::io::Error) -> WsError {
        WsError::Io(e.to_string())
    }
}

/// What the relay said about us in its `welcome`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayInfo {
    pub code: String,
    /// The nickname after the relay's own duplicate suffixing.
    pub nick: String,
    pub peer: PeerId,
}

/// A relay address as typed: `ws://h:p`, `wss://h`, `http(s)://...` or a bare `h:p`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    tls: bool,
    /// host name or address, without the port
    host: String,
    port: u16,
    /// path prefix (a relay mounted under a path), no trailing slash
    prefix: String,
}

impl Target {
    fn parse(server: &str) -> Result<Target, WsError> {
        let s = server.trim();
        let (tls, rest) = if let Some(r) = s.strip_prefix("wss://").or_else(|| s.strip_prefix("https://")) {
            (true, r)
        } else {
            (false, s.strip_prefix("ws://").or_else(|| s.strip_prefix("http://")).unwrap_or(s))
        };
        let (auth, prefix) = match rest.find('/') {
            Some(i) => (&rest[..i], rest[i..].trim_end_matches('/')),
            None => (rest, ""),
        };
        let default = if tls { 443 } else { 80 };
        let (host, port) = match auth.rsplit_once(':') {
            Some((h, p)) if !h.ends_with(']') || h.starts_with('[') => {
                (h.trim_matches(|c| c == '[' || c == ']'), p.parse::<u16>().map_err(|_| WsError::Io(format!("bad port in {server:?}")))?)
            }
            _ => (auth.trim_matches(|c| c == '[' || c == ']'), default),
        };
        if host.is_empty() {
            return Err(WsError::Io(format!("no host in {server:?}")));
        }
        Ok(Target { tls, host: host.to_string(), port, prefix: prefix.to_string() })
    }

    /// `host:port` as the `Host` header wants it (port omitted when it is the scheme's default).
    fn authority(&self) -> String {
        let h = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        if self.port == if self.tls { 443 } else { 80 } {
            h
        } else {
            format!("{h}:{}", self.port)
        }
    }

    fn url(&self, path_and_query: &str) -> String {
        format!("{}://{}{}{path_and_query}", if self.tls { "wss" } else { "ws" }, self.authority(), self.prefix)
    }

    fn open(&self) -> Result<Stream, WsError> {
        let tcp = TcpStream::connect((self.host.as_str(), self.port))?;
        tcp.set_nodelay(true)?;
        tcp.set_read_timeout(Some(Duration::from_secs(8)))?;
        tcp.set_write_timeout(Some(Duration::from_secs(8)))?;
        if !self.tls {
            return Ok(Stream::Plain(tcp));
        }
        let name = rustls::pki_types::ServerName::try_from(self.host.clone()).map_err(|e| WsError::Io(format!("tls name: {e}")))?;
        let conn = rustls::ClientConnection::new(tls_config()?, name).map_err(|e| WsError::Io(format!("tls: {e}")))?;
        Ok(Stream::Tls(Box::new(rustls::StreamOwned::new(conn, tcp))))
    }
}

fn tls_config() -> Result<Arc<rustls::ClientConfig>, WsError> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Ok(path) = std::env::var("XIVSIM_TLS_CA") {
        let pem = std::fs::read(&path).map_err(|e| WsError::Io(format!("XIVSIM_TLS_CA {path}: {e}")))?;
        for cert in pem_certs(&pem) {
            roots.add(cert).map_err(|e| WsError::Io(format!("XIVSIM_TLS_CA {path}: {e}")))?;
        }
    }
    #[allow(deprecated)] // the "post-quantum" note only; the plain ring suites are what a relay behind Cloudflare speaks
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| WsError::Io(format!("tls: {e}")))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(cfg))
}

/// The certificates of a PEM file (`-----BEGIN CERTIFICATE-----` blocks, base64 DER).
fn pem_certs(pem: &[u8]) -> Vec<rustls::pki_types::CertificateDer<'static>> {
    let text = String::from_utf8_lossy(pem);
    let mut out = Vec::new();
    for block in text.split("-----BEGIN CERTIFICATE-----").skip(1) {
        let Some(body) = block.split("-----END CERTIFICATE-----").next() else { continue };
        let b64: String = body.chars().filter(|c| !c.is_whitespace()).collect();
        if let Some(der) = b64_decode(&b64) {
            out.push(rustls::pki_types::CertificateDer::from(der));
        }
    }
    out
}

fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Plain or TLS byte stream under the WebSocket.
enum Stream {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl Stream {
    fn tcp(&self) -> &TcpStream {
        match self {
            Stream::Plain(t) => t,
            Stream::Tls(t) => &t.sock,
        }
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Stream::Plain(t) => t.read(buf),
            Stream::Tls(t) => t.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Stream::Plain(t) => t.write(buf),
            Stream::Tls(t) => t.write(buf),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Stream::Plain(t) => t.flush(),
            Stream::Tls(t) => t.flush(),
        }
    }
}

/// A one-shot HTTP/1.1 exchange on a fresh connection: `(status, body)` (chunked bodies decoded).
fn http(t: &Target, method: &str, path_and_query: &str) -> Result<(u16, String), WsError> {
    let mut s = t.open()?;
    write!(s, "{method} {}{path_and_query} HTTP/1.1\r\nHost: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", t.prefix, t.authority())?;
    s.flush()?;
    let mut raw = Vec::new();
    let mut buf = [0u8; 2048];
    loop {
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&buf[..n]),
            // a TLS peer that closes without close_notify, or a reset after the body: what was read is the answer
            Err(e) if !raw.is_empty() && matches!(e.kind(), std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::ConnectionReset) => break,
            Err(e) => return Err(e.into()),
        }
    }
    let text = String::from_utf8_lossy(&raw).into_owned();
    let status: u16 = text.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let body = if head.to_ascii_lowercase().contains("transfer-encoding: chunked") { dechunk(body) } else { body.to_string() };
    Ok((status, body.trim().to_string()))
}

/// The answer of [`http_exchange`]: status, header names in lowercase, the body as received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawReply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// One HTTP/1.1 exchange on a fresh connection with headers and a binary body (the appearance cache's native transport,
/// docs/tech/skin-share.md): `server` is the address as for the relay (any spelling), `path` is added after its prefix. A body that
/// stops short of its `content-length` is an `Io` error (the caller retries), never a truncated success.
pub fn http_exchange(server: &str, method: &str, path: &str, headers: &[(String, String)], body: &[u8]) -> Result<RawReply, WsError> {
    http_exchange_limited(server, method, path, headers, body, usize::MAX)
}

/// Like [`http_exchange`], but cap the entire reply (including the HTTP and chunk headers)
/// before buffering it. Small JSON endpoints don't need the space of a binary transfer.
pub fn http_exchange_limited(server: &str, method: &str, path: &str, headers: &[(String, String)], body: &[u8], max_bytes: usize) -> Result<RawReply, WsError> {
    let t = Target::parse(server)?;
    let mut s = t.open()?;
    let mut head = format!("{method} {}{path} HTTP/1.1\r\nHost: {}\r\nContent-Length: {}\r\nConnection: close\r\n", t.prefix, t.authority(), body.len());
    for (k, v) in headers {
        if !k.eq_ignore_ascii_case("content-length") && !k.eq_ignore_ascii_case("host") && !k.contains(['\r', '\n', ':']) && !v.contains(['\r', '\n']) {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes())?;
    s.write_all(body)?;
    s.flush()?;
    let mut raw = Vec::new();
    let mut buf = [0u8; 16384];
    loop {
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) if n > max_bytes - raw.len() => return Err(WsError::Io("HTTP reply too large".into())),
            Ok(n) => raw.extend_from_slice(&buf[..n]),
            Err(e) if !raw.is_empty() && matches!(e.kind(), std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::ConnectionReset) => break,
            Err(e) => return Err(e.into()),
        }
    }
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(|| WsError::Io("no header block in the answer".into()))?;
    let text = String::from_utf8_lossy(&raw[..split]).into_owned();
    let mut lines = text.split("\r\n");
    let status: u16 = lines.next().and_then(|l| l.split_whitespace().nth(1)).and_then(|s| s.parse().ok()).unwrap_or(0);
    let headers: Vec<(String, String)> = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
    let rest = &raw[split + 4..];
    let find = |name: &str| headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
    let body = if find("transfer-encoding").is_some_and(|v| v.to_ascii_lowercase().contains("chunked")) {
        dechunk_bytes(rest)
    } else {
        if let Some(n) = find("content-length").and_then(|v| v.parse::<usize>().ok()) {
            if rest.len() < n {
                return Err(WsError::Io(format!("the body stopped at {} of {n} bytes", rest.len())));
            }
        }
        rest.to_vec()
    };
    Ok(RawReply { status, headers, body })
}

fn dechunk_bytes(mut rest: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(p) = rest.windows(2).position(|w| w == b"\r\n") {
        let Ok(n) = usize::from_str_radix(String::from_utf8_lossy(&rest[..p]).trim().split(';').next().unwrap_or(""), 16) else { break };
        let tail = &rest[p + 2..];
        if n == 0 || tail.len() < n {
            break;
        }
        out.extend_from_slice(&tail[..n]);
        rest = tail[n..].strip_prefix(b"\r\n").unwrap_or(&tail[n..]);
    }
    out
}

fn dechunk(body: &str) -> String {
    let mut out = String::new();
    let mut rest = body;
    while let Some((size, tail)) = rest.split_once("\r\n") {
        let Ok(n) = usize::from_str_radix(size.trim().split(';').next().unwrap_or(""), 16) else { break };
        if n == 0 || tail.len() < n {
            break;
        }
        out.push_str(&tail[..n]);
        rest = tail[n..].trim_start_matches("\r\n");
    }
    out
}

fn refusal(status: u16, body: String) -> WsError {
    if status != 0 && !body.is_empty() && !body.contains('<') && body.len() < 64 {
        WsError::Refused { status, reason: body }
    } else {
        WsError::Protocol(format!("unexpected answer: HTTP {status}"))
    }
}

/// `POST /sessions` on the relay `server` (any spelling): the new session code.
pub fn create_session(server: &str) -> Result<String, WsError> {
    let t = Target::parse(server)?;
    let (status, body) = http(&t, "POST", "/sessions")?;
    if status != 200 {
        return Err(refusal(status, body));
    }
    let key = "\"code\":\"";
    let i = body.find(key).ok_or_else(|| WsError::Protocol("no code in answer".into()))? + key.len();
    let j = body[i..].find('"').ok_or_else(|| WsError::Protocol("bad code".into()))?;
    Ok(body[i..i + j].to_string())
}

/// `GET /sessions/{code}`: what the session is, asked with the code alone (nobody is registered). Refusals come back as
/// `WsError::Refused` with the relay's token (`session_not_found`, `host_absent`, `rate_limited`...).
pub fn fetch_session_info(server: &str, code: &str) -> Result<crate::info::RelayAnswer, WsError> {
    let t = Target::parse(server)?;
    let code: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let (status, body) = http(&t, "GET", &format!("/sessions/{code}"))?;
    if status != 200 {
        return Err(refusal(status, body));
    }
    crate::info::RelayAnswer::parse(&body).ok_or_else(|| WsError::Protocol("bad session info".into()))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Host,
    Guest,
}

pub struct WsTransport {
    sock: WebSocket<Stream>,
    role: Role,
    info: RelayInfo,
    pending: VecDeque<TransportEvent>,
    guests: BTreeSet<PeerId>,
    closed: bool,
    reason: Option<String>,
}

impl WsTransport {
    /// Host end of session `code` (created with [`create_session`]).
    pub fn connect_host(server: &str, code: &str, nick: &str) -> Result<WsTransport, WsError> {
        WsTransport::connect(server, code, nick, Role::Host)
    }

    /// Guest end of session `code`.
    pub fn connect_guest(server: &str, code: &str, nick: &str) -> Result<WsTransport, WsError> {
        WsTransport::connect(server, code, nick, Role::Guest)
    }

    fn connect(server: &str, code: &str, nick: &str, role: Role) -> Result<WsTransport, WsError> {
        let target = Target::parse(server)?;
        let stream = target.open()?;
        let r = if role == Role::Host { "host" } else { "guest" };
        let path = format!("/sessions/{code}/ws?role={r}&nick={}&v={RELAY_PROTOCOL}", pct(nick));
        let url = target.url(&path);
        let (mut sock, _) = tungstenite::client(url.as_str(), stream).map_err(|e| match e {
            tungstenite::HandshakeError::Failure(WsErr::Http(resp)) => {
                let status = resp.status().as_u16();
                let mut reason = resp.body().as_ref().map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
                // a relay that streams its refusal (chunked) leaves the body unread here: ask again without the upgrade
                if reason.trim().is_empty() {
                    if let Ok((_, body)) = http(&target, "GET", &path) {
                        reason = body;
                    }
                }
                WsError::Refused { status, reason: reason.trim().to_string() }
            }
            tungstenite::HandshakeError::Failure(e) => WsError::Io(e.to_string()),
            tungstenite::HandshakeError::Interrupted(_) => WsError::Io("handshake interrupted".into()),
        })?;
        // The relay's first frame is the welcome.
        let info = loop {
            match sock.read().map_err(|e| WsError::Io(e.to_string()))? {
                Message::Text(t) => {
                    let v: serde_json::Value = serde_json::from_str(t.as_str()).map_err(|e| WsError::Protocol(e.to_string()))?;
                    if v["t"] == "welcome" {
                        break RelayInfo {
                            code: v["code"].as_str().unwrap_or(code).to_string(),
                            nick: v["nick"].as_str().unwrap_or(nick).to_string(),
                            peer: v["peer"].as_u64().unwrap_or(0) as PeerId,
                        };
                    }
                }
                Message::Close(_) => return Err(WsError::Protocol("closed before welcome".into())),
                _ => {}
            }
        };
        sock.get_mut().tcp().set_nonblocking(true)?;
        let mut pending = VecDeque::new();
        if role == Role::Guest {
            pending.push_back(TransportEvent::Connected(HOST_PEER));
        }
        Ok(WsTransport { sock, role, info, pending, guests: BTreeSet::new(), closed: false, reason: None })
    }

    pub fn info(&self) -> &RelayInfo {
        &self.info
    }

    /// Guests currently known (host end).
    pub fn guests(&self) -> &BTreeSet<PeerId> {
        &self.guests
    }

    fn write(&mut self, m: Message) -> bool {
        if self.closed {
            return false;
        }
        match self.sock.send(m) {
            Ok(()) => true,
            // queued; the next poll flushes it
            Err(WsErr::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => true,
            Err(_) => {
                self.fail();
                false
            }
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
                self.write(Message::Binary(f.into()));
            }
            Role::Guest => {
                if to != HOST_PEER || self.closed {
                    return Err(TransportError::NotConnected(to));
                }
                self.write(Message::Binary(bytes.into()));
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
                    self.write(Message::Binary(f.into()));
                }
                Ok(())
            }
            Role::Guest => self.send(HOST_PEER, Channel::Reliable, bytes.to_vec()),
        }
    }

    fn poll(&mut self, out: &mut Vec<TransportEvent>) {
        if !self.closed {
            let _ = self.sock.flush();
            loop {
                match self.sock.read() {
                    Ok(Message::Binary(b)) => match self.role {
                        Role::Guest => self.pending.push_back(TransportEvent::Message { from: HOST_PEER, channel: Channel::Reliable, bytes: b.to_vec() }),
                        Role::Host if b.len() >= 4 => {
                            let from = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                            if self.guests.contains(&from) {
                                self.pending.push_back(TransportEvent::Message { from, channel: Channel::Reliable, bytes: b[4..].to_vec() });
                            }
                        }
                        Role::Host => {}
                    },
                    Ok(Message::Text(t)) => self.control(t.as_str()),
                    Ok(Message::Close(frame)) => {
                        if let Some(f) = frame.filter(|f| !f.reason.is_empty() && f.reason != "closed") {
                            self.reason.get_or_insert(f.reason.to_string());
                        }
                        self.fail();
                        break;
                    }
                    Ok(_) => {}
                    Err(WsErr::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => {
                        self.fail();
                        break;
                    }
                }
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
        if self.role == Role::Host {
            self.write(Message::Text(format!("{{\"t\":\"info\",\"info\":{json}}}").into()));
        }
    }
}

impl WsTransport {
    fn drop_peer(&mut self, peer: PeerId, ban: bool) {
        match self.role {
            Role::Host => {
                if self.guests.remove(&peer) {
                    self.write(Message::Text(serde_json::json!({"t": "kick", "peer": peer, "ban": ban}).to_string().into()));
                }
            }
            Role::Guest => {
                if !self.closed {
                    let _ = self.sock.close(None);
                    let _ = self.sock.flush();
                    self.closed = true;
                }
            }
        }
    }
}

impl Drop for WsTransport {
    fn drop(&mut self) {
        if !self.closed {
            let _ = self.sock.close(None);
            let _ = self.sock.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets() {
        let t = Target::parse("ws://127.0.0.1:8787/").unwrap();
        assert_eq!((t.tls, t.host.as_str(), t.port), (false, "127.0.0.1", 8787));
        assert_eq!(t.url("/x"), "ws://127.0.0.1:8787/x");
        let t = Target::parse("wss://relay.example").unwrap();
        assert_eq!((t.tls, t.port), (true, 443));
        assert_eq!(t.url("/x"), "wss://relay.example/x");
        let t = Target::parse("https://r.example:8443/pre/").unwrap();
        assert_eq!((t.port, t.prefix.as_str()), (8443, "/pre"));
        assert_eq!(Target::parse(" 10.0.0.2:9 ").unwrap().authority(), "10.0.0.2:9");
        assert!(Target::parse("host:abc").is_err());
    }

    #[test]
    fn pem() {
        // a 3-byte payload "Man" = TWFu
        assert_eq!(b64_decode("TWFu").unwrap(), b"Man");
        assert_eq!(b64_decode("TWE=").unwrap(), b"Ma");
    }
}
