//! [`XivMaterial`]: one Bevy material for every game model, with the per-pixel formula chosen by [`ShaderKind`]
//! in the uniform. [`ModelLighting`] supplies the arena lighting and the creator's optional local light rig.

use bevy::asset::{Asset, uuid_handle, RenderAssetUsages};
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::render::storage::ShaderBuffer;
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::reflect::TypePath;
use bevy::render::render_resource::{AsBindGroup, BlendComponent, BlendFactor, BlendOperation, Face, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError};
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
    /// A model that does not come from the game (`ShaderPackage == "xivsim_generic"`, written by `tools/skinfit`):
    /// base colour x factor, optional tangent-space normal, Lambert + weak Blinn (docs/tech/skinfit.md section 2).
    Generic = 12,
    /// character.shpk (Dawntrail) and characterglass.shpk: G-buffer pass 167 / 1 and lit pass 119 / 3 (model_port/30)
    Character = 13,
    /// hair.shpk of the 8.0 face (key `0x24826489` = `0x4B3D7863`, PS 22): the eyebrows and eyelashes, two colours of their own
    HairLash = 14,
    /// characterocclusion.shpk PS 0: the eyelid shadow, a multiplier of what is under it (`chara-7x-shaders.md`)
    Occlusion = 15,
}

/// Alpha handling of a material (decided on the CPU from the shader package and the material constants).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AlphaKind {
    Opaque,
    /// `discard` below `threshold` (uniform `mode.z`)
    Test,
    /// alpha-blended (drawn in Bevy's transparent pass, sorted)
    Blend,
    /// premultiplied blend (`rgb + dst (1 - a)`): the glass of `characterglass.shpk`, lit colour weighted by the coverage
    /// while the specular is added whole
    Premultiplied,
    /// `dst * src`: the eyelid shadow mesh (`characterocclusion.shpk`)
    Multiply,
}

