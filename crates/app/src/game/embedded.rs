//! The public fight packs carried by the program (native; the web keeps its HTTP loading). Rule: a pack found on disk
//! (folder or archive) ALWAYS wins over the embedded one of the same id, whatever its version; the embedded pack is used only
//! when nothing of that id is found (docs/tech/embedded-packs.md). Each is a public archive (`<id>-public.xpk`: logic, no game
//! file, with its base layer inside); the game files come from the installation (`gamedir_source`).

use xivsim_pack::xpk;

static TEA: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/embedded_tea.xpk"));
static DSR: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/embedded_dsr.xpk"));

/// Pseudo-location of the embedded pack `id` (never a real file: the archive is registered under it).
pub fn location(id: &str) -> String {
    format!("embedded/{id}-public.xpk")
}

/// The embedded packs as `(id, bytes)` (an empty one was not available when the program was built: skipped).
fn all() -> impl Iterator<Item = (&'static str, &'static [u8])> {
    [("tea", TEA), ("dsr", DSR)].into_iter().filter(|(_, b)| !b.is_empty())
}

/// Ids of the embedded packs that open, each with its location (registered on the first call).
pub fn locations() -> Vec<(String, String)> {
    all()
        .filter_map(|(id, b)| {
            let loc = location(id);
            xpk::register_bytes(&loc, b).ok().filter(|m| m.id == id).map(|_| (id.to_string(), loc))
        })
        .collect()
}

/// A missing shorthand (tea, packs/tea) or generated sibling location (embedded/tea.xpk)
/// may need a disk or embedded substitute. An existing path is authoritative, even if invalid.
pub fn missing_id(dir: &str) -> Option<String> {
    let d = dir.trim_end_matches(['/', '\\']);
    if !matches!(std::path::Path::new(d).try_exists(), Ok(false)) {
        return None;
    }
    let name = d.rsplit(['/', '\\']).next()?.to_ascii_lowercase();
    let id = name.strip_suffix(".xpk").unwrap_or(&name);
    Some(id.strip_suffix("-public").unwrap_or(id).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_and_existing_paths_are_distinct() {
        assert_eq!(missing_id("no/such/dir/packs/tea").as_deref(), Some("tea"));
        assert_eq!(missing_id("no/such/dir/dsr-public.xpk").as_deref(), Some("dsr"));
        assert!(missing_id(env!("CARGO_MANIFEST_DIR")).is_none());
        for (id, loc) in locations() {
            let pack = crate::game::load::load_native(&loc).expect("mounts");
            assert_eq!(pack.id(), id);
        }
    }

    #[test]
    fn the_pack_on_disk_wins_the_discovery() {
        if locations().len() != 2 {
            return;
        }
        let root = std::env::temp_dir().join(format!("xivsim-embed-{}", std::process::id()));
        let tea = root.join("tea");
        std::fs::create_dir_all(&tea).unwrap();
        std::fs::write(tea.join("pack.toml"), "not a valid pack").unwrap();
        let found = crate::game::load::discover_native(&root.to_string_lossy());
        let _ = std::fs::remove_dir_all(&root);
        // the folder named tea is listed (even broken: the disk answers), and the embedded tea is not added beside it
        assert_eq!(found.iter().filter(|(l, _)| l.ends_with("/tea")).count(), 1);
        assert!(!found.iter().any(|(l, _)| l.starts_with("embedded/tea")));
        assert!(found.iter().any(|(l, r)| l.starts_with("embedded/dsr") && r.is_ok()));
    }
}
