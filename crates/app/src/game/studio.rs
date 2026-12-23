//! Local character previews only. No level, texture, clothing model or animation is packaged with the UI.
mod capture_clock;
mod effects;
pub(crate) mod motion;
mod obset;
mod shadows;
mod sky;

use super::actors::animate::viewer_animate;
#[cfg(not(target_arch = "wasm32"))]
use super::actors::animate::ViewerClip;
use super::arena::anim::{self, AnimPlan, AnimRun};
use bevy::image::{CompressedImageFormatSupport, CompressedImageFormats};
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use bevy::tasks::BoxedFuture;
use std::sync::{Arc, Mutex};
use xivsim_render::bg::{self, ArenaPlan, BgAssets, BgMaterial, CpuArena, GameFiles, LevelLighting};
use xivsim_render::frame::EnvTone;
use xivsim_render::frame::{CloudSource, SkySource};
use xivsim_render::model::ModelLighting;
use xivsim_render::progress::{LoadProgress, LoadSnapshot, LoadStep};
use xivsim_render::{GamePostCamera, VfxScene};
use xivsim_xivformats::appearance::Appearance;
use xivsim_xivformats::envb::EnvbFile;
use xivsim_xivformats::excel::{ColumnType, Language, Sheet};
use xivsim_xivformats::items::ItemSheet;
use xivsim_xivformats::source::GameSource;
use xivsim_xivformats::layer::InstanceKind;
use xivsim_xivformats::lgb::LgbFile;
use xivsim_xivformats::wardrobe::presets::Outfit;

/// The glasses the game lists (sheet `Glasses`: the name is the string column at byte 12 of the row, the model the `u32` at byte 24,
/// docs/tech/chara-import.md section 12.6). A row without a name or a model is left out; a sheet that cannot be read gives no list
/// (the creator then offers no glasses, it never invents one).
pub(crate) fn read_glasses(dir: &impl GameSource, language: Language) -> Vec<(u32, String)> {
    let Ok(sheet) = Sheet::load(dir, "Glasses", language) else { return Vec::new() };
    let cols = &sheet.header.columns;
    let name = cols.iter().position(|c| c.offset == 12 && c.ty == ColumnType::String);
    let model = cols.iter().position(|c| c.offset == 24 && c.ty == ColumnType::U32);
    let (Some(name), Some(model)) = (name, model) else { return Vec::new() };
    sheet
        .row_ids()
        .filter_map(|r| {
            let n = sheet.cell(r, name)?.as_str()?.trim().to_string();
            let m = sheet.cell(r, model)?.as_u64()?;
            (!n.is_empty() && m & 0xFFFF != 0).then_some((r, n))
        })
        .collect()
}

/// Only applied to an ephemeral copy. Equipping, exporting and saving always use the original.
pub fn dress(a: &mut Appearance, outfit: Outfit, items: &ItemSheet, show_job_weapon: bool) -> Option<()> {
    let gear = outfit.gear(&a.customize, items)?;
    a.pieces = gear.pieces;
    a.main_hand = gear.main_hand;
    a.off_hand = gear.off_hand;
    a.extras.glasses = None;
    a.extras.hidden_attributes.clear();
    a.extras.weapon_visible = Some(!matches!(outfit, Outfit::Job(_)) || show_job_weapon);
    a.extras.hat_visible = Some(true);
    a.extras.visor_toggled = None;
    Some(())
}

#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Studio {
    /// z1c1 Aether, z1c2 Shroud, z1c3 Thanalan, z1c4 inn, z1c5 La Noscea.
    pub scene: u8,
    pub night: bool,
    pub dynamic: bool,
    pub static_pose: u8,
}

