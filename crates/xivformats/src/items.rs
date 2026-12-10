//! The game's item table (`Item` sheet) seen as what a character needs: name, main and secondary model, equipment slot.
//!
//! The rows come from [`crate::excel`]. Which column means what is taken from the community schema of the sheet (EXDSchema, MIT,
//! file `Item.yml`: fields listed in the order of their data in the row) and **checked on the game's own data** at load time:
//! the reader refuses a sheet whose column types do not fit instead of reading nonsense. Positions (counted in that order, see
//! [`crate::excel::Sheet::columns_by_offset`]): 3 `Name`, 10 `ModelMain` (u64), 11 `ModelSub` (u64), 78 `EquipSlotCategory` (u8, a row
//! of the sheet of the same name). A later game patch can move them: that is the "layout changed" error.
//!
//! Model words (checked here on the game files: the Vigil set of the test NPC Haurchefant, `e0015` variants 156 / 70 / 160 and
//! `e0011` variant 182, and his weapons `w0202 b0001 v5` and `w0101 b0009 v2`, are the models of the items "Vigil ...", "Dzemael
//! Winglet" and "House Fortemps Kite Shield"; the encoding is also the one the community tools Penumbra / Glamourer read):
//! armour `set | variant << 16`; weapon `set | weapon type << 16 | variant << 32`. The secondary word is the second model of a
//! weapon (the off-hand of a two-handed weapon such as a firearm), read by the off-hand slot when the item is not itself an off-hand item.
//!
//! Slots: the sheet `EquipSlotCategory` has one `i8` column per slot, in the order main hand, off hand, head, body, gloves, waist,
//! legs, feet, ears, neck, wrists, right ring, left ring, soul crystal: 1 = the item goes there, -1 = it blocks the slot (a two-handed
//! weapon blocks the off hand). Checked on the rows 1..=24 of the game.

use std::collections::HashMap;

use crate::excel::{Cell, ColumnType, Language, Sheet};
use crate::source::GameSource;
use crate::{FormatError, Result};

const F: &str = "items";

const POS_NAME: usize = 3;
const POS_MODEL_MAIN: usize = 10;
const POS_MODEL_SUB: usize = 11;
const POS_SLOT_CATEGORY: usize = 78;

/// Slots of `EquipSlotCategory`, in the order of the sheet's columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ItemSlot {
    MainHand,
    OffHand,
    Head,
    Body,
    Hands,
    Waist,
    Legs,
    Feet,
    Ears,
    Neck,
    Wrists,
    FingerR,
    FingerL,
    SoulCrystal,
}

impl ItemSlot {
    const ALL: [ItemSlot; 14] = [
        ItemSlot::MainHand,
        ItemSlot::OffHand,
        ItemSlot::Head,
        ItemSlot::Body,
        ItemSlot::Hands,
        ItemSlot::Waist,
        ItemSlot::Legs,
        ItemSlot::Feet,
        ItemSlot::Ears,
        ItemSlot::Neck,
        ItemSlot::Wrists,
        ItemSlot::FingerR,
        ItemSlot::FingerL,
        ItemSlot::SoulCrystal,
    ];
}

/// A model of an item: `set` (`eNNNN` / `wNNNN`), `weapon_type` (the `bTTTT` folder; 0 for armour), `variant` (row of the `.imc`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemModel {
    pub set: u16,
    pub weapon_type: u16,
    pub variant: u16,
}

impl ItemModel {
    /// Armour word: `set | variant << 16`.
    pub fn armour(word: u64) -> ItemModel {
        ItemModel { set: word as u16, weapon_type: 0, variant: (word >> 16) as u16 }
    }
    /// Weapon word: `set | weapon type << 16 | variant << 32`.
    pub fn weapon(word: u64) -> ItemModel {
        ItemModel { set: word as u16, weapon_type: (word >> 16) as u16, variant: (word >> 32) as u16 }
    }
}

/// One row of the item table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemInfo {
    pub id: u32,
    pub name: String,
    /// raw `ModelMain` word
    pub model_main: u64,
    /// raw `ModelSub` word
    pub model_sub: u64,
    /// the slot the item goes to (the first the category lists; a ring: the right one)
    pub slot: Option<ItemSlot>,
    /// the item takes both hands (main hand 1, off hand -1 in its category)
    pub two_handed: bool,
}

impl ItemInfo {
    pub fn is_weapon(&self) -> bool {
        matches!(self.slot, Some(ItemSlot::MainHand | ItemSlot::OffHand))
    }
    /// The model the item gives to an armour or accessory slot.
    pub fn armour_model(&self) -> ItemModel {
        ItemModel::armour(self.model_main)
    }
    /// The model the item gives to the main hand.
    pub fn main_hand_model(&self) -> ItemModel {
        ItemModel::weapon(self.model_main)
    }
    /// The model the item gives to the off hand: its own model when it is an off-hand item (a shield), else its secondary
    /// model (what a main-hand item carries for the other hand).
    pub fn off_hand_model(&self) -> Option<ItemModel> {
        if self.slot == Some(ItemSlot::OffHand) {
            (self.model_main != 0).then(|| ItemModel::weapon(self.model_main))
        } else {
            (self.model_sub != 0).then(|| ItemModel::weapon(self.model_sub))
        }
    }
}

