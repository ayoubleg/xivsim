//! An [`Appearance`] written as a design of the game plugin Glamourer (the shared text of [`crate::glamourer`]), and the lookup of the item
//! rows that give a worn model: a design holds **item ids**, an appearance holds **models**.
//!
//! This is a writer of this crate's own: the reader of the same text is [`crate::glamourer::Design`], and what is written here is checked
//! only by reading it back there (docs/tech/chara-import.md, section "Replay": what the real plugin needs and this crate cannot test).
//!
//! The text is `base64( 0x06 + gzip( JSON ) )`, the JSON being the `FileVersion` 1 document of a shared design: `Customize.<option>
//! {Value}`, `Equipment.<slot> {ItemId, Apply, ApplyStain, ApplyCrest, Stain, Stain2}`, `Equipment.Hat|Visor|Weapon`, `Bonus.Glasses`: the keys
//! of a design the plugin itself wrote (key names only were compared). The gzip stream is built from a deflate stream by `miniz_oxide` and
//! the usual header and trailer (CRC-32, size).

use std::collections::HashMap;

use serde_json::{json, Map, Value};

use crate::appearance::{Appearance, Weapon};
use crate::chara::CharaSlot;
use crate::glamourer::WRITE_VERSION;
use crate::items::{ItemInfo, ItemModel, ItemSheet, ItemSlot};

/// `(name, byte, mask)` of each option of the `Customize` object (the plugin's `CustomizeIndex`; the same table as the reader's).
const OPTIONS: [(&str, usize, u8); 36] = [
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
];

/// The plugin's name of an armour slot.
fn slot_name(s: CharaSlot) -> &'static str {
    match s {
        CharaSlot::Head => "Head",
        CharaSlot::Body => "Body",
        CharaSlot::Hands => "Hands",
        CharaSlot::Legs => "Legs",
        CharaSlot::Feet => "Feet",
        CharaSlot::Ears => "Ears",
        CharaSlot::Neck => "Neck",
        CharaSlot::Wrists => "Wrists",
        CharaSlot::RightRing => "RFinger",
        CharaSlot::LeftRing => "LFinger",
    }
}

fn item_slot_of(s: CharaSlot) -> ItemSlot {
    match s {
        CharaSlot::Head => ItemSlot::Head,
        CharaSlot::Body => ItemSlot::Body,
        CharaSlot::Hands => ItemSlot::Hands,
        CharaSlot::Legs => ItemSlot::Legs,
        CharaSlot::Feet => ItemSlot::Feet,
        CharaSlot::Ears => ItemSlot::Ears,
        CharaSlot::Neck => ItemSlot::Neck,
        CharaSlot::Wrists => ItemSlot::Wrists,
        CharaSlot::RightRing | CharaSlot::LeftRing => ItemSlot::FingerR,
    }
}

/// The item rows found for one model: the first by id is the one a design takes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemMatch {
    /// every row with this model in this slot, by increasing id (rows without a name last)
    pub candidates: Vec<u32>,
}

impl ItemMatch {
    pub fn chosen(&self) -> Option<u32> {
        self.candidates.first().copied()
    }
    /// More than one row has the model.
    pub fn ambiguous(&self) -> bool {
        self.candidates.len() > 1
    }
}

type ArmourKey = (ItemSlot, u16, u16);
type WeaponKey = (u16, u16, u16);

/// The item table seen by model.
#[derive(Default)]
pub struct ItemIndex {
    armour: HashMap<ArmourKey, Vec<u32>>,
    main_hand: HashMap<WeaponKey, Vec<u32>>,
    /// items of the off-hand slot, by their own model
    off_hand: HashMap<WeaponKey, Vec<u32>>,
    /// main-hand items, by their secondary model (the off hand of a firearm or a pair of tools comes with the main hand)
    off_of_main: HashMap<WeaponKey, Vec<u32>>,
}

fn key_of(m: ItemModel) -> WeaponKey {
    (m.set, m.weapon_type, m.variant)
}

impl ItemIndex {
    /// Reads every row of the sheet.
    pub fn build(sheet: &ItemSheet) -> ItemIndex {
        let mut idx = ItemIndex::default();
        let mut named: Vec<(u32, bool, ItemInfo)> = sheet.ids().filter_map(|id| sheet.get(id)).map(|i| (i.id, !i.name.is_empty(), i)).collect();
        named.sort_by_key(|(id, has, _)| (!*has, *id));
        for (id, _, i) in named {
            match i.slot {
                Some(ItemSlot::MainHand) => {
                    if i.model_main != 0 {
                        idx.main_hand.entry(key_of(i.main_hand_model())).or_default().push(id);
                    }
                    if let Some(m) = i.off_hand_model() {
                        idx.off_of_main.entry(key_of(m)).or_default().push(id);
                    }
                }
                Some(ItemSlot::OffHand) => {
                    if let Some(m) = i.off_hand_model() {
                        idx.off_hand.entry(key_of(m)).or_default().push(id);
                    }
                }
                Some(s @ (ItemSlot::Head | ItemSlot::Body | ItemSlot::Hands | ItemSlot::Legs | ItemSlot::Feet | ItemSlot::Ears | ItemSlot::Neck | ItemSlot::Wrists | ItemSlot::FingerR | ItemSlot::FingerL)) => {
                    let s = if s == ItemSlot::FingerL { ItemSlot::FingerR } else { s };
                    let m = i.armour_model();
                    if m.set != 0 || m.variant != 0 {
                        idx.armour.entry((s, m.set, m.variant)).or_default().push(id);
                    }
                }
                _ => {}
            }
        }
        idx
    }

