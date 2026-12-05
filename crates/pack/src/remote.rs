//! Pack files over HTTP (browser build, 03 §8 "Navigateur"): the list of logic files of a layer comes from the
//! `manifest.json` written by `xivsim-cli pack manifest` (paths + SHA-256 + size) and served next to the pack; every
//! listed file is downloaded, checked, and held in a [`MemorySource`] that [`crate::mount`] mounts like a folder.
//!
//! The transport is behind the small [`Fetch`] trait (the app implements it with the browser's `fetch`; tests with a
//! map), so this module has no browser dependency. Game files (`game/**`, except `game/index.toml`) and player exports
//! are never listed by the manifest (`is_logic_path`), so they are never downloaded here.

use std::future::Future;
use std::pin::Pin;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::source::{MemorySource, PackPath};
use crate::{Diagnostic, Pack};

/// Name of the file list of a layer (written by `xivsim-cli pack manifest`).
pub const MANIFEST: &str = "manifest.json";

/// Boxed future of one download.
pub type FetchFuture<'a> = Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + 'a>>;

/// Reads one file by URL path relative to the packs root (e.g. `tea/manifest.json`, `common/pack.toml`).
pub trait Fetch {
    fn fetch<'a>(&'a self, path: &'a str) -> FetchFuture<'a>;
}

#[derive(Debug, Deserialize)]
struct ManifestFile {
    format: u32,
    pack: String,
    #[serde(default)]
    base: Option<String>,
    files: Vec<ManifestEntry>,
}

#[derive(Debug, Deserialize)]
struct ManifestEntry {
    path: String,
    sha256: String,
    size: u64,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn join(dir: &str, rest: &str) -> String {
    let d = dir.trim_end_matches('/');
    if d.is_empty() {
        rest.to_string()
    } else {
        format!("{d}/{rest}")
    }
}

/// Folder of the base layer: the sibling of `dir` named `base` (same rule as `mount_dir`).
fn sibling(dir: &str, base: &str) -> String {
    let d = dir.trim_end_matches('/');
    match d.rfind('/') {
        Some(i) => format!("{}/{base}", &d[..i]),
        None => base.to_string(),
    }
}

/// Downloads one layer: its manifest, then every listed logic file (size and SHA-256 checked).
/// Returns the layer and the base id its manifest names.
pub async fn download_layer(f: &dyn Fetch, dir: &str) -> Result<(MemorySource, Option<String>), String> {
    let mpath = join(dir, MANIFEST);
    let bytes = f.fetch(&mpath).await?;
    let m: ManifestFile = serde_json::from_slice(&bytes).map_err(|e| format!("{mpath}: {e}"))?;
    if m.format != 1 {
        return Err(format!("{mpath}: manifest format {} is not supported (known: 1)", m.format));
    }
    let mut src = MemorySource::new(m.pack.clone());
    for e in &m.files {
        // the manifest of a previous `pack manifest` run lists itself with its old digest: never part of the pack
        if e.path == MANIFEST {
            continue;
        }
        let p = PackPath::new(&e.path).ok_or_else(|| format!("{mpath}: invalid path {:?}", e.path))?;
        if !crate::is_logic_path(&p) {
            return Err(format!("{mpath}: {p} is not a logic file (game files are never downloaded)"));
        }
        let url = join(dir, p.as_str());
        let body = f.fetch(&url).await?;
        if body.len() as u64 != e.size {
            return Err(format!("{url}: {} bytes, the manifest says {}", body.len(), e.size));
        }
        let got = hex(&Sha256::digest(&body));
        if !got.eq_ignore_ascii_case(&e.sha256) {
            return Err(format!("{url}: SHA-256 {got} differs from the manifest ({})", e.sha256));
        }
        src.files.insert(p, body);
    }
    Ok((src, m.base))
}

/// A fight layer and its base, downloaded.
pub struct Downloaded {
    pub fight: MemorySource,
    pub base: Option<MemorySource>,
}

impl Downloaded {
    /// Mounts the downloaded layers (same checks as a folder).
    pub fn mount(&self) -> Result<Pack, Vec<Diagnostic>> {
        crate::mount(self.base.as_ref().map(|b| b as &dyn crate::PackSource), &self.fight)
    }
}

/// Downloads the pack at `dir` (URL path relative to the packs root, e.g. `packs/tea`) and, when its manifest names a
/// base, the sibling folder of that name.
pub async fn download_pack(f: &dyn Fetch, dir: &str) -> Result<Downloaded, String> {
    let (fight, base_id) = download_layer(f, dir).await?;
    let base = match base_id {
        Some(b) => Some(download_layer(f, &sibling(dir, &b)).await?.0),
        None => None,
    };
    Ok(Downloaded { fight, base })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

    struct MapFetch(BTreeMap<String, Vec<u8>>);

    impl Fetch for MapFetch {
        fn fetch<'a>(&'a self, path: &'a str) -> FetchFuture<'a> {
            let r = self.0.get(path).cloned().ok_or_else(|| format!("{path}: HTTP 404"));
            Box::pin(async move { r })
        }
    }

    /// The futures of MapFetch are ready at once: one poll with a no-op waker drives them.
    fn block_on<F: Future>(f: F) -> F::Output {
        fn noop(_: *const ()) {}
        fn clone(p: *const ()) -> RawWaker {
            RawWaker::new(p, &VTABLE)
        }
        static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, noop, noop, noop);
        let waker = unsafe { Waker::from_raw(RawWaker::new(std::ptr::null(), &VTABLE)) };
        let mut cx = Context::from_waker(&waker);
        let mut f = std::pin::pin!(f);
        match f.as_mut().poll(&mut cx) {
            Poll::Ready(v) => v,
            Poll::Pending => panic!("pending"),
        }
    }

