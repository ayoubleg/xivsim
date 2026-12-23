//! Procedural platform trim. The inner edge stays at the gameplay limit, even at a square corner.
//! One static unlit mesh per arena. No texture, light, depth copy or per-frame animation.
use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use xivsim_sim_core::ArenaShape;

type Rgba = [f32; 4];

#[derive(Default)]
struct Trim {
    points: Vec<[f32; 3]>,
    colors: Vec<Rgba>,
    indices: Vec<u32>,
}

impl Trim {
    fn push(&mut self, p: Vec3, color: Rgba) {
        self.points.push(p.to_array());
        self.colors.push(color);
    }

    /// The two vertices on each ray connect to the next ray, with the last one closing the contour.
    fn band(&mut self, directions: &[Vec3], a: (f32, f32, Rgba), b: (f32, f32, Rgba)) {
        let start = self.points.len() as u32;
        for (i, &dir) in directions.iter().enumerate() {
            let j = self.points.len() as u32;
            let k = if i + 1 == directions.len() {
                start
            } else {
                j + 2
            };
            self.push(dir * a.0 + Vec3::Y * a.1, a.2);
            self.push(dir * b.0 + Vec3::Y * b.1, b.2);
            self.indices.extend([j, j + 1, k, k, j + 1, k + 1]);
        }
    }

    /// Small highlights along the rail. In a nearly vertical view only the ground line remains.
    fn marker(&mut self, p: Vec3, tangent: Vec3, rgb: Rgba, hot: Rgba) {
        let k = self.points.len() as u32;
        self.push(p, rgb);
        self.push(p + Vec3::Y * 0.34 - tangent * 0.055, hot);
        self.push(p + Vec3::Y * 0.71, rgb);
        self.push(p + Vec3::Y * 0.34 + tangent * 0.055, hot);
        self.indices.extend([k, k + 1, k + 2, k, k + 2, k + 3]);
    }

    fn finish(self) -> Mesh {
        let n = self.points.len();
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.points)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0., 1., 0.]; n])
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colors)
        .with_inserted_indices(Indices::U32(self.indices))
    }
}

pub(super) fn mesh(shape: ArenaShape, width: f32, tint: Option<[f64; 4]>) -> Mesh {
    let square = matches!(shape, ArenaShape::Square { .. });
    let r = shape.half_extent() as f32;
    let directions = if square {
        vec![
            Vec3::new(-1., 0., -1.),
            Vec3::new(1., 0., -1.),
            Vec3::new(1., 0., 1.),
            Vec3::new(-1., 0., 1.),
        ]
    } else {
        (0..256)
            .map(|i| {
                let (s, c) = (std::f32::consts::TAU * i as f32 / 256.).sin_cos();
                Vec3::new(s, 0., -c)
            })
            .collect()
    };
    let mut trim = Trim::default();
    let Some(tint) = tint else {
        trim.band(&directions, (r, 0., [1.; 4]), (r + width, 0., [1.; 4]));
        return trim.finish();
    };
    let [red, green, blue, alpha] = tint.map(|v| v as f32);
    let glow = |a| [red, green, blue, alpha * a];
    let gold = [1., 0.63, 0.18, alpha];
    let hot = [1.35, 1.28, 1.05, alpha];
    for pair in [
        (r, 0., gold),
        (r + 0.06, 0., hot),
        (r + 0.14, 0., hot),
        (r + width, 0., glow(0.55)),
        (r + width * 2., 0., glow(0.)),
    ]
    .windows(2)
    {
        trim.band(&directions, pair[0], pair[1]);
    }
    let at = r + width * 0.54;
    trim.band(&directions, (at, 0., glow(0.55)), (at, 1.06, glow(0.)));
    trim.band(&directions, (at, 0.30, glow(0.9)), (at, 0.35, hot));
    let markers = if square { 32 } else { 1 };
    for i in 0..directions.len() {
        if !square && i % 2 == 1 {
            continue;
        }
        let a = directions[i];
        let b = directions[(i + 1) % directions.len()];
        for j in 0..markers {
            let p = a.lerp(b, j as f32 / markers as f32) * at;
            trim.marker(p, (b - a).normalize(), glow(0.35), hot);
        }
    }
    trim.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_square_border_leaves_every_corner_playable() {
        let shape = ArenaShape::Square { half_width: 21.5 };
        for tint in [None, Some([0.2, 0.65, 1., 1.])] {
            let mesh = mesh(shape, 0.4, tint);
            let points = mesh
                .attribute(Mesh::ATTRIBUTE_POSITION)
                .unwrap()
                .as_float3()
                .unwrap();
            assert!(points.iter().all(|p| p[0].abs().max(p[2].abs()) >= 21.5));
            assert!(points.contains(&[21.5, 0., -21.5]));
            assert!(mesh.indices().unwrap().iter().all(|i| i < points.len()));
        }
    }
}