/// The uniform block of a material. Every field is a `vec4` (WGSL layout = Rust layout, no padding surprises).
#[derive(Clone, Debug, ShaderType)]
pub struct XivMaterialUniform {
    /// x shader kind, y alpha kind (0 opaque, 1 test, 2 blend), z alpha threshold (g_AlphaThreshold), w vertex-alpha
    /// mix `cb0[15].x` (id 0xAD94E254: AO / alpha = N.b * (k (1 - vc.w) + vc.w)), or g_ShadowAlphaThreshold for face skin.
    pub mode: Vec4,
    /// texture present: diffuse, normal, mask, index
    pub has: Vec4,
    /// x decal present, y emissive multiplier `m_EmissiveColor` (host value, 1 assumed: OPEN), z legacy `cb0[11].x`
    /// (0x15B70E35, set C lobe switch) or texture mip bias for face skin and hair, w normal strength (hair / iris: g_NormalScale = cb0[11].y)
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
    /// `Generic` only: `BaseColorFactor` (linear rgba), multiplies the base texture
    pub generic_color: Vec4,
    /// `Character`: x glass (characterglass.shpk), y mask floor, z separate vertex G/B factors, w split opaque and translucent passes.
    pub extra: Vec4,
    /// `Character` only, per row: x exposure (half 11, diffuse multiplier), y roughness (16), z metalness (18), w
    /// view-angle row blend exponent (19, "anisotropy" in the public naming)
    pub row_extra: [Vec4; 32],
    /// `Character` only, per row: x sheen rate (12), y sheen tint (13), z sheen aperture (14), w unused
    pub row_sheen: [Vec4; 32],
    /// 8.0 extended customise parameter (docs/tech/npc-re/chara-8.0-shaders.md; all zero = the game before 8.0, nothing read):
    /// x 1 = extended branch, y `m_CustomizeFlag`, z face paint layer 2 texture present, w layer 3 texture present
    pub ext: Vec4,
    /// 8.0: rgb `m_SkinColorAdjusted`
    pub skin_adjusted: Vec4,
    /// 8.0: rgb `m_EyeBrowColor`, `m_EyeLashColor` (the `HairLash` shader)
    pub brow: Vec4,
    pub lash: Vec4,
    /// 8.0: face paint layers 2 and 3, rgb colour and w opacity (`m_FaceDecalColor1`, `2`)
    pub decal2: Vec4,
    pub decal3: Vec4,
    /// 8.0: x layer 1, y layer 2, z layer 3 mirrored (1) or not (0)
    pub decal_rev: Vec4,
    /// Detail tiles (`g_SamplerTileOrb` / `g_SamplerTileNormal`, docs/tech/npc-re/chara-7x-shaders.md "Tuiles"): x 1 = the two arrays
    /// are bound and this material reads them, 0 = the state before the tiles. y 1 = sphere map enabled.
    /// Skin alone uses z for the shading model's subsurface width and w for the tile mip bias.
    /// Its single tile and diagonal UV transform occupy row 0 of row_tile / row_tmat.
    pub tile: Vec4,
    /// per row: x layer (half 25 x 64), y alpha (half 26), z sphere strength (half 21), w sphere map index (half 27)
    pub row_tile: [Vec4; 32],
    /// per row: the 2 x 2 matrix (halves 28 to 31) from the UV to the tile UV
    pub row_tmat: [Vec4; 32],
    /// Hair lit pass (hair.shpk PS 3, row of `g_ShaderTypeParameter` of the material): x 1 = the hair lobes run (lighting type HAIR and the
    /// mesh carries its flow: the tangent slot holds the strand direction, `uv1` = (angle of the normal-map tangent, binormal sign));
    /// yzw the three specular shifts (primary, back scatter, secondary; radians)
    pub hair: Vec4,
    /// x `BackScatterPower`, y / z roughness offset rates (back scatter / secondary), w 1 = the material has shader flags 0x10 / 0x20
    /// and the game draws its translucent twin (hair passes 4 and 0xb; read on the CPU only, `monster.rs`)
    pub hair2: Vec4,
    /// Iris, `m_IrisParam[eye]` (docs/tech/npc-re/customize-8.0-exe.md 10.1): x, y the local scale of the bone `j_f_irisprm_l` / `_r`, z one
    /// over its z scale (the exponent of the pupil), w 0; `(1, 1, 1, 0)` when the skeleton lacks the bone
    pub eye_l: Vec4,
    pub eye_r: Vec4,
    /// Iris: x `EyePupilRate` (`float4` 10 `.w`), y `m_EyeHighlightRate` (`float4` 7 `.w`, the catchlight strength), z layer of the sphere
    /// map (`g_SphereMapIndex`, -1 = the iris draws none), w the `p0` of the pupil table of this iris material (the rate is rewritten
    /// from it when the pupil size changes)
    pub eye: Vec4,
    /// Iris: x `cb0[12].w` (`0x37DEA328`, the radius of the iris in UV; 0 = the material has none: the UV is not deformed), y `cb0[13].y`
    /// (`0x285F72D2`, left / right mix of the ring weight), z, w unused
    pub eye_c: Vec4,
    /// Iris ring: xy `cb0[7].zw` (`0xE18398AE`), zw `cb0[8].xy` (`0x5B608CFE`)
    pub ring_a: Vec4,
    /// Iris ring: xyz `g_IrisRingForceColor` (`cb0[5].xyz`, `0x58DE06E2`)
    pub ring_b: Vec4,
    /// Face skin, lips of the 8.0 shaders: xy `m_LipMaskUvScale`, zw `m_LipMaskUvOffset` (`float4` 14)
    pub lip_uv: Vec4,
    /// Face skin, lips: x `m_LipGlossRate` (`float4` 9 `.w`), y 1 = the lip mask texture is bound, 0 = the mask is the normal's alpha.
    /// z = multiplier of the green roughness channel under the lip colour (skin.shpk cb0[3].w).
    pub lip2: Vec4,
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
            generic_color: Vec4::ONE,
            extra: Vec4::ZERO,
            row_extra: [Vec4::new(1.0, 0.5, 0.0, 0.0); 32],
            row_sheen: [Vec4::ZERO; 32],
            ext: Vec4::ZERO,
            skin_adjusted: Vec4::ZERO,
            brow: Vec4::ZERO,
            lash: Vec4::ZERO,
            decal2: Vec4::ZERO,
            decal3: Vec4::ZERO,
            decal_rev: Vec4::ZERO,
            tile: Vec4::ZERO,
            row_tile: [Vec4::ZERO; 32],
            row_tmat: [Vec4::new(16.0, 0.0, 0.0, 16.0); 32],
            hair: Vec4::ZERO,
            hair2: Vec4::ZERO,
            eye_l: Vec4::new(1.0, 1.0, 1.0, 0.0),
            eye_r: Vec4::new(1.0, 1.0, 1.0, 0.0),
            eye: Vec4::new(1.0, 0.0, -1.0, 0.0),
            eye_c: Vec4::ZERO,
            ring_a: Vec4::ZERO,
            ring_b: Vec4::ZERO,
            lip_uv: Vec4::new(1.0, 1.0, 0.0, 0.0),
            lip2: Vec4::new(1.0, 0.0, 1.0, 0.0),
        }
    }
}

