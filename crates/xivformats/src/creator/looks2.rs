//! Second reader of the creator's menus: the 8.0 layout, where `CharaMakeType` is thin and the menus live in the `CMTLooks2*` sheets
//! (docs/tech/npc-re/chara-8.0.md section 2; docs/tech/chara-import.md section 20.4). It builds the same [`Catalog`] as the 26-byte reader,
//! so an interface needs no code per setting: every [`Control`] carries its field (byte, mask), its kind, its range and its label.
//!
//! How a menu line of `CMTLooks2` (28 per clan) is read, all checked on the data of the benchmark and nothing else:
//! text (`Lobby` row), kind, field id, four references, four starting values. The kind and the field id say which sheet each reference
//! points to (the table in [`Creator::catalog_looks2`]); a pair this reader has not seen is **skipped with a warning**, never guessed.
//! What is open stays open: the meaning of the field id, of the flags of `CMTLooks2DecalItem` and `CMTLooks2HairItem`, the palette of
//! the eyelash and eyebrow colours (offered as a plain number), the bytes of the skin, hair and eye colours (taken from the 26-byte layout,
//! flagged `unproven`), and the barber's hairstyle menu (`HairMakeType` / `HMTLooks2` have no data pages in the benchmark: the list is the
//! hairstyle models present in the game folder, [`super::LIST_FROM_FILES`]).

use std::collections::HashMap;

use super::*;
use crate::chara::CharaFile;

/// One sheet with its columns in data order.
struct S {
    sheet: Sheet,
    cols: Vec<usize>,
}

impl S {
    /// Loads the sheet when it exists with `columns` columns; otherwise says why in `warn`.
    fn load(source: &dyn GameSource, language: Language, name: &str, columns: usize, warn: &mut Vec<String>) -> Option<S> {
        match Sheet::load(source, name, language) {
            Ok(sheet) => {
                let cols = sheet.columns_by_offset();
                if cols.len() == columns {
                    Some(S { sheet, cols })
                } else {
                    warn.push(format!("{name}: {} columns, {columns} expected: its menus are left out", cols.len()));
                    None
                }
            }
            Err(e) => {
                warn.push(format!("{name}: {e}: its menus are left out"));
                None
            }
        }
    }

    /// Value of column `i` (in data order) of sub-row `sub` of `row`; 0 when absent.
    fn n(&self, row: u32, sub: u16, i: usize) -> u64 {
        self.sheet.cell_sub(row, sub, self.cols[i]).and_then(|c| c.as_u64()).unwrap_or(0)
    }

    fn has(&self, row: u32) -> bool {
        row != 0 && self.sheet.has_row(row)
    }
}

/// The 8.0 menu sheets of a game folder.
pub(crate) struct Looks2 {
    menus: S,
    base: Option<S>,
    color: Option<S>,
    decal: Option<S>,
    face: Option<S>,
    hair: Option<S>,
    face_option: Option<S>,
    body: Option<S>,
    face_item: Option<S>,
    hair_item: Option<S>,
    body_item: Option<S>,
    decal_item: Option<S>,
    /// per clan row: the hairstyle numbers whose model exists in the game folder
    hair_files: HashMap<u32, Vec<u8>>,
    warnings: Vec<String>,
}

fn col_at(s: &Sheet, offset: u16, ty: ColumnType, what: &str) -> Result<usize> {
    let i = s.header.columns.iter().position(|c| c.offset == offset).ok_or_else(|| invalid(format!("layout changed: CharaMakeType has no column at {offset} ({what})")))?;
    if s.header.columns[i].ty != ty {
        return Err(invalid(format!("layout changed: CharaMakeType {what} (offset {offset}) is {:?}, {ty:?} expected", s.header.columns[i].ty)));
    }
    Ok(i)
}

