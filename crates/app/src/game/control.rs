//! Camera rig and player control. Input never touches the sim: it becomes `CommandKind`s in the [`Outbox`] (movement
//! in world space resolved from the camera, facing, jump) and `HostCtl`s for the time controls.
//!
//! Pitch, distance and FOV are fitted on game clips (args.rs). Handling uses the original Waju defaults converted
//! to yalms and seconds (docs/design/09-implementation-notes.md, app-game). These are tuning choices. The game's own pivot,
//! pitch limits and camera collision remain unmeasured (docs/night/game-look.md).

pub(crate) mod mouse;

use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use xivsim_session::HostCtl;
use xivsim_sim_core::{geom, CommandKind, Slot, Vec2 as GVec2};

use super::args::{DEFAULT_DISTANCE, DEFAULT_PITCH};
use super::shapes::to_world;
use crate::ui::keys::{Act, Bindings};
use crate::ui::kit::touch::TouchMode;
use crate::ui::settings::UiSettings;
use super::{Opts, Outbox, Shown};

/// Radians per pixel.
const MOUSE_SENS: f32 = 0.002;
/// A selection click and a camera drag share a button. Measure both in logical pixels.
pub(crate) const SELECT_DRAG_PX: f32 = 5.0;
/// Minimum wheel step and orbit range, in yalms. The step, minimum and pivot preserve the original
/// 0.5, 0.1 and 3.5 units respectively at 2.3 units per yalm.
const ZOOM_STEP: f32 = 0.217_391_3;
const ZOOM_MIN: f32 = 0.043_478_26;
const ZOOM_MAX: f32 = 60.0;
/// Default third-person distances documented by two FFXIV camera tools:
/// https://github.com/svr2kos2/FFXIV_ACT_ViewUnlocker#readme
/// https://github.com/FFXIV-CombatReborn/EasyZoomReborn/blob/main/EasyZoomRebornPlugin.cs
const FFXIV_ZOOM_MIN: f32 = 1.5;
const FFXIV_ZOOM_MAX: f32 = 20.0;
/// Wheel notch = this fraction of the current distance (at least `ZOOM_STEP`).
const ZOOM_RATIO: f32 = 0.1;
/// Pivot above the player's feet in yalms.
const PIVOT_Y: f32 = 1.521_739_1;
/// Radians per second at full stick deflection.
const STICK_SPEED: f32 = 1.62;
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
    mouse: mouse::Orbit,
    /// last movement / facing sent
    last_dir: GVec2,
    input_epoch: u32,
    last_face: Option<f64>,
    /// model facing being approached and its target
    model_face: Option<f64>,
    target_face: Option<f64>,
    speed_i: usize,
    init: bool,
    /// seat the camera follows (None = the own seat, or the arena centre when spectating)
    pub follow: Option<Slot>,
    /// top view (north up) is on; `saved` = (bearing, pitch, dist) to come back to
    pub top: bool,
    /// Distance that fitted the arena on the previous frame. Keep an explicit wheel zoom across resizes.
    top_fit: Option<f32>,
    /// phase, and how far [`Rig::clear_boss`] moved the camera back for its boss
    boss_back: (u32, f32),
    /// Apply a saved preference once on entry, then only when the user edits
    /// it. Toggling the camera or zooming manually must remain possible.
    overview_setting: Option<bool>,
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
    let delta = look - pos;
    (parts.next().is_none() && delta.is_finite() && delta != Vec3::ZERO && fov > 0.0 && fov < 180.0)
        .then_some((pos, look, fov))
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

/// Look almost straight down to keep a stable up axis.
const TOP_PITCH: f32 = 89.0;

/// Fit the arena on the tighter screen axis, with 5% margin and the depth variation along the tilted floor.
fn overview_distance(radius: f32, fov_rad: f32, aspect: f32, bottom: f32) -> f32 {
    let half_span = (0.5 * fov_rad).tan() * aspect.min(1.0 - bottom);
    radius * (1.05 / half_span + TOP_PITCH.to_radians().cos())
}

impl Rig {
    pub(crate) fn mouse_dragged(&self) -> bool {
        self.mouse.dragged
    }

    /// --follow and --cam-on seed `follow` once. PageUp / PageDown and the HUD can change or clear it.
    fn orbit_seat(&self, own: Option<Slot>, centered: bool) -> Option<Slot> {
        self.follow.or(if centered || self.top { None } else { own })
    }

