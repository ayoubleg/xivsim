//! Standalone canvas in the web creator's preview iframe.

use std::cell::RefCell;
use std::sync::Arc;

use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::input::touch::{TouchInput, TouchPhase};
use bevy::prelude::*;
use bevy::window::{PrimaryWindow, WindowResolution};
use serde::Deserialize;
use wasm_bindgen::prelude::*;
use xivsim_render::model::load::{AnimSpec, FileReader};
use xivsim_render::model::JointPose;
use xivsim_render::progress::{LoadProgress, LoadSnapshot};

use super::actors::animate::{viewer_animate, ViewerAnim, ViewerClip};
use super::actors::chara::CHARA_OID;
use super::actors::index::{GameIndex, ModelKey};
use super::actors::reader::PackReader;
use super::actors::{receive_models, spawn_instance, ActorsPluginViewer, ModelState, Models};
use super::preview_camera::{Rig, FOV, NEAR};
use super::studio::{self, Backdrop, Studio};

#[derive(Deserialize)]
struct Settings {
    index: Option<String>,
    scene: u8,
    night: bool,
    dynamic: bool,
    #[serde(default, rename = "staticPose")]
    static_pose: u8,
    revision: u32,
}

#[derive(Default)]
struct Updates {
    revision: Option<u32>,
    pending: Option<Settings>,
}

thread_local! {
    static UPDATES: RefCell<Updates> = RefCell::new(Updates::default());
}

pub fn requested() -> bool {
    web_sys::window()
        .and_then(|window| js_sys::Reflect::get(window.as_ref(), &"xivCreatorPreview".into()).ok())
        .is_some_and(|value| value.as_bool() == Some(true))
}

#[wasm_bindgen]
pub fn web_preview_set(input: &str) -> Result<(), JsValue> {
    let mut settings: Settings = serde_json::from_str(input).map_err(|error| JsValue::from_str(&error.to_string()))?;
    if !(1..=5).contains(&settings.scene) {
        return Err(JsValue::from_str("The preview scene must be between 1 and 5"));
    }
    if usize::from(settings.static_pose) > studio::motion::STATIC_POSES.len() {
        return Err(JsValue::from_str("The static pose must be between 0 and 6"));
    }
    UPDATES.with_borrow_mut(|updates| {
        if updates.revision.is_some_and(|revision| settings.revision <= revision) {
            return;
        }
        updates.revision = Some(settings.revision);
        // A scene-only message may arrive before the previous appearance reaches Bevy.
        if settings.index.is_none() {
            settings.index = updates.pending.take().and_then(|pending| pending.index);
        }
        updates.pending = Some(settings);
    });
    Ok(())
}

fn progress_value(progress: Option<LoadSnapshot>) -> JsValue {
    let Some(progress) = progress else { return JsValue::NULL };
    let value = js_sys::Object::new();
    for (name, field) in [
        ("step", JsValue::from_str(progress.step.key())),
        ("done", JsValue::from_f64(progress.done as f64)),
        ("total", JsValue::from_f64(progress.total as f64)),
    ] {
        let _ = js_sys::Reflect::set(value.as_ref(), &name.into(), &field);
    }
    value.into()
}

fn status(revision: u32, model: &str, detail: &str, decor: &str, model_progress: Option<LoadSnapshot>, decor_progress: Option<LoadSnapshot>) {
    let Some(window) = web_sys::window() else { return };
    let Ok(callback) = js_sys::Reflect::get(window.as_ref(), &"xivPreviewStatus".into()) else {
        return;
    };
    if let Ok(callback) = callback.dyn_into::<js_sys::Function>() {
        let args = js_sys::Array::new();
        for arg in [model.into(), detail.into(), decor.into(), revision.into(), progress_value(model_progress), progress_value(decor_progress)] {
            args.push(&arg);
        }
        let _ = callback.apply(window.as_ref(), &args);
    }
}

#[derive(Clone)]
struct Look {
    text: Arc<str>,
    key: ModelKey,
}

struct Build {
    look: Look,
    index: GameIndex,
    anim: Option<AnimSpec>,
}

struct Placed {
    look: Look,
    root: Entity,
}

#[derive(Resource, Default)]
struct Preview {
    revision: Option<u32>,
    wanted: Option<Look>,
    building: Option<Build>,
    shown: Option<Placed>,
    error: Option<String>,
}

impl Preview {
    fn is_shown(&self, look: &Look) -> bool {
        self.shown.as_ref().is_some_and(|shown| shown.look.text == look.text)
    }
}

#[derive(Resource)]
struct Orbit(Rig);

#[derive(Resource)]
struct LocalFiles(Arc<dyn FileReader>);

