//! Choices and hidden rolls (01 §13): no hidden seed, one stream per key.

use crate::defs::{ChoiceSetting, RunDefs};
use crate::event::SimEvent;
use crate::rng::draw_index;
use crate::sim::SimError;
use crate::types::Slot;
use crate::world::{ChoiceState, DrawKind, DrawSource, ResolvedChoice, World};

impl ChoiceState {
    /// First call: Fixed(v) with v < count -> v ; otherwise drawn from the key's own stream. Later calls return
    /// the cached value (error if `count` differs). Same forcing rule as `pick` (SAV:95-115): a fixed value out of
    /// range falls back to the draw.
    pub fn draw(&mut self, key: &str, count: u32, at_tick: u64) -> Result<u32, SimError> {
        self.draw_in_phase(key, count, at_tick, 0)
    }

    /// `draw`, recording the phase index of the draw.
    pub fn draw_in_phase(&mut self, key: &str, count: u32, at_tick: u64, phase: u8) -> Result<u32, SimError> {
        self.draw_full(key, count, at_tick, phase, DrawKind::Choice, false).map(|(v, _)| v)
    }

    /// Draw with its journal metadata; returns the value and `Some(resolved)` when this call made the draw (None
    /// when it was cached). `default_fixed`: a fixed setting comes from the declaration, not from the user.
    pub(crate) fn draw_full(&mut self, key: &str, count: u32, at_tick: u64, phase: u8, kind: DrawKind,
        default_fixed: bool) -> Result<(u32, Option<ResolvedChoice>), SimError> {
        if let Some(r) = self.resolved.get(key) {
            if r.count != count {
                return Err(SimError::ChoiceCount { key: key.to_string(), declared: r.count, asked: count });
            }
            return Ok((r.value, None));
        }
        let (value, drawn) = self.preview_inner(key, count);
        let source = match (drawn, default_fixed) {
            (true, _) => DrawSource::Rng,
            (false, true) => DrawSource::Default,
            (false, false) => DrawSource::Forced,
        };
        let order = self.resolved.len() as u32;
        let r = ResolvedChoice { value, count, drawn, at_tick, order, phase, kind, source };
        self.resolved.insert(key.to_string(), r);
        Ok((value, Some(r)))
    }

    /// The value `draw` would return, without recording it (pure: setting or stream, or the cached value).
    pub fn preview(&self, key: &str, count: u32) -> u32 {
        if let Some(r) = self.resolved.get(key) {
            if r.count == count {
                return r.value;
            }
        }
        self.preview_inner(key, count).0
    }

    fn preview_inner(&self, key: &str, count: u32) -> (u32, bool) {
        match self.settings.get(key) {
            Some(ChoiceSetting::Fixed(v)) if *v < count => (*v, false),
            _ => match self.never_rolled.get(key) {
                // a die only lands on the allowed options (choices.toml `never_rolled`); the k-th allowed option
                Some(excluded) => {
                    let allowed: Vec<u32> = (0..count).filter(|i| !excluded.contains(i)).collect();
                    if allowed.is_empty() {
                        (draw_index(self.seed, key, count), true)
                    } else {
                        (allowed[draw_index(self.seed, key, allowed.len() as u32) as usize], true)
                    }
                }
                None => (draw_index(self.seed, key, count), true),
            },
        }
    }

    /// Resolved values in draw order (journal header `rolled`, REC:320-323).
    pub fn in_draw_order(&self) -> Vec<(&str, ResolvedChoice)> {
        let mut v: Vec<(&str, ResolvedChoice)> = self.resolved.iter().map(|(k, r)| (k.as_str(), *r)).collect();
        v.sort_by_key(|(_, r)| r.order);
        v
    }
}

impl World {
    /// Fills `choices.settings` from the declarations (`default`) then the run configuration (user tokens win).
    pub(crate) fn init_choice_settings(&mut self, defs: &RunDefs) {
        self.choices.seed = self.config.seed;
        self.choices.settings.clear();
        self.choices.never_rolled.clear();
        for d in &defs.choices {
            self.choices.settings.insert(d.key.clone(), d.default);
            if !d.never_rolled.is_empty() {
                self.choices.never_rolled.insert(d.key.clone(), d.never_rolled.clone());
            }
        }
        for (k, v) in &self.config.choices {
            self.choices.settings.insert(k.clone(), *v);
        }
    }