impl Looks2 {
    /// Reads the sheets. Returns the clans (from the thin `CharaMakeType`: `Race` at 408, `Tribe` at 412, `Gender` at 420) and the menus.
    pub(crate) fn load(source: &dyn GameSource, language: Language, types: &Sheet) -> Result<(Vec<Clan>, Looks2)> {
        let (cr, ct, cg) = (col_at(types, 408, ColumnType::I32, "Race")?, col_at(types, 412, ColumnType::I32, "Tribe")?, col_at(types, 420, ColumnType::I8, "Gender")?);
        let clans: Vec<Clan> = types.row_ids().map(|row| Clan { race: u(types, row, cr) as u8, tribe: u(types, row, ct) as u8, gender: u(types, row, cg) as u8, row }).collect();
        for c in &clans {
            if c.row != (c.tribe.max(1) as u32 - 1) * 2 + c.gender as u32 {
                return Err(invalid(format!("CharaMakeType row {} is tribe {} gender {}: the row rule of the colour file does not hold", c.row, c.tribe, c.gender)));
            }
        }
        let mut warnings = Vec::new();
        let w = &mut warnings;
        let menus = S::load(source, language, "CMTLooks2", 12, w).ok_or_else(|| invalid(format!("CMTLooks2 unreadable: {}", w.join("; "))))?;
        let mut l = Looks2 {
            menus,
            base: S::load(source, language, "CMTLooks2Base", 19, w),
            color: S::load(source, language, "CMTLooks2Color", 9, w),
            decal: S::load(source, language, "CMTLooks2Decal", 7, w),
            face: S::load(source, language, "CMTLooks2Face", 5, w),
            hair: S::load(source, language, "CMTLooks2Hair", 5, w),
            face_option: S::load(source, language, "CMTLooks2FaceOption", 12, w),
            body: S::load(source, language, "CMTLooks2Body", 5, w),
            face_item: S::load(source, language, "CMTLooks2FaceItem", 4, w),
            hair_item: S::load(source, language, "CMTLooks2HairItem", 4, w),
            body_item: S::load(source, language, "CMTLooks2BodyItem", 4, w),
            decal_item: S::load(source, language, "CMTLooks2DecalItem", 9, w),
            hair_files: HashMap::new(),
            warnings: Vec::new(),
        };
        // the barber's menu is not readable (no data pages in the benchmark): the hairstyles are the models present, per body
        let mut by_body: HashMap<u16, Vec<u8>> = HashMap::new();
        for c in &clans {
            let f = CharaFile { customize: CharaCustomize { race: c.race, tribe: c.tribe, gender: c.gender, age: 1, ..Default::default() }, ..Default::default() };
            let code = f.body_code();
            let list = by_body.entry(code).or_insert_with(|| (1..=255u8).filter(|n| source.exists(&format!("chara/human/c{code:04}/obj/hair/h{n:04}/model/c{code:04}h{n:04}_hir.mdl"))).collect());
            l.hair_files.insert(c.row, list.clone());
        }
        l.warnings = warnings;
        l.warnings.push("HairMakeType / HMTLooks2: no readable data pages in the 8.0 layout, the hairstyle list is deduced from the files".into());
        Ok((clans, l))
    }
}

/// Whether the field's value is held in a byte or bits this program deduced rather than read.
fn unproven_field(f: Field) -> bool {
    // pupil, lip opacity / gloss and the eyelash / eyebrow palettes are settled by the reverse of the executable (chara-8.0-shaders.md
    // sections 3 and 5); a byte the sheets name but no reverse attributes stays deduced
    matches!(f, Field::Other(_))
}

impl Creator {
    fn text_or(&self, id: u64, fallback: &str) -> String {
        self.text(id as u32).unwrap_or_else(|| fallback.to_string())
    }

    #[allow(clippy::too_many_arguments)]
    fn control(&self, field: Field, kind: ControlKind, menu: u32, label: String, group: &str, count: u32, init: u64, choices: Vec<Choice>, palette: Option<Palette>, unproven: bool) -> Control {
        Control { field, kind, menu, label, sheet_byte: field.byte_mask().map(|(b, _)| b as u8).unwrap_or(0), count, init: init.min(255) as u8, choices, palette, group: group.to_string(), unproven: unproven || unproven_field(field) }
    }

    fn value_choices(values: impl Iterator<Item = (u8, u32, bool)>) -> Vec<Choice> {
        values.map(|(value, icon, locked)| Choice { value, icon, row: 0, hint: String::new(), locked_in_game: locked, in_creator_menu: true }).collect()
    }