/// All model parts in a world share this fixed-size, read-only block. Updating
/// the scene no longer invalidates the material bindings of every model.
pub(super) const MODEL_LIGHTS: Handle<ShaderBuffer> = uuid_handle!("74ae22f7-2251-4860-a7c3-b9a9587dfe9a");
pub(super) const LEVEL_LIGHTS: Handle<ShaderBuffer> = uuid_handle!("ca20816c-0b48-4722-940c-5999c213cb7b");
pub(super) const NEUTRAL_EMISSION: Handle<ShaderBuffer> = uuid_handle!("d7faa58c-3e05-499a-8fd1-f4efab022581");

/// Light inputs of the model shaders. Filled from [`ModelLighting`] by [`push_lighting`].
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
    /// environment reflection (`g_AmbientParam`, character lit pass): x reflectionScale, y reflectionOffset, z bakeLightRate,
    /// w 1 when the cube map is bound and the reflection is on
    pub env: Vec4,
    /// x specular glare gain, y PS 137 reflection option, z emissive glare gain (ENVB kind 8).
    pub glare: Vec4,
}

impl LightUniform {
    fn words(&self) -> [[f32; 4]; 10] {
        [self.sun_dir, self.sun_color, self.sun_specular, self.camera, self.sh_r, self.sh_g, self.sh_b, self.misc, self.env, self.glare]
            .map(|v| v.to_array())
    }
}

/// Immutable spatial light table, shared between changes of camera, pose and weather.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalLighting(std::sync::Arc<[[u32; 4]]>);

impl LocalLighting {
    pub(super) fn is_active(&self) -> bool {
        !self.0.is_empty()
    }
}

/// Saved strength of the game's character light, from 0 to 100.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CharacterLight(pub u8);

impl CharacterLight {
    /// 8.0 benchmark: 140267c60 converts CharaLight to a level in 0.2..1,
    /// 140449540 halves the amount above 0.2 for a model (140440cc0,
    /// renderer +0x4e8). This is separate from exposure and scene lights.
    fn apply(self, uniform: &mut LightUniform) {
        let level = 0.2 + 0.8 * (f32::from(self.0.min(100)) / 100.);
        let gain = 0.2 + (level - 0.2) * 0.5;
        uniform.camera.x *= gain;
        uniform.camera.y *= gain;
    }
}

