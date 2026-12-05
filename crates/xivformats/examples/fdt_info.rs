//! Prints the metrics of FDT fonts: `fdt_info <file.fdt>...` (size, line height, ascent, and the vertical extent of
//! the capital H, the lower-case x and the descender g as laid out: offset_y and height).
use xivsim_xivformats::fdt::Fdt;

fn main() {
    for p in std::env::args().skip(1) {
        let f = Fdt::parse(&std::fs::read(&p).unwrap()).unwrap();
        let ext = |c: char| f.glyph(c).map(|g| format!("{}..{}", g.offset_y, g.offset_y as i32 + g.height as i32)).unwrap_or_default();
        println!("{p}: size {} line {} ascent {} H {} x {} g {}", f.size, f.line_height, f.ascent, ext('H'), ext('x'), ext('g'));
    }
}
