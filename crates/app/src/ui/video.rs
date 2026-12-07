//! Video and graphics settings (docs/tech/ui.md "Réglages vidéo"): the FPS counter, the frame limit, vertical sync,
//! windowed / borderless full screen, the window size, and the graphics quality preset. The choices live in
//! [`UiSettings`] (kept on this machine like the others); the selectors of the home board and of the pause menu list
//! them through [`choices`] / [`pick`]; [`VideoPlugin`] applies them to the window, the frame loop and the lights.
//!
//! Quality presets act on what exists today: the shadows of the placeholder lighting (`StandardMaterial` meshes; the
//! game's own models and level have their shaders) and the [`GraphicsQuality`] resource, which the effect layer
//! (`game/fx`) will read for its density: `vfx_density` is 1.0 at the highest preset. Nothing here touches the effects.

use bevy::light::{CascadeShadowConfigBuilder, DirectionalLightShadowMap};
use bevy::prelude::*;
#[cfg(not(target_arch = "wasm32"))]
use bevy::window::{MonitorSelection, PresentMode, PrimaryWindow, WindowMode};
use xivsim_sim_core::TextArg;

use crate::game::arena::Decor;

use super::kit::text::{text, Style, Tr};
use super::kit::theme::THEMES;
use super::kit::Theme;
use super::settings::UiSettings;

/// One video setting, as a selector of a settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vid {
    /// interface theme (`kit::theme::THEMES`)
    Theme,
    ShowFps,
    FpsLimit,
    VSync,
    WindowMode,
    WindowSize,
    Quality,
    Decor,
    /// label above the players: job icon | role sigil
    PlateLabel,
    /// sound effects on / off (`game::audio`)
    Sound,
    /// general volume of the sound effects
    SoundVolume,
}

/// Volume steps offered (percent).
pub const VOLUMES: [u8; 11] = [0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100];

impl Vid {
    /// The settings of this build, in the order of the pages (a browser owns its frame loop, window and size).
    pub fn all() -> Vec<Vid> {
        let mut v = vec![Vid::Theme, Vid::ShowFps];
        if cfg!(not(target_arch = "wasm32")) {
            v.extend([Vid::FpsLimit, Vid::VSync, Vid::WindowMode, Vid::WindowSize]);
        }
        v.extend([Vid::Quality, Vid::Decor, Vid::PlateLabel, Vid::Sound, Vid::SoundVolume]);
        v
    }

    /// The settings of the "Graphical settings" page (screen, quality, scenery); the rest is the "Settings" page's.
    pub fn graphics() -> Vec<Vid> {
        Vid::all().into_iter().filter(|v| !matches!(v, Vid::Theme | Vid::PlateLabel | Vid::Sound | Vid::SoundVolume)).collect()
    }

    /// The interface settings that live with the game's ones on the "Settings" page.
    pub fn interface() -> Vec<Vid> {
        vec![Vid::Theme, Vid::PlateLabel, Vid::Sound, Vid::SoundVolume]
    }

    /// Interface key of the setting's name.
    pub fn label(self) -> &'static str {
        match self {
            Vid::Theme => "ui-vid-theme",
            Vid::ShowFps => "ui-vid-fps-counter",
            Vid::FpsLimit => "ui-vid-fps-limit",
            Vid::VSync => "ui-vid-vsync",
            Vid::WindowMode => "ui-vid-mode",
            Vid::WindowSize => "ui-vid-size",
            Vid::Quality => "ui-vid-quality",
            Vid::Decor => "ui-vid-decor",
            Vid::PlateLabel => "ui-vid-plate",
            Vid::Sound => "ui-vid-sound",
            Vid::SoundVolume => "ui-vid-volume",
        }
    }
}

/// Frame limits offered (0 = none).
pub const LIMITS: [u16; 6] = [0, 30, 60, 120, 144, 240];
/// Window sizes offered when the screen's modes are not known (a browser, or before the first frame).
const FALLBACK_SIZES: [(u32, u32); 4] = [(1280, 720), (1600, 900), (1920, 1080), (2560, 1440)];
/// Smallest window the interface is laid out for.
#[cfg(not(target_arch = "wasm32"))]
const MIN_SIZE: (u32, u32) = (1280, 720);

/// The sizes the monitor offers (its video modes, 4K included, no ceiling), filled by `read_monitor`; the selector
/// ([`choices`]) has no world access, so the list lives here.
static MONITOR_SIZES: std::sync::Mutex<Vec<(u32, u32)>> = std::sync::Mutex::new(Vec::new());

