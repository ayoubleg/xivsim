//! TEX / ATEX textures (`.atex` is the same format as `.tex`; `VfxExport.cs:20` reads them with Lumina's `TexFile`).
//!
//! Layout (Lumina `TexFile.TexHeader`, also physis `tex.rs` and FFXIVClientStructs `Texture.cs` for the format codes):
//! an 80-byte header
//!
//! | off | size | field |
//! |---|---|---|
//! | 0 | u32 | attribute flags (`0x0080_0000` = 2D texture) |
//! | 4 | u32 | format code ([`TexFormat`]) |
//! | 8 | u16 x 3 | width, height, depth |
//! | 14 | u8 | mip level count |
//! | 15 | u8 | array size |
//! | 16 | u32 x 3 | LoD offsets (mip index of each LoD) |
//! | 28 | u32 x 13 | file offset of each mip level (0 = unused) |
//!
//! then the mip levels, largest first, stored as the GPU expects them (block-compressed formats as 4x4 blocks).
//!
//! The GPU path uploads the stored bytes unchanged ([`TexFile::gpu_format`], [`TexFile::mip`]); [`TexFile::decode_rgba8`]
//! is the CPU fallback (no BC support, tests, tools). Decoders are written here (no dependency): A8/L8, BGRA 4444, 5551,
//! 8888, BC1, BC2, BC3, BC4, BC5. The 51 spike textures use A8, BC1 and BC3 only (docs/tech/xivformats.md).

use crate::bytes::{u16_at, u32_at};
use crate::{FormatError, Result};

pub const HEADER_SIZE: usize = 80;
const MAX_MIPS: usize = 13;

/// Format codes (FFXIVClientStructs `Texture.cs` `TextureFormat`; the subset Lumina `TexFile` decodes, plus the
/// others as `Other`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TexFormat {
    L8,
    A8,
    B4G4R4A4,
    B5G5R5A1,
    B8G8R8A8,
    B8G8R8X8,
    R16G16B16A16F,
    R32G32B32A32F,
    Bc1,
    Bc2,
    Bc3,
    Bc4,
    Bc5,
    Bc6h,
    Bc7,
    /// Any other code (kept as read).
    Other(u32),
}

impl TexFormat {
    pub fn from_code(code: u32) -> TexFormat {
        match code {
            0x1130 => TexFormat::L8,
            0x1131 => TexFormat::A8,
            0x1440 => TexFormat::B4G4R4A4,
            0x1441 => TexFormat::B5G5R5A1,
            0x1450 => TexFormat::B8G8R8A8,
            0x1451 => TexFormat::B8G8R8X8,
            0x2460 => TexFormat::R16G16B16A16F,
            0x2470 => TexFormat::R32G32B32A32F,
            0x3420 => TexFormat::Bc1,
            0x3430 => TexFormat::Bc2,
            0x3431 => TexFormat::Bc3,
            0x6120 => TexFormat::Bc4,
            0x6230 => TexFormat::Bc5,
            0x6330 => TexFormat::Bc6h,
            0x6432 => TexFormat::Bc7,
            c => TexFormat::Other(c),
        }
    }
    pub fn code(&self) -> u32 {
        match self {
            TexFormat::L8 => 0x1130,
            TexFormat::A8 => 0x1131,
            TexFormat::B4G4R4A4 => 0x1440,
            TexFormat::B5G5R5A1 => 0x1441,
            TexFormat::B8G8R8A8 => 0x1450,
            TexFormat::B8G8R8X8 => 0x1451,
            TexFormat::R16G16B16A16F => 0x2460,
            TexFormat::R32G32B32A32F => 0x2470,
            TexFormat::Bc1 => 0x3420,
            TexFormat::Bc2 => 0x3430,
            TexFormat::Bc3 => 0x3431,
            TexFormat::Bc4 => 0x6120,
            TexFormat::Bc5 => 0x6230,
            TexFormat::Bc6h => 0x6330,
            TexFormat::Bc7 => 0x6432,
            TexFormat::Other(c) => *c,
        }
    }
    /// (block width/height in pixels, bytes per block). Uncompressed formats have 1x1 blocks. `None` = unknown size.
    pub fn block(&self) -> Option<(u32, usize)> {
        Some(match self {
            TexFormat::L8 | TexFormat::A8 => (1, 1),
            TexFormat::B4G4R4A4 | TexFormat::B5G5R5A1 => (1, 2),
            TexFormat::B8G8R8A8 | TexFormat::B8G8R8X8 => (1, 4),
            TexFormat::R16G16B16A16F => (1, 8),
            TexFormat::R32G32B32A32F => (1, 16),
            TexFormat::Bc1 | TexFormat::Bc4 => (4, 8),
            TexFormat::Bc2 | TexFormat::Bc3 | TexFormat::Bc5 | TexFormat::Bc6h | TexFormat::Bc7 => (4, 16),
            TexFormat::Other(_) => return None,
        })
    }
    /// Byte size of one 2D surface of `w` x `h` pixels.
    pub fn surface_size(&self, w: u32, h: u32) -> Option<usize> {
        let (b, bytes) = self.block()?;
        // 64-bit arithmetic and a checked result: the size of a hostile header (65535 x 65535 x 16 bytes) overflows a 32-bit usize
        let blocks = w.max(1).div_ceil(b) as u64 * h.max(1).div_ceil(b) as u64;
        usize::try_from(blocks * bytes as u64).ok()
    }
}

