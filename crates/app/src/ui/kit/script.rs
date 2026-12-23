//! Test input (`--input-script a.txt[,b.txt...]`, native only): replays keys and mouse through the same messages the
//! window system writes (`KeyboardInput`, `MouseButtonInput`, `CursorMoved`), before Bevy's input systems read them, so
//! the interface and the fight see exactly what a player's hands would give them. One line per step:
//!
//! ```text
//! <real s> key <Key>             press + release (next frame)          <real s> keydown <Key> / keyup <Key>
//! <real s> text <chars>          typed characters (to a focused field)
//! <real s> textfile <file>       types the content of a file (a session code another window wrote there)
//! <real s> click <x> <y>         move, left press, release (window pixels)
//! <real s> drag <x1> <y1> <x2> <y2>
//! <real s> scroll <x> <y> <lines>   mouse wheel at a point (positive = up)
//! <real s> shot <file.png>       window capture (same call as `--shot`)
//! <real s> quit
//! ```
//!
//! `#` starts a comment. The time is real seconds since this process started. A comma list chains the screens of one
//! journey: the home board and the fight share one window, the next file takes over at each change of screen
//! ([`advance`]), its times counting from then. One action per frame at most; the window counts as focused while it runs.

use bevy::input::keyboard::{Key, KeyboardInput, NativeKey, NativeKeyCode};
use bevy::input::mouse::{MouseButtonInput, MouseScrollUnit, MouseWheel};
use bevy::input::{ButtonState, InputSystems};
use bevy::prelude::*;
use bevy::window::{CursorMoved, PrimaryWindow};
use std::collections::VecDeque;

#[derive(Clone, Debug, PartialEq)]
enum Act {
    Down(KeyCode, Option<char>),
    Up(KeyCode),
    Move(Vec2),
    Press,
    Release,
    Wheel(f32),
    Shot(String),
    /// types the (trimmed) content of a file as it is when the step runs: the code another window wrote
    TextFile(String),
    Quit,
}

#[derive(Resource, Default)]
struct Script {
    /// (real s, actions of the step), in file order
    steps: VecDeque<(f64, Vec<Act>)>,
    cur: VecDeque<Act>,
    cursor: Option<Vec2>,
    /// the files of the list not played yet: the next one starts at the next change of screen
    rest: VecDeque<String>,
    /// real second at which the current file started (its steps count from there)
    base: f64,
}

/// The screen changed (home board <-> fight, one window): the next file of the `--input-script` list takes over, its
/// times counting from now. Nothing when the list is over or there was none.
pub fn advance(world: &mut World) {
    let now = world.resource::<Time<Real>>().elapsed_secs_f64();
    let Some(mut s) = world.get_resource_mut::<Script>() else { return };
    let Some(file) = s.rest.pop_front() else {
        s.steps.clear();
        s.cur.clear();
        return;
    };
    match std::fs::read_to_string(&file).map_err(|e| e.to_string()).and_then(|t| parse(&t)) {
        Ok(steps) => {
            s.steps = steps;
            s.cur.clear();
            s.base = now;
        }
        Err(e) => {
            error!("XIVSIM_SCRIPT {file}: {e}");
            s.steps.clear();
        }
    }
}

fn script_arg() -> Option<String> {
    let a = crate::game::args::raw_args();
    a.iter().position(|x| x == "--input-script").and_then(|i| a.get(i + 1)).cloned()
}

