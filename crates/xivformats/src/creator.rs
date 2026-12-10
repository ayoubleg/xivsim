//! The choices of the character creator, read from the game's own files (docs/tech/chara-import.md section 10).
//!
//! Sources, all in the game folder and nothing else:
//! - `CharaMakeType` (32 rows, one per clan and gender: row = `(Tribe - 1) x 2 + gender`, the row also carries `Race`, `Tribe`, `Gender`):
//!   28 menus per row, each a struct of 123 columns: `Menu` (row of `Lobby`, the menu's name), `SubMenuMask`, `Customize` (the byte of
//!   the 26 the menu sets), 106 x `SubMenuParam`, `InitVal`, `SubMenuType`, `SubMenuNum`, `LookAt`, 10 x `SubMenuGraphic`; then 12 voices,
//!   8 x 7 `FacialFeatureOption` icons, 3 x 7 starting equipment models, `Race`, `Tribe`, `Gender`. Field names and order: the community schema
//!   EXDSchema (`CharaMakeType.yml`, `CharaMakeCustomize.yml`, `HairMakeType.yml`); the sheets' own column tables confirm the
//!   types and offsets (checked at load: a different layout is an error, never nonsense). Meaning of `SubMenuType`, read on the data:
//!   0 = list of `SubMenuNum` values (the value stored is `SubMenuGraphic[i]`), 1 = list of pictures (value `SubMenuGraphic[i]` when
//!   `SubMenuNum` <= 10, else the `FeatureID` of the `CharaMakeCustomize` row `SubMenuParam[i]`), 2 = colour palette of the clan (skin, hair)
//!   or shared (lips, tattoo, face paint), 3 = eye colour palette, 4 = flag bits (byte 12), 5 = slider (0 to `SubMenuNum`).
//! - `HairMakeType` (same rows): the barber's menus; its hairstyle menu lists **every** hairstyle of the clan, including the ones the
//!   creator does not offer at the start and the ones that need an item or a quest in the game (`CharaMakeCustomize.UnlockLink` / `HintItem`,
//!   kept as [`Choice::locked_in_game`] for information only: this program unlocks everything).
//! - `CharaMakeCustomize` (4000 rows): `Icon`, `Hint` (Lobby text), `HintItem`, `UnlockLink`, `FeatureID` (the value stored in the byte),
//!   `IsPurchasable`.
//! - `Lobby` (texts), `Race` and `Tribe` (names): the language asked for.
//! - `chara/xls/charamake/human.cmp`: the colours of every palette (`cmp`).
//!
//! Loading reads the six small sheets and the colour file once ([`Creator::load`], tens of milliseconds); a [`Catalog`] for one clan is
//! then assembled in memory on demand ([`Creator::catalog`], well under a millisecond).

use crate::chara::CharaCustomize;
use crate::cmp::{CmpFile, Shared};
use crate::excel::{Cell, ColumnType, Language, Sheet};
use crate::source::GameSource;
use crate::{FormatError, Result};

mod looks2;

const F: &str = "creator";

const MENUS: usize = 28;
const HAIR_MENUS: usize = 9;
const PARAMS: usize = 106;
const GRAPHICS: usize = 10;
/// columns of one menu struct
const STRUCT: usize = 3 + PARAMS + 4 + GRAPHICS;
const VOICES: usize = 12;
const FEATURE_ICONS: usize = 8 * 7;
const EQUIPMENT: usize = 3 * 7;
const TYPE_COLUMNS: usize = MENUS * STRUCT + VOICES + FEATURE_ICONS + EQUIPMENT + 3;
const HAIR_COLUMNS: usize = HAIR_MENUS * STRUCT + FEATURE_ICONS + 3;

/// The byte of the 26 a menu sets, with the mask and how its choices write into it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Height,
    Face,
    Hairstyle,
    SkinColor,
    /// the right eye (byte 9); also writes the left one while both are equal. The model assembler reads the **left** eye (byte 15) for both
    /// eyes, so with two different colours the right one has no visible effect yet (OPEN, docs/tech/chara-import.md section 10)
    EyeColor,
    /// byte 15, no menu of the sheet: the second eye colour (see [`Field::EyeColor`])
    EyeColorLeft,
    HairColor,
    /// the flag bits 0..6 of byte 12 (first to seventh option of the face). The sheet has **two** menus on this byte (the facial features,
    /// 5 options, and the tattoos, 2 options; Au Ra and Hrothgar list them in the other order): how the 7 bits are split between them is
    /// OPEN, so an interface should offer seven toggles, one per bit (the sheet has 7 icons per face).
    FacialFeatures,
    /// bit 7 of byte 12 (the legacy tattoo); no menu of the sheet sets it
    LegacyTattoo,
    /// colour of the facial feature (byte 13)
    FeatureColor,
    Eyebrows,
    /// bit 7 of byte 16: 0 large, 1 small
    IrisSize,
    /// low 7 bits of byte 16
    EyeShape,
    Nose,
    Jaw,
    /// low 7 bits of byte 19
    Mouth,
    /// byte 20: the lip colour (bit 7 selects the second page of the palette); for the Hrothgar the sheet makes it a list of 5 fur patterns
    LipColor,
    /// byte 21: muscle tone, tail size or ear length by race
    MuscleOrTail,
    /// byte 22: tail or ear shape
    TailEars,
    Bust,
    /// low 7 bits of byte 24
    FacePaint,
    FacePaintColor,
    /// a byte of the sheet this program does not name (the sheet's own index)
    Other(u8),
    // fields the sheet has no menu for (see [`Catalog::extras`])
    /// bit 7 of byte 7
    Highlights,
    /// byte 11
    HighlightsColor,
    /// bit 7 of byte 19
    Lipstick,
    /// bit 7 of byte 24
    FacePaintReversed,
    // fields of the 8.0 layout (56 bytes), read from the `CMTLooks2*` sheets (docs/tech/npc-re/chara-8.0.md section 2.3). The byte of each
    // is the one the sheet gives; the bits a field takes inside a byte shared by two settings are deduced from the ranges only.
    /// byte 15 as the sheet gives it (0 to 15). In the 26-byte layout it holds the left eye colour; the 8.0 executable reads it as the pupil
    /// size alone when byte 26 is set (the left eye is then the RGB bytes 40 to 42), so the two do not share it in that layout
    /// (chara-8.0-shaders.md section 5)
    Pupil,
    /// byte 33 (0 to 15)
    EyeHighlights,
    /// low 4 bits of byte 34 (0 to 15; the executable reads `byte & 0xF` over 15 as the lip opacity)
    LipOpacity,
    /// bits 4 to 6 of byte 34 (0 to 7; the executable reads them as the lip gloss)
    LipGloss,
    /// byte 35 (4 choices; the executable names the lip mask texture `lip<byte + 1>_mask`)
    LipContour,
    /// byte 31 (240 colours): index of the `human.cmp` palette at `0x1800`, `0xFF` = the main hair colour
    EyelashColor,
    /// byte 32 (240 colours): index of the `human.cmp` palette at `0x1400`, `0xFF` = the main hair colour
    EyebrowColor,
    /// pattern of the second face-paint layer, byte 48
    FacePaint2,
    FacePaintColor2,
    /// opacity of the first face-paint layer, byte 47 (0 to 15)
    FacePaintOpacity,
    FacePaintOpacity2,
    FacePaint3,
    FacePaintColor3,
    FacePaintOpacity3,
}

