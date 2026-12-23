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
/// `ClassJobCategory` (position among the columns by offset; found on the installation: the one column whose row lists exactly the
/// job of each of the eight default players' weapons, the neighbour at 33 being "All Classes" for them)
const POS_JOB_CATEGORY: usize = 34;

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
    /// `ClassJobCategory` row (the classes and jobs that may use the item; see [`JobCategories`])
    pub class_job_category: u32,
}

/// The `ClassJobCategory` sheet: row -> the `ClassJob` ids it lists (one boolean column per `ClassJob` row, in row order after the
/// name: the column of job `j` is `j + 1`, checked on the installation for the eight default players' weapons).
pub struct JobCategories {
    rows: HashMap<u32, Vec<u32>>,
}

impl JobCategories {
    pub fn load(source: &dyn GameSource) -> Result<JobCategories> {
        let sheet = Sheet::load(source, "ClassJobCategory", Language::English)?;
        let columns = sheet.header.columns.len();
        let mut rows = HashMap::new();
        for row in sheet.row_ids() {
            let jobs = (1..columns).filter(|&c| sheet.cell(row, c).and_then(|x| x.as_u64()) == Some(1)).map(|c| c as u32 - 1).collect();
            rows.insert(row, jobs);
        }
        Ok(JobCategories { rows })
    }
    pub fn jobs(&self, row: u32) -> &[u32] {
        self.rows.get(&row).map(Vec::as_slice).unwrap_or(&[])
    }
}

/// The job a weapon belongs to: the highest `ClassJob` id its category lists (the job rather than its base class: "MRD WAR" gives WAR,
/// "PGL MNK" gives MNK), `None` when the category lists every class (an id of 40 or more jobs: no particular job) or none.
pub fn job_of_jobs(jobs: &[u32]) -> Option<u32> {
    if jobs.len() > 4 {
        return None;
    }
    jobs.iter().copied().max()
}

/// Which job a player is shown with: the pack's explicit field if it has one, else the one deduced from the main-hand weapon, else the
/// one the pack declares for the role (`party.toml`).
pub fn pick_job<T>(forced: Option<T>, deduced: Option<T>, declared: Option<T>) -> Option<T> {
    forced.or(deduced).or(declared)
}

/// Which job a weapon MODEL belongs to, for the readers that cannot open the `Item` sheet (the web build) or that only hold the model of
/// a look (a look received from another player carries `set` and `type` of its main hand, not the item id): `(set, weapon type)` ->
/// `ClassJob` id, from every main-hand item whose category names a job ([`job_of_jobs`]). A model that two items give to different
/// jobs is left out (no answer rather than a wrong one). Written into the pack by the collection (`game/weapon_jobs.toml`,
/// docs/tech/pack-format.md section 11); a pack without the file simply has no deduced jobs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WeaponJobs {
    by_model: std::collections::BTreeMap<(u16, u16), u32>,
}

impl WeaponJobs {
    /// Path of the table in a pack layer.
    pub const PATH: &'static str = "game/weapon_jobs.toml";

    /// Builds the table from `(model, job)` pairs: `None` jobs (all classes) are ignored, two different jobs for one model drop it.
    pub fn from_pairs(pairs: impl IntoIterator<Item = ((u16, u16), Option<u32>)>) -> WeaponJobs {
        let mut seen: HashMap<(u16, u16), Option<u32>> = HashMap::new();
        for (model, job) in pairs {
            let Some(job) = job else { continue };
            match seen.get(&model) {
                None => {
                    seen.insert(model, Some(job));
                }
                Some(Some(j)) if *j != job => {
                    seen.insert(model, None);
                }
                _ => {}
            }
        }
        WeaponJobs { by_model: seen.into_iter().filter_map(|(m, j)| Some((m, j?))).collect() }
    }

    /// The table of the installation: every main-hand item of the `Item` sheet.
    pub fn from_sheets(items: &ItemSheet, cats: &JobCategories) -> WeaponJobs {
        WeaponJobs::from_pairs(items.ids().filter_map(|id| items.get(id)).filter(|i| i.slot == Some(ItemSlot::MainHand) && i.model_main != 0).map(|i| {
            let m = i.main_hand_model();
            ((m.set, m.weapon_type), job_of_jobs(cats.jobs(i.class_job_category)))
        }))
    }

