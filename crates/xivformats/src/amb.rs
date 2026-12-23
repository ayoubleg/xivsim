//! EnvLocation ambient spherical harmonics. In the 43-word header after the signature and version,
//! nine floats describe sky visibility and 32 key counts follow in the territory's LVB weather-slot
//! order. A key contains R, G, B (nine SH coefficients each) then seconds since midnight.
//! See docs/tech/decor-re/ambient-weather.md for the two tables and the fallback.
//! The indexed global `skylight.amb` uses a different layout (see tests/level.rs).

use crate::bytes::{f32_at, u16_at, u32_at};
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

/// Scene settings needed to select the ambient lighting of a territory.
/// Slot numbers are significant, even when some of the first slots are empty.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeatherSlots {
    pub ids: [u16; 32],
    /// Local time in seconds specified by these duty scenes.
    pub time: f32,
    /// Axial tilt in degrees (SCN1 scene settings +0x10).
    pub tilt: i32,
    /// Use the reduced camera light (scene settings +2).
    pub reduced_camera_light: bool,
    /// SCN1 settings +0x3b, copied by R32 14071780a to GraphicsConfig +0x6b.
    pub project_decals_on_water: bool,
}

impl WeatherSlots {
    pub fn from_lvb(d: &[u8]) -> Option<Self> {
        if d.get(..4)? != b"LVB1" || d.get(12..16)? != b"SCN1" {
            return None;
        }
        let settings = d.get(20..)?.get(u32_at(d, 28)? as usize..)?;
        let time = f32_at(settings, 60)?;
        let offset = u32_at(settings, 64)? as usize;
        if offset < 68 || !(0.0..=86_400.0).contains(&time) {
            return None;
        }
        let table = settings.get(offset..)?.get(..64)?;
        let ids = std::array::from_fn(|i| u16::from_le_bytes([table[2 * i], table[2 * i + 1]]));
        Some(Self {
            ids,
            time,
            tilt: u32_at(settings, 0x10)? as i32,
            reduced_camera_light: settings[2] != 0,
            project_decals_on_water: settings[0x3b] != 0,
        })
    }
}

/// Three channels of real L2 spherical harmonics in file order.
pub type AmbientSh = [[f32; 9]; 3];

impl AmbFile {
    pub fn sky_visibility(&self) -> Option<[f32; 9]> {
        let v = self.header.get(2..11)?;
        Some(std::array::from_fn(|i| f32::from_bits(v[i])))
    }

    /// The table is indexed by the weather's slot in the LVB, not by its id.
    /// Reject mismatched totals instead of reading another slot's keys.
    pub fn slot(&self, slot: usize) -> Option<&[AmbKey]> {
        let counts = self.header.get(11..43)?;
        let count = *counts.get(slot)? as usize;
        let sum = |v: &[u32]| v.iter().try_fold(0usize, |n, &x| n.checked_add(x as usize));
        if count == 0 || sum(counts)? != self.keys.len() {
            return None;
        }
        let offset = sum(&counts[..slot])?;
        self.keys.get(offset..offset + count)
    }

    /// Interpolate between adjacent keys, including the last-to-first interval over midnight.
    /// Sampled once on the CPU when the level loads, never in the fragment shader.
    pub fn sample(&self, slot: usize, time: f32) -> Option<AmbientSh> {
        let keys = self.slot(slot)?;
        let day = 86_400.0;
        if !time.is_finite()
            || keys.iter().any(|k| !(0.0..=day).contains(&k.time) || !k.sh.iter().flatten().all(|x| x.is_finite()))
            || keys.windows(2).any(|p| p[0].time >= p[1].time)
        {
            return None;
        }
        let time = time.rem_euclid(day);
        let right = keys.partition_point(|k| k.time <= time);
        let a = if right == 0 { keys.last()? } else { &keys[right - 1] };
        let b = keys.get(right).unwrap_or(&keys[0]);
        if keys.len() == 1 || time == a.time {
            return Some(a.sh);
        }
        let start = if right == 0 { a.time - day } else { a.time };
        let end = if right == keys.len() { b.time + day } else { b.time };
        let weight = (time - start) / (end - start);
        Some(std::array::from_fn(|c| std::array::from_fn(|i| a.sh[c][i] + weight * (b.sh[c][i] - a.sh[c][i]))))
    }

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

/// Indexed global sky lighting. The directory uses 16-bit ids and counts and a 32-bit
/// first-unit index. Unlike EnvLocation keys, the 27-float units have no time word.
/// The data stay borrowed so loading one territory does not copy all skies.
#[derive(Clone, Copy, Debug)]
pub struct SkyLights<'a> {
    entries: &'a [u8],
    units: &'a [u8],
}

impl<'a> SkyLights<'a> {
    pub fn parse(d: &'a [u8]) -> Option<Self> {
        if u32_at(d, 0)? != 0x424d41 || *d.get(7)? != 1 {
            return None;
        }
        let count = u16_at(d, 10)? as usize;
        let size = (u32_at(d, 12)? as usize).checked_mul(108)?;
        let end = 16 + 8 * count;
        let entries = d.get(16..end)?;
        let units = d.get(end..)?;
        if units.len() != size {
            return None;
        }
        Some(Self { entries, units })
    }