/// The `Item` sheet in one language.
pub struct ItemSheet {
    sheet: Sheet,
    cols: [usize; 4],
    /// `EquipSlotCategory` row -> (slot, two-handed)
    categories: HashMap<u32, (Option<ItemSlot>, bool)>,
}

impl ItemSheet {
    /// Loads the sheet; `language` falls back to English when the game has no such text files.
    pub fn load(source: &dyn GameSource, language: Language) -> Result<ItemSheet> {
        let sheet = Sheet::load(source, "Item", language)?;
        let order = sheet.columns_by_offset();
        let want = [
            (POS_NAME, ColumnType::String),
            (POS_MODEL_MAIN, ColumnType::U64),
            (POS_MODEL_SUB, ColumnType::U64),
            (POS_SLOT_CATEGORY, ColumnType::U8),
        ];
        let mut cols = [0usize; 4];
        for (i, (pos, ty)) in want.iter().enumerate() {
            let col = *order.get(*pos).ok_or_else(|| FormatError::invalid(F, "the Item sheet has fewer columns than expected"))?;
            if sheet.header.columns[col].ty != *ty {
                return Err(FormatError::invalid(F, format!("Item sheet layout changed: column {pos} is {:?}, {ty:?} expected", sheet.header.columns[col].ty)));
            }
            cols[i] = col;
        }
        let cat = Sheet::load(source, "EquipSlotCategory", Language::None)?;
        let mut categories = HashMap::new();
        for row in cat.row_ids() {
            let v: Vec<i64> = (0..ItemSlot::ALL.len()).map(|c| cat.cell(row, c).and_then(|x| x.as_i64()).unwrap_or(0)).collect();
            let slot = v.iter().position(|x| *x > 0).map(|i| ItemSlot::ALL[i]);
            categories.insert(row, (slot, v[0] > 0 && v[1] < 0));
        }
        Ok(ItemSheet { sheet, cols, categories })
    }

    /// The language the names are in (the one asked for, or the fallback).
    pub fn language(&self) -> Language {
        self.sheet.language
    }

    /// Languages the game lists for the sheet (the files of some may not be installed).
    pub fn languages(&self) -> &[Language] {
        &self.sheet.header.languages
    }

    pub fn row_count(&self) -> usize {
        self.sheet.row_count()
    }

    /// All the row ids.
    pub fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.sheet.row_ids()
    }

    /// The item with this row id.
    pub fn get(&self, id: u32) -> Option<ItemInfo> {
        if !self.sheet.has_row(id) {
            return None;
        }
        let name = match self.sheet.cell(id, self.cols[0])? {
            Cell::Str(s) => s,
            _ => String::new(),
        };
        let word = |c: usize| self.sheet.cell(id, c).and_then(|x| x.as_u64()).unwrap_or(0);
        let cat = self.sheet.cell(id, self.cols[3]).and_then(|x| x.as_u64()).unwrap_or(0) as u32;
        let (slot, two_handed) = self.categories.get(&cat).copied().unwrap_or((None, false));
        Some(ItemInfo { id, name, model_main: word(self.cols[1]), model_sub: word(self.cols[2]), slot, two_handed })
    }

    /// The name of a row alone, in the sheet's language (cheaper than [`ItemSheet::get`] when only the text is wanted).
    pub fn name(&self, id: u32) -> Option<String> {
        match self.sheet.cell(id, self.cols[0])? {
            Cell::Str(s) => Some(s),
            _ => None,
        }
    }

    /// Items whose main model is this word (a lookup by model, for tests and tools).
    pub fn find_by_main_model(&self, word: u64) -> Vec<ItemInfo> {
        self.ids().filter_map(|id| self.get(id)).filter(|i| i.model_main == word).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_words_split_as_the_game_packs_them() {
        let a = ItemModel::armour(15 | 156 << 16);
        assert_eq!((a.set, a.weapon_type, a.variant), (15, 0, 156));
        let w = ItemModel::weapon(202 | 1 << 16 | 5 << 32);
        assert_eq!((w.set, w.weapon_type, w.variant), (202, 1, 5));
    }

    #[test]
    fn the_off_hand_model_comes_from_the_secondary_word_unless_the_item_is_an_off_hand() {
        let shield = ItemInfo { id: 1, name: String::new(), model_main: 101 | 9 << 16 | 2 << 32, model_sub: 0, slot: Some(ItemSlot::OffHand), two_handed: false };
        assert_eq!(shield.off_hand_model(), Some(ItemModel { set: 101, weapon_type: 9, variant: 2 }));
        let gun = ItemInfo { id: 2, name: String::new(), model_main: 2027 | 5 << 16 | 2 << 32, model_sub: 2099 | 1 << 16 | 1 << 32, slot: Some(ItemSlot::MainHand), two_handed: true };
        assert_eq!(gun.off_hand_model(), Some(ItemModel { set: 2099, weapon_type: 1, variant: 1 }));
        assert_eq!(gun.main_hand_model().set, 2027);
        let sword = ItemInfo { model_sub: 0, ..gun };
        assert_eq!(sword.off_hand_model(), None);
    }
}
