//! xivsim render passes: the game's frame order around the Apricot effects.
//!
//! On a camera that carries [`GamePostCamera`] (with `Hdr`, `Tonemapping::None`, `Msaa::Off` and a depth texture that
//! can be copied: see [`GamePostCamera::depth_usages`]), Bevy's tone map is replaced by the game's chain:
//!
//! 1. Bevy renders the lit scene (opaque + transparent) into the HDR target, linear values;
//! 2. **encode**: the scene goes to the game's stored "gamma 2" domain (stored = sqrt(linear)) and the scene depth is
//!    copied for the effect shaders;
//! 3. **vfx**: the effects of the frame ([`VfxScene`], played by `xivsim-xvfx`) are drawn into that same target, layers
//!    7..0, with the blend of each particle's RMT, depth-tested against the scene;
//! 4. **adapt**: the luminance of the result is measured and the adaptation A stepped (AdaptLum);
//! 5. **tonemap**: the game's tone map G(L), then the display value (written as linear for Bevy's sRGB swapchain);
//! 6. UI (Bevy's `ui_pass`, after `PostProcess`) and `upscaling` to the window.
//!
//! The order 3 -> bloom -> tone map is the PROVEN order of the game (unit
//! `constbuf/post_chain_order_and_effect_brightness.md` section 2): the effects are tone-mapped (and, in the game,
//! bloomed) like the scene. The phase-0 placeholder pass, which drew after Bevy's tone map, is gone. What is
//! approximated or missing (bloom, colour filter, distortion, radial blur) is listed in docs/tech/render-vfx.md.
//!
//! Wiring (Bevy 0.20, docs/tech/bevy-0.20-notes.md section 4): every pass is a system of the `Core3d` schedule,
//! chained `.after(main_transparent_pass_3d).before(tonemapping)` against the system FUNCTIONS.

/// Level geometry of a territory (LGB / SGB layers, bg shader, level lights): docs/tech/arena.md.
pub mod bg;
pub mod frame;
mod glare;
mod gpu;
mod vfx_probe;
/// Game models in the scene (monsters, players): docs/tech/render-models.md.
pub mod model;
/// Optional per-request counters shared by asset workers and loading indicators.
pub mod progress;
/// Sky volume textures and solar optics (docs/tech/decor-re/skybox.md).
pub mod sky;
/// Render scale of the 3D scene and its bilinear / FSR 1 upscaling to the window: docs/tech/perf-decor.md.
pub mod upscale;

use bevy::{
    asset::embedded_asset,
    core_pipeline::{
        core_3d::{main_opaque_pass_3d, main_transparent_pass_3d}, schedule::Core3d, tonemapping::tonemapping, upscaling::upscaling,
    },
    ecs::schedule::SystemSet,
    prelude::*,
    render::{
        extract_component::{ExtractComponent, ExtractComponentPlugin},
        render_resource::TextureUsages,
        Extract, ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems,
    },
    transform::TransformSystems,
};
use frame::{EnvTone, FramePacket, VfxWorld, VfxWorldId};
use std::sync::{Arc, Mutex};

pub use gpu::VfxGpu;

/// System set of the game post chain inside `Core3d` (encode, vfx, adapt, tonemap). Apps that draw UI keep Bevy's
/// `ui_pass` after it (it already runs after `Core3dSystems::PostProcess`).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct GamePostSystems;

/// Put this on the `Camera3d` that renders the game view.
#[derive(Component, Clone, Copy, Default, ExtractComponent)]
#[extract_app(RenderApp)]
pub struct GamePostCamera;

impl GamePostCamera {
    /// Depth texture usages the passes need (the scene depth is copied for decals and soft particles).
    pub fn depth_usages() -> TextureUsages {
        TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC
    }
}

