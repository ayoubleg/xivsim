//! The running simulation: start sequence (01 §15.1), the tick (01 §2.5), ends (01 §15.2-15.3).

use std::sync::Arc;

use crate::command::PlayerCommand;
use crate::config::{RunConfig, RunMode};
use crate::defs::{fire_tick, PhaseDef, RunDefs, StartReach};
use crate::event::{SimEvent, StampedEvent};
use crate::script::{ScriptErrorInfo, ScriptTarget, Scripts};
use crate::types::{keys, Pilot, Slot, Text, TextArg, Value};
use crate::view::WorldView;
use crate::world::{EndKind, EndMarker, RunState, TimerAction, World};
use crate::TICK_HZ;

/// One running simulation.
pub struct Sim {
    pub defs: Arc<RunDefs>,
    pub world: World,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StepReport {
    /// Journal `f` of the sample produced by this step (when not ended), or of the verdict.
    pub frame: u64,
    pub phase_tick: u64,
    pub ended: bool,
    pub script_error: Option<ScriptErrorInfo>,
}

#[derive(Debug, thiserror::Error)]
pub enum SimError {
    #[error("unknown phase/mechanic/start: {0}")]
    UnknownSelection(String),
    #[error("choice {key}: declared with {declared} options, drawn with {asked}")]
    ChoiceCount { key: String, declared: u32, asked: u32 },
    #[error("script error: {0:?}")]
    Script(ScriptErrorInfo),
    /// Unknown key passed to a primitive (status, npc definition, choice...). Not in 01 §17: added.
    #[error("unknown {what}: {key}")]
    Unknown { what: String, key: String },
}

impl SimError {
    pub fn unknown(what: &str, key: &str) -> SimError {
        SimError::Unknown { what: what.to_string(), key: key.to_string() }
    }

    /// As a script error (what a native function of the script host reports).
    pub fn to_script_error(&self) -> ScriptErrorInfo {
        match self {
            SimError::Script(e) => e.clone(),
            other => ScriptErrorInfo::engine(other.to_string()),
        }
    }
}

/// What the run starts with, resolved from `RunConfig::mode`.
#[derive(Clone, Copy, Debug)]
struct Selection {
    phase: usize,
    start: usize,
    end: EndMarker,
}

fn select(defs: &RunDefs, mode: &RunMode) -> Result<Selection, SimError> {
    match mode {
        RunMode::Mechanic { phase, mechanic } => {
            let (pi, p) = defs.phase(phase).ok_or_else(|| SimError::UnknownSelection(phase.clone()))?;
            let (_, m) = p.mechanic(mechanic).ok_or_else(|| SimError::UnknownSelection(mechanic.clone()))?;
            if m.start >= p.starts.len() {
                return Err(SimError::UnknownSelection(format!("{mechanic}: start {}", m.start)));
            }
            // SEQ:292-295: the last mechanic of a phase ends with the phase timeline (last entry + 0.5 s).
            let end_t = m.end.unwrap_or_else(|| p.last_entry_t() + 0.5);
            Ok(Selection { phase: pi, start: m.start, end: EndMarker { tick: fire_tick(end_t), kind: EndKind::Mechanic } })
        }
        RunMode::Phase { phase, start } => {
            let (pi, p) = defs.phase(phase).ok_or_else(|| SimError::UnknownSelection(phase.clone()))?;
            let (si, _) = p.start(start).ok_or_else(|| SimError::UnknownSelection(start.clone()))?;
            Ok(Selection { phase: pi, start: si, end: phase_end(p) })
        }
        RunMode::FullPull => {
            let p = defs.phases.first().ok_or_else(|| SimError::UnknownSelection("no phase".into()))?;
            if p.starts.is_empty() {
                return Err(SimError::UnknownSelection(format!("{}: no start point", p.id)));
            }
            Ok(Selection { phase: 0, start: 0, end: phase_end(p) })
        }
    }
}

/// Whole phase: animation length = last entry + 0.5 s (SEQ:306-307).
fn phase_end(p: &PhaseDef) -> EndMarker {
    EndMarker { tick: fire_tick(p.last_entry_t() + 0.5), kind: EndKind::Phase }
}

/// Result of a script call inside the tick: `Err` = the run stops (01 §15.3).
type Flow = Result<(), ScriptErrorInfo>;

impl Sim {
    /// Runs the start sequence (§15.1). Events of the start are in `world.pending_events` (frame 0).
    pub fn start(defs: Arc<RunDefs>, config: RunConfig, scripts: &mut dyn Scripts) -> Result<Sim, SimError> {
        Self::start_with_practice_rolls(defs, config, scripts, Default::default())
    }

