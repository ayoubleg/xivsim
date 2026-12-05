//! Luminance statistics of textures. Usage: `xvfx-texstat <pack game dir> <tex path>...`
use xivsim_xivformats::tex::TexFile;
use xivsim_xivformats::DirSource;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let src = DirSource::new(&args[0]);
    for p in &args[1..] {
        let t = TexFile::load(&src, p).expect("tex");
        let px = t.decode_rgba8(0).expect("decode");
        let n = px.len() / 4;
        let mut hist = [0usize; 8];
        let (mut sum, mut max) = (0f64, 0f64);
        let mut asum = 0f64;
        for c in px.chunks(4) {
            let l = (0.298912 * c[0] as f64 + 0.586611 * c[1] as f64 + 0.114478 * c[2] as f64) / 255.0;
            sum += l;
            asum += c[3] as f64 / 255.0;
            max = max.max(l);
            hist[((l * 7.999) as usize).min(7)] += 1;
        }
        if std::env::var("GRID").is_ok() {
            let (w, h) = (t.width() as usize, t.height() as usize);
            for gy in 0..16 {
                let row: Vec<String> = (0..16)
                    .map(|gx| {
                        let i = ((gy * h / 16) * w + gx * w / 16) * 4;
                        format!("{:3}", (0.298912 * px[i] as f64 + 0.586611 * px[i + 1] as f64 + 0.114478 * px[i + 2] as f64) as u32)
                    })
                    .collect();
                println!("{}", row.join(" "));
            }
        }
        println!("{p}:{}x{} lum mean {:.3} max {:.3} alpha mean {:.3} hist(8) {:?}", t.width(), t.height(), sum / n as f64, max, asum / n as f64, hist.map(|h| (h as f64 / n as f64 * 100.0).round()));
    }
}