    pub fn sample(&self, id: u32, time: f32) -> Option<AmbientSh> {
        let id = u16::try_from(id).ok()?;
        let entry = self.entries.chunks_exact(8).find(|e| u16_at(e, 0) == Some(id))?;
        let count = u16_at(entry, 2)? as usize;
        let first = u32_at(entry, 4)? as usize;
        if count == 0 || !time.is_finite() || first.checked_add(count)? > self.units.len() / 108 {
            return None;
        }
        let phase = time.rem_euclid(86_400.0) * (count as f32 / 86_400.0);
        let i = phase as usize % count;
        let from = (first + i) * 108;
        let to = (first + (i + 1) % count) * 108;
        let mut sh = [[0.0; 9]; 3];
        for (k, out) in sh.iter_mut().flatten().enumerate() {
            let a = f32_at(self.units, from + k * 4)?;
            let b = f32_at(self.units, to + k * 4)?;
            *out = a + phase.fract() * (b - a);
            if !out.is_finite() {
                return None;
            }
        }
        Some(sh)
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
    fn lvb_offsets_are_relative_and_sparse() {
        let mut d = vec![0; 320];
        d[0..4].copy_from_slice(b"LVB1");
        d[12..16].copy_from_slice(b"SCN1");
        d[28..32].copy_from_slice(&64u32.to_le_bytes());
        d[144..148].copy_from_slice(&57_600f32.to_le_bytes());
        d[148..152].copy_from_slice(&172u32.to_le_bytes());
        d[260..262].copy_from_slice(&105u16.to_le_bytes());
        assert!(!WeatherSlots::from_lvb(&d).unwrap().project_decals_on_water);
        d[20 + 64 + 0x3b] = 1;
        let w = WeatherSlots::from_lvb(&d).unwrap();
        assert!(w.project_decals_on_water);
        assert_eq!(w.time, 57_600.0);
        assert_eq!(&w.ids[..4], &[0, 0, 105, 0]);
        assert!(WeatherSlots::from_lvb(&d[..319]).is_none());
        d[28..32].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(WeatherSlots::from_lvb(&d).is_none());
    }

    #[test]
    fn weather_groups_wrap_at_midnight_and_do_not_bleed_into_each_other() {
        let key = |time, v| AmbKey { time, sh: [[v; 9]; 3] };
        let mut a = AmbFile { magic: 0x424d41, version: 1, header: vec![0; 43], keys: vec![key(0.0, 4.0), key(21_600.0, 2.0), key(64_800.0, 6.0)] };
        a.header[2] = 0.125f32.to_bits();
        a.header[12] = 1;
        a.header[42] = 2;
        assert_eq!(a.sky_visibility().unwrap()[0], 0.125);
        assert_eq!(a.sample(1, 68_000.0), Some([[4.0; 9]; 3]));
        assert_eq!(a.sample(31, 0.0), Some([[4.0; 9]; 3]));
        assert_eq!(a.sample(31, -10_800.0), Some([[5.0; 9]; 3]));
        assert_eq!(a.sample(31, 32_400.0), Some([[3.0; 9]; 3]));
        assert_eq!(a.sample(31, 64_800.0), Some([[6.0; 9]; 3]));
        assert_eq!(a.sample(31, f32::NAN), None);
        for slot in [0, 2, 32, usize::MAX] {
            assert!(a.slot(slot).is_none());
        }
        a.header[40] = u32::MAX;
        assert!(a.slot(1).is_none());
    }

    #[test]
    fn global_sky_uses_unit_indices_and_interpolates_across_midnight() {
        let mut d = vec![0; 24 + 3 * 108];
        d[0..4].copy_from_slice(b"AMB\0");
        d[7] = 1;
        d[10..12].copy_from_slice(&1u16.to_le_bytes());
        d[12..16].copy_from_slice(&3u32.to_le_bytes());
        d[16..18].copy_from_slice(&332u16.to_le_bytes());
        d[18..20].copy_from_slice(&2u16.to_le_bytes());
        d[20..24].copy_from_slice(&1u32.to_le_bytes());
        for (i, dst) in d[24..].chunks_exact_mut(4).enumerate() {
            dst.copy_from_slice(&((i / 27) as f32).to_le_bytes());
        }
        let sky = SkyLights::parse(&d).unwrap();
        assert_eq!(sky.sample(332, 0.0), Some([[1.0; 9]; 3]));
        assert_eq!(sky.sample(332, 43_200.0), Some([[2.0; 9]; 3]));
        assert_eq!(sky.sample(332, 64_800.0), Some([[1.5; 9]; 3]));
        assert!(sky.sample(333, 0.0).is_none());
        assert!(SkyLights::parse(&d[0..d.len() - 1]).is_none());
        d[20..24].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(SkyLights::parse(&d).unwrap().sample(332, 0.0).is_none());
    }

    #[test]
    fn rejects_other_layouts() {
        let mut d = vec![0u8; 200];
        d[0..4].copy_from_slice(&0x424d41u32.to_le_bytes());
        assert!(matches!(AmbFile::parse(&d), Err(FormatError::Unsupported { .. })));
        assert!(AmbFile::parse(&[1, 2, 3, 4]).is_err());
    }
}
