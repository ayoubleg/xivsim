//! `xivsim-cli pack skin-index`: the table hash -> location of every character file of an `.xpk`, for the skin-sharing Worker
//! (docs/tech/skin-share.md section 4). Made from the archive's own central directory: nothing about the format changes.

use std::path::Path;

use xivsim_pack::xpk::Archive;
use xivsim_skinshare::packindex::{game_path_of_entry, Location, PackIndex};
use xivsim_skinshare::Hash;

/// Index of every `game/chara/**` file the archive holds (aliases included: they read the bytes of their stored entry).
pub fn index_of(a: &Archive) -> Result<PackIndex, String> {
    let archive = Hash::of(a.meta.content_hash.as_bytes()).hex();
    let mut index = PackIndex::new(&a.meta.id, &a.meta.version, &archive);
    let mut names: Vec<(String, usize)> = a.dir.names().map(|(n, i)| (n.to_string(), i)).collect();
    names.sort();
    for (name, stored) in names {
        let Some(game) = game_path_of_entry(&name) else { continue };
        if !xivsim_skinshare::valid_path(game) {
            continue;
        }
        let e = &a.dir.entries[stored];
        let bytes = a.read(&e.name)?; // decompressed and CRC-checked
        index.add(game, &Hash::of(&bytes), Location { offset: e.data_start(), stored: e.csize, size: e.size, method: e.method });
    }
    Ok(index)
}

/// Writes the index of `xpk` to `out`; returns the number of files indexed.
pub fn write(xpk: &Path, out: &Path) -> Result<usize, String> {
    let a = Archive::open_path(xpk)?;
    let i = index_of(&a)?;
    if let Some(p) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    std::fs::write(out, i.to_json()).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(i.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_pack::xpk_build::{build_pack, BuildOptions};

    #[test]
    fn the_index_locates_each_character_file_inside_the_archive() {
        let dir = std::env::temp_dir().join(format!("xivsim-skinindex-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let pack = dir.join("chara_t");
        std::fs::create_dir_all(pack.join("game/chara/human")).unwrap();
        std::fs::create_dir_all(pack.join("game/exd")).unwrap();
        std::fs::write(pack.join("pack.toml"), "format = 1\n\n[pack]\nid = \"chara_t\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\nkind = \"chara\"\n").unwrap();
        let model: Vec<u8> = (0..5000u32).flat_map(|i| (i % 7) as u8..=(i % 7) as u8).collect();
        std::fs::write(pack.join("game/chara/human/a.mdl"), &model).unwrap();
        std::fs::write(pack.join("game/chara/human/b.mdl"), &model).unwrap(); // same bytes: stored once (alias)
        std::fs::write(pack.join("game/exd/item.exd"), b"not a skin file").unwrap();
        let out = dir.join("t.xpk");
        let r = build_pack(&pack, &out, &BuildOptions { threads: 1, ..Default::default() });
        let built = r.is_ok();
        let res = (|| {
            r?;
            let a = Archive::open_path(&out)?;
            let i = index_of(&a)?;
            assert_eq!(i.len(), 1, "one distinct character file; the exd is not a skin file");
            let loc = *i.get(&Hash::of(&model)).expect("the model is indexed");
            // a ranged read of the object returns the stored bytes; the client decompresses them
            let all = std::fs::read(&out).map_err(|e| e.to_string())?;
            let part = &all[loc.offset as usize..(loc.offset + loc.stored) as usize];
            let entry = a.dir.get("fight/game/chara/human/a.mdl").ok_or("entry")?;
            let bytes = if loc.is_stored() { part.to_vec() } else { xivsim_pack::xpk::decode_entry(entry, part)? };
            assert_eq!(bytes.len() as u64, loc.size);
            assert_eq!(Hash::of(&bytes), Hash::of(&model));
            Ok::<(), String>(())
        })();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(built, "the test pack builds");
        res.unwrap();
    }
}
