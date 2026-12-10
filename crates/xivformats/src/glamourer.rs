//! Designs of the game plugin Glamourer (public project, Apache-2.0): a character's customisation, worn items (by item id), dyes and a few
//! display switches, as a shared text or as a design file of the plugin's configuration folder.
//!
//! Source (read, nothing copied; branch `testing` of the plugin and of its game-data library, the files named here):
//! - `Glamourer/Designs/DesignConverter.cs`: the shared text is **base64 of one version byte followed by a gzip stream of the design's UTF-8 JSON**
//!   (`ToBase64` writes version [`WRITE_VERSION`] = 6 in "uncompressed" version mode: the version byte sits before the compressed data,
//!   not inside it; `CompressionFunctions.cs` of the same author's `Luna` library describes the modes). `FromData` reads: first byte `{` =
//!   the JSON itself; 1, 2, 4 = old fixed-size binary blobs (`DesignBase64Migration.cs`; not read here); 3 and 6 = version byte + gzip
//!   JSON; 5 = 95 bytes of an old binary block, then version byte + gzip JSON.
//! - `Glamourer/Designs/DesignBase.cs` (`Serialize*`, `Load*`): the JSON document, `FileVersion` 1 for a shared design.
//!   `Equipment.<slot>` = `{ItemId, Stain, Stain2, Crest?, Apply*}`; slots `MainHand OffHand Head Body Hands Legs Feet Ears Neck Wrists RFinger LFinger`;
//!   the display switches `Hat {Show}`, `VieraEars {Show}`, `Visor {IsToggled}`, `Weapon {Show}`; `Bonus.Glasses {BonusId}`; `Customize.<name> {Value}`
//!   (the raw byte, or its masked bits, of each option of the 26 customise bytes); `Customize.Wetness`; `Parameters` (colour overrides) and `Materials`.
//!   `Apply*` say which parts the plugin applies when it puts the design on a character; **they are ignored here: the value is always taken**.
//! - `Glamourer/Designs/Design.cs`: a design file of the plugin's configuration folder (`designs/<guid>.json`, `FilenameService.cs`) is the same document
//!   with `FileVersion` 3 (1 and 2 are migrated by the plugin) and more fields (`Identifier`, `Name`, `Description`, `Tags`, `Color`, `Links`, `Mods`...).
//! - `Penumbra.GameData/Enums/CustomizeIndex.cs` (`ToByteAndMask`): where each option sits in the 26 bytes, with the bit mask of the options that share
//!   a byte (`Highlights` 0x80 of byte 7, `FacialFeature1..7` and `LegacyTattoo` bits of byte 12, `EyeShape` 0x7F / `SmallIris` 0x80 of byte 16, `Mouth` 0x7F /
//!   `Lipstick` 0x80 of byte 19, `FacePaint` 0x7F / `FacePaintReversed` 0x80 of byte 24). A masked option's `Value` is the masked byte (Lipstick on = 128).
//!   `Gender` is the game's byte (0 male, 1 female; the plugin adds 1 only inside its own enum).
//! - `Glamourer/Services/ItemManager.cs`: special item ids. `Nothing` = `u32::MAX - 128 - slot`, `Smallclothes` = `u32::MAX - 256 - slot` (slot = the number of
//!   the plugin's `EquipSlot` enum: main hand 1, off hand 2, head 3, body 4, hands 5, legs 7, feet 8, ears 9, neck 10, wrists 11, right ring 12, left ring 14);
//!   an off-hand "nothing" of a weapon type is `u32::MAX - 384 - type`. The smallclothes are the model set 9903 variant 1. `Penumbra.GameData/Structs/IdTypes.cs`
//!   (`CustomItemId`): an id with bit 48 set is a custom model, not a row (`set` = low 16 bits, weapon type bits 16..32, variant bits 32..40); with bit 49 too it is a custom
//!   glasses model (`set` = low 16 bits, variant bits 16..24, slot bits 24..); bit 49 alone is a row of the glasses sheet.
//! - `Penumbra.GameData/Structs/EquipItem.cs` and `DataContainers/ItemsByType.cs`: how an item id gives its models (armour: main word `set | variant << 16`;
//!   weapon: `set | type << 16 | variant << 32`; the off hand of a firearm-like weapon is the item's secondary word); [`crate::items`].
//!
//! A field this reader does not know is a warning (`Design::warnings`), never an error.

use serde_json::{Map, Value};

use crate::chara::{CharaExtras, CharaFile, CharaGlasses, CharaItem, CharaSlot, CharaWeapon};
use crate::items::{ItemSheet, ItemSlot};
use crate::{FormatError, Result};