pub fn key_code(name: &str) -> Option<KeyCode> {
    use KeyCode::*;
    let n = name.to_ascii_lowercase();
    if n.len() == 1 {
        let c = n.chars().next()?;
        return Some(match c {
            'a' => KeyA, 'b' => KeyB, 'c' => KeyC, 'd' => KeyD, 'e' => KeyE, 'f' => KeyF, 'g' => KeyG, 'h' => KeyH,
            'i' => KeyI, 'j' => KeyJ, 'k' => KeyK, 'l' => KeyL, 'm' => KeyM, 'n' => KeyN, 'o' => KeyO, 'p' => KeyP,
            'q' => KeyQ, 'r' => KeyR, 's' => KeyS, 't' => KeyT, 'u' => KeyU, 'v' => KeyV, 'w' => KeyW, 'x' => KeyX,
            'y' => KeyY, 'z' => KeyZ, '0' => Digit0, '1' => Digit1, '2' => Digit2, '3' => Digit3, '4' => Digit4,
            '5' => Digit5, '6' => Digit6, '7' => Digit7, '8' => Digit8, '9' => Digit9, ' ' => Space,
            _ => return None,
        });
    }
    Some(match n.as_str() {
        "escape" | "esc" => Escape,
        "enter" | "return" => Enter,
        "space" => Space,
        "tab" => Tab,
        "backspace" => Backspace,
        "home" => Home,
        "pagedown" => PageDown,
        "pageup" => PageUp,
        "arrowleft" | "left" => ArrowLeft,
        "arrowright" | "right" => ArrowRight,
        "arrowup" | "up" => ArrowUp,
        "arrowdown" | "down" => ArrowDown,
        "shift" | "shiftleft" => ShiftLeft,
        "ctrl" | "controlleft" => ControlLeft,
        "f1" => F1, "f2" => F2, "f3" => F3, "f4" => F4, "f5" => F5, "f6" => F6, "f7" => F7, "f8" => F8, "f9" => F9,
        "bracketleft" => BracketLeft,
        "bracketright" => BracketRight,
        "minus" => Minus,
        "equal" => Equal,
        _ => return None,
    })
}

fn parse(text: &str) -> Result<VecDeque<(f64, Vec<Act>)>, String> {
    let mut out = VecDeque::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let bad = |m: &str| format!("line {}: {m}: {line:?}", i + 1);
        let mut w = line.split_whitespace();
        let t: f64 = w.next().and_then(|s| s.parse().ok()).ok_or_else(|| bad("expected a time in seconds"))?;
        let cmd = w.next().ok_or_else(|| bad("missing command"))?;
        let rest: Vec<&str> = w.collect();
        let num = |k: usize| rest.get(k).and_then(|s| s.parse::<f32>().ok()).ok_or_else(|| bad("expected a number"));
        let key = || rest.first().and_then(|k| key_code(k)).ok_or_else(|| bad("unknown key"));
        let acts = match cmd {
            "key" => {
                let k = key()?;
                vec![Act::Down(k, None), Act::Up(k)]
            }
            "keydown" => vec![Act::Down(key()?, None)],
            "keyup" => vec![Act::Up(key()?)],
            "text" => {
                let s = line.splitn(3, char::is_whitespace).nth(2).unwrap_or("").trim();
                s.chars().flat_map(|c| [Act::Down(key_code(&c.to_string()).unwrap_or(KeyCode::Unidentified(NativeKeyCode::Unidentified)), Some(c)), Act::Up(key_code(&c.to_string()).unwrap_or(KeyCode::Unidentified(NativeKeyCode::Unidentified)))]).collect()
            }
            "click" => vec![Act::Move(Vec2::new(num(0)?, num(1)?)), Act::Press, Act::Release],
            // the pointer rests on the spot (a tool tip shows after 0.45 s: put the `shot` a second later)
            "hover" => vec![Act::Move(Vec2::new(num(0)?, num(1)?))],
            "drag" => {
                let (a, b) = (Vec2::new(num(0)?, num(1)?), Vec2::new(num(2)?, num(3)?));
                let mut v = vec![Act::Move(a), Act::Press];
                v.extend((1..=8).map(|s| Act::Move(a.lerp(b, s as f32 / 8.0))));
                v.push(Act::Release);
                v
            }
            "scroll" => vec![Act::Move(Vec2::new(num(0)?, num(1)?)), Act::Wheel(num(2)?)],
            "textfile" => vec![Act::TextFile(rest.first().ok_or_else(|| bad("missing file"))?.to_string())],
            "shot" => vec![Act::Shot(rest.first().ok_or_else(|| bad("missing file"))?.to_string())],
            "quit" => vec![Act::Quit],
            _ => return Err(bad("unknown command")),
        };
        out.push_back((t, acts));
    }
    Ok(out)
}

pub struct ScriptPlugin;

impl Plugin for ScriptPlugin {
    fn build(&self, app: &mut App) {
        let Some(list) = script_arg() else { return };
        let file = list.split(',').next().unwrap_or("").to_string();
        let steps = match std::fs::read_to_string(&file).map_err(|e| e.to_string()).and_then(|t| parse(&t)) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("xivsim: --input-script {file}: {e}");
                std::process::exit(2);
            }
        };
        let rest = list.split(',').skip(1).filter(|f| !f.is_empty()).map(String::from).collect();
        app.insert_resource(Script { steps, rest, ..default() }).add_systems(PreUpdate, drive.before(InputSystems));
    }
}