/// Main-world effect state: the runtime and its effects, the effect-clock step of this frame and the active ENVB entry.
/// The app steps `world` (Update); the plugin builds the frame packet in `PostUpdate` from the [`GamePostCamera`].
#[derive(Resource)]
pub struct VfxScene {
    pub world: VfxWorld,
    /// Effect clock step used this frame, seconds (also drives the adaptation).
    pub dt: f32,
    /// Clock shared by the level meshes and the cloud sheet. Held in time stops.
    pub decor_clock: f64,
    pub env: EnvTone,
    /// Sky volume of the active weather (set by the app from the pack index), drawn behind the level; `None` = black.
    pub sky: Option<frame::SkySource>,
    /// Textures of the clouds of the active weather (the app reads them from the pack by the numbers of `env.cloud`);
    /// drawn by `bg::cloud` after the level's depth. `None` = nothing to draw.
    pub cloud: Option<frame::CloudSource>,
    /// > 0: force the adaptation A (0 = measured, the game's behaviour).
    pub force_adapt: f32,
    /// The active weather asks for the level's distance fog pass (the pack index names it; `bg::screenfog`).
    pub screen_fog: bool,
    /// Apply the ENVB colour filter of `env` after the tone map (the fight: on; the VFX viewer keeps it off so that its
    /// comparisons with clips filmed in other zones are unchanged).
    pub color_filter: bool,
    /// Statistics of the last built packet.
    pub last_stats: frame::FrameStats,
    /// CPU microseconds of the last `step` (filled by the app).
    pub step_us: u32,
    /// Diagnostics: log a checksum of every built packet (`XIVSIM_PACKET`), to compare backends / targets.
    pub dump_hash: bool,
    /// Diagnostics, one shot: log every draw record of the next built packet (`XIVSIM_DRAW`), then clear.
    pub dump_detail: bool,
    ready: Option<PipelinesReady>,
}

impl Default for VfxScene {
    fn default() -> Self {
        VfxScene {
            world: VfxWorld::new(),
            dt: 0.0,
            decor_clock: 0.0,
            env: EnvTone::of(2).expect("entry 2"),
            sky: None,
            cloud: None,
            force_adapt: 0.0,
            screen_fog: false,
            color_filter: false,
            last_stats: Default::default(),
            step_us: 0,
            dump_hash: false,
            dump_detail: false,
            ready: None,
        }
    }
}

/// Hand-over slot main world -> render world.
#[derive(Resource, Clone, Default)]
struct PacketSlot(Arc<Mutex<PacketExchange>>);

/// The renderer owns the current frame. Once it takes the new one it can
/// give the old allocations back to the producer, without a GPU fence or a
/// copy. Only a single spare is kept. Uploads are never recycled as draws.
#[derive(Default)]
struct PacketExchange {
    pending: Option<FramePacket>,
    spare: Option<FramePacket>,
}

impl PacketExchange {
    fn carry_uploads(old: &mut FramePacket, next: &mut FramePacket) {
        if old.world_id != next.world_id {
            old.texture_uploads.clear();
            old.model_uploads.clear();
            return;
        }
        if !old.texture_uploads.is_empty() {
            old.texture_uploads.append(&mut next.texture_uploads);
            std::mem::swap(&mut next.texture_uploads, &mut old.texture_uploads);
        }
        if !old.model_uploads.is_empty() {
            old.model_uploads.append(&mut next.model_uploads);
            std::mem::swap(&mut next.model_uploads, &mut old.model_uploads);
        }
    }

    fn begin(&mut self) -> FramePacket {
        let Some(mut old) = self.spare.take() else { return FramePacket::default() };
        old.vertices.clear();
        old.indices.clear();
        old.draws.clear();
        old.cmds.clear();
        old.probe.clear();
        FramePacket {
            vertices: old.vertices, indices: old.indices, draws: old.draws,
            cmds: old.cmds, warm_keys: old.warm_keys, probe: old.probe,
            ..Default::default()
        }
    }

    fn publish(&mut self, mut p: FramePacket) {
        if let Some(mut old) = self.pending.take() {
            // Render skipped a frame. Uploads for the same world must reach the GPU first.
            Self::carry_uploads(&mut old, &mut p);
            self.spare = Some(old);
        }
        self.pending = Some(p);
    }

    fn extract(&mut self, current: &mut gpu::CurrentPacket) {
        if let Some(mut new) = self.pending.take() {
            // A device may not have been available for the previous prepare.
            Self::carry_uploads(&mut current.0, &mut new);
            self.spare = Some(std::mem::replace(&mut current.0, new));
            current.1 = true;
        }
    }
}

/// A preview's final frame must never release the next fight. Publish the
/// world and the queue state together, even for scenes without effects.
#[derive(Resource, Clone, Default)]
pub(crate) struct PipelinesReady(Arc<Mutex<(VfxWorldId, Option<usize>)>>);

impl PipelinesReady {
    fn publish(&self, world: VfxWorldId, pending: Option<usize>) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = (world, pending);
    }
}

impl VfxScene {
    /// None when ready (or headless), Some(0) while waiting for the first
    /// frames or the queue to settle, otherwise the number still compiling.
    pub fn pending_pipelines(&self) -> Option<usize> {
        let ready = self.ready.as_ref()?;
        let (world, pending) = *ready.0.lock().unwrap_or_else(|e| e.into_inner());
        if world == self.world.id() { pending } else { Some(0) }
    }

