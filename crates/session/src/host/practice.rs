//! Randomness belongs to the host. A backwards seek across a mechanic's start opens
//! a new branch for its dice, while a seek inside the mechanic replays that branch.

use std::collections::{BTreeMap, BTreeSet};

use xivsim_sim_core::{fire_tick, rng::draw_index, ChoiceSetting, ChoiceState, RunDefs, Sim, TICK_HZ};

use super::{JournalRecorder, JournalSpec, RunCtx, RunRequest, Snapshot};

struct Die<'a> {
    key: &'a str,
    previous: u32,
    allowed: Vec<u32>,
    used: bool,
}

/// Draw the combination, not a forced flip of every individual die. If it repeats,
/// change one usable die. Conditional choices (e.g. support vs DPS meteor pairs)
/// must not count as a different pattern when only the unused pair changed.
fn draw_group(rolls: &mut BTreeMap<String, u32>, group: &[Die<'_>], seed: u64) {
    let any_used = group.iter().any(|d| d.used);
    let mut changed = false;
    for die in group {
        let value = die.allowed[draw_index(seed, die.key, die.allowed.len() as u32) as usize];
        changed |= (die.used || !any_used) && value != die.previous;
        rolls.insert(die.key.to_owned(), value);
    }
    if !changed && !group.is_empty() {
        let mut candidates = group.iter().filter(|d| d.used || !any_used);
        let index = draw_index(seed, "practice_die", candidates.clone().count() as u32);
        let die = candidates.nth(index as usize).expect("at least one eligible die");
        let other = draw_index(!seed, die.key, die.allowed.len() as u32 - 1);
        let value = die.allowed.iter().filter(|&&v| v != die.previous).nth(other as usize).unwrap();
        rolls.insert(die.key.to_owned(), *value);
    }
}

impl RunCtx {
    pub(super) fn prepare_practice_rewind(
        &mut self,
        target: u64,
        seed: u64,
        lobby: Option<&RunRequest>,
        journal: Option<&JournalSpec>,
    ) -> Result<(), String> {
        let defs = &self.sim.defs;
        let origin = &self.snapshots[&0].world.clock;
        let current = &self.sim.world.choices;
        let mut rolls = current.practice_rolls.clone();
        let mut settings = self.config.choices.clone();
        let mut seen = BTreeSet::new();
        let mut rebuild = None;
        // A direct phase / mechanic launch can already be well into its phase at host tick 0.
        // Full pulls spend one transition step after each phase's last clock tick.
        let mut phase_start = 0;
        let mut offset = origin.phase_tick;
        for phase in defs.phases.iter().skip(origin.phase as usize) {
            if phase_start >= self.head {
                break;
            }
            for mechanic in &phase.mechanics {
                let Some(start) = phase.starts.get(mechanic.start) else { continue };
                let at = (start.t * f64::from(TICK_HZ)).round() as u64;
                let Some(local) = at.checked_sub(offset) else { continue };
                let tick = phase_start + local;
                // The strip estimates cross-phase jumps in seconds and lands a few frames
                // inside the destination. Allow that rounding, not a rewind mid-mechanic.
                if tick >= self.head || target > tick + u64::from(TICK_HZ) / 4 {
                    continue;
                }
                let mut dice = Vec::new();
                for key in &mechanic.choices {
                    if !seen.insert(key) {
                        continue; // a shared assignment such as Nisi is drawn once
                    }
                    let Some(decl) = defs.choice(key) else { continue };
                    let old = current.settings.get(key).copied().unwrap_or(decl.default);
                    let setting = lobby.and_then(|r| r.choices.get(key)).copied().unwrap_or(old);
                    if setting != old {
                        settings.insert(key.clone(), setting);
                        rolls.remove(key);
                        rebuild.get_or_insert(phase_start);
                    }
                    if setting == ChoiceSetting::Random {
                        if let Some(die) = eligible_die(defs, current, key) {
                            dice.push(die);
                        }
                    }
                }
                if !dice.is_empty() {
                    draw_group(&mut rolls, &dice, seed);
                    rebuild.get_or_insert(phase_start);
                }
            }
            phase_start += (fire_tick(phase.last_entry_t() + 0.5) + 1).saturating_sub(offset);
            offset = 0;
        }
        let Some(from) = rebuild else { return Ok(()) };
        let mut config = self.config.clone();
        config.choices = settings;
        // Setup often builds assignments for every mechanic in a phase. Restore *before*
        // that setup, then let the existing bounded seek replay the original inputs to target.
        if from == 0 {
            let mut sim = Sim::start_with_practice_rolls(defs.clone(), config.clone(), &mut *self.scripts, rolls.clone())
                .map_err(|e| e.to_string())?;
            let events = sim.drain_events();
            if let Some(spec) = journal {
                let mut recorder = JournalRecorder::new(spec, &config.mode, &config.strat, config.seed);
                recorder.start(&sim.world, &events);
                self.recorder = Some(recorder);
            }
            self.snapshots.insert(0, Snapshot {
                world: sim.world,
                logic_hash: defs.logic_hash,
                journal: self.recorder.as_ref().map(|r| r.mark()),
            });
        }
        self.choices_changed |= config.choices != self.config.choices;
        self.config = config;
        self.sim.world.choices.settings.extend(self.config.choices.clone());
        self.sim.world.choices.practice_rolls = rolls;
        self.cut_branch_at(target);
        self.snapshots.retain(|&tick, _| tick == 0 || tick < from);
        Ok(())
    }
}

fn eligible_die<'a>(defs: &RunDefs, choices: &ChoiceState, key: &'a str) -> Option<Die<'a>> {
    let decl = defs.choice(key)?;
    let count = decl.options.len() as u32;
    let allowed: Vec<_> = (0..count).filter(|i| !decl.never_rolled.contains(i)).collect();
    (allowed.len() > 1).then(|| Die {
        key,
        previous: choices.preview(key, count),
        allowed,
        used: choices.resolved.contains_key(key),
    })
}
