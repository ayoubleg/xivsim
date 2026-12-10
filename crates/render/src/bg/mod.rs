//! Level geometry ("bg"): the models, materials and lights of the layout layers of a territory, read raw from the
//! pack and drawn with the game's bg formulas (docs/tech/arena.md, French).
//!
//! - [`cpu`]: layers -> instance tree (LGB / SGB), `.mdl` LOD 0, `.mtrl` parameters, `.tex` mip chains, lights, SH
//!   ambient, attenuation LUT, inside one task through a [`cpu::GameFiles`] reader.
//! - [`lights`]: LGB lights -> engine values (range, attenuation, cone) and the GPU light buffer.
//! - [`material`]: [`BgMaterial`] (fragment shader `bg.wesl`), a Bevy `Material`: Bevy keeps depth, batching
//!   (instances of one mesh + material draw together) and frustum culling (per-entity AABB), on native and WebGPU.
//! - this module: [`BgPlugin`], the CPU -> Bevy asset step ([`BgAssets::add`]) and the entity tree ([`spawn_tree`]).
//!
//! The light buffer and the LUT are one shared [`LevelLighting`] resource: every bg material points at the same
//! storage buffer, so a phase change rewrites one buffer, not every material.

pub mod cpu;
pub mod cloud;
pub mod depth;
pub mod fog;
pub mod gfx;
pub mod sun;
pub mod lights;
pub mod shadow_lights;
pub mod material;
pub mod screenfog;
pub mod shaft;
pub mod uvscroll;
pub mod vfog;
pub mod water;

use std::collections::{BTreeMap, BTreeSet};

use bevy::asset::{load_internal_asset, uuid_handle, RenderAssetUsages};
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::VisibilitySystems;
use bevy::transform::TransformSystems;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::pbr::MaterialPlugin;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::Shader;
use xivsim_xivformats::tex::GpuFormat;

pub use cpu::{ArenaPlan, CpuArena, GameFiles};
pub use lights::{GpuLevelHeader, GpuLight};
pub use material::{BgMaterial, BgParams};
pub use shaft::ShaftMaterial;
pub use vfog::VfogMaterial;
pub use water::WaterMaterial;

pub(crate) const VFOG_SHADER: Handle<Shader> = uuid_handle!("5d92a0e4-1b7c-4e38-8f6a-c3d04b7e1a95");
pub(crate) const SCREENFOG_SHADER: Handle<Shader> = uuid_handle!("e2a96b13-7d40-4c8e-9f15-0b6c3a8d5e71");
pub(crate) const BG_SHADER: Handle<Shader> = uuid_handle!("3b0e1f6c-2d8a-4c57-a9e4-7a1c5d0b9f28");
pub(crate) const CLOUD_SHADER: Handle<Shader> = uuid_handle!("a7c3e915-4b2d-4f68-8d0a-91e5f6b2c370");
pub(crate) const SHAFT_SHADER: Handle<Shader> = uuid_handle!("8c41d7a2-6e3b-4f09-b5d1-2a9e7f60c314");
pub(crate) const WATER_SHADER: Handle<Shader> = uuid_handle!("f1b7c3a9-0d54-4e82-9a6c-5e3d2b8a7014");

/// Registers [`BgMaterial`] and the shared [`LevelLighting`].
pub struct BgPlugin;

impl Plugin for BgPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, BG_SHADER, "bg.wesl", Shader::from_wesl);
        load_internal_asset!(app, SHAFT_SHADER, "shaft.wesl", Shader::from_wesl);
        load_internal_asset!(app, WATER_SHADER, "water.wesl", Shader::from_wesl);
        load_internal_asset!(app, VFOG_SHADER, "vfog.wesl", Shader::from_wesl);
        load_internal_asset!(app, SCREENFOG_SHADER, "screenfog.wgsl", Shader::from_wgsl);
        load_internal_asset!(app, CLOUD_SHADER, "cloud.wgsl", Shader::from_wgsl);
        depth::build(app);
        screenfog::build(app);
        cloud::build(app);
        water::build(app);
        app.add_plugins(MaterialPlugin::<BgMaterial>::default())
            .add_plugins(MaterialPlugin::<ShaftMaterial>::default())
            .add_plugins(MaterialPlugin::<WaterMaterial>::default())
            .add_plugins(MaterialPlugin::<VfogMaterial>::default())
            .init_resource::<gfx::DecorGfx>()
            .init_resource::<shadow_lights::LightShadowCap>()
            .add_systems(Startup, init_lighting)
            .add_systems(Update, (fog::update_fog, apply_light_detail, shadow_lights::tag_cameras,shadow_lights::update_shadow_spots.after(apply_light_detail), shadow_lights::switch_empty_maps.after(shadow_lights::update_shadow_spots)))
            .add_systems(PostUpdate, fit_far_plane.after(VisibilitySystems::CalculateBounds).after(TransformSystems::Propagate));
    }
}