    /// True once every pipeline the loaded effects can ask for is compiled (the app starts its effect clock then, so
    /// that no early frame is drawn without some particles).
    pub fn pipelines_ready(&self) -> bool {
        self.ready.is_some() && !self.world.warm.is_empty() && self.pending_pipelines().is_none()
    }
}

pub struct GamePostPlugin;

impl Plugin for GamePostPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "vfx.wgsl");
        embedded_asset!(app, "post.wgsl");
        embedded_asset!(app, "sky.wgsl");
        embedded_asset!(app, "sky/flare.wgsl");
        embedded_asset!(app, "glare.wgsl");
        embedded_asset!(app, "fsr.wgsl");
        let ready = PipelinesReady::default();
        let slot = PacketSlot::default();
        let scene = VfxScene { ready: app.get_sub_app(RenderApp).is_some().then(|| ready.clone()), ..default() };
        app.add_plugins((ExtractComponentPlugin::<GamePostCamera>::default(), ExtractComponentPlugin::<upscale::UpscaleCamera>::default()))
            .insert_resource(scene)
            .init_resource::<bg::gfx::DecorGfx>()
            .insert_resource(slot.clone())
            .add_systems(PostUpdate, if std::env::var_os("XIVSIM_PACKET_AFTER_PROPAGATE").is_some() { build_packet.after(TransformSystems::Propagate).into_configs() } else { build_packet.into_configs() });

        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        GamePostPlugin::add_upscale(render_app);
        render_app
            .insert_resource(ready)
            .insert_resource(slot)
            .init_resource::<gpu::CurrentPacket>()
            .add_systems(RenderStartup, (gpu::init_gpu, glare::init_glare))
            .add_systems(ExtractSchedule, extract_packet)
            .add_systems(Render, (gpu::prepare_gpu, glare::prepare_glare).chain().in_set(RenderSystems::PrepareResources))
            .add_systems(Core3d, gpu::sky_pass.after(main_opaque_pass_3d).before(main_transparent_pass_3d))
            .configure_sets(
                Core3d,
                GamePostSystems.after(main_transparent_pass_3d).before(tonemapping).before(upscaling),
            )
            .add_systems(
                Core3d,
                (
                    gpu::encode_pass,
                    glare::glare_source_pass,
                    gpu::vfx_pass::<false>,
                    glare::glare_geom_pass,
                    gpu::vfx_pass::<true>,
                    glare::glare_blur_pass,
                    gpu::adapt_pass,
                    gpu::tonemap_pass,
                )
                    .chain()
                    .after(main_transparent_pass_3d)
                    .before(tonemapping)
                    .in_set(GamePostSystems),
            );
    }
}

