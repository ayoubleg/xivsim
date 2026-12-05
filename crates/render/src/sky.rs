//! Sky volume textures (`bgcommon/nature/sky/texture/sky_NNN.tex`, A8R8G8B8 3D, 6 mips; docs/tech/decor-re/skybox.md) as
//! GPU 3D textures. Loading only: how the game samples them (the sky formula) is not reversed yet, so there is no sky shader.

use bevy::render::{
    render_resource::{
        Extent3d, Texture, TextureDataOrder, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages,
    },
    renderer::{RenderDevice, RenderQueue},
};
use xivsim_xivformats::tex::{GpuFormat, TexFile};

/// Uploads a volume TEX (depth > 1) as a 3D texture with every complete mip level. The stored bytes go up unchanged, so
/// the values are the game's raw numbers (no sRGB decode); `B8G8R8A8` samples as (r, g, b, a) through `Bgra8Unorm`.
/// Mip `l` has `max(depth >> l, 1)` slices, which is how the TEX stores them ([`TexFile::is_volume`]).
pub fn sky_volume_texture(device: &RenderDevice, queue: &RenderQueue, tex: &TexFile) -> Result<Texture, String> {
    if !tex.is_volume() {
        return Err(format!("not a volume texture (depth {})", tex.header.depth));
    }
    let format = match tex.gpu_format() {
        Some(GpuFormat::Bgra8Unorm) => TextureFormat::Bgra8Unorm,
        Some(GpuFormat::R8Unorm) => TextureFormat::R8Unorm,
        other => return Err(format!("no 3D upload for {other:?}")),
    };
    let mips: Vec<&[u8]> = tex.complete_mips().map(|m| m.data.as_slice()).collect();
    if mips.is_empty() {
        return Err("no complete mip level".into());
    }
    Ok(device.create_texture_with_data(
        queue,
        &TextureDescriptor {
            label: Some("xivsim_sky_volume"),
            size: Extent3d { width: tex.width(), height: tex.height(), depth_or_array_layers: tex.depth() },
            mip_level_count: mips.len() as u32,
            sample_count: 1,
            dimension: TextureDimension::D3,
            format,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        },
        TextureDataOrder::MipMajor,
        &mips.concat(),
    ))
}
