//! Generic reader of the game's data sheets (`exd/<sheet>.exh` header + `exd/<sheet>_<first row>[_<language>].exd` pages).
//!
//! Layout, established on the bytes of the installed game and cross-checked against the public descriptions of the format
//! (the community Rust crate `physis`, `src/exh.rs` / `src/exd.rs`, GPL: read, nothing copied; Lumina `ExcelHeaderFile` /
//! `ExcelDataFile`, MIT; the community wiki page "Excel"). Everything is **big-endian**, unlike the other formats of the game:
//!
//! - header `.exh`: magic `EXHF`, `u16` version, `u16` fixed row size, `u16` column count, `u16` page count, `u16` language count,
//!   `u16` unknown, `u8` unknown, `u8` variant (1 = one row per id, 2 = sub-rows), `u16` unknown, `u32` row count, 8 bytes padding;
//!   then the columns (`u16` type, `u16` offset in the fixed part), the pages (`u32` first row id, `u32` row count) and the languages
//!   (one `u16` each, little-endian bytes in practice a single byte; see the checks in the tests).
//! - page `.exd`: magic `EXDF`, `u16` version, `u16` unknown, `u32` size of the row index, 20 bytes padding; the row index at 0x20 is
//!   (`u32` row id, `u32` offset in the file) pairs; a row is `u32` data size, `u16` sub-row count, then the data: the fixed part
//!   (`fixed size` bytes; with sub-rows, `u16` sub-row id + fixed part, repeated) and, for sheets with strings, the string heap
//!   right after the fixed part. A string cell is a `u32` offset into that heap to a NUL-terminated UTF-8 text.
//! - column types: 0 string, 1 bool, 2 i8, 3 u8, 4 i16, 5 u16, 6 i32, 7 u32, 9 f32, 0xA i64, 0xB u64, 0x19.. packed bool (bit `type - 0x19`).
//!
//! The reader is not tied to one sheet: it gives the columns as the header lists them and decodes cells by position. Which column
//! means what is the business of the caller (see [`crate::items`], where the position comes from the community schema of the sheet
//! and is checked against the column types here).

use std::collections::BTreeMap;

use crate::source::GameSource;
use crate::{FormatError, Result};

const F: &str = "excel";

/// Languages of the game, with the numbers the page names use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Language {
    None,
    Japanese,
    English,
    German,
    French,
    ChineseSimplified,
    ChineseTraditional,
    Korean,
}

impl Language {
    pub const ALL: [Language; 7] = [
        Language::Japanese,
        Language::English,
        Language::German,
        Language::French,
        Language::ChineseSimplified,
        Language::ChineseTraditional,
        Language::Korean,
    ];

    pub fn from_code(c: u16) -> Option<Language> {
        Some(match c {
            0 => Language::None,
            1 => Language::Japanese,
            2 => Language::English,
            3 => Language::German,
            4 => Language::French,
            5 => Language::ChineseSimplified,
            6 => Language::ChineseTraditional,
            7 => Language::Korean,
            _ => return None,
        })
    }

    /// Suffix of the page file names (`item_0_en.exd`).
    pub fn suffix(self) -> &'static str {
        match self {
            Language::None => "",
            Language::Japanese => "_ja",
            Language::English => "_en",
            Language::German => "_de",
            Language::French => "_fr",
            Language::ChineseSimplified => "_chs",
            Language::ChineseTraditional => "_cht",
            Language::Korean => "_ko",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnType {
    String,
    Bool,
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    I64,
    U64,
    /// bit `n` of the byte
    PackedBool(u8),
}

impl ColumnType {
    fn from_code(c: u16) -> Option<ColumnType> {
        Some(match c {
            0 => ColumnType::String,
            1 => ColumnType::Bool,
            2 => ColumnType::I8,
            3 => ColumnType::U8,
            4 => ColumnType::I16,
            5 => ColumnType::U16,
            6 => ColumnType::I32,
            7 => ColumnType::U32,
            9 => ColumnType::F32,
            0xA => ColumnType::I64,
            0xB => ColumnType::U64,
            0x19..=0x20 => ColumnType::PackedBool((c - 0x19) as u8),
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Column {
    pub ty: ColumnType,
    /// offset in the fixed part of the row
    pub offset: u16,
}

/// One decoded cell.
#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Str(String),
    Bool(bool),
    Int(i64),
    UInt(u64),
    Float(f32),
}

impl Cell {
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Cell::UInt(u) => Some(*u),
            Cell::Int(i) if *i >= 0 => Some(*i as u64),
            Cell::Bool(b) => Some(*b as u64),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Cell::Int(i) => Some(*i),
            Cell::UInt(u) => i64::try_from(*u).ok(),
            Cell::Bool(b) => Some(*b as i64),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Cell::Str(s) => Some(s),
            _ => None,
        }
    }
}

fn be16(b: &[u8], o: usize) -> Result<u16> {
    b.get(o..o + 2).map(|s| u16::from_be_bytes([s[0], s[1]])).ok_or_else(|| FormatError::invalid(F, "table cut short"))
}
fn be32(b: &[u8], o: usize) -> Result<u32> {
    b.get(o..o + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]])).ok_or_else(|| FormatError::invalid(F, "table cut short"))
}

