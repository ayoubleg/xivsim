//! Key bindings: the one table of the actions a player can bind (stable id, label key, default = the keys the game always
//! used), the current bindings, their text (help lines, hotbar, the settings screen), and the form kept in `settings.json`.
//!
//! Everything that reads a key in the fight goes through [`Bindings`] (`game::control`, targeting, hotbar, timeline, HUD
//! toggles). Keys are kept by physical code (`KeyCode`, the same on AZERTY and QWERTY) and named for the player with the
//! layout guessed from the language (French = AZERTY). Purely local: nothing here goes through the session.
//!
//! Left fixed on purpose (not in the table): Escape (back / menu), Enter / Space / arrows / Tab / `[` `]` as navigation of the
//! interface's own screens (focus, steps, tabs), F7 (enter the interface), Ctrl+V and Backspace in text fields, the
//! development keys F1 (overlay), F3 (debug view) and F8 (dev panels, gallery), the gamepad. The mouse buttons are in the
//! table (the code reads them there) but the screen does not rebind them yet.

use std::collections::BTreeMap;

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use super::kit::text::Tr;

pub mod screen;

/// Version of the `keys` field of `settings.json`.
pub const KEYS_VERSION: u8 = 1;

/// Modifier bits of a binding.
pub const CTRL: u8 = 1;
pub const SHIFT: u8 = 2;
pub const ALT: u8 = 4;

/// Menu sections of the screen (label key `ui-kc-<name>`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cat {
    Movement,
    Camera,
    Target,
    Actions,
    Time,
    Interface,
    Mouse,
}

impl Cat {
    pub const SHOWN: [Cat; 6] = [Cat::Movement, Cat::Camera, Cat::Target, Cat::Actions, Cat::Time, Cat::Interface];

    pub fn label(self) -> &'static str {
        match self {
            Cat::Movement => "ui-kc-movement",
            Cat::Camera => "ui-kc-camera",
            Cat::Target => "ui-kc-target",
            Cat::Actions => "ui-kc-actions",
            Cat::Time => "ui-kc-time",
            Cat::Interface => "ui-kc-interface",
            Cat::Mouse => "ui-kc-mouse",
        }
    }
}

/// What a binding is: a key with the modifiers it needs, or a mouse button.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bind {
    /// `code` is canonical (Shift / Control / Alt stand for either side); `mods` = [`CTRL`] | [`SHIFT`] | [`ALT`] held with it
    Key { code: KeyCode, mods: u8 },
    Mouse(MouseButton),
}

macro_rules! acts {
    ($( $v:ident, $id:literal, $label:literal, $cat:ident, $def:expr, $rebind:literal; )+) => {
        /// The actions of the table.
        #[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
        pub enum Act { $( $v ),+ }

        /// One line of the table.
        pub struct Def {
            pub act: Act,
            /// stable identifier, the one written in `settings.json`
            pub id: &'static str,
            /// label key of the interface's texts
            pub label: &'static str,
            pub cat: Cat,
            pub default: Option<Bind>,
            /// the screen lets the player rebind it
            pub rebind: bool,
        }

        /// The table, in display order.
        pub const DEFS: &[Def] = &[ $( Def { act: Act::$v, id: $id, label: $label, cat: Cat::$cat, default: $def, rebind: $rebind } ),+ ];
    };
}

const fn k(code: KeyCode) -> Option<Bind> {
    Some(Bind::Key { code, mods: 0 })
}

const fn km(code: KeyCode, mods: u8) -> Option<Bind> {
    Some(Bind::Key { code, mods })
}