    /// Rebuild a training branch. Some packs prepare an entire phase in setup(), including
    /// derived assignments, so its new draws must already be in place before the first hook.
    pub fn start_with_practice_rolls(
        defs: Arc<RunDefs>,
        config: RunConfig,
        scripts: &mut dyn Scripts,
        rolls: std::collections::BTreeMap<String, u32>,
    ) -> Result<Sim, SimError> {
        let sel = select(&defs, &config.mode)?;
        let phase = &defs.phases[sel.phase];
        if sel.start >= phase.starts.len() {
            return Err(SimError::UnknownSelection(format!("{}: start {}", phase.id, sel.start)));
        }
        let reach = phase.starts[sel.start].reach;
        let replay = sel.start > 0 && reach == StartReach::Replay;
        let mut world = World::new(config.clone(), &defs.party);
        world.init_choice_settings(&defs);
        world.choices.practice_rolls = rolls;
        world.init_options(&defs);
        // A replay start plays the opening with bots. They need the player's
        // actual job before setup, or they may spend a different invulnerability.
        if let Some(crate::OptionValue::Jobs(jobs)) = config.options.get(crate::defs::EQUIPPED_JOBS) {
            for slot in Slot::ALL {
                let job = jobs[slot.index()];
                if config.pilots[slot.index()] == Pilot::Human
                    && defs.jobs.actions.get(&slot).is_some_and(|kits| kits.contains_key(&job)) {
                    world.personal_jobs.insert(slot, job);
                }
            }
        }
        if replay {
            // Every seat on bots from the phase start, as fast as possible, then the pilots of the config (03 §3.5).
            for p in world.players.iter_mut() {
                p.pilot = Pilot::Bot;
            }
        }
        let mut sim = Sim { defs: defs.clone(), world };
        let first_start = if replay { 0 } else { sel.start };
        if let Err(e) = sim.start_phase(sel.phase, first_start, sel.end, scripts) {
            return Err(SimError::Script(e));
        }
        if replay {
            let target = (phase.starts[sel.start].t * TICK_HZ as f64).round() as u64;
            while sim.world.clock.phase_tick < target && sim.world.is_running() {
                let r = sim.step(&[], scripts);
                if let Some(e) = r.script_error {
                    return Err(SimError::Script(e));
                }
            }
            sim.world.pending_events.clear();
            sim.world.frame = 0;
            for s in Slot::ALL {
                let pilot = config.pilots[s.index()];
                sim.world.set_pilot(s, pilot);
            }
        }
        Ok(sim)
    }