pub fn run() {
    // The model decoder gives the browser a turn after each 8 ms slice.
    let _ = xivsim_render::model::load::YIELD.set(|| Box::pin(super::webio::sleep_ms(0)));
    let mut app = App::new();
    app.add_plugins(DefaultPlugins.set(WindowPlugin {
        primary_window: Some(Window {
            title: "xivsim preview".into(),
            resolution: WindowResolution::new(960, 720).with_scale_factor_override(1.0),
            canvas: Some("#xivsim".into()),
            fit_canvas_to_parent: true,
            ..default()
        }),
        ..default()
    }))
    .add_plugins((ActorsPluginViewer, xivsim_render::bg::BgPlugin, xivsim_render::GamePostPlugin))
    .insert_resource(xivsim_render::model::CharacterLight(crate::ui::settings::load().gfx_character_light))
    .insert_resource(ClearColor(Color::BLACK))
    .insert_resource(Orbit(Rig::new(1.7)))
    .insert_resource(LocalFiles(Arc::new(PackReader { roots: Vec::new() })))
    .init_resource::<Preview>()
    .init_resource::<ViewerClip>()
    .add_systems(Startup, setup)
    .add_systems(PreUpdate, update_preview)
    .add_systems(Update, (receive_models, place, viewer_animate, orbit, report).chain());
    studio::install_web(&mut app);
    app.run();
}

fn setup(mut commands: Commands, orbit: Res<Orbit>) {
    commands.spawn((
        studio::camera_bundle(),
        Projection::Perspective(PerspectiveProjection {
            fov: FOV.to_radians(),
            near: NEAR,
            ..default()
        }),
        orbit.0.view.transform(),
    ));
}

fn update_preview(
    mut preview: ResMut<Preview>,
    mut studio: ResMut<Studio>,
    mut models: ResMut<Models>,
    files: Res<LocalFiles>,
    real: Res<Time<Real>>,
) {
    if let Some(settings) = UPDATES.with_borrow_mut(|updates| updates.pending.take()) {
        preview.revision = Some(settings.revision);
        let next = Studio {
            scene: settings.scene,
            night: settings.night,
            dynamic: settings.dynamic,
            static_pose: settings.static_pose,
        };
        if *studio != next {
            *studio = next;
        }
        if let Some(text) = settings.index {
            if preview.wanted.as_ref().is_none_or(|look| look.text.as_ref() != text.as_str()) {
                preview.wanted = Some(Look {
                    text: text.into(),
                    key: ModelKey::Npc(settings.revision),
                });
                preview.error = None;
            }
        }
    }
    if preview.building.is_some() || preview.error.is_some() {
        return;
    }
    let Some(look) = preview.wanted.as_ref().filter(|look| !preview.is_shown(look)).cloned() else {
        return;
    };
    let result = toml::from_str(look.text.as_ref())
        .map(GameIndex::from_root)
        .map_err(|error| error.to_string())
        .and_then(|index| {
            models.load_progress = Some(LoadProgress::default());
            let anim = models.request_local(files.0.clone(), &index, &look.key, real.elapsed_secs_f64())?;
            Ok(Build { look, index, anim })
        });
    match result {
        Ok(build) => preview.building = Some(build),
        Err(error) => preview.error = Some(error),
    }
}

fn place(mut commands: Commands, mut preview: ResMut<Preview>, mut models: ResMut<Models>, files: Res<LocalFiles>, mut orbit: ResMut<Orbit>) {
    let Some(build) = &preview.building else { return };
    if matches!(models.states.get(&build.look.key), Some(ModelState::Loading) | None) {
        return;
    }
    let Some(build) = preview.building.take() else { return };
    if preview.wanted.as_ref().is_none_or(|wanted| wanted.text != build.look.text) {
        models.states.remove(&build.look.key);
        return;
    }
    match models.states.get(&build.look.key) {
        Some(ModelState::Failed(error)) => {
            preview.error = Some(error.clone());
            models.states.remove(&build.look.key);
        }
        Some(ModelState::Ready(assets)) => {
            let root = commands
                .spawn((
                    Transform::from_rotation(Quat::from_rotation_y(std::f32::consts::PI)),
                    Visibility::default(),
                    studio::Stand,
                ))
                .id();
            let instance = spawn_instance(&mut commands, Some(root), assets);
            commands
                .entity(instance)
                .insert((ViewerAnim(build.look.key.clone()), JointPose::default()));
            let height = assets.bounds.map_or(1.7, |(lo, hi)| (hi.y - lo.y) * assets.scale);
            // In-flight animation reads own the previous inbox and can finish without touching this character.
            models.anims = Default::default();
            models
                .anims
                .set_motion_attach(&build.index.motion_attach("battle"), &build.index.motion_attach("normal"));
            models
                .anims
                .start(files.0.clone(), &build.look.key, build.anim, build.index.eid(&ModelKey::Npc(CHARA_OID)));
            if let Some(old) = preview.shown.replace(Placed { look: build.look, root }) {
                commands.entity(old.root).despawn();
                models.states.remove(&old.look.key);
                orbit.0.rescale(height);
            } else {
                orbit.0 = Rig::new(height);
            }
        }
        _ => return,
    }
}

