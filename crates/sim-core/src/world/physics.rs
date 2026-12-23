//! Commands (step 0), tweens (step 1) and character physics (step 3) (01 §6, §14.3, §14.5).

use crate::command::{CommandKind, InputState, PlayerCommand};
use crate::defs::{delay_ticks, ActionEffectKind, RunDefs};
use crate::geom::{bearing_dir, bearing_of, fposmod, steering_turn_deg, CENTER, YALM};
use crate::script::ScriptCall;
use crate::types::{EntityRef, Pilot, Slot, Vec2};

use crate::world::{Ease, Flee, TweenKind, World};
use crate::DT;

/// Run speed of every character: `move_speed = 14.3` sim/s (PCH:10, PMC:19) = 6.2174 y/s (journal "speed").
pub const BOT_SPEED: f64 = 14.3 / YALM;
/// Bot gravity: `gravity = 25.0` sim/s² (PCH:12).
pub const BOT_GRAVITY: f64 = 25.0 / YALM;
/// Human gravity: `gravity = 37.0` sim/s² (PMC:22).
pub const HUMAN_GRAVITY: f64 = 37.0 / YALM;
/// Human jump: `jump_force = 13.0` sim/s (PMC:21).
pub const JUMP_SPEED: f64 = 13.0 / YALM;
/// Rest height measured for the bots at floor contact in the P1 oracle journals (yalms).
pub const FLOOR_Y: f64 = -0.0164;
/// Height of a bot's walk target: `Vector3(x, 0, z)` (PCH:219-221); the 3D direction and the arrival distance of
/// PCH:178-189 include the `TARGET_Y - y` difference.
pub const TARGET_Y: f64 = 0.0;
/// Arrival: 3D `distance_squared_to(target) < 0.1` sim units² (PCH:178), in yalms².
pub const ARRIVE_DIST2: f64 = 0.1 / (YALM * YALM);
/// Model turn rate of a walking bot: basis slerp 0.05 per physics tick (PCH:194).
pub const FACE_SLERP: f64 = 0.05;
/// Sprint multiplier (SEQ:424 `SPRINT_MULT := 1.25`, PMC:290).
pub const SPRINT_MULT: f64 = 1.25;
/// Dash: `dash_distance = 15.0` sim units in `dash_duration = 0.5` s (PMC:26-27, PMC:268-275).
pub const DASH_DIST: f64 = 15.0 / YALM;
pub const DASH_S: f64 = 0.5;

/// Bot arrival test of PCH:178, `global_position.distance_squared_to(target) < 0.1`, as Godot computes it: a
/// float32 `Vector3` in sim units (`(target - position).length_squared()`, `real_t` arithmetic), the result compared
/// with the double literal 0.1. A walk that ends right on the threshold is decided by float32 rounding (ORA p3/m3
/// `p3_inc_tethers-23`: r1 at 0.1375 y from its target is not arrived in Godot; 09-implementation-notes "tea-p3").
pub fn arrived_at_target(pos: Vec2, y: f64, target: Vec2) -> bool {
    let sim = |v: f64, c: f64| ((v - c) * YALM) as f32;
    let dx = sim(target.x, CENTER.x) - sim(pos.x, CENTER.x);
    let dy = (TARGET_Y * YALM) as f32 - (y * YALM) as f32;
    let dz = sim(target.z, CENTER.z) - sim(pos.z, CENTER.z);
    f64::from(dx * dx + dy * dy + dz * dz) < 0.1
}

/// A slide (`slide_to`) that ended during step 1: the Sim calls `on_done`, then `hold_moves(slot, false)`.
#[derive(Clone, Debug, PartialEq)]
pub struct SlideDone {
    pub slot: Slot,
    pub on_done: Option<ScriptCall>,
}

