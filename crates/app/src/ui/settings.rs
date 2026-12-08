//! Interface settings kept on this machine (docs/tech/ui.md "Réglages"): language, UI scale, HUD layout (moved panels),
//! the cactbot-style timeline toggles, and what the timeline learned (casts seen per pack / phase / strat). Native: a
//! JSON file in the user's config folder (`%APPDATA%\xivsim\ui.json`, `$XDG_CONFIG_HOME` or `~/.config/xivsim/ui.json`);
//! web: the page's `localStorage` (key `xivsim.ui`). Never shared with the session: purely local.

use std::collections::BTreeMap;

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

/// Skin of the cactbot-style timeline widget.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimelineSkin {
    /// same look as the rest of the interface
    #[default]
    Themed,
    /// plain flat bars, like cactbot's default style
    Classic,
}

/// One cast seen in a run: phase time (s), action id, caster name id.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SeenCast {
    pub t: f64,
    pub aid: u32,
    pub caster: u32,
    pub cast_s: f64,
}

#[derive(Resource, Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings {
    pub lang: String,
    pub scale: f32,
    /// meaning of `scale` in this file ([`SCALE_VERSION`]); a file without it predates the 1080p base
    #[serde(default = "zero_version")]
    pub scale_v: u8,
    /// panel id -> (left, top) in UI units
    pub layout: BTreeMap<String, (f32, f32)>,
    pub timeline_shown: bool,
    pub timeline_skin: TimelineSkin,
    pub strip_collapsed: bool,
    /// "<pack>/<phase>/<strat>" -> casts seen (cactbot-style timeline)
    pub learned: BTreeMap<String, Vec<SeenCast>>,
    /// telegraph colour preset (placeholder: not applied yet)
    pub telegraph_preset: u8,
    /// [`progress_key`] -> attempts on that mechanic / start point (home board cards)
    pub progress: BTreeMap<String, Progress>,
    /// multiplayer: the nickname and the relay address of the "Play together" card, kept for the next time
    pub nick: String,
    pub server: String,
    /// party list order, seat keys (the user's drag order; seats missing from it follow in the default order)
    pub party_order: Vec<String>,
    /// training (R10 / R12): prevented deaths of the seats a person pilots / of the bot seats, for the fights started
    /// from the home board
    pub immortal_players: bool,
    pub immortal_bots: bool,
    /// "<pack>/<option id>" -> value the user set for a pack option (`[[option]]` of pack.toml); absent = the pack's default
    pub pack_options: BTreeMap<String, bool>,
    /// video (`ui::video`): the FPS counter, the frame limit (0 = none), vertical sync, borderless full screen, the
    /// window size in pixels (0 = as launched) and the graphics quality preset (0 low, 1 medium, 2 high)
    pub show_fps: bool,
    pub fps_limit: u16,
    pub vsync: bool,
    pub fullscreen: bool,
    pub window_w: u32,
    pub window_h: u32,
    pub quality: u8,
    /// decor (`ui::video`): only the ground platform (true) or the whole room (false)
    pub decor_arena: bool,
    /// player label above the characters: false = the job icon (default), true = the role sigil (MT, OT, H1...)
    pub plate_role: bool,
    /// interface theme (`kit::theme::THEMES`; empty = the default, the first)
    pub theme: String,
    /// id of the last fight (pack) started from the home board (empty = none yet)
    pub last_pack: String,
    /// the mode the home board was left on: `solo`, `host` or `join` (empty = solo)
    pub home_mode: String,
    /// HUD layout mode (`fight::hudlayout`): "<theme>/<element id>" -> where the user put it and whether it is hidden
    pub hud: BTreeMap<String, HudSlot>,
    /// key bindings the player changed (`ui::keys`): versioned, only what differs from the defaults; never lost to a bad entry
    #[serde(deserialize_with = "super::keys::lenient")]
    pub keys: super::keys::KeysSaved,
    /// keyboard layout the key names are printed for (`ui::keys::Layout` id; empty = from the language); the player's
    /// choice, kept whatever the language. A value of the wrong type reads as empty.
    #[serde(deserialize_with = "lenient_string")]
    pub kb_layout: String,
    /// sound effects of the fights (`game::audio`): the switch and the general volume (percent, 0 to 100). Local, like the
    /// others; the same for every theme. Without an audio pack nothing plays whatever they say.
    pub sound_on: bool,
    pub sound_volume: u8,
    /// music of the fights (`game::audio::music`): the switch and its own volume (percent), apart from the effects'
    pub music_on: bool,
    pub music_volume: u8,
}

