//! `chara/xls/equipmentparameter/equipmentparameter.eqp`: one 64-bit entry per equipment set, whose bits say which parts of
//! the body model (and of the neighbouring pieces) the set covers, and the rule that turns the worn sets into the list of
//! `atr_*` seams left undrawn (docs/tech/render-models.md "Humains").
//!
//! Sources (both MIT, read for the rule and the bit layout; the code here is written anew): the `character` module of the
//! public XIViewer project (`viewer/src/character/gating.rs`, `Worn::covers` and the hair rule) and the `ironworks` fork
//! it uses (`file/eqp.rs`: entry layout, reaches). File layout checked on the bytes of the game file in `tests/models.rs`
//! (`eqp_layout_on_the_game_file`): an 8-byte control word (also entry 0 of the first block), blocks of 160 entries of 8
//! bytes stored one after the other for the set bits of the control word only (bit `i` = block `i` present, so the stored
//! block of block `i` is the number of lower set bits); an absent block, or a set past the file, reads as `DEFAULT`.

use crate::{FormatError, Result};
use std::collections::BTreeSet;

const F: &str = "eqp";
const BLOCK_ENTRIES: usize = 160;
/// The entry of a set the file does not store (value of the `ironworks` fork's tests).
pub const DEFAULT: u64 = 0x3fe00070603f00;

pub struct EqpFile {
    control: u64,
    data: Vec<u8>,
}

impl EqpFile {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 8 {
            return Err(FormatError::invalid(F, format!("{} bytes", bytes.len())));
        }
        let control = u64::from_le_bytes(bytes[..8].try_into().unwrap());
        let blocks = control.count_ones() as usize;
        if bytes.len() != blocks * BLOCK_ENTRIES * 8 {
            return Err(FormatError::invalid(F, format!("{} bytes, {blocks} blocks of {} bytes expected", bytes.len(), BLOCK_ENTRIES * 8)));
        }
        Ok(Self { control, data: bytes.to_vec() })
    }

    /// The entry of an equipment set (set 0 is the control word, not a set: it reads set 1, as the reference does).
    pub fn set(&self, id: u32) -> SetBits {
        let id = if id == 0 { 1 } else { id as usize };
        let block = id / BLOCK_ENTRIES;
        if block >= 64 || self.control >> block & 1 == 0 {
            return SetBits(DEFAULT);
        }
        let stored = (self.control & ((1u64 << block) - 1)).count_ones() as usize;
        let at = (stored * BLOCK_ENTRIES + id % BLOCK_ENTRIES) * 8;
        match self.data.get(at..at + 8) {
            Some(b) => SetBits(u64::from_le_bytes(b.try_into().unwrap())),
            None => SetBits(DEFAULT),
        }
    }
}

/// One entry. Slots are consecutive bit ranges: body 0..16, legs 16..24, hands 24..32, feet 32..40, head 40..64.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetBits(pub u64);

impl SetBits {
    fn bit(self, i: u32) -> bool {
        self.0 >> i & 1 != 0
    }
    pub fn body_enabled(self) -> bool {
        self.bit(0)
    }
    pub fn hide_waist(self) -> bool {
        self.bit(1)
    }
    pub fn hide_thighs(self) -> bool {
        self.bit(2)
    }
    pub fn hide_gorget(self) -> bool {
        self.bit(7)
    }
    /// How far a body piece's sleeves reach over the hands: bit 3 (`hide_gloves_small`) + 2 x bit 4 (`hide_glove_cuffs`).
    pub fn sleeve_reach(self) -> u8 {
        self.bit(3) as u8 | (self.bit(4) as u8) << 1
    }
    pub fn legs_enabled(self) -> bool {
        self.bit(16)
    }
    pub fn hide_knee_pads(self) -> bool {
        self.bit(17)
    }
    /// Bit 18 (`hide_boots_small`) + 2 x bit 19 (`hide_boots_medium`).
    pub fn hem_reach(self) -> u8 {
        self.bit(18) as u8 | (self.bit(19) as u8) << 1
    }
    pub fn hands_enabled(self) -> bool {
        self.bit(24)
    }
    pub fn hide_elbow(self) -> bool {
        self.bit(25)
    }
    pub fn hide_forearm(self) -> bool {
        self.bit(26)
    }
    /// Bit 27 (`over_sleeve`).
    pub fn cuff_reach(self) -> u8 {
        self.bit(27) as u8
    }
    pub fn feet_enabled(self) -> bool {
        self.bit(32)
    }
    pub fn hide_knee(self) -> bool {
        self.bit(33)
    }
    pub fn hide_calf(self) -> bool {
        self.bit(34)
    }
    /// Bit 35 (`hide_ankle`).
    pub fn shaft_reach(self) -> u8 {
        self.bit(35) as u8
    }
    pub fn head_enabled(self) -> bool {
        self.bit(40)
    }
    pub fn hide_scalp(self) -> bool {
        self.bit(41)
    }
    pub fn hide_hair(self) -> bool {
        self.bit(42)
    }
    pub fn show_hair_override(self) -> bool {
        self.bit(43)
    }
    pub fn hide_neck(self) -> bool {
        self.bit(44)
    }
    pub fn show_on_hrothgar(self) -> bool {
        self.bit(56)
    }
    pub fn show_on_viera(self) -> bool {
        self.bit(57)
    }
}

