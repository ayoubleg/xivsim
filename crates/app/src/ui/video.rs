//! Video and graphics settings (docs/tech/ui.md "Réglages vidéo"): the FPS counter, the frame limit, vertical sync,
//! windowed / borderless full screen, the window size, and the graphics quality preset. The choices live in
//! [`UiSettings`] (kept on this machine like the others); the selectors of the home board and of the pause menu list
//! them through [`choices`] / [`pick`]; [`VideoPlugin`] applies them to the window, the frame loop and the lights.
//!
//! The graphics quality is a preset (low / medium / high / custom) over fine settings, each read by what it names
//! (docs/tech/ui.md "Vidéo et graphismes"): shadows of the placeholder lighting, fog (full / simple / off), sky, clouds,
//! light shafts, level lights (all / the larger half), level animations, level effects, and the share of the decorative
//! hit effects kept. [`GraphicsQuality`] carries the ones the app reads, `xivsim_render::bg::gfx::DecorGfx` the ones the
//! render crate reads. A change of one fine setting makes the preset "custom" unless it matches a preset.

use bevy::anti_alias::{contrast_adaptive_sharpening::ContrastAdaptiveSharpening, fxaa::Fxaa, smaa::Smaa};
use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::light::{CascadeShadowConfigBuilder, DirectionalLightShadowMap, ShadowFilteringMethod};
use bevy::prelude::*;
#[cfg(not(target_arch = "wasm32"))]
use bevy::window::{MonitorSelection, PresentMode, PrimaryWindow, WindowMode};
use xivsim_sim_core::TextArg;

use crate::game::arena::Decor;

use super::kit::text::Tr;
use super::kit::theme::THEMES;
use super::kit::Theme;
use super::settings::UiSettings;

pub(super) mod fps;
pub mod sections;

/// One video setting, as a selector of a settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vid {
    /// interface theme (`kit::theme::THEMES`)
    Theme,
    ShowFps,
    FpsPosition,
    FpsSize,
    FpsColor,
    FpsLimit,
    VSync,
    WindowMode,
    WindowSize,
    Quality,
    Reflections,
    CharacterLight,
    Detail,
    /// shadow maps of the placeholder lighting: off | low | high
    Shadows,
    /// EXPERIMENTAL: shadow maps of the level's own lights (the steps of `Shadows` apply to them only when on): off | on
    LevelShadows,
    /// level fog: full | simple (no depth passes) | off
    Fog,
    Sky,
    Clouds,
    /// the client's glare pass: on | off
    Glare,
    Shafts,
    /// the water surface of the level (copies the opaque scene twice per frame): on | off
    Water,
    /// level lights: all | the larger half
    Lights,
    Decor,
    Overview,
    ZoomLimits,
    /// the level's animations (moving platform parts, gears)
    DecorAnim,
    /// the level's own effects (the effects its layers place)
    LevelFx,
    /// share of the decorative combat effects kept (hit effects; never omens, markers or tethers)
    VfxDensity,
    /// anti-aliasing of the scene image (after the tone map, before the interface): none | FXAA | SMAA
    Aa,
    /// adaptive sharpening (CAS) of the scene image: off | 30 | 60 | 100 %
    Sharpen,
    /// frames the swap chain may queue: 2 | 1 (native only, read when the window opens)
    Latency,
    /// render scale of the 3D scene: 100 | 77 | 67 | 59 | 50 %
    Scale,
    /// the filter that brings the scaled scene back to the window's size: bilinear | FSR 1
    Upscale,
    /// label above the players: job icon | role sigil
    PlateLabel,
    TargetRing,
}

impl Vid {
    /// The settings of this build, in the order of the pages (a browser owns its frame loop, window and size).
    pub fn all() -> Vec<Vid> {
        let mut v = vec![Vid::Theme, Vid::ShowFps, Vid::FpsPosition, Vid::FpsSize, Vid::FpsColor];
        if cfg!(not(target_arch = "wasm32")) {
            v.extend([Vid::FpsLimit, Vid::VSync, Vid::WindowMode, Vid::WindowSize]);
        }
        v.extend([
            Vid::Quality,
            Vid::Decor,
            Vid::Overview,
            Vid::ZoomLimits,
            Vid::Reflections,
            Vid::CharacterLight,
            Vid::Detail,
            Vid::Shadows,
            Vid::LevelShadows,
            Vid::Fog,
            Vid::Sky,
            Vid::Clouds,
            Vid::Glare,
            Vid::Shafts,
            Vid::Water,
            Vid::Lights,
            Vid::DecorAnim,
            Vid::LevelFx,
            Vid::VfxDensity,
            Vid::Aa,
            Vid::Sharpen,
        ]);
        // a browser queues no frames of its own: the canvas has no frame-latency setting, so the selector is not offered
        if cfg!(not(target_arch = "wasm32")) {
            v.push(Vid::Latency);
        }
        v.extend([Vid::Scale, Vid::Upscale]);
        v.extend([Vid::PlateLabel, Vid::TargetRing]);
        v
    }

    /// The settings of the "Graphical settings" page (screen, quality, scenery); the rest is the "Settings" page's.
    /// (The audio settings have their own page: `ui::audiomenu`.)
    pub fn graphics() -> Vec<Vid> {
        Vid::all().into_iter().filter(|v| !matches!(v, Vid::Theme | Vid::PlateLabel | Vid::TargetRing)).collect()
    }

    /// The interface settings that live with the game's ones on the "Settings" page.
    pub fn interface() -> Vec<Vid> {
        vec![Vid::Theme, Vid::PlateLabel, Vid::TargetRing]
    }