impl Field {
    fn from_sheet(index: u8) -> Field {
        match index {
            3 => Field::Height,
            5 => Field::Face,
            6 => Field::Hairstyle,
            8 => Field::SkinColor,
            9 => Field::EyeColor,
            10 => Field::HairColor,
            12 => Field::FacialFeatures,
            13 => Field::FeatureColor,
            14 => Field::Eyebrows,
            // the sheet says byte 15 (the second eye colour) but the saved appearances put the iris size in bit 7 of byte 16
            15 => Field::IrisSize,
            16 => Field::EyeShape,
            17 => Field::Nose,
            18 => Field::Jaw,
            19 => Field::Mouth,
            20 => Field::LipColor,
            21 => Field::MuscleOrTail,
            22 => Field::TailEars,
            23 => Field::Bust,
            24 => Field::FacePaint,
            25 => Field::FacePaintColor,
            n => Field::Other(n),
        }
    }

    /// The bytes (red, green, blue) of the free colour of this field in the extended branch (byte 26 set; chara-8.0-shaders.md section 5):
    /// red stays in the byte of the old palette index, green and blue are in the extension. The right eye is bytes 9, 38, 39 and the
    /// left one 40 to 42. `None` for the other fields.
    pub fn rgb_bytes(self) -> Option<[usize; 3]> {
        Some(match self {
            Field::SkinColor => [8, 36, 37],
            Field::HairColor => [10, 27, 28],
            Field::HighlightsColor => [11, 29, 30],
            Field::EyeColor => [9, 38, 39],
            Field::EyeColorLeft => [40, 41, 42],
            _ => return None,
        })
    }

    /// `(byte index, mask)` the field occupies in the 26 bytes; `None` for [`Field::Other`].
    pub fn byte_mask(self) -> Option<(usize, u8)> {
        Some(match self {
            Field::Height => (3, 0xFF),
            Field::Face => (5, 0xFF),
            Field::Hairstyle => (6, 0xFF),
            Field::Highlights => (7, 0x80),
            Field::SkinColor => (8, 0xFF),
            Field::EyeColor => (9, 0xFF),
            Field::EyeColorLeft => (15, 0xFF),
            Field::HairColor => (10, 0xFF),
            Field::HighlightsColor => (11, 0xFF),
            Field::FacialFeatures => (12, 0x7F),
            Field::LegacyTattoo => (12, 0x80),
            Field::FeatureColor => (13, 0xFF),
            Field::Eyebrows => (14, 0xFF),
            Field::IrisSize => (16, 0x80),
            Field::EyeShape => (16, 0x7F),
            Field::Nose => (17, 0xFF),
            Field::Jaw => (18, 0xFF),
            Field::Mouth => (19, 0x7F),
            Field::Lipstick => (19, 0x80),
            Field::LipColor => (20, 0xFF),
            Field::MuscleOrTail => (21, 0xFF),
            Field::TailEars => (22, 0xFF),
            Field::Bust => (23, 0xFF),
            Field::FacePaint => (24, 0x7F),
            Field::FacePaintReversed => (24, 0x80),
            Field::FacePaintColor => (25, 0xFF),
            Field::Pupil => (15, 0xFF),
            Field::EyelashColor => (31, 0xFF),
            Field::EyebrowColor => (32, 0xFF),
            Field::EyeHighlights => (33, 0xFF),
            Field::LipOpacity => (34, 0x0F),
            Field::LipGloss => (34, 0x70),
            Field::LipContour => (35, 0xFF),
            Field::FacePaintOpacity => (47, 0xFF),
            Field::FacePaint2 => (48, 0xFF),
            Field::FacePaintColor2 => (49, 0xFF),
            Field::FacePaintOpacity2 => (50, 0xFF),
            Field::FacePaint3 => (51, 0xFF),
            Field::FacePaintColor3 => (52, 0xFF),
            Field::FacePaintOpacity3 => (53, 0xFF),
            Field::Other(_) => return None,
        })
    }

