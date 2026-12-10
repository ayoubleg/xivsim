//! Scaling of the 3D scene to the window (docs/tech/perf-decor.md "Échelle de rendu"): the game camera draws the whole
//! chain (scene, effects, tone map, FXAA / SMAA) into a smaller image, and the **upscale camera** (a 2D camera on the
//! window that also carries the interface) brings that image to the window's size before its own `ui_pass`: bilinear, or
//! AMD FSR 1 (EASU, then RCAS, `fsr.wgsl`). The interface is therefore never scaled nor filtered.
//!
//! Bevy 0.20.1 has no ready-made nodes for this (`MainPassResolutionOverride` only restricts the main pass to a corner of a
//! full-size texture and the post effects ignore it; `upscaling` is the final copy of a camera to its target): the pass is
//! a system of the `Core2d` schedule of the upscale camera, ordered after its post-process set and before `upscaling`
//! (the app puts it before `ui_pass` too).

use crate::GamePostPlugin;
use bevy::{
    asset::load_embedded_asset,
    core_pipeline::schedule::Core2d,
    ecs::schedule::SystemSet,
    image::Image,
    platform::collections::HashMap,
    prelude::*,
    render::{
        RenderApp, RenderStartup,
        extract_component::ExtractComponent,
        render_asset::RenderAssets,
        render_resource::{
            binding_types::{sampler, texture_2d, uniform_buffer_sized},
            BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BufferInitDescriptor, BufferUsages,
            CachedPipelineState, CachedRenderPipelineId, ColorTargetState, ColorWrites, FilterMode, FragmentState, LoadOp, Operations,
            PipelineCache, RenderPassColorAttachment, RenderPassDescriptor, RenderPipelineDescriptor, Sampler,
            SamplerBindingType, SamplerDescriptor, ShaderStages, StoreOp, TextureFormat, TextureSampleType, TextureView,
            VertexState,
        },
        diagnostic::RecordDiagnostics,
        renderer::{RenderContext, RenderDevice, ViewQuery},
        texture::GpuImage,
        view::ViewTarget,
    },
    shader::Shader,
};
use std::num::NonZeroU64;

/// Put this on the 2D camera that shows the scaled scene on the window.
#[derive(Component, Clone, ExtractComponent)]
#[extract_app(RenderApp)]
pub struct UpscaleCamera {
    /// The image the game camera renders to.
    pub source: Handle<Image>,
    /// FSR 1 (EASU + RCAS) instead of the bilinear filter.
    pub fsr: bool,
    /// RCAS sharpness in stops of reduction (0 = the sharpest, see `fsr.wgsl`); `None` = no RCAS pass.
    pub rcas_stops: Option<f32>,
}

/// System set of the upscale pass inside `Core2d`.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct UpscaleSystems;

/// The pipelines of `fsr.wgsl` (render world), one set per format of the upscale camera's main texture (queued the first
/// time a format is seen: the window's format, which a browser and a PC do not choose alike).
#[derive(Resource)]
pub struct UpscaleGpu {
    layout: BindGroupLayoutDescriptor,
    shader: Handle<Shader>,
    /// bilinear, EASU, RCAS
    pipelines: HashMap<TextureFormat, [CachedRenderPipelineId; 3]>,
    sampler: Sampler,
    /// a refused pipeline was already said in the log
    warned: bool,
}

/// `Params` of `fsr.wgsl`: input size, output size, RCAS constant.
const PARAMS_BYTES: u64 = 32;

pub(crate) fn init(mut commands: Commands, asset_server: Res<AssetServer>, device: Res<RenderDevice>) {
    let shader: Handle<Shader> = load_embedded_asset!(asset_server.as_ref(), "fsr.wgsl");
    let layout = BindGroupLayoutDescriptor::new(
        "xivsim_upscale_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer_sized(false, NonZeroU64::new(PARAMS_BYTES)),
            ),
        ),
    );
    let sampler = device.create_sampler(&SamplerDescriptor {
        label: Some("xivsim_upscale_sampler"),
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        ..default()
    });
    commands.insert_resource(UpscaleGpu { layout, shader, pipelines: HashMap::default(), sampler, warned: false });
}

fn queue_pipelines(gpu: &UpscaleGpu, cache: &PipelineCache, format: TextureFormat) -> [CachedRenderPipelineId; 3] {
    let queue = |entry: &'static str| {
        cache.queue_render_pipeline(RenderPipelineDescriptor {
            label: Some(format!("xivsim_upscale_{entry}").into()),
            layout: vec![gpu.layout.clone()],
            vertex: VertexState { shader: gpu.shader.clone(), entry_point: Some("fullscreen".into()), ..default() },
            fragment: Some(FragmentState {
                shader: gpu.shader.clone(),
                entry_point: Some(entry.into()),
                targets: vec![Some(ColorTargetState { format, blend: None, write_mask: ColorWrites::ALL })],
                ..default()
            }),
            ..default()
        })
    };
    [queue("bilinear"), queue("easu"), queue("rcas")]
}

