//! What a character can wear and how it can be dyed, read from the game's item table (docs/tech/chara-import.md section 10).
//!
//! Every row of the `Item` sheet that is worn on a body slot, an accessory slot or held in a hand, has a name and a model, is listed:
//! **nothing is filtered by how the game obtains it** (the player unlocks everything). Names come in the four languages the world client
//! ships (Japanese, English, German, French); a language whose files are not installed is filled with the English name and reported in
//! [`Wardrobe::languages`]. The dyes are the rows of the `Stain` sheet.
//!
//! [`Wardrobe::load`] reads the item sheet once per language and builds the lists (the time is measured in the doc); it is meant to be run
//! on a worker, once, the first time the equipment screen opens. Filtering by text is then a scan of a few thousand names per slot.

use crate::appearance::{Piece, Weapon};
use crate::chara::CharaSlot;
use crate::excel::Language;
use crate::items::{ItemModel, ItemSheet, ItemSlot};
use crate::source::GameSource;
use crate::stain::StainSheet;
use crate::Result;

pub mod presets;

/// The four languages of the names, in the order of [`GearItem::names`] and [`Dye::names`].
pub const NAME_LANGUAGES: [Language; 4] = [Language::Japanese, Language::English, Language::German, Language::French];

/// Where an item goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GearSlot {
    /// a worn piece (armour or accessory)
    Piece(CharaSlot),
    MainHand,
    OffHand,
}

impl GearSlot {
    pub const ALL: [GearSlot; 12] = [
        GearSlot::Piece(CharaSlot::Head),
        GearSlot::Piece(CharaSlot::Body),
        GearSlot::Piece(CharaSlot::Hands),
        GearSlot::Piece(CharaSlot::Legs),
        GearSlot::Piece(CharaSlot::Feet),
        GearSlot::Piece(CharaSlot::Ears),
        GearSlot::Piece(CharaSlot::Neck),
        GearSlot::Piece(CharaSlot::Wrists),
        GearSlot::Piece(CharaSlot::LeftRing),
        GearSlot::Piece(CharaSlot::RightRing),
        GearSlot::MainHand,
        GearSlot::OffHand,
    ];

    fn index(self) -> usize {
        GearSlot::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    fn of_item(s: ItemSlot) -> &'static [GearSlot] {
        match s {
            ItemSlot::Head => &[GearSlot::Piece(CharaSlot::Head)],
            ItemSlot::Body => &[GearSlot::Piece(CharaSlot::Body)],
            ItemSlot::Hands => &[GearSlot::Piece(CharaSlot::Hands)],
            ItemSlot::Legs => &[GearSlot::Piece(CharaSlot::Legs)],
            ItemSlot::Feet => &[GearSlot::Piece(CharaSlot::Feet)],
            ItemSlot::Ears => &[GearSlot::Piece(CharaSlot::Ears)],
            ItemSlot::Neck => &[GearSlot::Piece(CharaSlot::Neck)],
            ItemSlot::Wrists => &[GearSlot::Piece(CharaSlot::Wrists)],
            // a ring goes on either hand
            ItemSlot::FingerR | ItemSlot::FingerL => &[GearSlot::Piece(CharaSlot::LeftRing), GearSlot::Piece(CharaSlot::RightRing)],
            ItemSlot::MainHand => &[GearSlot::MainHand],
            ItemSlot::OffHand => &[GearSlot::OffHand],
            // the belt is not drawn by the game any more and the soul crystal is not a model
            ItemSlot::Waist | ItemSlot::SoulCrystal => &[],
        }
    }
}

/// One item the character can wear or hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GearItem {
    /// row of the `Item` sheet
    pub id: u32,
    /// the name in [`NAME_LANGUAGES`] order
    pub names: [String; 4],
    /// the model the item gives its slot (armour: `set`, `variant`; weapon: `set`, `weapon_type`, `variant`)
    pub model: ItemModel,
    /// main-hand items: the model of the other hand (a two-handed firearm's second model), when it has one
    pub other_hand: Option<ItemModel>,
    pub two_handed: bool,
}

impl GearItem {
    /// The name in a language (English when the language is not one of the four).
    pub fn name(&self, language: Language) -> &str {
        let i = NAME_LANGUAGES.iter().position(|l| *l == language).unwrap_or(1);
        &self.names[i]
    }

