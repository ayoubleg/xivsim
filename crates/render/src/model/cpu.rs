//! CPU side of a loaded model (built in a task, no Bevy world access) and its conversion to Bevy assets.

use bevy::asset::RenderAssetUsages;
use bevy::image::{Image, ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use std::sync::Arc;

use bevy::camera::visibility::DynamicSkinnedMeshBounds;
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::mesh::{Indices, Mesh, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use super::material::{AlphaKind, ModelLighting, ShaderKind, XivMaterial, XivMaterialUniform};
use super::emission::{EmissionPlayer, Track};
use std::collections::BTreeMap;

/// Rows `y0..y1` of the next mip level: each texel is the rounded mean of its 2x2 source texels (the last column / row
/// repeats when the source size is odd).
fn box_rows(src: &[u8], w: u32, h: u32, dst: &mut [u8], nw: u32, y0: u32, y1: u32) {
    for y in y0..y1 {
        let r0 = ((2 * y).min(h - 1) * w) as usize * 4;
        let r1 = ((2 * y + 1).min(h - 1) * w) as usize * 4;
        let out = &mut dst[(y * nw) as usize * 4..(y * nw + nw) as usize * 4];
        for (x, o) in out.chunks_exact_mut(4).enumerate() {
            let c0 = (2 * x as u32).min(w - 1) as usize * 4;
            let c1 = (2 * x as u32 + 1).min(w - 1) as usize * 4;
            for c in 0..4 {
                let sum = src[r0 + c0 + c] as u32 + src[r0 + c1 + c] as u32 + src[r1 + c0 + c] as u32 + src[r1 + c1 + c] as u32;
                o[c] = ((sum + 2) / 4) as u8;
            }
        }
    }
}

/// The mip chain of a decoded texture (level 0 first). Shared: the creator's preview keeps the textures it decoded ([`super::load::TexMemo`])
/// and the next build of the character takes them without decoding or copying them again. Reads like a `Vec<Vec<u8>>`; a write
/// copies the chain first when it is shared.
#[derive(Clone, Debug, Default)]
pub struct Mips(Arc<Vec<Vec<u8>>>);

impl std::ops::Deref for Mips {
    type Target = Vec<Vec<u8>>;
    fn deref(&self) -> &Vec<Vec<u8>> {
        &self.0
    }
}

impl std::ops::DerefMut for Mips {
    fn deref_mut(&mut self) -> &mut Vec<Vec<u8>> {
        Arc::make_mut(&mut self.0)
    }
}

impl From<Vec<Vec<u8>>> for Mips {
    fn from(v: Vec<Vec<u8>>) -> Self {
        Mips(Arc::new(v))
    }
}

impl PartialEq<Vec<Vec<u8>>> for Mips {
    fn eq(&self, other: &Vec<Vec<u8>>) -> bool {
        *self.0 == *other
    }
}

impl Mips {
    /// All the levels one after the other in one buffer (the order of an image's data). A chain nobody else holds gives its first level's
    /// buffer back as the start of the result (only the smaller levels are copied).
    fn joined(self) -> Vec<u8> {
        match Arc::try_unwrap(self.0) {
            Ok(mut v) => {
                let rest = v.split_off(1.min(v.len()));
                let mut data = v.pop().unwrap_or_default();
                data.reserve_exact(rest.iter().map(|m| m.len()).sum());
                for m in rest {
                    data.extend_from_slice(&m);
                }
                data
            }
            Err(shared) => {
                let mut data = Vec::with_capacity(shared.iter().map(|m| m.len()).sum());
                for m in shared.iter() {
                    data.extend_from_slice(m);
                }
                data
            }
        }
    }
}

/// RGBA8 texture with its mip chain (level 0 first), raw texel values.
#[derive(Clone, Debug)]
pub struct CpuTexture {
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub mips: Mips,
    /// point sampling (index textures: their R channel selects a colour-table row pair)
    pub nearest: bool,
}

impl CpuTexture {
    /// Box-filtered mip chain down to 1x1 from level 0 (PNG sources have no mips).
    pub fn with_box_mips(path: String, width: u32, height: u32, level0: Vec<u8>, nearest: bool) -> CpuTexture {
        let mut mips = vec![level0];
        let (mut w, mut h) = (width, height);
        while w > 1 || h > 1 {
            let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
            let mut dst = vec![0u8; (nw * nh * 4) as usize];
            box_rows(mips.last().unwrap(), w, h, &mut dst, nw, 0, nh);
            mips.push(dst);
            w = nw;
            h = nh;
        }
        CpuTexture { path, width, height, mips: mips.into(), nearest }
    }

    /// Same chain as [`CpuTexture::with_box_mips`] (same texels), made in slices of the web loaders (`slicer`); `level0`
    /// should have the capacity of the whole chain so that [`CpuTexture::into_image`] does not move it.
    pub async fn with_box_mips_sliced(path: String, width: u32, height: u32, level0: Vec<u8>, nearest: bool, slicer: &mut super::load::Slicer) -> CpuTexture {
        if !slicer.on() {
            return CpuTexture::with_box_mips(path, width, height, level0, nearest);
        }
        let mut mips = vec![level0];
        let (mut w, mut h) = (width, height);
        while w > 1 || h > 1 {
            let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
            let mut dst = vec![0u8; (nw * nh * 4) as usize];
            let mut y = 0;
            while y < nh {
                // 16K destination texels between two clock reads
                let step = (16384 / nw).max(1);
                let y1 = (y + step).min(nh);
                box_rows(mips.last().unwrap(), w, h, &mut dst, nw, y, y1);
                y = y1;
                slicer.tick().await;
            }
            mips.push(dst);
            w = nw;
            h = nh;
        }
        CpuTexture { path, width, height, mips: mips.into(), nearest }
    }

    /// The image of the whole mip chain; level 0's buffer is reused for the data, so only one level is ever copied.
    fn into_image(self) -> Image {
        let levels = self.mips.len() as u32;
        let data = self.mips.joined();
        let mut img = Image::new_uninit(
            Extent3d { width: self.width, height: self.height, depth_or_array_layers: 1 },
            TextureDimension::D2,
            TextureFormat::Rgba8Unorm,
            RenderAssetUsages::RENDER_WORLD,
        );
        img.data = Some(data);
        img.texture_descriptor.mip_level_count = levels;
        let f = if self.nearest { ImageFilterMode::Nearest } else { ImageFilterMode::Linear };
        img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
            label: None,
            address_mode_u: ImageAddressMode::Repeat,
            address_mode_v: ImageAddressMode::Repeat,
            address_mode_w: ImageAddressMode::Repeat,
            mag_filter: f,
            min_filter: f,
            mipmap_filter: f,
            ..default()
        });
        img
    }
}

