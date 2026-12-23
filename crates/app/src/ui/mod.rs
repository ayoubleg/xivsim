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
mod sign_art;
/// "Browse..." buttons next to the path fields: the system's file dialog (native only).
#[cfg(not(target_arch = "wasm32"))]
pub mod picker;
pub mod keys;
pub mod lobby;
pub mod kit;
mod party;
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

#[cfg(target_arch = "wasm32")]
pub(crate) fn open_external(url: &str) -> bool {
    web_sys::window().is_some_and(|window| window.open_with_url_and_target(url, "_blank").ok().flatten().is_some())
}

#[cfg(windows)]
pub(crate) fn open_external(url: &str) -> bool {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

    let url: Vec<u16> = url.encode_utf16().chain([0]).collect();
    // SAFETY: the UTF-16 URL is NUL-terminated and lives through the call.
    // All optional arguments are null. The default handler must accept the
    // URL before we exit, including when Windows has no browser configured.
    let result = unsafe { ShellExecuteW(null_mut(), null(), url.as_ptr(), null(), null(), SW_SHOWNORMAL) };
    result as isize > 32
}

#[cfg(not(any(windows, target_arch = "wasm32")))]
pub(crate) fn open_external(url: &str) -> bool {
    use std::process::{Command, Stdio};
    // Pass the fixed URL as one argument, without a command interpreter.
    #[cfg(target_os = "macos")]
    let mut cmd = Command::new("open");
    #[cfg(not(target_os = "macos"))]
    let mut cmd = Command::new("xdg-open");
    let Ok(mut child) = cmd.arg(url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else { return false };
    let _ = std::thread::Builder::new().spawn(move || child.wait());
    true
}