/// How to upload the stored bytes to the GPU unchanged. Names follow `wgpu::TextureFormat` (this crate does not
/// depend on wgpu). `None` from [`TexFile::gpu_format`] = decode on the CPU instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuFormat {
    /// One channel. For A8 the game samples (0, 0, 0, a) (H44 `a8_zero`, brief §5): the shader maps r -> alpha.
    /// For L8: (l, l, l, 1).
    R8Unorm,
    Bgra8Unorm,
    Rgba16Float,
    Rgba32Float,
    Bc1RgbaUnorm,
    Bc2RgbaUnorm,
    Bc3RgbaUnorm,
    Bc4RUnorm,
    Bc5RgUnorm,
    Bc6hRgbUfloat,
    Bc7RgbaUnorm,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TexHeader {
    pub attribute: u32,
    pub format: TexFormat,
    pub width: u16,
    pub height: u16,
    pub depth: u16,
    pub mip_count: u8,
    pub array_size: u8,
    pub lod_offsets: [u32; 3],
    pub mip_offsets: [u32; MAX_MIPS],
}

/// One stored mip level.
#[derive(Clone, Debug, PartialEq)]
pub struct MipLevel {
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    /// File offset of the level.
    pub offset: usize,
    /// The stored bytes (`depth` surfaces; truncated when the file ends early, see [`MipLevel::complete`]).
    pub data: Vec<u8>,
    /// Whether the file held the full computed size of the level.
    pub complete: bool,
}

/// A TEX / ATEX file.
#[derive(Clone, Debug, PartialEq)]
pub struct TexFile {
    pub header: TexHeader,
    pub mips: Vec<MipLevel>,
    /// The whole file (header and any bytes not covered by a mip level stay available).
    pub bytes: Vec<u8>,
}