/// One drawable part: a mesh with one material.
#[derive(Clone, Debug, Default)]
pub struct CpuMesh {
    pub name: String,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uv0: Vec<[f32; 2]>,
    pub uv1: Vec<[f32; 2]>,
    /// xyz tangent, w = the game's binormal sign (B = w cross(T, N), model_port/20 §7)
    pub tangents: Vec<[f32; 4]>,
    /// vertex colour as stored (0..1), not a colour for most shaders (model_port/02 §0)
    pub colors: Vec<[f32; 4]>,
    /// skin influences: `joints` index [`CpuMesh::skin`] (local joint list of this mesh), weights sum to 1
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    pub material: usize,
    /// local joint list: (index into [`CpuModel::joints`], inverse bind matrix). Empty = not skinned (drawn as it is).
    /// GPU skinning (Bevy `SkinnedMesh`): joint matrix = joint entity transform x inverse bind.
    pub skin: Vec<(usize, Mat4)>,
}

/// One joint of a model: a bone name, its rest transform in the model frame (the transform its joint entity has when
/// nothing animates), and the names of its ancestors (nearest first: an animation that lacks the bone moves it with
/// the nearest ancestor it has).
#[derive(Clone, Debug)]
pub struct CpuJoint {
    pub name: String,
    pub rest: Mat4,
    pub ancestors: Vec<String>,
    /// Player exports: the weapon model set id (`w0401` -> 401) when the joint belongs to the skin of a weapon mesh
    /// (the weapon's own `n_root_N` / `n_hara_N` ... nodes hang under a body bone the capture chose: back, hip or hand).
    /// The drawn / sheathed placement of the weapon is the animator's business (`actors/animate.rs`).
    pub weapon: Option<u32>,
}

/// What a figure does to one bone after its pose, by bone name (docs/tech/chara-import.md sections 7 and 12).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JointTweakKind {
    /// Scale along the bone's own axes, applied to the posed bone only (its children keep their posed matrices): the chest bones'
    /// `Bust`.
    Scale(Vec3),
    /// Rotation by this angle (radians) about the bone's local Z axis, multiplied on the right of its local rotation; the bones
    /// under it follow: the helmet's visor bones.
    RotateZ(f32),
    /// The tail rule of races 4, 6, 7 (docs/tech/npc-re/customize-8.0-exe.md section 11.1): the bone moves along the line from its
    /// parent to itself, `t' = P.t + s (B.t - P.t)` (model space), and is scaled along its own axes by `scale`; everything under it
    /// is carried by the same offset (the game keeps the local translations, which its poses do not multiply by the parent scale)
    /// and gets the same scale factors.
    LerpFromParent { s: f32, scale: Vec3 },
}

/// One bone tweak of a figure (the spec of [`CpuModel::tweaks`]).
#[derive(Clone, Debug, PartialEq)]
pub struct JointTweak {
    pub bone: String,
    pub kind: JointTweakKind,
}

/// Binds bone tweaks to joints (by name): a bone no mesh is skinned to has no joint, so the tweak has nothing to move (a note says so).
pub fn resolve_tweaks(joints: &[CpuJoint], tweaks: &[JointTweak]) -> (Vec<ResolvedTweak>, Vec<String>) {
    let (mut out, mut notes) = (Vec::new(), Vec::new());
    for t in tweaks {
        let Some(joint) = joints.iter().position(|j| j.name == t.bone) else {
            notes.push(format!("bone tweak {:?} on {}: no part is skinned to that bone, nothing moves", t.kind, t.bone));
            continue;
        };
        let below = joints.iter().enumerate().filter(|(_, j)| j.ancestors.iter().any(|a| *a == t.bone)).map(|(i, _)| i).collect();
        // the parent joint (nearest ancestor the model has a joint for), read by the rules that act from it
        let parent = joints[joint].ancestors.iter().find_map(|a| joints.iter().position(|j| j.name == *a));
        if matches!(t.kind, JointTweakKind::LerpFromParent { .. }) && parent.is_none() {
            notes.push(format!("bone tweak {:?} on {}: no joint for its parent, nothing moves", t.kind, t.bone));
            continue;
        }
        out.push(ResolvedTweak { joint, kind: t.kind, below, parent });
        notes.push(format!("bone tweak {:?} on {}", t.kind, t.bone));
    }
    (out, notes)
}

impl ModelAssets {
    /// The bone tweaks of the figure changed (the chest sliders): the same model, tweaked again.
    pub fn retweak(&mut self, tweaks: &[JointTweak]) {
        self.tweaks = Arc::new(resolve_tweaks(&self.joints, tweaks).0);
    }
}

/// A [`JointTweak`] resolved against the model's joints: the joint index and the indices of the joints under it.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedTweak {
    pub joint: usize,
    pub kind: JointTweakKind,
    pub below: Vec<usize>,
    /// The joint of the nearest ancestor the model has a joint for (the origin of [`JointTweakKind::LerpFromParent`]).
    pub parent: Option<usize>,
}

/// Applies the tweaks, in order, to the posed model-space joint matrices.
pub fn apply_tweaks(tweaks: &[ResolvedTweak], m: &mut [Mat4]) {
    for t in tweaks {
        let Some(&cur) = m.get(t.joint) else { continue };
        match t.kind {
            JointTweakKind::LerpFromParent { s, scale } => {
                let Some(p) = t.parent.and_then(|p| m.get(p)).map(|p| p.w_axis.truncate()) else { continue };
                // B.t' = P.t + s (B.t - P.t): the whole branch shifts by the same offset, and each bone's own axes are scaled
                let delta = (cur.w_axis.truncate() - p) * (s - 1.0);
                let shift = Mat4::from_translation(delta);
                let own = Mat4::from_scale(scale);
                m[t.joint] = shift * cur * own;
                for &i in &t.below {
                    if let Some(c) = m.get_mut(i) {
                        *c = shift * *c * own;
                    }
                }
            }
            JointTweakKind::Scale(s) => m[t.joint] = cur * Mat4::from_scale(s),
            JointTweakKind::RotateZ(a) => {
                // local pose x R_z, in model space: M R. What hangs under the bone is moved by the same change (M R M^-1).
                let delta = cur * Mat4::from_rotation_z(a) * cur.inverse();
                m[t.joint] = cur * Mat4::from_rotation_z(a);
                for &i in &t.below {
                    if let Some(c) = m.get_mut(i) {
                        *c = delta * *c;
                    }
                }
            }
        }
    }
}

