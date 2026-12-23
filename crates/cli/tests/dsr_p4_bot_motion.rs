//! LPDU Eyes: repeated move decisions must leave a settled bot in place.

use std::{path::PathBuf, sync::Arc};

use xivsim_cli::run::PackLoc;
use xivsim_sim_core::{EntityRef, RunConfig, RunMode, Sim, SimEvent, Slot, Vec2, TICK_HZ};
use xivsim_sim_script::ScriptHost;

const MIRAGE_DIVE_HIT: u32 = 26820;
const BLUE_EYE: Vec2 = Vec2::new(90.0, 100.0);
const HUDDLE_AND_CORNERS: [Vec2; 8] = [
    BLUE_EYE,
    BLUE_EYE,
    Vec2::new(95.7, 95.8),
    Vec2::new(95.8, 104.0),
    BLUE_EYE,
    BLUE_EYE,
    Vec2::new(89.4, 93.3),
    Vec2::new(88.6, 106.2),
];

#[derive(Clone, Copy)]
struct ShortStep {
    tick: u64,
    direction: Vec2,
    reversed: bool,
}

#[test]
fn p4_bots_stay_settled_and_still_move_for_mirage_dive() {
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
        RunMode::Phase {
            phase: "p4".into(),
            start: "pull".into(),
        },
        "lpdu",
    );
    cfg.seed = 42;
    let mut sim = Sim::start(defs, cfg, &mut host).unwrap();
    let mut short_steps = [None::<ShortStep>; 8];
    let mut first_dive_centres = Vec::new();
    let mut reached_swap_spots = [false; 2];
    let mut soul_effects = [0; 2];
    let mut saw_lock = false;

    for _ in 0..(TICK_HZ as usize * 63) {
        let before = Slot::ALL.map(|seat| {
            let p = sim.world.player(seat);
            (p.pos, p.nav.at_target, sim.world.walk_goal(seat))
        });
        let step = sim.step(&[], &mut host);
        assert!(step.script_error.is_none(), "{:?}", step.script_error);
        let now = sim.world.now();
        let tick = sim.world.clock.run_tick;

        for seat in Slot::ALL {
            let i = seat.index();
            let p = sim.world.player(seat);
            let (last_pos, was_settled, goal) = before[i];
            let player = EntityRef::Player(seat);
            if (3.1..3.2).contains(&now) {
                assert!(sim.world.has_status(player, "soul_of_friendship"));
                assert!(sim.world.has_status(player, "soul_of_devotion"));
            }
            if (19.5..62.0).contains(&now) {
                let mut links = sim.world.tethers.iter().filter(|t| t.src == player && matches!(t.tether, 51 | 52));
                let link = links.next().expect("missing eye link");
                assert!(links.next().is_none(), "{seat:?} has two eye links at {now}s");
                // has_status also sees effects queued for removal this frame.
                let active = sim.world.statuses(player);
                assert_eq!(link.tether == 52, active.iter().any(|s| s.sid == 2775));
                assert_eq!(link.tether == 51, active.iter().any(|s| s.sid == 2776));
                if let Some(lock) = active.iter().find(|s| s.sid == 2777) {
                    assert_eq!(lock.duration, 2.0);
                    saw_lock = true;
                }
            }
            if (38.0..41.0).contains(&now) {
                let expected = HUDDLE_AND_CORNERS[i];
                assert!(
                    !p.dead && p.nav.at_target && p.pos.distance(expected) < 0.3,
                    "{seat:?} unsettled at {:.2}s: expected {expected:?}, got {:?}",
                    now,
                    p.pos,
                );
                assert!(
                    p.pos.distance(last_pos) < 0.02,
                    "{seat:?} moved at its waiting spot at {now:.2}s",
                );
            }
            if p.dead
                || !was_settled
                || !p.nav.at_target
                || goal.is_none()
                || goal != sim.world.walk_goal(seat)
            {
                short_steps[i] = None;
                continue;
            }
            let delta = p.pos - last_pos;
            let distance = delta.length();
            if distance < 0.02 {
                continue;
            }
            if distance > 0.2 {
                short_steps[i] = None;
                continue;
            }
            // A reissued order used to produce one short step about every half
            // second. Two reversals at the same goal distinguish the repeating
            // pattern from a single adjustment.
            let direction = delta / distance;
            let previous = short_steps[i].filter(|last| tick - last.tick <= TICK_HZ as u64 * 2 / 3);
            let reversed = previous.is_some_and(|last| last.direction.dot(direction) < -0.5);
            assert!(
                !(reversed && previous.is_some_and(|last| last.reversed)),
                "{seat:?} alternated through stationary steps at {now:.2}s near {goal:?}"
            );
            short_steps[i] = Some(ShortStep {
                tick,
                direction,
                reversed,
            });
        }

        for event in sim.drain_events() {
            if let SimEvent::ActionEffect { aid: aid @ (26821 | 26822), targets, .. } = &event.ev {
                assert_eq!(targets.len(), 1);
                assert_eq!(matches!(targets[0], EntityRef::Player(_)), *aid == 26821);
                soul_effects[(*aid - 26821) as usize] += 1;
            }
            if (45.0..46.0).contains(&now) {
                if let SimEvent::ActionEffect {
                    aid: MIRAGE_DIVE_HIT,
                    pos: Some(centre),
                    ..
                } = event.ev
                {
                    first_dive_centres.push(centre);
                    first_dive_centres.sort_by(|a, b| a.z.total_cmp(&b.z));
                }
            }
        }
        if (47.0..50.5).contains(&now) && first_dive_centres.len() == 2 {
            for (i, tank) in [Slot::T1, Slot::T2].into_iter().enumerate() {
                let player = sim.world.player(tank);
                reached_swap_spots[i] |= !player.dead
                    && sim.world.has_status(EntityRef::Player(tank), "clawbound")
                    && player.pos.distance(first_dive_centres[i]) < 0.3;
            }
        }
        if now >= 62.0 || step.ended {
            break;
        }
    }

    assert!(sim.world.now() >= 62.0, "phase ended before the last dive");
    assert_eq!(soul_effects, [1, 1]);
    assert!(saw_lock);
    assert_eq!(
        first_dive_centres.len(),
        2,
        "expected two first-dive impacts"
    );
    assert_eq!(
        reached_swap_spots, [true; 2],
        "both tanks should take a red link and reach a dive spot"
    );
}
