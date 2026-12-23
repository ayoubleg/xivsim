//! The clouds of the sky (`cloud.shpk` of the game, ENVB kind 2): a sheet above the level (`cloud_NNN.tex`, number `alt`) and a
//! band around the camera (`cloudside_NNN.tex`, number `main`). Everything comes from the reverse of docs/tech/decor-re/clouds.md
//! §5 (French): the two generated meshes, the world matrices, the contents of `g_VSParam` / `g_PSParam` and the pixel formulas
//! of `cloud.wgsl`. §6 of that note lists what is transcribed, what is deduced and what stays open.
//!
//! Paint the sheets over the sky before transparent geometry. Both are sampled by
//! alpha-blended hair, cloth, and the water pass. Depth is read-only (reverse Z).
//! The sheets never write foreground depth.

use std::collections::HashMap;
use std::num::NonZeroU64;

use bevy::core_pipeline::core_3d::{main_transparent_pass_3d, CORE_3D_DEPTH_FORMAT};
use bevy::core_pipeline::schedule::Core3d;
use bevy::image::{CompressedImageFormatSupport, CompressedImageFormats};
use bevy::mesh::VertexBufferLayout;
use bevy::prelude::*;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{sampler, texture_2d, uniform_buffer_sized};
use bevy::render::render_resource::{
    BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BlendComponent, BlendFactor, BlendOperation, BlendState, Buffer,
    BufferDescriptor, BufferInitDescriptor, BufferUsages, CachedRenderPipelineId, ColorTargetState, ColorWrites, CompareFunction,
    DepthStencilState, FragmentState, IndexFormat, LoadOp, Operations, PipelineCache, PrimitiveState, PrimitiveTopology,
    RenderPassColorAttachment, RenderPassDepthStencilAttachment, RenderPassDescriptor, RenderPipelineDescriptor, SamplerBindingType,
    ShaderStages, StoreOp, TextureFormat, TextureSampleType, VertexAttribute, VertexFormat, VertexState, VertexStepMode,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::texture::GpuImage;
use bevy::render::view::{ExtractedView, ViewDepthStencilTexture, ViewTarget};
use bevy::render::RenderApp;
use xivsim_xivformats::tex::TexFile;

use super::LevelLighting;
use crate::frame::EnvCloud;
use crate::{GamePostCamera, VfxScene};

/// Constants of the game's engine (exe copy of `docs/tech/decor-re/clouds.md` §5, addresses of that copy), not territory values.
pub mod engine {
    /// `C+0x40c`: radius of the sheet, initial value written by `1402af4d0`.
    pub const SHEET_RADIUS: f32 = 20000.0;
    /// `C+0x410`: height of the sheet, same function.
    pub const SHEET_HEIGHT: f32 = 1000.0;
    /// `0x1428b5094` (read by `1402b01b0`): scale of the band's world matrix.
    pub const BAND_SCALE: f32 = 2000.0;
    /// `C+0x424`: UV repetition of the sheet (`g_VSParam[0].xy`).
    pub const SHEET_UV_REPEAT: f32 = 10.0;
    /// `C+0x3f8..0x404`: `g_PSParam[3]`.
    pub const PS3: [f32; 4] = [2.0, 0.0, 10.0, -5.0];
    /// `C+0x3cc`: `g_PSParam[4].y`.
    pub const PS4_Y: f32 = 50.0;
    /// The vertex shaders' depth floor lives in `cloud.wgsl` (`1.5e-5`, blob00 / blob02).
    /// `140074d90`: lower bound of the exponent, `max(f4, 0.1)`.
    pub const MIN_EXPONENT: f32 = 0.1;
    /// Bounds of the numbers (`1400748a2..1400748da`): `alt < 31`, `main < 71`, else 0.
    pub const ALT_COUNT: u32 = 31;
    pub const MAIN_COUNT: u32 = 71;
    /// `f[n]` = float of the table `0x142114588 + 16 n` (read in the exe: the sheet's coverage threshold per `cloud_NNN`).
    pub const COVERAGE: [f32; 31] = [
        0.0, 0.09, 0.40, 0.43, 0.61, 0.70, 0.20, 0.50, 0.50, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.10, 0.20, 0.30, 0.40, 0.50, 0.0, 0.0,
        0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
    ];
}

/// Path of the sheet texture of number `n` (`alt`): the exe's table `0x142114580` holds exactly these names (read: id = number).
pub fn top_path(n: u32) -> String {
    format!("bgcommon/nature/cloud/texture/cloud_{n:03}.tex")
}

/// Path of the band texture of number `n` (`main`): table `0x1428b0410`.
pub fn side_path(n: u32) -> String {
    format!("bgcommon/nature/cloud/texture/cloudside_{n:03}.tex")
}

/// A generated mesh: vertices of 12 bytes = `half4` position `(x, y, z, 1)` + `half2` uv, 16-bit triangle-strip indices.
#[derive(Clone, Debug, PartialEq)]
pub struct StripMesh {
    pub vertices: Vec<[u16; 6]>,
    pub indices: Vec<u16>,
}

fn half(x: f32) -> u16 {
    half::f16::from_f32(x).to_bits()
}

fn vertex(p: [f32; 3], uv: [f32; 2]) -> [u16; 6] {
    [half(p[0]), half(p[1]), half(p[2]), half(1.0), half(uv[0]), half(uv[1])]
}

/// One strip over a `width` x (`rows` + 1) grid: row `r` = `A0, B0, A1, B1, ...` with `A = r * width + col`,
/// `B = (r + 1) * width + col`, columns forward for an even `r`, backward for an odd one; the first index of a row repeats the last
/// of the previous row and is dropped (`1402af4d0`, `d1.c` l.88-111 and 152-179).
pub fn strip_indices(width: usize, rows: usize) -> Vec<u16> {
    let mut out: Vec<u16> = Vec::new();
    for r in 0..rows {
        let cols: Vec<usize> = if r % 2 == 0 { (0..width).collect() } else { (0..width).rev().collect() };
        for col in cols {
            for idx in [r * width + col, (r + 1) * width + col] {
                if out.last() != Some(&(idx as u16)) {
                    out.push(idx as u16);
                }
            }
        }
    }
    out
}

/// The sheet's mesh: 17 x 17 grid, `s(k) = (2k/16 - 1) |2k/16 - 1|`, `pos = (-a, -(a^2 + b^2), b)`, `uv = (a, b)`, vertex `j * 17 + i`
/// (asm `1402af5d0-1402af6b1`): 289 vertices, 529 indices.
pub fn top_mesh() -> StripMesh {
    let s = |k: usize| {
        let t = 2.0 * k as f32 / 16.0 - 1.0;
        t * t.abs()
    };
    let mut vertices = Vec::with_capacity(289);
    for j in 0..17 {
        for i in 0..17 {
            let (a, b) = (s(i), s(j));
            vertices.push(vertex([-a, -(a * a + b * b), b], [a, b]));
        }
    }
    StripMesh { vertices, indices: strip_indices(17, 16) }
}

/// The band's mesh: 25 columns x 5 rows, `theta = c / 24 * 2 pi`, `pos = (sin theta, -r / 4, -cos theta)`, `uv = (3 c / 24, r / 4)`,
/// vertex `r * 25 + c` (`d1.c` l.118-145): 125 vertices, 197 indices.
pub fn side_mesh() -> StripMesh {
    let mut vertices = Vec::with_capacity(125);
    for r in 0..5 {
        for c in 0..25 {
            let theta = c as f32 / 24.0 * std::f32::consts::TAU;
            vertices.push(vertex([theta.sin(), -(r as f32) / 4.0, -theta.cos()], [3.0 * c as f32 / 24.0, r as f32 / 4.0]));
        }
    }
    StripMesh { vertices, indices: strip_indices(25, 4) }
}

/// Values of one frame the cbuffers are built from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// camera position in the Bevy world
    pub cam: [f32; 3],
    /// game -> Bevy offset of the level root (the matrices are written in the game frame)
    pub offset: [f32; 3],
    /// Direction toward the sky's sun, in world space (EM+0x690).
    pub sun: [f32; 3],
}

