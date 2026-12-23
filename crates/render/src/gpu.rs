//! Render-world side: GPU resources, pipelines and the four passes that replace Bevy's tone map on a
//! [`crate::GamePostCamera`]:
//!
//! `main_transparent_pass_3d` -> **encode** (scene -> stored gamma-2 domain) -> **vfx** (Apricot layers 7..0, blended
//! into that target, scene depth read-only) -> **adapt** (luminance measure + AdaptLum, compute) -> **tonemap** (the
//! game's G(L) curve, display value) -> UI -> `upscaling` (copy to the sRGB swapchain).
//!
//! Order source: unit constbuf/post_chain_order_and_effect_brightness.md section 2 (effects 7..0 before the bloom chain
//! key 0xcdffffff and the tone map). Bevy wiring: every pass is a system of the `Core3d` schedule ordered against the
//! system FUNCTIONS (`.after(main_transparent_pass_3d).before(tonemapping)`), see docs/tech/bevy-0.20-notes.md section 4
//! (weak set ordering).

use crate::frame::{BlendClass, Cull, DrawCmd, FramePacket, GeomRef, LayerBinding, PipelineKey, SamplerKey, Vertex, VfxWorldId};
use crate::GamePostCamera;
use bevy::{
    asset::load_embedded_asset,
    core_pipeline::core_3d::CORE_3D_DEPTH_FORMAT,
    mesh::VertexBufferLayout,
    platform::collections::HashMap,
    prelude::*,
    render::{
        diagnostic::RecordDiagnostics,
        render_resource::{
            binding_types::{
                sampler, storage_buffer_read_only_sized, storage_buffer_sized, texture_2d, texture_3d, texture_depth_2d,
                uniform_buffer_sized,
            },
            AddressMode, BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries,
            BlendComponent, BlendFactor, BlendOperation, BlendState, Buffer, BufferDescriptor, BufferId, BufferUsages,
            CachedComputePipelineId, CachedRenderPipelineId, ColorTargetState, ColorWrites, CompareFunction,
            ComputePassDescriptor, ComputePipelineDescriptor, DepthStencilState, Extent3d, Face, FilterMode,
            FragmentState, FrontFace, IndexFormat, LoadOp, MipmapFilterMode, Operations, PipelineCache,
            PrimitiveState, PrimitiveTopology, RenderPassColorAttachment, RenderPassDepthStencilAttachment,
            RenderPassDescriptor, RenderPipeline, RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor,
            ShaderStages, StoreOp, TextureDataOrder, TextureDescriptor, TextureDimension, TextureFormat,
            TextureSampleType, TextureUsages, TextureView, TextureViewDescriptor, TextureViewId, VertexAttribute,
            VertexFormat, VertexState, VertexStepMode,
        },
        renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery},
        view::{ExtractedView, ViewDepthStencilTexture, ViewTarget},
    },
    shader::{Shader, ShaderDefVal},
};
use bytemuck::{Pod, Zeroable};
use std::num::NonZeroU64;

/// `View` of vfx.wgsl (std140: 2 x mat4 + 2 x vec4 = 160 bytes).
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct ViewUniform {
    clip_from_engine: [f32; 16],
    engine_from_clip: [f32; 16],
    eye: [f32; 4],
    misc: [f32; 4],
}

/// `Post` of post.wgsl (96 bytes).
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct PostUniform {
    env_a: [f32; 4],
    env_b: [f32; 4],
    size: [u32; 4],
    extra: [f32; 4],
    /// ENVB kind 10 colour filter words (LUT p1, Sat, Fade, Contrast), `EnvTone::filter`
    filter: [f32; 4],
    /// Tint stage of the same filter (colour rgb, strength), `EnvTone::tint`
    tint: [f32; 4],
}

/// `Sky` of sky.wgsl: world_from_clip, eye, cSkyParam c21..c25 and cSunParam c0..c4 (240 bytes).
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct SkyUniform {
    world_from_clip: [f32; 16],
    eye: [f32; 4],
    c: [[f32; 4]; 5],
    sun: [[f32; 4]; 5],
}

/// The packet being rendered and whether its geometry still needs uploading.
/// Keep the upload pending while there is no camera or render device.
#[derive(Resource, Default)]
pub struct CurrentPacket(pub FramePacket, pub(crate) bool);

struct GpuTexture {
    view: TextureView,
}

struct GpuModel {
    vertices: Buffer,
    indices: Buffer,
}

/// Ids of the resources a view / post bind group binds: draws, view, post, adapt and partial buffers, scene depth copy and level prepass.
type GroupsKey = (BufferId, BufferId, BufferId, BufferId, BufferId, TextureViewId, TextureViewId, TextureViewId);

/// Everything the passes need, created once and grown on demand.
#[derive(Resource)]
pub struct VfxGpu {
    vfx_shader: Handle<Shader>,
    post_shader: Handle<Shader>,
    sky_shader: Handle<Shader>,
    view_layout: BindGroupLayoutDescriptor,
    tex_layout: BindGroupLayoutDescriptor,
    post_layout: BindGroupLayoutDescriptor,
    sky_layout: BindGroupLayoutDescriptor,
    vfx_pipelines: HashMap<(PipelineKey, TextureFormat), CachedRenderPipelineId>,
    encode_pipeline: HashMap<TextureFormat, CachedRenderPipelineId>,
    sky_pipeline: HashMap<TextureFormat, CachedRenderPipelineId>,
    tonemap_pipeline: HashMap<TextureFormat, CachedRenderPipelineId>,
    measure_pipeline: Option<CachedComputePipelineId>,
    adapt_pipeline: Option<CachedComputePipelineId>,
    world_id: VfxWorldId,
    textures: HashMap<u32, GpuTexture>,
    white: Option<GpuTexture>,
    samplers: HashMap<SamplerKey, Sampler>,
    tex_bind_groups: HashMap<[LayerBinding; 6], BindGroup>,
    models: HashMap<u32, GpuModel>,
    vertex_buffer: Option<(Buffer, u64)>,
    index_buffer: Option<(Buffer, u64)>,
    draw_buffer: Option<(Buffer, u64)>,
    view_buffer: Option<Buffer>,
    post_buffer: Option<Buffer>,
    adapt_buffer: Option<Buffer>,
    partial_buffer: Option<(Buffer, u64)>,
    view_bind_group: Option<BindGroup>,
    /// Identity (buffer / view ids) the view bind group and `post_groups` were built from: both are kept from one frame
    /// to the next while it is unchanged (a bind group costs a JS call and a descriptor per frame on the web).
    groups_key: Option<GroupsKey>,
    /// Post bind groups by source view (the target's two ping-pong views, the main view), valid for `groups_key`.
    post_groups: HashMap<TextureViewId, BindGroup>,
    pub(crate) depth_copy: Option<(bevy::render::render_resource::Texture, TextureView, (u32, u32))>,
    /// sky volumes by weather id (None: the file did not parse / is not an uploadable volume), with their (w, h, d)
    sky_textures: HashMap<u32, Option<(bevy::render::render_resource::Texture, TextureView, (u32, u32, u32))>>,
    sky_buffer: Option<Buffer>,
    sky_sampler: Option<Sampler>,
    /// the sky bind group of this frame (None: no sky to draw)
    sky_bind_group: Option<(u32, BindGroup)>,
    flare_shader: Handle<Shader>,
    flare_layout: BindGroupLayoutDescriptor,
    flare_pipeline: HashMap<TextureFormat, CachedRenderPipelineId>,
    flare_buffer: Option<Buffer>,
    flare_group: Option<BindGroup>,
    flare_visible: bool,
    /// Measure grid of the current frame (groups x, y).
    groups: (u32, u32),
    /// Diagnostics: draws skipped because their pipeline was still compiling.
    pub skipped: u32,
    /// Consecutive frames with no pipeline of ANY kind (the scene's mesh pipelines included) waiting to compile.
    /// Readiness waits for it: DX12 with FXC compiles Bevy's PBR pipeline for seconds after start, so an effect clock
    /// started on the effect pipelines alone drew over an empty stage (backend parity, 09 render-vfx-fix).
    idle_frames: u32,
}