impl CpuMesh {
    /// Joint matrices of this mesh at rest (rest x inverse bind), for [`CpuMesh::posed`].
    pub fn rest_matrices(&self, joints: &[CpuJoint]) -> Vec<Mat4> {
        self.skin.iter().map(|(s, ibm)| joints.get(*s).map(|j| j.rest).unwrap_or(Mat4::IDENTITY) * *ibm).collect()
    }

    /// Linear-blend skinning on the CPU with one set of joint matrices (bounds, and the numeric check against the GPU
    /// path): p' = sum w_i M_i p, normals and tangents by the same blend (rotation part, renormalised; tangent w kept).
    pub fn posed(&self, joints: &[Mat4]) -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 4]>) {
        let n = self.positions.len();
        let mut p = Vec::with_capacity(n);
        let mut nn = Vec::with_capacity(n);
        let mut tt = Vec::with_capacity(n);
        for i in 0..n {
            let (j, w) = (self.joints.get(i), self.weights.get(i));
            let mut m = Mat4::ZERO;
            let mut sum = 0.0;
            if let (Some(j), Some(w)) = (j, w) {
                for k in 0..4 {
                    if w[k] > 0.0 {
                        if let Some(jm) = joints.get(j[k] as usize) {
                            m += *jm * w[k];
                            sum += w[k];
                        }
                    }
                }
            }
            if sum <= 1e-6 {
                m = Mat4::IDENTITY;
            } else {
                m *= 1.0 / sum;
            }
            p.push(m.transform_point3(Vec3::from(self.positions[i])).to_array());
            nn.push(m.transform_vector3(Vec3::from(self.normals[i])).normalize_or(Vec3::Y).to_array());
            let t = self.tangents[i];
            let tv = m.transform_vector3(Vec3::new(t[0], t[1], t[2])).normalize_or_zero();
            tt.push([tv.x, tv.y, tv.z, t[3]]);
        }
        (p, nn, tt)
    }

    /// The skin reduced to the joints a vertex weights (weight > 0), vertex joint indices remapped to it. Bevy skins
    /// at most `MAX_JOINTS` = 256 joints per mesh (bevy_pbr render/skin.rs) and a Meddle glTF skin lists the whole
    /// skeleton (hair and face bones past index 256 drew stretched to the world origin). Zero-weight influences point at
    /// local joint 0. `None` when even the used joints are more than 256, a vertex has no weight or an index is outside
    /// the skin (the caller then draws the rest pose, not animatable, and the loaders' notes count such meshes).
    /// Weights are returned renormalised to sum 1 (as [`CpuMesh::posed`] does; Bevy's shader does not normalise): a
    /// Meddle face / hair primitive carries influences 5-8 in `JOINTS_1` / `WEIGHTS_1`, which are not read (OPEN), so
    /// its first four weights sum to less than 1 (0.7 seen on h2) and would pull the vertices towards the origin.
    #[allow(clippy::type_complexity)]
    pub fn compact_skin(&self) -> Option<(Vec<[u16; 4]>, Vec<[f32; 4]>, Vec<(usize, Mat4)>)> {
        const MAX_JOINTS: usize = 256;
        let mut map: Vec<Option<u16>> = vec![None; self.skin.len()];
        let mut list: Vec<(usize, Mat4)> = Vec::new();
        let mut out = Vec::with_capacity(self.joints.len());
        let mut weights = Vec::with_capacity(self.joints.len());
        for (j, w) in self.joints.iter().zip(&self.weights) {
            let w = w.map(|x| x.max(0.0));
            let sum: f32 = w.iter().sum();
            if !(sum > 1e-6) {
                // an unweighted vertex: the CPU path leaves it in place, the GPU path would collapse it to the origin
                return None;
            }
            weights.push(w.map(|x| x / sum));
            let mut o = [0u16; 4];
            for k in 0..4 {
                if w[k] <= 0.0 {
                    continue;
                }
                let s = j[k] as usize;
                let entry = self.skin.get(s)?;
                o[k] = match map[s] {
                    Some(l) => l,
                    None => {
                        if list.len() >= MAX_JOINTS {
                            return None;
                        }
                        list.push(*entry);
                        map[s] = Some((list.len() - 1) as u16);
                        (list.len() - 1) as u16
                    }
                };
            }
            out.push(o);
        }
        if list.is_empty() {
            return None;
        }
        Some((out, weights, list))
    }
}

#[derive(Clone, Debug)]
pub struct CpuMaterial {
    pub name: String,
    pub kind: ShaderKind,
    pub params: XivMaterialUniform,
    /// texture indices into [`CpuModel::textures`]: diffuse, normal, mask, index, decal, then the 8.0 face paint layers 2 and 3
    pub textures: [Option<usize>; 7],
    pub cull_back: bool,
    pub alpha: AlphaKind,
    /// not drawn (characterocclusion, empty tattoo layer...): the reason is in the model notes
    pub hidden: bool,
}

/// A model ready to become Bevy assets. Coordinates: the game's model space (right-handed, Y up, forward +Z, yalms),
/// which is also Bevy's frame: no axis is changed here (docs/tech/render-models.md section 3).
#[derive(Clone, Debug, Default)]
pub struct CpuModel {
    pub name: String,
    pub meshes: Vec<CpuMesh>,
    pub materials: Vec<CpuMaterial>,
    pub textures: Vec<CpuTexture>,
    /// model bone names (MDL bone table names; informative)
    pub bones: Vec<String>,
    /// the joints the skinned meshes use (one joint entity each per instance). Convention (docs/tech/animation.md):
    /// `rest` = the joint's model-space matrix in the skeleton's reference / bind pose, and each mesh's inverse bind of
    /// that joint is its inverse (monsters: `.sklb` reference pose, `monster::bind_to_skeleton`; players: the glTF
    /// joint node world matrices and the glTF inverseBindMatrices). An animation writes a joint's posed model-space
    /// matrix into its joint entity's `Transform`.
    pub joints: Vec<CpuJoint>,
    /// bone tweaks applied after the pose of every frame ([`apply_tweaks`])
    pub tweaks: Vec<ResolvedTweak>,
    /// uniform scale the game draws the model at (BNpcBase.Scale, or the player's actor scale)
    pub scale: f32,
    /// what was approximated or skipped (logged once, also listed by the model viewer)
    pub notes: Vec<String>,
    /// the body mesh is not drawn (`MonsterSpec::hide_body`): instances get their joints, their parts spawn hidden
    pub hide_body: bool,
    /// the detail tile arrays (`tile_orb_array`, `tile_norm_array`) when the loader found them: the materials whose
    /// `params.tile.x` is 1 read them
    pub tiles: Option<(CpuTexArray, CpuTexArray)>,
    /// the sphere map array (`chara/common/texture/sphere_d_array.tex`, `g_SamplerSphereMap`) when the loader found it: the
    /// materials whose `params.tile.y` is 1 read it (glass of `characterglass.shpk`)
    pub sphere: Option<CpuTexArray>,
    /// where each held weapon sits (dressed humans): the effect of a weapon follows this frame
    pub held: Vec<HeldFrame>,
    /// Keyed by material name so dyed copies retain the same animation.
    pub(super) emission: BTreeMap<String, Track>,
}

