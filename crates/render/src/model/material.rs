//! [`XivMaterial`]: one Bevy material for every game model, the per-pixel formula chosen by [`ShaderKind`] in the
//! uniform (one pipeline per cull mode / alpha mode, not per shader package), and [`ModelLighting`], the light inputs
//! of the character pixel shaders as a small resource the arena code fills.

use bevy::asset::Asset;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::reflect::TypePath;
use bevy::render::render_resource::{AsBindGroup, Face, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError};
use bevy::shader::ShaderRef;

/// Which game pixel shader a material runs (`xiv_model.wesl` `kind`). Numbers are shared with the shader.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShaderKind {
    /// characterlegacy key set B: `_d _n _id` (+ `_s`/`_m` unread) (model_port/02 §2, §4; PS 135/137)
    LegacyB = 0,
    /// characterlegacy key set A: `_n _m _id`, no diffuse texture (02 §2, §4; PS 130/132)
    LegacyA = 1,
    /// characterlegacy key set C (`C8BD1DEF = A02F4828`): `_d _n _m(_s) _id` (02 §2, 04 §2; PS 140/142)
    LegacyC = 2,
    /// skin.shpk body PS 6 (20 §2)
    SkinBody = 3,
    /// skin.shpk face PS 0 (20 §2)
    SkinFace = 4,
    /// skin.shpk body with fur PS 10 (Hrothgar, 20 §2)
    SkinFur = 5,
    /// hair.shpk PS 1 (20 §3)
    Hair = 6,
    /// hair.shpk PS 7 (eyebrows / face hair, 20 §3)
    HairFace = 7,
    /// iris.shpk PS 6 (20 §4)
    Iris = 8,
    /// charactertattoo.shpk PS 1 (20 §5)
    Tattoo = 9,
    /// charactertransparency.shpk PS 25 (20 §6): set-A albedo, alpha = normal.b
    Transparency = 10,
    /// No usable data: flat grey, lit (the loader logs why).
    Flat = 11,
}

/// Alpha handling of a material (decided on the CPU from the shader package and the material constants).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AlphaKind {
    Opaque,
    /// `discard` below `threshold` (uniform `mode.z`)
    Test,
    /// alpha-blended (drawn in Bevy's transparent pass, sorted)
    Blend,
}

/// The uniform block of a material. Every field is a `vec4` (WGSL layout = Rust layout, no padding surprises).
#[derive(Clone, Debug, ShaderType)]
pub struct XivMaterialUniform {
    /// x shader kind, y alpha kind (0 opaque, 1 test, 2 blend), z alpha threshold (g_AlphaThreshold), w vertex-alpha
    /// mix `cb0[15].x` (id 0xAD94E254: AO / alpha = N.b * (k (1 - vc.w) + vc.w))
    pub mode: Vec4,
    /// texture present: diffuse, normal, mask, index
    pub has: Vec4,
    /// x decal present, y emissive multiplier `m_EmissiveColor` (host value, 1 assumed: OPEN), z legacy `cb0[11].x`
    /// (0x15B70E35, set C lobe switch), w normal strength (hair / iris: g_NormalScale = cb0[11].y)
    pub misc: Vec4,
    /// g_DiffuseColor (cb0[0].xyz, SQUARED on the CPU as the shaders do), w MuscleTone
    pub diffuse_mul: Vec4,
    /// customize colours (linear, as Meddle writes them): rgb, w = the colour's `.w` (lip alpha, iris ring...)
    pub skin: Vec4,
    pub lip: Vec4,
    pub main_color: Vec4,
    pub mesh_color: Vec4,
    pub option_color: Vec4,
    pub left_color: Vec4,
    pub right_color: Vec4,
    /// face paint: rgb colour, w alpha (g_DecalColor)
    pub decal: Vec4,
    /// x FacePaintUvMultiplier, y FacePaintUvOffset
    pub decal_uv: Vec4,
    /// iris: rgb g_WhiteEyeColor^2 (cb0[2].xyz^2), w lum(g_SpecularColorMask) (iris specular strength)
    pub sclera: Vec4,
    /// iris: x cb0[8].z, y cb0[8].w (0x1A60F60E), z g_IrisOptionColorRate (cb0[13].w), w g_IrisThickness (cb0[13].z)
    pub iris: Vec4,
    /// colour table, 32 rows: rgb diffuse, a = gloss power P (half 3)
    pub row_diffuse: [Vec4; 32],
    /// rgb specular, a = specular strength S7 (half 7)
    pub row_specular: [Vec4; 32],
    /// rgb emissive, a = rows in the table (16 or 32, same value in every row)
    pub row_emissive: [Vec4; 32],
}