    /// Interface key of the setting's name.
    pub fn label(self) -> &'static str {
        match self {
            Vid::Theme => "ui-vid-theme",
            Vid::ShowFps => "ui-vid-fps-counter",
            Vid::FpsColor => "ui-vid-fps-color",
            Vid::FpsPosition => "ui-vid-fps-position",
            Vid::FpsSize => "ui-vid-fps-size",
            Vid::FpsLimit => "ui-vid-fps-limit",
            Vid::VSync => "ui-vid-vsync",
            Vid::WindowMode => "ui-vid-mode",
            Vid::WindowSize => "ui-vid-size",
            Vid::Quality => "ui-vid-quality",
            Vid::Reflections => "ui-vid-reflections",
            Vid::CharacterLight => "ui-vid-character-light",
            Vid::Detail => "ui-vid-detail",
            Vid::Decor => "ui-vid-decor",
            Vid::Overview => "ui-vid-overview",
            Vid::ZoomLimits => "ui-vid-zoom-limits",
            Vid::Shadows => "ui-vid-shadows",
            Vid::LevelShadows => "ui-vid-level-shadows",
            Vid::Fog => "ui-vid-fog",
            Vid::Sky => "ui-vid-sky",
            Vid::Clouds => "ui-vid-clouds",
            Vid::Glare => "ui-vid-glare",
            Vid::Shafts => "ui-vid-shafts",
            Vid::Water => "ui-vid-water",
            Vid::Lights => "ui-vid-lights",
            Vid::DecorAnim => "ui-vid-decor-anim",
            Vid::LevelFx => "ui-vid-level-fx",
            Vid::VfxDensity => "ui-vid-density",
            Vid::Aa => "ui-vid-aa",
            Vid::Sharpen => "ui-vid-sharpen",
            Vid::Latency => "ui-vid-latency",
            Vid::Scale => "ui-vid-scale",
            Vid::Upscale => "ui-vid-upscale",
            Vid::PlateLabel => "ui-vid-plate",
            Vid::TargetRing => "ui-vid-target-ring",
        }
    }

    /// Interface key of the setting's help text (the tooltip of its control); `None` for the ones the name says enough of.
    pub fn help(self) -> Option<&'static str> {
        Some(match self {
            Vid::Quality => "ui-vid-quality-help",
            Vid::Reflections => "ui-vid-reflections-help",
            Vid::CharacterLight => "ui-vid-character-light-help",
            Vid::Detail => "ui-vid-detail-help",
            Vid::Shadows => "ui-vid-shadows-help",
            Vid::LevelShadows => "ui-vid-level-shadows-help",
            Vid::Fog => "ui-vid-fog-help",
            Vid::Sky => "ui-vid-sky-help",
            Vid::Clouds => "ui-vid-clouds-help",
            Vid::Glare => "ui-vid-glare-help",
            Vid::Shafts => "ui-vid-shafts-help",
            Vid::Water => "ui-vid-water-help",
            Vid::Lights => "ui-vid-lights-help",
            Vid::Decor => "ui-vid-decor-help",
            Vid::Overview => "ui-vid-overview-help",
            Vid::ZoomLimits => "ui-vid-zoom-limits-help",
            Vid::DecorAnim => "ui-vid-decor-anim-help",
            Vid::LevelFx => "ui-vid-level-fx-help",
            Vid::VfxDensity => "ui-vid-density-help",
            Vid::Aa => "ui-vid-aa-help",
            Vid::Sharpen => "ui-vid-sharpen-help",
            Vid::Latency => "ui-vid-latency-help",
            Vid::Scale => "ui-vid-scale-help",
            Vid::Upscale => "ui-vid-upscale-help",
            _ => return None,
        })
    }
}

/// Whether a setting is an on / off one (a check box, not a selector).
pub fn is_toggle(vid: Vid) -> bool {
    matches!(vid, Vid::ShowFps | Vid::TargetRing | Vid::Reflections | Vid::Detail | Vid::VSync | Vid::Sky | Vid::Clouds | Vid::Glare | Vid::Shafts | Vid::Water | Vid::DecorAnim | Vid::LevelFx | Vid::LevelShadows)
}

/// The on / off settings (shown as check boxes) and their value; None for a selector.
pub fn toggled(vid: Vid, s: &UiSettings) -> Option<bool> {
    match vid {
        Vid::ShowFps => Some(s.show_fps),
        Vid::TargetRing => Some(s.target_ring),
        Vid::Reflections => Some(s.gfx_reflections),
        Vid::Detail => Some(s.gfx_detail),
        Vid::VSync => Some(s.vsync),
        Vid::Sky => Some(s.gfx_sky),
        Vid::Clouds => Some(s.gfx_clouds),
        Vid::Glare => Some(s.gfx_glare),
        Vid::Shafts => Some(s.gfx_shafts),
        Vid::Water => Some(s.gfx_water),
        Vid::LevelShadows => Some(s.gfx_level_shadows),
        Vid::DecorAnim => Some(s.gfx_anim),
        Vid::LevelFx => Some(s.gfx_level_fx),
        _ => None,
    }
}

/// The shares of the decorative combat effects a player may keep, in percent (index = `UiSettings::gfx_density`).
pub const DENSITIES: [u8; 4] = [100, 75, 50, 25];

/// The shares of the adaptive sharpening strength, in percent (index = `UiSettings::gfx_sharpen`; 0 = off).
pub const SHARPNESS: [u8; 4] = [0, 30, 60, 100];

/// The render scales offered, in percent shown (index = `UiSettings::gfx_scale`): the ratios of the four modes of FSR 1
/// (ultra quality 1.3, quality 1.5, balanced 1.7, performance 2.0 per axis) after the 100 % of "no scaling".
pub const SCALES: [u8; 5] = [100, 77, 67, 59, 50];
/// The exact ratio (per axis) of each entry of [`SCALES`]: 1 / 1.3, 1 / 1.5, 1 / 1.7, 1 / 2.
pub const SCALE_RATIOS: [f32; 5] = [1.0, 1.0 / 1.3, 1.0 / 1.5, 1.0 / 1.7, 0.5];

/// Value of `gfx_shadows` for the third step (14 level lights, the game's middle `ShadowLightValidType`). The values 0 off, 1 low (8
/// lights), 2 high (20 lights) keep their meaning so that a settings file written before reads as it was; the new step is 3 and
/// stands between low and high in the list ([`SHADOW_STEPS`]).
pub const SHADOW_MEDIUM: u8 = 3;
/// Values of `gfx_shadows` in the order of the list: off, low, medium, high.
pub const SHADOW_STEPS: [u8; 4] = [0, 1, SHADOW_MEDIUM, 2];

/// Position in [`SHADOW_STEPS`] of a stored value (a value out of range reads as high).
pub fn shadow_step(v: u8) -> usize {
    SHADOW_STEPS.iter().position(|&x| x == v).unwrap_or(SHADOW_STEPS.len() - 1)
}

/// One table drives the selector, manual edits and detection on load. Camera,
/// character lighting and experimental level shadows are independent choices.
macro_rules! quality_profiles {
    ($( $option:ident => $field:ident: [$low:expr, $medium:expr, $high:expr] ),+ $(,)?) => {
        pub fn apply_preset(s: &mut UiSettings, level: u8) {
            let custom = QUALITIES as u8 - 1;
            s.quality = level.min(custom);
            if level < custom {
                $( s.$field = [$low, $medium, $high][level as usize]; )+
            }
        }

        pub fn detect_preset(s: &UiSettings) -> u8 {
            let custom = QUALITIES as u8 - 1;
            (0..custom).find(|&level| {
                $( s.$field == [$low, $medium, $high][level as usize] )&&+
            }).unwrap_or(custom)
        }

        fn affects_preset(vid: Vid) -> bool {
            matches!(vid, $( Vid::$option )|+)
        }
    };
}