    /// The rows that give an armour or accessory slot this model.
    pub fn piece(&self, slot: CharaSlot, set: u16, variant: u16) -> ItemMatch {
        ItemMatch { candidates: self.armour.get(&(item_slot_of(slot), set, variant)).cloned().unwrap_or_default() }
    }

    pub fn main_hand(&self, w: &Weapon) -> ItemMatch {
        ItemMatch { candidates: self.main_hand.get(&(w.set, w.kind, w.variant)).cloned().unwrap_or_default() }
    }

    /// Off-hand items with this model; when there are none, the main-hand items that carry it as their secondary model (`from_main` = true).
    pub fn off_hand(&self, w: &Weapon) -> (ItemMatch, bool) {
        let k = (w.set, w.kind, w.variant);
        match self.off_hand.get(&k) {
            Some(v) => (ItemMatch { candidates: v.clone() }, false),
            None => (ItemMatch { candidates: self.off_of_main.get(&k).cloned().unwrap_or_default() }, true),
        }
    }
}

/// What the lookup found for each worn model of an appearance (for a report).
#[derive(Clone, Debug, Default)]
pub struct Resolution {
    /// `Head`, `Body`, ..., `MainHand`, `OffHand`
    pub slot: &'static str,
    pub set: u16,
    pub variant: u16,
    pub found: ItemMatch,
    /// the off hand has no row of its own: its model is the secondary model of main-hand rows
    pub from_main: bool,
}

/// Puts into every piece and weapon of `a` the id of the first item row that has its model, and says what was found.
pub fn resolve_items(a: &mut Appearance, idx: &ItemIndex) -> Vec<Resolution> {
    let mut out = Vec::new();
    for (slot, p) in a.pieces.iter_mut() {
        let found = idx.piece(*slot, p.set, p.variant);
        if let Some(id) = found.chosen() {
            p.item = id;
        }
        out.push(Resolution { slot: slot_name(*slot), set: p.set, variant: p.variant, found, from_main: false });
    }
    if let Some(w) = a.main_hand.as_mut() {
        let found = idx.main_hand(w);
        if let Some(id) = found.chosen() {
            w.item = id;
        }
        out.push(Resolution { slot: "MainHand", set: w.set, variant: w.variant, found, from_main: false });
    }
    if let Some(w) = a.off_hand.as_mut() {
        let (found, from_main) = idx.off_hand(w);
        // the plugin writes, for the off hand of a firearm, the first row (by id) among the main-hand rows that share its model: checked on a
        // design of a firearm user (docs/tech/chara-import.md, section "Replay")
        if let Some(id) = found.chosen() {
            w.item = id;
        }
        out.push(Resolution { slot: "OffHand", set: w.set, variant: w.variant, found, from_main });
    }
    out
}

fn equipment_entry(item: u32, dye: u8, dye2: u8) -> Value {
    json!({"ItemId": item, "Apply": true, "ApplyStain": true, "ApplyCrest": false, "Stain": dye, "Stain2": dye2})
}