acts! {
    MoveForward, "move_forward", "ui-ka-move-forward", Movement, k(KeyCode::KeyW), true;
    MoveBack, "move_back", "ui-ka-move-back", Movement, k(KeyCode::KeyS), true;
    MoveLeft, "move_left", "ui-ka-move-left", Movement, k(KeyCode::KeyA), true;
    MoveRight, "move_right", "ui-ka-move-right", Movement, k(KeyCode::KeyD), true;
    Jump, "jump", "ui-ka-jump", Movement, k(KeyCode::Space), true;
    CamFree, "cam_free", "ui-ka-cam-free", Camera, k(KeyCode::KeyG), true;
    CamTop, "cam_top", "ui-ka-cam-top", Camera, k(KeyCode::KeyV), true;
    CamZoomIn, "cam_zoom_in", "ui-ka-cam-zoom-in", Camera, k(KeyCode::NumpadAdd), true;
    CamZoomOut, "cam_zoom_out", "ui-ka-cam-zoom-out", Camera, k(KeyCode::NumpadSubtract), true;
    CamPrevSeat, "cam_prev_seat", "ui-ka-cam-prev-seat", Camera, k(KeyCode::PageUp), true;
    CamNextSeat, "cam_next_seat", "ui-ka-cam-next-seat", Camera, k(KeyCode::PageDown), true;
    TakeSeat, "take_seat", "ui-ka-take-seat", Camera, k(KeyCode::KeyJ), true;
    FlyUp, "fly_up", "ui-ka-fly-up", Camera, k(KeyCode::KeyE), true;
    FlyDown, "fly_down", "ui-ka-fly-down", Camera, k(KeyCode::KeyQ), true;
    FlyFast, "fly_fast", "ui-ka-fly-fast", Camera, k(KeyCode::ShiftLeft), true;
    // Holding Ctrl while moving forward can close the browser tab with Ctrl+W.
    FlyCtrl, "fly_ctrl", "ui-ka-fly-ctrl", Camera, k(if cfg!(target_arch = "wasm32") { KeyCode::KeyX } else { KeyCode::ControlLeft }), true;
    // camera tool (free camera): copy the pose as a TOML block; narrow / widen the vertical FOV
    CamCopy, "cam_copy", "ui-ka-cam-copy", Camera, k(KeyCode::KeyC), true;
    CamFovDown, "cam_fov_down", "ui-ka-cam-fov-down", Camera, k(KeyCode::Minus), true;
    CamFovUp, "cam_fov_up", "ui-ka-cam-fov-up", Camera, k(KeyCode::Equal), true;
    TargetNext, "target_next", "ui-ka-target-next", Target, k(KeyCode::Tab), true;
    TargetPrev, "target_prev", "ui-ka-target-prev", Target, km(KeyCode::Tab, SHIFT), true;
    Focus, "focus", "ui-ka-focus", Target, k(KeyCode::KeyF), true;
    ClearFocus, "clear_focus", "ui-ka-clear-focus", Target, km(KeyCode::KeyF, SHIFT), true;
    Slot1, "slot_1", "ui-ka-slot-1", Actions, k(KeyCode::Digit1), true;
    Slot2, "slot_2", "ui-ka-slot-2", Actions, k(KeyCode::Digit2), true;
    Slot3, "slot_3", "ui-ka-slot-3", Actions, k(KeyCode::Digit3), true;
    Slot4, "slot_4", "ui-ka-slot-4", Actions, k(KeyCode::Digit4), true;
    Slot5, "slot_5", "ui-ka-slot-5", Actions, k(KeyCode::Digit5), true;
    Slot6, "slot_6", "ui-ka-slot-6", Actions, k(KeyCode::Digit6), true;
    Pause, "pause", "ui-ka-pause", Time, k(KeyCode::KeyP), true;
    SpeedDown, "speed_down", "ui-ka-speed-down", Time, k(KeyCode::BracketLeft), true;
    SpeedUp, "speed_up", "ui-ka-speed-up", Time, k(KeyCode::BracketRight), true;
    SeekBack, "seek_back", "ui-ka-seek-back", Time, k(KeyCode::ArrowLeft), true;
    SeekFwd, "seek_fwd", "ui-ka-seek-fwd", Time, k(KeyCode::ArrowRight), true;
    Restart, "restart", "ui-ka-restart", Time, k(KeyCode::Home), true;
    Timeline, "timeline", "ui-ka-timeline", Interface, k(KeyCode::KeyT), true;
    TimelineSkin, "timeline_skin", "ui-ka-timeline-skin", Interface, km(KeyCode::KeyT, SHIFT), true;
    HideUi, "hide_ui", "ui-ka-hide-ui", Interface, k(KeyCode::F6), true;
    HudLayout, "hud_layout", "ui-ka-hud-layout", Interface, k(KeyCode::F9), true;
    // no key by default: the player picks one (opens the multiplayer panel of the fight)
    Multiplayer, "multiplayer", "ui-ka-multiplayer", Interface, None, true;
    OrbitA, "orbit_a", "ui-ka-orbit-a", Mouse, Some(Bind::Mouse(MouseButton::Left)), false;
    OrbitB, "orbit_b", "ui-ka-orbit-b", Mouse, Some(Bind::Mouse(MouseButton::Right)), false;
    Select, "select", "ui-ka-select", Mouse, Some(Bind::Mouse(MouseButton::Left)), false;
}

impl Act {
    pub fn def(self) -> &'static Def {
        &DEFS[self as usize]
    }

    pub fn from_id(id: &str) -> Option<Act> {
        DEFS.iter().find(|d| d.id == id).map(|d| d.act)
    }

    /// The hotbar slot of the i-th action (0-based), if the table has one.
    pub fn slot(i: usize) -> Option<Act> {
        [Act::Slot1, Act::Slot2, Act::Slot3, Act::Slot4, Act::Slot5, Act::Slot6].get(i).copied()
    }
}

/// Folds the right-hand modifier keys into the left-hand ones (a binding means either side).
pub fn canon(code: KeyCode) -> KeyCode {
    match code {
        KeyCode::ShiftRight => KeyCode::ShiftLeft,
        KeyCode::ControlRight => KeyCode::ControlLeft,
        KeyCode::AltRight => KeyCode::AltLeft,
        c => c,
    }
}

/// The modifier bit a key stands for.
pub fn modifier_of(code: KeyCode) -> Option<u8> {
    match canon(code) {
        KeyCode::ShiftLeft => Some(SHIFT),
        KeyCode::ControlLeft => Some(CTRL),
        KeyCode::AltLeft => Some(ALT),
        _ => None,
    }
}

/// Modifiers held now.
pub fn mods_held(keys: &ButtonInput<KeyCode>) -> u8 {
    let mut m = 0;
    if keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]) {
        m |= CTRL;
    }
    if keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) {
        m |= SHIFT;
    }
    if keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]) {
        m |= ALT;
    }
    m
}

fn both(code: KeyCode) -> [KeyCode; 2] {
    match canon(code) {
        KeyCode::ShiftLeft => [KeyCode::ShiftLeft, KeyCode::ShiftRight],
        KeyCode::ControlLeft => [KeyCode::ControlLeft, KeyCode::ControlRight],
        KeyCode::AltLeft => [KeyCode::AltLeft, KeyCode::AltRight],
        c => [c, c],
    }
}

/// Keys a binding can take. Anything else (Escape, Enter, the development F-keys, F7...) is refused by the screen.
pub fn bindable(code: KeyCode) -> bool {
    NAMES.iter().any(|c| *c == canon(code))
}

/// Keys the screen reads as "clear this binding".
pub fn is_clear_key(code: KeyCode) -> bool {
    matches!(code, KeyCode::Backspace | KeyCode::Delete)
}