/// The window sizes of the selector: the monitor's modes (ascending, no duplicate), plus the one saved in the settings
/// when the screen does not list it. The setting's own entry 0 ("as launched") comes before them.
pub fn sizes(s: &UiSettings) -> Vec<(u32, u32)> {
    let mut v = MONITOR_SIZES.lock().map(|m| m.clone()).unwrap_or_default();
    if v.is_empty() {
        v = FALLBACK_SIZES.to_vec();
    }
    if s.window_w > 0 && s.window_h > 0 && !v.contains(&(s.window_w, s.window_h)) {
        v.push((s.window_w, s.window_h));
    }
    v.sort_unstable();
    v
}

/// Sizes of every video mode of a monitor, ascending, without duplicates, from [`MIN_SIZE`] up.
#[cfg(not(target_arch = "wasm32"))]
pub fn mode_sizes(monitor: &bevy::window::Monitor) -> Vec<(u32, u32)> {
    let mut v: Vec<(u32, u32)> = monitor.video_modes.iter().map(|m| (m.physical_size.x, m.physical_size.y)).collect();
    v.push((monitor.physical_width, monitor.physical_height));
    v.retain(|&(w, h)| w >= MIN_SIZE.0 && h >= MIN_SIZE.1);
    v.sort_unstable();
    v.dedup();
    v
}

/// Keeps [`MONITOR_SIZES`] in step with the monitor the window is on (and the others, for a window moved there).
#[cfg(not(target_arch = "wasm32"))]
fn read_monitor(monitors: Query<(&bevy::window::Monitor, Has<bevy::window::PrimaryMonitor>)>, mut seen: Local<usize>) {
    let n = monitors.iter().count();
    if n == 0 || n == *seen {
        return;
    }
    *seen = n;
    let primary = monitors.iter().find(|(_, p)| *p).or_else(|| monitors.iter().next());
    if let (Some((m, _)), Ok(mut slot)) = (primary, MONITOR_SIZES.lock()) {
        *slot = mode_sizes(m);
        info!("XIVSIM_VIDEO monitor {}x{}, {} window sizes offered: {:?}", m.physical_width, m.physical_height, slot.len(), *slot);
    }
}
/// Quality presets: low, medium, high.
pub const QUALITIES: usize = 3;

/// Every choice of a setting (their texts) and the current one.
pub fn choices(vid: Vid, tr: &Tr, s: &UiSettings) -> (Vec<String>, usize) {
    let on_off = |on: bool| (vec![tr.t("ui-set-opt-off"), tr.t("ui-set-opt-on")], on as usize);
    match vid {
        Vid::Theme => {
            let offered = super::kit::theme::offered();
            (offered.iter().map(|t| tr.t(&Theme::name_key(t))).collect(), offered.iter().position(|t| *t == s.theme).unwrap_or(0))
        }
        Vid::ShowFps => on_off(s.show_fps),
        Vid::VSync => on_off(s.vsync),
        Vid::FpsLimit => {
            let items = LIMITS.iter().map(|&l| if l == 0 { tr.t("ui-vid-unlimited") } else { tr.ta("ui-vid-fps", vec![("n", TextArg::Int(l as i64))]) }).collect();
            (items, LIMITS.iter().position(|&l| l == s.fps_limit).unwrap_or(0))
        }
        Vid::WindowMode => (vec![tr.t("ui-vid-windowed"), tr.t("ui-vid-borderless")], s.fullscreen as usize),
        Vid::WindowSize => {
            let list = sizes(s);
            let mut items = vec![tr.t("ui-vid-size-auto")];
            items.extend(list.iter().map(|(w, h)| format!("{w} x {h}")));
            (items, list.iter().position(|&z| z == (s.window_w, s.window_h)).map(|i| i + 1).unwrap_or(0))
        }
        Vid::Quality => ((0..QUALITIES).map(|i| tr.t(&format!("ui-vid-q-{i}"))).collect(), (s.quality as usize).min(QUALITIES - 1)),
        Vid::Decor => (vec![tr.t("ui-vid-decor-full"), tr.t("ui-vid-decor-arena")], s.decor_arena as usize),
        Vid::PlateLabel => (vec![tr.t("ui-vid-plate-icon"), tr.t("ui-vid-plate-role")], s.plate_role as usize),
        Vid::Sound => on_off(s.sound_on),
        Vid::SoundVolume => {
            let items = VOLUMES.iter().map(|&p| tr.ta("ui-vid-pct", vec![("n", TextArg::Int(p as i64))])).collect();
            // the saved value need not be a step (a hand-edited file): the closest one shows
            let cur = (0..VOLUMES.len()).min_by_key(|&i| (VOLUMES[i] as i32 - s.sound_volume as i32).abs()).unwrap_or(0);
            (items, cur)
        }
    }
}

