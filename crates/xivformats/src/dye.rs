//! Dyeing a material: the stain numbers of a worn piece, the `.stm` templates and the dye table of a `.mtrl` give the colour
//! table the piece is drawn with (docs/tech/chara-import.md section 9, docs/tech/npc-re/stm.md).
//!
//! Rules and where they come from:
//! - A dye row (`mtrl::DyeTable`) names a template and the fields of the colour-table row it dyes. Dawntrail tables: 32 rows of
//!   `u32` (template bits 16..=26, channel bits 27..=28, field flags bits 0..=11); older tables: 16 rows of `u16` (template
//!   `bits >> 5`, flags bits 0..=4) (`npc-re/stm.md`, ironworks and XIViewer, MIT; `mtrl.rs`). Template 0 = the row is not dyed.
//! - The channel picks the stain: 0 = `Stain`, 1 = `Stain2` (the two dye slots of a piece). Older tables have one channel.
//!   **Not verified on the game**: the public reading, not a game file.
//! - Fields, Dawntrail flag bits and the colour-table half each writes (Penumbra `ColorTableRow.cs`, the doc comment of the
//!   struct and `ApplyDye`; local copy in `ref/_penumbra`): 0 diffuse (halves 0..=2), 1 specular (4..=6, only when the template's
//!   specular is not black), 2 emissive (8..=10), then the scalars in the order of the `.stm` columns: 3 exposure (11), 4 metalness (18), 5 roughness
//!   (16), 6 sheen rate (12), 7 sheen tint (13), 8 sheen aperture (14), 9 anisotropy (19), 10 sphere map index (27), 11 sphere map
//!   mask (21). A template of the older `.stm` (2 scalars) dyed onto a Dawntrail row: flag 3 writes shininess to half 3 and flag 4
//!   the specular mask to half 7 (Penumbra's "legacy interpretation of the new structures").
//! - Older table rows (16 x 16 halves, [`ColorTable::Legacy`]): flags 0..=2 as above; flag 3 = shininess = half 7 and flag 4 =
//!   specular mask = half 3 of that layout (the two halves Penumbra's conversion to the new row takes them from, and the two
//!   `monster::table_into` reads for it).
//! - A template with no value for the stain in a column leaves that field as the material has it. **OPEN**: what the game writes
//!   there (Penumbra's `DyePack` carries a default value for such a column, not read here).
//! - No gamma conversion: the template halves go into the table as stored (`npc-re/stm.md` point 4).

use crate::mtrl::{ColorTable, DyeTable, MtrlFile};
use crate::stm::{DyePack, StmFile};

/// The two template files; either may be absent (a note says what then stays undyed).
#[derive(Clone, Copy, Default)]
pub struct Templates<'a> {
    /// `chara/base_material/stainingtemplate.stm`
    pub old: Option<&'a StmFile>,
    /// `chara/base_material/stainingtemplate_gud.stm`
    pub new: Option<&'a StmFile>,
}

impl Templates<'_> {
    /// The template of a row with its origin (`true` = the newer file). The two files hold disjoint template numbers.
    fn pack(&self, template: u32, stain: u8) -> Option<(DyePack, bool)> {
        if let Some(f) = self.new.filter(|f| f.has(template)) {
            return f.pack(template, stain).map(|p| (p, true));
        }
        self.old.filter(|f| f.has(template)).and_then(|f| f.pack(template, stain)).map(|p| (p, false))
    }
    fn has(&self, template: u32) -> bool {
        self.new.is_some_and(|f| f.has(template)) || self.old.is_some_and(|f| f.has(template))
    }
}

/// What [`apply`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DyeReport {
    /// rows of the colour table whose fields were written
    pub rows_dyed: usize,
    /// rows that name a template the files do not hold
    pub missing_templates: Vec<u32>,
    /// the material has no usable colour table and dye table (nothing to dye)
    pub not_dyeable: bool,
    /// dye fields of a Dawntrail template met on a table of the older layout (not written, OPEN)
    pub skipped_scalars: usize,
}

/// Writes the three halves of a colour into a row.
fn put3(halves: &mut [u16], row: usize, width: usize, at: usize, v: [u16; 3]) {
    halves[row * width + at..row * width + at + 3].copy_from_slice(&v);
}

