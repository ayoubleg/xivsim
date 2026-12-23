//! The level's distance fog as a screen pass (`shader/sm5/posteffect/Fog_GU.shcd` of the game; transcription in
//! `screenfog.wgsl`, reverse in docs/tech/decor-re/screen-fog.md, French).
//!
//! The pixel shaders of `bg.shpk` hold no fog: the game applies it in a pass that reads the depth of the level. Here the pass
//! runs on the stored-domain scene right after the encode (so its straight alpha blend is the game's blend in the stored
//! domain, before the effect layers), reading the copy of the opaque depth of [`super::depth`]. It draws only while
//! [`ScreenFog::enabled`] (the app sets it from the pack: a weather that asks for it, label "deduced" in the index) and the
//! depth quality is on. TEA keeps it off: its ENVB entries (cap 1, start 20..60 y) would drown the level (fog-lut.md §10).

use bevy::core_pipeline::schedule::Core3d;
use bevy::prelude::*;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{storage_buffer_read_only_sized, texture_depth_2d, uniform_buffer_sized};
use bevy::render::render_resource::{
    BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BlendComponent, BlendFactor, BlendOperation, BlendState,
    Buffer, BufferDescriptor, BufferUsages, CachedRenderPipelineId, ColorTargetState, ColorWrites, FragmentState, LoadOp, Operations,
    PipelineCache, RenderPassColorAttachment, RenderPassDescriptor, RenderPipelineDescriptor, ShaderStages, StoreOp, VertexState,
};
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::storage::{GpuShaderBuffer, ShaderBuffer};
use bevy::render::texture::GpuImage;
use bevy::render::view::{ExtractedView, ViewTarget};
use bevy::render::RenderApp;
use std::num::NonZeroU64;

use super::depth::{DepthFogQuality, SceneDepth};
use crate::GamePostCamera;

/// The screen fog switch, and the shared fog block it reads (the buffer `bg.wesl` reads).
#[derive(Resource, Clone, ExtractResource)]
#[extract_app(RenderApp)]
pub struct ScreenFog {
    pub enabled: bool,
    pub fog: Handle<ShaderBuffer>,
    /// `cb1[5].w` of Fog_GU = near / far of the camera: the depth a pixel without depth (sky) is placed at (the far plane)
    pub depth_floor: f32,
}

/// `Params` of screenfog.wgsl (std140: 2 x mat4 + vec4 = 144 bytes).
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Params {
    world_from_clip: [f32; 16],
    view_from_clip: [f32; 16],
    eye: [f32; 4],
}

#[derive(Default)]
pub(super) struct State {
    layout: Option<BindGroupLayoutDescriptor>,
    pipeline: Option<CachedRenderPipelineId>,
    uniform: Option<Buffer>,
}

/// The pass follows the effect scene's flag (set by the app from the pack index and the active weather).
fn follow_scene(scene: Option<Res<crate::VfxScene>>, gfx: Res<super::gfx::DecorGfx>, fog: Option<ResMut<ScreenFog>>, cameras: Query<&Projection, With<Camera3d>>) {
    if let (Some(scene), Some(mut fog)) = (scene, fog) {
        // the video setting "fog" off also stops the pass
        let on = scene.screen_fog && gfx.fog.depth_passes();
        if fog.enabled != on {
            fog.enabled = on;
        }
        // the game's floor is near / far of its camera (1e-5 for a far plane <= 0); the sim camera's planes stand for them
        let floor = cameras
            .iter()
            .find_map(|p| if let Projection::Perspective(p) = p { Some(if p.far > 0.0 { p.near / p.far } else { 1.0e-5 }) } else { None })
            .unwrap_or(0.0);
        if fog.depth_floor != floor {
            fog.depth_floor = floor;
        }
    }
}