/// Far plane of a perspective camera that shows the level: far enough for the farthest drawn level mesh. The `.mdl`
/// bounding box of `d2a0_ac_sky01.mdl` (P3) is 2000 y wide and the distant gears reach 1000 y, against Bevy's default
/// far plane of 1000: the dome was clipped away and the background stayed the clear colour (docs/tech/decor.md §4).
/// The needed distance is read from the bounds of the meshes themselves (`Aabb`, from the `.mdl` vertices), not set
/// by hand. Only a camera still on Bevy's default far plane (or on the value set here) is touched.
fn fit_far_plane(
    meshes: Query<(&Aabb, &GlobalTransform), With<MeshMaterial3d<BgMaterial>>>,
    mut cameras: Query<(&GlobalTransform, &mut Projection), With<Camera3d>>,
    mut last: Local<f32>,
) {
    if meshes.is_empty() {
        return;
    }
    let default_far = PerspectiveProjection::default().far;
    for (cam, mut proj) in &mut cameras {
        let Projection::Perspective(p) = &mut *proj else { continue };
        if p.far != default_far && p.far != *last {
            continue;
        }
        let eye = cam.translation();
        let mut need = 0.0f32;
        for (aabb, t) in &meshes {
            let m = t.affine().matrix3;
            let scale = m.x_axis.length().max(m.y_axis.length()).max(m.z_axis.length());
            let c = t.affine().transform_point3a(aabb.center);
            need = need.max((c - Vec3A::from(eye)).length() + aabb.half_extents.length() * scale);
        }
        let far = need.max(default_far).ceil();
        if (p.far - far).abs() > 0.5 {
            info!("XIVSIM_BG far plane {} -> {far} (farthest of {} level meshes from the camera: {need:.0} y)", p.far, meshes.iter().count());
            p.far = far;
            *last = far;
        }
    }
}

/// The level light buffer and attenuation LUT shared by every bg material, and what they hold (CPU copy).
#[derive(Resource, Clone, Debug)]
pub struct LevelLighting {
    pub buffer: Handle<ShaderBuffer>,
    pub lut: Handle<Image>,
    /// environment cube map (`bg_composite` `t0`); a 1 x 1 black cube while the level has none
    pub env: Handle<Image>,
    pub header: GpuLevelHeader,
    /// the lights the shader sums (the level's, or [`gfx::reduce`] of them)
    pub lights: Vec<GpuLight>,
    /// every light of the level, kept for [`gfx::DecorGfx`] to switch between the full and the reduced set
    pub all_lights: Vec<GpuLight>,
    /// the lights of the level that may take a shadow slot (byte `+0x5a`), points and spots, game rank order not applied yet
    pub shadow_cands: Vec<shadow_lights::Candidate>,
    /// the candidates (indices into `shadow_cands`) that hold a shadow map now, in slot order
    pub shadow_slots: Vec<usize>,
    /// the set `lights` and the buffer were built for
    pub detail: gfx::LightDetail,
    /// distance fog block (`g_FogParameter`, [`fog`]), one small buffer shared by every bg material and rewritten when the
    /// active ENVB entry changes
    pub fog: Handle<ShaderBuffer>,
    pub fog_block: fog::FogBlock,
    /// game -> Bevy height offset of the level root (the fog heights are game-frame heights)
    pub fog_y_offset: f32,
    /// game -> Bevy offset of the level root (the clouds' world matrices are in the game frame, [`cloud`])
    pub offset: [f32; 3],
    /// copy of the opaque level's depth ([`depth`]), bound by the vertical fog
    pub depth: Handle<Image>,
    /// copy of the opaque level's colour ([`water::SceneColor`]), bound by the water
    pub scene_colour: Handle<Image>,
    /// Fresnel LUT of the water shader (A8 64 x 64, [`cpu::fresnel_lut`]); a 1 x 1 placeholder until a level brings it
    pub fresnel: Handle<Image>,
    /// mask texture of the plane lights (`planelighting` PS 181 `g_SamplerLight`); a 1 x 1 white placeholder until a level
    /// brings one (no light then names it, so PS 130 applies)
    pub light_mask: Handle<Image>,
}