/// A held weapon's frame: the weapon model set, the hand it is in, the body bone it rides on and its offset in that bone's frame
/// (`bone x local` is the weapon's origin, the frame its own `.avfx` is authored in; docs/tech/chara-import.md section 32).
#[derive(Clone, Debug, PartialEq)]
pub struct HeldFrame {
    pub set: u32,
    pub off_hand: bool,
    /// the bone and offset of the state the frame is in (the loaded one in the model's list, the current one in
    /// `ActorPose::held`)
    pub bone: String,
    pub local: Mat4,
    /// the weapon is not shown in this state (scale 0 in the `.atch`): neither its mesh nor its effect
    pub hidden: bool,
    /// the model joint the weapon's mesh rides on (`held:<part>`): moved by the attach state
    pub joint: String,
    /// pose of each attach state of the race's table (0 drawn, 1 sheathed, 2..5 tools), `None` when the table has no entry
    pub states: std::sync::Arc<Vec<Option<HeldPose>>>,
    /// the weapon's own skeleton in the pose its mesh is drawn in (bone name, frame in the weapon mesh's space; the root first),
    /// empty when the weapon has no skeleton of its own
    pub points: std::sync::Arc<Vec<(String, Mat4)>>,
    /// the attach points of the weapon's `.mdl` (its element ids): the table the client resolves a by-name bind id of the weapon's
    /// effect in (docs/tech/npc-re/weapon-vfx-bind-re.md)
    pub elements: std::sync::Arc<Vec<WeaponElement>>,
    /// the clips of the weapon's own skeleton, when it has any: its mesh is then skinned by one model joint per weapon bone
    /// ([`HeldFrame::bone_joints`]) which the animator moves every frame; `None` = rigid on [`HeldFrame::joint`]
    pub play: Option<super::anim::PlayRef>,
    /// the model joint (by name) of each weapon bone the mesh is skinned to, with the bone's index in [`super::anim::WeaponPlay::rig`]
    pub bone_joints: std::sync::Arc<Vec<(String, usize)>>,
}

/// One element id of a weapon model (`ElementIdStruct`): the bind id, the weapon bone it is named on and its offset in that bone's frame
/// (translation, rotation of the file's degrees).
#[derive(Clone, Debug, PartialEq)]
pub struct WeaponElement {
    pub id: i32,
    pub bone: String,
    pub local: Mat4,
}

/// One attach state of a held weapon (`xivsim_xivformats::weapon::AttachState` placed for its hand).
#[derive(Clone, Debug, PartialEq)]
pub struct HeldPose {
    pub bone: String,
    pub local: Mat4,
    pub hidden: bool,
}

/// A 2D array texture (RGBA8, all layers of every mip level), for the detail tiles.
#[derive(Clone, Debug, Default)]
pub struct CpuTexArray {
    pub width: u32,
    pub height: u32,
    pub layers: u32,
    /// per mip level (level 0 first): the layers one after the other
    pub mips: Mips,
    /// clamp the edges (a sphere map is read inside the unit disc), instead of repeating
    pub clamp: bool,
}

impl CpuTexArray {
    /// The image: wgpu's default data order is layer-major (every layer holds its whole mip chain).
    fn into_image(self) -> Image {
        let levels = self.mips.len();
        let mut data = Vec::new();
        for layer in 0..self.layers as usize {
            for (l, m) in self.mips.iter().enumerate() {
                let (w, h) = ((self.width >> l).max(1) as usize, (self.height >> l).max(1) as usize);
                let size = w * h * 4;
                data.extend_from_slice(&m[layer * size..(layer + 1) * size]);
            }
        }
        let mut img = Image::new_uninit(
            Extent3d { width: self.width, height: self.height, depth_or_array_layers: self.layers },
            TextureDimension::D2,
            TextureFormat::Rgba8Unorm,
            RenderAssetUsages::RENDER_WORLD,
        );
        img.data = Some(data);
        img.texture_descriptor.mip_level_count = levels as u32;
        let a = if self.clamp { ImageAddressMode::ClampToEdge } else { ImageAddressMode::Repeat };
        img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
            label: None,
            address_mode_u: a,
            address_mode_v: a,
            address_mode_w: a,
            mag_filter: ImageFilterMode::Linear,
            min_filter: ImageFilterMode::Linear,
            mipmap_filter: ImageFilterMode::Linear,
            ..default()
        });
        img
    }
}

/// One drawn part: mesh, material and, when skinned, its inverse binds and the model joints (indices into
/// [`ModelAssets::joints`]) its joint attribute indexes.
#[derive(Clone, Debug)]
pub struct ModelPart {
    pub mesh: Handle<Mesh>,
    pub material: Handle<XivMaterial>,
    pub skin: Option<(Handle<SkinnedMeshInverseBindposes>, Vec<usize>)>,
}

/// Bevy handles of a model.
#[derive(Clone, Debug, Default)]
pub struct ModelAssets {
    pub parts: Vec<ModelPart>,
    pub joints: Arc<Vec<CpuJoint>>,
    pub tweaks: Arc<Vec<ResolvedTweak>>,
    pub scale: f32,
    /// bounds of the drawn vertices, model space before scale
    pub bounds: Option<(Vec3, Vec3)>,
    /// parts spawn hidden ([`CpuModel::hide_body`])
    pub hide_body: bool,
    /// the held weapons' frames ([`CpuModel::held`])
    pub held: Arc<Vec<HeldFrame>>,
    pub(super) emission: Vec<(AssetId<XivMaterial>, Track)>,
}

