//! The format-independent source model every reader fills and the fitter consumes.

use crate::math::V3;
use image::RgbaImage;

#[derive(Clone, Debug)]
pub struct SrcBone {
    pub name: String,
    /// second name (PMX English name)
    pub alt: Option<String>,
    pub parent: Option<usize>,
    /// head position in the bind pose, model space
    pub head: V3,
    /// slot id named by the file itself (VRM humanoid), see `names::SLOTS`
    pub humanoid: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct SrcMesh {
    pub name: String,
    pub positions: Vec<V3>,
    pub normals: Vec<V3>,
    pub uvs: Vec<[f64; 2]>,
    /// bone indices (into `SrcModel::bones`) of the 4 influences
    pub joints: Vec<[usize; 4]>,
    pub weights: Vec<[f64; 4]>,
    pub indices: Vec<u32>,
    pub material: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlphaMode {
    Opaque,
    Mask,
    Blend,
}

impl AlphaMode {
    pub fn gltf(self) -> &'static str {
        match self {
            AlphaMode::Opaque => "OPAQUE",
            AlphaMode::Mask => "MASK",
            AlphaMode::Blend => "BLEND",
        }
    }
}

#[derive(Clone, Debug)]
pub struct SrcMat {
    pub name: String,
    pub base_color: [f64; 4],
    pub base_image: Option<usize>,
    pub normal_image: Option<usize>,
    pub alpha: AlphaMode,
    pub cutoff: f64,
    pub double_sided: bool,
}

#[derive(Default, Debug)]
pub struct SrcModel {
    pub name: String,
    pub kind: String,
    pub bones: Vec<SrcBone>,
    pub meshes: Vec<SrcMesh>,
    pub materials: Vec<SrcMat>,
    pub images: Vec<RgbaImage>,
    pub warnings: Vec<String>,
}

impl SrcModel {
    pub fn bone_index(&self, name: &str) -> Option<usize> {
        self.bones.iter().position(|b| b.name == name || b.alt.as_deref() == Some(name))
    }
    pub fn bounds(&self) -> Option<(V3, V3)> {
        let mut lo = [f64::MAX; 3];
        let mut hi = [f64::MIN; 3];
        let mut any = false;
        for m in &self.meshes {
            for p in &m.positions {
                any = true;
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
        }
        any.then_some((lo, hi))
    }
}

/// Decide the alpha mode of a texture: any non-opaque texel -> cut-out.
pub fn image_has_alpha(img: &RgbaImage) -> bool {
    img.pixels().any(|p| p.0[3] < 250)
}
