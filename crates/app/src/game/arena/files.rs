//! Game files of the mounted pack for the level loader (`xivsim_render::bg::GameFiles`): `<layer>/game/<game path>`,
//! the fight layer first, then its base (03 §4; the base folder is the sibling named by `pack.toml` `[pack].base`,
//! the rule of `xivsim_pack::mount_dir` and `remote::download_pack`). Native: the folders (std::fs, compiled out on
//! wasm32); web: `fetch` relative to the page (the same URLs the dev server serves). Nothing is cached on disk.

use bevy::tasks::BoxedFuture;
use xivsim_render::bg::GameFiles;

pub struct PackGameFiles {
    /// layer folders, fight first (`packs/tea`, `packs/common`; web: `../packs/tea`, ...)
    roots: Vec<String>,
}

impl PackGameFiles {
    pub fn new(pack_dir: &str, base_id: Option<&str>) -> PackGameFiles {
        PackGameFiles { roots: xivsim_pack::xpk::layer_roots(pack_dir, base_id) }
    }
}

fn clean(game_path: &str) -> Option<String> {
    let p = game_path.replace('\\', "/").trim_start_matches('/').to_ascii_lowercase();
    // game paths never leave the game folder
    (!p.is_empty() && !p.split('/').any(|c| c == "..")).then_some(p)
}

#[cfg(not(target_arch = "wasm32"))]
impl GameFiles for PackGameFiles {
    fn read(&self, game_path: &str) -> BoxedFuture<'static, Result<Vec<u8>, String>> {
        let roots = self.roots.clone();
        let p = clean(game_path);
        Box::pin(async move {
            let Some(p) = p else { return Err("invalid game path".to_string()) };
            for r in &roots {
                // a string path: the root may be a virtual one inside an .xpk (`xpk::read_file` reads both kinds)
                let f = format!("{r}/game/{p}");
                match xivsim_pack::xpk::read_file(&f) {
                    Ok(b) => return Ok(b),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(e) => return Err(format!("{f}: {e}")),
                }
            }
            Err(format!("{p}: not in the pack ({})", roots.join(", ")))
        })
    }
}

#[cfg(target_arch = "wasm32")]
impl GameFiles for PackGameFiles {
    fn read(&self, game_path: &str) -> BoxedFuture<'static, Result<Vec<u8>, String>> {
        use xivsim_pack::remote::Fetch;
        let roots = self.roots.clone();
        let p = clean(game_path);
        Box::pin(async move {
            let Some(p) = p else { return Err("invalid game path".to_string()) };
            let mut last = String::new();
            for r in &roots {
                let url = format!("{r}/game/{p}");
                match super::super::load::WebFetch.fetch(&url).await {
                    Ok(b) => return Ok(b),
                    Err(e) => last = e,
                }
            }
            Err(format!("{p}: {last}"))
        })
    }
}

// The reader is shared with the loading task.
#[cfg(not(target_arch = "wasm32"))]
const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<PackGameFiles>();
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_is_the_sibling_folder() {
        let roots = |d: &str| PackGameFiles::new(d, Some("common")).roots;
        assert_eq!(roots("packs/tea"), ["packs/tea", "packs/common"]);
        assert_eq!(roots("../packs/tea/"), ["../packs/tea", "../packs/common"]);
        assert_eq!(roots("tea"), ["tea", "./common"]);
        // an archive: two virtual roots inside it
        assert_eq!(roots("dist/tea.xpk"), ["dist/tea.xpk#xpk/fight", "dist/tea.xpk#xpk/common"]);
        assert_eq!(clean("\\BG/a.mdl").as_deref(), Some("bg/a.mdl"));
        assert_eq!(clean("bg/../x"), None);
    }
}
