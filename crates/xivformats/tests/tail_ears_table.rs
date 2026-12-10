//! `TailEarsType` (customize byte 22) is a value of the creator's tail / ear menu, not a set number by itself. Needs `XIVSIM_GAME_DIR`
//! (the installed game, read only); returns at once without it. `chara_files::tail_ears_part` is checked, for every clan and every value,
//! against the creator's menu and the model folders of the race code.

use std::path::Path;

use xivsim_extract::sqpack::{ReadError, SqPack};
use xivsim_xivformats::chara::CharaFile;
use xivsim_xivformats::chara_files::{tail_ears_part, TailEarsPart};
use xivsim_xivformats::creator::{Creator, Field};
use xivsim_xivformats::excel::Language;
use xivsim_xivformats::source::GameSource;
use xivsim_xivformats::FormatError;

struct Arch(SqPack);

impl GameSource for Arch {
    fn read(&self, p: &str) -> xivsim_xivformats::Result<Vec<u8>> {
        self.0.read(p).map_err(|e| match e {
            ReadError::NotFound => FormatError::NotFound(p.to_string()),
            e => FormatError::Io { path: p.to_string(), message: e.to_string() },
        })
    }
    fn exists(&self, p: &str) -> bool {
        self.0.exists(p)
    }
}

fn game() -> Option<Arch> {
    let root = xivsim_extract::locate::game_dir(Path::new(&std::env::var("XIVSIM_GAME_DIR").ok()?))?;
    Some(Arch(SqPack::open(&root.join("sqpack"))))
}

#[test]
fn the_rule_matches_the_creator_menu_and_the_model_folders_of_every_clan() {
    let Some(g) = game() else { return };
    let creator = Creator::load(&g, Language::English).unwrap();
    for c in creator.clans().to_vec() {
        let cat = creator.catalog(c.race, c.tribe, c.gender).unwrap();
        let mut f = CharaFile::default();
        f.customize.race = c.race;
        f.customize.tribe = c.tribe;
        f.customize.gender = c.gender;
        f.customize.age = 1;
        let code = f.body_code();
        let sets = |sub: &str, l: char, suf: &str| -> Vec<u32> {
            (0..40u32).filter(|n| g.exists(&format!("chara/human/c{code:04}/obj/{sub}/{l}{n:04}/model/c{code:04}{l}{n:04}_{suf}.mdl"))).collect()
        };
        let (tails, ears) = (sets("tail", 't', "til"), sets("zear", 'z', "zer"));
        let menu: Vec<u32> = cat.control(Field::TailEars).map(|k| k.choices.iter().map(|x| x.value as u32).collect()).unwrap_or_default();
        for v in 0..=12u32 {
            let truth = match (menu.contains(&v), tails.contains(&v), ears.contains(&v)) {
                (true, true, _) => Some(TailEarsPart::Tail(v)),
                (true, false, true) => Some(TailEarsPart::Ears(v)),
                _ => None,
            };
            assert_eq!(tail_ears_part(c.race, v), truth, "race {} value {v} (c{code:04}: menu {menu:?}, tails {tails:?}, ears {ears:?})", c.race);
        }
    }
}
