//! Placement sky visibility from the `.svb` referenced by a scene's LVB.

use std::collections::BTreeMap;

use crate::bytes::u32_at;
use crate::{FormatError, Result};

const FORMAT: &str = "SVB";
const CHUNK_DATA: usize = 0x14;
const RECORD_SIZE: usize = 12;

#[derive(Clone, Copy, Debug)]
struct Record {
    order: usize,
    visibility: u8,
}

/// Sky visibility in the byte form stored on each renderable BG instance.
#[derive(Clone, Debug, Default)]
pub struct SkyVisibility {
    records: BTreeMap<(u32, [u8; 4]), Record>,
}

fn word(bytes: &[u8], offset: usize) -> Result<u32> {
    u32_at(bytes, offset).ok_or_else(|| FormatError::invalid(FORMAT, "truncated word"))
}

impl SkyVisibility {
    /// SCN1 stores the SVB path relative to the beginning of the scene settings.
    pub fn path_from_lvb(d: &[u8]) -> Option<&str> {
        if d.get(..4)? != b"LVB1" || d.get(12..16)? != b"SCN1" {
            return None;
        }
        let settings = d.get(CHUNK_DATA..)?.get(u32_at(d, 0x1c)? as usize..)?;
        let offset = u32_at(settings, 0x14)? as usize;
        if offset == 0 { return None; }
        let path = settings.get(offset..)?;
        let name = std::str::from_utf8(path.get(..path.iter().position(|&b| b == 0)?)?).ok()?;
        name.ends_with(".svb").then_some(name)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.get(..4) != Some(b"SVB1") || bytes.get(12..16) != Some(b"SVC1") {
            return Err(FormatError::invalid(FORMAT, "expected SVB1 and SVC1"));
        }
        let declared_size = word(bytes, 4)? as usize;
        let bytes = bytes
            .get(..declared_size)
            .ok_or_else(|| FormatError::invalid(FORMAT, "truncated file"))?;
        // Bench80 1407489f0: offset relative to SVC1 data, then count. The chunk size word
        // only describes the header on the creator files.
        let offset = word(bytes, CHUNK_DATA + 4)? as usize;
        let count = word(bytes, CHUNK_DATA + 8)? as usize;
        if count == 0 {
            return Ok(Self::default());
        }
        if offset < RECORD_SIZE {
            return Err(FormatError::invalid(
                FORMAT,
                "records overlap the chunk header",
            ));
        }
        let table = CHUNK_DATA
            .checked_add(offset)
            .zip(count.checked_mul(RECORD_SIZE))
            .and_then(|(start, len)| bytes.get(start..start.checked_add(len)?))
            .ok_or_else(|| FormatError::invalid(FORMAT, "truncated record table"))?;
        let mut records = BTreeMap::new();
        for (order, record) in table.chunks_exact(RECORD_SIZE).enumerate() {
            let root = word(record, 0)?;
            // 14182c6e0 reads these bytes in order, as the big-endian layout instance key.
            let children = [record[4], record[5], record[6], record[7]];
            let value = f32::from_bits(word(record, 8)?);
            if !value.is_finite() {
                return Err(FormatError::invalid(FORMAT, "non-finite visibility"));
            }
            // 140771900: floor(value * 255 + 0.5), clamped to a byte.
            let visibility = (value * 255.0 + 0.5).floor().clamp(0.0, 255.0) as u8;
            records.insert((root, children), Record { order, visibility });
        }
        Ok(Self { records })
    }

