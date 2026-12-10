//! Depth of the opaque level for the passes that read "the scene behind the pixel": the vertical fog (`Ys` of
//! docs/tech/decor-re/verticalfog.md §4 (e)) and the screen fog pass ([`super::screenfog`]).
//!
//! Bevy's transparent pass holds the depth texture as its (writable) attachment, so a shader of that pass cannot sample it
//! (a validation error on WebGPU). The depth is therefore COPIED, after the opaque pass and before the transparent one, into
//! an [`Image`] asset ([`SceneDepth`], `Depth32Float`) that materials bind like any texture. No second geometry pass: the
//! cost is one depth-to-depth copy per frame.
//!
//! Tied to the graphics quality: with [`DepthFogQuality`] off the image is 1 x 1 and never written, the shaders find "no
//! depth" and keep the placeholder (`Ys` = -1e6, nothing found below the plane). Likewise when nobody reads it (the level
//! has no vertical-fog material and the screen fog is off, a territory without fog such as the Epic of Alexander): no
//! full-size image, no copy.

use bevy::asset::RenderAssetUsages;
use bevy::core_pipeline::core_3d::{main_opaque_pass_3d, main_transparent_pass_3d, CORE_3D_DEPTH_FORMAT};
use bevy::core_pipeline::schedule::Core3d;
use bevy::prelude::*;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureUsages};
use bevy::render::renderer::{RenderContext, ViewQuery};
use bevy::render::texture::GpuImage;
use bevy::render::view::ViewDepthStencilTexture;
use bevy::render::RenderApp;

use super::vfog::VfogMaterial;
use crate::GamePostCamera;

/// The copy of the opaque level's depth (reverse-Z, `Depth32Float`) the shaders read.
#[derive(Resource, Clone, ExtractResource)]
#[extract_app(RenderApp)]
pub struct SceneDepth {
    pub image: Handle<Image>,
}

/// Quality switch of the depth-dependent fog passes (the app sets it from `GraphicsQuality`: off at the lowest level).
/// Default on.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug, ExtractResource)]
#[extract_app(RenderApp)]
pub struct DepthFogQuality(pub bool);

impl Default for DepthFogQuality {
    fn default() -> Self {
        DepthFogQuality(true)
    }
}

pub(super) fn build(app: &mut App) {
    app.init_resource::<DepthFogQuality>()
        .add_plugins(ExtractResourcePlugin::<SceneDepth>::default())
        .add_plugins(ExtractResourcePlugin::<DepthFogQuality>::default())
        .add_systems(PostUpdate, size_image);
    if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
        render_app.add_systems(Core3d, copy_scene_depth.after(main_opaque_pass_3d).before(main_transparent_pass_3d));
    }
}

/// The (uninitialised) image of the depth copy, `w` x `h` (the first one is 1 x 1: `size_image` follows the camera).
pub(super) fn depth_image(w: u32, h: u32) -> Image {
    let mut img = Image::new_uninit(
        Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
        TextureDimension::D2,
        CORE_3D_DEPTH_FORMAT,
        RenderAssetUsages::RENDER_WORLD,
    );
    img.texture_descriptor.usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
    img
}

/// Keep the image the size of the camera target (1 x 1 while the quality is off).
pub(super) fn size_image(
    quality: Res<DepthFogQuality>,
    scene: Option<Res<crate::VfxScene>>,
    water: Option<Res<super::water::WaterActive>>,
    depth: Option<Res<SceneDepth>>,
    cameras: Query<&Camera, With<GamePostCamera>>,
    mut images: ResMut<Assets<Image>>,
    mut vfog: ResMut<Assets<VfogMaterial>>,
    mut waters: ResMut<Assets<super::water::WaterMaterial>>,
) {
    let Some(depth) = depth else { return };
    // the readers of the copy: vertical-fog materials of the level, the screen fog pass (both off with the fog quality), and
    // a visible water mesh (the water setting, not the fog one, decides: `WaterActive`)
    let read = vfog.len() > 0 || scene.is_some_and(|s| s.screen_fog);
    let water = water.is_some_and(|w| w.0);
    let want = if (quality.0 && read) || water { cameras.iter().find_map(|c| c.physical_target_size()).map_or((1, 1), |s| (s.x.max(1), s.y.max(1))) } else { (1, 1) };
    let Some(img) = images.get(&depth.image) else { return };
    let have = (img.texture_descriptor.size.width, img.texture_descriptor.size.height);
    if have == want {
        return;
    }
    if let Some(mut img) = images.get_mut(&depth.image) {
        *img = depth_image(want.0, want.1);
    }
    // a bind group holds the old texture: touch the materials so that they are prepared again
    vfog.iter_mut().for_each(drop);
    waters.iter_mut().for_each(drop);
}

/// Render graph: opaque level done -> copy its depth.
fn copy_scene_depth(
    view: ViewQuery<&ViewDepthStencilTexture, With<GamePostCamera>>,
    quality: Option<Res<DepthFogQuality>>,
    water: Option<Res<super::water::WaterActive>>,
    depth: Option<Res<SceneDepth>>,
    images: Res<RenderAssets<GpuImage>>,
    mut ctx: RenderContext,
) {
    let (Some(quality), Some(depth)) = (quality, depth) else { return };
    if !quality.0 && !water.is_some_and(|w| w.0) {
        return;
    }
    let src = view.into_inner();
    let Some(dst) = images.get(&depth.image) else { return };
    let s = src.texture().size();
    let d = dst.texture.size();
    if (s.width, s.height) != (d.width, d.height) || src.texture().format() != CORE_3D_DEPTH_FORMAT {
        return;
    }
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let span = diagnostics.time_span(ctx.command_encoder(), "xivsim_depth_copy");
    ctx.command_encoder().copy_texture_to_texture(src.texture().as_image_copy(), dst.texture.as_image_copy(), s);
    span.end(ctx.command_encoder());
}