/// Every key a binding can take (serialized by the `Debug` name of the code).
const NAMES: &[KeyCode] = &[
    KeyCode::KeyA, KeyCode::KeyB, KeyCode::KeyC, KeyCode::KeyD, KeyCode::KeyE, KeyCode::KeyF, KeyCode::KeyG, KeyCode::KeyH, KeyCode::KeyI,
    KeyCode::KeyJ, KeyCode::KeyK, KeyCode::KeyL, KeyCode::KeyM, KeyCode::KeyN, KeyCode::KeyO, KeyCode::KeyP, KeyCode::KeyQ, KeyCode::KeyR,
    KeyCode::KeyS, KeyCode::KeyT, KeyCode::KeyU, KeyCode::KeyV, KeyCode::KeyW, KeyCode::KeyX, KeyCode::KeyY, KeyCode::KeyZ,
    KeyCode::Digit0, KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3, KeyCode::Digit4, KeyCode::Digit5, KeyCode::Digit6, KeyCode::Digit7,
    KeyCode::Digit8, KeyCode::Digit9,
    KeyCode::F2, KeyCode::F4, KeyCode::F5, KeyCode::F6, KeyCode::F9, KeyCode::F10, KeyCode::F11, KeyCode::F12,
    KeyCode::Space, KeyCode::Tab, KeyCode::ArrowLeft, KeyCode::ArrowRight, KeyCode::ArrowUp, KeyCode::ArrowDown,
    KeyCode::Home, KeyCode::End, KeyCode::PageUp, KeyCode::PageDown, KeyCode::Insert,
    KeyCode::Backquote, KeyCode::Minus, KeyCode::Equal, KeyCode::BracketLeft, KeyCode::BracketRight, KeyCode::Backslash, KeyCode::Semicolon,
    KeyCode::Quote, KeyCode::Comma, KeyCode::Period, KeyCode::Slash, KeyCode::IntlBackslash,
    KeyCode::Numpad0, KeyCode::Numpad1, KeyCode::Numpad2, KeyCode::Numpad3, KeyCode::Numpad4, KeyCode::Numpad5, KeyCode::Numpad6,
    KeyCode::Numpad7, KeyCode::Numpad8, KeyCode::Numpad9, KeyCode::NumpadAdd, KeyCode::NumpadSubtract, KeyCode::NumpadMultiply,
    KeyCode::NumpadDivide, KeyCode::NumpadDecimal,
    KeyCode::ShiftLeft, KeyCode::ControlLeft, KeyCode::AltLeft,
];

fn code_from_name(name: &str) -> Option<KeyCode> {
    NAMES.iter().copied().find(|c| format!("{c:?}") == name)
}

fn button_name(b: MouseButton) -> Option<&'static str> {
    Some(match b {
        MouseButton::Left => "Left",
        MouseButton::Right => "Right",
        MouseButton::Middle => "Middle",
        MouseButton::Back => "Back",
        MouseButton::Forward => "Forward",
        MouseButton::Other(_) => return None,
    })
}

impl Bind {
    /// The text kept in `settings.json`: `Ctrl+Shift+Alt+<KeyCode name>`, or `Mouse:<button>`.
    pub fn encode(&self) -> String {
        match *self {
            Bind::Key { code, mods } => {
                let mut s = String::new();
                for (bit, name) in [(CTRL, "Ctrl+"), (SHIFT, "Shift+"), (ALT, "Alt+")] {
                    if mods & bit != 0 {
                        s.push_str(name);
                    }
                }
                s.push_str(&format!("{:?}", canon(code)));
                s
            }
            Bind::Mouse(b) => format!("Mouse:{}", button_name(b).unwrap_or("Left")),
        }
    }

    /// Inverse of [`Bind::encode`]; `None` for anything that is not a known key (a hand-edited or newer file).
    pub fn decode(s: &str) -> Option<Bind> {
        if let Some(b) = s.strip_prefix("Mouse:") {
            return [MouseButton::Left, MouseButton::Right, MouseButton::Middle, MouseButton::Back, MouseButton::Forward].into_iter().find(|m| button_name(*m) == Some(b)).map(Bind::Mouse);
        }
        let mut rest = s;
        let mut mods = 0;
        loop {
            let (bit, tail) = if let Some(t) = rest.strip_prefix("Ctrl+") {
                (CTRL, t)
            } else if let Some(t) = rest.strip_prefix("Shift+") {
                (SHIFT, t)
            } else if let Some(t) = rest.strip_prefix("Alt+") {
                (ALT, t)
            } else {
                break;
            };
            mods |= bit;
            rest = tail;
        }
        let code = code_from_name(rest)?;
        // a modifier alone is a key of its own, never "Shift+Shift"
        if modifier_of(code).is_some() && mods != 0 {
            return None;
        }
        Some(Bind::Key { code, mods })
    }

    /// The text the player reads (`Ctrl+Shift+F`); French is taken for an AZERTY keyboard.
    pub fn label(&self, tr: &Tr) -> String {
        match *self {
            Bind::Key { code, mods } => {
                let mut s = String::new();
                for (bit, id) in [(CTRL, "ui-kn-ctrl"), (SHIFT, "ui-kn-shift"), (ALT, "ui-kn-alt")] {
                    if mods & bit != 0 {
                        s.push_str(&tr.t(id));
                        s.push('+');
                    }
                }
                s.push_str(&key_name(code, tr));
                s
            }
            Bind::Mouse(b) => tr.t(match b {
                MouseButton::Left => "ui-kn-mouse-left",
                MouseButton::Right => "ui-kn-mouse-right",
                MouseButton::Middle => "ui-kn-mouse-middle",
                _ => "ui-kn-mouse-other",
            }),
        }
    }
}

/// The keyboard layout the key names are printed for. It only changes the label of a physical key: bindings stay
/// physical key codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Qwerty,
    Azerty,
    Qwertz,
}

impl Layout {
    pub const ALL: [Layout; 3] = [Layout::Qwerty, Layout::Azerty, Layout::Qwertz];

    /// What a player of this language most likely has: French AZERTY, German QWERTZ, otherwise QWERTY.
    pub fn for_lang(lang: &str) -> Layout {
        match lang {
            "fr" => Layout::Azerty,
            "de" => Layout::Qwertz,
            _ => Layout::Qwerty,
        }
    }