impl TexFile {
    pub fn parse(bytes: &[u8]) -> Result<TexFile> {
        if bytes.len() < HEADER_SIZE {
            return Err(FormatError::invalid("TEX", format!("{} bytes, shorter than the 80-byte header", bytes.len())));
        }
        let r32 = |o| u32_at(bytes, o).unwrap_or(0);
        let r16 = |o| u16_at(bytes, o).unwrap_or(0);
        let mut mip_offsets = [0u32; MAX_MIPS];
        for (i, m) in mip_offsets.iter_mut().enumerate() {
            *m = r32(28 + 4 * i);
        }
        let header = TexHeader {
            attribute: r32(0),
            format: TexFormat::from_code(r32(4)),
            width: r16(8),
            height: r16(10),
            depth: r16(12),
            mip_count: bytes[14],
            array_size: bytes[15],
            lod_offsets: [r32(16), r32(20), r32(24)],
            mip_offsets,
        };
        if header.width == 0 || header.height == 0 {
            return Err(FormatError::invalid("TEX", "zero width or height"));
        }
        let mut mips = Vec::new();
        if header.format.block().is_some() {
            let count = (header.mip_count as usize).clamp(1, MAX_MIPS);
            let mut next = HEADER_SIZE;
            let mut copied = 0usize;
            for level in 0..count {
                let w = (header.width as u32 >> level).max(1);
                let h = (header.height as u32 >> level).max(1);
                let d = (header.depth.max(1) as u32 >> level).max(1);
                // a size that does not fit in memory is a size the file cannot hold: the level is then truncated (and so is refused when it is the first)
                let size = header.format.surface_size(w, h).and_then(|s| s.checked_mul(d as usize)).unwrap_or(usize::MAX);
                // Offsets of the header when set; else the level follows the previous one.
                let off = match header.mip_offsets[level] {
                    0 if level > 0 => next,
                    o => o as usize,
                };
                if off >= bytes.len() {
                    break; // mip count larger than the stored chain
                }
                let end = off.saturating_add(size).min(bytes.len());
                // the levels of a real file do not overlap: the bytes kept never exceed the file's (offsets that all point at the start
                // would otherwise copy the whole file once per level)
                copied += end - off;
                if copied > bytes.len() {
                    break;
                }
                mips.push(MipLevel {
                    width: w,
                    height: h,
                    depth: d,
                    offset: off,
                    data: bytes[off..end].to_vec(),
                    complete: end - off == size,
                });
                next = off.saturating_add(size);
            }
            if mips.first().map(|m| !m.complete).unwrap_or(true) {
                return Err(FormatError::invalid("TEX", "the first mip level is truncated"));
            }
        }
        Ok(TexFile { header, mips, bytes: bytes.to_vec() })
    }

    pub fn load(source: &impl crate::GameSource, game_path: &str) -> Result<TexFile> {
        TexFile::parse(&source.read(game_path)?)
    }

    pub fn width(&self) -> u32 {
        self.header.width as u32
    }
    pub fn height(&self) -> u32 {
        self.header.height as u32
    }

    /// Depth in texels (1 for a 2D texture; the header stores 0 or 1 for those).
    pub fn depth(&self) -> u32 {
        self.header.depth.max(1) as u32
    }

    /// Whether this is a volume (3D) texture: depth > 1. Each mip level then holds `depth` slices of `width` x `height`
    /// (depth halves per level like the other axes, min 1), slice after slice, x fastest then y then z (measured on
    /// `sky_*.tex`: the sizes of the six levels sum to the file size).
    pub fn is_volume(&self) -> bool {
        self.header.depth > 1
    }

    /// Raw 4 bytes (B, G, R, A for B8G8R8A8) of the texel (x, y, z) at `level`, for 4-byte-per-texel formats.
    pub fn texel4(&self, level: usize, x: u32, y: u32, z: u32) -> Option<[u8; 4]> {
        let m = self.mips.get(level)?;
        if self.header.format.block()? != (1, 4) || x >= m.width || y >= m.height || z >= m.depth {
            return None;
        }
        let i = ((z * m.height + y) * m.width + x) as usize * 4;
        m.data.get(i..i + 4)?.try_into().ok()
    }

    /// Complete mip levels, largest first (what can be uploaded).
    pub fn complete_mips(&self) -> impl Iterator<Item = &MipLevel> {
        self.mips.iter().take_while(|m| m.complete)
    }

    /// Stored bytes of a mip level.
    pub fn mip(&self, level: usize) -> Option<&[u8]> {
        self.mips.get(level).map(|m| m.data.as_slice())
    }

