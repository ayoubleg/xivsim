//! The 8.0 character-creation files laid over the installed game (docs/tech/npc-re/chara-8.0.md, docs/tech/chara-import.md sections 20.4
//! and 20.5). Needs both `XIVSIM_GAME_DIR` (the installed game) and `XIVSIM_GAME_OVERLAY` (the benchmark's game folder, read only);
//! each test returns at once without them. Nothing is copied into the repository; the one test that writes files uses a temporary
//! folder it deletes.

use std::path::Path;

use xivsim_extract::overlay::Overlay;
use xivsim_extract::sqpack::{ReadError, SqPack};
use xivsim_xivformats::chara::CharaCustomize;
use xivsim_xivformats::cmp::CmpFile;
use xivsim_xivformats::creator::{ControlKind, Creator, Field, LIST_FROM_FILES};
use xivsim_xivformats::excel::Language;
use xivsim_xivformats::source::{GameSource, Layered};
use xivsim_xivformats::FormatError;

struct Arch(SqPack);
struct Ov(Overlay);

fn conv(p: &str, e: ReadError) -> FormatError {
    match e {
        ReadError::NotFound => FormatError::NotFound(p.to_string()),
        e => FormatError::Io { path: p.to_string(), message: e.to_string() },
    }
}

impl GameSource for Arch {
    fn read(&self, p: &str) -> xivsim_xivformats::Result<Vec<u8>> {
        self.0.read(p).map_err(|e| conv(p, e))
    }
    fn exists(&self, p: &str) -> bool {
        self.0.exists(p)
    }
}

impl GameSource for Ov {
    fn read(&self, p: &str) -> xivsim_xivformats::Result<Vec<u8>> {
        self.0.read(p).map_err(|e| conv(p, e))
    }
    fn exists(&self, p: &str) -> bool {
        self.0.exists(p)
    }
}

/// The installed game's archives alone (not `Game::open`, which would lay the overlay of the environment over them).
fn game_archives() -> Option<SqPack> {
    let root = xivsim_extract::locate::game_dir(Path::new(&std::env::var("XIVSIM_GAME_DIR").ok()?))?;
    Some(SqPack::open(&root.join("sqpack")))
}

/// (installed game alone, overlay over the installed game, the overlay alone)
fn sources() -> Option<(Arch, Layered, Overlay)> {
    let g = game_archives()?;
    let o = Overlay::from_env()?.expect("XIVSIM_GAME_OVERLAY is not a folder");
    let o2 = Overlay::from_env()?.unwrap();
    let layered = Layered::new().with(Box::new(Ov(o2))).with(Box::new(Arch(game_archives()?)));
    Some((Arch(g), layered, o))
}

#[test]
fn the_overlay_wins_file_by_file_and_the_game_fills_in() {
    let Some((game, layered, ov)) = sources() else { return };
    // a file both have, with other contents: the overlay's
    let path = "chara/xls/charamake/human.cmp";
    let (a, b) = (game.read(path).unwrap(), layered.read(path).unwrap());
    assert_eq!(a.len(), b.len());
    assert_ne!(a, b, "the overlay's colour file is the one read");
    assert_eq!(layered.layer_of(path), Some(0));
    // a file only the game has (the benchmark is a subset): the game's
    let only_game = (0..400u32).map(|n| format!("chara/human/c0101/obj/face/f{n:04}/model/c0101f{n:04}_fac.mdl")).find(|p| game.exists(p) && !ov.exists(p));
    if let Some(p) = only_game {
        assert_eq!(layered.layer_of(&p), Some(1), "{p}");
        assert_eq!(layered.read(&p).unwrap(), game.read(&p).unwrap());
    }
    // the colour file parses from either, and the clan palettes differ (skin of the first clan)
    let (ca, cb) = (CmpFile::parse(&a).unwrap(), CmpFile::parse(&b).unwrap());
    assert_ne!(ca.skin(0, 0), cb.skin(0, 0));
}

