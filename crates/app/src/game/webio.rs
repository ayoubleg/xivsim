//! Browser `fetch` with retries (the web build's one door for game files and archive ranges).
//!
//! A request that fails for a passing reason is asked again after a wait, instead of being given up on: a file that
//! failed once used to become a white placeholder texture for the whole session. Passing reasons: the request did not
//! reach the server (network), 429 (the Worker's per-minute limit on `/files/`, which sends `Retry-After`), and 5xx.
//! Final answers (200/206, 404, 401, 403, 416 ...) are returned at once for the caller to read.

/// Shared with the page's archive reader. The catalog need not exist on a
/// static development server, where packs are still available as folders.
#[cfg(target_arch = "wasm32")]
pub async fn site_pack_list() -> Option<serde_json::Value> {
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(catch, js_name = xivSitePackList)]
        async fn catalog() -> Result<JsValue, JsValue>;
    }
    let text = catalog().await.ok()?.as_string()?;
    serde_json::from_str(&text).ok()
}

#[cfg(target_arch = "wasm32")]
mod installation {
    use wasm_bindgen::prelude::*;

    fn page_value(key: &str) -> Option<JsValue> {
        web_sys::window().and_then(|w| js_sys::Reflect::get(&w, &key.into()).ok())
    }

    /// A page opened on a full site pack may use its public twin in this tab.
    /// The query string itself stays unchanged for reloads and shared links.
    pub fn launch_pack() -> Option<String> {
        page_value("xivLaunchPack")?.as_string()
    }

    pub fn local_combat() -> bool {
        page_value("xivLocalCombat").and_then(|v| v.as_bool()).unwrap_or(false)
    }

    /// Do not start a several-hundred-megabyte download just by opening the board.
    pub fn preview_ready(location: &str) -> bool {
        local_combat() || preview_cached(location).unwrap_or(false)
    }

    pub fn local_audio() -> bool {
        page_value("xivLocalAudio").and_then(|v| v.as_bool()).unwrap_or(false)
    }

    pub fn game_ready() -> bool {
        page_value("xivGameReady").and_then(|v| v.as_bool()).unwrap_or(false)
    }