impl Default for XivMaterialUniform {
    fn default() -> Self {
        XivMaterialUniform {
            mode: Vec4::new(ShaderKind::Flat as u32 as f32, 0.0, 0.0, 0.0),
            has: Vec4::ZERO,
            misc: Vec4::new(0.0, 1.0, 0.0, 1.0),
            diffuse_mul: Vec4::ONE,
            skin: Vec4::ONE,
            lip: Vec4::ZERO,
            main_color: Vec4::ONE,
            mesh_color: Vec4::ONE,
            option_color: Vec4::ONE,
            left_color: Vec4::ONE,
            right_color: Vec4::ONE,
            decal: Vec4::ZERO,
            decal_uv: Vec4::new(1.0, 0.0, 0.0, 0.0),
            sclera: Vec4::ONE,
            iris: Vec4::ZERO,
            row_diffuse: [Vec4::new(1.0, 1.0, 1.0, 20.0); 32],
            row_specular: [Vec4::new(0.0, 0.0, 0.0, 0.0); 32],
            row_emissive: [Vec4::new(0.0, 0.0, 0.0, 32.0); 32],
        }
    }
}

/// Light inputs of the model shaders (uniform). Filled from [`ModelLighting`] by [`push_lighting`].
#[derive(Clone, Debug, Default, ShaderType)]
pub struct LightUniform {
    /// xyz direction from the surface TOWARDS the light (world, normalised), w unused
    pub sun_dir: Vec4,
    /// rgb diffuse colour (linear), w unused
    pub sun_color: Vec4,
    /// rgb specular colour, w unused
    pub sun_specular: Vec4,
    /// x camera light diffuse, y camera light specular, z rim strength, w rim offset (m_CameraLight, 22 §2)
    pub camera: Vec4,
    /// per channel: (k1 C[x], k1 C[y], k1 C[z], k0 C[0]) of the SH ambient (22 §1)
    pub sh_r: Vec4,
    pub sh_g: Vec4,
    pub sh_b: Vec4,
    /// x shRecipScale S (clamp of the ambient), y exposure m_Misc2.x, z legacy ambient factor (0.6), w unused
    pub misc: Vec4,
}

/// Light inputs of the character pixel shaders, in the game's terms (docs/tech/render-models.md section 4). The arena
/// code replaces these; until then the defaults below are what the TEA notes prove or the closest stand-in.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct ModelLighting {
    /// Direction from the surface towards the light (world = Bevy frame). Default: towards the ceiling spot of the
    /// P1 arena, the one light that reaches the centre (model_port/12 §1: spot at (99.77, 35.8, 90.35), the arena
    /// centre (100, 0, 100)). It stands for `LightDiffuse` / `LightSpecular` (the scene-light accumulation the
    /// character pass reads), not computed yet: a point light treated as directional (OPEN).
    pub sun_dir: Vec3,
    /// Diffuse colour of that light at the centre: E_up = (0.813, 0.768, 0.640) (model_port/22 §3, from 14).
    pub sun_color: Vec3,
    /// Specular colour (scene lights have specular = 1 in the LGB, 12 §1): same as the diffuse.
    pub sun_specular: Vec3,
    /// m_CameraLight.m_DiffuseSpecular .x / .y = f L (0.75, 0.75) with L = 1, f = 1 (22 §2, §6).
    pub camera_diffuse: f32,
    pub camera_specular: f32,
    /// m_Rim .x (strength) and .y (offset): constants not read (22 §2, `k` and 0x1428b9a70): 0 = off (OPEN).
    pub rim_strength: f32,
    pub rim_offset: f32,
    /// SH ambient: per channel R, G, B the first four coefficients of the `.amb` key in file order (Y00, Y1-1 ~ y,
    /// Y10 ~ z, Y11 ~ x), gain g applied. Default: `evl8097323.amb` key 0, g = 1 (22 §1, §6).
    pub sh: [[f32; 4]; 3],
    /// g_CommonParameter.m_Misc2.x = 1 (22 §6).
    pub exposure: f32,
}

