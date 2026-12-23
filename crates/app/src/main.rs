//! xivsim app. Current content: the VFX viewer (`--vfx`) on a neutral lit ground with a reference capsule, rendered
//! with the game's frame order (`xivsim_render::GamePostPlugin`: scene -> effects 7..0 -> adaptation -> game tone map
//! -> UI), and a frame-time readout in the log.
//!
//! Command line (native; the web build reads the same options from the page URL, `?vfx=<path>&count=8&loop`):
//!   --vfx <game path>          effect to play, e.g. vfx/monster/m0361/eff/m0361sp_16c0t.avfx
//!   --pack <dir>               pack directory (default packs/tea; web: ../packs/tea); files are read from <dir>/game/
//!   --loop                     start the effect again when it ends
//!   --count <N>                N copies of the effect on a grid (spacing --spacing, default 8 yalm)
//!   --start-after <s>          real seconds before the first spawn (default 1.5: pipelines compile first)
//!   --fixed-fps <F>            effect clock = 1/F s per rendered frame (deterministic; default: real time)
//!   --env <id>                 active ENVB entry (2, 105, 71, 72, 108, 132; default 2)
//!   --adapt <A>                force the adaptation A (default: measured, the game's behaviour)
//!   --cam-dist <d> --cam-pitch <deg> --cam-yaw <deg> --look-y <y> --fov <deg>   viewer camera (engine space, yalm;
//!                              yaw 0 = behind an actor facing +Z)
//!   --feet <fx>,<fy>           re-aim the view so the actor's feet land at this frame fraction (reference captures)
//!   --vfx a,b,c                (comma list) a salvo: every effect x --count copies, each restarting on its own with --loop
//!   --exit-after <seconds>     quit after this many seconds (prints the run summary first)
//!   --size <W>x<H>             window size in physical pixels (default 1280x720)
//!   --screenshot <file.png>    save one screenshot (at --shot-at <effect seconds>, default 3 s of real time)
//!   --shot <t>:<file.png>      screenshot when the effect clock reaches t seconds (repeatable)
//!   --gpu-timings              add Bevy's RenderDiagnosticsPlugin and log per-pass GPU times

#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(windows)]
mod windows_log;
#[cfg(any(windows, target_os = "linux"))]
mod window_icon;

use bevy::{
    camera::Hdr,
    core_pipeline::schedule::Core3d,
    prelude::*,
    render::{view::Msaa, view::Tonemapping, RenderApp},
    window::{PresentMode, WindowResolution},
};
use std::sync::{Arc, Mutex};
use xivsim_render::{frame::EnvTone, GamePostCamera, GamePostPlugin, GamePostSystems, VfxScene};
use xivsim_xivformats::avfx::AvfxFile;
use xivsim_xivformats::tex::TexFile;
use xivsim_xvfx::instance::SpawnParams;
use xivsim_xvfx::math::{Vec3 as EVec3, Xform};

/// Playable fight (`--phase N` / `--full-pull`), docs/tech/app-game.md.
mod game;

mod plugin_ui;

/// The interface (kit, HUD, timeline, home board), docs/tech/ui.md.
mod ui;

/// The screens (home board, fight) in one window.
mod shell;

/// Memory probe (feature `memstat`, docs/tech/perf.md).
#[cfg(feature = "memstat")]
mod memstat;
#[cfg(feature = "memstat")]
#[global_allocator]
static ALLOC: memstat::Counting = memstat::Counting;

/// Frames before this many seconds are ignored by the run summary (shader compilation, pipeline creation, window setup).
const WARMUP_SECS: f64 = 2.0;

#[derive(Resource, Clone)]
struct RunConfig {
    exit_after: Option<f64>,
    width: u32,
    height: u32,
    gpu_timings: bool,
    vfx: Option<String>,
    pack: String,
    looping: bool,
    count: u32,
    /// Real seconds before the first spawn (warm-up).
    start_after: f64,
    spacing: f32,
    fixed_fps: Option<f64>,
    env: u32,
    adapt: f32,
    cam_dist: f32,
    cam_pitch: f32,
    cam_yaw: f32,
    look_y: f32,
    /// Height of the effect host above the floor (`--host-y`: an effect bound at a head / weapon; the floor stays 0)
    host_y: f32,
    fov: f32,
    /// Frame fraction (x, y) where the actor's feet must land (re-aims the view; `--feet 0.556,0.85`).
    feet: Option<(f32, f32)>,
    /// Effect clock (seconds) at which the effect stops advancing.
    freeze_at: Option<f64>,
    /// (effect seconds, path); a plain --screenshot uses real seconds (negative key = real time).
    shots: Vec<(f64, String)>,
    /// `--dump-packets`: log a checksum of every frame packet, and every draw record once frozen (backend comparison).
    dump_packets: bool,
}

