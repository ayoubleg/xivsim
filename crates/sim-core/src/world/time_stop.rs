//! Time stops: a window of a phase during which the players cannot move and the display holds the level still.
//!
//! The pack opens a window from a script (`time_stop(from_s, to_s, exempt_keys)`, relative to the call); the engine knows
//! no fight. The host owns the rule (players are locked in [`World::players_locked`]); the window is part of the client view
//! (`WorldView::time_stops`) so a display holds what it draws from the same ticks. Everything is a function of the phase
//! tick, never of a state accumulated while running: a pause, a speed change or a seek shows the same thing.

use serde::{Deserialize, Serialize};

use crate::TICK_HZ;

use super::World;

/// One window of one phase, in phase ticks: `from <= tick < to`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeStop {
    pub phase: u8,
    pub from: u64,
    pub to: u64,
    /// keys of the NPCs the stop does not touch (they keep moving and playing their effects); every other actor and the level hold
    pub exempt: Vec<String>,
}

/// The weather of the territory as the scripts last set it (`weather(id, transition_s)`): the id is the entry of the
/// territory's environment file a display shows. Part of the client view; a function of the run tick (`at_run_tick` is
/// the tick of the change, a display blends from `from` over `transition_s`), so a pause or a seek shows the same thing.
/// No rule reads it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Weather {
    pub id: u32,
    /// the weather it replaced (`None`: the first one set in this run, shown at once)
    pub from: Option<u32>,
    pub at_run_tick: u64,
    pub transition_s: f64,
}

impl World {
    /// `weather(id, transition_s)`: the weather changes now. Setting the current id again changes nothing.
    pub fn set_weather(&mut self, id: u32, transition_s: f64) {
        if self.weather.is_some_and(|w| w.id == id) {
            return;
        }
        let from = self.weather.map(|w| w.id);
        self.weather = Some(Weather { id, from, at_run_tick: self.clock.run_tick, transition_s: transition_s.max(0.0) });
    }
}

impl TimeStop {
    pub fn contains(&self, tick: u64) -> bool {
        (self.from..self.to).contains(&tick)
    }
}

/// The window of `stops` (of `phase`) that holds the phase tick `tick`.
pub fn window_at(stops: &[TimeStop], phase: u8, tick: u64) -> Option<&TimeStop> {
    stops.iter().find(|s| s.phase == phase && s.contains(tick))
}

/// The clock of a held display, in phase seconds: `t` minus the time the stops of `phase` have held up to `t`, so it stands
/// still inside a window, and the first instant after it continues from where the window began. A pure function of `t`.
pub fn held_clock(stops: &[TimeStop], phase: u8, t: f64) -> f64 {
    let hz = f64::from(TICK_HZ);
    let mut out = t;
    for s in stops.iter().filter(|s| s.phase == phase) {
        let (a, b) = (s.from as f64 / hz, s.to as f64 / hz);
        if t > a {
            out -= t.min(b) - a;
        }
    }
    out
}

impl World {
    /// `time_stop` of the scripts: a window from `from_s` to `to_s` seconds after now (phase time), exempting the NPCs with
    /// these keys. An empty or reversed window is ignored.
    pub fn add_time_stop(&mut self, from_s: f64, to_s: f64, exempt: Vec<String>) {
        let hz = f64::from(TICK_HZ);
        // counted from the timeline entry's own tick (the call comes `entry_lag` ticks after it), like the decor orders the
        // pack anchors on the same entry
        let now = self.clock.phase_tick.saturating_sub(self.clock.entry_lag);
        let tick = |s: f64| now + (s.max(0.0) * hz).round() as u64;
        let (from, to) = (tick(from_s), tick(to_s));
        if to <= from {
            return;
        }
        let w = TimeStop { phase: self.clock.phase, from, to, exempt };
        if !self.time_stops.contains(&w) {
            self.time_stops.push(w);
        }
    }

    /// The window holding now.
    pub fn time_stop_now(&self) -> Option<&TimeStop> {
        window_at(&self.time_stops, self.clock.phase, self.clock.phase_tick)
    }

