//! Angles, frames and exact hit tests (01 §3, §10.3). Everything in yalms, game coordinates (x east, z south).
//!
//! Godot works in "sim units" = yalms × 2.3 centred on 0 (GLO:7, GLO:11-12). Constants written in sim units in the
//! GDScript sources are converted here with the conversion written next to the source.

use crate::types::Vec2;

/// Sim units per yalm (GLO:11).
pub const YALM: f64 = 2.3;
/// Arena centre in game coordinates (GLO:12).
pub const CENTER: Vec2 = Vec2::new(100.0, 100.0);

/// A game-coordinate position as Godot stores it: `global_position` is a float32 `Vector3` in sim units
/// (`xiv_to_sim`, GLO:154-159). Used where positions feed back into themselves frame after frame (bot pushes).
pub fn f32_stored(p: Vec2) -> Vec2 {
    let sx = ((p.x - CENTER.x) * YALM) as f32 as f64;
    let sz = ((p.z - CENTER.z) * YALM) as f32 as f64;
    Vec2::new(sx / YALM + CENTER.x, sz / YALM + CENTER.z)
}

/// A game-coordinate position as a Godot float32 `Vector2` in sim units (`xiv_to_sim`, GLO:154-159).
pub fn to_sim_f32(p: Vec2) -> (f32, f32) {
    (((p.x - CENTER.x) * YALM) as f32, ((p.z - CENTER.z) * YALM) as f32)
}

/// Back from float32 sim units to game coordinates (exact: every f32 is an f64).
pub fn from_sim_f32(x: f32, z: f32) -> Vec2 {
    Vec2::new(f64::from(x) / YALM + CENTER.x, f64::from(z) / YALM + CENTER.z)
}

/// `Vector2.distance_to` of two positions as Godot computes it: float32 sim units
/// (`Math::sqrt((x - b.x) * (x - b.x) + (y - b.y) * (y - b.y))` in `real_t`), returned in yalms.
pub fn distance_f32(a: Vec2, b: Vec2) -> f64 {
    let ((ax, az), (bx, bz)) = (to_sim_f32(a), to_sim_f32(b));
    let (dx, dz) = (ax - bx, az - bz);
    f64::from((dx * dx + dz * dz).sqrt()) / YALM
}

/// `pos += (target - pos).normalized() * step` with Godot float32 `Vector2` / `Vector3` arithmetic in sim units
/// (`Vector2::normalized`: `l = sqrt(x² + y²)`, `x /= l`, `y /= l`; the double `step` is converted to `real_t` before
/// the product). `step` in yalms.
pub fn step_toward_f32(pos: Vec2, target: Vec2, step: f64) -> Vec2 {
    let ((px, pz), (tx, tz)) = (to_sim_f32(pos), to_sim_f32(target));
    let (mut nx, mut nz) = (tx - px, tz - pz);
    let l2 = nx * nx + nz * nz;
    if l2 != 0.0 {
        let l = l2.sqrt();
        nx /= l;
        nz /= l;
    }
    let s = (step * YALM) as f32;
    from_sim_f32(px + nx * s, pz + nz * s)
}

/// `origin + (b - a).normalized() * step` with Godot float32 `Vector2` arithmetic in sim units (every point is a
/// `xv()` position, `step` a `yl()` length): P4:814 `p + (lb - p).normalized() * yl(..)` and P4:820-821
/// `p + (p - db).normalized() * yl(MARCH_Y)`. `step` in yalms; a zero `b - a` stays zero (`Vector2::normalized`).
pub fn offset_f32(origin: Vec2, a: Vec2, b: Vec2, step: f64) -> Vec2 {
    let ((ox, oz), (ax, az), (bx, bz)) = (to_sim_f32(origin), to_sim_f32(a), to_sim_f32(b));
    let (mut nx, mut nz) = (bx - ax, bz - az);
    let l2 = nx * nx + nz * nz;
    if l2 != 0.0 {
        let l = l2.sqrt();
        nx /= l;
        nz /= l;
    }
    let s = (step * YALM) as f32;
    from_sim_f32(ox + nx * s, oz + nz * s)
}