/// PostUpdate: draw list of the frame for the game-post camera, in engine space.
fn build_packet(
    mut scene: ResMut<VfxScene>,
    slot: Res<PacketSlot>,
    gfx: Res<bg::gfx::DecorGfx>,
    level: Option<Res<bg::LevelLighting>>,
    cams: Query<(&Transform, &GlobalTransform, Has<ChildOf>), (With<Camera3d>, With<GamePostCamera>)>,
    mut last: Local<Option<PacketKey>>,
    mut scratch: Local<frame::BuildScratch>,
) {
    let Some((local, global, child)) = cams.iter().next() else { return };
    // A camera without a parent has the transform propagation would give it (`GlobalTransform` = `Transform`): the system needs no
    // order after the propagation then, and runs beside it instead of after it (it is on the critical path of PostUpdate).
    // A camera under a parent keeps the propagated value, one frame late (none of the game's cameras has a parent).
    // `XIVSIM_PACKET_AFTER_PROPAGATE=1` brings the order back (A/B for measurements).
    let t = if child { *global } else { GlobalTransform::from(*local) };
    let cam = frame::engine_camera(t.translation(), t.right().into(), t.up().into(), t.forward().into());
    // the emitter billboards (RBDT 4/5/6/8/9) turn during the step: it reads this camera (the fight sets it too)
    scene.world.rt.camera = Some(cam);
    // Nothing the packet is made of changed since the last one (a paused fight: no step, same camera, same weather, nothing to
    // upload): the render world keeps drawing the packet it holds (`extract_packet`), the list is not built a second time.
    let tilt = level.as_ref().map_or(0, |l| l.weather.tilt);
    let project_decals_on_water = level.as_ref().is_some_and(|l| l.weather.project_decals_on_water);
    let key = PacketKey::of(&mut scene, &gfx, cam, tilt, project_decals_on_water);
    // `XIVSIM_PACKET_REUSE=0`: a packet every frame (the former behaviour), for measurements
    static REUSE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let reuse = *REUSE.get_or_init(|| std::env::var("XIVSIM_PACKET_REUSE").map_or(true, |v| v != "0"));
    if reuse && last.as_ref() == Some(&key) && !scene.dump_hash && !scene.dump_detail && !scene.world.has_uploads() {
        scene.last_stats.build_us = 0;
        scene.last_stats.step_us = scene.step_us;
        return;
    }
    *last = Some(key);
    let started = bevy::platform::time::Instant::now();
    let env = if scene.color_filter { scene.env } else { scene.env.without_filter() };
    // the video setting "sky" off: no sky volume, the encode pass paints nothing behind the level
    let sky = scene.sky.clone().filter(|_| gfx.sky).map(|src| {
        let fog = scene.env.fog;
        // `XIVSIM_SKY_HOUR=<h>`: debug override of the clock the volume is read at (the game's value is the clock `t`, whose
        // source for an instance is not in the files; the default is the ENVB key time)
        static HOUR: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
        let hour = *HOUR.get_or_init(|| std::env::var("XIVSIM_SKY_HOUR").ok().and_then(|v| v.trim().parse::<f32>().ok()));
        let pack_hour = src.hour;
        frame::SkyDraw {
            src,
            tilt,
            // priority: bench variable, then the pack's hour of this weather, then the ENVB key
            time: hour.or(pack_hour).map_or_else(|| fog.map_or(0.0, |f| f.time), |h| h * 3600.0),
            mix: fog.map_or([0.0; 4], |f| [f.v[0], f.v[1], f.v[2], f.v[8]]),
        }
    });
    let spare = slot.0.lock().unwrap_or_else(|e| e.into_inner()).begin();
    let mut p = FramePacket { project_decals_on_water, dt: scene.dt, env: Some(env), force_adapt: scene.force_adapt, sky, glare: gfx.glare, ..spare };
    let (tex, models) = scene.world.take_uploads_within(if cfg!(target_arch = "wasm32") { 6 * 1024 * 1024 } else { usize::MAX });
    p.texture_uploads = tex;
    p.model_uploads = models;
    p.warm_keys.clone_from(&scene.world.warm);
    scene.world.build_reusing(&cam, &mut p, &mut scratch);
    p.stats.build_us = started.elapsed().as_micros() as u32;
    p.stats.step_us = scene.step_us;
    scene.last_stats = p.stats;
    if scene.dump_hash {
        info!("XIVSIM_PACKET draws={} vertices={} hash={:016x}", p.draws.len(), p.vertices.len(), frame::packet_hash(&p));
    }
    if scene.dump_detail {
        scene.dump_detail = false;
        for line in frame::packet_lines(&p) {
            info!("XIVSIM_DRAW {line}");
        }
    }
    slot.0.lock().unwrap_or_else(|e| e.into_inner()).publish(p);
}

/// Everything a built packet depends on besides the uploads: when two frames give the same key the packet of the first one is
/// the packet of the second (the effects' own revision, the camera, the clock step, the weather's tone, sky and flags).
#[derive(Clone, PartialEq)]
struct PacketKey {
    world_id: VfxWorldId,
    revision: u64,
    loaded: (usize, usize),
    cam: xivsim_xvfx::kinds::Camera,
    dt: u32,
    env: EnvTone,
    color_filter: bool,
    sky: Option<(u32, Option<u32>, usize, i32)>,
    project_decals_on_water: bool,
    flags: (bool, bool, u32),
}

impl PacketKey {
    fn of(scene: &mut VfxScene, gfx: &bg::gfx::DecorGfx, cam: xivsim_xvfx::kinds::Camera, tilt: i32, project_decals_on_water: bool) -> PacketKey {
        PacketKey {
            world_id: scene.world.id(),
            revision: scene.world.rt.revision(),
            loaded: (scene.world.effects.len(), scene.world.playing.len()),
            cam,
            dt: scene.dt.to_bits(),
            env: scene.env,
            color_filter: scene.color_filter,
            sky: scene.sky.as_ref().map(|s| (s.id, s.hour.map(f32::to_bits), Arc::as_ptr(&s.bytes) as usize, tilt)),
            project_decals_on_water,
            flags: (gfx.sky, gfx.glare, scene.force_adapt.to_bits()),
        }
    }
}

/// ExtractSchedule: the render world takes the newest packet (or keeps the previous one).
fn extract_packet(slot: Extract<Res<PacketSlot>>, mut current: ResMut<gpu::CurrentPacket>) {
    slot.0.lock().unwrap_or_else(|e| e.into_inner()).extract(&mut current);
}