/// On the root entity of a model instance: its joint entities, parallel to `joints` (same index = same joint).
/// Each joint entity is a child of the root (`ChildOf`, so it despawns with it) carrying a [`ModelJoint`] marker and
/// a `GlobalTransform` but NO `Transform`: Bevy's propagation skips it, and [`write_joints`] sets its
/// `GlobalTransform` = root `GlobalTransform` x the joint's model-space matrix ([`JointPose`], else
/// [`CpuJoint::rest`]) after propagation. Bevy skins with `GlobalTransform x inverse bind`. A `GlobalTransform` is an
/// affine matrix, so a posed matrix with shear (a non-uniformly scaled parent bone under rotation: player skirt bones,
/// up to 0.2 per element in run clips, `XIVSIM_ANIM_CHECK`) is skinned exactly, which a `Transform` could not hold.
#[derive(Component, Clone, Debug)]
pub struct ModelJoints {
    pub entities: Vec<Entity>,
    pub joints: Arc<Vec<CpuJoint>>,
    pub tweaks: Arc<Vec<ResolvedTweak>>,
}

/// Marker of a joint entity (see [`ModelJoints`]).
#[derive(Component, Clone, Copy, Debug)]
pub struct ModelJoint;

/// Optional on an instance root: this frame's model-space matrix of each joint, parallel to [`ModelJoints::joints`]
/// (written by an animator in `Update`). Without it, or for a missing entry, the joint rests.
#[derive(Component, Clone, Debug, Default)]
pub struct JointPose(pub Vec<Mat4>);

/// Places the joint entities (PostUpdate, after transform propagation, before the bounds / visibility systems).
pub fn write_joints(
    roots: Query<(Ref<GlobalTransform>, &ModelJoints, Option<Ref<JointPose>>), Without<ModelJoint>>,
    mut joints: Query<&mut GlobalTransform, With<ModelJoint>>,
    mut scratch: Local<Vec<Mat4>>,
) {
    for (root, mj, pose) in &roots {
        if !root.is_changed() && !pose.as_ref().is_some_and(|p| p.is_changed()) {
            continue;
        }
        let r = root.affine();
        let pose = pose.as_ref().map_or(&[][..], |p| p.0.as_slice());
        let posed = if mj.tweaks.is_empty() && pose.len() >= mj.joints.len() {
            &pose[..mj.joints.len()]
        } else {
            // The common case above can borrow the animated pose directly. Only
            // fill in a partial one or copy a pose on which we need to apply tweaks.
            scratch.clear();
            scratch.extend(mj.joints.iter().enumerate().map(|(i, j)| pose.get(i).copied().unwrap_or(j.rest)));
            apply_tweaks(&mj.tweaks, &mut scratch);
            scratch.as_slice()
        };
        for (&m, e) in posed.iter().zip(&mj.entities) {
            if let Ok(mut g) = joints.get_mut(*e) {
                *g = GlobalTransform::from(r * bevy::math::Affine3A::from_mat4(m));
            }
        }
    }
}

impl ModelJoints {
    /// The joint entity of a bone name.
    pub fn entity(&self, name: &str) -> Option<Entity> {
        self.joints.iter().position(|j| j.name == name).and_then(|i| self.entities.get(i).copied())
    }

    /// (name, joint entity) in joint order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, Entity)> {
        self.joints.iter().map(|j| j.name.as_str()).zip(self.entities.iter().copied())
    }
}

impl ModelAssets {
    /// Spawns the joints and the drawn parts of one instance as children of `root` (the entity that carries the
    /// instance transform) and puts [`ModelJoints`] on `root`.
    pub fn spawn(&self, commands: &mut Commands, root: Entity) {
        let entities: Vec<Entity> = self
            .joints
            .iter()
            .map(|_| commands.spawn((ModelJoint, GlobalTransform::IDENTITY, ChildOf(root))).id())
            .collect();
        let mut player = EmissionPlayer::default();
        for p in &self.parts {
            let vis = if self.hide_body { Visibility::Hidden } else { Visibility::Inherited };
            let mut e = commands.spawn((Mesh3d(p.mesh.clone()), MeshMaterial3d(p.material.clone()), Transform::default(), vis, ChildOf(root)));
            if let Some((_, track)) = self.emission.iter().find(|(id, _)| *id == p.material.id()) {
                player.bind(e.id(), &p.material, track);
            }
            if let Some((ibm, slots)) = &p.skin {
                let joints: Vec<Entity> = slots.iter().filter_map(|s| entities.get(*s).copied()).collect();
                if joints.len() == slots.len() {
                    // the Aabb follows the joints (the mesh's bounds are per joint, `to_assets`)
                    e.insert((SkinnedMesh { inverse_bindposes: ibm.clone(), joints }, DynamicSkinnedMeshBounds));
                }
            }
        }
        if player.active() { commands.entity(root).insert(player); }
        commands.entity(root).insert(ModelJoints { entities, joints: self.joints.clone(), tweaks: self.tweaks.clone() });
    }
}

/// One drawn part of a [`BuiltModel`]: the mesh, the index of its material in the model, and when skinned its inverse binds and joints.
pub struct BuiltPart {
    mesh: Mesh,
    material: usize,
    skin: Option<(Vec<Mat4>, Vec<usize>)>,
}

/// The image of one texture of a [`BuiltModel`]: made now, or the one an earlier model of the same reader already put on the graphics
/// card ([`super::load::TexMemo`]).
enum TexSlot {
    New(Image, super::load::TexKey, usize),
    Reused(Handle<Image>),
}

impl TexSlot {
    /// The handle, the image being handed to the store when it is new (and remembered in the memo).
    fn add(self, images: &mut Assets<Image>, memo: Option<&super::load::TexMemo>) -> Handle<Image> {
        match self {
            TexSlot::Reused(h) => h,
            TexSlot::New(img, key, bytes) => {
                // Another worker may have finished the same texture since build_with.
                if let Some(h) = memo.and_then(|m| m.image(&key)) {
                    return h;
                }
                let h = images.add(img);
                if let Some(m) = memo {
                    m.keep_image(key, h.clone(), bytes);
                }
                h
            }
        }
    }
}