/// Shortest compass turn. At a half turn both arcs are equally short, so take the one through
/// north (through east for north/south endpoints). This matches the measured T1 and H2
/// turns in P2/m6 without letting platform-specific quaternion rounding decide their direction.
pub(crate) fn steering_turn_deg(face: f64, goal: f64) -> f64 {
    let turn = angle_difference_deg(face, goal);
    if (turn.abs() - 180.0).abs() > 1e-9 {
        return turn;
    }
    let heading = face.rem_euclid(360.0);
    if heading > 0.0 && heading <= 180.0 { -180.0 } else { 180.0 }
}

/// Player hitbox radius added to every zone (SEQ:686 `PLAYER_HITBOX_Y := 0.5`).
pub const PLAYER_HITBOX: f64 = 0.5;
/// Cone apex dead zone: SEQ:723 `d.length() < 0.01` (sim units).
pub const CONE_APEX_EPS: f64 = 0.01 / YALM;

/// Godot `fposmod` (math_funcs.h): result has the sign of `y`.
pub fn fposmod(x: f64, y: f64) -> f64 {
    let mut v = x % y;
    if (v < 0.0 && y > 0.0) || (v > 0.0 && y < 0.0) {
        v += y;
    }
    v + 0.0
}

/// Godot 4 `angle_difference(from, to)` (math_funcs.h): `d = fmod(to - from, TAU); fmod(2d, TAU) - d`,
/// result in [-PI, PI] (used by SEQ:536 and SEQ:725).
pub fn angle_difference(from: f64, to: f64) -> f64 {
    let tau = std::f64::consts::TAU;
    let d = (to - from) % tau;
    (2.0 * d) % tau - d
}

/// Same, in degrees.
pub fn angle_difference_deg(from_deg: f64, to_deg: f64) -> f64 {
    angle_difference(from_deg.to_radians(), to_deg.to_radians()).to_degrees()
}

/// Unit vector of a compass bearing in degrees (0 = north = -z, 90 = east): GLO:168-170.
pub fn bearing_dir(deg: f64) -> Vec2 {
    let r = deg.to_radians();
    Vec2::new(r.sin(), -r.cos())
}

/// Compass bearing of a direction: `fposmod(deg(atan2(v.x, -v.z)), 360)` (GLO:173-174).
pub fn bearing_of(v: Vec2) -> f64 {
    fposmod(v.x.atan2(-v.z).to_degrees(), 360.0)
}

/// `rel(offset, north, center)` (SEQ:671-673): `offset` (yalms, "relative north up") rotated by `north` degrees
/// clockwise seen from above (`Vector2.rotated`), added to `center`.
pub fn rel(offset: Vec2, north: f64, center: Vec2) -> Vec2 {
    center + offset.rotated(north.to_radians())
}

/// Distance of `c` to the segment [a, b] (SEQ:564-567). The `max(|seg|², 0.0001)` guard is in sim units² in Godot.
pub fn segment_distance(a: Vec2, b: Vec2, c: Vec2) -> f64 {
    let seg = b - a;
    let t = ((c - a).dot(seg) / seg.length_squared().max(SEG_EPS2)).clamp(0.0, 1.0);
    (a + seg * t).distance(c)
}

/// SEQ:529 / SEQ:566 `maxf(seg.length_squared(), 0.0001)` in sim units², converted to yalms².
pub const SEG_EPS2: f64 = 0.0001 / (YALM * YALM);

/// `|p - c| <= r + hitbox` (SEQ:715-716).
pub fn in_circle(p: Vec2, center: Vec2, r: f64, hitbox: f64) -> bool {
    p.distance(center) <= r + hitbox
}

/// Cone from `origin` along `bearing`, radius `r`, total opening `angle_deg` (SEQ:719-728). The hitbox widens the
/// cone by `asin(hitbox / L)` on each side.
pub fn in_cone(p: Vec2, origin: Vec2, bearing: f64, r: f64, angle_deg: f64, hitbox: f64) -> bool {
    let d = p - origin;
    let l = d.length();
    if l > r + hitbox {
        return false;
    }
    if l < CONE_APEX_EPS {
        return true;
    }
    let diff = angle_difference(bearing.to_radians(), bearing_of(d).to_radians()).abs();
    let side = (hitbox / l).clamp(0.0, 1.0).asin();
    diff <= (angle_deg / 2.0).to_radians() + side
}

