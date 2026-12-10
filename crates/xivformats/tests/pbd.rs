//! `human.pbd` of the common pack (gitignored game files: the test is skipped where they are absent).

use std::path::PathBuf;

use xivsim_xivformats::pbd::PbdFile;

fn file() -> Option<Vec<u8>> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs/common/game/chara/xls/bonedeformer/human.pbd");
    std::fs::read(p).ok()
}

#[test]
fn human_pbd_layout() {
    let Some(bytes) = file() else { return };
    let f = PbdFile::parse(&bytes).unwrap();
    assert_eq!(f.deformers.len(), 31);
    // the root body carries nothing; c0501 is built on it (docs/tech/collect.md: lineage c0501 -> c0101)
    assert!(f.deformer(101).unwrap().bones.is_empty());
    assert_eq!(f.deformer(501).unwrap().parent, Some(101));
    assert_eq!(f.lineage(501), vec![501, 101]);
    let m = &f.deformer(501).unwrap().bones;
    assert_eq!(m.len(), 105);
    // n_root: identity; n_hara: only a translation up (0.148); j_sebo_a: scales (1.06 / 1.20 / 0.98)
    let root = m["n_root"];
    assert!(root.iter().flatten().zip([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]).all(|(a, b)| (a - b).abs() < 1e-6));
    assert!((m["n_hara"][1][3] - 0.1482).abs() < 1e-3);
    assert!((m["j_sebo_a"][0][0] - 1.06).abs() < 1e-3 && (m["j_sebo_a"][1][1] - 1.1977).abs() < 1e-3);
    // every matrix is a sane body transform (a misread layout gives garbage floats): finite and small
    for d in &f.deformers {
        for (bone, a) in &d.bones {
            assert!(a.iter().flatten().all(|v| v.is_finite()), "{} {bone}", d.id);
            assert!(a.iter().flatten().all(|v| v.abs() < 10.0), "{} {bone}", d.id);
        }
    }
    // a model made for c0101 worn by c0501: one step
    let moved = f.between(101, 501).unwrap();
    assert!((moved["n_hara"][1][3] - 0.1482).abs() < 1e-3);
    assert!(f.between(501, 101).is_none());
}
