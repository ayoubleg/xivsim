//! Audio packs (`kind = "audio"`, docs/tech/pack-format.md): loading, validation, no pack = nothing to say, `--public` refused.

use xivsim_pack::audio;
use xivsim_pack::{MemorySource, PackPath};

const MANIFEST: &str = "format = 1\n[pack]\nid = \"t-audio\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\nkind = \"audio\"\nfor = \"t\"\n";
const INDEX: &str = r#"
format = 1
for = "t"

[[file]]
path = "sound/vfx/a.scd"
size = 4
via = ["tmb"]

[[file]]
path = "sound/vfx/b.scd"
size = 4
via = ["avfx"]

[[tmb]]
path = "chara/action/x.tmb"

[[tmb.c063]]
delay = 12
scd = "sound/vfx/a.scd"
raw_u32_28 = 1

[[avfx]]
path = "vfx/y.avfx"

[[avfx.emitter]]
index = 0
scd = "sound/vfx/b.scd"
sound_no = 3
lp_st_raw = 0
lp_ed_raw = 0
"#;

fn src(manifest: &str, index: Option<&str>, files: &[&str]) -> MemorySource {
    let mut s = MemorySource { id: "t-audio".into(), ..Default::default() };
    s.files.insert(PackPath::new("pack.toml").unwrap(), manifest.as_bytes().to_vec());
    if let Some(i) = index {
        s.files.insert(PackPath::new("game/index.toml").unwrap(), i.as_bytes().to_vec());
    }
    for f in files {
        s.files.insert(PackPath::new(&format!("game/{f}")).unwrap(), b"SEDB".to_vec());
    }
    s
}

#[test]
fn loads_with_its_files() {
    let a = audio::load(&src(MANIFEST, Some(INDEX), &["sound/vfx/a.scd", "sound/vfx/b.scd"])).unwrap();
    assert_eq!((a.id.as_str(), a.for_pack.as_str()), ("t-audio", "t"));
    assert_eq!(a.missing(), 0);
    assert!(a.notes.is_empty());
    assert!(a.has_file("sound/vfx/A.scd"));
    assert_eq!(a.tmb("chara/action/x.tmb").unwrap()[0].delay, 12);
    assert_eq!(a.avfx("vfx/y.avfx").unwrap()[0].sound_no, 3);
}

#[test]
fn files_not_shipped_are_a_note_not_an_error() {
    let a = audio::load(&src(MANIFEST, Some(INDEX), &["sound/vfx/a.scd"])).unwrap();
    assert_eq!(a.missing(), 1);
    assert_eq!(a.notes.len(), 1);
    assert!(!a.notes[0].is_error());
    assert!(!a.has_file("sound/vfx/b.scd"));
}

#[test]
fn invalid_audio_packs_are_errors() {
    // not kind = audio
    let m = MANIFEST.replace("kind = \"audio\"\n", "");
    assert!(audio::load(&src(&m, Some(INDEX), &[])).is_err());
    // no `for`
    let m = MANIFEST.replace("for = \"t\"\n", "");
    assert!(audio::load(&src(&m, Some(INDEX), &[])).is_err());
    // combat content
    let m = format!("{MANIFEST}base = \"common\"\n");
    assert!(audio::load(&src(&m, Some(INDEX), &[])).is_err());
    // no index
    assert!(audio::load(&src(MANIFEST, None, &[])).is_err());
    // index for another combat pack
    assert!(audio::load(&src(MANIFEST, Some(&INDEX.replace("for = \"t\"", "for = \"u\"")), &[])).is_err());
    // a cited file that [[file]] does not list
    assert!(audio::load(&src(MANIFEST, Some(&INDEX.replace("path = \"sound/vfx/b.scd\"", "path = \"sound/vfx/c.scd\"")), &[])).is_err());
    // an unknown key
    assert!(audio::load(&src(MANIFEST, Some(&format!("{INDEX}\n[[file]]\npath = \"sound/vfx/z.scd\"\nsize = 1\nvia = []\nextra = 1\n")), &[])).is_err());
}

#[test]
fn no_audio_pack_means_nothing() {
    let dir = std::env::temp_dir().join("xivsim-audio-test-none").join("t");
    let (a, d) = audio::for_combat_dir(&dir, "t");
    assert!(a.is_none());
    assert!(d.is_empty());
}

#[cfg(feature = "build")]
#[test]
fn public_build_of_an_audio_pack_is_refused() {
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let root = std::env::temp_dir().join(format!("xivsim-audio-test-{}", std::process::id()));
    let _cleanup = Cleanup(root.clone());
    let dir = root.join("t-audio");
    std::fs::create_dir_all(dir.join("game/sound/vfx")).unwrap();
    std::fs::write(dir.join("pack.toml"), MANIFEST).unwrap();
    std::fs::write(dir.join("game/index.toml"), INDEX).unwrap();
    std::fs::write(dir.join("game/sound/vfx/a.scd"), b"SEDB").unwrap();
    std::fs::write(dir.join("game/sound/vfx/b.scd"), b"SEDB").unwrap();
    let out = root.join("a.xpk");
    let public = xivsim_pack::xpk_build::BuildOptions { public: true, ..Default::default() };
    let err = xivsim_pack::xpk_build::build_pack(&dir, &out, &public).unwrap_err();
    assert!(err.contains("--public is refused"), "{err}");
    assert!(!out.exists());
    let private = xivsim_pack::xpk_build::BuildOptions::default();
    xivsim_pack::xpk_build::build_pack(&dir, &out, &private).unwrap();
    let a = xivsim_pack::xpk::Archive::open_path(&out).unwrap();
    assert_eq!((a.meta.id.as_str(), a.meta.public, a.meta.base.as_deref()), ("t-audio", false, None));
}
