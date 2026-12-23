//! [`WaterMaterial`]: the water surface of the level (`water.shpk`, material `d2a0_w1_watr1a.mtrl`, the `.mdl` water mesh
//! range, TEA P1 `d2a0_a3_wat02`). Pixel formula term by term from the disassembly (VS 1 + PS 8 of the shpk): `water.wesl`.
//! Reverse, what is proven and what is open: docs/tech/decor-re/water.md (French).
//!
//! The pass reads two screen inputs the game's renderer keeps as textures: the opaque scene colour (`g_SamplerRefractionMap`,
//! [`SceneColor`], a copy taken after the opaque pass) and the view-space position of the scene (`g_SamplerVPosition`,
//! rebuilt from the copy of the opaque depth, [`super::depth::SceneDepth`]). Both copies exist only while a visible water
//! mesh asks for them ([`WaterActive`]); the water is the only reader of the colour copy.
//!
//! # Host constants the shader reads and the game fills (NOT read from any file): ALL in [`WaterHost`]
//!
//! Every value the engine cannot know is a field of [`WaterHost::ASSUMED`], labelled `[ASSUMPTION]` or `[NEUTRAL]` with the
//! reason, and nothing else in the code holds such a number. A value is never tuned to make the picture look right.

use bevy::asset::{Asset, RenderAssetUsages};
use bevy::core_pipeline::core_3d::{main_opaque_pass_3d, main_transparent_pass_3d};
use bevy::core_pipeline::schedule::Core3d;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{Material, MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::reflect::TypePath;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{AsBindGroup, Extent3d, Face, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError, TextureDimension, TextureFormat, TextureUsages};
use bevy::render::renderer::{RenderContext, ViewQuery};
use bevy::render::storage::ShaderBuffer;
use bevy::render::texture::GpuImage;
use bevy::render::view::ViewTarget;
use bevy::render::RenderApp;
use bevy::shader::ShaderRef;

use super::gfx::DecorGfx;
use crate::GamePostCamera;

pub mod ids {
    pub const PACKAGE: &str = "water.shpk";
    /// `g_SamplerWaveMap` / `g_SamplerWaveMap1` (CRC32 of the names, docs/tech/decor-re/water-shaft.md S4)
    pub const SAMPLER_WAVE0: u32 = 0xE632_1AFC;
    pub const SAMPLER_WAVE1: u32 = 0xE533_8C17;
    /// `.mtrl` constant CRC -> `g_MaterialParameter` (cb0) slot, re-read from the material-parameter table of `water.shpk`
    /// (`id, offset, size`; checked 09/12): D315E728 @112 = cb0[7].xyz, BA163700 @128 = cb0[8].xyz, 1624F841 @156 = cb0[9].w,
    /// A5FF109A @232 = cb0[14].z, 8EB9D2A6 @236 = cb0[14].w, 6EE5BF35 @240 = cb0[15].x, 2A57C3CC @244 = cb0[15].y,
    /// 223A3329 @248 = cb0[15].z, B5545FBB @264 = cb0[16].z, 0DD83E61 @268 = cb0[16].w
    pub const CONST_ABSORB: u32 = 0xD315_E728;
    pub const CONST_TINT: u32 = 0xBA16_3700;
    pub const CONST_DEPTH_SCALE: u32 = 0x1624_F841;
    pub const CONST_UV_SCALE: u32 = 0xA5FF_109A;
    pub const CONST_SPEED_B: u32 = 0x8EB9_D2A6;
    pub const CONST_SPEED_A: u32 = 0x6EE5_BF35;
    pub const CONST_SHORE: u32 = 0x2A57_C3CC;
    pub const CONST_INTENSITY: u32 = 0x223A_3329;
    pub const CONST_WAVE_A: u32 = 0xB554_5FBB;
    pub const CONST_WAVE_B: u32 = 0x0DD8_3E61;
}

/// What the shader reads of `g_MaterialParameter` (cb0), from the `.mtrl`.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct WaterConsts {
    /// cb0[7].xyz
    pub absorb: [f32; 3],
    /// cb0[8].xyz
    pub tint: [f32; 3],
    /// cb0[9].w: thickness -> fade scale
    pub depth_scale: f32,
    /// cb0[14].z: planar UV scale (VS)
    pub uv_scale: f32,
    /// cb0[14].w: scroll speed of the WaveMap layers
    pub speed_b: f32,
    /// cb0[15].x: scroll speed of the WaveMap1 layers
    pub speed_a: f32,
    /// cb0[15].y: shore fade slope
    pub shore: f32,
    /// cb0[15].z: reflection intensity
    pub intensity: f32,
    /// cb0[16].z, cb0[16].w: normal strength of the two layers
    pub wave_a: f32,
    pub wave_b: f32,
}

