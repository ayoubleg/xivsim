//! The client's glare pass on the render side (docs/tech/npc-re/glare-exe.md sections 1, 2, 7, 9; shader `glare.wgsl`).
//!
//! Frame order (the game's, section 7.1): `encode` -> **source** (half-size copy of the scene, BEFORE every effect layer) -> effect
//! layers 7..1 -> **geometry** (`sGeometry`: the depth and the scene alpha at that point) -> layer 0.. -> **blur** (bright pass,
//! pyramid W/4 W/8, merge, composite into the scene) -> adapt -> tone map.
//!
//! No temporal history (section 9): the source is the current frame alone.

use crate::gpu::{CurrentPacket, VfxGpu};
use crate::GamePostCamera;
use bevy::{
    asset::load_embedded_asset,
    platform::collections::HashMap,
    prelude::*,
    render::{
        diagnostic::RecordDiagnostics,
        render_resource::{
            binding_types::{sampler, texture_2d, texture_depth_2d, uniform_buffer_sized},
            BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BlendComponent, BlendFactor,
            BlendOperation, BlendState, Buffer, BufferDescriptor, BufferUsages, CachedRenderPipelineId, ColorTargetState,
            ColorWrites, Extent3d, FilterMode, FragmentState, LoadOp, MipmapFilterMode, Operations, PipelineCache,
            RenderPassColorAttachment, RenderPassDescriptor, RenderPipelineDescriptor, Sampler, SamplerBindingType,
            SamplerDescriptor, ShaderStages, StoreOp, TextureDescriptor, TextureDimension, TextureFormat,
            TextureSampleType, TextureUsages, TextureView, TextureViewDescriptor, TextureViewId, VertexState,
        },
        renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery},
        view::{ExtractedView, ViewTarget},
    },
    shader::Shader,
};
use std::num::NonZeroU64;

const FORMAT: TextureFormat = TextureFormat::Rgba16Float;

/// The steps, in the order of their pipelines.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    Source,
    Geom,
    Bright,
    Gauss,
    Down,
    BloomH,
    BloomV,
    Merge,
}

const STEPS: [(Step, &str); 8] = [
    (Step::Source, "fs_source"),
    (Step::Geom, "fs_geom"),
    (Step::Bright, "fs_bright"),
    (Step::Gauss, "fs_gauss"),
    (Step::Down, "fs_down"),
    (Step::BloomH, "fs_bloom_h"),
    (Step::BloomV, "fs_bloom_v"),
    (Step::Merge, "fs_merge"),
];

struct Tex {
    _texture: bevy::render::render_resource::Texture,
    view: TextureView,
}

/// The six targets of the chain (size of the render target `size`).
struct Targets {
    size: (u32, u32),
    /// W/2: GlareSource output, then sGeometry
    src: Tex,
    geom: Tex,
    /// W/4: bright pass out, Gauss out
    t4a: Tex,
    t4b: Tex,
    /// W/8
    t8a: Tex,
    t8b: Tex,
}

#[derive(Resource)]
pub struct GlareGpu {
    shader: Handle<Shader>,
    layout: BindGroupLayoutDescriptor,
    sampler: Option<Sampler>,
    uniform: Option<Buffer>,
    pipes: Vec<(Step, CachedRenderPipelineId)>,
    composite: HashMap<TextureFormat, CachedRenderPipelineId>,
    targets: Option<Targets>,
    groups: HashMap<(TextureViewId, TextureViewId, TextureViewId), BindGroup>,
    /// This frame: the chain runs (option on, a key 8 of the environment, targets and pipelines ready)
    active: bool,
}