    /// The field of the 8.0 layout that sits at `byte`, given the largest value its menu offers (two settings share byte 16 and byte 34;
    /// the range tells them apart). Bytes the 8.0 menus do not attribute give [`Field::Other`].
    pub(crate) fn from_byte_8_0(byte: u8, max: u32) -> Field {
        match byte {
            15 => Field::Pupil,
            16 if max <= 1 => Field::IrisSize,
            34 if max <= 7 => Field::LipGloss,
            34 => Field::LipOpacity,
            31 => Field::EyelashColor,
            32 => Field::EyebrowColor,
            33 => Field::EyeHighlights,
            35 => Field::LipContour,
            47 => Field::FacePaintOpacity,
            48 => Field::FacePaint2,
            49 => Field::FacePaintColor2,
            50 => Field::FacePaintOpacity2,
            51 => Field::FacePaint3,
            52 => Field::FacePaintColor3,
            53 => Field::FacePaintOpacity3,
            16 | 3 | 5 | 6 | 8..=14 | 17..=25 => match byte {
                16 => Field::EyeShape,
                b => Field::from_sheet(b),
            },
            b => Field::Other(b),
        }
    }

    /// The value of the field in a customisation (the masked bits, shifted down: a one-bit flag reads 0 or 1).
    pub fn read(self, c: &CharaCustomize) -> u8 {
        let Some((i, mask)) = self.byte_mask() else { return 0 };
        let v = c.byte(i) & mask;
        if mask == 0x80 {
            (v != 0) as u8
        } else {
            v >> mask.trailing_zeros()
        }
    }

    /// Writes `value` into the field, leaving the other bits of the byte alone. The right eye colour also writes the left eye while the
    /// two are equal (the game's saved appearances show both cases: equal in most files, different in some). `Other` is ignored.
    pub fn apply(self, c: &mut CharaCustomize, value: u8) {
        let Some((i, mask)) = self.byte_mask() else { return };
        let v = if mask == 0x80 { if value != 0 { 0x80 } else { 0 } } else { value.checked_shl(mask.trailing_zeros()).unwrap_or(0) & mask };
        // byte 15 is the left eye in the 26-byte layout only; with byte 26 set it is the pupil size (chara-8.0-shaders.md section 5)
        let linked_eyes = self == Field::EyeColor && c.byte(26) == 0 && c.byte(9) == c.byte(15);
        let old = c.byte(i);
        c.set_byte(i, (old & !mask) | v);
        if linked_eyes {
            c.set_byte(15, v);
        }
    }
}

/// The fields that are free RGB colours in the extended branch.
pub const RGB_FIELDS: [Field; 5] = [Field::SkinColor, Field::HairColor, Field::HighlightsColor, Field::EyeColor, Field::EyeColorLeft];

/// How a control is shown and what its choices mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlKind {
    /// pick one of [`Control::choices`]
    List,
    /// pick one of [`Control::choices`], each with a picture ([`Choice::icon`])
    Pictures,
    /// pick a colour of [`Control::palette`]
    Palette,
    /// switch the bits of a flag byte on or off (`count` options)
    Flags,
    /// a slider from 0 to `count`
    Slider,
}

/// One value a list control offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// the value to store in the field
    pub value: u8,
    /// icon id of the picture (the game's icon number), 0 when the sheet gives none
    pub icon: u32,
    /// row of `CharaMakeCustomize` it came from (0 when the value comes straight from the menu)
    pub row: u32,
    /// the game's description of how to get it (empty for a free one)
    pub hint: String,
    /// in the game it needs an item or an unlock; here it is available anyway
    pub locked_in_game: bool,
    /// the creator's own menu offers it at the start (false for a hairstyle only the barber lists)
    pub in_creator_menu: bool,
}

/// One colour of a palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Swatch {
    /// the value to store (the index into the game's 256-entry palette)
    pub index: u8,
    /// the colour as the game stores it, 8-bit sRGB
    pub rgb: [u8; 3],
    pub alpha: u8,
    /// the creator's own menu shows it; the others (the last 64 of the skin, hair and eye palettes) exist in the file and are offered
    /// here too
    pub in_creator_menu: bool,
}

impl Swatch {
    /// The colour the shaders take (`(byte / 255)^2`, established on the players' exports: docs/tech/npc-re/cmp.md).
    pub fn shaded(&self) -> [f32; 3] {
        let c = |b: u8| (b as f32 / 255.0).powi(2);
        [c(self.rgb[0]), c(self.rgb[1]), c(self.rgb[2])]
    }
}

/// Which palette of `human.cmp` a colour control reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteSource {
    /// the clan's skin palette
    Skin,
    /// the clan's hair palette (main colour)
    Hair,
    Eyes,
    HairHighlights,
    /// two pages: the low 7 bits pick the colour, bit 7 the page (the saved appearances of the game use both: bit 7 gives the lighter
    /// alpha of the file's second half)
    Lips,
    FacialFeatures,
    FacePaint,
    /// the eyebrow palette of the 8.0 `human.cmp` (`0x1400`, byte 32; chara-8.0-shaders.md section 5)
    Eyebrows,
    /// the eyelash palette (`0x1800`, byte 31); the value `0xFF` is the main hair colour, not an entry
    Eyelashes,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Palette {
    pub source: PaletteSource,
    /// all 256 entries of the file, in index order
    pub swatches: Vec<Swatch>,
}

/// One menu of the creator for a clan.
#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub field: Field,
    pub kind: ControlKind,
    /// row of `Lobby` naming the menu
    pub menu: u32,
    /// the menu's name in the language asked for
    pub label: String,
    /// the byte index the sheet gives (differs from the field's byte for [`Field::IrisSize`] only)
    pub sheet_byte: u8,
    /// `SubMenuNum`: number of choices, of palette entries the menu shows, of flag options, or the top of the slider
    pub count: u32,
    /// `InitVal`: the starting choice (a position in `choices` for a list, the value for the others)
    pub init: u8,
    pub choices: Vec<Choice>,
    pub palette: Option<Palette>,
    /// the name of the group of menus this control belongs to (8.0 layout: "Eyes" for the shape, iris, pupil and highlights sliders);
    /// the same as `label` for a control that is alone
    pub group: String,
    /// the sheet names the byte (or the control's range) but the exact bits or the role are deduced, not proven: the value is carried and
    /// editable, an interface may mark it. Always false for the 26-byte layout
    pub unproven: bool,
}