impl World {
    /// Force a seat to run at base speed until a run-clock deadline. Any knockback already in progress
    /// keeps control until it lands, without extending the flee duration.
    pub fn flee(&mut self, slot: Slot, heading_deg: f64, secs: f64) -> bool {
        if self.seek_protection || !self.alive(slot) || !heading_deg.is_finite() || !secs.is_finite() || secs <= 0.0 {
            return false;
        }
        self.player_mut(slot).flee = Some(Flee {
            heading_deg: fposmod(heading_deg, 360.0),
            until_tick: self.clock.run_tick.saturating_add(delay_ticks(secs)),
        });
        let subject = EntityRef::Player(slot);
        self.tweens.retain(|t| t.subject != subject || t.kind != TweenKind::Dash);
        true
    }

    /// Step 0: applies one command (already in slot order). Commands of a `Bot` seat are ignored except `SetPilot`;
    /// commands are sanitized (01 §6).
    pub fn apply_command(&mut self, defs: &RunDefs, cmd: &PlayerCommand) {
        let Some(kind) = cmd.kind.sanitized() else { return };
        let slot = cmd.slot;
        if let CommandKind::SetPilot(pilot) = kind {
            self.set_pilot(slot, pilot);
            return;
        }
        if self.player(slot).pilot != Pilot::Human {
            return;
        }
        if let CommandKind::SetJob(job) = kind {
            match job {
                Some(id) if defs.jobs.actions.get(&slot).is_some_and(|m| m.contains_key(&id)) => {
                    self.personal_jobs.insert(slot, id);
                }
                None => { self.personal_jobs.remove(&slot); }
                _ => {}
            }
            return;
        }
        // R11 (user ruling 2026-12-02): a dead seat takes no movement, facing, jump, dash or action command.
        if self.player(slot).dead {
            return;
        }
        // Keep held movement input across a lock. One-shot jumps and dashes cannot interrupt forced movement.
        let p = self.player(slot);
        let fleeing = p.fleeing(self.clock.run_tick);
        let locked = self.players_locked() || p.frozen || p.sliding || fleeing;
        match kind {
            CommandKind::Move { dir } => self.player_mut(slot).input.dir = dir,
            CommandKind::Face { .. } if fleeing => {}
            CommandKind::Face { bearing } => self.player_mut(slot).face = Some(bearing),
            CommandKind::Jump | CommandKind::Dash { .. } if locked => {}
            CommandKind::Jump => self.player_mut(slot).input.jump_queued = true,
            // R7: the actions go through `use_action`, the same path as a bot's (recast, status, effect event)
            CommandKind::Sprint => {
                if let Some(k) = self.action_with_effect(defs, slot, ActionEffectKind::Sprint) {
                    let _ = self.use_action(defs, slot, &k);
                }
            }
            CommandKind::ArmsLength => {
                if let Some(k) = self.action_with_effect(defs, slot, ActionEffectKind::KnockbackImmunity) {
                    let _ = self.use_action(defs, slot, &k);
                }
            }
            CommandKind::UseAction { action, target } => {
                if let Some(k) = defs.actions.iter().find(|a| a.id == action).map(|a| a.key.clone()) {
                    let _ = self.use_action_on(defs, slot, &k, target);
                }
            }
            CommandKind::UseGroundAction { action, pos } => {
                self.use_ground_action(defs, slot, action, pos);
            }
            CommandKind::Dash { bearing } => {
                let to = self.player(slot).pos + bearing_dir(bearing) * DASH_DIST;
                self.start_player_tween(slot, to, None, DASH_S, Ease::CubicOut, TweenKind::Dash, None);
            }
            CommandKind::SetPilot(_) | CommandKind::SetJob(_) => unreachable!("handled above"),
        }
    }

    /// `SetPilot` (01 §6): Human -> Bot: target = ghost (or the current position), final_dest = ghost,
    /// at_target = false, input reset. Bot -> Human: the ghost keeps the bot's last destination.
    pub fn set_pilot(&mut self, slot: Slot, pilot: Pilot) {
        let p = self.player_mut(slot);
        if p.pilot == pilot {
            return;
        }
        match pilot {
            Pilot::Bot => {
                let ghost = p.nav.ghost;
                p.nav.target = Some(ghost.unwrap_or(p.pos));
                p.nav.final_dest = ghost;
                p.nav.at_target = false;
                p.input = InputState::default();
            }
            Pilot::Human => {
                p.nav.ghost = p.nav.final_dest.or(p.nav.target);
                p.nav.final_dest = None;
                p.nav.via = None;
            }
        }
        p.pilot = pilot;
        // A bot piloting the same character for a forward seek keeps its kit.
        if pilot == Pilot::Bot && !self.seek_protection {
            self.personal_jobs.remove(&slot);
        }
    }

