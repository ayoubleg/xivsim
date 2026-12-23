//! Stand-ins for the party sign icons, drawn from shapes: what the public version shows, as it has no game picture. They keep the look
//! players know, light strokes in a coloured glow: a hexagon with a tail (attack), a chain (bind), a barred circle (ignore) and four
//! geometric signs. Nothing here comes from a game file.

pub const SIZE: usize = 128;
/// The drawing below is laid out on a square of this size.
const BOX: f32 = 160.0;

type P = [f32; 2];

fn segment(p: P, a: P, b: P) -> f32 {
    let (ab, ap) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let t = ((ap[0] * ab[0] + ap[1] * ab[1]) / (ab[0] * ab[0] + ab[1] * ab[1]).max(1e-9)).clamp(0.0, 1.0);
    (ap[0] - ab[0] * t).hypot(ap[1] - ab[1] * t)
}

/// Distance to an open line.
fn line(p: P, pts: &[P]) -> f32 {
    pts.windows(2).map(|w| segment(p, w[0], w[1])).fold(f32::MAX, f32::min)
}

/// Signed distance to a closed shape, negative inside.
fn polygon(p: P, pts: &[P]) -> f32 {
    let (mut d, mut inside) = (f32::MAX, false);
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        d = d.min(segment(p, a, b));
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            inside = !inside;
        }
    }
    if inside { -d } else { d }
}

/// Strokes of a wide digit in a unit box (y down).
fn digit(n: u8) -> &'static [&'static [P]] {
    match n {
        1 => &[&[[0.24, 0.24], [0.5, 0.0], [0.6, 0.0], [0.6, 1.0]]],
        2 => &[&[[0.0, 0.28], [0.05, 0.07], [0.2, 0.0], [0.8, 0.0], [0.95, 0.07], [1.0, 0.24], [0.95, 0.42], [0.8, 0.5], [0.2, 0.62], [0.05, 0.74], [0.0, 1.0], [1.0, 1.0]]],
        3 => &[
            &[[0.0, 0.2], [0.06, 0.05], [0.2, 0.0], [0.8, 0.0], [0.95, 0.08], [0.98, 0.24], [0.94, 0.4], [0.8, 0.48], [0.35, 0.48]],
            &[[0.8, 0.48], [0.96, 0.56], [1.0, 0.74], [0.95, 0.92], [0.8, 1.0], [0.2, 1.0], [0.06, 0.95], [0.0, 0.8]],
        ],
        4 => &[&[[0.76, 1.0], [0.76, 0.0], [0.62, 0.0], [0.0, 0.74], [1.0, 0.74]]],
        5 => &[&[[0.95, 0.0], [0.08, 0.0], [0.04, 0.46], [0.2, 0.4], [0.8, 0.4], [0.95, 0.5], [1.0, 0.7], [0.95, 0.91], [0.8, 1.0], [0.2, 1.0], [0.06, 0.95], [0.0, 0.8]]],
        6 => &[&[[0.96, 0.18], [0.92, 0.05], [0.8, 0.0], [0.2, 0.0], [0.05, 0.1], [0.0, 0.5], [0.05, 0.9], [0.2, 1.0], [0.8, 1.0], [0.95, 0.91], [1.0, 0.7], [0.95, 0.5], [0.8, 0.42], [0.2, 0.42], [0.02, 0.52]]],
        7 => &[&[[0.0, 0.0], [1.0, 0.0], [1.0, 0.08], [0.58, 0.46], [0.42, 1.0]]],
        _ => &[
            &[[0.2, 0.48], [0.07, 0.4], [0.03, 0.24], [0.07, 0.08], [0.2, 0.0], [0.8, 0.0], [0.93, 0.08], [0.97, 0.24], [0.93, 0.4], [0.8, 0.48], [0.2, 0.48]],
            &[[0.2, 0.48], [0.05, 0.57], [0.0, 0.74], [0.05, 0.91], [0.2, 1.0], [0.8, 1.0], [0.95, 0.91], [1.0, 0.74], [0.95, 0.57], [0.8, 0.48]],
        ],
    }
}