impl WaterConsts {
    /// `get(crc)` = the values of the `.mtrl` constant. A constant the material lacks is read as 0 and reported (the
    /// water of TEA has all of them).
    pub fn from_mtrl(get: impl Fn(u32) -> Option<Vec<f32>>) -> (WaterConsts, Vec<u32>) {
        let mut missing = Vec::new();
        let mut v = |id: u32, n: usize| -> Vec<f32> {
            match get(id) {
                Some(x) if x.len() >= n => x,
                _ => {
                    missing.push(id);
                    vec![0.0; n]
                }
            }
        };
        let absorb = v(ids::CONST_ABSORB, 3);
        let tint = v(ids::CONST_TINT, 3);
        let c = WaterConsts {
            absorb: [absorb[0], absorb[1], absorb[2]],
            tint: [tint[0], tint[1], tint[2]],
            depth_scale: v(ids::CONST_DEPTH_SCALE, 1)[0],
            uv_scale: v(ids::CONST_UV_SCALE, 1)[0],
            speed_b: v(ids::CONST_SPEED_B, 1)[0],
            speed_a: v(ids::CONST_SPEED_A, 1)[0],
            shore: v(ids::CONST_SHORE, 1)[0],
            intensity: v(ids::CONST_INTENSITY, 1)[0],
            wave_a: v(ids::CONST_WAVE_A, 1)[0],
            wave_b: v(ids::CONST_WAVE_B, 1)[0],
        };
        (c, missing)
    }
}

/// The constants of the water shader that the game's renderer fills and no file holds, in ONE place. `ASSUMED` is what the
/// engine uses; each field says what the shader reads, why the value is unknown and why this one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterHost {
    /// `cb1[3].x` (`g_CommonParameter.m_Misc2.x`): HDR / exposure scale. [ASSUMPTION] 1.0, the value the level shader of
    /// the engine already uses (`bg::EXPOSURE`, 22_player_lighting_inputs.md S4: the ctor value, never written elsewhere).
    pub exposure: f32,
    /// `cb1[2].z`, `cb1[2].w` (`m_Misc`): reflection factor `sat(z * lum(light) + w)` (PS l.357). [ASSUMPTION] (0, 1): the
    /// factor does not depend on the light. Unknown (the writer of `m_Misc` was not read); the engine has no `Ld` to feed
    /// it (below), and a `z > 0` would turn the reflection off for that reason alone. The reflection strength is the
    /// least certain number of the picture: OPEN.
    pub misc_zw: [f32; 2],
    /// `cb2[3].w` (instance parameter, row 3 `.w`): `a = sat(.)` weights the volume colour and the reflection (PS l.350).
    /// [ASSUMPTION] 1.0: the neutral value of an instance weight; the writer was not read.
    pub instance_a: f32,
    /// `cb3[3].xyz` (`g_AmbientParam`, colour of the ambient volume): [ASSUMPTION] 0. The engine's ambient fill carries no
    /// volume colour (`bg::lights::cb2_fill_from_amb`), so the term `a * c3` of the body colour is cut.
    pub volume_colour: [f32; 3],
    /// `t10` `g_SamplerLightDiffuse` at the pixel (the diffuse light accumulated on the scene behind the water): the engine
    /// has no light accumulation buffer (its lights are summed in the level shader). [NEUTRAL] 0: the body-colour term
    /// `c7 * (a c3 + Ld)` and the caustics `* lum(Ld)` then vanish. The deep water is black, the shore tint and the
    /// reflection remain.
    pub light_diffuse: [f32; 3],
    /// `cb5[18].xy` (`m_DynamicViewportResolution`): the valid part of the screen textures when the game renders at a
    /// dynamic resolution (PS l.298-304 mirror a refracted coordinate past it). [ASSUMPTION] (1, 1): full resolution.
    pub dynamic_viewport: [f32; 2],
    /// `cb5[0].x` (`m_WavingParam.x`, the time of the PS l.227, 231): unit and origin unknown. [ASSUMPTION] seconds since
    /// the start of the program (`globals.time` of the engine), no origin.
    pub time_is_seconds: f32,
}

