//! Camera rig and player control. Input never touches the sim: it becomes `CommandKind`s in the [`Outbox`] (movement
//! in world space resolved from the camera, facing, jump) and `HostCtl`s for the time controls.
//!
//! Camera numbers. Default pitch / distance / FOV: fitted on game clips (args.rs, docs/phase0/report.md section 3). The
//! rest still comes from the Godot player rig (player.tscn, player_movement_controller.gd = PMC), in yalms (sim units /
//! 2.3): pivot 3.5 sim above the feet, zoom step 0.5 sim between 0.1 and 30 sim, mouse 0.002 rad per pixel, pitch
//! clamped to +-89 deg (PMC:88, 105). The game's zoom range, pitch range, pivot height and camera collision were not
//! read from the client: OPEN (docs/night/game-look.md), the Godot numbers stand in.

use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use xivsim_session::HostCtl;
use xivsim_sim_core::{CommandKind, Slot, Vec2 as GVec2};

use super::shapes::to_world;
use crate::ui::keys::{Act, Bindings};
use super::{Opts, Outbox, Shown};

/// PMC:14 BASE_MOUSE_SENS, radians per pixel.
const MOUSE_SENS: f32 = 0.002;
/// PMC:25 camera_zoom_speed, sim units per wheel notch.
const ZOOM_STEP: f32 = 0.5 / 2.3;
/// PMC:254 lower bound 0.1 sim.
const ZOOM_MIN: f32 = 0.1 / 2.3;
/// Farthest the camera goes (yalms): the whole arena and some margin around it, the game's widest view. The Godot
/// rig's own limit (PMC:24, 30 sim = 13 yalms) was far too close to see a whole arena.
const ZOOM_MAX: f32 = 60.0;
/// Wheel notch = this fraction of the current distance (at least `ZOOM_STEP`).
const ZOOM_RATIO: f32 = 0.1;
/// player.tscn:26 TwistPivot at y = 3.5 sim.
const PIVOT_Y: f32 = 3.5 / 2.3;
/// PMC:15 BASE_X_SENS / BASE_Y_SENS, radians per physics frame at full stick deflection (60 Hz).
const STICK_SENS: f32 = 0.027;
/// Pixels of a "pixel" scroll event that count as one wheel notch (browsers / touchpads; chosen, not measured).
const PIXELS_PER_NOTCH: f32 = 100.0;
/// Speeds offered by the time control (`HostCtl::SetSpeed`, 1/4 .. 4, 04 §4.1).
const SPEEDS: [(u16, u16); 5] = [(1, 4), (1, 2), (1, 1), (2, 1), (4, 1)];

/// What the touch screen's virtual stick and jump button give, written by the interface (`ui::fight::touch`) and
/// read like the movement keys: the same `Move` / `Face` / `Jump` commands come out, nothing else.
#[derive(Resource, Default)]
pub struct TouchAxes {
    /// x right, y forward, -1..1
    pub axes: Vec2,
    /// the jump button was tapped (taken once)
    pub jump: bool,
}

#[derive(Resource)]
pub struct Rig {
    /// compass bearing the camera looks along, deg (0 = north)
    pub bearing: f32,
    /// degrees below the horizon
    pub pitch: f32,
    /// yalms
    pub dist: f32,
    /// last movement / facing sent
    last_dir: GVec2,
    last_face: Option<f64>,
    /// model facing being approached (PMC:169) and its target
    model_face: Option<f64>,
    target_face: Option<f64>,
    /// PMC rotation_offset (deg, Godot counter-clockwise) and last_input_back
    offset: f32,
    last_input_back: bool,
    speed_i: usize,
    init: bool,
    /// seat the camera follows (None = the own seat, or the arena centre when spectating)
    pub follow: Option<Slot>,
    /// top view (north up) is on; `saved` = (bearing, pitch, dist) to come back to
    pub top: bool,
    saved: (f32, f32, f32),
    /// own seat of the previous frame: the commanded motion restarts when it changes
    prev_seat: Option<Slot>,
    /// free-flight camera (G): the eye is `free_pos`, no pivot, no follow; mouse / right stick turn it in place
    pub free: bool,
    pub free_pos: Vec3,
    /// free-flight speed, yalms per second (wheel changes it)
    pub fly_speed: f32,
    /// where the camera was last placed (the free camera starts from there so G does not jump)
    pub eye: Vec3,
    /// vertical FOV (deg) the camera must take on the next frame (`--cam-pose`)
    pub pending_fov: Option<f32>,
}

