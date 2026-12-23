//! A player appearance as the character creator stores it: the 26 customise bytes, the worn pieces by slot (item id, resolved model,
//! two dyes), the two weapons and a few flags. One appearance is one small text file (JSON, versioned); the format is written for
//! forward and backward reading (docs/tech/chara-import.md section 10):
//!
//! - **absent field = default** (see [`Appearance::default`]), so an older file read by a newer program and a hand-written file both work;
//! - **unknown field = kept**: every object of the file (top level, `customize`, each piece, each weapon, `extras`) keeps the keys this
//!   program does not know and writes them back unchanged, so a file saved by a newer program survives a round trip through an older one;
//! - the `version` of a file written by a newer program is kept when the file is written again (never lowered).
//!
//! The pieces carry the **resolved model** (`set`, `variant`), not only the item id: drawing an appearance needs no item table. The item
//! id (0 when the piece came from a model-only source such as a `.chara` file) lets an interface show which item is worn.
//!
//! Conversions (all without the game folder, except the design one that needs the item table): `.dat` -> [`Appearance::from_dat`]
//! (customisation only, no equipment: the assembler then draws the default pieces), `.chara` -> [`Appearance::from_chara`], plugin
//! design -> [`Appearance::from_design`], and [`Appearance::to_chara`], the description the model assembler resolves.

use serde_json::{Map, Value};

use crate::chara::{CharaCustomize, CharaExtras, CharaFile, CharaGlasses, CharaItem, CharaSlot, CharaWeapon, DirectColors, BYTE_NAMES, EXT_LEN};
use crate::chara_dat::CharaDat;
use crate::glamourer::{Design, ItemRef};
use crate::items::ItemSheet;
use crate::{FormatError, Result};

const F: &str = "appearance";

/// Tag written in the `format` field.
pub const FORMAT: &str = "xivsim-appearance";
/// Version this program writes (the layout above). A newer file is read with the same rules and its unknown fields kept.
pub const VERSION: u32 = 1;

/// One worn piece: armour or accessory.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Piece {
    /// row of the `Item` sheet, 0 when the piece comes from a source that only knows models
    pub item: u32,
    /// equipment set (`eNNNN` / `aNNNN`)
    pub set: u16,
    pub variant: u16,
    pub dye: u8,
    pub dye2: u8,
    /// fields of the file this program does not know
    pub unknown: Map<String, Value>,
}

impl Piece {
    /// Nothing worn (set 0 and variant 0).
    pub fn is_empty(&self) -> bool {
        self.set == 0 && self.variant == 0
    }
}

/// One weapon in a hand.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Weapon {
    pub item: u32,
    /// weapon set (`wNNNN`)
    pub set: u16,
    /// weapon type folder (`bTTTT`)
    pub kind: u16,
    pub variant: u16,
    pub dye: u8,
    pub dye2: u8,
    pub unknown: Map<String, Value>,
}

impl Weapon {
    pub fn is_empty(&self) -> bool {
        self.set == 0
    }
}

/// Flags and glasses the creator carries (the assembler applies the first two; the rest are transported).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extras {
    pub hat_visible: Option<bool>,
    pub weapon_visible: Option<bool>,
    pub visor_toggled: Option<bool>,
    pub viera_ears_visible: Option<bool>,
    /// attribute groups hidden on top of the assembler's rules (a Meddle export lists them); empty = none, not written
    pub hidden_attributes: Vec<String>,
    pub glasses: Option<CharaGlasses>,
    pub unknown: Map<String, Value>,
}

/// A saved appearance.
#[derive(Clone, Debug, PartialEq)]
pub struct Appearance {
    /// version of the file this value was read from (at least [`VERSION`] for a value built here)
    pub version: u32,
    /// the name the player gave it (the library keeps names unique)
    pub name: String,
    pub customize: CharaCustomize,
    /// worn pieces, in the order of [`CharaSlot::ALL`]; a slot absent from the list is empty
    pub pieces: Vec<(CharaSlot, Piece)>,
    pub main_hand: Option<Weapon>,
    pub off_hand: Option<Weapon>,
    pub extras: Extras,
    /// top-level fields this program does not know
    pub unknown: Map<String, Value>,
    /// fields of the `customize` object this program does not know
    pub customize_unknown: Map<String, Value>,
    /// colours given directly (docs/tech/chara-import.md section 21), replacing the palette indices where set; `None` = the indices
    /// of `customize` give every colour (the file has no `direct_colors` key)
    pub direct_colors: Option<DirectColors>,
}

impl Appearance {
    /// The optional top-level field `"job"` (a ClassJob abbreviation) with which a pack forces the job a character is shown with. It is
    /// kept as an unknown field, so a program that does not know it ignores it and writes it back (docs/tech/pack-format.md).
    /// Order of the job shown: this field, else the one deduced from the main-hand weapon ([`crate::items::pick_job`]), else the role's
    /// `party.toml` job.
    pub fn job_override(&self) -> Option<&str> {
        self.unknown.get("job").and_then(Value::as_str).filter(|s| !s.is_empty())
    }
}

