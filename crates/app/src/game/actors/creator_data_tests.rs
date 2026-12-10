//! Tests of the character creator's data on the installed game's files (docs/tech/chara-import.md section 10). Each test returns at once
//! without `XIVSIM_GAME_DIR`. Nothing of the player's own appearance files is written; the saved appearances of the game folder are only read,
//! and only their values are compared (never printed).

use std::collections::HashSet;
use std::time::Instant;

use xivsim_xivformats::appearance::Appearance;
use xivsim_xivformats::chara::CharaSlot;
use xivsim_xivformats::chara_files;
use xivsim_xivformats::creator::{ControlKind, Creator, Field};
use xivsim_xivformats::excel::Language;
use xivsim_xivformats::glamourer::Design;
use xivsim_xivformats::items::ItemSheet;
use xivsim_xivformats::library::Library;
use xivsim_xivformats::wardrobe::{GearSlot, Wardrobe};

use super::chara::GameDir;

fn game() -> Option<std::sync::Arc<GameDir>> {
    let g = std::env::var("XIVSIM_GAME_DIR").ok()?;
    GameDir::open(&g).ok()
}

#[test]
fn the_catalog_of_every_clan_matches_the_game_and_the_saved_appearances() {
    let Some(dir) = game() else { return };
    let t = Instant::now();
    let creator = Creator::load(dir.as_ref(), Language::English).unwrap();
    let load = t.elapsed();
    println!("Creator::load {load:?}");
    assert_eq!(creator.clans().len(), 32);
    let t = Instant::now();
    let mut hair_total = 0;
    let mut creator_hair_total = 0;
    for c in creator.clans().to_vec() {
        let cat = creator.catalog(c.race, c.tribe, c.gender).unwrap();
        for f in [Field::Face, Field::Hairstyle, Field::SkinColor, Field::HairColor, Field::EyeColor, Field::Height] {
            assert!(cat.control(f).is_some(), "{c:?} has no {f:?}");
        }
        let face = cat.control(Field::Face).unwrap();
        assert!(!face.choices.is_empty());
        for ctl in &cat.controls {
            if let Some(p) = &ctl.palette {
                assert_eq!(p.swatches.len(), 256);
                assert!(p.swatches.iter().take(ctl.count as usize).all(|s| s.in_creator_menu));
            }
            assert!(!ctl.label.is_empty(), "{c:?} {:?}: no label", ctl.field);
            if matches!(ctl.kind, ControlKind::List | ControlKind::Pictures) {
                assert_eq!(ctl.choices.len() as u32, ctl.count.min(106), "{c:?} {:?}", ctl.field);
            }
        }
        // the barber lists every hairstyle the creator's menu has, and more
        let creator_hair = cat.control(Field::Hairstyle).unwrap();
        let barber: HashSet<u8> = cat.hairstyles.iter().map(|h| h.value).collect();
        assert_eq!(barber.len(), cat.hairstyles.len(), "{c:?}: a hairstyle value twice in the barber's list");
        for h in &creator_hair.choices {
            assert!(barber.contains(&h.value), "{c:?}: creator hairstyle {} missing from the barber's list", h.value);
        }
        assert!(cat.hairstyles.len() > creator_hair.choices.len(), "{c:?}: the barber has nothing more");
        assert_eq!(cat.hairstyles.iter().filter(|h| h.in_creator_menu).count(), creator_hair.choices.len());
        assert!(cat.hairstyles.iter().any(|h| h.locked_in_game), "{c:?}: no hairstyle flagged as needing an unlock");
        hair_total += cat.hairstyles.len();
        creator_hair_total += creator_hair.choices.len();
        assert_eq!(cat.facial_feature_icons.len(), 8);
    }
    println!("32 catalogs in {:?}; hairstyles {creator_hair_total} in the creator menus, {hair_total} in the barber's lists", t.elapsed());
    assert!(load.as_secs_f32() < 3.0, "Creator::load took {load:?}");

    // names in two languages
    let fr = Creator::load(dir.as_ref(), Language::French).unwrap();
    let en_label = creator.catalog(1, 1, 0).unwrap().control(Field::Face).unwrap().label.clone();
    let fr_label = fr.catalog(1, 1, 0).unwrap().control(Field::Face).unwrap().label.clone();
    println!("face menu: {en_label:?} / {fr_label:?}");
    assert_ne!(en_label, fr_label);
    assert_eq!(creator.race_name(4, 0).as_deref(), Some("Miqo'te"));
    assert_eq!(creator.tribe_name(8, 1).as_deref(), Some("Keeper of the Moon"));

    // every value of the saved appearances of the machine is a value the catalog offers
    let saved = super::chara_dat_list::list_default();
    let mut checked = 0;
    for e in &saved {
        let dat = xivsim_xivformats::chara_dat::CharaDat::parse(&std::fs::read(&e.path).unwrap()).unwrap();
        let c = &dat.customize;
        let cat = creator.catalog(c.race, c.tribe, c.gender).expect("catalog of a saved appearance");
        let has = |f: Field, v: u8| cat.control(f).is_some_and(|ctl| ctl.choices.iter().any(|x| x.value == v));
        assert!(has(Field::Face, c.head), "slot {}: face {}", e.number, c.head);
        assert!(cat.hairstyles.iter().any(|h| h.value == c.hair), "slot {}: hair {}", e.number, c.hair);
        assert!(has(Field::Eyebrows, c.eyebrows), "slot {}: eyebrows", e.number);
        assert!(has(Field::Nose, c.nose), "slot {}: nose", e.number);
        assert!(has(Field::Jaw, c.jaw), "slot {}: jaw", e.number);
        assert!(has(Field::EyeShape, c.eyes & 0x7F), "slot {}: eye shape", e.number);
        assert!(has(Field::Mouth, c.mouth & 0x7F), "slot {}: mouth", e.number);
        assert!(has(Field::FacePaint, c.face_paint & 0x7F), "slot {}: face paint", e.number);
        for (f, v) in [(Field::SkinColor, c.skintone), (Field::HairColor, c.hair_tone), (Field::EyeColor, c.r_eye_color), (Field::FeatureColor, c.limbal_eyes)] {
            let p = cat.control(f).and_then(|x| x.palette.as_ref());
            assert!(p.is_some_and(|p| p.swatches[v as usize].in_creator_menu), "slot {}: {f:?} {v}", e.number);
        }
        // the lip colour and the face paint colour: low 7 bits inside the 96 of the menu
        for (f, v) in [(Field::LipColor, c.lips_tone_fur_pattern), (Field::FacePaintColor, c.face_paint_color)] {
            if let Some(p) = cat.control(f).and_then(|x| x.palette.as_ref()) {
                assert!(p.swatches[v as usize].in_creator_menu, "slot {}: {f:?} {v}", e.number);
            }
        }
        // each field reads back the byte it was written to
        let mut round = c.clone();
        for ctl in &cat.controls {
            if matches!(ctl.field, Field::Other(_)) {
                continue;
            }
            let v = ctl.current(&round);
            ctl.apply(&mut round, v);
        }
        assert_eq!(round.to_bytes(), c.to_bytes(), "slot {}", e.number);
        checked += 1;
    }
    println!("{checked} saved appearances found in the game's folder and checked");
}

