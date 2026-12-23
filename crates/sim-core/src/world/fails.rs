//! Vulnerabilities, fails, deaths, death wall (01 §11).

use serde::{Deserialize, Serialize};

use crate::defs::{DeathwallMode, RunDefs};
use crate::event::SimEvent;
use crate::geom::YALM;
use crate::types::{keys, EntityRef, Pilot, Slot, Text, TextArg};
use crate::world::{EndKind, EndMarker, FailRecord, World};
use crate::TICK_HZ;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VulnSpec {
    pub key: String,
    pub secs: f64,
    /// ids.toml [status.*]
    pub status: Option<String>,
}

/// Capsule radius of a bot body: `bot.tscn:7` `radius = 0.3` sim units (01 §11.2).
pub const BOT_BODY_RADIUS: f64 = 0.3 / YALM;
/// Capsule radius of the human player body: `player.tscn:9` `radius = 0.01` sim units (01 §11.2).
pub const HUMAN_BODY_RADIUS: f64 = 0.01 / YALM;
/// R10: with prevented deaths, a seat held on the death wall gets a new line only after coming back this far inside
/// (yalms; a choice, no source).
pub const WALL_REARM_Y: f64 = 0.5;

impl World {
    fn push_fail(&mut self, text: Text, counted: bool, listed: bool, death_of: Option<Slot>) {
        let phase_tick = self.clock.phase_tick;
        let phase = self.clock.phase;
        self.fails.push(FailRecord { phase_tick, text: text.clone(), counted, listed, death_of, phase });
        if counted {
            self.fail_count += 1;
        }
        if listed {
            self.emit(SimEvent::Fail { text });
        } else {
            self.emit(SimEvent::SilentFail { text });
        }
    }

    /// SEQ:622-625. fail_count += 1, FailRecord pushed, Fail event.
    pub fn fail(&mut self, text: Text) {
        if !self.seek_protection {
            self.push_fail(text, true, true, None);
        }
    }

    /// SEQ:880-882. dead = true, then fail(Text "fail-death" { reason }).
    pub fn kill(&mut self, slot: Slot, reason: Text) {
        if self.invulnerable(slot) {
            // R26: a tank invulnerability (Holmgang / Superbolide) running: no damage death, no fail line
            return;
        }
        self.kill_any(slot, reason);
    }

    /// A failed group check bypasses personal mitigation. Keep the existing
    /// practice and seek rules, and never charge an already dead player twice.
    pub fn wipe_party(&mut self, reason: Text) {
        if self.seek_protection {
            return;
        }
        for slot in Slot::ALL {
            if !self.player(slot).dead {
                self.kill_any(slot, reason.clone());
            }
        }
        if self.players.iter().all(|p| p.dead) {
            // Let the impact play, then use the regular result/retry screen.
            // A full pull must not chain into the next phase after a wipe.
            // Mechanic end markers are checked against the lagged entry clock.
            let now = self.clock.phase_tick.saturating_sub(self.clock.entry_lag);
            let tick = now.saturating_add(2 * u64::from(TICK_HZ));
            let tick = self.clock.end.map_or(tick, |end| {
                let previous = match end.kind {
                    EndKind::Phase => end.tick.saturating_sub(self.clock.entry_lag),
                    EndKind::Mechanic => end.tick,
                };
                tick.min(previous)
            });
            self.clock.end = Some(EndMarker { tick, kind: EndKind::Mechanic });
        }
    }

    /// `kill` that no invulnerability stops (the death wall: not a damage death).
    pub(crate) fn kill_any(&mut self, slot: Slot, reason: Text) {
        if self.seek_protection {
            return;
        }
        if self.player(slot).wall_dead {
            // died at the wall (DeathwallMode::Kill): out of the fight, no second death line (user ruling 2026-12-02)
            return;
        }
        // R10 / R12 (practice, `RunConfig::immortal_players` / `immortal_bots`, by the seat's current pilot): the death
        // is recorded exactly as without it (same "DEATH:" line, counted, listed, journaled) but the seat stays alive
        // and keeps playing. Party seats only: `kill` only ever takes a seat; NPCs (P4 projections and clones
        // included) are removed by their own mechanics, untouched.
        self.die_or_prevent(slot);
        let text = Text::with(keys::FAIL_DEATH, vec![("reason", TextArg::Text(Box::new(reason)))]);
        self.push_fail(text, true, true, Some(slot));
    }