    fn manifest(pack: &str, base: Option<&str>, files: &[(&str, &[u8])]) -> Vec<u8> {
        let list: Vec<serde_json::Value> = files
            .iter()
            .map(|(p, b)| serde_json::json!({"path": p, "sha256": hex(&Sha256::digest(b)), "size": b.len()}))
            .collect();
        serde_json::to_vec(&serde_json::json!({"format": 1, "pack": pack, "version": "0.1.0", "base": base,
            "logic_hash": "", "files": list}))
        .unwrap()
    }

    #[test]
    fn downloads_both_layers_and_checks_digests() {
        let fight: &[(&str, &[u8])] = &[("pack.toml", b"format = 1\n"), ("phases/p1/boss.rhai", b"fn a() {}\n")];
        let base: &[(&str, &[u8])] = &[("pack.toml", b"format = 1\n# base\n")];
        let mut m = BTreeMap::new();
        m.insert("packs/tea/manifest.json".to_string(), manifest("tea", Some("common"), fight));
        for (p, b) in fight {
            m.insert(format!("packs/tea/{p}"), b.to_vec());
        }
        m.insert("packs/common/manifest.json".to_string(), manifest("common", None, base));
        m.insert("packs/common/pack.toml".to_string(), base[0].1.to_vec());
        let d = block_on(download_pack(&MapFetch(m.clone()), "packs/tea")).unwrap();
        assert_eq!(d.fight.id, "tea");
        assert_eq!(d.fight.files.len(), 2);
        assert_eq!(d.base.as_ref().unwrap().id, "common");
        assert_eq!(d.base.as_ref().unwrap().files.len(), 1);

        // a changed file is refused
        m.insert("packs/tea/phases/p1/boss.rhai".to_string(), b"fn b() {}\n".to_vec());
        let e = block_on(download_pack(&MapFetch(m), "packs/tea")).err().unwrap();
        assert!(e.contains("SHA-256") || e.contains("bytes"), "{e}");
    }

    #[test]
    fn game_files_are_refused() {
        let files: &[(&str, &[u8])] = &[("game/vfx/a.avfx", b"x")];
        let mut m = BTreeMap::new();
        m.insert("tea/manifest.json".to_string(), manifest("tea", None, files));
        m.insert("tea/game/vfx/a.avfx".to_string(), b"x".to_vec());
        let e = block_on(download_layer(&MapFetch(m), "tea")).err().unwrap();
        assert!(e.contains("not a logic file"), "{e}");
    }

    #[test]
    fn base_is_the_sibling_folder() {
        assert_eq!(sibling("packs/tea", "common"), "packs/common");
        assert_eq!(sibling("tea", "common"), "common");
        assert_eq!(sibling("../packs/tea/", "common"), "../packs/common");
    }
}