/// Distance to the ink of a digit whose middle line fills the box at `at`, `size` wide and high.
fn number(p: P, n: u8, at: P, size: P) -> f32 {
    let q = |v: &P| [at[0] + v[0] * size[0], at[1] + v[1] * size[1]];
    digit(n).iter().map(|s| line(p, &s.iter().map(q).collect::<Vec<_>>())).fold(f32::MAX, f32::min) - 4.3
}

/// Takes out of `d` what lies within `gap` of `over`, which passes in front.
fn under(d: f32, over: f32, gap: f32) -> f32 {
    d.max(gap - over)
}

fn attack(p: P, n: u8) -> f32 {
    let ring = polygon(p, &[[23.0, 67.0], [51.5, 17.0], [108.5, 17.0], [137.0, 67.0], [108.5, 117.0], [51.5, 117.0]]).abs() - 4.6;
    let tail = polygon(p, &[[36.0, 101.0], [49.0, 121.0], [74.0, 121.0], [60.0, 146.0], [36.0, 146.0], [23.0, 125.0]]);
    ring.min(tail).min(number(p, n, [59.0, 51.0], [42.0, 32.0]))
}

fn bind(p: P, n: u8) -> f32 {
    let link = |a, b, r: f32| (segment(p, a, b) - r).abs() - 3.6;
    let mut top = link([49.0, 31.0], [80.0, 64.0], 17.5);
    let mut middle = link([88.0, 78.0], [56.0, 107.0], 14.5);
    let mut low = link([63.0, 122.0], [112.0, 134.0], 13.5);
    // each link passes once in front of the next and once behind it
    if p[0] > 84.0 { top = under(top, middle, 3.5) } else { middle = under(middle, top, 3.5) }
    if p[0] > 62.0 { middle = under(middle, low, 3.5) } else { low = under(low, middle, 3.5) }
    let num = number(p, n, [105.0, 22.0], [38.0, 31.0]);
    under(top, num, 4.0).min(middle).min(low).min(num)
}

fn ignore(p: P, n: u8) -> f32 {
    let r = [p[0] - 82.0, p[1] - 84.0];
    let ring = (r[0].hypot(r[1]) - 48.0).abs() - 5.0;
    let bar = segment(r, [-32.0, 32.0], [32.0, -32.0]) - 4.6;
    let num = number(p, n, [22.0, 22.0], [38.0, 31.0]);
    under(ring.min(bar), num, 4.0).min(num)
}

/// Three lines one inside the other. `d`: signed distance to the outer one, `step`: between two lines, `cut`: distance to the gaps of a line.
fn nested(d: f32, step: f32, cut: impl Fn(usize) -> f32) -> f32 {
    (0..3).map(|i| under((d + step * i as f32).abs() - 3.7, cut(i), 2.6)).fold(f32::MAX, f32::min)
}

fn square(p: P) -> (f32, f32) {
    let q = [(p[0] - 80.0).abs() - 38.0, (p[1] - 80.0).abs() - 38.0];
    let d = q[0].max(0.0).hypot(q[1].max(0.0)) + q[0].max(q[1]).min(0.0) - 14.0;
    (nested(d, 15.0, |_| f32::MAX), d)
}

fn circle(p: P) -> (f32, f32) {
    let r = [p[0] - 80.0, p[1] - 80.0];
    let d = r[0].hypot(r[1]) - 56.0;
    (nested(d, 14.5, |i| [r[0].abs(), r[1].abs(), f32::MAX][i]), d)
}

fn plus(p: P) -> (f32, f32) {
    let r = [(p[0] - 80.0).abs(), (p[1] - 80.0).abs()];
    let arm = |w: f32, l: f32, round: f32| {
        let one = |a: f32, b: f32| {
            let q = [a - l + round, b - w + round];
            q[0].max(0.0).hypot(q[1].max(0.0)) + q[0].max(q[1]).min(0.0) - round
        };
        one(r[0], r[1]).min(one(r[1], r[0]))
    };
    let d = arm(20.5, 58.0, 5.0);
    let inner = under(arm(8.5, 44.0, 4.0).abs() - 3.2, (r[0] - r[1]).abs() * 0.7, 2.2);
    ((d.abs() - 3.5).min(inner), d)
}