/// Camera tool: how fast the FOV keys change the vertical FOV (deg per second; a handling choice, not a limit).
const FOV_RATE: f32 = 20.0;
/// Camera tool: the FOV keys keep the vertical FOV strictly inside (0, 180) deg, what a perspective projection needs
/// to be valid. The engine has no other FOV limit (args.rs only sets the 45 deg default), so none is added.
const FOV_GUARD: (f32, f32) = (0.5, 179.0);
/// Camera tool: distance of the "aimed point" shown when the view does not meet the ground (looking at or above the
/// horizon), yalms.
pub const AIM_AHEAD: f32 = 20.0;

/// Bevy world -> the pack's world (the ground position the sim uses; height unchanged).
pub fn to_pack(v: Vec3) -> Vec3 {
    let g = super::shapes::to_game(v);
    Vec3::new(g.x as f32, v.y, g.z as f32)
}

/// The pack's world -> Bevy world.
pub fn from_pack(v: Vec3) -> Vec3 {
    to_world(GVec2::new(f64::from(v.x), f64::from(v.z)), f64::from(v.y))
}

/// Point the free camera aims at (Bevy world): where the view axis meets the ground, else `AIM_AHEAD` in front.
pub fn aim_point(eye: Vec3, bearing: f32, pitch: f32) -> Vec3 {
    let d = look_dir(bearing, pitch);
    if d.y < -1e-3 && eye.y > 0.0 {
        eye + d * (eye.y / -d.y)
    } else {
        eye + d * AIM_AHEAD
    }
}

/// (bearing, pitch) of the view from `eye` to `look_at`, in degrees as `Rig` keeps them.
pub fn bearing_pitch(eye: Vec3, look_at: Vec3) -> (f32, f32) {
    let d = look_at - eye;
    let bearing = d.x.atan2(-d.z).to_degrees().rem_euclid(360.0);
    let pitch = (-d.y).atan2(Vec2::new(d.x, d.z).length()).to_degrees().clamp(-89.0, 89.0);
    (bearing, pitch)
}

/// `--cam-pose "x,y,z;x,y,z;fov"`: eye, aimed point (pack world) and vertical FOV in degrees.
pub fn parse_cam_pose(s: &str) -> Option<(Vec3, Vec3, f32)> {
    let mut parts = s.split(';');
    let v3 = |t: &str| {
        let n: Vec<f32> = t.split(',').map(|x| x.trim().parse::<f32>().ok()).collect::<Option<_>>()?;
        (n.len() == 3).then(|| Vec3::new(n[0], n[1], n[2]))
    };
    let pos = v3(parts.next()?)?;
    let look = v3(parts.next()?)?;
    let fov = parts.next()?.trim().parse::<f32>().ok()?;
    (parts.next().is_none() && fov > 0.0 && fov < 180.0).then_some((pos, look, fov))
}

/// Free-flight cruise speed, yalms per second.
pub const FLY_SPEED: f32 = 12.0;
/// Range of the speed the wheel sets.
const FLY_SPEED_MIN: f32 = 0.5;
const FLY_SPEED_MAX: f32 = 200.0;
/// Speed factor per wheel notch in free flight.
const FLY_WHEEL_FACTOR: f32 = 1.2;
/// Speed factor while Shift (or the left stick click) is held.
pub const FLY_BOOST: f32 = 4.0;
/// Safety limits of the free camera: distance from the arena centre on the ground plane, and height, yalms.
const FLY_RADIUS: f32 = 600.0;
const FLY_Y_MIN: f32 = 0.2;
const FLY_Y_MAX: f32 = 400.0;

/// Unit look direction of a compass bearing, `pitch` degrees below the horizon (Bevy: -Z north, +X east).
pub fn look_dir(bearing: f32, pitch: f32) -> Vec3 {
    let (b, p) = (bearing.to_radians(), pitch.to_radians());
    Vec3::new(b.sin() * p.cos(), -p.sin(), -b.cos() * p.cos())
}

/// Free-flight displacement for one step: `right` / `fwd` / `up` are the inputs (-1..1; right and forward share a
/// length limit of 1, so a diagonal is not faster), forward goes along the look direction (pitch included), right is
/// horizontal, up is the world vertical. `speed` in yalms per second, `dt` seconds.
pub fn fly_delta(bearing: f32, pitch: f32, right: f32, fwd: f32, up: f32, speed: f32, dt: f32) -> Vec3 {
    let l = (right * right + fwd * fwd).sqrt().max(1.0);
    let (right, fwd) = (right / l, fwd / l);
    let f = look_dir(bearing, pitch);
    let r = Vec3::new(bearing.to_radians().cos(), 0.0, bearing.to_radians().sin());
    (f * fwd + r * right + Vec3::Y * up.clamp(-1.0, 1.0)) * speed * dt
}