    /// The worn piece this item makes (for the armour and accessory slots).
    pub fn piece(&self, dye: u8, dye2: u8) -> Piece {
        Piece { item: self.id, set: self.model.set, variant: self.model.variant, dye, dye2, unknown: Default::default() }
    }

    /// The weapon this item makes in the hand it is chosen for. Chosen for the main hand, a two-handed item with a second model also
    /// returns the other hand's weapon (the player's usual state for it).
    pub fn weapons(&self, slot: GearSlot, dye: u8, dye2: u8) -> (Weapon, Option<Weapon>) {
        let mk = |m: ItemModel| Weapon { item: self.id, set: m.set, kind: m.weapon_type, variant: m.variant, dye, dye2, unknown: Default::default() };
        let hand = mk(self.model);
        let other = if slot == GearSlot::MainHand { self.other_hand.map(mk) } else { None };
        (hand, other)
    }
}

/// One dye of the `Stain` sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dye {
    /// the value stored in a piece (1..=255; 0 = no dye)
    pub id: u8,
    pub names: [String; 4],
    /// the colour as the sheet stores it, 8-bit sRGB
    pub color: [u8; 3],
    /// the shade group of the game's dye picker
    pub shade: u8,
    pub sub_order: u8,
    pub metallic: bool,
}

impl Dye {
    pub fn name(&self, language: Language) -> &str {
        let i = NAME_LANGUAGES.iter().position(|l| *l == language).unwrap_or(1);
        &self.names[i]
    }
}

/// Items by slot and the dyes.
pub struct Wardrobe {
    items: Vec<GearItem>,
    /// per slot (order of [`GearSlot::ALL`]): indexes into `items`, by id
    slots: Vec<Vec<u32>>,
    dyes: Vec<Dye>,
    languages: [bool; 4],
}

fn lower(s: &str) -> String {
    s.to_lowercase()
}

