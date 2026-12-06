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

/// The environment set of DSR (`genv_r1fz.envb`, territory 968): 13 entries = the 13 weather ids of `r1fz.lvb` (u16 at 0x13c, read 06/12:
/// 1, 2, 3, 44, 45, 46, 66, 67, 47, 59, 146, 170, 105). The tone words below were read from the file with an independent walk (scratch script).
/// Skipped when the pack's game files are not on this machine.
#[test]
fn dsr_entries() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs/dsr/game");
    let Ok(d) = std::fs::read(root.join("bgcommon/env/global/ffxiv_genv/genv_roc_r1/genv_r1_fld/genv_r1fz.envb")) else { return };
    let f = EnvbFile::parse(&d).unwrap();
    let ids = f.entries.keys().copied().collect::<Vec<_>>();
    assert_eq!(ids, vec![1, 2, 3, 44, 45, 46, 47, 59, 66, 67, 105, 146, 170]);
    if let Ok(lvb) = std::fs::read(root.join("bg/ffxiv/roc_r1/fld/r1fz/level/r1fz.lvb")) {
        let mut lvb_ids: Vec<u32> = (0..13).map(|i| u32::from(u16::from_le_bytes([lvb[0x13c + 2 * i], lvb[0x13d + 2 * i]]))).collect();
        lvb_ids.sort_unstable();
        assert_eq!(lvb_ids, ids);
    }
    // the ids the pack plays: P1 2, P2 45, P3 3, then 46 and 47 (AsuMech)
    assert_eq!(f.entries[&2].tone, Some([2.0, 0.45, 0.75, 4.0, 0.95, 0.5]));
    assert_eq!(f.entries[&45].tone, Some([2.0, 0.3, 0.8, 1.5, 0.95, 0.001]));
    assert_eq!(f.entries[&3].tone, Some([2.0, 0.4, 0.9, 3.0, 0.95, 0.1]));
    assert_eq!(f.entries[&46].tone, Some([2.0, 0.25, 0.5, 5.0, 0.95, 1.0]));
    assert_eq!(f.entries[&47].tone, Some([2.0, 0.2, 0.8, 2.0, 0.95, 0.01]));
    for id in &ids {
        assert!(f.entries[id].tone.is_some() && f.entries[id].filter.is_some(), "{id}");
    }
}
