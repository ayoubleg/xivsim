//! Side-by-side board of PNG crops: `montage <out.png> <in.png> <x> <y> <w> <h> <scale> [<in.png> <x> <y> <w> <h> <scale>]...`.
//! Each crop is resized by `scale` (bilinear) and laid left to right on a dark ground, 16 px apart, tops aligned.
fn load(p: &str) -> (usize, usize, Vec<u8>) {
    let d = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(p).unwrap()));
    let mut r = d.read_info().unwrap();
    let mut buf = vec![0; r.output_buffer_size().unwrap()];
    let info = r.next_frame(&mut buf).unwrap();
    let (w, h) = (info.width as usize, info.height as usize);
    let ch = info.color_type.samples();
    let mut rgb = vec![0u8; w * h * 3];
    for i in 0..w * h {
        let s = &buf[i * ch..][..ch];
        let px = if ch >= 3 { [s[0], s[1], s[2]] } else { [s[0]; 3] };
        rgb[i * 3..][..3].copy_from_slice(&px);
    }
    (w, h, rgb)
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut tiles = Vec::new();
    for c in a[2..].chunks(6) {
        let (w, h, px) = load(&c[0]);
        let n = |i: usize| c[i].parse::<f32>().unwrap();
        let (cx, cy, cw, ch, k) = (n(1), n(2), n(3), n(4), n(5));
        let (ow, oh) = ((cw * k).round() as usize, (ch * k).round() as usize);
        let mut out = vec![0u8; ow * oh * 3];
        for y in 0..oh {
            for x in 0..ow {
                let (sx, sy) = (cx + (x as f32 + 0.5) / k - 0.5, cy + (y as f32 + 0.5) / k - 0.5);
                let (x0, y0) = (sx.floor(), sy.floor());
                let (fx, fy) = (sx - x0, sy - y0);
                let get = |xx: f32, yy: f32, c: usize| {
                    let xi = (xx as i64).clamp(0, w as i64 - 1) as usize;
                    let yi = (yy as i64).clamp(0, h as i64 - 1) as usize;
                    px[(yi * w + xi) * 3 + c] as f32
                };
                for c in 0..3 {
                    let v = get(x0, y0, c) * (1.0 - fx) * (1.0 - fy) + get(x0 + 1.0, y0, c) * fx * (1.0 - fy) + get(x0, y0 + 1.0, c) * (1.0 - fx) * fy + get(x0 + 1.0, y0 + 1.0, c) * fx * fy;
                    out[(y * ow + x) * 3 + c] = v.round() as u8;
                }
            }
        }
        tiles.push((ow, oh, out));
    }
    let gap = 16;
    let tw = tiles.iter().map(|t| t.0).sum::<usize>() + gap * (tiles.len() + 1);
    let th = tiles.iter().map(|t| t.1).max().unwrap_or(1) + 2 * gap;
    let mut img = vec![40u8; tw * th * 3];
    let mut x0 = gap;
    for (w, h, px) in &tiles {
        for y in 0..*h {
            let d = ((y + gap) * tw + x0) * 3;
            img[d..d + w * 3].copy_from_slice(&px[y * w * 3..][..w * 3]);
        }
        x0 += w + gap;
    }
    let mut e = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(&a[1]).unwrap()), tw as u32, th as u32);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().unwrap().write_image_data(&img).unwrap();
}