quality_profiles! {
    //                                    Low    Medium         High
    Decor      => decor_arena:           [true,  false,         false],
    Fog        => gfx_fog:               [1,     0,             0],
    Sky        => gfx_sky:               [false, true,          true],
    Clouds     => gfx_clouds:            [false, false,         true],
    Shafts     => gfx_shafts:            [false, false,         true],
    Water      => gfx_water:             [false, true,          true],
    Lights     => gfx_lights_reduced:    [true,  true,          false],
    DecorAnim  => gfx_anim:              [false, true,          true],
    LevelFx    => gfx_level_fx:          [false, true,          true],
    Shadows    => gfx_shadows:           [0,     SHADOW_MEDIUM, 2],
    VfxDensity => gfx_density:           [2,     1,             0],
    Glare      => gfx_glare:             [false, true,          true],
    Reflections => gfx_reflections:      [false, true,          true],
    Detail     => gfx_detail:            [false, true,          true],
    Aa         => gfx_aa:                [0,     0,             0],
    Sharpen    => gfx_sharpen:           [0,     0,             0],
    Latency    => gfx_latency:           [2,     2,             2],
    Scale      => gfx_scale:             [0,     0,             0],
    Upscale    => gfx_upscale:           [0,     0,             0],
}

/// Measurement switch, `XIVSIM_GFX=shadows=0,fog=2,sky=0,clouds=0,shafts=0,water=0,lights=1,anim=0,levelfx=0,density=3,aa=2,sharpen=2,latency=1`: sets the
/// fine settings of this run (loaded settings, then these), the way the screen would; nothing without the variable.
pub fn env_override(s: &mut UiSettings) {
    // a browser has no environment: the same list comes from the page address (`?gfx=aa%3D2%2Csharpen%3D3`, `--gfx` natively)
    let args = crate::game::args::raw_args();
    let from_arg = args.iter().position(|a| a == "--gfx").and_then(|i| args.get(i + 1)).cloned();
    let Some(v) = std::env::var("XIVSIM_GFX").ok().or(from_arg) else { return };
    for kv in v.split(',') {
        let Some((k, x)) = kv.split_once('=') else { continue };
        let n: u8 = x.trim().parse().unwrap_or(0);
        match k.trim() {
            "shadows" => s.gfx_shadows = n.min(3),
            "fog" => s.gfx_fog = n.min(2),
            "sky" => s.gfx_sky = n != 0,
            "clouds" => s.gfx_clouds = n != 0,
            "glare" => s.gfx_glare = n != 0,
            "shafts" => s.gfx_shafts = n != 0,
            "water" => s.gfx_water = n != 0,
            "reflections" => s.gfx_reflections = n != 0,
            "detail" => s.gfx_detail = n != 0,
            "lights" => s.gfx_lights_reduced = n != 0,
            "anim" => s.gfx_anim = n != 0,
            "levelfx" => s.gfx_level_fx = n != 0,
            "density" => s.gfx_density = n.min(DENSITIES.len() as u8 - 1),
            "aa" => s.gfx_aa = n.min(2),
            "sharpen" => s.gfx_sharpen = n.min(SHARPNESS.len() as u8 - 1),
            "latency" => s.gfx_latency = n.clamp(1, 2),
            "scale" => s.gfx_scale = n.min(SCALES.len() as u8 - 1),
            "upscale" => s.gfx_upscale = n.min(1),
            "arena" => s.decor_arena = n != 0,
            _ => {}
        }
    }
    s.quality = detect_preset(s);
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
/// Quality presets: low, medium, high, custom (the fine settings match none of the three).
pub const QUALITIES: usize = 4;

/// Every choice of a setting (their texts) and the current one.
pub fn choices(vid: Vid, tr: &Tr, s: &UiSettings) -> (Vec<String>, usize) {
    let on_off = |on: bool| (vec![tr.t("ui-set-opt-off"), tr.t("ui-set-opt-on")], on as usize);
    match vid {
        Vid::Theme => {
            let offered = super::kit::theme::offered();
            let current = super::kit::theme::selected(&s.theme, offered.contains(&"ffxiv"));
            (offered.iter().map(|t| tr.t(&Theme::name_key(t))).collect(), offered.iter().position(|t| *t == current).unwrap_or(0))
        }
        Vid::ShowFps => on_off(s.show_fps),
        Vid::FpsColor | Vid::FpsPosition | Vid::FpsSize => fps::choices(vid, tr, s),
        Vid::Reflections => on_off(s.gfx_reflections),
        Vid::CharacterLight => ((0..=100).map(|value| value.to_string()).collect(), usize::from(s.gfx_character_light.min(100))),
        Vid::Detail => on_off(s.gfx_detail),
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
        Vid::Overview => (vec![tr.t("ui-vid-overview-orbit"), tr.t("ui-vid-overview-top")], s.arena_overview as usize),
        Vid::ZoomLimits => (vec![tr.t("ui-vid-zoom-limits-extended"), "FFXIV".into()], s.ffxiv_zoom_limits as usize),
        Vid::Shadows => (SHADOW_STEPS.iter().map(|v| tr.t(&format!("ui-vid-shadows-{v}"))).collect(), shadow_step(s.gfx_shadows)),
        Vid::Fog => ((0..3).map(|i| tr.t(&format!("ui-vid-fog-{i}"))).collect(), (s.gfx_fog as usize).min(2)),
        Vid::Sky => on_off(s.gfx_sky),
        Vid::Clouds => on_off(s.gfx_clouds),
        Vid::Glare => on_off(s.gfx_glare),
        Vid::Shafts => on_off(s.gfx_shafts),
        Vid::Water => on_off(s.gfx_water),
        Vid::LevelShadows => on_off(s.gfx_level_shadows),
        Vid::Lights => (vec![tr.t("ui-vid-lights-all"), tr.t("ui-vid-lights-half")], s.gfx_lights_reduced as usize),
        Vid::DecorAnim => on_off(s.gfx_anim),
        Vid::LevelFx => on_off(s.gfx_level_fx),
        Vid::VfxDensity => (DENSITIES.iter().map(|&d| tr.ta("ui-vid-pct", vec![("n", TextArg::Int(d as i64))])).collect(), (s.gfx_density as usize).min(DENSITIES.len() - 1)),
        Vid::Aa => ((0..3).map(|i| tr.t(&format!("ui-vid-aa-{i}"))).collect(), (s.gfx_aa as usize).min(2)),
        Vid::Sharpen => (
            SHARPNESS.iter().map(|&p| if p == 0 { tr.t("ui-set-opt-off") } else { tr.ta("ui-vid-pct", vec![("n", TextArg::Int(p as i64))]) }).collect(),
            (s.gfx_sharpen as usize).min(SHARPNESS.len() - 1),
        ),
        Vid::Latency => (vec![tr.t("ui-vid-latency-2"), tr.t("ui-vid-latency-1")], (s.gfx_latency == 1) as usize),
        Vid::Scale => (SCALES.iter().map(|&p| tr.ta("ui-vid-pct", vec![("n", TextArg::Int(p as i64))])).collect(), (s.gfx_scale as usize).min(SCALES.len() - 1)),
        Vid::Upscale => (vec![tr.t("ui-vid-upscale-0"), tr.t("ui-vid-upscale-1")], (s.gfx_upscale == 1) as usize),
        Vid::TargetRing => on_off(s.target_ring),
        Vid::PlateLabel => (vec![tr.t("ui-vid-plate-icon"), tr.t("ui-vid-plate-role")], s.plate_role as usize),
    }
}

/// Sets a setting to its choice number `i`.
pub fn pick(vid: Vid, i: usize, s: &mut UiSettings) {
    match vid {
        Vid::Theme => s.theme = super::kit::theme::offered().get(i).unwrap_or(&THEMES[0]).to_string(),
        Vid::ShowFps => s.show_fps = i == 1,
        Vid::FpsColor | Vid::FpsPosition | Vid::FpsSize => fps::pick(vid, i, s),
        Vid::Reflections => s.gfx_reflections = i == 1,
        Vid::CharacterLight => s.gfx_character_light = i.min(100) as u8,
        Vid::Detail => s.gfx_detail = i == 1,
        Vid::VSync => s.vsync = i == 1,
        Vid::FpsLimit => s.fps_limit = LIMITS.get(i).copied().unwrap_or(0),
        Vid::WindowMode => s.fullscreen = i == 1,
        Vid::WindowSize => {
            let (w, h) = i.checked_sub(1).and_then(|i| sizes(s).get(i).copied()).unwrap_or((0, 0));
            s.window_w = w;
            s.window_h = h;
        }
        Vid::Quality => apply_preset(s, i.min(QUALITIES - 1) as u8),
        Vid::Decor => s.decor_arena = i == 1,
        Vid::Overview => s.arena_overview = i == 1,
        Vid::ZoomLimits => s.ffxiv_zoom_limits = i == 1,
        Vid::TargetRing => s.target_ring = i == 1,
        Vid::PlateLabel => s.plate_role = i == 1,
        Vid::Shadows => s.gfx_shadows = SHADOW_STEPS[i.min(SHADOW_STEPS.len() - 1)],
        Vid::Fog => s.gfx_fog = i.min(2) as u8,
        Vid::Sky => s.gfx_sky = i == 1,
        Vid::Clouds => s.gfx_clouds = i == 1,
        Vid::Glare => s.gfx_glare = i == 1,
        Vid::Shafts => s.gfx_shafts = i == 1,
        Vid::Water => s.gfx_water = i == 1,
        Vid::LevelShadows => s.gfx_level_shadows = i == 1,
        Vid::Lights => s.gfx_lights_reduced = i == 1,
        Vid::DecorAnim => s.gfx_anim = i == 1,
        Vid::LevelFx => s.gfx_level_fx = i == 1,
        Vid::VfxDensity => s.gfx_density = i.min(DENSITIES.len() - 1) as u8,
        Vid::Aa => s.gfx_aa = i.min(2) as u8,
        Vid::Sharpen => s.gfx_sharpen = i.min(SHARPNESS.len() - 1) as u8,
        Vid::Latency => s.gfx_latency = if i == 1 { 1 } else { 2 },
        Vid::Scale => s.gfx_scale = i.min(SCALES.len() - 1) as u8,
        Vid::Upscale => s.gfx_upscale = (i == 1) as u8,
    }
    // a fine setting changed: the preset is the one they amount to, or custom
    if affects_preset(vid) {
        s.quality = detect_preset(s);
    }
}

/// What the graphics quality preset asks of the renderers. The effect layer reads `vfx_density` (the share of its
/// particles / secondary effects to keep, 1.0 = all); the placeholder lighting follows `shadows`.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct GraphicsQuality {
    /// preset number: 0 low, 1 medium, 2 high, 3 custom
    pub level: u8,
    /// shadow maps of the placeholder lighting: 0 off, 1 low, 2 high
    pub shadows: u8,
    /// share of the decorative combat effects kept, 1.0 = all (`game::fx`: hit effects only)
    pub vfx_density: f32,
    /// the level's animations run (false: the level stays posed as it is)
    pub level_anim: bool,
    /// the level's own effects are drawn
    pub level_fx: bool,
}

