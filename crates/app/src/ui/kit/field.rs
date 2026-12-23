//! Single-line text field of the kit: a cell plate that takes the keyboard while it has the focus (click, Tab or the
//! arrows to reach it). It edits its own text (typed characters, Backspace); Enter or Escape leaves it, which is
//! done by the keyboard / pad navigation (`input.rs` knows a focused field is "typing": Space and Left / Right are
//! then text, not navigation). The text is read back from the [`TextField`] by the screen that owns it.

use bevy::input::keyboard::KeyboardInput;
use bevy::input::ButtonState;
use bevy::prelude::*;

use super::input::{Focus, Focusable, Hit, Interact};
use super::plate::Look;
use super::text::Tr;
use super::theme::Theme;
use super::widgets::{cut, Kit, LookSet, Selected};
use super::Style;

/// A text field. `value` is the whole content; `text` is the node that shows it.
#[derive(Component)]
pub struct TextField {
    pub value: String,
    /// Ctrl+A selects the whole value until replacement, deletion or blur.
    pub(crate) select_all: bool,
    /// at most this many characters
    pub max: usize,
    /// Fluent key of the text shown while the field is empty and unfocused
    pub hint: String,
    /// accepted characters
    pub accept: fn(char) -> bool,
    /// typed letters are turned to upper case (codes)
    pub upper: bool,
    pub text: Entity,
    /// what a paste becomes before the filter (the first line, or the code inside an invitation link)
    pub paste: fn(&str) -> String,
}

/// The default paste: the first line, trimmed.
pub fn first_line(t: &str) -> String {
    t.lines().next().unwrap_or("").trim().to_string()
}

/// Nickname characters (session relay rules: letters, digits, space, `-` `_` `.`).
pub fn accept_nick(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.')
}

/// Session code characters.
pub fn accept_code(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

/// Server address characters (`ws://host:port`).
pub fn accept_addr(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, ':' | '/' | '.' | '-' | '_' | '[' | ']')
}

impl Kit<'_, '_> {
    /// A text field of `width` px holding `value`, on focus layer `layer`; returns the field entity.
    #[allow(clippy::too_many_arguments)]
    pub fn field(&mut self, parent: Entity, hint_key: &str, value: &str, max: usize, accept: fn(char) -> bool, upper: bool, width: f32, layer: u8) -> Entity {
        self.field_ex(parent, hint_key, value, max, accept, upper, width, layer, first_line)
    }

    /// [`Kit::field`] with its own paste rule.
    #[allow(clippy::too_many_arguments)]
    pub fn field_ex(&mut self, parent: Entity, hint_key: &str, value: &str, max: usize, accept: fn(char) -> bool, upper: bool, width: f32, layer: u8, paste: fn(&str) -> String) -> Entity {
        let f = self.plate(
            Some(parent),
            Look::Cell,
            cut::CHIP,
            Node { padding: UiRect::axes(px(8), px(5)), min_width: px(width), align_items: AlignItems::Center, ..default() },
        );
        let ink = self.theme.ink;
        let t = self.text(f, value, Style::Body, ink);
        self.commands.entity(f).insert((
            Hit,
            Focusable { layer },
            Interact::default(),
            Selected(false),
            LookSet { normal: Look::Cell, hover: Look::CellHover, down: Look::CellCurrent, on: Look::CellCurrent },
            TextField { value: value.to_string(), select_all: false, max, hint: hint_key.to_string(), accept, upper, text: t, paste },
        ));
        f
    }
}

impl TextField {
    /// Appends the pasted `text` (through the field's paste rule), through the field's filter, up to its length limit.
    pub fn push_text(&mut self, text: &str) {
        self.insert(&(self.paste)(text));
    }

    fn insert(&mut self, text: &str) {
        let mut len = self.value.chars().count();
        for c in text.chars() {
            let c = if self.upper { c.to_ascii_uppercase() } else { c };
            if !(self.accept)(c) {
                continue;
            }
            if self.select_all {
                self.value.clear();
                self.select_all = false;
                len = 0;
            }
            if len >= self.max {
                break;
            }
            self.value.push(c);
            len += 1;
        }
    }
}