/// Exposure factor written in the header (`g_CommonParameter.m_Misc2.x`, 1.0: `22_player_lighting_inputs.md` §4).
pub const EXPOSURE: f32 = 1.0;
/// Ambient factor of the lit pass (`03_lighting.md` §1: `I_d = Ld + 0.6 amb^2 occ`; ASSUMED for bg_composite).
pub const AMBIENT_FACTOR: f32 = 0.6;

fn init_lighting(mut commands: Commands, mut buffers: ResMut<Assets<ShaderBuffer>>, mut images: ResMut<Assets<Image>>) {
    let header = GpuLevelHeader { misc: [0.0, 0.0, AMBIENT_FACTOR, EXPOSURE], ..Default::default() };
    let buffer = buffers.add(ShaderBuffer::new(lights::buffer_bytes(&header, &[], None, &[]), RenderAssetUsages::default()));
    let lut = images.add(lut_image(&[1.0]));
    let env = images.add(fallback_cube());
    let fog_block = fog::FogBlock::default();
    let fog = buffers.add(fog_block.buffer());
    let depth = images.add(depth::depth_image(1, 1));
    commands.insert_resource(depth::SceneDepth { image: depth.clone() });
    let scene_colour = images.add(water::colour_image(1, 1));
    commands.insert_resource(water::SceneColor { image: scene_colour.clone() });
    let fresnel = images.add(fresnel_image(&[0]));
    commands.insert_resource(screenfog::ScreenFog { enabled: false, fog: fog.clone(), depth_floor: 0.0 });
    let light_mask = images.add(mask_image(&cpu::CpuLightMask { path: String::new(), width: 1, height: 1, rgba: vec![255; 4] }));
    commands.insert_resource(LevelLighting { buffer, lut, env, header, lights: Vec::new(), all_lights: Vec::new(), shadow_cands: Vec::new(), shadow_slots: Vec::new(), detail: gfx::LightDetail::All, fog, fog_block, fog_y_offset: 0.0, offset: [0.0; 3], depth, scene_colour, fresnel, light_mask });
}

/// The plane lights' mask texture as an `Rgba8Unorm` image (level 0, read raw: the shader squares it), linear filter; the
/// address mode is [`lights::PlaneHost::mask_clamp`] (the sampler state of `g_SamplerLight` was not read).
fn mask_image(m: &cpu::CpuLightMask) -> Image {
    let mut img = Image::new(
        Extent3d { width: m.width, height: m.height, depth_or_array_layers: 1 },
        TextureDimension::D2,
        m.rgba.clone(),
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::default(),
    );
    let mode = if lights::PlaneHost::ASSUMED.mask_clamp { ImageAddressMode::ClampToEdge } else { ImageAddressMode::Repeat };
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor { address_mode_u: mode, address_mode_v: mode, ..ImageSamplerDescriptor::linear() });
    img
}

/// The Fresnel LUT of the water as an `R8Unorm` image (the A8 alpha in the red channel), `side` x `side` texels: linear
/// filter, clamp (the sampler state of `g_SamplerFresnel` was not read: [ASSUMPTION] as the other LUT of the engine).
fn fresnel_image(bytes: &[u8]) -> Image {
    let side = (bytes.len() as f32).sqrt().round().max(1.0) as u32;
    let mut img = Image::new(
        Extent3d { width: side, height: side, depth_or_array_layers: 1 },
        TextureDimension::D2,
        bytes.to_vec(),
        TextureFormat::R8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor::linear());
    img
}

/// [`gfx::DecorGfx::lights`] -> the light set of [`LevelLighting`] (rebuilt only when the choice differs from the built one).
fn apply_light_detail(gfx: Res<gfx::DecorGfx>, mut lighting: ResMut<LevelLighting>, mut buffers: ResMut<Assets<ShaderBuffer>>) {
    if lighting.detail != gfx.lights {
        lighting.refresh_lights(gfx.lights, &mut buffers);
    }
}

fn cube_view(img: &mut Image) {
    img.texture_view_descriptor = Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::Cube), ..default() });
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        address_mode_w: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..default()
    });
}