impl GraphicsQuality {
    pub fn from_settings(s: &UiSettings) -> GraphicsQuality {
        GraphicsQuality {
            level: s.quality.min(QUALITIES as u8 - 1),
            // the directional map: 3 (medium, 14 level lights) takes the low map; the level lights read `gfx_shadows` itself
            shadows: if s.gfx_shadows == SHADOW_MEDIUM { 1 } else { s.gfx_shadows.min(2) },
            vfx_density: f32::from(DENSITIES[(s.gfx_density as usize).min(DENSITIES.len() - 1)]) / 100.0,
            level_anim: s.gfx_anim,
            level_fx: s.gfx_level_fx,
        }
    }

    /// Everything on (the default look).
    pub fn full() -> GraphicsQuality {
        GraphicsQuality::from_settings(&UiSettings::default())
    }

}

/// Is the effect number `n` of a running count (the effects that may be thinned) one of the `density` share kept? Spread
/// evenly and without chance (Bresenham on the count): 0.75 drops every fourth one, 1.0 drops none.
pub fn keeps_nth(density: f32, n: u64) -> bool {
    let d = f64::from(density);
    ((n + 1) as f64 * d).floor() > (n as f64 * d).floor()
}

/// The settings of the screen -> what the renderers read: the level switches of the render crate, and the depth passes of
/// the fog (the depth copy and what reads it run only with the full fog).
fn apply_gfx(
    s: Res<UiSettings>,
    decor: Option<Res<Decor>>,
    gfx: Option<ResMut<xivsim_render::bg::gfx::DecorGfx>>,
    depth: Option<ResMut<xivsim_render::bg::depth::DepthFogQuality>>,
) {
    let Some(mut gfx) = gfx else { return };
    use xivsim_render::bg::gfx::{DecorGfx, FogDetail, LightDetail};
    let want = DecorGfx {
        fog: match s.gfx_fog {
            0 => FogDetail::Full,
            1 => FogDetail::Simple,
            _ => FogDetail::Off,
        },
        sky: s.gfx_sky,
        clouds: s.gfx_clouds,
        glare: s.gfx_glare,
        shafts: s.gfx_shafts,
        // the water is the room's: gone under "ground platform only" (`Decor::ArenaOnly`), which also stops its scene copies
        water: s.gfx_water && !decor.as_deref().map_or(s.decor_arena, |d| *d == Decor::ArenaOnly),
        lights: if s.gfx_lights_reduced { LightDetail::Reduced } else { LightDetail::All },
    };
    if *gfx != want {
        *gfx = want;
    }
    if let Some(mut d) = depth {
        let want = xivsim_render::bg::depth::DepthFogQuality(want.fog.depth_passes());
        if *d != want {
            *d = want;
        }
    }
}

/// The frame latency the window opens with: `Some(1)` for the "1 frame" setting, `None` (Bevy's own default, 2 frames) for the
/// rest. Bevy reads it when it creates the surface only (`ExtractedWindow` keeps the first value), so the setting applies at
/// the next launch; a browser has no such setting (the canvas context is not configured with a queue depth): always `None`.
pub fn frame_latency(s: &UiSettings) -> Option<std::num::NonZeroU32> {
    if cfg!(target_arch = "wasm32") || s.gfx_latency != 1 {
        return None;
    }
    std::num::NonZeroU32::new(1)
}