/// Typed characters and Backspace go to the focused field.
pub fn edit(mut keys: MessageReader<KeyboardInput>, focus: Res<Focus>, held: Res<ButtonInput<KeyCode>>, mut fields: Query<&mut TextField>) {
    let Some(mut f) = focus.entity.and_then(|e| fields.get_mut(e).ok()) else {
        keys.clear();
        return;
    };
    // browser: text pasted by the page's own `paste` event (Ctrl+V, the menu) or read from the clipboard by a click
    #[cfg(target_arch = "wasm32")]
    {
        web_paste::hook();
        if let Some(text) = web_paste::take() {
            f.push_text(&text);
        }
    }
    let ctrl = held.pressed(KeyCode::ControlLeft) || held.pressed(KeyCode::ControlRight) || held.pressed(KeyCode::AltLeft);
    let command = held.pressed(KeyCode::ControlLeft) || held.pressed(KeyCode::ControlRight) || held.pressed(KeyCode::SuperLeft) || held.pressed(KeyCode::SuperRight);
    for k in keys.read() {
        if k.state == ButtonState::Pressed && command && k.key_code == KeyCode::KeyA {
            f.select_all = !f.value.is_empty();
            continue;
        }
        // Ctrl+V (Cmd+V): the clipboard's first line goes through the same filter as typed text
        if k.state == ButtonState::Pressed && k.key_code == KeyCode::KeyV && command {
            if let Some(text) = clipboard_text() {
                f.push_text(&text);
            }
            continue;
        }
        if k.state != ButtonState::Pressed || ctrl {
            continue;
        }
        if f.select_all && matches!(k.key_code, KeyCode::Backspace | KeyCode::Delete) {
            f.value.clear();
            f.select_all = false;
        } else if k.key_code == KeyCode::Backspace {
            f.value.pop();
        } else if let Some(t) = &k.text {
            if !t.chars().any(char::is_control) {
                f.insert(t);
            }
        }
    }
}

/// The system clipboard's text, through the platform's own tool (no clipboard crate in the build). Native only; a
/// missing tool or an empty clipboard gives None. Blocks for the tool's start-up (a paste is a rare, deliberate act).
pub fn clipboard_text() -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    {
        None
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::process::Command;
        #[cfg(windows)]
        let out = {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW: no console flash
            Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", "Get-Clipboard -Raw"]).creation_flags(0x0800_0000).output().ok()
        };
        #[cfg(target_os = "macos")]
        let out = Command::new("pbpaste").output().ok();
        #[cfg(all(not(windows), not(target_os = "macos")))]
        let out = Command::new("wl-paste").arg("-n").output().ok().filter(|o| o.status.success()).or_else(|| Command::new("xclip").args(["-selection", "clipboard", "-o"]).output().ok());
        let o = out.filter(|o| o.status.success())?;
        let s = String::from_utf8_lossy(&o.stdout).to_string();
        (!s.trim().is_empty()).then_some(s)
    }
}

/// Writes `text` to the system clipboard, through the platform's own tool (no clipboard crate in the build); in the
/// browser through the Clipboard API (call it from a click). True when the text was handed over; a missing tool gives
/// false and nothing else happens. Blocks for the tool's start-up natively.
pub fn set_clipboard_text(text: &str) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        let Some(win) = web_sys::window() else { return false };
        let p = win.navigator().clipboard().write_text(text);
        wasm_bindgen_futures::spawn_local(async move {
            let _ = wasm_bindgen_futures::JsFuture::from(p).await;
        });
        true
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let tools: Vec<(&str, Vec<&str>)> = if cfg!(windows) {
            vec![("clip", vec![])]
        } else if cfg!(target_os = "macos") {
            vec![("pbcopy", vec![])]
        } else {
            vec![("wl-copy", vec![]), ("xclip", vec!["-selection", "clipboard"])]
        };
        for (tool, args) in tools {
            let mut cmd = Command::new(tool);
            cmd.args(&args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000);
            }
            let Ok(mut child) = cmd.spawn() else { continue };
            let wrote = child.stdin.take().is_some_and(|mut i| i.write_all(text.as_bytes()).is_ok());
            if child.wait().is_ok_and(|s| s.success()) && wrote {
                return true;
            }
        }
        false
    }
}

