//! Raw pack files for the model loader: the fight layer first, then its base (03 §4). Native: the folders on disk;
//! web: HTTP next to the page (the pack folders are served as they are; nothing is converted or cached).

use bevy::tasks::BoxedFuture;
use xivsim_render::model::load::FileReader;

/// Folder (native) or URL prefix (web) of the fight pack and of its base, in lookup order.
/// An `.xpk` location gives virtual roots (`<archive>#xpk/fight`, `#xpk/common`), see `xivsim_pack::xpk`.
pub fn layer_roots(fight: &str, base_id: Option<&str>) -> Vec<String> {
    xivsim_pack::xpk::layer_roots(fight, base_id)
}

#[cfg(not(target_arch = "wasm32"))]
pub struct PackReader {
    pub roots: Vec<String>,
}

#[cfg(not(target_arch = "wasm32"))]
impl FileReader for PackReader {
    fn read(&self, path: &str) -> BoxedFuture<'static, Result<Vec<u8>, String>> {
        // string paths: a root may be a virtual one inside an archive (`xpk::read_file` reads both kinds)
        let candidates: Vec<String> = self.roots.iter().map(|r| format!("{r}/{}", path.trim_start_matches('/'))).collect();
        let path = path.to_string();
        Box::pin(async move {
            for c in &candidates {
                match xivsim_pack::xpk::read_file(c) {
                    Ok(b) => return Ok(b),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(e) => return Err(format!("{c}: {e}")),
                }
            }
            Err(format!("{path}: not found in {} pack layer(s)", candidates.len()))
        })
    }
}

#[cfg(target_arch = "wasm32")]
pub struct PackReader {
    pub roots: Vec<String>,
}

#[cfg(target_arch = "wasm32")]
async fn fetch(url: &str) -> Result<Option<Vec<u8>>, String> {
    use wasm_bindgen::JsCast;
    // inside an .xpk opened over Range requests
    if let Some(r) = xivsim_pack::xpk_remote::read_virtual(url).await {
        return r;
    }
    let window = web_sys::window().ok_or("no window")?;
    let resp = wasm_bindgen_futures::JsFuture::from(window.fetch_with_str(url)).await.map_err(|e| format!("{url}: {e:?}"))?;
    let resp: web_sys::Response = resp.dyn_into().map_err(|_| format!("{url}: not a Response"))?;
    if resp.status() == 404 {
        return Ok(None);
    }
    if !resp.ok() {
        return Err(format!("{url}: HTTP {}", resp.status()));
    }
    let buf = wasm_bindgen_futures::JsFuture::from(resp.array_buffer().map_err(|e| format!("{url}: {e:?}"))?)
        .await
        .map_err(|e| format!("{url}: {e:?}"))?;
    Ok(Some(js_sys::Uint8Array::new(&buf).to_vec()))
}

#[cfg(target_arch = "wasm32")]
impl FileReader for PackReader {
    fn read(&self, path: &str) -> BoxedFuture<'static, Result<Vec<u8>, String>> {
        let urls: Vec<String> = self.roots.iter().map(|r| format!("{r}/{path}")).collect();
        let path = path.to_string();
        Box::pin(async move {
            for u in &urls {
                if let Some(b) = fetch(u).await? {
                    return Ok(b);
                }
            }
            Err(format!("{path}: HTTP 404 in {} pack layer(s)", urls.len()))
        })
    }
}
