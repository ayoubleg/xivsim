//! The 3D preview of the edited appearance. The character is the one the model viewer and the fight draw (same assembler, same
//! `Models` loader, same joint driving); the camera is the viewer's orbit camera (`viewer::CamView`) under the entire creator UI.
//!
//! A change is never waited for on the frame: the character's files are resolved on a worker thread (`chara::load_appearance_in`),
//! then the models' own tasks read and decode them, then the new instance replaces the old one in one frame. While that runs the old
//! character stays and keeps moving; changes that arrive meanwhile are folded into the next build. The times of each step are logged
//! (`XIVSIM_CREATOR preview ...`) and shown on the screen.

use std::sync::Arc;
use std::thread::JoinHandle;

use bevy::prelude::*;
use xivsim_render::model::load::FileReader;
use xivsim_render::model::{recolor_model, JointPose, ModelJoints, XivMaterial};
use xivsim_render::progress::LoadProgress;
use xivsim_xivformats::appearance::Appearance;

use super::camera::{Rig, FOV, NEAR};
use super::{Cr, Stage};
use crate::game::actors::animate::{viewer_animate, ViewerAnim};
use crate::game::actors::chara::{self, patchable, shown_of, GameDir, Shown, CHARA_OID};
use crate::game::actors::index::{GameIndex, ModelKey, Spec};
use crate::game::actors::viewer::CamView;
use crate::game::actors::{receive_models, spawn_instance, ModelState, Models};
use crate::shell::Screen;

type Built = Result<(GameIndex, Arc<dyn FileReader>, Vec<String>), String>;

/// A converted skin checked on a worker (the folder, and everything the fight checks before it mounts one).
type SkinBuilt = Result<(std::path::PathBuf, crate::game::skinshare::folder::Checked), String>;

/// The preview's camera.
#[derive(Component)]
pub struct Cam;

/// The interface's camera.
#[derive(Component)]
pub struct UiCam;

use crate::game::studio::{Stand, Backdrop};

#[derive(Resource, Default)]
pub struct Pv {
    job: Option<JoinHandle<Built>>,
    /// The converted skin is checked on a worker before mounting its model.
    skin_job: Option<JoinHandle<SkinBuilt>>,
    /// The version of the appearance the last build was started for.
    built: u64,
    waiting_model: Option<ModelKey>,
    /// Retain the displayed model's state until its replacement attaches, so an abandoned build can restore it.
    previous_models: Option<Models>,
    pub(super) progress: LoadProgress,
    started: f64,
    files_done: f64,
    instance: Option<Entity>,
    rig: Option<Rig>,
    /// Optional fixed view in the studio level's coordinate system, for scripted captures.
    pub(super) scene_view: Option<Transform>,
    /// seconds the last update took: (files resolved, model read, whole)
    pub last: Option<(f64, f64, f64)>,
    /// the last build failed
    pub failed: bool,
    /// a build is running
    pub busy: bool,
    /// the bytes of the game files read by the earlier builds
    pub cache: chara::FileCache,
    cache_dir: Option<Arc<GameDir>>,
    /// the last version of the appearance seen, and when it appeared (real seconds)
    seen: u64,
    seen_at: f64,
    /// longest frame (seconds) since the running build started
    longest: f64,
    watch_until: f64,
    report: bool,
    /// for each slot code of the worn pieces (`chara::dyeable_slots`): the piece takes a dye
    pub dyeable: std::collections::BTreeMap<String, bool>,
    next_dyeable: Option<std::collections::BTreeMap<String, bool>>,
    /// what the character on the screen was built from, and what the next one will be once it is shown
    shown: Option<Shown>,
    next_shown: Option<Shown>,
    /// which character the camera was framed for, and which one the running build is for: the camera is framed again only when they differ
    /// (another appearance, race, clan or gender), never for a setting
    framed: Option<FrameKey>,
    next_framed: Option<FrameKey>,
}

/// What makes a character "another one" for the camera: the selected appearance and its race, clan and gender.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FrameKey {
    sel: Option<String>,
    body: (u8, u8, u8),
}

impl FrameKey {
    fn of(sel: &Option<String>, a: &Appearance) -> FrameKey {
        FrameKey { sel: sel.clone(), body: (a.customize.race, a.customize.tribe, a.customize.gender) }
    }
}