struct Report {
    revision: u32,
    model: &'static str,
    detail: String,
    decor: &'static str,
    model_progress: Option<LoadSnapshot>,
    decor_progress: Option<LoadSnapshot>,
    sent_at: f64,
}

fn report(
    preview: Res<Preview>,
    models: Res<Models>,
    studio: Res<Studio>,
    backdrop: Res<Backdrop>,
    real: Res<Time<Real>>,
    mut sent: Local<Option<Report>>,
) {
    let Some(revision) = preview.revision else { return };
    let (model, detail) = if let Some(error) = preview.error.as_deref() {
        ("error", error)
    } else if preview.wanted.as_ref().is_none_or(|look| preview.is_shown(look)) {
        ("ready", "")
    } else {
        ("loading", "")
    };
    let decor = if backdrop.failed(*studio) {
        "error"
    } else if backdrop.settled(*studio) {
        "ready"
    } else {
        "loading"
    };
    let current_build = preview.building.as_ref().is_some_and(|build| {
        preview.wanted.as_ref().is_some_and(|wanted| wanted.text == build.look.text)
    });
    let model_progress = if model == "loading" && current_build {
        models.load_progress.as_ref().map(LoadProgress::snapshot)
    } else {
        None
    };
    let decor_progress = if decor == "loading" { backdrop.progress(&studio) } else { None };
    let now = real.elapsed_secs_f64();
    if let Some(last) = sent.as_ref() {
        let same_status = (last.revision, last.model, last.detail.as_str(), last.decor) == (revision, model, detail, decor);
        let same_progress = (last.model_progress, last.decor_progress) == (model_progress, decor_progress);
        // State and revision changes are immediate. Progress alone is capped at ten reports per second.
        if same_status && (same_progress || now - last.sent_at < 0.1) {
            return;
        }
    }
    status(revision, model, detail, decor, model_progress, decor_progress);
    *sent = Some(Report {
        revision,
        model,
        detail: detail.to_owned(),
        decor,
        model_progress,
        decor_progress,
        sent_at: now,
    });
}

fn orbit(
    mut orbit: ResMut<Orbit>,
    mut room: ResMut<Backdrop>,
    studio: Res<studio::motion::Motion>,
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    touches: Res<Touches>,
    mut touch_events: MessageReader<TouchInput>,
    window: Single<&Window, With<PrimaryWindow>>,
    mut camera: Single<&mut Transform, With<Camera3d>>,
) {
    let mut rig = orbit.0;
    let before = rig.view;
    let targets_changed = rig.use_targets(studio.camera_targets);
    let height = window.height();
    if motion.delta != Vec2::ZERO {
        if buttons.pressed(MouseButton::Left) {
            rig.turn(motion.delta.x * 0.006, motion.delta.y * 0.006);
        }
        if buttons.pressed(MouseButton::Right) {
            room.rotation += motion.delta.x * 0.006;
        }
        if buttons.pressed(MouseButton::Middle) || buttons.pressed(MouseButton::Right) {
            rig.drag(motion.delta.y, height);
        }
    }
    if scroll.delta.y != 0.0 {
        let step = if scroll.unit == MouseScrollUnit::Line { 0.1 } else { 0.01 };
        rig.zoom((1.0 - scroll.delta.y * step).clamp(0.5, 2.0));
    }
    // Touches retains the last delta until a new event arrives.
    let touch_moved = touch_events.read().fold(false, |moved, event| moved || event.phase == TouchPhase::Moved);
    if touch_moved && touches.iter_just_pressed().next().is_none() {
        let mut active = touches.iter();
        match (active.next(), active.next(), active.next()) {
            (Some(finger), None, None) => rig.turn(finger.delta().x * 0.006, finger.delta().y * 0.006),
            (Some(a), Some(b), None) => {
                rig.drag((a.delta().y + b.delta().y) * 0.5, height);
                let old = a.previous_position().distance(b.previous_position());
                let new = a.position().distance(b.position());
                if old > 1.0 && new > 1.0 {
                    rig.zoom((old / new).clamp(0.5, 2.0));
                }
            }
            _ => {}
        }
    }
    if keys.just_pressed(KeyCode::Home) {
        rig.reset();
        room.rotation = 0.;
    }
    let view = rig.view;
    if targets_changed || view.look != before.look || view.bearing != before.bearing || view.pitch != before.pitch || view.dist != before.dist {
        orbit.0 = rig;
    }
    if orbit.is_changed() || room.is_changed() {
        camera.set_if_neq(room.camera(orbit.0.view));
    }
}
