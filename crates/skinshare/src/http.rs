//! The HTTP side of [`SkinTransport`], with no network in it: it builds the requests of the Worker's protocol (`cloudflare/src/skinshare.js`,
//! docs/tech/skin-share.md section 3.4) and reads the answers. The bytes travel through a small [`HttpSend`] the app provides (a
//! blocking exchange natively, a `fetch` that answers later in the browser: it says [`SkinError::Pending`] until the answer is there).
//!
//! What it carries: the session `code` and the installation `player` id in every plan; the `grant` of a file, the session, the kind
//! and the `x-skin-player` header on every `PUT`; the bearer `token` and a `Range` on every read. A file served out of a hosted pack
//! comes back with `x-skin-codec` / `x-skin-size`: it is handed to the downloader as it was stored ([`Chunk::codec`]) to be decoded
//! under the manifest's own size. Nothing here keeps a clock: an expired token answers 401 and a fresh plan is asked for.

use crate::hash::Hash;
use crate::kind::BlobKind;
use crate::transport::{Chunk, PlanFile, PlanMode, PlanReply, PlanRequest, SkinError, SkinTransport};
use crate::unpack::Codec;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: &'static str,
    /// `/skin/plan` or `/skin/blob/<sha256>`: the app puts it after the server's address
    pub path: String,
    /// lowercase names
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HttpReply {
    pub status: u16,
    /// lowercase names
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpReply {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

/// One exchange. `Err(Offline)` = the link is down or the body came up short (the caller retries), `Err(Pending)` = the request is
/// in flight, ask again with the same request. A reply with any HTTP status is `Ok`: the status is read here.
pub trait HttpSend {
    fn send(&mut self, req: &HttpRequest) -> Result<HttpReply, SkinError>;
}

#[derive(Serialize)]
struct WirePlan<'a> {
    v: u16,
    code: &'a str,
    player: &'a str,
    mode: PlanMode,
    files: &'a [PlanFile],
    /// the announced type and version (absent for an older program)
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<crate::manifest::KindTag>,
}

#[derive(Deserialize, Default)]
struct WireReply {
    #[serde(default)]
    token: String,
    #[serde(default)]
    have: Vec<Hash>,
    #[serde(default)]
    upload: Vec<Hash>,
    #[serde(default)]
    wait: Vec<Hash>,
    #[serde(default)]
    missing: Vec<Hash>,
    #[serde(default)]
    grants: BTreeMap<String, String>,
}

/// The Worker's error body: `{ "error": "<code>" }`.
fn error_code(body: &[u8]) -> String {
    #[derive(Deserialize)]
    struct E {
        error: String,
    }
    serde_json::from_slice::<E>(body).map(|e| e.error).unwrap_or_default()
}

/// Status and error code of an answer, as the error the transfer machines understand (docs/tech/skin-share.md section 2.5).
pub fn map_error(status: u16, body: &[u8]) -> SkinError {
    let code = error_code(body);
    match (status, code.as_str()) {
        // a 404 that is not the Worker's own JSON error: a relay that has no appearance cache at all (an older relay)
        (404, "skin_disabled") | (404, "") | (403, "no_session") => SkinError::Disabled,
        (404, _) => SkinError::NotFound,
        (403, "banned") => SkinError::Refused("banned".into()),
        (403, _) | (409, _) => SkinError::Refused(code),
        (401, _) => SkinError::Refused("no_token".into()),
        (413, _) => SkinError::TooBig,
        (429, "quota_player") => SkinError::QuotaExceeded("player"),
        (429, "quota_ip") => SkinError::QuotaExceeded("address"),
        (429, "quota_session") => SkinError::QuotaExceeded("session"),
        (429, _) => SkinError::RateLimited,
        (507, _) => SkinError::QuotaFull,
        (400, _) | (415, _) => SkinError::BadType,
        (422, _) => SkinError::BadHash,
        (408, _) => SkinError::Offline,
        (s, _) if s >= 500 => SkinError::Offline,
        _ => SkinError::Malformed,
    }
}

/// `SkinTransport` over HTTP to the Worker.
pub struct HttpSkin<H: HttpSend> {
    http: H,
    code: String,
    player: String,
    token: Option<String>,
    grants: BTreeMap<Hash, String>,
    /// what the plans said about each file (size and kind): the `PUT` header and a refresh of the read token need them
    known: BTreeMap<Hash, (u32, BlobKind)>,
    /// a file served out of a hosted pack comes whole: kept for the next slices (the resume)
    whole: Option<(Hash, Vec<u8>, u64)>,
    /// requests sent / exchanges that failed, for the journal of the app
    pub requests: u32,
}

impl<H: HttpSend> HttpSkin<H> {
    /// `code` = the session code; `player` = the installation id, 16 lowercase hex digits (stable, not authenticated).
    pub fn new(http: H, code: &str, player: &str) -> HttpSkin<H> {
        HttpSkin { http, code: code.to_string(), player: player.to_string(), token: None, grants: BTreeMap::new(), known: BTreeMap::new(), whole: None, requests: 0 }
    }

    pub fn http(&self) -> &H {
        &self.http
    }

    pub fn http_mut(&mut self) -> &mut H {
        &mut self.http
    }

    fn exchange(&mut self, req: &HttpRequest) -> Result<HttpReply, SkinError> {
        self.requests += 1;
        self.http.send(req)
    }

    fn plan_inner(&mut self, req: &PlanRequest) -> Result<(PlanReply, WireReply), SkinError> {
        let body = serde_json::to_vec(&WirePlan { v: req.v, code: &self.code, player: &self.player, mode: req.mode, files: &req.files, kind: req.kind }).map_err(|_| SkinError::Malformed)?;
        let r = self.exchange(&HttpRequest { method: "POST", path: "/skin/plan".into(), headers: vec![("content-type".into(), "application/json".into())], body })?;
        if r.status != 200 {
            return Err(map_error(r.status, &r.body));
        }
        let w: WireReply = serde_json::from_slice(&r.body).map_err(|_| SkinError::Malformed)?;
        for f in &req.files {
            self.known.insert(f.hash, (f.size, f.kind));
        }
        if !w.token.is_empty() {
            self.token = Some(w.token.clone());
        }
        for (h, g) in &w.grants {
            if let Some(h) = Hash::from_hex(h) {
                self.grants.insert(h, g.clone());
            }
        }
        Ok((PlanReply { have: w.have.clone(), upload: w.upload.clone(), wait: w.wait.clone(), missing: w.missing.clone() }, w))
    }

    /// A read token is good for an hour: when it is gone or refused, a plan of one file in `get` mode brings a new one.
    fn refresh_token(&mut self, hash: &Hash) -> Result<(), SkinError> {
        let Some(&(size, kind)) = self.known.get(hash) else { return Err(SkinError::Refused("unknown file".into())) };
        self.token = None;
        self.plan_inner(&PlanRequest { v: crate::FRAME_PROTOCOL, mode: PlanMode::Get, files: vec![PlanFile { hash: *hash, size, kind }], kind: None })?;
        Ok(())
    }
}

fn slice(whole: &[u8], offset: u64, max: usize) -> Vec<u8> {
    let start = (offset as usize).min(whole.len());
    whole[start..start.saturating_add(max).min(whole.len())].to_vec()
}

fn content_range_total(h: &str) -> Option<u64> {
    h.rsplit_once('/')?.1.trim().parse().ok()
}

impl<H: HttpSend> SkinTransport for HttpSkin<H> {
    fn plan(&mut self, req: &PlanRequest) -> Result<PlanReply, SkinError> {
        self.plan_inner(req).map(|(r, _)| r)
    }

    fn put(&mut self, hash: &Hash, bytes: &[u8]) -> Result<(), SkinError> {
        let (Some(grant), Some(&(_, kind))) = (self.grants.get(hash).cloned(), self.known.get(hash)) else {
            return Err(SkinError::Refused("no reservation for this file".into()));
        };
        let headers = vec![
            ("x-skin-grant".into(), grant),
            ("x-skin-session".into(), self.code.clone()),
            ("x-skin-kind".into(), kind.ext().to_string()),
            ("x-skin-player".into(), self.player.clone()),
            ("content-type".into(), "application/octet-stream".into()),
        ];
        let r = self.exchange(&HttpRequest { method: "PUT", path: format!("/skin/blob/{}", hash.hex()), headers, body: bytes.to_vec() })?;
        match r.status {
            200 | 201 => {
                self.grants.remove(hash);
                Ok(())
            }
            s => {
                if s == 403 || s == 409 {
                    self.grants.remove(hash); // the reservation is gone: the next plan grants it anew
                }
                Err(map_error(s, &r.body))
            }
        }
    }

    fn get(&mut self, hash: &Hash, offset: u64, max: usize) -> Result<Chunk, SkinError> {
        if let Some((h, whole, total)) = &self.whole {
            if h == hash {
                return Ok(Chunk::plain(slice(whole, offset, max), *total));
            }
        }
        for attempt in 0..2 {
            if self.token.is_none() {
                self.refresh_token(hash)?;
            }
            let token = self.token.clone().unwrap_or_default();
            let end = offset.saturating_add(max.max(1) as u64 - 1);
            let headers = vec![("authorization".into(), format!("Bearer {token}")), ("range".into(), format!("bytes={offset}-{end}"))];
            let r = self.exchange(&HttpRequest { method: "GET", path: format!("/skin/blob/{}", hash.hex()), headers, body: Vec::new() })?;
            match r.status {
                401 if attempt == 0 => {
                    self.token = None; // expired: one fresh plan, one more try
                    continue;
                }
                206 => {
                    let total = r.header("content-range").and_then(content_range_total).ok_or(SkinError::Malformed)?;
                    return Ok(Chunk::plain(r.body, total));
                }
                200 => {
                    // a file of a hosted pack (whole, as stored) or an answer that ignored the range: the whole file is here
                    let codec = match r.header("x-skin-codec") {
                        Some(c) => Some(Codec::parse(c).ok_or(SkinError::Malformed)?),
                        None => None,
                    };
                    let announced: Option<u64> = r.header("x-skin-size").and_then(|s| s.trim().parse().ok());
                    return match codec {
                        Some(Codec::Zstd) => Ok(Chunk { bytes: r.body, total: announced.ok_or(SkinError::Malformed)?, codec: Codec::Zstd }),
                        _ => {
                            let total = announced.unwrap_or(r.body.len() as u64);
                            let out = Chunk::plain(slice(&r.body, offset, max), total);
                            self.whole = Some((*hash, r.body, total));
                            Ok(out)
                        }
                    };
                }
                s => return Err(map_error(s, &r.body)),
            }
        }
        Err(SkinError::Refused("no_token".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_of_the_worker_become_the_errors_of_the_machines() {
        let j = |s: &str| format!(r#"{{"error":"{s}"}}"#).into_bytes();
        assert_eq!(map_error(404, &j("skin_disabled")), SkinError::Disabled);
        assert_eq!(map_error(403, &j("no_session")), SkinError::Disabled);
        assert_eq!(map_error(404, &j("gone")), SkinError::NotFound);
        assert_eq!(map_error(404, b"not found"), SkinError::Disabled, "a server that has no cache at all");
        assert_eq!(map_error(413, &j("too_big")), SkinError::TooBig);
        assert_eq!(map_error(429, &j("quota_player")), SkinError::QuotaExceeded("player"));
        assert_eq!(map_error(429, &j("rate_limited")), SkinError::RateLimited);
        assert_eq!(map_error(507, &j("quota_full")), SkinError::QuotaFull);
        assert_eq!(map_error(415, &j("bad_type")), SkinError::BadType);
        assert_eq!(map_error(422, &j("hash_mismatch")), SkinError::BadHash);
        assert_eq!(map_error(408, &j("incomplete")), SkinError::Offline);
        assert_eq!(map_error(502, b""), SkinError::Offline);
        assert!(matches!(map_error(403, &j("banned")), SkinError::Refused(_)));
    }
}
