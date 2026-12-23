//! The lobby scene: behind the home board and behind the lobby before joining, the fight the board points at is shown as
//! a real 3D scene, frozen on one instant of the pack's timeline (docs/tech/pack-format.md "lobby.toml").
//!
//! It is the fight's own world: the same session (a host and a local client, every seat on a bot), the same systems
//! of the level, the models and the effects, built by `shell::build_scene_schedule` without the interface and without the
//! input of the player. The pack's `lobby.toml` says which phase and mechanic, the instant to hold, the camera and the
//! screen effects to leave out. A still scene keeps its display clock moving. An intro plays a short stretch of
//! the real timeline once, including its action events, then holds the resulting pose and effects.
//!
//! The scene follows the fight picked on the board (or the session's fight on the lobby screen); the graphics quality
//! and the scenery setting follow their own live settings. Starting a fight tears it all down first (`end`).
//! The browser can use the installed game or a pack already cached locally.

use std::sync::Arc;

use bevy::ecs::observer::Observer;
use bevy::ecs::resource::IsResource;
use bevy::prelude::*;
use bevy::window::Monitor;
use xivsim_pack::Pack;
use xivsim_session::HostCtl;

use super::args::GameArgs;
use super::control::{from_pack, GameCamera};
use super::scene::Tag3d;
use super::solo::Stage;
use super::{actors, fx, Boot, Outbox, Shown, Static};
use crate::shell::{self, SceneUpdate};
use crate::ui::home::HomeCamera;

pub use xivsim_pack::lobby::SceneFile;

/// `lobby.toml` of the pack, if it has one: `Ok(None)` without the file, `Err` when it is wrong. A key this sim does not
/// know is a P014 warning (logged), the rest is read.
pub fn scene_of_pack(pack: &Pack) -> Result<Option<SceneFile>, String> {
    let Some(f) = pack.file("lobby.toml") else { return Ok(None) };
    let mut diags = Vec::new();
    let parsed = xivsim_pack::lobby::parse("lobby.toml", f.text(), &mut diags);
    for d in diags.iter().filter(|d| !d.is_error()) {
        warn!("{d}");
    }
    if let Some(e) = diags.iter().find(|d| d.is_error()) {
        return Err(e.to_string());
    }
    let Some(s) = parsed else { return Err("lobby.toml: unreadable".into()) };
    s.check(pack)?;
    Ok(Some(s))
}

/// What the app adds to the pack's `SceneFile`: the checks against the mounted pack and the launch options.
trait SceneExt {
    fn check(&self, pack: &Pack) -> Result<(), String>;
    fn cuts(&self, what: &str) -> bool;
    fn args(&self, dir: &str, lang: &str) -> Vec<String>;
}

impl SceneExt for SceneFile {
    fn check(&self, pack: &Pack) -> Result<(), String> {
        let sc = &self.scene;
        let ph = pack.phases.iter().find(|p| p.id == sc.phase || (p.index as usize + 1).to_string() == sc.phase).ok_or_else(|| format!("lobby.toml: no phase {:?}", sc.phase))?;
        if let Some(m) = &sc.mechanic {
            if !ph.mechanics.iter().any(|x| &x.key == m) {
                return Err(format!("lobby.toml: phase {} has no mechanic {m:?}", ph.id));
            }
        }
        if let Some(s) = &sc.start {
            if !ph.starts.iter().any(|x| &x.key == s) {
                return Err(format!("lobby.toml: phase {} has no start point {s:?}", ph.id));
            }
        }
        if sc.mechanic.is_some() && sc.start.is_some() {
            return Err("lobby.toml: mechanic and start are exclusive".into());
        }
        if let Some(s) = &sc.strat {
            if !pack.strats.contains_key(s) {
                return Err(format!("lobby.toml: no strat {s:?}"));
            }
        }
        if !(sc.at >= 0.0 && sc.at.is_finite()) {
            return Err("lobby.toml: `at` must be a time in seconds".into());
        }
        if sc.play_from.is_some_and(|t| !(t >= 0.0 && t < sc.at)) {
            return Err("lobby.toml: `play_from` must be a nonnegative time before `at`".into());
        }
        if let Some(c) = sc.cut.iter().find(|c| !matches!(c.as_str(), "weather" | "time_stop")) {
            return Err(format!("lobby.toml: unknown screen effect {c:?} (weather, time_stop)"));
        }
        let c = &self.camera;
        if !(c.fov_deg > 0.0 && c.fov_deg < 180.0) {
            return Err("lobby.toml: fov_deg must be inside (0, 180)".into());
        }
        if c.pos == c.look_at {
            return Err("lobby.toml: the camera looks at its own position".into());
        }
        Ok(())
    }