pub fn init_glare(mut commands: Commands, asset_server: Res<AssetServer>) {
    let f = TextureSampleType::Float { filterable: true };
    let layout = BindGroupLayoutDescriptor::new(
        "xivsim_glare_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                uniform_buffer_sized(false, NonZeroU64::new(16)),
                texture_2d(f),
                texture_2d(f),
                sampler(SamplerBindingType::Filtering),
                texture_depth_2d(),
            ),
        ),
    );
    commands.insert_resource(GlareGpu {
        shader: load_embedded_asset!(asset_server.as_ref(), "glare.wgsl"),
        layout,
        sampler: None,
        uniform: None,
        pipes: Vec::new(),
        composite: HashMap::default(),
        targets: None,
        groups: HashMap::default(),
        active: false,
    });
}

fn descriptor(g: &GlareGpu, entry: &'static str, format: TextureFormat, blend: Option<BlendState>, write_mask: ColorWrites) -> RenderPipelineDescriptor {
    RenderPipelineDescriptor {
        label: Some(format!("xivsim_glare_{entry}").into()),
        layout: vec![g.layout.clone()],
        vertex: VertexState { shader: g.shader.clone(), entry_point: Some("vs".into()), ..default() },
        fragment: Some(FragmentState {
            shader: g.shader.clone(),
            entry_point: Some(entry.into()),
            targets: vec![Some(ColorTargetState { format, blend, write_mask })],
            ..default()
        }),
        ..default()
    }
}