/// The cbuffer contents of one draw (`g_WorldMatrix` rows, `g_VSParam`, `g_PSParam`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawParams {
    pub world: [[f32; 4]; 3],
    pub vs: [[f32; 4]; 5],
    pub ps: [[f32; 4]; 5],
}

/// `C+0x43c` = atan2(x', -z') / 2 pi in [0, 1): `v` = the direction with x negated (the `[EM+0x7b8]` flag that would negate z too
/// is read as 0), normalised in xz; 0 when the direction has no horizontal part (the zenith placeholder).
pub fn azimuth(sun: [f32; 3]) -> f32 {
    let (x, z) = (-sun[0], sun[2]);
    let l = (x * x + z * z).sqrt();
    if l < 1e-6 {
        return 0.0;
    }
    let t = (x / l).atan2(-z / l) / std::f32::consts::TAU;
    if t < 0.0 { t + 1.0 } else { t }
}

/// Coverage `C+0x430` of the sheet at steady state (`b = 1`): `f[alt]`, 0 without a sheet.
pub fn coverage(alt: u32) -> f32 {
    if alt != 0 && alt < engine::ALT_COUNT { engine::COVERAGE[alt as usize] } else { 0.0 }
}

fn ps_params(key: &EnvCloud, cov: f32, sun: [f32; 3]) -> [[f32; 4]; 5] {
    let sq = |c: [f32; 3]| [c[0] * c[0], c[1] * c[1], c[2] * c[2]];
    let (c1, c2) = (sq(key.colour[0]), sq(key.colour[1]));
    [
        [sun[0], sun[1], sun[2], cov],
        [c1[0], c1[1], c1[2], key.f4.max(engine::MIN_EXPONENT)],
        [c2[0], c2[1], c2[2], 0.0],
        engine::PS3,
        // [4] = ((1 - cov) 0.25, C+0x3cc, C+0x3d0, 0): no reader in the single-texture pixel shaders; `C+0x3d0` (source open) = 0
        [(1.0 - cov) * 0.25, engine::PS4_Y, 0.0, 0.0],
    ]
}

