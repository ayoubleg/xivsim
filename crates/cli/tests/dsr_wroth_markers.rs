//! Wroth exposes debuffs to clients. Only a local plugin may assign signs.

use std::{path::PathBuf, sync::Arc};
use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{view::WorldView, RunConfig, RunMode, Sim};
use xivsim_sim_script::ScriptHost;

#[test]
fn wroth_exposes_debuffs_without_assigning_party_signs() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    if !root.join("dsr/pack.toml").is_file() {
        return;
    }
    let pack = PackLoc::new(root.join("dsr"), Some(root.join("common")))
        .load()
        .unwrap();
    let defs = Arc::new(pack.run_defs("lpdu").unwrap());
    let mut host = ScriptHost::load(&pack, "lpdu").unwrap_or_else(|e| panic!("{e:#?}"));
    let mut cfg = RunConfig::new(
        RunMode::Mechanic {
            phase: "p6".into(),
            mechanic: "wroth".into(),
        },
        "lpdu",
    );
    cfg.seed = 2;
    let mut sim = Sim::start(defs.clone(), cfg, &mut host).unwrap();
    for at in [66.5, 67., 89.5, 89.75] {
        while sim.world.now() < at {
            let before = sim.world.clock.phase_tick;
            let step = sim.step(&[], &mut host);
            assert!(step.script_error.is_none(), "{:?}", step.script_error);
            assert!(sim.world.clock.phase_tick > before, "stopped before {at}");
        }
        let view = WorldView::of(&sim.world);
        assert_eq!(view.fail_count, 0, "{:?}", view.fails);
        assert!(!view.options.contains_key("wroth_automarkers"));
        assert!(!view
            .headmarkers
            .iter()
            .any(|h| h.marker.as_deref().is_some_and(|s| s.starts_with("party:"))));
        let count = |id| {
            view.players
                .iter()
                .filter(|p| p.statuses.iter().any(|s| s.sid == id))
                .count()
        };
        let during = (67.0..=89.5).contains(&at);
        assert_eq!((count(2758), count(2759)), if during { (4, 2) } else { (0, 0) });
    }
}