    /// The GPU format that takes the stored bytes unchanged, `None` when there is none (decode instead).
    /// Block-compressed formats need the `TEXTURE_COMPRESSION_BC` feature (desktop; on the web, WebGPU
    /// `texture-compression-bc`); without it, use [`TexFile::decode_rgba8`].
    pub fn gpu_format(&self) -> Option<GpuFormat> {
        Some(match self.header.format {
            TexFormat::L8 | TexFormat::A8 => GpuFormat::R8Unorm,
            TexFormat::B8G8R8A8 | TexFormat::B8G8R8X8 => GpuFormat::Bgra8Unorm,
            TexFormat::R16G16B16A16F => GpuFormat::Rgba16Float,
            TexFormat::R32G32B32A32F => GpuFormat::Rgba32Float,
            TexFormat::Bc1 => GpuFormat::Bc1RgbaUnorm,
            TexFormat::Bc2 => GpuFormat::Bc2RgbaUnorm,
            TexFormat::Bc3 => GpuFormat::Bc3RgbaUnorm,
            TexFormat::Bc4 => GpuFormat::Bc4RUnorm,
            TexFormat::Bc5 => GpuFormat::Bc5RgUnorm,
            TexFormat::Bc6h => GpuFormat::Bc6hRgbUfloat,
            TexFormat::Bc7 => GpuFormat::Bc7RgbaUnorm,
            TexFormat::B4G4R4A4 | TexFormat::B5G5R5A1 | TexFormat::Other(_) => return None,
        })
    }

    /// Number of layers of a 2D array texture (the header's array size; 1 for a plain texture).
    pub fn layers(&self) -> u32 {
        self.header.array_size.max(1) as u32
    }

    /// Decodes layer `layer` of mip `level` of an array texture to RGBA8 (the game stores each level as all its layers one after
    /// the other: `tile_orb_array.tex` 64 layers of 64 x 64 BC7, level 1 at the header offset 262224 = 80 + 64 x 4096). The
    /// level offsets are the header's, as `chara/common/texture/{tile_orb,tile_norm,sphere_d}_array.tex` store them.
    pub fn decode_array_rgba8(&self, level: usize, layer: u32) -> Result<Vec<u8>> {
        let (w, h) = ((self.width() >> level).max(1), (self.height() >> level).max(1));
        let size = self.header.format.surface_size(w, h).ok_or_else(|| FormatError::invalid("TEX", "format without a size"))?;
        let off = match self.header.mip_offsets.get(level) {
            Some(&o) if o != 0 || level == 0 => (if level == 0 && o == 0 { HEADER_SIZE } else { o as usize }) + layer as usize * size,
            _ => return Err(FormatError::invalid("TEX", format!("no mip level {level}"))),
        };
        let src = self.bytes.get(off..off + size).ok_or_else(|| FormatError::invalid("TEX", format!("layer {layer} of level {level} is truncated")))?;
        decode_surface(self.header.format, src, w, h)
    }

    /// Decodes a mip level (first depth slice) to RGBA8, rows top to bottom.
    ///
    /// Channel meaning follows what the game samples: A8 -> (0, 0, 0, a) (H44 `a8_zero`; also what Lumina gives,
    /// `VfxExport.cs:16-17`), L8 -> (l, l, l, 255), B8G8R8X8 -> alpha 255, BC4 -> (r, 0, 0, 255), BC5 -> (r, g, 0, 255).
    pub fn decode_rgba8(&self, level: usize) -> Result<Vec<u8>> {
        let m = self
            .mips
            .get(level)
            .ok_or_else(|| FormatError::invalid("TEX", format!("no mip level {level}")))?;
        if !m.complete {
            return Err(FormatError::invalid("TEX", format!("mip level {level} is truncated")));
        }
        decode_surface(self.header.format, &m.data, m.width, m.height)
    }
}

