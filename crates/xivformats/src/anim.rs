//! Pose sampling: given a skeleton and a clip (an animation binding), the local and model-space bone transforms at a
//! time.
//!
//! - Local pose: the skeleton's reference pose, with every bone driven by a track of the clip replaced by that
//!   track's sample (rotation normalised). Tracks mapped outside the skeleton are ignored. This is what the C#
//!   exporter bakes into its glTF clips (`Waju-Sims/tools/XivExport/Anim/AnimExport.cs` `AddClip`), apart from its
//!   root-motion removal, which is a caller choice here ([`RootMotion`]).
//! - Model space: `M[i] = M[parent[i]] * T[i] * R[i] * S[i]` (column vectors), roots use their local matrix. Parents
//!   always precede their children ([`crate::havok::Skeleton`] checks it).

use crate::havok::{Animation, AnimationBinding, QsTransform, Skeleton};
use crate::{FormatError, Result};

/// How bone 0's translation is treated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootMotion {
    /// As animated.
    Keep,
    /// X and Z of bone 0 replaced by the reference pose (Y kept): the C# exporter's default (`keepRootMotion` false).
    RemoveHorizontal,
}

/// Column-major 4x4 matrix.
pub type Mat4 = [f32; 16];

pub const MAT4_IDENTITY: Mat4 = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

pub fn quat_normalize(q: [f32; 4]) -> [f32; 4] {
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if n == 0.0 || !n.is_finite() {
        return [0.0, 0.0, 0.0, 1.0];
    }
    [q[0] / n, q[1] / n, q[2] / n, q[3] / n]
}

/// T * R * S as a column-major matrix.
pub fn trs_matrix(t: &QsTransform) -> Mat4 {
    let [x, y, z, w] = quat_normalize(t.rotation);
    let [sx, sy, sz] = t.scale;
    let (xx, yy, zz) = (x * x, y * y, z * z);
    let (xy, xz, yz, wx, wy, wz) = (x * y, x * z, y * z, w * x, w * y, w * z);
    [
        (1.0 - 2.0 * (yy + zz)) * sx,
        (2.0 * (xy + wz)) * sx,
        (2.0 * (xz - wy)) * sx,
        0.0,
        (2.0 * (xy - wz)) * sy,
        (1.0 - 2.0 * (xx + zz)) * sy,
        (2.0 * (yz + wx)) * sy,
        0.0,
        (2.0 * (xz + wy)) * sz,
        (2.0 * (yz - wx)) * sz,
        (1.0 - 2.0 * (xx + yy)) * sz,
        0.0,
        t.translation[0],
        t.translation[1],
        t.translation[2],
        1.0,
    ]
}

pub fn mat4_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut r = [0f32; 16];
    for c in 0..4 {
        for row in 0..4 {
            let mut s = 0f32;
            for k in 0..4 {
                s += a[k * 4 + row] * b[c * 4 + k];
            }
            r[c * 4 + row] = s;
        }
    }
    r
}

/// A clip ready to sample: a binding whose animation is decoded.
#[derive(Clone, Debug)]
pub struct Clip<'a> {
    pub binding: &'a AnimationBinding,
}

impl<'a> Clip<'a> {
    /// Fails for an animation class without a decoder (or a null animation).
    pub fn new(binding: &'a AnimationBinding) -> Result<Self> {
        match &binding.animation {
            Animation::SplineCompressed(_) => Ok(Self { binding }),
            a => Err(FormatError::unsupported("Havok", format!("animation class '{}'", a.class_name()))),
        }
    }

    pub fn duration(&self) -> f32 {
        self.binding.animation.duration()
    }

    /// Local pose at `time` seconds, clamped to `[0, duration]`.
    pub fn sample_local(&self, skeleton: &Skeleton, time: f32, root: RootMotion) -> Result<Vec<QsTransform>> {
        let t = time.clamp(0.0, self.duration().max(0.0));
        self.sample_local_unclamped(skeleton, t, root)
    }

    /// Local pose at `time` seconds as the decoder gives it (no clamping).
    pub fn sample_local_unclamped(&self, skeleton: &Skeleton, time: f32, root: RootMotion) -> Result<Vec<QsTransform>> {
        let Animation::SplineCompressed(a) = &self.binding.animation else { unreachable!() };
        let tracks = a.sample(time)?;
        let mut pose = skeleton.reference_pose.clone();
        for (i, s) in tracks.into_iter().enumerate() {
            let Some(b) = self.binding.bone_of_track(i, pose.len()) else { continue };
            if b >= pose.len() {
                continue;
            }
            let mut t = QsTransform::from(s);
            t.rotation = quat_normalize(t.rotation);
            if b == 0 && root == RootMotion::RemoveHorizontal {
                let rest = skeleton.reference_pose.first().map_or([0.0; 3], |p| p.translation);
                t.translation = [rest[0], t.translation[1], rest[2]];
            }
            pose[b] = t;
        }
        Ok(pose)
    }

    /// Bones driven by at least one track.
    pub fn driven_bones(&self, skeleton: &Skeleton) -> Vec<bool> {
        let n = skeleton.bone_names.len();
        let mut d = vec![false; n];
        let tracks = match &self.binding.animation {
            Animation::SplineCompressed(a) => a.number_of_transform_tracks,
            _ => 0,
        };
        // a track past the table (and past the skeleton, without a table) drives nothing: no loop to a count read from the file
        let reach = if self.binding.track_to_bone.is_empty() { n } else { self.binding.track_to_bone.len() };
        for t in 0..tracks.min(reach) {
            if let Some(b) = self.binding.bone_of_track(t, n) {
                d[b] = true;
            }
        }
        d
    }
}

/// Model-space matrices of a local pose.
pub fn model_space(skeleton: &Skeleton, local: &[QsTransform]) -> Vec<Mat4> {
    let mut out: Vec<Mat4> = Vec::with_capacity(local.len());
    for (i, t) in local.iter().enumerate() {
        let m = trs_matrix(t);
        let p = skeleton.parents.get(i).copied().unwrap_or(-1);
        out.push(if p >= 0 && (p as usize) < i { mat4_mul(&out[p as usize], &m) } else { m });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_space_chain() {
        let skel = Skeleton {
            name: None,
            bone_names: vec!["root".into(), "a".into(), "b".into()],
            parents: vec![-1, 0, 1],
            reference_pose: vec![
                QsTransform { translation: [1.0, 0.0, 0.0], ..QsTransform::IDENTITY },
                // 90 degrees about Y
                QsTransform { translation: [0.0, 0.0, 2.0], rotation: [0.0, std::f32::consts::FRAC_1_SQRT_2, 0.0, std::f32::consts::FRAC_1_SQRT_2], scale: [2.0; 3] },
                QsTransform { translation: [1.0, 0.0, 0.0], ..QsTransform::IDENTITY },
            ],
        };
        let m = model_space(&skel, &skel.reference_pose);
        // bone b: root (1,0,0) + a (0,0,2) + R_y(90) * 2 * (1,0,0) = (0,0,-2)  -> (1, 0, 0)
        let p = [m[2][12], m[2][13], m[2][14]];
        for (a, b) in p.iter().zip([1.0f32, 0.0, 0.0]) {
            assert!((a - b).abs() < 1e-5, "{p:?}");
        }
    }
}
