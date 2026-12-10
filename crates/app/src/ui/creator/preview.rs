//! The 3D preview of the edited appearance. The character is the one the model viewer and the fight draw (same assembler, same
//! `Models` loader, same joint driving); the camera is the viewer's orbit camera (`viewer::CamView`) in the middle column's rectangle.
//!
//! A change is never waited for on the frame: the character's files are resolved on a worker thread (`chara::load_appearance_in`),
//! then the models' own tasks read and decode them, then the new instance replaces the old one in one frame. While that runs the old
//! character stays and keeps moving; changes that arrive meanwhile are folded into the next build. The times of each step are logged
//! (`XIVSIM_CREATOR preview ...`) and shown on the screen.

use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use xivsim_render::model::load::FileReader;
use xivsim_render::model::JointPose;
use xivsim_xivformats::appearance::Appearance;

use super::{Cr, Stage};
use crate::game::actors::animate::{viewer_animate, ViewerAnim};
use crate::game::actors::chara::{self, GameDir, CHARA_OID};
use crate::game::actors::index::{GameIndex, ModelKey};
use crate::game::actors::viewer::CamView;
use crate::game::actors::{receive_models, spawn_instance, Models};
use crate::shell::Screen;

/// Vertical field of view of the preview camera.
const FOV: f32 = 30.0;

type Built = Result<(GameIndex, Arc<dyn FileReader>, Vec<String>), String>;

/// The preview's camera.
#[derive(Component)]
pub struct Cam;

/// The interface's camera.
#[derive(Component)]
pub struct UiCam;

/// The middle column: the camera's viewport follows its rectangle.
#[derive(Component)]
pub struct Area;

/// Where the character stands.
#[derive(Component)]
struct Stand;

#[derive(Resource, Default)]
pub struct Pv {
    job: Option<Arc<Mutex<Option<Built>>>>,
    /// the version of the appearance the last build was started for
    built: u64,
    waiting_model: bool,
    started: f64,
    files_done: f64,
    instance: Option<Entity>,
    view: Option<CamView>,
    /// seconds the last update took: (files resolved, model read, whole)
    pub last: Option<(f64, f64, f64)>,
    /// the last build failed
    pub failed: bool,
    /// a build is running
    pub busy: bool,
}

impl Pv {
    /// The character of appearance version `rev` is on the screen (or its build failed): nothing is running.
    pub fn settled(&self, rev: u64) -> bool {
        self.built == rev && self.job.is_none() && !self.waiting_model
    }

    /// Turns the camera (degrees) and moves it in or out (a factor on the distance); a capture aid.
    pub fn nudge(&mut self, bearing_deg: f32, zoom: f32) {
        if let Some(v) = self.view.as_mut() {
            v.bearing += bearing_deg.to_radians();
            v.dist = (v.dist * zoom).clamp(0.3, 60.0);
        }
    }
}

pub fn install(app: &mut App) {
    use crate::shell::CreatorEnter;
    let on = |s: Res<Screen>| *s == Screen::Creator;
    app.add_systems(CreatorEnter, setup).add_systems(
        Update,
        (drive, receive_models, attach, viewer_animate, orbit, viewport).chain().run_if(on),
    );
}

fn setup(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>) {
    commands.spawn((
        Camera3d::default(),
        Camera { order: 0, ..default() },
        Projection::Perspective(PerspectiveProjection { fov: FOV.to_radians(), ..default() }),
        CamView { look: Vec3::new(0.0, 0.9, 0.0), bearing: 0.0, pitch: 0.12, dist: 5.0 }.transform(),
        Cam,
    ));
    // the interface is drawn over it
    commands.spawn((Camera2d, Camera { order: 1, clear_color: ClearColorConfig::None, ..default() }, bevy::ui::IsDefaultUiCamera, UiCam));
    // a low round stage and the light of the model viewer's ground (the models light themselves from `ModelLighting`)
    commands.spawn((
        Mesh3d(meshes.add(Cylinder::new(1.1, 0.04))),
        MeshMaterial3d(mats.add(StandardMaterial { base_color: Color::srgb(0.22, 0.22, 0.24), perceptual_roughness: 1.0, ..default() })),
        Transform::from_xyz(0.0, -0.02, 0.0),
    ));
    let d = xivsim_render::model::ModelLighting::default().sun_dir;
    commands.spawn((DirectionalLight { illuminance: 6000.0, shadow_maps_enabled: false, ..default() }, Transform::default().looking_to(-d, Vec3::Y)));
    // the character faces the camera (south): the model's forward is turned to the root's -Z by `spawn_instance`
    commands.spawn((Transform::from_rotation(Quat::from_rotation_y(std::f32::consts::PI)), Visibility::default(), Stand));
}