/// Seconds a change waits for the next one before a build starts (the first character is built at once).
const SETTLE: f64 = 0.08;

impl Pv {
    /// The character of appearance version `rev` is on the screen (or its build failed): nothing is running.
    pub fn settled(&self, rev: u64) -> bool {
        self.built == rev && self.job.is_none() && self.skin_job.is_none() && self.waiting_model.is_none()
    }

    pub(super) fn has_instance(&self) -> bool {
        self.instance.is_some()
    }

    fn fail(&mut self) {
        self.busy = false;
        self.failed = true;
    }

    fn replace_models(&mut self, models: &mut Models) {
        let previous = std::mem::take(models);
        self.previous_models = self.has_instance().then_some(previous);
    }

    fn cancel_model(&mut self, models: &mut Models) {
        *models = self.previous_models.take().unwrap_or_default();
        self.waiting_model = None;
        self.next_shown = None;
        self.next_dyeable = None;
        self.busy = false;
    }

    fn publish_dyeable(&mut self, cr: &mut Cr) {
        if let Some(dyeable) = self.next_dyeable.take().filter(|d| *d != self.dyeable) {
            info!("XIVSIM_CREATOR dye tables by slot code: {dyeable:?}");
            self.dyeable = dyeable;
            cr.resync = true;
        }
    }

    /// Turns the camera (degrees) and moves it in or out (a factor on the distance); a capture aid.
    pub fn nudge(&mut self, bearing_deg: f32, pitch_deg: f32, zoom: f32) {
        if let Some(r) = self.rig.as_mut() {
            r.turn(bearing_deg.to_radians(), pitch_deg.to_radians());
            r.zoom(zoom);
        }
    }

    pub fn has_camera(&self) -> bool {
        self.rig.is_some()
    }

    /// Aims at a height of the body, 0 (ground) to 1 (top of the model); a capture aid.
    pub fn aim(&mut self, fraction: f32) {
        if let Some(r) = self.rig.as_mut() {
            r.set_aim(fraction);
        }
    }
}

pub fn install(app: &mut App) {
    use crate::shell::CreatorEnter;
    crate::game::studio::install(app);
    let on = |s: Res<Screen>| *s == Screen::Creator;
    app.add_systems(CreatorEnter, setup).add_systems(
        Update,
        (drive, receive_models, attach, viewer_animate, orbit, preview_visibility).chain().run_if(on),
    );
}

fn setup(mut commands: Commands) {
    commands.spawn((
        crate::game::studio::camera_bundle(),
        Camera { order: -1, is_active: false, clear_color: ClearColorConfig::Custom(Color::BLACK), ..default() },
        Projection::Perspective(PerspectiveProjection { fov: FOV.to_radians(), near: NEAR, ..default() }),
        CamView { look: Vec3::new(0.0, 0.9, 0.0), bearing: 0.0, pitch: 0.12, dist: 5.0 }.transform(),
        Cam,
    ));
    // The HDR scene and the SDR UI have separate intermediate textures. Loading the
    // old UI texture can cover the scene with the home screen until a window resize.
    // Clear that layer to transparent before Bevy composites it over the scene.
    commands.spawn((
        Camera2d,
        Camera { order: 1, clear_color: ClearColorConfig::Custom(Color::NONE), ..default() },
        bevy::ui::IsDefaultUiCamera,
        UiCam,
    ));
    // the character faces the camera (south): the model's forward is turned to the root's -Z by `spawn_instance`
    commands.spawn((Transform::from_rotation(Quat::from_rotation_y(std::f32::consts::PI)), Visibility::default(), Stand));
}

/// Join only a completed worker. A panic is reported as a failed load.
fn completed<T>(job: &mut Option<JoinHandle<Result<T, String>>>) -> Option<Result<T, String>> {
    if !job.as_ref().is_some_and(|job| job.is_finished()) {
        return None;
    }
    Some(job.take()?.join().unwrap_or_else(|_| Err("preview worker panicked".into())))
}