    /// Start of one phase (SEQ:119-144): setup with the clock as it is, `PhaseStarted` at t = 0 / pt = offset,
    /// clock to the start point, `skip_to(key)` (events at t = start, pt = offset), then the pull clock.
    fn start_phase(&mut self, phase: usize, start: usize, end: EndMarker, scripts: &mut dyn Scripts) -> Flow {
        let defs = self.defs.clone();
        let p = &defs.phases[phase];
        let w = &mut self.world;
        w.clock.phase = phase as u8;
        w.ground_cast = None;
        w.tank_cues.clear();
        w.clock.end = Some(end);
        w.clock.paused_by_end = false;
        w.script.mech = Value::empty_map();
        w.script.strat = Value::empty_map();
        scripts.begin_tick();
        let setup_tick = w.clock.phase_tick;
        let first_seq = w.next_seq;
        scripts.call_hook(w, &defs, "setup", &[])?;
        // TeaEvents.start_phase (EVT:40-44): phase_time = 0, pull_time = offset, phase_started.
        w.clock.set_phase_time(0, 0.0);
        w.clock.pull_offset = p.pull_offset;
        w.emit(SimEvent::PhaseStarted { phase: p.index });
        let sp = &p.starts[start];
        let start_tick = (sp.t * TICK_HZ as f64).round() as u64;
        // SEQ:132 `TeaEvents.phase_time = start_time` (the start point value itself, not start_tick / 60).
        w.clock.set_phase_time(start_tick, sp.t);
        // AnimationPlayer played from 0 (no seek) runs one frame late (Clock::entry_lag, SEQ:142-144, measured).
        w.clock.entry_lag = u64::from(start_tick == 0);
        // Timers and drawings created by setup() run on scene time in Godot: they count from the moment the timeline
        // starts, i.e. from the start point, not from the clock value seen during setup.
        w.rebase_created_since(first_seq, setup_tick, start_tick);
        // pull_time is only updated after skip_to (SEQ:135-136, measured ORA m3: npc_spawned t 63.0 pt 0.0).
        w.clock.pull_offset = p.pull_offset - start_tick as f64 / TICK_HZ as f64;
        if start > 0 && sp.reach == StartReach::Script {
            // A timer created by skip_to fires like one created by a timer callback (`k + n`, not `k + n - 1`):
            // measured on ORA p2/m2 (P2:376-379, 0.5 s timer of skip_to(1): the bosses turn targetable at f = 31,
            // an entry-created 0.5 s timer would fire at f = 30). 09-implementation-notes "tea-p2".
            w.timer_late = true;
            let r = scripts.call_hook(w, &defs, "skip_to", &[Value::Str(sp.key.clone())]);
            w.timer_late = false;
            r?;
        }
        w.clock.pull_offset = p.pull_offset;
        Ok(())
    }

    /// One tick (§2.5). Does nothing once `run_state != Running`.
    pub fn step(&mut self, commands: &[PlayerCommand], scripts: &mut dyn Scripts) -> StepReport {
        if self.world.is_running() {
            if let Err(e) = self.tick(commands, scripts) {
                self.script_failed(e.clone());
                return self.report(Some(e));
            }
        }
        self.report(None)
    }

    /// Reconstructs one skipped tick, advancing mechanics while protecting the party from new deaths and failures.
    pub fn step_for_seek(&mut self, commands: &[PlayerCommand], scripts: &mut dyn Scripts) -> StepReport {
        self.world.seek_protection = true;
        let report = self.step(commands, scripts);
        self.world.seek_protection = false;
        report
    }

    fn report(&self, script_error: Option<ScriptErrorInfo>) -> StepReport {
        let ended = !self.world.is_running();
        StepReport {
            frame: if ended { self.world.frame } else { self.world.frame.saturating_sub(1) },
            phase_tick: self.world.clock.phase_tick,
            ended,
            script_error,
        }
    }

    fn script_failed(&mut self, e: ScriptErrorInfo) {
        self.world.emit(SimEvent::ScriptError { error: e });
        self.world.run_state = RunState::ScriptError;
        self.stop_everything();
    }

    /// Automatic stop at the end of a run (§15.3): timers, tweens, previews, telegraphs.
    fn stop_everything(&mut self) {
        let w = &mut self.world;
        w.timers.clear();
        w.ground_cast = None;
        w.tank_cues.clear();
        w.tweens.clear();
        w.baits.clear();
        w.telegraphs.clear();
    }

