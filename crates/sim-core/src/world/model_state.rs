//! Model states of NPCs (`model_state(key, state, after_s)` in scripts): the game's `SetModelState` actor control (packet 0x3f of the
//! replays), which makes an actor play another resting clip (DSR: the knights' kneeling and standing poses, Thordan's).
//!
//! The engine knows no fight and no clip: a record is the NPC, the state number (the game's `ModelState` row; 0 = the normal
//! rest) and the phase tick it comes due at. Like the level orders it is part of the client view (`WorldView::model_states`, the host
//! sends it with every delta), a pure function of the run: a display looks up the state in force at its clock, so a pause, a seek back
//! or a retry shows the same poses (the records are rebuilt by the run). No rule reads it.

use serde::{Deserialize, Serialize};

use crate::types::NpcId;
use crate::TICK_HZ;

use super::World;

/// One call: from `tick` (phase tick of `phase`) the NPC `npc` is in model state `state`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelStateRec {
    pub phase: u8,
    pub tick: u64,
    pub npc: NpcId,
    pub state: u16,
}

impl ModelStateRec {
    /// The model state of `npc` at (`phase`, `tick`): that of its latest record due by then (the latest call at equal ticks), 0 without one.
    pub fn state_of(recs: &[ModelStateRec], npc: NpcId, phase: u8, tick: u64) -> u16 {
        recs.iter()
            .filter(|r| r.npc == npc && (r.phase, r.tick) <= (phase, tick))
            .max_by_key(|r| (r.phase, r.tick)) // the last of equal keys: calls are in order
            .map_or(0, |r| r.state)
    }

    /// What a display still needs at (`phase`, `tick`): the records not yet due and, per NPC, the one in force (nothing when that one is the
    /// normal rest, state 0). The view carries this, so it stays short once the poses are over.
    pub fn needed(recs: &[ModelStateRec], phase: u8, tick: u64) -> Vec<ModelStateRec> {
        let due = |r: &ModelStateRec| (r.phase, r.tick) <= (phase, tick);
        let mut out = Vec::new();
        for (i, r) in recs.iter().enumerate() {
            let in_force = due(r) && !recs[i + 1..].iter().any(|x| x.npc == r.npc && due(x) && (x.phase, x.tick) >= (r.phase, r.tick));
            if !due(r) || (in_force && r.state != 0) {
                out.push(*r);
            }
        }
        out
    }
}

impl World {
    /// `model_state(key, state, after_s)`: the state comes due `after_s` seconds after the timeline entry that made the call (the
    /// call comes `entry_lag` ticks after its entry, like `add_map_order`). An exact repeat is kept once; returns false for it.
    pub fn add_model_state(&mut self, npc: NpcId, state: u16, after_s: f64) -> bool {
        let now = self.clock.phase_tick.saturating_sub(self.clock.entry_lag);
        let tick = now + (after_s.max(0.0) * f64::from(TICK_HZ)).round() as u64;
        let rec = ModelStateRec { phase: self.clock.phase, tick, npc, state };
        if self.model_states.contains(&rec) {
            return false;
        }
        self.model_states.push(rec);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_comes_due_after_the_entry_that_called_it_and_the_latest_one_holds() {
        let mut w = crate::tests::world();
        let a = NpcId { index: 3, gen: 0 };
        let b = NpcId { index: 4, gen: 0 };
        w.clock.phase = 2;
        w.clock.phase_tick = 1000;
        w.clock.entry_lag = 2;
        assert!(w.add_model_state(a, 5, 0.25)); // due 998 + 15
        assert!(!w.add_model_state(a, 5, 0.25));
        assert!(w.add_model_state(a, 0, 30.0)); // due 998 + 1800
        assert!(w.add_model_state(b, 27, -1.0)); // a negative delay counts as none
        let r = &w.model_states;
        assert_eq!(r.len(), 3);
        assert_eq!((r[0].tick, r[1].tick, r[2].tick), (1013, 2798, 998));
        assert_eq!(ModelStateRec::state_of(r, a, 2, 1012), 0);
        assert_eq!(ModelStateRec::state_of(r, a, 2, 1013), 5);
        assert_eq!(ModelStateRec::state_of(r, a, 2, 2797), 5);
        assert_eq!(ModelStateRec::state_of(r, a, 2, 2798), 0);
        assert_eq!(ModelStateRec::state_of(r, b, 2, 998), 27);
        // an earlier phase has not seen it yet, a later one has
        assert_eq!(ModelStateRec::state_of(r, b, 1, 9999), 0);
        assert_eq!(ModelStateRec::state_of(r, b, 3, 0), 27);
        // the view keeps the future records and the one in force of each NPC, nothing for a NPC back at the normal rest
        let keep = |tick| ModelStateRec::needed(r, 2, tick).iter().map(|x| (x.npc.index, x.state)).collect::<Vec<_>>();
        assert_eq!(keep(0), vec![(3, 5), (3, 0), (4, 27)]);
        assert_eq!(keep(1013), vec![(3, 5), (3, 0), (4, 27)]);
        assert_eq!(keep(2798), vec![(4, 27)]);
    }

    /// The view carries the actions of the last 20 s of the phase (what a display handed the state by a jump builds the hits and
    /// the animations still going from), none of an earlier phase and none that is older.
    #[test]
    fn the_view_carries_the_actions_of_the_last_seconds_of_the_phase() {
        use crate::view::WorldView;
        use crate::{EntityRef, SimEvent};
        let mut w = crate::tests::world();
        let src = EntityRef::Npc(NpcId { index: 1, gen: 0 });
        let at = |w: &mut World, phase: u8, tick: u64, aid: u32| {
            w.clock.phase = phase;
            w.clock.phase_tick = tick;
            w.emit(SimEvent::ActionEffect { src, aid, targets: Vec::new(), pos: None });
        };
        at(&mut w, 0, 500, 1);
        at(&mut w, 1, 100, 2);
        at(&mut w, 1, 900, 3);
        at(&mut w, 1, 1400, 4);
        let aids = |w: &World| WorldView::of(w).recent_actions.iter().filter_map(|e| if let SimEvent::ActionEffect { aid, .. } = e.ev { Some(aid) } else { None }).collect::<Vec<_>>();
        // phase 0 is gone with the phase change; the one at 100 is 1300 ticks old at 1400: out of the 20 s (1200 ticks)
        w.clock.phase_tick = 1400;
        assert_eq!(aids(&w), vec![3, 4]);
        // the window slides with the clock: at 2200 only the event at 1400 is within 1200 ticks
        w.clock.phase_tick = 2200;
        assert_eq!(aids(&w), vec![4]);
        w.clock.phase_tick = 2700;
        assert!(aids(&w).is_empty());
        // another phase shows none
        w.clock.phase = 2;
        w.clock.phase_tick = 1400;
        assert!(aids(&w).is_empty());
    }
}