    fn orbit(&mut self, radians: Vec2) {
        if !self.top && radians != Vec2::ZERO {
            self.bearing = (self.bearing + radians.x.to_degrees()).rem_euclid(360.0);
            self.pitch = (self.pitch + radians.y.to_degrees()).clamp(-89.0, 89.0);
        }
    }

    fn stick_orbit(&mut self, x: f32, y: f32, dt: f32) {
        // Bound jumps after a window stall, as for the FOV keys.
        self.orbit(Vec2::new(x, -y) * (STICK_SPEED * dt.min(0.1)));
    }

    fn zoom(&mut self, notches: f32, ffxiv_zoom: bool, launch_dist: f32) {
        let limits = if ffxiv_zoom && !self.top {
            self.dist = self.dist.clamp(FFXIV_ZOOM_MIN, FFXIV_ZOOM_MAX);
            (FFXIV_ZOOM_MIN, FFXIV_ZOOM_MAX)
        } else {
            (ZOOM_MIN, ZOOM_MAX.max(launch_dist).max(self.top_fit.unwrap_or_default()))
        };
        if notches != 0.0 {
            let step = (self.dist * ZOOM_RATIO).max(ZOOM_STEP);
            self.dist = (self.dist - notches * step).clamp(limits.0, limits.1);
        }
    }

    /// Spectating from the arena's centre: the launch distance puts the eye inside a boss as wide as the arena's middle (TEA P4). It then
    /// moves back by the boss's radius, once for the phase. A distance the user or the command line chose is kept.
    fn clear_boss(&mut self, phase: u32, spectating: bool, hitbox: f32) {
        let (seen, back) = self.boss_back;
        if self.top || self.dist != DEFAULT_DISTANCE + back {
            return;
        }
        let reach = self.pitch.to_radians().cos() * DEFAULT_DISTANCE;
        let need = if spectating && hitbox > reach { hitbox.min(FFXIV_ZOOM_MAX - DEFAULT_DISTANCE) } else { 0.0 };
        let back = if spectating && seen == phase { need.max(back) } else { need };
        self.boss_back = (phase, back);
        self.dist = DEFAULT_DISTANCE + back;
    }

    fn fit_overview(&mut self, distance: f32) {
        if self.top_fit.is_none_or(|old| self.dist == old) {
            self.dist = distance;
        }
        self.top_fit = Some(distance);
    }

    fn apply_overview(&mut self, requested: bool, explicit_camera: bool) {
        if !self.init || self.overview_setting == Some(requested) {
            return;
        }
        let first = self.overview_setting.replace(requested).is_none();
        if first && (explicit_camera || !requested) {
            return;
        }
        if requested {
            self.follow = None;
            self.top_fit = None;
        }
        if self.top != requested {
            self.toggle_top();
        }
    }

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
        self.top_fit = None;
        if self.top {
            (self.bearing, self.pitch, self.dist) = self.saved;
        } else {
            self.saved = (self.bearing, self.pitch, self.dist);
            self.bearing = 0.0;
            self.pitch = TOP_PITCH;
        }
        self.top = !self.top;
    }
}

