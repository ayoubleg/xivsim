//! Component kit of the interface, direction Strike x FFXIV (docs/tech/ui.md): slanted controls and cut-corner slate
//! plates with a thin light frame and a hard offset shadow, italic condensed titles, gold = interaction and headers,
//! role colours, thick gold focus frame with a pointer.
//!
//! - [`theme`]: colour tokens;
//! - [`plate`]: the one custom UI material (cut corners, slants, frame, sheen, hard shadow);
//! - [`text`]: faces, styles, localized labels;
//! - [`field`]: the single-line text field;
//! - [`touch`]: fingers as mouse / pinch / virtual stick, the compact layout switch;
//! - [`input`]: pointer hit test, focus, keyboard / pad navigation, reticle;
//! - [`widgets`]: spawn helpers (panel, button, tab, row, bar, token, chip, glyph, selector, modal), tooltip, toast,
//!   hint bar;
//! - [`dropdown`]: the selector's arrows and the list of its choices;
//! - [`slider`]: the slider (drag, click, keys) and the check box.

pub mod dropdown;
pub mod field;
pub mod gameskin;
pub mod gfx;
pub mod input;
pub mod plate;
pub mod skin;
pub mod slider;
#[cfg(not(target_arch = "wasm32"))]
pub mod script;
pub mod text;
pub mod theme;
pub mod touch;
pub mod uibatch;
#[cfg(not(target_arch = "wasm32"))]
pub mod uidraws;
pub mod widgets;

use bevy::prelude::*;

pub use input::{Activate, DragMsg, DragPhase, Focus, Focusable, Hit, Interact, NavMsg, StepMsg, UiBlock};
pub use plate::Look;
pub use text::{Style, Tr};
pub use theme::Theme;
pub use dropdown::{Choices, DropState, PickMsg};
pub use slider::{CheckMsg, SliderMsg};
pub use widgets::{Hint, Hints, Kit, Selected, ToastMsg, Tooltip};

static UI_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Span of interface work (one per interface system), added to the frame's interface cost when dropped.
pub struct Cost(bevy::platform::time::Instant);

impl Cost {
    pub fn start() -> Cost {
        Cost(bevy::platform::time::Instant::now())
    }
}

impl Drop for Cost {
    fn drop(&mut self) {
        let ns = self.0.elapsed().as_nanos() as u64;
        UI_NS.fetch_add(ns, std::sync::atomic::Ordering::Relaxed);
        UI_TOTAL_NS.fetch_add(ns, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Interface CPU time since the start, ns (never reset: the bench mode takes the difference per frame).
static UI_TOTAL_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn total_cost_ns() -> u64 {
    UI_TOTAL_NS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Interface CPU time since the last call, ns.
pub fn take_cost_ns() -> u64 {
    UI_NS.swap(0, std::sync::atomic::Ordering::Relaxed)
}

/// The kit: resources, the plate material, input, and the shared widgets (reticle, tooltip, toast, hint bar).
pub struct KitPlugin {
    pub lang: String,
}

impl Plugin for KitPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(not(target_arch = "wasm32"))]
        app.add_plugins((script::ScriptPlugin, uidraws::UiDrawsPlugin));
        // the game's interface files (docs/tech/ui-game-assets.md): the "ffxiv" theme is offered only when they are there
        gfx::probe(&super::home::pack_root());
        app.add_plugins((uibatch::UiBatchPlugin, plate::PlatePlugin, input::InputPlugin, touch::TouchPlugin, gfx::GfxPlugin, gameskin::GameSkinPlugin))
            .init_resource::<gfx::GameGfx>()
            .init_resource::<Theme>()
            .init_resource::<skin::Built>()
            .insert_resource(Tr::new(&self.lang))
            .init_resource::<Hints>()
            .add_message::<ToastMsg>()
            .add_message::<PickMsg>()
            .add_message::<SliderMsg>()
            .add_message::<CheckMsg>()
            .init_resource::<DropState>()
            .add_systems(PreStartup, skin::pick)
            .add_systems(Startup, (widgets::spawn_tooltip, widgets::spawn_hint_bar))
            .add_systems(First, (skin::remember, skin::pick, skin::retheme).chain())
            .add_systems(
                PostUpdate,
                (
                    text::refresh_i18n,
                    widgets::retranslate_tips,
                    widgets::control_looks,
                    plate::apply_looks,
                    widgets::bar_fills,
                    widgets::tooltip,
                    widgets::tooltip_width,
                    widgets::snaps,
                )
                    .chain()
                    .before(bevy::ui::UiSystems::Prepare),
            )
            .add_systems(Update, (widgets::toasts, widgets::hint_bar, (field::edit, field::focus_look, field::show).chain()))
            .add_systems(Update, (slider::slider_input, slider::checkbox_flip, slider::slider_visuals, slider::checkbox_visuals, slider::checkbox_game).chain())
            .add_systems(Update, (dropdown::selector_click,dropdown::drop_input, dropdown::drop_place, dropdown::selector_inks).chain());
    }
}