/// Decodes one surface of `w` x `h` pixels to RGBA8.
pub fn decode_surface(format: TexFormat, src: &[u8], w: u32, h: u32) -> Result<Vec<u8>> {
    let need = format
        .surface_size(w, h)
        .ok_or_else(|| FormatError::unsupported("TEX", format!("format {:#x}", format.code())))?;
    if src.len() < need {
        return Err(FormatError::invalid("TEX", "surface data too short"));
    }
    // the source holds at least `need` bytes, so the output is at most 8 times that (BC1: 8 bytes for 16 texels of 4 bytes): bounded by the file
    let (w, h) = (w as usize, h as usize);
    let n = w.checked_mul(h).filter(|n| n.checked_mul(4).is_some()).ok_or_else(|| FormatError::invalid("TEX", "surface too large"))?;
    let mut out = vec![0u8; n * 4];
    match format {
        TexFormat::A8 => {
            for i in 0..n {
                out[i * 4 + 3] = src[i];
            }
        }
        TexFormat::L8 => {
            for i in 0..n {
                out[i * 4..i * 4 + 4].copy_from_slice(&[src[i], src[i], src[i], 255]);
            }
        }
        TexFormat::B8G8R8A8 | TexFormat::B8G8R8X8 => {
            let opaque = format == TexFormat::B8G8R8X8;
            for i in 0..n {
                let p = &src[i * 4..i * 4 + 4];
                out[i * 4..i * 4 + 4].copy_from_slice(&[p[2], p[1], p[0], if opaque { 255 } else { p[3] }]);
            }
        }
        TexFormat::B4G4R4A4 => {
            for i in 0..n {
                let v = u16::from_le_bytes([src[i * 2], src[i * 2 + 1]]);
                let c = |s: u16| (((v >> s) & 0xf) as u8) * 17;
                out[i * 4..i * 4 + 4].copy_from_slice(&[c(8), c(4), c(0), c(12)]);
            }
        }
        TexFormat::B5G5R5A1 => {
            for i in 0..n {
                let v = u16::from_le_bytes([src[i * 2], src[i * 2 + 1]]);
                let c = |s: u16| expand5(((v >> s) & 0x1f) as u8);
                out[i * 4..i * 4 + 4].copy_from_slice(&[c(10), c(5), c(0), if v & 0x8000 != 0 { 255 } else { 0 }]);
            }
        }
        TexFormat::Bc1 | TexFormat::Bc2 | TexFormat::Bc3 | TexFormat::Bc4 | TexFormat::Bc5 | TexFormat::Bc7 => {
            let (_, bsize) = format.block().unwrap();
            let bw = w.div_ceil(4);
            let bh = h.div_ceil(4);
            let mut block = [[0u8; 4]; 16];
            for by in 0..bh {
                for bx in 0..bw {
                    let b = &src[(by * bw + bx) * bsize..][..bsize];
                    match format {
                        TexFormat::Bc1 => bc::decode_bc1(b, &mut block),
                        TexFormat::Bc2 => bc::decode_bc2(b, &mut block),
                        TexFormat::Bc3 => bc::decode_bc3(b, &mut block),
                        TexFormat::Bc4 => bc::decode_bc4(b, &mut block),
                        TexFormat::Bc7 => crate::bc7::decode_bc7(b, &mut block),
                        _ => bc::decode_bc5(b, &mut block),
                    }
                    for py in 0..4 {
                        let y = by * 4 + py;
                        if y >= h {
                            break;
                        }
                        for px in 0..4 {
                            let x = bx * 4 + px;
                            if x >= w {
                                break;
                            }
                            out[(y * w + x) * 4..][..4].copy_from_slice(&block[py * 4 + px]);
                        }
                    }
                }
            }
        }
        _ => {
            return Err(FormatError::unsupported(
                "TEX",
                format!("no CPU decoder for format {:#x} (upload it with gpu_format)", format.code()),
            ))
        }
    }
    Ok(out)
}

/// 5-bit to 8-bit by bit replication.
fn expand5(v: u8) -> u8 {
    (v << 3) | (v >> 2)
}

/// Block decoders. 565 expanded by bit replication, interpolated colours with truncating integer division
/// `(2a + b) / 3`, `(a + b) / 2` in BC1 3-colour mode (index 3 = transparent black) (libsquish `colourblock.cpp`
/// `DecompressColour`); 8-value channel blocks (BC3 alpha, BC4, BC5) interpolated with ROUNDED division
/// `((7-i)a + i b + 3) / 7` and `((5-i)a + i b + 2) / 5`, plus 0 and 255 in 6-value mode.
///
/// Measured, not assumed: with these rules the 51 spike textures (36 BC1, 7 BC3, 8 A8) decode bit-identical to the
/// PNGs written from Lumina's `TexFile` (`tests/spike_tex.rs`). Truncating the alpha division (libsquish `alpha.cpp`)
/// gave off-by-one alpha in 6 of the 7 BC3 files. BC2/BC4/BC5 have no reference file yet (none in the spike set).
pub mod bc {
    fn rgb565(v: u16) -> [u8; 3] {
        let r = ((v >> 11) & 0x1f) as u8;
        let g = ((v >> 5) & 0x3f) as u8;
        let b = (v & 0x1f) as u8;
        [(r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2)]
    }

