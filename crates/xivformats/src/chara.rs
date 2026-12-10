//! Anamnesis character files (`.chara`): a player character as a customisation block plus equipment given by model ids.
//!
//! Source (public project Anamnesis, MIT; read, nothing copied): `Anamnesis/Files/CharacterFile.cs` (the file class: field names,
//! the nested `ItemSave` / `WeaponSave` records, `SaveModes`), `Anamnesis/Memory/ActorCustomizeMemory.cs` (the enums `Races`,
//! `Genders`, `Ages`, `Tribes`, `FacialFeature` and the byte offsets of the 26 customise bytes) and
//! `Anamnesis/Serialization/SerializerService.cs` (System.Text.Json, enums written as strings, indented, null fields omitted,
//! property names kept as in the C# class, comments and trailing commas tolerated on read). docs/tech/chara-import.md.
//!
//! The reader keeps what the model assembler needs (race, customisation, worn pieces and weapons by model ids) and says, as
//! warnings, what it saw and does not use. A field this reader does not know is a warning, never an error.

use serde_json::{Map, Value};

use crate::{FormatError, Result};

const F: &str = "chara";

/// One worn piece: `ItemSave` of the file (`ModelBase` = equipment set, `ModelVariant`, two dyes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CharaItem {
    pub base: u16,
    pub variant: u8,
    pub dye: u8,
    pub dye2: u8,
}

impl CharaItem {
    /// Nothing worn (set 0, variant 0: what the game's `NpcEquip` calls an empty quad).
    pub fn is_empty(&self) -> bool {
        self.base == 0 && self.variant == 0
    }
}

/// One weapon: `WeaponSave` of the file (`ModelSet`, `ModelBase` = weapon type folder `bTTTT`, `ModelVariant`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CharaWeapon {
    pub set: u16,
    pub base: u16,
    pub variant: u16,
    pub dye: u8,
    pub dye2: u8,
}

impl CharaWeapon {
    pub fn is_empty(&self) -> bool {
        self.set == 0
    }
}

/// The 26 customise bytes, named as the file names them (`CharacterFile`), in the order of `ActorCustomizeMemory`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CharaCustomize {
    /// 1 Hyur, 2 Elezen, 3 Lalafel, 4 Miqote, 5 Roegadyn, 6 AuRa, 7 Hrothgar, 8 Viera
    pub race: u8,
    /// 0 Masculine, 1 Feminine
    pub gender: u8,
    /// `Age`: 1 Normal, 3 Old, 4 Young (0 = none)
    pub age: u8,
    pub height: u8,
    /// 1 Midlander .. 16 Veena
    pub tribe: u8,
    /// face number (`Head`)
    pub head: u8,
    pub hair: u8,
    /// `EnableHighlights` (byte 0x7)
    pub enable_highlights: bool,
    pub skintone: u8,
    pub r_eye_color: u8,
    pub hair_tone: u8,
    pub highlights: u8,
    /// `FacialFeature` flags (bit 0 = first .. bit 6 = seventh, bit 7 = legacy tattoo)
    pub facial_features: u8,
    /// `LimbalEyes` in the file, the byte `FacialFeatureColor` in memory
    pub limbal_eyes: u8,
    pub eyebrows: u8,
    pub l_eye_color: u8,
    pub eyes: u8,
    pub nose: u8,
    pub jaw: u8,
    pub mouth: u8,
    pub lips_tone_fur_pattern: u8,
    pub ear_muscle_tail_size: u8,
    pub tail_ears_type: u8,
    pub bust: u8,
    pub face_paint: u8,
    pub face_paint_color: u8,
    /// Customisation bytes 26 to 55 of the 8.0 layout (56 bytes; docs/tech/npc-re/chara-8.0.md section 3), all zero for the 26-byte
    /// layout. Carried and never interpreted here: the names of those that are known are in [`crate::appearance::EXT_NAMES`].
    pub ext: [u8; EXT_LEN],
}

/// Number of customisation bytes the 8.0 layout adds to the 26 of the earlier ones.
pub const EXT_LEN: usize = 30;
/// Number of customisation bytes in the 8.0 layout.
pub const BYTES_8_0: usize = 26 + EXT_LEN;