/// Sets a setting to its choice number `i`.
pub fn pick(vid: Vid, i: usize, s: &mut UiSettings) {
    match vid {
        Vid::Theme => s.theme = super::kit::theme::offered().get(i).unwrap_or(&THEMES[0]).to_string(),
        Vid::ShowFps => s.show_fps = i == 1,
        Vid::VSync => s.vsync = i == 1,
        Vid::FpsLimit => s.fps_limit = LIMITS.get(i).copied().unwrap_or(0),
        Vid::WindowMode => s.fullscreen = i == 1,
        Vid::WindowSize => {
            let (w, h) = i.checked_sub(1).and_then(|i| sizes(s).get(i).copied()).unwrap_or((0, 0));
            s.window_w = w;
            s.window_h = h;
        }
        Vid::Quality => s.quality = i.min(QUALITIES - 1) as u8,
        Vid::Decor => s.decor_arena = i == 1,
        Vid::PlateLabel => s.plate_role = i == 1,
        Vid::Sound => s.sound_on = i == 1,
        Vid::SoundVolume => s.sound_volume = VOLUMES.get(i).copied().unwrap_or(super::settings::DEFAULT_SOUND_VOLUME),
    }
}

/// What the graphics quality preset asks of the renderers. The effect layer reads `vfx_density` (the share of its
/// particles / secondary effects to keep, 1.0 = all); the placeholder lighting follows `shadows`.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct GraphicsQuality {
    pub level: u8,
    pub shadows: bool,
    pub vfx_density: f32,
}

impl GraphicsQuality {
    pub fn of(level: u8) -> GraphicsQuality {
        match level {
            0 => GraphicsQuality { level, shadows: false, vfx_density: 0.5 },
            1 => GraphicsQuality { level, shadows: true, vfx_density: 0.75 },
            _ => GraphicsQuality { level: 2, shadows: true, vfx_density: 1.0 },
        }
    }
}

/// The depth-dependent fog passes of the level (depth copy, fog under the towers, distance fog pass) are off at the lowest
/// quality preset: that level keeps the cheap behaviour (no depth copy at all).
fn apply_depth_fog(q: Res<GraphicsQuality>, depth: Option<ResMut<xivsim_render::bg::depth::DepthFogQuality>>) {
    if let Some(mut d) = depth {
        let want = xivsim_render::bg::depth::DepthFogQuality(q.level >= 1);
        if *d != want {
            *d = want;
        }
    }
}

/// The directional light of the placeholder lighting (the preset's shadows apply to it).
#[derive(Component)]
pub struct Sun;

#[derive(Component)]
struct FpsText;

pub struct VideoPlugin;

impl Plugin for VideoPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(GraphicsQuality::of(2))
            .add_systems(Startup, spawn_fps)
            .add_systems(Update, (apply_quality, apply_depth_fog, fps_counter, apply_decor));
        #[cfg(not(target_arch = "wasm32"))]
        app.add_systems(Update, (read_monitor, apply_window).chain()).add_systems(Last, frame_limit);
    }
}

/// Vertical sync, full screen, window size (only when they change; the size only from the settings, never over
/// `--size` at launch).
#[cfg(not(target_arch = "wasm32"))]
fn apply_window(s: Res<UiSettings>, mut windows: Query<&mut Window, With<PrimaryWindow>>, mut last: Local<Option<(bool, bool, u32, u32)>>) {
    let Ok(mut w) = windows.single_mut() else { return };
    let now = (s.vsync, s.fullscreen, s.window_w, s.window_h);
    if *last == Some(now) {
        return;
    }
    let first = last.is_none();
    let prev = last.replace(now);
    let present = if s.vsync { PresentMode::AutoVsync } else { PresentMode::AutoNoVsync };
    if w.present_mode != present {
        w.present_mode = present;
    }
    let mode = if s.fullscreen { WindowMode::BorderlessFullscreen(MonitorSelection::Current) } else { WindowMode::Windowed };
    if w.mode != mode && !(first && !s.fullscreen) {
        w.mode = mode;
    }
    // a size preset applies in a window; at launch a `--size` wins over the setting
    let sized_by_launch = first && crate::game::args::raw_args().iter().any(|a| a == "--size");
    let size_changed = prev.is_none_or(|p| (p.2, p.3) != (s.window_w, s.window_h) || p.1 != s.fullscreen);
    if !s.fullscreen && s.window_w > 0 && s.window_h > 0 && size_changed && !sized_by_launch {
        w.resolution.set(s.window_w as f32, s.window_h as f32);
    }
}