/// The image filters of the settings (docs/tech/ui.md "Filtres d'image"): Bevy's FXAA / SMAA and contrast adaptive
/// sharpening run after the game's tone map (`GamePostSystems` is `.before(tonemapping)`, they are `.after(tonemapping)`) and
/// before the interface (`ui_pass`), on the camera of the game post chain, so the interface is never filtered. Nothing is
/// on a camera while the settings are "none / off" (the tests, the default), so the frame is the one of the chain.
fn apply_filters(
    s: Res<UiSettings>,
    cams: Query<(Entity, Has<Fxaa>, Has<Smaa>, Option<&ContrastAdaptiveSharpening>), With<xivsim_render::GamePostCamera>>,
    mut commands: Commands,
) {
    // under FSR 1 the sharpening setting drives RCAS (after the upscale, `apply_scale`): CAS would sharpen the small image
    let strength = if fsr_active(&s) { 0.0 } else { f32::from(SHARPNESS[(s.gfx_sharpen as usize).min(SHARPNESS.len() - 1)]) / 100.0 };
    for (e, fxaa, smaa, cas) in &cams {
        let mut cam = commands.entity(e);
        match s.gfx_aa {
            1 if !fxaa => {
                cam.insert(Fxaa::default()).remove::<Smaa>();
            }
            2 if !smaa => {
                cam.insert(Smaa::default()).remove::<Fxaa>();
            }
            0 if fxaa || smaa => {
                cam.remove::<(Fxaa, Smaa)>();
            }
            _ => {}
        }
        match cas {
            None if strength > 0.0 => {
                cam.insert(ContrastAdaptiveSharpening { enabled: true, sharpening_strength: strength, denoise: false });
            }
            Some(_) if strength == 0.0 => {
                cam.remove::<ContrastAdaptiveSharpening>();
            }
            Some(c) if (c.sharpening_strength - strength).abs() > 1e-4 => {
                cam.insert(ContrastAdaptiveSharpening { enabled: true, sharpening_strength: strength, denoise: false });
            }
            _ => {}
        }
    }
}

/// Does the scene go through FSR 1 (a render scale under 100 % and the FSR 1 filter)?
pub fn fsr_active(s: &UiSettings) -> bool {
    s.gfx_scale > 0 && s.gfx_upscale == 1
}

/// Size of the scene image for a window of `window` physical pixels at the scale number `index` of [`SCALES`].
pub fn scaled_size(window: UVec2, index: u8) -> UVec2 {
    let r = SCALE_RATIOS[(index as usize).min(SCALE_RATIOS.len() - 1)];
    UVec2::new(((window.x as f32 * r).round() as u32).max(1), ((window.y as f32 * r).round() as u32).max(1))
}

/// RCAS sharpness (stops of reduction, 0 = the sharpest) for the sharpening setting: the setting's strength `p` percent maps
/// to `2 (1 - p / 100)` stops, the 0 .. 2 range of AMD's own scale; "off" = no RCAS pass.
pub fn rcas_stops(s: &UiSettings) -> Option<f32> {
    let p = SHARPNESS[(s.gfx_sharpen as usize).min(SHARPNESS.len() - 1)];
    (p > 0).then(|| 2.0 * (1.0 - f32::from(p) / 100.0))
}

/// What `apply_scale` keeps between frames.
#[derive(Default)]
struct ScaleState {
    image: Option<Handle<Image>>,
    size: UVec2,
    upscale_cam: Option<Entity>,
}

/// The render scale (docs/tech/perf-decor.md "Échelle de rendu"): under 100 % the game camera renders into an image smaller
/// than the window (its target scale factor makes its logical size the window's, so the cursor and the projections of the
/// interface stay in window coordinates) and a 2D camera on the window, which also carries the interface, upscales that image
/// (`xivsim_render::upscale`). At 100 % nothing of this exists and the game camera renders to the window as it always did.
fn apply_scale(
    s: Res<UiSettings>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    mut game: Query<&mut RenderTarget, (With<xivsim_render::GamePostCamera>, With<crate::game::control::GameCamera>)>,
    mut upscalers: Query<&mut xivsim_render::upscale::UpscaleCamera>,
    mut images: ResMut<Assets<Image>>,
    mut st: Local<ScaleState>,
    mut commands: Commands,
) {
    let window = windows.single().ok().filter(|w| w.physical_width() > 0 && w.physical_height() > 0);
    let Some(window) = window.filter(|_| s.gfx_scale > 0 && !game.is_empty()) else {
        if let Some(image) = st.image.take() {
            for mut t in &mut game {
                if t.as_image() == Some(&image) {
                    *t = RenderTarget::default();
                }
            }
        }
        if let Some(e) = st.upscale_cam.take() {
            commands.entity(e).try_despawn();
        }
        return;
    };
    let size = scaled_size(UVec2::new(window.physical_width(), window.physical_height()), s.gfx_scale);
    if st.image.is_none() || st.size != size {
        st.image = Some(images.add(Image::new_target_texture(size.x, size.y, bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb, None)));
        st.size = size;
    }
    let Some(handle) = st.image.clone() else { return };
    // logical size of the image = logical size of the window
    let target = ImageRenderTarget { handle: handle.clone(), scale_factor: size.x as f32 / window.width() };
    // A replacement game camera needs the image even when the window size has not changed.
    for mut t in &mut game {
        if !matches!(&*t, RenderTarget::Image(current) if current == &target) {
            *t = RenderTarget::Image(target.clone());
        }
    }
    let want_cam = xivsim_render::upscale::UpscaleCamera { source: handle, fsr: s.gfx_upscale == 1, rcas_stops: if s.gfx_upscale == 1 { rcas_stops(&s) } else { None } };
    match st.upscale_cam.and_then(|e| upscalers.get_mut(e).ok()) {
        Some(mut c) => {
            if c.source != want_cam.source || c.fsr != want_cam.fsr || c.rcas_stops != want_cam.rcas_stops {
                *c = want_cam;
            }
        }
        None => {
            // Screen teardown can remove the camera while the render scale remains enabled.
            if let Some(e) = st.upscale_cam {
                commands.entity(e).try_despawn();
            }
            let e = commands
                .spawn((Camera2d, Camera { order: 1, ..default() }, Msaa::Off, bevy::ui::IsDefaultUiCamera, want_cam))
                .id();
            st.upscale_cam = Some(e);
        }
    }
}

/// The directional light of the placeholder lighting (the preset's shadows apply to it).
#[derive(Component)]
pub struct Sun;

pub struct VideoPlugin;