/// Dyes the colour table of `m` with the stains of the two channels (0 = none). Returns what was written; a material without a
/// dye table or without a readable colour table is left as it is.
pub fn apply(m: &mut MtrlFile, stains: [u8; 2], t: Templates) -> DyeReport {
    let mut r = DyeReport::default();
    let rows: Vec<(usize, u32, u8, u32)> = match &m.dye_table {
        Some(DyeTable::Dawntrail(v)) => v.iter().enumerate().map(|(i, &x)| (i, (x >> 16) & 0x7FF, ((x >> 27) & 3) as u8, x & 0xFFF)).collect(),
        Some(DyeTable::Legacy(v)) => v.iter().enumerate().map(|(i, &x)| (i, (x >> 5) as u32, 0u8, (x & 0x1F) as u32)).collect(),
        _ => {
            r.not_dyeable = true;
            return r;
        }
    };
    let (halves, dawn) = match &mut m.color_table {
        Some(ColorTable::Dawntrail { halves }) => (halves, true),
        Some(ColorTable::Legacy { halves }) => (halves, false),
        _ => {
            r.not_dyeable = true;
            return r;
        }
    };
    let width = if dawn { 32 } else { 16 };
    for (row, template, channel, flags) in rows {
        if template == 0 || flags == 0 || row * width + width > halves.len() {
            continue;
        }
        let Some(&stain) = stains.get(channel as usize).filter(|s| **s != 0) else { continue };
        if !t.has(template) {
            if !r.missing_templates.contains(&template) {
                r.missing_templates.push(template);
            }
            continue;
        }
        // a template without a value for this stain leaves the row as it is
        let Some((pack, newer)) = t.pack(template, stain) else { continue };
        let mut wrote = false;
        if flags & 1 != 0 {
            if let Some(v) = pack.diffuse {
                put3(halves, row, width, 0, v);
                wrote = true;
            }
        }
        if flags & 2 != 0 {
            if let Some(v) = pack.specular.filter(|v| v.iter().any(|h| h & 0x7FFF != 0)) {
                put3(halves, row, width, 4, v);
                wrote = true;
            }
        }
        if flags & 4 != 0 {
            if let Some(v) = pack.emissive {
                put3(halves, row, width, 8, v);
                wrote = true;
            }
        }
        // scalars: (flag bit, column of the template, half of the row)
        let targets: &[(u32, usize, usize)] = match (dawn, newer) {
            (true, true) => &[(3, 0, 11), (4, 1, 18), (5, 2, 16), (6, 3, 12), (7, 4, 13), (8, 5, 14), (9, 6, 19), (10, 7, 27), (11, 8, 21)],
            (true, false) => &[(3, 0, 3), (4, 1, 7)],
            (false, false) => &[(3, 0, 7), (4, 1, 3)],
            (false, true) => &[],
        };
        for &(bit, col, half) in targets {
            if flags >> bit & 1 != 0 {
                if let Some(Some(v)) = pack.scalars.get(col) {
                    halves[row * width + half] = *v;
                    wrote = true;
                }
            }
        }
        if !dawn && newer && flags & !7 != 0 {
            r.skipped_scalars += 1;
        }
        r.rows_dyed += wrote as usize;
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mtrl::{ColorTable, DyeTable};

    fn mtrl(table: ColorTable, dye: DyeTable) -> MtrlFile {
        let mut m = crate::mtrl::MtrlFile::parse(&minimal()).unwrap();
        m.color_table = Some(table);
        m.dye_table = Some(dye);
        m
    }

    /// The smallest `.mtrl` the reader takes: no texture, no table, empty shader header.
    fn minimal() -> Vec<u8> {
        let mut d = Vec::new();
        d.extend(0x0103_0000u32.to_le_bytes());
        d.extend([0u8; 8]); // file size, data set size, string table size, shader name offset
        d.extend([0, 0, 0, 0]); // texture, uv, colour set counts, additional data size
        d.extend([0u8; 12]); // values size, key / constant / sampler counts (u16 each) + flags (u32)
        d
    }

    fn pack_file(specular: u16) -> StmFile {
        // template 1100: diffuse and specular and emissive repeated, 9 scalars repeated
        let mut body: Vec<u16> = Vec::new();
        let mut ends: Vec<u16> = Vec::new();
        for v in [[0x3C00u16, 0x4000, 0x4200], [specular; 3], [0x3400, 0x3400, 0x3400]] {
            body.extend(v);
            ends.push(body.len() as u16);
        }
        for s in 0..9u16 {
            body.push(0x4400 + s);
            ends.push(body.len() as u16);
        }
        let mut f = Vec::new();
        f.extend(0x534Du16.to_le_bytes());
        f.extend(0x0201u16.to_le_bytes());
        f.extend(1u16.to_le_bytes());
        f.extend([3, 9]);
        f.extend(1100u32.to_le_bytes());
        f.extend(0u32.to_le_bytes());
        for e in ends.iter().chain(body.iter()) {
            f.extend(e.to_le_bytes());
        }
        StmFile::parse(&f).unwrap()
    }

    #[test]
    fn a_dawntrail_row_takes_the_fields_its_flags_name() {
        let mut dye = vec![0u32; 32];
        dye[2] = (1100 << 16) | 0b0010_0111; // diffuse, specular, emissive, roughness (bit 5)
        dye[3] = (1100 << 16) | (1 << 27) | 1; // second channel, diffuse
        dye[4] = 0xFFF; // no template: untouched
        let mut m = mtrl(ColorTable::Dawntrail { halves: vec![0x1111; 1024] }, DyeTable::Dawntrail(dye));
        let stm = pack_file(0x3800);
        let r = apply(&mut m, [5, 0], Templates { old: None, new: Some(&stm) });
        assert_eq!(r.rows_dyed, 1);
        let h = m.color_table.as_ref().unwrap().halves().unwrap();
        assert_eq!(&h[2 * 32..2 * 32 + 3], &[0x3C00, 0x4000, 0x4200]);
        assert_eq!(&h[2 * 32 + 4..2 * 32 + 7], &[0x3800; 3]);
        assert_eq!(&h[2 * 32 + 8..2 * 32 + 11], &[0x3400; 3]);
        assert_eq!(h[2 * 32 + 16], 0x4400 + 2, "roughness is scalar column 2");
        assert_eq!(h[2 * 32 + 18], 0x1111, "metalness flag is off");
        assert_eq!(&h[3 * 32..3 * 32 + 3], &[0x1111; 3], "channel 1 has no stain");
        // second channel dyed with its own stain
        let mut m2 = mtrl(ColorTable::Dawntrail { halves: vec![0x1111; 1024] }, m.dye_table.clone().unwrap());
        let r2 = apply(&mut m2, [0, 9], Templates { old: None, new: Some(&stm) });
        assert_eq!(r2.rows_dyed, 1);
        assert_eq!(&m2.color_table.as_ref().unwrap().halves().unwrap()[3 * 32..3 * 32 + 3], &[0x3C00, 0x4000, 0x4200]);
        // a template the files do not hold is reported
        let r3 = apply(&mut mtrl(ColorTable::Dawntrail { halves: vec![0; 1024] }, DyeTable::Dawntrail(vec![(7 << 16) | 1; 32])), [1, 0], Templates::default());
        assert_eq!(r3.missing_templates, vec![7]);
    }

    #[test]
    fn a_black_specular_is_not_written() {
        let f = pack_file(0);
        let mut dye = vec![0u32; 32];
        dye[0] = (1100 << 16) | 2;
        let mut m = mtrl(ColorTable::Dawntrail { halves: vec![0x1111; 1024] }, DyeTable::Dawntrail(dye));
        let r = apply(&mut m, [1, 0], Templates { old: None, new: Some(&f) });
        assert_eq!(r.rows_dyed, 0);
        assert_eq!(&m.color_table.as_ref().unwrap().halves().unwrap()[4..7], &[0x1111; 3]);
    }

    #[test]
    fn an_older_table_takes_shininess_and_specular_mask_at_their_own_halves() {
        // an older-file template (2 scalars) on a 16 x 16 table: flag 3 -> half 7, flag 4 -> half 3
        let mut body: Vec<u16> = vec![0x3C00; 3];
        let mut ends: Vec<u16> = vec![3, 3, 3];
        body.push(0x4500);
        ends.push(4);
        body.push(0x4600);
        ends.push(5);
        let mut f = Vec::new();
        f.extend(0x534Du16.to_le_bytes());
        f.extend(0x0101u16.to_le_bytes());
        f.extend(1u16.to_le_bytes());
        f.extend([0, 0]);
        f.extend(100u32.to_le_bytes());
        f.extend(0u32.to_le_bytes());
        for e in ends.iter().chain(body.iter()) {
            f.extend(e.to_le_bytes());
        }
        let old = StmFile::parse(&f).unwrap();
        let mut dye = vec![0u16; 16];
        dye[1] = (100 << 5) | 0b11001; // diffuse, shininess, specular mask
        let mut m = mtrl(ColorTable::Legacy { halves: vec![0x1111; 256] }, DyeTable::Legacy(dye));
        let r = apply(&mut m, [3, 0], Templates { old: Some(&old), new: None });
        assert_eq!(r.rows_dyed, 1);
        let h = m.color_table.as_ref().unwrap().halves().unwrap();
        assert_eq!(&h[16..19], &[0x3C00; 3]);
        assert_eq!(h[16 + 7], 0x4500);
        assert_eq!(h[16 + 3], 0x4600);
        assert_eq!(h[16 + 4], 0x1111);
    }

    #[test]
    fn a_material_without_a_dye_table_is_left_alone() {
        let mut m = crate::mtrl::MtrlFile::parse(&minimal()).unwrap();
        let r = apply(&mut m, [1, 1], Templates::default());
        assert!(r.not_dyeable && r.rows_dyed == 0);
    }
}