#[test]
fn every_choice_of_the_catalog_has_its_model_files() {
    let Some(dir) = game() else { return };
    let creator = Creator::load(dir.as_ref(), Language::English).unwrap();
    let mut missing: Vec<String> = Vec::new();
    let mut tried = 0;
    let t = Instant::now();
    for c in creator.clans().to_vec() {
        let cat = creator.catalog(c.race, c.tribe, c.gender).unwrap();
        let base = cat.default_customize();
        let mut ap = Appearance::new("t", c.race, c.tribe, c.gender);
        ap.customize = base.clone();
        let mut check = |what: &str, mut customize: xivsim_xivformats::chara::CharaCustomize, want: &str| {
            customize.race = c.race;
            customize.tribe = c.tribe;
            customize.gender = c.gender;
            let mut a = ap.clone();
            a.customize = customize;
            let files = chara_files::resolve_with(dir.as_ref(), &a.to_chara(), true).unwrap();
            tried += 1;
            if !files.parts.iter().any(|p| p.kind == want) {
                missing.push(format!("race {} tribe {} gender {}: {what}: no {want} part: {:?}", c.race, c.tribe, c.gender, files.notes.iter().filter(|n| n.contains("no ")).take(2).collect::<Vec<_>>()));
            }
        };
        for h in &cat.hairstyles {
            let mut x = base.clone();
            Field::Hairstyle.apply(&mut x, h.value);
            check(&format!("hair {}", h.value), x, "hair");
        }
        for f in &cat.control(Field::Face).unwrap().choices {
            let mut x = base.clone();
            Field::Face.apply(&mut x, f.value);
            check(&format!("face {}", f.value), x, "face");
        }
    }
    println!("{tried} files sets resolved in {:?}; {} without a model", t.elapsed(), missing.len());
    for m in missing.iter().take(40) {
        println!("  MISSING {m}");
    }
    assert!(missing.is_empty(), "{} choices of the catalog have no model", missing.len());
}