impl Plugin for VideoPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(GraphicsQuality::full())
            .init_resource::<sections::Current>()
            .add_systems(Startup, fps::spawn)
            .add_systems(Update, (apply_quality, (apply_decor, apply_gfx).chain(), apply_filters, apply_scale, fps::update, sections::select))
            .add_systems(Update, sections::character_light.after(super::kit::slider::slider_input))
            .add_systems(PostUpdate, fps::style.after(super::kit::skin::retheme).before(super::kit::gameskin::fonts).before(bevy::ui::UiSystems::Prepare));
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
    mut suns: Query<(Entity, &mut DirectionalLight, &mut Transform), With<Sun>>,
    cameras: Query<(Entity, Ref<Camera3d>)>,
    mut last_shadows: Local<Option<u8>>,
    model_lighting: Option<ResMut<xivsim_render::model::ModelLighting>>,
) {
    let want = GraphicsQuality::from_settings(&s);
    // the characters' environment reflection (one cube read per metal / eye pixel) is off at the lowest preset
    let mut sun_dir = None;
    if let Some(mut ml) = model_lighting {
        if ml.env_on != s.gfx_reflections {
            ml.env_on = s.gfx_reflections;
        }
        if ml.tiles_on != s.gfx_detail {
            ml.tiles_on = s.gfx_detail;
        }
        sun_dir = Some(ml.sun_dir);
    }
    if *q != want {
        *q = want;
    }
    // Lighting probes (and unrelated settings such as the FPS counter) can
    // change every frame. Replacing the cascade and filter components would
    // invalidate their render state even if the shadow preset never changed.
    let shadows_changed = last_shadows.replace(want.shadows) != Some(want.shadows);
    let (size, cascades, reach, first) = shadow_config(want.shadows);
    if map.size != size {
        map.size = size;
    }
    let on = want.shadows > 0;
    if on {
        for (c, camera) in &cameras {
            if shadows_changed || camera.is_added() {
                commands.entity(c).insert(shadow_filter(want.shadows));
            }
        }
    }
    for (e, mut l, mut t) in &mut suns {
        if l.shadow_maps_enabled != on {
            l.shadow_maps_enabled = on;
        }
        if on {
            if shadows_changed || l.is_added() {
                commands.entity(e).insert(CascadeShadowConfigBuilder { num_cascades: cascades, maximum_distance: reach, first_cascade_far_bound: first, ..default() }.build());
            }
            // the shadow falls the way the characters are lit: away from the light of this phase (`ModelLighting::sun_dir`, towards
            // it). With the shadows off the placeholder light keeps its own direction (the image does not change).
            if let Some(d) = sun_dir {
                let transform = sun_transform(d);
                if *t != transform {
                    *t = transform;
                }
            }
        }
    }
}

/// Shadow map of the directional light by setting (1 low, 2 high): (size of a cascade, cascades, shadow distance, far bound of the
/// first cascade). IMPLEMENTATION CHOICES (the game's cascade layout is not in its files): the arena is about 40 m across and the
/// camera 15 to 30 m from it, so ONE map covers the whole scene (a second cascade costs a view more for nothing here): 1024 texels
/// over 50 m (about 5 cm a texel, 2x2 hardware filter) at low, 2048 over 50 m (about 2.4 cm, Gaussian 5x5 filter) at high.
pub fn shadow_config(level: u8) -> (usize, usize, f32, f32) {
    if level >= 2 {
        (2048, 1, 50.0, 5.0)
    } else {
        (1024, 1, 50.0, 5.0)
    }
}

/// Filter of the shadow edge by setting (1 low, 2 high).
pub fn shadow_filter(level: u8) -> ShadowFilteringMethod {
    if level >= 2 {
        ShadowFilteringMethod::Gaussian
    } else {
        ShadowFilteringMethod::Hardware2x2
    }
}