    /// Colour part of BC1/2/3. `bc1` enables the 3-colour mode when c0 <= c1.
    fn colour_block(b: &[u8], bc1: bool, out: &mut [[u8; 4]; 16]) {
        let c0 = u16::from_le_bytes([b[0], b[1]]);
        let c1 = u16::from_le_bytes([b[2], b[3]]);
        let a = rgb565(c0);
        let bb = rgb565(c1);
        let mut pal = [[0u8; 4]; 4];
        pal[0] = [a[0], a[1], a[2], 255];
        pal[1] = [bb[0], bb[1], bb[2], 255];
        if bc1 && c0 <= c1 {
            for i in 0..3 {
                pal[2][i] = ((a[i] as u16 + bb[i] as u16) / 2) as u8;
            }
            pal[2][3] = 255;
            pal[3] = [0, 0, 0, 0];
        } else {
            for i in 0..3 {
                pal[2][i] = ((2 * a[i] as u16 + bb[i] as u16) / 3) as u8;
                pal[3][i] = ((a[i] as u16 + 2 * bb[i] as u16) / 3) as u8;
            }
            pal[2][3] = 255;
            pal[3][3] = 255;
        }
        let idx = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
        for (i, px) in out.iter_mut().enumerate() {
            *px = pal[((idx >> (2 * i)) & 3) as usize];
        }
    }

    /// BC4-style 8-value channel block (also BC3 alpha, BC5 channels).
    fn channel_block(b: &[u8]) -> [u8; 16] {
        let a0 = b[0] as u32;
        let a1 = b[1] as u32;
        let mut pal = [0u8; 8];
        pal[0] = a0 as u8;
        pal[1] = a1 as u8;
        if a0 > a1 {
            for i in 1..7u32 {
                pal[i as usize + 1] = (((7 - i) * a0 + i * a1 + 3) / 7) as u8;
            }
        } else {
            for i in 1..5u32 {
                pal[i as usize + 1] = (((5 - i) * a0 + i * a1 + 2) / 5) as u8;
            }
            pal[6] = 0;
            pal[7] = 255;
        }
        let mut bits: u64 = 0;
        for (i, v) in b[2..8].iter().enumerate() {
            bits |= (*v as u64) << (8 * i);
        }
        let mut out = [0u8; 16];
        for (i, o) in out.iter_mut().enumerate() {
            *o = pal[((bits >> (3 * i)) & 7) as usize];
        }
        out
    }

    pub fn decode_bc1(b: &[u8], out: &mut [[u8; 4]; 16]) {
        colour_block(b, true, out);
    }

    pub fn decode_bc2(b: &[u8], out: &mut [[u8; 4]; 16]) {
        colour_block(&b[8..16], false, out);
        for (i, px) in out.iter_mut().enumerate() {
            let q = (b[i / 2] >> (4 * (i % 2))) & 0xf;
            px[3] = q * 17;
        }
    }

    pub fn decode_bc3(b: &[u8], out: &mut [[u8; 4]; 16]) {
        colour_block(&b[8..16], false, out);
        let a = channel_block(&b[0..8]);
        for (px, a) in out.iter_mut().zip(a) {
            px[3] = a;
        }
    }

    pub fn decode_bc4(b: &[u8], out: &mut [[u8; 4]; 16]) {
        let r = channel_block(&b[0..8]);
        for (px, r) in out.iter_mut().zip(r) {
            *px = [r, 0, 0, 255];
        }
    }

