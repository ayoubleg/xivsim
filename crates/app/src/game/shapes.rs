//! Flat ground meshes of the placeholder world: telegraph shapes (circle, cone, rect, donut), rings and the frame
//! conventions. Pure functions (no Bevy world access), unit-tested.
//!
//! Frames (01 §3, `geom.rs`): game coordinates are yalms, x east, z south, y up, arena centre (100, 100), compass
//! bearings clockwise from north (0 = north = -z, 90 = east). Bevy world = game coordinates minus the arena centre,
//! no mirror: Bevy +X = east, Bevy -Z = north, +Y up (right-handed, like the game frame). A camera looking north
//! therefore sees east on its right, as in the game.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, Mesh, PrimitiveTopology};
use bevy::prelude::{Quat, Vec3};
use xivsim_sim_core::{geom::CENTER, Shape, Vec2 as GVec2};

/// Segments of a full circle (placeholder smoothness: 1 segment per 5.6 deg).
pub const CIRCLE_SEGMENTS: usize = 64;

/// Game ground position + height -> Bevy world.
pub fn to_world(p: GVec2, y: f64) -> Vec3 {
    Vec3::new((p.x - CENTER.x) as f32, y as f32, (p.z - CENTER.z) as f32)
}

/// Bevy world -> game ground position (picking, later; tested now so both directions stay in step).
#[allow(dead_code)]
pub fn to_game(v: Vec3) -> GVec2 {
    GVec2::new(v.x as f64 + CENTER.x, v.z as f64 + CENTER.z)
}

/// Rotation of a local mesh whose forward is -Z (north) so it points at compass `bearing_deg` (clockwise from above).
pub fn bearing_rot(bearing_deg: f64) -> Quat {
    Quat::from_rotation_y(-(bearing_deg as f32).to_radians())
}

/// Unit ground vector of a compass bearing in Bevy (x, z): (sin b, -cos b) (`geom::bearing_dir`).
pub fn bearing_vec(bearing_deg: f64) -> Vec3 {
    let b = (bearing_deg as f32).to_radians();
    Vec3::new(b.sin(), 0.0, -b.cos())
}

/// Vertices (x, z) and triangle indices of a flat shape in its local frame: origin at the shape origin, forward -Z.
pub fn shape_geometry(shape: &Shape) -> (Vec<[f32; 2]>, Vec<u32>) {
    match *shape {
        Shape::Circle { r } => sector(r as f32, 360.0),
        Shape::Cone { r, angle_deg } => sector(r as f32, angle_deg as f32),
        Shape::Rect { length, width } => {
            let (l, h) = (length as f32, width as f32 * 0.5);
            // from the origin along the bearing (SEQ:732-738): z from 0 to -length, full width centred
            // clockwise seen from above, like the sector and ring generators (flat_mesh reverses all of them)
            (vec![[-h, 0.0], [h, 0.0], [h, -l], [-h, -l]], vec![0, 2, 1, 0, 3, 2])
        }
        Shape::Donut { inner, outer } => ring(inner as f32, outer as f32, CIRCLE_SEGMENTS),
    }
}

/// Disc (360) or sector of total opening `angle_deg` centred on -Z, apex at the origin.
pub fn sector(r: f32, angle_deg: f32) -> (Vec<[f32; 2]>, Vec<u32>) {
    let full = angle_deg >= 359.999;
    let a = angle_deg.clamp(0.0, 360.0).to_radians();
    let n = if full { CIRCLE_SEGMENTS } else { ((angle_deg / 360.0 * CIRCLE_SEGMENTS as f32).ceil() as usize).max(4) };
    let mut v = vec![[0.0, 0.0]];
    for i in 0..=n {
        // angle measured clockwise from -Z (north) seen from above, like a bearing
        let t = -a * 0.5 + a * i as f32 / n as f32;
        v.push([r * t.sin(), -r * t.cos()]);
    }
    let mut idx = Vec::new();
    for i in 0..n as u32 {
        idx.extend_from_slice(&[0, i + 1, i + 2]);
    }
    (v, idx)
}