impl RunConfig {
    fn from_args() -> Self {
        let mut cfg = RunConfig {
            exit_after: None,
            width: 1280,
            height: 720,
            gpu_timings: false,
            vfx: None,
            pack: if cfg!(target_arch = "wasm32") { "../packs/tea".into() } else { "packs/tea".into() },
            looping: false,
            count: 1,
            start_after: 1.5,
            spacing: 8.0,
            fixed_fps: None,
            env: 2,
            adapt: 0.0,
            // Default view: the sim's isolated-effect gallery camera `--xcam=0,40,70 --xlook=0,3,0` in sim units
            // (REF/vfx_perf.md:4), divided by YALM = 2.3. Eye (0, 17.39, 30.43), target (0, 1.30, 0),
            // distance 34.42, pitch 27.87 deg, on +Z, yaw 180.
            cam_dist: 34.42,
            cam_pitch: 27.87,
            cam_yaw: 180.0,
            look_y: 1.3,
            host_y: 0.0,
            // vertical FOV 45 deg: the value cmp_refs.json ASSUMES for the game captures (brief section 6.1)
            fov: 45.0,
            feet: None,
            freeze_at: None,
            shots: Vec::new(),
            dump_packets: false,
        };
        // `std::env::args` is empty on wasm32-unknown-unknown: the web build reads the same options from the page URL.
        #[cfg(target_arch = "wasm32")]
        let args: Vec<String> = {
            let search = web_sys::window().and_then(|w| w.location().search().ok()).unwrap_or_default();
            let mut args = vec![String::new()];
            for pair in search.trim_start_matches('?').split('&').filter(|p| !p.is_empty()) {
                let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                args.push(format!("--{k}"));
                if !v.is_empty() {
                    args.push(js_sys::decode_uri_component(v).ok().and_then(|s| s.as_string()).unwrap_or_else(|| v.to_string()));
                }
            }
            args
        };
        #[cfg(not(target_arch = "wasm32"))]
        let args: Vec<String> = std::env::args().collect();
        let mut shot_path: Option<String> = None;
        let mut shot_at: Option<f64> = None;
        let mut i = 1;
        while i < args.len() {
            let value = args.get(i + 1).cloned().unwrap_or_default();
            let flag = |cfg: &mut RunConfig, name: &str| match name {
                "--gpu-timings" => cfg.gpu_timings = true,
                "--loop" => cfg.looping = true,
                "--dump-packets" => cfg.dump_packets = true,
                _ => {}
            };
            match args[i].as_str() {
                "--gpu-timings" | "--loop" | "--dump-packets" => {
                    flag(&mut cfg, &args[i].clone());
                    i += 1;
                    continue;
                }
                "--exit-after" => cfg.exit_after = value.parse().ok(),
                "--screenshot" => shot_path = Some(value),
                "--shot-at" => shot_at = value.parse().ok(),
                "--shot" => {
                    if let Some((t, p)) = value.split_once(':') {
                        if let Ok(t) = t.parse() {
                            cfg.shots.push((t, p.to_string()));
                        }
                    }
                }
                // several effects (a "salvo") separated by commas
                "--vfx" => cfg.vfx = Some(value),
                "--pack" => cfg.pack = value,
                "--count" => cfg.count = value.parse().unwrap_or(1).max(1),
                "--start-after" => cfg.start_after = value.parse().unwrap_or(cfg.start_after),
                "--spacing" => cfg.spacing = value.parse().unwrap_or(cfg.spacing),
                "--fixed-fps" => cfg.fixed_fps = value.parse().ok().filter(|f: &f64| *f > 0.0),
                "--env" => cfg.env = value.parse().unwrap_or(cfg.env),
                "--adapt" => cfg.adapt = value.parse().unwrap_or(0.0),
                "--cam-dist" => cfg.cam_dist = value.parse().unwrap_or(cfg.cam_dist),
                "--cam-pitch" => cfg.cam_pitch = value.parse().unwrap_or(cfg.cam_pitch),
                "--cam-yaw" => cfg.cam_yaw = value.parse().unwrap_or(cfg.cam_yaw),
                "--look-y" => cfg.look_y = value.parse().unwrap_or(cfg.look_y),
                "--host-y" => cfg.host_y = value.parse().unwrap_or(cfg.host_y),
                "--fov" => cfg.fov = value.parse().unwrap_or(cfg.fov),
                "--freeze-at" => cfg.freeze_at = value.parse().ok(),
                "--feet" => {
                    if let Some((x, y)) = value.split_once(',') {
                        if let (Ok(x), Ok(y)) = (x.parse(), y.parse()) {
                            cfg.feet = Some((x, y));
                        }
                    }
                }
                "--size" => {
                    if let Some((w, h)) = value.split_once('x') {
                        cfg.width = w.parse().unwrap_or(cfg.width);
                        cfg.height = h.parse().unwrap_or(cfg.height);
                    }
                }
                _ => {
                    i += 1;
                    continue;
                }
            }
            i += 2;
        }
        if let Some(p) = shot_path {
            // without --shot-at: 3 s of real time (the phase-0 behaviour); with it: effect seconds
            cfg.shots.push((shot_at.unwrap_or(-3.0), p));
        }
        cfg
    }
}

