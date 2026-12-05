//! Optional journal of the host's current branch (oracle format, sim-core `JournalWriter`). It follows restores: a
//! mark is kept with every world snapshot and the writer goes back to it when the snapshot is restored, so the
//! journal of a run with rewinds is the journal of the timeline that was finally played (04 §9).

use std::sync::Arc;

use xivsim_sim_core::journal::{Header, JournalMark, JournalWriter, TextRenderer};
use xivsim_sim_core::{RunMode, StampedEvent, World};

/// How the host builds the journal of each run.
#[derive(Clone)]
pub struct JournalSpec {
    pub text: Arc<dyn TextRenderer>,
    /// also write the extension events (status_expired, script_error, silent_fail)
    pub include_extensions: bool,
}

pub struct JournalRecorder {
    writer: JournalWriter<Vec<u8>>,
    text: Arc<dyn TextRenderer>,
}

/// Journal `mode` of a run mode (oracle README header).
pub fn mode_name(mode: &RunMode) -> &'static str {
    match mode {
        RunMode::Mechanic { .. } => "mechanic",
        RunMode::Phase { .. } => "phase",
        RunMode::FullPull => "full_pull",
    }
}

impl JournalRecorder {
    pub fn new(spec: &JournalSpec, mode: &RunMode, strat: &str, seed: u64) -> JournalRecorder {
        let mut writer = JournalWriter::new(Vec::new(), Header::new(mode_name(mode), strat, seed));
        writer.include_extensions = spec.include_extensions;
        JournalRecorder { writer, text: spec.text.clone() }
    }

    pub fn header_mut(&mut self) -> &mut Header {
        self.writer.header_mut()
    }

    /// Events of the start sequence.
    pub fn start(&mut self, world: &World, events: &[StampedEvent]) {
        let _ = self.writer.events(events, world, &*self.text);
    }

    /// One `Sim::step`: its events, then its sample when the run goes on (sim-core journal pattern).
    pub fn step(&mut self, world: &World, events: &[StampedEvent], ended: bool) {
        let _ = self.writer.events(events, world, &*self.text);
        if !ended {
            let _ = self.writer.tick(world, &*self.text);
        }
    }

    pub fn mark(&self) -> JournalMark {
        self.writer.mark()
    }

    pub fn rewind_to(&mut self, mark: &JournalMark) {
        self.writer.rewind_to(mark);
    }

    /// Lines so far (header and verdict not included).
    pub fn lines(&self) -> &[String] {
        self.writer.lines()
    }

    /// The whole journal: header, lines, verdict of `world`.
    pub fn finish(mut self, world: &World) -> String {
        let _ = self.writer.verdict(world);
        String::from_utf8(self.writer.into_inner()).unwrap_or_default()
    }
}