impl Wardrobe {
    /// Reads the item and dye sheets. Fails only when the English item sheet or the layout check of it fails.
    pub fn load(source: &dyn GameSource) -> Result<Wardrobe> {
        let sheets: Vec<ItemSheet> = NAME_LANGUAGES.iter().map(|l| ItemSheet::load(source, *l)).collect::<Result<_>>()?;
        let languages = [0, 1, 2, 3].map(|i| sheets[i].language() == NAME_LANGUAGES[i]);
        let base = &sheets[1];
        let mut items: Vec<GearItem> = Vec::new();
        let mut slots: Vec<Vec<u32>> = vec![Vec::new(); GearSlot::ALL.len()];
        for id in base.ids() {
            let Some(info) = base.get(id) else { continue };
            let Some(item_slot) = info.slot else { continue };
            let targets = GearSlot::of_item(item_slot);
            if targets.is_empty() || info.name.trim().is_empty() {
                continue;
            }
            let (model, other_hand) = match item_slot {
                ItemSlot::MainHand => (info.main_hand_model(), info.off_hand_model()),
                ItemSlot::OffHand => (info.off_hand_model().unwrap_or_default(), None),
                _ => (info.armour_model(), None),
            };
            let has_model = if matches!(item_slot, ItemSlot::MainHand | ItemSlot::OffHand) { model.set != 0 } else { model.set != 0 || model.variant != 0 };
            if !has_model {
                continue;
            }
            let mut names: [String; 4] = Default::default();
            for (i, s) in sheets.iter().enumerate() {
                names[i] = if languages[i] { s.name(id).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| info.name.clone()) } else { info.name.clone() };
            }
            let n = items.len() as u32;
            items.push(GearItem { id, names, model, other_hand, two_handed: info.two_handed });
            for t in targets {
                slots[t.index()].push(n);
            }
        }
        // dyes
        let stains: Vec<StainSheet> = NAME_LANGUAGES.iter().map(|l| StainSheet::load(source, *l)).collect::<Result<_>>()?;
        let mut dyes = Vec::new();
        for id in stains[1].ids().filter(|i| (1..=255).contains(i)) {
            let Some(s) = stains[1].get(id as u8) else { continue };
            if s.name.is_empty() {
                continue;
            }
            let mut names: [String; 4] = Default::default();
            for (i, st) in stains.iter().enumerate() {
                names[i] = st.name(id as u8).filter(|n| !n.is_empty() && languages[i]).unwrap_or_else(|| s.name.clone());
            }
            dyes.push(Dye { id: s.id, names, color: s.color, shade: s.shade, sub_order: s.sub_order, metallic: s.metallic });
        }
        dyes.sort_by_key(|d| (d.shade, d.sub_order, d.id));
        Ok(Wardrobe { items, slots, dyes, languages })
    }

    /// Which of [`NAME_LANGUAGES`] have their own texts installed (the others show the English name).
    pub fn languages(&self) -> [bool; 4] {
        self.languages
    }

    /// Number of distinct items.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Every item of a slot, by id.
    pub fn items(&self, slot: GearSlot) -> impl Iterator<Item = &GearItem> + '_ {
        self.slots[slot.index()].iter().map(|i| &self.items[*i as usize])
    }

    /// Number of items of a slot.
    pub fn count(&self, slot: GearSlot) -> usize {
        self.slots[slot.index()].len()
    }

    /// The items of a slot whose name contains `text` (case ignored) in `language`; with `any_language` the four names are searched.
    /// An empty text lists them all.
    pub fn find(&self, slot: GearSlot, text: &str, language: Language, any_language: bool) -> Vec<&GearItem> {
        let t = lower(text.trim());
        let li = NAME_LANGUAGES.iter().position(|l| *l == language).unwrap_or(1);
        self.items(slot)
            .filter(|i| t.is_empty() || if any_language { i.names.iter().any(|n| lower(n).contains(&t)) } else { lower(&i.names[li]).contains(&t) })
            .collect()
    }

    /// The item with this row id.
    pub fn get(&self, id: u32) -> Option<&GearItem> {
        self.items.binary_search_by_key(&id, |i| i.id).ok().map(|i| &self.items[i])
    }

    /// The items of a slot that give this model (what an item-less source such as a `.chara` file wears).
    pub fn by_model(&self, slot: GearSlot, set: u16, variant: u16) -> Vec<&GearItem> {
        self.items(slot).filter(|i| i.model.set == set && i.model.variant == variant).collect()
    }

    /// The dyes, ordered as the game's picker orders them (shade group, then place in the group).
    pub fn dyes(&self) -> &[Dye] {
        &self.dyes
    }

    pub fn dye(&self, id: u8) -> Option<&Dye> {
        self.dyes.iter().find(|d| d.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_choose_their_pieces_and_weapons() {
        let gun = GearItem {
            id: 47061,
            names: ["g".into(), "Gun".into(), "G".into(), "Pistolet".into()],
            model: ItemModel { set: 2027, weapon_type: 5, variant: 2 },
            other_hand: Some(ItemModel { set: 2099, weapon_type: 1, variant: 1 }),
            two_handed: true,
        };
        let (main, off) = gun.weapons(GearSlot::MainHand, 3, 4);
        assert_eq!((main.item, main.set, main.kind, main.variant, main.dye, main.dye2), (47061, 2027, 5, 2, 3, 4));
        assert_eq!(off.map(|w| (w.set, w.kind, w.variant)), Some((2099, 1, 1)));
        assert!(gun.weapons(GearSlot::OffHand, 0, 0).1.is_none());
        assert_eq!(gun.name(Language::French), "Pistolet");
        assert_eq!(gun.name(Language::Korean), "Gun");
        let body = GearItem { id: 9, names: Default::default(), model: ItemModel { set: 15, weapon_type: 0, variant: 156 }, other_hand: None, two_handed: false };
        let p = body.piece(7, 8);
        assert_eq!((p.item, p.set, p.variant, p.dye, p.dye2), (9, 15, 156, 7, 8));
    }

    #[test]
    fn rings_go_on_both_hands_and_nothing_else_is_shared() {
        assert_eq!(GearSlot::of_item(ItemSlot::FingerR).len(), 2);
        assert_eq!(GearSlot::of_item(ItemSlot::FingerL), GearSlot::of_item(ItemSlot::FingerR));
        assert!(GearSlot::of_item(ItemSlot::Waist).is_empty());
        for s in GearSlot::ALL {
            assert_eq!(GearSlot::ALL[s.index()], s);
        }
    }
}