const F: &str = "glamourer";

/// Version byte the plugin writes today.
pub const WRITE_VERSION: u8 = 6;
/// Size of the old binary block that precedes the compressed JSON of a version 5 text.
const V5_BLOCK: usize = 95;
/// Model set of the "smallclothes" items.
pub const SMALLCLOTHES_SET: u16 = 9903;

/// The slots of a design's `Equipment`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesignSlot {
    MainHand,
    OffHand,
    Head,
    Body,
    Hands,
    Legs,
    Feet,
    Ears,
    Neck,
    Wrists,
    RFinger,
    LFinger,
}

impl DesignSlot {
    pub const ALL: [DesignSlot; 12] = [
        DesignSlot::MainHand,
        DesignSlot::OffHand,
        DesignSlot::Head,
        DesignSlot::Body,
        DesignSlot::Hands,
        DesignSlot::Legs,
        DesignSlot::Feet,
        DesignSlot::Ears,
        DesignSlot::Neck,
        DesignSlot::Wrists,
        DesignSlot::RFinger,
        DesignSlot::LFinger,
    ];

    /// JSON property name.
    pub fn field(self) -> &'static str {
        match self {
            DesignSlot::MainHand => "MainHand",
            DesignSlot::OffHand => "OffHand",
            DesignSlot::Head => "Head",
            DesignSlot::Body => "Body",
            DesignSlot::Hands => "Hands",
            DesignSlot::Legs => "Legs",
            DesignSlot::Feet => "Feet",
            DesignSlot::Ears => "Ears",
            DesignSlot::Neck => "Neck",
            DesignSlot::Wrists => "Wrists",
            DesignSlot::RFinger => "RFinger",
            DesignSlot::LFinger => "LFinger",
        }
    }

    /// Number of the plugin's `EquipSlot` enum (the one the special ids are built from).
    pub fn enum_number(self) -> u32 {
        match self {
            DesignSlot::MainHand => 1,
            DesignSlot::OffHand => 2,
            DesignSlot::Head => 3,
            DesignSlot::Body => 4,
            DesignSlot::Hands => 5,
            DesignSlot::Legs => 7,
            DesignSlot::Feet => 8,
            DesignSlot::Ears => 9,
            DesignSlot::Neck => 10,
            DesignSlot::Wrists => 11,
            DesignSlot::RFinger => 12,
            DesignSlot::LFinger => 14,
        }
    }

    pub(crate) fn chara(self) -> Option<CharaSlot> {
        Some(match self {
            DesignSlot::MainHand | DesignSlot::OffHand => return None,
            DesignSlot::Head => CharaSlot::Head,
            DesignSlot::Body => CharaSlot::Body,
            DesignSlot::Hands => CharaSlot::Hands,
            DesignSlot::Legs => CharaSlot::Legs,
            DesignSlot::Feet => CharaSlot::Feet,
            DesignSlot::Ears => CharaSlot::Ears,
            DesignSlot::Neck => CharaSlot::Neck,
            DesignSlot::Wrists => CharaSlot::Wrists,
            DesignSlot::RFinger => CharaSlot::RightRing,
            DesignSlot::LFinger => CharaSlot::LeftRing,
        })
    }

    /// Slots of the item sheet an item may sit in for this design slot.
    fn accepts(self, s: ItemSlot) -> bool {
        match self {
            DesignSlot::MainHand => s == ItemSlot::MainHand,
            DesignSlot::OffHand => matches!(s, ItemSlot::OffHand | ItemSlot::MainHand),
            DesignSlot::Head => s == ItemSlot::Head,
            DesignSlot::Body => s == ItemSlot::Body,
            DesignSlot::Hands => s == ItemSlot::Hands,
            DesignSlot::Legs => s == ItemSlot::Legs,
            DesignSlot::Feet => s == ItemSlot::Feet,
            DesignSlot::Ears => s == ItemSlot::Ears,
            DesignSlot::Neck => s == ItemSlot::Neck,
            DesignSlot::Wrists => s == ItemSlot::Wrists,
            DesignSlot::RFinger | DesignSlot::LFinger => matches!(s, ItemSlot::FingerR | ItemSlot::FingerL),
        }
    }
}

/// What an `ItemId` of the design designates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemRef {
    /// the plugin's "nothing" of the slot (or of a weapon type)
    Nothing,
    /// the plugin's smallclothes (model set 9903, variant 1)
    Smallclothes,
    /// a row of the item sheet
    Row(u32),
    /// a model given directly (`CustomItemId`)
    Custom { set: u16, weapon_type: u16, variant: u8 },
}