/// Keeps the free camera inside the (wide) safety box.
pub fn clamp_free(p: Vec3) -> Vec3 {
    let h = Vec2::new(p.x, p.z);
    let h = if h.length() > FLY_RADIUS { h.normalize() * FLY_RADIUS } else { h };
    Vec3::new(h.x, p.y.clamp(FLY_Y_MIN, FLY_Y_MAX), h.y)
}

/// Whether the movement keys drive the free camera: it is on, and nobody is controlled (spectating) or Ctrl is held.
pub fn keys_fly_camera(free: bool, seated: bool, ctrl: bool) -> bool {
    free && (!seated || ctrl)
}

/// Top view distance, world units (the whole arena in view).
const TOP_DIST: f32 = 30.0 / 2.3;

impl Rig {
    /// Next / previous seat to follow in `Slot::ALL` order.
    pub fn cycle_follow(&mut self, own: Option<Slot>, step: i32) {
        let cur = self.follow.or(own).map(|s| s.index() as i32);
        let n = Slot::ALL.len() as i32;
        let next = match cur {
            Some(i) => (i + step).rem_euclid(n),
            None => if step > 0 { 0 } else { n - 1 },
        };
        self.follow = Some(Slot::ALL[next as usize]);
    }

    /// G: leave the free flight if it is on, else free the camera from its pivot where it stands.
    pub fn toggle_free(&mut self) {
        if self.free {
            self.free = false;
        } else {
            self.follow = None;
            if self.top {
                self.toggle_top();
            }
            self.free_pos = self.eye;
            self.free = true;
        }
    }

    pub fn toggle_top(&mut self) {
        self.free = false;
        if self.top {
            (self.bearing, self.pitch, self.dist) = self.saved;
        } else {
            self.saved = (self.bearing, self.pitch, self.dist);
            self.bearing = 0.0;
            self.pitch = 89.0;
            self.dist = TOP_DIST;
        }
        self.top = !self.top;
    }
}

impl Default for Rig {
    fn default() -> Rig {
        Rig {
            bearing: 0.0,
            pitch: 30.0,
            dist: 22.0 / 2.3,
            last_dir: GVec2::ZERO,
            last_face: None,
            model_face: None,
            target_face: None,
            offset: 0.0,
            last_input_back: false,
            speed_i: 2,
            init: false,
            follow: None,
            top: false,
            saved: (0.0, 30.0, 22.0 / 2.3),
            prev_seat: None,
            free: false,
            free_pos: Vec3::new(0.0, 20.0, 20.0),
            fly_speed: FLY_SPEED,
            eye: Vec3::new(0.0, 20.0, 20.0),
            pending_fov: None,
        }
    }
}

#[derive(Component)]
pub struct GameCamera;

pub fn setup_camera(mut commands: Commands, opts: Res<Opts>) {
    commands.spawn((
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection { fov: opts.0.fov.to_radians(), ..default() }),
        Transform::from_xyz(0.0, 20.0, 20.0).looking_at(Vec3::ZERO, Vec3::Y),
        GameCamera,
    ));
    // Lights only Bevy's StandardMaterial, i.e. the fallback / debug shapes of `scene.rs` (capsules, placeholder floor).
    // The game's level, models and effects have their own shaders and light inputs (level lights + .amb ambient,
    // docs/tech/arena.md); this light is not a game light (invented, placeholder lighting).
    commands.spawn((
        // shadows follow the graphics quality preset (`ui::video`)
        DirectionalLight { illuminance: 8_000.0, shadow_maps_enabled: false, ..default() },
        crate::ui::video::Sun,
        Transform::from_rotation(Quat::from_euler(EulerRot::YXZ, 0.6, -1.0, 0.0)),
    ));
}

/// PMC:32 rotation_speed, lerp weight per physics frame.
const FACE_LERP: f64 = 0.15;

/// Godot's `Input.get_vector("move_left", "move_right", "move_forward", "move_backward")`: x right, y BACKWARD, length
/// limited to 1 (a diagonal is (0.707, 0.707)).
pub fn godot_input(right: f32, forward: f32) -> (f32, f32) {
    let (x, y) = (right, -forward);
    let l = (x * x + y * y).sqrt();
    if l > 1.0 {
        (x / l, y / l)
    } else {
        (x, y)
    }
}