impl Default for CharacterLight {
    fn default() -> Self {
        Self(40)
    }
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
    /// The environment cube map of the level (the `g_SamplerReflectionArray` of the character lit pass, the same resource the
    /// decor's `bg_composite` reads: `bg::LevelLighting::env`); `None` = no reflection (a viewer without a level, a level without
    /// the file).
    pub env: Option<Handle<Image>>,
    /// The same level handle may receive a different cube at a phase boundary.
    pub env_revision: u64,
    /// `reflectionScale`, `reflectionOffset`, `bakeLightRate` of `g_AmbientParam`: the decor's choice (1, 0, 1), NOT PROVEN for the
    /// characters either (docs/tech/npc-re/chara-8.0-shaders.md section 9).
    pub env_params: [f32; 3],
    /// The reflection follows the graphics quality (off at the lowest preset).
    pub env_on: bool,
    /// The detail tiles of the colour tables follow the graphics quality too (off at the lowest preset).
    pub tiles_on: bool,
    /// `m_Misc.x` (`EM+0x840`): the gain of the glare alpha, from the ENVB kind 8 of the active entry (`sync_glare_gain`); default
    /// = entry 2 (0.05), the one the sim uses outside a fight.
    pub glare_gain: f32,
    /// `cb4[1].w` (R32 14043dac0 / 14043e0b0). Default is weather 2 of TEA.
    pub glare_emissive: f32,
    /// `XIVSIM_PS137_ENV=game` enables the extra `(mean F)^2` reflection weight (PS 137).
    /// Both paths use the dry material exponent P. The weight remains opt-in while the
    /// reflection gain is unresolved (docs/tech/render-models.md).
    pub ps137_game_env: bool,
    /// Point, spot, plane and line lights in world coordinates, shared by every model.
    pub local_lighting: LocalLighting,
    /// Position of the spot that receives the fallback directional shadow.
    pub shadow_proxy: Option<Vec3>,
    pub use_shadow_proxy: bool,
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
            env: None,
            env_revision: 0,
            env_params: [1.0, 0.0, 1.0],
            env_on: true,
            tiles_on: true,
            glare_gain: 0.05,
            glare_emissive: 0.17,
            ps137_game_env: std::env::var("XIVSIM_PS137_ENV").is_ok_and(|v| v == "game"),
            local_lighting: LocalLighting::default(),
            shadow_proxy: None,
            use_shadow_proxy: false,
        }
    }
}

impl ModelLighting {
    /// Pack the world-space records once when a room changes. Positions, plane equations
    /// and the grid all use the same game-to-world offset as the background geometry.
    pub fn set_level_lights(&mut self, tree: &crate::bg::CpuArena, offset: [f32; 3]) {
        use crate::bg::lights::{LightGrid, LIGHT_STRIDE};

        let mask = tree.light_mask.as_ref().filter(|m| m.width > 0 && m.height > 0);
        let lights: Vec<_> = tree.lights.iter().map(|l| l.gpu_with_mask(offset, mask.map(|m| m.path.as_str()))).collect();
        if lights.is_empty() {
            self.local_lighting = LocalLighting::default();
            self.shadow_proxy = None;
            return;
        }

        // Use the range to construct the same conservative per-cell lists as the level,
        // before reusing pos_range.w for model-only flags (att.z already holds 1/r²).
        let grid = LightGrid::build(&lights);
        let mut reduced = vec![false; lights.len()];
        for i in crate::bg::gfx::reduced_indices(&lights) {
            reduced[i] = true;
        }
        let proxy = crate::bg::lights::shadow_light(&lights).checked_sub(1);
        self.shadow_proxy = proxy.map(|i| Vec3::from_array(tree.lights[i].position) + Vec3::from_array(offset));
        let mut use_mask = false;
        // Count/lookup sizes, grid origin, dimensions and the list outside the grid.
        let mut words = vec![[0u32; 4]; 4];
        for (i, mut gpu) in lights.into_iter().enumerate() {
            let flags = u32::from(tree.lights[i].specular_enabled) | (u32::from(reduced[i]) << 1) | (u32::from(Some(i) == proxy) << 2);
            gpu.pos_range[3] = flags as f32;
            use_mask |= gpu.plane[4][3] > 0.5;
            words.extend([gpu.pos_range, gpu.color, gpu.axis, gpu.att].into_iter().chain(gpu.plane).map(|w| w.map(f32::to_bits)));
        }
        let count = (words.len() - 4) / LIGHT_STRIDE;
        let lut = tree.lut.as_deref().unwrap_or_default();
        words[0] = [count as u32, lut.len() as u32, 0, 0];
        for samples in lut.chunks(4) {
            let mut word = [0.0; 4];
            word[..samples.len()].copy_from_slice(samples);
            words.push(word.map(f32::to_bits));
        }
        if let Some(mask) = mask.filter(|_| use_mask) {
            words[0][2] = mask.width;
            words[0][3] = mask.height;
            for pixels in mask.rgba.chunks(16) {
                let mut word = [0; 4];
                for (lane, rgba) in word.iter_mut().zip(pixels.chunks_exact(4)) {
                    *lane = u32::from_le_bytes(rgba.try_into().expect("one RGBA8 texel"));
                }
                words.push(word);
            }
        }
        if let Some(grid) = grid {
            words[1] = [grid.origin[0], grid.origin[1], grid.origin[2], grid.cell.recip()].map(f32::to_bits);
            words[2] = [grid.dims[0], grid.dims[1], grid.dims[2], (words.len() - 4) as u32];
            words[3] = [grid.outside.0, grid.outside.1, 0, 0];
            for group in grid.words.chunks(4) {
                let mut word = [0; 4];
                word[..group.len()].copy_from_slice(group);
                words.push(word);
            }
        }
        self.local_lighting = LocalLighting(words.into());
    }