    fn cuts(&self, what: &str) -> bool {
        self.scene.cut.iter().any(|c| c == what)
    }

    /// The options of the fight window this scene is built with (the command line of `xivsim --pack ...`).
    fn args(&self, dir: &str, lang: &str) -> Vec<String> {
        let mut a: Vec<String> = ["xivsim", "--pack", dir, "--phase", self.scene.phase.as_str(), "--seed"].iter().map(|s| s.to_string()).collect();
        a.push(self.scene.seed.to_string());
        if let Some(m) = &self.scene.mechanic {
            a.extend(["--mech".into(), m.clone()]);
        } else if let Some(s) = &self.scene.start {
            a.extend(["--start".into(), s.clone()]);
        }
        if let Some(s) = &self.scene.strat {
            a.extend(["--strat".into(), s.clone()]);
        }
        a.extend(["--lang".into(), lang.to_string()]);
        a
    }
}

/// Where the scene is on its way to the held instant.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hold {
    /// waiting for the run to be there
    Wait,
    /// sent to the instant, waiting for the seek to be done
    Seeking { target: u64 },
    /// paused asked, waiting for the host to say so
    Pausing { intro: bool },
    /// Let the arena, models and effects load before spending the one shot at the intro.
    Preparing { since: f64, quiet: Option<f64> },
    Playing,
    Held(Base),
}

/// What the held view was when the host paused: the display clock adds the real time since `real` to it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Base {
    tick: f64,
    phase_tick: u64,
    run_tick: u64,
    real: f64,
}

struct Active {
    dir: String,
    file: SceneFile,
    hold: Hold,
}

/// `--lobby-shot <file>`: render the scene with no interface, write the picture, quit.
pub struct ShotSpec {
    pub path: String,
    /// the pack asked with `--pack` (loaded when the first frame comes)
    pack_dir: String,
    pack: Option<Option<(String, Arc<Pack>)>>,
    ready_frames: u32,
    held_since: Option<f64>,
    taken_at: Option<f64>,
}

#[derive(Resource, Default)]
pub struct Backdrop {
    active: Option<Active>,
    /// the pack folder the last attempt found no usable `lobby.toml` in (not asked again until the pack changes)
    skipped: Option<String>,
    pub shot: Option<ShotSpec>,
    /// `--cam-pose` of a `--lobby-shot` run: a pose that replaces the pack's
    pose: Option<(Vec3, Vec3, f32)>,
}

impl Backdrop {
    /// `--lobby-shot <file>` on the command line: a scene picture without any interface.
    pub fn from_args(args: &[String]) -> Backdrop {
        let get = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
        let shot = get("--lobby-shot").map(|path| ShotSpec {
            path,
            pack_dir: get("--pack").unwrap_or_else(|| "packs/tea".into()),
            pack: None,
            ready_frames: 0,
            held_since: None,
            taken_at: None,
        });
        let pose = shot.as_ref().and_then(|_| get("--cam-pose")).and_then(|p| super::control::parse_cam_pose(&p));
        Backdrop { shot, pose, ..Default::default() }
    }

    /// The scene is held: the instant is reached and the display clock runs.
    pub fn is_held(&self) -> bool {
        matches!(self.active, Some(Active { hold: Hold::Held(_), .. }))
    }

    pub fn active(&self) -> bool {
        self.active.is_some()
    }

    /// Once the scene is held, only the display clock advances. Keep selecting the
    /// score at the held instant even if audio is loaded or re-enabled much later.
    pub fn held_music_time(&self) -> Option<f64> {
        let Hold::Held(base) = self.active.as_ref()?.hold else { return None };
        Some((base.phase_tick as f64 + base.tick.fract()) / 60.0)
    }