fn lenient_string<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(serde_json::Value::deserialize(d).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default())
}

/// Where a HUD element sits: the screen corner it hangs from (0 top-left, 1 top-right, 2 bottom-left, 3 bottom-right;
/// 255 = no position, hidden only) and its distance from that corner as a fraction of the screen width / height.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HudSlot {
    pub corner: u8,
    pub x: f32,
    pub y: f32,
    pub hidden: bool,
}

/// Local record of the attempts on one mechanic or start point.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    /// runs that reached their end
    pub tries: u32,
    /// of which ended clean
    pub clean: u32,
}

/// "<pack>/<phase>/m:<mechanic>" or "<pack>/<phase>/s:<start point>" (a full pull is not recorded).
pub fn progress_key(pack: &str, mode: &xivsim_sim_core::RunMode) -> Option<String> {
    match mode {
        xivsim_sim_core::RunMode::Mechanic { phase, mechanic } => Some(format!("{pack}/{phase}/m:{mechanic}")),
        xivsim_sim_core::RunMode::Phase { phase, start } => Some(format!("{pack}/{phase}/s:{start}")),
        _ => None,
    }
}

impl Default for UiSettings {
    fn default() -> UiSettings {
        UiSettings {
            lang: String::new(),
            scale: 1.0,
            scale_v: SCALE_VERSION,
            layout: BTreeMap::new(),
            timeline_shown: true,
            timeline_skin: TimelineSkin::Themed,
            strip_collapsed: false,
            learned: BTreeMap::new(),
            telegraph_preset: 0,
            progress: BTreeMap::new(),
            nick: String::new(),
            server: String::new(),
            party_order: Vec::new(),
            immortal_players: false,
            immortal_bots: false,
            pack_options: BTreeMap::new(),
            show_fps: false,
            fps_limit: 0,
            // what the windows used before the setting existed: no vertical sync, no limit
            vsync: false,
            fullscreen: false,
            window_w: 0,
            window_h: 0,
            quality: 2,
            decor_arena: false,
            plate_role: false,
            theme: String::new(),
            last_pack: String::new(),
            home_mode: String::new(),
            hud: BTreeMap::new(),
            keys: Default::default(),
            kb_layout: String::new(),
            sound_on: true,
            sound_volume: DEFAULT_SOUND_VOLUME,
            music_on: true,
            music_volume: DEFAULT_MUSIC_VOLUME,
        }
    }
}

/// General volume of the sound effects when the file has none (percent; an engine choice).
pub const DEFAULT_SOUND_VOLUME: u8 = 70;
/// Volume of the music when nothing is saved (percent; an engine choice, below the effects so they stay audible).
pub const DEFAULT_MUSIC_VOLUME: u8 = 50;

/// Settings changed: write them at the end of the frame (at most every 0.5 s).
#[derive(Resource, Default)]
pub struct Dirty {
    pub at: Option<f64>,
}

impl Dirty {
    pub fn mark(&mut self, now: f64) {
        if self.at.is_none() {
            self.at = Some(now + 0.5);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))?;
    Some(base.join("xivsim").join("ui.json"))
}

pub fn load() -> UiSettings {
    #[cfg(not(target_arch = "wasm32"))]
    let text = path().and_then(|p| std::fs::read_to_string(p).ok());
    #[cfg(target_arch = "wasm32")]
    let text = web_sys::window().and_then(|w| w.local_storage().ok().flatten()).and_then(|s| s.get_item("xivsim.ui").ok().flatten());
    text.and_then(|t| serde_json::from_str::<UiSettings>(&t).ok()).unwrap_or_default().migrated()
}

