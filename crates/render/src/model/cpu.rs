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

/// RGBA8 texture with its mip chain (level 0 first), raw texel values.
#[derive(Clone, Debug)]
pub struct CpuTexture {
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub mips: Vec<Vec<u8>>,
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
        CpuTexture { path, width, height, mips, nearest }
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
        CpuTexture { path, width, height, mips, nearest }
    }

    /// The image of the whole mip chain; level 0's buffer is reused for the data, so only one level is ever copied.
    fn into_image(mut self) -> Image {
        let levels = self.mips.len() as u32;
        let rest = self.mips.split_off(1.min(self.mips.len()));
        let mut data = self.mips.pop().unwrap_or_default();
        data.reserve_exact(rest.iter().map(|m| m.len()).sum());
        for m in rest {
            data.extend_from_slice(&m);
        }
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
}

/// One bone tweak of a figure (the spec of [`CpuModel::tweaks`]).
#[derive(Clone, Debug, PartialEq)]
pub struct JointTweak {
    pub bone: String,
    pub kind: JointTweakKind,
}

/// A [`JointTweak`] resolved against the model's joints: the joint index and the indices of the joints under it.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedTweak {
    pub joint: usize,
    pub kind: JointTweakKind,
    pub below: Vec<usize>,
}

/// Applies the tweaks, in order, to the posed model-space joint matrices.
pub fn apply_tweaks(tweaks: &[ResolvedTweak], m: &mut [Mat4]) {
    for t in tweaks {
        let Some(&cur) = m.get(t.joint) else { continue };
        match t.kind {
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
    /// the model projects into the shadow maps of the level lights (`bg::shadow_lights`): players only `[choisi]`, see
    /// `docs/tech/render-models.md` 12 quater
    pub casts_light_shadow: bool,
    /// the detail tile arrays (`tile_orb_array`, `tile_norm_array`) when the loader found them: the materials whose
    /// `params.tile.x` is 1 read them
    pub tiles: Option<(CpuTexArray, CpuTexArray)>,
    /// the sphere map array (`chara/common/texture/sphere_d_array.tex`, `g_SamplerSphereMap`) when the loader found it: the
    /// materials whose `params.tile.y` is 1 read it (glass of `characterglass.shpk`)
    pub sphere: Option<CpuTexArray>,
    /// where each held weapon sits (dressed humans): the effect of a weapon follows this frame
    pub held: Vec<HeldFrame>,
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
    pub mips: Vec<Vec<u8>>,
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
    /// [`CpuModel::casts_light_shadow`]
    pub casts_light_shadow: bool,
    /// the held weapons' frames ([`CpuModel::held`])
    pub held: Arc<Vec<HeldFrame>>,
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
) {
    for (root, mj, pose) in &roots {
        if !root.is_changed() && !pose.as_ref().is_some_and(|p| p.is_changed()) {
            continue;
        }
        let r = root.affine();
        let mut posed: Vec<Mat4> = mj.joints.iter().enumerate().map(|(i, j)| pose.as_ref().and_then(|p| p.0.get(i)).copied().unwrap_or(j.rest)).collect();
        apply_tweaks(&mj.tweaks, &mut posed);
        for (m, e) in posed.into_iter().zip(&mj.entities) {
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
        for p in &self.parts {
            let vis = if self.hide_body { Visibility::Hidden } else { Visibility::Inherited };
            let mut e = commands.spawn((Mesh3d(p.mesh.clone()), MeshMaterial3d(p.material.clone()), Transform::default(), vis, ChildOf(root)));
            if self.casts_light_shadow {
                e.insert(crate::bg::shadow_lights::caster_layers());
            }
            if let Some((ibm, slots)) = &p.skin {
                let joints: Vec<Entity> = slots.iter().filter_map(|s| entities.get(*s).copied()).collect();
                if joints.len() == slots.len() {
                    // the Aabb follows the joints (the mesh's bounds are per joint, `to_assets`)
                    e.insert((SkinnedMesh { inverse_bindposes: ibm.clone(), joints }, DynamicSkinnedMeshBounds));
                }
            }
        }
        commands.entity(root).insert(ModelJoints { entities, joints: self.joints.clone(), tweaks: self.tweaks.clone() });
    }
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

    /// Makes the Bevy assets (main thread).
    pub fn to_assets(
        &mut self,
        meshes: &mut Assets<Mesh>,
        images: &mut Assets<Image>,
        mats: &mut Assets<XivMaterial>,
        ibms: &mut Assets<SkinnedMeshInverseBindposes>,
        lighting: &ModelLighting,
    ) -> ModelAssets {
        // each texture is consumed (its CPU copy freed) as its image is made: 50-90 MB per model, see `CpuTexture::into_image`
        let tex: Vec<Handle<Image>> = std::mem::take(&mut self.textures).into_iter().map(|t| images.add(t.into_image())).collect();
        let lights = lighting.uniform();
        let tiles = self.tiles.take().map(|(o, n)| (images.add(o.into_image()), images.add(n.into_image())));
        let sphere = self.sphere.take().map(|s| images.add(s.into_image()));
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
                    lights: lights.clone(),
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
        let mut parts = Vec::new();
        for m in &self.meshes {
            let Some(Some(mat)) = mat_handles.get(m.material) else { continue };
            if m.indices.is_empty() {
                continue;
            }
            let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD)
                .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, m.positions.clone())
                .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, m.normals.clone())
                .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, m.uv0.clone())
                .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, m.uv1.clone())
                .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, m.tangents.clone())
                .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, m.colors.clone())
                .with_inserted_indices(Indices::U32(m.indices.clone()));
            let compact = if m.skin.is_empty() || m.joints.len() != m.positions.len() || m.weights.len() != m.positions.len() {
                None
            } else {
                m.compact_skin()
            };
            let skin = match compact {
                Some((joints, weights, list)) => {
                    mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_INDEX, VertexAttributeValues::Uint16x4(joints));
                    mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, weights);
                    // per-joint bounds for `DynamicSkinnedMeshBounds` (culling follows the joints); without them the
                    // Aabb stays the bind-space one
                    let _ = mesh.generate_skinned_mesh_bounds();
                    let ibm: Vec<Mat4> = list.iter().map(|(_, b)| *b).collect();
                    Some((ibms.add(SkinnedMeshInverseBindposes::from(ibm)), list.iter().map(|(s, _)| *s).collect()))
                }
                None if !m.skin.is_empty() => {
                    // not skinnable on the GPU (see `compact_skin`): drawn in its rest pose, CPU-skinned once
                    let (p, n, t) = m.posed(&m.rest_matrices(&self.joints));
                    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, p);
                    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, n);
                    mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, t);
                    None
                }
                None => None,
            };
            parts.push(ModelPart { mesh: meshes.add(mesh), material: mat.clone(), skin });
        }
        ModelAssets { parts, joints: Arc::new(self.joints.clone()), tweaks: Arc::new(self.tweaks.clone()), scale: self.scale, bounds: self.bounds(), hide_body: self.hide_body, casts_light_shadow: self.casts_light_shadow, held: Arc::new(self.held.clone()) }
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

    /// The visor rule (docs/tech/npc-re/visor.md section 3): the game multiplies the local rotation of `j_ex_met_va` on the right by a
    /// rotation of the entry's angle about local Z, with the standard quaternion convention (positive angle = counter-clockwise seen
    /// from +Z): a child hanging at +X of a hinge at the origin goes to +Y for +90 degrees, never to -Y; the bones under the hinge follow.
    #[test]
    fn a_positive_visor_angle_turns_counter_clockwise_about_the_local_z_and_the_children_follow() {
        let hinge = Mat4::from_translation(Vec3::new(0.0, 1.7, 0.1)) * Mat4::from_rotation_y(0.4);
        let child = hinge * Mat4::from_translation(Vec3::new(0.2, 0.0, 0.0));
        let mut m = vec![Mat4::IDENTITY, hinge, child];
        let t = ResolvedTweak { joint: 1, kind: JointTweakKind::RotateZ(90f32.to_radians()), below: vec![2] };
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

    #[test]
    fn compact_skin_refuses_unweighted_and_oversized() {
        assert!(mesh(vec![[0; 4]], vec![[0.0; 4]], 1).compact_skin().is_none());
        let many: Vec<[u16; 4]> = (0..300u16).map(|i| [i, 0, 0, 0]).collect();
        assert!(mesh(many, vec![[1.0, 0.0, 0.0, 0.0]; 300], 300).compact_skin().is_none());
    }
}