impl WaterHost {
    pub const ASSUMED: WaterHost = WaterHost {
        exposure: 1.0,
        misc_zw: [0.0, 1.0],
        instance_a: 1.0,
        volume_colour: [0.0; 3],
        light_diffuse: [0.0; 3],
        dynamic_viewport: [1.0, 1.0],
        time_is_seconds: 1.0,
    };
}

/// Terms of the PS that the engine does NOT draw, and why (docs/tech/decor-re/water.md S9), for the log and the tests.
pub const CUT_TERMS: [&str; 4] = [
    "caustics (PS l.308-326, 332-348): needs LightDiffuse at the pixel and cb5[16].zw, neither known",
    "sun glint lobe (PS l.389, 422-434): cb4 (g_AmbientExtra) not known",
    "specular light on the water (PS l.361-362, 439-446): no LightSpecular buffer (the level shader draws no specular lights either)",
    "alpha output (PS l.453-459): role not read, the pass writes the colour without blending",
];

/// Uniform block of a water material (every field a vec4, std140).
#[derive(Clone, Debug, ShaderType)]
pub struct WaterParams {
    /// xyz cb0[7] (absorption colour), w cb0[9].w
    pub absorb: Vec4,
    /// xyz cb0[8] (transmission tint), w cb0[14].w
    pub tint: Vec4,
    /// x cb0[15].x, y cb0[15].y, z cb0[15].z, w cb0[14].z
    pub wave: Vec4,
    /// x cb0[16].z, y cb0[16].w, z cb1[3].x, w cb2[3].w
    pub misc: Vec4,
    /// xy cb1[2].zw, zw cb5[18].xy
    pub host: Vec4,
    /// xyz cb3[3].xyz, w 1.0 when the cube map is the level's
    pub volume: Vec4,
    /// xyz Ld (LightDiffuse, neutral), w unused
    pub light: Vec4,
    /// xyz game -> Bevy offset of the level root
    pub offset: Vec4,
}

impl WaterParams {
    pub fn new(c: &WaterConsts, host: &WaterHost, offset: [f32; 3]) -> WaterParams {
        WaterParams {
            absorb: Vec3::from(c.absorb).extend(c.depth_scale),
            tint: Vec3::from(c.tint).extend(c.speed_b),
            wave: Vec4::new(c.speed_a, c.shore, c.intensity, c.uv_scale),
            misc: Vec4::new(c.wave_a, c.wave_b, host.exposure, host.instance_a),
            host: Vec4::new(host.misc_zw[0], host.misc_zw[1], host.dynamic_viewport[0], host.dynamic_viewport[1]),
            volume: Vec3::from(host.volume_colour).extend(host.time_is_seconds),
            light: Vec3::from(host.light_diffuse).extend(0.0),
            offset: Vec3::from(offset).extend(0.0),
        }
    }
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
#[bind_group_data(WaterKey)]
pub struct WaterMaterial {
    #[uniform(0)]
    pub params: WaterParams,
    /// `g_SamplerWaveMap` (`_n_wave_000`), BC3
    #[texture(1)]
    #[sampler(2)]
    pub wave0: Option<Handle<Image>>,
    /// `g_SamplerWaveMap1` (`_n_wave_200`), BC3
    #[texture(3)]
    #[sampler(4)]
    pub wave1: Option<Handle<Image>>,
    /// `g_SamplerFresnel`: `common/graphics/texture/-fresnel.tex` (A8, 64 x 64), the PS reads its alpha
    #[texture(5)]
    #[sampler(6)]
    pub fresnel: Option<Handle<Image>>,
    /// environment cube (`g_SamplerReflection`), the same one the level shader reads
    #[texture(7, dimension = "cube")]
    #[sampler(8)]
    pub env: Option<Handle<Image>>,
    /// the level light buffer: the SH ambient of the sky reflection (`cb3` of the PS, the same fill as `bg_composite`)
    #[storage(9, read_only)]
    pub lights: Handle<ShaderBuffer>,
    /// copy of the opaque depth (reverse-Z): `g_SamplerVPosition`
    #[texture(10, sample_type = "depth")]
    pub depth: Handle<Image>,
    /// copy of the opaque colour: `g_SamplerRefractionMap`
    #[texture(11, sample_type = "float", filterable = false)]
    pub colour: Handle<Image>,
    pub cull_back: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WaterKey {
    cull_back: bool,
}

impl From<&WaterMaterial> for WaterKey {
    fn from(m: &WaterMaterial) -> Self {
        WaterKey { cull_back: m.cull_back }
    }
}

impl Material for WaterMaterial {
    fn fragment_shader() -> ShaderRef {
        super::WATER_SHADER.into()
    }