/// Annulus between `inner` and `outer`.
pub fn ring(inner: f32, outer: f32, n: usize) -> (Vec<[f32; 2]>, Vec<u32>) {
    let mut v = Vec::with_capacity(2 * (n + 1));
    for i in 0..=n {
        let t = std::f32::consts::TAU * i as f32 / n as f32;
        let (s, c) = t.sin_cos();
        v.push([inner * s, -inner * c]);
        v.push([outer * s, -outer * c]);
    }
    let mut idx = Vec::new();
    for i in 0..n as u32 {
        let (a, b, c, d) = (2 * i, 2 * i + 1, 2 * i + 2, 2 * i + 3);
        idx.extend_from_slice(&[a, b, d, a, d, c]);
    }
    (v, idx)
}

/// Flat mesh (normals up) from 2D geometry at height `y`. The generators above wind their triangles clockwise seen
/// from above (bearings turn clockwise); Bevy's front face is counter-clockwise, so the order is reversed here: a lit,
/// double-sided material would otherwise light the floor from below (flipped normal, black floor, seen on the first
/// captures).
pub fn flat_mesh((v, mut idx): (Vec<[f32; 2]>, Vec<u32>), y: f32) -> Mesh {
    for t in idx.chunks_mut(3) {
        t.swap(1, 2);
    }
    let pos: Vec<[f32; 3]> = v.iter().map(|p| [p[0], y, p[1]]).collect();
    let n = pos.len();
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0f32, 1.0, 0.0]; n])
        .with_inserted_indices(Indices::U32(idx))
}

const AID_SEGMENTS: usize = 128;

/// Opacity and brightness are baked in concentric strips. Only the outermost strip is the bright rim.
pub(super) fn telegraph_aid_mesh(shape: Shape, palette: [[f32; 4]; 4]) -> Option<Mesh> {
    let mut surface = AidSurface::default();
    match shape {
        Shape::Circle { r } => surface.sector(r as f32, 360.0)?,
        Shape::Cone { r, angle_deg } => surface.sector(r as f32, angle_deg as f32)?,
        Shape::Donut { inner, outer } if inner == 0.0 => surface.sector(outer as f32, 360.0)?,
        Shape::Donut { inner, outer } => surface.annulus(inner as f32, outer as f32)?,
        Shape::Rect { length, width } => surface.rect(length as f32, width as f32 * 0.5)?,
    }
    let AidSurface { vertices, triangles, shades } = surface;
    Some(flat_mesh((vertices, triangles), 0.0).with_inserted_attribute(
        Mesh::ATTRIBUTE_COLOR,
        shades.into_iter().map(|s| palette[s]).collect::<Vec<_>>(),
    ))
}

#[derive(Default)]
struct AidSurface {
    vertices: Vec<[f32; 2]>,
    triangles: Vec<u32>,
    shades: Vec<usize>,
}

/// Distances from the boundary where the fill, shoulder and line start.
fn aid_band(size: f32) -> [f32; 4] {
    [(size * 0.65).min(0.95), (size * 0.33).min(0.42), (size * 0.16).min(0.15), 0.0]
}

impl AidSurface {
    fn vertex(&mut self, p: [f32; 2], shade: usize) {
        self.vertices.push(p);
        self.shades.push(shade);
    }

    /// Connect two successive strips. A closed strip reuses its first vertex at the join.
    fn join(&mut self, n: usize, wrap: bool) {
        let n = n as u32;
        let first = self.vertices.len() as u32 - 2 * n;
        for i in 0..if wrap { n } else { n - 1 } {
            let a = first + i;
            let b = first + (i + 1) % n;
            self.triangles.extend_from_slice(&[a, a + n, b + n, a, b + n, b]);
        }
    }

    fn rect(&mut self, length: f32, half_width: f32) -> Option<()> {
        if !(length.is_finite() && half_width.is_finite() && length > 0.0 && half_width > 0.0) {
            return None;
        }
        for (shade, inset) in aid_band(half_width.min(length * 0.5)).into_iter().enumerate() {
            let x = half_width - inset;
            for p in [[-x, -inset], [-x, inset - length], [x, inset - length], [x, -inset]] {
                self.vertex(p, shade);
            }
            if shade == 0 {
                self.triangles.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
            } else {
                self.join(4, true);
            }
        }
        Some(())
    }