/// A model made into Bevy values (images, meshes) that no world has seen yet ([`CpuModel::build`]): it is `Send`, so a task can make
/// it, and [`BuiltModel::add`] (main thread) only moves the values into the asset stores.
pub struct BuiltModel {
    images: Vec<TexSlot>,
    tiles: Option<(TexSlot, TexSlot)>,
    sphere: Option<TexSlot>,
    materials: Vec<CpuMaterial>,
    parts: Vec<BuiltPart>,
    joints: Vec<CpuJoint>,
    tweaks: Vec<ResolvedTweak>,
    scale: f32,
    bounds: Option<(Vec3, Vec3)>,
    hide_body: bool,
    held: Vec<HeldFrame>,
    emission: BTreeMap<String, Track>,
}

impl BuiltModel {
    /// Hands the images, materials and meshes to the asset stores (main thread, no copy of any buffer).
    pub fn add(
        self,
        meshes: &mut Assets<Mesh>,
        images: &mut Assets<Image>,
        mats: &mut Assets<XivMaterial>,
        ibms: &mut Assets<SkinnedMeshInverseBindposes>,
        lighting: &ModelLighting,
        memo: Option<&super::load::TexMemo>,
    ) -> ModelAssets {
        let tex: Vec<Handle<Image>> = self.images.into_iter().map(|i| i.add(images, memo)).collect();
        let tiles = self.tiles.map(|(o, n)| (o.add(images, memo), n.add(images, memo)));
        let sphere = self.sphere.map(|s| s.add(images, memo));
        let mat_handles: Vec<Option<Handle<XivMaterial>>> = self
            .materials
            .iter()
            .map(|m| {
                if m.hidden {
                    return None;
                }
                let get = |i: usize| m.textures[i].and_then(|t| tex.get(t).cloned());
                Some(mats.add(XivMaterial {
                    params: m.params.clone(),
                    lights: super::material::MODEL_LIGHTS, level_lights: super::material::LEVEL_LIGHTS,
                    local_lights: lighting.local_lighting.is_active(),
                    emission_tint: super::material::NEUTRAL_EMISSION,
                    diffuse: get(0),
                    normal: get(1),
                    mask: get(2),
                    index: get(3),
                    decal: get(4),
                    decal2: get(5),
                    decal3: get(6),
                    env: lighting.env.clone(),
                    tile_orb: tiles.as_ref().map(|t| t.0.clone()),
                    tile_norm: tiles.as_ref().map(|t| t.1.clone()),
                    sphere: sphere.clone(),
                    cull_back: m.cull_back,
                    alpha: m.alpha,
                }))
            })
            .collect();
        let parts = self
            .parts
            .into_iter()
            .filter_map(|p| {
                let material = mat_handles.get(p.material)?.clone()?;
                let skin = p.skin.map(|(ibm, slots)| (ibms.add(SkinnedMeshInverseBindposes::from(ibm)), slots));
                Some(ModelPart { mesh: meshes.add(p.mesh), material, skin })
            })
            .collect();
        let emission = self.materials.iter().zip(&mat_handles).filter_map(|(mat, handle)| {
            Some((handle.as_ref()?.id(), self.emission.get(&mat.name)?.clone()))
        }).collect();
        ModelAssets { parts, joints: Arc::new(self.joints), tweaks: Arc::new(self.tweaks), scale: self.scale, bounds: self.bounds, hide_body: self.hide_body, held: Arc::new(self.held), emission }
    }
}

// The colour is static, so apply the character VS transfer once at upload. Squaring the
// interpolated colour per pixel would darken edges between differently masked vertices.
fn vertex_colors(kind: ShaderKind, mut src: Vec<[f32; 4]>) -> Vec<[f32; 4]> {
    if kind == ShaderKind::Character {
        for [r, g, b, _] in &mut src {
            *r *= *r;
            *g *= *g;
            *b *= *b;
        }
    }
    src
}