impl Default for Appearance {
    /// Hyur Midlander, masculine, adult, the first face and hairstyle, height and body sliders at their middle, no equipment. These are
    /// the values a field absent from a file takes.
    fn default() -> Self {
        Appearance {
            version: VERSION,
            name: String::new(),
            customize: CharaCustomize { race: 1, gender: 0, age: 1, height: 50, tribe: 1, head: 1, hair: 1, ear_muscle_tail_size: 50, bust: 50, ..Default::default() },
            pieces: Vec::new(),
            main_hand: None,
            off_hand: None,
            extras: Extras::default(),
            unknown: Map::new(),
            customize_unknown: Map::new(),
            direct_colors: None,
        }
    }
}

/// Names of the customisation bytes 26 to 55 (the 8.0 layout) that the 8.0 benchmark's menus attribute (docs/tech/npc-re/chara-8.0.md
/// section 2.3), in the `customize` object of the file; `None` for those whose role is open. A byte of the second kind is written
/// in the `ExtRaw` object, under its index, only when it is not zero. A name is written only when its byte is not zero, so a file
/// of an appearance that uses none of them is the same text as before this layout existed.
///
/// Byte 34 holds two settings (opacity, gloss) whose split is deduced from their ranges only: it is carried whole.
pub const EXT_NAMES: [Option<&str>; EXT_LEN] = {
    let mut n = [None; EXT_LEN];
    n[31 - 26] = Some("EyelashColor");
    n[32 - 26] = Some("EyebrowColor");
    n[33 - 26] = Some("EyeHighlights");
    n[34 - 26] = Some("LipsOpacityGloss");
    n[35 - 26] = Some("LipContour");
    n[47 - 26] = Some("FacePaintOpacity");
    n[48 - 26] = Some("FacePaint2");
    n[49 - 26] = Some("FacePaintColor2");
    n[50 - 26] = Some("FacePaintOpacity2");
    n[51 - 26] = Some("FacePaint3");
    n[52 - 26] = Some("FacePaintColor3");
    n[53 - 26] = Some("FacePaintOpacity3");
    n
};
const EXT_RAW: &str = "ExtRaw";

impl Appearance {
    /// The non-zero bytes 26 to 55 of this appearance, named when the 8.0 menus name them, else by index, then those the renderer does
    /// not draw. `None` when none is set. One line for the log, once per appearance.
    ///
    /// What is drawn (docs/tech/npc-re/chara-8.0-shaders.md, "rendu dans le sim"): with byte 26 set, on 8.0 game files, the RGB
    /// colours (bytes 27 to 30, 36 to 42), the lip opacity (low bits of 34), the eyelash and eyebrow colours (31, 32) and the three face
    /// paint layers (47 to 53). Never drawn: the gloss (bits 4 to 6 of 34), the eye highlights (33), the lip contour (35), the eyeshadow
    /// and eyeliner (44, 45) and the bytes whose role is open (43, 46, 54, 55). Without byte 26 nothing of the 30 bytes is read.
    pub fn unrendered_settings_note(&self) -> Option<String> {
        let ext = &self.customize.ext;
        let name = |i: usize| EXT_NAMES[i].map(String::from).unwrap_or_else(|| format!("byte{}", i + 26));
        let set: Vec<String> = ext.iter().enumerate().filter(|(_, v)| **v != 0).map(|(i, v)| format!("{}={v}", name(i))).collect();
        if set.is_empty() {
            return None;
        }
        let switched = ext[0] != 0;
        let never: Vec<String> = ext
            .iter()
            .enumerate()
            .filter(|(i, v)| **v != 0 && (!switched || matches!(i + 26, 33 | 35 | 43 | 44 | 45 | 46 | 54 | 55) || (i + 26 == 34 && **v & 0x70 != 0)))
            .map(|(i, _)| name(i))
            .collect();
        let tail = match (switched, never.is_empty()) {
            (false, _) => "byte26 is zero: none of them is read".to_string(),
            (true, true) => "all drawn on 8.0 game files".to_string(),
            (true, false) => format!("not drawn: {}", never.join(", ")),
        };
        Some(format!("appearance {:?}: 8.0 customisation bytes set: {}; {tail}", self.name, set.join(", ")))
    }
}

const TOP_KNOWN: [&str; 8] = ["format", "version", "name", "customize", "pieces", "main_hand", "off_hand", DIRECT_KEY];
const DIRECT_KEY: &str = "direct_colors";

/// The direct colours as the file writes them: an object of arrays of numbers (3 for a colour, 4 when it carries a weight), only the
/// colours that are set.
fn direct_to_json(d: &DirectColors) -> Value {
    let arr = |v: &[f32]| Value::Array(v.iter().map(|x| Value::from(*x as f64)).collect());
    let mut o = Map::new();
    let three = [("skin", d.skin), ("hair", d.hair), ("highlight", d.highlight), ("feature", d.feature), ("eye_left", d.eye_left), ("eye_right", d.eye_right)];
    for (k, v) in three {
        if let Some(v) = v {
            o.insert(k.into(), arr(&v));
        }
    }
    for (k, v) in [("lip", d.lip), ("paint", d.paint)] {
        if let Some(v) = v {
            o.insert(k.into(), arr(&v));
        }
    }
    Value::Object(o)
}