    /// The directional cascade serves either the time-of-day light or the same
    /// ceiling spot as the background. Never add a second copy of the spot.
    pub fn set_directional(&mut self, sun: Option<crate::bg::sun::Sun>, arena_centre: Option<Vec3>) {
        let direct = sun.filter(|s| s.colour.iter().any(|&v| v > 0.0));
        let proxy = self.shadow_proxy.zip(arena_centre).map(|(p, c)| p - c);
        self.use_shadow_proxy = direct.is_none() && proxy.is_some();
        self.sun_dir = direct.map(|s| Vec3::from_array(s.dir)).or(proxy).unwrap_or(Vec3::Y).normalize_or(Vec3::Y);
        self.sun_color = direct.map(|s| Vec3::from_array(s.colour)).unwrap_or(Vec3::ZERO);
        self.sun_specular = self.sun_color;
    }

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
            misc: Vec4::new(s, self.exposure, 0.6, self.tiles_on as u32 as f32),
            env: Vec4::new(self.env_params[0], self.env_params[1], self.env_params[2], if self.env.is_some() && self.env_on { 1.0 } else { 0.0 }),
            glare: Vec4::new(self.glare_gain, self.ps137_game_env as u32 as f32, self.glare_emissive, 0.0),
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
    #[storage(1, read_only)]
    pub lights: Handle<ShaderBuffer>,
    #[storage(25, read_only, visibility(fragment))]
    pub level_lights: Handle<ShaderBuffer>,
    /// Specialize the fragment shader when a room supplies local lights.
    pub(super) local_lights: bool,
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
    /// 8.0 face paint layers 2 and 3 (`g_SamplerDecal1`, `g_SamplerDecal2`)
    #[texture(12)]
    #[sampler(13)]
    pub decal2: Option<Handle<Image>>,
    #[texture(14)]
    #[sampler(15)]
    pub decal3: Option<Handle<Image>>,
    /// the level's environment cube map ([`ModelLighting::env`]); unbound = the shader's `lights.env.w` is 0 and never reads it
    #[texture(16, dimension = "cube")]
    #[sampler(17)]
    pub env: Option<Handle<Image>>,
    /// `chara/common/texture/tile_orb_array.tex` and `tile_norm_array.tex` (64 layers of 64 x 64): the detail tiles of the colour
    /// table rows; unbound = `params.tile.x` is 0 and the shader never reads them
    #[texture(18, dimension = "2d_array")]
    #[sampler(19)]
    pub tile_orb: Option<Handle<Image>>,
    #[texture(20, dimension = "2d_array")]
    #[sampler(21)]
    pub tile_norm: Option<Handle<Image>>,
    /// `chara/common/texture/sphere_d_array.tex` (32 layers, `g_SamplerSphereMap`); unbound = `params.tile.y` is 0 and the shader never
    /// reads it
    #[texture(22, dimension = "2d_array")]
    #[sampler(23)]
    pub sphere: Option<Handle<Image>>,
    /// Dynamic cb5[0] colour. A fixed-size storage update keeps the immutable
    /// textures and colour table bound while material.pap changes every frame.
    #[storage(24, read_only, visibility(fragment))]
    pub emission_tint: Handle<ShaderBuffer>,
    /// Back faces culled (mtrl shader flag 0x1 HideBackfaces; Meddle `RenderBackfaces = false`).
    pub cull_back: bool,
    pub alpha: AlphaKind,
}