/// Start a build when the appearance changed and hand its result to the model loader.
#[allow(clippy::too_many_arguments)]
fn drive(
    mut cr: ResMut<Cr>,
    mut pv: ResMut<Pv>,
    mut models: ResMut<Models>,
    packs: Res<crate::ui::home::Packs>,
    real: Res<Time<Real>>,
    mut mats: ResMut<Assets<XivMaterial>>,
    mut figures: Query<(&mut Transform, &mut ModelJoints)>,
) {
    let now = real.elapsed_secs_f64();
    if pv.waiting_model.is_some() && (pv.built != cr.rev || cr.sel.is_none() || cr.stage != Stage::Ready) {
        pv.cancel_model(&mut models);
    }
    if cr.stage != Stage::Ready {
        return;
    }
    if pv.seen != cr.rev {
        pv.seen = cr.rev;
        pv.seen_at = now;
        pv.failed = false;
    }
    // the longest frame while a change is being built (logged with the build's times: the goal is none over 33 ms)
    // (it goes on for half a second after the new character is on the screen: the frame that draws it for the first time counts)
    if pv.busy || now < pv.watch_until {
        pv.longest = pv.longest.max(real.delta_secs_f64());
    } else if pv.report {
        pv.report = false;
        info!("XIVSIM_CREATOR change frames: longest {:.0} ms from the start of the build to half a second after it appeared", pv.longest * 1e3);
    }
    // a build came back
    if let Some(r) = completed(&mut pv.job) {
        if pv.built != cr.rev || cr.sel.is_none() {
            pv.busy = false;
            return;
        }
        match r {
            Ok((index, reader, notes)) => {
                for n in &notes {
                    info!("XIVSIM_CREATOR preview note {n}");
                }
                let Some(pack) = packs.list.first().map(|p| p.1.clone()) else {
                    warn!("XIVSIM_CREATOR preview: no pack installed (the models' loader needs one to be asked)");
                    pv.fail();
                    return;
                };
                pv.files_done = now - pv.started;
                let key = ModelKey::Npc(CHARA_OID);
                let mut dyeable = None;
                let made = cr.dir.as_ref().and_then(|d| match index.spec(&pack, &key) {
                    Ok(Spec::Monster(m)) => {
                        dyeable = Some(chara::dyeable_slots(&m, d, &pv.cache));
                        Some(shown_of(m, d, &pv.cache))
                    }
                    _ => None,
                });
                pv.next_dyeable = dyeable;
                // the same character but for its colours, its scale and its bone tweaks: those values are written into the model on the
                // screen, nothing is read, decoded or built again
                if let (Some((spec, new)), Some(old), Some(inst)) = (&made, &pv.shown, pv.instance) {
                    if patchable(old, new) && models.ready(&key).is_some() {
                        if let Some(ModelState::Ready(a)) = models.states.get_mut(&key) {
                            let written = new.colors.as_ref().map_or(0, |c| recolor_model(&mut mats, a, &c.1));
                            a.scale = spec.scale;
                            a.retweak(&spec.joint_tweaks);
                            if let Ok((mut t, mut joints)) = figures.get_mut(inst) {
                                t.scale = Vec3::splat(a.scale);
                                joints.tweaks = a.tweaks.clone();
                            }
                            let a = a.clone();
                            reframe(&mut pv, &a);
                            pv.next_shown = made.map(|m| m.1);
                            pv.shown = pv.next_shown.take();
                            pv.publish_dyeable(&mut cr);
                            let total = real.elapsed_secs_f64() - pv.started;
                            pv.last = Some((pv.files_done, total - pv.files_done, total));
                            info!("XIVSIM_CREATOR preview patched: files resolved {:.0} ms, {written} materials recoloured, scale and bone tweaks written, nothing built, total {:.0} ms", pv.files_done * 1e3, total * 1e3);
                            pv.watch_until = real.elapsed_secs_f64() + 0.5;
                            pv.report = true;
                            pv.busy = false;
                            return;
                        }
                    }
                }
                pv.next_shown = made.map(|m| m.1);
                pv.replace_models(&mut models);
                models.set_local(reader, index);
                models.load_progress = Some(pv.progress.clone());
                models.request(&pack, &key, now);
                pv.waiting_model = Some(key);
            }
            Err(e) => {
                warn!("XIVSIM_CREATOR preview: {e}");
                pv.fail();
            }
        }
        return;
    }
    // a converted skin's files were checked: it is mounted and read exactly as the fight does (`Models::set_local_skin`, then the request
    // of its key; the pack gives the skeleton, the clips and the attach tables)
    if let Some(r) = completed(&mut pv.skin_job) {
        if pv.built != cr.rev || cr.sel.is_none() {
            pv.busy = false;
            return;
        }
        let pack = packs.list.first().map(|p| (p.0.clone(), p.1.clone()));
        match (r, pack) {
            (Ok((folder, c)), Some((pack_dir, pack))) => {
                pv.files_done = now - pv.started;
                pv.next_shown = None;
                pv.next_dyeable = Some(Default::default());
                pv.replace_models(&mut models);
                models.init(&pack, &pack_dir);
                let class = crate::game::skinshare::folder::class_of(&cr.work, None);
                models.set_local_skin(folder, c.src, c.table, class);
                let key = ModelKey::Player(crate::game::actors::converted::LOCAL_KEY.to_string());
                models.load_progress = Some(pv.progress.clone());
                models.request(&pack, &key, now);
                pv.waiting_model = Some(key);
            }
            (Ok(_), None) => {
                warn!("XIVSIM_CREATOR preview: no pack installed (a converted skin takes its skeleton and clips from the pack)");
                pv.fail();
            }
            (Err(e), _) => {
                warn!("XIVSIM_CREATOR preview of the converted skin: {e}");
                pv.fail();
            }
        }
        return;
    }
    if pv.job.is_some() || pv.skin_job.is_some() || pv.waiting_model.is_some() || cr.sel.is_none() || pv.built == cr.rev {
        return;
    }
    // Coalesce slider and wheel changes into the final appearance after the debounce.
    if now - pv.seen_at < SETTLE && pv.last.is_some() {
        return;
    }
    pv.built = cr.rev;
    pv.started = now;
    pv.longest = 0.0;
    pv.busy = true;
    pv.failed = false;
    pv.progress = LoadProgress::default();
    let mut a: Appearance = cr.work.clone();
    if let (Some(outfit), Some(data)) = (cr.outfit, &cr.data) {
        if crate::game::studio::dress(&mut a, outfit, &data.items, cr.show_job_weapon).is_none() {
            warn!("XIVSIM_CREATOR missing local gear for {outfit:?}");
            pv.fail();
            return;
        }
    }
    pv.next_framed = Some(FrameKey::of(&cr.sel, &a));
    // a converted skin: its folder is checked on a worker, like the fight's (`local_look`), not assembled from the game's files
    if crate::game::skinshare::folder::is_locked(&a) {
        let folder = crate::game::skinshare::folder::skin_dir_of(&a).filter(|d| d.is_dir());
        let Some(folder) = folder else {
            warn!("XIVSIM_CREATOR preview: the files of this converted skin are not in the library");
            pv.fail();
            return;
        };
        let worker = std::thread::Builder::new().name("creator-skin".into()).spawn(move || {
            crate::game::skinshare::folder::check_folder(&folder).map(|c| (folder, c))
        });
        match worker {
            Ok(job) => pv.skin_job = Some(job),
            Err(e) => {
                warn!("XIVSIM_CREATOR skin thread: {e}");
                pv.fail();
            }
        }
        return;
    }
    let Some(dir) = cr.dir.clone() else {
        warn!("XIVSIM_CREATOR preview: game files are unavailable");
        pv.fail();
        return;
    };
    // (another game folder: what was read is no longer valid)
    if pv.cache_dir.as_ref().is_none_or(|d| !Arc::ptr_eq(d, &dir)) {
        pv.cache = chara::FileCache::default();
        pv.cache_dir = Some(dir.clone());
    }
    let cache = pv.cache.clone();
    let Some(data) = cr.data.clone() else {
        warn!("XIVSIM_CREATOR preview: appearance data are unavailable");
        pv.fail();
        return;
    };
    let worker = std::thread::Builder::new().name("creator-preview".into()).spawn(move || build(dir, &a, cache, data));
    match worker {
        Ok(job) => pv.job = Some(job),
        Err(e) => {
            warn!("XIVSIM_CREATOR preview thread: {e}");
            pv.fail();
        }
    }
}