/// What the worn head piece does to the hair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HairRule {
    Shown,
    /// the hair model is not drawn
    Hidden,
    /// these hair seams are not drawn
    Trimmed(Vec<&'static str>),
}

/// The head piece's effect on the hair. `race` is the `BNpcCustomize.Race` / `Race` sheet row (4 Miqo'te, 7 Hrothgar, 8 Viera).
pub fn hair_rule(head: SetBits, race: u8) -> HairRule {
    if !head.head_enabled() || (race == 7 && !head.show_on_hrothgar()) || (race == 8 && !head.show_on_viera()) {
        return HairRule::Shown;
    }
    let kind = head.hide_scalp() as u8 | (head.hide_hair() as u8) << 1 | (head.show_hair_override() as u8) << 2;
    match (kind, race) {
        (1, _) => HairRule::Trimmed(vec!["atr_kam"]),
        (2 | 4, 4) => HairRule::Trimmed(vec!["atr_kam", "atr_sta"]),
        (2 | 4 | 3, _) => HairRule::Hidden,
        (5, 7 | 8) => HairRule::Shown,
        (5, _) => HairRule::Trimmed(vec!["atr_kam"]),
        (6, _) => HairRule::Trimmed(vec!["atr_kam", "atr_bak"]),
        _ => HairRule::Shown,
    }
}

/// The sets worn on each slot (`None` or set 0 = nothing worn).
#[derive(Clone, Copy, Debug, Default)]
pub struct Worn {
    pub body: Option<SetBits>,
    pub legs: Option<SetBits>,
    pub hands: Option<SetBits>,
    pub feet: Option<SetBits>,
    pub head: Option<SetBits>,
}

impl Worn {
    pub fn from_sets(eqp: &EqpFile, body: u32, legs: u32, hands: u32, feet: u32, head: u32) -> Self {
        let get = |s: u32| (s != 0).then(|| eqp.set(s));
        Self { body: get(body), legs: get(legs), hands: get(hands), feet: get(feet), head: get(head) }
    }