    /// Step 1 (second half): one `DT` step of every tween (`process_tweens`). Returns the slides that ended.
    pub(crate) fn step_tweens(&mut self) -> Vec<SlideDone> {
        let mut done = Vec::new();
        let mut tweens = std::mem::take(&mut self.tweens);
        tweens.retain_mut(|tw| {
            let (pos, y) = match tw.subject {
                EntityRef::Player(s) => {
                    let p = self.player(s);
                    // A timeline entry can lock or kill the pilot after input, even mid-dash.
                    // Scripted movement (forced march, knockback) still follows its own timeline.
                    if tw.kind == TweenKind::Dash && (p.dead || p.frozen || self.players_locked()) {
                        return false;
                    }
                    (p.pos, p.y)
                }
                EntityRef::Npc(id) => match self.npc(id) {
                    Some(n) => (n.pos, n.y),
                    None => return false,
                },
            };
            let from = *tw.from.get_or_insert(pos);
            let from_y = *tw.from_y.get_or_insert(y);
            tw.elapsed_ticks += 1;
            let t = if tw.duration_s <= 0.0 { 1.0 } else { (tw.elapsed_ticks as f64 * DT / tw.duration_s).min(1.0) };
            let k = tw.ease.apply(t);
            let new_pos = from + (tw.to - from) * k;
            let new_y = tw.to_y.map(|ty| from_y + (ty - from_y) * k);
            match tw.subject {
                EntityRef::Player(s) => {
                    let p = self.player_mut(s);
                    p.pos = new_pos;
                    if let Some(ny) = new_y {
                        p.y = ny;
                    }
                }
                EntityRef::Npc(id) => {
                    if let Some(n) = self.npc_mut(id) {
                        n.pos = new_pos;
                        if let Some(ny) = new_y {
                            n.y = ny;
                        }
                    }
                }
            }
            if t < 1.0 {
                return true;
            }
            if let EntityRef::Player(s) = tw.subject {
                match tw.kind {
                    TweenKind::Knockback => self.player_mut(s).sliding = false,
                    TweenKind::Slide => {
                        let p = self.player_mut(s);
                        p.sliding = false;
                        p.nav.at_target = true;
                        p.vel = Vec2::ZERO;
                        done.push(SlideDone { slot: s, on_done: tw.on_done.clone() });
                    }
                    TweenKind::Dash | TweenKind::NpcMove => {}
                }
            }
            false
        });
        // Tweens created meanwhile (none can be: step_tweens runs no script) are kept after the old ones.
        tweens.append(&mut self.tweens);
        self.tweens = tweens;
        done
    }

    /// Step 3: character physics, seat order (`_physics_process` of PCH / PMC).
    pub(crate) fn step_physics(&mut self) {
        let run_tick = self.clock.run_tick;
        let locked = self.players_locked();
        for s in Slot::ALL {
            // velocity() exposes this tick's walk to scripts, even when a seat just stopped.
            let p = self.player_mut(s);
            p.vel = Vec2::ZERO;
            if p.flee.is_some_and(|f| p.dead || run_tick >= f.until_tick) {
                p.flee = None;
            }
            if p.frozen || p.sliding || locked {
                // A lock may have begun after step 0. Drop the pending impulse and keep vertical
                // velocity unchanged while physics is suspended, regardless of pilot.
                p.input.jump_queued = false;
                continue;
            }
            if let Some(flee) = p.flee {
                p.face = Some(flee.heading_deg);
                p.vel = bearing_dir(flee.heading_deg) * p.move_speed;
                p.pos += p.vel * DT;
                p.input.jump_queued = false;
                continue;
            }
            match p.pilot {
                Pilot::Bot => self.bot_physics(s, run_tick),
                Pilot::Human => self.human_physics(s, run_tick),
            }
        }
    }