/// The `.exh` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub version: u16,
    /// size of the fixed part of a row
    pub fixed_size: u16,
    pub columns: Vec<Column>,
    /// (first row id, row count) of each page
    pub pages: Vec<(u32, u32)>,
    pub languages: Vec<Language>,
    /// 1 = default (one row per id), 2 = sub-rows
    pub variant: u8,
    pub row_count: u32,
}

impl Header {
    pub fn parse(b: &[u8]) -> Result<Header> {
        if b.get(..4) != Some(b"EXHF") {
            return Err(FormatError::invalid(F, "not an EXH header (magic)"));
        }
        let version = be16(b, 4)?;
        let fixed_size = be16(b, 6)?;
        let (ncol, npage, nlang) = (be16(b, 8)? as usize, be16(b, 10)? as usize, be16(b, 12)? as usize);
        let variant = *b.get(17).ok_or_else(|| FormatError::invalid(F, "header cut short"))?;
        let row_count = be32(b, 20)?;
        let mut at = 0x20;
        let mut columns = Vec::with_capacity(ncol);
        for _ in 0..ncol {
            let code = be16(b, at)?;
            let ty = ColumnType::from_code(code).ok_or_else(|| FormatError::unsupported(F, format!("column type {code:#x}")))?;
            columns.push(Column { ty, offset: be16(b, at + 2)? });
            at += 4;
        }
        let mut pages = Vec::with_capacity(npage);
        for _ in 0..npage {
            pages.push((be32(b, at)?, be32(b, at + 4)?));
            at += 8;
        }
        let mut languages = Vec::with_capacity(nlang);
        for _ in 0..nlang {
            // a single byte, followed by a zero byte
            let code = *b.get(at).ok_or_else(|| FormatError::invalid(F, "language table cut short"))? as u16;
            // a code this reader does not name (the game has added one since 7.0) is skipped, not an error
            if let Some(l) = Language::from_code(code) {
                languages.push(l);
            }
            at += 2;
        }
        Ok(Header { version, fixed_size, columns, pages, languages, variant, row_count })
    }
}

/// Location of a row's data in the page buffers.
#[derive(Clone, Copy, Debug)]
struct RowAt {
    page: u32,
    /// start of the row data (after the 6-byte row header)
    start: u32,
    /// size of the row data
    len: u32,
    subrows: u16,
}

/// A sheet loaded in one language: every row of every page, decoded on demand.
pub struct Sheet {
    pub name: String,
    pub header: Header,
    pub language: Language,
    pages: Vec<Vec<u8>>,
    rows: BTreeMap<u32, RowAt>,
}

impl Sheet {
    /// `name` is the sheet name (`Item`); `language` is the wanted language, replaced by English when the sheet has no such one
    /// and by "none" when the sheet is not translated.
    pub fn load(source: &dyn GameSource, name: &str, language: Language) -> Result<Sheet> {
        let lower = name.to_ascii_lowercase();
        let header = Header::parse(&source.read(&format!("exd/{lower}.exh"))?)?;
        // the wanted language, else the sheet's untranslated form, else English, else any: the first one whose first page exists
        // (the header of a global install lists languages whose files are not installed)
        let first = header.pages.first().map(|p| p.0).unwrap_or(0);
        let lang = [language, Language::None, Language::English]
            .into_iter()
            .chain(header.languages.iter().copied())
            .find(|l| header.languages.contains(l) && source.exists(&format!("exd/{lower}_{first}{}.exd", l.suffix())))
            .ok_or_else(|| FormatError::invalid(F, format!("{name}: no page file for any language of the header")))?;
        let mut pages = Vec::with_capacity(header.pages.len());
        let mut rows = BTreeMap::new();
        for (first, _) in &header.pages {
            let page = source.read(&format!("exd/{lower}_{first}{}.exd", lang.suffix()))?;
            read_index(&page, pages.len() as u32, &mut rows)?;
            pages.push(page);
        }
        Ok(Sheet { name: name.to_string(), header, language: lang, pages, rows })
    }