/// Names of the 26 customise bytes as the `.chara` file writes them, in byte order (docs/tech/chara-import.md section 1).
pub const BYTE_NAMES: [&str; 26] = [
    "Race", "Gender", "Age", "Height", "Tribe", "Head", "Hair", "EnableHighlights", "Skintone", "REyeColor", "HairTone", "Highlights", "FacialFeatures",
    "LimbalEyes", "Eyebrows", "LEyeColor", "Eyes", "Nose", "Jaw", "Mouth", "LipsToneFurPattern", "EarMuscleTailSize", "TailEarsType", "Bust", "FacePaint",
    "FacePaintColor",
];

impl CharaCustomize {
    /// The 26 bytes in the game's order (the highlights switch is the byte 0x80 the game stores, 0 when off).
    pub fn to_bytes(&self) -> [u8; 26] {
        [
            self.race,
            self.gender,
            self.age,
            self.height,
            self.tribe,
            self.head,
            self.hair,
            if self.enable_highlights { 0x80 } else { 0 },
            self.skintone,
            self.r_eye_color,
            self.hair_tone,
            self.highlights,
            self.facial_features,
            self.limbal_eyes,
            self.eyebrows,
            self.l_eye_color,
            self.eyes,
            self.nose,
            self.jaw,
            self.mouth,
            self.lips_tone_fur_pattern,
            self.ear_muscle_tail_size,
            self.tail_ears_type,
            self.bust,
            self.face_paint,
            self.face_paint_color,
        ]
    }

    /// The inverse of [`CharaCustomize::to_bytes`] (any non-zero byte 7 switches the highlights on, as the `.dat` reader does).
    pub fn from_bytes(b: &[u8; 26]) -> CharaCustomize {
        CharaCustomize {
            race: b[0],
            gender: b[1],
            age: b[2],
            height: b[3],
            tribe: b[4],
            head: b[5],
            hair: b[6],
            enable_highlights: b[7] != 0,
            skintone: b[8],
            r_eye_color: b[9],
            hair_tone: b[10],
            highlights: b[11],
            facial_features: b[12],
            limbal_eyes: b[13],
            eyebrows: b[14],
            l_eye_color: b[15],
            eyes: b[16],
            nose: b[17],
            jaw: b[18],
            mouth: b[19],
            lips_tone_fur_pattern: b[20],
            ear_muscle_tail_size: b[21],
            tail_ears_type: b[22],
            bust: b[23],
            face_paint: b[24],
            face_paint_color: b[25],
            ext: [0; EXT_LEN],
        }
    }

    /// Legacy (26 bytes) or 8.0 (56 bytes, byte 26 set): the one rule every entry uses (docs/tech/npc-re/chara-8.0.md section 12).
    pub fn generation(&self) -> crate::chara_legacy::Generation {
        crate::chara_legacy::generation(&self.to_bytes_56())
    }

    /// Byte `index` (0..56) in the game's order; 0 outside.
    pub fn byte(&self, index: usize) -> u8 {
        match index {
            0..=25 => self.to_bytes()[index],
            26..=55 => self.ext[index - 26],
            _ => 0,
        }
    }

    /// Sets byte `index` (ignored outside 0..56).
    pub fn set_byte(&mut self, index: usize, value: u8) {
        match index {
            0..=25 => {
                let mut b = self.to_bytes();
                b[index] = value;
                let ext = self.ext;
                *self = CharaCustomize::from_bytes(&b);
                self.ext = ext;
            }
            26..=55 => self.ext[index - 26] = value,
            _ => {}
        }
    }

    /// The 56 bytes of the 8.0 layout: [`CharaCustomize::to_bytes`] then the extension.
    pub fn to_bytes_56(&self) -> [u8; BYTES_8_0] {
        let mut b = [0u8; BYTES_8_0];
        b[..26].copy_from_slice(&self.to_bytes());
        b[26..].copy_from_slice(&self.ext);
        b
    }
}

/// Equipment slots of the file, in the order of its fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharaSlot {
    Head,
    Body,
    Hands,
    Legs,
    Feet,
    Ears,
    Neck,
    Wrists,
    LeftRing,
    RightRing,
}