    /// Transparent phase: after the copies of the opaque scene. The blend is switched off in `specialize`
    /// (the shader composes with the scene itself, PS l.447-448).
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }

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
        // The shader replaces the whole pixel. Preserve its surface depth so
        // projected decals can identify water against the opaque depth copy.
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_write_enabled = Some(true);
        }
        if let Some(f) = descriptor.fragment.as_mut() {
            for t in f.targets.iter_mut().flatten() {
                t.blend = None;
            }
        }
        Ok(())
    }
}

/// A water mesh is visible this frame: the copies of the scene are made. Written by [`update_active`].
#[derive(Resource, Clone, Copy, Default, PartialEq, Eq, Debug, ExtractResource)]
#[extract_app(RenderApp)]
pub struct WaterActive(pub bool);

/// The copy of the opaque colour (HDR target format), bound by the water as `g_SamplerRefractionMap`.
#[derive(Resource, Clone, ExtractResource)]
#[extract_app(RenderApp)]
pub struct SceneColor {
    pub image: Handle<Image>,
}

/// `Rgba16Float` is the format of an HDR camera (`ViewTarget::TEXTURE_FORMAT_HDR`).
pub(super) fn colour_image(w: u32, h: u32) -> Image {
    let mut img = Image::new_uninit(
        Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
        TextureDimension::D2,
        TextureFormat::Rgba16Float,
        RenderAssetUsages::RENDER_WORLD,
    );
    img.texture_descriptor.usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
    img
}

pub(super) fn build(app: &mut App) {
    app.init_resource::<WaterActive>()
        .add_plugins(ExtractResourcePlugin::<WaterActive>::default())
        .add_plugins(ExtractResourcePlugin::<SceneColor>::default())
        .add_systems(Update, sync_offset)
        .add_systems(PostUpdate, (update_active, size_colour).chain().after(bevy::camera::visibility::VisibilitySystems::CheckVisibility).before(super::depth::size_image));
    if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
        render_app.add_systems(Core3d, copy_scene_colour.after(main_opaque_pass_3d).after(super::cloud::cloud_pass).before(main_transparent_pass_3d));
    }
}

/// The game -> Bevy offset of the level root is known when the level is shown (`LevelLighting::set`), after the materials
/// were made: the water materials follow it (the planar wave UV is in game coordinates).
fn sync_offset(lighting: Res<super::LevelLighting>, mut waters: ResMut<Assets<WaterMaterial>>) {
    if !lighting.is_changed() {
        return;
    }
    let want = Vec3::from(lighting.offset).extend(0.0);
    let stale: Vec<_> = waters.iter().filter(|(_, m)| m.params.offset != want).map(|(id, _)| id).collect();
    for id in stale {
        if let Some(mut m) = waters.get_mut(id) {
            m.params.offset = want;
        }
    }
}

