//! The environment set of TEA (`genv_d2az.envb`, `packs/common/game`): the kind 9 / kind 10 keys of its six entries
//! against the words listed in docs/tech/p4-enrage-stasis-re.md B and ref/apricot_port/constbuf/envb_active_entry_tea.md
//! section 4. Skipped when the pack's game files are not on this machine.

use std::path::PathBuf;

use xivsim_xivformats::envb::EnvbFile;

fn file() -> Option<Vec<u8>> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packs/common/game/bgcommon/env/global/ex1_genv/genv_dra_d2/genv_d2_alx/genv_d2az.envb");
    std::fs::read(p).ok()
}

#[test]
fn tea_entries() {
    let Some(d) = file() else { return };
    let f = EnvbFile::parse(&d).unwrap();
    assert_eq!(f.entries.keys().copied().collect::<Vec<_>>(), vec![2, 71, 72, 105, 108, 132]);
    assert_eq!(f.entries[&105].tone, Some([2.0, 0.27, 1.0, 3.0, 0.95, 0.75]));
    assert_eq!(f.entries[&72].tone, Some([2.0, 0.3, 1.0, 3.0, 0.95, 0.001]));
    // Beyond Time 72: Sat -0.6, Fade 0.1, Contrast 0.05, Tint (255, 211, 127) strength 0.15
    let s = f.entries[&72].filter.unwrap();
    assert_eq!((s.lut_p1, s.sat, s.fade, s.contrast, s.tint_strength), (0.0, -0.6, 0.1, 0.05, 0.15));
    assert_eq!(s.tint, [1.0, 211.0 / 255.0, 127.0 / 255.0]);
    // 71, 108 and 132 share one filter; 105: Sat 0.1, Contrast 0.15; 2 has the flag: its w3 is the LUT curve
    for id in [71, 108, 132] {
        let s = f.entries[&id].filter.unwrap();
        assert_eq!((s.lut_p1, s.sat, s.fade, s.contrast, s.tint_strength), (0.0, -0.1, 0.05, 0.0, 0.0), "{id}");
    }
    let s = f.entries[&105].filter.unwrap();
    assert_eq!((s.sat, s.fade, s.contrast), (0.1, 0.0, 0.15));
    let s = f.entries[&2].filter.unwrap();
    assert_eq!((s.lut_p1, s.sat, s.fade, s.contrast), (0.3, 0.0, 0.0, 0.0));
}