fn build(dir: Arc<GameDir>, a: &Appearance, cache: chara::FileCache, data: Arc<super::Data>) -> Built {
    // the files already read stay in the cache and the creator's tables are the ones the screen parsed: the build asks the archives
    // only for what it did not have
    chara::load_appearance_kept(dir, a, chara::Kept { cache: &cache, creator: &data.creator })
}

/// The first character frames the camera, and so does a character that is another one (another appearance, race, clan or gender: the
/// model's height sets the distance and the range of the aimed point). A setting of the same character (its height slider, a hairstyle)
/// leaves the camera where it is: only the bounds and the framing of a double click follow the new height.
fn reframe(pv: &mut Pv, a: &xivsim_render::model::ModelAssets) {
    let h = a.bounds.map(|(lo, hi)| (hi.y - lo.y) * a.scale).unwrap_or(1.7).max(0.5);
    let same = pv.framed.is_some() && pv.framed == pv.next_framed;
    match pv.rig.as_mut() {
        Some(r) if same => r.rescale(h),
        _ => pv.rig = Some(Rig::new(h)),
    }
    pv.framed = pv.next_framed.clone();
}

/// The new character is read: it replaces the old one.
#[allow(clippy::too_many_arguments)]
fn attach(
    mut commands: Commands,
    mut models: ResMut<Models>,
    mut pv: ResMut<Pv>,
    mut cr: ResMut<Cr>,
    stand: Query<Entity, With<Stand>>,
    real: Res<Time<Real>>,
) {
    let Some(key) = pv.waiting_model.clone() else { return };
    if pv.built != cr.rev || cr.sel.is_none() || cr.stage != Stage::Ready {
        pv.cancel_model(&mut models);
        return;
    }
    if models.failed(&key) || !models.states.contains_key(&key) {
        pv.cancel_model(&mut models);
        pv.fail();
        return;
    }
    let Some(a) = models.ready(&key) else { return };
    let Ok(root) = stand.single() else {
        warn!("XIVSIM_CREATOR preview: character stand is unavailable");
        pv.cancel_model(&mut models);
        pv.fail();
        return;
    };
    let id = spawn_instance(&mut commands, Some(root), a);
    commands.entity(id).insert((ViewerAnim(key), JointPose::default()));
    if let Some(old) = pv.instance.replace(id) {
        commands.entity(old).despawn();
    }
    reframe(&mut pv, a);
    pv.shown = pv.next_shown.take();
    pv.publish_dyeable(&mut cr);
    pv.previous_models = None;
    models.load_progress = None;
    let total = real.elapsed_secs_f64() - pv.started;
    pv.last = Some((pv.files_done, total - pv.files_done, total));
    let (hits, misses) = pv.cache.counts();
    if let Some(dir) = &pv.cache_dir {
        dir.report_texture_cache();
    }
    info!("XIVSIM_CREATOR preview updated: files resolved {:.0} ms, model read and built {:.0} ms, total {:.0} ms (file cache: {hits} served, {misses} read)", pv.files_done * 1e3, (total - pv.files_done) * 1e3, total * 1e3);
    pv.watch_until = real.elapsed_secs_f64() + 0.5;
    pv.report = true;
    pv.waiting_model = None;
    pv.busy = false;
}