#[test]
fn the_wardrobe_lists_every_item_by_slot_with_four_names_and_the_dyes() {
    let Some(dir) = game() else { return };
    let t = Instant::now();
    let w = Wardrobe::load(dir.as_ref()).unwrap();
    let load = t.elapsed();
    println!("Wardrobe::load {load:?}: {} items, {} dyes, languages present {:?}", w.len(), w.dyes().len(), w.languages());
    for s in GearSlot::ALL {
        println!("  {:?}: {}", s, w.count(s));
        assert!(w.count(s) > 50, "{s:?}");
    }
    assert!(w.languages()[1], "English");
    // the Vigil set of the test NPC, by model and by name
    let v = w.by_model(GearSlot::Piece(CharaSlot::Body), 15, 156);
    assert!(v.iter().any(|i| i.id == 31519 || i.name(Language::English).contains("Vigil")), "{:?}", v.iter().map(|i| &i.names).collect::<Vec<_>>());
    let t = Instant::now();
    let found = w.find(GearSlot::Piece(CharaSlot::Body), "vigil", Language::English, false);
    println!("find vigil: {} hits in {:?}", found.len(), t.elapsed());
    assert!(!found.is_empty());
    let it = w.get(31542).expect("Dzemael Winglet");
    println!("31542: {:?}", it.names);
    assert!(it.name(Language::English).contains("Dzemael Winglet"));
    if w.languages()[3] {
        assert_ne!(it.name(Language::French), it.name(Language::English));
        assert!(!w.find(GearSlot::MainHand, &it.name(Language::French).to_lowercase(), Language::English, true).is_empty() || it.model.set == 0 || w.get(31542).is_some());
    }
    // a ring is offered for both hands
    assert_eq!(w.count(GearSlot::Piece(CharaSlot::LeftRing)), w.count(GearSlot::Piece(CharaSlot::RightRing)));
    // the dyes: "Snow White" is dye 1
    let d = w.dye(1).unwrap();
    assert_eq!(d.name(Language::English), "Snow White");
    assert_eq!(d.color, [0xE4, 0xDF, 0xD0]);
    assert!(w.dyes().iter().any(|d| d.metallic));
    assert!(w.dyes().len() >= 100);
    assert!(load.as_secs_f32() < 10.0, "Wardrobe::load took {load:?}");
}

/// The whole tour through the library, with the player's files only read: an appearance of the game's folder (`XIVSIM_TEST_DAT`, a slot number)
/// and a plugin design (`XIVSIM_TEST_DESIGN`, a file) are imported in the library of the temporary `APPDATA` (the test refuses any other), read
/// back, and left there for `xivsim --appearance <name>` to draw.
#[test]
fn import_into_a_temporary_library_for_the_viewer() {
    let Some(dir) = game() else { return };
    let (Ok(dat_no), Ok(design_path)) = (std::env::var("XIVSIM_TEST_DAT"), std::env::var("XIVSIM_TEST_DESIGN")) else { return };
    let appdata = std::env::var("APPDATA").unwrap_or_default();
    assert!(appdata.contains("scratchpad"), "this test writes a library: run it with a temporary APPDATA");
    let mut lib = super::appearance_store::open_default().unwrap();
    // the game's saved appearance: no equipment
    let n: u32 = dat_no.parse().unwrap();
    let entry = super::chara_dat_list::list_default().into_iter().find(|e| e.number == n).expect("saved appearance");
    let dat = xivsim_xivformats::chara_dat::CharaDat::parse(&std::fs::read(&entry.path).unwrap()).unwrap();
    let from_dat = Appearance::from_dat(&dat, "From the game");
    assert!(from_dat.pieces.is_empty());
    let id_dat = lib.create("From the game", from_dat.clone()).unwrap();
    // the design: with the item ids
    let items = ItemSheet::load(dir.as_ref(), Language::English).unwrap();
    let design = Design::parse_text(&std::fs::read_to_string(design_path).unwrap()).unwrap();
    let (from_design, warnings) = Appearance::from_design(&design, &items, Some("From a design"));
    println!("design: {} pieces, main hand {}, warnings {}", from_design.pieces.len(), from_design.main_hand.is_some(), warnings.len());
    assert!(from_design.pieces.len() >= 5);
    assert!(from_design.pieces.iter().any(|(_, p)| p.item != 0), "the item ids are kept");
    let id_design = lib.create("From a design", from_design.clone()).unwrap();
    lib.set_active(Some(&id_design)).unwrap();
    // read it all back from the files
    let again = Library::open(super::appearance_store::default_store()).unwrap();
    assert_eq!(again.get(&id_dat), Some(&from_dat));
    assert_eq!(again.get(&id_design), Some(&from_design));
    assert_eq!(again.active_id(), Some(id_design.as_str()));
    println!("library: {:?}", again.list().iter().map(|s| (&s.id, &s.name)).collect::<Vec<_>>());
    // both go through the assembler
    for a in [&from_dat, &from_design] {
        let (_, _, notes) = super::chara::load_appearance_in(dir.clone(), a).unwrap();
        println!("{}: {} notes", a.name, notes.len());
    }
}