impl Default for ModelLighting {
    fn default() -> Self {
        let spot = Vec3::new(99.77, 35.8, 90.35);
        let centre = Vec3::new(100.0, 0.0, 100.0);
        ModelLighting {
            sun_dir: (spot - centre).normalize(),
            sun_color: Vec3::new(0.813, 0.768, 0.640),
            sun_specular: Vec3::new(0.813, 0.768, 0.640),
            camera_diffuse: 0.75,
            camera_specular: 0.75,
            rim_strength: 0.0,
            rim_offset: 0.0,
            // packs/tea/game/bg/ex1/02_dra_d2/alx/d2az/level/envl/evl8097323.amb, key 0, coefficients 0..3 per channel
            sh: [
                [0.058_964_39, -0.003_183_636, 0.016_508_386, -0.000_950_226_9],
                [0.055_377_05, -0.003_074_686, 0.015_589_955, -0.000_869_812_2],
                [0.038_034_45, -0.002_296_036, 0.011_195_029, -0.000_649_077_9],
            ],
            exposure: 1.0,
        }
    }
}

impl ModelLighting {
    /// The uniform: SH packed as `g_AmbientParam` does (22 §1): `v_c = (k1 C3, k1 C1, k1 C2, k0 C0)`, k0 = sqrt(pi)/2,
    /// k1 = sqrt(pi/3), S = max over channels of the sum of |v_c|.
    pub fn uniform(&self) -> LightUniform {
        const K0: f32 = 0.886_227;
        const K1: f32 = 1.023_327;
        let v = |c: [f32; 4]| Vec4::new(K1 * c[3], K1 * c[1], K1 * c[2], K0 * c[0]);
        let (r, g, b) = (v(self.sh[0]), v(self.sh[1]), v(self.sh[2]));
        let s = [r, g, b].iter().map(|x| x.abs().dot(Vec4::ONE)).fold(0.0f32, f32::max);
        LightUniform {
            sun_dir: self.sun_dir.normalize_or_zero().extend(0.0),
            sun_color: self.sun_color.extend(0.0),
            sun_specular: self.sun_specular.extend(0.0),
            camera: Vec4::new(self.camera_diffuse, self.camera_specular, self.rim_strength, self.rim_offset),
            sh_r: r,
            sh_g: g,
            sh_b: b,
            misc: Vec4::new(s, self.exposure, 0.6, 0.0),
        }
    }
}

/// The material of every game model. Textures hold the raw texel values (`Rgba8Unorm`, no sRGB decode): the game
/// shaders square them where they mean colour.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
#[bind_group_data(XivMaterialKey)]
pub struct XivMaterial {
    #[uniform(0)]
    pub params: XivMaterialUniform,
    #[uniform(1)]
    pub lights: LightUniform,
    #[texture(2)]
    #[sampler(3)]
    pub diffuse: Option<Handle<Image>>,
    #[texture(4)]
    #[sampler(5)]
    pub normal: Option<Handle<Image>>,
    #[texture(6)]
    #[sampler(7)]
    pub mask: Option<Handle<Image>>,
    #[texture(8)]
    #[sampler(9)]
    pub index: Option<Handle<Image>>,
    #[texture(10)]
    #[sampler(11)]
    pub decal: Option<Handle<Image>>,
    /// Back faces culled (mtrl shader flag 0x1 HideBackfaces; Meddle `RenderBackfaces = false`).
    pub cull_back: bool,
    pub alpha: AlphaKind,
}

/// Pipeline key: what changes the pipeline (cull mode; blend comes from `alpha_mode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct XivMaterialKey {
    cull_back: bool,
}

impl From<&XivMaterial> for XivMaterialKey {
    fn from(m: &XivMaterial) -> Self {
        XivMaterialKey { cull_back: m.cull_back }
    }
}

impl Material for XivMaterial {
    fn fragment_shader() -> ShaderRef {
        super::XIV_MODEL_SHADER.into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        match self.alpha {
            AlphaKind::Opaque => AlphaMode::Opaque,
            // the shader discards itself (threshold in the uniform); Mask makes Bevy keep it in the opaque phase
            AlphaKind::Test => AlphaMode::Mask(self.params.mode.z.max(0.0)),
            AlphaKind::Blend => AlphaMode::Blend,
        }
    }

    // No prepass and no shadow casting: the fight camera has no prepass and no light casts shadows yet; the default
    // prepass shader would also ignore the alpha test.
    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = if key.bind_group_data.cull_back { Some(Face::Back) } else { None };
        Ok(())
    }
}

/// Copies [`ModelLighting`] into every model material when it changes (new materials take it at creation,
/// [`super::cpu::CpuModel::to_assets`]).
pub fn push_lighting(lighting: Res<ModelLighting>, mut mats: ResMut<Assets<XivMaterial>>) {
    if !lighting.is_changed() || lighting.is_added() {
        return;
    }
    let u = lighting.uniform();
    let ids: Vec<AssetId<XivMaterial>> = mats.ids().collect();
    for id in ids {
        if let Some(mut m) = mats.get_mut(id) {
            m.lights = u.clone();
        }
    }
}