    /// R9: the pack options in effect: each declared option at its default, then the run configuration's values
    /// (unknown ids are ignored).
    pub(crate) fn init_options(&mut self, defs: &RunDefs) {
        self.options.clear();
        for o in &defs.options {
            let v = self.config.options.get(&o.id).cloned().unwrap_or_else(|| o.default.clone());
            self.options.insert(o.id.clone(), v);
        }
    }

    /// Draws `key` and reports a new draw on the bus (`RngDraw`, journal schema 2 `rng_draw`).
    pub(crate) fn draw_key(&mut self, key: &str, count: u32, kind: DrawKind, options: Vec<String>,
        shuffle: Option<(String, u32)>) -> Result<u32, SimError> {
        let (at, phase) = (self.clock.phase_tick, self.clock.phase);
        let default_fixed = !self.config.choices.contains_key(key);
        let (v, new) = self.choices.draw_full(key, count, at, phase, kind, default_fixed)?;
        if let Some(r) = new {
            let shown = key.strip_prefix('_').unwrap_or(key).to_string();
            self.emit(SimEvent::RngDraw {
                i: r.order,
                kind,
                key: shown,
                n: count,
                options,
                result: v,
                source: r.source,
                phase,
                shuffle,
            });
        }
        Ok(v)
    }

    /// `choice(key)` (SEQ:636-639, 02 §5.2): the number of options comes from the declaration.
    pub fn choice(&mut self, defs: &RunDefs, key: &str) -> Result<u32, SimError> {
        let decl = defs.choice(key).ok_or_else(|| SimError::unknown("choice", key))?;
        let count = decl.options.len() as u32;
        let options = decl.options.clone();
        // an integer default in choices.toml is Godot's choice_or (03 §3.4): journaled as such (SEQ:658-666)
        let kind = if matches!(decl.default, ChoiceSetting::Fixed(_)) { DrawKind::ChoiceOr } else { DrawKind::Choice };
        self.draw_key(key, count, kind, options, None)
    }

    /// Value already drawn (02 §5.2 `choice_value`): a strat reads, it does not draw.
    pub fn choice_value(&self, key: &str) -> Option<u32> {
        self.choices.resolved.get(key).map(|r| r.value)
    }

    /// Hidden roll (SEQ:643-644): key `"_" + key`.
    pub fn roll(&mut self, key: &str, count: u32) -> Result<u32, SimError> {
        self.draw_key(&format!("_{key}"), count, DrawKind::Roll, Vec::new(), None)
    }

    /// Fisher-Yates made of hidden rolls (SEQ:648-653): `for i = n-1 .. 1 : j = roll(key + "_" + i, i + 1)`.
    pub fn roll_shuffle<T>(&mut self, key: &str, items: &mut [T]) -> Result<(), SimError> {
        let n = items.len();
        for i in (1..n).rev() {
            let k = format!("_{key}_{i}");
            let shuffle = Some((key.to_string(), i as u32));
            let j = self.draw_key(&k, (i + 1) as u32, DrawKind::RollShuffle, Vec::new(), shuffle)? as usize;
            items.swap(i, j);
        }
        Ok(())
    }

    /// Two different seats from two choices; on a clash the second becomes `(a + 1 + roll(key2 + "_alt", 7)) % 8`
    /// (SEQ:694-699).
    pub fn two_random_roles(&mut self, defs: &RunDefs, key1: &str, key2: &str) -> Result<[Slot; 2], SimError> {
        let a = self.choice(defs, key1)?;
        let mut b = self.choice(defs, key2)?;
        if b == a {
            b = (a + 1 + self.roll(&format!("{key2}_alt"), 7)?) % 8;
        }
        let sa = Slot::from_index(a as usize).ok_or_else(|| SimError::unknown("role index", &a.to_string()))?;
        let sb = Slot::from_index(b as usize).ok_or_else(|| SimError::unknown("role index", &b.to_string()))?;
        Ok([sa, sb])
    }
}