#[allow(clippy::too_many_arguments)]
fn drive(
    mut s: ResMut<Script>,
    time: Res<Time<Real>>,
    mut windows: Query<(Entity, &mut Window), With<PrimaryWindow>>,
    mut keys: MessageWriter<KeyboardInput>,
    mut mouse: MessageWriter<MouseButtonInput>,
    mut moved: MessageWriter<CursorMoved>,
    mut wheel: MessageWriter<MouseWheel>,
    mut exit: MessageWriter<AppExit>,
    mut commands: Commands,
) {
    let Ok((win, mut w)) = windows.single_mut() else { return };
    let now = time.elapsed_secs_f64() - s.base;
    // the real cursor must not undo the scripted one; the window counts as focused (held keys are released otherwise)
    if let Some(p) = s.cursor {
        w.set_physical_cursor_position(Some(p.as_dvec2()));
    }
    w.focused = true;
    if s.cur.is_empty() && s.steps.front().is_some_and(|(t, _)| *t <= now) {
        let (_, acts) = s.steps.pop_front().expect("front checked");
        s.cur = acts.into();
    }
    let Some(act) = s.cur.pop_front() else { return };
    match act {
        Act::Down(k, ch) => {
            let logical_key = match ch {
                Some(c) => Key::Character(c.to_string().as_str().into()),
                None => Key::Unidentified(NativeKey::Unidentified),
            };
            keys.write(KeyboardInput { key_code: k, logical_key, state: ButtonState::Pressed, text: ch.map(|c| c.to_string().as_str().into()), repeat: false, window: win });
        }
        Act::Up(k) => {
            keys.write(KeyboardInput { key_code: k, logical_key: Key::Unidentified(NativeKey::Unidentified), state: ButtonState::Released, text: None, repeat: false, window: win });
        }
        Act::Move(p) => {
            let delta = s.cursor.map(|c| p - c);
            s.cursor = Some(p);
            w.set_physical_cursor_position(Some(p.as_dvec2()));
            moved.write(CursorMoved { window: win, position: p, delta });
        }
        Act::Press => {
            mouse.write(MouseButtonInput { button: MouseButton::Left, state: ButtonState::Pressed, window: win });
        }
        Act::Release => {
            mouse.write(MouseButtonInput { button: MouseButton::Left, state: ButtonState::Released, window: win });
        }
        Act::Wheel(y) => {
            wheel.write(MouseWheel { unit: MouseScrollUnit::Line, x: 0.0, y, window: win, phase: bevy::input::touch::TouchPhase::Moved });
        }
        Act::Shot(path) => {
            info!("XIVSIM_SCRIPT shot {path}");
            use bevy::render::view::screenshot::{save_to_disk, Screenshot};
            commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
        }
        Act::TextFile(path) => match std::fs::read_to_string(&path) {
            Ok(t) => {
                info!("XIVSIM_SCRIPT textfile {path} ({} characters)", t.trim().chars().count());
                for c in t.trim().chars().rev() {
                    let code = key_code(&c.to_string()).unwrap_or(KeyCode::Unidentified(NativeKeyCode::Unidentified));
                    s.cur.push_front(Act::Up(code));
                    s.cur.push_front(Act::Down(code, Some(c)));
                }
            }
            Err(e) => error!("XIVSIM_SCRIPT textfile {path}: {e}"),
        },
        Act::Quit => {
            info!("XIVSIM_SCRIPT quit");
            exit.write(AppExit::Success);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_steps() {
        let s = parse("# c\n1.5 key Escape\n2 click 10 20\n3 drag 1 2 3 4\n4 text ab\n5 shot a.png\n6 quit").unwrap();
        assert_eq!(s.len(), 6);
        assert_eq!(s[0].1, vec![Act::Down(KeyCode::Escape, None), Act::Up(KeyCode::Escape)]);
        assert_eq!(s[1].1.len(), 3);
        assert_eq!(s[2].1.len(), 11);
        assert_eq!(s[3].1.len(), 4);
        // the pointer rests on a spot (tool tips): one move, no press
        let h = parse("2 hover 10 20").unwrap();
        assert_eq!(h[0].1.len(), 1);
        assert!(parse("2 hover 10").is_err());
        assert!(parse("1 key Nope").is_err());
        assert!(parse("x key a").is_err());
    }
}