    fn tick(&mut self, commands: &[PlayerCommand], scripts: &mut dyn Scripts) -> Flow {
        let defs = self.defs.clone();
        let defs = &*defs;
        scripts.begin_tick();
        let k = self.world.clock.phase_tick;

        // Debuff nodes freed during the previous tick are gone with the end of their Godot frame.
        self.world.drop_queued_statuses();
        // Step 0: commands, slot order then reception order.
        let mut cmds: Vec<&PlayerCommand> = commands.iter().collect();
        cmds.sort_by_key(|c| c.slot);
        for c in cmds {
            self.world.apply_command(defs, c);
        }

        // Steps 1-3 are the end of the previous Godot frame, in scene_tree.cpp order: deferred calls (the
        // AnimationPlayer method track = timeline entries), `process_timers`, `process_tweens` (09-implementation-notes
        // "tea-p1": measured on ORA p1 m2 / m4 / m6).
        // Step 1: timeline entries due at k (shifted by the phase's entry lag), then the mechanic end marker.
        let lag = self.world.clock.entry_lag;
        let phase = &defs.phases[self.world.clock.phase as usize];
        let lo = phase.entries.partition_point(|e| e.fire_tick.saturating_add(lag) < k);
        let hi = phase.entries.partition_point(|e| e.fire_tick.saturating_add(lag) <= k);
        for e in &phase.entries[lo..hi] {
            match e.source {
                crate::defs::EntrySource::Phase => scripts.call_hook(&mut self.world, defs, &e.call, &e.args)?,
                crate::defs::EntrySource::Strat => {
                    if scripts.defines(ScriptTarget::Strat, &e.call) {
                        scripts.call_fn(&mut self.world, defs, ScriptTarget::Strat, &e.call, &e.args)?;
                    }
                }
            }
        }
        if let Some(end) = self.world.clock.end {
            if end.kind == EndKind::Mechanic && end.tick.saturating_add(lag) <= k {
                self.mechanic_end();
                return Ok(());
            }
        }

        // Step 2: due timers (fire_tick, seq), timers created by step 1 included; then step 3: tweens (a tween created
        // by an entry or a timer makes its first step now: ORA p1/m2, `bosses_center` at f = 660 moves the boss in the
        // f = 660 sample).
        self.world.timer_late = true;
        let r = self.run_timers_and_tweens(defs, scripts);
        self.world.timer_late = false;
        let slides_done = r?;

        // Step 3: physics (death-wall lines of the previous tick, physics, death-wall detection).
        self.world.deathwall_flush(defs);
        self.world.step_physics();
        if let Some(cast) = self.world.update_ground_cast(defs) {
            let args = [
                Value::Str(cast.slot.key().to_string()), Value::Int(i64::from(cast.action)),
                Value::Vec2(cast.at), Value::Float(f64::from(cast.radius)),
            ];
            scripts.call_fn(&mut self.world, defs, ScriptTarget::Mechanics, "ground_limit_break", &args)?;
        }
        // Forced marches that ended at step 3 (slide_to): `on_done`, then the held move, AFTER this tick's physics: the
        // bot stands on its destination in this sample and walks from the next tick (measured: ORA p4/m5, the dark
        // nothing's march ends on its spot in the sample f = 3521, its held move walks from f = 3522; 09 "tea-p4").
        self.world.timer_late = true;
        let r = self.finish_slides(defs, scripts, slides_done);
        self.world.timer_late = false;
        r?;
        self.world.deathwall_detect(defs);

        // Step 4: clock.
        self.world.clock.advance();
        self.world.clock.run_tick += 1;
        self.world.tank_cues.retain(|c| c.until > self.world.clock.run_tick);
        if let Some(end) = self.world.clock.end {
            if end.kind == EndKind::Phase && end.tick <= k {
                return self.phase_end(scripts);
            }
        }

        // Step 5: followers, detours, routes. (No separation between players: user ruling 2026-12-02, R13 -- players
        // walk through each other as in the game; Godot's `_separate_bots` of SEQ:219-243 is gone.)
        self.world.update_followers();
        self.world.update_aggro_chase(defs);
        self.world.update_hp();
        self.world.check_hp_gaps(defs);
        self.world.update_detours();
        self.world.update_via();

        // Step 6: statuses, cast bars, telegraph lives.
        self.world.expire_statuses();
        self.world.clear_finished_casts();
        self.world.expire_telegraphs();

        // Step 7: continuous checks of the scripts, then bait previews.
        scripts.call_hook(&mut self.world, defs, "on_tick", &[])?;
        self.refresh_baits(scripts)?;

        // Step 8: sample.
        self.world.frame += 1;
        Ok(())
    }