    /// The players cannot move: no walk, no jump, no dash, whoever pilots the seat (the host's rule).
    pub fn players_locked(&self) -> bool {
        self.time_stop_now().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stop(from: u64, to: u64) -> TimeStop {
        TimeStop { phase: 2, from, to, exempt: vec!["alex".into()] }
    }

    #[test]
    fn a_window_is_half_open_and_of_its_phase() {
        let w = [stop(100, 200)];
        assert!(window_at(&w, 2, 99).is_none());
        assert!(window_at(&w, 2, 100).is_some());
        assert!(window_at(&w, 2, 199).is_some());
        assert!(window_at(&w, 2, 200).is_none());
        assert!(window_at(&w, 1, 150).is_none());
    }

    /// Before, during and after: the clock runs, stands still at the start of the window, then resumes from there; a jump
    /// into the middle of the window gives the same still value as running up to it.
    #[test]
    fn the_held_clock_stands_still_inside_the_window() {
        let w = [stop(600, 1200)]; // 10 s .. 20 s
        let c = |t| held_clock(&w, 2, t);
        assert_eq!(c(0.0), 0.0);
        assert_eq!(c(9.5), 9.5);
        assert_eq!(c(10.0), 10.0);
        assert_eq!(c(12.0), 10.0);
        assert_eq!(c(15.99), 10.0);
        assert_eq!(c(20.0), 10.0);
        assert!((c(21.5) - 11.5).abs() < 1e-9);
        // another phase is not held
        assert_eq!(held_clock(&w, 1, 15.0), 15.0);
        // two windows add up
        let two = [stop(600, 1200), stop(1800, 2400)];
        assert!((held_clock(&two, 2, 35.0) - 20.0).abs() < 1e-9);
    }

    #[test]
    fn the_script_window_counts_from_the_call() {
        let mut w = crate::tests::world();
        w.clock.phase_tick = 450; // 7.5 s
        w.add_time_stop(9.07, 18.05, vec!["alex".into()]);
        assert_eq!(w.time_stops[0].from, 450 + 544);
        assert_eq!(w.time_stops[0].to, 450 + 1083);
        // twice the same call: one window; an empty one: none
        w.add_time_stop(9.07, 18.05, vec!["alex".into()]);
        w.add_time_stop(5.0, 5.0, vec![]);
        assert_eq!(w.time_stops.len(), 1);
        assert!(!w.players_locked());
        w.clock.phase_tick = 994;
        assert!(w.players_locked());
        w.clock.phase_tick = 450 + 1083;
        assert!(!w.players_locked());
    }

    /// The same path for a human and a bot: nothing walks, jumps or dashes in the window; a bot's strat move turns into
    /// "stay here" (a walk under way is dropped); after the window the seats are free again and nothing was queued.
    #[test]
    fn nobody_moves_in_the_window() {
        use crate::command::{CommandKind, PlayerCommand};
        use crate::types::{Pilot, Slot, Vec2};
        let d = crate::tests::defs();
        let mut w = crate::tests::world();
        for p in w.players.iter_mut() {
            p.y = 0.0;
            p.on_floor = true;
        }
        w.apply_command(&d, &PlayerCommand { slot: Slot::R1, kind: CommandKind::SetPilot(Pilot::Human) });
        w.time_stops.push(stop(10, 20));
        w.clock.phase = 2;
        w.clock.phase_tick = 12;
        let (h0, b0) = (w.player(Slot::R1).pos, w.player(Slot::T1).pos);
        w.apply_command(&d, &PlayerCommand { slot: Slot::R1, kind: CommandKind::Move { dir: Vec2::new(1.0, 0.0) } });
        w.apply_command(&d, &PlayerCommand { slot: Slot::R1, kind: CommandKind::Jump });
        w.apply_command(&d, &PlayerCommand { slot: Slot::R1, kind: CommandKind::Dash { bearing: 90.0 } });
        w.move_to(Slot::T1, Vec2::new(b0.x + 10.0, b0.z));
        for _ in 0..5 {
            w.step_physics();
        }
        assert_eq!((w.player(Slot::R1).pos, w.player(Slot::T1).pos), (h0, b0));
        assert!(w.tweens.is_empty() && !w.player(Slot::R1).input.jump_queued);
        assert_eq!(w.player(Slot::T1).nav.target, Some(b0));
        // after the window: the held key walks, the bot walks again when told to
        w.clock.phase_tick = 20;
        w.move_to(Slot::T1, Vec2::new(b0.x + 10.0, b0.z));
        w.step_physics();
        assert!(w.player(Slot::R1).pos.x > h0.x && w.player(Slot::T1).pos.x > b0.x);
    }
}