/// Draw parameters of the band (`1402b01b0`, §5.3). Steady state: texture weight 1 (`C+0x470 = 1`).
pub fn side_params(key: &EnvCloud, f: &Frame) -> DrawParams {
    let cam_y_game = f.cam[1] - f.offset[1];
    let y = cam_y_game.max(0.0);
    let s = engine::BAND_SCALE;
    let world = [[s, 0.0, 0.0, f.cam[0]], [0.0, y + s, 0.0, -y + f.offset[1]], [0.0, 0.0, s, f.cam[2]]];
    let sy = f.sun[1].abs();
    let q = (0.75 * sy + 0.25) * key.f3; // C+0x444
    let c440 = ((key.f3 - q) / (1.0 - q).max(0.001)).clamp(0.0, 1.0);
    let fq = q.clamp(0.0, 1.0);
    let t = azimuth(f.sun) * std::f32::consts::TAU;
    let cov = coverage(key.alt);
    let vs = [
        [1.0, 1.0, 0.0, 0.0],
        [-0.5 * t.sin(), 0.5 * t.cos(), fq, (1.0 - fq) * c440],
        [0.0, 0.0, 0.0, 0.0], // 1 - C+0x470
        [f.sun[0], f.sun[1], f.sun[2], cov],
        [f.cam[0], f.cam[1], f.cam[2], (cam_y_game * 0.001).clamp(0.0, 1.0)],
    ];
    DrawParams { world, vs, ps: ps_params(key, cov, f.sun) }
}

/// Draw parameters of the sheet at full texture weight. In the absence of a cross-fade the
/// corner weights are uniform. The UV offset is set by the sheet clock before each draw.
pub fn top_params(key: &EnvCloud, f: &Frame) -> DrawParams {
    let (r, h) = (engine::SHEET_RADIUS, engine::SHEET_HEIGHT);
    // rotation `C+0x414` = 0: cos = 1, sin = 0
    let world = [[r, 0.0, 0.0, f.offset[0]], [0.0, 2.0 * h, 0.0, h + f.offset[1]], [0.0, 0.0, r, f.offset[2]]];
    let cov = coverage(key.alt);
    let vs = [
        [engine::SHEET_UV_REPEAT, engine::SHEET_UV_REPEAT, 0.0, 0.0],
        [1.0, 1.0, 1.0, 1.0],
        [0.0, 0.0, 0.0, 0.0],
        [f.sun[0], f.sun[1], f.sun[2], 0.0],
        [f.cam[0], f.cam[1], f.cam[2], 0.0],
    ];
    DrawParams { world, vs, ps: ps_params(key, cov, f.sun) }
}