impl CharaSlot {
    pub const ALL: [CharaSlot; 10] = [
        CharaSlot::Head,
        CharaSlot::Body,
        CharaSlot::Hands,
        CharaSlot::Legs,
        CharaSlot::Feet,
        CharaSlot::Ears,
        CharaSlot::Neck,
        CharaSlot::Wrists,
        CharaSlot::LeftRing,
        CharaSlot::RightRing,
    ];

    /// JSON property name in the file.
    pub fn field(self) -> &'static str {
        match self {
            CharaSlot::Head => "HeadGear",
            CharaSlot::Body => "Body",
            CharaSlot::Hands => "Hands",
            CharaSlot::Legs => "Legs",
            CharaSlot::Feet => "Feet",
            CharaSlot::Ears => "Ears",
            CharaSlot::Neck => "Neck",
            CharaSlot::Wrists => "Wrists",
            CharaSlot::LeftRing => "LeftRing",
            CharaSlot::RightRing => "RightRing",
        }
    }

    /// Slot name of the pack index (`[[npc.part]] slot`).
    pub fn index_name(self) -> &'static str {
        match self {
            CharaSlot::Head => "head",
            CharaSlot::Body => "body",
            CharaSlot::Hands => "hands",
            CharaSlot::Legs => "legs",
            CharaSlot::Feet => "feet",
            CharaSlot::Ears => "ears",
            CharaSlot::Neck => "neck",
            CharaSlot::Wrists => "wrists",
            CharaSlot::LeftRing => "ring_left",
            CharaSlot::RightRing => "ring_right",
        }
    }

    /// Armour slots (`chara/equipment`) as opposed to accessories (`chara/accessory`).
    pub fn is_armour(self) -> bool {
        matches!(self, CharaSlot::Head | CharaSlot::Body | CharaSlot::Hands | CharaSlot::Legs | CharaSlot::Feet)
    }
}

/// Glasses (the "bonus" slot of the game): a custom model, or a row of the game's glasses sheet (not read here).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CharaGlasses {
    /// row of the glasses sheet; 0 for a custom model or none
    pub row: u32,
    /// model set and variant when the design gives them directly (custom id); both 0 = no glasses
    pub set: u16,
    pub variant: u8,
}

/// What a character carries that the model assembler does not draw yet (transported, not rendered).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CharaExtras {
    pub glasses: Option<CharaGlasses>,
    /// the helmet is shown
    pub hat_visible: Option<bool>,
    /// the visor of the helmet is lowered / toggled
    pub visor_toggled: Option<bool>,
    /// the weapons are drawn
    pub weapon_visible: Option<bool>,
    /// the Viera ears are shown
    pub viera_ears_visible: Option<bool>,
    /// attribute groups (`atr_sv_a`...) the source says are off for the character, on top of the rules of the assembler
    pub hidden_attributes: Vec<String>,
}

/// Colours given as the shaders take them (linear, as `human.cmp` colours are after squaring), instead of as palette indices: the
/// "direct colours" path of the assembler (docs/tech/chara-import.md section 21). Each entry that is `Some` replaces the colour the
/// palette index of the customise bytes would give; `None` = the palette index stands. Weights follow the shader: the lip and the
/// face paint carry their opacity in the fourth value.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DirectColors {
    pub skin: Option<[f32; 3]>,
    /// lip colour and its weight (0 = no lip tint)
    pub lip: Option<[f32; 4]>,
    /// main hair colour (`MainColor`)
    pub hair: Option<[f32; 3]>,
    /// second hair colour, the highlights (`MeshColor`)
    pub highlight: Option<[f32; 3]>,
    /// facial feature (limbal ring) colour (`OptionColor`)
    pub feature: Option<[f32; 3]>,
    pub eye_left: Option<[f32; 3]>,
    pub eye_right: Option<[f32; 3]>,
    /// face paint colour and its weight (`DecalColor`)
    pub paint: Option<[f32; 4]>,
}

impl DirectColors {
    /// Nothing is overridden.
    pub fn is_empty(&self) -> bool {
        *self == DirectColors::default()
    }
}