    /// A line of `CMTLooks2Base`: a slider (no choice text) or a list (one text per choice).
    fn base_leaf(&self, l: &Looks2, r: u64, menu: u32, group: &str, init: u64) -> Option<Control> {
        let b = l.base.as_ref()?;
        let r = r as u32;
        if !b.has(r) {
            return None;
        }
        let (text, byte, max) = (b.n(r, 0, 0), b.n(r, 0, 1) as u8, b.n(r, 0, 18) as u32);
        // byte 0 is the voice, which is not one of the customisation bytes
        if byte == 0 {
            return None;
        }
        let field = Field::from_byte_8_0(byte, max);
        let label = self.text_or(text, group);
        let has_texts = (4..16).any(|i| b.n(r, 0, i) != 0);
        if has_texts {
            let choices = Self::value_choices((0..=max.min(105)).map(|v| (v as u8, 0, false)));
            Some(self.control(field, ControlKind::List, menu, label, group, choices.len() as u32, init, choices, None, false))
        } else {
            Some(self.control(field, ControlKind::Slider, menu, label, group, max, init, Vec::new(), None, false))
        }
    }

    /// A line of `CMTLooks2Color`: a palette, or a plain number where the palette is not identified. `f` is the field id of the menu line,
    /// which tells the three colours whose line has no byte (skin, hair, eyes) apart.
    fn color_leaf(&self, l: &Looks2, r: u64, f: u64, menu: u32, group: &str, init: u64, block: Option<usize>) -> Option<Control> {
        let c = l.color.as_ref()?;
        let r = r as u32;
        if !c.has(r) {
            return None;
        }
        let (text, byte, count) = (c.n(r, 0, 0), c.n(r, 0, 1) as u8, c.n(r, 0, 8) as u32);
        let (field, inherited) = if byte != 0 {
            (Field::from_byte_8_0(byte, 255), false)
        } else {
            // these lines carry no byte (OPEN): the bytes of the 26-byte layout stand in, which the migration of the saved file keeps
            (
                match f {
                    36 => Field::EyeColor,
                    37 => Field::HairColor,
                    38 => Field::SkinColor,
                    _ => return None,
                },
                true,
            )
        };
        let source = match field {
            Field::SkinColor => Some(PaletteSource::Skin),
            Field::HairColor => Some(PaletteSource::Hair),
            Field::EyeColor => Some(PaletteSource::Eyes),
            Field::FeatureColor => Some(PaletteSource::FacialFeatures),
            Field::LipColor => Some(PaletteSource::Lips),
            Field::FacePaintColor | Field::FacePaintColor2 | Field::FacePaintColor3 => Some(PaletteSource::FacePaint),
            Field::EyelashColor => Some(PaletteSource::Eyelashes),
            Field::EyebrowColor => Some(PaletteSource::Eyebrows),
            _ => None,
        };
        let label = self.text_or(text, group);
        Some(match source {
            Some(s) => self.control(field, ControlKind::Palette, menu, label, group, count, init, Vec::new(), Some(self.palette(s, block, count)), inherited),
            None => self.control(field, ControlKind::Slider, menu, label, group, count.saturating_sub(1), init, Vec::new(), None, true),
        })
    }

    /// A line of `CMTLooks2Decal`: the pattern of one of the three layers, from `CMTLooks2DecalItem`.
    fn decal_leaf(&self, l: &Looks2, r: u64, layer: u64, menu: u32, group: &str, init: u64) -> Option<Control> {
        let (d, items) = (l.decal.as_ref()?, l.decal_item.as_ref()?);
        let r = r as u32;
        if !d.has(r) || layer > 2 {
            return None;
        }
        let byte = d.n(r, 0, 1 + layer as usize) as u8;
        let item = d.n(r, 0, 4) as u32;
        // the first column of an item is a row of `CharaMakeCustomize` (as in the 26-byte layout, where the face paint menu lists those rows):
        // that row holds the pattern's thumbnail, the second column the value to store
        let values = (0..64u16).map(|k| (items.n(item, k, 0), items.n(item, k, 1), k)).take_while(|(text, value, k)| *k == 0 || *text != 0 || *value != 0);
        let choices: Vec<Choice> = values
            .map(|(row, v, _)| {
                let shown = self.customize_choice(row as u32, true);
                Choice { value: v as u8, icon: shown.as_ref().map_or(0, |c| c.icon), row: shown.map_or(0, |c| c.row), hint: String::new(), locked_in_game: false, in_creator_menu: true }
            })
            .collect();
        let field = Field::from_byte_8_0(byte, 255);
        Some(self.control(field, ControlKind::List, menu, self.text_or(d.n(r, 0, 0), group), group, choices.len() as u32, init, choices, None, false))
    }