    /// Never play the pull on the way to the initial seek. The preview has its
    /// own clock, independent of the pause it sends to the local host.
    pub fn audible(&self) -> bool {
        self.active.as_ref().is_some_and(|a| {
            a.file.scene.audio && matches!(a.hold, Hold::Preparing { .. } | Hold::Playing | Hold::Pausing { intro: false } | Hold::Held(_))
        })
    }
}

/// Only build a web preview from a local game or an already cached archive.
fn wanted(world: &mut World) -> Option<(String, Arc<Pack>)> {
    if world.resource::<Backdrop>().shot.is_some() {
        let mut bd = world.resource_mut::<Backdrop>();
        let shot = bd.shot.as_mut()?;
        let dir = shot.pack_dir.clone();
        return shot
            .pack
            .get_or_insert_with(|| match mount(&dir) {
                Ok(p) => Some((dir.clone(), Arc::new(p))),
                Err(e) => {
                    error!("XIVSIM_LOBBY_SCENE cannot mount {dir}: {e}");
                    None
                }
            })
            .clone();
    }
    let scene = crate::ui::home::scene_pack(world)?;
    #[cfg(target_arch = "wasm32")]
    if !super::webio::preview_ready(&scene.0) {
        return None;
    }
    Some(scene)
}

#[cfg(not(target_arch = "wasm32"))]
fn mount(dir: &str) -> Result<Pack, String> {
    super::load::load_native(dir)
}

#[cfg(target_arch = "wasm32")]
fn mount(_dir: &str) -> Result<Pack, String> {
    Err("no folder to mount in the browser".into())
}

/// Builds, keeps or tears down the scene to follow what the board shows, then runs its systems for this frame.
pub fn drive(world: &mut World) {
    let want = wanted(world);
    let have = world.resource::<Backdrop>().active.as_ref().map(|a| a.dir.clone());
    match (&want, &have) {
        (Some((d, _)), Some(h)) if d == h => {}
        (_, Some(_)) => {
            info!("XIVSIM_LOBBY_SCENE changes");
            despawn_world(world);
            end(world);
            restore_home_camera(world);
        }
        _ => {}
    }
    if world.resource::<Backdrop>().active.is_none() {
        match want {
            Some((dir, pack)) => {
                if world.resource::<Backdrop>().skipped.as_deref() != Some(&dir) {
                    match scene_of_pack(&pack) {
                        Ok(Some(file)) => build(world, dir, pack, file),
                        Ok(None) => world.resource_mut::<Backdrop>().skipped = Some(dir),
                        Err(e) => {
                            error!("XIVSIM_LOBBY_SCENE {dir}: {e}");
                            world.resource_mut::<Backdrop>().skipped = Some(dir);
                        }
                    }
                }
            }
            None => world.resource_mut::<Backdrop>().skipped = None,
        }
    }
    if world.resource::<Backdrop>().active.is_some() {
        let _ = world.try_run_schedule(SceneUpdate);
    } else {
        restore_home_camera(world);
    }
}

fn build(world: &mut World, dir: String, pack: Arc<Pack>, file: SceneFile) {
    let lang = world.get_resource::<crate::ui::settings::UiSettings>().map(|s| s.lang.clone()).unwrap_or_else(|| "en".into());
    let mut list = file.args(&dir, &lang);
    // `--decor arena|full` of the command line (the scenery setting follows the board's own setting otherwise)
    let raw = super::args::raw_args();
    if let Some(d) = raw.iter().position(|a| a == "--decor").and_then(|i| raw.get(i + 1)) {
        list.extend(["--decor".into(), d.clone()]);
    }
    let a = match GameArgs::from_list(&list) {
        Ok(a) => a,
        Err(e) => {
            error!("XIVSIM_LOBBY_SCENE {dir}: {e}");
            world.resource_mut::<Backdrop>().skipped = Some(dir);
            return;
        }
    };
    info!("XIVSIM_LOBBY_SCENE builds {dir}: phase {} at {:.2} s, cut {:?}", file.scene.phase, file.scene.at, file.scene.cut);
    super::before_enter(world, a);
    world.resource_mut::<Boot>().pack = Some(pack);
    shell::build_scene_schedule(world);
    // the 3D camera carries the board's interface from now on
    let cams: Vec<Entity> = world.query_filtered::<Entity, With<HomeCamera>>().iter(world).collect();
    for e in cams {
        let _ = world.try_despawn(e);
    }
    world.run_schedule(shell::SceneEnter);
    world.resource_mut::<Backdrop>().active = Some(Active { dir, file, hold: Hold::Wait });
}

