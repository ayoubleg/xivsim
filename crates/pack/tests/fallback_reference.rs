//! The installation compared with the pack's `game/manifest.tsv` (docs/tech/game-dir-source.md section 4): equal versions mean no
//! per-file work, other versions mean size then hash once per file, a note per difference (capped), never a refusal.
//! One test: the source is global to the process.

use std::sync::Arc;
use xivsim_pack::fallback::{self, GameFallback};
use xivsim_pack::gamemanifest::{Entry, Manifest, Verdict};
use xivsim_pack::xpk;

struct Install;

impl GameFallback for Install {
    fn read(&self, p: &str) -> Option<Vec<u8>> {
        match p {
            "bg/same.mdl" => Some(b"abc".to_vec()),
            "bg/bigger.mdl" => Some(b"abcdef".to_vec()),
            "bg/other.mdl" => Some(b"abd".to_vec()),
            "bg/unlisted.mdl" => Some(b"zzz".to_vec()),
            p if p.starts_with("bg/many") => Some(b"x".to_vec()),
            _ => None,
        }
    }
    fn exists(&self, p: &str) -> bool {
        self.read(p).is_some()
    }
}

#[test]
fn reference_comparison() {
    let tmp = std::env::temp_dir().join(format!("xivsim-fallback-ref-{}", std::process::id()));
    let (fight, base) = (tmp.join("fight"), tmp.join("base"));
    std::fs::create_dir_all(base.join("game")).unwrap();
    std::fs::create_dir_all(fight.join("game")).unwrap();
    let mut m = Manifest { version: Some("REF".into()), files: Default::default() };
    let abc = Entry { size: 3, sha256: fallback::sha256_hex(b"abc") };
    for p in ["bg/same.mdl", "bg/other.mdl"] {
        m.files.insert(p.into(), abc.clone());
    }
    m.files.insert("bg/bigger.mdl".into(), abc.clone());
    for i in 0..60 {
        m.files.insert(format!("bg/many{i:02}.mdl"), Entry { size: 9, sha256: "00".into() });
    }
    // the manifest sits in the BASE layer here, the fight layer has none: a pack without manifest is a pack
    std::fs::write(base.join("game/manifest.tsv"), m.to_text()).unwrap();
    let loc = fight.to_string_lossy().replace('\\', "/");

    assert!(fallback::install(Arc::new(Install)));
    fallback::set_installed_version(Some("OTHER".into()));
    let roots = xpk::layer_roots(&loc, Some("base"));
    let at = |p: &str| format!("{}/game/{p}", roots[1]);

    assert!(xpk::read_file(&at("bg/same.mdl")).is_ok());
    assert!(xpk::read_file(&at("bg/bigger.mdl")).is_ok());
    assert!(xpk::read_file(&at("bg/other.mdl")).is_ok());
    // a file the manifest does not list is served and not compared
    assert!(xpk::read_file(&at("bg/unlisted.mdl")).is_ok());
    let r = fallback::report();
    assert_eq!((r.reference_version.as_deref(), r.installed_version.as_deref(), r.version_differs), (Some("REF"), Some("OTHER"), true));
    assert_eq!((r.checked, r.differing), (3, 2));
    let d = fallback::take_new_diffs();
    assert_eq!(d.len(), 2);
    assert!(d.iter().any(|d| d.path == "bg/bigger.mdl" && d.what == Verdict::Size));
    assert!(d.iter().any(|d| d.path == "bg/other.mdl" && d.what == Verdict::Hash));
    assert!(fallback::take_new_diffs().is_empty(), "each note is handed out once");

    // a second read of the same file is not compared again
    assert!(xpk::read_file(&at("bg/other.mdl")).is_ok());
    assert_eq!(fallback::report().differing, 2);

    // a flood of differences: the count goes on, the notes stop at the cap
    for i in 0..60 {
        let _ = xpk::read_file(&at(&format!("bg/many{i:02}.mdl")));
    }
    assert_eq!(fallback::report().differing, 62);
    assert_eq!(fallback::take_new_diffs().len(), fallback::DIFF_CAP - 2);

    // the installed version IS the reference: nothing is compared, whatever the bytes
    fallback::set_installed_version(Some("REF".into()));
    assert!(xpk::read_file(&at("bg/bigger.mdl")).is_ok());
    let r = fallback::report();
    assert_eq!((r.version_differs, r.checked, r.differing), (false, 0, 0));

    // removed: the pack answers alone again
    fallback::uninstall();
    assert!(!fallback::active());
    assert!(xpk::read_file(&at("bg/same.mdl")).is_err());
    let _ = std::fs::remove_dir_all(&tmp);
}