/// `rotation_offset` of PMC:141-152 in degrees (Godot rotation: counter-clockwise), None = unchanged.
pub fn run_offset(x: f32, y: f32, last_input_back: bool) -> Option<f32> {
    if x == 0.0 && y == 1.0 {
        Some(180.0)
    } else if y < 0.0 && y > -1.0 {
        Some(-63.65 * x)
    } else if y > 0.0 && y < 1.0 {
        Some(-190.95 * x)
    } else if !last_input_back {
        Some(0.0)
    } else {
        None
    }
}

/// Unit ground vector (game frame: x east, z south) of a compass bearing.
fn bearing_dir(b: f32) -> GVec2 {
    let r = b.to_radians() as f64;
    GVec2::new(r.sin(), -r.cos())
}

/// Movement input (x right, y forward, each -1..1) to a world direction, camera-relative (PMC:121-123).
pub fn world_dir(cam_bearing: f32, right: f32, forward: f32) -> GVec2 {
    let f = bearing_dir(cam_bearing);
    let r = bearing_dir(cam_bearing + 90.0);
    let d = GVec2::new(r.x * right as f64 + f.x * forward as f64, r.z * right as f64 + f.z * forward as f64);
    let l = d.length();
    // PMC:123 normalizes the direction (a diagonal is not faster)
    if l > 1e-9 {
        GVec2::new(d.x / l, d.z / l)
    } else {
        GVec2::ZERO
    }
}