/// One slot of the design.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesignItem {
    /// the id as written in the file
    pub raw: u64,
    pub item: ItemRef,
    pub stain: u8,
    pub stain2: u8,
    pub crest: bool,
}

/// Where a design puts glasses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesignGlasses {
    pub raw: u64,
    pub glasses: CharaGlasses,
}

/// A design read from a shared text or a design file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Design {
    /// `FileVersion` of the document
    pub file_version: Option<u32>,
    /// the version byte of a shared text (None for a file)
    pub text_version: Option<u8>,
    /// `Name` of a design file
    pub name: Option<String>,
    /// the 26 customise bytes, in the game's order (docs/tech/chara-import.md section 1)
    pub customize: [u8; 26],
    /// every slot of the document, in the order of [`DesignSlot::ALL`]
    pub items: Vec<(DesignSlot, DesignItem)>,
    pub glasses: Option<DesignGlasses>,
    pub hat_visible: Option<bool>,
    pub visor_toggled: Option<bool>,
    pub weapon_visible: Option<bool>,
    pub viera_ears_visible: Option<bool>,
    pub warnings: Vec<String>,
}

/// `(byte, mask)` of each option of the `Customize` object, from `CustomizeIndex.ToByteAndMask`.
const CUSTOMIZE: [(&str, usize, u8); 38] = [
    ("Race", 0, 0xFF),
    ("Gender", 1, 0xFF),
    ("BodyType", 2, 0xFF),
    ("Height", 3, 0xFF),
    ("Clan", 4, 0xFF),
    ("Face", 5, 0xFF),
    ("Hairstyle", 6, 0xFF),
    ("Highlights", 7, 0x80),
    ("SkinColor", 8, 0xFF),
    ("EyeColorRight", 9, 0xFF),
    ("HairColor", 10, 0xFF),
    ("HighlightsColor", 11, 0xFF),
    ("FacialFeature1", 12, 0x01),
    ("FacialFeature2", 12, 0x02),
    ("FacialFeature3", 12, 0x04),
    ("FacialFeature4", 12, 0x08),
    ("FacialFeature5", 12, 0x10),
    ("FacialFeature6", 12, 0x20),
    ("FacialFeature7", 12, 0x40),
    ("LegacyTattoo", 12, 0x80),
    ("TattooColor", 13, 0xFF),
    ("Eyebrows", 14, 0xFF),
    ("EyeColorLeft", 15, 0xFF),
    ("EyeShape", 16, 0x7F),
    ("SmallIris", 16, 0x80),
    ("Nose", 17, 0xFF),
    ("Jaw", 18, 0xFF),
    ("Mouth", 19, 0x7F),
    ("Lipstick", 19, 0x80),
    ("LipColor", 20, 0xFF),
    ("MuscleMass", 21, 0xFF),
    ("TailShape", 22, 0xFF),
    ("BustSize", 23, 0xFF),
    ("FacePaint", 24, 0x7F),
    ("FacePaintReversed", 24, 0x80),
    ("FacePaintColor", 25, 0xFF),
    // not options of the array: kept in the table so that the unknown-field check below sees them as known
    ("ModelId", usize::MAX, 0),
    ("Wetness", usize::MAX, 0),
];

/// Top-level keys of a design file that describe the file, not the character: read silently.
const FILE_META: [&str; 14] = [
    "Identifier", "CreationDate", "LastEdit", "Description", "ForcedRedraw", "ResetTemporarySettings", "ResetAdvancedDyes", "RevertAdvancedDyes", "Color",
    "QuickDesign", "WriteProtected", "FileSystemFolder", "SortOrderName", "Tags",
];
/// Parts of a design the plugin applies and this viewer does not (colour overrides, material edits, mods, linked designs).
const KNOWN_UNUSED: [&str; 4] = ["Parameters", "Materials", "Mods", "Links"];

impl Design {
    /// A shared text (base64) or the JSON of a design file; the form is told from the first character.
    pub fn parse_text(text: &str) -> Result<Design> {
        let t = text.trim().trim_start_matches('\u{feff}');
        if t.starts_with('{') {
            Design::from_json(t)
        } else {
            Design::from_base64(t)
        }
    }

