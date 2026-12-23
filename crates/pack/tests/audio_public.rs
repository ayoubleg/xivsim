//! The sound index in a public archive (docs/tech/embedded-packs.md): lists only, never a `.scd`; the sounds come from the installed
//! game; a full audio pack on disk wins; an older public archive without the index has no sound and no error. One test: the
//! fallback is installed once per process.
#![cfg(feature = "build")]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use xivsim_pack::fallback::{self, GameFallback};
use xivsim_pack::xpk::{self, Archive};
use xivsim_pack::xpk_build::{build_pack, BuildOptions};

struct Game;

impl GameFallback for Game {
    fn read(&self, p: &str) -> Option<Vec<u8>> {
        (p == "sound/vfx/a.scd").then(|| b"from the game".to_vec())
    }
    fn exists(&self, p: &str) -> bool {
        p == "sound/vfx/a.scd"
    }
}

const MANIFEST: &str = "format = 1\n[pack]\nid = \"fight-audio\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\nkind = \"audio\"\nfor = \"fight\"\n";
const INDEX: &str = "format = 1\nfor = \"fight\"\n\n[[file]]\npath = \"sound/vfx/a.scd\"\nsize = 4\nvia = [\"tmb\"]\n\n[[file]]\npath = \"sound/vfx/b.scd\"\nsize = 4\nvia = [\"tmb\"]\n\n[[tmb]]\npath = \"chara/action/x.tmb\"\n\n[[tmb.c063]]\ndelay = 12\nscd = \"sound/vfx/a.scd\"\nraw_u32_28 = 1\n";

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() {
            copy_tree(&src, &dst);
        } else {
            std::fs::copy(&src, &dst).unwrap();
        }
    }
}

struct Cleanup(PathBuf);
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_public_archive_carries_the_sound_index_and_the_game_serves_the_sound() {
    let root = std::env::temp_dir().join(format!("xivsim-xpk-audio-public-{}", std::process::id()));
    let _clean = Cleanup(root.clone());
    let _ = std::fs::remove_dir_all(&root);
    let fx = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let packs = root.join("packs");
    copy_tree(&fx.join("fight"), &packs.join("fight"));
    copy_tree(&fx.join("common"), &packs.join("common"));
    let out = root.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let public = BuildOptions { public: true, level: 5, ..Default::default() };

    // an older public archive: built before the audio pack exists
    build_pack(&packs.join("fight"), &out.join("old.xpk"), &public).unwrap();
    // the audio pack of the fight, with the game's own files in its folder (stubs): they must not enter the public archive
    let audio = packs.join("fight-audio");
    std::fs::create_dir_all(audio.join("game/sound/vfx")).unwrap();
    std::fs::write(audio.join("pack.toml"), MANIFEST).unwrap();
    std::fs::write(audio.join("game/index.toml"), INDEX).unwrap();
    std::fs::write(audio.join("game/files.json"), "[]").unwrap();
    std::fs::write(audio.join("game/sound/vfx/a.scd"), b"SEDB").unwrap();
    std::fs::write(audio.join("game/sound/vfx/b.scd"), b"SEDB").unwrap();
    build_pack(&packs.join("fight"), &out.join("fight-public.xpk"), &public).unwrap();

    // lists only, no file of the game; a non-public build does not carry the index
    let a = Archive::open_path(&out.join("fight-public.xpk")).unwrap();
    assert!(a.has("audio/pack.toml") && a.has("audio/game/index.toml"));
    for e in &a.dir.entries {
        assert!(!e.name.ends_with(".scd") && !e.name.starts_with("audio/game/sound"), "{}", e.name);
        assert!(!e.name.starts_with("audio/") || ["audio/pack.toml", "audio/game/index.toml"].contains(&e.name.as_str()), "{}", e.name);
    }
    assert!(!Archive::open_path(&out.join("old.xpk")).unwrap().has("audio/pack.toml"));
    build_pack(&packs.join("fight"), &out.join("private.xpk"), &BuildOptions { level: 5, ..Default::default() }).unwrap();
    assert!(!Archive::open_path(&out.join("private.xpk")).unwrap().has("audio/pack.toml"));

    let new = out.join("fight-public.xpk");
    let old = out.join("old.xpk");
    // no game installed: no sound, no message
    assert!(xpk::mount_xpk(&new).unwrap().audio.is_none());

    assert!(fallback::install(Arc::new(Game)));
    // the installed game serves one of the two sounds of the index
    let p = xpk::mount_xpk(&new).unwrap();
    let au = p.audio.as_ref().expect("the index and the installed game make the sound");
    assert_eq!((au.id.as_str(), au.for_pack.as_str()), ("fight-audio", "fight"));
    assert!(au.has_file("sound/vfx/a.scd") && !au.has_file("sound/vfx/b.scd"));
    assert_eq!(au.tmb("chara/action/x.tmb").unwrap()[0].delay, 12);
    assert!(au.root.ends_with("#xpk/common"), "{}", au.root);
    assert_eq!(xpk::read_file(&format!("{}/game/sound/vfx/a.scd", au.root)).unwrap(), b"from the game");
    // an older public archive: no index, no sound, no error
    let o = xpk::mount_xpk(&old).unwrap();
    assert!(o.audio.is_none() && o.mount_warnings.iter().all(|d| !d.is_error()));

    // the audio pack on disk (beside the archive) keeps the priority
    copy_tree(&audio, &out.join("fight-audio"));
    let p = xpk::mount_xpk(&new).unwrap();
    let au = p.audio.as_ref().unwrap();
    assert!(au.root.replace('\\', "/").ends_with("/out/fight-audio"), "{}", au.root);
    assert!(au.has_file("sound/vfx/a.scd") && au.has_file("sound/vfx/b.scd"));
}