/// The design document (JSON). A piece or weapon whose `item` is 0 (no row found; see [`resolve_items`]) is left out.
pub fn design_json(a: &Appearance, name: &str) -> String {
    let bytes = a.customize.to_bytes();
    let mut customize = Map::new();
    for (n, i, mask) in OPTIONS {
        customize.insert(n.into(), json!({"Value": bytes[i] & mask}));
    }
    let mut eq = Map::new();
    if let Some(w) = a.main_hand.as_ref().filter(|w| w.item != 0) {
        eq.insert("MainHand".into(), equipment_entry(w.item, w.dye, w.dye2));
    }
    if let Some(w) = a.off_hand.as_ref().filter(|w| w.item != 0) {
        eq.insert("OffHand".into(), equipment_entry(w.item, w.dye, w.dye2));
    }
    for (slot, p) in a.pieces.iter().filter(|(_, p)| p.item != 0) {
        eq.insert(slot_name(*slot).into(), equipment_entry(p.item, p.dye, p.dye2));
    }
    eq.insert("Hat".into(), json!({"Show": a.extras.hat_visible.unwrap_or(true), "Apply": a.extras.hat_visible.is_some()}));
    eq.insert("Visor".into(), json!({"IsToggled": a.extras.visor_toggled.unwrap_or(false), "Apply": a.extras.visor_toggled.is_some()}));
    eq.insert("Weapon".into(), json!({"Show": a.extras.weapon_visible.unwrap_or(true), "Apply": a.extras.weapon_visible.is_some()}));
    let doc = json!({
        "FileVersion": 1,
        "Name": name,
        "Customize": Value::Object(customize),
        "Equipment": Value::Object(eq),
        "Bonus": {"Glasses": {"BonusId": 0, "Apply": false}},
    });
    doc.to_string()
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

/// A complete gzip stream (RFC 1952) of `data`.
pub fn gzip(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
    out.extend(miniz_oxide::deflate::compress_to_vec(data, 6));
    out.extend_from_slice(&crc32(data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

/// Standard base64 with padding.
pub fn base64_encode(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(bytes.len().div_ceil(3) * 4);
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

/// The shared text of the design: base64 of the version byte then the gzip stream of [`design_json`].
pub fn design_text(a: &Appearance, name: &str) -> String {
    let mut raw = vec![WRITE_VERSION];
    raw.extend(gzip(design_json(a, name).as_bytes()));
    base64_encode(&raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearance::Piece;
    use crate::glamourer::{Design, ItemRef};

    fn sample() -> Appearance {
        let mut a = Appearance::new("x", 4, 8, 1);
        a.customize.hair = 132;
        a.customize.enable_highlights = true;
        a.customize.facial_features = 0x21;
        a.customize.eyes = 0x82;
        a.customize.mouth = 0x83;
        a.customize.skintone = 185;
        a.customize.face_paint = 0x83;
        a.set_piece(CharaSlot::Head, Some(Piece { item: 22997, set: 6070, variant: 1, dye: 33, dye2: 37, ..Default::default() }));
        a.set_piece(CharaSlot::Body, Some(Piece { item: 0, set: 99, variant: 1, ..Default::default() }));
        a.set_piece(CharaSlot::LeftRing, Some(Piece { item: 9295, set: 53, variant: 1, ..Default::default() }));
        a.main_hand = Some(Weapon { item: 47061, set: 2027, kind: 5, variant: 2, dye: 3, dye2: 4, ..Default::default() });
        a
    }

    #[test]
    fn the_text_is_read_back_by_the_designs_reader_with_the_same_bytes_and_items() {
        let a = sample();
        let text = design_text(&a, "Test design");
        let d = Design::parse_text(&text).unwrap();
        assert_eq!((d.text_version, d.file_version, d.name.as_deref()), (Some(6), Some(1), Some("Test design")));
        assert_eq!(d.customize, a.customize.to_bytes());
        assert!(d.warnings.is_empty(), "{:?}", d.warnings);
        let item = |slot: &str| d.items.iter().find(|(s, _)| s.field() == slot).map(|(_, i)| *i);
        let head = item("Head").unwrap();
        assert_eq!((head.item, head.stain, head.stain2), (ItemRef::Row(22997), 33, 37));
        assert_eq!(item("LFinger").unwrap().item, ItemRef::Row(9295));
        let w = item("MainHand").unwrap();
        assert_eq!((w.item, w.stain, w.stain2), (ItemRef::Row(47061), 3, 4));
        // the body has no item row: left out, not written as item 0
        assert!(item("Body").is_none());
    }

    #[test]
    fn gzip_and_base64_follow_the_standards() {
        // the CRC-32 check value of the standard and the base64 vectors of RFC 4648
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"f"), "Zg==");
        let g = gzip(b"hello hello hello hello");
        assert_eq!(&g[..3], &[0x1f, 0x8b, 8]);
        assert_eq!(u32::from_le_bytes(g[g.len() - 4..].try_into().unwrap()), 23);
    }

    #[test]
    fn the_index_takes_the_first_row_by_id_and_keeps_the_others() {
        let mut idx = ItemIndex::default();
        idx.armour.insert((ItemSlot::Head, 5, 1), vec![10, 30]);
        idx.armour.insert((ItemSlot::FingerR, 53, 1), vec![9295]);
        let m = idx.piece(CharaSlot::Head, 5, 1);
        assert_eq!((m.chosen(), m.ambiguous()), (Some(10), true));
        assert_eq!(idx.piece(CharaSlot::LeftRing, 53, 1).chosen(), Some(9295));
        assert!(idx.piece(CharaSlot::Feet, 5, 1).chosen().is_none());
        let mut a = Appearance::new("x", 1, 1, 0);
        a.set_piece(CharaSlot::Head, Some(Piece { set: 5, variant: 1, ..Default::default() }));
        a.off_hand = Some(Weapon { set: 2099, kind: 1, variant: 1, ..Default::default() });
        idx.off_of_main.insert((2099, 1, 1), vec![7]);
        let r = resolve_items(&mut a, &idx);
        assert_eq!(a.piece(CharaSlot::Head).unwrap().item, 10);
        assert_eq!(r.len(), 2);
        // the off hand of a firearm comes with a main-hand row: that row's id is the one written
        assert!(r[1].from_main && a.off_hand.as_ref().unwrap().item == 7);
    }
}
