//! Weapon type tables of the game: `chara/xls/weapontype/{attach,motion}.wtd` (weapon model set id -> 3-letter type
//! code) and `chara/xls/attachoffset/c<race>.atch` (per race and type: where the weapon sits in each attach state).
//! Added for the players' drawn-weapon animation (docs/tech/animation.md): the game links a weapon to its animation
//! folder `bt_<main>_<off>` through `motion.wtd`, and to its hand / back placement through `attach.wtd` + `.atch`.
//!
//! Layouts (read from the files):
//! - `.wtd`: `u16` version (1), `u16` count, then `count` records of `u32` key (a weapon model set id) and 4 bytes
//!   (3 letters + NUL). A set id takes the record with the greatest key not above it; below the first key the default
//!   type is `pme`. The letters are stored reversed: `xa2` is the folder code `2ax`.
//! - `.atch`: `u16` entries, `u16` states (6), `entries x 4` bytes of names (3 letters + NUL, same order as the `.wtd`
//!   values), 32 bytes of mirror bits (one per entry), then `entries x states` records of 32 bytes: `u32` file offset of
//!   the NUL-terminated bone name (a string pool at the end of the file), `f32` scale, `f32 x 3` position, `f32 x 3`
//!   Euler angles (radians). State 0 is the weapon drawn, state 1 sheathed (`ActionTimeline` start-attach byte).
//!
//! Nothing is dropped from the files: the tables are read in memory only.

use crate::cursor::Cursor;
use crate::{FormatError, Result};

/// A `.wtd` table.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct WeaponTypes {
    /// (key, code as stored), sorted by key
    pub entries: Vec<(u32, [u8; 3])>,
}

impl WeaponTypes {
    pub fn parse(bytes: &[u8]) -> Result<WeaponTypes> {
        let mut c = Cursor::new(bytes, "WTD");
        let _version = c.u16("version")?;
        let n = c.u16("count")? as usize;
        let mut entries = Vec::with_capacity(n);
        for _ in 0..n {
            let key = c.u32("key")?;
            let v = c.bytes(4, "code")?;
            entries.push((key, [v[0], v[1], v[2]]));
        }
        if entries.windows(2).any(|w| w[0].0 > w[1].0) {
            return Err(FormatError::invalid("WTD", "keys are not sorted"));
        }
        Ok(WeaponTypes { entries })
    }

    /// The code as stored (`xa2`) for a weapon model set id (401 = `w0401`): the record with the greatest key <= `id`,
    /// else the default `pme`.
    pub fn stored_code(&self, id: u32) -> [u8; 3] {
        let i = self.entries.partition_point(|e| e.0 <= id);
        if i == 0 {
            *b"pme"
        } else {
            self.entries[i - 1].1
        }
    }

    /// The code as it appears in animation folder names (`2ax`): the stored letters reversed.
    pub fn folder_code(&self, id: u32) -> String {
        let c = self.stored_code(id);
        [c[2], c[1], c[0]].iter().map(|&b| b as char).collect()
    }
}

/// One attach state of a weapon type.
#[derive(Clone, Debug, PartialEq)]
pub struct AttachState {
    /// bone of the character the weapon is parented to (`n_buki_r`, `j_buki_sebo_r`, `n_throw`)
    pub bone: String,
    pub scale: f32,
    pub position: [f32; 3],
    /// radians
    pub euler: [f32; 3],
}

impl AttachState {
    /// Rotation (x, y, z, w) of the Euler angles, `Q = Qz * Qy * Qx` (reverse-32 §3; equal to the node rotation of the
    /// Meddle exports to 1e-3).
    pub fn quat_xyzw(&self) -> [f32; 4] {
        let [rx, ry, rz] = self.euler;
        let (sx, cx) = (rx * 0.5).sin_cos();
        let (sy, cy) = (ry * 0.5).sin_cos();
        let (sz, cz) = (rz * 0.5).sin_cos();
        [cz * cy * sx - sz * sy * cx, sz * cy * sx + cz * sy * cx, sz * cy * cx - cz * sy * sx, cz * cy * cx + sz * sy * sx]
    }
}

/// An `.atch` table of one race.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct AttachTable {
    pub states: usize,
    names: Vec<[u8; 3]>,
    mirror: Vec<u8>,
    records: Vec<AttachState>,
}