fn default_plugins() -> bevy::app::PluginGroupBuilder {
    use bevy::app::PluginGroup;
    let plugins = DefaultPlugins.build();
    #[cfg(windows)]
    let plugins = windows_log::configure(plugins);
    #[cfg(any(windows, target_os = "linux"))]
    let plugins = plugins.add(window_icon::WindowIcon);
    plugins
}

fn main() -> AppExit {
    #[cfg(not(target_arch = "wasm32"))]
    if std::env::args().nth(1).as_deref() == Some("--check-plugins") {
        return if plugin_ui::runtime::check(&std::env::args().skip(2).collect::<Vec<_>>()) {
            AppExit::Success
        } else {
            AppExit::error()
        };
    }
    #[cfg(windows)]
    windows_log::init();
    #[cfg(target_arch = "wasm32")]
    {
        unsafe extern "C" {
            fn __wasm_call_ctors();
        }
        // SAFETY: wasm-ld supplies this initializer. wasm-bindgen starts main once per
        // instance, including the SqPack worker. Register Bevy's inventory before either
        // path can use it. The explicit call also keeps wasm-ld from running the entire
        // constructor list on every JS-to-Wasm callback (inventory 0.3, WebAssembly).
        unsafe { __wasm_call_ctors() };
    }
    // The local SqPack reader reuses this module in a worker. Only the page owns a window.
    #[cfg(target_arch = "wasm32")]
    if web_sys::window().is_none() {
        return AppExit::Success;
    }
    #[cfg(target_arch = "wasm32")]
    if game::web_preview::requested() {
        game::web_preview::run();
        return AppExit::Success;
    }
    game::bench::mark("main");
    // converted skins of the library (`--import-skin <folder>`, `--delete-skin <id>`): no window
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(code) = game::skinshare::folder::cli_manage() {
        std::process::exit(code);
    }
    // files of the assembled default players copied into the common pack (`--collect-assembled-players <packs>`, no window)
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(code) = game::actors::collect_assembled::cli() {
        std::process::exit(code);
    }
    // model viewer (`--model <key>`, docs/tech/render-models.md)
    if game::actors::viewer::requested() {
        game::actors::viewer::run();
        return AppExit::Success;
    }
    // component gallery of the interface (`--ui-gallery`, docs/tech/ui.md)
    if ui::gallery::requested() {
        ui::gallery::run();
        return AppExit::Success;
    }
    // the fight straight away (`--phase` / `--full-pull` / `--join`), or the home board (no screen asked, or `--home`):
    // one window, one app, the screens follow each other in it (shell.rs, docs/tech/ui.md)
    if game::requested() {
        return match game::args::GameArgs::parse() {
            Ok(a) => shell::run(shell::Start::Fight(Box::new(a))),
            Err(e) => {
                #[cfg(windows)]
                windows_log::startup_error(&e);
                #[cfg(not(windows))]
                eprintln!("xivsim: {e}");
                std::process::exit(2);
            }
        };
    }
    if ui::home::requested() {
        return shell::run(shell::Start::Home);
    }
    let cfg = RunConfig::from_args();
    let gpu_timings = cfg.gpu_timings;

    let mut app = App::new();
    app.add_plugins(default_plugins().set(WindowPlugin {
        primary_window: Some(game::args::window(Window {
            title: "xivsim".into(),
            // VSync off natively. In a browser the frame rate is driven by requestAnimationFrame whatever this says.
            present_mode: PresentMode::AutoNoVsync,
            // Scale factor forced to 1 so the size is the real number of rendered pixels.
            resolution: WindowResolution::new(cfg.width, cfg.height).with_scale_factor_override(1.0),
            canvas: Some("#xivsim".into()),
            fit_canvas_to_parent: true,
            ..default()
        })),
        ..default()
    }))
    .add_plugins(GamePostPlugin)
    .insert_resource(cfg)
    .insert_resource(ClearColor(Color::srgb(0.10, 0.09, 0.085)))
    .init_resource::<FrameStats>()
    .init_resource::<Player>()
    .add_systems(Startup, (setup, start_loading))
    .add_systems(Update, (poll_loading, drive_vfx, take_screenshots, frame_stats).chain());

    if gpu_timings {
        app.add_plugins(bevy::render::diagnostic::RenderDiagnosticsPlugin).add_systems(Update, log_pass_timings);
    }

    // UI stays after the game post chain (Bevy's ui_pass already runs after PostProcess; explicit for clarity).
    app.sub_app_mut(RenderApp).configure_sets(Core3d, GamePostSystems.before(bevy::ui_render::ui_pass));

    app.run()
}

