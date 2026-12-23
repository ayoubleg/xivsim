//! Bot steering primitives and generic per-tick behaviours (01 §14.1-14.4).

use crate::geom::{angle_difference, bearing_of, fposmod, segment_distance, CENTER, PLAYER_HITBOX, SEG_EPS2};
use crate::defs::{ActionEffectKind, RunDefs};
use crate::event::SimEvent;
use crate::script::ScriptCall;
use crate::types::{EntityRef, Pilot, Slot, Vec2};
use crate::world::{AvoidZone, Ease, Tween, TweenKind, Via, World};

/// `VIA_REACH_Y := 0.8` (SEQ:445).
pub const VIA_REACH: f64 = 0.8;
/// `SPRINT_S := 10.0` (SEQ:425).
pub const SPRINT_S: f64 = 10.0;
/// Arm's Length / kb resist of the human (PMC:29 `arms_length_duration := 6.0`).
pub const ARMS_LENGTH_S: f64 = 6.0;
/// Knockback default duration (PCH:98 `time: float = 0.5`).
pub const KNOCKBACK_S: f64 = 0.5;

/// Returns a waypoint going round the first avoid zone (insertion order) the straight path crosses, or None:
/// exact transcription of `_detour` (SEQ:511-545), converted from sim units to yalms (every comparison is linear in
/// the scale except the constants converted in `geom`).
pub fn detour(zones: &[AvoidZone], from: Vec2, to: Vec2, extra: f64) -> Option<Vec2> {
    for z in zones {
        let c = z.center;
        let zone = z.r - PLAYER_HITBOX; // standing there counts as inside
        let mut r = z.r + 0.6 + if z.soft { 0.0 } else { extra.max(-0.5) };
        if from.distance(c) < zone {
            continue; // already inside: go straight
        }
        if to.distance(c) < r {
            let lethal = z.r + PLAYER_HITBOX + 0.1;
            if z.soft || to.distance(c) < lethal || segment_distance(from, to, c) >= lethal {
                continue;
            }
            r = lethal;
        }
        let seg = to - from;
        let t = ((c - from).dot(seg) / seg.length_squared().max(SEG_EPS2)).clamp(0.0, 1.0);
        if (from + seg * t).distance(c) >= r {
            continue;
        }
        if t <= 0.0 {
            continue; // walking away
        }
        let a_from = (from - c).angle();
        let mut turn = signf(angle_difference(a_from, (to - c).angle()));
        if turn == 0.0 {
            turn = 1.0;
        }
        let step = c + Vec2::from_angle(a_from + turn * 50f64.to_radians()) * (r * 1.1).max(from.distance(c));
        if waypoint_ok(zones, from, step) {
            return Some(step);
        }
        let better = alternative_waypoint(zones, from, to, c, r, a_from);
        return Some(better.unwrap_or(step));
    }
    None
}

