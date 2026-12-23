//! The character creator's two modes. The resting player is the normal idle
//! timeline (3), not frame zero of an emote. For the dynamic sequence see
//! docs/tech/creator-benchmark.md (8.0, 0x1404bd030 and 0x1404b2860).
use bevy::prelude::Resource;

/// Timeline ID, key below bt_common/emote, main animation in the PAP.
pub(crate) const CYCLE: [(u16, &str, &str); 5] = [
    (713, "lookout", "cbem_lookout"),
    (715, "me", "cbem_me"),
    (734, "stretch", "cbem_stretch"),
    (722, "posing", "cbem_posing"),
    (700, "dance", "cbem_dance"),
];

/// Optional simulator poses. Index zero is the lobby's regular idle. Keep these
/// loops separate from the benchmark sequence, including its idle intervals.
pub(crate) const STATIC_POSES: [(&str, &str); 6] = [
    ("pose01_loop", "cbem_pose01_2lp"),
    ("pose02_loop", "cbem_pose02_2lp"),
    ("pose03_loop", "cbem_pose03_2lp"),
    ("pose04_loop", "cbem_pose04_2lp"),
    ("pose05_loop", "cbem_pose05_2lp"),
    ("pose06_loop", "cbem_pose06_2lp"),
];

#[derive(Default, Resource)]
pub(crate) struct Motion {
    pub enabled: bool,
    pub static_pose: u8,
    /// Scaled vertical EID pivots 48 (body) and 51 (face).
    pub camera_targets: Option<[f32; 2]>,
    playing: Option<usize>,
    next: usize,
    elapsed: f64,
    idle: f64,
    was_enabled: bool,
}

impl Motion {
    /// Called only once the skeleton and clips are available. The first gesture
    /// starts on the button press. Subsequent ones wait until two seconds have
    /// elapsed on normal/idle. Returning to static stops the queue.
    pub fn sample(&mut self, dt: f64, duration: impl Fn(&str) -> Option<f32>) -> Option<(&'static str, f32)> {
        let start = self.enabled && !self.was_enabled;
        self.was_enabled = self.enabled;
        if let Some(i) = self.playing {
            let name = CYCLE[i].2;
            self.elapsed += dt;
            if !start && duration(name).is_some_and(|s| self.elapsed < f64::from(s)) {
                return Some((name, self.elapsed as f32));
            }
            self.playing = None;
            self.idle = 0.0;
        } else if self.enabled {
            self.idle += dt;
        }
        if self.enabled && (start || self.idle > 2.0) {
            self.idle = 0.0;
            // Keep the relative order even on a partial installation.
            for _ in CYCLE {
                let i = self.next;
                self.next = (self.next + 1) % CYCLE.len();
                let (id, _, name) = CYCLE[i];
                if let Some(len) = duration(name).filter(|s| s.is_finite() && *s > 0.) {
                    self.playing = Some(i);
                    self.elapsed = 0.0;
                    bevy::log::info!("XIVSIM_CREATOR timeline {id}: {name} ({len:.3} s)");
                    return Some((name, 0.0));
                }
            }
        }
        if !self.enabled {
            let i = self.static_pose.checked_sub(1)?;
            let name = STATIC_POSES.get(usize::from(i))?.1;
            return duration(name).map(|_| (name, 0.0));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_shots_wait_in_idle_before_repeating_in_benchmark_order() {
        let mut m = Motion::default();
        let clip = |_: &str| Some(1.0);
        assert!(m.sample(10., clip).is_none());
        m.enabled = true;
        for expected in [713, 715, 734, 722, 700, 713] {
            let (name, at) = m.sample(0.01, clip).unwrap();
            assert_eq!(CYCLE.iter().find(|c| c.2 == name).unwrap().0, expected);
            assert_eq!(at, 0.);
            assert_eq!(m.sample(0.5, clip), Some((name, 0.5)));
            assert_eq!(m.sample(0.5, clip), None);
            assert_eq!(m.sample(2., clip), None);
        }
        m.enabled = false;
        assert!(m.sample(1., clip).is_none());
        assert!(m.sample(10., clip).is_none());
    }

    #[test]
    fn optional_pose_does_not_replace_the_dynamic_sequence_or_its_idle() {
        let mut m = Motion::default();
        assert_eq!(m.sample(0.1, |_| Some(1.)), None);
        for (i, (_, name)) in STATIC_POSES.iter().enumerate() {
            m.static_pose = (i + 1) as u8;
            assert_eq!(m.sample(0.1, |_| Some(1.)), Some((*name, 0.)));
            assert_eq!(m.sample(3., |_| Some(1.)), Some((*name, 0.)));
            assert_eq!(m.sample(3., |_| None), None);
        }
        m.enabled = true;
        assert_eq!(m.sample(0., |_| Some(1.)), Some(("cbem_lookout", 0.)));
        assert_eq!(m.sample(1., |_| Some(1.)), None);
        m.enabled = false;
        assert_eq!(m.sample(0.1, |_| Some(1.)), Some(("cbem_pose06_2lp", 0.)));
    }

    #[test]
    fn unavailable_clips_are_not_replaced_with_unrelated_emotes() {
        let mut m = Motion { enabled: true, ..Default::default() };
        assert_eq!(m.sample(0., |_| None), None);
        assert_eq!(m.sample(3., |n| (n == "cbem_stretch").then_some(2.0)), Some(("cbem_stretch", 0.0)));
    }
}
