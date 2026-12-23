use super::*;
use xivsim_sim_core::{EntityRef, SimEvent};

fn meta() -> &'static Metadata {
    static DATA: std::sync::OnceLock<Metadata> = std::sync::OnceLock::new();
    DATA.get_or_init(|| super::super::pack::parse(include_bytes!("rules.generated.json")).unwrap())
}

fn configured() -> Config {
    let mut cfg = Config::default();
    let catalog = meta().catalog.clone();
    cfg.prepare(&catalog);
    for fight in ["dsr", "tea"] {
        cfg.enable_all(&catalog, fight, true);
    }
    cfg.delays = [0.; 4];
    cfg
}

fn show(engine: &mut Engine, cfg: &Config, s: Signals, tea: bool) -> [u8; 8] {
    engine.recognize(&meta().encounters, tea, s, cfg, &[]);
    engine.flush();
    engine.hard
}

fn effect(aid: u32) -> StampedEvent {
    StampedEvent {
        frame: 0,
        phase_tick: 0,
        pull_offset: 0.,
        ev: SimEvent::ActionEffect {
            src: EntityRef::Player(Slot::T1),
            aid,
            targets: Vec::new(),
            pos: None,
        },
    }
}

#[test]
fn dsr_does_not_assign_before_reveal_and_uses_the_horizontal_line() {
    let mut engine = Engine::default();
    let cfg = configured();
    for (i, x) in [5., 1., 7., 3., 4., 8., 2., 6.].into_iter().enumerate() {
        engine.party.pos[i] = [x, i as f64];
    }
    let mut marks = Signals {
        doom: 0b0000_0111,
        ..Signals::default()
    };
    assert_eq!(show(&mut engine, &cfg, marks, false), [0; 8]);
    marks.doom |= 8;
    let assigned = show(&mut engine, &cfg, marks, false);
    assert_eq!(assigned, [7, 9, 10, 6, 2, 4, 1, 3]);
    engine.party.pos.swap(0, 1);
    assert_eq!(show(&mut engine, &cfg, marks, false), assigned);
    assert_eq!(show(&mut engine, &cfg, Signals::default(), false), [0; 8]);
}

#[test]
fn meteors_separate_supports_and_dps_and_wroth_pairs_marked_and_unmarked() {
    let cfg = configured();
    let mut e = Engine::default();
    e.party.jobs = [19, 21, 24, 28, 20, 22, 23, 25];
    let mut s = Signals {
        prey: 0b00000101,
        ..Signals::default()
    };
    assert_eq!(show(&mut e, &cfg, s, false), [9, 6, 10, 7, 1, 2, 3, 4]);
    s.prey = 0b00010001;
    assert_eq!(show(&mut e, &cfg, s, false), [0; 8]);
    s = Signals {
        thunder: 0b1010_0000,
        ..Signals::default()
    };
    assert_eq!(show(&mut e, &cfg, s, false), [0, 0, 0, 0, 0, 9, 0, 10]);
    s = Signals {
        stacks: 0b0000_0101,
        spreads: 0b1111_0000,
        ..Signals::default()
    };
    assert_eq!(show(&mut e, &cfg, s, false), [6, 7, 9, 10, 2, 1, 4, 3]);
}

#[test]
fn tea_removes_individual_headmarkers_before_clearing_party_signs() {
    let cfg = configured();
    for cue in [Cue::None, Cue::Wormhole] {
        let mut engine = Engine::default();
        let mut s = Signals {
            cue,
            numbers: [2, 1, 8, 4, 32, 16, 128, 64],
            ..Signals::default()
        };
        let board = show(&mut engine, &cfg, s, true);
        assert_eq!(board, [2, 1, 4, 3, 15, 5, 17, 16]);
        assert_eq!(
            meta().encounters.rules[engine.current.unwrap().rule].id,
            if cue == Cue::None { "LimitCutAM" } else { "WormholeAM" }
        );
        for index in 0..8 {
            s.numbers[index] = 0;
            engine.recognize(
                &meta().encounters,
                true,
                s,
                &cfg,
                &[effect(if index % 2 == 0 { 18484 } else { 19279 })],
            );
            assert_eq!(engine.hard, if index < 7 { board } else { [0; 8] });
        }
    }
}

#[test]
fn tea_water_moves_without_losing_lightning_and_clears_on_gavel() {
    let cfg = configured();
    let mut e = Engine::default();
    let mut s = Signals {
        cue: Cue::Bjcc,
        water: 1,
        lightning: 16,
        ..Signals::default()
    };
    assert_eq!(show(&mut e, &cfg, s, true), [12, 0, 0, 0, 13, 0, 0, 0]);
    s.water = 0;
    assert_eq!(show(&mut e, &cfg, s, true), [12, 0, 0, 0, 13, 0, 0, 0]);
    s.water = 4;
    assert_eq!(show(&mut e, &cfg, s, true), [0, 0, 12, 0, 13, 0, 0, 0]);
    e.recognize(&meta().encounters, true, s, &cfg, &[effect(18492)]);
    assert_eq!(show(&mut e, &cfg, s, true), [0; 8]);
}