    /// SEQ:861-873. For each slot IN ORDER (duplicates processed twice):
    ///   if vulns[(slot,key)] > phase_tick -> kill(slot, "fail-hit-with-vuln" {who, spell, vuln: raw key})
    ///   vulns[(slot,key)] = phase_tick + round(secs * 60)
    ///   if status: replace_status_silently(slot, key) ; add_status(slot, status, secs)
    /// Does nothing when `vuln` is None (no damage is simulated).
    ///
    /// Godot removes the debuff named `vuln_key` (SEQ:871-872) and adds the icon under the name `vuln_key` too
    /// (SEQ:873): the status name is the vuln key; `status` selects the ids.toml entry giving its SID.
    pub fn hit(&mut self, defs: &RunDefs, slots: &[Slot], spell: Text, vuln: Option<&VulnSpec>)
        -> Result<(), crate::sim::SimError> {
        let Some(v) = vuln else { return Ok(()) };
        for &slot in slots {
            if self.invulnerable(slot) {
                // R26: the hit does nothing to a seat under a tank invulnerability (no vulnerability applied either)
                continue;
            }
            let now = self.clock.phase_tick;
            let k = (slot, v.key.clone());
            if self.vulns.get(&k).is_some_and(|&until| until > now) {
                let reason = Text::with(
                    keys::FAIL_HIT_WITH_VULN,
                    vec![
                        ("who", TextArg::Role(slot)),
                        ("spell", TextArg::Text(Box::new(spell.clone()))),
                        ("vuln", TextArg::Raw(v.key.clone())),
                    ],
                );
                self.kill(slot, reason);
            }
            self.vulns.insert(k, now + (v.secs * TICK_HZ as f64).round() as u64);
            if let Some(status) = &v.status {
                self.replace_status_silently(slot, &v.key);
                self.add_status_named(defs, EntityRef::Player(slot), status, &v.key, v.secs)?;
            }
        }
        Ok(())
    }

    /// add_status where the logical name (journal "name", has/remove key) differs from the ids.toml entry.
    fn add_status_named(&mut self, defs: &RunDefs, tgt: EntityRef, def_key: &str, name: &str, secs: f64)
        -> Result<(), crate::sim::SimError> {
        self.add_status(defs, tgt, def_key, secs, 1, 0)?;
        if def_key != name {
            if let EntityRef::Player(s) = tgt {
                if let Some(st) = self.player_mut(s).statuses.last_mut() {
                    st.name = name.to_string();
                }
            }
        }
        Ok(())
    }

    /// SEQ:876-877.
    pub fn has_vuln(&self, slot: Slot, key: &str) -> bool {
        self.vulns.get(&(slot, key.to_string())).is_some_and(|&until| until > self.clock.phase_tick)
    }

    /// SEQ:886-893. Counts in FIRST-APPEARANCE order across lists, kills when count > max_hits with
    /// "fail-hit-by-n" { who, count, spell }.
    pub fn check_overlaps(&mut self, lists: &[Vec<Slot>], spell: Text, max_hits: u32) {
        let mut count: Vec<(Slot, u32)> = Vec::new();
        for list in lists {
            for &s in list {
                match count.iter_mut().find(|(k, _)| *k == s) {
                    Some((_, c)) => *c += 1,
                    None => count.push((s, 1)),
                }
            }
        }
        for (slot, c) in count {
            if c > max_hits {
                let reason = Text::with(
                    keys::FAIL_HIT_BY_N,
                    vec![
                        ("who", TextArg::Role(slot)),
                        ("count", TextArg::Int(c as i64)),
                        ("spell", TextArg::Text(Box::new(spell.clone()))),
                    ],
                );
                self.kill(slot, reason);
            }
        }
    }

    /// P3:683-688. dead = true, fail_count += 1, FailRecord { counted: true, listed: false }, SilentFail event
    /// (console line only, NO fail-list line, NO Fail event). Once-per-role flags stay in the script (P3 `_oob`).
    pub fn count_death(&mut self, slot: Slot, console: Text) {
        if self.seek_protection {
            return;
        }
        // R10 / R12: prevented like `kill` (still counted, still on the console)
        self.die_or_prevent(slot);
        self.push_fail(console, true, false, Some(slot));
    }

    /// `arena_contains` (tea_arena.gd:165-169).
    pub fn arena_contains(&self, defs: &RunDefs, p: crate::types::Vec2) -> bool {
        self.arena(defs).contains(p)
    }