    /// The shared text: base64, then a version byte, then a gzip stream of the JSON (see the module documentation).
    pub fn from_base64(text: &str) -> Result<Design> {
        let bytes = base64_decode(text)?;
        let first = *bytes.first().ok_or_else(|| FormatError::invalid(F, "empty text"))?;
        let mut warnings = Vec::new();
        let (version, gz): (Option<u8>, &[u8]) = match first {
            b'{' => (None, &[]),
            3 | 6 => (Some(first), &bytes[1..]),
            5 => {
                let rest = bytes.get(V5_BLOCK + 1..).ok_or_else(|| FormatError::invalid(F, "version 5 text shorter than its binary block"))?;
                (Some(5), rest)
            }
            1 | 2 | 4 => return Err(FormatError::unsupported(F, format!("text version {first}: the plugin's old binary blob is not read"))),
            v => return Err(FormatError::unsupported(F, format!("unknown text version {v}"))),
        };
        if version.is_some_and(|v| v != WRITE_VERSION) {
            warnings.push(format!("text version {}: older than the current one ({WRITE_VERSION}), same JSON inside", version.unwrap()));
        }
        let json = if version.is_none() { bytes } else { gunzip(gz, &mut warnings)? };
        let text = String::from_utf8(json).map_err(|e| FormatError::invalid(F, format!("the JSON is not UTF-8: {e}")))?;
        let mut d = Design::from_json(&text)?;
        d.text_version = version;
        warnings.append(&mut d.warnings);
        d.warnings = warnings;
        Ok(d)
    }

    /// The JSON document (a shared design after decompression, or a design file).
    pub fn from_json(text: &str) -> Result<Design> {
        let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| FormatError::invalid(F, e.to_string()))?;
        let Value::Object(o) = v else { return Err(FormatError::invalid(F, "the design is not a JSON object")) };
        let mut d = Design::default();
        let mut w = Vec::new();

        d.file_version = o.get("FileVersion").and_then(Value::as_u64).map(|n| n as u32);
        match d.file_version {
            Some(1..=3) => {}
            Some(n) => w.push(format!("FileVersion {n}: unknown to this reader (1 to 3), read as if it were current")),
            None => w.push("FileVersion: absent, read as if it were current".into()),
        }
        d.name = o.get("Name").and_then(Value::as_str).map(String::from);

        match o.get("Customize") {
            Some(Value::Object(c)) => read_customize(c, &mut d, &mut w),
            _ => w.push("Customize: absent, the game's defaults (Hyur) are used".into()),
        }
        match o.get("Equipment") {
            Some(Value::Object(e)) => read_equipment(e, &mut d, &mut w),
            _ => w.push("Equipment: absent, nothing is worn".into()),
        }
        if let Some(Value::Object(b)) = o.get("Bonus") {
            read_bonus(b, &mut d, &mut w);
        }
        for (k, v) in &o {
            if ["FileVersion", "Name", "Customize", "Equipment", "Bonus"].contains(&k.as_str()) || FILE_META.contains(&k.as_str()) {
                continue;
            }
            if KNOWN_UNUSED.contains(&k.as_str()) {
                if !v.is_null() {
                    w.push(format!("{k}: known to the plugin, not used by the viewer"));
                }
            } else {
                w.push(format!("{k}: unknown field, ignored"));
            }
        }
        d.warnings = w;
        Ok(d)
    }

    /// The design as the description every import ends in. `items` gives the item rows their models; an id that cannot be turned
    /// into a model (unknown row, wrong slot) is left out and said in the warnings.
    pub fn to_chara(&self, items: &ItemSheet) -> CharaFile {
        let mut f = CharaFile { nickname: self.name.clone(), warnings: self.warnings.clone(), ..Default::default() };
        let b = &self.customize;
        let c = &mut f.customize;
        c.race = b[0];
        c.gender = b[1];
        c.age = b[2];
        c.height = b[3];
        c.tribe = b[4];
        c.head = b[5];
        c.hair = b[6];
        c.enable_highlights = b[7] & 0x80 != 0;
        c.skintone = b[8];
        c.r_eye_color = b[9];
        c.hair_tone = b[10];
        c.highlights = b[11];
        c.facial_features = b[12];
        c.limbal_eyes = b[13];
        c.eyebrows = b[14];
        c.l_eye_color = b[15];
        c.eyes = b[16];
        c.nose = b[17];
        c.jaw = b[18];
        c.mouth = b[19];
        c.lips_tone_fur_pattern = b[20];
        c.ear_muscle_tail_size = b[21];
        c.tail_ears_type = b[22];
        c.bust = b[23];
        c.face_paint = b[24];
        c.face_paint_color = b[25];
        if c.race == 0 {
            c.race = 1;
            f.warnings.push("Customize.Race: absent or 0, Hyur used".into());
        }
        if c.tribe == 0 {
            c.tribe = 1;
            f.warnings.push("Customize.Clan: absent or 0, Midlander used".into());
        }
        // the plugin's body type 1 is the adult one, like `Age` Normal
        if c.age == 0 {
            c.age = 1;
        }

        for (slot, it) in &self.items {
            let name = slot.field();
            // a model by item id
            let (set, wtype, variant) = match it.item {
                ItemRef::Nothing => continue,
                ItemRef::Smallclothes => {
                    if matches!(slot, DesignSlot::MainHand | DesignSlot::OffHand) {
                        continue;
                    }
                    (SMALLCLOTHES_SET, 0, 1)
                }
                ItemRef::Custom { set, weapon_type, variant } => (set, weapon_type, variant as u16),
                ItemRef::Row(id) => {
                    let Some(info) = items.get(id) else {
                        f.warnings.push(format!("{name}: item {id} is not in the item table, left out"));
                        continue;
                    };
                    if !info.slot.is_some_and(|s| slot.accepts(s)) {
                        f.warnings.push(format!("{name}: item {id} ({}) does not go to this slot, left out", info.name));
                        continue;
                    }
                    let m = match slot {
                        DesignSlot::MainHand => Some(info.main_hand_model()).filter(|m| m.set != 0),
                        DesignSlot::OffHand => info.off_hand_model(),
                        _ => Some(info.armour_model()).filter(|m| m.set != 0 || m.variant != 0),
                    };
                    let Some(m) = m else {
                        f.warnings.push(format!("{name}: item {id} ({}) has no model for this slot, left out", info.name));
                        continue;
                    };
                    (m.set, m.weapon_type, m.variant)
                }
            };
            match slot.chara() {
                Some(cs) => f.items.push((cs, CharaItem { base: set, variant: variant as u8, dye: it.stain, dye2: it.stain2 })),
                None => {
                    let wp = CharaWeapon { set, base: wtype, variant, dye: it.stain, dye2: it.stain2 };
                    if *slot == DesignSlot::MainHand {
                        f.main_hand = Some(wp);
                    } else {
                        f.off_hand = Some(wp);
                    }
                }
            }
        }
        // same order as the file reader: the order of `CharaSlot::ALL`
        f.items.sort_by_key(|(s, _)| CharaSlot::ALL.iter().position(|x| x == s));
        f.extras = CharaExtras {
            glasses: self.glasses.map(|g| g.glasses),
            hat_visible: self.hat_visible,
            visor_toggled: self.visor_toggled,
            weapon_visible: self.weapon_visible,
            viera_ears_visible: self.viera_ears_visible,
            ..Default::default()
        };
        f
    }
}