    /// Column indexes in the order of their data (offset in the fixed part, then bit for packed booleans). The community schemas
    /// of the sheets (EXDSchema) list the fields in this order, not in the order of the header's column table.
    pub fn columns_by_offset(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.header.columns.len()).collect();
        v.sort_by_key(|i| {
            let c = self.header.columns[*i];
            (c.offset, if let ColumnType::PackedBool(b) = c.ty { b } else { 0 })
        });
        v
    }

    pub fn row_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.rows.keys().copied()
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn has_row(&self, id: u32) -> bool {
        self.rows.contains_key(&id)
    }

    /// The cell of row `row` (sub-row 0) at column `col`.
    pub fn cell(&self, row: u32, col: usize) -> Option<Cell> {
        self.cell_sub(row, 0, col)
    }

    /// The cell of sub-row `sub` (its position among the row's sub-rows) at column `col`.
    pub fn cell_sub(&self, row: u32, sub: u16, col: usize) -> Option<Cell> {
        let r = self.rows.get(&row)?;
        let c = self.header.columns.get(col)?;
        if sub >= r.subrows.max(1) {
            return None;
        }
        let data = self.pages[r.page as usize].get(r.start as usize..(r.start + r.len) as usize)?;
        let fixed = self.header.fixed_size as usize;
        let (base, heap) = if self.header.variant == 2 {
            // sub-row i: u16 id, then the fixed part
            (sub as usize * (fixed + 2) + 2, fixed + 2)
        } else {
            (0, fixed)
        };
        let o = base + c.offset as usize;
        let at = |n: usize| data.get(o..o + n);
        Some(match c.ty {
            ColumnType::String => {
                let off = u32::from_be_bytes(at(4)?.try_into().ok()?) as usize;
                let heap_start = if self.header.variant == 2 { heap * r.subrows.max(1) as usize } else { heap };
                let s = data.get(heap_start + off..)?;
                let end = s.iter().position(|b| *b == 0).unwrap_or(s.len());
                Cell::Str(plain_text(&s[..end]))
            }
            ColumnType::Bool => Cell::Bool(at(1)?[0] != 0),
            ColumnType::PackedBool(bit) => Cell::Bool(at(1)?[0] & (1 << bit) != 0),
            ColumnType::I8 => Cell::Int(at(1)?[0] as i8 as i64),
            ColumnType::U8 => Cell::UInt(at(1)?[0] as u64),
            ColumnType::I16 => Cell::Int(i16::from_be_bytes(at(2)?.try_into().ok()?) as i64),
            ColumnType::U16 => Cell::UInt(u16::from_be_bytes(at(2)?.try_into().ok()?) as u64),
            ColumnType::I32 => Cell::Int(i32::from_be_bytes(at(4)?.try_into().ok()?) as i64),
            ColumnType::U32 => Cell::UInt(u32::from_be_bytes(at(4)?.try_into().ok()?) as u64),
            ColumnType::F32 => Cell::Float(f32::from_be_bytes(at(4)?.try_into().ok()?)),
            ColumnType::I64 => Cell::Int(i64::from_be_bytes(at(8)?.try_into().ok()?)),
            ColumnType::U64 => Cell::UInt(u64::from_be_bytes(at(8)?.try_into().ok()?)),
        })
    }
}

fn read_index(page: &[u8], page_no: u32, rows: &mut BTreeMap<u32, RowAt>) -> Result<()> {
    if page.get(..4) != Some(b"EXDF") {
        return Err(FormatError::invalid(F, "not an EXD page (magic)"));
    }
    let index_size = be32(page, 8)? as usize;
    let mut at = 0x20;
    while at < 0x20 + index_size {
        let (id, off) = (be32(page, at)?, be32(page, at + 4)? as usize);
        let len = be32(page, off)?;
        let subrows = be16(page, off + 4)?;
        rows.insert(id, RowAt { page: page_no, start: (off + 6) as u32, len, subrows });
        at += 8;
    }
    Ok(())
}