    pub fn decode_bc5(b: &[u8], out: &mut [[u8; 4]; 16]) {
        let r = channel_block(&b[0..8]);
        let g = channel_block(&b[8..16]);
        for i in 0..16 {
            out[i] = [r[i], g[i], 0, 255];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(format: u32, w: u16, h: u16, mips: u8) -> Vec<u8> {
        let mut v = vec![0u8; HEADER_SIZE];
        v[0..4].copy_from_slice(&0x0080_0000u32.to_le_bytes());
        v[4..8].copy_from_slice(&format.to_le_bytes());
        v[8..10].copy_from_slice(&w.to_le_bytes());
        v[10..12].copy_from_slice(&h.to_le_bytes());
        v[12..14].copy_from_slice(&1u16.to_le_bytes());
        v[14] = mips;
        v[28..32].copy_from_slice(&(HEADER_SIZE as u32).to_le_bytes());
        v
    }

    #[test]
    fn a8_mip_chain_and_decode() {
        let mut f = header(0x1131, 4, 2, 3);
        f.extend((0..8).map(|i| i as u8 * 10)); // 4x2
        f.extend([7, 8]); // 2x1
        f.extend([9]); // 1x1
        let t = TexFile::parse(&f).unwrap();
        assert_eq!(t.mips.len(), 3);
        assert_eq!((t.mips[1].width, t.mips[1].height, t.mips[1].data.clone()), (2, 1, vec![7, 8]));
        assert_eq!(t.gpu_format(), Some(GpuFormat::R8Unorm));
        let px = t.decode_rgba8(0).unwrap();
        assert_eq!(&px[4..8], &[0, 0, 0, 10]);
    }

    /// An array texture stores each level as all its layers in a row, at the header's level offsets (`tile_orb_array.tex`).
    #[test]
    fn array_layers_are_read_at_the_level_offsets() {
        let mut f = header(0x1131, 4, 2, 2);
        f[15] = 3; // three layers
        f[32..36].copy_from_slice(&((HEADER_SIZE + 24) as u32).to_le_bytes()); // level 1 after 3 x 8 bytes
        f.extend((0..24).map(|i| i as u8)); // level 0: layers of 4 x 2
        f.extend([100, 101, 102, 103]); // level 1: 2 x 1 = 2 bytes per layer
        let t = TexFile::parse(&f).unwrap();
        assert_eq!(t.layers(), 3);
        assert_eq!(t.decode_array_rgba8(0, 2).unwrap()[3], 16); // alpha of layer 2, texel 0
        assert_eq!(t.decode_array_rgba8(0, 1).unwrap()[7], 9);
        assert_eq!(t.decode_array_rgba8(1, 1).unwrap()[3], 102);
        assert!(t.decode_array_rgba8(0, 3).is_err());
    }

    #[test]
    fn bc1_modes() {
        // c0 = white > c1 = black: 4-colour mode
        let mut out = [[0u8; 4]; 16];
        bc::decode_bc1(&[0xff, 0xff, 0, 0, 0b11_10_01_00, 0, 0, 0], &mut out);
        assert_eq!(out[0], [255, 255, 255, 255]);
        assert_eq!(out[1], [0, 0, 0, 255]);
        assert_eq!(out[2], [170, 170, 170, 255]);
        assert_eq!(out[3], [85, 85, 85, 255]);
        // c0 <= c1: 3-colour mode, index 3 transparent
        bc::decode_bc1(&[0, 0, 0xff, 0xff, 0b11_10_01_00, 0, 0, 0], &mut out);
        assert_eq!(out[2], [127, 127, 127, 255]);
        assert_eq!(out[3], [0, 0, 0, 0]);
    }

    #[test]
    fn bc3_alpha_palette() {
        let mut b = [0u8; 16];
        b[0] = 255;
        b[1] = 0;
        // indices: pixel0 = 0, pixel1 = 1, pixel2 = 2 (first interpolated)
        b[2] = 0b10_001_000;
        let mut out = [[0u8; 4]; 16];
        bc::decode_bc3(&b, &mut out);
        assert_eq!(out[0][3], 255);
        assert_eq!(out[1][3], 0);
        assert_eq!(out[2][3], 219); // (6 * 255 + 3) / 7: rounded, as Lumina (tests/spike_tex.rs)
    }

    #[test]
    fn truncated_first_mip_is_an_error() {
        let mut f = header(0x3420, 8, 8, 1);
        f.extend([0u8; 10]);
        assert!(TexFile::parse(&f).is_err());
    }
}