/// Godot `signf`.
fn signf(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// `_waypoint_ok` (SEQ:549-561): `p` outside every non-soft zone and the walk from -> p crosses none of them.
pub fn waypoint_ok(zones: &[AvoidZone], from: Vec2, p: Vec2) -> bool {
    for z in zones {
        if z.soft {
            continue;
        }
        let c = z.center;
        let zone = z.r - PLAYER_HITBOX;
        if p.distance(c) < zone + 0.3 {
            return false;
        }
        if from.distance(c) < zone {
            continue;
        }
        if segment_distance(from, p, c) < zone + 0.3 {
            return false;
        }
    }
    true
}

/// `_alternative_waypoint` (SEQ:572-587).
fn alternative_waypoint(zones: &[AvoidZone], from: Vec2, to: Vec2, c: Vec2, r: f64, a_from: f64) -> Option<Vec2> {
    let mut best = None;
    let mut best_score = f64::INFINITY;
    for turn in [1.0, -1.0] {
        for deg in [30.0f64, 50.0, 70.0, 90.0, 120.0] {
            for radius in [(r * 1.1).max(from.distance(c)), r * 1.1, r * 1.3] {
                let cand = c + Vec2::from_angle(a_from + turn * deg.to_radians()) * radius;
                // `cand.length() > yl(19.5)`: distance to the sim origin = arena centre.
                if (cand - CENTER).length() > 19.5 || !waypoint_ok(zones, from, cand) {
                    continue;
                }
                let mut score = from.distance(cand) + cand.distance(to);
                if !waypoint_ok(zones, cand, to) && !near_zone(zones, to) {
                    score += 100.0;
                }
                if score < best_score {
                    best_score = score;
                    best = Some(cand);
                }
            }
        }
    }
    best
}

/// `_near_zone` (SEQ:591-595).
fn near_zone(zones: &[AvoidZone], p: Vec2) -> bool {
    zones.iter().any(|z| p.distance(z.center) < z.r + 0.6)
}

impl World {
    /// `character.move_to(v)` (PCH:219-221): walk target, `at_target = false`.
    pub(crate) fn raw_move_to(&mut self, slot: Slot, p: Vec2) {
        let nav = &mut self.player_mut(slot).nav;
        nav.at_target = false;
        nav.target = Some(p);
    }

    /// `move(role, pos)` (SEQ:473-486) with the ghost / hold rules of 01 §14.2.
    pub fn move_to(&mut self, slot: Slot, pos: Vec2) {
        let zones_empty = self.avoid_zones.is_empty();
        let locked = self.players_locked();
        let p = self.player_mut(slot);
        if p.dead {
            // R11: a dead seat takes no strat move (it stays where it died)
            return;
        }
        p.nav.via = None;
        if p.pilot == Pilot::Human {
            p.nav.ghost = Some(pos);
            return;
        }
        if locked {
            // a time stop (`World::players_locked`): the bot cannot walk, so a walk under way is dropped and the move is
            // not queued for the end of the window (it stays where it is, as the human seat does)
            let here = p.pos;
            p.nav.final_dest = None;
            self.raw_move_to(slot, here);
            return;
        }
        if p.nav.hold {
            p.nav.held = Some(pos);
            return;
        }
        p.nav.final_dest = Some(pos);
        let from = p.pos;
        let extra = p.nav.detour_extra;
        let w = if zones_empty { None } else { detour(&self.avoid_zones, from, pos, extra) };
        match w {
            None => {
                self.player_mut(slot).nav.final_dest = None;
                self.raw_move_to(slot, pos);
            }
            Some(w) => self.raw_move_to(slot, w),
        }
    }

    /// `move_all` (SEQ:611-615): `move_to` in SEAT order (not the order of the map).
    pub fn move_all(&mut self, positions: &[(Slot, Vec2)]) {
        for s in Slot::ALL {
            if let Some((_, p)) = positions.iter().find(|(k, _)| *k == s) {
                self.move_to(s, *p);
            }
        }
    }

    /// `teleport_all` (SEQ:616-619): writes the ground position (keeps y), humans included; target and at_target
    /// untouched.
    pub fn teleport_all(&mut self, positions: &[(Slot, Vec2)]) {
        for (s, p) in positions {
            self.player_mut(*s).pos = *p;
        }
    }

    /// R13 (user ruling 2026-12-02): a bot steps aside through `p` and then resumes the walk it had (its destination
    /// and the rest of its route are kept): the tool of the strat scripts to walk round a player they must not touch.
    /// Nothing for a human seat, a dead seat or a bot standing on its spot.
    pub fn step_aside(&mut self, slot: Slot, p: Vec2) {
        let pl = self.player(slot);
        if pl.pilot == Pilot::Human || pl.dead || pl.nav.at_target {
            return;
        }
        let Some(resume) = pl.nav.final_dest.or(pl.nav.target) else { return };
        let mut rest = vec![resume];
        if let Some(v) = &pl.nav.via {
            rest.extend(v.rest.iter().copied());
        }
        let nav = &mut self.player_mut(slot).nav;
        nav.final_dest = None;
        nav.via = Some(Via { cur: p, rest });
        self.raw_move_to(slot, p);
    }

    /// `move_via` (SEQ:447-453).
    pub fn move_via(&mut self, slot: Slot, points: &[Vec2]) {
        let Some(first) = points.first().copied() else { return };
        self.move_to(slot, first);
        if points.len() > 1 {
            self.player_mut(slot).nav.via = Some(Via { cur: first, rest: points[1..].to_vec() });
        }
    }

    /// A player action (R7, user ruling 2026-12-02: a bot is a player). The one path for a human seat
    /// (`CommandKind::UseAction` / `Sprint` / `ArmsLength`) and for a bot (`use_action` of the strat scripts). Refused
    /// (Ok(false)) when the seat does not have the action, is dead or fleeing, or the action is on recast. Otherwise: an
    /// `ActionEffect` from the seat on itself, the status `key` for `duration` s (it replaces a running one), the
    /// recast. Unknown action key: error.
    pub fn use_action(&mut self, defs: &RunDefs, slot: Slot, key: &str) -> Result<bool, crate::sim::SimError> {
        self.use_action_on(defs, slot, key, None)
    }

    /// `use_action` with the target the player had selected (R26): only Provoke reads it (an NPC; refused when it is out of
    /// range, hidden, untargetable or not an NPC). Without a target Provoke keeps taking the
    /// nearest NPC held by another seat (the P3 / P4 bots of before the swap).
    pub fn use_action_on(&mut self, defs: &RunDefs, slot: Slot, key: &str, target: Option<EntityRef>) -> Result<bool, crate::sim::SimError> {
        let a = defs.actions.iter().find(|a| a.key == key).ok_or_else(|| crate::sim::SimError::unknown("action", key))?;
        if !self.action_ready(defs, slot, key) {
            return Ok(false);
        }
        let now = self.clock.run_tick;
        if matches!(a.effect, ActionEffectKind::Provoke | ActionEffectKind::Shirk) {
            return Ok(self.use_enmity_action(defs, slot, a, target));
        }
        // A ground action is never an implicit self cast or a cast on the selected NPC.
        if matches!(a.effect, ActionEffectKind::GroundLimitBreak { .. }) {
            return Ok(false);
        }
        if let ActionEffectKind::TankLimitBreak { until, .. } = a.effect {
            // Both tanks draw from the same charge. Lock the job-specific actions before the next
            // command, including a second input on the very same tick. Death does not refund the LB.
            self.spend_limit_break(defs, a, until);
            let targets: Vec<_> = Slot::ALL.into_iter().filter(|s| !self.player(*s).dead).map(EntityRef::Player).collect();
            self.emit(SimEvent::ActionEffect { src: EntityRef::Player(slot), aid: a.id, targets: targets.clone(), pos: Some(self.player(slot).pos) });
            for target in targets {
                if let EntityRef::Player(s) = target {
                    self.replace_status_silently(s, key);
                    self.add_status(defs, target, key, a.duration, 1, 0)?;
                }
            }
            return Ok(true);
        }
        let ready = now + (a.recast * crate::TICK_HZ as f64).round() as u64;
        // Changing appearance or returning a seat to its bot cannot refund an
        // invulnerability. The recast belongs to the action that was used.
        if matches!(a.effect, ActionEffectKind::Invulnerability | ActionEffectKind::KnockbackImmunity) {
            for other in defs.actions.iter().filter(|x| x.effect == a.effect) {
                self.player_mut(slot).recasts.insert(other.key.clone(), ready);
            }
        } else {
            self.player_mut(slot).recasts.insert(key.to_string(), ready);
        }
        let at = self.player(slot).pos;
        self.emit(SimEvent::ActionEffect { src: EntityRef::Player(slot), aid: a.id, targets: vec![EntityRef::Player(slot)], pos: Some(at) });
        self.replace_status_silently(slot, key);
        self.add_status(defs, EntityRef::Player(slot), key, a.duration, 1, 0)?;
        if a.effect == ActionEffectKind::Invulnerability {
            self.player_mut(slot).invuln_until = Some(now + (a.duration.ceil() * crate::TICK_HZ as f64) as u64);
        }
        if a.effect == ActionEffectKind::Sprint {
            // the status's end (status.rs: removed when `elapsed >= ceil(duration) * 60`)
            self.player_mut(slot).sprint_until = Some(now + (a.duration.ceil() * crate::TICK_HZ as f64) as u64);
        }
        Ok(true)
    }

    /// Provoke / Shirk (R24): the enmity head of the NPCs (`Npc::aggro`) changes through `set_aggro`, as a tank's actions do in the
    /// game. Provoke: the nearest targetable NPC within `PROVOKE_RANGE_Y` (edge to edge) held by another seat comes to the user.
    /// Shirk: the NPCs the user holds go to the other tank. Explicit Provoke and Shirk can also
    /// reinforce the current tank's lead on pull. Only changes of leader emit AggroChanged.
    fn use_enmity_action(&mut self, defs: &RunDefs, slot: Slot, a: &crate::defs::ActionDef, target: Option<EntityRef>) -> bool {
        let here = self.player(slot).pos;
        let mut ids = Vec::new();
        let mut give_to = None;
        if a.effect == ActionEffectKind::Provoke && target.is_some() {
            // explicit target (R26): that NPC, in range, as in the game
            if let Some(EntityRef::Npc(id)) = target {
                let ok = self.npc(id).is_some_and(|n| {
                    n.targetable && n.visible && here.distance(n.pos) - n.hitbox <= crate::defs::PROVOKE_RANGE_Y
                });
                if ok {
                    ids.push(id);
                }
            }
        } else if a.effect == ActionEffectKind::Provoke {
            let mut best: Option<(f64, crate::types::NpcId)> = None;
            for (i, s) in self.npcs.iter().enumerate() {
                let Some(n) = s.npc.as_ref() else { continue };
                if !n.targetable || !n.visible || n.aggro.is_none() || n.aggro == Some(slot) {
                    continue;
                }
                let d = here.distance(n.pos) - n.hitbox;
                if d <= crate::defs::PROVOKE_RANGE_Y && best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, crate::types::NpcId { index: i as u32, gen: s.gen }));
                }
            }
            ids.extend(best.map(|(_, id)| id));
        } else {
            let provokers: Vec<String> = defs.actions.iter().filter(|x| x.effect == ActionEffectKind::Provoke).map(|x| x.key.clone()).collect();
            give_to = Slot::ALL.into_iter().find(|s| {
                *s != slot && !self.player(*s).dead && here.distance(self.player(*s).pos) <= crate::defs::PROVOKE_RANGE_Y
                    && provokers.iter().any(|k| self.has_action(defs, *s, k))
            });
            if give_to.is_some() {
                for (i, s) in self.npcs.iter().enumerate() {
                    if s.npc.as_ref().is_some_and(|n| n.aggro == Some(slot)) {
                        ids.push(crate::types::NpcId { index: i as u32, gen: s.gen });
                    }
                }
            }
        }
        let reinforce = give_to.is_some_and(|other| self.live_npcs().any(|(_, n)| {
            n.targetable && n.visible && n.aggro == Some(other)
        }));
        if ids.is_empty() && !reinforce {
            return false;
        }
        let now = self.clock.run_tick;
        self.player_mut(slot).recasts.insert(a.key.clone(), now + (a.recast * crate::TICK_HZ as f64).round() as u64);
        let targets = match give_to {
            Some(s) => vec![EntityRef::Player(s)],
            None => ids.iter().map(|id| EntityRef::Npc(*id)).collect(),
        };
        self.emit(SimEvent::ActionEffect { src: EntityRef::Player(slot), aid: a.id, targets, pos: Some(here) });
        for id in ids {
            self.set_aggro(id, Some(give_to.unwrap_or(slot)));
        }
        true
    }

    /// R26: the seat is under a tank invulnerability (status of an `Invulnerability` action running).
    pub fn invulnerable(&self, slot: Slot) -> bool {
        self.player(slot).invuln_until.is_some_and(|t| self.clock.run_tick < t)
    }

    fn spend_limit_break(&mut self, defs: &RunDefs, action: &crate::defs::ActionDef, until: u64) {
        let duration = (until - self.clock.phase_tick).max((action.recast * crate::TICK_HZ as f64).round() as u64);
        let ready = self.clock.run_tick.saturating_add(duration);
        for other in Slot::ALL {
            for lb in &defs.actions {
                if lb.effect == action.effect && (self.has_action(defs, other, &lb.key)
                    || defs.jobs.actions.get(&other).is_some_and(|by_job| by_job.values().any(|keys| keys.contains(&lb.key)))) {
                    self.player_mut(other).recasts.insert(lb.key.clone(), ready);
                }
            }
        }
    }

    /// The position comes from the client or the bot. Only the host decides whether
    /// the cast starts and what gets hit. A second caster cannot spend the same LB.
    pub fn use_ground_action(&mut self, defs: &RunDefs, slot: Slot, action: u32, at: Vec2) -> bool {
        let Some(a) = defs.actions.iter().find(|a| a.id == action) else { return false };
        let ActionEffectKind::GroundLimitBreak { until, range, radius, resolve_ticks, .. } = a.effect else { return false };
        let p = self.player(slot);
        if self.ground_cast.is_some() || !self.action_ready(defs, slot, &a.key)
            || self.players_locked() || p.sliding || p.frozen || !at.is_finite() || p.pos.distance(at) > f64::from(range)
        {
            return false;
        }
        self.ground_cast = Some(super::GroundCast {
            slot, action, origin: p.pos, at, radius,
            resolve_tick: self.clock.phase_tick.saturating_add(resolve_ticks),
        });
        self.spend_limit_break(defs, a, until);
        self.cast(EntityRef::Player(slot), action, a.duration, None, false);
        true
    }

    /// Interrupt on actual displacement (including knockback) or death. An interrupted
    /// spell returns the shared charge. After resolution the point is independent of the caster.
    pub(crate) fn update_ground_cast(&mut self, defs: &RunDefs) -> Option<super::GroundCast> {
        let cast = self.ground_cast?;
        let caster = self.player(cast.slot);
        let equipped = defs.actions.iter().any(|a| a.id == cast.action && self.has_action(defs, cast.slot, &a.key));
        if !equipped || caster.dead || caster.pos.distance(cast.origin) > 0.05 {
            self.ground_cast = None;
            if let Some(a) = defs.actions.iter().find(|a| a.id == cast.action) {
                for action in defs.actions.iter().filter(|other| other.effect == a.effect) {
                    for p in &mut self.players {
                        p.recasts.remove(&action.key);
                    }
                }
            }
            return None;
        }
        if self.clock.phase_tick < cast.resolve_tick {
            return None;
        }
        self.ground_cast.take()
    }

    /// The seat has this action (pack.toml [actions] of its role).
    pub fn has_action(&self, defs: &RunDefs, slot: Slot, key: &str) -> bool {
        defs.actions_for(slot, &self.personal_jobs).is_some_and(|v| v.iter().any(|k| k == key))
    }

    /// The action could be used now (owned, alive, free to act, off recast, inside its phase window).
    pub fn action_ready(&self, defs: &RunDefs, slot: Slot, key: &str) -> bool {
        let now = self.clock.run_tick;
        let player = self.player(slot);
        self.has_action(defs, slot, key)
            && !player.dead
            && !player.fleeing(now)
            && player.recasts.get(key).is_none_or(|&t| now >= t)
            && defs.actions.iter().any(|a| a.key == key && a.effect.available_at(self.clock.phase, self.clock.phase_tick))
    }

    /// The seat's first action with this effect (its anti-knockback: Arm's Length or Surecast).
    pub fn action_with_effect(&self, defs: &RunDefs, slot: Slot, effect: ActionEffectKind) -> Option<String> {
        let keys = defs.actions_for(slot, &self.personal_jobs)?;
        keys.iter().find(|k| defs.actions.iter().any(|a| &a.key == *k && a.effect == effect)).cloned()
    }

    /// Knockback immunity: ONLY a status of an action with `KnockbackImmunity` on the seat now (R7).
    pub fn kb_immune(&self, defs: &RunDefs, slot: Slot) -> bool {
        let st = &self.player(slot).statuses;
        defs.actions.iter().any(|a| a.effect == ActionEffectKind::KnockbackImmunity && st.iter().any(|s| s.name == a.key))
    }

    /// `add_avoid_zone` (SEQ:491-498): insertion order kept; an existing key is replaced IN PLACE (Godot dictionary).
    pub fn add_avoid_zone(&mut self, key: &str, center: Vec2, r: f64, soft: bool) {
        let owner = self.owner();
        let z = AvoidZone { key: key.to_string(), center, r, soft, owner };
        match self.avoid_zones.iter_mut().find(|z| z.key == key) {
            Some(existing) => *existing = z,
            None => self.avoid_zones.push(z),
        }
    }

    pub fn remove_avoid_zone(&mut self, key: &str) {
        self.avoid_zones.retain(|z| z.key != key);
    }

    /// SEQ:505-507.
    pub fn set_detour_extra(&mut self, slot: Slot, y: f64) {
        self.player_mut(slot).nav.detour_extra = y;
    }

    /// `hold_moves(role, bool)` (P4:714-719): `true` parks the following moves; `false` replays the last one.
    pub fn hold_moves(&mut self, slot: Slot, hold: bool) {
        let nav = &mut self.player_mut(slot).nav;
        nav.hold = hold;
        if !hold {
            if let Some(p) = nav.held.take() {
                self.move_to(slot, p);
            }
        }
    }

    /// `_mechanic_end` bot stop (SEQ:152-157): bots drop detour and route and walk to where they stand.
    pub fn stop_all_bots(&mut self) {
        for s in Slot::ALL {
            if self.player(s).pilot == Pilot::Human {
                continue;
            }
            let pos = self.player(s).pos;
            let nav = &mut self.player_mut(s).nav;
            nav.final_dest = None;
            nav.via = None;
            self.raw_move_to(s, pos);
        }
    }

    /// `knockback(distance, source, time)` (PCH:98-110): ignored when the seat has a knockback-immunity status (R7:
    /// the status of Arm's Length / Surecast, nothing else); `sliding`; cubic-out tween to
    /// `pos + normalize(pos - from) * dist`, y -> 0; the walk target is NOT cancelled.
    pub fn knockback(&mut self, defs: &RunDefs, slot: Slot, dist: f64, from: Vec2, secs: f64) {
        if self.kb_immune(defs, slot) {
            return;
        }
        let p = self.player_mut(slot);
        p.sliding = true;
        let to = p.pos + (p.pos - from).normalized() * dist;
        self.start_player_tween(slot, to, Some(0.0), secs, Ease::CubicOut, TweenKind::Knockback, None);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn start_player_tween(&mut self, slot: Slot, to: Vec2, to_y: Option<f64>, secs: f64, ease: Ease, kind: TweenKind,
        on_done: Option<ScriptCall>) {
        let subject = EntityRef::Player(slot);
        // One movement tween per player: a new one replaces the running one (Godot would run both, the last
        // created one winning each frame).
        self.tweens.retain(|t| t.subject != subject);
        let seq = self.next_seq();
        let owner = self.owner();
        self.tweens.push(Tween {
            seq,
            subject,
            from: None,
            to,
            to_y,
            duration_s: secs,
            elapsed_ticks: 0,
            ease,
            owner,
            kind,
            on_done,
            from_y: None,
        });
    }

    /// Temporal Stasis freeze (P3:790-801, player.gd:83-111): blocks human and bot movement.
    pub fn freeze(&mut self, slot: Slot, frozen: bool) {
        self.player_mut(slot).frozen = frozen;
    }

    /// Forced march (P4:776-797, 01 §14.2): linear, `sliding`, ignores kb resistance, y kept, humans and bots,
    /// moves held during the march. At the end (step 1): sliding = false, at_target = true, vel = 0, `on_done`,
    /// then `hold_moves(slot, false)`.
    pub fn slide_to(&mut self, slot: Slot, dest: Vec2, secs: f64, on_done: Option<ScriptCall>) {
        let p = self.player_mut(slot);
        p.nav.final_dest = None;
        p.nav.via = None;
        p.sliding = true;
        self.hold_moves(slot, true);
        self.start_player_tween(slot, dest, None, secs, Ease::Linear, TweenKind::Slide, on_done);
    }

    /// `look_at_direction(Vector3(deg))` of a bot (P3:771): no effect on a human seat (PCH:242-243).
    pub fn set_facing(&mut self, slot: Slot, deg: f64) {
        let p = self.player_mut(slot);
        if p.pilot == Pilot::Human || p.dead {
            return;
        }
        p.face = Some(fposmod(deg, 360.0));
    }

    /// `look_at_direction(point)` of a bot (P3:1618, PCH:241-246).
    pub fn face_toward(&mut self, slot: Slot, point: Vec2) {
        let p = self.player_mut(slot);
        if p.pilot == Pilot::Human || p.dead {
            return;
        }
        let d = point - p.pos;
        if d.length_squared() > 0.0 {
            p.face = Some(bearing_of(d));
        }
    }

    /// Named speed factor (tea_p3_slow_zones.gd:78-83): multiplicative, replaces an existing key.
    pub fn set_speed_factor(&mut self, slot: Slot, key: &str, f: f64) {
        let p = self.player_mut(slot);
        match p.speed_factors.iter_mut().find(|(k, _)| k == key) {
            Some(e) => e.1 = f,
            None => p.speed_factors.push((key.to_string(), f)),
        }
    }

    pub fn clear_speed_factor(&mut self, slot: Slot, key: &str) {
        self.player_mut(slot).speed_factors.retain(|(k, _)| k != key);
    }

    // --- per-tick behaviours (step 5) --------------------------------------------------------------------------------

    /// Step 5.2: `_update_detours` (SEQ:598-608).
    pub(crate) fn update_detours(&mut self) {
        for s in Slot::ALL {
            let p = self.player(s);
            let Some(dest) = p.nav.final_dest else { continue };
            if !p.nav.at_target {
                continue;
            }
            let next = detour(&self.avoid_zones, p.pos, dest, p.nav.detour_extra);
            match next {
                None => {
                    self.player_mut(s).nav.final_dest = None;
                    self.raw_move_to(s, dest);
                }
                Some(w) => self.raw_move_to(s, w),
            }
        }
    }

    /// Step 5.3: `_update_via` (SEQ:458-470).
    pub(crate) fn update_via(&mut self) {
        for s in Slot::ALL {
            let p = self.player(s);
            let Some(route) = p.nav.via.clone() else { continue };
            if p.nav.final_dest.is_some() {
                continue; // walking round a danger zone
            }
            if !p.nav.at_target && p.pos.distance(route.cur) > VIA_REACH {
                continue; // still on its way to the guide point
            }
            let mut rest = route.rest;
            if rest.is_empty() {
                self.player_mut(s).nav.via = None;
                continue;
            }
            let next = rest.remove(0);
            self.move_to(s, next); // cancels the route, put back what is left
            if !rest.is_empty() {
                self.player_mut(s).nav.via = Some(Via { cur: next, rest });
            }
        }
    }
}
