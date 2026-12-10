//! `.eid` bind point tables (`chara/<kind>/<id>/skeleton/base/<base>/eid_<id><base>.eid`): attach points named by id,
//! each a bone name plus a local offset and rotation.
//!
//! Origin: `Waju-Sims/tools/XivExport/Vfx/VfxEid.cs` (versions 0001, 0101, 1101, 2101; record strides and field offsets
//! from its `switch`, header: magic at 0, ASCII version at 4, `u32` count at 8, records from 0x10). Versions 0001 /
//! 0101 / 1101 store the rotation in degrees, 2101 in radians; [`EidRecord::rotation_radians`] converts like the engine
//! (`* (float)(PI / 180)` in f32, `VfxEid.cs:31`).
//!
//! Nothing is dropped: the 4 magic bytes, the header word at 0x0C, each record's bytes as stored, and the bytes after the
//! last record.

use crate::cursor::Cursor;
use crate::{FormatError, Result};

const F: &str = "EID";

/// Rotation unit of a version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AngleUnit {
    Degrees,
    Radians,
}

/// Record layout of a version: (stride, name offset, name length, id offset, position offset, rotation offset, unit).
pub fn layout(version: &str) -> Option<(usize, usize, usize, usize, usize, usize, AngleUnit)> {
    use AngleUnit::*;
    Some(match version {
        "0001" => (0x2c, 0x1c, 16, 0, 4, 0x10, Degrees),
        "0101" => (0x30, 0, 16, 0x10, 0x14, 0x20, Degrees),
        "1101" => (0x40, 0, 32, 0x20, 0x24, 0x30, Degrees),
        "2101" => (0x40, 0, 32, 0x20, 0x24, 0x30, Radians),
        _ => return None,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct EidRecord {
    pub id: i32,
    /// Bone name (up to the first NUL of its fixed-size field).
    pub bone: String,
    pub position: [f32; 3],
    /// As stored (see [`EidFile::unit`]).
    pub rotation: [f32; 3],
    pub unit: AngleUnit,
    /// The record's bytes as stored.
    pub raw: Vec<u8>,
}

impl EidRecord {
    /// Euler rotation in radians (`VfxEid.cs:31,45-46`).
    pub fn rotation_radians(&self) -> [f32; 3] {
        const DEG_TO_RAD: f32 = (std::f64::consts::PI / 180.0) as f32;
        match self.unit {
            AngleUnit::Radians => self.rotation,
            AngleUnit::Degrees => self.rotation.map(|r| r * DEG_TO_RAD),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EidFile {
    pub magic: [u8; 4],
    /// The 4 ASCII characters at offset 4 (`0001`, `0101`, `1101`, `2101`).
    pub version: String,
    pub count: u32,
    /// Header word at 0x0C (not interpreted by the C# reader).
    pub header_unknown: u32,
    pub unit: AngleUnit,
    pub records: Vec<EidRecord>,
    pub tail: Vec<u8>,
}

impl EidFile {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut c = Cursor::new(bytes, F);
        let magic: [u8; 4] = c.bytes(4, "header")?.try_into().unwrap();
        let version = String::from_utf8_lossy(c.bytes(4, "header")?).into_owned();
        let count = c.u32("header")?;
        let header_unknown = c.u32("header")?;
        let (stride, name_off, name_len, id_off, pos_off, rot_off, unit) =
            layout(&version).ok_or_else(|| FormatError::unsupported(F, format!("version '{version}'")))?;
        // The count comes from an untrusted header: it must fit in the bytes that follow, before anything is reserved.
        let room = bytes.len().saturating_sub(c.pos) / stride.max(1);
        if count as usize > room {
            return Err(FormatError::invalid(F, format!("{count} records cannot fit in {} bytes", bytes.len())));
        }
        let mut records = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let r = c.bytes(stride, "record")?;
            let name = &r[name_off..name_off + name_len];
            let end = name.iter().position(|&b| b == 0).unwrap_or(name_len);
            let f = |o: usize| f32::from_le_bytes(r[o..o + 4].try_into().unwrap());
            records.push(EidRecord {
                id: i32::from_le_bytes(r[id_off..id_off + 4].try_into().unwrap()),
                bone: String::from_utf8_lossy(&name[..end]).into_owned(),
                position: [f(pos_off), f(pos_off + 4), f(pos_off + 8)],
                rotation: [f(rot_off), f(rot_off + 4), f(rot_off + 8)],
                unit,
                raw: r.to_vec(),
            });
        }
        Ok(EidFile { magic, version, count, header_unknown, unit, records, tail: bytes[c.pos..].to_vec() })
    }

    pub fn read(src: &impl crate::GameSource, game_path: &str) -> Result<Self> {
        Self::parse(&src.read(game_path)?)
    }

    /// The record of a bind point id.
    pub fn get(&self, id: i32) -> Option<&EidRecord> {
        self.records.iter().find(|r| r.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_0101_degrees() {
        let mut d = b"\0die0101".to_vec();
        d.extend(1u32.to_le_bytes());
        d.extend(0u32.to_le_bytes());
        let mut r = vec![0u8; 0x30];
        r[..4].copy_from_slice(b"j_ko");
        r[0x10..0x14].copy_from_slice(&7i32.to_le_bytes());
        r[0x14..0x18].copy_from_slice(&1.5f32.to_le_bytes());
        r[0x20..0x24].copy_from_slice(&180f32.to_le_bytes());
        d.extend(&r);
        let e = EidFile::parse(&d).unwrap();
        assert_eq!(e.records.len(), 1);
        let rec = e.get(7).unwrap();
        assert_eq!(rec.bone, "j_ko");
        assert_eq!(rec.position, [1.5, 0.0, 0.0]);
        assert_eq!(rec.rotation_radians()[0], 180f32 * (std::f64::consts::PI / 180.0) as f32);
        assert!(EidFile::parse(b"\0die9999\0\0\0\0\0\0\0\0").is_err());
    }

    #[test]
    fn a_huge_record_count_is_an_error_not_an_allocation() {
        let mut d = b"\0die0101".to_vec();
        d.extend(u32::MAX.to_le_bytes());
        d.extend(0u32.to_le_bytes());
        d.extend([0u8; 0x30]);
        assert!(EidFile::parse(&d).is_err());
    }
}