/// Over the preview (not over the panels): left drag turns the character, right or middle drag, `PageUp` / `PageDown` and a two-finger
/// drag move the aimed point up and down the body, the wheel and a pinch move the camera toward it, a double click or `Home` frames
/// the whole body again.
#[allow(clippy::too_many_arguments)]
fn orbit(
    mut pv: ResMut<Pv>,
    mut room: ResMut<Backdrop>,
    studio: Res<crate::game::studio::motion::Motion>,
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<bevy::input::mouse::AccumulatedMouseMotion>,
    scroll: Res<bevy::input::mouse::AccumulatedMouseScroll>,
    pointer: Res<crate::ui::kit::input::Pointer>,
    touches: Res<Touches>,
    focus: Res<crate::ui::kit::input::Focus>,
    fields: Query<(), With<crate::ui::kit::field::TextField>>,
    panels: Query<(&ComputedNode, &UiGlobalTransform, &InheritedVisibility), With<crate::ui::kit::UiBlock>>,
    real: Res<Time<Real>>,
    mut last_click: Local<f64>,
    mut cam: Query<(&mut Transform, &Camera), With<Cam>>,
) {
    let Some(mut rig) = pv.rig else { return };
    let before = rig.view;
    let targets_changed = rig.use_targets(studio.camera_targets);
    let view_h = cam.single().ok().and_then(|(_, c)| c.physical_viewport_size().map(|v| v.y as f32)).unwrap_or(800.0);
    let typing = focus.entity.is_some_and(|e| fields.contains(e));
    if !pointer.over_ui {
        if buttons.pressed(MouseButton::Left) {
            rig.turn(motion.delta.x * 0.006, motion.delta.y * 0.006);
        }
        if buttons.pressed(MouseButton::Right) && motion.delta.x != 0.0 {
            room.rotation += motion.delta.x * 0.006;
        }
        if buttons.pressed(MouseButton::Right) || buttons.pressed(MouseButton::Middle) {
            rig.drag(motion.delta.y, view_h);
        }
        if scroll.delta.y != 0.0 {
            let step = if scroll.unit == bevy::input::mouse::MouseScrollUnit::Line { 0.1 } else { 0.01 };
            rig.zoom((1.0 - scroll.delta.y * step).clamp(0.5, 2.0));
        }
        if buttons.just_pressed(MouseButton::Left) {
            let now = real.elapsed_secs_f64();
            if now - *last_click < 0.35 {
                rig.reset();
                room.rotation = 0.;
            }
            *last_click = now;
        }
    }
    if !typing {
        let dt = real.delta_secs().min(0.1);
        let up = keys.pressed(KeyCode::PageUp) as i32 - keys.pressed(KeyCode::PageDown) as i32;
        if up != 0 {
            rig.lift(up as f32 * rig.height * 0.6 * dt);
        }
        if keys.just_pressed(KeyCode::Home) {
            rig.reset();
            room.rotation = 0.;
        }
    }
    // two fingers on the preview: the mean vertical move lifts the aim, the change of their distance zooms
    // (touch positions are logical, the node is physical)
    let inside = |p: Vec2| !panels.iter().any(|(n, gt, visible)| {
        visible.get() && n.contains_point(*gt, p / n.inverse_scale_factor().max(1e-6))
    });
    let two: Vec<_> = touches.iter().collect();
    if let [a, b] = two[..] {
        if inside(a.position()) && inside(b.position()) {
            let (da, db) = (a.delta(), b.delta());
            rig.drag((da.y + db.y) * 0.5, view_h);
            let (d1, d0) = (a.position().distance(b.position()), (a.position() - da).distance(b.position() - db));
            if d1 > 1.0 && d0 > 1.0 {
                rig.zoom((d0 / d1).clamp(0.5, 2.0));
            }
        }
    }
    let v = rig.view;
    let moved = targets_changed || v.look != before.look || v.bearing != before.bearing || v.pitch != before.pitch || v.dist != before.dist;
    if moved {
        pv.rig = Some(rig);
    }
    if let (true, Ok((mut t, _))) = (moved || pv.is_changed() || room.is_changed(), cam.single_mut()) {
        t.set_if_neq(pv.scene_view.unwrap_or_else(|| room.camera(v)));
    }
}

/// The camera and its depth, fog and post-processing passes cover the window.
/// Construct the menu directly over that target, without an extra sRGB blit.
fn preview_visibility(cr: Res<Cr>, mut cameras: Query<&mut Camera, With<Cam>>) {
    if let Ok(mut camera) = cameras.single_mut() {
        // The studio can already publish its sky and AVFX while the wardrobe is indexed.
        let visible = matches!(cr.stage, Stage::Loading | Stage::Ready);
        if camera.is_active != visible {
            camera.is_active = visible;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;

    #[test]
    fn creator_clears_the_ui_layer_even_when_reusing_the_home_target() {
        let mut world = World::new();
        world.run_system_once(setup).unwrap();
        let scene = world.query_filtered::<&Camera, (With<Cam>, With<bevy::camera::Hdr>)>()
            .single(&world).unwrap().order;
        let ui = world.query_filtered::<&Camera, (With<UiCam>, With<bevy::ui::IsDefaultUiCamera>)>()
            .single(&world).unwrap();
        assert!(ui.order > scene);
        assert!(matches!(ui.clear_color, ClearColorConfig::Custom(color) if color == Color::NONE));
    }
}
