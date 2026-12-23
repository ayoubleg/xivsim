//! Presentation of party members sharing the same strategy waypoint.
//! Keep the simulation, ground effects and the local player's feet exact.
use xivsim_sim_core::view::{PlayerView, WorldView};
use xivsim_sim_core::{Pilot, Slot, Vec2};

/// Nearby party members, fading continuously as they leave the stack. A
/// smooth falloff avoids snapping between two positions at the edge.
pub(crate) fn neighbours<'a>(view: &'a WorldView, p: &'a PlayerView) -> impl Iterator<Item = (Slot, f64)> + 'a {
    view.players.iter().filter(move |q| q.slot != p.slot)
        .filter_map(move |q| {
            let d2 = (p.pos - q.pos).length_squared() + (p.y - q.y).powi(2);
            let t = ((1.0 - d2) / 0.91).clamp(0.0, 1.0);
            (t > 0.).then_some((q.slot, t * t * (3.0 - 2.0 * t)))
        })
}

/// Stable per seat, irrespective of party sorting, target, tick or client.
/// A pair moves less than a full stack. Never change a command or snapshot.
pub(crate) fn drawn_pos(view: &WorldView, p: &PlayerView) -> Vec2 {
    if p.pilot != Pilot::Bot {
        return p.pos;
    }
    const OFFSET: [Vec2; 8] = [
        Vec2::new(-0.19, -0.29), Vec2::new(0.15, -0.32),
        Vec2::new(0.29, 0.15), Vec2::new(-0.25, 0.23),
        Vec2::new(-0.34, -0.02), Vec2::new(0.32, -0.12),
        Vec2::new(-0.05, 0.04), Vec2::new(0.08, 0.34),
    ];
    let n: f64 = neighbours(view, p).map(|(_, weight)| weight).sum();
    p.pos + OFFSET[p.slot.index()] * (0.32 * n.min(1.0) + 0.68 * (n / 6.0).min(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_sim_core::{RunConfig, RunMode, World};

    #[test]
    fn a_stack_spreads_bots_only_and_keeps_stable_slots() {
        let w = World::new(RunConfig::new(RunMode::FullPull, "lpdu"), &Default::default());
        let mut v = WorldView::of(&w);
        for p in &mut v.players {
            p.pilot = Pilot::Bot;
            p.pos = Vec2::new(100., 100.);
            p.y = 0.;
        }
        assert_eq!(v.players.len(), 8);
        let mut drawn = [Vec2::ZERO; 8];
        for p in &v.players {
            let pos = drawn_pos(&v, p);
            assert!(!drawn.contains(&pos));
            assert!((pos - p.pos).length() < 0.36);
            drawn[p.slot.index()] = pos;
        }
        v.players.reverse();
        for p in &v.players {
            assert_eq!(drawn_pos(&v, p), drawn[p.slot.index()]);
        }
        v.players[0].pilot = Pilot::Human;
        assert_eq!(drawn_pos(&v, &v.players[0]), v.players[0].pos);
        v.players[1].pos.x += 1.0;
        assert_eq!(drawn_pos(&v, &v.players[1]), v.players[1].pos);
    }
}