/// Shown next to a list that is not the game's own menu but the files present in the game folder (no number of choices of its own).
/// The one place this label is defined; docs/tech/chara-import.md section 20.4 explains it.
pub const LIST_FROM_FILES: &str = "list deduced from the files";

impl Control {
    /// The value this menu starts with.
    pub fn default_value(&self) -> u8 {
        match self.kind {
            ControlKind::List | ControlKind::Pictures => self.choices.get(self.init as usize).or(self.choices.first()).map(|c| c.value).unwrap_or(0),
            _ => self.init,
        }
    }

    /// Smallest and largest value of a slider, or of the flag byte (0..=`count`).
    pub fn bounds(&self) -> (u8, u8) {
        match self.kind {
            ControlKind::Slider => (0, self.count.min(255) as u8),
            ControlKind::Flags => (0, 0x7F),
            _ => (self.choices.iter().map(|c| c.value).min().unwrap_or(0), self.choices.iter().map(|c| c.value).max().unwrap_or(0)),
        }
    }

    /// Sets this control's value in a customisation.
    pub fn apply(&self, c: &mut CharaCustomize, value: u8) {
        self.field.apply(c, value);
    }

    /// The value this control holds in a customisation.
    pub fn current(&self, c: &CharaCustomize) -> u8 {
        self.field.read(c)
    }
}

/// A field the game has but whose menu the sheet does not list (switches and the highlight colour). Their place in the bytes comes from the
/// public plugin sources the project already cites (`CustomizeIndex`, docs/tech/chara-import.md section 8.1) and from the saved appearances of the game
/// (bit 7 set on byte 7, 16, 19 and 20 in real files).
#[derive(Clone, Debug, PartialEq)]
pub struct Extra {
    pub field: Field,
    pub palette: Option<Palette>,
}

/// Everything the creator offers for one race, clan and gender.
#[derive(Clone, Debug, PartialEq)]
pub struct Catalog {
    pub race: u8,
    pub tribe: u8,
    pub gender: u8,
    /// the menus in the game's order
    pub controls: Vec<Control>,
    /// every hairstyle of the clan (the barber's list), in the barber's order
    pub hairstyles: Vec<Choice>,
    /// the 7 icons of the facial feature options, one row per face of the sheet (8 rows; which row belongs to which face is not established)
    pub facial_feature_icons: Vec<[u32; 7]>,
    pub extras: Vec<Extra>,
    /// what the sheets did not let this program place (8.0 layout; empty for the 26-byte layout): shown or logged, never fatal
    pub warnings: Vec<String>,
    /// `hairstyles` is [`LIST_FROM_FILES`]: the barber's menu of the sheets is not readable, so the hairstyles are the models present for
    /// this body, numbered, without icon or name
    pub hairstyles_from_files: bool,
}

impl Catalog {
    pub fn control(&self, field: Field) -> Option<&Control> {
        self.controls.iter().find(|c| c.field == field)
    }

    /// This catalog is the 8.0 layout (its menus include the pupil and eyelash colour of `CMTLooks2`): skin, hair, highlights and the
    /// two eyes are then free RGB colours ([`Field::rgb_bytes`]) once the appearance is switched to the extended branch.
    pub fn is_extended(&self) -> bool {
        self.controls.iter().any(|c| matches!(c.field, Field::Pupil | Field::EyelashColor))
    }

    /// The palette a colour field reads (a menu of the sheet or one of the extras).
    pub fn palette_of(&self, f: Field) -> Option<&Palette> {
        self.control(f).and_then(|c| c.palette.as_ref()).or_else(|| self.extras.iter().find(|e| e.field == f).and_then(|e| e.palette.as_ref()))
    }

    /// The colour of an RGB field: the three bytes when the appearance is on the extended branch (byte 26 set), else the colour of the
    /// palette entry its old index picks. `None` for a field that has no RGB form or an index outside the palette.
    pub fn rgb_read(&self, c: &CharaCustomize, f: Field) -> Option<[u8; 3]> {
        let at = f.rgb_bytes()?;
        if c.byte(26) != 0 {
            return Some([c.byte(at[0]), c.byte(at[1]), c.byte(at[2])]);
        }
        let i = f.read(c);
        self.palette_of(f)?.swatches.iter().find(|s| s.index == i).map(|s| s.rgb)
    }

    /// Switches an appearance to the extended branch (byte 26), keeping what it shows: every RGB field takes the colour of its palette
    /// entry, and byte 15 (the left eye index of the 26-byte layout) becomes the pupil size, at the menu's starting value. Nothing
    /// happens when byte 26 is already set.
    pub fn extend(&self, c: &mut CharaCustomize) {
        if c.byte(26) != 0 {
            return;
        }
        let colours: Vec<(Field, [u8; 3])> = RGB_FIELDS.iter().filter_map(|f| self.rgb_read(c, *f).map(|v| (*f, v))).collect();
        c.set_byte(26, 1);
        c.set_byte(15, self.control(Field::Pupil).map(|p| p.default_value()).unwrap_or(0));
        for (f, v) in colours {
            self.rgb_put(c, f, v);
        }
    }

    fn rgb_put(&self, c: &mut CharaCustomize, f: Field, v: [u8; 3]) {
        if let Some(at) = f.rgb_bytes() {
            for (b, x) in at.iter().zip(v) {
                c.set_byte(*b, x);
            }
        }
    }

    /// Writes a free colour into an RGB field (switching the appearance to the extended branch first when it is not on it).
    pub fn rgb_write(&self, c: &mut CharaCustomize, f: Field, v: [u8; 3]) {
        if f.rgb_bytes().is_none() {
            return;
        }
        self.extend(c);
        self.rgb_put(c, f, v);
    }

    /// A customisation made of the menus' starting values, for this race, clan and gender.
    pub fn default_customize(&self) -> CharaCustomize {
        let mut c = CharaCustomize { race: self.race, tribe: self.tribe, gender: self.gender, age: 1, height: 50, head: 1, hair: 1, ..Default::default() };
        for ctl in &self.controls {
            if matches!(ctl.field, Field::Other(_)) {
                continue;
            }
            ctl.apply(&mut c, ctl.default_value());
        }
        // the hairstyle starts at the barber's position, which is another list
        c
    }
}