/// 1 x 1 black cube (6 layers), so the bind group is valid before a level brings its own.
fn fallback_cube() -> Image {
    let mut img = Image::new(
        Extent3d { width: 1, height: 1, depth_or_array_layers: 6 },
        TextureDimension::D2,
        vec![0u8; 24],
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    cube_view(&mut img);
    img
}

/// The environment cube as an image (what the decor binds): for the characters' own reflection where there is no level
/// (`xivsim_render::model::ModelLighting::env`, the model viewer).
pub fn env_cube_image(c: &cpu::CpuCube) -> Image {
    cube_image(c)
}

fn cube_image(c: &cpu::CpuCube) -> Image {
    let format = match c.format {
        GpuFormat::Bc7RgbaUnorm => TextureFormat::Bc7RgbaUnorm,
        GpuFormat::Bc3RgbaUnorm => TextureFormat::Bc3RgbaUnorm,
        GpuFormat::Bc1RgbaUnorm => TextureFormat::Bc1RgbaUnorm,
        _ => TextureFormat::Bc7RgbaUnorm,
    };
    let mut img = Image::new_uninit(Extent3d { width: c.size, height: c.size, depth_or_array_layers: 6 }, TextureDimension::D2, format, RenderAssetUsages::RENDER_WORLD);
    img.data = Some(c.data.clone());
    img.texture_descriptor.mip_level_count = c.mips;
    cube_view(&mut img);
    img
}

/// R8 LUT image, linear filter, clamp (the sampler of `g_SamplerAttenuation` was not read: linear clamp assumed).
pub fn lut_image(values: &[f32]) -> Image {
    let data: Vec<u8> = values.iter().map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8).collect();
    let mut img = Image::new(
        Extent3d { width: data.len().max(1) as u32, height: 1, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::R8Unorm,
        RenderAssetUsages::default(),
    );
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor::linear());
    img
}

impl LevelLighting {
    /// Replaces the lights, the SH ambient and the LUT (one phase), positions shifted by `offset` (game -> Bevy).
    pub fn set(&mut self, arena: &CpuArena, offset: [f32; 3], buffers: &mut Assets<ShaderBuffer>, images: &mut Assets<Image>) {
        let mask = arena.light_mask.as_ref().map(|m| m.path.as_str());
        self.all_lights = arena.lights.iter().map(|l| l.gpu_with_mask(offset, mask)).collect();
        self.shadow_cands = arena.lights.iter().filter_map(|l| shadow_lights::Candidate::from_engine(l, offset)).collect();
        if std::env::var_os("XIVSIM_LIGHT_SHADOWS_LOG").is_some() {
            for (i, c) in self.shadow_cands.iter().enumerate() {
                eprintln!("light-shadow cand {i}: type {} pos {:?} range {:.1} cos_outer {:.3}", c.light_type, c.pos, c.range, c.cos_outer);
            }
            for l in arena.lights.iter().filter(|l| l.shadow_slot) {
                eprintln!("light-shadow flagged id {} type {} colour {:?} range {:.1}", l.instance_id, l.light_type, l.color, l.range);
            }
        }
        // the slots of the earlier level are gone (their Bevy spot lights are replaced by `shadow_lights::update_shadow_spots`)
        self.shadow_slots.clear();
        if let Some(m) = &arena.light_mask {
            let _ = images.insert(&self.light_mask, mask_image(m));
        }
        self.fog_y_offset = offset[1];
        self.offset = offset;
        let (sh, s) = arena.sh.map(|sh| lights::pack_sh(&sh, 1.0)).unwrap_or(([[0.0; 4]; 3], 0.0));
        let fill = arena.sh.map(|sh| lights::cb2_fill_from_amb(&sh));
        let has_cube = arena.env_cube.is_some();
        let _ = images.insert(&self.env, arena.env_cube.as_ref().map(cube_image).unwrap_or_else(fallback_cube));
        self.header = GpuLevelHeader {
            sh_r: sh[0],
            sh_g: sh[1],
            sh_b: sh[2],
            // the light count (y) is written by `refresh_lights`
            misc: [s, 0.0, AMBIENT_FACTOR, EXPOSURE],
            ctl: [
                if lights::ambient_mode_new() { 1.0 } else { 0.0 },
                if has_cube { 1.0 } else { 0.0 },
                fill.map_or(0.0, |f| f.sh_recip),
                fill.map_or(0.0, |f| f.sky_recip),
            ],
            att: fill.map_or([0.0; 4], |f| f.att),
            refl: fill.map_or([0.0; 4], |f| f.refl),
            bg_amb: fill.map_or([0.0; 4], |f| f.bg_amb),
            vol: fill.map_or([[0.0; 4]; 3], |f| f.vol),
            sky: fill.map_or([[0.0; 4]; 3], |f| f.sky),
            ..Default::default()
        };
        self.refresh_lights(self.detail, buffers);
        if let Some(l) = &arena.lut {
            let _ = images.insert(&self.lut, lut_image(l));
        }
        if let Some(f) = &arena.water_fresnel {
            let _ = images.insert(&self.fresnel, fresnel_image(f));
        }
    }