/// Frames of an empty compile queue before the stage counts as ready: a pipeline queued during this frame's `Queue`
/// only reaches `waiting_pipelines` in the next `Render` set, and a mesh is specialised a frame after its assets.
const IDLE_FRAMES_READY: u32 = 3;

pub fn init_gpu(mut commands: Commands, asset_server: Res<AssetServer>) {
    let view_layout = BindGroupLayoutDescriptor::new(
        "xivsim_vfx_view_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::VERTEX | ShaderStages::FRAGMENT,
            (
                uniform_buffer_sized(false, NonZeroU64::new(size_of::<ViewUniform>() as u64)),
                storage_buffer_read_only_sized(false, None),
                storage_buffer_read_only_sized(false, NonZeroU64::new(16)),
                texture_depth_2d(),
                texture_depth_2d(),
                texture_depth_2d(),
            ),
        ),
    );
    let f = TextureSampleType::Float { filterable: true };
    let tex_layout = BindGroupLayoutDescriptor::new(
        "xivsim_vfx_tex_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(f),
                sampler(SamplerBindingType::Filtering),
                texture_2d(f),
                sampler(SamplerBindingType::Filtering),
                texture_2d(f),
                sampler(SamplerBindingType::Filtering),
                texture_2d(f),
                sampler(SamplerBindingType::Filtering),
                // TD distortion slot
                texture_2d(f),
                sampler(SamplerBindingType::Filtering),
                // TP colour and opacity ramp
                texture_2d(f),
                sampler(SamplerBindingType::Filtering),
            ),
        ),
    );
    let post_layout = BindGroupLayoutDescriptor::new(
        "xivsim_post_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT | ShaderStages::COMPUTE,
            (
                uniform_buffer_sized(false, NonZeroU64::new(size_of::<PostUniform>() as u64)),
                texture_2d(TextureSampleType::Float { filterable: false }),
                storage_buffer_sized(false, NonZeroU64::new(16)),
                storage_buffer_sized(false, None),
            ),
        ),
    );
    let sky_layout = BindGroupLayoutDescriptor::new(
        "xivsim_sky_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                uniform_buffer_sized(false, NonZeroU64::new(size_of::<SkyUniform>() as u64)),
                texture_3d(f),
                sampler(SamplerBindingType::Filtering),
            ),
        ),
    );
    commands.insert_resource(VfxGpu {
        vfx_shader: load_embedded_asset!(asset_server.as_ref(), "vfx.wgsl"),
        post_shader: load_embedded_asset!(asset_server.as_ref(), "post.wgsl"),
        sky_shader: load_embedded_asset!(asset_server.as_ref(), "sky.wgsl"),
        flare_shader: load_embedded_asset!(asset_server.as_ref(), "sky/flare.wgsl"),
        flare_layout: BindGroupLayoutDescriptor::new(
            "xivsim_flare_layout",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::VERTEX,
                (uniform_buffer_sized(false, NonZeroU64::new(size_of::<FlareUniform>() as u64)), texture_depth_2d()),
            ),
        ),
        flare_pipeline: HashMap::default(),
        flare_buffer: None,
        flare_group: None,
        flare_visible: false,
        view_layout,
        tex_layout,
        post_layout,
        sky_layout,
        vfx_pipelines: HashMap::default(),
        encode_pipeline: HashMap::default(),
        sky_pipeline: HashMap::default(),
        tonemap_pipeline: HashMap::default(),
        measure_pipeline: None,
        adapt_pipeline: None,
        world_id: VfxWorldId::default(),
        textures: HashMap::default(),
        white: None,
        samplers: HashMap::default(),
        tex_bind_groups: HashMap::default(),
        models: HashMap::default(),
        vertex_buffer: None,
        index_buffer: None,
        draw_buffer: None,
        view_buffer: None,
        post_buffer: None,
        adapt_buffer: None,
        partial_buffer: None,
        view_bind_group: None,
        groups_key: None,
        post_groups: HashMap::default(),
        depth_copy: None,
        sky_textures: HashMap::default(),
        sky_buffer: None,
        sky_sampler: None,
        sky_bind_group: None,
        groups: (0, 0),
        skipped: 0,
        idle_frames: 0,
    });
}

/// Hardware blend state of a class (unit renderstate/rmt_blend_depth_table.md section 3; alpha rows with bUSC = 0 and
/// ext = 1, the DEDUCED value of reverse33 Q1 1.2).
fn blend_state(b: BlendClass) -> Option<BlendState> {
    use BlendFactor as F;
    let c = |src, dst, operation| BlendComponent { src_factor: src, dst_factor: dst, operation };
    let keep_alpha = c(F::Zero, F::One, BlendOperation::Add);
    let over_alpha = c(F::One, F::OneMinusSrcAlpha, BlendOperation::Add);
    Some(match b {
        BlendClass::Blend => BlendState { color: c(F::SrcAlpha, F::OneMinusSrcAlpha, BlendOperation::Add), alpha: over_alpha },
        BlendClass::Multiply => BlendState { color: c(F::Zero, F::Src, BlendOperation::Add), alpha: over_alpha },
        BlendClass::Add => BlendState { color: c(F::SrcAlpha, F::One, BlendOperation::Add), alpha: keep_alpha },
        BlendClass::Subtract => BlendState { color: c(F::SrcAlpha, F::One, BlendOperation::ReverseSubtract), alpha: over_alpha },
        BlendClass::Screen => BlendState { color: c(F::One, F::OneMinusSrc, BlendOperation::Add), alpha: keep_alpha },
        BlendClass::Reverse => BlendState { color: c(F::OneMinusDst, F::Zero, BlendOperation::Add), alpha: over_alpha },
        BlendClass::Min => BlendState { color: c(F::One, F::One, BlendOperation::Min), alpha: over_alpha },
        BlendClass::Max => BlendState { color: c(F::One, F::One, BlendOperation::Max), alpha: over_alpha },
        BlendClass::Opacity => return None,
        BlendClass::Default => BlendState { color: c(F::SrcAlpha, F::OneMinusSrcAlpha, BlendOperation::Add), alpha: keep_alpha },
    })
}