fn direct_from_json(o: &Map<String, Value>, w: &mut Vec<String>) -> DirectColors {
    let get = |k: &str, n: usize, w: &mut Vec<String>| -> Option<Vec<f32>> {
        let a = o.get(k)?.as_array()?;
        let v: Option<Vec<f32>> = a.iter().map(|x| x.as_f64().map(|f| f as f32)).collect();
        match v {
            Some(v) if v.len() == n => Some(v),
            _ => {
                w.push(format!("{DIRECT_KEY}.{k}: not {n} numbers, ignored"));
                None
            }
        }
    };
    let c3 = |v: Option<Vec<f32>>| v.map(|v| [v[0], v[1], v[2]]);
    let c4 = |v: Option<Vec<f32>>| v.map(|v| [v[0], v[1], v[2], v[3]]);
    DirectColors {
        skin: c3(get("skin", 3, w)),
        lip: c4(get("lip", 4, w)),
        hair: c3(get("hair", 3, w)),
        highlight: c3(get("highlight", 3, w)),
        feature: c3(get("feature", 3, w)),
        eye_left: c3(get("eye_left", 3, w)),
        eye_right: c3(get("eye_right", 3, w)),
        paint: c4(get("paint", 4, w)),
    }
}
const TOP_KNOWN_EXTRAS: &str = "extras";
const PIECE_KNOWN: [&str; 5] = ["item", "set", "variant", "dye", "dye2"];
const WEAPON_KNOWN: [&str; 6] = ["item", "set", "kind", "variant", "dye", "dye2"];
const EXTRAS_KNOWN: [&str; 6] = ["hat_visible", "weapon_visible", "visor_toggled", "viera_ears_visible", "glasses", "hidden_attributes"];

fn num(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_u64().or_else(|| n.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64)),
        Value::Bool(b) => Some(*b as u64),
        _ => None,
    }
}