/// Rectangle starting at `origin`, `length` along `bearing`, total width `width` (SEQ:732-738).
pub fn in_rect(p: Vec2, origin: Vec2, bearing: f64, length: f64, width: f64, hitbox: f64) -> bool {
    let fwd = bearing_dir(bearing);
    let r = p - origin;
    let along = r.dot(fwd);
    let side = r.dot(Vec2::new(-fwd.z, fwd.x)).abs();
    along >= -hitbox && along <= length + hitbox && side <= width / 2.0 + hitbox
}

/// Donut: `inner - hitbox <= |p - c| <= outer + hitbox` (01 §10.3; to be checked against P4:2149 when P4 is ported).
pub fn in_donut(p: Vec2, center: Vec2, inner: f64, outer: f64, hitbox: f64) -> bool {
    let d = p.distance(center);
    d >= inner - hitbox && d <= outer + hitbox
}

/// Exact test of a [`crate::world::Shape`] placed at `origin` facing `bearing`.
pub fn in_shape(p: Vec2, shape: &crate::world::Shape, origin: Vec2, bearing: f64, hitbox: f64) -> bool {
    use crate::world::Shape;
    match *shape {
        Shape::Circle { r } => in_circle(p, origin, r, hitbox),
        Shape::Cone { r, angle_deg } => in_cone(p, origin, bearing, r, angle_deg, hitbox),
        Shape::Rect { length, width } => in_rect(p, origin, bearing, length, width, hitbox),
        Shape::Donut { inner, outer } => in_donut(p, origin, inner, outer, hitbox),
    }
}