    /// Rebuilds the light set for `detail` (all the level's lights or [`gfx::reduce`] of them), their grid and the shared
    /// buffer, from the header [`set`](Self::set) filled. Redone when the video setting changes.
    pub fn refresh_lights(&mut self, detail: gfx::LightDetail, buffers: &mut Assets<ShaderBuffer>) {
        self.detail = detail;
        self.lights = match detail {
            gfx::LightDetail::All => self.all_lights.clone(),
            gfx::LightDetail::Reduced => gfx::reduce(&self.all_lights),
        };
        // XIVSIM_PERF_NOLIGHTS: measurement switch (docs/tech/perf-decor.md), lights not read by the shader
        self.header.misc[1] = if std::env::var_os("XIVSIM_PERF_NOLIGHTS").is_some() { 0.0 } else { self.lights.len() as f32 };
        // XIVSIM_PERF_NOGRID: measurement switch, the shader loops over every light (docs/tech/perf-decor.md)
        let grid = if std::env::var_os("XIVSIM_PERF_NOGRID").is_some() { None } else { lights::LightGrid::build(&self.lights) };
        match &grid {
            Some(g) => {
                self.header.grid_o = [g.origin[0], g.origin[1], g.origin[2], 1.0 / g.cell];
                self.header.grid_d = [g.dims[0] as f32, g.dims[1] as f32, g.dims[2] as f32, 1.0];
                self.header.grid_g = [g.outside.0 as f32, g.outside.1 as f32, 0.0, (self.lights.len() * lights::LIGHT_STRIDE) as f32];
                info!("XIVSIM_BG light grid: {} lights, {}x{}x{} cells of {} y, {} words", self.lights.len(), g.dims[0], g.dims[1], g.dims[2], g.cell, g.words.len());
            }
            // below the grid threshold the shader loops over the lights: the grid fields of an earlier set are cleared
            None => {
                self.header.grid_o = [0.0; 4];
                self.header.grid_d = [0.0; 4];
                self.header.grid_g = [0.0; 4];
            }
        }
        // the shadow slots (`shadow_lights`): the slot of each spot light and the table of their positions, read by bg.wesl
        let positions: Vec<[f32; 4]> = self.shadow_slots.iter().filter_map(|&i| self.shadow_cands.get(i)).map(|c| [c.pos[0], c.pos[1], c.pos[2], c.light_type as f32]).collect();
        let table = if positions.is_empty() || self.lights.is_empty() { Vec::new() } else { lights::apply_shadow_slots(&mut self.lights, &positions) };
        self.header.grid_g[2] = if table.is_empty() { 0.0 } else { lights::shadow_table_offset(self.lights.len(), grid.as_ref()) as f32 };
        let _ = buffers.insert(&self.buffer, ShaderBuffer::new(lights::buffer_bytes(&self.header, &self.lights, grid.as_ref(), &table), RenderAssetUsages::default()));
    }
}

/// Bevy assets of the level files, kept across phases (a model shown in two phases is built once).
#[derive(Resource, Default)]
pub struct BgAssets {
    /// model path -> (mesh, material) per drawn mesh
    pub models: BTreeMap<String, Vec<(Handle<Mesh>, BgDraw)>>,
    /// material path -> material (None: not drawn)
    pub materials: BTreeMap<String, Option<BgDraw>>,
    pub textures: BTreeMap<String, Handle<Image>>,
    /// the `bguvscroll` materials ([`uvscroll`]), whose clock [`BgAssets::set_scroll_clock`] writes
    pub scrolling: Vec<Handle<BgMaterial>>,
}

/// The material of one drawn mesh: the bg shader, or the light-shaft shader ([`shaft`]).
#[derive(Clone, Debug)]
pub enum BgDraw {
    Bg(Handle<BgMaterial>),
    Shaft(Handle<ShaftMaterial>),
    Vfog(Handle<VfogMaterial>),
    Water(Handle<WaterMaterial>),
}