/// The scene is over: its systems and the fight's resources go (its entities are despawned by the caller). False when
/// there was no scene.
pub fn end(world: &mut World) -> bool {
    let Some(mut bd) = world.get_resource_mut::<Backdrop>() else { return false };
    if bd.active.take().is_none() {
        return false;
    }
    shell::drop_scene_schedule(world);
    super::reset(world);
    true
}

/// Every entity of the scene: what is not the window, the kit's, nor the board's interface (a UI node), the board's camera.
fn despawn_world(world: &mut World) {
    let keep = shell::persistent(world);
    let mut q = world.query_filtered::<(Entity, Has<Node>, Has<Tag3d>, Option<&ChildOf>), (Without<Window>, Without<Monitor>, Without<Observer>, Without<IsResource>, Without<HomeCamera>)>();
    let doomed: Vec<(Entity, Option<Entity>)> = q.iter(world).filter(|(e, node, tag, _)| !keep.contains(e) && (!*node || *tag)).map(|(e, _, _, p)| (e, p.map(|p| p.parent()))).collect();
    let all: std::collections::HashSet<Entity> = doomed.iter().map(|(e, _)| *e).collect();
    for (e, p) in &doomed {
        if p.is_none_or(|p| !all.contains(&p)) {
            let _ = world.try_despawn(*e);
        }
    }
    info!("XIVSIM_LOBBY_SCENE despawned {} entities", all.len());
}

/// The board's 2D camera, when no camera is left.
fn restore_home_camera(world: &mut World) {
    if world.query_filtered::<Entity, With<Camera>>().iter(world).next().is_none() {
        world.spawn((Camera2d, HomeCamera));
    }
}

/// Wait out brief gaps between load requests. A missing asset cannot stall the intro forever.
fn intro_ready(now: f64, since: f64, quiet: &mut Option<f64>, busy: bool) -> bool {
    if busy {
        *quiet = None;
    }
    now - since >= 90.0 || (!busy && now - *quiet.get_or_insert(now) >= 0.4)
}

