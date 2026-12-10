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
mod gpu;
/// Game models in the scene (monsters, players): docs/tech/render-models.md.
pub mod model;
/// Sky volume textures as GPU 3D textures (no sky shader yet): docs/tech/decor-re/skybox.md.
pub mod sky;
/// Render scale of the 3D scene and its bilinear / FSR 1 upscaling to the window: docs/tech/perf-decor.md.
pub mod upscale;

use bevy::{
    asset::embedded_asset,
    core_pipeline::{
        core_3d::main_transparent_pass_3d, schedule::Core3d, tonemapping::tonemapping, upscaling::upscaling,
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
use frame::{EnvTone, FramePacket, VfxWorld};
use std::sync::atomic::{AtomicBool, Ordering};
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
    ready: Arc<AtomicBool>,
}

impl Default for VfxScene {
    fn default() -> Self {
        VfxScene {
            world: VfxWorld::new(),
            dt: 0.0,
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
            ready: Arc::new(AtomicBool::new(false)),
        }
    }
}

/// Hand-over slot main world -> render world, and the render world's "every pipeline of the loaded effects and of the
/// post chain is compiled" flag back to the main world.
#[derive(Resource, Clone, Default)]
struct PacketSlot(Arc<Mutex<Option<FramePacket>>>, Arc<AtomicBool>);

/// Render-world copy of the readiness flag.
#[derive(Resource, Clone, Default)]
pub(crate) struct PipelinesReady(pub Arc<AtomicBool>);

impl VfxScene {
    /// True once every pipeline the loaded effects can ask for is compiled (the app starts its effect clock then, so
    /// that no early frame is drawn without some particles).
    pub fn pipelines_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }
}

pub struct GamePostPlugin;

impl Plugin for GamePostPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "vfx.wgsl");
        embedded_asset!(app, "post.wgsl");
        embedded_asset!(app, "fsr.wgsl");
        let scene = VfxScene::default();
        let slot = PacketSlot(Default::default(), scene.ready.clone());
        app.add_plugins((ExtractComponentPlugin::<GamePostCamera>::default(), ExtractComponentPlugin::<upscale::UpscaleCamera>::default()))
            .insert_resource(scene)
            .init_resource::<bg::gfx::DecorGfx>()
            .insert_resource(slot.clone())
            .add_systems(PostUpdate, build_packet.after(TransformSystems::Propagate));

        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        GamePostPlugin::add_upscale(render_app);
        render_app
            .insert_resource(PipelinesReady(slot.1.clone()))
            .insert_resource(slot)
            .init_resource::<gpu::CurrentPacket>()
            .add_systems(RenderStartup, gpu::init_gpu)
            .add_systems(ExtractSchedule, extract_packet)
            .add_systems(Render, gpu::prepare_gpu.in_set(RenderSystems::PrepareResources))
            .configure_sets(
                Core3d,
                GamePostSystems.after(main_transparent_pass_3d).before(tonemapping).before(upscaling),
            )
            .add_systems(
                Core3d,
                (gpu::encode_pass, gpu::vfx_pass, gpu::adapt_pass, gpu::tonemap_pass)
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
    cams: Query<&GlobalTransform, (With<Camera3d>, With<GamePostCamera>)>,
) {
    let Some(t) = cams.iter().next() else { return };
    let cam = frame::engine_camera(t.translation(), t.right().into(), t.up().into(), t.forward().into());
    // the emitter billboards (RBDT 4/5/6/8/9) turn during the step: it reads this camera (the fight sets it too)
    scene.world.rt.camera = Some(cam);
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
            // priority: bench variable, then the pack's hour of this weather, then the ENVB key
            time: hour.or(pack_hour).map_or_else(|| fog.map_or(0.0, |f| f.time), |h| h * 3600.0),
            mix: fog.map_or([0.0; 4], |f| [f.v[0], f.v[1], f.v[2], f.v[8]]),
        }
    });
    let mut p = FramePacket { dt: scene.dt, env: Some(env), force_adapt: scene.force_adapt, sky, ..Default::default() };
    let (tex, models) = scene.world.take_uploads_within(if cfg!(target_arch = "wasm32") { 6 * 1024 * 1024 } else { usize::MAX });
    p.texture_uploads = tex;
    p.model_uploads = models;
    p.warm_keys = scene.world.warm.clone();
    scene.world.build(&cam, &mut p);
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
    let mut guard = slot.0.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(old) = guard.take() {
        // a packet that the render world did not take yet: keep its uploads
        let mut tex = old.texture_uploads;
        tex.append(&mut p.texture_uploads);
        p.texture_uploads = tex;
        let mut m = old.model_uploads;
        m.append(&mut p.model_uploads);
        p.model_uploads = m;
    }
    *guard = Some(p);
}

/// ExtractSchedule: the render world takes the newest packet (or keeps the previous one).
fn extract_packet(slot: Extract<Res<PacketSlot>>, mut current: ResMut<gpu::CurrentPacket>) {
    let next = slot.0.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(p) = next {
        current.0 = p;
    } else {
        current.0.texture_uploads.clear();
        current.0.model_uploads.clear();
    }
}