    /// Instance IDs from the root placement to the leaf. An authored shared-group value is
    /// applied to its children as well (1407347c0); the layout applies records in file order.
    /// A placement outside the table starts fully visible (140471ea0).
    pub fn visibility(&self, path: &[u32]) -> u8 {
        let Some((&root, children)) = path.split_first() else {
            return u8::MAX;
        };
        let mut key = [0; 4];
        let mut last = self.records.get(&(root, key));
        for (i, &id) in children.iter().take(key.len()).enumerate() {
            let Ok(id) = u8::try_from(id) else { break };
            if id == 0 {
                break;
            }
            key[i] = id;
            if let Some(record) = self.records.get(&(root, key)) {
                if last.is_none_or(|old| old.order < record.order) {
                    last = Some(record);
                }
            }
        }
        last.map_or(u8::MAX, |record| record.visibility)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(records: &[(u32, [u8; 4], f32)]) -> Vec<u8> {
        // Leave four extra bytes between the data header and table to exercise the stored offset.
        let mut bytes = vec![0; CHUNK_DATA + 16];
        bytes[..4].copy_from_slice(b"SVB1");
        bytes[8..12].copy_from_slice(&1_u32.to_le_bytes());
        bytes[12..16].copy_from_slice(b"SVC1");
        bytes[16..20].copy_from_slice(&20_u32.to_le_bytes());
        bytes[24..28].copy_from_slice(&16_u32.to_le_bytes());
        bytes[28..32].copy_from_slice(&(records.len() as u32).to_le_bytes());
        for (root, children, value) in records {
            bytes.extend_from_slice(&root.to_le_bytes());
            bytes.extend_from_slice(children);
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let size = bytes.len() as u32;
        bytes[4..8].copy_from_slice(&size.to_le_bytes());
        bytes
    }

    #[test]
    fn visibility_path_is_relative_to_the_scene_settings() {
        let mut data = vec![0; 0x80];
        data[..4].copy_from_slice(b"LVB1");
        data[12..16].copy_from_slice(b"SCN1");
        data[28..32].copy_from_slice(&0x40_u32.to_le_bytes());
        data[0x68..0x6c].copy_from_slice(&0x2c_u32.to_le_bytes());
        data.extend_from_slice(b"bg/level/moon.svb\0");
        assert_eq!(SkyVisibility::path_from_lvb(&data), Some("bg/level/moon.svb"));
        data.pop();
        assert_eq!(SkyVisibility::path_from_lvb(&data), None);
        data[0x68..0x6c].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(SkyVisibility::path_from_lvb(&data), None);
    }

    #[test]
    fn reads_and_quantizes_each_placement() {
        let data = SkyVisibility::parse(&file(&[
            (7, [0; 4], 0.5),
            (9, [0; 4], 0.0),
            (11, [0; 4], 1.0),
            (13, [0; 4], -0.5),
            (15, [0; 4], 1.5),
        ]))
        .unwrap();
        assert_eq!(data.visibility(&[7]), 128);
        assert_eq!(data.visibility(&[9]), 0);
        assert_eq!(data.visibility(&[11]), 255);
        assert_eq!(data.visibility(&[13]), 0);
        assert_eq!(data.visibility(&[15]), 255);
        assert_eq!(data.visibility(&[17]), 255);
        assert_eq!(data.visibility(&[]), 255);
    }

    #[test]
    fn child_paths_inherit_the_last_matching_record() {
        let data = SkyVisibility::parse(&file(&[
            (7, [0; 4], 0.2),
            (7, [3, 5, 0, 0], 0.6),
            (7, [3, 5, 2, 1], 0.8),
            (11, [3, 0, 0, 0], 0.0),
            (11, [0; 4], 0.4),
        ]))
        .unwrap();
        assert_eq!(data.visibility(&[7, 3, 9]), 51);
        assert_eq!(data.visibility(&[7, 3, 5, 9]), 153);
        assert_eq!(data.visibility(&[7, 3, 5, 2, 1]), 204);
        assert_eq!(data.visibility(&[11, 3]), 102);
        assert_eq!(data.visibility(&[7, 259, 5]), 51);
    }

    #[test]
    fn handles_empty_and_truncated_files() {
        assert_eq!(
            SkyVisibility::parse(&file(&[])).unwrap().visibility(&[1]),
            255
        );
        let mut bytes = file(&[(7, [0; 4], 0.5)]);
        bytes.pop();
        let size = bytes.len() as u32;
        bytes[4..8].copy_from_slice(&size.to_le_bytes());
        assert!(SkyVisibility::parse(&bytes).is_err());
        assert!(SkyVisibility::parse(&bytes[..22]).is_err());
    }
}