/// A clan of the creator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clan {
    pub race: u8,
    pub tribe: u8,
    pub gender: u8,
    /// row of `CharaMakeType` / `HairMakeType`
    pub row: u32,
}

/// The creator's sheets and colours, loaded once.
pub struct Creator {
    types: Sheet,
    /// `HairMakeType` of the 26-byte layout (absent in the 8.0 layout, whose barber menu is not readable)
    hair: Option<Sheet>,
    /// the 8.0 menu sheets, when the game folder has them (chosen from the sheets' contents, never by a setting)
    looks2: Option<looks2::Looks2>,
    custom: Sheet,
    lobby: Sheet,
    race_names: Option<Sheet>,
    tribe_names: Option<Sheet>,
    cmp: CmpFile,
    type_cols: Vec<usize>,
    hair_cols: Vec<usize>,
    /// Icon, Hint, HintItem, UnlockLink, FeatureID
    custom_cols: [usize; 5],
    clans: Vec<Clan>,
    hair_rows: Vec<(Clan, u32)>,
}

fn invalid(m: impl Into<String>) -> FormatError {
    FormatError::invalid(F, m)
}

/// The five columns of `CharaMakeCustomize` the creator reads (`Icon`, `Hint`, `HintItem`, `UnlockLink`, `FeatureID`), checked.
fn custom_columns(custom: &Sheet) -> Result<[usize; 5]> {
    let corder = custom.columns_by_offset();
    if corder.len() != 7 {
        return Err(invalid(format!("layout changed: CharaMakeCustomize has {} columns, 7 expected", corder.len())));
    }
    for (pos, ty) in [(0, ColumnType::U32), (1, ColumnType::U32), (2, ColumnType::U32), (3, ColumnType::U16), (4, ColumnType::U8)] {
        if custom.header.columns[corder[pos]].ty != ty {
            return Err(invalid(format!("layout changed: CharaMakeCustomize column {pos} is {:?}, {ty:?} expected", custom.header.columns[corder[pos]].ty)));
        }
    }
    Ok([corder[0], corder[1], corder[2], corder[3], corder[4]])
}

fn u(sheet: &Sheet, row: u32, col: usize) -> u64 {
    sheet.cell(row, col).and_then(|c| c.as_u64()).unwrap_or(0)
}

impl Creator {
    /// Reads the sheets and `human.cmp`. `language` is the language of the texts (English when the game has no such files).
    pub fn load(source: &dyn GameSource, language: Language) -> Result<Creator> {
        let types = Sheet::load(source, "CharaMakeType", language)?;
        let custom = Sheet::load(source, "CharaMakeCustomize", language)?;
        let lobby = Sheet::load(source, "Lobby", language)?;
        let type_cols = types.columns_by_offset();
        // The layout is told by the sheets: `CharaMakeType` with the 26-byte columns is the earlier one; the thinner sheet next to
        // `CMTLooks2` is the 8.0 one (docs/tech/npc-re/chara-8.0.md section 2.2).
        if type_cols.len() != TYPE_COLUMNS && source.exists("exd/cmtlooks2.exh") {
            let cmp = CmpFile::parse(&source.read("chara/xls/charamake/human.cmp")?)?;
            let names = |name: &str| Sheet::load(source, name, language).ok().filter(|s| s.header.columns.len() >= 2 && s.header.columns.iter().take(2).all(|c| c.ty == ColumnType::String));
            let corder = custom_columns(&custom)?;
            let (clans, l) = looks2::Looks2::load(source, language, &types)?;
            return Ok(Creator { types, hair: None, looks2: Some(l), custom, lobby, race_names: names("Race"), tribe_names: names("Tribe"), cmp, type_cols, hair_cols: Vec::new(), custom_cols: corder, clans, hair_rows: Vec::new() });
        }
        let hair = Sheet::load(source, "HairMakeType", language)?;
        let hair_cols = hair.columns_by_offset();
        if type_cols.len() != TYPE_COLUMNS || hair_cols.len() != HAIR_COLUMNS {
            return Err(invalid(format!("layout changed: CharaMakeType has {} columns ({TYPE_COLUMNS} expected), HairMakeType {} ({HAIR_COLUMNS})", type_cols.len(), hair_cols.len())));
        }
        // the types of the first menu and of the tail
        let check = |s: &Sheet, cols: &[usize], at: usize, ty: ColumnType, what: &str| -> Result<()> {
            if s.header.columns[cols[at]].ty != ty {
                return Err(invalid(format!("layout changed: {what} (column {at}) is {:?}, {ty:?} expected", s.header.columns[cols[at]].ty)));
            }
            Ok(())
        };
        for (s, cols) in [(&types, &type_cols), (&hair, &hair_cols)] {
            check(s, cols, 0, ColumnType::U32, "Menu")?;
            check(s, cols, 2, ColumnType::U32, "Customize")?;
            check(s, cols, 3 + PARAMS, ColumnType::U8, "InitVal")?;
            check(s, cols, 3 + PARAMS + 2, ColumnType::U8, "SubMenuNum")?;
            check(s, cols, 3 + PARAMS + 4, ColumnType::U8, "SubMenuGraphic")?;
        }
        let custom_cols = custom_columns(&custom)?;
        let cmp = CmpFile::parse(&source.read("chara/xls/charamake/human.cmp")?)?;
        let names = |name: &str| Sheet::load(source, name, language).ok().filter(|s| s.header.columns.len() >= 2 && s.header.columns.iter().take(2).all(|c| c.ty == ColumnType::String));
        let tail = MENUS * STRUCT + VOICES + FEATURE_ICONS + EQUIPMENT;
        let clans_of = |s: &Sheet, cols: &[usize], at: usize| -> Vec<(Clan, u32)> {
            s.row_ids()
                .map(|row| (Clan { race: u(s, row, cols[at]) as u8, tribe: u(s, row, cols[at + 1]) as u8, gender: u(s, row, cols[at + 2]) as u8, row }, row))
                .collect()
        };
        let clans: Vec<Clan> = clans_of(&types, &type_cols, tail).into_iter().map(|(c, _)| c).collect();
        let hair_rows = clans_of(&hair, &hair_cols, HAIR_MENUS * STRUCT + FEATURE_ICONS);
        // every clan of the sheet must agree with the colour file's rule: row = (tribe - 1) x 2 + gender
        for c in &clans {
            if c.row != (c.tribe.max(1) as u32 - 1) * 2 + c.gender as u32 {
                return Err(invalid(format!("CharaMakeType row {} is tribe {} gender {}: the row rule of the colour file does not hold", c.row, c.tribe, c.gender)));
            }
        }
        Ok(Creator { types, hair: Some(hair), looks2: None, custom, lobby, race_names: names("Race"), tribe_names: names("Tribe"), cmp, type_cols, hair_cols, custom_cols, clans, hair_rows })
    }