/// Pipeline key: cull mode and whether local lights are active.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct XivMaterialKey {
    cull_back: bool,
    local_lights: bool,
}

impl From<&XivMaterial> for XivMaterialKey {
    fn from(m: &XivMaterial) -> Self {
        XivMaterialKey { cull_back: m.cull_back, local_lights: m.local_lights }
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
            AlphaKind::Premultiplied => AlphaMode::Premultiplied,
            AlphaKind::Multiply => AlphaMode::Multiply,
        }
    }

    // No prepass: the fight camera has none. The models cast into the shadow map of the directional light (docs/tech/render-models.md
    // "Ombres portees"); the shadow pass runs `xiv_prepass.wesl` for the cut-out and blended materials (the default prepass
    // shader would ignore the alpha test and cast the whole card).
    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        true
    }

    fn prepass_fragment_shader() -> ShaderRef {
        super::XIV_PREPASS_SHADER.into()
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = if key.bind_group_data.cull_back { Some(Face::Back) } else { None };
        // The blended passes write a coverage in the alpha of the shader, not a glare ratio (glare-exe.md section 9): the target's
        // alpha, the glare source, stays what the opaque lit passes wrote (`dst`, source factor 0).
        if let Some(frag) = descriptor.fragment.as_mut() {
            if key.bind_group_data.local_lights && frag.shader == super::XIV_MODEL_SHADER {
                frag.shader_defs.push("MODEL_LOCAL_LIGHTS".into());
            }
            for t in frag.targets.iter_mut().flatten() {
                if let Some(b) = t.blend.as_mut() {
                    b.alpha = BlendComponent { src_factor: BlendFactor::Zero, dst_factor: BlendFactor::One, operation: BlendOperation::Add };
                }
            }
        }
        Ok(())
    }
}

/// Read the same interpolated ambient track as the level. Standalone previews keep their own lighting.
pub fn sync_weather(
    scene: Option<Res<crate::VfxScene>>,
    level: Option<Res<crate::bg::LevelLighting>>,
    cameras: Query<(&Projection, &Transform), With<Camera3d>>,
    mut lighting: ResMut<ModelLighting>,
) {
    let Some(scene) = scene else { return };
    let back = cameras.iter().find(|(p, _)| matches!(p, Projection::Perspective(_))).map(|(_, t)| t.back().to_array()).unwrap_or_default();
    if let Some(sh) = level.as_ref().and_then(|l| l.weather.sample(&scene.env, back)) {
        let sh = sh.map(|c| [c[0], c[1], c[2], c[3]]);
        if lighting.sh != sh {
            lighting.sh = sh;
        }
    }
    let g = scene.env.glare;
    if lighting.glare_gain != g.gain_x || lighting.glare_emissive != g.model_emissive {
        lighting.glare_gain = g.gain_x;
        lighting.glare_emissive = g.model_emissive;
    }
}