/// Transform of the shadow light: it looks from `toward_light` (the direction from the surface towards the light) at the scene. The
/// up vector avoids the degenerate case of a vertical direction.
pub fn sun_transform(toward_light: Vec3) -> Transform {
    let d = toward_light.normalize_or(Vec3::Y);
    let up = if d.y.abs() > 0.9 { Vec3::Z } else { Vec3::Y };
    Transform::IDENTITY.looking_to(-d, up)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_scale_recovers_when_both_cameras_are_replaced_without_resizing() {
        use crate::game::control::GameCamera;
        use xivsim_render::{GamePostCamera, upscale::UpscaleCamera};

        let mut app = App::new();
        app.insert_resource(UiSettings { gfx_scale: 2, ..default() })
            .init_resource::<Assets<Image>>()
            .add_systems(Update, apply_scale);
        app.world_mut().spawn((Window::default(), bevy::window::PrimaryWindow));
        let old_game = app.world_mut().spawn((RenderTarget::default(), GameCamera, GamePostCamera)).id();
        app.update();

        let world = app.world_mut();
        let (old_upscaler, old_source) = {
            let (entity, camera) = world.query::<(Entity, &UpscaleCamera)>().single(world).unwrap();
            (entity, camera.source.clone())
        };
        assert_eq!(world.get::<RenderTarget>(old_game).unwrap().as_image(), Some(&old_source));
        world.despawn(old_game);
        world.despawn(old_upscaler);
        let game = world.spawn((RenderTarget::default(), GameCamera, GamePostCamera)).id();
        app.update();

        let world = app.world_mut();
        let (upscaler, camera, target) = world
            .query_filtered::<(Entity, &UpscaleCamera, &RenderTarget), With<bevy::ui::IsDefaultUiCamera>>()
            .single(world)
            .unwrap();
        assert_ne!(upscaler, old_upscaler);
        assert_eq!(camera.source, old_source);
        assert!(matches!(target, RenderTarget::Window(_)));
        assert_eq!(world.get::<RenderTarget>(game).unwrap().as_image(), Some(&camera.source));

        world.resource_mut::<UiSettings>().gfx_scale = 0;
        app.update();
        assert!(app.world().get::<UpscaleCamera>(upscaler).is_none());
        assert!(matches!(app.world().get::<RenderTarget>(game), Some(RenderTarget::Window(_))));
    }

    /// The shadow light looks along the way the characters are lit from (away from `sun_dir`), whatever that direction is, a
    /// vertical one included (no degenerate frame), and the settings give a larger, cascaded map at high.
    #[test]
    fn shadow_light_frame_and_config() {
        for d in [Vec3::new(-0.006, 0.96, -0.27), Vec3::Y, Vec3::NEG_Y, Vec3::new(0.5, 0.2, 0.7), Vec3::ZERO] {
            let t = sun_transform(d);
            let want = if d == Vec3::ZERO { Vec3::Y } else { d.normalize() };
            assert!((*t.forward() + want).length() < 1e-4, "forward = -toward_light for {d:?}");
            assert!(t.rotation.is_normalized());
        }
        let (lo, hi) = (shadow_config(1), shadow_config(2));
        assert_eq!((lo.0, lo.1), (1024, 1));
        assert_eq!((hi.0, hi.1), (2048, 1));
        assert!(hi.3 <= hi.2, "the first cascade ends within the shadow distance");
        assert_ne!(shadow_filter(1), shadow_filter(2), "the filter follows the setting");
        // nothing outside the table: a value above 2 reads as high
        assert_eq!(shadow_config(9), hi);
    }

    /// The default settings are the full look, and the preset they amount to is "high".
    #[test]
    fn defaults_are_the_high_preset() {
        let s = UiSettings::default();
        assert_eq!(s.quality, 2);
        assert_eq!(detect_preset(&s), 2);
        let q = GraphicsQuality::from_settings(&s);
        assert_eq!((q.shadows, q.vfx_density, q.level_anim, q.level_fx), (2, 1.0, true, true));
    }

    /// A preset sets the fine settings; changing one by hand makes the preset custom, and putting it back restores it.
    #[test]
    fn presets_and_custom() {
        let mut s = UiSettings::default();
        pick(Vid::Quality, 0, &mut s);
        assert_eq!((s.quality, s.gfx_shadows, s.gfx_fog, s.gfx_density), (0, 0, 1, 2));
        pick(Vid::Sky, 1, &mut s);
        assert_eq!(s.quality, 3);
        pick(Vid::Sky, 0, &mut s);
        assert_eq!(s.quality, 0);
        // picking "custom" changes nothing else
        pick(Vid::Quality, 3, &mut s);
        assert_eq!((s.quality, s.gfx_shadows), (3, 0));
        pick(Vid::Quality, 2, &mut s);
        assert_eq!(UiSettings::default().gfx_shadows, s.gfx_shadows);
    }

    /// A settings file written before the fine settings keeps its preset: the file's `quality` stands for them.
    #[test]
    fn an_old_file_loads_and_keeps_its_preset() {
        let s: UiSettings = serde_json::from_str(r#"{"quality":0,"show_fps":true}"#).unwrap();
        let s = s.migrated();
        assert_eq!((s.quality, s.gfx_shadows, s.gfx_fog, s.gfx_density, s.show_fps), (0, 0, 1, 2, true));
        let s: UiSettings = serde_json::from_str(r#"{}"#).unwrap();
        let s = s.migrated();
        assert_eq!((s.quality, s.gfx_shadows, s.gfx_fog, s.gfx_density), (2, 2, 0, 0));
        // a file that has the fine settings is not touched by the migration
        let mut c = UiSettings::default();
        c.gfx_sky = false;
        c.quality = 3;
        let back: UiSettings = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        let back = back.migrated();
        assert!(!back.gfx_sky && back.quality == 3);
    }

    #[test]
    fn quality_changes_the_scene_but_leaves_the_camera_alone() {
        let mut s = UiSettings { arena_overview: true, ffxiv_zoom_limits: true, ..Default::default() };
        for level in [0, 1, 2, 1, 0] {
            pick(Vid::Quality, level, &mut s);
            assert_eq!(detect_preset(&s), level as u8);
            assert_eq!(s.decor_arena, level == 0);
            assert_eq!((s.gfx_sky, s.gfx_water, s.gfx_anim, s.gfx_level_fx), (level > 0, level > 0, level > 0, level > 0));
            assert_eq!((s.gfx_clouds, s.gfx_shafts, s.gfx_lights_reduced), (level == 2, level == 2, level < 2));
            assert_eq!(s.gfx_shadows, [0, SHADOW_MEDIUM, 2][level]);
            assert!(s.arena_overview && s.ffxiv_zoom_limits);
            let room = usize::from(s.decor_arena);
            pick(Vid::Decor, 1 - room, &mut s);
            assert_eq!(s.quality, 3);
            pick(Vid::Decor, room, &mut s);
            assert_eq!(s.quality, level as u8);
        }
    }

    #[test]
    fn changing_one_setting_preserves_the_model_detail_switches_and_room_choice() {
        let mut s: UiSettings = serde_json::from_str(r#"{"gfx_v":5,"quality":0,"decor_arena":true}"#).unwrap();
        s = s.migrated();
        assert!(!s.gfx_detail && !s.gfx_reflections);
        pick(Vid::Reflections, 1, &mut s);
        assert!(s.gfx_reflections && !s.gfx_detail && s.decor_arena);
        pick(Vid::Quality, 2, &mut s);
        assert!(s.gfx_detail && s.gfx_reflections && !s.decor_arena);
        pick(Vid::Detail, 0, &mut s);
        assert!(s.gfx_reflections && !s.gfx_detail && s.quality == 3);
        pick(Vid::Decor, 1, &mut s);
        assert!(s.decor_arena && !s.gfx_detail);
    }

    #[test]
    fn glare_follows_the_presets_and_old_files() {
        assert!(UiSettings::default().gfx_glare);
        for (level, want) in [(0u8, false), (1, true), (2, true)] {
            let mut s = UiSettings::default();
            apply_preset(&mut s, level);
            assert_eq!(s.gfx_glare, want, "preset {level}");
            assert_eq!(detect_preset(&s), level);
        }
        let low: UiSettings = serde_json::from_str(r#"{"gfx_v":4,"quality":0}"#).unwrap();
        assert!(!low.migrated().gfx_glare);
        let high: UiSettings = serde_json::from_str(r#"{"gfx_v":4,"quality":2}"#).unwrap();
        assert!(high.migrated().gfx_glare);
        let mut s = UiSettings::default();
        pick(Vid::Glare, 0, &mut s);
        assert_eq!((s.gfx_glare, s.quality), (false, 3));
    }

    /// The render scale is 100 % (no scaling pass) in every preset and by default, an older file loads with it, a picked scale
    /// makes the preset custom, the scaled sizes follow the ratios of FSR 1, and CAS gives way to RCAS under FSR 1 only.
    #[test]
    fn render_scale_is_off_by_default_and_sized_like_fsr() {
        for level in 0..3 {
            let mut s = UiSettings::default();
            apply_preset(&mut s, level);
            assert_eq!((s.gfx_scale, s.gfx_upscale), (0, 0), "preset {level}");
            assert!(!fsr_active(&s));
        }
        let old: UiSettings = serde_json::from_str(r#"{"gfx_v":3,"quality":2}"#).unwrap();
        let old = old.migrated();
        assert_eq!((old.gfx_scale, old.gfx_upscale, old.quality, old.gfx_v), (0, 0, 2, crate::ui::settings::GFX_VERSION));
        let wild: UiSettings = serde_json::from_str(r#"{"gfx_v":4,"gfx_scale":9,"gfx_upscale":7}"#).unwrap();
        let wild = wild.migrated();
        assert_eq!((wild.gfx_scale as usize, wild.gfx_upscale), (SCALES.len() - 1, 1));
        let mut s = UiSettings::default();
        pick(Vid::Scale, 2, &mut s);
        assert_eq!((s.gfx_scale, s.quality), (2, 3));
        assert!(!fsr_active(&s), "bilinear is the default filter");
        pick(Vid::Upscale, 1, &mut s);
        assert!(fsr_active(&s));
        pick(Vid::Scale, 0, &mut s);
        assert!(!fsr_active(&s), "FSR 1 at 100 % scales nothing: CAS keeps its place");
        pick(Vid::Upscale, 0, &mut s);
        assert_eq!(s.quality, 2);
        // the four ratios of the modes of FSR 1 (1.3, 1.5, 1.7, 2.0 per axis) at 1920 x 1080
        let w = UVec2::new(1920, 1080);
        assert_eq!(scaled_size(w, 0), w);
        assert_eq!(scaled_size(w, 1), UVec2::new(1477, 831));
        assert_eq!(scaled_size(w, 2), UVec2::new(1280, 720));
        assert_eq!(scaled_size(w, 3), UVec2::new(1129, 635));
        assert_eq!(scaled_size(w, 4), UVec2::new(960, 540));
        // sharpening drives RCAS: off = no pass, 100 % = the sharpest (0 stops), 30 % = 1.4 stops
        s.gfx_sharpen = 0;
        assert_eq!(rcas_stops(&s), None);
        s.gfx_sharpen = 3;
        assert_eq!(rcas_stops(&s), Some(0.0));
        s.gfx_sharpen = 1;
        assert!((rcas_stops(&s).unwrap() - 1.4).abs() < 1e-6);
    }

    /// The density keeps exactly its share of a count, without chance, and 1.0 drops nothing.
    #[test]
    fn density_keeps_its_share() {
        for (d, kept) in [(1.0f32, 100), (0.75, 75), (0.5, 50), (0.25, 25)] {
            assert_eq!((0..100u64).filter(|&n| keeps_nth(d, n)).count(), kept, "density {d}");
        }
        assert!(keeps_nth(1.0, 0) && keeps_nth(1.0, 7));
    }

    /// Every setting of the screen has its texts in the four locales.
    #[test]
    fn every_setting_has_texts_in_the_four_locales() {
        let files = [include_str!("../../locales/en.ftl"), include_str!("../../locales/fr.ftl"), include_str!("../../locales/de.ftl"), include_str!("../../locales/ja.ftl")];
        for f in files {
            let has = |k: &str| f.lines().any(|l| l.starts_with(&format!("{k} =")));
            for v in Vid::all() {
                assert!(has(v.label()), "{}", v.label());
                if let Some(h) = v.help() {
                    assert!(has(h), "{h}");
                }
            }
            for k in ["ui-vid-q-3", "ui-vid-shadows-2", "ui-vid-fog-2", "ui-vid-lights-half", "ui-vid-pct", "ui-vid-aa-0", "ui-vid-aa-1", "ui-vid-aa-2", "ui-vid-latency-1", "ui-vid-latency-2", "ui-vid-latency-help", "ui-vid-upscale-0", "ui-vid-upscale-1"] {
                assert!(has(k), "{k}");
            }
        }
    }

    #[test]
    fn character_light_survives_presets_and_saved_settings() {
        let mut settings = serde_json::from_str::<UiSettings>("{}").unwrap().migrated();
        assert_eq!(settings.gfx_character_light, 40);
        pick(Vid::CharacterLight, 0, &mut settings);
        apply_preset(&mut settings, 2);
        assert_eq!(settings.gfx_character_light, 0);
        pick(Vid::CharacterLight, 101, &mut settings);
        let json = serde_json::to_string(&settings).unwrap();
        let saved = serde_json::from_str::<UiSettings>(&json).unwrap().migrated();
        assert_eq!(saved.gfx_character_light, 100);
    }

    /// The image filters are off in every preset (the default image does not change), a file written before them loads with
    /// them off and keeps its fine settings, and a hand-picked filter makes the preset custom.
    #[test]
    fn image_filters_are_off_by_default_and_migrate() {
        for level in 0..3 {
            let mut s = UiSettings::default();
            apply_preset(&mut s, level);
            assert_eq!((s.gfx_aa, s.gfx_sharpen, s.gfx_latency), (0, 0, 2), "preset {level}");
            assert_eq!(detect_preset(&s), level);
        }
        let s: UiSettings = serde_json::from_str(r#"{"gfx_v":2,"quality":1,"gfx_shadows":1,"gfx_fog":0,"gfx_density":1}"#).unwrap();
        let s = s.migrated();
        assert_eq!((s.gfx_aa, s.gfx_sharpen, s.gfx_latency, s.quality, s.gfx_v), (0, 0, 2, 3, crate::ui::settings::GFX_VERSION));
        assert_eq!(detect_preset(&s), 3);
        assert!(s.gfx_clouds && s.gfx_shafts && !s.gfx_lights_reduced);
        // the medium step (14 level lights) sits between low and high in the list; the stored values of a file written before keep
        // their meaning (1 = 8 lights, 2 = 20 lights)
        let mut s = UiSettings::default();
        for (i, (stored, lights)) in [(0u8, 0usize), (1, 8), (SHADOW_MEDIUM, 14), (2, 20)].into_iter().enumerate() {
            pick(Vid::Shadows, i, &mut s);
            assert_eq!(s.gfx_shadows, stored);
            assert_eq!(shadow_step(stored), i);
            assert_eq!(xivsim_render::bg::shadow_lights::ceiling_of(stored), if cfg!(target_arch = "wasm32") { lights.min(4) } else { lights });
        }
        assert_eq!(GraphicsQuality::from_settings(&UiSettings { gfx_shadows: SHADOW_MEDIUM, ..UiSettings::default() }).shadows, 1);
        // the level light shadows: a toggle, off by default (also for a file written before it), outside the presets
        assert!(is_toggle(Vid::LevelShadows) && Vid::all().contains(&Vid::LevelShadows));
        let old: UiSettings = serde_json::from_str(r#"{"gfx_v":4,"quality":2,"gfx_shadows":2}"#).unwrap();
        assert_eq!((old.gfx_level_shadows, old.gfx_shadows), (false, 2));
        let mut s = UiSettings::default();
        assert_eq!(toggled(Vid::LevelShadows, &s), Some(false));
        let q = s.quality;
        pick(Vid::LevelShadows, 1, &mut s);
        assert!(s.gfx_level_shadows);
        assert_eq!(s.quality, q, "the experimental setting does not touch the preset");
        let mut s = UiSettings::default();
        pick(Vid::Aa, 2, &mut s);
        assert_eq!((s.gfx_aa, s.quality), (2, 3));
        pick(Vid::Aa, 0, &mut s);
        assert_eq!(s.quality, 2);
        pick(Vid::Latency, 1, &mut s);
        assert_eq!((s.gfx_latency, frame_latency(&s).map(|n| n.get())), (1, if cfg!(target_arch = "wasm32") { None } else { Some(1) }));
        let wild: UiSettings = serde_json::from_str(r#"{"gfx_v":3,"gfx_aa":9,"gfx_sharpen":9,"gfx_latency":0}"#).unwrap();
        let wild = wild.migrated();
        assert_eq!((wild.gfx_aa, wild.gfx_sharpen as usize, wild.gfx_latency), (2, SHARPNESS.len() - 1, 1));
    }
}