    /// The clans the creator has (32: 16 tribes x 2 genders), with their race.
    pub fn clans(&self) -> &[Clan] {
        &self.clans
    }

    /// Clans of one race (its tribes, both genders).
    pub fn clans_of_race(&self, race: u8) -> Vec<&Clan> {
        self.clans.iter().filter(|c| c.race == race).collect()
    }

    /// The race name for a gender (the sheet gives a masculine and a feminine form), in the language of the load.
    pub fn race_name(&self, race: u8, gender: u8) -> Option<String> {
        self.name(self.race_names.as_ref()?, race as u32, gender)
    }

    /// The clan name for a gender.
    pub fn tribe_name(&self, tribe: u8, gender: u8) -> Option<String> {
        self.name(self.tribe_names.as_ref()?, tribe as u32, gender)
    }

    fn name(&self, s: &Sheet, row: u32, gender: u8) -> Option<String> {
        let cols = s.columns_by_offset();
        match s.cell(row, cols[(gender.min(1)) as usize])? {
            Cell::Str(t) => Some(t).filter(|t| !t.is_empty()),
            _ => None,
        }
    }

    /// A text of the `Lobby` sheet.
    pub fn text(&self, row: u32) -> Option<String> {
        if row == 0 || !self.lobby.has_row(row) {
            return None;
        }
        let cols = self.lobby.columns_by_offset();
        match self.lobby.cell(row, *cols.first()?)? {
            Cell::Str(t) => Some(t).filter(|t| !t.is_empty()),
            _ => None,
        }
    }

    fn palette(&self, source: PaletteSource, clan: Option<usize>, count: u32) -> Palette {
        let mut swatches = Vec::with_capacity(256);
        for i in 0..=255u8 {
            let c = match source {
                PaletteSource::Skin => clan.and_then(|c| self.cmp.skin(c, i)),
                PaletteSource::Hair => clan.and_then(|c| self.cmp.hair(c, i)).map(|(m, _)| m),
                PaletteSource::Eyes => Some(self.cmp.shared(Shared::Eyes, i)),
                PaletteSource::HairHighlights => Some(self.cmp.shared(Shared::HairHighlights, i)),
                PaletteSource::Lips => Some(self.cmp.shared(Shared::Lips, i)),
                PaletteSource::FacialFeatures => Some(self.cmp.shared(Shared::FacialFeatures, i)),
                PaletteSource::FacePaint => Some(self.cmp.shared(Shared::FacePaint, i)),
                PaletteSource::Eyebrows => Some(self.cmp.shared(Shared::Eyebrows, i)),
                PaletteSource::Eyelashes => Some(self.cmp.shared(Shared::Eyelashes, i)),
            }
            .map(|r| r.0)
            .unwrap_or([0, 0, 0, 0]);
            // two-page palettes: the menu shows `count` colours on each page (low 7 bits), the file holds 128 per page
            let paged = matches!(source, PaletteSource::Lips | PaletteSource::FacePaint);
            let in_menu = if paged { (i & 0x7F) as u32 <= count.saturating_sub(1) } else { (i as u32) < count };
            swatches.push(Swatch { index: i, rgb: [c[0], c[1], c[2]], alpha: c[3], in_creator_menu: in_menu });
        }
        Palette { source, swatches }
    }

    /// A `Choice` of the `CharaMakeCustomize` row.
    fn customize_choice(&self, row: u32, in_menu: bool) -> Option<Choice> {
        if !self.custom.has_row(row) {
            return None;
        }
        let c = self.custom_cols;
        let hint = self.text(u(&self.custom, row, c[1]) as u32).unwrap_or_default();
        let hint_item = u(&self.custom, row, c[2]);
        let unlock = u(&self.custom, row, c[3]);
        Some(Choice {
            value: u(&self.custom, row, c[4]) as u8,
            icon: u(&self.custom, row, c[0]) as u32,
            row,
            hint,
            locked_in_game: hint_item != 0 || unlock != 0,
            in_creator_menu: in_menu,
        })
    }

    /// Menus of one sheet row: `(menu index, customize byte)` of those that are used.
    fn menu_cell(&self, sheet: &Sheet, cols: &[usize], row: u32, m: usize, offset: usize) -> u64 {
        u(sheet, row, cols[m * STRUCT + offset])
    }

    /// The hairstyles of a clan, from the barber's menu, flagged by whether the creator's own menu offers them.
    fn hairstyles(&self, clan: &Clan, in_creator: &[u32]) -> Vec<Choice> {
        let Some(hair) = &self.hair else { return Vec::new() };
        let Some((_, row)) = self.hair_rows.iter().find(|(c, _)| c.race == clan.race && c.tribe == clan.tribe && c.gender == clan.gender) else { return Vec::new() };
        for m in 0..HAIR_MENUS {
            if self.menu_cell(hair, &self.hair_cols, *row, m, 2) != 6 {
                continue;
            }
            let num = self.menu_cell(hair, &self.hair_cols, *row, m, 3 + PARAMS + 2) as usize;
            return (0..num.min(PARAMS))
                .filter_map(|i| {
                    let param = self.menu_cell(hair, &self.hair_cols, *row, m, 3 + i) as u32;
                    self.customize_choice(param, in_creator.contains(&param))
                })
                .collect();
        }
        Vec::new()
    }