#[allow(clippy::too_many_arguments)]
pub fn read_input(
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    gamepads: Query<&Gamepad>,
    windows: Query<&Window>,
    opts: Res<Opts>,
    shown: Res<Shown>,
    time: Res<Time<Real>>,
    mut rig: ResMut<Rig>,
    mut outbox: ResMut<Outbox>,
    mut exit: MessageWriter<AppExit>,
    mut debug: ResMut<super::scene::DebugDraw>,
    touch: Option<ResMut<TouchAxes>>,
    st: Option<Res<super::Static>>,
    binds: Res<Bindings>,
) {
    // F3: the debug view (placeholder marks, labels, bait previews; scene.rs)
    if keys.just_pressed(KeyCode::F3) {
        debug.toggle();
    }
    if !rig.init {
        rig.bearing = opts.0.cam_bearing;
        rig.pitch = opts.0.cam_pitch;
        rig.dist = opts.0.cam_dist;
        rig.speed_i = SPEEDS.iter().position(|s| *s == opts.0.speed).unwrap_or(2);
        // `--follow <seat>` / `--cam-on <seat>`: the camera follows that seat from the start (G frees it)
        rig.follow = opts.0.cam_on;
        if opts.0.cam_free {
            rig.toggle_free();
        }
        // `--cam-pose "x,y,z;x,y,z;fov"` (`?cam-pose=` on the web): the free camera on a pose the camera tool gave
        let raw = super::args::raw_args();
        if let Some(v) = raw.iter().position(|a| a == "--cam-pose").and_then(|i| raw.get(i + 1)) {
            match parse_cam_pose(v) {
                Some((pos, look, fov)) => {
                    let (eye, at) = (from_pack(pos), from_pack(look));
                    (rig.bearing, rig.pitch) = bearing_pitch(eye, at);
                    rig.follow = None;
                    rig.top = false;
                    rig.free = true;
                    rig.free_pos = eye;
                    rig.eye = eye;
                    rig.pending_fov = Some(fov);
                }
                None => warn!("--cam-pose {v:?}: expected \"x,y,z;x,y,z;fov\" (eye; aimed point; vertical FOV in degrees)"),
            }
        }
        rig.init = true;
    }
    // camera: drag with either mouse button (PMC:236-240 captures the mouse on left or right press)
    // (the top view keeps north up: no orbit there, the wheel still zooms)
    let (orbit_a, orbit_b) = (buttons.pressed(binds.button(Act::OrbitA)), buttons.pressed(binds.button(Act::OrbitB)));
    if (orbit_a || orbit_b) && !rig.top {
        rig.bearing = (rig.bearing + (motion.delta.x * MOUSE_SENS).to_degrees()).rem_euclid(360.0);
        rig.pitch = (rig.pitch + (motion.delta.y * MOUSE_SENS).to_degrees()).clamp(-89.0, 89.0);
    }
    // camera keys: PageUp / PageDown follow the previous / next seat, G back to the free camera, V top view, J takes
    // the followed seat (human) or gives the own seat back to the bot
    if binds.just_pressed(Act::CamNextSeat, &keys) {
        rig.cycle_follow(shown.seat, 1);
        rig.free = false;
    }
    if binds.just_pressed(Act::CamPrevSeat, &keys) {
        rig.cycle_follow(shown.seat, -1);
        rig.free = false;
    }
    // G: free flight (WASD + E / Q fly the camera when nobody is controlled, Ctrl + them otherwise); G again = orbit
    if binds.just_pressed(Act::CamFree, &keys) {
        rig.toggle_free();
    }
    if binds.just_pressed(Act::CamTop, &keys) {
        rig.toggle_top();
    }
    if binds.just_pressed(Act::TakeSeat, &keys) | std::mem::take(&mut outbox.toggle_seat) {
        rig.free = false;
        match (shown.seat, rig.follow) {
            (Some(s), _) => {
                outbox.seat = Some(None);
                rig.follow = Some(s);
            }
            (None, Some(s)) => {
                outbox.seat = Some(Some(s));
                rig.follow = None;
            }
            // nothing followed, nothing to take: the interface says so (a toast) instead of staying mute
            (None, None) => {
                outbox.follow_first = true;
                info!("XIVSIM_INPUT seat key: no followed seat");
            }
        }
    }
    if rig.prev_seat != shown.seat {
        info!("XIVSIM_INPUT seat {:?} -> {:?}", rig.prev_seat, shown.seat);
        rig.prev_seat = shown.seat;
        rig.last_dir = GVec2::ZERO;
        rig.last_face = None;
        rig.model_face = None;
        rig.target_face = None;
    }
    let notches = match scroll.unit {
        MouseScrollUnit::Line => scroll.delta.y,
        MouseScrollUnit::Pixel => scroll.delta.y / PIXELS_PER_NOTCH,
    };
    // wheel up = closer (PMC:253-260); a --cam-dist beyond the range (overview captures) stays reachable
    // the step grows with the distance so the long range stays a few notches (wheel and pinch alike)
    if notches != 0.0 && rig.free {
        // free flight: the wheel sets the speed (up = faster)
        rig.fly_speed = (rig.fly_speed * FLY_WHEEL_FACTOR.powf(notches)).clamp(FLY_SPEED_MIN, FLY_SPEED_MAX);
    } else if notches != 0.0 {
        let step = (rig.dist * ZOOM_RATIO).max(ZOOM_STEP);
        rig.dist = (rig.dist - notches * step).clamp(ZOOM_MIN, ZOOM_MAX.max(opts.0.cam_dist));
    }

    // movement: WASD / arrows-free (arrows seek) and the left stick
    let mut right = 0.0f32;
    let mut fwd = 0.0f32;
    if binds.pressed(Act::MoveRight, &keys) {
        right += 1.0;
    }
    if binds.pressed(Act::MoveLeft, &keys) {
        right -= 1.0;
    }
    let auto = opts.0.auto_run.is_some_and(|(t0, t1)| {
        shown.view.as_ref().is_some_and(|v| {
            let t = v.phase_tick as f64 / 60.0;
            t >= t0 && t < t1
        })
    });
    if binds.pressed(Act::MoveForward, &keys) || auto {
        fwd += 1.0;
    }
    if binds.pressed(Act::MoveBack, &keys) {
        fwd -= 1.0;
    }
    // both mouse buttons = run forward (PMC:118-119)
    if orbit_a && orbit_b {
        fwd = 1.0;
    }
    let mut jump = binds.just_pressed(Act::Jump, &keys);
    let mut up = 0.0f32;
    let mut boost = binds.pressed(Act::FlyFast, &keys);
    if binds.pressed(Act::FlyUp, &keys) {
        up += 1.0;
    }
    if binds.pressed(Act::FlyDown, &keys) {
        up -= 1.0;
    }
    if let Some(mut t) = touch {
        right += t.axes.x;
        fwd += t.axes.y;
        jump |= std::mem::take(&mut t.jump);
    }
    for pad in &gamepads {
        if pad.pressed(GamepadButton::RightTrigger2) {
            up += 1.0;
        }
        if pad.pressed(GamepadButton::LeftTrigger2) {
            up -= 1.0;
        }
        boost |= pad.pressed(GamepadButton::LeftThumb);
        let lx = pad.get(GamepadAxis::LeftStickX).unwrap_or(0.0);
        let ly = pad.get(GamepadAxis::LeftStickY).unwrap_or(0.0);
        if lx.abs() > 0.15 || ly.abs() > 0.15 {
            right += lx;
            fwd += ly;
        }
        let rx = pad.get(GamepadAxis::RightStickX).unwrap_or(0.0);
        let ry = pad.get(GamepadAxis::RightStickY).unwrap_or(0.0);
        rig.bearing = (rig.bearing + (rx * STICK_SENS).to_degrees()).rem_euclid(360.0);
        rig.pitch = (rig.pitch - (ry * STICK_SENS).to_degrees()).clamp(-89.0, 89.0);
        jump |= pad.just_pressed(GamepadButton::South);
    }
    // window without focus: the held keys are released (04 §4.1 "focus lost = stop"), the test input is not
    let focused = windows.iter().next().map(|w| w.focused).unwrap_or(true);
    if !focused && !auto {
        right = 0.0;
        fwd = 0.0;
        up = 0.0;
    }
    // free flight: the movement keys (and the left stick) move the camera, the character gets nothing meanwhile
    let ctrl = binds.pressed(Act::FlyCtrl, &keys);
    if keys_fly_camera(rig.free, shown.seat.is_some(), ctrl) {
        let speed = rig.fly_speed * if boost { FLY_BOOST } else { 1.0 };
        let d = fly_delta(rig.bearing, rig.pitch, right.clamp(-1.0, 1.0), fwd.clamp(-1.0, 1.0), up, speed, time.delta_secs());
        rig.free_pos = clamp_free(rig.free_pos + d);
        right = 0.0;
        fwd = 0.0;
        jump = false;
    }
    let dir = world_dir(rig.bearing, right.clamp(-1.0, 1.0), fwd.clamp(-1.0, 1.0));
    if shown.seat.is_some() {
        if (dir.x - rig.last_dir.x).abs() > 1e-6 || (dir.z - rig.last_dir.z).abs() > 1e-6 {
            outbox.cmds.push(CommandKind::Move { dir });
            info!("XIVSIM_INPUT move dir=({:.2},{:.2})", dir.x, dir.z);
            rig.last_dir = dir;
        }
        // model facing (PMC:131-169): target = camera + run offset while an input is held, approached by lerp_angle
        // with weight 0.15 per physics frame, also after the keys are released
        let (gx, gy) = godot_input(right.clamp(-1.0, 1.0), fwd.clamp(-1.0, 1.0));
        let idle = gx == 0.0 && gy == 0.0;
        if let Some(o) = run_offset(gx, gy, rig.last_input_back) {
            rig.offset = o;
        }
        rig.last_input_back = (gx == 0.0 && gy == 1.0) || idle;
        if !idle {
            rig.target_face = Some((rig.bearing - rig.offset).rem_euclid(360.0) as f64);
        }
        if let Some(target) = rig.target_face {
            let me = shown.view.as_ref().and_then(|v| v.players.iter().find(|p| Some(p.slot) == shown.seat)).and_then(|p| p.face);
            let cur = rig.model_face.or(me).unwrap_or(target);
            // frame-rate independent form of the per-frame weight (60 Hz physics in Godot)
            let w = 1.0 - (1.0 - FACE_LERP).powf(time.delta_secs_f64() * 60.0);
            let next = (cur + xivsim_sim_core::geom::angle_difference_deg(cur, target) * w).rem_euclid(360.0);
            rig.model_face = Some(next);
            if rig.last_face.is_none_or(|f| xivsim_sim_core::geom::angle_difference_deg(f, next).abs() > 0.5) {
                outbox.cmds.push(CommandKind::Face { bearing: next });
                rig.last_face = Some(next);
            }
        }
        if jump {
            outbox.cmds.push(CommandKind::Jump);
        }
    }

    // time control (host only; the local client is the host's own UI)
    let tick = shown.time.as_ref().map(|t| t.tick).unwrap_or(0);
    if binds.just_pressed(Act::Pause, &keys) {
        let paused = shown.time.as_ref().is_some_and(|t| t.paused);
        outbox.ctl.push(if paused { HostCtl::Resume } else { HostCtl::Pause });
    }
    if binds.just_pressed(Act::SpeedUp, &keys) && rig.speed_i + 1 < SPEEDS.len() {
        rig.speed_i += 1;
        outbox.ctl.push(HostCtl::SetSpeed { num: SPEEDS[rig.speed_i].0, den: SPEEDS[rig.speed_i].1 });
    }
    if binds.just_pressed(Act::SpeedDown, &keys) && rig.speed_i > 0 {
        rig.speed_i -= 1;
        outbox.ctl.push(HostCtl::SetSpeed { num: SPEEDS[rig.speed_i].0, den: SPEEDS[rig.speed_i].1 });
    }
    if binds.just_pressed(Act::SeekBack, &keys) {
        outbox.ctl.push(HostCtl::SeekTo { tick: tick.saturating_sub(300) });
    }
    if binds.just_pressed(Act::SeekFwd, &keys) {
        outbox.ctl.push(HostCtl::SeekTo { tick: tick + 300 });
    }
    if binds.just_pressed(Act::Restart, &keys) {
        crate::ui::fight::choices::retry(&mut outbox, st.as_deref(), &shown);
    }
    // with the interface, Escape is its "back" (clears the target, then returns to the home board: ui/fight/targeting)
    if keys.just_pressed(KeyCode::Escape) && super::args::raw_args().iter().any(|a| a == "--no-ui") {
        exit.write(AppExit::Success);
    }
}