    /// Steps 2 and 3 of the tick: due timers, then one step of every tween. Returns the slides that ended.
    fn run_timers_and_tweens(&mut self, defs: &RunDefs, scripts: &mut dyn Scripts)
        -> Result<Vec<crate::world::SlideDone>, ScriptErrorInfo> {
        while let Some(t) = self.world.pop_due_timer() {
            match t.action {
                TimerAction::Script(call) => {
                    scripts.call_fn(&mut self.world, defs, call.target, &call.name, &call.args)?;
                }
                TimerAction::HelperCastEnd { npc, aid, pos } => self.world.helper_cast_end(npc, aid, pos),
            }
        }
        Ok(self.world.step_tweens())
    }

    /// End of the slides that finished this tick: `on_done`, then the held move is replayed (01 §14.2).
    fn finish_slides(&mut self, defs: &RunDefs, scripts: &mut dyn Scripts, done: Vec<crate::world::SlideDone>) -> Flow {
        for d in done {
            if let Some(call) = d.on_done {
                scripts.call_fn(&mut self.world, defs, call.target, &call.name, &call.args)?;
            }
            self.world.hold_moves(d.slot, false);
        }
        Ok(())
    }

    /// Step 7: every preview calls its `pick` (and `origin`) function and keeps the result (SEQ:766-783).
    fn refresh_baits(&mut self, scripts: &mut dyn Scripts) -> Flow {
        self.world.expire_baits();
        let defs = self.defs.clone();
        let mut i = 0;
        while i < self.world.baits.len() {
            let b = self.world.baits[i].clone();
            let pick = scripts.call_fn(&mut self.world, &defs, b.pick.target, &b.pick.name, &b.pick.args)?;
            let origin = match &b.origin {
                Some(o) => scripts.call_fn(&mut self.world, &defs, o.target, &o.name, &o.args)?.as_vec2(),
                None => None,
            };
            if let Some(bait) = self.world.baits.iter_mut().find(|x| x.seq == b.seq) {
                bait.last_pick = pick.as_str().and_then(Slot::from_key);
                bait.last_origin = origin;
            }
            i += 1;
        }
        Ok(())
    }

    /// `_mechanic_end` (SEQ:148-163): bots stop, summary line, `finished`; no physics, no clock, no sample.
    fn mechanic_end(&mut self) {
        let w = &mut self.world;
        w.clock.paused_by_end = true;
        w.stop_all_bots();
        let n = w.phase_fail_count();
        let summary = if n == 0 {
            Text::key(keys::END_CLEAN)
        } else {
            Text::with(keys::END_OVER, vec![("count", TextArg::Int(n as i64))])
        };
        w.emit(SimEvent::EndSummary { text: summary });
        let game_phase = defs_game_phase(w);
        w.emit(SimEvent::SeqFinished { game_phase, fail_count: n });
        w.run_state = RunState::Ended { clean: w.fail_count == 0 };
        self.stop_everything();
    }

    /// End of a whole phase (`animation_finished`, SEQ:311-313): `seq_finished` only (no summary line), then
    /// either the next phase (full pull, RUN:129-140) or the end of the run.
    fn phase_end(&mut self, scripts: &mut dyn Scripts) -> Flow {
        let n = self.world.phase_fail_count();
        let game_phase = defs_game_phase(&self.world);
        self.world.emit(SimEvent::SeqFinished { game_phase, fail_count: n });
        let next = self.world.clock.phase as usize + 1;
        let chains = matches!(self.world.config.mode, RunMode::FullPull) && next < self.defs.phases.len();
        if !chains {
            self.world.clock.paused_by_end = true;
            self.world.run_state = RunState::Ended { clean: self.world.fail_count == 0 };
            self.stop_everything();
            return Ok(());
        }
        let defs = self.defs.clone();
        scripts.call_hook(&mut self.world, &defs, "on_teardown", &[])?;
        self.world.teardown_phase();
        let p = &defs.phases[next];
        if p.starts.is_empty() {
            self.world.run_state = RunState::Ended { clean: self.world.fail_count == 0 };
            self.stop_everything();
            return Ok(());
        }
        self.start_phase(next, 0, phase_end(p), scripts)?;
        // REC samples every frame until the run ends (REC:71-79) and only ends on a `finished` that does not chain
        // (REC:174-181): the chaining frame is sampled, showing the new phase at its start point (not measured: no
        // full-pull oracle journal yet).
        self.world.frame += 1;
        Ok(())
    }