    /// Bot walk (PCH:167-203), formulas of 01 §14.3.
    fn bot_physics(&mut self, s: Slot, run_tick: u64) {
        // Actions use a half-open interval [start, until) for every pilot (R7).
        let speed = self.player(s).speed(run_tick);
        let p = self.player_mut(s);
        if !p.on_floor {
            p.vy -= BOT_GRAVITY * DT;
            p.y += p.vy * DT;
            if p.y <= FLOOR_Y {
                p.y = FLOOR_Y;
                p.vy = 0.0;
                p.on_floor = true;
            }
            return;
        }
        // R11: a dead bot does not walk (Godot kept walking)
        if p.nav.at_target || p.dead {
            return;
        }
        let Some(target) = p.nav.target else {
            p.nav.at_target = true;
            return;
        };
        // 3D direction (PCH:189), the target is on the floor. Computed in f64 and stored as a float32 position: a
        // full float32 replay of PCH:188-191 + move_and_slide (direction_to, velocity and motion in real_t) was tried
        // on the 43 P3 journals and matched fewer of them (09-implementation-notes "tea-p3").
        let (dx, dy, dz) = (target.x - p.pos.x, TARGET_Y - p.y, target.z - p.pos.z);
        let len = (dx * dx + dy * dy + dz * dz).sqrt();
        let (ux, uz) = if len > 0.0 { (dx / len, dz / len) } else { (0.0, 0.0) };
        p.vel = Vec2::new(ux * speed, uz * speed);
        p.pos = crate::geom::f32_stored(p.pos + p.vel * DT);
        if p.vel != Vec2::ZERO {
            let face = p.face.unwrap_or(0.0);
            let goal = bearing_of(p.vel);
            let turn = steering_turn_deg(face, goal);
            p.face = Some(fposmod(face + FACE_SLERP * turn, 360.0));
        }
        if arrived_at_target(p.pos, p.y, target) {
            p.nav.at_target = true;
            // look_at_direction(look_direction = ZERO = arena centre) (PCH:46, PCH:179, PCH:241-246)
            let to_center = CENTER - p.pos;
            if to_center.length_squared() > 0.0 {
                p.face = Some(bearing_of(to_center));
            }
        }
    }

    /// Human movement: gravity, immediate horizontal speed (R14), jump.
    fn human_physics(&mut self, s: Slot, run_tick: u64) {
        let speed = self.player(s).speed(run_tick);
        let p = self.player_mut(s);
        if !p.on_floor {
            p.vy -= HUMAN_GRAVITY * DT;
        }
        if p.dead {
            // R11: a dead human stops where it died (it can still fall to the floor)
            p.input.jump_queued = false;
            p.y += p.vy * DT;
            if p.y <= FLOOR_Y {
                p.y = FLOOR_Y;
                p.vy = 0.0;
                p.on_floor = true;
            }
            return;
        }
        let dir = p.input.dir.normalized(); // PMC:123 `.normalized()`
        // R14 (user ruling 2026-12-02: "y'a de la vélocité ??? ça existe pas sur FFXIV"): no acceleration, no
        // deceleration, no inertia, on the floor and in a jump. Godot lerped the velocity towards the target by
        // 20 * delta on the floor and kept it in the air (PMC:125-128).
        p.vel = Vec2::new(dir.x * speed, dir.z * speed);
        p.pos += p.vel * DT;
        p.y += p.vy * DT;
        if p.y <= FLOOR_Y {
            p.y = FLOOR_Y;
            p.vy = 0.0;
            p.on_floor = true;
        } else {
            p.on_floor = false;
        }
        // Jump (PMC:172-177): the impulse is given after move_and_slide, it moves the next tick.
        if p.on_floor && p.input.jump_queued {
            p.vy = JUMP_SPEED;
            p.on_floor = false;
        }
        p.input.jump_queued = false;
    }
}
