//! Writes a game `.tex` as a 24-bit BMP over a magenta ground (alpha visible): `tex_dump <in.tex> <out.bmp> [scale]`,
//! and prints the alpha / colour of its first columns when `scale` is 0 (`tex_dump in.tex - 0`: rows as text).
use xivsim_xivformats::tex::TexFile;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let b = std::fs::read(&a[1]).unwrap();
    let t = TexFile::parse(&b).unwrap();
    let px = t.decode_rgba8(0).unwrap();
    let (w, h) = (t.width() as usize, t.height() as usize);
    let k: usize = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(1);
    if k == 0 {
        println!("{w}x{h}");
        for y in 0..h {
            let p = &px[(y * w) * 4..][..4];
            let q = &px[(y * w + w / 2) * 4..][..4];
            println!("y {y}: x0 {:?} mid {:?}", p, q);
        }
        return;
    }
    let (ow, oh) = (w * k, h * k);
    let row = (ow * 3).div_ceil(4) * 4;
    let mut out = vec![0u8; 54 + row * oh];
    out[0..2].copy_from_slice(b"BM");
    out[2..6].copy_from_slice(&((54 + row * oh) as u32).to_le_bytes());
    out[10..14].copy_from_slice(&54u32.to_le_bytes());
    out[14..18].copy_from_slice(&40u32.to_le_bytes());
    out[18..22].copy_from_slice(&(ow as u32).to_le_bytes());
    out[22..26].copy_from_slice(&(oh as u32).to_le_bytes());
    out[26..28].copy_from_slice(&1u16.to_le_bytes());
    out[28..30].copy_from_slice(&24u16.to_le_bytes());
    for y in 0..oh {
        for x in 0..ow {
            let s = &px[((y / k) * w + x / k) * 4..][..4];
            let al = s[3] as f32 / 255.0;
            let bg = [255.0, 0.0, 255.0];
            let o = 54 + (oh - 1 - y) * row + x * 3;
            for c in 0..3 {
                out[o + 2 - c] = (s[c] as f32 * al + bg[c] * (1.0 - al)) as u8;
            }
        }
    }
    std::fs::write(&a[2], out).unwrap();
}
