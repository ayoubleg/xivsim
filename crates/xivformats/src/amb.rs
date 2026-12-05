//! `.amb` spherical-harmonics ambient light of an `EnvLocation` (`SHAmbientLightAssetPath`).
//!
//! Source: `ref/model_port/15_ambient.md` §1 and `12_arena_lights_ambient.md` §2 (reverse-26/30), the only description
//! of the format: magic `AMB\0` (`0x424d41`), version 1, a header of 43 dwords (172 bytes, flags at words 12..19), then
//! keys of 28 floats (112 bytes): 27 SH L2 coefficients (3 channels x 9, R then G then B, real basis Y00..Y22 in file
//! order) and one float the notes call "time" (0.0 in TEA). Proven for the size (172 + 6 x 112 = 844 for
//! `evl8097323.amb`), INFERRED for the split of a key; the header words are kept as stored, not interpreted.
//! The global default `bgcommon/nature/sky/ambient/skylight.amb` has another, indexed structure (592 `{id, units, first
//! unit}` entries then 7424 units of 108 bytes, see `tests/level.rs`; not decoded): it is refused here with
//! [`crate::FormatError::Unsupported`].

use crate::bytes::{f32_at, u32_at};
use crate::{FormatError, Result};

const F: &str = "AMB";
pub const HEADER_SIZE: usize = 172;
pub const KEY_SIZE: usize = 112;

/// One key: `sh[channel][k]`, channel 0 = R, 1 = G, 2 = B; `k` = 0..9 in the file order (Y00, Y1-1, Y10, Y11, Y2-2,
/// Y2-1, Y20, Y21, Y22 by the inference of 15_ambient.md §4, which reproduces its table).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AmbKey {
    pub sh: [[f32; 9]; 3],
    pub time: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AmbFile {
    pub magic: u32,
    pub version: u32,
    /// The 43 header dwords as stored (magic and version included).
    pub header: Vec<u32>,
    pub keys: Vec<AmbKey>,
}

impl AmbFile {
    pub fn parse(d: &[u8]) -> Result<AmbFile> {
        let magic = u32_at(d, 0).ok_or_else(|| FormatError::invalid(F, "file shorter than 4 bytes"))?;
        if magic != 0x424d41 {
            return Err(FormatError::invalid(F, format!("magic {magic:#x}, expected 0x424d41 (\"AMB\")")));
        }
        if d.len() < HEADER_SIZE || (d.len() - HEADER_SIZE) % KEY_SIZE != 0 {
            return Err(FormatError::unsupported(
                F,
                format!("size {} is not {HEADER_SIZE} + n x {KEY_SIZE} (only the EnvLocation layout of 15_ambient.md is known)", d.len()),
            ));
        }
        let header: Vec<u32> = (0..HEADER_SIZE / 4).map(|i| u32_at(d, 4 * i).unwrap_or(0)).collect();
        let n = (d.len() - HEADER_SIZE) / KEY_SIZE;
        let mut keys = Vec::with_capacity(n);
        for k in 0..n {
            let base = HEADER_SIZE + k * KEY_SIZE;
            let mut sh = [[0.0f32; 9]; 3];
            for (c, ch) in sh.iter_mut().enumerate() {
                for (i, v) in ch.iter_mut().enumerate() {
                    *v = f32_at(d, base + 4 * (c * 9 + i)).unwrap_or(0.0);
                }
            }
            keys.push(AmbKey { sh, time: f32_at(d, base + 108).unwrap_or(0.0) });
        }
        Ok(AmbFile { magic, version: header[1], header, keys })
    }

    pub fn read(src: &impl crate::GameSource, game_path: &str) -> Result<AmbFile> {
        Self::parse(&src.read(game_path)?)
    }
}

/// Real SH L2 basis constants in the file order (standard real spherical harmonics).
pub const SH_BASIS: [f32; 5] = [0.282_095, 0.488_603, 1.092_548, 0.315_392, 0.546_274];

/// Irradiance-like value `sum_k c_k Y_k(n)` of one channel for a unit normal `n` (15_ambient.md §4, INFERRED: basis
/// in file order, scale 1). Reproduces the table of that section (`up`: R 0.0194).
pub fn eval_sh(c: &[f32; 9], n: [f32; 3]) -> f32 {
    let [x, y, z] = n;
    let b = SH_BASIS;
    c[0] * b[0] + c[1] * b[1] * y + c[2] * b[1] * z + c[3] * b[1] * x + c[4] * b[2] * x * y + c[5] * b[2] * y * z
        + c[6] * b[3] * (3.0 * z * z - 1.0)
        + c[7] * b[2] * x * z
        + c[8] * b[4] * (x * x - y * y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eval_reproduces_the_reference_table() {
        // key 1, channel R of evl8097323.amb (15_ambient.md section 1) and its table (section 4)
        let r = [0.0590, -0.0032, 0.0165, -0.0010, -0.0001, 0.0065, 0.0004, -0.0006, -0.0081];
        assert!((eval_sh(&r, [0.0, 1.0, 0.0]) - 0.0194).abs() < 1e-4);
        assert!((eval_sh(&r, [0.0, 0.0, 1.0]) - 0.0249).abs() < 1e-4);
        assert!((eval_sh(&r, [0.0, 0.0, -1.0]) - 0.0088).abs() < 1e-4);
        assert!((eval_sh(&r, [1.0, 0.0, 0.0]) - 0.0116).abs() < 1e-4);
    }

    #[test]
    fn rejects_other_layouts() {
        let mut d = vec![0u8; 200];
        d[0..4].copy_from_slice(&0x424d41u32.to_le_bytes());
        assert!(matches!(AmbFile::parse(&d), Err(FormatError::Unsupported { .. })));
        assert!(AmbFile::parse(&[1, 2, 3, 4]).is_err());
    }
}