/// Text of a game string without its markup: the game's strings carry payloads between `0x02` and `0x03` (colours, line
/// breaks, conditions); they are dropped. A payload is `0x02`, a type byte, the length as a packed integer, the data, `0x03`.
fn plain_text(s: &[u8]) -> String {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i] == 0x02 {
            // type, length marker (a value below 0xF0 is length + 1), data, end marker
            let len = s.get(i + 2).map(|l| if *l < 0xF0 { (*l as usize).saturating_sub(1) } else { 0 }).unwrap_or(0);
            i += 3 + len;
            if s.get(i) == Some(&0x03) {
                i += 1;
            }
            continue;
        }
        out.push(s[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::MemSource;

    fn exh(columns: &[(u16, u16)], fixed: u16, variant: u8, pages: &[(u32, u32)], langs: &[u8]) -> Vec<u8> {
        let mut b = b"EXHF".to_vec();
        for v in [3u16, fixed, columns.len() as u16, pages.len() as u16, langs.len() as u16, 0] {
            b.extend_from_slice(&v.to_be_bytes());
        }
        b.extend_from_slice(&[0, variant, 0, 0]);
        b.extend_from_slice(&(pages.iter().map(|p| p.1).sum::<u32>()).to_be_bytes());
        b.extend_from_slice(&[0; 8]);
        for (t, o) in columns {
            b.extend_from_slice(&t.to_be_bytes());
            b.extend_from_slice(&o.to_be_bytes());
        }
        for (s, n) in pages {
            b.extend_from_slice(&s.to_be_bytes());
            b.extend_from_slice(&n.to_be_bytes());
        }
        for l in langs {
            b.extend_from_slice(&[*l, 0]);
        }
        b
    }

    fn exd(rows: &[(u32, Vec<u8>)]) -> Vec<u8> {
        let mut b = b"EXDF".to_vec();
        b.extend_from_slice(&[0, 2, 0, 0]);
        b.extend_from_slice(&((rows.len() * 8) as u32).to_be_bytes());
        b.extend_from_slice(&[0; 20]);
        let mut off = 0x20 + rows.len() * 8;
        let mut body = Vec::new();
        for (id, data) in rows {
            b.extend_from_slice(&id.to_be_bytes());
            b.extend_from_slice(&(off as u32).to_be_bytes());
            body.extend_from_slice(&(data.len() as u32).to_be_bytes());
            body.extend_from_slice(&1u16.to_be_bytes());
            body.extend_from_slice(data);
            off += 6 + data.len();
        }
        b.extend(body);
        b
    }

    #[test]
    fn rows_pages_languages_and_cell_types() {
        // fixed part: string offset (4), u64 (8), i8 (1), packed bool bit 2 (1); heap: "ab\0" "cd\0"
        let cols = [(0, 0), (0xB, 4), (2, 12), (0x1B, 13)];
        let mut s = MemSource::new();
        s.insert("exd/test.exh", exh(&cols, 14, 1, &[(0, 1), (10, 1)], &[1, 2]));
        let row = |text: &[u8], n: u64, k: i8, bit: u8| {
            let mut d = 0u32.to_be_bytes().to_vec();
            d.extend_from_slice(&n.to_be_bytes());
            d.push(k as u8);
            d.push(bit);
            d.extend_from_slice(text);
            d
        };
        s.insert("exd/test_0_en.exd", exd(&[(3, row(b"ab\0", 0x0102030405060708, -2, 4))]));
        s.insert("exd/test_10_en.exd", exd(&[(12, row(b"cd\x02\x1d\x02\x01\x03\0", 7, 3, 0))]));
        let sh = Sheet::load(&s, "Test", Language::French).unwrap();
        assert_eq!(sh.language, Language::English, "an absent language falls back to English");
        assert_eq!(sh.row_count(), 2);
        assert_eq!(sh.cell(3, 0), Some(Cell::Str("ab".into())));
        assert_eq!(sh.cell(3, 1), Some(Cell::UInt(0x0102030405060708)));
        assert_eq!(sh.cell(3, 2), Some(Cell::Int(-2)));
        assert_eq!(sh.cell(3, 3), Some(Cell::Bool(true)));
        assert_eq!(sh.cell(12, 3), Some(Cell::Bool(false)));
        assert_eq!(sh.cell(12, 0), Some(Cell::Str("cd".into())), "markup payloads are dropped");
        assert_eq!(sh.cell(4, 0), None);
        assert_eq!(sh.cell(3, 9), None);
    }

    #[test]
    fn bad_input_is_an_error_not_a_panic() {
        assert!(Header::parse(b"EXHF").is_err());
        assert!(Header::parse(b"XXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX").is_err());
        let mut s = MemSource::new();
        s.insert("exd/t.exh", exh(&[(0, 0)], 4, 1, &[(0, 1)], &[0]));
        s.insert("exd/t_0.exd", b"EXDF\0\x02\0\0\0\0\0\x10".to_vec());
        assert!(Sheet::load(&s, "t", Language::English).is_err());
    }
}