fn zero_version() -> u8 {
    0
}

pub fn save(s: &UiSettings) {
    let Ok(text) = serde_json::to_string(s) else { return };
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(p) = path() {
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Err(e) = std::fs::write(&p, text) {
            warn!("XIVSIM_UI settings {}: {e}", p.display());
        }
    }
    #[cfg(target_arch = "wasm32")]
    if let Some(st) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = st.set_item("xivsim.ui", &text);
    }
}

/// Interface scale choices, as in the game (R36): 50 % to 200 % of the automatic scale, see [`effective_scale`].
pub const SCALES: [f32; 7] = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];

/// Index in [`SCALES`] of the choice closest to a scale setting (a tie goes to the larger choice).
pub fn scale_index(current: f32) -> usize {
    let mut best = 0;
    for (i, v) in SCALES.iter().enumerate() {
        if (v - current).abs() <= (SCALES[best] - current).abs() + 1e-6 {
            best = i;
        }
    }
    best
}

/// Settings written before the 1080p base (`scale_v` 0) were a fraction of `min(w / 1280, h / 720)`; the new base is `h / 1080`
/// (1.5 times smaller), so the same look on screen is 1.5 times the old value (old values above 1 were held to 1), rounded to
/// the nearest step: old 1.0 -> 150 %, old 0.75 -> 112.5 % -> 125 %.
pub fn migrate_scale(old: f32) -> f32 {
    SCALES[scale_index(old.clamp(0.75, 1.0) * 1.5)]
}

/// The texts of the [`SCALES`] choices (locale key `ui-scale-pct`).
pub fn scale_labels(tr: &super::kit::Tr) -> Vec<String> {
    SCALES.iter().map(|v| tr.ta("ui-scale-pct", vec![("n", xivsim_sim_core::TextArg::Int((v * 100.0).round() as i64))])).collect()
}

/// Version of the meaning of `UiSettings::scale` (0 = the 720p base, 1 = the 1080p base).
pub const SCALE_VERSION: u8 = 1;

impl UiSettings {
    /// Brings a loaded file to the current meaning of the scale setting.
    pub fn migrated(mut self) -> UiSettings {
        if self.scale_v < SCALE_VERSION {
            self.scale = migrate_scale(self.scale);
            self.scale_v = SCALE_VERSION;
        }
        self
    }
}

/// The scale setting after one step (`d` = -1 / +1), wrapping around the choices.
pub fn step_scale(current: f32, d: i32) -> f32 {
    SCALES[(scale_index(current) as i32 + d).rem_euclid(SCALES.len() as i32) as usize]
}

/// R36: the game lets the player pick the interface size at any resolution (50 to 200 %), 4K included. The automatic scale
/// (100 %) is `height / 1080` (1.0 at 1080p, 2.0 at 4K, 1.333 at 1440p, 0.667 at 720p), held by the width the same way
/// (`width / 1920`), so the interface keeps the same size relative to the window at every resolution; the setting is a
/// factor of it. (Before: `min(width / 1280, height / 720)` and a setting of 75 % or 100 % only.)
const DESIGN: Vec2 = Vec2::new(1920.0, 1080.0);

/// The effective interface scale for a window of `win` logical units and the scale `setting`.
/// The compact layout's design size (landscape; swapped for a portrait window): what a phone-sized window must hold.
const DESIGN_COMPACT: Vec2 = Vec2::new(680.0, 340.0);

pub fn effective_scale(win: Vec2, setting: f32) -> f32 {
    // phone-sized windows have their own, smaller layout (kit::touch::Compact): 100 % there is one logical px per CSS px
    if super::kit::touch::is_compact(win) {
        let design = if win.y > win.x { Vec2::new(DESIGN_COMPACT.y, DESIGN_COMPACT.x) } else { DESIGN_COMPACT };
        let fit = (win / design).min_element().max(0.5);
        return setting.clamp(0.5, 1.0).min(fit);
    }
    let fit = (win / DESIGN).min_element().max(0.25);
    fit * setting.clamp(0.5, 2.0)
}