impl AttachTable {
    pub fn parse(bytes: &[u8]) -> Result<AttachTable> {
        let mut c = Cursor::new(bytes, "ATCH");
        let n = c.u16("entries")? as usize;
        let states = c.u16("states")? as usize;
        let mut names = Vec::with_capacity(n);
        for _ in 0..n {
            let v = c.bytes(4, "name")?;
            names.push([v[0], v[1], v[2]]);
        }
        let mirror = c.bytes(32, "mirror bits")?.to_vec();
        let mut records = Vec::with_capacity(n * states);
        for _ in 0..n * states {
            let off = c.u32("bone name offset")? as usize;
            let [scale] = c.f32s::<1>("scale")?;
            let position = c.f32s::<3>("position")?;
            let euler = c.f32s::<3>("euler")?;
            let tail = bytes.get(off..).ok_or_else(|| FormatError::invalid("ATCH", format!("bone name offset {off} outside the file")))?;
            let end = tail.iter().position(|&b| b == 0).ok_or_else(|| FormatError::invalid("ATCH", "unterminated bone name"))?;
            let bone = String::from_utf8_lossy(&tail[..end]).into_owned();
            records.push(AttachState { bone, scale, position, euler });
        }
        Ok(AttachTable { states, names, mirror, records })
    }

    fn entry(&self, code: [u8; 3]) -> Option<usize> {
        self.names.iter().position(|n| *n == code)
    }

    /// The state of a weapon type (the code as stored in the `.wtd`). `None`: no entry for the type (the game then
    /// creates no attach and leaves the weapon at its default placement).
    pub fn state(&self, code: [u8; 3], state: usize) -> Option<&AttachState> {
        if state >= self.states {
            return None;
        }
        self.records.get(self.entry(code)? * self.states + state)
    }

    /// The type's mirror bit (set for the left-hand types: off-hand pieces).
    pub fn mirror_bit(&self, code: [u8; 3]) -> Option<bool> {
        let i = self.entry(code)?;
        Some(self.mirror.get(i >> 3).is_some_and(|b| (b >> (i & 7)) & 1 == 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wtd() -> Vec<u8> {
        let mut v = vec![1, 0, 2, 0];
        for (k, c) in [(101u32, *b"sld\0"), (401, *b"xa2\0")] {
            v.extend(k.to_le_bytes());
            v.extend(c);
        }
        v
    }

    #[test]
    fn wtd_takes_the_greatest_key_not_above() {
        let t = WeaponTypes::parse(&wtd()).unwrap();
        assert_eq!(t.folder_code(401), "2ax");
        assert_eq!(t.folder_code(450), "2ax");
        assert_eq!(t.folder_code(101), "dls");
        assert_eq!(t.folder_code(5), "emp");
    }

    #[test]
    fn atch_reads_states_and_the_bone_pool() {
        // 1 entry "xa2", 2 states, pool after the records
        let mut v = vec![1, 0, 2, 0];
        v.extend(b"xa2\0");
        v.extend([0u8; 32]);
        let pool_at = (v.len() + 2 * 32) as u32;
        let pool = b"n_buki_r\0j_buki_sebo_r\0";
        for (off, s, p) in [(pool_at, 1.0f32, [0.0f32; 3]), (pool_at + 9, 0.9, [0.15, 0.0, 0.03])] {
            v.extend(off.to_le_bytes());
            v.extend(s.to_le_bytes());
            for x in p {
                v.extend(x.to_le_bytes());
            }
            for x in [3.1415927f32, 0.0, -1.5707964] {
                v.extend(x.to_le_bytes());
            }
        }
        v.extend(pool);
        let t = AttachTable::parse(&v).unwrap();
        let drawn = t.state(*b"xa2", 0).unwrap();
        assert_eq!(drawn.bone, "n_buki_r");
        let sheathed = t.state(*b"xa2", 1).unwrap();
        assert_eq!((sheathed.bone.as_str(), sheathed.scale), ("j_buki_sebo_r", 0.9));
        assert_eq!(t.mirror_bit(*b"xa2"), Some(false));
        assert!(t.state(*b"zzz", 0).is_none());
        let q = sheathed.quat_xyzw();
        assert!((q.iter().map(|x| x * x).sum::<f32>() - 1.0).abs() < 1e-5);
    }
}