/// Starts a build when the appearance changed and none runs; hands the result to the models.
#[allow(clippy::too_many_arguments)]
fn drive(
    mut cr: ResMut<Cr>,
    mut pv: ResMut<Pv>,
    mut models: ResMut<Models>,
    packs: Res<crate::ui::home::Packs>,
    real: Res<Time<Real>>,
) {
    let now = real.elapsed_secs_f64();
    if cr.stage != Stage::Ready {
        return;
    }
    // a build came back
    let done = pv.job.as_ref().and_then(|j| j.lock().unwrap_or_else(|e| e.into_inner()).take());
    if let Some(r) = done {
        pv.job = None;
        match r {
            Ok((index, reader, notes)) => {
                for n in &notes {
                    info!("XIVSIM_CREATOR preview note {n}");
                }
                let Some(pack) = packs.list.first().map(|p| p.1.clone()) else {
                    warn!("XIVSIM_CREATOR preview: no pack installed (the models' loader needs one to be asked)");
                    pv.busy = false;
                    pv.failed = true;
                    return;
                };
                // a new set of models: nothing of the last build can reach this one
                *models = Models::default();
                models.set_local(reader, index);
                models.request(&pack, &ModelKey::Npc(CHARA_OID), now);
                pv.files_done = now - pv.started;
                pv.waiting_model = true;
            }
            Err(e) => {
                warn!("XIVSIM_CREATOR preview: {e}");
                pv.busy = false;
                pv.failed = true;
            }
        }
        return;
    }
    if pv.job.is_some() || pv.waiting_model || cr.sel.is_none() || pv.built == cr.rev {
        return;
    }
    let Some(dir) = cr.dir.clone() else { return };
    pv.built = cr.rev;
    pv.started = now;
    pv.busy = true;
    pv.failed = false;
    let a: Appearance = cr.work.clone();
    let slot: Arc<Mutex<Option<Built>>> = Arc::default();
    let out = slot.clone();
    let r = std::thread::Builder::new().name("creator-preview".into()).spawn(move || {
        let r = build(dir, &a);
        *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
    });
    match r {
        Ok(_) => pv.job = Some(slot),
        Err(e) => {
            warn!("XIVSIM_CREATOR preview thread: {e}");
            pv.busy = false;
        }
    }
    let _ = &mut cr;
}

fn build(dir: Arc<GameDir>, a: &Appearance) -> Built {
    chara::load_appearance_in(dir, a)
}

/// The new character is read: it replaces the old one.
#[allow(clippy::too_many_arguments)]
fn attach(mut commands: Commands, models: Res<Models>, mut pv: ResMut<Pv>, stand: Query<Entity, With<Stand>>, real: Res<Time<Real>>) {
    if !pv.waiting_model {
        return;
    }
    let key = ModelKey::Npc(CHARA_OID);
    if models.failed(&key) {
        pv.waiting_model = false;
        pv.busy = false;
        pv.failed = true;
        return;
    }
    let Some(a) = models.ready(&key) else { return };
    let Ok(root) = stand.single() else { return };
    let id = spawn_instance(&mut commands, Some(root), a);
    commands.entity(id).insert((ViewerAnim(key), JointPose::default()));
    if let Some(old) = pv.instance.replace(id) {
        commands.entity(old).despawn();
    }
    // the first character frames the camera: the model's height sets the distance
    if pv.view.is_none() {
        let h = a.bounds.map(|(lo, hi)| (hi.y - lo.y) * a.scale).unwrap_or(1.7).max(0.5);
        let dist = h * 0.5 / (FOV.to_radians() * 0.5).tan() * 1.45 + 0.4;
        pv.view = Some(CamView { look: Vec3::new(0.0, h * 0.5, 0.0), bearing: 0.0, pitch: 0.1, dist });
    }
    let total = real.elapsed_secs_f64() - pv.started;
    pv.last = Some((pv.files_done, total - pv.files_done, total));
    info!("XIVSIM_CREATOR preview updated: files resolved {:.0} ms, model read and built {:.0} ms, total {:.0} ms", pv.files_done * 1e3, (total - pv.files_done) * 1e3, total * 1e3);
    pv.waiting_model = false;
    pv.busy = false;
}

