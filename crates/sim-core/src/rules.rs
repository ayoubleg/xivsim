//! Declarative fail rules (01 §11.1, FailRules.cs model) and targeting rules (01 §12, TargetRules.cs model).

use serde::{Deserialize, Serialize};

use crate::defs::RunDefs;
use crate::sim::SimError;
use crate::types::{keys, EntityRef, Slot, Text, TextArg, Vec2};
use crate::world::World;

pub use crate::world::VulnSpec;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FailRule {
    pub key: String,
    /// FailRules.cs:13 ; toggled per run in RunConfig::rule_overrides
    pub enabled: bool,
    /// check_overlaps(max_hits)       FailRules.cs:14
    pub max_hits: u32,
    /// hit(..., vuln)                  FailRules.cs:15-17
    pub vuln: Option<VulnSpec>,
    /// kill if the target has this status   FailRules.cs:19
    pub kill_if_status: Option<String>,
    /// everyone in the zone dies if fewer       FailRules.cs:21 (0 = no minimum)
    pub min_stack: u32,
    /// hit by a shape aimed at someone else = death   FailRules.cs:23
    pub foreign_kills: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AimedHit {
    pub aimed_at: Option<Slot>,
    pub slots: Vec<Slot>,
}

/// Applies a declarative rule to the hits of one resolution. Order: `foreign_kills`, `min_stack`, `kill_if_status`,
/// `vuln`, then `max_hits` (01 §11.1; FailRules.cs fixes no order, choice listed in 01 §21.4). A disabled rule (or
/// one turned off in `RunConfig::rule_overrides`) does nothing.
pub fn resolve(world: &mut World, defs: &RunDefs, rule: &FailRule, hits: &[AimedHit], spell: Text)
    -> Result<(), SimError> {
    let enabled = world.config.rule_overrides.get(&rule.key).copied().unwrap_or(rule.enabled);
    if !enabled {
        return Ok(());
    }
    let spell_arg = || TextArg::Text(Box::new(spell.clone()));
    if rule.foreign_kills {
        for h in hits {
            let Some(aimed) = h.aimed_at else { continue };
            for &s in &h.slots {
                if s != aimed {
                    let reason = Text::with(keys::FAIL_HIT_FOREIGN, vec![("who", TextArg::Role(s)), ("spell", spell_arg())]);
                    world.kill(s, reason);
                }
            }
        }
    }
    if rule.min_stack > 0 {
        for h in hits {
            let n = h.slots.len() as u32;
            if n < rule.min_stack {
                for &s in &h.slots {
                    let reason = Text::with(
                        keys::FAIL_STACK_TOO_SMALL,
                        vec![
                            ("who", TextArg::Role(s)),
                            ("count", TextArg::Int(n as i64)),
                            ("min", TextArg::Int(rule.min_stack as i64)),
                            ("spell", spell_arg()),
                        ],
                    );
                    world.kill(s, reason);
                }
            }
        }
    }
    if let Some(status) = &rule.kill_if_status {
        for h in hits {
            for &s in &h.slots {
                if world.has_status(EntityRef::Player(s), status) {
                    let reason = Text::with(
                        keys::FAIL_HIT_WITH_VULN,
                        vec![("who", TextArg::Role(s)), ("spell", spell_arg()), ("vuln", TextArg::Raw(status.clone()))],
                    );
                    world.kill(s, reason);
                }
            }
        }
    }
    if let Some(v) = &rule.vuln {
        let all: Vec<Slot> = hits.iter().flat_map(|h| h.slots.iter().copied()).collect();
        world.hit(defs, &all, spell.clone(), Some(v))?;
    }
    let lists: Vec<Vec<Slot>> = hits.iter().map(|h| h.slots.clone()).collect();
    world.check_overlaps(&lists, spell, rule.max_hits);
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TargetRule {
    /// TargetRules.cs:44
    Closest { count: u32 },
    /// TargetRules.cs:45
    Furthest { count: u32 },
    /// TargetRules.cs:49
    Roles { slots: Vec<Slot> },
    /// TargetRules.cs:50
    All,
    /// replaces Random (TargetRules.cs:46-48): a named choice
    Choice { key: String, pool: Vec<Slot>, count: u32 },
}

/// `roles_by_distance` (SEQ:629-633): sort by distance², STABLE, ties broken by seat order (the order of `among`).
pub fn slots_by_distance(world: &World, point: Vec2, among: &[Slot]) -> Vec<Slot> {
    let mut v: Vec<(f64, usize, Slot)> =
        among.iter().enumerate().map(|(i, s)| (world.player(*s).pos.distance_squared(point), i, *s)).collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    v.into_iter().map(|(_, _, s)| s).collect()
}

/// Targets of a rule (01 §12). `include_dead` is explicit: TargetRules.cs keeps the living only
/// (TargetRules.cs:40), the Godot sim includes the dead (SEQ:741-742); translations from Godot pass `true`.
/// `Choice` uses [`World::target_choice_preview`] (pure, nothing recorded); use [`World::pick_targets`] to record the
/// draws in the run.
pub fn pick_targets(world: &World, rule: &TargetRule, origin: Vec2, include_dead: bool) -> Vec<Slot> {
    let candidates: Vec<Slot> = Slot::ALL.into_iter().filter(|s| include_dead || world.alive(*s)).collect();
    match rule {
        TargetRule::Closest { count } => {
            slots_by_distance(world, origin, &candidates).into_iter().take(*count as usize).collect()
        }
        TargetRule::Furthest { count } => {
            let mut v: Vec<(f64, usize, Slot)> = candidates
                .iter()
                .enumerate()
                .map(|(i, s)| (world.player(*s).pos.distance_squared(origin), i, *s))
                .collect();
            v.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            v.into_iter().take(*count as usize).map(|(_, _, s)| s).collect()
        }
        TargetRule::Roles { slots } => candidates.into_iter().filter(|s| slots.contains(s)).collect(),
        TargetRule::All => candidates,
        TargetRule::Choice { key, pool, count } => {
            let chosen = world.target_choice_preview(key, pool, *count);
            candidates.into_iter().filter(|s| chosen.contains(s)).collect()
        }
    }
}

impl World {
    /// Seats chosen by a `TargetRule::Choice`: Fisher-Yates of `pool` with the draws `key + "_" + i` (count i + 1),
    /// i = n-1 .. 1 (same construction as `roll_shuffle`, SEQ:648-653, on visible choice keys so `--choice=k_i=v`
    /// forces them), first `count`, returned in seat order. Pure: nothing is recorded.
    pub fn target_choice_preview(&self, key: &str, pool: &[Slot], count: u32) -> Vec<Slot> {
        let mut items = pool.to_vec();
        for i in (1..items.len()).rev() {
            let j = self.choices.preview(&format!("{key}_{i}"), (i + 1) as u32) as usize;
            items.swap(i, j);
        }
        items.truncate(count as usize);
        items.sort();
        items
    }

    /// Same as [`pick_targets`], recording the draws of a `Choice` rule in the run (tokens on the timeline).
    pub fn pick_targets(&mut self, rule: &TargetRule, origin: Vec2, include_dead: bool) -> Result<Vec<Slot>, SimError> {
        if let TargetRule::Choice { key, pool, .. } = rule {
            for i in (1..pool.len()).rev() {
                self.draw_key(&format!("{key}_{i}"), (i + 1) as u32, crate::world::DrawKind::Choice, Vec::new(), None)?;
            }
        }
        Ok(pick_targets(self, rule, origin, include_dead))
    }
}
