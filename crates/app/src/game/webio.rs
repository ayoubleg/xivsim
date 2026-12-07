//! Browser `fetch` with retries (the web build's one door for game files and archive ranges).
//!
//! A request that fails for a passing reason is asked again after a wait, instead of being given up on: a file that
//! failed once used to become a white placeholder texture for the whole session. Passing reasons: the request did not
//! reach the server (network), 429 (the Worker's per-minute limit on `/files/`, which sends `Retry-After`), and 5xx.
//! Final answers (200/206, 404, 401, 403, 416 ...) are returned at once for the caller to read.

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