    pub fn ui_revision() -> usize {
        page_value("xivGameUIRevision").and_then(|v| v.as_f64()).unwrap_or(0.0) as usize
    }

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_name = xivPreviewCached, catch)]
        fn preview_cached(location: &str) -> Result<bool, JsValue>;
        #[wasm_bindgen(js_name = xivReadGame, catch)]
        async fn read_game(path: &str) -> Result<JsValue, JsValue>;
        #[wasm_bindgen(js_name = xivOpenLibrary)]
        pub fn open_library();
        #[wasm_bindgen(js_name = xivOpenGameFiles)]
        pub fn open_game_files();
        #[wasm_bindgen(js_name = xivHasGameUI)]
        pub fn has_ui() -> bool;
        #[wasm_bindgen(js_name = xivLocalAppearance)]
        pub fn appearance() -> Option<String>;
        #[wasm_bindgen(js_name = xivResolveAppearance, catch)]
        async fn resolve(text: &str) -> Result<JsValue, JsValue>;
    }

    pub async fn party_index(text: &[u8]) -> Result<String, String> {
        let text = std::str::from_utf8(text).map_err(|e| e.to_string())?;
        resolve(text).await.map_err(|e| format!("appearance: {e:?}"))?
            .as_string().ok_or_else(|| "no local installation selected".into())
    }

    /// Only game assets may come from the installation. Pack logic, manifests, player
    /// exports and settings must never be looked up in the user's directory.
    pub async fn local_file(path: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(p) = path.strip_prefix("game/").or_else(|| path.rsplit_once("/game/").map(|(_, p)| p)) else { return Ok(None) };
        if !p.contains('/') || p.split('/').any(|part| matches!(part, "" | "." | "..")) {
            return Ok(None);
        }
        let data = read_game(p).await.map_err(|e| format!("local {p}: {e:?}"))?;
        if data.is_null() || data.is_undefined() {
            return Ok(None);
        }
        Ok(Some(js_sys::Uint8Array::from(data).to_vec()))
    }

    /// A missing chunk or a revoked browser permission must not suppress a
    /// usable pack entry. Local-only consumers can use local_file for details.
    pub async fn preferred_file(path: &str) -> Option<Vec<u8>> {
        if !game_ready() {
            return None;
        }
        match local_file(path).await {
            Ok(data) => data,
            Err(error) => {
                bevy::log::warn!("XIVSIM_LOCAL trying the pack after a local read failed: {error}");
                None
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub use installation::{appearance, game_ready, has_ui, launch_pack, local_audio, local_combat, local_file, open_game_files, open_library, party_index, preferred_file, preview_ready, ui_revision};

/// Attempts per request (the first one included).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub const ATTEMPTS: u32 = 5;

/// Longest wait honoured from `Retry-After` (the Worker's window is 60 s).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
const MAX_WAIT_MS: u32 = 61_000;

/// Wait before attempt `attempt + 1` (`attempt` counts from 0) after `status` (0 = the request did not reach the
/// server), or `None` when the answer is final. `retry_after_s` is the `Retry-After` header when there was one.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub fn retry_wait_ms(status: u16, attempt: u32, retry_after_s: Option<u32>) -> Option<u32> {
    let passing = status == 0 || status == 429 || (500..=599).contains(&status) && status != 501;
    if !passing || attempt + 1 >= ATTEMPTS {
        return None;
    }
    let backoff = 500u32 << attempt.min(6); // 0.5, 1, 2, 4 s
    Some(match retry_after_s {
        Some(s) => s.saturating_mul(1000).clamp(backoff, MAX_WAIT_MS),
        None => backoff,
    })
}

/// Sends the request (`range` = the `Range` header), asking again after the waits of [`retry_wait_ms`]. Returns the
/// last response, whatever its status, or the network error of the last attempt.
#[cfg(target_arch = "wasm32")]
pub async fn fetch(url: &str, range: Option<&str>) -> Result<web_sys::Response, String> {
    use wasm_bindgen::JsCast;
    let window = web_sys::window().ok_or("no window")?;
    let mut attempt = 0;
    loop {
        let headers = web_sys::Headers::new().map_err(|e| format!("{url}: {e:?}"))?;
        if let Some(r) = range {
            headers.set("Range", r).map_err(|e| format!("{url}: {e:?}"))?;
        }
        // the private door of the hosted build wants the token the page keeps (see web/index.html)
        if url.contains("/private/") {
            if let Some(t) = window.local_storage().ok().flatten().and_then(|s| s.get_item("xivsim.token").ok().flatten()).filter(|t| !t.is_empty()) {
                headers.set("Authorization", &format!("Bearer {t}")).map_err(|e| format!("{url}: {e:?}"))?;
            }
        }
        let init = web_sys::RequestInit::new();
        init.set_headers(&headers);
        let sent = wasm_bindgen_futures::JsFuture::from(window.fetch_with_str_and_init(url, &init)).await;
        let (status, retry_after, resp) = match sent {
            Ok(r) => {
                let r: web_sys::Response = r.dyn_into().map_err(|_| format!("{url}: not a Response"))?;
                let ra = r.headers().get("Retry-After").ok().flatten().and_then(|h| h.trim().parse::<u32>().ok());
                (r.status(), ra, Ok(r))
            }
            Err(e) => (0, None, Err(format!("{url}: {e:?}"))),
        };
        match retry_wait_ms(status, attempt, retry_after) {
            None => return resp,
            Some(ms) => {
                bevy::log::warn!("XIVSIM_FETCH_RETRY {url}: {} (attempt {} of {ATTEMPTS}), again in {ms} ms", if status == 0 { "network error".to_string() } else { format!("HTTP {status}") }, attempt + 1);
                sleep_ms(ms).await;
                attempt += 1;
            }
        }
    }
}

/// What the page says about the archive downloads it runs (`window.__xpkDl()`, web/xpkstore.js): the pack and its sound are
/// downloaded whole before the fight starts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Dl {
    /// a download (or its check) is running
    pub active: bool,
    /// the last phase of it: the downloaded copy is being checked (SHA-256)
    pub verify: bool,
    pub done: u64,
    pub total: u64,
    /// at least one archive was asked for
    pub any: bool,
    /// every finished archive is kept for the next visit (false: the browser refused or filled its storage, memory only)
    pub persisted: bool,
}

/// Reads the page's download state; nothing running (the default) when the page has none (native, or a page without the store).
#[cfg(target_arch = "wasm32")]
pub fn dl_state() -> Dl {
    use js_sys::Reflect;
    use wasm_bindgen::JsCast;
    let Some(w) = web_sys::window() else { return Dl::default() };
    let Ok(f) = Reflect::get(&w, &"__xpkDl".into()) else { return Dl::default() };
    let Some(f) = f.dyn_ref::<js_sys::Function>() else { return Dl::default() };
    let Ok(o) = f.call0(&w) else { return Dl::default() };
    let num = |k: &str| Reflect::get(&o, &k.into()).ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as u64;
    let phase = Reflect::get(&o, &"phase".into()).ok().and_then(|v| v.as_string()).unwrap_or_default();
    Dl {
        active: phase == "download" || phase == "verify",
        verify: phase == "verify",
        done: num("done"),
        total: num("total"),
        any: phase != "none",
        persisted: Reflect::get(&o, &"persisted".into()).ok().and_then(|v| v.as_bool()).unwrap_or(true),
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn dl_state() -> Dl {
    Dl::default()
}

/// A timer on the page's event loop.
#[cfg(target_arch = "wasm32")]
pub async fn sleep_ms(ms: u32) {
    if let Some(window) = web_sys::window() {
        let p = js_sys::Promise::new(&mut |resolve, _| {
            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms as i32);
        });
        let _ = wasm_bindgen_futures::JsFuture::from(p).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passing_failures_are_retried_with_a_growing_wait() {
        assert_eq!(retry_wait_ms(0, 0, None), Some(500));
        assert_eq!(retry_wait_ms(503, 1, None), Some(1000));
        assert_eq!(retry_wait_ms(429, 2, None), Some(2000));
    }

    #[test]
    fn retry_after_is_honoured_and_bounded() {
        assert_eq!(retry_wait_ms(429, 0, Some(60)), Some(60_000));
        assert_eq!(retry_wait_ms(429, 0, Some(3600)), Some(MAX_WAIT_MS));
        assert_eq!(retry_wait_ms(429, 3, Some(0)), Some(4000), "never shorter than the backoff");
    }

    #[test]
    fn final_answers_and_the_last_attempt_are_not_retried() {
        for s in [200, 206, 304, 401, 403, 404, 416, 501] {
            assert_eq!(retry_wait_ms(s, 0, None), None, "{s}");
        }
        assert_eq!(retry_wait_ms(429, ATTEMPTS - 1, None), None);
    }
}