fn num(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_u64().or_else(|| n.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64)),
        Value::Bool(b) => Some(*b as u64),
        _ => None,
    }
}

fn read_customize(c: &Map<String, Value>, d: &mut Design, w: &mut Vec<String>) {
    for (name, byte, mask) in CUSTOMIZE {
        let Some(v) = c.get(name) else { continue };
        if byte == usize::MAX {
            if name == "ModelId" && num(v).unwrap_or(0) != 0 {
                w.push("Customize.ModelId: not 0, a non-human model is not read; the human customisation is used".into());
            }
            continue;
        }
        let Some(val) = v.get("Value").and_then(num) else {
            w.push(format!("Customize.{name}: no numeric Value, 0 used"));
            continue;
        };
        d.customize[byte] |= (val.min(255) as u8) & mask;
    }
    for k in c.keys() {
        if !CUSTOMIZE.iter().any(|(n, ..)| n == k) && k != "Array" {
            w.push(format!("Customize.{k}: unknown field, ignored"));
        }
    }
}

/// An item id of a slot, decoded.
fn item_ref(slot: DesignSlot, raw: u64) -> ItemRef {
    let max = u32::MAX as u64;
    if raw == max - 128 - slot.enum_number() as u64 {
        return ItemRef::Nothing;
    }
    if raw == max - 256 - slot.enum_number() as u64 {
        return ItemRef::Smallclothes;
    }
    // "nothing" of a weapon type (off hand of a weapon without one): 384 + the type number, types are below 256
    if raw > max - 384 - 256 && raw <= max - 384 {
        return ItemRef::Nothing;
    }
    if raw >= 1 << 48 {
        return ItemRef::Custom { set: raw as u16, weapon_type: (raw >> 16) as u16, variant: (raw >> 32) as u8 };
    }
    ItemRef::Row(raw as u32)
}

