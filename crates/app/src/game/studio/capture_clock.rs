use std::ops::RangeInclusive;
use xivsim_xvfx::FPS;

/// Native capture aid. Frame 0 is the studio scene's installation frame.
pub(super) struct CaptureClock {
    frame: u32,
    /// First scene tick which has not yet been simulated. None when caught up.
    next: Option<u32>,
}

impl CaptureClock {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn from_env() -> Option<Self> {
        const VAR: &str = "XIVSIM_STUDIO_FREEZE_FRAME";
        let value = std::env::var(VAR).ok()?;
        // The studio fast-forwards synchronously while installing the scene.
        let Ok(frame @ 0..=1800) = value.trim().parse::<u32>() else {
            bevy::log::warn!("XIVSIM_CREATOR {VAR} expects a scene frame in 0..=1800");
            return None;
        };
        Some(Self { frame, next: Some(0) })
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn from_env() -> Option<Self> {
        None
    }

    pub(super) fn time(&self) -> f64 {
        f64::from(self.frame) / FPS
    }

    #[cfg(any(test, not(target_arch = "wasm32")))]
    pub(super) fn advance_to(&mut self, frame: u32) -> Result<(), &'static str> {
        if frame > 1800 {
            return Err("studio capture supports frames 0..=1800");
        }
        if frame < self.frame {
            return Err("cannot rewind a live effect world, restart the scene at an earlier frame");
        }
        if frame > self.frame {
            self.next.get_or_insert(self.frame + 1);
            self.frame = frame;
        }
        Ok(())
    }

    /// Walk every unseen frame through the target exactly once. Subsequent updates
    /// use the target again to pose objects after a lighting-only reload.
    pub(super) fn ticks(&mut self) -> (RangeInclusive<u32>, bool) {
        let next = self.next.take();
        (next.unwrap_or(self.frame)..=self.frame, next.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_keep_cue_history_and_never_repeat_a_step() {
        let mut clock = CaptureClock { frame: 0, next: Some(0) };
        clock.advance_to(29).unwrap();
        assert_eq!(clock.ticks(), (0..=29, true));
        clock.advance_to(30).unwrap();
        assert_eq!(clock.ticks(), (30..=30, true));
        clock.advance_to(30).unwrap();
        assert_eq!(clock.ticks(), (30..=30, false));
        clock.advance_to(35).unwrap();
        clock.advance_to(40).unwrap();
        assert_eq!(clock.ticks(), (31..=40, true));
        assert!(clock.advance_to(39).is_err());
        assert!(clock.advance_to(1801).is_err());
        assert_eq!(clock.ticks(), (40..=40, false));
        assert_eq!(clock.time(), 40. / FPS);
    }
}