pub(super) fn build(app: &mut App) {
    app.add_plugins(ExtractResourcePlugin::<ScreenFog>::default()).add_systems(PostUpdate, follow_scene);
    if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
        render_app.add_systems(
            Core3d,
            fog_pass.after(crate::gpu::encode_pass).before(crate::glare::glare_source_pass).in_set(crate::GamePostSystems),
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn fog_pass(
    view: ViewQuery<(&ExtractedView, &ViewTarget), With<GamePostCamera>>,
    cfg: Option<Res<ScreenFog>>,
    quality: Option<Res<DepthFogQuality>>,
    depth: Option<Res<SceneDepth>>,
    images: Res<RenderAssets<GpuImage>>,
    buffers: Res<RenderAssets<GpuShaderBuffer>>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut ctx: RenderContext,
    mut state: Local<State>,
) {
    let (Some(cfg), Some(quality), Some(depth)) = (cfg, quality, depth) else { return };
    if !cfg.enabled || !quality.0 {
        return;
    }
    let (extracted, target) = view.into_inner();
    let (Some(dimg), Some(fog)) = (images.get(&depth.image), buffers.get(&cfg.fog)) else { return };
    if dimg.texture.size().width <= 1 {
        return;
    }
    let format = target.main_texture_format();
    if state.pipeline.is_none() {
        let layout = BindGroupLayoutDescriptor::new(
            "xivsim_screenfog_layout",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::FRAGMENT,
                (
                    uniform_buffer_sized(false, NonZeroU64::new(size_of::<Params>() as u64)),
                    storage_buffer_read_only_sized(false, None),
                    texture_depth_2d(),
                ),
            ),
        );
        let shader = super::SCREENFOG_SHADER;
        let id = cache.queue_render_pipeline(RenderPipelineDescriptor {
            label: Some("xivsim_screenfog".into()),
            layout: vec![layout.clone()],
            vertex: VertexState { shader: shader.clone(), entry_point: Some("vs".into()), ..default() },
            fragment: Some(FragmentState {
                shader,
                entry_point: Some("fs".into()),
                targets: vec![Some(ColorTargetState {
                    format,
                    // straight alpha onto the stored scene; the alpha channel of the target is left alone
                    blend: Some(BlendState {
                        color: BlendComponent { src_factor: BlendFactor::SrcAlpha, dst_factor: BlendFactor::OneMinusSrcAlpha, operation: BlendOperation::Add },
                        alpha: BlendComponent { src_factor: BlendFactor::Zero, dst_factor: BlendFactor::One, operation: BlendOperation::Add },
                    }),
                    write_mask: ColorWrites::ALL,
                })],
                ..default()
            }),
            ..default()
        });
        state.layout = Some(layout);
        state.pipeline = Some(id);
    }
    let (Some(layout), Some(pid)) = (state.layout.clone(), state.pipeline) else { return };
    let Some(pipeline) = cache.get_render_pipeline(pid) else { return };

    let clip_from_view = extracted.clip_from_view;
    let view_from_world = extracted.world_from_view.affine().inverse();
    let clip_from_world = clip_from_view * Mat4::from(view_from_world);
    let params = Params {
        world_from_clip: clip_from_world.inverse().to_cols_array(),
        view_from_clip: clip_from_view.inverse().to_cols_array(),
        eye: extracted.world_from_view.translation().extend(cfg.depth_floor).to_array(),
    };
    let ub = state
        .uniform
        .get_or_insert_with(|| {
            device.create_buffer(&BufferDescriptor {
                label: Some("xivsim_screenfog_params"),
                size: size_of::<Params>() as u64,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        })
        .clone();
    queue.write_buffer(&ub, 0, bytemuck::bytes_of(&params));
    let bind = device.create_bind_group(
        "xivsim_screenfog_bind_group",
        &cache.get_bind_group_layout(&layout),
        &BindGroupEntries::sequential((ub.as_entire_binding(), fog.buffer.as_entire_binding(), &dimg.texture_view)),
    );

    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let span = diagnostics.time_span(ctx.command_encoder(), "xivsim_screenfog");
    {
        let mut pass = ctx.command_encoder().begin_render_pass(&RenderPassDescriptor {
            label: Some("xivsim_screenfog"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: target.main_texture_view(),
                depth_slice: None,
                resolve_target: None,
                ops: Operations { load: LoadOp::Load, store: StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..3, 0..1);
    }
    span.end(ctx.command_encoder());
}

