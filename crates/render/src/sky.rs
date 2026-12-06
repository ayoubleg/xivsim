//! Sky volume textures (`bgcommon/nature/sky/texture/sky_NNN.tex`, A8R8G8B8 3D, 6 mips; docs/tech/decor-re/skybox.md) as
//! GPU 3D textures, and the `cSkyParam` words of `Sky.shcd` ([`sky_params`]); the sampling is `post.wgsl` `encode_sky`.

use bevy::math::Vec3;
use bevy::render::{
    render_resource::{
        Extent3d, Texture, TextureDataOrder, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages,
    },
    renderer::{RenderDevice, RenderQueue},
};
use xivsim_xivformats::tex::{GpuFormat, TexFile};

/// `cSkyParam` of `Sky.shcd` (sky-shader.md "Remplissage de cSkyParam"), the five vec4 the shader reads for one volume `A`
/// (c21..c25; the second volume of `Sky2.shcd` is not drawn: a weather change switches the volume at once).
/// `sun` = c21.xyz: the writer is the game's astronomical model, no file holds it (placeholder [`crate::bg::fog::SUN_DIR`],
/// NOT PROVEN). `time` = the ENVB key time (seconds of the day, kind 13 word p0). `e` = 1, `wA` = 1 (no blend between two
/// skies), `mA` = 1 (the ctor default `S+0xc`), `o` = 0 (`s` = `*(M+8)+0x54` of an object that is null in the listing's
/// "0 si `M+8` est nul" case). `c25` = `mix`, the mix colour and weight: PROVEN to be `(v0, v1, v2, v8)` of the fog state, i.e.
/// the fog colour 1 (kind 13, bytes at key + p1 / 255) and the key word `p6` (parser 140084160, `v8` = `S+0xe0`; r37_decomp.c
/// l.655-658 copies `S+0xc0, +0xc4, +0xc8, +0xe0` to `Ev+0x300..0x30c` = `M+0x7e0..0x7ec`, r16_d.c l.1297-1304 to `R+0x44cc..0x44d8`,
/// which `cSkyParam` carries as `e * rgb` and `w`); `None` = the weather has no fog key (the volume colour is written as is).
/// Slice axis: `w = (n tau + 0.5) / D`, `tau = time / 86400`, `n` = 24 for the sky ids below 100 (table value read in the exe,
/// sky-shader.md) and the volume depth `D` for the others (`D` = 2 for 105, 146, 170: the table value of 105 is 2).
pub fn sky_params(id: u32, time: f32, size: (u32, u32, u32), sun: [f32; 3], mix: [f32; 4]) -> [[f32; 4]; 5] {
    let (w, h, d) = (size.0.max(1) as f32, size.1.max(1) as f32, size.2.max(1) as f32);
    let s = Vec3::from(sun).normalize_or_zero();
    let n = if id < 100 { 24.0 } else { d };
    let tau = time / 86400.0;
    [
        [s.x, s.y, s.z, 0.0],
        [0.5, (h - 0.5) / h, 0.5, (h - 0.5) / h],
        [0.5 * (w - 1.0).max(1.0) / w, -(h - 1.0).max(1.0) / h, 0.0, 0.0],
        [(n * tau + 0.5) / d, 0.0, 1.0, 0.0],
        mix,
    ]
}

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

#[cfg(test)]
mod tests {
    use super::*;

    /// c25 is the fog colour 1 and the key word p6 (`v0..v2`, `v8`), carried unchanged; the slice axis follows the key time.
    #[test]
    fn c25_is_fog_colour_and_p6() {
        let c = sky_params(1, 57600.0, (8, 32, 32), [0.0, 1.0, 0.0], [1.0, 172.0 / 255.0, 76.0 / 255.0, 0.0]);
        assert_eq!(c[4], [1.0, 172.0 / 255.0, 76.0 / 255.0, 0.0]);
        // id < 100: n = 24, D = 32: (24 * 16/24 + 0.5) / 32 = slice 16
        assert!((c[3][0] - 16.5 / 32.0).abs() < 1e-6);
    }

    /// The DSR files: p6 of the entries (weight of the mix colour; >= 1 selects the game's Clear pass).
    #[test]
    fn dsr_p6_weights() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/dsr/game/bgcommon/env/global/ffxiv_genv/genv_roc_r1/genv_r1_fld/genv_r1fz.envb");
        let Ok(bytes) = std::fs::read(path) else { return };
        let f = xivsim_xivformats::envb::EnvbFile::parse(&bytes).unwrap();
        let w = |id: u32| f.entries[&id].fog.unwrap().v[8];
        for id in [1, 2, 3, 44, 47, 59] {
            assert_eq!(w(id), 0.0, "entry {id}");
        }
        for id in [45, 46] {
            assert_eq!(w(id), 1.0, "entry {id}");
        }
    }
}