    /// Id kept in `settings.json` and shown as the layout's name.
    pub fn id(self) -> &'static str {
        match self {
            Layout::Qwerty => "qwerty",
            Layout::Azerty => "azerty",
            Layout::Qwertz => "qwertz",
        }
    }

    pub fn from_id(id: &str) -> Option<Layout> {
        Layout::ALL.into_iter().find(|l| l.id() == id)
    }

    /// The layout in use: the player's explicit choice (`settings.json`, `""` = none) wins, whatever the language.
    pub fn resolve(choice: &str, lang: &str) -> Layout {
        Layout::from_id(choice).unwrap_or_else(|| Layout::for_lang(lang))
    }

    /// The next choice of the settings button: by language, then each layout, then by language again.
    pub fn next_choice(choice: &str) -> &'static str {
        match Layout::from_id(choice) {
            None => Layout::Qwerty.id(),
            Some(Layout::Qwerty) => Layout::Azerty.id(),
            Some(Layout::Azerty) => Layout::Qwertz.id(),
            Some(Layout::Qwertz) => "",
        }
    }
}

/// The player's explicit layout choice as the key labels read it (0 = none, else 1 + index in [`Layout::ALL`]); kept
/// in step with `UiSettings::kb_layout` by the keys screen's `sync_layout`, so that every label is printed through it.
static CHOICE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Records the player's choice (`""` or an unknown id = by language). True when it changed.
pub fn set_choice(choice: &str) -> bool {
    let v = Layout::from_id(choice).map_or(0, |l| 1 + Layout::ALL.iter().position(|x| *x == l).unwrap() as u8);
    CHOICE.swap(v, std::sync::atomic::Ordering::Relaxed) != v
}

fn choice() -> &'static str {
    match CHOICE.load(std::sync::atomic::Ordering::Relaxed) {
        0 => "",
        n => Layout::ALL[(n - 1) as usize].id(),
    }
}

/// The layout the labels are printed for now.
pub fn layout(tr: &Tr) -> Layout {
    Layout::resolve(choice(), &tr.lang)
}

/// Name of a key as printed on the player's keyboard (the layout: the player's choice, else from the interface language).
pub fn key_name(code: KeyCode, tr: &Tr) -> String {
    key_name_in(code, tr, layout(tr))
}

/// [`key_name`] for a given layout. Differences from QWERTY that are listed: AZERTY A/Q, W/Z, M and the semicolon key;
/// QWERTZ Y/Z and the keys carrying the German letters and signs (ß ü + # ö ä -). Left as the QWERTY name on purpose: the
/// dead keys of the German layout (Backquote ^, Equal ´) and AZERTY's other punctuation, which vary with the variant.
pub fn key_name_in(code: KeyCode, tr: &Tr, layout: Layout) -> String {
    let azerty = layout == Layout::Azerty;
    let qwertz = layout == Layout::Qwertz;
    let special = |id: &str| tr.t(id);
    let s = match canon(code) {
        KeyCode::KeyA if azerty => "Q".to_string(),
        KeyCode::KeyQ if azerty => "A".to_string(),
        KeyCode::KeyW if azerty => "Z".to_string(),
        KeyCode::KeyZ if azerty => "W".to_string(),
        KeyCode::KeyM if azerty => ",".to_string(),
        KeyCode::Semicolon if azerty => "M".to_string(),
        KeyCode::KeyY if qwertz => "Z".to_string(),
        KeyCode::KeyZ if qwertz => "Y".to_string(),
        KeyCode::Minus if qwertz => "ß".to_string(),
        KeyCode::BracketLeft if qwertz => "Ü".to_string(),
        KeyCode::BracketRight if qwertz => "+".to_string(),
        KeyCode::Backslash if qwertz => "#".to_string(),
        KeyCode::Semicolon if qwertz => "Ö".to_string(),
        KeyCode::Quote if qwertz => "Ä".to_string(),
        KeyCode::Slash if qwertz => "-".to_string(),
        c @ (KeyCode::KeyA | KeyCode::KeyB | KeyCode::KeyC | KeyCode::KeyD | KeyCode::KeyE | KeyCode::KeyF | KeyCode::KeyG | KeyCode::KeyH | KeyCode::KeyI | KeyCode::KeyJ | KeyCode::KeyK | KeyCode::KeyL | KeyCode::KeyM | KeyCode::KeyN | KeyCode::KeyO | KeyCode::KeyP | KeyCode::KeyQ | KeyCode::KeyR | KeyCode::KeyS | KeyCode::KeyT | KeyCode::KeyU | KeyCode::KeyV | KeyCode::KeyW | KeyCode::KeyX | KeyCode::KeyY | KeyCode::KeyZ) => {
                format!("{c:?}").trim_start_matches("Key").to_string()
            }
            c @ (KeyCode::Digit0 | KeyCode::Digit1 | KeyCode::Digit2 | KeyCode::Digit3 | KeyCode::Digit4 | KeyCode::Digit5 | KeyCode::Digit6 | KeyCode::Digit7 | KeyCode::Digit8 | KeyCode::Digit9) => {
                format!("{c:?}").trim_start_matches("Digit").to_string()
            }
            c @ (KeyCode::Numpad0 | KeyCode::Numpad1 | KeyCode::Numpad2 | KeyCode::Numpad3 | KeyCode::Numpad4 | KeyCode::Numpad5 | KeyCode::Numpad6 | KeyCode::Numpad7 | KeyCode::Numpad8 | KeyCode::Numpad9) => {
                format!("{}{}", special("ui-kn-num"), format!("{c:?}").trim_start_matches("Numpad"))
            }
            KeyCode::NumpadAdd => special("ui-kn-num-plus"),
            KeyCode::NumpadSubtract => special("ui-kn-num-minus"),
            KeyCode::NumpadMultiply => format!("{}*", special("ui-kn-num")),
            KeyCode::NumpadDivide => format!("{}/", special("ui-kn-num")),
            KeyCode::NumpadDecimal => format!("{}.", special("ui-kn-num")),
            KeyCode::Space => special("ui-kn-space"),
            KeyCode::Tab => special("ui-kn-tab"),
            KeyCode::ArrowLeft => special("ui-kn-left"),
            KeyCode::ArrowRight => special("ui-kn-right"),
            KeyCode::ArrowUp => special("ui-kn-up"),
            KeyCode::ArrowDown => special("ui-kn-down"),
            KeyCode::Home => special("ui-kn-home"),
            KeyCode::End => special("ui-kn-end"),
            KeyCode::PageUp => special("ui-kn-pageup"),
            KeyCode::PageDown => special("ui-kn-pagedown"),
            KeyCode::Insert => special("ui-kn-insert"),
            KeyCode::ShiftLeft => special("ui-kn-shift"),
            KeyCode::ControlLeft => special("ui-kn-ctrl"),
            KeyCode::AltLeft => special("ui-kn-alt"),
            KeyCode::Backquote => "`".into(),
            KeyCode::Minus => "-".into(),
            KeyCode::Equal => "=".into(),
            KeyCode::BracketLeft => "[".into(),
            KeyCode::BracketRight => "]".into(),
            KeyCode::Backslash => "\\".into(),
            KeyCode::Semicolon => ";".into(),
            KeyCode::Quote => "'".into(),
            KeyCode::Comma => ",".into(),
            KeyCode::Period => ".".into(),
            KeyCode::Slash => "/".into(),
            KeyCode::IntlBackslash => "<".into(),
            // F2, F5...
            c => format!("{c:?}"),
        };
    s
}

