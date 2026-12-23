//! A worker reports the current batch, not a guessed percentage of the total load.
//! Each new request owns a fresh handle, so completion of an older job is harmless.
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoadStep {
    #[default]
    Preparing,
    Tables,
    Sky,
    Effects,
    Geometry,
    Materials,
    Textures,
    Rig,
    Finishing,
    Warming,
}

impl LoadStep {
    /// Stable names shared by the native translation keys and the web preview.
    pub fn key(self) -> &'static str {
        match self {
            Self::Preparing => "preparing",
            Self::Tables => "tables",
            Self::Sky => "sky",
            Self::Effects => "effects",
            Self::Geometry => "geometry",
            Self::Materials => "materials",
            Self::Textures => "textures",
            Self::Rig => "rig",
            Self::Finishing => "finishing",
            Self::Warming => "warming",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoadSnapshot {
    pub step: LoadStep,
    pub done: usize,
    /// Zero when the batch has no known size. Readiness is decided by the owner.
    pub total: usize,
}

#[derive(Clone, Debug, Default)]
pub struct LoadProgress(Arc<Mutex<LoadSnapshot>>);

impl LoadProgress {
    fn lock(&self) -> std::sync::MutexGuard<'_, LoadSnapshot> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn begin(&self, step: LoadStep, total: usize) {
        *self.lock() = LoadSnapshot { step, done: 0, total };
    }

    pub fn advance(&self) {
        let mut batch = self.lock();
        if batch.done < batch.total {
            batch.done += 1;
        }
    }

    pub fn snapshot(&self) -> LoadSnapshot {
        *self.lock()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_observe_the_current_request_and_batch() {
        let old = LoadProgress::default();
        let task = old.clone();
        task.begin(LoadStep::Textures, 2);
        task.advance();
        assert_eq!(old.snapshot(), LoadSnapshot { step: LoadStep::Textures, done: 1, total: 2 });
        let current = LoadProgress::default();
        task.advance();
        assert_eq!(current.snapshot(), LoadSnapshot::default());
        current.begin(LoadStep::Tables, 1);
        current.advance();
        current.advance();
        assert_eq!(current.snapshot().done, 1);
        current.begin(LoadStep::Sky, 0);
        current.advance();
        assert_eq!(current.snapshot(), LoadSnapshot { step: LoadStep::Sky, done: 0, total: 0 });
    }
}