fn triangle(p: P) -> (f32, f32) {
    let d = polygon(p, &[[80.0, 34.0], [123.0, 109.0], [37.0, 109.0]]) - 15.0;
    let sides = segment(p, [80.0, 84.0], [80.0, 160.0]).min(segment(p, [80.0, 84.0], [14.0, 46.0])).min(segment(p, [80.0, 84.0], [146.0, 46.0]));
    let inside = |i: usize| if i == 0 { sides } else { f32::MAX };
    (nested(d, 15.0, inside), d)
}

/// The picture of a sign (1 to 17, the game's marking controller), straight alpha RGBA of `SIZE` x `SIZE`.
pub fn raster(sign: u8) -> Option<Vec<u8>> {
    let (glow, ink) = match sign {
        1..=5 | 15..=17 => ([0.96, 0.60, 0.05], [1.0, 1.0, 1.0]),
        6..=8 => ([0.50, 0.16, 0.72], [1.0, 0.98, 1.0]),
        9 | 10 => ([0.86, 0.04, 0.24], [1.0, 0.89, 0.90]),
        11..=14 => ([0.24, 0.62, 0.90], [1.0, 1.0, 1.0]),
        _ => return None,
    };
    // the ink, and the outline of what is tinted inside
    let shape = |p: P| match sign {
        1..=5 => (attack(p, sign), f32::MAX),
        6..=8 => (bind(p, sign - 5), f32::MAX),
        9 | 10 => (ignore(p, sign - 8), f32::MAX),
        11 => square(p),
        12 => circle(p),
        13 => plus(p),
        14 => triangle(p),
        _ => (attack(p, sign - 9), f32::MAX),
    };
    let px = BOX / SIZE as f32;
    let mut out = Vec::with_capacity(SIZE * SIZE * 4);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let p = [(x as f32 + 0.5) * px, (y as f32 + 0.5) * px];
            let (d, body) = shape(p);
            let core = (0.5 - d / px).clamp(0.0, 1.0);
            let halo = 0.82 * (-(d.max(0.0) / 6.2).powf(1.3)).exp();
            // the tint fades towards the middle, which stays open
            let tint = 0.62 * (0.5 - body / px).clamp(0.0, 1.0) * ((p[0] - 80.0).hypot(p[1] - 82.0) / 20.0 - 0.15).clamp(0.0, 1.0);
            let edge = p[0].min(p[1]).min(BOX - p[0]).min(BOX - p[1]);
            let back = halo.max(tint) * ((edge - 1.5 * px) / 8.0).clamp(0.0, 1.0);
            let alpha = core + (1.0 - core) * back;
            for i in 0..3 {
                let v = if alpha > 0.0 { (ink[i] * core + glow[i] * (1.0 - core) * back) / alpha } else { glow[i] };
                out.push((v * 255.0).round() as u8);
            }
            out.push((alpha * 255.0).round() as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sign_has_its_own_picture_inside_the_frame() {
        let all: Vec<_> = (1..=17).map(|s| raster(s).unwrap()).collect();
        for (i, a) in all.iter().enumerate() {
            assert_eq!(a.len(), SIZE * SIZE * 4);
            assert!(all[..i].iter().all(|b| a != b), "sign {}", i + 1);
            let edge = |x: usize, y: usize| a[(y * SIZE + x) * 4 + 3];
            assert!((0..SIZE).all(|k| edge(k, 0) == 0 && edge(k, SIZE - 1) == 0 && edge(0, k) == 0 && edge(SIZE - 1, k) == 0), "sign {} is cut", i + 1);
        }
        assert!(raster(0).is_none() && raster(18).is_none());
        // `XIVSIM_SIGN_SHEET=<file.rgba>`: the 17 pictures side by side, to look at them
        if let Some(path) = std::env::var_os("XIVSIM_SIGN_SHEET") {
            let sheet: Vec<u8> = (0..SIZE).flat_map(|y| all.iter().flat_map(move |a| a[y * SIZE * 4..(y + 1) * SIZE * 4].to_vec())).collect();
            std::fs::write(path, sheet).unwrap();
        }
    }
}
