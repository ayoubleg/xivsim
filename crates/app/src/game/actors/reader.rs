//! Raw pack files for the model loader: the fight layer first, then its base (03 §4). Native: the folders on disk;
//! web: HTTP next to the page (the pack folders are served as they are; nothing is converted or cached).

use bevy::tasks::BoxedFuture;
use std::sync::{Arc, Weak};
use xivsim_render::model::load::{FileReader, TexMemo};

/// Only the scene owns the results. A slow worker must not keep the other
/// workers' decoded meshes or animations alive after a reset.
pub(super) struct SceneReader<T> {
    source: Arc<dyn FileReader>,
    pub inbox: Weak<T>,
}

impl<T> SceneReader<T> {
    pub fn new(source: Arc<dyn FileReader>, inbox: &Arc<T>) -> Self {
        Self { source, inbox: Arc::downgrade(inbox) }
    }

    pub fn cancelled(&self) -> bool {
        self.inbox.strong_count() == 0
    }
}

impl<T: Send + Sync + 'static> FileReader for SceneReader<T> {
    fn read(&self, path: &str) -> BoxedFuture<'static, Result<Vec<u8>, String>> {
        if self.cancelled() {
            return Box::pin(async { Err("scene unloaded".into()) });
        }
        self.source.read(path)
    }

    fn memo(&self) -> Option<&TexMemo> {
        self.source.memo()
    }
}

#[test]
fn scene_memory_drops_completed_results_while_a_worker_is_still_running() {
    struct Source;
    impl FileReader for Source {
        fn read(&self, _: &str) -> BoxedFuture<'static, Result<Vec<u8>, String>> {
            panic!("a cancelled loader must not start another read");
        }
    }
    let result = Arc::new(vec![1u8; 1024]);
    let alive = Arc::downgrade(&result);
    let queue = Arc::new(vec![result]);
    let worker = SceneReader::new(Arc::new(Source), &queue);
    assert!(!worker.cancelled());
    drop(queue);
    assert!(alive.upgrade().is_none());
    assert!(worker.inbox.upgrade().is_none());
    assert!(bevy::tasks::block_on(worker.read("old.tex")).is_err());
}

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
    // inside an .xpk opened over Range requests
    if let Some(r) = xivsim_pack::xpk_remote::read_virtual(url).await {
        return r;
    }
    let resp = crate::game::webio::fetch(url, None).await?;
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
            if let Some(b) = crate::game::webio::preferred_file(&path).await {
                return Ok(b);
            }
            for u in &urls {
                if let Some(b) = fetch(u).await? {
                    return Ok(b);
                }
            }
            Err(format!("{path}: HTTP 404 in {} pack layer(s)", urls.len()))
        })
    }
}

/// A custom figure uses only the installation selected in this tab. The worker returns its
/// description, never an address or an arbitrary reader supplied by a session.
#[cfg(target_arch = "wasm32")]
pub fn local_appearance(mut models: bevy::prelude::ResMut<super::Models>, mut checked: bevy::prelude::Local<bool>) {
    if *checked {
        return;
    }
    *checked = true;
    let Some(text) = crate::game::webio::appearance() else { return };
    match toml::from_str(&text) {
        Ok(root) => {
            models.local = Some(super::LocalFigure {
                reader: std::sync::Arc::new(PackReader { roots: Vec::new() }),
                index: Some(Ok(super::index::GameIndex::from_root(root))),
            });
        }
        Err(e) => bevy::log::warn!("XIVSIM_LOCAL_LOOK invalid web character: {e}"),
    }
}
