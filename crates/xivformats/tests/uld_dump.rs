//! Prints the node trees of the ULD files named in `ULD` (comma-separated, e.g. `ULD=castbar,partylist`), for reading the
//! layout of a game element. Needs `packs/common/game/` filled by `collect ui`.
//! Run: `ULD=castbar cargo test -p xivsim-xivformats --test uld_dump -- --ignored --nocapture`.

use std::path::PathBuf;
use xivsim_xivformats::uld::{Node, Uld};
use xivsim_xivformats::DirSource;

fn line(n: &Node, depth: usize) {
    println!(
        "{}id {:3} par {:3} child {:3} next {:3} kind {:4} pos {:4},{:4} size {}x{} sc {:.2},{:.2} fl {:#x} a{} mul {:?} add {:?} {:?}",
        "  ".repeat(depth), n.id, n.parent, n.child, n.next_sibling, n.kind, n.x, n.y, n.w, n.h, n.scale_x, n.scale_y, n.flags, n.alpha, n.multiply, n.add, n.data
    );
}

/// `TEX=ui/uld/partylist_gaugehp.tex SCALE=4` writes `captures/ui_game/tex_<name>.png`: the texture over a dark ground, enlarged.
#[test]
#[ignore]
fn dump_tex() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let s = DirSource::new(root.join("packs/common/game"));
    let Ok(path) = std::env::var("TEX") else { return };
    let k: usize = std::env::var("SCALE").ok().and_then(|v| v.parse().ok()).unwrap_or(4);
    let t = xivsim_xivformats::tex::TexFile::load(&s, &path).unwrap();
    let (w, h) = (t.width() as usize, t.height() as usize);
    let px = t.decode_rgba8(0).unwrap();
    let mut out = vec![0u8; w * k * h * k * 4];
    for y in 0..h * k {
        for x in 0..w * k {
            let src = &px[((y / k) * w + x / k) * 4..][..4];
            let bg = if ((x / (4 * k)) + (y / (4 * k))) % 2 == 0 { 40 } else { 56 };
            let a = src[3] as f32 / 255.0;
            let o = &mut out[(y * w * k + x) * 4..][..4];
            for c in 0..3 {
                o[c] = (src[c] as f32 * a + bg as f32 * (1.0 - a)) as u8;
            }
            o[3] = 255;
        }
    }
    let name = path.rsplit('/').next().unwrap().replace(".tex", "");
    let dir = root.join("captures/ui_game");
    std::fs::create_dir_all(&dir).unwrap();
    let f = std::fs::File::create(dir.join(format!("tex_{name}.png"))).unwrap();
    let mut e = png::Encoder::new(std::io::BufWriter::new(f), (w * k) as u32, (h * k) as u32);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().unwrap().write_image_data(&out).unwrap();
}

#[test]
#[ignore]
fn dump() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs/common/game");
    let s = DirSource::new(root);
    for name in std::env::var("ULD").unwrap_or_default().split(',').filter(|x| !x.is_empty()) {
        let u = Uld::load(&s, &format!("ui/uld/{name}.uld")).unwrap();
        println!("=== {name}: {} assets, {} part lists, {} components, {} widgets", u.assets.len(), u.part_lists.len(), u.components.len(), u.widgets.len());
        for a in &u.assets {
            println!("asset {} {}", a.id, a.path);
        }
        for l in &u.part_lists {
            let ps: Vec<String> = l.parts.iter().enumerate().map(|(i, p)| format!("{i}:a{} {},{} {}x{}", p.asset_id, p.u, p.v, p.w, p.h)).collect();
            println!("list {}: {}", l.id, ps.join(" | "));
        }
        for w in &u.widgets {
            println!("-- widget {} align {} at {},{}", w.id, w.alignment, w.x, w.y);
            for n in &w.nodes {
                line(n, 1);
            }
        }
        for c in &u.components {
            println!("-- component {} kind {} data {}B", c.id, c.kind, c.data.len());
            for n in &c.nodes {
                line(n, 1);
            }
        }
    }
}
