//! Lemegeton encounter adapters for the two packs. All inputs are already
//! visible in the client snapshot. Seats are never inferred from the seed.
use super::{config::ModuleConfig, priority::Party};
use xivsim_sim_core::{view::WorldView, EntityRef, SimEvent, StampedEvent};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Signals {
    pub cue: Cue,
    pub prey: u8,
    pub thunder: u8,
    pub doom: u8,
    pub stacks: u8,
    pub spreads: u8,
    pub water: u8,
    pub lightning: u8,
    pub sentence: u8,
    pub restraining: u8,
    pub aggravated: u8,
    pub house: u8,
    pub light_beacon: u8,
    pub light: u8,
    pub dark_beacon: u8,
    pub dark: u8,
    pub crystals: u8,
    pub projections: [u8; 8],
    pub numbers: [u8; 8],
}

use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Cue {
    #[default]
    #[serde(rename = "")]
    None,
    Bjcc,
    Inception,
    PostCrystals,
    Wormhole,
    Final,
    Alpha,
    Beta,
}

// Closed vocabulary. No expression evaluator, executable code or file paths in a pack.
macro_rules! signals {
    ($($name:ident => $field:ident),+) => {
        #[derive(Clone, Copy, Debug, Deserialize)]
        #[serde(rename_all="snake_case")]
        pub enum Signal { $($name),+ }
        impl Signals {
            fn mask(&mut self, signal: Signal) -> &mut u8 {
                match signal { $(Signal::$name => &mut self.$field),+ }
            }
        }
    };
}
signals!(Prey=>prey, Thunder=>thunder, Doom=>doom, Stacks=>stacks, Spreads=>spreads,
    Water=>water, Lightning=>lightning, Sentence=>sentence, Restraining=>restraining,
    Aggravated=>aggravated, House=>house, LightBeacon=>light_beacon, Light=>light,
    DarkBeacon=>dark_beacon, Dark=>dark);

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Source {
    Status(Signal),
    Derived(Derived),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Derived {
    SameRole,
    Rest,
    Unmarked,
    Untethered,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Encounters {
    statuses: BTreeMap<u32, Signal>,
    number_prefix: String,
    crystal_tether: u32,
    projection_tether: u32,
    pub dragons: [u32; 3],
    phases: BTreeMap<String, Cue>,
    calls: BTreeMap<String, Cue>,
    pub rules: Vec<Rule>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub id: String,
    #[serde(skip)]
    tea: bool,
    #[serde(default)]
    cues: Vec<Cue>,
    #[serde(default)]
    groups: Vec<(Source, u8)>,
    #[serde(default)]
    order: Vec<usize>,
    #[serde(default)]
    projections: Vec<u8>,
    #[serde(default)]
    numbers: bool,
    #[serde(default)]
    pub transfer: bool,
    #[serde(default)]
    hold: Vec<Cue>,
    #[serde(default)]
    end: Vec<u32>,
    #[serde(default)]
    hits: u8,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Pattern {
    pub rule: usize,
    pub masks: [u8; 8],
}

impl Rule {
    pub fn assign(&self, pattern: Pattern, party: &Party, options: &ModuleConfig) -> Vec<(usize, usize)> {
        if self.transfer {
            return pattern
                .masks
                .iter()
                .enumerate()
                .filter_map(|(i, &mask)| (mask.count_ones() == 1).then(|| (i, mask.trailing_zeros() as usize)))
                .collect();
        }
        let mut roles = Vec::with_capacity(8);
        for mask in pattern.masks {
            if mask != 0 {
                roles.extend(party.sorted(mask, options));
            }
        }
        if self.order.is_empty() {
            roles.into_iter().enumerate().collect()
        } else {
            self.order
                .iter()
                .enumerate()
                .filter_map(|(role, &i)| Some((role, *roles.get(i)?)))
                .collect()
        }
    }

    pub fn hold(&self, s: Signals, only_me: bool) -> bool {
        let cues = if self.hold.is_empty() { &self.cues } else { &self.hold };
        !self.end.is_empty()
            && cues.contains(&s.cue)
            && (!self.numbers || s.numbers != [0; 8])
            && (!self.transfer || !only_me)
    }

    pub fn ends(&self, events: &[StampedEvent], cuts: &mut u8) -> bool {
        for e in events {
            if let SimEvent::ActionEffect { aid, .. } = &e.ev {
                if self.end.contains(aid) {
                    *cuts = cuts.saturating_add(1);
                    if *cuts >= self.hits.max(1) {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn masks(&self, mut s: Signals, party: &Party) -> Option<[u8; 8]> {
        if !self.cues.is_empty() && !self.cues.contains(&s.cue) {
            return None;
        }
        if self.numbers {
            return complete(&s.numbers).then_some(s.numbers);
        }
        let mut masks = [0; 8];
        if !self.projections.is_empty() {
            if !complete(&s.projections) {
                return None;
            }
            for (dest, &group) in masks.iter_mut().zip(&self.projections) {
                for (i, p) in s.projections.iter().enumerate() {
                    if group & (1 << i) != 0 {
                        *dest |= p;
                    }
                }
            }
            return Some(masks);
        }
        let mut used = 0u8;
        for (out, (source, count)) in masks.iter_mut().zip(&self.groups) {
            let mask = match source {
                Source::Status(signal) => *s.mask(*signal),
                Source::Derived(Derived::SameRole) => {
                    let support = (0..8).filter(|&i| party.role(i) < 2).fold(0u8, |m, i| m | (1 << i));
                    let role = if used & support == 0 { !support } else { support };
                    if role & used != used {
                        return None;
                    }
                    role & !used
                }
                Source::Derived(Derived::Rest) => !used,
                Source::Derived(Derived::Unmarked) => !(s.stacks | s.spreads),
                Source::Derived(Derived::Untethered) => !s.crystals,
            };
            if self.transfer {
                if mask.count_ones() != 1 {
                    continue;
                }
            } else if used & mask != 0 || mask.count_ones() != u32::from(*count) {
                return None;
            }
            used |= mask;
            *out = mask;
        }
        (used != 0).then_some(masks)
    }
}

impl Encounters {
    pub fn validate(&mut self, catalog: &super::config::Catalog) -> bool {
        if self.number_prefix.is_empty()
            || self.statuses.is_empty()
            || self.rules.is_empty()
            || self.rules.len() != catalog.modules.iter().filter(|m| !m.fields.is_empty()).count()
        {
            return false;
        }
        let mut ids = std::collections::BTreeSet::new();
        for r in &mut self.rules {
            let Some(module) = catalog.find(&r.id) else {
                return false;
            };
            r.tea = module.fight == "tea";
            let n = module.fields.len();
            if !ids.insert(&r.id)
                || n == 0
                || n > 8
                || r.groups.len() > 8
                || r.projections.len() > 8
                || [r.numbers, !r.projections.is_empty(), !r.groups.is_empty()]
                    .into_iter()
                    .filter(|v| *v)
                    .count()
                    != 1
                || (r.numbers && n != 8)
                || (r.transfer && r.groups.len() != n)
                || (!r.groups.is_empty()
                    && (r.groups.iter().any(|g| g.1 == 0) || r.groups.iter().map(|g| g.1 as usize).sum::<usize>() != n))
            {
                return false;
            }
            if !r.projections.is_empty() {
                let mut used = 0;
                for &g in &r.projections {
                    if g == 0 || g & used != 0 {
                        return false;
                    }
                    used |= g;
                }
                if used != 255 || n != 8 {
                    return false;
                }
            }
            if !r.order.is_empty() {
                let mut order = r.order.clone();
                order.sort_unstable();
                if !order.into_iter().eq(0..n) {
                    return false;
                }
            }
        }
        true
    }

    pub fn pattern(&self, tea: bool, signals: Signals, party: &Party) -> Option<Pattern> {
        self.rules
            .iter()
            .enumerate()
            .filter(|(_, r)| r.tea == tea)
            .find_map(|(rule, r)| {
                Some(Pattern {
                    rule,
                    masks: r.masks(signals, party)?,
                })
            })
    }

    pub fn milestone<'a>(&self, phase: &str, tick: u64, calls: impl Iterator<Item = (u64, &'a str)>) -> (Cue, u64) {
        let mut previous = (0, self.phases.get(phase).copied().unwrap_or_default());
        let mut next = u64::MAX;
        for (fire, call) in calls {
            let Some(&cue) = self.calls.get(call) else {
                continue;
            };
            if fire > tick {
                next = next.min(fire)
            } else if fire >= previous.0 {
                previous = (fire, cue);
            }
        }
        (previous.1, next)
    }
}

fn complete(masks: &[u8; 8]) -> bool {
    masks.iter().all(|n| n.count_ones() == 1) && masks.iter().fold(0, |a, x| a | x) == 255
}

impl Signals {
    pub fn read(view: &WorldView, cue: Cue, tea: bool, rules: &Encounters) -> Self {
        let mut s = Self { cue, ..Self::default() };
        for p in &view.players {
            let bit = 1 << p.slot.index();
            for st in &p.statuses {
                if let Some(&signal) = rules.statuses.get(&(st.sid as u32)) {
                    *s.mask(signal) |= bit;
                }
            }
        }
        if tea {
            for marker in &view.headmarkers {
                let EntityRef::Player(slot) = marker.tgt else { continue };
                if let Some(n) = marker
                    .marker
                    .as_deref()
                    .and_then(|s| s.strip_prefix(&rules.number_prefix))
                    .and_then(|s| s.parse::<usize>().ok())
                    .filter(|n| (1..=8).contains(n))
                {
                    s.numbers[n - 1] = 1 << slot.index();
                }
            }
            // Projection tether order is significant. Inception uses the
            // complement of the four tethered players.
            let mut used = 0;
            let mut count = 0;
            for t in &view.tethers {
                let slot = match (t.src, t.tgt) {
                    (EntityRef::Player(p), _) | (_, EntityRef::Player(p)) => p,
                    _ => continue,
                };
                let bit = 1 << slot.index();
                if t.tether as u32 == rules.crystal_tether {
                    s.crystals |= bit;
                }
                if t.tether as u32 == rules.projection_tether && used & bit == 0 && count < 8 {
                    used |= bit;
                    s.projections[count] = bit;
                    count += 1;
                }
            }
        }
        s
    }
}