/// The frame limit: the end of the frame waits for the rest of the frame time (sleep, then a short spin).
#[cfg(not(target_arch = "wasm32"))]
fn frame_limit(s: Res<UiSettings>, mut last: Local<Option<std::time::Instant>>) {
    if s.fps_limit == 0 {
        *last = None;
        return;
    }
    let frame = std::time::Duration::from_secs_f64(1.0 / s.fps_limit as f64);
    if let Some(t) = *last {
        let target = t + frame;
        let now = std::time::Instant::now();
        if target > now {
            let rest = target - now;
            if rest > std::time::Duration::from_micros(1500) {
                std::thread::sleep(rest - std::time::Duration::from_micros(1500));
            }
            while std::time::Instant::now() < target {
                std::hint::spin_loop();
            }
        }
    }
    *last = Some(std::time::Instant::now());
}

/// The quality preset applies to the placeholder lighting (shadows and their resolution, softness) and to the
/// [`GraphicsQuality`] resource.
fn apply_quality(
    mut commands: Commands,
    s: Res<UiSettings>,
    mut q: ResMut<GraphicsQuality>,
    mut map: ResMut<DirectionalLightShadowMap>,
    mut suns: Query<(Entity, &mut DirectionalLight), With<Sun>>,
    fresh: Query<(), Added<Sun>>,
) {
    let want = GraphicsQuality::of(s.quality);
    if *q != want {
        *q = want;
    } else if fresh.is_empty() && !s.is_changed() {
        return;
    }
    let (size, cascades, reach) = if want.level >= 2 { (2048, 4, 160.0) } else { (1024, 2, 60.0) };
    if map.size != size {
        map.size = size;
    }
    for (e, mut l) in &mut suns {
        if l.shadow_maps_enabled != want.shadows {
            l.shadow_maps_enabled = want.shadows;
        }
        if want.shadows {
            commands.entity(e).insert(CascadeShadowConfigBuilder { num_cascades: cascades, maximum_distance: reach, ..default() }.build());
        }
    }
}

/// The decor setting writes the [`Decor`] resource at start and at each change; a `--decor` on the command line wins
/// at start (the setting only applies from its next change).
fn apply_decor(s: Res<UiSettings>, decor: Option<ResMut<Decor>>, mut seen: Local<Option<bool>>) {
    let Some(mut decor) = decor else { return };
    let first = seen.is_none();
    if *seen == Some(s.decor_arena) {
        return;
    }
    *seen = Some(s.decor_arena);
    if first && crate::game::args::raw_args().iter().any(|a| a == "--decor") {
        return;
    }
    let want = if s.decor_arena { Decor::ArenaOnly } else { Decor::FullRoom };
    if *decor != want {
        *decor = want;
    }
}

fn spawn_fps(mut commands: Commands, theme: Res<Theme>) {
    commands.spawn((
        Node { position_type: PositionType::Absolute, top: px(6), right: px(10), ..default() },
        GlobalZIndex(950),
        Visibility::Hidden,
        text("", Style::Num, theme.ink_2),
        FpsText,
    ));
}

/// The counter: frames over the last half second, shown when the setting is on.
fn fps_counter(
    s: Res<UiSettings>,
    tr: Res<Tr>,
    time: Res<Time<Real>>,
    mut q: Query<(&mut Text, &mut Visibility), With<FpsText>>,
    mut acc: Local<(f32, u32, u32)>,
) {
    let Ok((mut t, mut v)) = q.single_mut() else { return };
    let want = if s.show_fps { Visibility::Inherited } else { Visibility::Hidden };
    if *v != want {
        *v = want;
    }
    if !s.show_fps {
        return;
    }
    acc.0 += time.delta_secs();
    acc.1 += 1;
    if acc.0 >= 0.5 || t.0.is_empty() {
        acc.2 = (acc.1 as f32 / acc.0.max(1e-3)).round() as u32;
        *acc = (0.0, 0, acc.2);
        let line = tr.ta("ui-vid-fps", vec![("n", TextArg::Int(acc.2 as i64))]);
        if t.0 != line {
            t.0 = line;
        }
    }
}