/// Publish the frame lighting and the spatial lookup independently.
pub fn push_lighting(
    lighting: Res<ModelLighting>,
    character_light: Res<CharacterLight>,
    gfx: Option<Res<crate::bg::gfx::DecorGfx>>,
    mut last_level: Local<Option<(u8, bool)>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut mats: ResMut<Assets<XivMaterial>>,
    mut last: Local<Option<ModelLighting>>,
    mut forced_gain: Local<Option<Option<f32>>>,
) {
    let reduced = gfx.is_some_and(|g| g.lights == crate::bg::gfx::LightDetail::Reduced);
    let setting = (character_light.0, reduced);
    if *last_level == Some(setting) && (!lighting.is_changed() || last.as_ref() == Some(&*lighting)) {
        return;
    }
    *last_level = Some(setting);
    let mut uniform = lighting.uniform();
    character_light.apply(&mut uniform);
    uniform.sun_dir.w = u8::from(lighting.use_shadow_proxy) as f32;
    uniform.sun_color.w = u8::from(reduced) as f32;
    // Keep the diagnostic override used by older lighting captures.
    if let Some(g) = *forced_gain.get_or_insert_with(|| std::env::var("XIVSIM_GLARE_TAG_GAIN").ok().and_then(|v| v.parse().ok())) {
        uniform.glare.x = g;
    }
    // The camera and weather vary every frame. Keep the much larger level-light
    // table, shadow flags, mask, grid and LUT in their own persistent binding.
    let words = uniform.words().map(|word| word.map(f32::to_bits)).to_vec();
    let buffer = ShaderBuffer::new(words, RenderAssetUsages::default());
    buffers.insert(MODEL_LIGHTS.id(), buffer).expect("fixed model lighting buffer id");
    if last.as_ref().is_none_or(|p| p.local_lighting != lighting.local_lighting) {
        let local = if lighting.local_lighting.is_active() {
            lighting.local_lighting.0.to_vec()
        } else {
            vec![[0u32; 4]; 5]
        };
        let buffer = ShaderBuffer::new(local, RenderAssetUsages::default());
        buffers.insert(LEVEL_LIGHTS.id(), buffer).expect("fixed local lighting buffer id");
    }
    let new_cube = last.as_ref().is_some_and(|p| p.env_revision != lighting.env_revision);
    let local_lights = lighting.local_lighting.is_active();
    if new_cube || last.as_ref().is_none_or(|p| p.env != lighting.env || p.local_lighting.is_active() != local_lights) {
        let changed: Vec<_> = mats.iter()
            .filter(|(_, mat)| new_cube || mat.env != lighting.env || mat.local_lights != local_lights)
            .map(|(id, _)| id)
            .collect();
        for id in changed {
            if let Some(mut mat) = mats.get_mut(id) {
                mat.env = lighting.env.clone();
                mat.local_lights = local_lights;
            }
        }
    }
    *last = Some(lighting.clone());
}

#[cfg(test)]
mod glare_tests {
    use super::*;

    #[test]
    fn level_lights_share_the_arena_frame_and_the_background_grid() {
        use crate::bg::lights::{EngineLight, LightGrid, LIGHT_STRIDE};
        let mut tree = crate::bg::CpuArena::default();
        for i in 0..32 {
            tree.lights.push(EngineLight {
                instance_id: i,
                specular_enabled: i % 2 == 0,
                light_type: if i == 0 { 3 } else { 2 },
                position: [100.0 + i as f32, 8.0, 96.0],
                axis: [0., -1., 0.],
                color: [3., 1., 2.],
                mode: 1,
                range: 35. - i as f32,
                inv_range_rate: 1.,
                cos_inner: 0.7,
                cos_outer: 0.5,
                plane: None,
                shadow_slot: false,
                rank_weight: 1.,
            });
        }
        let offset = [-100., 0., -100.];
        let mut model = ModelLighting::default();
        model.set_level_lights(&tree, offset);
        model.set_directional(None, Some(Vec3::Y));
        assert_eq!(model.shadow_proxy, Some(Vec3::new(0., 8., -4.)));
        assert!(model.use_shadow_proxy && model.sun_color == Vec3::ZERO);
        let words = &model.local_lighting.0;
        assert_eq!(words[0][0], 32);
        assert_eq!(words[4].map(f32::from_bits), [0., 8., -4., 7.]);
        assert_eq!(words[4 + LIGHT_STRIDE].map(f32::from_bits), [1., 8., -4., 2.]);
        assert_eq!(words[4 + 30 * LIGHT_STRIDE].map(f32::from_bits), [30., 8., -4., 1.]);
        let gpu: Vec<_> = tree.lights.iter().map(|l| l.gpu_with_mask(offset, None)).collect();
        let grid = LightGrid::build(&gpu).unwrap();
        let base = 4 + words[2][3] as usize;
        assert_eq!(&words[2][..3], grid.dims.as_slice());
        for (k, word) in grid.words.iter().enumerate() {
            assert_eq!(words[base + k / 4][k % 4], *word);
        }
        // Direct daylight replaces the stand-in spot on the shadow map.
        model.set_directional(Some(crate::bg::sun::Sun { dir: [0., 1., 0.], colour: [1., 0., 0.] }), Some(Vec3::Y));
        assert!(!model.use_shadow_proxy && model.sun_color == Vec3::X);
        assert_eq!(model.sun_dir, Vec3::Y);
        model.set_level_lights(&crate::bg::CpuArena::default(), [0.; 3]);
        model.set_directional(None, None);
        assert!(!model.local_lighting.is_active());
        assert_eq!(model.shadow_proxy, None);
        assert_eq!(model.sun_color, Vec3::ZERO);
    }