fn image_of(t: &cpu::CpuTexture) -> Image {
    let format = match t.layout {
        cpu::TexLayout::Rgba8 => TextureFormat::Rgba8Unorm,
        cpu::TexLayout::Bc(f) => match f {
            GpuFormat::Bc1RgbaUnorm => TextureFormat::Bc1RgbaUnorm,
            GpuFormat::Bc2RgbaUnorm => TextureFormat::Bc2RgbaUnorm,
            GpuFormat::Bc3RgbaUnorm => TextureFormat::Bc3RgbaUnorm,
            GpuFormat::Bc4RUnorm => TextureFormat::Bc4RUnorm,
            GpuFormat::Bc5RgUnorm => TextureFormat::Bc5RgUnorm,
            _ => TextureFormat::Bc7RgbaUnorm,
        },
    };
    let mut img = Image::new_uninit(
        Extent3d { width: t.width, height: t.height, depth_or_array_layers: 1 },
        TextureDimension::D2,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    img.data = Some(t.mips.concat());
    img.texture_descriptor.mip_level_count = t.mips.len() as u32;
    // Address mode: the mtrl sampler flags were not decoded (01_variants_used.md section 1): repeat + trilinear assumed.
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..default()
    });
    img
}

fn mesh_of(m: &cpu::CpuMesh) -> Mesh {
    // kept in the main world too: `decor` (arena only) tests the vertices of a level mesh against the platform
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, m.positions.clone());
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, m.normals.clone());
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, m.uvs.clone());
    if let Some(t) = &m.tangents {
        mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, t.clone());
    }
    if let Some(c) = &m.colors {
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, c.clone());
    }
    mesh.insert_indices(Indices::U16(m.indices.clone()));
    mesh
}

impl BgAssets {
    /// Writes the clock `T` of the `bguvscroll` materials: `clock` is the decor clock in seconds, [`uvscroll::UvScrollHost`]
    /// says what `T` is. A material already at that value is not touched (a paused decor rewrites nothing).
    pub fn set_scroll_clock(&self, materials: &mut Assets<BgMaterial>, clock: f64) {
        let t = (clock * f64::from(uvscroll::UvScrollHost::ASSUMED.time_is_seconds)) as f32;
        for h in &self.scrolling {
            if materials.get(h).is_some_and(|m| m.params.scroll.w != t) {
                if let Some(mut m) = materials.get_mut(h) {
                    m.params.scroll.w = t;
                }
            }
        }
    }