/// Keeps `UiScale` at the setting and the window size (the `Window` logical size follows the OS scale factor).
pub fn apply_scale(s: Res<UiSettings>, windows: Query<&Window, With<bevy::window::PrimaryWindow>>, mut scale: ResMut<UiScale>) {
    let Ok(w) = windows.single() else { return };
    let want = effective_scale(Vec2::new(w.width(), w.height()), s.scale);
    if (scale.0 - want).abs() > 1e-3 {
        scale.0 = want;
    }
}

/// Writes the settings once they settled (`--no-ui-save` keeps captures from touching the user's file).
pub fn flush(s: Res<UiSettings>, mut dirty: ResMut<Dirty>, time: Res<Time<Real>>) {
    if dirty.at.is_some_and(|t| time.elapsed_secs_f64() >= t) {
        dirty.at = None;
        if !crate::game::args::raw_args().iter().any(|a| a == "--no-ui-save" || a == "--ui-scale") {
            save(&s);
        }
    }
}

#[cfg(test)]
mod scale_tests {
    use super::*;

    #[test]
    fn the_setting_never_outgrows_the_window() {
        let at = |w: f32, h: f32, s: f32| effective_scale(Vec2::new(w, h), s);
        // 100 % = window height / 1080, no cap above 100 %
        assert_eq!(at(1920.0, 1080.0, 1.0), 1.0);
        assert!((at(1280.0, 720.0, 1.0) - 2.0 / 3.0).abs() < 1e-6);
        assert!((at(1280.0, 720.0, 1.5) - 1.0).abs() < 1e-6);
        assert!((at(2560.0, 1440.0, 1.0) - 4.0 / 3.0).abs() < 1e-6);
        assert_eq!(at(3840.0, 2160.0, 1.0), 2.0);
        assert_eq!(at(3840.0, 2160.0, 0.5), 1.0);
        assert_eq!(at(3840.0, 2160.0, 2.0), 4.0);
        // held by the width as well: an ultra-narrow window is not scaled by its height
        assert_eq!(at(960.0, 1080.0, 1.0), 0.5);
        // phone sizes: 100 % holds at 812 x 375 and 375 x 812, the setting still shrinks it
        assert_eq!(at(812.0, 375.0, 1.0), 1.0);
        assert_eq!(at(375.0, 812.0, 1.0), 1.0);
        assert_eq!(at(812.0, 375.0, 0.75), 0.75);
    }

    #[test]
    fn the_steps_are_50_to_200_percent() {
        assert_eq!(SCALES, [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0]);
        assert_eq!(step_scale(1.0, 1), 1.25);
        assert_eq!(step_scale(1.0, -1), 0.75);
        assert_eq!(step_scale(2.0, 1), 0.5);
        assert_eq!(step_scale(0.5, -1), 2.0);
        assert_eq!(step_scale(1.3, 0), 1.25);
        assert_eq!(step_scale(1.125, 0), 1.25);
    }

    #[test]
    fn an_old_setting_keeps_its_size_on_screen() {
        assert_eq!(migrate_scale(1.0), 1.5);
        assert_eq!(migrate_scale(0.75), 1.25);
        assert_eq!(migrate_scale(1.5), 1.5);
        assert_eq!(migrate_scale(0.5), 1.25);
        // a file without `scale_v` is migrated once; a current one is left alone
        let old: UiSettings = serde_json::from_str(r#"{"scale":1.0}"#).unwrap();
        assert_eq!(old.scale_v, 0);
        let old = old.migrated();
        assert_eq!((old.scale, old.scale_v), (1.5, SCALE_VERSION));
        assert_eq!(old.clone().migrated().scale, 1.5);
        let new: UiSettings = serde_json::from_str(r#"{"scale":1.0,"scale_v":1}"#).unwrap();
        assert_eq!(new.migrated().scale, 1.0);
        assert_eq!(UiSettings::default().migrated().scale, 1.0);
    }
}