/// Engine-space point (left-handed) -> Bevy world (right-handed): z mirrored (xivsim_render::frame::mirror).
fn to_bevy(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, -z)
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    cfg: Res<RunConfig>,
    mut scene: ResMut<VfxScene>,
) {
    if let Some(env) = EnvTone::of(cfg.env) {
        scene.env = env;
    } else {
        warn!("XIVSIM_VFX unknown ENVB entry {}, keeping 2", cfg.env);
    }
    scene.force_adapt = cfg.adapt;
    scene.dump_hash = cfg.dump_packets;

    let (p, y) = (cfg.cam_pitch.to_radians(), cfg.cam_yaw.to_radians());
    let target = Vec3::new(0.0, cfg.look_y, 0.0);
    // engine offset: yaw 0 = camera on -Z looking +Z
    let eye = target + to_bevy(cfg.cam_dist * y.sin() * p.cos(), cfg.cam_dist * p.sin(), -cfg.cam_dist * y.cos() * p.cos());
    let mut cam_tf = Transform::from_translation(eye).looking_at(target, Vec3::Y);
    if let Some((fx, fy)) = cfg.feet {
        // Re-aim the view (the eye stays put) until the actor's feet (world origin) land on the frame fraction
        // (fx, fy): pinhole projection for the comparison camera,
        // vertical FOV `cfg.fov`.
        let (w, h) = (cfg.width as f32, cfg.height as f32);
        let f_px = (h * 0.5) / (cfg.fov.to_radians() * 0.5).tan();
        let mut aim = target;
        for _ in 0..12 {
            let tf = Transform::from_translation(eye).looking_at(aim, Vec3::Y);
            let local = tf.to_matrix().inverse().transform_point3(Vec3::ZERO);
            if local.z >= 0.0 {
                break;
            }
            let got = Vec2::new(w * 0.5 + f_px * local.x / -local.z, h * 0.5 - f_px * local.y / -local.z);
            let want = Vec2::new(fx * w, fy * h);
            let d = (want - got) * (eye - aim).length() / f_px;
            // feet too far left (got.x < want.x): turn the view left, i.e. move the aim point left
            aim += -*tf.right() * d.x + *tf.up() * d.y;
        }
        cam_tf = Transform::from_translation(eye).looking_at(aim, Vec3::Y);
    }
    commands.spawn((
        Camera3d { depth_texture_usages: GamePostCamera::depth_usages().into(), ..default() },
        Projection::Perspective(PerspectiveProjection { fov: cfg.fov.to_radians(), ..default() }),
        Hdr,
        // the game's tone map replaces Bevy's (GamePostPlugin)
        Tonemapping::None,
        bevy::core_pipeline::tonemapping::DebandDither::Disabled,
        // the game does not use MSAA
        Msaa::Off,
        GamePostCamera,
        cam_tf,
    ));

    // Neutral comparison stage. The reference mirrors X, Bevy mirrors Z.
    // Converting the light's yaw between the two frames adds a half turn about Y.
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(400.0, 400.0))),
        MeshMaterial3d(materials.add(StandardMaterial { base_color: Color::srgb(0.16, 0.14, 0.12), perceptual_roughness: 1.0, ..default() })),
    ));
    commands.spawn((
        Mesh3d(meshes.add(Capsule3d::new(0.3, 1.7 - 0.6))),
        MeshMaterial3d(materials.add(StandardMaterial { base_color: Color::srgb(0.8, 0.55, 0.3), ..default() })),
        Transform::from_xyz(0.0, 0.85, 0.0),
    ));
    commands.spawn((
        DirectionalLight { illuminance: 10_000.0, shadow_maps_enabled: false, ..default() },
        Transform::from_rotation(Quat::from_euler(EulerRot::YXZ, 210f32.to_radians(), -50f32.to_radians(), 0.0)),
    ));
}

