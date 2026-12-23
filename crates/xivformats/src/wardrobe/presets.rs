//! Character creator outfits, resolved against the installed game's item sheet.

use crate::appearance::{Piece, Weapon};
use crate::chara::{CharaCustomize, CharaSlot};
use crate::items::{ItemModel, ItemSheet, ItemSlot};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Outfit {
    /// With every slot empty, the character renderer supplies its smallclothes.
    #[default]
    Underwear,
    Racial,
    /// Row of `ClassJob`.
    Job(u32),
}

#[derive(Debug, Default, PartialEq)]
pub struct OutfitGear {
    pub pieces: Vec<(CharaSlot, Piece)>,
    pub main_hand: Option<Weapon>,
    pub off_hand: Option<Weapon>,
}

/// Combat jobs with a preset, as (ClassJob row, abbreviation).
pub const JOBS: &[(u32, &str)] = &[
    (19, "PLD"), (20, "MNK"), (21, "WAR"), (22, "DRG"), (23, "BRD"), (24, "WHM"), (25, "BLM"), (27, "SMN"),
    (28, "SCH"), (30, "NIN"), (31, "MCH"), (32, "DRK"), (33, "AST"), (34, "SAM"), (35, "RDM"), (36, "BLU"),
    (37, "GNB"), (38, "DNC"), (39, "RPR"), (40, "SGE"), (41, "VPR"), (42, "PCT"), (43, "BST"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ItemIds {
    /// Head, body, hands, legs, feet. Zero leaves a slot empty.
    armour: [u32; 5],
    main_hand: u32,
    off_hand: u32,
}

// Item rows from Race.RSE{M,F}{Body,Hands,Legs,Feet}, in Race row order from Hyur to Viera.
// The rendered model words match benchmark rows 1–16 of BenchmarkOverrideEquipment.
const RACIAL: [[[u32; 4]; 2]; 8] = [
    [[2983, 3520, 3296, 3750], [2984, 3521, 3297, 3751]],
    [[2985, 3522, 3298, 3752], [2986, 3523, 3299, 3753]],
    [[2987, 3524, 3300, 3754], [2988, 3525, 3301, 3755]],
    [[2989, 3526, 3302, 3756], [2990, 3527, 3303, 3757]],
    [[2991, 3528, 3304, 3758], [2992, 3529, 3305, 3759]],
    [[9645, 9646, 9647, 9648], [9649, 9650, 9651, 9652]],
    [[25212, 25213, 25214, 25215], [41790, 41791, 41792, 41793]],
    [[33943, 33944, 33945, 33946], [25208, 25209, 25210, 25211]],
];

fn job_items(job: u32) -> Option<ItemIds> {
    // CharaMakeClassEquip matches these eight sets and weapons by model and slot in Item.
    // Other jobs use the level 99 job-exclusive artefacts, or the job quest sets for BLU and BST.
    let (armour, main_hand, off_hand) = match job {
        19 => ([2897, 3220, 3682, 3458, 3889], 1675, 2306), // PLD, Gallant
        20 => ([2898, 3221, 3683, 3459, 3890], 1746, 0),   // MNK, Temple
        21 => ([2899, 3222, 3684, 3460, 3891], 1816, 0),   // WAR, Fighter
        22 => ([2900, 3223, 3685, 3461, 3892], 1885, 0),   // DRG, Drachen
        23 => ([2901, 3224, 3686, 3462, 3893], 1955, 0),   // BRD, Choral
        24 => ([2902, 3225, 3687, 3463, 3894], 2052, 0),   // WHM, Healer
        25 => ([2903, 3226, 3690, 3464, 3895], 2140, 0),   // BLM, Wizard
        27 => ([2904, 3227, 3688, 3465, 3896], 2213, 0),   // SMN, Evoker
        28 => ([42631, 42632, 42633, 42634, 42635], 42577, 0),     // SCH, Pedagogy
        30 => ([42636, 42637, 42638, 42639, 42640], 42578, 0),     // NIN, Momochi
        31 => ([42646, 42647, 42648, 42649, 42650], 42580, 0),     // MCH, Forerider
        32 => ([42641, 42642, 42643, 42644, 42645], 42579, 0),     // DRK, Fallen
        33 => ([42651, 42652, 42653, 42654, 42655], 42581, 0),     // AST, Ephemerist
        34 => ([42656, 42657, 42658, 42659, 42660], 42582, 0),     // SAM, Sakonji
        35 => ([42661, 42662, 42663, 42664, 42665], 42583, 0),     // RDM, Roseblood
        36 => ([24552, 24553, 24554, 24555, 24556], 24551, 0),     // BLU, Magus
        37 => ([42666, 42667, 42668, 42669, 42670], 42584, 0),     // GNB, Bastion
        38 => ([42671, 42672, 42673, 42674, 42675], 42585, 0),     // DNC, Horos
        39 => ([42676, 42677, 42678, 42679, 42680], 42586, 0),     // RPR, Assassin
        40 => ([42681, 42682, 42683, 42684, 42685], 42587, 0),     // SGE, Asklepian
        41 => ([42686, 42687, 42688, 42689, 42690], 42588, 0),     // VPR, Viper
        42 => ([42691, 42692, 42693, 42694, 42695], 42589, 0),     // PCT, Pictomancer
        43 => ([50744, 50745, 50746, 50747, 50748], 50742, 50743), // BST, Beastmaster
        _ => return None,
    };
    Some(ItemIds { armour, main_hand, off_hand })
}

const ARMOUR_SLOTS: [(CharaSlot, ItemSlot); 5] = [
    (CharaSlot::Head, ItemSlot::Head),
    (CharaSlot::Body, ItemSlot::Body),
    (CharaSlot::Hands, ItemSlot::Hands),
    (CharaSlot::Legs, ItemSlot::Legs),
    (CharaSlot::Feet, ItemSlot::Feet),
];

fn weapon(id: u32, model: ItemModel) -> Weapon {
    Weapon { item: id, set: model.set, kind: model.weapon_type, variant: model.variant, ..Default::default() }
}

impl Outfit {
    fn item_ids(self, customize: &CharaCustomize) -> Option<ItemIds> {
        match self {
            Self::Underwear => Some(ItemIds::default()),
            Self::Racial => {
                let race = RACIAL.get(usize::from(customize.race.checked_sub(1)?))?;
                let &[body, hands, legs, feet] = race.get(usize::from(customize.gender))?;
                Some(ItemIds { armour: [0, body, hands, legs, feet], ..Default::default() })
            }
            Self::Job(job) => job_items(job),
        }
    }

    /// Resolves a complete outfit. An unknown preset or a missing item returns `None`.
    pub fn gear(self, customize: &CharaCustomize, items: &ItemSheet) -> Option<OutfitGear> {
        let ids = self.item_ids(customize)?;
        let mut gear = OutfitGear::default();
        for (id, (slot, expected)) in ids.armour.into_iter().zip(ARMOUR_SLOTS) {
            if id == 0 {
                continue;
            }
            let item = items.get(id).filter(|item| item.slot == Some(expected))?;
            let model = item.armour_model();
            let piece = Piece { item: id, set: model.set, variant: model.variant, ..Default::default() };
            if piece.is_empty() {
                return None;
            }
            gear.pieces.push((slot, piece));
        }
        if ids.main_hand != 0 {
            let item = items.get(ids.main_hand).filter(|item| item.slot == Some(ItemSlot::MainHand))?;
            let main = weapon(item.id, item.main_hand_model());
            if main.is_empty() {
                return None;
            }
            gear.main_hand = Some(main);
            gear.off_hand = item.off_hand_model().map(|model| weapon(item.id, model)).filter(|other| !other.is_empty());
        }
        if ids.off_hand != 0 {
            let item = items.get(ids.off_hand).filter(|item| item.slot == Some(ItemSlot::OffHand))?;
            let other = weapon(item.id, item.off_hand_model()?);
            if other.is_empty() {
                return None;
            }
            gear.off_hand = Some(other);
        }
        Some(gear)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn racial_preset_follows_race_and_gender() {
        let mut customize = CharaCustomize { race: 7, tribe: 13, ..Default::default() };
        assert_eq!(Outfit::Racial.item_ids(&customize).unwrap().armour, [0, 25212, 25213, 25214, 25215]);
        customize.gender = 1;
        assert_eq!(Outfit::Racial.item_ids(&customize).unwrap().armour, [0, 41790, 41791, 41792, 41793]);
        customize.tribe = 14;
        assert_eq!(Outfit::Racial.item_ids(&customize).unwrap().armour, [0, 41790, 41791, 41792, 41793]);
        customize.gender = 2;
        assert_eq!(Outfit::Racial.item_ids(&customize), None);
        customize.race = 0;
        assert_eq!(Outfit::Racial.item_ids(&customize), None);
        assert_eq!(Outfit::Underwear.item_ids(&customize), Some(ItemIds::default()));
    }

    #[test]
    fn offered_jobs_have_complete_armour_and_a_weapon() {
        for &(job, _) in JOBS {
            let ids = job_items(job).unwrap();
            assert!(ids.armour.into_iter().all(|id| id > 0) && ids.main_hand > 0);
        }
        assert_eq!(job_items(19).unwrap().off_hand, 2306);
        assert_eq!(job_items(43).unwrap().off_hand, 50743);
        assert_eq!(job_items(0), None);
    }
}
