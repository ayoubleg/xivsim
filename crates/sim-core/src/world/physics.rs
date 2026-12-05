//! Commands (step 0), tweens (step 1) and character physics (step 3) (01 §6, §14.3, §14.5).

use crate::command::{CommandKind, InputState, PlayerCommand};
use crate::defs::{ActionEffectKind, RunDefs};
use crate::geom::{angle_difference_deg, bearing_dir, bearing_of, fposmod, CENTER, YALM};
use crate::script::ScriptCall;
use crate::types::{EntityRef, Pilot, Slot, Vec2};

use crate::world::{Ease, Tween, TweenKind, World};
use crate::DT;

/// Run speed of every character: `move_speed = 14.3` sim/s (PCH:10, PMC:19) = 6.2174 y/s (journal "speed").
pub const BOT_SPEED: f64 = 14.3 / YALM;
/// Bot gravity: `gravity = 25.0` sim/s² (PCH:12).
pub const BOT_GRAVITY: f64 = 25.0 / YALM;
/// Human gravity: `gravity = 37.0` sim/s² (PMC:22).
pub const HUMAN_GRAVITY: f64 = 37.0 / YALM;
/// Human jump: `jump_force = 13.0` sim/s (PMC:21).
pub const JUMP_SPEED: f64 = 13.0 / YALM;
/// Godot's human horizontal acceleration: `acceleration = 20.0` (PMC:20, `lerp(v, target, 20 * delta)` PMC:125-128).
/// No longer used: user ruling 2026-12-02 (R14), a human seat moves at full speed the tick a direction is held and
/// stops dead the tick it is released, as in FFXIV. Kept for the record of the Godot rule.
pub const HUMAN_ACCEL: f64 = 20.0;
/// Floor contact / rest height of a character (01 §14.3, §21.2), measured: every bot rests at y = -0.0164 in the
/// oracle (move_and_slide contact of the capsule, ORA p1 all journals), and the falling `player_role` seat touches the
/// floor on the first frame its fall goes below that height (ORA p1/m1: r1 at -0.0103 y still falls, lands next frame,
/// turns to the centre the frame after, f = 12). 09-implementation-notes "tea-p1".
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
pub fn godot_arrived(pos: Vec2, y: f64, target: Vec2) -> bool {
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
        // R11 (user ruling 2026-12-02): a dead seat takes no movement, facing, jump, dash or action command.
        if self.player(slot).dead {
            return;
        }
        // A time stop (`World::players_locked`): no jump and no dash is taken (none stays queued for the end of the
        // window); the held direction is kept (the key is still down after it) but `step_physics` does not walk on it.
        let locked = self.players_locked();
        match kind {
            CommandKind::Move { dir } => self.player_mut(slot).input.dir = dir,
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
            CommandKind::Dash { bearing } => {
                let to = self.player(slot).pos + bearing_dir(bearing) * DASH_DIST;
                let subject = EntityRef::Player(slot);
                self.tweens.retain(|t| t.subject != subject);
                let seq = self.next_seq();
                let owner = self.owner();
                self.tweens.push(Tween {
                    seq,
                    subject,
                    from: None,
                    to,
                    to_y: None,
                    duration_s: DASH_S,
                    elapsed_ticks: 0,
                    ease: Ease::CubicOut,
                    owner,
                    kind: TweenKind::Dash,
                    on_done: None,
                    from_y: None,
                });
            }
            CommandKind::SetPilot(_) => unreachable!("handled above"),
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
    }

    /// Step 1 (second half): one `DT` step of every tween (`process_tweens`). Returns the slides that ended.
    pub(crate) fn step_tweens(&mut self) -> Vec<SlideDone> {
        let mut done = Vec::new();
        let mut tweens = std::mem::take(&mut self.tweens);
        tweens.retain_mut(|tw| {
            let (pos, y) = match tw.subject {
                EntityRef::Player(s) => (self.player(s).pos, self.player(s).y),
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
        for s in Slot::ALL {
            match self.player(s).pilot {
                Pilot::Bot => self.bot_physics(s, run_tick),
                Pilot::Human => self.human_physics(s, run_tick),
            }
        }
    }

    /// Bot walk (PCH:167-203), formulas of 01 §14.3.
    fn bot_physics(&mut self, s: Slot, run_tick: u64) {
        // Step 3 runs after the timers of step 2 (Godot `process_timers` of the previous frame): a bot Sprint that a
        // SceneTreeTimer ends at step 2 of this tick no longer applies (`sprinting` counts `run_tick + 1`, like the
        // sample; SEQ:435-438, ORA p3/phase__default t1 / t2 at f = 10878). 09-implementation-notes "tea-p3".
        let speed = self.player(s).speed(run_tick + 1);
        // The focus seat is Godot's `Player` node (the config's player_role): driven by the bot code in spectate, its
        // movement controller still adds its own gravity after the bot fall (PMC:109-111 run before the spectate
        // return of PMC:113, child node after PCH). Measured: ORA p1/m1 r1 y 0.4318, 0.4213, 0.4033 (bots 0.4318,
        // 0.4257, 0.4167). 09-implementation-notes "sim-core" 6 and "tea-p1".
        let player_node = self.config.focus == s;
        let locked = self.players_locked();
        let p = self.player_mut(s);
        if !p.on_floor {
            p.vy -= BOT_GRAVITY * DT;
            p.y += p.vy * DT;
            if p.y <= FLOOR_Y {
                p.y = FLOOR_Y;
                p.vy = 0.0;
                p.on_floor = true;
            } else if player_node {
                p.vy -= HUMAN_GRAVITY * DT;
            }
            return;
        }
        // R11: a dead bot does not walk (Godot kept walking)
        if p.nav.at_target || p.sliding || p.frozen || p.dead || locked {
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
            let turn = angle_difference_deg(face, goal);
            p.face = Some(if (turn.abs() - 180.0).abs() < 1e-9 {
                // exact half turn: Godot's way is decided by float32 noise (geom::godot_half_turn_face, ORA p2/m6;
                // the P4 cases it does not reproduce are listed in 09-implementation-notes "tea-p4")
                crate::geom::godot_half_turn_face(face, p.vel, FACE_SLERP)
            } else {
                fposmod(face + FACE_SLERP * turn, 360.0)
            });
        }
        if godot_arrived(p.pos, p.y, target) {
            p.nav.at_target = true;
            // look_at_direction(look_direction = ZERO = arena centre) (PCH:46, PCH:179, PCH:241-246)
            let to_center = CENTER - p.pos;
            if to_center.length_squared() > 0.0 {
                p.face = Some(bearing_of(to_center));
            }
        }
    }

    /// Human movement (PMC:80-193): gravity, immediate horizontal speed (R14), jump. Blocked while frozen or sliding
    /// (PMC:113, the early return also skips `move_and_slide`).
    fn human_physics(&mut self, s: Slot, run_tick: u64) {
        let speed = self.player(s).speed(run_tick);
        let locked = self.players_locked();
        let p = self.player_mut(s);
        if !p.on_floor {
            p.vy -= HUMAN_GRAVITY * DT;
        }
        if p.frozen || p.sliding || locked {
            return;
        }
        if p.dead {
            // R11: a dead human stops where it died (it can still fall to the floor)
            p.vel = Vec2::ZERO;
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