fn vfx_descriptor(gpu: &VfxGpu, key: PipelineKey, format: TextureFormat) -> RenderPipelineDescriptor {
    // Bevy 0.20 passes plain WGSL through without a preprocessor: the decal variant is a second entry point.
    let defs: Vec<ShaderDefVal> = Vec::new();
    let fs_entry = if key.decal { "fragment_decal" } else { "fragment" };
    RenderPipelineDescriptor {
        label: Some("xivsim_vfx".into()),
        layout: vec![gpu.view_layout.clone(), gpu.tex_layout.clone()],
        vertex: VertexState {
            shader: gpu.vfx_shader.clone(),
            shader_defs: defs.clone(),
            entry_point: Some("vertex".into()),
            // Only interpolate the texture coordinates this variant samples.
            // A decal reconstructs all of its coordinates in fragment_decal.
            constants: vec![
                ("LAYERS".into(), if key.decal { 0.0 } else { f64::from(key.layers.min(4)) }),
                ("HAS_TD".into(), if key.td && !key.decal { 1.0 } else { 0.0 }),
            ],
            buffers: vec![VertexBufferLayout {
                array_stride: size_of::<Vertex>() as u64,
                step_mode: VertexStepMode::Vertex,
                attributes: vec![
                    VertexAttribute { format: VertexFormat::Float32x3, offset: 0, shader_location: 0 },
                    VertexAttribute { format: VertexFormat::Float32x3, offset: 12, shader_location: 1 },
                    VertexAttribute { format: VertexFormat::Float32x2, offset: 24, shader_location: 2 },
                    VertexAttribute { format: VertexFormat::Float32x4, offset: 32, shader_location: 3 },
                    // Model UV sets 2..4 (f16 pairs): (uv2, uv3), uv4
                    VertexAttribute { format: VertexFormat::Float16x4, offset: 48, shader_location: 4 },
                    VertexAttribute { format: VertexFormat::Float16x2, offset: 56, shader_location: 5 },
                    VertexAttribute { format: VertexFormat::Uint32, offset: 60, shader_location: 6 },
                ],
            }],
            ..default()
        },
        primitive: PrimitiveState {
            topology: if key.lines { PrimitiveTopology::LineList } else { PrimitiveTopology::TriangleList },
            // Front = clockwise as seen on screen: the side the right-hand cross product of the stored triangle points
            // to (Godot strict POLARITY rule, xiv_vfx_shaders.gd:534-541: 78 of 85 closed TEA meshes with CulT 1 / 3
            // have outward normals by that rule and must be seen from outside). See 09-implementation-notes
            // "render-vfx" for the conflict with FrontCounterClockwise = TRUE of the RMT unit.
            front_face: FrontFace::Cw,
            cull_mode: match key.cull {
                Cull::None => None,
                Cull::Back => Some(Face::Back),
                Cull::Front => Some(Face::Front),
            },
            ..default()
        },
        // Depth (rmt_blend_depth_table section 5): DsDt = pass if closer or equal (reverse-Z here: GreaterEqual),
        // DsDw = write; DsDt 0 = ALWAYS. The attachment is read-only unless some draw writes (see vfx_pass).
        depth_stencil: Some(DepthStencilState {
            format: CORE_3D_DEPTH_FORMAT,
            depth_write_enabled: Some(key.depth_write),
            depth_compare: Some(if key.depth_test { CompareFunction::GreaterEqual } else { CompareFunction::Always }),
            stencil: default(),
            bias: default(),
        }),
        fragment: Some(FragmentState {
            shader: gpu.vfx_shader.clone(),
            shader_defs: defs,
            entry_point: Some(fs_entry.into()),
            targets: vec![Some(ColorTargetState { format, blend: blend_state(key.blend), write_mask: ColorWrites::ALL })],
            // `override LAYERS` / `HAS_TD` of vfx.wgsl: the texture reads the draw makes, folded at pipeline creation
            constants: vec![
                ("LAYERS".into(), f64::from(key.layers.min(4))),
                ("HAS_TD".into(), if key.td { 1.0 } else { 0.0 }),
                ("HAS_TP".into(), if key.tp { 1.0 } else { 0.0 }),
                ("OWNER_LIGHT".into(), if key.owner_light { 1.0 } else { 0.0 }),
            ],
            ..default()
        }),
        ..default()
    }
}

fn sky_descriptor(gpu: &VfxGpu, format: TextureFormat) -> RenderPipelineDescriptor {
    RenderPipelineDescriptor {
        label: Some("xivsim_sky".into()),
        layout: vec![gpu.sky_layout.clone()],
        vertex: VertexState { shader: gpu.sky_shader.clone(), entry_point: Some("fullscreen".into()), ..default() },
        depth_stencil: Some(DepthStencilState {
            format: CORE_3D_DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(CompareFunction::Equal),
            stencil: default(),
            bias: default(),
        }),
        fragment: Some(FragmentState {
            shader: gpu.sky_shader.clone(),
            entry_point: Some("background".into()),
            targets: vec![Some(ColorTargetState { format, blend: None, write_mask: ColorWrites::ALL })],
            ..default()
        }),
        ..default()
    }
}

/// c0..c3 and the depth crop of sky/flare.wgsl.
type FlareUniform = [[f32; 4]; 5];

fn flare_descriptor(gpu: &VfxGpu, format: TextureFormat) -> RenderPipelineDescriptor {
    // Ghost RGB already includes visibility and the circular mask. Preserve the scene alpha.
    let add = BlendComponent { src_factor: BlendFactor::One, dst_factor: BlendFactor::One, operation: BlendOperation::Add };
    RenderPipelineDescriptor {
        label: Some("xivsim_flare".into()),
        layout: vec![gpu.flare_layout.clone()],
        vertex: VertexState { shader: gpu.flare_shader.clone(), entry_point: Some("flare_vs".into()), ..default() },
        primitive: PrimitiveState { topology: PrimitiveTopology::TriangleStrip, cull_mode: None, ..default() },
        fragment: Some(FragmentState {
            shader: gpu.flare_shader.clone(),
            entry_point: Some("flare_fs".into()),
            targets: vec![Some(ColorTargetState {
                format,
                blend: Some(BlendState { color: add, alpha: add }),
                write_mask: ColorWrites::COLOR,
            })],
            ..default()
        }),
        ..default()
    }
}