    /// The creator's menus for a race, clan and gender (`None` when the sheet has no such clan).
    pub fn catalog(&self, race: u8, tribe: u8, gender: u8) -> Option<Catalog> {
        let clan = self.clans.iter().find(|c| c.race == race && c.tribe == tribe && c.gender == gender)?.clone();
        if let Some(l) = &self.looks2 {
            return Some(self.catalog_looks2(l, &clan));
        }
        let row = clan.row;
        let block = CmpFile::clan(tribe, gender);
        let mut controls: Vec<Control> = Vec::new();
        let mut creator_hair_rows: Vec<u32> = Vec::new();
        for m in 0..MENUS {
            let cell = |o: usize| self.menu_cell(&self.types, &self.type_cols, row, m, o);
            let menu = cell(0) as u32;
            let custom = cell(2) as u8;
            let kind_code = cell(3 + PARAMS + 1) as u8;
            let num = cell(3 + PARAMS + 2) as u32;
            // an unused menu, and the voice (byte 0 is the race: the voice is not one of the 26 bytes)
            if menu == 0 || custom == 0 {
                continue;
            }
            let field = Field::from_sheet(custom);
            let init = cell(3 + PARAMS) as u8;
            let kind = match kind_code {
                0 => ControlKind::List,
                1 => ControlKind::Pictures,
                2 | 3 => ControlKind::Palette,
                4 => ControlKind::Flags,
                _ => ControlKind::Slider,
            };
            let mut choices = Vec::new();
            if matches!(kind, ControlKind::List | ControlKind::Pictures) {
                let graphics: Vec<u8> = (0..GRAPHICS).map(|i| cell(3 + PARAMS + 4 + i) as u8).collect();
                for i in 0..(num as usize).min(PARAMS) {
                    let param = cell(3 + i) as u32;
                    if num as usize <= GRAPHICS {
                        // the value is in the menu itself; a picture menu's parameter is the icon, a list's is another text id
                        let icon = if kind == ControlKind::Pictures { param } else { 0 };
                        choices.push(Choice { value: graphics[i], icon, row: 0, hint: String::new(), locked_in_game: false, in_creator_menu: true });
                    } else if let Some(ch) = self.customize_choice(param, true) {
                        if field == Field::Hairstyle {
                            creator_hair_rows.push(param);
                        }
                        choices.push(ch);
                    }
                }
            }
            let palette = (kind == ControlKind::Palette).then(|| {
                let source = match field {
                    Field::SkinColor => Some(PaletteSource::Skin),
                    Field::HairColor => Some(PaletteSource::Hair),
                    Field::EyeColor => Some(PaletteSource::Eyes),
                    Field::FeatureColor => Some(PaletteSource::FacialFeatures),
                    Field::LipColor => Some(PaletteSource::Lips),
                    Field::FacePaintColor => Some(PaletteSource::FacePaint),
                    _ => None,
                };
                source.map(|s| self.palette(s, block, num))
            });
            controls.push(Control {
                field,
                kind,
                menu,
                label: self.text(menu).unwrap_or_default(),
                sheet_byte: custom,
                count: num,
                init,
                choices,
                palette: palette.flatten(),
                group: self.text(menu).unwrap_or_default(),
                unproven: false,
            });
        }
        let hairstyles = self.hairstyles(&clan, &creator_hair_rows);
        // the highlight colour has no menu in the sheet: its palette is the shared highlight one, offered like the hair colours
        let hair_count = controls.iter().find(|c| c.field == Field::HairColor).map(|c| c.count).unwrap_or(192);
        let eyes = controls.iter().find(|c| c.field == Field::EyeColor).map(|c| c.count).unwrap_or(192);
        let extras = vec![
            Extra { field: Field::EyeColorLeft, palette: Some(self.palette(PaletteSource::Eyes, block, eyes)) },
            Extra { field: Field::Highlights, palette: None },
            Extra { field: Field::HighlightsColor, palette: Some(self.palette(PaletteSource::HairHighlights, block, hair_count)) },
            Extra { field: Field::Lipstick, palette: None },
            Extra { field: Field::FacePaintReversed, palette: None },
            Extra { field: Field::LegacyTattoo, palette: None },
        ];
        let icons_at = MENUS * STRUCT + VOICES;
        let facial_feature_icons = (0..8)
            .map(|f| {
                let mut a = [0u32; 7];
                for (k, v) in a.iter_mut().enumerate() {
                    *v = u(&self.types, row, self.type_cols[icons_at + f * 7 + k]) as u32;
                }
                a
            })
            .collect();
        Some(Catalog { race, tribe, gender, controls, hairstyles, facial_feature_icons, extras, warnings: Vec::new(), hairstyles_from_files: false })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_bytes_keep_their_other_bits() {
        let mut c = CharaCustomize { eyes: 0x82, mouth: 0x03, face_paint: 0x84, ..Default::default() };
        // iris size and eye shape share byte 16
        assert_eq!((Field::IrisSize.read(&c), Field::EyeShape.read(&c)), (1, 2));
        Field::EyeShape.apply(&mut c, 5);
        assert_eq!(c.eyes, 0x85);
        Field::IrisSize.apply(&mut c, 0);
        assert_eq!(c.eyes, 5);
        // lipstick and mouth share byte 19
        assert_eq!((Field::Lipstick.read(&c), Field::Mouth.read(&c)), (0, 3));
        Field::Lipstick.apply(&mut c, 1);
        assert_eq!(c.mouth, 0x83);
        Field::Mouth.apply(&mut c, 0xFF);
        assert_eq!(c.mouth, 0xFF, "a mouth value is held to its 7 bits, the switch stays");
        Field::Mouth.apply(&mut c, 1);
        assert_eq!(c.mouth, 0x81);
        // face paint and its flip
        assert_eq!((Field::FacePaint.read(&c), Field::FacePaintReversed.read(&c)), (4, 1));
        // a field the sheet gives that this program does not name changes nothing
        let before = c.clone();
        Field::Other(2).apply(&mut c, 9);
        assert_eq!(c, before);
    }

    #[test]
    fn the_right_eye_drags_the_left_one_only_while_they_agree() {
        let mut c = CharaCustomize { r_eye_color: 10, l_eye_color: 10, ..Default::default() };
        Field::EyeColor.apply(&mut c, 20);
        assert_eq!((c.r_eye_color, c.l_eye_color), (20, 20));
        Field::EyeColorLeft.apply(&mut c, 30);
        Field::EyeColor.apply(&mut c, 40);
        assert_eq!((c.r_eye_color, c.l_eye_color), (40, 30));
    }

    #[test]
    fn every_named_field_lives_in_the_26_bytes() {
        for f in [Field::Height, Field::Face, Field::Hairstyle, Field::SkinColor, Field::EyeColor, Field::HairColor, Field::FacialFeatures, Field::FeatureColor, Field::Eyebrows, Field::IrisSize, Field::EyeShape, Field::Nose, Field::Jaw, Field::Mouth, Field::LipColor, Field::MuscleOrTail, Field::TailEars, Field::Bust, Field::FacePaint, Field::FacePaintColor, Field::Highlights, Field::HighlightsColor, Field::Lipstick, Field::FacePaintReversed, Field::LegacyTattoo, Field::EyeColorLeft] {
            let (i, m) = f.byte_mask().unwrap();
            assert!(i < 26 && m != 0, "{f:?}");
        }
        assert_eq!(Field::from_sheet(15), Field::IrisSize, "the sheet's byte 15 of the iris menu is bit 7 of byte 16 in the files");
        assert_eq!(Field::from_sheet(7), Field::Other(7));
    }

    #[test]
    fn a_control_defaults_by_position_for_lists_and_by_value_for_the_rest() {
        let choice = |v: u8| Choice { value: v, icon: 0, row: 0, hint: String::new(), locked_in_game: false, in_creator_menu: true };
        let mut ctl = Control { field: Field::Face, kind: ControlKind::Pictures, menu: 1, label: String::new(), sheet_byte: 5, count: 3, init: 2, choices: vec![choice(5), choice(6), choice(7)], palette: None, group: String::new(), unproven: false };
        assert_eq!(ctl.default_value(), 7);
        ctl.init = 9;
        assert_eq!(ctl.default_value(), 5, "a position past the list falls back to the first choice");
        ctl.kind = ControlKind::Palette;
        assert_eq!(ctl.default_value(), 9);
        ctl.kind = ControlKind::Slider;
        ctl.count = 100;
        assert_eq!(ctl.bounds(), (0, 100));
    }

    fn rgb_catalog() -> Catalog {
        let palette = |source| Palette { source, swatches: (0..4u8).map(|i| Swatch { index: i, rgb: [i * 10, i * 20, i * 30], alpha: 255, in_creator_menu: true }).collect() };
        let ctl = |field, kind, palette: Option<Palette>, init| Control { field, kind, menu: 0, label: String::new(), sheet_byte: 0, count: 15, init, choices: Vec::new(), palette, group: String::new(), unproven: false };
        Catalog {
            race: 1,
            tribe: 1,
            gender: 0,
            controls: vec![
                ctl(Field::SkinColor, ControlKind::Palette, Some(palette(PaletteSource::Skin)), 0),
                ctl(Field::EyeColor, ControlKind::Palette, Some(palette(PaletteSource::Eyes)), 0),
                ctl(Field::Pupil, ControlKind::Slider, None, 7),
            ],
            hairstyles: Vec::new(),
            facial_feature_icons: Vec::new(),
            extras: vec![Extra { field: Field::EyeColorLeft, palette: Some(palette(PaletteSource::Eyes)) }],
            warnings: Vec::new(),
            hairstyles_from_files: false,
        }
    }

    #[test]
    fn the_free_colours_keep_the_look_when_the_extended_branch_is_switched_on() {
        let cat = rgb_catalog();
        assert!(cat.is_extended());
        let mut c = CharaCustomize::default();
        c.set_byte(8, 2);
        c.set_byte(9, 1);
        c.set_byte(15, 3);
        assert_eq!(cat.rgb_read(&c, Field::SkinColor), Some([20, 40, 60]));
        assert_eq!(cat.rgb_read(&c, Field::EyeColorLeft), Some([30, 60, 90]));
        // writing the right eye switches to the extended branch: the others keep their colours, byte 15 becomes the pupil size
        cat.rgb_write(&mut c, Field::EyeColor, [200, 100, 50]);
        assert_ne!(c.byte(26), 0);
        assert_eq!((c.byte(9), c.byte(38), c.byte(39)), (200, 100, 50));
        assert_eq!(cat.rgb_read(&c, Field::SkinColor), Some([20, 40, 60]));
        assert_eq!((c.byte(8), c.byte(36), c.byte(37)), (20, 40, 60));
        assert_eq!((c.byte(40), c.byte(41), c.byte(42)), (30, 60, 90));
        assert_eq!(c.byte(15), 7);
        // a second write does not touch the other colours
        cat.rgb_write(&mut c, Field::SkinColor, [1, 2, 3]);
        assert_eq!(cat.rgb_read(&c, Field::EyeColor), Some([200, 100, 50]));
        assert_eq!(cat.rgb_read(&c, Field::SkinColor), Some([1, 2, 3]));
        // a field with no free form is left alone
        cat.rgb_write(&mut c, Field::Face, [9, 9, 9]);
        assert_eq!(c.byte(5), 0);
    }
}