    pub fn drain_events(&mut self) -> Vec<StampedEvent> {
        std::mem::take(&mut self.world.pending_events)
    }

    /// Clone, between ticks only.
    pub fn snapshot(&self) -> World {
        self.world.clone()
    }

    /// Replaces the world. Nothing else holds run state: ScriptHost derives the active phase from
    /// world.clock.phase on every call (02 §12), so a restore across a phase boundary is complete.
    pub fn restore(&mut self, world: World) {
        self.world = world;
    }

    pub fn phase_time(&self) -> f64 {
        self.world.now()
    }

    pub fn view(&self) -> WorldView {
        WorldView::of(&self.world)
    }
}

/// Godot `phase_index() + 1` of the running sequence (REC:175).
fn defs_game_phase(w: &World) -> u8 {
    w.clock.phase + 1
}

impl World {
    /// Moves the timers, telegraphs and previews created since `first_seq` from the clock `from` to the clock `to`
    /// (same delay, new origin), keeping the timer list sorted.
    pub(crate) fn rebase_created_since(&mut self, first_seq: u64, from: u64, to: u64) {
        if from == to {
            return;
        }
        // Apply the signed change of origin without overflowing the intermediate sum.
        let shift = |t: u64| {
            if to >= from { t.saturating_add(to - from) } else { t.saturating_sub(from - to) }
        };
        for t in self.timers.iter_mut().filter(|t| t.seq >= first_seq) {
            t.fire_tick = shift(t.fire_tick);
        }
        self.timers.sort_by_key(|t| (t.fire_tick, t.seq));
        for t in self.telegraphs.iter_mut().filter(|t| t.seq >= first_seq) {
            t.spawned_tick = shift(t.spawned_tick);
        }
        for b in self.baits.iter_mut().filter(|b| b.seq >= first_seq) {
            b.start_tick = shift(b.start_tick);
        }
    }

    /// Phase change in a full pull (01 §15.3): every object owned by the ending phase goes, with its events
    /// (NPCs as SEQ:316-322, tethers with `TetherRemoved`); statuses, deaths, fails and choices stay. Vulnerability
    /// timers belong to the sequence (SEQ:855) and are cleared.
    pub(crate) fn teardown_phase(&mut self) {
        let phase = self.clock.phase;
        let ids: Vec<_> = self.live_npcs().filter(|(_, n)| n.owner.phase == phase).map(|(id, _)| id).collect();
        for id in ids {
            self.remove_npc_id(id);
        }
        let tethers = std::mem::take(&mut self.tethers);
        for t in tethers {
            if t.owner.phase == phase {
                self.emit(SimEvent::TetherRemoved { src: t.src, tgt: Some(t.tgt) });
            } else {
                self.tethers.push(t);
            }
        }
        self.headmarkers.retain(|h| h.owner.phase != phase);
        self.vfx_log.retain(|v| v.owner.phase != phase);
        self.telegraphs.retain(|t| t.owner.phase != phase);
        self.baits.retain(|b| b.owner.phase != phase);
        self.timers.retain(|t| t.owner.phase != phase);
        self.tweens.retain(|t| t.owner.phase != phase);
        self.avoid_zones.retain(|z| z.owner.phase != phase);
        self.vulns.clear();
        for p in self.players.iter_mut() {
            p.nav.final_dest = None;
            p.nav.via = None;
            p.flee = None;
        }
    }
}
