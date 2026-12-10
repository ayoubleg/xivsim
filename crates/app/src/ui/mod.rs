//! The interface (docs/PLAN.md "Interface : entièrement neuve"; direction Strike x FFXIV, docs/tech/ui.md), written
//! once with Bevy UI for the exe and the browser. Reads only the session client's view (`game::Shown`, the pack's
//! static data) and sends only `PlayerCommand`s / host controls through the client (`game::Outbox`).
//!
//! - [`kit`]: components (plates, buttons, tabs, rows, bars, tokens, tooltip, toast, modal, focus frame, hint bar);
//! - [`gallery`]: `xivsim --ui-gallery`, every component in every state;
//! - [`fight`]: the in-fight HUD (party, enmity, target / focus, info, actions, nameplates, cactbot-style timeline,
//!   debrief);
//! - [`icons`]: the game's icons from the pack at run time;
//! - [`settings`]: local settings (language, scale, layout, timeline toggles, learned casts);
//! - [`video`]: video settings (FPS counter and limit, vsync, window mode and size, graphics quality).

pub mod audiomenu;
/// The character creator / importer (native only: it reads the player's game folder).
#[cfg(not(target_arch = "wasm32"))]
pub mod creator;
pub mod fight;
pub mod gallery;
/// The "Game files" settings: game folder, benchmark folder, read-the-game switch (native only).
#[cfg(not(target_arch = "wasm32"))]
pub mod gamefiles;
pub mod home;
pub mod icons;
pub mod keys;
pub mod lobby;
pub mod kit;
pub mod settings;
pub mod video;

/// Resolution of the app's window. Natively the scale factor is forced to 1 so the size is the real number of rendered
/// pixels; in a browser the page's real device pixel ratio stays, so one interface unit is one CSS pixel (a phone's
/// 812 x 375 page is a compact layout, not a 2436 x 1125 desktop one).
pub fn resolution(w: u32, h: u32) -> bevy::window::WindowResolution {
    let r = bevy::window::WindowResolution::new(w, h);
    #[cfg(target_arch = "wasm32")]
    {
        r
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        r.with_scale_factor_override(1.0)
    }
}