    /// Adds the assets a loaded phase brings (textures, then materials, then meshes). Returns warnings.
    pub fn add(
        &mut self,
        arena: &CpuArena,
        lighting: &LevelLighting,
        meshes: &mut Assets<Mesh>,
        images: &mut Assets<Image>,
        materials: &mut Assets<BgMaterial>,
        shafts: &mut Assets<ShaftMaterial>,
        vfogs: &mut Assets<VfogMaterial>,
        waters: &mut Assets<WaterMaterial>,
    ) -> Vec<String> {
        let mut warn = Vec::new();
        for t in &arena.textures {
            self.textures.entry(t.path.clone()).or_insert_with(|| images.add(image_of(t)));
        }
        for m in &arena.materials {
            if self.materials.contains_key(&m.path) {
                continue;
            }
            if let Some(why) = &m.skip {
                warn.push(format!("{}: {why}", m.path));
                self.materials.insert(m.path.clone(), None);
                continue;
            }
            let tex = |p: &Option<String>| p.as_ref().and_then(|p| self.textures.get(p).cloned());
            if let Some(s) = &m.shaft {
                let (t0, t1) = (tex(&s.tex0), tex(&s.tex1));
                for (path, loaded) in [(&s.tex0, &t0), (&s.tex1, &t1)] {
                    if path.is_some() && loaded.is_none() {
                        warn.push(format!("{}: shaft texture {path:?} not loaded", m.path));
                    }
                }
                let c = s.consts;
                // w = 1: the sampler is bound in the material (an unbound one reads 1, OPEN in decor.md S4b)
                let shaft = ShaftMaterial {
                    params: shaft::ShaftParams {
                        c1: Vec3::from(c.c1).extend(t0.is_some() as u8 as f32),
                        c2: Vec3::from(c.c2).extend(t1.is_some() as u8 as f32),
                        tint: Vec3::from(c.tint).extend(c.fade_floor),
                    },
                    tex0: t0,
                    tex1: t1,
                    cull_back: m.cull_back,
                };
                self.materials.insert(m.path.clone(), Some(BgDraw::Shaft(shafts.add(shaft))));
                continue;
            }
            if let Some(v) = &m.vfog {
                let c = &v.0;
                let row = |i: usize| Vec4::new(c[4 * i], c[4 * i + 1], c[4 * i + 2], c[4 * i + 3]);
                let vfog = VfogMaterial {
                    params: vfog::VfogParams { c: [row(0), row(1), row(2), row(3), row(4)] },
                    fog: lighting.fog.clone(),
                    depth: lighting.depth.clone(),
                    cull_back: m.cull_back,
                };
                self.materials.insert(m.path.clone(), Some(BgDraw::Vfog(vfogs.add(vfog))));
                continue;
            }
            if let Some(w) = &m.water {
                let (w0, w1) = (tex(&w.wave0), tex(&w.wave1));
                // a wave map that did not load = no water, never a panic or a flat plane (the shader reads both)
                if w0.is_none() || w1.is_none() {
                    warn.push(format!("{}: wave maps {:?} / {:?} not loaded, water left out", m.path, w.wave0, w.wave1));
                    self.materials.insert(m.path.clone(), None);
                    continue;
                }
                for id in &w.missing {
                    warn.push(format!("{}: water constant {id:08X} missing from the material (read as 0)", m.path));
                }
                let water = WaterMaterial {
                    params: water::WaterParams::new(&w.consts, &water::WaterHost::ASSUMED, lighting.offset),
                    wave0: w0,
                    wave1: w1,
                    fresnel: Some(lighting.fresnel.clone()),
                    env: Some(lighting.env.clone()),
                    lights: lighting.buffer.clone(),
                    depth: lighting.depth.clone(),
                    colour: lighting.scene_colour.clone(),
                    cull_back: m.cull_back,
                };
                self.materials.insert(m.path.clone(), Some(BgDraw::Water(waters.add(water))));
                continue;
            }
            let diffuse = tex(&m.diffuse);
            let normal = tex(&m.normal);
            if m.diffuse.is_some() && diffuse.is_none() {
                warn.push(format!("{}: colour map {:?} not loaded (white used)", m.path, m.diffuse));
            }
            let mat = BgMaterial {
                params: BgParams {
                    diffuse_mul: Vec3::from(m.diffuse_mul).extend(1.0),
                    emissive: Vec3::from(m.emissive).extend(0.0),
                    flags: Vec4::new(m.alpha_test.unwrap_or(0.0), if normal.is_some() { 1.0 } else { 0.0 }, if diffuse.is_some() { 1.0 } else { 0.0 }, 0.0),
                    scroll: m.uvscroll.map_or(Vec4::ZERO, |u| u.scroll()),
                    uv_dn: m.uvscroll.map_or(Vec4::ONE, |u| u.diffuse_normal()),
                    uv_s: m.uvscroll.map_or(Vec4::ONE, |u| u.spec()),
                },
                diffuse,
                normal,
                spec: tex(&m.spec),
                lights: lighting.buffer.clone(),
                fog: lighting.fog.clone(),
                attenuation: Some(lighting.lut.clone()),
                env: Some(lighting.env.clone()),
                light_mask: Some(lighting.light_mask.clone()),
                cull_back: m.cull_back,
                alpha_test: m.alpha_test.is_some(),
            };
            let handle = materials.add(mat);
            if m.uvscroll.is_some() {
                self.scrolling.push(handle.clone());
            }
            self.materials.insert(m.path.clone(), Some(BgDraw::Bg(handle)));
        }
        for model in &arena.models {
            if self.models.contains_key(&model.path) {
                continue;
            }
            let mut parts = Vec::new();
            for mesh in &model.meshes {
                match self.materials.get(&mesh.material) {
                    Some(Some(mat)) => parts.push((meshes.add(mesh_of(mesh)), mat.clone())),
                    Some(None) => {}
                    None => warn.push(format!("{}: material {} not loaded, mesh left out", model.path, mesh.material)),
                }
            }
            if parts.is_empty() {
                let why = if model.meshes.is_empty() {
                    // water models keep their meshes in the LOD's separate water range (Lumina `MeshLod`), not read
                    "no ordinary LOD 0 mesh (the water mesh range is not drawn)".to_string()
                } else {
                    let mats: BTreeSet<&str> = model.meshes.iter().map(|m| m.material.as_str()).collect();
                    format!("every material left out ({mats:?})")
                };
                warn.push(format!("{}: nothing drawn, {why}", model.path));
            }
            self.models.insert(model.path.clone(), parts);
        }
        warn
    }
}