    fn sector(&mut self, radius: f32, degrees: f32) -> Option<()> {
        if !(radius.is_finite() && degrees.is_finite() && radius > 0.0 && degrees > 0.0) {
            return None;
        }
        let wrap = degrees >= 360.0;
        let half_angle = degrees.min(360.0).to_radians() * 0.5;
        let steps = ((degrees.min(360.0) * AID_SEGMENTS as f32 / 360.0).ceil() as usize).max(4);
        let directions: Vec<_> = if wrap {
            (0..steps).map(|i| (polar_direction(-half_angle + 2.0 * half_angle * i as f32 / steps as f32), 0)).collect()
        } else {
            // The sides of the sector have their own narrow rim and fade into the interior.
            let offsets = aid_band((half_angle * radius).min(radius)).map(|d| d / radius);
            let middle = half_angle - offsets[0];
            (1..=3)
                .rev()
                .map(|s| (-half_angle + offsets[s], s))
                .chain((0..=steps).map(|i| (-middle + 2.0 * middle * i as f32 / steps as f32, 0)))
                .chain((1..=3).map(|s| (half_angle - offsets[s], s)))
                .map(|(angle, shade)| (polar_direction(angle), shade))
                .collect()
        };
        self.vertex([0.0, 0.0], if wrap { 0 } else { 2 });
        let n = directions.len() as u32;
        for (shade, r) in std::iter::once((0, radius * 0.1))
            .chain(aid_band(radius).into_iter().enumerate().map(|(s, d)| (s, radius - d)))
        {
            let first = self.vertices.len() == 1;
            for &([x, z], side) in &directions {
                self.vertex([x * r, z * r], shade.max(side));
            }
            if first {
                for i in 0..if wrap { n } else { n - 1 } {
                    self.triangles.extend_from_slice(&[0, i + 1, (i + 1) % n + 1]);
                }
            } else {
                self.join(n as usize, wrap);
            }
        }
        Some(())
    }

    fn annulus(&mut self, inner: f32, outer: f32) -> Option<()> {
        if !(inner.is_finite() && outer.is_finite() && inner > 0.0 && outer > inner) {
            return None;
        }
        // The hole is circumscribed so no chord intrudes into the safe region. For a very thin
        // annulus, add segments until the inner and outer polygons can be drawn without crossing.
        let mut n = AID_SEGMENTS;
        let polygon_radius = |n: usize| inner / (std::f32::consts::PI / n as f32).cos();
        while polygon_radius(n) >= outer && n < 2048 {
            n *= 2;
        }
        let inner_edge = polygon_radius(n);
        if inner_edge >= outer {
            return None;
        }
        let band = aid_band((outer - inner_edge) * 0.5);
        let inner_strips = (0..4).rev().map(|s| (s, inner_edge + band[s]));
        let outer_strips = (0..4).map(|s| (s, outer - band[s]));
        for (shade, radius) in inner_strips.chain(outer_strips) {
            for i in 0..n {
                let [x, z] = polar_direction(std::f32::consts::TAU * i as f32 / n as f32);
                self.vertex([radius * x, radius * z], shade);
            }
            if self.vertices.len() > n {
                self.join(n, true);
            }
        }
        Some(())
    }
}

fn polar_direction(angle: f32) -> [f32; 2] {
    let (s, c) = angle.sin_cos();
    [s, -c]
}

