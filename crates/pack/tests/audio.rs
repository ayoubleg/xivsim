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
}

#[test]
fn unknown_keys_are_a_warning_not_an_error() {
    // an unknown key in the index (a newer collector) and in the manifest: P014 notes, the pack still loads
    let idx = format!("{INDEX}\n[[file]]\npath = \"sound/vfx/z.scd\"\nsize = 1\nvia = []\nextra = 1\n");
    let a = audio::load(&src(MANIFEST, Some(&idx), &["sound/vfx/a.scd", "sound/vfx/b.scd", "sound/vfx/z.scd"])).unwrap();
    assert!(a.notes.iter().any(|d| d.code == "P014" && !d.is_error()), "{:?}", a.notes);
    let m = format!("{MANIFEST}future_key = 1\n[future_table]\nx = 1\n");
    let a = audio::load(&src(&m, Some(INDEX), &["sound/vfx/a.scd", "sound/vfx/b.scd"])).unwrap();
    assert!(a.notes.iter().filter(|d| d.code == "P014").count() >= 2, "{:?}", a.notes);
    // a real error stays an error
    let bad = MANIFEST.replace("version = \"0.1.0\"", "version = 3");
    assert!(audio::load(&src(&bad, Some(INDEX), &[])).is_err());
}

#[test]
fn audio_pack_for_a_newer_sim_is_refused_not_fatal() {
    let newer = MANIFEST.replace("kind = \"audio\"\n", "kind = \"audio\"\nengine_min = \"99.0.0\"\n");
    let e = audio::load(&src(&newer, Some(INDEX), &[])).unwrap_err();
    assert!(e.iter().any(|d| d.code == "P020"), "{e:?}");
    // a threshold the sim meets, or engine_best above the sim: still loads
    let ok = MANIFEST.replace("kind = \"audio\"\n", "kind = \"audio\"\nengine_min = \"0.1.4\"\nengine_best = \"99.0.0\"\n");
    assert!(audio::load(&src(&ok, Some(INDEX), &[])).is_ok());
}

/// A `[music]` with one track (bgm 5), a phase row and the events given.
fn music_index(events: &str) -> String {
    format!(
        "{INDEX}\n[[file]]\npath = \"music/m.scd\"\nsize = 4\nvia = [\"music\"]\n\n[music]\nterritory = 1\nterritory_bgm_raw = 1\nterritory_situation_bgm = [1, 1, 1]\ncontent_finder_condition = 1\ninstance_content = 1\ninstance_bgm = 5\nwin_bgm = 0\n\n\
[[music.track]]\nbgm = 5\nrole = \"phase\"\npath = \"music/m.scd\"\nsize = 4\nencoding = \"0x2003\"\nchannels = 2\nfrequency = 44100\nstream_bytes = 10\nloop_start_byte = 0\nloop_end_byte = 10\n\n\
[[music.phase]]\nphase = \"p1\"\nbgm = 5\nproof = \"replay\"\nsource = \"s\"\n{events}"
    )
}

#[test]
fn music_events_are_checked() {
    let ev = |phase: &str, bgm: u32, silence: bool, proof: &str| {
        format!("\n[[music.event]]\nphase = \"{phase}\"\nat = \"go\"\nafter = -1.5\nbgm = {bgm}\nsilence = {silence}\nproof = \"{proof}\"\nsource = \"s\"\n")
    };
    let ok = |events: &str| audio::load(&src(MANIFEST, Some(&music_index(events)), &["sound/vfx/a.scd", "sound/vfx/b.scd", "music/m.scd"])).is_ok();
    assert!(ok(&ev("p1", 5, false, "replay")), "a track at a replay-proven moment");
    assert!(ok(&ev("p1", 9, true, "replay")), "silence names no track");
    assert!(ok(&ev("p1", 5, false, "secondary")));
    assert!(ok(""));
    assert!(!ok(&ev("p1", 9, false, "replay")), "no [[music.track]] for the bgm");
    assert!(!ok(&ev("p1", 5, true, "replay")), "silence and a track at once");
    assert!(!ok(&ev("p1", 5, false, "none")), "an event is never `none`");
    assert!(!ok(&ev("p1", 5, false, "guess")), "unknown proof level");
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
    assert!(audio::is_audio_archive(&a));
    // read back from the archive: the files are present, the root names the fight layer of the archive
    let named = root.join("t-audio.xpk");
    std::fs::rename(&out, &named).unwrap();
    let loaded = audio::load_xpk(&named).unwrap();
    assert_eq!((loaded.missing(), loaded.has_file("sound/vfx/a.scd"), loaded.for_pack.as_str()), (0, true, "t"));
    let loc = named.to_string_lossy().replace('\\', "/");
    assert_eq!(loaded.root, format!("{loc}#xpk/fight"));
    assert_eq!(xivsim_pack::xpk::read_file(&format!("{}/game/sound/vfx/a.scd", loaded.root)).unwrap(), b"SEDB");
    // not a fight: the discovery of archives leaves it out
    assert!(xivsim_pack::xpk::discover(&root).is_empty());
    // the audio archive next to the combat archive `t.xpk` is the one of the combat pack `t`
    let combat = root.join("t.xpk").to_string_lossy().replace('\\', "/");
    let (found, diags) = audio::for_combat_loc(&combat, "t");
    assert_eq!(found.map(|a| a.root), Some(format!("{loc}#xpk/fight")));
    assert!(diags.is_empty());
    assert!(audio::for_combat_loc(&combat, "other").0.is_none());
}