/// R32 140074d90 and 1402b01b0, C+0x418..42c. Nothing scrolls the horizon band.
/// Take the fractional UV in f64 so a very long session keeps subpixel motion.
fn sheet_scroll(key: &EnvCloud, wind: Option<xivsim_xivformats::envb::WindKey>, seconds: f64) -> [f32; 2] {
    if key.alt == 0 || !seconds.is_finite() { return [0.; 2]; }
    let Some(wind) = wind else { return [0.; 2] };
    let [x, _, z] = wind.cloud_velocity();
    let u = if x * x + z * z < 1.0 { (1. - z * z).sqrt() } else { x };
    let scale = f64::from(1.0 - coverage(key.alt)) * 0.001 * seconds;
    [u, -z].map(|v| (f64::from(super::wind::compress(v * 0.1)) * scale).rem_euclid(1.) as f32)
}

/// Active weather, texture pair, world offset, direction and held scroll phase.
#[derive(Resource, Clone, Default, ExtractResource)]
#[extract_app(RenderApp)]
pub struct CloudScene {
    pub key: Option<EnvCloud>,
    pub top: Option<(u32, Handle<Image>)>,
    pub side: Option<(u32, Handle<Image>)>,
    pub sun: [f32; 3],
    pub scroll: [f32; 2],
    pub offset: [f32; 3],
}

/// Uniform block of `cloud.wgsl` (`Cloud`): 288 bytes.
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Uniform {
    clip_from_world: [f32; 16],
    world: [[f32; 4]; 3],
    vs: [[f32; 4]; 5],
    ps: [[f32; 4]; 5],
    misc2: [f32; 4],
}

pub(super) fn build(app: &mut App) {
    app.init_resource::<CloudScene>().add_plugins(ExtractResourcePlugin::<CloudScene>::default()).add_systems(PostUpdate, follow_scene);
    if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
        render_app.add_systems(
            Core3d,
            cloud_pass.after(crate::gpu::sky_pass).before(main_transparent_pass_3d),
        );
    }
}