/// Effect loading state (native: synchronous at startup; web: fetched over HTTP).
type Loaded = Result<(String, AvfxFile, Vec<(String, Option<TexFile>)>), String>;

#[derive(Resource, Default)]
struct Player {
    inbox: Arc<Mutex<Vec<Loaded>>>,
    /// Loaded effects (indices in the VfxScene), and how many were requested (`--vfx a,b,c` = a salvo).
    effects: Vec<usize>,
    expected: usize,
    /// Effect clock (seconds since the current run started) and run count.
    clock: f64,
    runs: u32,
    started: bool,
    frozen: bool,
}

fn start_loading(cfg: Res<RunConfig>, mut player: ResMut<Player>) {
    let Some(list) = cfg.vfx.clone() else { return };
    let paths: Vec<String> = list.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    player.expected = paths.len();
    let inbox = player.inbox.clone();
    #[cfg(not(target_arch = "wasm32"))]
    {
        let src = xivsim_xivformats::DirSource::new(format!("{}/game", cfg.pack));
        for path in paths {
            let r = (|| -> Result<_, String> {
                let file = AvfxFile::load(&src, &path).map_err(|e| format!("{path}: {e}"))?;
                let tex = file
                    .textures
                    .iter()
                    .map(|t| (t.clone(), TexFile::load(&src, t).map_err(|e| warn!("XIVSIM_VFX texture {t}: {e}")).ok()))
                    .collect();
                Ok((path.clone(), file, tex))
            })();
            inbox.lock().unwrap().push(r);
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        let base = format!("{}/game", cfg.pack.trim_end_matches('/'));
        wasm_bindgen_futures::spawn_local(async move {
            for path in paths {
                let r = web::load(&base, &path).await;
                inbox.lock().unwrap().push(r);
            }
        });
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    use super::*;
    use wasm_bindgen::JsCast;

    async fn fetch(url: &str) -> Result<Vec<u8>, String> {
        let window = web_sys::window().ok_or("no window")?;
        let resp = wasm_bindgen_futures::JsFuture::from(window.fetch_with_str(url)).await.map_err(|e| format!("{url}: {e:?}"))?;
        let resp: web_sys::Response = resp.dyn_into().map_err(|_| format!("{url}: not a Response"))?;
        if !resp.ok() {
            return Err(format!("{url}: HTTP {}", resp.status()));
        }
        let buf = wasm_bindgen_futures::JsFuture::from(resp.array_buffer().map_err(|e| format!("{url}: {e:?}"))?)
            .await
            .map_err(|e| format!("{url}: {e:?}"))?;
        Ok(js_sys::Uint8Array::new(&buf).to_vec())
    }

    /// Fetches `<base>/<path>` and every texture it names (paths are lower case, '/', like DirSource).
    pub async fn load(base: &str, path: &str) -> Loaded {
        let p = path.to_ascii_lowercase().replace('\\', "/");
        let bytes = fetch(&format!("{base}/{p}")).await?;
        let file = AvfxFile::parse(&bytes).map_err(|e| format!("{path}: {e}"))?;
        let mut tex = Vec::new();
        for t in &file.textures {
            let tp = t.to_ascii_lowercase().replace('\\', "/");
            let parsed = match fetch(&format!("{base}/{tp}")).await {
                Ok(b) => TexFile::parse(&b).map_err(|e| e.to_string()),
                Err(e) => Err(e),
            };
            if let Err(e) = &parsed {
                warn!("XIVSIM_VFX texture {t}: {e}");
            }
            tex.push((t.clone(), parsed.ok()));
        }
        Ok((path.to_string(), file, tex))
    }
}

fn poll_loading(mut player: ResMut<Player>, mut scene: ResMut<VfxScene>) {
    let batch: Vec<Loaded> = std::mem::take(&mut *player.inbox.lock().unwrap());
    for next in batch {
        match next {
        Err(e) => {
            error!("XIVSIM_VFX load failed: {e}");
            player.expected = player.expected.saturating_sub(1);
        }
        Ok((path, file, tex)) => {
            let idx = scene.world.add(&path, file, tex);
            let e = &scene.world.effects[idx];
            info!(
                "XIVSIM_VFX loaded {path}: {} particles, {} emitters, {} textures, {} models",
                e.def.particles.len(),
                e.def.emitters.len(),
                e.def.file.textures.len(),
                e.def.file.models.len()
            );
            for (t, why) in &scene.world.texture_errors {
                warn!("XIVSIM_VFX texture not usable: {t}: {why}");
            }
            player.effects.push(idx);
        }
        }
    }
}

/// Spawns the copies (grid, engine space), steps the effect clock, restarts on `--loop`.
fn drive_vfx(cfg: Res<RunConfig>, real: Res<Time<Real>>, mut player: ResMut<Player>, mut scene: ResMut<VfxScene>) {
    // wait until every effect of the salvo is loaded (pipelines_ready covers all loaded effects)
    if player.effects.is_empty() || player.effects.len() < player.expected {
        scene.dt = 0.0;
        return;
    }
    let effects = player.effects.clone();
    // first start after the warm-up (pipelines compile during the first frames; captures must not race them)
    if !player.started && (real.elapsed_secs_f64() < cfg.start_after || !scene.pipelines_ready()) {
        scene.dt = 0.0;
        return;
    }
    // `count` copies of every effect, on one grid (effect k, copy i = slot k * count + i)
    let spawn_effect = |scene: &mut VfxScene, k: usize| {
        let n = cfg.count;
        let total = n * effects.len() as u32;
        let side = (total as f32).sqrt().ceil() as u32;
        for i in 0..n {
            let slot = k as u32 * n + i;
            let (gx, gz) = ((slot % side) as f32, (slot / side) as f32);
            let off = (side as f32 - 1.0) * 0.5;
            let host = Xform::new(Default::default(), EVec3::new((gx - off) * cfg.spacing, cfg.host_y, (gz - off) * cfg.spacing));
            scene.world.spawn(effects[k], SpawnParams { host, ..Default::default() });
        }
    };
    if !player.started {
        for k in 0..effects.len() {
            spawn_effect(&mut scene, k);
        }
        player.started = true;
        player.clock = 0.0;
        player.runs = 1;
    } else if cfg.looping {
        // each effect of the salvo restarts on its own once its copies are gone
        let mut respawned = false;
        for k in 0..effects.len() {
            if !scene.world.playing.values().any(|&e| e == effects[k]) {
                spawn_effect(&mut scene, k);
                respawned = true;
            }
        }
        if respawned {
            player.runs += 1;
            if effects.len() == 1 {
                player.clock = 0.0;
            }
        }
    }
    // --freeze-at: once the effect clock reaches t the effect stops advancing (deterministic captures, also on the web)
    if let Some(t) = cfg.freeze_at {
        if player.clock >= t - 1e-6 {
            if !player.frozen {
                player.frozen = true;
                info!("XIVSIM_FROZEN effect_t={:.4}", player.clock);
                scene.dump_detail = cfg.dump_packets;
            }
            scene.dt = 0.0;
            return;
        }
    }
    let dt = cfg.fixed_fps.map(|f| 1.0 / f).unwrap_or_else(|| real.delta_secs_f64());
    let started = bevy::platform::time::Instant::now();
    scene.world.step(dt);
    scene.step_us = started.elapsed().as_micros() as u32;
    scene.dt = dt as f32;
    player.clock += dt;
}

#[cfg(not(target_arch = "wasm32"))]
fn take_screenshots(real: Res<Time<Real>>, player: Res<Player>, mut cfg: ResMut<RunConfig>, mut commands: Commands) {
    use bevy::render::view::screenshot::{save_to_disk, Screenshot};
    let now_real = real.elapsed_secs_f64();
    let clock = player.clock;
    let started = player.started;
    let mut keep = Vec::new();
    for (t, path) in cfg.shots.drain(..) {
        let due = if t < 0.0 { now_real >= -t } else { started && clock >= t - 1e-6 };
        if due {
            info!("XIVSIM_SCREENSHOT {path} effect_t={clock:.3} real_t={now_real:.3}");
            commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
        } else {
            keep.push((t, path));
        }
    }
    cfg.shots = keep;
}

#[cfg(target_arch = "wasm32")]
fn take_screenshots() {}

/// Logs, once per second, the render diagnostics of our passes (paths created by `RenderDiagnosticsPlugin` from each
/// `time_span` name).
fn log_pass_timings(store: Res<bevy::diagnostic::DiagnosticsStore>, real: Res<Time<Real>>, mut last: Local<f64>) {
    let now = real.elapsed_secs_f64();
    if now - *last < 1.0 {
        return;
    }
    *last = now;
    for d in store.iter() {
        let path = d.path().as_str();
        if path.contains("xivsim_") || path.contains("main_opaque") {
            if let Some(avg) = d.average() {
                info!("XIVSIM_PASS {path} avg {avg:.4}");
            }
        }
    }
}

#[derive(Resource, Default)]
struct FrameStats {
    window_frames: u32,
    window_secs: f64,
    window_max: f64,
    run_frames: u64,
    run_secs: f64,
    run_max: f64,
    run_step_us: u64,
    run_build_us: u64,
    summary_printed: bool,
}

/// Frame time = `Time<Real>` delta (wall clock between two `Update`s), averaged per second, plus the VFX CPU costs.
fn frame_stats(
    real: Res<Time<Real>>,
    cfg: Res<RunConfig>,
    scene: Res<VfxScene>,
    player: Res<Player>,
    windows: Query<&Window>,
    mut stats: ResMut<FrameStats>,
    mut commands: Commands,
) {
    let dt = real.delta_secs_f64();
    let elapsed = real.elapsed_secs_f64();
    if dt <= 0.0 {
        return;
    }
    stats.window_frames += 1;
    stats.window_secs += dt;
    stats.window_max = stats.window_max.max(dt);
    let s = scene.last_stats;
    if elapsed > WARMUP_SECS {
        stats.run_frames += 1;
        stats.run_secs += dt;
        stats.run_max = stats.run_max.max(dt);
        stats.run_step_us += u64::from(scene.step_us);
        stats.run_build_us += u64::from(s.build_us);
    }
    if stats.window_secs >= 1.0 {
        let avg_ms = 1000.0 * stats.window_secs / stats.window_frames as f64;
        let size = windows.iter().next().map(|w| format!("{}x{}", w.physical_width(), w.physical_height())).unwrap_or_default();
        info!(
            "XIVSIM_FRAME {avg_ms:.3} ms avg ({:.0} fps), max {:.3} ms, {size}; vfx: effects {} draws {} items {} vertices {} step {:.3} ms build {:.3} ms clock {:.2} s run {}",
            1000.0 / avg_ms,
            1000.0 * stats.window_max,
            s.effects,
            s.draws,
            s.items,
            s.vertices,
            scene.step_us as f64 / 1000.0,
            s.build_us as f64 / 1000.0,
            player.clock,
            player.runs
        );
        stats.window_frames = 0;
        stats.window_secs = 0.0;
        stats.window_max = 0.0;
    }
    if let Some(limit) = cfg.exit_after {
        if elapsed >= limit && !stats.summary_printed {
            stats.summary_printed = true;
            let n = stats.run_frames.max(1) as f64;
            let avg_ms = if stats.run_frames > 0 { 1000.0 * stats.run_secs / n } else { 0.0 };
            info!(
                "XIVSIM_SUMMARY frames={} avg_frame_ms={avg_ms:.3} avg_fps={:.1} max_frame_ms={:.3} step_ms={:.3} build_ms={:.3} count={} vfx={} (first {WARMUP_SECS} s excluded)",
                stats.run_frames,
                if avg_ms > 0.0 { 1000.0 / avg_ms } else { 0.0 },
                1000.0 * stats.run_max,
                stats.run_step_us as f64 / n / 1000.0,
                stats.run_build_us as f64 / n / 1000.0,
                cfg.count,
                cfg.vfx.as_deref().unwrap_or("-")
            );
            commands.write_message(AppExit::Success);
        }
    }
}