/// Area of 2D triangles (tests).
#[cfg(test)]
fn area((v, idx): &(Vec<[f32; 2]>, Vec<u32>)) -> f32 {
    idx.chunks(3)
        .map(|t| {
            let (a, b, c) = (v[t[0] as usize], v[t[1] as usize], v[t[2] as usize]);
            0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs()
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_sim_core::geom;

    #[test]
    fn frame_matches_the_game_compass() {
        // north of the centre is Bevy -Z, east is +X (01 §3, geom::bearing_dir)
        let n = to_world(GVec2::new(100.0, 90.0), 0.0);
        assert!(n.z < 0.0 && n.x.abs() < 1e-6);
        let e = to_world(GVec2::new(110.0, 100.0), 0.0);
        assert!(e.x > 0.0 && e.z.abs() < 1e-6);
        for b in [0.0, 45.0, 90.0, 180.0, 270.0, 333.0] {
            let g = geom::bearing_dir(b);
            let v = bearing_vec(b);
            assert!((v.x as f64 - g.x).abs() < 1e-6 && (v.z as f64 - g.z).abs() < 1e-6, "bearing {b}");
            // a mesh pointing north rotated by bearing_rot points along the bearing
            let r = bearing_rot(b) * Vec3::NEG_Z;
            assert!((r - v).length() < 1e-5, "rot {b}: {r:?} vs {v:?}");
            // and the game frame agrees with geom::bearing_of
            assert!((geom::angle_difference_deg(geom::bearing_of(g), b)).abs() < 1e-9);
        }
        assert_eq!(to_game(to_world(GVec2::new(93.0, 107.5), 0.0)), GVec2::new(93.0, 107.5));
    }

    /// Every triangle of a flat mesh faces up (counter-clockwise seen from +Y = Bevy's front face).
    #[test]
    fn flat_meshes_face_up() {
        for s in [Shape::Circle { r: 3.0 }, Shape::Cone { r: 5.0, angle_deg: 60.0 }, Shape::Rect { length: 4.0, width: 2.0 }, Shape::Donut { inner: 2.0, outer: 6.0 }] {
            let m = flat_mesh(shape_geometry(&s), 0.0);
            let Some(bevy::mesh::VertexAttributeValues::Float32x3(pos)) = m.attribute(Mesh::ATTRIBUTE_POSITION) else { panic!() };
            let Some(Indices::U32(idx)) = m.indices() else { panic!() };
            for t in idx.chunks(3) {
                let (a, b, c) = (Vec3::from(pos[t[0] as usize]), Vec3::from(pos[t[1] as usize]), Vec3::from(pos[t[2] as usize]));
                let n = (b - a).cross(c - a);
                assert!(n.y >= 0.0, "{s:?}: triangle {t:?} faces down");
            }
        }
    }

    #[test]
    fn shapes_have_the_sim_extent() {
        let pi = std::f32::consts::PI;
        // polygonal disc: area within 0.5 % of pi r^2 (64 segments)
        let c = shape_geometry(&Shape::Circle { r: 5.0 });
        assert!((area(&c) - pi * 25.0).abs() / (pi * 25.0) < 0.005);
        // cone of 90 deg pointing north: every vertex inside the cone test of geom (no hitbox)
        let k = shape_geometry(&Shape::Cone { r: 10.0, angle_deg: 90.0 });
        assert!((area(&k) - pi * 100.0 / 4.0).abs() / (pi * 25.0) < 0.01);
        for p in &k.0[1..] {
            let gp = GVec2::new(100.0 + p[0] as f64 * 0.999, 100.0 + p[1] as f64 * 0.999);
            assert!(geom::in_cone(gp, CENTER, 0.0, 10.0, 90.0, 0.0), "{p:?}");
        }
        // rect: length along -Z, full width
        let r = shape_geometry(&Shape::Rect { length: 40.0, width: 8.0 });
        assert!((area(&r) - 320.0).abs() < 1e-3);
        assert!(r.0.iter().all(|p| p[1] <= 0.0 && p[1] >= -40.0 && p[0].abs() <= 4.0));
        let gp = GVec2::new(100.0 + 3.9, 100.0 - 39.0);
        assert!(geom::in_rect(gp, CENTER, 0.0, 40.0, 8.0, 0.0));
        // donut
        let d = shape_geometry(&Shape::Donut { inner: 5.0, outer: 20.0 });
        let want = pi * (400.0 - 25.0);
        assert!((area(&d) - want).abs() / want < 0.005);
    }

    #[test]
    fn aid_mesh_covers_the_shape_once_and_stays_inside() {
        use bevy::mesh::VertexAttributeValues;
        use std::collections::BTreeMap;

        let pi = std::f64::consts::PI;
        let cases = [
            (Shape::Circle { r: 5.0 }, 25.0 * pi, AID_SEGMENTS),
            (Shape::Cone { r: 12.0, angle_deg: 135.0 }, 54.0 * pi, 64),
            (Shape::Cone { r: 12.0, angle_deg: 270.0 }, 108.0 * pi, 112),
            (Shape::Rect { length: 60.0, width: 7.0 }, 420.0, 4),
            (Shape::Donut { inner: 5.0, outer: 8.0 }, 39.0 * pi, 2 * AID_SEGMENTS),
        ];
        for (shape, expected_area, boundary_edges) in cases {
            let palette = [[0.0, 0.0, 0.0, 0.1], [0.2, 0.0, 0.0, 0.3], [0.6, 0.0, 0.0, 0.7], [1.0, 1.0, 1.0, 1.0]];
            let mesh = telegraph_aid_mesh(shape, palette).unwrap();
            let Some(VertexAttributeValues::Float32x3(positions)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { panic!() };
            let Some(VertexAttributeValues::Float32x4(colors)) = mesh.attribute(Mesh::ATTRIBUTE_COLOR) else { panic!() };
            let Some(Indices::U32(indices)) = mesh.indices() else { panic!() };
            assert_eq!(colors.len(), positions.len());
            assert!(colors.contains(&palette[0]));

            let mut edges = BTreeMap::new();
            let mut area = 0.0;
            for triangle in indices.chunks_exact(3) {
                let [a, b, c] = [triangle[0], triangle[1], triangle[2]];
                let [p, q, r] = [a, b, c].map(|i| Vec3::from(positions[i as usize]));
                let twice_area = (q - p).cross(r - p).y;
                assert!(twice_area > 0.0, "{shape:?}: winding");
                area += f64::from(twice_area) * 0.5;
                for (u, v) in [(a, b), (b, c), (c, a)] {
                    *edges.entry((u.min(v), u.max(v))).or_insert(0) += 1;
                }
                for sample in [p, q, r, (p + q) * 0.5, (q + r) * 0.5, (r + p) * 0.5, (p + q + r) / 3.0] {
                    let point = GVec2::new(sample.x as f64, sample.z as f64);
                    assert!(geom::in_shape(point, &shape, GVec2::new(0.0, 0.0), 0.0, 0.00001), "{shape:?}: {point:?}");
                }
            }
            assert!((area / expected_area - 1.0).abs() < 0.001, "{shape:?}: area {area} vs {expected_area}");
            assert!(edges.values().all(|&count| count <= 2));
            assert_eq!(edges.values().filter(|&&count| count == 1).count(), boundary_edges, "{shape:?}: seam");
            for ((a, b), count) in edges {
                if count == 1 {
                    // The sides of a cone meet at a single apex, one shade below the rim.
                    for i in [a, b] {
                        if !matches!(shape, Shape::Cone { .. }) || i != 0 {
                            assert_eq!(colors[i as usize], palette[3]);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn aid_mesh_handles_degenerate_shapes() {
        let palette = [[1.0; 4]; 4];
        for shape in [
            Shape::Circle { r: 0.0 },
            Shape::Cone { r: 1.0, angle_deg: f64::NAN },
            Shape::Rect { length: 3.0, width: 0.0 },
            Shape::Donut { inner: 4.0, outer: 4.0 },
            Shape::Donut { inner: -1.0, outer: 4.0 },
        ] {
            assert!(telegraph_aid_mesh(shape, palette).is_none(), "{shape:?}");
        }
        assert!(telegraph_aid_mesh(Shape::Donut { inner: 0.0, outer: 4.0 }, palette).is_some());
        assert!(telegraph_aid_mesh(Shape::Donut { inner: 3.0, outer: 3.0001 }, palette).is_some());
    }
}
