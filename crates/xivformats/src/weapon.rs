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

    /// The animation folders of a drawn weapon, best first: `bt_<main>_<off>` when an off-hand model is held, then `bt_<main>_emp`
    /// (docs/tech/animation.md section 2.2). The caller keeps the first one the game has.
    pub fn drawn_folders(&self, main: u32, off: Option<u32>) -> Vec<String> {
        let m = self.folder_code(main);
        let mut v: Vec<String> = off.map(|o| format!("bt_{m}_{}", self.folder_code(o))).into_iter().collect();
        v.push(format!("bt_{m}_emp"));
        // The two-handed black mage staff has no 2js resident folder on c0101.
        // Prefer a dedicated stance when available, otherwise use the same job's rod stance.
        if m == "2js" {
            v.push("bt_jst_sld".into());
        }
        v
    }
}

/// The resident files of an animation folder that carry the locomotion of the stance: the idle (`cbbm_id0`), the forward move
/// (`cbbm_01f_lp0`, `cbbm_02f_lp0`, sprint, jumps) and the side / back move (`cbbm_01l_lp0`, `cbbm_02r_lp0`, `cbbm_01b_lp0`).
pub const DRAWN_RESIDENT_PAPS: [&str; 3] = ["idle", "move_a", "move_b"];

/// The game path of a resident pap of a drawn-weapon folder under a race (`c0101`).
pub fn drawn_pap_path(race: &str, folder: &str, pap: &str) -> String {
    format!("chara/human/{race}/animation/a0001/{folder}/resident/{pap}.pap")
}