/// A parsed `.chara` file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CharaFile {
    /// colours that replace the palette indices (never read from a `.chara` text: set by the Meddle and appearance conversions)
    pub direct_colors: Option<DirectColors>,
    pub nickname: Option<String>,
    pub customize: CharaCustomize,
    pub extras: CharaExtras,
    /// Worn pieces present in the file (slot, piece), in file order of [`CharaSlot::ALL`].
    pub items: Vec<(CharaSlot, CharaItem)>,
    pub main_hand: Option<CharaWeapon>,
    pub off_hand: Option<CharaWeapon>,
    /// What was seen and not used or not understood (unknown fields, fields read but not drawn, defaults applied).
    pub warnings: Vec<String>,
}

impl CharaFile {
    /// The `BNpcCustomize` columns (Lumina names, game column order) this character's bytes fill. The customise bytes of a
    /// player are the same 26 bytes as a `BNpcCustomize` row, in the same order; the sheet names two of them differently
    /// from `ActorCustomizeMemory` (position decides): byte 0x9 is `EyeHeterochromia` (`REyeColor`), 0xF is `EyeColor`
    /// (`LEyeColor`), 0x15 `BustOrTone1` (`EarMuscleTailSize`), 0x16 `ExtraFeature1` (`TailEarsType`), 0x17 `ExtraFeature2OrBust`
    /// (`Bust`), 0x14 `LipColor` (`LipsToneFurPattern`), 0xD `FacialFeatureColor` (`LimbalEyes`).
    pub fn bnpc_columns(&self) -> Vec<(&'static str, i64)> {
        let c = &self.customize;
        vec![
            ("Race", c.race as i64),
            ("Gender", c.gender as i64),
            ("BodyType", c.age as i64),
            ("Height", c.height as i64),
            ("Tribe", c.tribe as i64),
            ("Face", c.head as i64),
            ("HairStyle", c.hair as i64),
            ("HairHighlight", c.enable_highlights as i64),
            ("SkinColor", c.skintone as i64),
            ("EyeHeterochromia", c.r_eye_color as i64),
            ("HairColor", c.hair_tone as i64),
            ("HairHighlightColor", c.highlights as i64),
            ("FacialFeature", c.facial_features as i64),
            ("FacialFeatureColor", c.limbal_eyes as i64),
            ("Eyebrows", c.eyebrows as i64),
            ("EyeColor", c.l_eye_color as i64),
            ("EyeShape", c.eyes as i64),
            ("Nose", c.nose as i64),
            ("Jaw", c.jaw as i64),
            ("Mouth", c.mouth as i64),
            ("LipColor", c.lips_tone_fur_pattern as i64),
            ("BustOrTone1", c.ear_muscle_tail_size as i64),
            ("ExtraFeature1", c.tail_ears_type as i64),
            ("ExtraFeature2OrBust", c.bust as i64),
            ("FacePaint", c.face_paint as i64),
            ("FacePaintColor", c.face_paint_color as i64),
        ]
    }

    /// The piece worn in `slot`, when the file gives one that is not empty.
    pub fn item(&self, slot: CharaSlot) -> Option<CharaItem> {
        self.items.iter().find(|(s, _)| *s == slot).map(|(_, i)| *i).filter(|i| !i.is_empty())
    }

    /// Model code of the body as a number (`501` for `c0501`): race, clan and gender give the pair (race 1 Hyur has four
    /// codes, Midlander / Highlander x gender; every other race has two, by gender, in the order of the models, not of the `Races` enum),
    /// `Age` the body type (1 normal, 3 old, 4 young). Checked against the codes the game's own NPCs use (docs/tech/chara-import.md).
    pub fn body_code(&self) -> u16 {
        let c = &self.customize;
        let g = c.gender.min(1) as u16;
        // the model order is not the `Races` order: Elezen 5-6, Miqote 7-8, Roegadyn 9-10, Lalafel 11-12, AuRa 13-14, Hrothgar 15-16, Viera 17-18
        let n = match c.race {
            0 | 1 => (c.tribe.max(1).min(2) as u16 - 1) * 2 + g + 1,
            2 => 5 + g,
            4 => 7 + g,
            5 => 9 + g,
            3 => 11 + g,
            6 => 13 + g,
            7 => 15 + g,
            _ => 17 + g,
        };
        n * 100 + if c.age == 0 { 1 } else { c.age as u16 }
    }