fn read_equipment(e: &Map<String, Value>, d: &mut Design, w: &mut Vec<String>) {
    for slot in DesignSlot::ALL {
        let Some(v) = e.get(slot.field()) else { continue };
        let Value::Object(o) = v else {
            w.push(format!("Equipment.{}: not an object, ignored", slot.field()));
            continue;
        };
        let raw = o.get("ItemId").and_then(num).unwrap_or(0);
        let byte = |k: &str| o.get(k).and_then(num).unwrap_or(0).min(255) as u8;
        d.items.push((slot, DesignItem { raw, item: item_ref(slot, raw), stain: byte("Stain"), stain2: byte("Stain2"), crest: o.get("Crest").and_then(Value::as_bool).unwrap_or(false) }));
    }
    let flag = |key: &str, field: &str, w: &mut Vec<String>| -> Option<bool> {
        match e.get(key) {
            None => None,
            Some(Value::Object(o)) => o.get(field).and_then(Value::as_bool),
            Some(_) => {
                w.push(format!("Equipment.{key}: not an object, ignored"));
                None
            }
        }
    };
    d.hat_visible = flag("Hat", "Show", w);
    d.visor_toggled = flag("Visor", "IsToggled", w);
    d.weapon_visible = flag("Weapon", "Show", w);
    d.viera_ears_visible = flag("VieraEars", "Show", w);
    for k in e.keys() {
        if !DesignSlot::ALL.iter().any(|s| s.field() == k) && !["Hat", "Visor", "Weapon", "VieraEars", "Array"].contains(&k.as_str()) {
            w.push(format!("Equipment.{k}: unknown field, ignored"));
        }
    }
}

fn read_bonus(b: &Map<String, Value>, d: &mut Design, w: &mut Vec<String>) {
    if let Some(Value::Object(g)) = b.get("Glasses") {
        let raw = g.get("BonusId").and_then(num).unwrap_or(0);
        let glasses = if raw & (1 << 48) != 0 && raw & (1 << 49) != 0 {
            CharaGlasses { row: 0, set: raw as u16, variant: (raw >> 16) as u8 }
        } else {
            CharaGlasses { row: (raw & 0xFFFF_FFFF) as u32, set: 0, variant: 0 }
        };
        d.glasses = Some(DesignGlasses { raw, glasses });
    }
    for k in b.keys() {
        if k != "Glasses" {
            w.push(format!("Bonus.{k}: unknown field, ignored"));
        }
    }
}

/// Standard base64 (RFC 4648), white space and missing padding tolerated.
pub fn base64_decode(text: &str) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            c if c.is_ascii_whitespace() => continue,
            c => return Err(FormatError::invalid(F, format!("not base64: byte {c:#x}"))),
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

