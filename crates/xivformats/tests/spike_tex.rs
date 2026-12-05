//! The 51 textures of the VFX spike: parse every `.atex` under `packs/tea/game/vfx`, check the mip chain covers the
//! file, decode every level, and compare level 0 with the PNG the C# exporter wrote from Lumina's `TexFile`
//! (`Waju-Sims/waju-sim/assets/tea/xvfx/tex`; the PNG of each texture is found through the `textures` list of the
//! effect's `.xvfx.json`, same index as the AVFX `Tex` list). Skipped when the files are absent.
//!
//! The exporter post-processes single-channel textures (VfxExport.cs:16-31): when the mean of R+G+B over the image is
//! below 2, RGB is set to 255 (the game samples them as (0, 0, 0, a), H44). The comparison applies the same rule to our
//! decode before hashing.
//!
//! Run with `cargo test -p xivsim-xivformats --test spike_tex -- --nocapture` to see the report.

mod common;

use common::{fnv1a64, game_dir, xvfx_dir, SPIKE_AVFX};
use std::collections::BTreeMap;
use xivsim_xivformats::avfx::AvfxFile;
use xivsim_xivformats::tex::TexFile;
use xivsim_xivformats::DirSource;

fn all_atex(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            all_atex(&p, out);
        } else if p.extension().is_some_and(|x| x == "atex" || x == "tex") {
            out.push(p);
        }
    }
}

#[test]
fn spike_textures_parse_and_decode() {
    let Some(game) = game_dir() else {
        eprintln!("SKIPPED: packs/tea/game holds no spike files");
        return;
    };
    let mut files = Vec::new();
    all_atex(&game.join("vfx"), &mut files);
    let mut formats: BTreeMap<String, usize> = BTreeMap::new();
    for p in &files {
        let bytes = std::fs::read(p).unwrap();
        let t = TexFile::parse(&bytes).unwrap();
        *formats.entry(format!("{:?}", t.header.format)).or_default() += 1;
        // the declared chain is fully stored and ends exactly at the end of the file
        assert_eq!(t.mips.len(), t.header.mip_count as usize, "{}: mip count", p.display());
        assert!(t.mips.iter().all(|m| m.complete), "{}: truncated level", p.display());
        let last = t.mips.last().unwrap();
        assert_eq!(last.offset + last.data.len(), bytes.len(), "{}: bytes after the mip chain", p.display());
        assert_eq!(t.header.mip_offsets[0] as usize, xivsim_xivformats::tex::HEADER_SIZE);
        for (i, m) in t.mips.iter().enumerate() {
            if i < 13 && t.header.mip_offsets[i] != 0 {
                assert_eq!(m.offset, t.header.mip_offsets[i] as usize, "{}: level {i} offset", p.display());
            }
            let px = t.decode_rgba8(i).unwrap();
            assert_eq!(px.len(), (m.width * m.height * 4) as usize);
        }
        assert!(t.gpu_format().is_some(), "{}: no GPU format", p.display());
    }
    eprintln!("{} textures parsed, every level decoded; formats: {formats:?}", files.len());
    // The spike set has 51 textures (brief §2.2); since `collect pack` (commit 64912f0) packs/tea/game/vfx holds every
    // TEA texture, so the spike set is a subset.
    assert!(files.len() >= 51, "the spike set has 51 textures (brief §2.2)");
}

/// PNG to RGBA8 (the exporter writes 8-bit RGBA; other layouts are expanded to be safe).
fn read_png(path: &std::path::Path) -> (u32, u32, Vec<u8>) {
    let mut dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    let px = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px.chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => px.chunks(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|g| [*g, *g, *g, 255]).collect(),
        png::ColorType::Indexed => unreachable!("EXPAND removes palettes"),
    };
    (info.width, info.height, rgba)
}

/// VfxExport.cs:21-28: `alphaOnly` = mean(R+G+B) < 2 (integer sum / (3 * pixels)); then RGB := 255.
fn exporter_post(rgba: &mut [u8]) -> bool {
    let sum: u64 = rgba.chunks(4).map(|p| p[0] as u64 + p[1] as u64 + p[2] as u64).sum();
    let pixels = (rgba.len() / 4).max(1) as f64;
    let alpha_only = (sum as f64) / (3.0 * pixels) < 2.0;
    if alpha_only {
        for p in rgba.chunks_mut(4) {
            p[0] = 255;
            p[1] = 255;
            p[2] = 255;
        }
    }
    alpha_only
}

#[test]
fn spike_textures_match_exported_pngs() {
    let (Some(game), Some(xvfx)) = (game_dir(), xvfx_dir()) else {
        eprintln!("SKIPPED: game files or the Waju-Sims xvfx export are absent");
        return;
    };
    let src = DirSource::new(game);
    let mut checked = 0;
    let mut exact = 0;
    let mut bad: Vec<String> = Vec::new();
    for path in SPIKE_AVFX {
        let file = AvfxFile::load(&src, path).unwrap();
        let stem = path.rsplit('/').next().unwrap().trim_end_matches(".avfx");
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(xvfx.join("hit").join(format!("{stem}.xvfx.json"))).unwrap()).unwrap();
        let pngs = json["textures"].as_array().unwrap();
        for (i, tex_path) in file.textures.iter().enumerate() {
            let rel = pngs.get(i).and_then(|v| v.as_str()).unwrap_or("");
            let png_path = xvfx.join(rel);
            if rel.is_empty() || !png_path.is_file() {
                bad.push(format!("{tex_path}: no PNG counterpart ({rel:?})"));
                continue;
            }
            let t = TexFile::load(&src, tex_path).unwrap();
            let mut ours = t.decode_rgba8(0).unwrap();
            let alpha_only = exporter_post(&mut ours);
            let (w, h, theirs) = read_png(&png_path);
            checked += 1;
            if (w, h) != (t.width(), t.height()) {
                bad.push(format!("{tex_path}: size {}x{} vs PNG {w}x{h}", t.width(), t.height()));
                continue;
            }
            let (ho, ht) = (fnv1a64(&ours), fnv1a64(&theirs));
            if ho == ht {
                exact += 1;
                eprintln!(
                    "  ok   {tex_path} {:?} {w}x{h} hash {ho:016x}{}",
                    t.header.format,
                    if alpha_only { " (alpha-only rule applied)" } else { "" }
                );
            } else {
                let mut diff_px = 0;
                let mut max_d = 0u8;
                let mut per_channel = [0usize; 4];
                for (a, b) in ours.chunks(4).zip(theirs.chunks(4)) {
                    let d = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap();
                    for c in 0..4 {
                        per_channel[c] += usize::from(a[c] != b[c]);
                    }
                    if d > 0 {
                        diff_px += 1;
                        max_d = max_d.max(d);
                    }
                }
                bad.push(format!(
                    "{tex_path} {:?} {w}x{h}: hash {ho:016x} vs PNG {ht:016x} ({rel}), {diff_px} pixels differ (per RGBA channel {per_channel:?}), max channel diff {max_d}",
                    t.header.format
                ));
            }
        }
    }
    for b in &bad {
        eprintln!("  DIFF {b}");
    }
    eprintln!("{checked} textures compared with their PNG, {exact} identical");
    assert_eq!(checked, 51);
    assert!(bad.is_empty(), "{} textures differ from the exported PNGs", bad.len());
}