impl Default for Rig {
    fn default() -> Rig {
        Rig {
            bearing: 0.0,
            pitch: DEFAULT_PITCH,
            dist: DEFAULT_DISTANCE,
            mouse: mouse::Orbit::default(),
            last_dir: GVec2::ZERO,
            input_epoch: 0,
            last_face: None,
            model_face: None,
            target_face: None,
            speed_i: 2,
            init: false,
            follow: None,
            top: false,
            top_fit: None,
            boss_back: (0, 0.0),
            overview_setting: None,
            saved: (0.0, DEFAULT_PITCH, DEFAULT_DISTANCE),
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
    let mut camera = commands.spawn((
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection { fov: opts.0.fov.to_radians(), ..default() }),
        Transform::from_xyz(0.0, 20.0, 20.0).looking_at(Vec3::ZERO, Vec3::Y),
        GameCamera,
    ));
    // Bevy draws without the GPU-built indirect parameters (no bin unpacking / uniform allocation / indirect-parameter compute passes, no
    // per-view bind groups for them): same draws, same image, the render thread's CPU 7.5 -> 3.8 ms. `XIVSIM_NO_INDIRECT=0` brings the
    // indirect path back (A/B, docs/tech/perf-decor.md)
    // (native only: the web build has no way here to check the change, it keeps Bevy's own choice of mode)
    if cfg!(not(target_arch = "wasm32")) && std::env::var("XIVSIM_NO_INDIRECT").map_or(true, |v| v != "0") {
        camera.insert(bevy::render::view::NoIndirectDrawing);
    }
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

/// Facing approaches the desired bearing by 15% in 1/60 s.
const FACE_LERP: f64 = 0.15;

/// Local movement (right, forward) to a unit world direction. The ground axes are east and south.
pub fn world_dir(cam_bearing: f32, right: f32, forward: f32) -> GVec2 {
    let f = geom::bearing_dir(f64::from(cam_bearing));
    let r = GVec2::new(-f.z, f.x);
    (r * f64::from(right) + f * f64::from(forward)).normalized()
}

/// Pure strafes keep facing forward. Otherwise use the actual movement bearing, including partial stick deflections.
/// Releasing the controls leaves the last target untouched.
fn movement_face(cam_bearing: f32, dir: GVec2, forward: f32) -> Option<f64> {
    if dir == GVec2::ZERO {
        None
    } else if forward == 0.0 {
        Some(f64::from(cam_bearing).rem_euclid(360.0))
    } else {
        Some(geom::bearing_of(dir))
    }
}

/// The UI also sends its drag as mouse motion for consumers outside the fight.
/// When the mouse orbit is held, that total already includes the touch drag.
fn camera_drag(mouse_orbit: bool, mouse_motion: Vec2, touch_drag: Vec2) -> Vec2 {
    if mouse_orbit { mouse_motion } else { touch_drag }
}

#[allow(clippy::too_many_arguments)]
pub fn read_input(
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    gamepads: Query<&Gamepad>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    opts: Res<Opts>,
    shown: Res<Shown>,
    time: Res<Time<Real>>,
    mut rig: ResMut<Rig>,
    mut outbox: ResMut<Outbox>,
    mut exit: MessageWriter<AppExit>,
    mut debug: ResMut<super::scene::DebugDraw>,
    (touch, touch_mode): (Option<ResMut<TouchAxes>>, Option<Res<TouchMode>>),
    st: Option<Res<super::Static>>,
    (binds, settings, hold): (Res<Bindings>, Option<Res<UiSettings>>, Res<super::LoadHold>),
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
    if hold.0 {
        return;
    }
    let window = windows.single().ok();
    let focused = window.is_some_and(|w| w.focused);
    // On the web a canvas can receive pointer gestures before it has keyboard focus.
    let allow_touch = focused || cfg!(target_arch = "wasm32");
    // camera: drag with either mouse button or with one finger
    // (the top view keeps north up: no orbit there, the wheel still zooms)
    let orbit = [binds.button(Act::OrbitA), binds.button(Act::OrbitB)];
    let [orbit_a, orbit_b] = if let Some(window) = window.filter(|_| !touch_mode.as_ref().is_some_and(|m| m.emulates_mouse())) {
        rig.mouse.sample(&buttons, orbit, window, motion.delta)
    } else {
        rig.mouse = mouse::Orbit::default();
        [false; 2]
    };
    let touch_drag = touch_mode.filter(|_| allow_touch).map_or(Vec2::ZERO, |mode| mode.orbit_delta);
    // Mouse motion in the press frame may predate the click. Only orbit once this is a drag.
    let select = binds.button(Act::Select);
    let click = shown.seat.is_some() && buttons.pressed(select) && (orbit_a ^ orbit_b)
        && orbit.contains(&select) && !rig.mouse_dragged();
    rig.orbit(camera_drag(focused && (orbit_a || orbit_b) && !click, motion.delta, touch_drag) * MOUSE_SENS);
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
    if rig.prev_seat != shown.seat || rig.input_epoch != shown.seek_epoch {
        info!("XIVSIM_INPUT seat {:?} -> {:?}", rig.prev_seat, shown.seat);
        rig.prev_seat = shown.seat;
        // The host released the old direction. Sample held keys/sticks again at the new head.
        rig.input_epoch = shown.seek_epoch;
        rig.last_dir = GVec2::ZERO;
        rig.last_face = None;
        rig.model_face = None;
        rig.target_face = None;
    }
    let notches = match scroll.unit {
        MouseScrollUnit::Line => scroll.delta.y,
        MouseScrollUnit::Pixel => scroll.delta.y / PIXELS_PER_NOTCH,
    };
    // Wheel up and pinch out move closer. In free flight, the wheel sets speed instead.
    if rig.free {
        if notches != 0.0 {
            rig.fly_speed = (rig.fly_speed * FLY_WHEEL_FACTOR.powf(notches)).clamp(FLY_SPEED_MIN, FLY_SPEED_MAX);
        }
    } else {
        let key_notches = if focused {
            f32::from(binds.just_pressed(Act::CamZoomIn, &keys))
                - f32::from(binds.just_pressed(Act::CamZoomOut, &keys))
        } else { 0.0 };
        // a distance asked on the command line (`--cam-dist`, captures) may lie outside the game's range
        let ffxiv_zoom = settings.is_some_and(|s| s.ffxiv_zoom_limits) && (FFXIV_ZOOM_MIN..=FFXIV_ZOOM_MAX).contains(&opts.0.cam_dist);
        rig.zoom(notches + key_notches, ffxiv_zoom, opts.0.cam_dist);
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
    // both mouse buttons = run forward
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
        if focused {
            rig.stick_orbit(rx, ry, time.delta_secs());
        }
        jump |= pad.just_pressed(GamepadButton::South);
    }
    // window without focus: the held keys are released (04 §4.1 "focus lost = stop"), the test input is not
    if !focused && !auto {
        right = 0.0;
        fwd = 0.0;
        up = 0.0;
        jump = false;
    }
    if let Some(mut t) = touch {
        let touch_jump = std::mem::take(&mut t.jump);
        if allow_touch || auto {
            right += t.axes.x;
            fwd += t.axes.y;
            jump |= touch_jump;
        }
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
        if let Some(face) = movement_face(rig.bearing, dir, fwd) {
            rig.target_face = Some(face);
        }
        if let Some(target) = rig.target_face {
            let me = shown.view.as_ref().and_then(|v| v.players.iter().find(|p| Some(p.slot) == shown.seat)).and_then(|p| p.face);
            let cur = rig.model_face.or(me).unwrap_or(target);
            // Same angular response over a given duration, independent of display refresh rate.
            let w = 1.0 - (1.0 - FACE_LERP).powf(time.delta_secs_f64() * 60.0);
            let next = (cur + geom::angle_difference_deg(cur, target) * w).rem_euclid(360.0);
            rig.model_face = Some(next);
            if rig.last_face.is_none_or(|f| geom::angle_difference_deg(f, next).abs() > 0.5) {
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

/// Orbit around the active seat, or the phase's arena centre when spectating.
pub fn place_camera(
    shown: Res<Shown>,
    bars: crate::ui::fight::hudlayout::BottomBars,
    st: Option<Res<super::Static>>,
    settings: Option<Res<crate::ui::settings::UiSettings>>,
    mut rig: ResMut<Rig>,
    opts: Res<Opts>,
    mut cam: Query<(&mut Transform, &mut Projection), With<GameCamera>>,
    keys: Res<ButtonInput<KeyCode>>,
    binds: Res<Bindings>,
    time: Res<Time<Real>>,
    poses: Res<super::actors::ActorPoses>,
) {
    let Ok((mut tf, mut proj)) = cam.single_mut() else { return };
    if let Some(s) = settings {
        if rig.overview_setting != Some(s.arena_overview) && rig.init {
            let explicit = rig.free || rig.follow.is_some() || opts.0.cam_center
                || super::args::raw_args().iter().any(|a| a.starts_with("--cam-") || a == "--isolate");
            rig.apply_overview(s.arena_overview, explicit);
        }
    }
    // camera tool: the FOV keys (free camera only) and a FOV asked by `--cam-pose`
    let dir = if rig.free {
        f32::from(binds.pressed(Act::CamFovUp, &keys)) - f32::from(binds.pressed(Act::CamFovDown, &keys))
    } else { 0.0 };
    if rig.pending_fov.is_some() || dir != 0.0 {
        if let Projection::Perspective(p) = &mut *proj {
            if let Some(f) = rig.pending_fov.take() {
                p.fov = f.to_radians();
            }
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
    let arena = st.as_ref().map(|st| {
        shown.view.as_ref().and_then(|v| st.defs.phases.get(v.phase as usize)).map_or(st.defs.arena, |p| p.arena)
    }).unwrap_or_default();
    let mut shift = 0.0;
    if rig.top {
        if let Projection::Perspective(p) = &*proj {
            let r = arena.shape.half_extent();
            if p.aspect_ratio > 0.0 && p.aspect_ratio.is_finite() {
                // Move the centre to the middle of the unobstructed area, keeping
                // both edges in view. Following a player keeps them centred.
                let bottom = if rig.follow.is_none() && opts.0.cam_target.is_none() {
                    bars.inset().1.min(0.45)
                } else { 0.0 };
                rig.fit_overview(overview_distance(r as f32, p.fov, p.aspect_ratio, bottom));
                shift = rig.dist * (0.5 * p.fov).tan() * bottom;
            }
        }
    }
    let mut target = to_world(arena.center, 0.0) + Vec3::Y * PIVOT_Y + Vec3::Z * shift;
    let orbit_seat = rig.orbit_seat(shown.seat, opts.0.cam_center);
    if let (Some(v), Some(seat)) = (&shown.view, orbit_seat) {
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
    if let (Some(d), Some(seat)) = (opts.0.cam_head, orbit_seat) {
        if let Some(head) = poses.0.get(&xivsim_sim_core::EntityRef::Player(seat)).and_then(|p| p.bone_world("j_kao")) {
            target.y = head.w_axis.y + d;
        }
    }
    // look direction: compass bearing, pitch below the horizon; Bevy -Z = north, +X = east
    // `--isolate <seat>`: the bearing is relative to the player's facing, so a view (front, three quarters back) is the same
    // for every character whatever way it stands
    let mut bearing = rig.bearing;
    if let (Some(v), Some(seat), Some(_)) = (&shown.view, orbit_seat, opts.0.isolate) {
        if let Some(face) = v.players.iter().find(|p| p.slot == seat).and_then(|p| p.face) {
            bearing = (face as f32 + rig.bearing).rem_euclid(360.0);
        }
    }
    if let Some(v) = &shown.view {
        // the widest boss standing over the pivot
        let hitbox = v.npcs.iter().filter(|n| n.visible && (to_world(n.pos, 0.0) - target).xz().length() < n.hitbox as f32).map(|n| n.hitbox as f32).fold(0.0, f32::max);
        let spectating = orbit_seat.is_none() && !opts.0.cam_center && opts.0.cam_target.is_none();
        rig.clear_boss(v.phase as u32, spectating, hitbox);
    }
    let look = look_dir(bearing, rig.pitch);
    let eye = target - look * rig.dist;
    tf.set_if_neq(Transform::from_translation(eye).looking_at(target, Vec3::Y));
    rig.eye = eye;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffxiv_zoom_limits_apply_even_without_scroll_and_bound_both_directions() {
        let mut rig = Rig { dist: 60.0, ..default() };
        rig.zoom(0.0, true, 60.0);
        assert_eq!(rig.dist, 20.0);
        rig.zoom(100.0, true, 60.0);
        assert_eq!(rig.dist, 1.5);
        rig.zoom(-0.5, true, 60.0);
        assert!(rig.dist > 1.5);
        rig.zoom(-100.0, true, 60.0);
        assert_eq!(rig.dist, 20.0);
    }

    #[test]
    fn the_spectator_starts_outside_a_huge_boss_and_keeps_a_chosen_distance() {
        let mut rig = Rig::default();
        rig.clear_boss(2, true, 5.0);
        assert_eq!(rig.dist, DEFAULT_DISTANCE);
        rig.clear_boss(3, true, 10.8);
        assert!(rig.dist > 10.8 && rig.dist <= FFXIV_ZOOM_MAX);
        // the boss leaves for a moment: the camera does not jump
        let far = rig.dist;
        rig.clear_boss(3, true, 0.0);
        assert_eq!(rig.dist, far);
        // taking a seat goes back to the player's distance
        rig.clear_boss(3, false, 10.8);
        assert_eq!(rig.dist, DEFAULT_DISTANCE);
        rig.dist = 6.0;
        rig.clear_boss(3, true, 10.8);
        assert_eq!(rig.dist, 6.0);
    }

    #[test]
    fn extended_and_overview_zoom_keep_their_existing_range() {
        let mut rig = Rig::default();
        rig.zoom(100.0, false, DEFAULT_DISTANCE);
        assert_eq!(rig.dist, ZOOM_MIN);
        rig.zoom(-1000.0, false, DEFAULT_DISTANCE);
        assert_eq!(rig.dist, ZOOM_MAX);
        rig.zoom(-100.0, false, 80.0);
        assert_eq!(rig.dist, 80.0);
        rig.toggle_top();
        rig.fit_overview(73.0);
        rig.zoom(-100.0, true, DEFAULT_DISTANCE);
        assert_eq!(rig.dist, 73.0);
        rig.toggle_top();
        rig.zoom(0.0, true, DEFAULT_DISTANCE);
        assert_eq!(rig.dist, 20.0);
    }

    #[test]
    fn touch_drag_orbits_with_or_without_the_mouse_binding() {
        let touch = Vec2::new(14.0, -6.0);
        let combined = touch + Vec2::new(2.0, 3.0);
        assert_eq!(camera_drag(false, combined, touch), touch);
        assert_eq!(camera_drag(true, combined, touch), combined);
        assert_eq!(camera_drag(false, combined, Vec2::ZERO), Vec2::ZERO);
    }

    #[test]
    fn preferred_overview_respects_launch_pose_and_manual_orbit() {
        let mut r = Rig { init: true, ..Default::default() };
        let previous = (r.pitch, r.dist);
        r.apply_overview(true, true);
        assert!(!r.top);
        r.apply_overview(false, false);
        r.apply_overview(true, false);
        assert!(r.top);
        r.fit_overview(73.0);
        r.toggle_top();
        r.apply_overview(true, false);
        assert!(!r.top);
        assert_eq!((r.pitch, r.dist), previous);
    }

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
    fn facing_uses_the_movement_bearing_except_for_pure_strafes() {
        let face = |cam, r, f| movement_face(cam, world_dir(cam, r, f), f);
        assert_eq!(face(40.0, 0.0, 0.0), None);
        assert_eq!(face(40.0, -1.0, 0.0), Some(40.0));
        for (cam, r, f, expected) in [
            (0.0, 0.0, -0.5, 180.0),
            (0.0, 0.5, -0.5, 135.0),
            (90.0, -1.0, 1.0, 45.0),
            (350.0, 0.3, 0.4, 26.86989765),
        ] {
            assert!((face(cam, r, f).unwrap() - expected).abs() < 1e-5);
        }
    }

    #[test]
    fn stick_orbit_depends_on_elapsed_time_and_respects_top_view() {
        for fps in [30, 60, 144] {
            let mut rig = Rig::default();
            for _ in 0..fps {
                rig.stick_orbit(1.0, 0.25, 1.0 / fps as f32);
            }
            assert!((rig.bearing - STICK_SPEED.to_degrees()).abs() < 0.001);
            assert!((rig.pitch - (DEFAULT_PITCH - 0.25 * STICK_SPEED.to_degrees())).abs() < 0.001);
            rig.toggle_top();
            rig.stick_orbit(1.0, 1.0, 0.01);
            assert_eq!((rig.bearing, rig.pitch), (0.0, TOP_PITCH));
        }
    }

    #[test]
    fn overview_fits_the_arena_and_remembers_manual_zoom_and_previous_orbit() {
        let mut rig = Rig::default();
        let initial = (rig.bearing, rig.pitch, rig.dist);
        rig.toggle_top();
        rig.orbit(Vec2::ONE);
        assert_eq!((rig.bearing, rig.pitch), (0.0, TOP_PITCH));
        let fov = 45.0_f32.to_radians();
        for aspect in [16.0 / 9.0, 0.5] {
            for bottom in [0.0, 0.22, 0.45] {
                rig.fit_overview(overview_distance(20.0, fov, aspect, bottom));
                let half_height = rig.dist * (fov / 2.0).tan();
                let shift = half_height * bottom;
                assert!(half_height * aspect >= 20.0);
                assert!(shift + 20.0 <= half_height); // north to top of screen
                assert!(20.0 - shift <= half_height * (1.0 - 2.0 * bottom)); // south to strip
            }
        }
        rig.dist = 25.0;
        rig.fit_overview(overview_distance(20.0, fov, 1.0, 0.0));
        assert_eq!(rig.dist, 25.0);
        rig.toggle_top();
        assert_eq!((rig.bearing, rig.pitch, rig.dist), initial);
    }

    #[test]
    fn follow_tracks_seat_changes_and_takes_priority_over_arena_centering() {
        let mut rig = Rig::default();
        let own = Some(Slot::ALL[0]);
        assert_eq!(rig.orbit_seat(own, false), own);
        rig.toggle_top();
        assert_eq!(rig.orbit_seat(own, false), None);
        rig.follow = Some(Slot::ALL[1]);
        rig.cycle_follow(own, 1);
        assert_eq!(rig.orbit_seat(own, true), Some(Slot::ALL[2]));
    }

    #[test]
    fn camera_pose_needs_two_finite_distinct_points() {
        assert!(parse_cam_pose("1,2,3;1,2,3;45").is_none());
        assert!(parse_cam_pose("NaN,2,3;4,5,6;45").is_none());
        assert!(parse_cam_pose("1,2,3;4,5,inf;45").is_none());
    }
}