/// Marks the entities of a spawned level tree (root and every node).
#[derive(Component)]
pub struct BgNode;

/// On the entity of every drawn mesh of a model instance (a child of the instance's node).
#[derive(Component)]
pub struct BgMesh;

/// Where a model instance sits in the game frame, on the entity of every model node: horizontal distance of its
/// origin to the arena centre and its height. What "the platform" is (versus the rest of the room) is decided from
/// these two numbers by the caller (`xivsim` `arena::Decor`, docs/tech/decor.md).
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct BgPlace {
    /// distance (yalms) of the instance origin to the arena centre, in the ground plane
    pub radius: f32,
    /// game-frame height (yalms) of the instance origin
    pub y: f32,
}

/// Spawns the instance tree under one root placed at `offset` (game frame -> Bevy world). Returns the root and the
/// number of model instances that have no drawable mesh (missing / skipped model).
/// `center` is the arena centre in game coordinates `[x, z]` (for [`BgPlace`]).
pub fn spawn_tree(commands: &mut Commands, arena: &CpuArena, assets: &BgAssets, offset: Vec3, center: [f32; 2]) -> (Entity, usize) {
    let root = commands.spawn((Transform::from_translation(offset), Visibility::default(), BgNode, Name::new(format!("arena {}", arena.label)))).id();
    let mut ids: Vec<Entity> = Vec::with_capacity(arena.nodes.len());
    // world matrices of the nodes (a parent always comes before its children in the node list)
    let mut worlds: Vec<xivsim_xivformats::layer::Mat4> = Vec::with_capacity(arena.nodes.len());
    let mut empty = 0;
    let hide: Vec<String> = std::env::var("XIVSIM_BG_HIDE").map(|v| v.split(',').filter(|s| !s.is_empty()).map(|s| s.to_ascii_lowercase()).collect()).unwrap_or_default();
    for n in &arena.nodes {
        let t = n.transform;
        let q = n.transform.quaternion();
        let tf = Transform {
            translation: Vec3::from(t.translation),
            rotation: Quat::from_xyzw(q[0], q[1], q[2], q[3]),
            scale: Vec3::from(t.scale),
        };
        let parent = n.parent.map(|i| ids[i]).unwrap_or(root);
        let e = commands.spawn((tf, Visibility::default(), BgNode, ChildOf(parent))).id();
        let world = match n.parent {
            Some(i) => xivsim_xivformats::layer::mat_mul(&worlds[i], &n.transform.matrix()),
            None => n.transform.matrix(),
        };
        worlds.push(world);
        if n.model.is_some() {
            let o = xivsim_xivformats::layer::mat_point(&world, [0.0; 3]);
            commands.entity(e).insert(BgPlace { radius: ((o[0] - center[0]).powi(2) + (o[2] - center[1]).powi(2)).sqrt(), y: o[1] });
        }
        if let Some(p) = &n.model {
            // debug: `XIVSIM_BG_HIDE=a,b` leaves out the models whose path contains `a` or `b` (to attribute what a
            // picture shows to a model; docs/tech/decor.md §3)
            if hide.iter().any(|h| p.contains(h.as_str())) {
                ids.push(e);
                continue;
            }
            match assets.models.get(p) {
                Some(parts) if !parts.is_empty() => {
                    for (mesh, mat) in parts {
                        match mat {
                            BgDraw::Bg(m) => commands.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(m.clone()), Transform::IDENTITY, BgMesh, ChildOf(e))),
                            BgDraw::Shaft(m) => commands.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(m.clone()), Transform::IDENTITY, BgMesh, ChildOf(e))),
                            BgDraw::Vfog(m) => commands.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(m.clone()), Transform::IDENTITY, BgMesh, ChildOf(e))),
                            BgDraw::Water(m) => commands.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(m.clone()), Transform::IDENTITY, BgMesh, ChildOf(e))),
                        };
                    }
                }
                _ => empty += 1,
            }
        }
        ids.push(e);
    }
    (root, empty)
}