    pub fn arena<'a>(&self, defs: &'a RunDefs) -> &'a crate::defs::ArenaDef {
        defs.phases.get(self.clock.phase as usize).map(|p| &p.arena).unwrap_or(&defs.arena)
    }

    /// Death wall, after physics. Listed modes check when the body entirely leaves the platform,
    /// for a circle `|pos - c| > r + R_body`, once per exit, re-armed when the body overlaps again. The fail-list line is written two
    /// ticks later (measured, see below; 01 §11.2 assumed one), see [`World::deathwall_flush`].
    pub(crate) fn deathwall_detect(&mut self, defs: &RunDefs) {
        let arena = *self.arena(defs);
        if arena.deathwall == DeathwallMode::Off {
            return;
        }
        if self.seek_protection {
            // Keep the bots on the platform without scheduling new failure lines or freezing them at the edge.
            for p in &mut self.players {
                if !p.dead && !arena.contains(p.pos) {
                    let edge = arena.clamp(p.pos);
                    // Stay inside even if rounding puts a point on a circular boundary just outside it.
                    p.pos = edge + (arena.center - edge) * 1e-9;
                }
            }
            return;
        }
        let r = arena.shape.half_extent();
        let now = self.clock.phase_tick;
        if arena.deathwall == DeathwallMode::Kill {
            // R10 / R12 (practice, per pilot): the crossing is recorded like a death (prevented), the seat is held on
            // the edge (not frozen: it can walk back in); a new line only after it has come back 0.5 y inside.
            // User ruling 2026-12-02 otherwise: the fail is flagged on the tick the seat's centre crosses the edge (no
            // 2-tick delay, no fall); the seat dies there and stays there (frozen).
            for slot in Slot::ALL {
                if !self.immortal(slot) {
                    let p = self.player(slot);
                    if p.dead || arena.contains(p.pos) {
                        continue;
                    }
                    let who = if p.pilot == Pilot::Human {
                        Text::key(keys::NODE_NAME_HUMAN)
                    } else {
                        Text::with(keys::NODE_NAME_BOT, vec![("role", TextArg::Role(slot))])
                    };
                    let reason = Text::with(keys::FAIL_DEATHWALL, vec![("who", TextArg::Text(Box::new(who)))]);
                    self.kill_any(slot, reason);
                    let p = self.player_mut(slot);
                    p.frozen = true;
                    p.wall_out = true;
                    p.wall_dead = true;
                    continue;
                }
                let p = self.player(slot);
                let at = p.pos;
                let d = arena.shape.extent_of(at - arena.center);
                if p.wall_out {
                    if d < r - WALL_REARM_Y {
                        self.player_mut(slot).wall_out = false;
                    } else if d > r {
                        self.player_mut(slot).pos = arena.clamp(at);
                    }
                    continue;
                }
                if p.dead || d <= r {
                    continue;
                }
                let who = if p.pilot == Pilot::Human {
                    Text::key(keys::NODE_NAME_HUMAN)
                } else {
                    Text::with(keys::NODE_NAME_BOT, vec![("role", TextArg::Role(slot))])
                };
                let reason = Text::with(keys::FAIL_DEATHWALL, vec![("who", TextArg::Text(Box::new(who)))]);
                self.kill_any(slot, reason);
                let p = self.player_mut(slot);
                p.wall_out = true;
                p.pos = arena.clamp(at);
            }
            return;
        }
        for slot in Slot::ALL {
            let p = self.player_mut(slot);
            let body = if p.pilot == Pilot::Human { HUMAN_BODY_RADIUS } else { BOT_BODY_RADIUS };
            let touching = arena.overlaps_body(p.pos, body);
            if !p.wall_out && !touching {
                p.wall_out = true;
                // tea_arena.gd:172-176 re-checks that the CENTRE is outside (`contains`) before writing the line.
                // The line comes TWO ticks after the tick the body left the cylinder (01 §11.2 said one). Measured on
                // the 5 crossings of the oracle, all in oracle/human (P2 Missiles: the human seat walking east, south,
                // south-east, south-west, and a bot pushed out): exit sample f = c, fail line f = c + 2 every time.
                if !arena.contains(p.pos) {
                    p.wall_fail_at = Some(now + 2);
                }
            } else if p.wall_out && touching {
                p.wall_out = false;
            }
        }
    }

    /// Writes the pending death-wall lines due now: "<node name> hit deathwall." (tea_arena.gd:176), listed, counted
    /// only in `DeathwallMode::Counted` (SPEC §12.4).
    pub(crate) fn deathwall_flush(&mut self, defs: &RunDefs) {
        let mode = self.arena(defs).deathwall;
        let now = self.clock.phase_tick;
        for slot in Slot::ALL {
            let p = self.player_mut(slot);
            if p.wall_fail_at.is_some_and(|t| t <= now) {
                p.wall_fail_at = None;
                let who = if p.pilot == Pilot::Human {
                    Text::key(keys::NODE_NAME_HUMAN)
                } else {
                    Text::with(keys::NODE_NAME_BOT, vec![("role", TextArg::Role(slot))])
                };
                let text = Text::with(keys::FAIL_DEATHWALL, vec![("who", TextArg::Text(Box::new(who)))]);
                self.push_fail(text, mode == DeathwallMode::Counted, true, None);
            }
        }
    }
}