    /// The job of the weapon model `set` / `weapon_type` (the `wNNNN` and `bTTTT` of its files).
    pub fn job_of(&self, set: u16, weapon_type: u16) -> Option<u32> {
        self.by_model.get(&(set, weapon_type)).copied()
    }

    pub fn len(&self) -> usize {
        self.by_model.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_model.is_empty()
    }

    /// The file text (valid TOML: one `"<set>.<type>" = <ClassJob id>` line per model, sorted).
    pub fn to_text(&self) -> String {
        let mut s = String::from("# Weapon model -> ClassJob id, from the Item and ClassJobCategory sheets (written by --collect-assembled-players).\n[weapon_job]\n");
        for ((set, ty), job) in &self.by_model {
            s.push_str(&format!("\"{set}.{ty}\" = {job}\n"));
        }
        s
    }

    /// Reads [`WeaponJobs::to_text`]; a line it does not understand is skipped (a later version may add keys).
    pub fn parse(text: &str) -> WeaponJobs {
        let mut by_model = std::collections::BTreeMap::new();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let k = k.trim().trim_matches('"');
            let (Some((set, ty)), Ok(job)) = (k.split_once('.'), v.trim().parse::<u32>()) else { continue };
            if let (Ok(set), Ok(ty)) = (set.parse::<u16>(), ty.parse::<u16>()) {
                by_model.insert((set, ty), job);
            }
        }
        WeaponJobs { by_model }
    }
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
    cols: [usize; 5],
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
            (POS_JOB_CATEGORY, ColumnType::U8),
        ];
        let mut cols = [0usize; 5];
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
        let class_job_category = word(self.cols[4]) as u32;
        Some(ItemInfo { id, name, model_main: word(self.cols[1]), model_sub: word(self.cols[2]), slot, two_handed, class_job_category })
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
        let shield = ItemInfo { id: 1, name: String::new(), model_main: 101 | 9 << 16 | 2 << 32, model_sub: 0, slot: Some(ItemSlot::OffHand), two_handed: false, class_job_category: 0 };
        assert_eq!(shield.off_hand_model(), Some(ItemModel { set: 101, weapon_type: 9, variant: 2 }));
        let gun = ItemInfo { id: 2, name: String::new(), model_main: 2027 | 5 << 16 | 2 << 32, model_sub: 2099 | 1 << 16 | 1 << 32, slot: Some(ItemSlot::MainHand), two_handed: true, class_job_category: 0 };
        assert_eq!(gun.off_hand_model(), Some(ItemModel { set: 2099, weapon_type: 1, variant: 1 }));
        assert_eq!(gun.main_hand_model().set, 2027);
        let sword = ItemInfo { model_sub: 0, ..gun };
        assert_eq!(sword.off_hand_model(), None);
    }

    #[test]
    fn a_job_comes_from_the_weapons_category_and_the_pack_field_wins() {
        assert_eq!(job_of_jobs(&[3, 21]), Some(21), "MRD WAR: the job, not the class");
        assert_eq!(job_of_jobs(&[20]), Some(20));
        assert_eq!(job_of_jobs(&(0..44).collect::<Vec<_>>()), None, "All Classes: no job");
        assert_eq!(job_of_jobs(&[]), None);
        // forced field > weapon > declared
        assert_eq!(pick_job(Some(1), Some(2), Some(3)), Some(1));
        assert_eq!(pick_job(None, Some(2), Some(3)), Some(2));
        assert_eq!(pick_job(None, None, Some(3)), Some(3));
        assert_eq!(pick_job::<u32>(None, None, None), None);
    }

    #[test]
    fn the_weapon_job_table_drops_conflicts_ignores_all_classes_and_round_trips() {
        let t = WeaponJobs::from_pairs([((401, 96), Some(21)), ((401, 96), Some(21)), ((101, 9), Some(19)), ((101, 9), Some(20)), ((7, 7), None), ((2501, 27), Some(32))]);
        assert_eq!(t.job_of(401, 96), Some(21));
        assert_eq!(t.job_of(101, 9), None, "two jobs for one model: no answer");
        assert_eq!(t.job_of(7, 7), None, "all classes: no job");
        assert_eq!(t.len(), 2);
        let back = WeaponJobs::parse(&t.to_text());
        assert_eq!(back, t);
        assert!(WeaponJobs::parse("not a table\n[weapon_job]\n\"x.y\" = 3\n\"1.2\" = z\n").is_empty());
    }
}
