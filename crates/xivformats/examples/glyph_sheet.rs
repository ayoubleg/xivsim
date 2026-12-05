//! Draws the private-use glyphs U+E000..U+E0FF of an FDT font as a 16 x 16 grid (cell = codepoint - 0xE000, row-major):
//! `glyph_sheet <font dir> <name.fdt> <out.png> [hex codepoint]...` (metrics of the listed codepoints are printed).
//! Grid lines are grey, missing glyphs leave the cell empty.
use xivsim_xivformats::fdt::Fdt;
use xivsim_xivformats::tex::TexFile;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let dir = std::path::Path::new(&a[1]);
    let f = Fdt::parse(&std::fs::read(dir.join(&a[2])).unwrap()).unwrap();
    let cell = (f.line_height as usize + 4).max(20);
    let side = cell * 16;
    let mut out = vec![0u8; side * side * 3];
    for i in 0..=16 {
        for t in 0..side {
            for (x, y) in [(i * cell, t), (t, i * cell)] {
                if x < side && y < side {
                    out[(y * side + x) * 3..][..3].copy_from_slice(&[70, 70, 70]);
                }
            }
        }
    }
    // metrics of the codepoints given after the output (hex), e.g. `E0BC 20`
    for h in a.iter().skip(4) {
        if let Some(g) = u32::from_str_radix(h, 16).ok().and_then(char::from_u32).and_then(|c| f.glyph(c)) {
            println!("U+{h}: width {} height {} advance {} offset_y {}", g.width, g.height, g.advance(), g.offset_y);
        }
    }
    let mut pages: std::collections::HashMap<usize, (usize, Vec<u8>)> = Default::default();
    for cp in 0xE000u32..0xE100 {
        let Some(c) = char::from_u32(cp) else { continue };
        let Some(g) = f.glyph(c) else { continue };
        let page = pages.entry(g.texture_file()).or_insert_with(|| {
            let t = TexFile::parse(&std::fs::read(dir.join(format!("font{}.tex", g.texture_file() + 1))).unwrap()).unwrap();
            (t.width() as usize, t.decode_rgba8(0).unwrap())
        });
        let k = (cp - 0xE000) as usize;
        let (cx, cy) = ((k % 16) * cell + 2, (k / 16) * cell + 2);
        for gy in 0..g.height as usize {
            for gx in 0..g.width as usize {
                let v = page.1.get(((g.y as usize + gy) * page.0 + g.x as usize + gx) * 4 + g.channel()).copied().unwrap_or(0);
                let (x, y) = (cx + gx, cy + gy + g.offset_y.max(0) as usize);
                if x < side && y < side {
                    out[(y * side + x) * 3..][..3].copy_from_slice(&[v, v, v]);
                }
            }
        }
    }
    let file = std::fs::File::create(&a[3]).unwrap();
    let mut e = png::Encoder::new(std::io::BufWriter::new(file), side as u32, side as u32);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().unwrap().write_image_data(&out).unwrap();
}
