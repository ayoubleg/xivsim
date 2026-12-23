//! The face shape keys against the game files. Needs `XIVSIM_GAME_DIR` (the installed game, read only); returns at once without it.
//! Checked for every clan of the creator: each value of the eyebrows, eye shape, nose, jaw and mouth menus has its `shp_*` key in the face
//! models of the race (and the menu offers no value the model has no key for); the small iris and the Elezen / Lalafell ear shapes likewise.
//! Applying a shape replaces indices of the face's skin mesh by vertices of the same mesh and keeps the mesh valid.

use std::path::Path;

use xivsim_extract::sqpack::{ReadError, SqPack};
use xivsim_xivformats::chara::CharaFile;
use xivsim_xivformats::creator::{Creator, Field};
use xivsim_xivformats::excel::Language;
use xivsim_xivformats::mdl::MdlFile;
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

/// Every face model of a body code (`f0001`.. and the second clan's `f0101`..).
fn faces(g: &Arch, code: u16) -> Vec<(u32, MdlFile)> {
    (1..=10u32)
        .chain(101..=110)
        .filter_map(|f| {
            let path = format!("chara/human/c{code:04}/obj/face/f{f:04}/model/c{code:04}f{f:04}_fac.mdl");
            g.exists(&path).then(|| (f, MdlFile::read(g, &path).unwrap()))
        })
        .collect()
}

#[test]
fn every_menu_value_has_its_shape_key_in_the_face_models_of_every_clan() {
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
        let faces = faces(&g, code);
        assert!(!faces.is_empty(), "no face model for c{code:04}");
        let who = format!("race {} tribe {} gender {} (c{code:04})", c.race, c.tribe, c.gender);
        for (face, mdl) in &faces {
            let has = |n: &str| mdl.shapes.iter().any(|s| s.name == n);
            for (field, prefix) in [(Field::Eyebrows, "brw"), (Field::EyeShape, "eye"), (Field::Nose, "nse"), (Field::Jaw, "chk"), (Field::Mouth, "mth")] {
                let Some(ctl) = cat.control(field) else { continue };
                let top = ctl.bounds().1;
                for v in 1..=top {
                    let name = format!("shp_{prefix}_{}", (b'a' + v - 1) as char);
                    assert!(has(&name), "{who} face {face}: menu {field:?} offers {v} but the model has no {name}");
                }
                // the models may hold keys the menu never offers (a Miqo'te man's model has `shp_brw_e`, his menu stops at 4): a note only
                let beyond = format!("shp_{prefix}_{}", (b'a' + top) as char);
                if has(&beyond) && *face == faces[0].0 {
                    eprintln!("{who}: the model has {beyond} but the {field:?} menu stops at {top}");
                }
            }
            if cat.control(Field::IrisSize).is_some() {
                assert!(has("shp_irs_a"), "{who} face {face}: small iris menu without shp_irs_a");
            }
            // the ear shape: Elezen and Lalafell only; menu 1 to 4, shapes b..d of the menu are `shp_etc_a..c`
            let ears = ["shp_etc_a", "shp_etc_b", "shp_etc_c"].iter().filter(|n| has(n)).count();
            if matches!(c.race, 2 | 3) {
                assert_eq!(ears, 3, "{who} face {face}");
                assert_eq!(cat.control(Field::TailEars).map(|k| k.bounds()), Some((1, 4)), "{who}: the ear menu");
            } else {
                assert_eq!(ears, 0, "{who} face {face}");
            }
        }
    }
}

#[test]
fn a_shape_moves_a_few_indices_of_the_skin_mesh_and_keeps_it_valid() {
    let Some(g) = game() else { return };
    let faces = faces(&g, 101);
    let (_, mdl) = &faces[0];
    let skin = mdl.lod_meshes(0).next().unwrap();
    let base = mdl.mesh_indices_filtered(0, skin, None).unwrap();
    let mut touched = 0;
    for s in mdl.shapes.iter().filter(|s| ["shp_brw_a", "shp_chk_c", "shp_eye_b", "shp_mth_c", "shp_nse_e", "shp_irs_a"].contains(&s.name.as_str())) {
        let mut moved = 0;
        for mesh in mdl.lod_meshes(0) {
            let base = mdl.mesh_indices_filtered(0, mesh, None).unwrap();
            let verts = mdl.meshes[mesh].vertex_count;
            let (shaped, replaced) = mdl.mesh_indices_shaped(0, mesh, None, &|n| n == s.name).unwrap();
            assert_eq!(shaped.len(), base.len(), "{}", s.name);
            assert!(shaped.iter().all(|&i| i < verts), "{}: an index outside mesh {mesh}", s.name);
            let changed = base.iter().zip(&shaped).filter(|(a, b)| a != b).count();
            assert!(changed <= replaced, "{}", s.name);
            // no triangle that was a triangle collapses onto an edge
            let solid = |t: &[u16]| t[0] != t[1] && t[1] != t[2] && t[0] != t[2];
            for (b, t) in base.chunks_exact(3).zip(shaped.chunks_exact(3)) {
                assert!(!solid(b) || solid(t), "{}: degenerate triangle {t:?} (was {b:?})", s.name);
            }
            if replaced > 0 {
                eprintln!("{} mesh {mesh}: {replaced} values replaced, {changed} indices differ", s.name);
            }
            moved += changed;
        }
        assert!(moved > 0, "{} changed no index of the face", s.name);
        touched += moved;
    }
    assert!(touched > 0);
    // two values of one trait never leave the mesh and differ from each other
    let a = mdl.mesh_indices_shaped(0, skin, None, &|n| n == "shp_nse_a").unwrap().0;
    let b = mdl.mesh_indices_shaped(0, skin, None, &|n| n == "shp_nse_b").unwrap().0;
    assert_ne!(a, b);
    assert_ne!(a, base);
}