/// Browser clipboard: the page's `paste` event needs no permission and carries the text synchronously; a click can also
/// ask the Clipboard API (`request`, which the browser allows during a user gesture, maybe after a prompt).
#[cfg(target_arch = "wasm32")]
pub mod web_paste {
    use std::cell::{Cell, RefCell};
    use wasm_bindgen::prelude::*;

    thread_local! {
        static TEXT: RefCell<Option<String>> = const { RefCell::new(None) };
        static HOOKED: Cell<bool> = const { Cell::new(false) };
    }

    /// Installs the `paste` listener once.
    pub fn hook() {
        if HOOKED.replace(true) {
            return;
        }
        let Some(win) = web_sys::window() else { return };
        let cb = Closure::<dyn FnMut(web_sys::ClipboardEvent)>::new(|e: web_sys::ClipboardEvent| {
            if let Some(s) = e.clipboard_data().and_then(|d| d.get_data("text").ok()) {
                TEXT.with(|t| *t.borrow_mut() = Some(s));
            }
        });
        let _ = win.add_event_listener_with_callback("paste", cb.as_ref().unchecked_ref());
        cb.forget();
    }

    /// The pasted text waiting for the focused field, once.
    pub fn take() -> Option<String> {
        TEXT.with(|t| t.borrow_mut().take())
    }

    /// Asks the clipboard for its text (a button's click); the result is picked up by `take`.
    pub fn request() {
        let Some(win) = web_sys::window() else { return };
        let p = win.navigator().clipboard().read_text();
        wasm_bindgen_futures::spawn_local(async move {
            if let Ok(v) = wasm_bindgen_futures::JsFuture::from(p).await {
                if let Some(s) = v.as_string() {
                    TEXT.with(|t| *t.borrow_mut() = Some(s));
                }
            }
        });
    }
}

/// A field shows as "on" while it has the focus.
pub fn focus_look(focus: Res<Focus>, mut q: Query<(Entity, &mut Selected, &mut TextField)>) {
    for (e, mut s, mut field) in &mut q {
        let on = focus.entity == Some(e);
        if !on && field.select_all {
            field.select_all = false;
        }
        if s.0 != on {
            s.0 = on;
        }
    }
}

/// The text a field shows: its value and a caret while focused, else the hint (dim) when empty.
pub fn show(mut gfx: ResMut<super::gfx::GameGfx>, focus: Res<Focus>, tr: Res<Tr>, theme: Res<Theme>, fields: Query<(Entity, &TextField)>, mut texts: Query<(&mut Text, &mut TextColor)>) {
    // the caret is a thin bar the kit's fonts carry; a game theme's fonts may not: its own vertical bar then
    let caret = if gfx.draws(&theme, Style::Body, '\u{258F}') { '\u{258F}' } else { '|' };
    for (e, f) in &fields {
        let Ok((mut t, mut c)) = texts.get_mut(f.text) else { continue };
        let focused = focus.entity == Some(e);
        let (s, ink) = if f.value.is_empty() && !focused {
            (tr.t(&f.hint), theme.ink_3)
        } else if focused && f.select_all {
            (f.value.clone(), theme.accent)
        } else if focused {
            (format!("{}{caret}", f.value), theme.ink)
        } else {
            (f.value.clone(), theme.ink)
        };
        if t.0 != s {
            t.0 = s;
        }
        if c.0 != ink {
            c.0 = ink;
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn select_all_replaces_a_full_field_only_on_valid_input() {
        let mut f = TextField {
            value: "ABCDE".into(), select_all: true, max: 5, hint: String::new(),
            accept: accept_code, upper: true, text: Entity::PLACEHOLDER, paste: first_line,
        };
        f.insert("#");
        assert!(f.select_all);
        assert_eq!(f.value, "ABCDE");
        f.push_text("  xy\nzz");
        assert_eq!(f.value, "XY");
        assert!(!f.select_all);
        f.insert("3z67");
        assert_eq!(f.value, "XY3Z6");
    }

    /// Touches the system clipboard (kept and put back): run by hand, `cargo test -p xivsim-app clipboard -- --ignored`.
    #[test]
    #[ignore]
    fn clipboard_round_trip() {
        let before = clipboard_text();
        assert!(set_clipboard_text("K7M2QX9A"));
        assert_eq!(clipboard_text().as_deref().map(str::trim), Some("K7M2QX9A"));
        if let Some(b) = before {
            set_clipboard_text(&b);
        }
    }
}