/// The intro and its hold use only the preview's local host. The next fight starts from a fresh session.
#[allow(clippy::too_many_arguments)]
pub fn time(
    mut bd: ResMut<Backdrop>, mut shown: ResMut<Shown>, mut outbox: ResMut<Outbox>, st: Option<ResMut<Static>>, real: Res<Time<Real>>,
    models: Res<actors::Models>, fxs: Res<fx::FxState>, arena: Res<super::arena::ArenaState>, scene: Res<xivsim_render::VfxScene>,
) {
    let Some(a) = bd.active.as_mut() else { return };
    if let Some(mut st) = st {
        if !st.waymarks.is_empty() {
            st.waymarks.clear();
        }
    }
    let now = real.elapsed_secs_f64();
    let spec = &a.file.scene;
    let target_phase = (spec.play_from.unwrap_or(spec.at) * 60.0).round() as u64;
    let end_phase = (spec.at * 60.0).round() as u64;
    let running = shown.stage == Some(Stage::Running);
    if let (true, Some(v), Some(t)) = (running, &shown.view, &shown.time) {
        match a.hold {
            Hold::Wait => {
                if v.phase_tick >= target_phase {
                    outbox.ctl.push(HostCtl::Pause);
                    a.hold = Hold::Pausing { intro: spec.play_from.is_some() };
                } else {
                    // the run starts at its own tick 0: the tick that shows the phase clock at `at`
                    let tick = t.tick + (target_phase - v.phase_tick);
                    outbox.ctl.push(HostCtl::SeekTo { tick });
                    a.hold = Hold::Seeking { target: target_phase };
                }
            }
            Hold::Seeking { target } => {
                if !t.seeking && v.phase_tick >= target {
                    outbox.ctl.push(HostCtl::Pause);
                    a.hold = Hold::Pausing { intro: spec.play_from.is_some() };
                }
            }
            Hold::Pausing { intro } => {
                if t.paused && !t.seeking {
                    if intro && v.phase_tick < end_phase {
                        a.hold = Hold::Preparing { since: now, quiet: None };
                    } else {
                        let base = Base { tick: shown.tick, phase_tick: v.phase_tick, run_tick: v.run_tick, real: now };
                        info!("XIVSIM_LOBBY_SCENE held at phase time {:.2} s (tick {})", v.phase_tick as f64 / 60.0, t.tick);
                        a.hold = Hold::Held(base);
                    }
                }
            }
            Hold::Preparing { since, ref mut quiet } => {
                let busy = arena.busy() || fxs.busy() || scene.world.has_uploads()
                    || models.states.values().any(|m| matches!(m, actors::ModelState::Loading));
                if intro_ready(now, since, quiet, busy) {
                    info!("XIVSIM_LOBBY_SCENE playing from {:.2} s", v.phase_tick as f64 / 60.0);
                    outbox.ctl.push(HostCtl::Resume);
                    a.hold = Hold::Playing;
                }
            }
            Hold::Playing => {
                if v.phase_tick >= end_phase {
                    outbox.ctl.push(HostCtl::Pause);
                    a.hold = Hold::Pausing { intro: false };
                }
            }
            Hold::Held(_) => {}
        }
    }
    // Keep a static scene alive. A one-shot intro holds the last pose instead.
    if let Hold::Held(b) = a.hold {
        let total = if spec.play_from.is_some() { b.tick } else { b.tick + (now - b.real).max(0.0) * 60.0 };
        let more = (total.floor() - b.tick.floor()).max(0.0) as u64;
        shown.tick = total;
        if let Some(v) = shown.view.as_mut() {
            v.phase_tick = b.phase_tick + more;
            v.run_tick = b.run_tick + more;
        }
    }
    let (weather, stop) = (a.file.cuts("weather"), a.file.cuts("time_stop"));
    if let Some(v) = shown.view.as_mut() {
        if weather {
            // the colour filter of a weather change: the weather before it stays
            if let Some(w) = v.weather.as_mut() {
                if let Some(from) = w.from.take() {
                    w.id = from;
                }
            }
        }
        if stop {
            v.time_stops.clear();
        }
    }
}

/// The camera of the pack's pose.
pub fn camera(bd: Res<Backdrop>, mut cam: Query<(&mut Transform, &mut Projection), With<GameCamera>>) {
    let Some(a) = &bd.active else { return };
    let Ok((mut tf, mut proj)) = cam.single_mut() else { return };
    let c = &a.file.camera;
    // `--cam-pose "x,y,z;x,y,z;fov"` (the camera tool's format) tries another pose on a `--lobby-shot` run
    let (pos, look, fov) = bd.pose.unwrap_or((Vec3::from(c.pos), Vec3::from(c.look_at), c.fov_deg));
    let (eye, at) = (from_pack(pos), from_pack(look));
    *tf = Transform::from_translation(eye).looking_at(at, Vec3::Y);
    if let Projection::Perspective(p) = &mut *proj {
        p.fov = fov.to_radians();
    }
}

/// No names, no labels: the scene is a picture. A run that only renders the scene (`--lobby-shot`) has no hint bar either.
pub fn hide(bd: Res<Backdrop>, mut tags: Query<&mut Visibility, With<Tag3d>>, mut bars: Query<&mut Visibility, (With<crate::ui::kit::widgets::HintBar>, Without<Tag3d>)>) {
    for mut v in &mut tags {
        if *v != Visibility::Hidden {
            *v = Visibility::Hidden;
        }
    }
    if bd.shot.is_some() {
        for mut v in &mut bars {
            if *v != Visibility::Hidden {
                *v = Visibility::Hidden;
            }
        }
    }
}

/// Frames the scene must have been quiet (models, effects and pipelines loaded) before the picture is taken.
const READY_FRAMES: u32 = 90;
/// Seconds the scene runs held before the picture (the decor and the effects are on their way).
const SETTLE_S: f64 = 4.0;