    pub fn parse(text: &str) -> Result<CharaFile> {
        // the serializer tolerates comments and trailing commas; strip both before handing the text to a strict parser
        let clean = strip_json_extras(text);
        let v: Value = serde_json::from_str(&clean).map_err(|e| FormatError::invalid(F, e.to_string()))?;
        let Value::Object(o) = v else { return Err(FormatError::invalid(F, "the file is not a JSON object")) };
        let mut w = Vec::new();
        // every property this reader consumes
        const SEEN: &[&str] = &[
            "Height", "Head", "Hair", "Skintone", "REyeColor", "HairTone", "Highlights", "LimbalEyes", "Eyebrows", "LEyeColor", "Eyes", "Nose", "Jaw", "Mouth",
            "LipsToneFurPattern", "EarMuscleTailSize", "TailEarsType", "Bust", "FacePaint", "FacePaintColor", "Race", "Tribe", "Gender", "Age", "FacialFeatures",
            "EnableHighlights", "Nickname", "HeadGear", "Body", "Hands", "Legs", "Feet", "Ears", "Neck", "Wrists", "LeftRing", "RightRing", "MainHand", "OffHand",
        ];
        let mut f = CharaFile::default();
        let c = &mut f.customize;

        let num = |name: &'static str, w: &mut Vec<String>| -> u8 {
            match o.get(name) {
                None | Some(Value::Null) => 0,
                Some(v) => as_u64(v).map(|n| n.min(255) as u8).unwrap_or_else(|| {
                    w.push(format!("{name}: value {v} is not a number, 0 used"));
                    0
                }),
            }
        };
        c.height = num("Height", &mut w);
        c.head = num("Head", &mut w);
        c.hair = num("Hair", &mut w);
        c.skintone = num("Skintone", &mut w);
        c.r_eye_color = num("REyeColor", &mut w);
        c.hair_tone = num("HairTone", &mut w);
        c.highlights = num("Highlights", &mut w);
        c.limbal_eyes = num("LimbalEyes", &mut w);
        c.eyebrows = num("Eyebrows", &mut w);
        c.l_eye_color = num("LEyeColor", &mut w);
        c.eyes = num("Eyes", &mut w);
        c.nose = num("Nose", &mut w);
        c.jaw = num("Jaw", &mut w);
        c.mouth = num("Mouth", &mut w);
        c.lips_tone_fur_pattern = num("LipsToneFurPattern", &mut w);
        c.ear_muscle_tail_size = num("EarMuscleTailSize", &mut w);
        c.tail_ears_type = num("TailEarsType", &mut w);
        c.bust = num("Bust", &mut w);
        c.face_paint = num("FacePaint", &mut w);
        c.face_paint_color = num("FacePaintColor", &mut w);