/// The deflate data of a gzip stream (RFC 1952 header skipped, trailer not checked), inflated. A real text was refused by a strict gzip reader
/// (Python: "ended before the end-of-stream marker") while its deflate data inflates whole; a stream that really stops early is kept up to there
/// and said.
fn gunzip(b: &[u8], warnings: &mut Vec<String>) -> Result<Vec<u8>> {
    if b.len() < 10 || b[0] != 0x1f || b[1] != 0x8b || b[2] != 8 {
        return Err(FormatError::invalid(F, "the compressed part is not a gzip stream"));
    }
    let flags = b[3];
    let mut at = 10;
    if flags & 4 != 0 {
        let n = b.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]]) as usize).ok_or_else(|| FormatError::invalid(F, "gzip header cut short"))?;
        at += 2 + n;
    }
    for bit in [8u8, 16] {
        if flags & bit != 0 {
            at += b.get(at..).and_then(|s| s.iter().position(|c| *c == 0)).ok_or_else(|| FormatError::invalid(F, "gzip header cut short"))? + 1;
        }
    }
    if flags & 2 != 0 {
        at += 2;
    }
    let data = b.get(at..).ok_or_else(|| FormatError::invalid(F, "gzip header cut short"))?;
    match miniz_oxide::inflate::decompress_to_vec(data) {
        Ok(v) => Ok(v),
        Err(e) if e.status == miniz_oxide::inflate::TINFLStatus::FailedCannotMakeProgress && !e.output.is_empty() => {
            warnings.push("the compressed stream ends before its last block; the text read up to there is used".into());
            // the inflater's buffer may be padded with zero bytes past what it produced; a JSON text never ends in one
            let mut out = e.output;
            while out.last() == Some(&0) {
                out.pop();
            }
            Ok(out)
        }
        Err(e) => Err(FormatError::invalid(F, format!("cannot inflate the design: {:?}", e.status))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic design: Miqo'te / Keeper, female, dyed head, a firearm with its own off-hand item, smallclothes feet, a custom-model
    /// body, glasses by custom model, a hidden helmet.
    const JSON: &str = r#"{
      "FileVersion": 1,
      "Equipment": {
        "MainHand": {"ItemId": 1000, "Stain": 0, "Stain2": 0, "Apply": true},
        "OffHand": {"ItemId": 4294967165, "Apply": false},
        "Head": {"ItemId": 2000, "Stain": 33, "Stain2": 37, "ApplyStain": false, "Crest": true},
        "Body": {"ItemId": 281487861612544, "Stain": 5},
        "Feet": {"ItemId": 4294967031},
        "Legs": {"ItemId": 4294967032},
        "RFinger": {"ItemId": 3000},
        "Hat": {"Show": false, "Apply": true},
        "Visor": {"IsToggled": true},
        "Weapon": {"Show": true},
        "VieraEars": {"Show": false},
        "Cape": {"ItemId": 1}
      },
      "Bonus": {"Glasses": {"BonusId": 844424946909184}},
      "Customize": {
        "Race": {"Value": 4}, "Gender": {"Value": 1}, "BodyType": {"Value": 1}, "Height": {"Value": 83}, "Clan": {"Value": 8},
        "Face": {"Value": 1}, "Hairstyle": {"Value": 132}, "Highlights": {"Value": 128}, "SkinColor": {"Value": 185},
        "EyeColorRight": {"Value": 154}, "HairColor": {"Value": 42}, "HighlightsColor": {"Value": 72},
        "FacialFeature1": {"Value": 1}, "FacialFeature6": {"Value": 32}, "LegacyTattoo": {"Value": 0}, "TattooColor": {"Value": 2},
        "Eyebrows": {"Value": 3}, "EyeColorLeft": {"Value": 155}, "EyeShape": {"Value": 2}, "SmallIris": {"Value": 128},
        "Nose": {"Value": 0}, "Jaw": {"Value": 3}, "Mouth": {"Value": 2}, "Lipstick": {"Value": 128}, "LipColor": {"Value": 169},
        "MuscleMass": {"Value": 7}, "TailShape": {"Value": 3}, "BustSize": {"Value": 100}, "FacePaint": {"Value": 3},
        "FacePaintReversed": {"Value": 0}, "FacePaintColor": {"Value": 7}, "Wetness": {"Value": false}, "Surprise": {"Value": 1}
      },
      "Parameters": {"SkinDiffuse": {"Value": {"Red": 1}}},
      "Extra": 5
    }"#;

    fn b64(bytes: &[u8]) -> String {
        const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::new();
        for ch in bytes.chunks(3) {
            let n = (ch[0] as u32) << 16 | (*ch.get(1).unwrap_or(&0) as u32) << 8 | *ch.get(2).unwrap_or(&0) as u32;
            for i in 0..4 {
                if i <= ch.len() {
                    s.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
                } else {
                    s.push('=');
                }
            }
        }
        s
    }

    /// gzip header + a stored (uncompressed) deflate block: valid for any reader, no compressor needed in the test.
    fn gzip_stored(data: &[u8], last: bool) -> Vec<u8> {
        let mut g = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
        g.push(last as u8);
        g.extend_from_slice(&(data.len() as u16).to_le_bytes());
        g.extend_from_slice(&(!(data.len() as u16)).to_le_bytes());
        g.extend_from_slice(data);
        if last {
            g.extend_from_slice(&[0; 8]);
        }
        g
    }

    #[test]
    fn reads_the_json_document() {
        let d = Design::from_json(JSON).unwrap();
        let c = &d.customize;
        assert_eq!((c[0], c[1], c[2], c[3], c[4], c[5], c[6]), (4, 1, 1, 83, 8, 1, 132));
        assert_eq!(c[7], 0x80, "Highlights is the high bit of byte 7");
        assert_eq!((c[8], c[9], c[10], c[11], c[13], c[14], c[15]), (185, 154, 42, 72, 2, 3, 155));
        assert_eq!(c[12], 0x01 | 0x20, "facial features are bits of byte 12");
        assert_eq!(c[16], 2 | 0x80, "EyeShape and SmallIris share byte 16");
        assert_eq!(c[19], 2 | 0x80, "Mouth and Lipstick share byte 19");
        assert_eq!((c[17], c[18], c[20], c[21], c[22], c[23], c[24], c[25]), (0, 3, 169, 7, 3, 100, 3, 7));
        assert_eq!(d.hat_visible, Some(false));
        assert_eq!((d.visor_toggled, d.weapon_visible, d.viera_ears_visible), (Some(true), Some(true), Some(false)));
        assert_eq!(d.glasses.unwrap().glasses, CharaGlasses { row: 0, set: 0, variant: 0 });
        assert_eq!(d.file_version, Some(1));
    }

    #[test]
    fn special_ids_are_decoded_per_slot() {
        let d = Design::from_json(JSON).unwrap();
        let get = |s: DesignSlot| d.items.iter().find(|(x, _)| *x == s).map(|(_, i)| *i).unwrap();
        // u32::MAX - 128 - 2 (off hand), - 256 - 8 (feet), - 256 - 7 (legs)
        assert_eq!(get(DesignSlot::OffHand).item, ItemRef::Nothing);
        assert_eq!(get(DesignSlot::Feet).item, ItemRef::Smallclothes);
        assert_eq!(get(DesignSlot::Legs).item, ItemRef::Smallclothes);
        assert_eq!(get(DesignSlot::MainHand).item, ItemRef::Row(1000));
        let head = get(DesignSlot::Head);
        assert_eq!((head.stain, head.stain2, head.crest), (33, 37, true));
        // bit 48 + set 0x1234 + variant 7 at bits 32..
        assert_eq!(item_ref(DesignSlot::Body, 1 << 48 | 0x1234 | 7 << 32), ItemRef::Custom { set: 0x1234, weapon_type: 0, variant: 7 });
        assert_eq!(item_ref(DesignSlot::Body, u32::MAX as u64 - 128 - 4), ItemRef::Nothing);
        assert_eq!(item_ref(DesignSlot::LFinger, u32::MAX as u64 - 256 - 14), ItemRef::Smallclothes);
        assert_eq!(item_ref(DesignSlot::OffHand, u32::MAX as u64 - 384 - 20), ItemRef::Nothing);
        assert_eq!(get(DesignSlot::Body).item, ItemRef::Custom { set: 0, weapon_type: 0, variant: 3 });
    }

    #[test]
    fn unknown_and_unused_fields_are_warnings() {
        let d = Design::from_json(JSON).unwrap();
        for expect in ["Extra: unknown field", "Parameters: known to the plugin", "Customize.Surprise: unknown field", "Equipment.Cape: unknown field"] {
            assert!(d.warnings.iter().any(|w| w.starts_with(expect)), "{expect} in {:?}", d.warnings);
        }
        assert!(Design::from_json("[1]").is_err());
        assert!(Design::from_json("{").is_err());
        let e = Design::from_json("{}").unwrap();
        assert!(e.warnings.iter().any(|w| w.starts_with("Customize: absent")));
    }

    #[test]
    fn shared_text_is_base64_of_version_byte_then_gzip() {
        let mut raw = vec![6u8];
        raw.extend(gzip_stored(JSON.as_bytes(), true));
        let d = Design::parse_text(&format!("  {}\n", b64(&raw))).unwrap();
        assert_eq!(d.text_version, Some(6));
        assert_eq!(d.customize[0], 4);
        assert_eq!(d.items.len(), 7, "the slots the document has");
        // a stream that stops before its final block still gives the JSON inflated so far
        let mut open = vec![6u8];
        open.extend(gzip_stored(JSON.as_bytes(), false));
        let d = Design::parse_text(&b64(&open)).unwrap();
        assert!(d.warnings.iter().any(|w| w.contains("ends before its last block")), "{:?}", d.warnings);
        assert_eq!(d.customize[0], 4);
        // version 3 reads the same way, an old binary version is refused, junk is an error
        let mut v3 = vec![3u8];
        v3.extend(gzip_stored(JSON.as_bytes(), true));
        assert_eq!(Design::parse_text(&b64(&v3)).unwrap().text_version, Some(3));
        assert!(Design::parse_text(&b64(&[2, 1, 2, 3])).is_err());
        assert!(Design::parse_text(&b64(&[6, 1, 2, 3])).is_err());
        assert!(Design::parse_text("***").is_err());
        assert!(Design::parse_text("").is_err());
    }

    #[test]
    fn a_design_file_is_accepted_as_is() {
        let file = JSON.replacen("\"FileVersion\": 1,", "\"FileVersion\": 3, \"Identifier\": \"x\", \"Name\": \"My look\", \"Tags\": [\"a\"],", 1);
        let d = Design::parse_text(&file).unwrap();
        assert_eq!(d.file_version, Some(3));
        assert_eq!(d.name.as_deref(), Some("My look"));
        assert!(!d.warnings.iter().any(|w| w.starts_with("Identifier") || w.starts_with("Tags")), "{:?}", d.warnings);
    }

    #[test]
    fn base64_tolerates_white_space_and_missing_padding() {
        assert_eq!(base64_decode("QUJD\nRA").unwrap(), b"ABCD");
        assert_eq!(base64_decode("QUJDRA==").unwrap(), b"ABCD");
        assert!(base64_decode("QU!").is_err());
    }
}
