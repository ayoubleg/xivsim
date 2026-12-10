//! The game's `Stain` sheet: the dyes (id, name in the game's languages, colour, shade, metallic flag).
//!
//! The rows come from [`crate::excel`]. The columns are the community schema's (EXDSchema, MIT, `Stain.yml`: fields in the order
//! of their data, see [`crate::excel::Sheet::columns_by_offset`]) and **checked on the game's own data** when the sheet loads: positions
//! 0 `Name` (text), 2 `Color` (`u32`, `0x00RRGGBB`), 5 `Shade` (`u8`), 6 `SubOrder` (`u8`), 7 `IsMetallic` (bit). Checked on the
//! rows: row 1 is "Snow White" with colour `E4DFD0`, rows 115..=120 (shade 10) are the "Metallic ..." dyes and carry the metallic bit.
//! Row 0 is "No Color" (no dye); the dye ids a character carries (`Stain`, `Stain2`) are these row numbers.

use crate::excel::{Cell, ColumnType, Language, Sheet};
use crate::source::GameSource;
use crate::{FormatError, Result};

const F: &str = "stain";

const POS_NAME: usize = 0;
const POS_COLOR: usize = 2;
const POS_SHADE: usize = 5;
const POS_SUB_ORDER: usize = 6;
const POS_METALLIC: usize = 7;

/// One dye of the sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stain {
    pub id: u8,
    /// the name in the language of the sheet
    pub name: String,
    /// `[r, g, b]` (the sheet's colour, an sRGB colour as the game stores it)
    pub color: [u8; 3],
    /// the shade group the dye picker lists it under
    pub shade: u8,
    /// its place inside the shade group
    pub sub_order: u8,
    pub metallic: bool,
}

/// The `Stain` sheet in one language.
pub struct StainSheet {
    sheet: Sheet,
    cols: [usize; 5],
}

impl StainSheet {
    /// Loads the sheet; `language` falls back to English when the game has no such text files.
    pub fn load(source: &dyn GameSource, language: Language) -> Result<StainSheet> {
        let sheet = Sheet::load(source, "Stain", language)?;
        let order = sheet.columns_by_offset();
        let want = [
            (POS_NAME, ColumnType::String),
            (POS_COLOR, ColumnType::U32),
            (POS_SHADE, ColumnType::U8),
            (POS_SUB_ORDER, ColumnType::U8),
            (POS_METALLIC, ColumnType::PackedBool(0)),
        ];
        let mut cols = [0usize; 5];
        for (i, (pos, ty)) in want.iter().enumerate() {
            let col = *order.get(*pos).ok_or_else(|| FormatError::invalid(F, "the Stain sheet has fewer columns than expected"))?;
            if sheet.header.columns[col].ty != *ty {
                return Err(FormatError::invalid(F, format!("Stain sheet layout changed: column {pos} is {:?}, {ty:?} expected", sheet.header.columns[col].ty)));
            }
            cols[i] = col;
        }
        Ok(StainSheet { sheet, cols })
    }

    /// The language the names are in (the one asked for, or the fallback).
    pub fn language(&self) -> Language {
        self.sheet.language
    }

    /// Dye ids of the sheet, `0` ("No Color") included.
    pub fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.sheet.row_ids()
    }

    /// The dye with this id (0 is "No Color").
    pub fn get(&self, id: u8) -> Option<Stain> {
        let row = id as u32;
        if !self.sheet.has_row(row) {
            return None;
        }
        let name = match self.sheet.cell(row, self.cols[0])? {
            Cell::Str(s) => s.trim().to_string(),
            _ => String::new(),
        };
        let num = |c: usize| self.sheet.cell(row, c).and_then(|x| x.as_u64()).unwrap_or(0);
        let rgb = num(self.cols[1]) as u32;
        Some(Stain {
            id,
            name,
            color: [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8],
            shade: num(self.cols[2]) as u8,
            sub_order: num(self.cols[3]) as u8,
            metallic: num(self.cols[4]) != 0,
        })
    }

    /// Name of a dye in this sheet's language.
    pub fn name(&self, id: u8) -> Option<String> {
        self.get(id).map(|s| s.name)
    }
}
