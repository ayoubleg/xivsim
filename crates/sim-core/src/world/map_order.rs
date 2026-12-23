//! Level orders a script sends at run time (`map_order(index, state, flag, after_s)`): the MapEffect packet of the game
//! whose slot is not known when the pack is written (DSR's eye of Sanctity of the Ward: the slot is the bearing of a choice).
//!
//! The static orders of a pack (`phases/<p>/decor.toml` `[[order]]`) stay as they are; these are their run-time twin. The
//! engine knows no fight: a record is the packet's raw values and the phase tick it comes due at. It is part of the client
//! view (`WorldView::map_orders`, the host sends it with every delta like the weather), a pure function of the run: a client
//! merges the records with the pack's orders, so a pause, a seek back or a retry shows the same level (the records are rebuilt
//! by the run). No rule reads it.

use serde::{Deserialize, Serialize};

use crate::TICK_HZ;

use super::World;

/// One order: at `tick` (phase tick of `phase`), the managed group `index` gets the packet's `state` and `flag` (raw values,
/// as `[[order]]` of a `decor.toml`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapOrderRec {
    pub phase: u8,
    pub tick: u64,
    pub index: u8,
    pub state: u16,
    pub flag: u16,
}

impl World {
    /// `map_order(index, state, flag, after_s)`: the order comes due `after_s` seconds after the timeline entry that made the
    /// call (the call comes `entry_lag` ticks after its entry, like the pack's orders anchored on the same entry). An exact
    /// repeat is kept once. Returns false (nothing recorded) for a repeat.
    pub fn add_map_order(&mut self, index: u8, state: u16, flag: u16, after_s: f64) -> bool {
        let now = self.clock.phase_tick.saturating_sub(self.clock.entry_lag);
        let tick = now + (after_s.max(0.0) * f64::from(TICK_HZ)).round() as u64;
        let rec = MapOrderRec { phase: self.clock.phase, tick, index, state, flag };
        if self.map_orders.contains(&rec) {
            return false;
        }
        self.map_orders.push(rec);
        true
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_order_comes_due_after_the_entry_that_called_it() {
        let mut w = crate::tests::world();
        w.clock.phase = 1;
        w.clock.phase_tick = 5700;
        w.clock.entry_lag = 2;
        assert!(w.add_map_order(5, 1, 2, 8.25));
        // 5698 + 8.25 s x 60 = 495 ticks
        assert_eq!(w.map_orders[0], super::MapOrderRec { phase: 1, tick: 5698 + 495, index: 5, state: 1, flag: 2 });
        // the same order twice: once; another value: a second record; a negative delay counts as none
        assert!(!w.add_map_order(5, 1, 2, 8.25));
        assert!(w.add_map_order(5, 32, 64, -3.0));
        assert_eq!(w.map_orders.len(), 2);
        assert_eq!(w.map_orders[1].tick, 5698);
    }
}
