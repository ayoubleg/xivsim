//! Timers (`after`, 01 §2.4).

use crate::defs::godot_timer_frames;
use crate::script::{ScriptCall, ScriptTarget};
use crate::types::Value;
use crate::world::{Timer, TimerAction, World};

impl World {
    /// Creates a timer and returns its id. It fires at step 2 (due timers) of the tick its Godot `SceneTreeTimer`
    /// would time out in (see [`World::add_timer`]).
    pub fn after(&mut self, target: ScriptTarget, delay: f64, name: &str, args: Vec<Value>) -> u64 {
        self.add_timer(delay, TimerAction::Script(ScriptCall { target, name: name.to_string(), args }))
    }

    /// Fire tick of a timer of `delay` s created now. Godot model (scene_tree.cpp `process` then `process_timers`):
    /// a frame ends with the deferred calls (timeline entries, our step 1), then one `process_timers` pass that
    /// subtracts the frame delta from every timer existing when the pass starts (our step 2). A timer needing
    /// `n = godot_timer_frames(delay)` passes therefore fires:
    /// - created by a timeline entry or by the start sequence (before step 2 of tick k): at tick `k + n - 1`, so a
    ///   0 s timer fires in the same tick, after the entries (measured: Splash timers `i * 1.11` s at +0, +66, +133,
    ///   +199, +266, +333 ticks, ORA p1/m4; 0.3 s at +18, ORA p1/m3);
    /// - created by a timer or tween callback (steps 2-3 of tick k, `timer_late`): at tick `k + n`;
    /// - created after the clock advance (steps 5-7 of tick k, `phase_tick` is already k + 1): at `k + n` too, which
    ///   is `phase_tick + n - 1`.
    pub(crate) fn add_timer(&mut self, delay: f64, action: TimerAction) -> u64 {
        let seq = self.next_seq();
        let n = godot_timer_frames(delay);
        let fire_tick = self.clock.phase_tick + n - if self.timer_late { 0 } else { 1 };
        let owner = self.owner();
        let timer = Timer { seq, fire_tick, action, owner };
        // Keep the list sorted by (fire_tick, seq); seq is monotonic so the new timer goes after equal fire ticks.
        let at = self.timers.partition_point(|t| (t.fire_tick, t.seq) <= (fire_tick, seq));
        self.timers.insert(at, timer);
        seq
    }

    /// Cancels a timer; false when it already fired or does not exist.
    pub fn cancel(&mut self, id: u64) -> bool {
        let before = self.timers.len();
        self.timers.retain(|t| t.seq != id);
        self.timers.len() != before
    }

    /// Removes and returns the next timer due at the current tick, if any (step 2). Timers created while running a
    /// due timer are never due in the same tick (`timer_late`).
    pub(crate) fn pop_due_timer(&mut self) -> Option<Timer> {
        let now = self.clock.phase_tick;
        if self.timers.first().is_some_and(|t| t.fire_tick <= now) {
            Some(self.timers.remove(0))
        } else {
            None
        }
    }
}
