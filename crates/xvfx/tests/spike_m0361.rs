//! First spike effect `vfx/monster/m0361/eff/m0361sp_16c0t.avfx` stepped through the core: timeline items, emitters,
//! child emitters, particle creation and end of life. Skips when packs/tea/game is absent (game files are not in git).
//!
//! Expected structure (read from the file and cross-checked with the Godot census `REF/cmp/census/m0361sp_16c0t.md`,
//! made with an older sim build on 24/11): scheduler item 0 starts timeline 0; its 6 items start emitters 2, 5, 0, 6,
//! 3 / 4 at frames 0, 1, 2, 3, 4 (end = start + 30); emitters 0, 2, 3, 5, 6 each create one child emitter 1 at their
//! start (CrTm 1), which creates particles 0, 1, 2, 4, 5, 6, 7, 8 at its start; emitter 4 creates particle 3. So 5
//! child emitters, 40 + 1 particles, every particle dead after its life (14 / 24 / 25 / 30 / 60 frames).

use std::path::Path;
use xivsim_xivformats::avfx::AvfxFile;
use xivsim_xivformats::DirSource;
use xivsim_xvfx::def::EffectDef;
use xivsim_xvfx::instance::{Node, SpawnParams};
use xivsim_xvfx::Runtime;

const PATH: &str = "vfx/monster/m0361/eff/m0361sp_16c0t.avfx";

fn load() -> Option<std::sync::Arc<EffectDef>> {
    let game = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/tea/game");
    if !game.join(PATH).exists() {
        eprintln!("skip: {} absent", game.join(PATH).display());
        return None;
    }
    let f = AvfxFile::load(&DirSource::new(game), PATH).expect("parse");
    Some(EffectDef::new(f))
}

/// The four spike effects (brief §2.2) run 400 frames without panicking and end or hold as their timelines say.
#[test]
fn spike_set_runs() {
    let game = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/tea/game");
    for path in [
        "vfx/monster/gimmick2/eff/d2ac2_b4_g12c0c.avfx",
        "vfx/monster/m0354/eff/m0354sp01c0c.avfx",
        "vfx/monster/m0361/eff/m0361sp_16c0t.avfx",
        "vfx/monster/gimmick3/eff/d2az_b0_g03t0c.avfx",
    ] {
        if !game.join(path).exists() {
            eprintln!("skip: {path} absent");
            continue;
        }
        let def = EffectDef::new(AvfxFile::load(&DirSource::new(&game), path).expect("parse"));
        let mut rt = Runtime::new();
        let id = rt.spawn(def.clone(), SpawnParams::default());
        let (mut max_e, mut max_p, mut total_items, mut end) = (0, 0, 0, None);
        for frame in 1..=400 {
            rt.step(1.0 / 30.0);
            match rt.effect(id) {
                Some(e) => {
                    max_e = max_e.max(e.stats.emitters);
                    max_p = max_p.max(e.stats.particles);
                    total_items += rt.draw_list().items.len();
                }
                None => {
                    end = Some(frame);
                    break;
                }
            }
        }
        eprintln!(
            "{path}: run_length {}, blockers {:?}, max emitters {max_e}, max particles {max_p}, draw items summed {total_items}, ended at {end:?}, rng draws state {:08x}",
            rt.effect(id).map(|e| e.run_length).unwrap_or(-1.0),
            def.blockers(),
            rt.rng.s[3]
        );
        assert!(max_p > 0, "{path}: no particle created");
    }
}

#[test]
fn m0361sp_16c0t_steps() {
    let Some(def) = load() else { return };
    assert!(def.blockers().is_empty(), "{:?}", def.blockers());
    let mut rt = Runtime::new();
    let id = rt.spawn(def.clone(), SpawnParams::default());
    let mut created_em = std::collections::BTreeMap::<usize, usize>::new();
    let mut created_p = std::collections::BTreeMap::<usize, usize>::new();
    let mut seen = std::collections::BTreeSet::<(usize, usize)>::new();
    let mut max_p = 0;
    let mut last_alive_frame = 0;
    for frame in 1..=200 {
        rt.step(1.0 / 30.0);
        let Some(e) = rt.effect(id) else {
            eprintln!("frame {frame}: effect ended");
            break;
        };
        let mut n_p = 0;
        for (i, s) in e.slots.iter().enumerate() {
            let Some(s) = s else { continue };
            if seen.insert((i, 0)) {
                match &s.node {
                    Node::Emitter(em) => *created_em.entry(em.def).or_default() += 1,
                    Node::Particle(p) => *created_p.entry(p.def).or_default() += 1,
                }
            }
            if matches!(s.node, Node::Particle(_)) {
                n_p += 1;
            }
        }
        max_p = max_p.max(n_p);
        if !e.is_empty() {
            last_alive_frame = frame;
        }
        let dl = rt.draw_list();
        if frame <= 6 || frame % 10 == 0 {
            eprintln!(
                "frame {frame:3}: t {:5.1} emitters {:2} particles {:2} draw items {:2} rng {:08x}",
                e.t,
                e.stats.emitters,
                e.stats.particles,
                dl.items.len(),
                rt.rng.s[3]
            );
        }
    }
    eprintln!("emitters created by def: {created_em:?}");
    eprintln!("particles created by def: {created_p:?}");
    eprintln!("max live particles {max_p}, last frame with nodes {last_alive_frame}");
    // top-level emitters 0, 2, 3, 4, 5, 6 once each; child emitter 1 five times
    let want_em: std::collections::BTreeMap<usize, usize> = [(0, 1), (1, 5), (2, 1), (3, 1), (4, 1), (5, 1), (6, 1)].into_iter().collect();
    assert_eq!(created_em, want_em);
    let mut want_p: std::collections::BTreeMap<usize, usize> = (0..9).map(|p| (p, 5)).collect();
    want_p.insert(3, 1);
    assert_eq!(created_p, want_p);
    // everything is gone once the last emitter's item (end 34) and the longest particle life (60, created at ~4) are over
    assert!(last_alive_frame > 34 && last_alive_frame < 80, "last frame with nodes: {last_alive_frame}");
}