/// The active weather's key and textures -> [`CloudScene`] (the textures decoded once per number).
#[allow(clippy::too_many_arguments)]
fn follow_scene(
    scene: Option<Res<VfxScene>>,
    gfx: Res<super::gfx::DecorGfx>,
    lighting: Option<Res<LevelLighting>>,
    support: Option<Res<CompressedImageFormatSupport>>,
    mut images: ResMut<Assets<Image>>,
    mut out: ResMut<CloudScene>,
    mut cache: Local<HashMap<(bool, u32), Option<Handle<Image>>>>,
) {
    let Some(scene) = scene else { return };
    let bc = support.map(|s| s.0.contains(CompressedImageFormats::BC)).unwrap_or(false);
    // the video setting "clouds" off: no key, no texture, nothing drawn
    let cloud = scene.env.cloud.filter(|_| gfx.clouds);
    let tilt = lighting.as_ref().map_or(0, |l| l.weather.tilt);
    let time = scene.sky.as_ref().and_then(|s| s.hour).map(|h| h * 3600.)
        .or_else(|| lighting.as_ref().and_then(|l| l.weather.time))
        .or_else(|| scene.env.fog.map(|f| f.time));
    let sun = time.map_or(super::fog::SUN_DIR, |time| super::sun::sky_toward(time, tilt));
    let scroll = cloud.as_ref().map_or([0.; 2], |key| sheet_scroll(key, scene.env.wind, scene.decor_clock));
    let mut want = CloudScene { key: cloud, top: None, side: None, sun, scroll, offset: lighting.map_or([0.0; 3], |l| l.offset) };
    if let (Some(key), Some(src)) = (cloud, scene.cloud.as_ref()) {
        let mut load = |is_top: bool, n: u32, bytes: &std::sync::Arc<Vec<u8>>| -> Option<Handle<Image>> {
            cache
                .entry((is_top, n))
                .or_insert_with(|| {
                    let path = if is_top { top_path(n) } else { side_path(n) };
                    let decoded = TexFile::parse(bytes).map_err(|e| e.to_string()).and_then(|t| super::cpu::texture(&path, &t, bc));
                    match decoded {
                        Ok(mut t) => Some(images.add(super::image_of(&mut t, false))),
                        Err(e) => {
                            warn!("XIVSIM_CLOUD {path}: {e}");
                            None
                        }
                    }
                })
                .clone()
        };
        if key.alt != 0 && key.alt < engine::ALT_COUNT {
            want.top = src.top.as_ref().filter(|(n, _)| *n == key.alt).and_then(|(n, b)| load(true, *n, b).map(|h| (*n, h)));
        }
        if key.main != 0 && key.main < engine::MAIN_COUNT {
            want.side = src.side.as_ref().filter(|(n, _)| *n == key.main).and_then(|(n, b)| load(false, *n, b).map(|h| (*n, h)));
        }
    }
    let same = out.key == want.key && out.sun == want.sun && out.scroll == want.scroll
        && out.offset == want.offset
        && out.top.as_ref().map(|t| (t.0, t.1.id())) == want.top.as_ref().map(|t| (t.0, t.1.id()))
        && out.side.as_ref().map(|t| (t.0, t.1.id())) == want.side.as_ref().map(|t| (t.0, t.1.id()));
    if !same {
        *out = want;
    }
}

struct Mesh2 {
    vertices: Buffer,
    indices: Buffer,
    count: u32,
}

#[derive(Default)]
pub(super) struct State {
    layout: Option<BindGroupLayoutDescriptor>,
    /// (side, top) pipelines of the target format
    pipelines: Option<(TextureFormat, CachedRenderPipelineId, CachedRenderPipelineId)>,
    /// (side, top)
    meshes: Option<(Mesh2, Mesh2)>,
    uniforms: Option<(Buffer, Buffer)>,
}

fn upload(device: &RenderDevice, label: &'static str, m: &StripMesh) -> Mesh2 {
    Mesh2 {
        vertices: device.create_buffer_with_data(&BufferInitDescriptor { label: Some(label), contents: bytemuck::cast_slice(&m.vertices), usage: BufferUsages::VERTEX }),
        indices: device.create_buffer_with_data(&BufferInitDescriptor { label: Some(label), contents: bytemuck::cast_slice(&m.indices), usage: BufferUsages::INDEX }),
        count: m.indices.len() as u32,
    }
}

