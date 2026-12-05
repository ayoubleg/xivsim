//! Sky volume textures of the TEA pack (`bgcommon/nature/sky/texture/sky_{105,071,072}.tex`, A8R8G8B8 3D, 6 mips):
//! dimensions, size, mip chain and a few texels. Skipped when `packs/tea/game` lacks them (gitignored).
//! `cargo test -p xivsim-xivformats --test sky_tex -- --nocapture` prints a per-axis colour profile.

use std::path::PathBuf;
use xivsim_xivformats::tex::{TexFile, TexFormat};

fn sky(id: u32) -> Option<Vec<u8>> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../packs/tea/game/bgcommon/nature/sky/texture/sky_{id:03}.tex"));
    std::fs::read(p).ok()
}

#[test]
fn sky_volumes_parse() {
    // (id, depth, file size)
    for (id, depth, size) in [(105u32, 2u32, 2476usize), (71, 32, 37540), (72, 32, 37540)] {
        let Some(bytes) = sky(id) else {
            eprintln!("SKIPPED: sky_{id:03}.tex absent from packs/tea/game");
            return;
        };
        assert_eq!(bytes.len(), size);
        let t = TexFile::parse(&bytes).unwrap();
        assert_eq!(t.header.format, TexFormat::B8G8R8A8);
        assert_eq!((t.width(), t.height(), t.depth()), (8, 32, depth));
        assert!(t.is_volume());
        assert_eq!(t.mips.len(), 6);
        assert!(t.mips.iter().all(|m| m.complete));
        // levels halve on every axis (min 1) and tile the file after the 80-byte header
        let mut end = 80;
        for (l, m) in t.mips.iter().enumerate() {
            assert_eq!((m.width, m.height, m.depth), ((8u32 >> l).max(1), (32u32 >> l).max(1), (depth >> l).max(1)));
            assert_eq!(m.offset, end);
            assert_eq!(m.data.len(), (m.width * m.height * m.depth * 4) as usize);
            end += m.data.len();
        }
        assert_eq!(end, size);
        // last level is a single texel
        assert!(t.texel4(5, 0, 0, 0).is_some() && t.texel4(5, 1, 0, 0).is_none());
        // texel helper = the stored bytes
        assert_eq!(t.texel4(0, 3, 5, 1).unwrap(), t.mip(0).unwrap()[((32 + 5) * 8 + 3) * 4..][..4]);
    }
}

#[test]
fn sky_profile_report() {
    for id in [105u32, 71, 72] {
        let Some(bytes) = sky(id) else { return };
        let t = TexFile::parse(&bytes).unwrap();
        let (w, h, d) = (t.width(), t.height(), t.depth());
        let rgb = |x, y, z| {
            let p = t.texel4(0, x, y, z).unwrap();
            format!("({},{},{},a{})", p[2], p[1], p[0], p[3])
        };
        eprintln!("sky_{id:03} {w}x{h}x{d}");
        let zs: Vec<u32> = if d == 2 { vec![0, 1] } else { vec![0, 8, 16, 24, 31] };
        for z in zs {
            let ys = [0, 8, 16, 24, 31];
            eprintln!("  z={z} x=0 over y: {}", ys.map(|y| rgb(0, y, z)).join(" "));
            eprintln!("  z={z} x=7 over y: {}", ys.map(|y| rgb(7, y, z)).join(" "));
        }
        eprintln!("  y=16 z=0 over x: {}", (0..8).map(|x| rgb(x, 16, 0)).collect::<Vec<_>>().join(" "));
        eprintln!("  mip5: {}", { let p = t.texel4(5, 0, 0, 0).unwrap(); format!("({},{},{},a{})", p[2], p[1], p[0], p[3]) });
    }
}