    /// A line of `CMTLooks2Face`, `Hair` or `Body`: a list of choices from the matching item sheet. Faces and bodies have an icon and the
    /// value written; hairstyles have the value in the first column and the display order in the second.
    fn item_leaf(&self, l: &Looks2, which: Item, r: u64, menu: u32, group: &str, init: u64) -> Option<Control> {
        let (lines, items) = match which {
            Item::Face => (l.face.as_ref()?, l.face_item.as_ref()?),
            Item::Hair => (l.hair.as_ref()?, l.hair_item.as_ref()?),
            Item::Body => (l.body.as_ref()?, l.body_item.as_ref()?),
        };
        let r = r as u32;
        if !lines.has(r) {
            return None;
        }
        let byte = lines.n(r, 0, 1) as u8;
        let (item, text) = (lines.n(r, 0, 2) as u32, lines.n(r, 0, 0));
        let mut rows: Vec<(u64, Choice)> = Vec::new();
        for k in 0..64u16 {
            let (first, order) = (items.n(item, k, 0), items.n(item, k, 1));
            // the lock flags of these sheets are OPEN (no value is withheld here either way)
            let choice = match which {
                // a hairstyle item is a row of `CharaMakeCustomize` (value and thumbnail), as in the barber's menu of the 26-byte layout
                Item::Hair => {
                    if first == 0 {
                        break;
                    }
                    match self.customize_choice(first as u32, true) {
                        Some(c) => c,
                        None => continue,
                    }
                }
                _ => {
                    let value = items.n(item, k, 2);
                    if first == 0 && value == 0 && k > 0 {
                        break;
                    }
                    Choice { value: value as u8, icon: first as u32, row: 0, hint: String::new(), locked_in_game: false, in_creator_menu: true }
                }
            };
            rows.push((order, choice));
        }
        rows.sort_by_key(|(o, _)| *o);
        let choices: Vec<Choice> = rows.into_iter().map(|(_, c)| c).collect();
        let (kind, field) = match which {
            Item::Face => (ControlKind::Pictures, Field::Face),
            Item::Hair => (ControlKind::List, Field::Hairstyle),
            Item::Body => (ControlKind::Pictures, Field::from_byte_8_0(byte, 255)),
        };
        Some(self.control(field, kind, menu, self.text_or(text, group), group, choices.len() as u32, init, choices, None, false))
    }

    /// A line of `CMTLooks2FaceOption`: switches on the face-option byte (one bit per option; how the bits are split between the two
    /// menus that share byte 12 stays open, as in the 26-byte layout).
    fn option_leaf(&self, l: &Looks2, r: u64, menu: u32, group: &str) -> Option<Control> {
        let o = l.face_option.as_ref()?;
        let r = r as u32;
        if !o.has(r) {
            return None;
        }
        // the first reference may be row 0 (a real row); after it a zero ends the list
        let n = 1 + (3..11).take_while(|i| o.n(r, 0, *i) != 0).count();
        Some(self.control(Field::FacialFeatures, ControlKind::Flags, menu, group.to_string(), group, n as u32, 0, Vec::new(), None, true))
    }

    /// Every hairstyle (value -> row, thumbnail) of the block of 130 rows of `CharaMakeCustomize` that holds `row`. **Deduced from the data**:
    /// the hairstyle rows come in blocks of 130 starting at row `1 + 130 n` (rows 1 to 105 are the first set, 131 the second; the creator's
    /// own lists start at the first row of their block), unused rows are zero; a value found twice keeps its first row.
    fn hair_block(&self, row: u32) -> HashMap<u8, Choice> {
        const BLOCK: u32 = 130;
        let start = 1 + BLOCK * ((row.max(1) - 1) / BLOCK);
        let mut found: HashMap<u8, Choice> = HashMap::new();
        for r in start..start + BLOCK {
            if let Some(c) = self.customize_choice(r, false) {
                if c.icon != 0 && c.value != 0 {
                    found.entry(c.value).or_insert(c);
                }
            }
        }
        found
    }

