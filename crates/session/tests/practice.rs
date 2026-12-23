//! Interactive practice on the actual pack scripts, including draws made ahead of the mechanic.
#![cfg(feature = "packs")]

use std::path::Path;
use std::sync::Arc;
use xivsim_session::{pack_run, Host, HostConfig, HostCtl, RunRequest};
use xivsim_sim_core::{ChoiceSetting, DrawSource, RunMode, TICK_HZ};

fn practice(req: RunRequest) -> Host {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs").join(&req.pack);
    let pack = xivsim_pack::mount_dir(path).expect("training pack");
    let config = HostConfig { practice_rewinds: true, ..HostConfig::default() };
    let mut host = Host::new(config, pack_run::library_of(Arc::new(pack)));
    host.set_seed_source(Box::new(|| 42)); // repeat the seed to exercise duplicate prevention
    host.control(HostCtl::StartRun(req)).unwrap();
    host.control(HostCtl::Pause).unwrap();
    host
}

fn jump(host: &mut Host, seconds: f64) {
    let tick = (seconds * f64::from(TICK_HZ)).round() as u64;
    host.control(HostCtl::SeekTo { tick }).unwrap();
    while host.time_state().seeking {
        host.poll(0.0);
    }
    assert_eq!(host.time_state().tick, tick);
    assert!(host.time_state().paused);
}

#[test]
fn dsr_swords_only_change_sides_after_the_marks() {
    let positions = |swords| {
        let mode = RunMode::Phase { phase: "p2".into(), start: "pull".into() };
        let mut req = RunRequest::new("dsr", mode, "lpdu");
        req.choices.insert("p2_swords".into(), ChoiceSetting::Fixed(swords));
        let mut host = practice(req);
        jump(&mut host, 103.55); // Zephirin visible, swords at 103.58
        let before = host.sim().unwrap().world.players.each_ref().map(|p| p.pos);
        jump(&mut host, 110.5); // before the first Sacred Sever
        (before, host.sim().unwrap().world.players.each_ref().map(|p| p.pos))
    };
    let (a, default) = positions(0); // MT / OT
    let (b, swap) = positions(23); // H2 / H1
    assert_eq!(a, b);
    let changed: Vec<_> = (0..8).filter(|&i| default[i] != swap[i]).collect();
    assert_eq!(changed, [2, 3]);
}

#[test]
fn dsr_rewind_rebuilds_meteor_assignments_and_keeps_sanctity() {
    let mode = RunMode::Phase { phase: "p2".into(), start: "pull".into() };
    let mut req = RunRequest::new("dsr", mode, "lpdu");
    req.choices.insert("p2_meteor_class".into(), ChoiceSetting::Fixed(0));
    for key in ["set", "slot_n", "slot_e", "slot_s", "slot_w", "inner"] {
        req.choices.insert(format!("p2_tw_{key}"), ChoiceSetting::Fixed(0));
    }
    let mut host = practice(req);
    let before = host.sim().unwrap().snapshot();
    let original = &before.script.mech.as_map().unwrap()["meteors"];
    jump(&mut host, 127.0);
    let adjusted = host.sim().unwrap().world.players.each_ref().map(|p| p.pos);
    jump(&mut host, 122.0);
    let home = host.sim().unwrap().world.players.each_ref().map(|p| p.pos);
    assert!(host.sim().unwrap().world.choices.practice_rolls.is_empty());
    jump(&mut host, 117.15);
    let rerolled = host.sim().unwrap().snapshot();
    assert_ne!(&rerolled.script.mech.as_map().unwrap()["meteors"], original);
    assert_eq!(rerolled.choice_value("p2_meteor_class"), Some(0));
    assert_eq!(rerolled.choice_value("p2_swords"), before.choice_value("p2_swords"));
    let pair = rerolled.choices.resolved["p2_meteor_supports"];
    assert_eq!(pair.source, DrawSource::Rng);
    assert_ne!(pair.value, before.choices.resolved["p2_meteor_supports"].value);
    assert_eq!(host.time_state().branch_end, None);
    jump(&mut host, 122.0);
    // Both branches must take the same route until Prey appears at 122.01.
    assert_eq!(home, host.sim().unwrap().world.players.each_ref().map(|p| p.pos));
    jump(&mut host, 127.0);
    assert_ne!(adjusted, host.sim().unwrap().world.players.each_ref().map(|p| p.pos));
    jump(&mut host, 120.0);
    assert_eq!(host.sim().unwrap().world.choice_value("p2_meteor_supports"), Some(pair.value));
}

#[test]
fn tea_direct_start_rerolls_at_zero_and_respects_a_new_lock() {
    let mode = RunMode::Mechanic { phase: "p1".into(), mechanic: "protean_1".into() };
    let mut host = practice(RunRequest::new("tea", mode, "lpdu"));
    let key = "p1_tornado1";
    let first = host.sim().unwrap().world.choice_value(key).unwrap();
    jump(&mut host, 3.0);
    jump(&mut host, 0.0);
    let next = host.sim().unwrap().world.choice_value(key).unwrap();
    assert_ne!(first, next);
    assert_eq!(host.sim().unwrap().world.clock.phase_tick, 63 * u64::from(TICK_HZ));
    host.control(HostCtl::SetChoice { key: key.into(), setting: ChoiceSetting::Fixed(first) }).unwrap();
    jump(&mut host, 3.0);
    jump(&mut host, 0.0);
    assert_eq!(host.sim().unwrap().world.choice_value(key), Some(first));
    assert_eq!(host.run_config().unwrap().choices[key], ChoiceSetting::Fixed(first));
}