/// `--lobby-shot`: once the scene is held and loaded, one picture, then quit.
pub fn shot(
    mut bd: ResMut<Backdrop>,
    real: Res<Time<Real>>,
    models: Option<Res<actors::Models>>,
    fxs: Option<Res<fx::FxState>>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
) {
    let held = bd.is_held();
    let Some(s) = bd.shot.as_mut() else { return };
    let now = real.elapsed_secs_f64();
    if let Some(at) = s.taken_at {
        if now - at > 2.0 {
            exit.write(AppExit::Success);
        }
        return;
    }
    if !held {
        return;
    }
    let busy = models.is_some_and(|m| m.states.values().any(|x| matches!(x, actors::ModelState::Loading))) || fxs.is_some_and(|f| f.busy());
    s.ready_frames = if busy { 0 } else { s.ready_frames + 1 };
    let since = *s.held_since.get_or_insert(now);
    if s.ready_frames < READY_FRAMES || now - since < SETTLE_S {
        return;
    }
    info!("XIVSIM_LOBBY_SHOT {}", s.path);
    #[cfg(not(target_arch = "wasm32"))]
    {
        use bevy::render::view::screenshot::{save_to_disk, Screenshot};
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(s.path.clone()));
    }
    #[cfg(target_arch = "wasm32")]
    let _ = &mut commands;
    s.taken_at = Some(now);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tea() -> Option<Pack> {
        super::super::load::load_native(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/tea")).ok()
    }

    #[test]
    fn the_pack_declares_its_scene() {
        let Some(p) = tea() else { return };
        let f = scene_of_pack(&p).expect("lobby.toml is valid").expect("tea has a lobby scene");
        assert_eq!(f.scene.phase, "p3");
        assert_eq!(f.scene.mechanic.as_deref(), Some("temporal_stasis"));
        assert!(f.scene.audio);
        assert_eq!(f.scene.play_from, None);
        assert!(f.cuts("weather"));
        let a = GameArgs::from_list(&f.args("packs/tea", "en")).unwrap();
        assert_eq!(a.seat, None, "every seat is a bot");
        let mut scene = Backdrop::default();
        assert_eq!(scene.held_music_time(), None);
        let base = Base { tick: 996.0, phase_tick: 996, run_tick: 996, real: 0.0 };
        scene.active = Some(Active { dir: "packs/tea".into(), file: f, hold: Hold::Held(base) });
        assert_eq!(scene.held_music_time(), Some(16.6));
        scene.active.as_mut().unwrap().hold = Hold::Playing;
        assert_eq!(scene.held_music_time(), None);
    }

    #[test]
    fn dsr_plays_the_summon_once_before_strength_resolves() {
        let p = super::super::load::load_native(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/dsr")).unwrap();
        let mut f = scene_of_pack(&p).unwrap().unwrap();
        assert_eq!(f.scene.phase, "p2");
        assert!(f.scene.audio);
        assert!(f.scene.play_from.unwrap() < 22.97);
        assert!((26.07..30.07).contains(&f.scene.at));
        f.scene.play_from = Some(f.scene.at);
        assert!(f.check(&p).is_err());
    }

    #[test]
    fn intro_waits_for_a_quiet_window_between_loads() {
        let mut quiet = None;
        assert!(!intro_ready(1.0, 0.0, &mut quiet, false));
        assert!(!intro_ready(1.3, 0.0, &mut quiet, true));
        assert!(!intro_ready(1.6, 0.0, &mut quiet, false));
        assert!(intro_ready(2.1, 0.0, &mut quiet, false));
        assert!(intro_ready(91.0, 0.0, &mut quiet, true));
    }

    #[test]
    fn a_wrong_file_is_named() {
        let bad = |t: &str| {
            let mut d = Vec::new();
            xivsim_pack::lobby::parse("lobby.toml", t, &mut d).is_none()
        };
        assert!(bad("[scene]\nphase = \"p3\"\nat = \"x\"\n[camera]\npos=[0,0,0]\nlook_at=[1,0,0]\nfov_deg=40\n"));
        assert!(!bad("[scene]\nphase = \"p3\"\nat = 1.0\nbogus = 1\n[camera]\npos=[0,0,0]\nlook_at=[1,0,0]\nfov_deg=40\n"));
        assert!(!bad("[scene]\nphase = \"p3\"\nat = 1.0\n[camera]\npos=[0,0,0]\nlook_at=[1,0,0]\nfov_deg=40\n"));
    }
}