/// `WaterActive` = the video setting allows the water and some water mesh is in view.
fn update_active(gfx: Option<Res<DecorGfx>>, meshes: Query<&ViewVisibility, With<MeshMaterial3d<WaterMaterial>>>, mut active: ResMut<WaterActive>) {
    let want = gfx.is_none_or(|g| g.water) && meshes.iter().any(|v| v.get());
    if active.0 != want {
        active.0 = want;
    }
}

/// Keep the colour copy the size of the camera target while the water is active (1 x 1 otherwise).
fn size_colour(
    active: Res<WaterActive>,
    scene: Option<Res<SceneColor>>,
    cameras: Query<&Camera, With<GamePostCamera>>,
    mut images: ResMut<Assets<Image>>,
    mut waters: ResMut<Assets<WaterMaterial>>,
) {
    let Some(scene) = scene else { return };
    let want = if active.0 { cameras.iter().find_map(|c| c.physical_target_size()).map_or((1, 1), |s| (s.x.max(1), s.y.max(1))) } else { (1, 1) };
    let Some(img) = images.get(&scene.image) else { return };
    let have = (img.texture_descriptor.size.width, img.texture_descriptor.size.height);
    if have == want {
        return;
    }
    if let Some(mut img) = images.get_mut(&scene.image) {
        *img = colour_image(want.0, want.1);
    }
    // a bind group holds the old texture: touch the materials so that they are prepared again
    waters.iter_mut().for_each(drop);
}

/// Render graph: opaque level done -> copy its colour (the transparent pass cannot sample the target it draws into).
fn copy_scene_colour(view: ViewQuery<&ViewTarget, With<GamePostCamera>>, active: Option<Res<WaterActive>>, scene: Option<Res<SceneColor>>, images: Res<RenderAssets<GpuImage>>, mut ctx: RenderContext) {
    let (Some(active), Some(scene)) = (active, scene) else { return };
    if !active.0 {
        return;
    }
    let target = view.into_inner();
    let Some(dst) = images.get(&scene.image) else { return };
    let src = target.main_texture();
    let (s, d) = (src.size(), dst.texture.size());
    if (s.width, s.height) != (d.width, d.height) || src.format() != dst.texture.format() {
        return;
    }
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let span = diagnostics.time_span(ctx.command_encoder(), "xivsim_colour_copy");
    ctx.command_encoder().copy_texture_to_texture(src.as_image_copy(), dst.texture.as_image_copy(), s);
    span.end(ctx.command_encoder());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The TEA material `d2a0_w1_watr1a.mtrl` (values read 09/12): the constants land in the fields of the PS.
    #[test]
    fn consts_of_the_tea_material() {
        let get = |id: u32| -> Option<Vec<f32>> {
            Some(match id {
                ids::CONST_ABSORB => vec![0.011579, 0.038416, 0.032858],
                ids::CONST_TINT => vec![0.148225, 0.3025, 0.273006],
                ids::CONST_DEPTH_SCALE => vec![0.076923],
                ids::CONST_UV_SCALE => vec![0.02],
                ids::CONST_SPEED_B => vec![0.01],
                ids::CONST_SPEED_A => vec![0.01],
                ids::CONST_SHORE => vec![4.0],
                ids::CONST_INTENSITY => vec![0.125],
                ids::CONST_WAVE_A => vec![1.0],
                ids::CONST_WAVE_B => vec![1.0],
                _ => return None,
            })
        };
        let (c, missing) = WaterConsts::from_mtrl(get);
        assert!(missing.is_empty());
        let p = WaterParams::new(&c, &WaterHost::ASSUMED, [1.0, 2.0, 3.0]);
        assert_eq!(p.absorb, Vec4::new(0.011579, 0.038416, 0.032858, 0.076923));
        assert_eq!(p.wave, Vec4::new(0.01, 4.0, 0.125, 0.02));
        assert_eq!(p.misc.z, 1.0);
        assert_eq!(p.offset, Vec4::new(1.0, 2.0, 3.0, 0.0));
    }

    #[test]
    fn a_missing_constant_is_reported_and_read_as_zero() {
        let (c, missing) = WaterConsts::from_mtrl(|_| None);
        assert_eq!(missing.len(), 10);
        assert_eq!(c.shore, 0.0);
    }
}