/// The form kept in `settings.json`: the actions whose binding is not the default (`""` = no key at all).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeysSaved {
    /// version of this form ([`KEYS_VERSION`]); 0 = no field in the file
    pub v: u8,
    /// action id -> [`Bind::encode`] text
    pub bind: BTreeMap<String, String>,
}

/// Reads the `keys` field of a settings file without ever failing: a wrong shape gives the defaults, a wrong entry is
/// skipped (so a hand-edited or newer file never costs the player the rest of their settings).
pub fn lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<KeysSaved, D::Error> {
    let v = serde_json::Value::deserialize(d).unwrap_or_default();
    let mut out = KeysSaved::default();
    if let Some(o) = v.as_object() {
        out.v = o.get("v").and_then(|v| v.as_u64()).map(|v| v.min(255) as u8).unwrap_or(0);
        if let Some(b) = o.get("bind").and_then(|b| b.as_object()) {
            for (k, v) in b {
                if let Some(s) = v.as_str() {
                    out.bind.insert(k.clone(), s.to_string());
                }
            }
        }
    }
    Ok(out)
}

/// The current bindings of the local player.
#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct Bindings {
    slots: Vec<Option<Bind>>,
}

impl Default for Bindings {
    fn default() -> Bindings {
        Bindings { slots: DEFS.iter().map(|d| d.default).collect() }
    }
}

impl Bindings {
    /// The defaults with the saved changes applied; unknown actions and invalid keys are ignored.
    pub fn from_saved(s: &KeysSaved) -> Bindings {
        let mut b = Bindings::default();
        for (id, text) in &s.bind {
            let Some(act) = Act::from_id(id) else { continue };
            if !act.def().rebind {
                continue;
            }
            if text.is_empty() {
                b.slots[act as usize] = None;
            } else if let Some(bind @ Bind::Key { .. }) = Bind::decode(text) {
                b.slots[act as usize] = Some(bind);
            }
        }
        b
    }

    /// What to write: only the actions that differ from their default.
    pub fn to_saved(&self) -> KeysSaved {
        let mut s = KeysSaved { v: KEYS_VERSION, bind: BTreeMap::new() };
        for d in DEFS.iter().filter(|d| d.rebind) {
            let cur = self.get(d.act);
            if cur != d.default {
                s.bind.insert(d.id.to_string(), cur.map(|b| b.encode()).unwrap_or_default());
            }
        }
        s
    }

    pub fn get(&self, a: Act) -> Option<Bind> {
        self.slots[a as usize]
    }

    /// Assign an exact chord in one step. The previous owner gets this action's
    /// old binding, including None when the action was unbound.
    pub fn set(&mut self, a: Act, b: Option<Bind>) -> Option<Act> {
        let old = self.get(a);
        if old == b {
            return None;
        }
        let other = b.and_then(|key| self.conflict(a, key));
        if let Some(other) = other {
            self.slots[other as usize] = old;
        }
        self.slots[a as usize] = b;
        other
    }

    pub fn reset(&mut self, a: Act) -> Option<Act> {
        self.set(a, a.def().default)
    }

    pub fn reset_all(&mut self) {
        *self = Bindings::default();
    }

    /// The other action that already has this exact binding (same key, same modifiers).
    pub fn conflict(&self, a: Act, b: Bind) -> Option<Act> {
        DEFS.iter().find(|d| d.act != a && d.rebind && self.get(d.act) == Some(b)).map(|d| d.act)
    }

    /// The modifiers of `a`'s binding are held and no other action bound to the same key asks for more of them (Shift+Tab
    /// is "previous target", not also "next target"; Shift+F clears the focus, it does not set it).
    fn mods_ok(&self, a: Act, code: KeyCode, mods: u8, keys: &ButtonInput<KeyCode>) -> bool {
        let held = mods_held(keys);
        if held & mods != mods {
            return false;
        }
        !DEFS.iter().any(|d| {
            d.act != a
                && matches!(self.get(d.act), Some(Bind::Key { code: c, mods: m }) if canon(c) == canon(code) && m & mods == mods && m != mods && held & m == m)
        })
    }

    /// The key of `a` is down (with its modifiers).
    pub fn pressed(&self, a: Act, keys: &ButtonInput<KeyCode>) -> bool {
        match self.get(a) {
            Some(Bind::Key { code, mods }) => keys.any_pressed(both(code)) && self.mods_ok(a, code, mods, keys),
            _ => false,
        }
    }

    /// The key of `a` went down this frame (with its modifiers).
    pub fn just_pressed(&self, a: Act, keys: &ButtonInput<KeyCode>) -> bool {
        match self.get(a) {
            Some(Bind::Key { code, mods }) => keys.any_just_pressed(both(code)) && self.mods_ok(a, code, mods, keys),
            _ => false,
        }
    }

    /// The mouse button of a mouse action (the default when the action is bound to something else).
    pub fn button(&self, a: Act) -> MouseButton {
        match self.get(a) {
            Some(Bind::Mouse(b)) => b,
            _ => match a.def().default.unwrap_or(Bind::Mouse(MouseButton::Left)) {
                Bind::Mouse(b) => b,
                _ => MouseButton::Left,
            },
        }
    }