#[cfg(test)]
mod exchange_tests {
    use super::*;

    #[test]
    fn a_ready_preview_cannot_release_the_next_scene() {
        let ready = PipelinesReady::default();
        let mut scene = VfxScene { ready: Some(ready.clone()), ..default() };
        let preview = scene.world.id();
        ready.publish(preview, None);
        assert_eq!(scene.pending_pipelines(), None);
        scene.world = VfxWorld::new();
        assert_eq!(scene.pending_pipelines(), Some(0));
        ready.publish(preview, None);
        assert_eq!(scene.pending_pipelines(), Some(0));
        ready.publish(scene.world.id(), Some(12));
        assert_eq!(scene.pending_pipelines(), Some(12));
        ready.publish(scene.world.id(), None);
        assert_eq!(scene.pending_pipelines(), None);
    }

    fn packet(world_id: VfxWorldId, id: u32) -> FramePacket {
        let mut p = FramePacket { world_id, layers_before_0: 1, dt: 1.0, glare: true, ..Default::default() };
        p.indices.extend([id; 64]);
        p.model_uploads.push(frame::ModelUpload { id, vertices: vec![], indices: vec![] });
        p.texture_uploads.push(frame::TextureUpload { id, width: 1, height: 1, mips: vec![vec![0; 4]] });
        p
    }

    #[test]
    fn a_skipped_frame_keeps_uploads_in_order_and_reuses_only_storage() {
        let mut slot = PacketExchange::default();
        let mut current = gpu::CurrentPacket::default();
        let world_id = VfxWorld::new().id();
        slot.publish(packet(world_id, 1));
        slot.extract(&mut current);
        assert!(current.1);
        let old_storage = current.0.indices.as_ptr();
        // The device missed 1, extraction missed 2. Draw 3 with all uploads.
        slot.publish(packet(world_id, 2));
        slot.publish(packet(world_id, 3));
        slot.extract(&mut current);
        assert_eq!(current.0.indices, [3; 64]);
        assert_eq!(current.0.texture_uploads.iter().map(|u| u.id).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(current.0.model_uploads.iter().map(|u| u.id).collect::<Vec<_>>(), [1, 2, 3]);
        let spare = slot.begin();
        assert_eq!(spare.indices.as_ptr(), old_storage);
        assert!(spare.indices.is_empty() && spare.model_uploads.is_empty() && spare.texture_uploads.is_empty());
        assert_eq!(spare.layers_before_0, 0);
        assert!(!spare.glare);
        assert_eq!(spare.dt, 0.0);
        assert_eq!(spare.world_id, VfxWorldId::default());
        // No new packet while paused. Don't schedule another geometry write.
        current.1 = false;
        slot.extract(&mut current);
        assert!(!current.1);
        assert_eq!(current.0.indices, [3; 64]);
    }

    #[test]
    fn a_textureless_world_discards_uploads_from_both_exchange_slots() {
        let mut slot = PacketExchange::default();
        let mut current = gpu::CurrentPacket::default();
        let old_id = VfxWorld::new().id();
        slot.publish(packet(old_id, 1));
        slot.extract(&mut current);
        slot.publish(packet(old_id, 2));

        let mut world = VfxWorld::new();
        let mut next = slot.begin();
        let (textures, models) = world.take_uploads();
        next.texture_uploads = textures;
        next.model_uploads = models;
        let cam = frame::engine_camera(Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::NEG_Z);
        world.build(&cam, &mut next);
        slot.publish(next);
        slot.extract(&mut current);

        assert_ne!(current.0.world_id, old_id);
        assert_eq!(current.0.world_id, world.id());
        assert!(current.0.texture_uploads.is_empty());
        assert_eq!(current.0.model_uploads.iter().map(|u| u.id).collect::<Vec<_>>(), [frame::CUBE_MODEL]);
    }

    #[test]
    fn deferred_batches_of_the_new_world_keep_upload_order() {
        let mut slot = PacketExchange::default();
        let mut current = gpu::CurrentPacket::default();
        slot.publish(packet(VfxWorld::new().id(), 2));
        slot.extract(&mut current);

        let world_id = VfxWorld::new().id();
        slot.publish(packet(world_id, 0));
        slot.publish(packet(world_id, 1));
        slot.extract(&mut current);

        assert_eq!(current.0.world_id, world_id);
        assert_eq!(current.0.texture_uploads.iter().map(|u| u.id).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(current.0.model_uploads.iter().map(|u| u.id).collect::<Vec<_>>(), [0, 1]);
    }
}