    /// The seam attributes the outfit leaves undrawn so that overlapping pieces do not show through each other; the piece that
    /// reaches further over its neighbour keeps its seam. Hair seams of a trimming hat are included.
    pub fn covered(&self, race: u8) -> BTreeSet<&'static str> {
        let mut found = BTreeSet::new();
        let sleeve = self.body.map_or(0, SetBits::sleeve_reach);
        let cuff = self.hands.map_or(0, SetBits::cuff_reach);
        let hem = self.legs.map_or(0, SetBits::hem_reach);
        let shaft = self.feet.map_or(0, SetBits::shaft_reach);
        if let Some(b) = self.body.filter(|b| b.body_enabled()) {
            if b.hide_waist() || b.hide_thighs() {
                found.insert("atr_kod");
            }
            if b.hide_thighs() && !b.hide_waist() {
                found.insert("atr_lpd");
            }
            if b.hide_gorget() {
                found.insert("atr_inr");
            }
            if sleeve > cuff {
                found.insert("atr_arm");
            }
        }
        if let Some(h) = self.hands.filter(|h| h.hands_enabled() && sleeve <= cuff && h.hide_forearm()) {
            found.insert("atr_hij");
            if h.hide_elbow() {
                found.insert("atr_ude");
            }
        }
        if let Some(l) = self.legs.filter(|l| l.legs_enabled()) {
            if l.hide_knee_pads() {
                found.insert("atr_lpd");
            }
            if hem > shaft {
                found.insert("atr_leg");
                found.insert("atr_lpd");
            }
        }
        if let Some(f) = self.feet.filter(|f| f.feet_enabled() && hem <= shaft && f.hide_calf()) {
            found.insert("atr_sne");
            if f.hide_knee() {
                found.insert("atr_hiz");
            }
        }
        // the collar stays when the body piece states a gorget of its own (read without the body's enabled bit)
        if self.head.is_some_and(|h| h.head_enabled() && h.hide_neck()) && !self.body.is_some_and(SetBits::hide_gorget) {
            found.insert("atr_nek");
        }
        if let Some(HairRule::Trimmed(names)) = self.head.map(|h| hair_rule(h, race)) {
            found.extend(names);
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(control: u64, blocks: &[[u64; 160]]) -> Vec<u8> {
        let mut v = Vec::new();
        for (i, b) in blocks.iter().enumerate() {
            for (j, e) in b.iter().enumerate() {
                let e = if i == 0 && j == 0 { control } else { *e };
                v.extend_from_slice(&e.to_le_bytes());
            }
        }
        v
    }

    #[test]
    fn blocks_are_stored_for_the_set_bits_only() {
        let mut a = [1u64; 160];
        let mut b = [2u64; 160];
        a[5] = 0xAA;
        b[7] = 0xBB;
        // blocks 0 and 2 stored: ids 0..160 in the first, 320..480 in the second, block 1 absent
        let f = EqpFile::parse(&file(0b101, &[a, b])).unwrap();
        assert_eq!(f.set(5).0, 0xAA);
        assert_eq!(f.set(327).0, 0xBB);
        assert_eq!(f.set(200).0, DEFAULT);
        assert_eq!(f.set(5000).0, DEFAULT);
        assert_eq!(f.set(0).0, 1, "set 0 reads set 1");
        assert!(EqpFile::parse(&file(0b11, &[a])).is_err());
    }

    fn bits(list: &[u32]) -> SetBits {
        SetBits(list.iter().fold(0, |a, b| a | 1u64 << b))
    }

    #[test]
    fn a_longer_sleeve_gives_up_the_cuff_and_a_longer_cuff_the_forearm() {
        let body = bits(&[0, 3]); // sleeve reach 1
        let w = Worn { body: Some(body), ..Default::default() };
        assert_eq!(w.covered(2), BTreeSet::from(["atr_arm"]));
        let hands = bits(&[24, 26, 25, 27]); // cuff 1 over the sleeve: forearm and upper arm hidden
        let w = Worn { body: Some(body), hands: Some(hands), ..Default::default() };
        assert_eq!(w.covered(2), BTreeSet::from(["atr_hij", "atr_ude"]));
    }

    #[test]
    fn waist_thighs_knee_pad_and_neck() {
        let w = Worn { body: Some(bits(&[0, 2])), ..Default::default() };
        assert_eq!(w.covered(2), BTreeSet::from(["atr_kod", "atr_lpd"]));
        let w = Worn { body: Some(bits(&[0, 1, 2, 7])), head: Some(bits(&[40, 44])), ..Default::default() };
        assert_eq!(w.covered(2), BTreeSet::from(["atr_kod", "atr_inr"]), "a gorget of the body keeps the neck seam drawn");
        let w = Worn { head: Some(bits(&[40, 44])), ..Default::default() };
        assert_eq!(w.covered(2), BTreeSet::from(["atr_nek"]));
    }

    #[test]
    fn hair_rules() {
        assert_eq!(hair_rule(bits(&[40, 41]), 2), HairRule::Trimmed(vec!["atr_kam"]));
        assert_eq!(hair_rule(bits(&[40, 42]), 2), HairRule::Hidden);
        assert_eq!(hair_rule(bits(&[40, 42]), 4), HairRule::Trimmed(vec!["atr_kam", "atr_sta"]));
        assert_eq!(hair_rule(bits(&[41]), 2), HairRule::Shown, "not enabled");
        assert_eq!(hair_rule(bits(&[40, 41, 43]), 2), HairRule::Trimmed(vec!["atr_kam"]));
    }
}