    /// Text of the binding of `a` for a help line or a hotbar key (`None` = no key: the localized "not set").
    pub fn text(&self, a: Act, tr: &Tr) -> String {
        self.get(a).map(|b| b.label(tr)).unwrap_or_else(|| tr.t("ui-kn-none"))
    }

    /// Several actions as one short text: single characters run together (`WASD`), the rest are joined by `/`.
    pub fn text_of(&self, acts: &[Act], tr: &Tr) -> String {
        let parts: Vec<String> = acts.iter().map(|a| self.text(*a, tr)).collect();
        if parts.iter().all(|p| p.chars().count() == 1) {
            parts.concat()
        } else {
            parts.join("/")
        }
    }
}

/// The arguments of the help lines (`ui-key-*`, `ui-game-keys`): one per name used by the texts.
pub fn help_args(b: &Bindings, tr: &Tr) -> Vec<(&'static str, xivsim_sim_core::TextArg)> {
    use xivsim_sim_core::TextArg::Raw;
    let t = |a: Act| Raw(b.text(a, tr));
    vec![
        ("move", Raw(b.text_of(&[Act::MoveForward, Act::MoveLeft, Act::MoveBack, Act::MoveRight], tr))),
        ("jump", t(Act::Jump)),
        ("slot1", t(Act::Slot1)),
        ("slot2", t(Act::Slot2)),
        ("tnext", t(Act::TargetNext)),
        ("tprev", t(Act::TargetPrev)),
        ("focus", t(Act::Focus)),
        ("unfocus", t(Act::ClearFocus)),
        ("pause", t(Act::Pause)),
        ("slower", t(Act::SpeedDown)),
        ("faster", t(Act::SpeedUp)),
        ("seekback", t(Act::SeekBack)),
        ("seekfwd", t(Act::SeekFwd)),
        ("restart", t(Act::Restart)),
        ("timeline", t(Act::Timeline)),
        ("skin", t(Act::TimelineSkin)),
        ("prev", t(Act::CamPrevSeat)),
        ("next", t(Act::CamNextSeat)),
        ("free", t(Act::CamFree)),
        ("top", t(Act::CamTop)),
        ("up", t(Act::FlyUp)),
        ("down", t(Act::FlyDown)),
        ("fast", t(Act::FlyFast)),
        ("ctrl", t(Act::FlyCtrl)),
        ("seat", t(Act::TakeSeat)),
        ("hide", t(Act::HideUi)),
        ("layout", t(Act::HudLayout)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(down: &[KeyCode]) -> ButtonInput<KeyCode> {
        let mut k = ButtonInput::<KeyCode>::default();
        for c in down {
            k.press(*c);
        }
        k
    }

    #[test]
    fn the_defaults_are_the_keys_the_game_always_used() {
        let b = Bindings::default();
        let want = [
            (Act::MoveForward, KeyCode::KeyW), (Act::MoveBack, KeyCode::KeyS), (Act::MoveLeft, KeyCode::KeyA), (Act::MoveRight, KeyCode::KeyD),
            (Act::Jump, KeyCode::Space), (Act::CamFree, KeyCode::KeyG), (Act::CamTop, KeyCode::KeyV), (Act::CamPrevSeat, KeyCode::PageUp),
            (Act::CamNextSeat, KeyCode::PageDown), (Act::TakeSeat, KeyCode::KeyJ), (Act::FlyUp, KeyCode::KeyE), (Act::FlyDown, KeyCode::KeyQ),
            (Act::FlyFast, KeyCode::ShiftLeft), (Act::TargetNext, KeyCode::Tab), (Act::Focus, KeyCode::KeyF),
            (Act::Slot1, KeyCode::Digit1), (Act::Slot2, KeyCode::Digit2), (Act::Slot3, KeyCode::Digit3), (Act::Slot4, KeyCode::Digit4),
            (Act::Slot5, KeyCode::Digit5), (Act::Slot6, KeyCode::Digit6), (Act::Pause, KeyCode::KeyP), (Act::SpeedDown, KeyCode::BracketLeft),
            (Act::SpeedUp, KeyCode::BracketRight), (Act::SeekBack, KeyCode::ArrowLeft), (Act::SeekFwd, KeyCode::ArrowRight),
            (Act::Restart, KeyCode::Home), (Act::Timeline, KeyCode::KeyT), (Act::HideUi, KeyCode::F6), (Act::HudLayout, KeyCode::F9),
        ];
        for (a, c) in want {
            assert_eq!(b.get(a), Some(Bind::Key { code: c, mods: 0 }), "{a:?}");
        }
        #[cfg(not(target_arch = "wasm32"))]
        assert_eq!(b.get(Act::FlyCtrl), k(KeyCode::ControlLeft));
        #[cfg(target_arch = "wasm32")]
        {
            assert_eq!(b.get(Act::FlyCtrl), k(KeyCode::KeyX));
            let forward_in_camera = keys(&[KeyCode::KeyX, KeyCode::KeyW]);
            assert!(b.pressed(Act::FlyCtrl, &forward_in_camera));
            assert!(b.pressed(Act::MoveForward, &forward_in_camera));
        }
        assert_eq!(b.get(Act::TargetPrev), Some(Bind::Key { code: KeyCode::Tab, mods: SHIFT }));
        assert_eq!(b.get(Act::ClearFocus), Some(Bind::Key { code: KeyCode::KeyF, mods: SHIFT }));
        assert_eq!(b.get(Act::TimelineSkin), Some(Bind::Key { code: KeyCode::KeyT, mods: SHIFT }));
        assert_eq!(b.get(Act::Multiplayer), None, "no key by default");
        assert_eq!((b.button(Act::OrbitA), b.button(Act::OrbitB), b.button(Act::Select)), (MouseButton::Left, MouseButton::Right, MouseButton::Left));
        // a fresh table has nothing to save
        assert_eq!(b.to_saved().bind.len(), 0);
    }

    #[test]
    fn the_table_is_consistent() {
        for (i, d) in DEFS.iter().enumerate() {
            assert_eq!(d.act as usize, i, "{} is out of order", d.id);
            assert_eq!(Act::from_id(d.id), Some(d.act));
            assert_eq!(DEFS.iter().filter(|o| o.id == d.id).count(), 1);
            if let Some(Bind::Key { code, .. }) = d.default {
                assert!(bindable(code), "{} default is not a bindable key", d.id);
            }
        }
        // no two default keys collide
        for a in DEFS.iter().filter(|d| d.rebind) {
            for o in DEFS.iter().filter(|d| d.rebind && d.act != a.act) {
                assert_ne!(a.default, o.default, "{} / {}", a.id, o.id);
            }
        }
        // every key name round-trips
        for c in NAMES {
            let b = Bind::Key { code: *c, mods: 0 };
            assert_eq!(Bind::decode(&b.encode()), Some(b));
        }
    }

    #[test]
    fn a_change_survives_a_round_trip_through_json() {
        let mut b = Bindings::default();
        b.set(Act::Pause, Some(Bind::Key { code: KeyCode::KeyO, mods: CTRL | SHIFT }));
        b.set(Act::Jump, None);
        let saved = b.to_saved();
        assert_eq!(saved.bind.get("pause").map(String::as_str), Some("Ctrl+Shift+KeyO"));
        assert_eq!(saved.bind.get("jump").map(String::as_str), Some(""));
        let text = serde_json::to_string(&saved).unwrap();
        let back: KeysSaved = serde_json::from_str(&text).unwrap();
        assert_eq!(Bindings::from_saved(&back), b);
        // inside the whole settings file
        let mut s = super::super::settings::UiSettings::default();
        s.keys = saved;
        let file = serde_json::to_string(&s).unwrap();
        let s2: super::super::settings::UiSettings = serde_json::from_str(&file).unwrap();
        assert_eq!(Bindings::from_saved(&s2.keys), b);
    }

    #[test]
    fn the_layout_defaults_from_the_language_and_the_choice_wins() {
        assert_eq!(Layout::resolve("", "fr"), Layout::Azerty);
        assert_eq!(Layout::resolve("", "de"), Layout::Qwertz);
        assert_eq!(Layout::resolve("", "en"), Layout::Qwerty);
        assert_eq!(Layout::resolve("", "ja"), Layout::Qwerty);
        // an unknown id is no choice
        assert_eq!(Layout::resolve("dvorak", "de"), Layout::Qwertz);
        // an explicit choice is kept whatever the language becomes
        for lang in ["en", "fr", "de", "ja"] {
            assert_eq!(Layout::resolve("qwertz", lang), Layout::Qwertz);
            assert_eq!(Layout::resolve("azerty", lang), Layout::Azerty);
            assert_eq!(Layout::resolve("qwerty", lang), Layout::Qwerty);
        }
        // the button cycles through by-language, the three layouts and back
        let mut c = "";
        let mut seen = Vec::new();
        for _ in 0..4 {
            c = Layout::next_choice(c);
            seen.push(c);
        }
        assert_eq!(seen, ["qwerty", "azerty", "qwertz", ""]);
    }

    #[test]
    fn the_choice_survives_a_save_and_a_bad_value_is_ignored() {
        let mut s = super::super::settings::UiSettings::default();
        assert_eq!(s.kb_layout, "");
        s.kb_layout = "qwertz".into();
        s.lang = "fr".into();
        let back: super::super::settings::UiSettings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.kb_layout, "qwertz");
        // the language changes, the choice stays
        assert_eq!(Layout::resolve(&back.kb_layout, "fr"), Layout::Qwertz);
        // a file of an older version has none; a wrong type keeps the rest of the file
        let old: super::super::settings::UiSettings = serde_json::from_str(r#"{"lang":"de"}"#).unwrap();
        assert_eq!(Layout::resolve(&old.kb_layout, &old.lang), Layout::Qwertz);
        let bad: super::super::settings::UiSettings = serde_json::from_str(r#"{"lang":"fr","kb_layout":[1]}"#).unwrap();
        assert_eq!((bad.lang.as_str(), bad.kb_layout.as_str()), ("fr", ""));
    }

    #[test]
    fn qwertz_swaps_y_and_z_and_labels_the_german_keys() {
        let tr = Tr::new("de");
        let n = |c, l| key_name_in(c, &tr, l);
        assert_eq!(n(KeyCode::KeyY, Layout::Qwertz), "Z");
        assert_eq!(n(KeyCode::KeyZ, Layout::Qwertz), "Y");
        assert_eq!(n(KeyCode::KeyY, Layout::Qwerty), "Y");
        assert_eq!(n(KeyCode::KeyZ, Layout::Azerty), "W");
        assert_eq!(n(KeyCode::KeyA, Layout::Qwertz), "A");
        assert_eq!(n(KeyCode::Semicolon, Layout::Qwertz), "Ö");
        assert_eq!(n(KeyCode::Minus, Layout::Qwertz), "ß");
        assert_eq!(n(KeyCode::Slash, Layout::Qwertz), "-");
        assert_eq!(n(KeyCode::Semicolon, Layout::Azerty), "M");
        // the binding is the physical key either way
        assert_eq!(Bind::decode("KeyZ"), Some(Bind::Key { code: KeyCode::KeyZ, mods: 0 }));
    }

    #[test]
    fn an_old_file_keeps_the_defaults() {
        let s: super::super::settings::UiSettings = serde_json::from_str(r#"{"scale":1.0,"scale_v":1,"lang":"fr"}"#).unwrap();
        assert_eq!(s.keys.v, 0);
        assert_eq!(Bindings::from_saved(&s.keys), Bindings::default());
    }

    #[test]
    fn unknown_actions_and_invalid_keys_are_ignored() {
        let s: super::super::settings::UiSettings = serde_json::from_str(
            r#"{"lang":"en","keys":{"v":9,"bind":{"warp_drive":"KeyX","jump":"NotAKey","pause":"KeyO","focus":"Shift+Shift","seek_fwd":7,"orbit_a":"Mouse:Middle"}}}"#,
        )
        .unwrap();
        let b = Bindings::from_saved(&s.keys);
        assert_eq!(b.get(Act::Pause), Some(Bind::Key { code: KeyCode::KeyO, mods: 0 }));
        assert_eq!(b.get(Act::Jump), Some(Bind::Key { code: KeyCode::Space, mods: 0 }));
        assert_eq!(b.get(Act::Focus), Some(Bind::Key { code: KeyCode::KeyF, mods: 0 }));
        assert_eq!(b.get(Act::SeekFwd), Some(Bind::Key { code: KeyCode::ArrowRight, mods: 0 }));
        // the mouse is not rebindable yet: a file cannot move it
        assert_eq!(b.button(Act::OrbitA), MouseButton::Left);
        // a wrong shape for the whole field keeps the rest of the file
        let s: super::super::settings::UiSettings = serde_json::from_str(r#"{"lang":"fr","keys":[1,2]}"#).unwrap();
        assert_eq!(s.lang, "fr");
        assert_eq!(Bindings::from_saved(&s.keys), Bindings::default());
    }

    #[test]
    fn a_conflict_is_found_and_the_swap_exchanges_the_keys() {
        let mut b = Bindings::default();
        let want = Bind::Key { code: KeyCode::KeyP, mods: 0 };
        assert_eq!(b.conflict(Act::Jump, want), Some(Act::Pause));
        assert_eq!(b.conflict(Act::Pause, want), None);
        // the same key with other modifiers is another binding
        assert_eq!(b.conflict(Act::Jump, Bind::Key { code: KeyCode::KeyP, mods: CTRL }), None);
        assert_eq!(b.set(Act::Jump, Some(want)), Some(Act::Pause));
        assert_eq!(b.get(Act::Jump), Some(want));
        assert_eq!(b.get(Act::Pause), Some(Bind::Key { code: KeyCode::Space, mods: 0 }));
        assert_eq!(b.conflict(Act::Pause, Bind::Key { code: KeyCode::Space, mods: 0 }), None);
        b.reset_all();
        assert_eq!(b, Bindings::default());
    }

    #[test]
    fn camera_takes_digits_in_six_steps_and_both_sides_survive_a_reload() {
        let mut b = Bindings::default();
        let cameras = [Act::CamFree, Act::CamTop, Act::CamZoomIn, Act::CamZoomOut, Act::CamPrevSeat, Act::CamNextSeat];
        for (i, cam) in cameras.into_iter().enumerate() {
            let slot = Act::slot(i).unwrap();
            assert_eq!(b.set(cam, slot.def().default), Some(slot));
            assert_eq!(b.get(slot), cam.def().default);
            assert_eq!(b.get(cam), slot.def().default);
        }
        let mut restored = Bindings::from_saved(&b.to_saved());
        assert_eq!(restored, b);
        for (i, cam) in cameras.into_iter().enumerate() {
            assert_eq!(restored.reset(cam), Act::slot(i));
        }
        assert_eq!(restored, Bindings::default());
    }

    #[test]
    fn swapping_an_unbound_key_preserves_modified_shortcuts() {
        let mut b = Bindings::default();
        assert_eq!(b.set(Act::Multiplayer, k(KeyCode::Tab)), Some(Act::TargetNext));
        assert_eq!(b.get(Act::TargetNext), None);
        assert_eq!(b.get(Act::TargetPrev), km(KeyCode::Tab, SHIFT));
        assert_eq!(b.set(Act::Multiplayer, k(KeyCode::Tab)), None);
        assert_eq!(Bindings::from_saved(&b.to_saved()), b);
        assert_eq!(b.reset(Act::TargetNext), Some(Act::Multiplayer));
        assert_eq!(b, Bindings::default());
    }

    #[test]
    fn modifiers_pick_the_most_specific_binding() {
        let b = Bindings::from_saved(&KeysSaved {
            v: KEYS_VERSION,
            bind: BTreeMap::from([("fly_ctrl".into(), k(KeyCode::ControlLeft).unwrap().encode())]),
        });
        // Tab = next target, Shift+Tab = previous
        let k = keys(&[KeyCode::Tab]);
        assert!(b.pressed(Act::TargetNext, &k) && !b.pressed(Act::TargetPrev, &k));
        let k = keys(&[KeyCode::Tab, KeyCode::ShiftRight]);
        assert!(!b.pressed(Act::TargetNext, &k) && b.pressed(Act::TargetPrev, &k));
        // a modifier on its own is a key: either side counts
        assert!(b.pressed(Act::FlyFast, &keys(&[KeyCode::ShiftRight])));
        assert!(b.pressed(Act::FlyCtrl, &keys(&[KeyCode::ControlLeft])));
        // Ctrl + W still moves (the extra modifier is not asked about)
        assert!(b.pressed(Act::MoveForward, &keys(&[KeyCode::KeyW, KeyCode::ControlLeft])));
        // an unbound action never fires
        let mut b = Bindings::default();
        b.set(Act::MoveForward, None);
        assert!(!b.pressed(Act::MoveForward, &keys(&[KeyCode::KeyW])));
    }

    #[test]
    fn keys_are_named_for_the_layout() {
        let en = Tr::new("en");
        let fr = Tr::new("fr");
        let b = Bindings::default();
        assert_eq!(b.text_of(&[Act::MoveForward, Act::MoveLeft, Act::MoveBack, Act::MoveRight], &en), "WASD");
        assert_eq!(b.text_of(&[Act::MoveForward, Act::MoveLeft, Act::MoveBack, Act::MoveRight], &fr), "ZQSD");
        assert_eq!(Bind::Key { code: KeyCode::KeyF, mods: SHIFT | CTRL }.label(&en), "Ctrl+Shift+F");
        assert_eq!(b.text(Act::Jump, &en), "Space");
        assert_eq!(b.text(Act::Jump, &fr), "Espace");
        let mut b = b;
        b.set(Act::Jump, None);
        assert_eq!(b.text(Act::Jump, &en), "None");
    }
}
