//! The bytes of the appearance cache's HTTP transport (`xivsim_skinshare::http::HttpSkin` builds and reads the requests): a blocking
//! exchange natively (it runs on a worker thread), the browser's `fetch` in the page (it answers later: the exchange says `Pending`
//! until the answer is there, and the transfer machine asks again with the same request).

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

use xivsim_skinshare::http::{HttpReply, HttpRequest, HttpSend};
use xivsim_skinshare::{Chunk, Hash, PlanReply, PlanRequest, SkinError, SkinTransport};

/// The address of the cache server for a session on the relay `relay`: the same server (the Worker serves both), unless
/// `XIVSIM_SKIN_SERVER` names another (tests against a local cache). Natively any spelling of the relay works; in the page the
/// address is an `http(s)://` one.
pub fn server_of(relay: &str) -> String {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(s) = std::env::var("XIVSIM_SKIN_SERVER").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        return s;
    }
    let r = relay.trim().trim_end_matches('/');
    let r = r.strip_prefix("wss://").map_or_else(|| r.to_string(), |x| format!("https://{x}"));
    r.strip_prefix("ws://").map_or(r.clone(), |x| format!("http://{x}"))
}

#[cfg(not(target_arch = "wasm32"))]
pub struct NativeHttp {
    pub server: String,
}

#[cfg(not(target_arch = "wasm32"))]
impl HttpSend for NativeHttp {
    fn send(&mut self, req: &HttpRequest) -> Result<HttpReply, SkinError> {
        match xivsim_session::ws::http_exchange(&self.server, req.method, &req.path, &req.headers, &req.body) {
            Ok(r) => Ok(HttpReply { status: r.status, headers: r.headers, body: r.body }),
            Err(_) => Err(SkinError::Offline),
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub use web::WebHttp;

#[cfg(target_arch = "wasm32")]
mod web {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;
    use wasm_bindgen::JsCast;

    type Slot = Option<Result<HttpReply, SkinError>>;

    /// `fetch` from the page: one request in flight per distinct request (method, address, range, body length and start); the answer is
    /// kept until the same request asks for it.
    pub struct WebHttp {
        pub base: String,
        pending: Arc<Mutex<HashMap<String, Slot>>>,
    }

    impl WebHttp {
        pub fn new(base: String) -> WebHttp {
            WebHttp { base: base.trim_end_matches('/').to_string(), pending: Arc::default() }
        }
    }

    fn key(req: &HttpRequest) -> String {
        let head: u64 = req.body.iter().take(256).fold(0xcbf29ce484222325, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3));
        format!("{} {} {} {} {head:x}", req.method, req.path, req.header("range").unwrap_or(""), req.body.len())
    }

    async fn fetch(url: String, req: HttpRequest) -> Result<HttpReply, SkinError> {
        let window = web_sys::window().ok_or(SkinError::Offline)?;
        let headers = web_sys::Headers::new().map_err(|_| SkinError::Offline)?;
        for (k, v) in &req.headers {
            headers.set(k, v).map_err(|_| SkinError::Offline)?;
        }
        let init = web_sys::RequestInit::new();
        init.set_method(req.method);
        init.set_headers(&headers);
        if !req.body.is_empty() {
            let body = js_sys::Uint8Array::from(req.body.as_slice());
            init.set_body(&body);
        }
        let resp = wasm_bindgen_futures::JsFuture::from(window.fetch_with_str_and_init(&url, &init)).await.map_err(|_| SkinError::Offline)?;
        let resp: web_sys::Response = resp.dyn_into().map_err(|_| SkinError::Malformed)?;
        let mut out = Vec::new();
        let names = ["content-range", "x-skin-codec", "x-skin-size", "retry-after"];
        for n in names {
            if let Ok(Some(v)) = resp.headers().get(n) {
                out.push((n.to_string(), v));
            }
        }
        let buf = wasm_bindgen_futures::JsFuture::from(resp.array_buffer().map_err(|_| SkinError::Offline)?).await.map_err(|_| SkinError::Offline)?;
        Ok(HttpReply { status: resp.status(), headers: out, body: js_sys::Uint8Array::new(&buf).to_vec() })
    }

    impl HttpSend for WebHttp {
        fn send(&mut self, req: &HttpRequest) -> Result<HttpReply, SkinError> {
            let k = key(req);
            let mut map = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            match map.get(&k) {
                Some(Some(_)) => return map.remove(&k).flatten().expect("checked"),
                Some(None) => return Err(SkinError::Pending),
                None => {}
            }
            map.insert(k.clone(), None);
            let (url, req, pending) = (format!("{}{}", self.base, req.path), req.clone(), self.pending.clone());
            wasm_bindgen_futures::spawn_local(async move {
                let r = fetch(url, req).await;
                pending.lock().unwrap_or_else(|e| e.into_inner()).insert(k, Some(r));
            });
            Err(SkinError::Pending)
        }
    }
}

/// What a transfer did on the wire, for the journal and the counts of the proof.
#[derive(Default)]
pub struct Counts {
    pub plans: AtomicU32,
    pub puts: AtomicU32,
    pub put_bytes: AtomicU64,
    pub gets: AtomicU32,
    pub get_bytes: AtomicU64,
}

/// A transport that counts what goes through it.
pub struct Counted<T: SkinTransport> {
    pub inner: T,
    pub counts: Arc<Counts>,
}

impl<T: SkinTransport> SkinTransport for Counted<T> {
    fn plan(&mut self, req: &PlanRequest) -> Result<PlanReply, SkinError> {
        self.counts.plans.fetch_add(1, Ordering::Relaxed);
        self.inner.plan(req)
    }
    fn put(&mut self, hash: &Hash, bytes: &[u8]) -> Result<(), SkinError> {
        let r = self.inner.put(hash, bytes);
        if r.is_ok() {
            self.counts.puts.fetch_add(1, Ordering::Relaxed);
            self.counts.put_bytes.fetch_add(bytes.len() as u64, Ordering::Relaxed);
        }
        r
    }
    fn get(&mut self, hash: &Hash, offset: u64, max: usize) -> Result<Chunk, SkinError> {
        let r = self.inner.get(hash, offset, max);
        if let Ok(c) = &r {
            self.counts.gets.fetch_add(1, Ordering::Relaxed);
            self.counts.get_bytes.fetch_add(c.bytes.len() as u64, Ordering::Relaxed);
        }
        r
    }
}