        // enums: a name (the serializer writes names) or a number
        let en = |name: &'static str, names: &[(&str, u8)], w: &mut Vec<String>| -> Option<u8> {
            match o.get(name) {
                None | Some(Value::Null) => None,
                Some(v) => {
                    let r = match v {
                        Value::String(s) => names.iter().find(|(n, _)| n.eq_ignore_ascii_case(s.trim())).map(|(_, x)| *x).or_else(|| s.trim().parse().ok()),
                        _ => as_u64(v).map(|n| n.min(255) as u8),
                    };
                    if r.is_none() {
                        w.push(format!("{name}: value {v} is not a known name or number"));
                    }
                    r
                }
            }
        };
        const RACES: [(&str, u8); 8] = [("Hyur", 1), ("Elezen", 2), ("Lalafel", 3), ("Miqote", 4), ("Roegadyn", 5), ("AuRa", 6), ("Hrothgar", 7), ("Viera", 8)];
        const GENDERS: [(&str, u8); 2] = [("Masculine", 0), ("Feminine", 1)];
        const AGES: [(&str, u8); 4] = [("None", 0), ("Normal", 1), ("Old", 3), ("Young", 4)];
        const TRIBES: [(&str, u8); 16] = [
            ("Midlander", 1),
            ("Highlander", 2),
            ("Wildwood", 3),
            ("Duskwight", 4),
            ("Plainsfolk", 5),
            ("Dunesfolk", 6),
            ("SeekerOfTheSun", 7),
            ("KeeperOfTheMoon", 8),
            ("SeaWolf", 9),
            ("Hellsguard", 10),
            ("Raen", 11),
            ("Xaela", 12),
            ("Helions", 13),
            ("TheLost", 14),
            ("Rava", 15),
            ("Veena", 16),
        ];
        // missing race / tribe: the defaults the application itself applies when it loads a file (Hyur, Midlander)
        c.race = match en("Race", &RACES, &mut w) {
            Some(r) if r != 0 => r,
            _ => {
                w.push("Race: absent or 0, Hyur used (the application's own default)".into());
                1
            }
        };
        c.tribe = match en("Tribe", &TRIBES, &mut w) {
            Some(t) if t != 0 => t,
            _ => {
                w.push("Tribe: absent or 0, Midlander used (the application's own default)".into());
                1
            }
        };
        c.gender = en("Gender", &GENDERS, &mut w).unwrap_or(0);
        c.age = en("Age", &AGES, &mut w).unwrap_or(1);
        // `FacialFeature` is a [Flags] enum: the serializer writes "First, Third" or a number
        c.facial_features = match o.get("FacialFeatures") {
            None | Some(Value::Null) => 0,
            Some(Value::String(s)) => {
                const FLAGS: [(&str, u8); 9] = [("None", 0), ("First", 1), ("Second", 2), ("Third", 4), ("Fourth", 8), ("Fifth", 16), ("Sixth", 32), ("Seventh", 64), ("LegacyTattoo", 128)];
                let mut bits = 0u8;
                for part in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                    match FLAGS.iter().find(|(n, _)| n.eq_ignore_ascii_case(part)) {
                        Some((_, b)) => bits |= b,
                        None => match part.parse::<u8>() {
                            Ok(n) => bits |= n,
                            Err(_) => w.push(format!("FacialFeatures: unknown flag {part:?}")),
                        },
                    }
                }
                bits
            }
            Some(v) => as_u64(v).map(|n| n.min(255) as u8).unwrap_or(0),
        };
        c.enable_highlights = o.get("EnableHighlights").and_then(Value::as_bool).unwrap_or(false);
        f.nickname = o.get("Nickname").and_then(Value::as_str).map(String::from);

        // worn pieces
        for slot in CharaSlot::ALL {
            match o.get(slot.field()) {
                None | Some(Value::Null) => {}
                Some(Value::Object(i)) => f.items.push((
                    slot,
                    CharaItem { base: field_u(i, "ModelBase") as u16, variant: field_u(i, "ModelVariant") as u8, dye: field_u(i, "DyeId") as u8, dye2: field_u(i, "DyeId2") as u8 },
                )),
                Some(_) => w.push(format!("{}: not an object, ignored", slot.field())),
            }
        }
        for (name, dst) in [("MainHand", &mut f.main_hand), ("OffHand", &mut f.off_hand)] {
            match o.get(name) {
                None | Some(Value::Null) => {}
                Some(Value::Object(i)) => {
                    *dst = Some(CharaWeapon {
                        set: field_u(i, "ModelSet") as u16,
                        base: field_u(i, "ModelBase") as u16,
                        variant: field_u(i, "ModelVariant") as u16,
                        dye: field_u(i, "DyeId") as u8,
                        dye2: field_u(i, "DyeId2") as u8,
                    })
                }
                Some(_) => w.push(format!("{name}: not an object, ignored")),
            }
        }

        // known to the application, not drawn here
        const NOT_DRAWN: [&str; 17] = [
            "SaveMode", "ModelType", "ObjectKind", "Glasses", "SkinColor", "LeftEyeColor", "RightEyeColor", "LimbalRingColor", "HairColor", "HairHighlight", "MouthColor",
            "BustScale", "Transparency", "MuscleTone", "HeightMultiplier", "IsWeaponDrawn", "Version",
        ];
        const FILE_META: [&str; 4] = ["Author", "Description", "Tags", "TypeName"];
        for (k, v) in &o {
            if SEEN.contains(&k.as_str()) || v.is_null() {
                continue;
            }
            if FILE_META.contains(&k.as_str()) {
                continue;
            }
            if NOT_DRAWN.contains(&k.as_str()) {
                w.push(format!("{k}: known field, not used by the viewer"));
            } else {
                w.push(format!("{k}: unknown field, ignored"));
            }
        }
        f.warnings = w;
        Ok(f)
    }
}