/// The drawn-weapon paps to load for a character: the first folder of `folders` whose `idle.pap` exists under `race`, with each
/// of its resident paps that exists (idle first). Empty when no folder exists (the character keeps its generic clips).
pub fn drawn_paps(race: &str, folders: &[String], exists: &dyn Fn(&str) -> bool) -> Vec<String> {
    let Some(f) = folders.iter().find(|f| exists(&drawn_pap_path(race, f, "idle"))) else { return Vec::new() };
    DRAWN_RESIDENT_PAPS.iter().filter_map(|n| {
        let path = drawn_pap_path(race, f, n);
        if exists(&path) {
            return Some(path);
        }
        // jst_sld contains only the idle. Fill the missing movement clips from the staff set.
        if f == "bt_jst_sld" && *n != "idle" {
            let shared = drawn_pap_path(race, "bt_stf_sld", n);
            return exists(&shared).then_some(shared);
        }
        None
    }).collect()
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
    /// The weapon is not shown in this state (its scale is 0, see [`HIDDEN_BELOW`]).
    pub fn hidden(&self) -> bool {
        self.scale.abs() < HIDDEN_BELOW
    }

    /// The mirror image (reverse-32 §3): z of the position and the x / y Euler angles change sign, and the bone is the
    /// opposite side's (`_l` <-> `_r`). The game applies it to a type whose mirror bit differs from "this is the off hand".
    pub fn mirrored(&self) -> AttachState {
        let bone = match (self.bone.strip_suffix("_l"), self.bone.strip_suffix("_r")) {
            (Some(b), _) => format!("{b}_r"),
            (_, Some(b)) => format!("{b}_l"),
            _ => self.bone.clone(),
        };
        AttachState { bone, scale: self.scale, position: [self.position[0], self.position[1], -self.position[2]], euler: [-self.euler[0], -self.euler[1], self.euler[2]] }
    }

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

/// The pose states of a weapon controller (`.atch` columns): 0 drawn (in the hand), 1 sheathed (back / hip), 2 and 3 crafting
/// tools of the main / off hand, 4 gathering (`n_throw`), 5 off-hand tool (docs/tech/npc-re/chara-visibility-exe.md section B).
pub const ATTACH_STATES: usize = 6;

/// A weapon's attach state hidden by its scale: the `.atch` files carry either 0 (the piece is not shown in that state) or a
/// scale of 0.5 or more (checked over `c0101.atch`: 16 entries at 0, none between 0 and 0.5). `[déduit des fichiers]`: the game
/// hides the weapon when the scale leaves an interval, whose bounds are in the client's constants, not read.
pub const HIDDEN_BELOW: f32 = 0.01;

/// The pair (main hand, off hand) of attach states the game sets when an action timeline starts, from the byte at `+0xf` of its
/// `ActionTimeline` row (column 10 of the sheet, offset 15: 1 on the `battle/*` rows, 2 on the `normal/*` rows, 3 `craft/*`).
/// `FUN_1408c5850`: 1 = (0, 0) drawn, 2 = (1, 1) sheathed, 3 = (2, 2), 4 = (1, 0), 5 = (0, 5), 6 = (4, 4), 8 = (5, 5); 7 becomes 1
/// (5 for one job, not reproduced). `None` for 0 and any other value: the state stays as it was.
pub fn states_of_start_attach(byte: u8) -> Option<(usize, usize)> {
    match byte {
        1 | 7 => Some((0, 0)),
        2 => Some((1, 1)),
        3 => Some((2, 2)),
        4 => Some((1, 0)),
        5 => Some((0, 5)),
        6 => Some((4, 4)),
        8 => Some((5, 5)),
        _ => None,
    }
}

/// Rows of the `ActionTimeline` sheet whose attach byte decides the weapons' rest state: the idle row of the battle stance and of the
/// normal stance (the same rows `collect players` writes under `[motion_attach.battle]` / `[motion_attach.normal]` as `idle`).
pub const IDLE_ROW_BATTLE: u32 = 34;
pub const IDLE_ROW_NORMAL: u32 = 3;

/// File offset of the `ActionTimeline` column the client reads at the start of a timeline (not Lumina's `StartAttach`, which is another
/// column): found by offset, the sheet's column order is not relied on.
pub const ATTACH_COLUMN_OFFSET: u16 = 15;

/// The attach byte of `ActionTimeline` rows read from the installed game (`rows` that the sheet does not have are left out). A viewer
/// without a pack has no `[motion_attach]` table: this is the same byte, read where the collector reads it.
pub fn attach_bytes_from_sheet(source: &dyn crate::source::GameSource, rows: &[u32]) -> Result<std::collections::BTreeMap<u32, u8>> {
    let sheet = crate::excel::Sheet::load(source, "ActionTimeline", crate::excel::Language::English)?;
    let col = sheet
        .header
        .columns
        .iter()
        .position(|c| c.offset == ATTACH_COLUMN_OFFSET)
        .ok_or_else(|| FormatError::invalid("ActionTimeline", "no column at offset 15"))?;
    Ok(rows.iter().filter_map(|&r| Some((r, u8::try_from(sheet.cell(r, col)?.as_u64()?).ok()?))).collect())
}

/// The state a weapon is created in (`FUN_1408b2a30`): drawn when the character's flag (`+0xd7e` bit 6, in combat) is set, else sheathed.
pub fn initial_state(in_combat: bool) -> usize {
    if in_combat {
        0
    } else {
        1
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
        // each record is 32 bytes of the file: a product above that is a lie (n and states are two u16: 4 billion records otherwise)
        let total = n.checked_mul(states).filter(|t| t.saturating_mul(32) <= bytes.len()).ok_or_else(|| FormatError::invalid("ATCH", format!("{n} entries of {states} states cannot fit in {} bytes", bytes.len())))?;
        let mut records = Vec::with_capacity(total);
        for _ in 0..total {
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

    /// The state as the game applies it to a weapon in a hand: the mirror image when `bit(type) XOR off_hand` (`FUN_140464c40`).
    pub fn placed(&self, code: [u8; 3], state: usize, off_hand: bool) -> Option<AttachState> {
        let s = self.state(code, state)?;
        Some(if self.mirror_bit(code).unwrap_or(false) ^ off_hand { s.mirrored() } else { s.clone() })
    }

    /// The type codes of the table, in file order.
    pub fn codes(&self) -> Vec<[u8; 3]> {
        self.names.clone()
    }

    /// Number of weapon types of the table (143 in the game's files).
    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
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
    fn drawn_folder_prefers_the_off_hand_pair_then_empty() {
        let t = WeaponTypes::parse(&wtd()).unwrap();
        assert_eq!(t.drawn_folders(401, None), ["bt_2ax_emp"]);
        assert_eq!(t.drawn_folders(401, Some(101)), ["bt_2ax_dls", "bt_2ax_emp"]);
        let have = |p: &str| p.contains("c0101") && (p.contains("bt_2ax_emp/resident/idle") || p.contains("bt_2ax_emp/resident/move_a"));
        let f = t.drawn_folders(401, Some(101));
        assert_eq!(drawn_paps("c0101", &f, &have), ["chara/human/c0101/animation/a0001/bt_2ax_emp/resident/idle.pap", "chara/human/c0101/animation/a0001/bt_2ax_emp/resident/move_a.pap"]);
        assert!(drawn_paps("c0201", &f, &have).is_empty(), "a race without the folder: nothing (the caller then asks the base race)");
        assert!(drawn_paps("c0101", &f, &|_| false).is_empty());
    }

    #[test]
    fn drawn_staff_prefers_its_own_stance_then_uses_rod_idle_and_staff_moves() {
        let types = WeaponTypes { entries: vec![(1001, *b"sj2")] };
        let folders = types.drawn_folders(1001, None);
        let available = |p: &str| p.ends_with("/bt_jst_sld/resident/idle.pap") || p.contains("/bt_stf_sld/");
        let clips = drawn_paps("c0101", &folders, &available);
        assert_eq!(clips, [
            drawn_pap_path("c0101", "bt_jst_sld", "idle"),
            drawn_pap_path("c0101", "bt_stf_sld", "move_a"),
            drawn_pap_path("c0101", "bt_stf_sld", "move_b"),
        ]);
        let exact = drawn_paps("c0101", &folders, &|_| true);
        assert_eq!(exact.len(), 3);
        assert!(exact.iter().all(|p| p.contains("/bt_2js_emp/")));
        assert!(drawn_paps("c0101", &folders, &|_| false).is_empty());
    }

    /// The eight roles' weapons on the real game tables collected in the common pack (skipped when the pack has no game files):
    /// the folder of each weapon, and that its idle / move paps exist under the base race only.
    #[test]
    fn drawn_folders_of_the_eight_roles_on_the_pack_files() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/common/game");
        let Ok(bytes) = std::fs::read(root.join("chara/xls/weapontype/motion.wtd")) else { return };
        let t = WeaponTypes::parse(&bytes).unwrap();
        // (role, main-hand set, off-hand set, folder)
        let roles = [
            ("mt", 401, None, "bt_2ax_emp"),
            ("ot", 2501, None, "bt_2gb_emp"),
            ("h1", 2101, Some(2199), "bt_2gl_emp"),
            ("h2", 2701, None, "bt_2ff_emp"),
            ("m1", 501, Some(9901), "bt_2sp_emp"),
            ("m2", 3101, Some(3151), "bt_bld_bld"),
            ("r1", 2027, Some(2099), "bt_2gn_emp"),
            ("r2", 2901, Some(2951), "bt_brs_plt"),
        ];
        let exists = |p: &str| root.join(p).is_file();
        for (role, main, off, want) in roles {
            let folders = t.drawn_folders(main, off);
            let got = drawn_paps("c0101", &folders, &exists);
            assert_eq!(got.len(), 3, "{role}: idle, move_a, move_b of {folders:?}");
            assert!(got[0].contains(&format!("/{want}/")), "{role}: {} is not {want}", got[0]);
            // the weapon folders exist under the base race only: every other race falls back to it
            assert!(drawn_paps("c1601", &folders, &exists).is_empty(), "{role}");
        }
    }

    #[test]
    fn start_attach_byte_gives_the_game_pair_of_states() {
        let pairs: Vec<_> = (0u8..=9).map(states_of_start_attach).collect();
        assert_eq!(
            pairs,
            [None, Some((0, 0)), Some((1, 1)), Some((2, 2)), Some((1, 0)), Some((0, 5)), Some((4, 4)), Some((0, 0)), Some((5, 5)), None]
        );
        assert_eq!((initial_state(true), initial_state(false)), (0, 1));
    }

    #[test]
    fn mirror_is_the_type_bit_xor_the_off_hand() {
        // 1 type "xa2" whose mirror bit is set, one state: bone n_buki_r, z 0.03, angles (3.14, -0.17, -1.57)
        let mut v = vec![1, 0, 1, 0];
        v.extend(b"xa2\0");
        let mut bits = [0u8; 32];
        bits[0] = 1;
        v.extend(bits);
        let pool_at = (v.len() + 32) as u32;
        v.extend(pool_at.to_le_bytes());
        for x in [0.0f32, 0.15, 0.0, 0.03, 3.14, -0.17, -1.57] {
            v.extend(x.to_le_bytes());
        }
        v.extend(b"n_buki_r\0");
        let t = AttachTable::parse(&v).unwrap();
        // the main hand takes the type's bit (set): mirrored; the off hand cancels it
        let main = t.placed(*b"xa2", 0, false).unwrap();
        assert_eq!((main.bone.as_str(), main.position[2], main.euler[0], main.euler[2]), ("n_buki_l", -0.03, -3.14, -1.57));
        let off = t.placed(*b"xa2", 0, true).unwrap();
        assert_eq!((off.bone.as_str(), off.position[2], off.euler[0]), ("n_buki_r", 0.03, 3.14));
        // a scale of 0 hides the weapon in that state
        assert!(main.hidden());
        assert!(!AttachState { scale: 0.9, ..main.clone() }.hidden());
        assert!(t.placed(*b"zzz", 0, false).is_none() && t.placed(*b"xa2", 6, false).is_none());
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