/// Orbit around the local seat (pivot height of the Godot rig), or the arena centre when spectating.
pub fn place_camera(
    shown: Res<Shown>,
    mut rig: ResMut<Rig>,
    opts: Res<Opts>,
    mut cam: Query<(&mut Transform, &mut Projection), With<GameCamera>>,
    keys: Res<ButtonInput<KeyCode>>,
    binds: Res<Bindings>,
    time: Res<Time<Real>>,
    poses: Res<super::actors::ActorPoses>,
) {
    let Ok((mut tf, mut proj)) = cam.single_mut() else { return };
    // camera tool: the FOV keys (free camera only) and a FOV asked by `--cam-pose`
    if let Projection::Perspective(p) = &mut *proj {
        if let Some(f) = rig.pending_fov.take() {
            p.fov = f.to_radians();
        }
        if rig.free {
            let dir = f32::from(binds.pressed(Act::CamFovUp, &keys)) - f32::from(binds.pressed(Act::CamFovDown, &keys));
            if dir != 0.0 {
                let deg = (p.fov.to_degrees() + dir * FOV_RATE * time.delta_secs().min(0.1)).clamp(FOV_GUARD.0, FOV_GUARD.1);
                p.fov = deg.to_radians();
            }
        }
    }
    if rig.free {
        let (eye, look) = (rig.free_pos, look_dir(rig.bearing, rig.pitch));
        *tf = Transform::from_translation(eye).looking_to(look, Vec3::Y);
        rig.eye = eye;
        return;
    }
    let mut target = Vec3::new(0.0, PIVOT_Y, 0.0);
    if let (Some(v), Some(seat), false) = (&shown.view, rig.follow.or(shown.seat), opts.0.cam_center && rig.follow.is_none()) {
        if let Some(p) = v.players.iter().find(|p| p.slot == seat) {
            target = to_world(p.pos, p.y) + Vec3::Y * PIVOT_Y;
        }
    }
    // capture aids: `--cam-on <seat>` orbits that player (spectating too), `--cam-target x,z` a ground point
    if let (Some(v), Some(seat)) = (&shown.view, opts.0.cam_on) {
        if let Some(p) = v.players.iter().find(|p| p.slot == seat) {
            target = to_world(p.pos, p.y) + Vec3::Y * PIVOT_Y;
        }
    }
    if let Some((x, z)) = opts.0.cam_target {
        target = to_world(GVec2::new(f64::from(x), f64::from(z)), 0.0) + Vec3::Y * PIVOT_Y;
    }
    if let Some(h) = opts.0.cam_height {
        target.y = h;
    }
    if let (Some(d), Some(seat)) = (opts.0.cam_head, rig.follow.or(opts.0.cam_on).or(shown.seat)) {
        if let Some(head) = poses.0.get(&xivsim_sim_core::EntityRef::Player(seat)).and_then(|p| p.bone_world("j_kao")) {
            target.y = head.w_axis.y + d;
        }
    }
    // look direction: compass bearing, pitch below the horizon; Bevy -Z = north, +X = east
    // `--isolate <seat>`: the bearing is relative to the player's facing, so a view (front, three quarters back) is the same
    // for every character whatever way it stands
    let mut bearing = rig.bearing;
    if let (Some(v), Some(seat), Some(_)) = (&shown.view, opts.0.cam_on, opts.0.isolate) {
        if let Some(face) = v.players.iter().find(|p| p.slot == seat).and_then(|p| p.face) {
            bearing = (face as f32 + rig.bearing).rem_euclid(360.0);
        }
    }
    let look = look_dir(bearing, rig.pitch);
    let eye = target - look * rig.dist;
    *tf = Transform::from_translation(eye).looking_at(target, Vec3::Y);
    rig.eye = eye;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movement_is_camera_relative() {
        // camera looking north: W goes north (-z), D goes east (+x)
        let n = world_dir(0.0, 0.0, 1.0);
        assert!(n.z < -0.999 && n.x.abs() < 1e-6);
        let e = world_dir(0.0, 1.0, 0.0);
        assert!(e.x > 0.999 && e.z.abs() < 1e-6);
        // camera looking east: W goes east, A goes north
        let w = world_dir(90.0, 0.0, 1.0);
        assert!(w.x > 0.999);
        let a = world_dir(90.0, -1.0, 0.0);
        assert!(a.z < -0.999);
        // diagonal normalized
        assert!((world_dir(33.0, 1.0, 1.0).length() - 1.0).abs() < 1e-9);
        assert_eq!(world_dir(10.0, 0.0, 0.0), GVec2::ZERO);
    }

    #[test]
    fn free_flight_moves_along_the_view() {
        // looking north, level: forward = north (-z), right = east (+x), up = +y
        let f = fly_delta(0.0, 0.0, 0.0, 1.0, 0.0, 10.0, 1.0);
        assert!(f.z < -9.99 && f.x.abs() < 1e-4 && f.y.abs() < 1e-4);
        let r = fly_delta(0.0, 0.0, 1.0, 0.0, 0.0, 10.0, 1.0);
        assert!(r.x > 9.99 && r.z.abs() < 1e-4);
        // looking east: forward = east, right = south (+z)
        let e = fly_delta(90.0, 0.0, 0.0, 1.0, 0.0, 10.0, 1.0);
        assert!(e.x > 9.99);
        let s = fly_delta(90.0, 0.0, 1.0, 0.0, 0.0, 10.0, 1.0);
        assert!(s.z > 9.99);
        // looking down 45 deg: forward also goes down; a diagonal is not faster; dt scales
        let d = fly_delta(0.0, 45.0, 0.0, 1.0, 0.0, 10.0, 0.5);
        assert!(d.y < -3.5 && (d.length() - 5.0).abs() < 1e-4);
        assert!((fly_delta(33.0, 0.0, 1.0, 1.0, 0.0, 10.0, 1.0).length() - 10.0).abs() < 1e-3);
        // up / down are the world vertical, whatever the pitch
        let u = fly_delta(10.0, 60.0, 0.0, 0.0, 1.0, 4.0, 1.0);
        assert!((u - Vec3::new(0.0, 4.0, 0.0)).length() < 1e-5);
        assert_eq!(fly_delta(0.0, 0.0, 0.0, 0.0, 0.0, 10.0, 1.0), Vec3::ZERO);
    }

    #[test]
    fn free_flight_is_bounded_widely() {
        let p = clamp_free(Vec3::new(10_000.0, 10_000.0, 0.0));
        assert!((Vec2::new(p.x, p.z).length() - FLY_RADIUS).abs() < 1e-2 && p.y == FLY_Y_MAX);
        assert_eq!(clamp_free(Vec3::new(50.0, -5.0, 20.0)).y, FLY_Y_MIN);
        assert_eq!(clamp_free(Vec3::new(50.0, 30.0, 20.0)), Vec3::new(50.0, 30.0, 20.0));
    }

    #[test]
    fn free_flight_toggle_and_routing() {
        let mut rig = Rig::default();
        rig.eye = Vec3::new(3.0, 9.0, 4.0);
        rig.follow = Some(Slot::ALL[1]);
        rig.toggle_free();
        assert!(rig.free && rig.follow.is_none() && rig.free_pos == Vec3::new(3.0, 9.0, 4.0));
        rig.toggle_free();
        assert!(!rig.free);
        // top view leaves the free flight
        rig.toggle_free();
        rig.toggle_top();
        assert!(!rig.free);
        // keys: spectating = camera; seated = character unless Ctrl
        assert!(keys_fly_camera(true, false, false));
        assert!(!keys_fly_camera(true, true, false));
        assert!(keys_fly_camera(true, true, true));
        assert!(!keys_fly_camera(false, false, true));
    }

    #[test]
    fn run_offsets_follow_the_godot_controller() {
        // PMC:141-152: back = 180, forward and pure strafes = 0, diagonals +-45 (forward) / +-135 (back)
        let o = |r: f32, f: f32, back: bool| {
            let (x, y) = godot_input(r, f);
            run_offset(x, y, back)
        };
        assert_eq!(o(0.0, -1.0, false), Some(180.0));
        assert_eq!(o(0.0, 1.0, false), Some(0.0));
        assert_eq!(o(-1.0, 0.0, false), Some(0.0));
        assert!((o(-1.0, 1.0, false).unwrap() - 45.0).abs() < 0.01);
        // -190.95 * 0.7071 = -135.02 (PMC's constant, not exactly 135)
        assert!((o(1.0, -1.0, false).unwrap() + 135.0).abs() < 0.05);
        // released after running back: the offset stays
        assert_eq!(o(0.0, 0.0, true), None);
        // facing bearing = camera - offset: forward-left diagonal faces 45 deg left of the camera
        let cam = 90.0f32;
        assert!(((cam - o(-1.0, 1.0, false).unwrap()) - 45.0).abs() < 0.01);
    }
}