fn descriptor(layout: &BindGroupLayoutDescriptor, format: TextureFormat, vs: &'static str, fs: &'static str) -> RenderPipelineDescriptor {
    let shader = super::CLOUD_SHADER;
    RenderPipelineDescriptor {
        label: Some("xivsim_cloud".into()),
        layout: vec![layout.clone()],
        vertex: VertexState {
            shader: shader.clone(),
            entry_point: Some(vs.into()),
            buffers: vec![VertexBufferLayout {
                array_stride: 12,
                step_mode: VertexStepMode::Vertex,
                attributes: vec![
                    VertexAttribute { format: VertexFormat::Float16x4, offset: 0, shader_location: 0 },
                    VertexAttribute { format: VertexFormat::Float16x2, offset: 8, shader_location: 1 },
                ],
            }],
            ..default()
        },
        // Cull: none (the states of the game's pipeline, `0x78b8171`, are not decoded: both sides drawn, deduced).
        primitive: PrimitiveState { topology: PrimitiveTopology::TriangleStrip, strip_index_format: Some(IndexFormat::Uint16), cull_mode: None, ..default() },
        depth_stencil: Some(DepthStencilState {
            format: CORE_3D_DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(CompareFunction::GreaterEqual),
            stencil: default(),
            bias: default(),
        }),
        fragment: Some(FragmentState {
            shader,
            entry_point: Some(fs.into()),
            targets: vec![Some(ColorTargetState {
                format,
                // premultiplied output of the pixel shaders: ONE / INV_SRC_ALPHA (DEDUCED from the output, the game's state word is not decoded)
                blend: Some(BlendState {
                    color: BlendComponent { src_factor: BlendFactor::One, dst_factor: BlendFactor::OneMinusSrcAlpha, operation: BlendOperation::Add },
                    alpha: BlendComponent { src_factor: BlendFactor::Zero, dst_factor: BlendFactor::One, operation: BlendOperation::Add },
                }),
                write_mask: ColorWrites::ALL,
            })],
            ..default()
        }),
        ..default()
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn cloud_pass(
    view: ViewQuery<(&ExtractedView, &ViewTarget, &ViewDepthStencilTexture), With<GamePostCamera>>,
    scene: Option<Res<CloudScene>>,
    images: Res<RenderAssets<GpuImage>>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut ctx: RenderContext,
    mut state: Local<State>,
) {
    let Some(scene) = scene else { return };
    let Some(key) = scene.key else { return };
    let (extracted, target, depth) = view.into_inner();
    if depth.texture().format() != CORE_3D_DEPTH_FORMAT {
        return;
    }
    let side = scene.side.as_ref().and_then(|(_, h)| images.get(h));
    let top = scene.top.as_ref().and_then(|(_, h)| images.get(h));
    if side.is_none() && top.is_none() {
        return;
    }
    let format = target.main_texture_format();
    if state.layout.is_none() {
        state.layout = Some(BindGroupLayoutDescriptor::new(
            "xivsim_cloud_layout",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::VERTEX_FRAGMENT,
                (
                    uniform_buffer_sized(false, NonZeroU64::new(size_of::<Uniform>() as u64)),
                    texture_2d(TextureSampleType::Float { filterable: true }),
                    sampler(SamplerBindingType::Filtering),
                ),
            ),
        ));
    }
    let Some(layout) = state.layout.clone() else { return };
    if state.pipelines.map(|p| p.0) != Some(format) {
        let s = cache.queue_render_pipeline(descriptor(&layout, format, "vs_side", "fs_side"));
        let t = cache.queue_render_pipeline(descriptor(&layout, format, "vs_top", "fs_top"));
        state.pipelines = Some((format, s, t));
    }
    let Some((_, side_id, top_id)) = state.pipelines else { return };
    let (Some(side_pipe), Some(top_pipe)) = (cache.get_render_pipeline(side_id), cache.get_render_pipeline(top_id)) else { return };
    if state.meshes.is_none() {
        state.meshes = Some((upload(&device, "xivsim_cloud_side", &side_mesh()), upload(&device, "xivsim_cloud_top", &top_mesh())));
    }
    if state.uniforms.is_none() {
        let mk = |label| {
            device.create_buffer(&BufferDescriptor { label: Some(label), size: size_of::<Uniform>() as u64, usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST, mapped_at_creation: false })
        };
        state.uniforms = Some((mk("xivsim_cloud_side_params"), mk("xivsim_cloud_top_params")));
    }
    let (Some((side_mesh, top_mesh)), Some((side_ub, top_ub))) = (state.meshes.as_ref(), state.uniforms.as_ref()) else { return };

    let clip_from_world = extracted.clip_from_view * Mat4::from(extracted.world_from_view.affine().inverse());
    let eye = extracted.world_from_view.translation();
    let frame = Frame { cam: eye.to_array(), offset: scene.offset, sun: scene.sun };
    let write = |ub: &Buffer, p: &DrawParams| {
        let u = Uniform { clip_from_world: clip_from_world.to_cols_array(), world: p.world, vs: p.vs, ps: p.ps, misc2: [super::EXPOSURE, 0.0, 0.0, 0.0] };
        queue.write_buffer(ub, 0, bytemuck::bytes_of(&u));
    };
    let bgl = cache.get_bind_group_layout(&layout);
    let bind = |ub: &Buffer, img: &GpuImage| {
        device.create_bind_group("xivsim_cloud_bind_group", &bgl, &BindGroupEntries::sequential((ub.as_entire_binding(), &img.texture_view, &img.sampler)))
    };
    let side_bind = side.map(|img| {
        write(side_ub, &side_params(&key, &frame));
        bind(side_ub, img)
    });
    let top_bind = top.map(|img| {
        let mut draw = top_params(&key, &frame);
        draw.vs[0][2..].copy_from_slice(&scene.scroll);
        write(top_ub, &draw);
        bind(top_ub, img)
    });

    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let span = diagnostics.time_span(ctx.command_encoder(), "xivsim_cloud");
    {
        let mut pass = ctx.command_encoder().begin_render_pass(&RenderPassDescriptor {
            label: Some("xivsim_cloud"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: target.main_texture_view(),
                depth_slice: None,
                resolve_target: None,
                ops: Operations { load: LoadOp::Load, store: StoreOp::Store },
            })],
            // read-only: the level's depth is tested, never written
            depth_stencil_attachment: Some(RenderPassDepthStencilAttachment { view: &depth.attachment.texture.default_view, depth_ops: None, stencil_ops: None }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        // order of `1402b1210`: the band first, then the sheet
        if let Some(b) = &side_bind {
            pass.set_pipeline(side_pipe);
            pass.set_bind_group(0, b, &[]);
            pass.set_vertex_buffer(0, *side_mesh.vertices.slice(..));
            pass.set_index_buffer(*side_mesh.indices.slice(..), IndexFormat::Uint16);
            pass.draw_indexed(0..side_mesh.count, 0, 0..1);
        }
        if let Some(b) = &top_bind {
            pass.set_pipeline(top_pipe);
            pass.set_bind_group(0, b, &[]);
            pass.set_vertex_buffer(0, *top_mesh.vertices.slice(..));
            pass.set_index_buffer(*top_mesh.indices.slice(..), IndexFormat::Uint16);
            pass.draw_indexed(0..top_mesh.count, 0, 0..1);
        }
    }
    span.end(ctx.command_encoder());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheet_mesh_counts() {
        let m = top_mesh();
        assert_eq!((m.vertices.len(), m.indices.len()), (289, 529));
        assert!(m.indices.iter().all(|&i| (i as usize) < 289));
        // corner (i, j) = (0, 0): s = -1 -> a = b = -1 -> pos = (1, -2, -1), uv = (-1, -1)
        let v = m.vertices[0];
        let f = |b: u16| half::f16::from_bits(b).to_f32();
        assert_eq!([f(v[0]), f(v[1]), f(v[2]), f(v[3]), f(v[4]), f(v[5])], [1.0, -2.0, -1.0, 1.0, -1.0, -1.0]);
        // centre (8, 8): s = 0
        let c = m.vertices[8 * 17 + 8];
        assert_eq!([f(c[0]), f(c[1]), f(c[2])], [0.0, 0.0, 0.0]);
    }

    #[test]
    fn band_mesh_counts() {
        let m = side_mesh();
        assert_eq!((m.vertices.len(), m.indices.len()), (125, 197));
        assert!(m.indices.iter().all(|&i| (i as usize) < 125));
        let f = |b: u16| half::f16::from_bits(b).to_f32();
        // c = 0, r = 0: (sin 0, 0, -cos 0) = (0, 0, -1), uv (0, 0); c = 24, r = 4: uv (3, 1), y = -1
        let a = m.vertices[0];
        assert_eq!([f(a[0]), f(a[1]), f(a[2]), f(a[4]), f(a[5])], [0.0, 0.0, -1.0, 0.0, 0.0]);
        let z = m.vertices[4 * 25 + 24];
        assert_eq!([f(z[1]), f(z[4]), f(z[5])], [-1.0, 3.0, 1.0]);
    }

    #[test]
    fn strip_starts_and_turns() {
        // a 3 x 3 grid (two rows): 0 3 1 4 2 5 | 5 8 4 7 3 6 with the repeated 5 dropped
        assert_eq!(strip_indices(3, 2), vec![0, 3, 1, 4, 2, 5, 8, 4, 7, 3, 6]);
    }

    #[test]
    fn coverage_table_of_the_exe() {
        assert_eq!((coverage(1), coverage(3), coverage(6), coverage(7), coverage(10), coverage(20), coverage(0), coverage(99)), (0.09, 0.43, 0.20, 0.50, 0.0, 0.50, 0.0, 0.0));
    }

    fn dsr_entry_1() -> EnvCloud {
        // entry 1 of DSR: alt 0, main 1, f3 1.0, f4 2.3, colours (255, 188, 89) * 0.6 and (255, 149, 25) * 0.15
        EnvCloud { alt: 0, main: 1, colour: [[0.6, 188.0 / 255.0 * 0.6, 89.0 / 255.0 * 0.6], [0.15, 149.0 / 255.0 * 0.15, 25.0 / 255.0 * 0.15]], f3: 1.0, f4: 2.3 }
    }

    #[test]
    fn band_cbuffers_of_dsr_entry_1() {
        let f = Frame { cam: [3.0, 12.0, -4.0], offset: [-100.0, 0.0, -100.0], sun: [0.0, 1.0, 0.0] };
        let p = side_params(&dsr_entry_1(), &f);
        // world matrix: [S 0 0 cam.x | 0 y'+S -y' | 0 0 S cam.z]
        assert_eq!(p.world, [[2000.0, 0.0, 0.0, 3.0], [0.0, 2012.0, 0.0, -12.0], [0.0, 0.0, 2000.0, -4.0]]);
        // zenith sun, f3 = 1: q = 1, f = 1, (1 - f) * C+0x440 = 0; azimuth 0 -> (-0.5 sin 0, 0.5 cos 0)
        assert_eq!(p.vs[1], [0.0, 0.5, 1.0, 0.0]);
        assert!((p.vs[4][3] - 0.012).abs() < 1e-7);
        // g_PSParam: sun, cov 0 (no sheet), squared colours, exponent f4
        assert_eq!(p.ps[0], [0.0, 1.0, 0.0, 0.0]);
        assert_eq!(p.ps[1][3], 2.3);
        assert!((p.ps[1][0] - 0.36).abs() < 1e-6);
        assert_eq!(p.ps[3], [2.0, 0.0, 10.0, -5.0]);
    }

    #[test]
    fn sheet_matrix_in_the_bevy_frame() {
        let key = EnvCloud { alt: 6, main: 10, ..dsr_entry_1() };
        let f = Frame { cam: [0.0; 3], offset: [-100.0, 0.0, -100.0], sun: [0.0, 1.0, 0.0] };
        let p = top_params(&key, &f);
        assert_eq!(p.world, [[20000.0, 0.0, 0.0, -100.0], [0.0, 2000.0, 0.0, 1000.0], [0.0, 0.0, 20000.0, -100.0]]);
        assert_eq!(p.vs[0], [10.0, 10.0, 0.0, 0.0]);
        assert_eq!(p.ps[0][3], 0.20);
    }

    #[test]
    fn only_a_cloud_sheet_advances_and_a_held_clock_reproduces_it() {
        use xivsim_xivformats::envb::{WindKey, WindLayer};
        let wind = Some(WindKey { time: 0., layers: [
            WindLayer { azimuth: -std::f32::consts::FRAC_PI_2, elevation: 0., speed: 30. },
            WindLayer::default(),
        ] });
        let band = dsr_entry_1();
        assert_eq!(sheet_scroll(&band, wind, 8.), [0.; 2]);
        let sheet = EnvCloud { alt: 6, ..band };
        assert_eq!(sheet_scroll(&sheet, None, 8.), [0.; 2]);
        let uv = sheet_scroll(&sheet, wind, 8.);
        assert!((uv[0] - 0.9936).abs() < 1e-6);
        assert_eq!(uv, sheet_scroll(&sheet, wind, 8.));
        assert_ne!(uv, sheet_scroll(&sheet, wind, 9.));
    }

    #[test]
    fn azimuth_is_a_turn_fraction() {
        assert_eq!(azimuth([0.0, 1.0, 0.0]), 0.0);
        let t = azimuth([-1.0, 0.0, -1.0]);
        assert!((0.0..1.0).contains(&t));
    }
}