fn as_u64(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_u64().or_else(|| n.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64)),
        Value::Bool(b) => Some(*b as u64),
        _ => None,
    }
}

fn field_u(o: &Map<String, Value>, name: &str) -> u64 {
    o.get(name).and_then(as_u64).unwrap_or(0)
}

/// Removes `//` and `/* */` comments and trailing commas outside strings (what the serializer accepts on read).
fn strip_json_extras(text: &str) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let b: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let (mut i, mut in_str) = (0, false);
    while i < b.len() {
        let c = b[i];
        if in_str {
            out.push(c);
            if c == '\\' && i + 1 < b.len() {
                out.push(b[i + 1]);
                i += 1;
            } else if c == '"' {
                in_str = false;
            }
        } else if c == '"' {
            in_str = true;
            out.push(c);
        } else if c == '/' && b.get(i + 1) == Some(&'/') {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
            continue;
        } else if c == '/' && b.get(i + 1) == Some(&'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == '*' && b[i + 1] == '/') {
                i += 1;
            }
            i += 2;
            continue;
        } else if c == ',' {
            // trailing comma: the next non-space character closes the container
            let mut j = i + 1;
            loop {
                while j < b.len() && b[j].is_whitespace() {
                    j += 1;
                }
                if b.get(j) == Some(&'/') && b.get(j + 1) == Some(&'/') {
                    while j < b.len() && b[j] != '\n' {
                        j += 1;
                    }
                } else if b.get(j) == Some(&'/') && b.get(j + 1) == Some(&'*') {
                    j += 2;
                    while j + 1 < b.len() && !(b[j] == '*' && b[j + 1] == '/') {
                        j += 1;
                    }
                    j += 2;
                } else {
                    break;
                }
            }
            if !matches!(b.get(j), Some('}') | Some(']')) {
                out.push(c);
            }
        } else {
            out.push(c);
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
  "SaveMode": "All",
  "Race": "Elezen", "Gender": "Masculine", "Age": "Normal", "Height": 75, "Tribe": "Wildwood",
  "Head": 2, "Hair": 2, "EnableHighlights": true, "Skintone": 0, "REyeColor": 146, "HairTone": 154,
  "Highlights": 25, "FacialFeatures": "Sixth, Seventh", "LimbalEyes": 6, "Eyebrows": 2, "LEyeColor": 146,
  "Eyes": 2, "Nose": 5, "Jaw": 3, "Mouth": 0, "LipsToneFurPattern": 0, "EarMuscleTailSize": 50,
  "TailEarsType": 1, "Bust": 50, "FacePaint": 0, "FacePaintColor": 0,
  "MainHand": { "ModelSet": 202, "ModelBase": 1, "ModelVariant": 5, "DyeId": 0, "DyeId2": 0 },
  "Body": { "ModelBase": 15, "ModelVariant": 156, "DyeId": 0, "DyeId2": 0 },
  "Legs": { "ModelBase": 0, "ModelVariant": 0 },
  "Ears": { "ModelBase": 3, "ModelVariant": 1 },
  "Glasses": null, "SomethingNew": 3, // comment
}"#;

    #[test]
    fn reads_names_numbers_and_flags() {
        let f = CharaFile::parse(SAMPLE).unwrap();
        let c = &f.customize;
        assert_eq!((c.race, c.gender, c.age, c.tribe, c.head, c.hair), (2, 0, 1, 3, 2, 2));
        assert_eq!((c.facial_features, c.limbal_eyes, c.hair_tone, c.highlights, c.enable_highlights), (96, 6, 154, 25, true));
        assert_eq!(f.item(CharaSlot::Body), Some(CharaItem { base: 15, variant: 156, dye: 0, dye2: 0 }));
        assert_eq!(f.item(CharaSlot::Legs), None, "set 0 variant 0 is an empty slot");
        assert_eq!(f.main_hand, Some(CharaWeapon { set: 202, base: 1, variant: 5, dye: 0, dye2: 0 }));
        assert_eq!(f.off_hand, None);
    }

    #[test]
    fn unknown_fields_and_unused_ones_are_warnings_not_errors() {
        let f = CharaFile::parse(SAMPLE).unwrap();
        assert!(f.warnings.iter().any(|w| w.starts_with("SomethingNew: unknown field")));
        assert!(!f.warnings.iter().any(|w| w.starts_with("Glasses")), "a null field is absent");
        let g = CharaFile::parse(r#"{"Race":"Hyur","SaveMode":"All","ModelType":0}"#).unwrap();
        assert!(g.warnings.iter().any(|w| w.starts_with("ModelType: known field")));
        assert!(CharaFile::parse("[1]").is_err());
        assert!(CharaFile::parse("{").is_err());
    }

    #[test]
    fn numbers_are_accepted_for_enums_and_defaults_apply() {
        let f = CharaFile::parse(r#"{"Race":2,"Tribe":4,"Gender":1,"Age":4,"FacialFeatures":5}"#).unwrap();
        let c = &f.customize;
        assert_eq!((c.race, c.tribe, c.gender, c.age, c.facial_features), (2, 4, 1, 4, 5));
        let d = CharaFile::parse("{}").unwrap();
        assert_eq!((d.customize.race, d.customize.tribe, d.customize.age), (1, 1, 1));
        assert!(d.warnings.iter().any(|w| w.starts_with("Race:")));
    }

    #[test]
    fn body_codes_follow_race_clan_gender_and_age() {
        let code = |race: &str, tribe: &str, g: &str, age: &str| CharaFile::parse(&format!(r#"{{"Race":"{race}","Tribe":"{tribe}","Gender":"{g}","Age":"{age}"}}"#)).unwrap().body_code();
        assert_eq!(code("Hyur", "Midlander", "Masculine", "Normal"), 101);
        assert_eq!(code("Hyur", "Midlander", "Feminine", "Normal"), 201);
        assert_eq!(code("Hyur", "Highlander", "Masculine", "Normal"), 301);
        assert_eq!(code("Elezen", "Wildwood", "Masculine", "Normal"), 501);
        assert_eq!(code("Elezen", "Duskwight", "Masculine", "Young"), 504);
        assert_eq!(code("Elezen", "Wildwood", "Feminine", "Normal"), 601);
        // the model order differs from the `Races` order for Lalafel, Miqote and Roegadyn (checked on screen, docs/tech/chara-import.md section 6)
        assert_eq!(code("Miqote", "SeekerOfTheSun", "Masculine", "Normal"), 701);
        assert_eq!(code("Miqote", "KeeperOfTheMoon", "Feminine", "Normal"), 801);
        assert_eq!(code("Roegadyn", "SeaWolf", "Masculine", "Normal"), 901);
        assert_eq!(code("Roegadyn", "Hellsguard", "Feminine", "Normal"), 1001);
        assert_eq!(code("Lalafel", "Plainsfolk", "Masculine", "Normal"), 1101);
        assert_eq!(code("Lalafel", "Dunesfolk", "Feminine", "Normal"), 1201);
        assert_eq!(code("AuRa", "Raen", "Feminine", "Normal"), 1401);
        assert_eq!(code("Hrothgar", "Helions", "Masculine", "Normal"), 1501);
        assert_eq!(code("Viera", "Veena", "Feminine", "Normal"), 1801);
    }

    #[test]
    fn bnpc_columns_keep_the_sheet_order() {
        let f = CharaFile::parse(SAMPLE).unwrap();
        let cols = f.bnpc_columns();
        assert_eq!(cols.len(), 26);
        assert_eq!(cols[0], ("Race", 2));
        assert_eq!(cols[9], ("EyeHeterochromia", 146));
        assert_eq!(cols[13], ("FacialFeatureColor", 6));
        assert_eq!(cols[22], ("ExtraFeature1", 1));
    }

    #[test]
    fn comments_and_trailing_commas_are_tolerated() {
        let t = "{ /* c */ \"Race\": \"Viera\", // x\n \"Hair\": 3, }";
        let f = CharaFile::parse(t).unwrap();
        assert_eq!((f.customize.race, f.customize.hair), (8, 3));
        let s = CharaFile::parse(r#"{"Nickname":"a // b, }"}"#).unwrap();
        assert_eq!(s.nickname.as_deref(), Some("a // b, }"));
    }
}