impl Default for Studio {
    fn default() -> Self {
        Self {
            scene: 1,
            night: false,
            dynamic: false,
            static_pose: 0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Key {
    scene: u8,
    night: bool,
}

impl Studio {
    fn key(self) -> Key {
        Key {
            scene: self.scene.clamp(1, 5),
            night: self.night && self.scene != 4,
        }
    }
}

struct LocalFiles {
    progress: LoadProgress,
    #[cfg(not(target_arch = "wasm32"))]
    dir: Arc<super::actors::chara::GameDir>,
}

impl GameFiles for LocalFiles {
    fn progress(&self) -> Option<&LoadProgress> {
        Some(&self.progress)
    }

    fn read(&self, path: &str) -> BoxedFuture<'static, Result<Vec<u8>, String>> {
        let path = path.to_owned();
        #[cfg(not(target_arch = "wasm32"))]
        let dir = self.dir.clone();
        Box::pin(async move {
            #[cfg(not(target_arch = "wasm32"))]
            {
                dir.read_game(&path).map_err(|e| format!("{path}: {e}"))
            }
            #[cfg(target_arch = "wasm32")]
            {
                super::webio::local_file(&format!("game/{path}"))
                    .await?
                    .ok_or_else(|| format!("{path}: missing local file"))
            }
        })
    }
}

/// Publish the first sky and effects as soon as the game files are decoded.
/// On a change of scene keep the existing, complete room until its replacement is ready.
#[derive(Default)]
struct Delivery {
    sky: Option<Horizon>,
    effects: Option<effects::Loaded>,
    result: Option<Result<Room, String>>,
}

struct Pending {
    key: Key,
    progress: LoadProgress,
    inbox: Arc<Mutex<Delivery>>,
}

#[derive(Clone)]
struct Horizon {
    env: EnvTone,
    sky: Option<SkySource>,
    cloud: Option<CloudSource>,
}

impl Horizon {
    fn show(self, scene: &mut VfxScene) {
        scene.env = self.env;
        scene.sky = self.sky;
        scene.cloud = self.cloud;
        scene.screen_fog = self.env.fog.is_some();
        scene.color_filter = true;
    }
}

struct Room {
    cpu: CpuArena,
    animation: Option<Arc<AnimPlan>>,
    horizon: Horizon,
    effects: Option<effects::Loaded>,
}

#[derive(Resource, Default)]
pub struct Backdrop {
    reading: Option<Pending>,
    primed: bool,
    shown: Option<Key>,
    failed: Option<Key>,
    root: Option<Entity>,
    animation: Option<AnimRun>,
    effect_cues: effects::TimelineEffects,
    capture_clock: Option<capture_clock::CaptureClock>,
    assets: BgAssets,
    warm_frames: u8,
    /// Right drag orbits the camera and stand together. The angle of
    /// the character on screen remains unchanged while the backdrop turns.
    pub rotation: f32,
    #[cfg(not(target_arch = "wasm32"))]
    dir: Option<Arc<super::actors::chara::GameDir>>,
}

/// Parent of the model. The backdrop changes its initial heading together with the camera.
#[derive(Component)]
pub struct Stand;

impl Backdrop {
    pub fn camera(&self, mut view: super::actors::viewer::CamView) -> Transform {
        view.bearing += self.bearing();
        view.transform()
    }
    fn bearing(&self) -> f32 {
        // Lobby.PARAM 490..494 is actor yaw in degrees. CamView's bearing
        // increases the other way round. Orbit offsets survive scene changes.
        self.rotation
            - match self.shown.map(|x| x.scene) {
                Some(5) => 310_f32.to_radians(),
                Some(3) => 110_f32.to_radians(),
                _ => 0.0,
            }
    }

    pub fn settled(&self, studio: Studio) -> bool {
        (self.shown == Some(studio.key()) && self.warm_frames >= 8) || self.failed == Some(studio.key())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn has_room(&self) -> bool {
        self.shown.is_some()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn has_content(&self) -> bool {
        self.primed || self.has_room()
    }

    pub(crate) fn progress(&self, studio: &Studio) -> Option<LoadSnapshot> {
        let key = studio.key();
        if self.settled(*studio) {
            return None;
        }
        if self.shown == Some(key) {
            return Some(LoadSnapshot { step: LoadStep::Warming, ..default() });
        }
        // A superseded worker can still be draining. Never attribute its counts to another room.
        Some(self.reading.as_ref().filter(|r| r.key == key).map(|r| r.progress.snapshot()).unwrap_or_default())
    }

    /// Scripted capture only. A real-time world cannot be replayed by setting its clock.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn advance_capture(&mut self, studio: Studio, frame: u32) -> Result<(), &'static str> {
        if self.shown != Some(studio.key()) {
            return Err("the requested scene was not loaded");
        }
        let clock = self.capture_clock.as_mut().ok_or("set XIVSIM_STUDIO_FREEZE_FRAME before loading the scene")?;
        clock.advance_to(frame)?;
        self.warm_frames = 0;
        info!("XIVSIM_CREATOR z1c{} capture frame {frame} at {:.6}s", studio.scene, clock.time());
        Ok(())
    }
    pub fn failed(&self, studio: Studio) -> bool {
        self.failed == Some(studio.key())
    }
}

impl Key {
    /// 8.0 Lobby.PARAM, IDs 451/449, 452..457. The second exterior
    /// position includes an integral number of days (360 h). The house
    /// has no lighting button, and both of its table entries are zero.
    fn seconds(self) -> f32 {
        let pair = match self.scene {
            1 => [0, 1200],
            5 => [1210, 36020],
            2 => [1420, 36015],
            3 => [930, 38130],
            _ => [0, 0],
        };
        let hhmm: u32 = pair[usize::from(self.night)];
        ((hhmm / 100 % 24 * 60 + hhmm % 100) * 60) as f32
    }
}

/// Render the scene, AVFX, glare, adaptation and tone mapping in a single view.
pub(crate) fn camera_bundle() -> impl Bundle {
    (
        Camera3d {
            depth_texture_usages: GamePostCamera::depth_usages().into(),
            ..default()
        },
        bevy::camera::Hdr,
        bevy::render::view::Tonemapping::None,
        bevy::core_pipeline::tonemapping::DebandDither::Disabled,
        Msaa::Off,
        GamePostCamera,
    )
}

/// The plate table is a 52-byte header followed by signed grid coordinates. Each model
/// is centred in a cell. The close camera never needs plates kilometres behind the fog.
fn plates(data: &[u8], base: &str) -> Result<Vec<bg::cpu::Node>, String> {
    let invalid = "invalid terrain.tera";
    let header = data.get(..52).ok_or(invalid)?;
    let count = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
    let size = u32::from_le_bytes(header[8..12].try_into().unwrap());
    if count > 16384 || !(1..=4096).contains(&size) {
        return Err(invalid.into());
    }
    let table = data.get(52..52 + 4 * count).ok_or(invalid)?;
    let mut plates = Vec::new();
    for (index, cell) in table.chunks_exact(4).enumerate() {
        let x = f32::from(i16::from_le_bytes([cell[0], cell[1]]));
        let z = f32::from(i16::from_le_bytes([cell[2], cell[3]]));
        let delta = Vec2::new(x + 0.5, z + 0.5) * size as f32;
        if delta.length() > 390.0 {
            continue;
        }
        plates.push(bg::cpu::Node {
            parent: None,
            transform: xivsim_xivformats::layer::Transform {
                translation: [delta.x, 0.0, delta.y],
                rotation: [0.0; 3],
                scale: [1.0; 3],
            },
            model: Some(format!("{base}/bgplate/{index:04}.mdl")),
            layer: "bgplate".into(),
            instance_id: index as u32,
            casts_light_shadow: false,
        });
    }
    Ok(plates)
}

async fn load(
    key: Key,
    files: LocalFiles,
    mut plan: ArenaPlan,
    new_scene: bool,
    first: Option<&Mutex<Delivery>>,
) -> Result<Room, String> {
    let z = format!("z1c{}", key.scene);
    let base = format!("bg/ffxiv/zon_z1/chr/{z}");
    let path = format!("{base}/level/bg.lgb");
    let lgb = LgbFile::parse(&files.read(&path).await?).map_err(|e| e.to_string())?;
    for layer in &lgb.layers {
        plan.layers.push((path.clone(), layer.name.clone()));
        for obj in &layer.instances {
            if let InstanceKind::EnvLocation(env) = &obj.kind {
                if !env.sh_ambient_light_asset_path.is_empty() {
                    plan.ambient.push(env.sh_ambient_light_asset_path.clone());
                }
            }
        }
    }
    let envb = format!("bgcommon/env/global/ffxiv_genv/genv_zon_z1/genv_z1_chr/genv_{z}.envb");
    // The first weather slot in the LVB is active. The clock changes the
    // lighting through OBSB switches, independently of the weather selector.
    let id = if key.scene == 1 { 1 } else { 2 };
    let time = key.seconds();
    let hidden = obset::hidden_lights(&files, &lgb, id, time).await;
    let weather = EnvbFile::parse_at(&files.read(&envb).await?, time).map_err(|e| format!("{envb}: {e}"))?;
    let entry = weather.entries.get(&id).ok_or_else(|| format!("{z}: missing weather {id}"))?;
    let env = EnvTone::from_entry(id, entry).ok_or_else(|| format!("{z}: missing exposure {id}"))?;
    files.progress.begin(LoadStep::Sky, 0);
    let (sky, cloud) = sky::load(&files, &env, entry.sky_light.map(|s| s.0), time).await;
    let horizon = Horizon { env, sky, cloud };
    if let Some(first) = first {
        first.lock().unwrap_or_else(|e| e.into_inner()).sky = Some(horizon.clone());
    }
    // Keep an active effect running when only the lights change.
    let effects = if new_scene {
        files.progress.begin(LoadStep::Effects, 0);
        let loaded = effects::load(&files, &base, &lgb).await;
        if let Some(first) = first {
            first.lock().unwrap_or_else(|e| e.into_inner()).effects = Some(loaded);
            None
        } else {
            Some(loaded)
        }
    } else {
        None
    };
    plan.label = format!("{z} {:02}:{:02}", time as u32 / 3600, time as u32 / 60 % 60);
    plan.lvb = Some(format!("{base}/level/{z}.lvb"));
    plan.envb = Some(envb);
    plan.time_override = Some(time);
    plan.attenuation_lut = Some("common/graphics/texture/-attenuation.tex".into());
    plan.water_fresnel = Some("common/graphics/texture/-fresnel.tex".into());
    if let Ok(bytes) = files.read(&format!("{base}/bgplate/terrain.tera")).await {
        plan.plates = plates(&bytes, &base)?;
    }
    let animation_layout = new_scene.then(|| (plan.layers.clone(), plan.plates.len()));
    files.progress.begin(LoadStep::Geometry, 0);
    let mut cpu = bg::cpu::load_arena(&files, plan).await;
    files.progress.begin(LoadStep::Finishing, 0);
    let animation = match animation_layout {
        Some((layers, plate_count)) => anim::build_preview(&files, &layers, &cpu, plate_count).await,
        None => None,
    };
    cpu.lights.retain(|l| !hidden.contains(&l.instance_id));
    if let Some(sh) = cpu.weather.sample(&env, [0., 0., 1.]) {
        cpu.sh = Some(sh);
    }
    if matches!(key.scene, 2 | 3 | 5) {
        cpu.weather.directional = env.light.map(|light| bg::daylight::source(time, cpu.weather.tilt, light));
    }
    if key.scene != 1 && cpu.nodes.is_empty() {
        return Err(format!("{z}: empty level"));
    }
    #[cfg(not(target_arch = "wasm32"))]
    files.dir.report_texture_cache();
    Ok(Room {
        cpu,
        animation,
        horizon,
        effects,
    })
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Resource)]
struct Previous {
    clip: ViewerClip,
    light: ModelLighting,
    post: Option<(EnvTone, bool, bool, Option<SkySource>, Option<CloudSource>)>,
}

#[cfg(not(target_arch = "wasm32"))]
pub fn enter(world: &mut World) {
    world.insert_resource(Previous {
        clip: world.resource::<ViewerClip>().clone(),
        light: world.resource::<ModelLighting>().clone(),
        post: world
            .get_resource::<VfxScene>()
            .map(|s| (s.env, s.screen_fog, s.color_filter, s.sky.clone(), s.cloud.clone())),
    });
    world.insert_resource(Studio::default());
    world.insert_resource(motion::Motion::default());
    world.insert_resource(Backdrop::default());
}

#[cfg(not(target_arch = "wasm32"))]
pub fn leave(world: &mut World) {
    world.remove_resource::<Backdrop>();
    world.remove_resource::<Studio>();
    world.remove_resource::<motion::Motion>();
    if let Some(old) = world.remove_resource::<Previous>() {
        world.insert_resource(old.clip);
        world.insert_resource(old.light);
        if let (Some(mut scene), Some((env, fog, filter, sky, cloud))) = (world.get_resource_mut::<VfxScene>(), old.post) {
            scene.world = Default::default();
            scene.dt = 0.0;
            scene.env = env;
            scene.screen_fog = fog;
            scene.color_filter = filter;
            scene.sky = sky;
            scene.cloud = cloud;
        }
    }
    super::arena::clear_level_lighting(world);
}

#[cfg(not(target_arch = "wasm32"))]
pub fn install(app: &mut App) {
    use crate::shell::Screen;
    app.add_systems(
        Update,
        (sync_native, update, animate_decor, pose)
            .chain()
            .before(viewer_animate)
            .run_if(|s: Res<Screen>| *s == Screen::Creator),
    )
    .add_systems(
        PostUpdate,
        face_camera
            .before(TransformSystems::Propagate)
            .run_if(|s: Res<Screen>| *s == Screen::Creator),
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn sync_native(cr: Res<crate::ui::creator::Cr>, mut studio: ResMut<Studio>, mut room: ResMut<Backdrop>, mut commands: Commands) {
    if *studio != cr.studio {
        *studio = cr.studio;
    }
    let Some(dir) = cr.dir.as_ref() else { return };
    if room.dir.as_ref().is_none_or(|old| !Arc::ptr_eq(old, dir)) {
        if let Some(root) = room.root.take() {
            commands.entity(root).despawn();
        }
        *room = Backdrop {
            dir: Some(dir.clone()),
            ..default()
        };
    }
}

#[cfg(target_arch = "wasm32")]
pub fn install_web(app: &mut App) {
    app.init_resource::<Studio>()
        .init_resource::<Backdrop>()
        .init_resource::<motion::Motion>()
        .add_systems(Update, (update, animate_decor, pose).chain().before(viewer_animate))
        .add_systems(PostUpdate, face_camera.before(TransformSystems::Propagate));
}

fn pose(state: Res<Studio>, mut motion: ResMut<motion::Motion>) {
    motion.enabled = state.dynamic;
    motion.static_pose = state.static_pose;
}

fn animate_decor(
    mut room: ResMut<Backdrop>,
    time: Res<Time<Real>>,
    quality: Option<Res<crate::ui::video::GraphicsQuality>>,
    children: Query<&Children>,
    mut moving: Query<&mut Transform, With<bg::BgNode>>,
    mut scene: ResMut<VfxScene>,
) {
    let room = &mut *room;
    let enabled = quality.as_deref().is_none_or(|q| q.level_anim);
    let capture_ticks = room.capture_clock.as_mut().map(|clock| clock.ticks());
    let mut advance = |now, step_effects| {
        if step_effects && scene.world.live() > 0 {
            scene.world.step(1.0 / xivsim_xvfx::FPS);
        }
        if let Some(run) = &mut room.animation {
            run.advance_preview(now, &children, &mut moving, enabled);
            let starts = run.take_preview_vfx_starts();
            room.effect_cues.restart(&mut scene.world, starts, now);
        }
    };
    if let Some((ticks, advancing)) = capture_ticks {
        for frame in ticks {
            advance(f64::from(frame) / xivsim_xvfx::FPS, advancing && frame != 0);
        }
    } else {
        advance(time.elapsed_secs_f64(), false);
    }
}

fn face_camera(room: Res<Backdrop>, mut stands: Query<&mut Transform, With<Stand>>) {
    let facing = Quat::from_rotation_y(std::f32::consts::PI - room.bearing());
    for mut stand in &mut stands {
        if stand.rotation != facing {
            stand.rotation = facing;
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn update(
    mut commands: Commands,
    mut room: ResMut<Backdrop>,
    state: Res<Studio>,
    mut lighting: ResMut<LevelLighting>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    (mut materials, mut shafts, mut vfogs, mut waters, mut rivers): (
        ResMut<Assets<BgMaterial>>,
        ResMut<Assets<bg::ShaftMaterial>>,
        ResMut<Assets<bg::VfogMaterial>>,
        ResMut<Assets<bg::WaterMaterial>>,
        ResMut<Assets<bg::RiverMaterial>>,
    ),
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    support: Option<Res<CompressedImageFormatSupport>>,
    mut ml: ResMut<ModelLighting>,
    mut scene: ResMut<VfxScene>,
    time: Res<Time<Real>>,
    quality: Option<Res<crate::ui::video::GraphicsQuality>>,
) {
    let key = state.key();
    if room.shown.is_some() || room.primed {
        if quality.as_deref().is_none_or(|q| q.level_anim) {
            scene.decor_clock = room.capture_clock.as_ref().map_or_else(|| time.elapsed_secs_f64(), |clock| clock.time());
            room.assets.animate(&mut buffers, scene.decor_clock, scene.env.wind);
        }
        // Count rendered frames as well as elapsed time. The first compilation
        // of a new level may take longer than the screenshot delay.
        // An empty world has no warm-up keys and never raises the VFX readiness flag.
        if room.shown.is_some() && (scene.world.effects.is_empty() || scene.pipelines_ready()) {
            room.warm_frames = room.warm_frames.saturating_add(1);
        }
        let dt = time.delta_secs_f64().min(0.1);
        scene.dt = dt as f32;
        if room.capture_clock.is_none() && scene.world.live() > 0 {
            scene.world.step(dt);
        }
    }
    if let Some(pending) = room.reading.as_ref() {
        let current = pending.key == key;
        let delivery = {
            let mut slot = pending.inbox.lock().unwrap_or_else(|e| e.into_inner());
            if !current && slot.result.is_none() {
                return;
            }
            std::mem::take(&mut *slot)
        };
        if current {
            if let Some(sky) = delivery.sky {
                sky.show(&mut scene);
                room.primed = true;
            }
            if let Some(loaded) = delivery.effects {
                scene.world = loaded.world;
                room.effect_cues = loaded.timeline;
                info!("XIVSIM_CREATOR z1c{} first effects ready", key.scene);
            }
        }
        let Some(done) = delivery.result else { return };
        room.reading = None;
        if current {
            let Room {
                mut cpu,
                animation,
                horizon,
                effects,
            } = match done {
                Ok(loaded) => loaded,
                Err(e) => {
                    warn!("XIVSIM_CREATOR z1c{}: {e}", key.scene);
                    room.failed = Some(key);
                    return;
                }
            };
            let new_scene = room.shown.is_none_or(|shown| shown.scene != key.scene);
            if new_scene {
                room.assets = BgAssets::default();
            }
            if let Some(old) = room.root.take() {
                commands.entity(old).despawn();
            }
            let mut warnings = room.assets.add_rivers(&mut cpu, &lighting, &mut images, &mut rivers);
            warnings.extend(room.assets.add(
                &mut cpu,
                &lighting,
                &mut buffers,
                &mut meshes,
                &mut images,
                &mut materials,
                &mut shafts,
                &mut vfogs,
                &mut waters,
            ));
            for message in warnings.iter().take(6) {
                info!("XIVSIM_CREATOR {}: {message}", cpu.label);
            }
            let (root, empty) = bg::spawn_tree(&mut commands, &cpu, &mut room.assets, Vec3::ZERO, [0., 0.]);
            if new_scene {
                room.capture_clock = capture_clock::CaptureClock::from_env();
                if let Some(clock) = &room.capture_clock {
                    scene.decor_clock = clock.time();
                    info!("XIVSIM_CREATOR z1c{} frozen scene time {:.6}s", key.scene, clock.time());
                }
                let origin = if room.capture_clock.is_some() { 0.0 } else { time.elapsed_secs_f64() };
                room.animation = animation.map(|plan| AnimRun::preview(root, &cpu, plan, origin));
            } else if let Some(run) = &mut room.animation {
                run.rebind_preview(root);
            }
            shadows::spawn(&mut commands, root, &mut cpu.weather);
            lighting.set(&cpu, None, [0.; 3], &mut buffers, &mut images);
            shadows::configure_local(&mut lighting, key.scene);
            if let Some(loaded) = effects {
                scene.world = loaded.world;
                room.effect_cues = loaded.timeline;
            }
            horizon.show(&mut scene);
            let revision = ml.env_revision.wrapping_add(1);
            *ml = ModelLighting {
                env_revision: revision,
                ..default()
            };
            let cube = cpu.env_cube.is_some().then(|| lighting.env.clone());
            super::arena::fill_model_lighting(&mut ml, &cpu, Vec3::ZERO, None, cube);
            info!(
                "XIVSIM_CREATOR {}: {} nodes ({} empty), {} lights, {} missing resources, env {:?}, SH {:?}, diffuse {:?}",
                cpu.label,
                cpu.nodes.len(),
                empty,
                cpu.lights.len(),
                warnings.len(),
                scene.env.id,
                ml.sh,
                ml.sun_color
            );
            room.root = Some(root);
            room.primed = false;
            room.failed = None;
            room.warm_frames = 0;
            room.shown = Some(key);
            return;
        }
    }
    if room.shown == Some(key) || room.failed == Some(key) {
        return;
    }
    let files = LocalFiles {
        progress: LoadProgress::default(),
        #[cfg(not(target_arch = "wasm32"))]
        dir: match room.dir.clone() {
            Some(dir) => dir,
            None => return,
        },
    };
    let mut plan = ArenaPlan {
        bc_supported: support.is_some_and(|s| s.0.contains(CompressedImageFormats::BC)),
        ..default()
    };
    let new_scene = room.shown.is_none_or(|shown| shown.scene != key.scene);
    if !new_scene {
        plan.have_models = room.assets.models.keys().cloned().collect();
        plan.have_materials = room.assets.materials.keys().cloned().collect();
        plan.have_textures = room.assets.textures.keys().cloned().collect();
    }
    let minutes = key.seconds() as u32 / 60;
    info!("XIVSIM_CREATOR loading z1c{} {:02}:{:02}", key.scene, minutes / 60, minutes % 60);
    // Frozen capture explicitly starts all clocks together at the selected frame.
    let first = room.shown.is_none() && capture_clock::CaptureClock::from_env().is_none();
    let out = Arc::new(Mutex::new(Delivery::default()));
    room.reading = Some(Pending { key, progress: files.progress.clone(), inbox: out.clone() });
    bevy::tasks::AsyncComputeTaskPool::get()
        .spawn(async move {
            let cpu = load(key, files, plan, new_scene, first.then_some(out.as_ref())).await;
            out.lock().unwrap_or_else(|e| e.into_inner()).result = Some(cpu);
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_the_requested_scene_hides_obsolete_counts_until_its_own_first_frame() {
        let current = Studio::default();
        let next = Studio { scene: 5, ..current };
        let progress = LoadProgress::default();
        progress.begin(LoadStep::Textures, 12);
        progress.advance();
        let mut room = Backdrop {
            reading: Some(Pending { key: current.key(), progress, inbox: Arc::default() }),
            ..default()
        };
        assert_eq!(room.progress(&current).unwrap().done, 1);
        assert_eq!(room.progress(&next), Some(LoadSnapshot::default()));
        room.shown = Some(next.key());
        assert_eq!(room.progress(&next).unwrap().step, LoadStep::Warming);
        room.warm_frames = 8;
        assert_eq!(room.progress(&next), None);
        room.failed = Some(current.key());
        assert_eq!(room.progress(&current), None);
        assert!(room.failed(current));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_script_cannot_seek_an_unloaded_or_realtime_studio() {
        let mut room = Backdrop::default();
        let s = Studio { scene: 3, ..default() };
        assert!(room.advance_capture(s, 30).is_err());
        room.shown = Some(Studio::default().key());
        room.failed = Some(s.key());
        assert!(room.settled(s));
        assert!(room.advance_capture(s, 30).is_err());
        room.failed = None;
        room.shown = Some(s.key());
        room.warm_frames = 10;
        assert!(room.advance_capture(s, 30).is_err());
        assert!(room.settled(s));
        assert!(room.capture_clock.is_none());
    }

    #[test]
    fn benchmark_positions_select_their_own_clock_and_no_toggle_in_the_house() {
        for (scene, first, second) in [(1, 0, 43200), (5, 43800, 1200), (2, 51600, 900), (3, 34200, 77400), (4, 0, 0)] {
            let at = |night| Studio { scene, night, ..default() }.key();
            assert_eq!(at(false).seconds(), first as f32);
            assert_eq!(at(true).seconds(), second as f32);
            assert_eq!(at(true) == at(false), scene == 4);
        }
    }
}