/// Left drag turns the character, the wheel moves the camera in and out (over the preview, not over the panels).
fn orbit(
    mut pv: ResMut<Pv>,
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<bevy::input::mouse::AccumulatedMouseMotion>,
    scroll: Res<bevy::input::mouse::AccumulatedMouseScroll>,
    pointer: Res<crate::ui::kit::input::Pointer>,
    mut cam: Query<&mut Transform, With<Cam>>,
) {
    let Some(mut v) = pv.view else { return };
    let before = v;
    if !pointer.over_ui {
        if buttons.pressed(MouseButton::Left) {
            v.bearing += motion.delta.x * 0.006;
            v.pitch = (v.pitch + motion.delta.y * 0.006).clamp(-0.6, 1.2);
        }
        if scroll.delta.y != 0.0 {
            let step = if scroll.unit == bevy::input::mouse::MouseScrollUnit::Line { 0.1 } else { 0.01 };
            v.dist = (v.dist * (1.0 - scroll.delta.y * step).clamp(0.5, 2.0)).clamp(0.5, 30.0);
        }
    }
    let moved = v.bearing != before.bearing || v.pitch != before.pitch || v.dist != before.dist;
    if moved {
        pv.view = Some(v);
    }
    if let (true, Ok(mut t)) = (moved || pv.is_changed(), cam.single_mut()) {
        *t = v.transform();
    }
}

/// The camera draws in the middle column's rectangle.
fn viewport(
    mut cams: ParamSet<(Query<&mut Camera, With<Cam>>, Query<&mut Camera, With<UiCam>>)>,
    area: Query<(&ComputedNode, &UiGlobalTransform), With<Area>>,
    window: Query<&Window, With<PrimaryWindow>>,
) {
    // no middle column (the folder step): no 3D, the interface's camera clears the screen itself
    let shown = area.single().is_ok();
    if let Ok(mut ui) = cams.p1().single_mut() {
        let none = matches!(ui.clear_color, ClearColorConfig::None);
        if shown != none {
            ui.clear_color = if shown { ClearColorConfig::None } else { ClearColorConfig::Default };
        }
    }
    let mut p0 = cams.p0();
    let Ok(mut cam) = p0.single_mut() else { return };
    let (Ok((node, gt)), Ok(w)) = (area.single(), window.single()) else {
        cam.is_active = false;
        return;
    };
    cam.is_active = true;
    let size = node.size();
    if size.x < 8.0 || size.y < 8.0 {
        return;
    }
    let (ww, wh) = (w.physical_width() as f32, w.physical_height() as f32);
    let pos = (gt.translation - size * 0.5).max(Vec2::ZERO).min(Vec2::new(ww - 8.0, wh - 8.0));
    let sz = size.min(Vec2::new(ww, wh) - pos).max(Vec2::splat(8.0));
    let want = bevy::camera::Viewport { physical_position: pos.as_uvec2(), physical_size: sz.as_uvec2(), ..default() };
    let same = cam.viewport.as_ref().is_some_and(|v| v.physical_position == want.physical_position && v.physical_size == want.physical_size);
    if !same {
        cam.viewport = Some(want);
    }
}