/// True when the character at `pos` whose model looks at `face` faces `point` within ±`half_deg` (SEQ:703-712).
/// `face = None` (no model) -> false, like SEQ:705-706. The 0.01 sim guards are converted to yalms.
pub fn faces(pos: Vec2, face: Option<f64>, point: Vec2, half_deg: f64) -> bool {
    let Some(face) = face else { return false };
    let forward = bearing_dir(face); // unit length: the `forward.length() < 0.01` branch cannot happen
    let to = point - pos;
    if to.length() < 0.01 / YALM {
        return true;
    }
    // Vector2.angle_to = atan2(cross, dot)
    let cross = forward.x * to.z - forward.z * to.x;
    let ang = cross.atan2(forward.dot(to));
    ang.to_degrees().abs() <= half_deg
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, eps: f64) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn bearing_dir_and_bearing_of_follow_the_compass() {
        // GLO:168-174: 0 = north = -z, 90 = east = +x.
        let n = bearing_dir(0.0);
        assert!(close(n.x, 0.0, 1e-12) && close(n.z, -1.0, 1e-12));
        let e = bearing_dir(90.0);
        assert!(close(e.x, 1.0, 1e-12) && close(e.z, 0.0, 1e-12));
        assert!(close(bearing_of(Vec2::new(0.0, -1.0)), 0.0, 1e-12));
        assert!(close(bearing_of(Vec2::new(1.0, 0.0)), 90.0, 1e-12));
        assert!(close(bearing_of(Vec2::new(0.0, 1.0)), 180.0, 1e-12));
        assert!(close(bearing_of(Vec2::new(-1.0, 0.0)), 270.0, 1e-12));
        for d in [0.0, 12.5, 135.0, 223.4, 359.0] {
            assert!(close(bearing_of(bearing_dir(d)), d, 1e-9));
        }
    }

    #[test]
    fn bearing_to_centre_matches_oracle() {
        // 01 §14.3 (measured, ORA m3 f = 30): r1 at (104.9497, 94.7674) turns to 223.4089° when it arrives
        // (look_at_direction(ZERO) = arena centre). Positions are 4-decimal journal values.
        let b = bearing_of(CENTER - Vec2::new(104.9497, 94.7674));
        assert!(close(b, 223.4089, 2e-3), "{b}");
    }

    #[test]
    fn angle_difference_wraps() {
        // Godot angle_difference: shortest signed angle, in [-PI, PI].
        assert!(close(angle_difference_deg(350.0, 10.0), 20.0, 1e-9));
        assert!(close(angle_difference_deg(10.0, 350.0), -20.0, 1e-9));
        assert!(close(angle_difference_deg(0.0, 180.0).abs(), 180.0, 1e-9));
        assert!(close(angle_difference_deg(90.0, 90.0), 0.0, 1e-12));
    }

    #[test]
    fn half_turns_follow_a_stable_compass_rule() {
        // ORA p2/m6 f = 30: t1 turns from 180° through 171°, h2 from 270° through 279°.
        assert_eq!(steering_turn_deg(180.0, 0.0), -180.0);
        assert_eq!(steering_turn_deg(270.0, 90.0), 180.0);
        assert_eq!(steering_turn_deg(-90.0, 90.0 + 1e-11), 180.0);
        assert_eq!(steering_turn_deg(45.0, 225.0), -180.0);
        assert!(steering_turn_deg(45.0, 224.99) > 0.0);
        assert!(steering_turn_deg(45.0, 225.01) < 0.0);
    }

    #[test]
    fn bot_turn_step_matches_oracle() {
        // 01 §14.3 (measured, ORA m3 h1 f = 202): 212.7995° -> 219.3112°, 5 % of a 130.25° gap (PCH:194 slerp 0.05).
        let face = 212.7995;
        let goal = face + 130.25;
        let next = fposmod(face + 0.05 * angle_difference_deg(face, goal), 360.0);
        assert!(close(next, 219.3112, 2e-3), "{next}");
    }

    #[test]
    fn rel_rotates_clockwise() {
        // SEQ:671-673 (Vector2.rotated): north offset (0, -1) turned by 90° points east.
        let p = rel(Vec2::new(0.0, -1.0), 90.0, CENTER);
        assert!(close(p.x, 101.0, 1e-12) && close(p.z, 100.0, 1e-12));
        let q = rel(Vec2::new(2.0, 0.0), 180.0, CENTER);
        assert!(close(q.x, 98.0, 1e-12) && close(q.z, 100.0, 1e-12));
    }

    #[test]
    fn circle_counts_the_player_hitbox() {
        // SEQ:715-716: dist <= r + 0.5.
        let c = CENTER;
        assert!(in_circle(Vec2::new(105.5, 100.0), c, 5.0, PLAYER_HITBOX));
        assert!(!in_circle(Vec2::new(105.5 + 1e-9, 100.0), c, 5.0, PLAYER_HITBOX));
        assert!(!in_circle(Vec2::new(105.5, 100.0), c, 5.0, 0.0));
    }

    #[test]
    fn cone_radius_apex_and_side_widening() {
        // SEQ:719-728. Cone 90° facing north from the centre, radius 10.
        let o = CENTER;
        let at = |deg: f64, l: f64| o + bearing_dir(deg) * l;
        // radius: L <= r + H
        assert!(in_cone(at(0.0, 10.5), o, 0.0, 10.0, 90.0, PLAYER_HITBOX));
        assert!(!in_cone(at(0.0, 10.5 + 1e-9), o, 0.0, 10.0, 90.0, PLAYER_HITBOX));
        // side widening at L = 2: asin(0.5 / 2) = 14.4775°, limit 45 + 14.4775 = 59.4775°
        let lim = 45.0 + (0.5f64 / 2.0).asin().to_degrees();
        assert!(in_cone(at(lim - 0.01, 2.0), o, 0.0, 10.0, 90.0, PLAYER_HITBOX));
        assert!(!in_cone(at(lim + 0.01, 2.0), o, 0.0, 10.0, 90.0, PLAYER_HITBOX));
        assert!(in_cone(at(-(lim - 0.01), 2.0), o, 0.0, 10.0, 90.0, PLAYER_HITBOX));
        // L <= H: asin(clamp(H / L)) = 90° -> half angle + 90°
        assert!(in_cone(at(104.9, 0.4), o, 0.0, 10.0, 30.0, PLAYER_HITBOX));
        assert!(!in_cone(at(105.1, 0.4), o, 0.0, 10.0, 30.0, PLAYER_HITBOX));
        // apex: L < 0.01 sim = 0.004348 y -> always inside (SEQ:723), even with no hitbox
        assert!(in_cone(at(180.0, 0.004), o, 0.0, 10.0, 30.0, 0.0));
        assert!(!in_cone(at(180.0, 0.005), o, 0.0, 10.0, 30.0, 0.0));
        // bearing wrap: cone facing 350° contains 10°
        assert!(in_cone(at(10.0, 5.0), o, 350.0, 10.0, 45.0, 0.0));
    }

    #[test]
    fn rect_bounds_with_hitbox() {
        // SEQ:732-738: -H <= along <= length + H, |side| <= width / 2 + H. Rect 10 long, 6 wide, facing east.
        let o = CENTER;
        assert!(in_rect(Vec2::new(99.5, 100.0), o, 90.0, 10.0, 6.0, PLAYER_HITBOX));
        assert!(!in_rect(Vec2::new(99.49, 100.0), o, 90.0, 10.0, 6.0, PLAYER_HITBOX));
        assert!(in_rect(Vec2::new(110.5, 100.0), o, 90.0, 10.0, 6.0, PLAYER_HITBOX));
        assert!(!in_rect(Vec2::new(110.51, 100.0), o, 90.0, 10.0, 6.0, PLAYER_HITBOX));
        assert!(in_rect(Vec2::new(105.0, 103.49), o, 90.0, 10.0, 6.0, PLAYER_HITBOX));
        assert!(!in_rect(Vec2::new(105.0, 103.51), o, 90.0, 10.0, 6.0, PLAYER_HITBOX));
        assert!(in_rect(Vec2::new(105.0, 96.51), o, 90.0, 10.0, 6.0, PLAYER_HITBOX));
        assert!(!in_rect(Vec2::new(105.0, 96.49), o, 90.0, 10.0, 6.0, PLAYER_HITBOX));
    }

    #[test]
    fn donut_band() {
        // 01 §10.3: inner - H <= d <= outer + H.
        let c = CENTER;
        assert!(!in_donut(Vec2::new(104.49, 100.0), c, 5.0, 10.0, PLAYER_HITBOX));
        assert!(in_donut(Vec2::new(104.5, 100.0), c, 5.0, 10.0, PLAYER_HITBOX));
        assert!(in_donut(Vec2::new(110.5, 100.0), c, 5.0, 10.0, PLAYER_HITBOX));
        assert!(!in_donut(Vec2::new(110.51, 100.0), c, 5.0, 10.0, PLAYER_HITBOX));
    }

    #[test]
    fn segment_distance_clamps() {
        // SEQ:564-567.
        let a = Vec2::new(0.0, 0.0);
        let b = Vec2::new(10.0, 0.0);
        assert!(close(segment_distance(a, b, Vec2::new(5.0, 3.0)), 3.0, 1e-12));
        assert!(close(segment_distance(a, b, Vec2::new(-4.0, 3.0)), 5.0, 1e-12));
        assert!(close(segment_distance(a, b, Vec2::new(13.0, 4.0)), 5.0, 1e-12));
        // degenerate segment: distance to the point
        assert!(close(segment_distance(a, a, Vec2::new(3.0, 4.0)), 5.0, 1e-12));
    }

    #[test]
    fn faces_half_angle() {
        // SEQ:703-712, default 45°.
        let pos = CENTER;
        assert!(faces(pos, Some(0.0), Vec2::new(100.0, 90.0), 45.0));
        assert!(faces(pos, Some(0.0), pos + bearing_dir(44.9) * 5.0, 45.0));
        assert!(!faces(pos, Some(0.0), pos + bearing_dir(45.1) * 5.0, 45.0));
        assert!(!faces(pos, None, Vec2::new(100.0, 90.0), 45.0));
    }

    #[test]
    fn fposmod_sign() {
        assert_eq!(fposmod(-10.0, 360.0), 350.0);
        assert_eq!(fposmod(370.0, 360.0), 10.0);
        assert_eq!(fposmod(-0.0, 360.0), 0.0);
    }
}