fn unknown_of(o: &Map<String, Value>, known: &[&str]) -> Map<String, Value> {
    o.iter().filter(|(k, _)| !known.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect()
}

impl Appearance {
    /// Legacy or 8.0, derived from the customise data (not stored): the same rule for every way in.
    pub fn generation(&self) -> crate::chara_legacy::Generation {
        self.customize.generation()
    }

    /// A new appearance of this race, clan and gender: the defaults of [`Appearance::default`] for them, named `name`.
    pub fn new(name: &str, race: u8, tribe: u8, gender: u8) -> Appearance {
        let mut a = Appearance { name: name.to_string(), ..Default::default() };
        a.customize.race = race;
        a.customize.tribe = tribe;
        a.customize.gender = gender.min(1);
        a
    }

    /// The piece worn in `slot`, when there is one that is not empty.
    pub fn piece(&self, slot: CharaSlot) -> Option<&Piece> {
        self.pieces.iter().find(|(s, _)| *s == slot).map(|(_, p)| p).filter(|p| !p.is_empty())
    }

    /// Puts a piece in `slot`, or empties the slot with `None` (or an empty piece). The list keeps the order of [`CharaSlot::ALL`].
    pub fn set_piece(&mut self, slot: CharaSlot, piece: Option<Piece>) {
        self.pieces.retain(|(s, _)| *s != slot);
        if let Some(p) = piece.filter(|p| !p.is_empty()) {
            self.pieces.push((slot, p));
        }
        self.pieces.sort_by_key(|(s, _)| CharaSlot::ALL.iter().position(|x| x == s));
    }

    /// Dyes of the piece in `slot` (no effect on an empty slot).
    pub fn set_dyes(&mut self, slot: CharaSlot, dye: u8, dye2: u8) {
        if let Some((_, p)) = self.pieces.iter_mut().find(|(s, _)| *s == slot) {
            p.dye = dye;
            p.dye2 = dye2;
        }
    }

    // ---- file ----

    /// Reads a file's text. Errors: not JSON, not an object, or another `format` tag. Everything else is tolerated: the second value is
    /// what was seen and not understood.
    pub fn parse_with_warnings(text: &str) -> Result<(Appearance, Vec<String>)> {
        let text = text.trim_start_matches('\u{feff}');
        let v: Value = serde_json::from_str(text).map_err(|e| FormatError::invalid(F, e.to_string()))?;
        let Value::Object(o) = v else { return Err(FormatError::invalid(F, "the file is not a JSON object")) };
        let mut w = Vec::new();
        match o.get("format") {
            Some(Value::String(s)) if s == FORMAT => {}
            Some(other) => return Err(FormatError::invalid(F, format!("format {other} is not {FORMAT:?}"))),
            None => w.push("format: absent, read as an appearance".into()),
        }
        let mut a = Appearance::default();
        a.version = o.get("version").and_then(num).map(|n| n.clamp(1, u32::MAX as u64) as u32).unwrap_or(1);
        if a.version > VERSION {
            w.push(format!("version {} is newer than {VERSION}: read with the same rules, unknown fields kept", a.version));
        }
        a.name = o.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        a.unknown = unknown_of(&o, &TOP_KNOWN);
        a.unknown.remove(TOP_KNOWN_EXTRAS);
        match o.get(DIRECT_KEY) {
            None | Some(Value::Null) => {}
            Some(Value::Object(d)) => a.direct_colors = Some(direct_from_json(d, &mut w)).filter(|d| !d.is_empty()),
            Some(_) => w.push(format!("{DIRECT_KEY}: not an object, ignored")),
        }

        if let Some(c) = o.get("customize") {
            match c {
                Value::Object(c) => {
                    let mut b = a.customize.to_bytes();
                    for (i, name) in BYTE_NAMES.iter().enumerate() {
                        match c.get(*name) {
                            None | Some(Value::Null) => {}
                            Some(v) => match num(v) {
                                Some(n) => b[i] = n.min(255) as u8,
                                None => w.push(format!("customize.{name}: not a number, default kept")),
                            },
                        }
                    }
                    // the highlights switch is a boolean in the file
                    a.customize = CharaCustomize::from_bytes(&b);
                    a.customize.ext = [0; EXT_LEN];
                    if let Some(v) = c.get("EnableHighlights") {
                        a.customize.enable_highlights = num(v).unwrap_or(0) != 0;
                    }
                    // the 8.0 bytes: the named ones, then the raw ones under their index; a name or index not understood is kept
                    for (i, name) in EXT_NAMES.iter().enumerate() {
                        if let Some(v) = (*name).and_then(|n| c.get(n)).filter(|v| !v.is_null()) {
                            match num(v) {
                                Some(n) => a.customize.ext[i] = n.min(255) as u8,
                                None => w.push(format!("customize.{}: not a number, default kept", name.unwrap_or(""))),
                            }
                        }
                    }
                    let mut kept_raw = Map::new();
                    match c.get(EXT_RAW) {
                        None | Some(Value::Null) => {}
                        Some(Value::Object(r)) => {
                            for (k, v) in r {
                                match (k.parse::<usize>().ok().filter(|i| (26..56).contains(i) && EXT_NAMES[i - 26].is_none()), num(v)) {
                                    (Some(i), Some(n)) => a.customize.ext[i - 26] = n.min(255) as u8,
                                    _ => {
                                        w.push(format!("customize.{EXT_RAW}.{k}: not a free byte index 26..55 with a number, kept as it is"));
                                        kept_raw.insert(k.clone(), v.clone());
                                    }
                                }
                            }
                        }
                        Some(_) => w.push(format!("customize.{EXT_RAW}: not an object, ignored")),
                    }
                    let mut known: Vec<&str> = BYTE_NAMES.to_vec();
                    known.extend(EXT_NAMES.iter().flatten());
                    known.push(EXT_RAW);
                    a.customize_unknown = unknown_of(c, &known);
                    if !kept_raw.is_empty() {
                        a.customize_unknown.insert(EXT_RAW.into(), Value::Object(kept_raw));
                    }
                }
                _ => w.push("customize: not an object, defaults used".into()),
            }
        }
        // a zero race or clan has no meaning: the defaults stand in (same rule as the `.chara` reader)
        if a.customize.race == 0 {
            a.customize.race = 1;
            w.push("customize.Race: 0, Hyur used".into());
        }
        if a.customize.tribe == 0 {
            a.customize.tribe = 1;
            w.push("customize.Tribe: 0, Midlander used".into());
        }

        if let Some(p) = o.get("pieces") {
            match p {
                Value::Object(p) => {
                    for slot in CharaSlot::ALL {
                        match p.get(slot.index_name()) {
                            None | Some(Value::Null) => {}
                            Some(Value::Object(i)) => {
                                let piece = Piece {
                                    item: field(i, "item") as u32,
                                    set: field(i, "set") as u16,
                                    variant: field(i, "variant") as u16,
                                    dye: field(i, "dye") as u8,
                                    dye2: field(i, "dye2") as u8,
                                    unknown: unknown_of(i, &PIECE_KNOWN),
                                };
                                // an empty piece that carries unknown fields is kept so that they survive
                                if !piece.is_empty() || !piece.unknown.is_empty() {
                                    a.pieces.push((slot, piece));
                                }
                            }
                            Some(_) => w.push(format!("pieces.{}: not an object, ignored", slot.index_name())),
                        }
                    }
                    for k in p.keys() {
                        if !CharaSlot::ALL.iter().any(|s| s.index_name() == k) {
                            w.push(format!("pieces.{k}: unknown slot, kept as it is"));
                            a.unknown.entry("pieces_unknown".to_string()).or_insert_with(|| Value::Object(Map::new()));
                            if let Some(Value::Object(m)) = a.unknown.get_mut("pieces_unknown") {
                                m.insert(k.clone(), p[k].clone());
                            }
                        }
                    }
                }
                _ => w.push("pieces: not an object, ignored".into()),
            }
        }
        for (key, dst) in [("main_hand", &mut a.main_hand), ("off_hand", &mut a.off_hand)] {
            match o.get(key) {
                None | Some(Value::Null) => {}
                Some(Value::Object(i)) => {
                    *dst = Some(Weapon {
                        item: field(i, "item") as u32,
                        set: field(i, "set") as u16,
                        kind: field(i, "kind") as u16,
                        variant: field(i, "variant") as u16,
                        dye: field(i, "dye") as u8,
                        dye2: field(i, "dye2") as u8,
                        unknown: unknown_of(i, &WEAPON_KNOWN),
                    })
                }
                Some(_) => w.push(format!("{key}: not an object, ignored")),
            }
        }
        if let Some(e) = o.get(TOP_KNOWN_EXTRAS) {
            match e {
                Value::Object(e) => {
                    let flag = |k: &str| e.get(k).and_then(Value::as_bool);
                    a.extras = Extras {
                        hat_visible: flag("hat_visible"),
                        weapon_visible: flag("weapon_visible"),
                        visor_toggled: flag("visor_toggled"),
                        viera_ears_visible: flag("viera_ears_visible"),
                        hidden_attributes: e.get("hidden_attributes").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default(),
                        glasses: match e.get("glasses") {
                            Some(Value::Object(g)) => Some(CharaGlasses { row: field(g, "row") as u32, set: field(g, "set") as u16, variant: field(g, "variant") as u8 }),
                            _ => None,
                        },
                        unknown: unknown_of(e, &EXTRAS_KNOWN),
                    };
                }
                _ => w.push("extras: not an object, ignored".into()),
            }
        }
        Ok((a, w))
    }

    /// [`Appearance::parse_with_warnings`] without the warnings.
    pub fn parse(text: &str) -> Result<Appearance> {
        Appearance::parse_with_warnings(text).map(|(a, _)| a)
    }

    /// The text of the file (indented JSON, keys in alphabetical order, so the same value always gives the same text).
    pub fn to_text(&self) -> String {
        let mut top = self.unknown.clone();
        // the slots a file of another version names that this one does not know travel in `pieces_unknown`: put them back
        let spare = top.remove("pieces_unknown");
        top.insert("format".into(), Value::String(FORMAT.into()));
        top.insert("version".into(), Value::from(self.version.max(VERSION)));
        top.insert("name".into(), Value::String(self.name.clone()));
        if let Some(d) = self.direct_colors.as_ref().filter(|d| !d.is_empty()) {
            top.insert(DIRECT_KEY.into(), direct_to_json(d));
        }

        let mut c = self.customize_unknown.clone();
        let bytes = self.customize.to_bytes();
        for (i, name) in BYTE_NAMES.iter().enumerate() {
            if i == 7 {
                c.insert((*name).into(), Value::Bool(self.customize.enable_highlights));
            } else {
                c.insert((*name).into(), Value::from(bytes[i]));
            }
        }
        // the 8.0 bytes, only the non-zero ones (see EXT_NAMES); the indexes this program could not place stay in the raw object
        let mut raw = match c.remove(EXT_RAW) {
            Some(Value::Object(m)) => m,
            _ => Map::new(),
        };
        for (i, v) in self.customize.ext.iter().enumerate() {
            if *v == 0 {
                continue;
            }
            match EXT_NAMES[i] {
                Some(name) => {
                    c.insert(name.into(), Value::from(*v));
                }
                None => {
                    raw.insert((i + 26).to_string(), Value::from(*v));
                }
            }
        }
        if !raw.is_empty() {
            c.insert(EXT_RAW.into(), Value::Object(raw));
        }
        top.insert("customize".into(), Value::Object(c));

        let mut p = match spare {
            Some(Value::Object(m)) => m,
            _ => Map::new(),
        };
        for (slot, piece) in &self.pieces {
            let mut o = piece.unknown.clone();
            o.insert("item".into(), Value::from(piece.item));
            o.insert("set".into(), Value::from(piece.set));
            o.insert("variant".into(), Value::from(piece.variant));
            o.insert("dye".into(), Value::from(piece.dye));
            o.insert("dye2".into(), Value::from(piece.dye2));
            p.insert(slot.index_name().into(), Value::Object(o));
        }
        top.insert("pieces".into(), Value::Object(p));
        for (key, w) in [("main_hand", &self.main_hand), ("off_hand", &self.off_hand)] {
            if let Some(w) = w {
                let mut o = w.unknown.clone();
                o.insert("item".into(), Value::from(w.item));
                o.insert("set".into(), Value::from(w.set));
                o.insert("kind".into(), Value::from(w.kind));
                o.insert("variant".into(), Value::from(w.variant));
                o.insert("dye".into(), Value::from(w.dye));
                o.insert("dye2".into(), Value::from(w.dye2));
                top.insert(key.into(), Value::Object(o));
            }
        }
        let x = &self.extras;
        let mut e = x.unknown.clone();
        for (k, v) in [("hat_visible", x.hat_visible), ("weapon_visible", x.weapon_visible), ("visor_toggled", x.visor_toggled), ("viera_ears_visible", x.viera_ears_visible)] {
            if let Some(v) = v {
                e.insert(k.into(), Value::Bool(v));
            }
        }
        if !x.hidden_attributes.is_empty() {
            e.insert("hidden_attributes".into(), Value::Array(x.hidden_attributes.iter().map(|s| Value::from(s.as_str())).collect()));
        }
        if let Some(g) = x.glasses {
            let mut o = Map::new();
            o.insert("row".into(), Value::from(g.row));
            o.insert("set".into(), Value::from(g.set));
            o.insert("variant".into(), Value::from(g.variant));
            e.insert("glasses".into(), Value::Object(o));
        }
        if !e.is_empty() {
            top.insert(TOP_KNOWN_EXTRAS.into(), Value::Object(e));
        }
        let mut s = serde_json::to_string_pretty(&Value::Object(top)).unwrap_or_default();
        s.push('\n');
        s
    }

    // ---- conversions ----

    /// From a `.chara` description (item ids are not in the file: every `item` is 0). `name` is the library name.
    pub fn from_chara(c: &CharaFile, name: &str) -> Appearance {
        let mut a = Appearance { name: name.to_string(), customize: c.customize.clone(), direct_colors: c.direct_colors, ..Default::default() };
        for (slot, i) in &c.items {
            a.set_piece(*slot, Some(Piece { item: 0, set: i.base, variant: i.variant as u16, dye: i.dye, dye2: i.dye2, unknown: Map::new() }));
        }
        let weapon = |w: &CharaWeapon| Weapon { item: 0, set: w.set, kind: w.base, variant: w.variant, dye: w.dye, dye2: w.dye2, unknown: Map::new() };
        a.main_hand = c.main_hand.as_ref().filter(|w| !w.is_empty()).map(weapon);
        a.off_hand = c.off_hand.as_ref().filter(|w| !w.is_empty()).map(weapon);
        a.extras = Extras {
            hat_visible: c.extras.hat_visible,
            weapon_visible: c.extras.weapon_visible,
            visor_toggled: c.extras.visor_toggled,
            viera_ears_visible: c.extras.viera_ears_visible,
            hidden_attributes: c.extras.hidden_attributes.clone(),
            glasses: c.extras.glasses,
            unknown: Map::new(),
        };
        a
    }

    /// From a saved appearance of the game (`FFXIV_CHARA_NN.dat`): the customisation only, **no equipment** (the assembler draws the
    /// default pieces of an appearance without any). `name` is the library name.
    pub fn from_dat(d: &CharaDat, name: &str) -> Appearance {
        let mut c = d.to_chara();
        c.items.clear();
        Appearance::from_chara(&c, name)
    }

    /// From a design of the game plugin: the item table turns its item ids into models; the ids are kept in the pieces. An id the table
    /// cannot place is left out (the second value says which). `name` falls back to the design's own name.
    pub fn from_design(d: &Design, items: &ItemSheet, name: Option<&str>) -> (Appearance, Vec<String>) {
        let c = d.to_chara(items);
        let name = name.map(String::from).or_else(|| d.name.clone()).unwrap_or_default();
        let mut a = Appearance::from_chara(&c, &name);
        for (slot, it) in &d.items {
            let ItemRef::Row(id) = it.item else { continue };
            match slot.chara() {
                Some(cs) => {
                    if let Some((_, p)) = a.pieces.iter_mut().find(|(s, _)| *s == cs) {
                        p.item = id;
                    }
                }
                None => {
                    let w = if *slot == crate::glamourer::DesignSlot::MainHand { a.main_hand.as_mut() } else { a.off_hand.as_mut() };
                    if let Some(w) = w {
                        w.item = id;
                    }
                }
            }
        }
        (a, c.warnings)
    }

    /// The description the model assembler resolves (`chara_files::resolve_with`, with the default pieces: an empty body, hands, legs or
    /// feet slot shows the game's smallclothes).
    pub fn to_chara(&self) -> CharaFile {
        let mut f = CharaFile { nickname: (!self.name.is_empty()).then(|| self.name.clone()), customize: self.customize.clone(), direct_colors: self.direct_colors, ..Default::default() };
        for (slot, p) in &self.pieces {
            if !p.is_empty() {
                f.items.push((*slot, CharaItem { base: p.set, variant: p.variant as u8, dye: p.dye, dye2: p.dye2 }));
            }
        }
        let weapon = |w: &Weapon| CharaWeapon { set: w.set, base: w.kind, variant: w.variant, dye: w.dye, dye2: w.dye2 };
        f.main_hand = self.main_hand.as_ref().filter(|w| !w.is_empty()).map(weapon);
        f.off_hand = self.off_hand.as_ref().filter(|w| !w.is_empty()).map(weapon);
        f.extras = CharaExtras {
            glasses: self.extras.glasses,
            hat_visible: self.extras.hat_visible,
            visor_toggled: self.extras.visor_toggled,
            weapon_visible: self.extras.weapon_visible,
            viera_ears_visible: self.extras.viera_ears_visible,
            hidden_attributes: self.extras.hidden_attributes.clone(),
        };
        f
    }
}

fn field(o: &Map<String, Value>, name: &str) -> u64 {
    o.get(name).and_then(num).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Appearance {
        let mut a = Appearance::new("Test", 4, 8, 1);
        a.customize.hair = 12;
        a.customize.enable_highlights = true;
        a.customize.skintone = 185;
        a.set_piece(CharaSlot::Body, Some(Piece { item: 100, set: 42, variant: 3, dye: 7, dye2: 9, unknown: Map::new() }));
        a.set_piece(CharaSlot::Head, Some(Piece { item: 0, set: 5, variant: 1, ..Default::default() }));
        a.main_hand = Some(Weapon { item: 7, set: 202, kind: 1, variant: 5, dye: 3, dye2: 4, unknown: Map::new() });
        a.extras.hat_visible = Some(false);
        a
    }

    #[test]
    fn a_file_round_trips() {
        let a = sample();
        let text = a.to_text();
        let b = Appearance::parse(&text).unwrap();
        assert_eq!(a, b);
        assert_eq!(text, b.to_text());
        // slots stay in the order of the file format
        assert_eq!(b.pieces.iter().map(|(s, _)| *s).collect::<Vec<_>>(), vec![CharaSlot::Head, CharaSlot::Body]);
    }

    #[test]
    fn absent_fields_take_the_defaults() {
        let a = Appearance::parse(r#"{"format":"xivsim-appearance","customize":{"Race":3,"Tribe":6}}"#).unwrap();
        assert_eq!((a.customize.race, a.customize.tribe, a.customize.gender, a.customize.age, a.customize.height, a.customize.head), (3, 6, 0, 1, 50, 1));
        assert!(a.pieces.is_empty() && a.main_hand.is_none());
        assert_eq!(a.version, 1);
        // no tag at all: read, with a warning
        let (_, w) = Appearance::parse_with_warnings("{}").unwrap();
        assert!(w.iter().any(|x| x.contains("format")));
    }

    #[test]
    fn unknown_fields_survive_a_round_trip_at_every_level() {
        let text = r#"{
            "format":"xivsim-appearance","version":7,"name":"n","job":"MNK","future_top":{"a":[1,2]},
            "customize":{"Race":1,"Tribe":1,"FutureByte":9},
            "pieces":{"body":{"set":3,"variant":1,"future_piece":"x"},"tail_wings":{"set":1}},
            "main_hand":{"set":10,"kind":1,"variant":2,"future_weapon":true},
            "extras":{"hat_visible":true,"future_extra":1}
        }"#;
        let (a, w) = Appearance::parse_with_warnings(text).unwrap();
        assert_eq!(a.version, 7);
        assert!(w.iter().any(|x| x.contains("newer")));
        let out: Value = serde_json::from_str(&a.to_text()).unwrap();
        assert_eq!(out["future_top"]["a"][1], 2);
        assert_eq!(out["customize"]["FutureByte"], 9);
        assert_eq!(out["pieces"]["body"]["future_piece"], "x");
        assert_eq!(out["pieces"]["tail_wings"]["set"], 1);
        assert_eq!(out["main_hand"]["future_weapon"], true);
        assert_eq!(out["extras"]["future_extra"], 1);
        // the optional job field of the pack is read and written back
        assert_eq!(a.job_override(), Some("MNK"));
        assert_eq!(out["job"], "MNK");
        // the version of a newer file is never lowered
        assert_eq!(out["version"], 7);
        // and what this program knows is still read
        assert_eq!(a.piece(CharaSlot::Body).unwrap().set, 3);
        assert_eq!(a.extras.hat_visible, Some(true));
    }

    #[test]
    fn bad_files_are_errors_and_bad_fields_warnings() {
        assert!(Appearance::parse("not json").is_err());
        assert!(Appearance::parse("[1,2]").is_err());
        assert!(Appearance::parse(r#"{"format":"something-else"}"#).is_err());
        let (a, w) = Appearance::parse_with_warnings(r#"{"format":"xivsim-appearance","customize":{"Race":"x","Tribe":0},"pieces":{"body":5}}"#).unwrap();
        assert_eq!((a.customize.race, a.customize.tribe), (1, 1));
        assert!(w.len() >= 3, "{w:?}");
    }

    #[test]
    fn the_chara_description_matches_the_pieces() {
        let a = sample();
        let c = a.to_chara();
        assert_eq!(c.item(CharaSlot::Body).map(|i| (i.base, i.variant, i.dye, i.dye2)), Some((42, 3, 7, 9)));
        assert_eq!(c.main_hand.map(|w| (w.set, w.base, w.variant)), Some((202, 1, 5)));
        assert_eq!(c.extras.hat_visible, Some(false));
        assert_eq!(c.customize, a.customize);
        // and a description gives the appearance back (item ids are lost by nature)
        let back = Appearance::from_chara(&c, "Test");
        assert_eq!(back.customize, a.customize);
        assert_eq!(back.piece(CharaSlot::Body).map(|p| (p.set, p.variant, p.dye)), Some((42, 3, 7)));
        assert_eq!(back.piece(CharaSlot::Body).map(|p| p.item), Some(0));
    }

    #[test]
    fn a_dat_gives_a_naked_appearance() {
        let mut b = vec![0u8; crate::chara_dat::SIZE];
        b[0..4].copy_from_slice(&crate::chara_dat::SIGNATURE.to_le_bytes());
        b[0x10] = 8; // Viera
        b[0x11] = 1;
        b[0x14] = 16; // Veena
        b[0x17] = 128; // highlights on
        b[0x24] = 176; // lip colour, light page
        let d = CharaDat::parse(&b).unwrap();
        let a = Appearance::from_dat(&d, "from the game");
        assert_eq!((a.customize.race, a.customize.tribe, a.customize.gender), (8, 16, 1));
        assert!(a.customize.enable_highlights);
        assert_eq!(a.customize.lips_tone_fur_pattern, 176);
        assert!(a.pieces.is_empty() && a.main_hand.is_none() && a.off_hand.is_none());
        assert_eq!(a.name, "from the game");
    }

    #[test]
    fn a_file_written_before_the_8_0_bytes_reads_and_writes_back_identically() {
        // the text of an appearance with none of the new bytes is what this program wrote before they existed
        let text = sample().to_text();
        assert!(!text.contains("Eyelash") && !text.contains(EXT_RAW), "{text}");
        let a = Appearance::parse(&text).unwrap();
        assert_eq!(a.customize.ext, [0; EXT_LEN]);
        assert_eq!(a.to_text(), text);
        assert!(a.unrendered_settings_note().is_none());
    }

    #[test]
    fn the_8_0_bytes_round_trip_and_leave_the_old_keys_alone() {
        let mut a = sample();
        for i in [31, 32, 33, 34, 35, 47, 48, 49, 50, 51, 52, 53, 26, 40, 55] {
            a.customize.set_byte(i, i as u8 + 100);
        }
        let text = a.to_text();
        let b = Appearance::parse(&text).unwrap();
        assert_eq!(a, b);
        assert_eq!(b.to_text(), text);
        let v: Value = serde_json::from_str(&text).unwrap();
        let c = &v["customize"];
        assert_eq!((c["EyelashColor"].as_u64(), c["LipContourX"].as_u64(), c["FacePaintOpacity3"].as_u64()), (Some(131), None, Some(153)));
        assert_eq!((c[EXT_RAW]["26"].as_u64(), c[EXT_RAW]["40"].as_u64(), c[EXT_RAW]["55"].as_u64()), (Some(126), Some(140), Some(155)));
        // the 26 old keys keep their values, so a program that does not know the new ones reads the same appearance and,
        // keeping the unknown keys of the object (the rule of this format), writes them back
        let old_only = sample().to_text();
        let o: Value = serde_json::from_str(&old_only).unwrap();
        for name in BYTE_NAMES {
            assert_eq!(c[name], o["customize"][name], "{name}");
        }
        let mut as_older = Map::new();
        for (k, val) in c.as_object().unwrap() {
            if !BYTE_NAMES.contains(&k.as_str()) {
                as_older.insert(k.clone(), val.clone());
            }
        }
        assert_eq!(as_older.len(), 13, "twelve named bytes and the raw object");
        let note = a.unrendered_settings_note().unwrap();
        assert!(note.contains("EyelashColor=131") && note.contains("byte26=126"), "{note}");
    }

    #[test]
    fn a_version_9_dat_keeps_its_extra_bytes_into_the_appearance() {
        let mut b = vec![0u8; crate::chara_dat::SIZE_V9];
        b[0..4].copy_from_slice(&crate::chara_dat::SIGNATURE.to_le_bytes());
        b[4..8].copy_from_slice(&9u32.to_le_bytes());
        b[0x10] = 4;
        b[0x14] = 7;
        b[0x2A + 5] = 200; // byte 31
        b[0x2A + 29] = 9; // byte 55
        let ck = crate::chara_dat::checksum(&b[0x10..]);
        b[8..12].copy_from_slice(&ck.to_le_bytes());
        let d = CharaDat::parse(&b).unwrap();
        let a = Appearance::from_dat(&d, "v9");
        assert_eq!((a.customize.byte(31), a.customize.byte(55)), (200, 9));
        let back = Appearance::parse(&a.to_text()).unwrap();
        assert_eq!(back.customize, a.customize);
        assert_eq!(a.to_chara().customize.ext, a.customize.ext);
    }

    #[test]
    fn customize_bytes_round_trip_in_game_order() {
        let mut c = CharaCustomize::default();
        for i in 0..26 {
            c.set_byte(i, i as u8 + 1);
        }
        let b = c.to_bytes();
        assert_eq!(b[5], 6);
        assert_eq!(b[7], 0x80, "the highlights switch is the game's 0x80 byte");
        assert_eq!(b[25], 26);
        assert_eq!(CharaCustomize::from_bytes(&b), c);
        assert_eq!(c.byte(99), 0);
    }
}