#[test]
fn a_folder_of_raw_files_is_a_layer_too() {
    let Some((game, _, ov)) = sources() else { return };
    let dir = std::env::temp_dir().join(format!("xivsim-overlay-raw-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = "chara/xls/charamake/human.cmp";
    std::fs::create_dir_all(dir.join("chara/xls/charamake")).unwrap();
    std::fs::write(dir.join(path), ov.read(path).unwrap()).unwrap();
    let raw = Overlay::open(&dir).unwrap();
    assert!(matches!(raw, Overlay::Folder(_)));
    let l = Layered::new().with(Box::new(Ov(raw))).with(Box::new(Arch(game_archives().unwrap())));
    assert_eq!(l.read(path).unwrap(), ov.read(path).unwrap());
    assert_eq!(l.layer_of(path), Some(0));
    // everything else falls to the game
    assert_eq!(l.read("chara/xls/bonedeformer/human.pbd").unwrap(), game.read("chara/xls/bonedeformer/human.pbd").unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_8_0_catalog_comes_from_the_overlay_sheets() {
    let Some((game, layered, _)) = sources() else { return };
    // without the overlay the earlier reader is chosen and nothing changes
    let old = Creator::load(&game, Language::English).unwrap();
    assert!(!old.catalog(1, 1, 0).unwrap().hairstyles_from_files);
    let creator = Creator::load(&layered, Language::English).unwrap();
    assert_eq!(creator.clans().len(), 32);
    let mut seen_fields = std::collections::BTreeSet::new();
    for c in creator.clans().to_vec() {
        let cat = creator.catalog(c.race, c.tribe, c.gender).unwrap();
        assert!(cat.hairstyles_from_files && !cat.hairstyles.is_empty(), "{c:?}: {LIST_FROM_FILES}");
        for f in [Field::Face, Field::Hairstyle, Field::SkinColor, Field::HairColor, Field::EyeColor, Field::Height, Field::EyeHighlights, Field::FacePaint, Field::FacePaint2, Field::FacePaint3, Field::FacePaintOpacity3] {
            assert!(cat.control(f).is_some(), "{c:?} has no {f:?}");
        }
        // the four clans of the 8.0 sheets that have no lips menu (28 of 32 have it, chara-8.0.md section 2.3) are rows 24 to 27
        if !(24..=27).contains(&c.row) {
            for f in [Field::LipOpacity, Field::LipGloss, Field::LipContour] {
                assert!(cat.control(f).is_some(), "{c:?} has no {f:?}");
            }
        }
        for ctl in &cat.controls {
            seen_fields.insert(format!("{:?}", ctl.field));
            // every control can be set and read back inside its range, whatever its field
            if matches!(ctl.field, Field::Other(_) | Field::FacialFeatures) {
                continue;
            }
            let mut cu = CharaCustomize::default();
            let top = match ctl.kind {
                ControlKind::Slider => ctl.count.min(255) as u8,
                ControlKind::Palette => (ctl.count.max(1) - 1).min(255) as u8,
                _ => ctl.choices.last().map(|c| c.value).unwrap_or(0),
            };
            ctl.apply(&mut cu, top);
            assert_eq!(ctl.current(&cu), top.min(match ctl.field.byte_mask() {
                Some((_, m)) if m != 0xFF && m != 0x80 => m >> m.trailing_zeros(),
                _ => 255,
            }), "{c:?} {:?}", ctl.field);
        }
        if c.row == 0 {
            // Hyur Midlander, masculine: the new hairstyle models of the benchmark are in the barber's list
            let have: Vec<u8> = cat.hairstyles.iter().map(|h| h.value).collect();
            for n in [172u8, 196, 197, 198] {
                assert!(have.contains(&n), "hairstyle {n} missing from the list deduced from the files");
            }
            let cu = cat.default_customize();
            assert_eq!((cu.race, cu.tribe), (1, 1));
            for ctl in &cat.controls {
                println!("control {:?} {:?} byte {} count {} choices {} palette {} unproven {} label {:?} group {:?}", ctl.field, ctl.kind, ctl.sheet_byte, ctl.count, ctl.choices.len(), ctl.palette.is_some(), ctl.unproven, ctl.label, ctl.group);
            }
            println!("barber list: {} hairstyles (from files)", cat.hairstyles.len());
            for w in &cat.warnings {
                println!("warning: {w}");
            }
        }
    }
    println!("fields seen: {seen_fields:?}");
}