fn post_descriptor(gpu: &VfxGpu, entry: &'static str, format: TextureFormat) -> RenderPipelineDescriptor {
    let layout = vec![gpu.post_layout.clone()];
    RenderPipelineDescriptor {
        label: Some(format!("xivsim_post_{entry}").into()),
        layout,
        vertex: VertexState { shader: gpu.post_shader.clone(), entry_point: Some("fullscreen".into()), ..default() },
        fragment: Some(FragmentState {
            shader: gpu.post_shader.clone(),
            entry_point: Some(entry.into()),
            targets: vec![Some(ColorTargetState { format, blend: None, write_mask: ColorWrites::ALL })],
            ..default()
        }),
        ..default()
    }
}

fn sampler_for(device: &RenderDevice, k: SamplerKey) -> Sampler {
    let addr = |b: u8| match b {
        1 | 3 => AddressMode::ClampToEdge,
        2 => AddressMode::MirrorRepeat,
        _ => AddressMode::Repeat,
    };
    // TFT (apricot_top15_fields.md reverse-10, xiv_vfx_shaders.gd:387-399): 0 = MIN_MAG_POINT_MIP_LINEAR,
    // 1 = MIN_MAG_MIP_LINEAR, 2..4 = ANISOTROPIC with MaxAnisotropy 4 / 8 / 16.
    let (filter, aniso) = match k.tft {
        0 => (FilterMode::Nearest, 1),
        2 => (FilterMode::Linear, 4),
        3 => (FilterMode::Linear, 8),
        4 => (FilterMode::Linear, 16),
        _ => (FilterMode::Linear, 1),
    };
    device.create_sampler(&SamplerDescriptor {
        label: Some("xivsim_vfx_sampler"),
        address_mode_u: addr(k.border_u),
        address_mode_v: addr(k.border_v),
        mag_filter: filter,
        min_filter: filter,
        mipmap_filter: MipmapFilterMode::Linear,
        anisotropy_clamp: aniso,
        ..default()
    })
}

fn grow(device: &RenderDevice, slot: &mut Option<(Buffer, u64)>, need: u64, usage: BufferUsages, label: &'static str) {
    let need = need.max(256);
    if slot.as_ref().map(|(_, cap)| *cap < need).unwrap_or(true) {
        let cap = need.next_power_of_two();
        *slot = Some((device.create_buffer(&BufferDescriptor { label: Some(label), size: cap, usage, mapped_at_creation: false }), cap));
    }
}