impl CpuModel {
    /// Axis-aligned bounds of every drawn vertex at rest (model space, before scale).
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let mut acc: Option<(Vec3, Vec3)> = None;
        for m in self.meshes.iter().filter(|m| !self.materials.get(m.material).is_some_and(|x| x.hidden)) {
            let posed;
            let pts: &[[f32; 3]] = if m.skin.is_empty() {
                &m.positions
            } else {
                posed = m.posed(&m.rest_matrices(&self.joints)).0;
                &posed
            };
            for p in pts {
                let p = Vec3::from(*p);
                acc = Some(match acc {
                    Some((a, b)) => (a.min(p), b.max(p)),
                    None => (p, p),
                });
            }
        }
        acc
    }

    /// Makes the Bevy assets (main thread). Everything that needs no world ([`CpuModel::build`]) is done by the loading task for the
    /// models of a fight; this does both for the callers that have no task.
    pub fn to_assets(
        &mut self,
        meshes: &mut Assets<Mesh>,
        images: &mut Assets<Image>,
        mats: &mut Assets<XivMaterial>,
        ibms: &mut Assets<SkinnedMeshInverseBindposes>,
        lighting: &ModelLighting,
    ) -> ModelAssets {
        std::mem::take(self).build().add(meshes, images, mats, ibms, lighting, None)
    }

    /// The images, meshes and material descriptions of the model, made without the world (so in the loading task, not in a frame):
    /// the mip chains joined into one buffer per image (50-90 MB of copies for a model), the meshes with their skin and per-joint bounds.
    /// [`BuiltModel::add`] then only hands them to the asset stores.
    pub fn build(self) -> BuiltModel {
        self.build_with(None)
    }

    /// [`CpuModel::build`] with the memo of the reader that loaded the model: a texture whose image is already on the graphics card
    /// is not made into an image again (the materials will point at the old one).
    pub fn build_with(mut self, memo: Option<&super::load::TexMemo>) -> BuiltModel {
        let reuse = |key: &super::load::TexKey| memo.and_then(|m| m.image(key));
        // each texture is consumed (its CPU copy freed) as its image is made: 50-90 MB per model, see `CpuTexture::into_image`
        let images: Vec<TexSlot> = std::mem::take(&mut self.textures)
            .into_iter()
            .map(|t| {
                let key = (t.path.clone(), t.nearest);
                match reuse(&key) {
                    Some(h) => TexSlot::Reused(h),
                    None => {
                        let bytes = t.mips.iter().map(|m| m.len()).sum();
                        TexSlot::New(t.into_image(), key, bytes)
                    }
                }
            })
            .collect();
        let array = |a: CpuTexArray, path: &str| {
            let key = (path.to_string(), false);
            match reuse(&key) {
                Some(h) => TexSlot::Reused(h),
                None => {
                    let bytes = a.mips.iter().map(|m| m.len()).sum();
                    TexSlot::New(a.into_image(), key, bytes)
                }
            }
        };
        let [orb, norm] = super::monster::TILE_ARRAYS;
        let tiles = self.tiles.take().map(|(o, n)| (array(o, orb), array(n, norm)));
        let sphere = self.sphere.take().map(|s| array(s, super::monster::SPHERE_ARRAY));
        let bounds = self.bounds();
        let mut parts = Vec::new();
        for m in self.meshes {
            let Some(material) = self.materials.get(m.material).filter(|x| !x.hidden) else { continue };
            if m.indices.is_empty() {
                continue;
            }
            let compact = if m.skin.is_empty() || m.joints.len() != m.positions.len() || m.weights.len() != m.positions.len() {
                None
            } else {
                m.compact_skin()
            };
            // Bake unskinnable meshes once. Otherwise move the existing buffers
            // directly into Bevy, including the appearance's vertex colours.
            let (positions, normals, tangents) = if compact.is_none() && !m.skin.is_empty() {
                m.posed(&m.rest_matrices(&self.joints))
            } else {
                (m.positions, m.normals, m.tangents)
            };
            let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD)
                .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
                .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
                .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, m.uv0)
                .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, m.uv1)
                .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, tangents)
                .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, vertex_colors(material.kind, m.colors))
                .with_inserted_indices(Indices::U32(m.indices));
            let skin = match compact {
                Some((joints, weights, list)) => {
                    mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_INDEX, VertexAttributeValues::Uint16x4(joints));
                    mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, weights);
                    // per-joint bounds for `DynamicSkinnedMeshBounds` (culling follows the joints); without them the
                    // Aabb stays the bind-space one
                    let _ = mesh.generate_skinned_mesh_bounds();
                    let ibm: Vec<Mat4> = list.iter().map(|(_, b)| *b).collect();
                    Some((ibm, list.iter().map(|(s, _)| *s).collect::<Vec<usize>>()))
                }
                None => None,
            };
            parts.push(BuiltPart { mesh, material: m.material, skin });
        }
        BuiltModel {
            images,
            tiles,
            sphere,
            materials: std::mem::take(&mut self.materials),
            parts,
            joints: std::mem::take(&mut self.joints),
            tweaks: std::mem::take(&mut self.tweaks),
            scale: self.scale,
            bounds,
            hide_body: self.hide_body,
            held: std::mem::take(&mut self.held),
            emission: std::mem::take(&mut self.emission),
        }
    }

    /// Notes the meshes that cannot be skinned on the GPU (drawn in a CPU-baked rest pose). Joint matrices are held
    /// exactly (affine `GlobalTransform`, [`write_joints`]), shear included.
    pub fn note_joint_fidelity(&mut self) {
        let cpu: Vec<&str> = self.meshes.iter().filter(|m| !m.skin.is_empty() && m.compact_skin().is_none()).map(|m| m.name.as_str()).collect();
        if !cpu.is_empty() {
            self.notes.push(format!("meshes not GPU-skinnable (> 256 used joints, unweighted vertex or bad index): rest pose baked, not animatable: {}", cpu.join(", ")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_memory_concurrent_models_share_an_upload_without_crossing_sources() {
        let mut images = Assets::<Image>::default();
        let party = super::super::load::TexMemo::default();
        let other = super::super::load::TexMemo::default();
        let make = |nearest| TexSlot::New(Image::default(), ("skin.tex".into(), nearest), 4);
        let a = make(false);
        let b = make(false);
        let uploaded = a.add(&mut images, Some(&party));
        assert_eq!(b.add(&mut images, Some(&party)), uploaded);
        assert_eq!(images.len(), 1);
        assert_ne!(make(true).add(&mut images, Some(&party)), uploaded);
        assert_ne!(make(false).add(&mut images, Some(&other)), uploaded);
    }

    /// The visor rule (docs/tech/npc-re/visor.md section 3): the game multiplies the local rotation of `j_ex_met_va` on the right by a
    /// rotation of the entry's angle about local Z, with the standard quaternion convention (positive angle = counter-clockwise seen
    /// from +Z): a child hanging at +X of a hinge at the origin goes to +Y for +90 degrees, never to -Y; the bones under the hinge follow.
    #[test]
    fn a_positive_visor_angle_turns_counter_clockwise_about_the_local_z_and_the_children_follow() {
        let hinge = Mat4::from_translation(Vec3::new(0.0, 1.7, 0.1)) * Mat4::from_rotation_y(0.4);
        let child = hinge * Mat4::from_translation(Vec3::new(0.2, 0.0, 0.0));
        let mut m = vec![Mat4::IDENTITY, hinge, child];
        let t = ResolvedTweak { joint: 1, kind: JointTweakKind::RotateZ(90f32.to_radians()), below: vec![2], parent: None };
        apply_tweaks(&[t], &mut m);
        // the hinge keeps its place and turns by R_z on the right
        assert!(m[1].w_axis.abs_diff_eq(hinge.w_axis, 1e-5));
        assert!(m[1].abs_diff_eq(hinge * Mat4::from_rotation_z(90f32.to_radians()), 1e-5));
        // the point at +X of the hinge (in its own axes) is now at +Y of the hinge's own axes
        let before = hinge.transform_point3(Vec3::new(0.2, 0.0, 0.0));
        let after = m[1].transform_point3(Vec3::new(0.2, 0.0, 0.0));
        let local = hinge.inverse().transform_point3(after);
        assert!(local.abs_diff_eq(Vec3::new(0.0, 0.2, 0.0), 1e-5), "{local:?}");
        assert!((after - before).length() > 0.1);
        // the child follows the hinge: its own place is the old one turned about the hinge
        let moved = m[2].transform_point3(Vec3::ZERO);
        assert!(hinge.inverse().transform_point3(moved).abs_diff_eq(Vec3::new(0.0, 0.2, 0.0), 1e-5));
    }

    /// The tail rule (customize-8.0-exe.md 11.1): the second bone goes to `A.t + s (B.t - A.t)`, scaled along its own X; the bone
    /// under it shifts by the same offset and gets the same scale, the first bone does not move.
    #[test]
    fn the_tail_bone_slides_along_its_parent_line_and_what_hangs_under_it_follows() {
        let a = Mat4::from_translation(Vec3::new(0.0, 1.0, 0.0));
        let b = Mat4::from_translation(Vec3::new(0.0, 1.0, -0.2));
        let c = Mat4::from_translation(Vec3::new(0.0, 1.0, -0.5));
        let mut m = vec![a, b, c];
        let t = ResolvedTweak { joint: 1, kind: JointTweakKind::LerpFromParent { s: 1.5, scale: Vec3::new(1.5, 1.0, 1.0) }, below: vec![2], parent: Some(0) };
        apply_tweaks(&[t], &mut m);
        assert!(m[0].abs_diff_eq(a, 1e-6));
        assert!(m[1].w_axis.truncate().abs_diff_eq(Vec3::new(0.0, 1.0, -0.3), 1e-6));
        assert!(m[2].w_axis.truncate().abs_diff_eq(Vec3::new(0.0, 1.0, -0.6), 1e-6));
        assert!((m[2].x_axis.x - 1.5).abs() < 1e-6 && (m[2].y_axis.y - 1.0).abs() < 1e-6);
    }

    fn mesh(joints: Vec<[u16; 4]>, weights: Vec<[f32; 4]>, skin: usize) -> CpuMesh {
        let n = joints.len();
        CpuMesh {
            name: "t".into(),
            positions: vec![[0.0, 1.0, 0.0]; n],
            normals: vec![[0.0, 1.0, 0.0]; n],
            uv0: vec![[0.0; 2]; n],
            uv1: vec![[0.0; 2]; n],
            tangents: vec![[1.0, 0.0, 0.0, 1.0]; n],
            colors: vec![[1.0; 4]; n],
            joints,
            weights,
            indices: vec![],
            material: 0,
            skin: (0..skin).map(|i| (i, Mat4::from_translation(Vec3::X * i as f32))).collect(),
        }
    }

    #[test]
    fn compact_skin_remaps_used_joints_and_normalises() {
        let m = mesh(vec![[300, 7, 0, 0], [7, 0, 0, 0]], vec![[0.35, 0.35, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0]], 400);
        let (j, w, list) = m.compact_skin().unwrap();
        assert_eq!(list.iter().map(|(s, _)| *s).collect::<Vec<_>>(), vec![300, 7]);
        assert_eq!(j, vec![[0, 1, 0, 0], [1, 0, 0, 0]]);
        assert!((w[0][0] - 0.5).abs() < 1e-6 && (w[0][1] - 0.5).abs() < 1e-6);
        // the GPU blend with the compacted skin equals the CPU blend with the full one
        let full: Vec<Mat4> = m.skin.iter().map(|(_, b)| *b).collect();
        let cpu = m.posed(&full).0;
        for v in 0..2 {
            let mut q = Vec3::ZERO;
            for k in 0..4 {
                q += list[j[v][k] as usize].1.transform_point3(Vec3::from(m.positions[v])) * w[v][k];
            }
            assert!((q - Vec3::from(cpu[v])).length() < 1e-5);
        }
    }

    /// The mip chain as it was first written (per channel, clamped source coordinates).
    fn naive_mips(width: u32, height: u32, level0: Vec<u8>) -> Vec<Vec<u8>> {
        let mut mips = vec![level0];
        let (mut w, mut h) = (width, height);
        while w > 1 || h > 1 {
            let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
            let src = mips.last().unwrap();
            let mut dst = vec![0u8; (nw * nh * 4) as usize];
            for y in 0..nh {
                for x in 0..nw {
                    for c in 0..4 {
                        let mut sum = 0u32;
                        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                            let sx = (2 * x + dx).min(w - 1);
                            let sy = (2 * y + dy).min(h - 1);
                            sum += src[((sy * w + sx) * 4 + c) as usize] as u32;
                        }
                        dst[((y * nw + x) * 4 + c) as usize] = ((sum + 2) / 4) as u8;
                    }
                }
            }
            mips.push(dst);
            w = nw;
            h = nh;
        }
        mips
    }

    #[test]
    fn box_mips_keep_their_texels() {
        for (w, h) in [(1, 1), (8, 8), (5, 3), (2, 7), (16, 1)] {
            let px: Vec<u8> = (0..w * h * 4).map(|i: u32| (i.wrapping_mul(2654435761) >> 7) as u8).collect();
            let t = CpuTexture::with_box_mips("t".into(), w, h, px.clone(), false);
            assert_eq!(t.mips, naive_mips(w, h, px), "{w}x{h}");
        }
    }

    /// `build` is the part of the conversion that needs no world: the images come out with their whole mip chain in one buffer, and a part
    /// whose material does not exist (or is hidden) is left out, as `to_assets` always did.
    #[test]
    fn build_makes_the_images_without_a_world_and_leaves_out_parts_without_material() {
        let mut m = CpuModel::default();
        m.textures.push(CpuTexture::with_box_mips("t".into(), 4, 4, vec![255; 64], false));
        let mut part = mesh(vec![[0; 4]], vec![[1.0, 0.0, 0.0, 0.0]], 0);
        part.indices = vec![0, 0, 0];
        part.material = 3;
        m.meshes.push(part);
        let b = m.build();
        assert_eq!(b.images.len(), 1);
        let TexSlot::New(img, _, bytes) = &b.images[0] else { panic!("no memo: the image is made") };
        assert_eq!(img.texture_descriptor.mip_level_count, 3);
        assert_eq!(img.data.as_ref().map(|d| d.len()), Some(64 + 16 + 4));
        assert_eq!(*bytes, 64 + 16 + 4);
        assert!(b.parts.is_empty());
    }

    #[test]
    fn only_character_gear_squares_rgb_at_upload_and_keeps_coverage() {
        let c = [[1.0, 0.5, 0.25, 0.5]];
        let colours = c.to_vec();
        let ptr = colours.as_ptr();
        let converted = vertex_colors(ShaderKind::Character, colours);
        assert_eq!(converted.as_ptr(), ptr);
        assert_eq!(converted, [[1.0, 0.25, 0.0625, 0.5]]);
        assert_eq!(vertex_colors(ShaderKind::LegacyA, c.to_vec()), c);
    }

    #[test]
    fn compact_skin_refuses_unweighted_and_oversized() {
        assert!(mesh(vec![[0; 4]], vec![[0.0; 4]], 1).compact_skin().is_none());
        let many: Vec<[u16; 4]> = (0..300u16).map(|i| [i, 0, 0, 0]).collect();
        assert!(mesh(many, vec![[1.0, 0.0, 0.0, 0.0]; 300], 300).compact_skin().is_none());
    }
}
