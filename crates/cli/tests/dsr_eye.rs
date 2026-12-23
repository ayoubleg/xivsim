//! DSR P2, the eye of Sanctity of the Ward: the mechanic sends three level orders (`map_order`) on the slot = bearing of the
//! eye / 45, the bearing being the pack's own choice (`p2_sanctity_thordan` + 45 x (1 + `p2_eye_offset`)), at the instants the
//! replays measured after the begincast (8.25 / 17.73 / 18.64 s). One run per value of the choice, no hidden draw.

use std::path::PathBuf;
use std::sync::Arc;

use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{ChoiceSetting, RunConfig, RunMode, Sim};
use xivsim_sim_script::ScriptHost;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn dsr_eye_orders_follow_the_choice() {
    let loc = PackLoc::new(root().join("../../packs/dsr"), Some(root().join("../../packs/common")));
    let Ok(pack) = loc.load() else { return };
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));
    let cast = defs.phases.iter().find(|p| p.id == "p2").unwrap().entries.iter().find(|e| e.call == "sanctity_cast").unwrap().fire_tick;
    let mut seen = std::collections::BTreeSet::new();
    for thordan in 0..8u32 {
        for off in 0..7u32 {
            let mut cfg = RunConfig::new(RunMode::Mechanic { phase: "p2".into(), mechanic: "sanctity".into() }, "lpdu");
            cfg.choices.insert("p2_sanctity_thordan".into(), ChoiceSetting::Fixed(thordan));
            cfg.choices.insert("p2_eye_offset".into(), ChoiceSetting::Fixed(off));
            let mut sim = Sim::start(defs.clone(), cfg, &mut host).unwrap();
            // the entry is a few seconds into the mechanic: run until the call has been made
            for _ in 0..1200 {
                let r = sim.step(&[], &mut host);
                assert!(r.script_error.is_none(), "{:?}", r.script_error);
                if !sim.world.map_orders.is_empty() {
                    break;
                }
            }
            let want = ((thordan + 1 + off) % 8) as u8;
            let got: Vec<_> = sim.world.map_orders.iter().map(|o| (o.index, o.state, o.flag)).collect();
            assert_eq!(got, vec![(want, 1, 2), (want, 1, 16), (want, 32, 64)], "thordan {thordan} offset {off}");
            let at: Vec<i64> = sim.world.map_orders.iter().map(|o| o.tick as i64 - cast as i64).collect();
            // 8.25 / 17.73 / 18.64 s after the cast entry, to the tick (the call comes entry_lag ticks after it, subtracted)
            assert_eq!(at, vec![495, 1064, 1118], "{at:?}");
            seen.insert(want);
        }
    }
    assert_eq!(seen.len(), 8, "every slot is reachable");
}

/// P5 (Death of the Heavens): the same triplet on the slot of the choice `p5_eye`, 10.85 / 34.28 / 35.32 s after the cast.
#[test]
fn dsr_p5_eye_orders_follow_the_choice() {
    let loc = PackLoc::new(root().join("../../packs/dsr"), Some(root().join("../../packs/common")));
    let Ok(pack) = loc.load() else { return };
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));
    let cast = defs.phases.iter().find(|p| p.id == "p5").unwrap().entries.iter().find(|e| e.call == "death_cast").unwrap().fire_tick;
    for eye in 0..8u32 {
        let mut cfg = RunConfig::new(RunMode::Phase { phase: "p5".into(), start: "death".into() }, "lpdu");
        cfg.choices.insert("p5_eye".into(), ChoiceSetting::Fixed(eye));
        let mut sim = Sim::start(defs.clone(), cfg, &mut host).unwrap();
        for _ in 0..600 {
            let r = sim.step(&[], &mut host);
            assert!(r.script_error.is_none(), "{:?}", r.script_error);
            if !sim.world.map_orders.is_empty() {
                break;
            }
        }
        let got: Vec<_> = sim.world.map_orders.iter().map(|o| (o.index, o.state, o.flag)).collect();
        assert_eq!(got, vec![(eye as u8, 1, 2), (eye as u8, 1, 16), (eye as u8, 32, 64)], "eye {eye}");
        let at: Vec<i64> = sim.world.map_orders.iter().map(|o| o.tick as i64 - cast as i64).collect();
        assert_eq!(at, vec![651, 2057, 2119], "{at:?}");
    }
}