#[test]
fn tea_marks_crystals_and_both_projections_in_tether_order() {
    let cfg = configured();
    let mut e = Engine::default();
    let crystal = Signals {
        cue: Cue::Inception,
        crystals: 0b00001111,
        ..Signals::default()
    };
    assert_eq!(show(&mut e, &cfg, crystal, true), [0, 0, 0, 0, 1, 2, 3, 4]);
    for (cue, resolve, expected) in [
        (Cue::Alpha, 18569, [13, 12, 1, 2, 3, 6, 7, 8]),
        (Cue::Beta, 18566, [14, 12, 11, 13, 7, 6, 10, 9]),
    ] {
        let mut s = Signals {
            cue,
            projections: [128, 64, 32, 16, 8, 4, 2, 1],
            ..Signals::default()
        };
        assert_eq!(show(&mut e, &cfg, s, true), expected);
        s.projections = [0; 8];
        assert_eq!(show(&mut e, &cfg, s, true), expected);
        e.recognize(&meta().encounters, true, s, &cfg, &[effect(resolve)]);
        assert_eq!(e.hard, [0; 8]);
    }
}

#[test]
fn tea_only_uses_revealed_milestones_and_the_right_status_groups() {
    let cfg = configured();
    let mut e = Engine::default();
    let calls = [(14, "inception_formation"), (40, "wormhole_formation")];
    assert_eq!(meta().encounters.milestone("p3", 5, calls.into_iter()), (Cue::Bjcc, 14));
    assert_eq!(
        meta().encounters.milestone("p3", 14, calls.into_iter()),
        (Cue::Inception, 40)
    );
    let mut s = Signals {
        cue: Cue::Bjcc,
        house: 3,
        restraining: 12,
        aggravated: 48,
        ..Signals::default()
    };
    assert_eq!(show(&mut e, &cfg, s, true), [6, 7, 9, 10, 12, 11, 1, 2]);
    s.cue = Cue::PostCrystals;
    s.house = 0;
    s.sentence = 1;
    assert_eq!(show(&mut e, &cfg, s, true), [12, 1, 9, 10, 6, 7, 2, 3]);
    s = Signals {
        cue: Cue::Final,
        light_beacon: 1,
        light: 14,
        dark_beacon: 16,
        dark: 224,
        ..Signals::default()
    };
    assert_eq!(show(&mut e, &cfg, s, true), [12, 1, 2, 3, 14, 6, 7, 8]);
}

#[test]
fn delay_self_only_soft_markers_and_seek_reset() {
    let mut cfg = configured();
    cfg.delays = [1., 1., 0.2, 0.2];
    let mut e = Engine::default();
    let s = Signals {
        thunder: 3,
        ..Signals::default()
    };
    assert_eq!(show(&mut e, &cfg, s, false), [0; 8]);
    e.tick = TICK_HZ as u64;
    e.flush();
    assert_eq!(e.hard, [9, 0, 0, 0, 0, 0, 0, 0]);
    e.reset();
    e.tick *= 2;
    e.flush();
    assert_eq!(e.hard, [0; 8]);
    e.party.viewer = 1;
    cfg.delays = [0.; 4];
    cfg.soft = true;
    cfg.modules.get_mut("ChainLightningAm").unwrap().only_me = true;
    assert_eq!(show(&mut e, &cfg, s, false), [0; 8]);
    assert_eq!(e.soft, [0, 10, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn corrupt_module_and_invalid_signs_do_not_break_settings_or_remove_presets() {
    let c = meta().catalog.clone();
    let mut cfg = configured();
    let m = cfg.modules.get_mut("WrothAM").unwrap();
    m.set_sign(0, 7);
    assert_eq!(&m.signs[..2], &[7, 6]);
    m.custom.insert("mine".into(), m.signs.clone());
    m.signs = vec![255; 8];
    m.start = usize::MAX;
    cfg.prepare(&c);
    let m = cfg.modules.get_mut("WrothAM").unwrap();
    assert!(m.start < 8 && m.signs.iter().all(|&s| s < SIGNS.len() as u8));
    m.select(c.find("WrothAM").unwrap(), "mine");
    assert_eq!(&m.signs[..2], &[7, 6]);
    let invalid = serde_json::json!({"modules":{"unknown":{"signs":true}}});
    assert!(super::super::read_config(invalid).unwrap().modules.is_empty());
}