fn draw(ctx: &mut RenderContext, pipeline: &bevy::render::render_resource::RenderPipeline, group: &bevy::render::render_resource::BindGroup, dst: &TextureView) {
    let mut pass = ctx.command_encoder().begin_render_pass(&RenderPassDescriptor {
        label: Some("xivsim_upscale"),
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
}

/// The pass: scaled scene image -> the window-sized target of the upscale camera (EASU, then RCAS when asked).
pub fn upscale_pass(
    view: ViewQuery<(&ViewTarget, &UpscaleCamera)>,
    gpu: Option<ResMut<UpscaleGpu>>,
    images: Res<RenderAssets<GpuImage>>,
    cache: Res<PipelineCache>,
    mut ctx: RenderContext,
) {
    let Some(mut gpu) = gpu else { return };
    let (target, cam) = view.into_inner();
    let Some(src) = images.get(&cam.source) else { return };
    let format = target.main_texture_format();
    if !gpu.pipelines.contains_key(&format) {
        let ids = queue_pipelines(&gpu, &cache, format);
        gpu.pipelines.insert(format, ids);
    }
    let ids = gpu.pipelines[&format];
    let failed = |id| matches!(cache.get_render_pipeline_state(id), CachedPipelineState::Err(_));
    let need_rcas = cam.rcas_stops.is_some();
    // FSR 1 needs its pipelines; a target that refuses them falls back to the bilinear filter (said once in the log), and
    // while they are still being compiled the bilinear one shows
    let mut fsr = cam.fsr;
    if fsr && (failed(ids[1]) || (need_rcas && failed(ids[2]))) {
        if !gpu.warned {
            gpu.warned = true;
            warn!("XIVSIM_UPSCALE FSR 1 pipelines refused on this target ({format:?}): the bilinear filter is used instead");
        }
        fsr = false;
    }
    let Some(bilinear) = cache.get_render_pipeline(ids[0]) else {
        if failed(ids[0]) && !gpu.warned {
            gpu.warned = true;
            error!("XIVSIM_UPSCALE the upscale pipelines are refused on this target ({format:?}): the scaled scene cannot be shown");
        }
        return;
    };
    let (easu, rcas) = (cache.get_render_pipeline(ids[1]), cache.get_render_pipeline(ids[2]));
    if fsr && (easu.is_none() || (need_rcas && rcas.is_none())) {
        fsr = false;
    }
    let out = target.main_texture();
    let params: [f32; 8] = [
        src.texture_descriptor.size.width as f32,
        src.texture_descriptor.size.height as f32,
        out.width() as f32,
        out.height() as f32,
        // FsrRcasCon: stops -> linear value
        (-cam.rcas_stops.unwrap_or(0.0)).exp2(),
        // 1 when the window's target is an sRGB format (the hardware encodes what the shader writes as linear)
        if format.is_srgb() { 1.0 } else { 0.0 },
        0.0,
        0.0,
    ];
    let device = ctx.render_device().clone();
    let buffer = device.create_buffer_with_data(&BufferInitDescriptor { label: Some("xivsim_upscale_params"), contents: bytemuck::cast_slice(&params), usage: BufferUsages::UNIFORM });
    let layout = cache.get_bind_group_layout(&gpu.layout);
    let group = |view: &TextureView| device.create_bind_group("xivsim_upscale_group", &layout, &BindGroupEntries::sequential((view, &gpu.sampler, buffer.as_entire_binding())));

    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let span = diagnostics.time_span(ctx.command_encoder(), "xivsim_upscale");
    let pp = target.post_process_write();
    let first = group(&src.texture_view);
    draw(&mut ctx, if fsr { easu.unwrap_or(bilinear) } else { bilinear }, &first, pp.destination);
    if fsr && need_rcas {
        let pp = target.post_process_write();
        let second = group(pp.source);
        if let Some(rcas) = rcas {
            draw(&mut ctx, rcas, &second, pp.destination);
        }
    }
    span.end(ctx.command_encoder());
}

impl GamePostPlugin {
    /// Registers the upscale pass in the render world (called by the plugin).
    pub(crate) fn add_upscale(render_app: &mut SubApp) {
        use bevy::core_pipeline::{schedule::Core2dSystems, upscaling::upscaling};
        render_app
            .add_systems(RenderStartup, init)
            .configure_sets(Core2d, UpscaleSystems.after(Core2dSystems::PostProcess).before(upscaling))
            .add_systems(Core2d, upscale_pass.in_set(UpscaleSystems));
    }
}