fn make_tex(device: &RenderDevice, w: u32, h: u32, label: &'static str) -> Tex {
    let t = device.create_texture(&TextureDescriptor {
        label: Some(label),
        size: Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: FORMAT,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = t.create_view(&TextureViewDescriptor::default());
    Tex { _texture: t, view }
}

/// Render / Prepare: pipelines, targets, the uniform; decides `active` for the frame.
pub fn prepare_glare(
    glare: Option<ResMut<GlareGpu>>,
    gpu: Option<Res<VfxGpu>>,
    packet: Res<CurrentPacket>,
    pipeline_cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    views: Query<(&ExtractedView, &ViewTarget), With<GamePostCamera>>,
) {
    let (Some(mut g), Some(gpu)) = (glare, gpu) else { return };
    let g = g.as_mut();
    g.active = false;
    let packet = &packet.0;
    let scale = packet.env.map_or(0.0, |e| e.glare.scale);
    // the chain runs when the option is on and `EM+0x850 > 0` (section 1)
    if !packet.glare || scale <= 0.0 {
        return;
    }
    let Some((view, target)) = views.iter().next() else { return };
    let format = target.main_texture_format();
    if format != FORMAT {
        return;
    }
    if g.pipes.is_empty() {
        let list: Vec<(Step, CachedRenderPipelineId)> = STEPS
            .iter()
            .map(|(s, e)| (*s, pipeline_cache.queue_render_pipeline(descriptor(g, e, FORMAT, None, ColorWrites::ALL))))
            .collect();
        g.pipes = list;
    }
    if !g.composite.contains_key(&format) {
        let c = |s, d| BlendComponent { src_factor: s, dst_factor: d, operation: BlendOperation::Add };
        // GlareComposite: out.a = rate (0); blend 0x7080511 = ONE / INV_SRC_ALPHA on the colour, alpha untouched, mask RGB
        let blend = BlendState { color: c(BlendFactor::One, BlendFactor::OneMinusSrcAlpha), alpha: c(BlendFactor::Zero, BlendFactor::One) };
        let id = pipeline_cache.queue_render_pipeline(descriptor(g, "fs_composite", format, Some(blend), ColorWrites::COLOR));
        g.composite.insert(format, id);
    }
    if g.sampler.is_none() {
        g.sampler = Some(device.create_sampler(&SamplerDescriptor {
            label: Some("xivsim_glare_sampler"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Nearest,
            ..default()
        }));
    }
    if g.uniform.is_none() {
        g.uniform = Some(device.create_buffer(&BufferDescriptor {
            label: Some("xivsim_glare_uniform"),
            size: 16,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }));
    }
    let size = target.main_texture().size();
    let (w, h) = (size.width, size.height);
    if g.targets.as_ref().map(|t| t.size != (w, h)).unwrap_or(true) {
        g.groups.clear();
        g.targets = Some(Targets {
            size: (w, h),
            src: make_tex(&device, w / 2, h / 2, "xivsim_glare_source"),
            geom: make_tex(&device, w / 2, h / 2, "xivsim_glare_geometry"),
            t4a: make_tex(&device, w / 4, h / 4, "xivsim_glare_q_a"),
            t4b: make_tex(&device, w / 4, h / 4, "xivsim_glare_q_b"),
            t8a: make_tex(&device, w / 8, h / 8, "xivsim_glare_e_a"),
            t8b: make_tex(&device, w / 8, h / 8, "xivsim_glare_e_b"),
        });
    }
    // near plane of the reverse-Z infinite projection: clip_from_view.w_axis.z
    let near = view.clip_from_view.w_axis.z;
    queue.write_buffer(g.uniform.as_ref().unwrap(), 0, bytemuck::cast_slice(&[near, scale, 0.0f32, 0.0f32]));
    let ready = g.pipes.iter().all(|(_, id)| pipeline_cache.get_render_pipeline(*id).is_some())
        && g.composite.get(&format).and_then(|id| pipeline_cache.get_render_pipeline(*id)).is_some()
        && gpu.depth_copy.is_some();
    g.active = ready;
}

fn bind(g: &mut GlareGpu, cache: &PipelineCache, device: &RenderDevice, depth: &TextureView, a: &TextureView, b: &TextureView) -> Option<BindGroup> {
    let key = (a.id(), b.id(), depth.id());
    if let Some(bg) = g.groups.get(&key) {
        return Some(bg.clone());
    }
    let layout = cache.get_bind_group_layout(&g.layout);
    let bg = device.create_bind_group(
        "xivsim_glare_bind_group",
        &layout,
        &BindGroupEntries::sequential((g.uniform.as_ref()?.as_entire_binding(), a, b, g.sampler.as_ref()?, depth)),
    );
    if g.groups.len() >= 64 {
        g.groups.clear();
    }
    g.groups.insert(key, bg.clone());
    Some(bg)
}

fn run(ctx: &mut RenderContext, label: &'static str, pipeline: &bevy::render::render_resource::RenderPipeline, bg: &BindGroup, dst: &TextureView, keep: bool) {
    let load = if keep { LoadOp::Load } else { LoadOp::Clear(Default::default()) };
    let mut pass = ctx.command_encoder().begin_render_pass(&RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(RenderPassColorAttachment { view: dst, depth_slice: None, resolve_target: None, ops: Operations { load, store: StoreOp::Store } })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, bg, &[]);
    pass.draw(0..3, 0..1);
}

fn pipe<'a>(g: &GlareGpu, cache: &'a PipelineCache, s: Step) -> Option<&'a bevy::render::render_resource::RenderPipeline> {
    let id = g.pipes.iter().find(|(k, _)| *k == s)?.1;
    cache.get_render_pipeline(id)
}

/// Step 1: the half-size source, read from the stored scene right after the encode (before any effect layer).
pub fn glare_source_pass(
    view: ViewQuery<&ViewTarget, With<GamePostCamera>>,
    glare: Option<ResMut<GlareGpu>>,
    gpu: Option<Res<VfxGpu>>,
    cache: Res<PipelineCache>,
    mut ctx: RenderContext,
) {
    let (Some(mut g), Some(gpu)) = (glare, gpu) else { return };
    let g = g.as_mut();
    if !g.active {
        return;
    }
    let target = view.into_inner();
    let Some(depth) = gpu.depth_copy.as_ref().map(|d| d.1.clone()) else { return };
    let scene = target.main_texture_view().clone();
    let Some(bg) = bind(g, &cache, ctx.render_device(), &depth, &scene, &scene) else { return };
    let (Some(p), Some(t)) = (pipe(g, &cache, Step::Source), g.targets.as_ref()) else { return };
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let span = diagnostics.time_span(ctx.command_encoder(), "xivsim_glare_source");
    run(&mut ctx, "xivsim_glare_source", p, &bg, &t.src.view, false);
    span.end(ctx.command_encoder());
}

/// Step 2: `sGeometry`, after the layers 7..1 (their alpha is in the scene) and before the layer 0.
pub fn glare_geom_pass(
    view: ViewQuery<&ViewTarget, With<GamePostCamera>>,
    glare: Option<ResMut<GlareGpu>>,
    gpu: Option<Res<VfxGpu>>,
    cache: Res<PipelineCache>,
    mut ctx: RenderContext,
) {
    let (Some(mut g), Some(gpu)) = (glare, gpu) else { return };
    let g = g.as_mut();
    if !g.active {
        return;
    }
    let target = view.into_inner();
    let Some(depth) = gpu.depth_copy.as_ref().map(|d| d.1.clone()) else { return };
    let scene = target.main_texture_view().clone();
    let Some(bg) = bind(g, &cache, ctx.render_device(), &depth, &scene, &scene) else { return };
    let (Some(p), Some(t)) = (pipe(g, &cache, Step::Geom), g.targets.as_ref()) else { return };
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let span = diagnostics.time_span(ctx.command_encoder(), "xivsim_glare_geometry");
    run(&mut ctx, "xivsim_glare_geometry", p, &bg, &t.geom.view, false);
    span.end(ctx.command_encoder());
}

/// Steps 3..: bright pass, pyramid, merge, composite into the scene (before the tone map).
pub fn glare_blur_pass(
    view: ViewQuery<&ViewTarget, With<GamePostCamera>>,
    glare: Option<ResMut<GlareGpu>>,
    gpu: Option<Res<VfxGpu>>,
    cache: Res<PipelineCache>,
    mut ctx: RenderContext,
) {
    let (Some(mut g), Some(gpu)) = (glare, gpu) else { return };
    let g = g.as_mut();
    if !g.active {
        return;
    }
    let target = view.into_inner();
    let Some(depth) = gpu.depth_copy.as_ref().map(|d| d.1.clone()) else { return };
    let format = target.main_texture_format();
    let Some(comp) = g.composite.get(&format).and_then(|id| cache.get_render_pipeline(*id)).cloned() else { return };
    let Some(t) = g.targets.as_ref() else { return };
    let v = |x: &Tex| x.view.clone();
    let (src, geom, t4a, t4b, t8a, t8b) = (v(&t.src), v(&t.geom), v(&t.t4a), v(&t.t4b), v(&t.t8a), v(&t.t8b));
    let scene = target.main_texture_view().clone();
    // (step, label, input a, input b, output)
    let plan: [(Step, &'static str, &TextureView, &TextureView, &TextureView); 7] = [
        (Step::Bright, "xivsim_glare_bright", &src, &geom, &t4a),
        (Step::Gauss, "xivsim_glare_gauss4", &t4a, &t4a, &t4b),
        (Step::Down, "xivsim_glare_down8", &t4b, &t4b, &t8a),
        (Step::Gauss, "xivsim_glare_gauss8", &t8a, &t8a, &t8b),
        (Step::BloomH, "xivsim_glare_bloom_h", &t8b, &t8b, &t8a),
        (Step::BloomV, "xivsim_glare_bloom_v", &t8a, &t8a, &t8b),
        (Step::Merge, "xivsim_glare_merge", &t8b, &t8b, &t4a),
    ];
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let span = diagnostics.time_span(ctx.command_encoder(), "xivsim_glare_blur");
    for (step, label, a, b, out) in plan {
        let Some(bg) = bind(g, &cache, ctx.render_device(), &depth, a, b) else { return };
        let Some(p) = pipe(g, &cache, step) else { return };
        run(&mut ctx, label, p, &bg, out, false);
    }
    let Some(bg) = bind(g, &cache, ctx.render_device(), &depth, &t4a, &t4a) else { return };
    run(&mut ctx, "xivsim_glare_composite", &comp, &bg, &scene, true);
    span.end(ctx.command_encoder());
}