/// Uploads, pipelines, buffers and the view bind group (Render / Prepare).
#[allow(clippy::too_many_arguments)]
pub fn prepare_gpu(
    gpu: Option<ResMut<VfxGpu>>,
    mut packet: ResMut<CurrentPacket>,
    pipeline_cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    views: Query<(&ExtractedView, &ViewTarget, &ViewDepthStencilTexture, Option<&bevy::core_pipeline::prepass::ViewPrepassTextures>), With<GamePostCamera>>,
    water: Option<Res<crate::bg::water::WaterActive>>,
    opaque: Option<Res<crate::bg::depth::SceneDepth>>,
    images: Res<bevy::render::render_asset::RenderAssets<bevy::render::texture::GpuImage>>,
    ready: Res<crate::PipelinesReady>,
) {
    let Some(mut gpu) = gpu else { return };
    let gpu = gpu.as_mut();
    let CurrentPacket(packet, upload) = &mut *packet;

    if gpu.world_id != packet.world_id {
        gpu.world_id = packet.world_id;
        gpu.idle_frames = 0;
        gpu.tex_bind_groups.clear();
        gpu.textures.clear();
        gpu.models.clear();
    }

    if gpu.white.is_none() {
        let t = device.create_texture_with_data(
            &queue,
            &TextureDescriptor {
                label: Some("xivsim_vfx_white"),
                size: Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8Unorm,
                usage: TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            TextureDataOrder::LayerMajor,
            &[255, 255, 255, 255],
        );
        gpu.white = Some(GpuTexture { view: t.create_view(&TextureViewDescriptor::default()) });
    }
    for up in packet.texture_uploads.drain(..) {
        let data: Vec<u8> = up.mips.concat();
        let t = device.create_texture_with_data(
            &queue,
            &TextureDescriptor {
                label: Some("xivsim_vfx_texture"),
                size: Extent3d { width: up.width, height: up.height, depth_or_array_layers: 1 },
                mip_level_count: up.mips.len() as u32,
                sample_count: 1,
                dimension: TextureDimension::D2,
                // raw stored values (no sRGB decode): the game blends texel numbers as they are
                format: TextureFormat::Rgba8Unorm,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            },
            TextureDataOrder::LayerMajor,
            &data,
        );
        gpu.textures.insert(up.id, GpuTexture { view: t.create_view(&TextureViewDescriptor::default()) });
    }
    for up in packet.model_uploads.drain(..) {
        use bevy::render::render_resource::BufferInitDescriptor;
        crate::vfx_probe::model_uploaded(&up);
        let vertices = device.create_buffer_with_data(&BufferInitDescriptor {
            label: Some("xivsim_vfx_model_vertices"),
            contents: bytemuck::cast_slice(&up.vertices),
            usage: BufferUsages::VERTEX,
        });
        let indices = device.create_buffer_with_data(&BufferInitDescriptor {
            label: Some("xivsim_vfx_model_indices"),
            contents: bytemuck::cast_slice(&up.indices),
            usage: BufferUsages::INDEX,
        });
        gpu.models.insert(up.id, GpuModel { vertices, indices });
    }

    for (view, target, depth, prepass) in &views {
        let format = target.main_texture_format();
        for key in packet.warm_keys.iter().copied().chain(packet.cmds.iter().flat_map(|c| [c.key.generic(), c.key])) {
            if !gpu.vfx_pipelines.contains_key(&(key, format)) {
                let id = pipeline_cache.queue_render_pipeline(vfx_descriptor(gpu, key, format));
                gpu.vfx_pipelines.insert((key, format), id);
            }
        }
        if !gpu.encode_pipeline.contains_key(&format) {
            let id = pipeline_cache.queue_render_pipeline(post_descriptor(gpu, "encode", format));
            gpu.encode_pipeline.insert(format, id);
            let id = pipeline_cache.queue_render_pipeline(post_descriptor(gpu, "tonemap", format));
            gpu.tonemap_pipeline.insert(format, id);
        }
        if packet.sky.is_some() && !gpu.sky_pipeline.contains_key(&format) {
            let id = pipeline_cache.queue_render_pipeline(sky_descriptor(gpu, format));
            gpu.sky_pipeline.insert(format, id);
        }
        if gpu.measure_pipeline.is_none() {
            for (entry, slot) in [("measure", 0), ("adapt_step", 1)] {
                let id = pipeline_cache.queue_compute_pipeline(ComputePipelineDescriptor {
                    label: Some(format!("xivsim_post_{entry}").into()),
                    layout: vec![gpu.post_layout.clone()],
                    shader: gpu.post_shader.clone(),
                    entry_point: Some(entry.into()),
                    ..default()
                });
                if slot == 0 {
                    gpu.measure_pipeline = Some(id);
                } else {
                    gpu.adapt_pipeline = Some(id);
                }
            }
        }
        let vfx_ready = packet
            .warm_keys
            .iter()
            .all(|k| gpu.vfx_pipelines.get(&(*k, format)).and_then(|id| pipeline_cache.get_render_pipeline(*id)).is_some());
        let post_ready = [gpu.encode_pipeline.get(&format), gpu.tonemap_pipeline.get(&format)]
            .iter()
            .all(|id| id.and_then(|id| pipeline_cache.get_render_pipeline(*id)).is_some())
            && [gpu.measure_pipeline, gpu.adapt_pipeline].iter().all(|id| id.and_then(|id| pipeline_cache.get_compute_pipeline(id)).is_some())
            && (packet.sky.is_none() || gpu.sky_pipeline.get(&format).and_then(|id| pipeline_cache.get_render_pipeline(*id)).is_some());
        let waiting = pipeline_cache.waiting_pipelines().count();
        if waiting == 0 {
            gpu.idle_frames = gpu.idle_frames.saturating_add(1);
        } else {
            gpu.idle_frames = 0;
        }
        let stage_ready = gpu.idle_frames >= IDLE_FRAMES_READY;
        ready.publish(packet.world_id, (!(vfx_ready && post_ready && stage_ready)).then_some(waiting));

        // Geometry is immutable between extractions, including during pause.
        // View, adaptation, target and post-process bindings still update below.
        let write = *upload || gpu.vertex_buffer.is_none() || gpu.index_buffer.is_none() || gpu.draw_buffer.is_none();
        let vbytes = (packet.vertices.len() * size_of::<Vertex>()) as u64;
        grow(&device, &mut gpu.vertex_buffer, vbytes, BufferUsages::VERTEX | BufferUsages::COPY_DST, "xivsim_vfx_vertices");
        if write && vbytes > 0 {
            queue.write_buffer(&gpu.vertex_buffer.as_ref().unwrap().0, 0, bytemuck::cast_slice(&packet.vertices));
        }
        let ibytes = (packet.indices.len() * 4) as u64;
        grow(&device, &mut gpu.index_buffer, ibytes, BufferUsages::INDEX | BufferUsages::COPY_DST, "xivsim_vfx_indices");
        if write && ibytes > 0 {
            queue.write_buffer(&gpu.index_buffer.as_ref().unwrap().0, 0, bytemuck::cast_slice(&packet.indices));
        }
        let dbytes = (packet.draws.len() * size_of::<crate::frame::GpuDraw>()) as u64;
        let old_draw = gpu.draw_buffer.as_ref().map(|b| b.1);
        grow(&device, &mut gpu.draw_buffer, dbytes, BufferUsages::STORAGE | BufferUsages::COPY_DST, "xivsim_vfx_draws");
        if write && dbytes > 0 {
            queue.write_buffer(&gpu.draw_buffer.as_ref().unwrap().0, 0, bytemuck::cast_slice(&packet.draws));
        }
        *upload = false;
        if gpu.view_buffer.is_none() {
            gpu.view_buffer = Some(device.create_buffer(&BufferDescriptor {
                label: Some("xivsim_vfx_view"),
                size: size_of::<ViewUniform>() as u64,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            gpu.post_buffer = Some(device.create_buffer(&BufferDescriptor {
                label: Some("xivsim_post"),
                size: size_of::<PostUniform>() as u64,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            gpu.adapt_buffer = Some(device.create_buffer(&BufferDescriptor {
                label: Some("xivsim_adapt"),
                size: 16,
                usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            // A = 1, not yet valid
            queue.write_buffer(gpu.adapt_buffer.as_ref().unwrap(), 0, bytemuck::cast_slice(&[1.0f32, 0.0, 0.0, 0.0]));
        }

        // view uniform: engine space -> clip = clip_from_world x mirror(z)
        let world_from_view = view.world_from_view.to_matrix();
        let clip_from_world = view.clip_from_world.unwrap_or(view.clip_from_view * world_from_view.inverse());
        let clip_from_engine = clip_from_world * crate::frame::mirror();
        let eye = view.world_from_view.translation();
        let size = (view.viewport.z.max(1), view.viewport.w.max(1));
        let env = packet.env.unwrap_or_else(|| crate::frame::EnvTone::of(2).unwrap());
        let vu = ViewUniform {
            clip_from_engine: clip_from_engine.to_cols_array(),
            engine_from_clip: clip_from_engine.inverse().to_cols_array(),
            eye: [eye.x, eye.y, -eye.z, 1.0],
            // w = near plane of the reverse-Z infinite projection (`clip_from_view.w_axis.z`, the clip z of every point):
            // the depth offset of the particles is a view-space distance, it needs the projection to be written as a clip z
            misc: [size.0 as f32, size.1 as f32, env.k[5], view.clip_from_view.w_axis.z],
        };
        queue.write_buffer(gpu.view_buffer.as_ref().unwrap(), 0, bytemuck::bytes_of(&vu));
        crate::vfx_probe::frame(packet, clip_from_engine, size);
        let groups = (size.0.div_ceil(32), size.1.div_ceil(32));
        gpu.groups = groups;
        let pu = PostUniform {
            env_a: [env.k[0], env.k[1] * env.k[1], env.k[2], env.k[3]],
            // cCommonTexParam.y = 1 (post_chain_bloom_parts section 4)
            env_b: [env.k[4], env.k[5], 1.0, packet.dt],
            size: [size.0, size.1, groups.0, groups.1],
            extra: [packet.force_adapt, 0.0, 0.0, 0.0],
            filter: env.filter,
            tint: env.tint,
        };
        queue.write_buffer(gpu.post_buffer.as_ref().unwrap(), 0, bytemuck::bytes_of(&pu));
        let need = u64::from(groups.0 * groups.1) * 8;
        grow(&device, &mut gpu.partial_buffer, need, BufferUsages::STORAGE, "xivsim_adapt_partial");

        // Copy of the scene depth that the decal / soft-particle shaders sample (the attachment itself stays free to be
        // written by DsDw = 1 draws: wgpu forbids sampling a texture that is a writable attachment of the same pass).
        let dsize = depth.texture().size();
        if gpu.depth_copy.as_ref().map(|(_, _, s)| *s != (dsize.width, dsize.height)).unwrap_or(true) {
            let t = device.create_texture(&TextureDescriptor {
                label: Some("xivsim_scene_depth_copy"),
                size: Extent3d { width: dsize.width, height: dsize.height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: CORE_3D_DEPTH_FORMAT,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let v = t.create_view(&TextureViewDescriptor::default());
            gpu.depth_copy = Some((t, v, (dsize.width, dsize.height)));
            gpu.flare_group = None;
        }

        // view bind group: rebuilt only when a buffer it binds (the draw buffer may have grown) or the depth copy was replaced
        let _ = old_draw;
        // BgMaterial participates in the depth prepass, XivMaterial only in the main pass.
        // Without a prepass (e.g. diagnostic override), retain the scene-only projection.
        let scene_depth = &gpu.depth_copy.as_ref().unwrap().1;
        let level_depth = prepass.and_then(|p| p.depth_only_view()).unwrap_or(scene_depth);
        // The water material already requires a copy made before transparent geometry.
        let opaque_depth = opaque.as_ref()
            .filter(|_| water.as_ref().is_some_and(|w| w.0))
            .and_then(|d| images.get(&d.image))
            .filter(|img| img.texture.size() == dsize)
            .map_or(scene_depth, |img| &img.texture_view);
        let key: GroupsKey = (
            gpu.view_buffer.as_ref().unwrap().id(),
            gpu.draw_buffer.as_ref().unwrap().0.id(),
            gpu.adapt_buffer.as_ref().unwrap().id(),
            gpu.post_buffer.as_ref().unwrap().id(),
            gpu.partial_buffer.as_ref().unwrap().0.id(),
            scene_depth.id(),
            level_depth.id(),
            opaque_depth.id(),
        );
        if gpu.groups_key != Some(key) || gpu.view_bind_group.is_none() {
            let layout = pipeline_cache.get_bind_group_layout(&gpu.view_layout);
            gpu.view_bind_group = Some(device.create_bind_group(
                "xivsim_vfx_view_bind_group",
                &layout,
                &BindGroupEntries::sequential((
                    gpu.view_buffer.as_ref().unwrap().as_entire_binding(),
                    gpu.draw_buffer.as_ref().unwrap().0.as_entire_binding(),
                    gpu.adapt_buffer.as_ref().unwrap().as_entire_binding(),
                    scene_depth,
                    level_depth,
                    opaque_depth,
                )),
            ));
            gpu.post_groups.clear();
            gpu.groups_key = Some(key);
        }

        // sky behind the level: volume texture, cSkyParam (sky.rs `sky_params`), bind group for the far plane
        if gpu.sky_bind_group.as_ref().map(|(id, _)| *id) != packet.sky.as_ref().map(|s| s.src.id) {
            gpu.sky_bind_group = None;
        }
        gpu.flare_visible = false;
        if let Some(sky) = &packet.sky {
            if !gpu.sky_textures.contains_key(&sky.src.id) {
                let up = xivsim_xivformats::tex::TexFile::parse(&sky.src.bytes)
                    .map_err(|e| e.to_string())
                    .and_then(|t| crate::sky::sky_volume_texture(&device, &queue, &t).map(|g| (g, (t.width(), t.height(), t.depth()))));
                if let Err(e) = &up {
                    warn!("XIVSIM_SKY volume {}: {e}", sky.src.id);
                }
                let up = up.ok().map(|(t, dims)| {
                    let v = t.create_view(&TextureViewDescriptor::default());
                    (t, v, dims)
                });
                gpu.sky_textures.insert(sky.src.id, up);
            }
            if gpu.sky_sampler.is_none() {
                // Sky.shcd's sampler state is set by the CPU (not read): linear, clamped to the edge texels (the constants of
                // cSkyParam put the extreme coordinates on the centres of the extreme texels)
                gpu.sky_sampler = Some(device.create_sampler(&SamplerDescriptor {
                    label: Some("xivsim_sky_sampler"),
                    address_mode_u: AddressMode::ClampToEdge,
                    address_mode_v: AddressMode::ClampToEdge,
                    address_mode_w: AddressMode::ClampToEdge,
                    mag_filter: FilterMode::Linear,
                    min_filter: FilterMode::Linear,
                    mipmap_filter: MipmapFilterMode::Linear,
                    ..default()
                }));
                gpu.sky_buffer = Some(device.create_buffer(&BufferDescriptor {
                    label: Some("xivsim_sky"),
                    size: size_of::<SkyUniform>() as u64,
                    usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
            if let (Some(Some((_, tv, dims))), Some(smp), Some(buf)) = (gpu.sky_textures.get(&sky.src.id), gpu.sky_sampler.as_ref(), gpu.sky_buffer.as_ref()) {
                let direction = crate::bg::sun::sky_toward(sky.time, sky.tilt);
                let c = crate::sky::sky_params(sky.src.id, sky.time, *dims, direction, sky.mix);
                let visibility = packet.env.and_then(|e| e.fog).map_or(0.0, |f| f.v[9]);
                let sun = crate::sky::solar::project(direction, visibility, clip_from_world, view.clip_from_view);
                let su = SkyUniform { world_from_clip: clip_from_world.inverse().to_cols_array(), eye: [eye.x, eye.y, eye.z, 1.0], c, sun };
                queue.write_buffer(buf, 0, bytemuck::bytes_of(&su));
                if gpu.sky_bind_group.is_none() {
                    let layout = pipeline_cache.get_bind_group_layout(&gpu.sky_layout);
                    let group = device.create_bind_group(
                        "xivsim_sky_bind_group",
                        &layout,
                        &BindGroupEntries::sequential((buf.as_entire_binding(), tv, smp)),
                    );
                    gpu.sky_bind_group = Some((sky.src.id, group));
                }
                // First visible frame only: compile and allocate. Keep the group across camera turns.
                if packet.glare && sun[0][0] > 0.0 {
                    let fov = 2.0 * view.clip_from_view.y_axis.y.abs().recip().atan();
                    if let Some(flare) = crate::sky::solar::flare(&sun, direction[1], fov, size) {
                        if !gpu.flare_pipeline.contains_key(&format) {
                            let id = pipeline_cache.queue_render_pipeline(flare_descriptor(gpu, format));
                            gpu.flare_pipeline.insert(format, id);
                        }
                        let buf = gpu.flare_buffer.get_or_insert_with(|| device.create_buffer(&BufferDescriptor {
                            label: Some("xivsim_flare"),
                            size: size_of::<FlareUniform>() as u64,
                            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                            mapped_at_creation: false,
                        }));
                        queue.write_buffer(buf, 0, bytemuck::bytes_of(&flare));
                        if gpu.flare_group.is_none() {
                            let depth = &gpu.depth_copy.as_ref().unwrap().1;
                            gpu.flare_group = Some(device.create_bind_group(
                                "xivsim_flare_bind_group",
                                &pipeline_cache.get_bind_group_layout(&gpu.flare_layout),
                                &BindGroupEntries::sequential((buf.as_entire_binding(), depth)),
                            ));
                        }
                        gpu.flare_visible = true;
                    }
                }
            }
        }

        // A cached group already owns its six samplers. Resolve them only
        // while building a new group. Adjacent particles often share one.
        let tex_layout = pipeline_cache.get_bind_group_layout(&gpu.tex_layout);
        let mut last = None;
        for cmd in &packet.cmds {
            if last.replace(&cmd.layers) == Some(&cmd.layers) || gpu.tex_bind_groups.contains_key(&cmd.layers) {
                continue;
            }
            // A texture known to the world but not uploaded yet (the web build spreads uploads over frames): no bind group, so the
            // draw is skipped this frame. Binding white here would be cached under this key for good (`tex_bind_groups`).
            if cmd.layers.iter().any(|l| l.tex.is_some_and(|id| !gpu.textures.contains_key(&id))) {
                continue;
            }
            for l in &cmd.layers {
                gpu.samplers.entry(l.sampler).or_insert_with(|| sampler_for(&device, l.sampler));
            }
            let white = &gpu.white.as_ref().unwrap().view;
            let tv = |l: &LayerBinding| l.tex.and_then(|id| gpu.textures.get(&id)).map(|t| &t.view).unwrap_or(white);
            let sm = |l: &LayerBinding| &gpu.samplers[&l.sampler];
            let l = &cmd.layers;
            let bg = device.create_bind_group(
                "xivsim_vfx_textures",
                &tex_layout,
                &BindGroupEntries::sequential((
                    tv(&l[0]),
                    sm(&l[0]),
                    tv(&l[1]),
                    sm(&l[1]),
                    tv(&l[2]),
                    sm(&l[2]),
                    tv(&l[3]),
                    sm(&l[3]),
                    tv(&l[4]),
                    sm(&l[4]),
                    tv(&l[5]),
                    sm(&l[5]),
                )),
            );
            gpu.tex_bind_groups.insert(cmd.layers, bg);
        }
        break; // one game-post camera
    }
}

/// The post bind group reading `src`, kept while the buffers it binds are the ones of `groups_key` (see `prepare_gpu`).
fn post_bind_group(gpu: &mut VfxGpu, cache: &PipelineCache, device: &RenderDevice, src: &TextureView) -> Option<BindGroup> {
    if let Some(bg) = gpu.post_groups.get(&src.id()) {
        return Some(bg.clone());
    }
    let layout = cache.get_bind_group_layout(&gpu.post_layout);
    let bg = device.create_bind_group(
        "xivsim_post_bind_group",
        &layout,
        &BindGroupEntries::sequential((
            gpu.post_buffer.as_ref()?.as_entire_binding(),
            src,
            gpu.adapt_buffer.as_ref()?.as_entire_binding(),
            gpu.partial_buffer.as_ref()?.0.as_entire_binding(),
        )),
    );
    // a resized target brings new views: forget the old ones (their textures stay alive while a group holds them)
    if gpu.post_groups.len() >= 8 {
        gpu.post_groups.clear();
    }
    gpu.post_groups.insert(src.id(), bg.clone());
    Some(bg)
}

fn fullscreen(
    ctx: &mut RenderContext,
    label: &'static str,
    pipeline: &RenderPipeline,
    group: &BindGroup,
    dst: &TextureView,
    flare: Option<(&RenderPipeline, &BindGroup)>,
) {
    let mut pass = ctx.command_encoder().begin_render_pass(&RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(RenderPassColorAttachment {
            view: dst,
            depth_slice: None,
            resolve_target: None,
            ops: Operations { load: LoadOp::Clear(Default::default()), store: StoreOp::Store },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    pass.draw(0..3, 0..1);
    // Same attachment, now in gamma-2. One quad per ghost pair, before the glare source.
    if let Some((pipe, group)) = flare {
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, group, &[]);
        pass.draw(0..4, 0..200);
    }
}

/// Paint only the far plane, before alpha blending. A translucent hair card
/// does not write depth. Adding the sky at encode time therefore added a full
/// sky pixel even at 99% coverage, leaving a bright blue fringe.
pub fn sky_pass(
    view: ViewQuery<(&ViewTarget, &ViewDepthStencilTexture), With<GamePostCamera>>,
    gpu: Option<Res<VfxGpu>>,
    cache: Res<PipelineCache>,
    mut ctx: RenderContext,
) {
    let Some(gpu) = gpu else { return };
    let Some((_, group)) = &gpu.sky_bind_group else { return };
    let (target, depth) = view.into_inner();
    let Some(pipe) = gpu.sky_pipeline.get(&target.main_texture_format()).and_then(|id| cache.get_render_pipeline(*id)) else { return };
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let span = diagnostics.time_span(ctx.command_encoder(), "xivsim_sky");
    {
        let mut pass = ctx.command_encoder().begin_render_pass(&RenderPassDescriptor {
            label: Some("xivsim_sky"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: target.main_texture_view(),
                depth_slice: None,
                resolve_target: None,
                ops: Operations { load: LoadOp::Load, store: StoreOp::Store },
            })],
            depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                view: &depth.attachment.texture.default_view, depth_ops: None, stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, group, &[]);
        pass.draw(0..3, 0..1);
    }
    span.end(ctx.command_encoder());
}

/// ENCODE: lit scene (linear) -> stored gamma-2 value.
pub fn encode_pass(
    view: ViewQuery<(&ViewTarget, &ViewDepthStencilTexture), With<GamePostCamera>>,
    gpu: Option<ResMut<VfxGpu>>,
    pipeline_cache: Res<PipelineCache>,
    mut ctx: RenderContext,
) {
    let Some(mut gpu) = gpu else { return };
    let (target, depth) = view.into_inner();
    let mut copied_depth = false;
    if let Some((copy, _, (w, h))) = &gpu.depth_copy {
        let s = depth.texture().size();
        if (s.width, s.height) == (*w, *h) && depth.texture().format() == CORE_3D_DEPTH_FORMAT {
            ctx.command_encoder().copy_texture_to_texture(depth.texture().as_image_copy(), copy.as_image_copy(), s);
            copied_depth = true;
        }
    }
    let format = target.main_texture_format();
    let Some(pipeline) = gpu.encode_pipeline.get(&format).and_then(|id| pipeline_cache.get_render_pipeline(*id)) else {
        return;
    };
    let pp = target.post_process_write();
    let Some(bg) = post_bind_group(&mut gpu, &pipeline_cache, ctx.render_device(), pp.source) else { return };
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let span = diagnostics.time_span(ctx.command_encoder(), "xivsim_encode");
    let flare = if copied_depth && gpu.flare_visible && gpu.sky_pipeline.get(&format).and_then(|id| pipeline_cache.get_render_pipeline(*id)).is_some() {
        gpu.flare_pipeline.get(&format).and_then(|id| pipeline_cache.get_render_pipeline(*id)).zip(gpu.flare_group.as_ref())
    } else {
        None
    };
    fullscreen(&mut ctx, "xivsim_encode", pipeline, &bg, pp.destination, flare);
    span.end(ctx.command_encoder());
}

/// The effect layers, blended into the stored scene, depth-tested against the scene depth. Two passes: the layers 7 to 1 (`LATE`
/// false), then the layer 0 and the ones after it (`LATE` true): the `sGeometry` chain of the glare runs between them (the game's
/// order, glare-exe.md section 7.1).
pub fn vfx_pass<const LATE: bool>(
    view: ViewQuery<(&ViewTarget, &ViewDepthStencilTexture), With<GamePostCamera>>,
    gpu: Option<ResMut<VfxGpu>>,
    packet: Res<CurrentPacket>,
    pipeline_cache: Res<PipelineCache>,
    mut ctx: RenderContext,
) {
    let Some(mut gpu) = gpu else { return };
    let (target, depth) = view.into_inner();
    let packet = &packet.0;
    let split = (packet.layers_before_0 as usize).min(packet.cmds.len());
    let cmds = if LATE { &packet.cmds[split..] } else { &packet.cmds[..split] };
    if cmds.is_empty() || depth.texture().format() != CORE_3D_DEPTH_FORMAT {
        return;
    }
    let format = target.main_texture_format();
    let (Some(view_bg), Some((vb, _)), Some((ib, _))) = (gpu.view_bind_group.clone(), gpu.vertex_buffer.clone(), gpu.index_buffer.clone()) else {
        return;
    };
    let any_write = packet.cmds.iter().any(|c| c.key.depth_write);
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let span = diagnostics.time_span(ctx.command_encoder(), "xivsim_vfx");
    let mut skipped = 0;
    {
        let mut pass = ctx.command_encoder().begin_render_pass(&RenderPassDescriptor {
            label: Some("xivsim_vfx_layers"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: target.main_texture_view(),
                depth_slice: None,
                resolve_target: None,
                ops: Operations { load: LoadOp::Load, store: StoreOp::Store },
            })],
            // Read-only depth unless a draw writes depth (DsDw = 1); the shaders sample the copy made in encode_pass.
            depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                view: &depth.attachment.texture.default_view,
                depth_ops: if any_write { Some(Operations { load: LoadOp::Load, store: StoreOp::Store }) } else { None },
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &view_bg, &[]);
        let mut last_pipe = None;
        let mut last_tex: Option<[LayerBinding; 6]> = None;
        let mut last_vb: Option<i64> = None;
        static BATCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let enabled = *BATCH.get_or_init(|| std::env::var("XIVSIM_VFX_BATCH").map_or(true, |s| s != "0"));
        for (DrawCmd { key, layers, geom, draw }, count) in crate::frame::batches(cmds, enabled) {
            // the specialised pipeline of the draw, else (still compiling) the generic one: same pixels, only slower
            let ready = |k: PipelineKey| gpu.vfx_pipelines.get(&(k, format)).and_then(|id| pipeline_cache.get_render_pipeline(*id).map(|p| (*id, p)));
            let Some((pid, pipe)) = ready(key).or_else(|| ready(key.generic())) else { skipped += count; continue };
            if last_pipe != Some(pid) {
                pass.set_pipeline(pipe);
                last_pipe = Some(pid);
            }
            if last_tex != Some(layers) {
                let Some(bg) = gpu.tex_bind_groups.get(&layers) else { skipped += count; continue };
                pass.set_bind_group(1, bg, &[]);
                last_tex = Some(layers);
            }
            match geom {
                GeomRef::Static { model, first_index, index_count } => {
                    let Some(m) = gpu.models.get(&model) else { skipped += count; continue };
                    if last_vb != Some(i64::from(model)) {
                        pass.set_vertex_buffer(0, *m.vertices.slice(..));
                        pass.set_index_buffer(*m.indices.slice(..), IndexFormat::Uint32);
                        last_vb = Some(i64::from(model));
                    }
                    pass.draw_indexed(first_index..first_index + index_count, 0, draw..draw + count);
                }
                GeomRef::Dynamic { first_index, index_count } => {
                    if last_vb != Some(-1) {
                        pass.set_vertex_buffer(0, *vb.slice(..));
                        pass.set_index_buffer(*ib.slice(..), IndexFormat::Uint32);
                        last_vb = Some(-1);
                    }
                    pass.draw_indexed(first_index..first_index + index_count, 0, 0..1);
                }
                GeomRef::DynamicLines { first_vertex, vertex_count } => {
                    if last_vb != Some(-1) {
                        pass.set_vertex_buffer(0, *vb.slice(..));
                        pass.set_index_buffer(*ib.slice(..), IndexFormat::Uint32);
                        last_vb = Some(-1);
                    }
                    pass.draw(first_vertex..first_vertex + vertex_count, 0..1);
                }
            }
        }
    }
    span.end(ctx.command_encoder());
    gpu.skipped = if LATE { gpu.skipped + skipped } else { skipped };
}

/// Luminance measure + AdaptLum (compute), on the stored image after the effects.
pub fn adapt_pass(
    view: ViewQuery<&ViewTarget, With<GamePostCamera>>,
    gpu: Option<ResMut<VfxGpu>>,
    pipeline_cache: Res<PipelineCache>,
    mut ctx: RenderContext,
) {
    let Some(mut gpu) = gpu else { return };
    let target = view.into_inner();
    let (Some(m), Some(a)) = (gpu.measure_pipeline, gpu.adapt_pipeline) else { return };
    let (Some(mp), Some(ap)) = (pipeline_cache.get_compute_pipeline(m), pipeline_cache.get_compute_pipeline(a)) else { return };
    let Some(bg) = post_bind_group(&mut gpu, &pipeline_cache, ctx.render_device(), target.main_texture_view()) else { return };
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let span = diagnostics.time_span(ctx.command_encoder(), "xivsim_adapt");
    {
        let mut pass = ctx.command_encoder().begin_compute_pass(&ComputePassDescriptor { label: Some("xivsim_adapt"), timestamp_writes: None });
        pass.set_bind_group(0, &bg, &[]);
        pass.set_pipeline(mp);
        pass.dispatch_workgroups(gpu.groups.0.max(1), gpu.groups.1.max(1), 1);
        pass.set_pipeline(ap);
        pass.dispatch_workgroups(1, 1, 1);
    }
    span.end(ctx.command_encoder());
}

/// The game's tone map, output as the linear value whose sRGB encoding is the game's display value.
pub fn tonemap_pass(
    view: ViewQuery<&ViewTarget, With<GamePostCamera>>,
    gpu: Option<ResMut<VfxGpu>>,
    pipeline_cache: Res<PipelineCache>,
    mut ctx: RenderContext,
) {
    let Some(mut gpu) = gpu else { return };
    let target = view.into_inner();
    let Some(pipeline) = gpu.tonemap_pipeline.get(&target.main_texture_format()).and_then(|id| pipeline_cache.get_render_pipeline(*id)) else {
        return;
    };
    let pp = target.post_process_write();
    let Some(bg) = post_bind_group(&mut gpu, &pipeline_cache, ctx.render_device(), pp.source) else { return };
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let span = diagnostics.time_span(ctx.command_encoder(), "xivsim_tonemap");
    fullscreen(&mut ctx, "xivsim_tonemap", pipeline, &bg, pp.destination, None);
    span.end(ctx.command_encoder());
}