    /// The 8.0 menus of one clan.
    pub(super) fn catalog_looks2(&self, l: &Looks2, clan: &Clan) -> Catalog {
        let block = CmpFile::clan(clan.tribe, clan.gender);
        let row = clan.row;
        let mut controls: Vec<Control> = Vec::new();
        let mut warnings = l.warnings.clone();
        for k in 0..28u16 {
            let m = |i: usize| l.menus.n(row, k, i);
            let (text, kind, f) = (m(0) as u32, m(1), m(2));
            if text == 0 && kind == 0 {
                continue;
            }
            let group = self.text(text).unwrap_or_default();
            let refs = [m(3), m(4), m(5), m(6)];
            let inits = [m(8), m(9), m(10), m(11)];
            let mut found: Vec<Option<Control>> = Vec::new();
            // which sheet each reference points to: by kind, and for the kinds that share a sheet family by field id (checked on the data)
            match (kind, f) {
                (1, _) => found.push(self.item_leaf(l, Item::Hair, refs[0], text, &group, inits[0])),
                (2, 5) => found.push(self.item_leaf(l, Item::Face, refs[0], text, &group, inits[0])),
                (2, _) | (4, 1..=3) => {
                    for (i, r) in refs.iter().enumerate().filter(|(_, r)| **r != 0) {
                        found.push(self.base_leaf(l, *r, text, &group, inits[i]));
                    }
                }
                (3, _) => found.push(self.option_leaf(l, refs[0], text, &group)),
                (4, _) => {
                    found.push(self.item_leaf(l, Item::Body, refs[0], text, &group, inits[0]));
                    found.push(self.base_leaf(l, refs[1], text, &group, inits[1]));
                }
                (5, _) => found.push(self.color_leaf(l, refs[0], f, text, &group, inits[0], block)),
                // the voice is not one of the customisation bytes
                (6, _) => {}
                (7, 24..=26) => {
                    found.push(self.decal_leaf(l, refs[0], f - 24, text, &group, inits[0]));
                    found.push(self.color_leaf(l, refs[1], f, text, &group, inits[1], block));
                    found.push(self.base_leaf(l, refs[2], text, &group, inits[2]));
                }
                (7, 27) => {
                    found.push(self.color_leaf(l, refs[0], f, text, &group, inits[0], block));
                    found.push(self.base_leaf(l, refs[1], text, &group, inits[1]));
                    found.push(self.base_leaf(l, refs[2], text, &group, inits[2]));
                }
                _ => {
                    warnings.push(format!("menu line {k} ({group:?}): kind {kind} with field id {f} is not known, left out"));
                    continue;
                }
            }
            let before = controls.len();
            controls.extend(found.into_iter().flatten());
            if controls.len() == before && kind != 6 {
                warnings.push(format!("menu line {k} ({group:?}): its references point to no readable line, left out"));
            }
        }
        super::assign_face_bits(&mut controls);
        // the barber's list: the hairstyle models present, plus every hairstyle of the creator's own menu
        let in_menu: Vec<u8> = controls.iter().find(|c| c.field == Field::Hairstyle).map(|c| c.choices.iter().map(|c| c.value).collect()).unwrap_or_default();
        let mut values: Vec<u8> = l.hair_files.get(&row).cloned().unwrap_or_default();
        values.extend(&in_menu);
        values.sort_unstable();
        values.dedup();
        // thumbnails: the barber's list has none of its own here, but the hairstyles of the creator's menu name rows of `CharaMakeCustomize`
        // and those rows sit in a block of 130 (one block per hair set) that holds every hairstyle of the set with its thumbnail
        let creator_rows: Vec<u32> = controls.iter().find(|c| c.field == Field::Hairstyle).map(|c| c.choices.iter().map(|c| c.row).filter(|r| *r != 0).collect()).unwrap_or_default();
        let styles = creator_rows.iter().min().map(|r| self.hair_block(*r)).unwrap_or_default();
        let hairstyles = values
            .into_iter()
            .map(|v| {
                let known = styles.get(&v);
                Choice { value: v, icon: known.map_or(0, |c| c.icon), row: known.map_or(0, |c| c.row), hint: known.map(|c| c.hint.clone()).unwrap_or_default(), locked_in_game: known.is_some_and(|c| c.locked_in_game), in_creator_menu: in_menu.contains(&v) }
            })
            .collect();
        let hair_count = controls.iter().find(|c| c.field == Field::HairColor).map(|c| c.count).unwrap_or(192);
        let extras = vec![
            Extra { field: Field::Highlights, palette: None },
            Extra { field: Field::HighlightsColor, palette: Some(self.palette(PaletteSource::HairHighlights, block, hair_count)) },
            Extra { field: Field::Lipstick, palette: None },
            Extra { field: Field::FacePaintReversed, palette: None },
            Extra { field: Field::LegacyTattoo, palette: None },
        ];
        Catalog { race: clan.race, tribe: clan.tribe, gender: clan.gender, controls, hairstyles, facial_feature_icons: Vec::new(), extras, warnings, hairstyles_from_files: true }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Item {
    Face,
    Hair,
    Body,
}