    #[test]
    fn camera_light_changes_the_model_fill_only() {
        let start = ModelLighting::default().uniform();
        for (setting, expected) in [(0, 0.15), (40, 0.27), (100, 0.45), (255, 0.45)] {
            let mut u = ModelLighting::default().uniform();
            CharacterLight(setting).apply(&mut u);
            assert!((u.camera.x - expected).abs() < 1e-6);
            assert_eq!(u.camera.x, u.camera.y);
            u.camera = start.camera;
            assert_eq!(u.words(), start.words());
        }
    }

    /// Sampling is conditional on the material family. A divergent tag or offset
    /// would make the shadow pass read the wrong texture or use a different mip.
    #[test]
    fn shadow_and_colour_passes_agree_on_material_selection() {
        let main = include_str!("xiv_model.wesl");
        let shadow = include_str!("xiv_prepass.wesl");
        fn fields(src: &str) -> Vec<&str> {
            src.split_once("struct XivMaterialUniform {").unwrap().1.split_once('}').unwrap().0
                .lines().map(str::trim).filter(|s| !s.is_empty()).collect()
        }
        assert!(fields(main).starts_with(&fields(shadow)));
        for (tag, kind) in [
            ("LEGACY_B", ShaderKind::LegacyB), ("LEGACY_A", ShaderKind::LegacyA), ("LEGACY_C", ShaderKind::LegacyC),
            ("SKIN_FACE", ShaderKind::SkinFace),
            ("HAIR", ShaderKind::Hair), ("HAIR_FACE", ShaderKind::HairFace), ("HAIR_LASH", ShaderKind::HairLash),
            ("GENERIC", ShaderKind::Generic), ("TATTOO", ShaderKind::Tattoo), ("OCCLUSION", ShaderKind::Occlusion),
            ("TRANSPARENCY", ShaderKind::Transparency),
        ] {
            let declaration = format!("const K_{tag}: u32 = {}u;", kind as u32);
            assert!(main.contains(&declaration) && shadow.contains(&declaration), "{tag}");
        }
    }

    #[test]
    fn the_glare_gains_remain_independent_at_full_precision() {
        let mut scene = ModelLighting::default();
        for (x, e) in [(0.0, 0.0), (0.05, 0.17), (0.25, 0.15), (0.99, 0.01)] {
            scene.glare_gain = x;
            scene.glare_emissive = e;
            let block = scene.uniform().words();
            assert_eq!(std::mem::size_of_val(&block), 160);
            assert_eq!((block[9][0], block[9][2]), (x, e));
        }
    }

    #[test]
    fn the_same_two_buffers_follow_the_global_scene_across_weather_changes() {
        let mut world = World::new();
        world.insert_resource(ModelLighting::default());
        world.init_resource::<CharacterLight>();
        world.insert_resource(Assets::<XivMaterial>::default());
        world.insert_resource(Assets::<ShaderBuffer>::default());
        let mut schedule = Schedule::default();
        schedule.add_systems(push_lighting);
        for gain in [0.05, 0.3, 0.3, 0.0] {
            world.resource_mut::<ModelLighting>().glare_gain = gain;
            schedule.run(&mut world);
            let buffers = world.resource::<Assets<ShaderBuffer>>();
            assert_eq!(buffers.len(), 2);
            assert!(buffers.contains(&LEVEL_LIGHTS));
            assert!(buffers.contains(&MODEL_LIGHTS));
        }
    }
}
