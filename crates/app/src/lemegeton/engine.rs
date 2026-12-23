use super::config::{Catalog, Config, ModuleConfig, SIGNS};
use super::encounter::{Cue, Encounters, Pattern, Signals};
use super::priority::Party;
use xivsim_plugin_api::{Shown,Static};
use std::collections::VecDeque;
use xivsim_sim_core::{world::RunState, Slot, StampedEvent, TICK_HZ};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pending {
    due: u64,
    seat: usize,
    sign: u8,
    soft: bool,
}

#[derive(Default)]
pub struct Engine {
    pub party: Party,
    pub hard: [u8; 8],
    pub soft: [u8; 8],
    pub history: VecDeque<String>,
    pub revision: u64,
    pub dragons: Option<[f32; 2]>,
    pub active: bool,
    pub fight: String,
    pub tick: u64,
    last: Option<(Option<u32>, u32, u8, Slot, bool)>,
    pending: VecDeque<Pending>,
    seed: u64,
    cue: Cue,
    next: u64,
    previous: Option<Signals>,
    current: Option<Pattern>,
    cuts: u8,
    preview: Option<u64>,
    dragon_test: bool,
}

impl Engine {
    pub fn clear(&mut self) {
        self.hard.fill(0);
        self.soft.fill(0);
        self.pending.clear();
        self.preview = None;
        self.dragon_test = false;
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn reset(&mut self) {
        self.clear();
        self.dragons = None;
        self.current = None;
        self.previous = None;
        self.cuts = 0;
        self.cue = Cue::None;
        self.next = 0;
    }

    fn delay(&mut self, min: f32, max: f32) -> u64 {
        // A per-presentation random stream, never the encounter RNG.
        self.seed = self
            .seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let unit = (self.seed >> 40) as f32 / 16777216.;
        ((min + (max - min) * unit).clamp(0., 300.) * TICK_HZ as f32).round() as u64
    }

    fn queue(&mut self, options: &ModuleConfig, cfg: &Config, pairs: &[(usize, usize)], test: bool) {
        let soft = options.soft || cfg.soft;
        if !(if soft { cfg.overlays } else { cfg.automarkers }) {
            return;
        }
        let timing = if options.inherit { cfg.delays } else { options.delays };
        let mut due = self.tick;
        let mut n = 0;
        for &(role, seat) in pairs {
            if seat >= 8 || options.only_me && seat != self.party.viewer {
                continue;
            }
            let Some(&sign) = options.signs.get(role) else { continue };
            if sign == 0 || sign as usize >= SIGNS.len() {
                continue;
            }
            if !test {
                due += self.delay(timing[n], timing[n + 1]);
                n = 2;
            }
            self.pending.push_back(Pending { due, seat, sign, soft });
        }
        self.pending.make_contiguous().sort_by_key(|p| p.due);
    }

    fn flush(&mut self) {
        while let Some(p) = self.pending.front().copied().filter(|p| p.due <= self.tick) {
            self.pending.pop_front();
            let board = if p.soft { &mut self.soft } else { &mut self.hard };
            let next = |list: &[u8]| list.iter().copied().find(|x| !board.contains(x)).unwrap_or(0);
            let sign = match p.sign {
                18 => next(&[1, 2, 3, 4, 5, 15, 16, 17]),
                19 => next(&[6, 7, 8]),
                20 => next(&[9, 10]),
                s => s,
            };
            if sign == 0 {
                continue;
            }
            for slot in board.iter_mut() {
                if *slot == sign {
                    *slot = 0;
                }
            }
            board[p.seat] = sign;
            if self.history.len() >= 100 {
                self.history.pop_front();
            }
            self.history.push_back(format!(
                "{:>6.2}   {}   {}",
                p.due as f64 / TICK_HZ as f64,
                SIGNS[sign as usize],
                self.party.names[p.seat]
            ));
            self.revision = self.revision.wrapping_add(1);
        }
    }

    pub fn test(&mut self, id: &str, cfg: &Config) {
        let Some(options) = cfg.modules.get(id) else { return };
        self.clear();
        self.preview = Some(self.tick + TICK_HZ as u64 * 10);
        if id == "DoubleDragons" {
            self.dragon_test = true;
            return;
        }
        let mut seats = self.party.sorted(255, options);
        if options.priority.is_empty() {
            for i in (1..seats.len()).rev() {
                self.delay(0., 0.);
                seats.swap(i, (self.seed >> 32) as usize % (i + 1));
            }
        }
        let pairs: Vec<_> = seats.into_iter().enumerate().collect();
        self.queue(options, cfg, &pairs, true);
        self.flush();
    }

    fn recognize(&mut self, rules: &Encounters, tea: bool, s: Signals, cfg: &Config, events: &[StampedEvent]) {
        if let Some(p) = self.current {
            if rules.rules[p.rule].ends(events, &mut self.cuts) {
                self.clear();
                self.current = None;
                self.previous = Some(s);
                return;
            }
        }
        if self.previous == Some(s) {
            return;
        }
        self.previous = Some(s);
        let pattern = rules.pattern(tea, s, &self.party);
        if self.current == pattern {
            return;
        }
        // Retain a pair between lightning/water passes, and projection
        // signs between tether disappearance and their resolving action.
        if pattern.is_none() {
            if let Some(p) = self.current {
                let rule = &rules.rules[p.rule];
                if rule.hold(s, cfg.modules.get(&rule.id).is_some_and(|o| o.only_me)) {
                    if rule.transfer {
                        self.current = Some(Pattern {
                            rule: p.rule,
                            masks: [0; 8],
                        });
                    }
                    return;
                }
            }
        }
        let last = self.current.take();
        self.cuts = 0;
        let Some(p) = pattern else {
            if last.is_some() {
                self.clear();
            }
            return;
        };
        self.current = Some(p);
        let rule = &rules.rules[p.rule];
        let update = rule.transfer && last.is_some_and(|prev| prev.rule == p.rule);
        if !update {
            self.clear();
        }
        let Some(m) = cfg.modules.get(&rule.id).filter(|m| m.enabled) else {
            return;
        };
        let mut pairs = rule.assign(p, &self.party, m);
        if let Some(prev) = last.filter(|_| update) {
            pairs.retain(|(role, _)| p.masks[*role] != prev.masks[*role]);
            if m.only_me
                && prev
                    .masks
                    .iter()
                    .enumerate()
                    .any(|(i, &old)| old != 0 && old != p.masks[i])
            {
                self.clear();
            }
        }
        self.queue(m, cfg, &pairs, false);
    }

    pub fn observe(&mut self, st: &Static, shown: &Shown, viewer: Slot, cfg: &Config, rules: &Encounters) {
        let Some(v) = &shown.view else {
            if self.last.take().is_some() {
                self.reset();
            }
            self.active = false;
            self.fight.clear();
            return;
        };
        let fight = st.pack.id();
        let tea = fight == "tea";
        let combat = matches!(v.run_state, RunState::Running) && v.players.len() == 8;
        let key = (shown.run_id, shown.seek_epoch, v.phase, viewer, combat);
        let changed = self.last != Some(key) || v.run_tick < self.tick || self.fight != fight;
        if changed {
            self.reset();
            self.last = Some(key);
            self.seed = 0x9E3779B97F4A7C15 ^ u64::from(shown.run_id.unwrap_or(0)) ^ v.run_tick;
            self.fight = fight.to_string();
        }
        self.tick = v.run_tick;
        let enabled = combat && cfg.active(fight);
        if self.active && !enabled {
            self.reset();
        }
        self.active = enabled;
        self.party.viewer = viewer.index();
        self.party.order = shown.party.map(|p| p.index());
        for p in &v.players {
            let i = p.slot.index();
            self.party.pos[i] = [p.pos.x, p.pos.z];
            self.party.jobs[i] = st.seat_jobs.get(p.slot).unwrap_or_default();
            if let Some(nick) = shown.seat_nicks[i].as_ref().filter(|n| !n.is_empty()) {
                if self.party.names[i] != *nick {
                    self.party.names[i].clone_from(nick);
                }
            } else if changed || !self.party.names[i].eq_ignore_ascii_case(p.slot.key()) {
                self.party.names[i] = p.slot.key().to_uppercase();
            }
        }
        if self.preview.is_some_and(|until| self.tick >= until) {
            self.clear();
        }
        if self.active && cfg.modules.values().any(|m| m.enabled) {
            if tea && v.phase_tick >= self.next {
                if let Some(phase) = st.defs.phases.get(v.phase as usize) {
                    (self.cue, self.next) = rules.milestone(
                        &phase.id,
                        v.phase_tick,
                        phase.entries.iter().map(|e| (e.fire_tick, e.call.as_str())),
                    );
                }
            }
            let s = Signals::read(v, self.cue, tea, rules);
            self.recognize(rules, tea, s, cfg, &shown.events);
        }
        self.flush();
        self.dragons = if self.dragon_test {
            Some([72., 70.])
        } else if self.active && !tea && cfg.overlays && cfg.modules.get("DoubleDragons").is_some_and(|m| m.enabled) {
            let [h, n, max] = rules.dragons;
            let hp = |name| {
                v.npcs
                    .iter()
                    .find(|n| n.name_id == name && n.hp.as_ref().and_then(|b| b.max_hp) == Some(max.into()))
                    .and_then(|n| n.hp.as_ref())
                    .map(|b| b.pct.clamp(0., 100.) as f32)
            };
            hp(h).zip(hp(n)).map(|(h, n)| [h, n])
        } else {
            None
        };
    }
}

#[derive(serde::Deserialize)]
pub struct Metadata {
    pub format: u32,
    pub catalog: Catalog,
    pub encounters: Encounters,
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