// ---- scenery sound parameters (docs/tech/audio-re/separam.md) ---------------------------------------------------------------

fn object(effect_type: i32, auto_play: u8, hex: String) -> audio::AmbienceObject {
    audio::AmbienceObject {
        layer: "l".into(),
        phases: vec![],
        chain: vec![],
        instance_id: 1,
        name: String::new(),
        scd: "a.scd".into(),
        position: [0.0; 3],
        local_position: [0.0; 3],
        local_rotation: [0.0; 3],
        local_scale: [0.0; 3],
        effect_type,
        auto_play,
        no_far_clip: 0,
        point_selection_raw: 0,
        param_hex: hex,
    }
}

/// A point block (0x80 bytes) with r0 / r1 / RV / volume at their offsets.
fn point_block(r0: f32, r1: f32, rv: f32, vol: f32) -> String {
    let mut b = vec![0u8; 0x80];
    b[0] = 0x80;
    b[2] = 3;
    for (at, v) in [(0x30, r0), (0x34, r1), (0x40, rv), (0x44, vol)] {
        b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[test]
fn a_point_block_decodes_and_the_law_holds_at_the_bounds() {
    let p = object(3, 1, point_block(100.0, 300.0, 1.0, 0.5)).param().unwrap();
    assert_eq!((p.shape, p.auto_play, p.r0, p.r1, p.range_volume, p.volume), (audio::SoundShape::Point, true, 100.0, 300.0, 1.0, 0.5));
    // RV = 1: full up to r0, a straight line to 0 at r1, times the volume
    assert_eq!(p.gain(0.0), 0.5);
    assert_eq!(p.gain(100.0), 0.5);
    assert_eq!(p.gain(200.0), 0.25);
    assert_eq!(p.gain(300.0), 0.0);
    assert_eq!(p.gain(1000.0), 0.0);
    // RV = 0.5: under r0 the gain rises from RV to 1 towards the source, continuous at r0
    let q = object(3, 0, point_block(10.0, 30.0, 0.5, 1.0)).param().unwrap();
    assert!(!q.auto_play);
    assert_eq!(q.gain(0.0), 1.0);
    assert_eq!(q.gain(5.0), 0.75);
    assert_eq!(q.gain(10.0), 0.5);
    assert_eq!(q.gain(20.0), 0.25);
    assert_eq!(q.gain(30.0), 0.0);
}

#[test]
fn a_bad_block_is_refused() {
    assert!(object(3, 1, "zz".into()).param().is_err());
    assert!(object(3, 1, point_block(10.0, 30.0, 1.0, 1.0)[..100].to_string()).param().is_err(), "short block");
    assert!(object(3, 1, point_block(30.0, 10.0, 1.0, 1.0)).param().is_err(), "r1 < r0");
    assert!(object(8, 1, point_block(10.0, 30.0, 1.0, 1.0)).param().is_err(), "unknown shape");
}

/// The 66 real objects (`XIVSIM_AUDIO_PACKS` = the `packs/` folder with `tea-audio` and `dsr-audio`): all decode, the radii agree with
/// the local scale (separam.md §2.4: `scale = (r0, height, r1)`), AutoPlay is 1 on 7 objects of DSR (5 points) and none of TEA.
#[test]
#[ignore]
fn the_66_real_objects_decode() {
    let packs = std::path::PathBuf::from(std::env::var_os("XIVSIM_AUDIO_PACKS").expect("XIVSIM_AUDIO_PACKS: the packs/ folder"));
    let mut total = 0;
    for (id, auto, points) in [("tea-audio", 0, 0), ("dsr-audio", 7, 5)] {
        let a = audio::load_dir(packs.join(id)).unwrap_or_else(|d| panic!("{id}: {d:?}"));
        let objs = &a.index.ambience.as_ref().unwrap().object;
        let (mut n_auto, mut n_points) = (0, 0);
        for o in objs {
            let p = o.param().unwrap_or_else(|e| panic!("{id} {}: {e}", o.instance_id));
            assert!((o.local_scale[0] - p.r0).abs() < 1e-4 && (o.local_scale[2] - p.r1).abs() < 1e-4, "{id} {}: scale {:?} vs {} / {}", o.instance_id, o.local_scale, p.r0, p.r1);
            assert_eq!(p.range_volume, 1.0, "{id} {}", o.instance_id);
            assert!(p.volume > 0.0 && p.volume <= 1.0);
            n_auto += usize::from(p.auto_play);
            n_points += usize::from(p.auto_play && p.shape == audio::SoundShape::Point);
            total += 1;
        }
        assert_eq!((n_auto, n_points), (auto, points), "{id}");
    }
    assert_eq!(total, 66);
}
