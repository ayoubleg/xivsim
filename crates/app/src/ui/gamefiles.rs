//! The "Game files" settings (home board card and pause menu page, native only; the browser has no installation to read): the
//! game folder, the benchmark (8.0) folder, and the switch "read the game for what the pack lacks". The values are the ones the
//! character creator remembers (`UiSettings::game_dir`, `game_overlay`) and `UiSettings::game_fallback`: one source of truth for
//! every screen and every theme, written into the settings file like the others. Typing a folder checks it at once by reading its
//! version file (`game::gamedir_source::check_game`); a folder that is not a game folder is shown as not found and is not kept.
//! Nothing is ever written into these folders. A change applies to the next fight (the installation is opened when a fight starts).
//!
//! The status under each field says what is read (the version), that nothing was found, or that the folder was detected by
//! itself; a command-line option or an environment variable that sets a folder wins over the setting, and it is said. A last line
//! tells when the installed game differs from the version the pack was made for (`xivsim_pack::fallback::report`).

use bevy::prelude::*;
use xivsim_sim_core::TextArg;

use super::kit::field::TextField;
use super::kit::slider::{CheckMsg, Checkbox};
use super::kit::text::{para, Tr};
use super::kit::{Kit, Style};
use super::settings::{Dirty, UiSettings};
use crate::game::gamedir_source::{self as gds, Check, Origin};

/// One control of the page.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gf {
    /// the game folder (text field)
    Dir,
    /// the benchmark folder (text field)
    Overlay,
    /// read the game for what the pack lacks (check box)
    Fallback,
}

/// A line of text of the page, written by [`controls`].
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum GfLine {
    Dir,
    Overlay,
    /// the installed game differs from the pack's reference version
    Notice,
}

/// What the page shows about a folder: the key of the sentence and its argument. Pure.
///
/// `typed` is the field's text, `check` what reading it said, `detected` the check of the folder found by itself (the game folder
/// only, used when nothing is typed), `imposed` where an option or the environment sets the folder the sim really uses.
pub fn status(overlay: bool, typed: &str, check: &Check, detected: Option<&Check>, imposed: Option<Origin>) -> Vec<(&'static str, Option<String>)> {
    let mut v = Vec::new();
    let said = |c: &Check, auto: bool| -> (&'static str, Option<String>) {
        match c {
            Check::Version(x) if auto => ("ui-gf-detected", Some(x.clone())),
            Check::Version(x) => ("ui-gf-version", Some(x.clone())),
            Check::NoVersion if auto => ("ui-gf-detected-nover", None),
            Check::NoVersion => ("ui-gf-noversion", None),
            Check::RawFiles => ("ui-gf-raw", None),
            Check::Empty if overlay => ("ui-gf-overlay-none", None),
            Check::Empty | Check::NotFound => ("ui-gf-notfound", None),
        }
    };
    if typed.trim().is_empty() {
        match (overlay, detected) {
            (false, Some(d)) if *d != Check::NotFound && *d != Check::Empty => v.push(said(d, true)),
            _ => v.push(said(&Check::Empty, false)),
        }
    } else {
        v.push(said(check, false));
    }
    match imposed {
        Some(Origin::Arg) => v.push(("ui-gf-by-arg", None)),
        Some(Origin::Env) => v.push(("ui-gf-by-env", None)),
        _ => {}
    }
    v
}

fn accept_path(c: char) -> bool {
    !c.is_control()
}

/// Spawns the rows of the page into `parent` on focus layer `layer`; returns the first control (for the initial focus).
pub fn rows(kit: &mut Kit, parent: Entity, s: &UiSettings, layer: u8, control_w: f32) -> Option<Entity> {
    let th = kit.theme.clone();
    let wrap = Node { max_width: px(control_w + 140.0), ..default() };
    let mut first = None;
    for (g, label, hint, value, line) in [(Gf::Dir, "ui-gf-dir", "ui-gf-dir-hint", &s.game_dir, GfLine::Dir), (Gf::Overlay, "ui-gf-overlay", "ui-gf-overlay-hint", &s.game_overlay, GfLine::Overlay)] {
        kit.label(parent, label, true, Style::Label, th.ink_2);
        let f = kit.field(parent, hint, value, 260, accept_path, false, control_w + 140.0, layer);
        kit.commands.entity(f).insert(g);
        first.get_or_insert(f);
        kit.commands.spawn((para("", Style::Small, th.ink_3), wrap.clone(), ChildOf(parent), line));
    }
    let r = kit.node(parent, Node { column_gap: px(th.gap), row_gap: px(4), flex_wrap: FlexWrap::Wrap, align_items: AlignItems::Center, justify_content: JustifyContent::SpaceBetween, ..default() });
    kit.label(r, "ui-gf-fallback", true, Style::Label, th.ink_2);
    let c = kit.toggle_cell(r, s.game_fallback, layer, control_w);
    kit.commands.entity(c).insert(Gf::Fallback);
    first.get_or_insert(c);
    kit.commands.spawn((para("", Style::Small, th.fail), wrap.clone(), ChildOf(parent), GfLine::Notice));
    kit.commands.spawn((para(kit.tr.t("ui-gf-applies"), Style::Small, th.ink_3), wrap, ChildOf(parent)));
    first
}

/// What the page last showed, so that the disk is read when a field changes and not at every frame.
#[derive(Default)]
pub struct Seen {
    typed: [Option<String>; 2],
    checks: [Option<Check>; 2],
    detected: Option<Check>,
    imposed: [Option<Origin>; 2],
}

/// The player's edits go to the settings (a folder only once it reads as one, or is cleared; the switch at once); the status
/// lines follow what was typed and the language.
#[allow(clippy::too_many_arguments)]
pub fn controls(
    time: Res<Time<Real>>,
    tr: Res<Tr>,
    mut s: ResMut<UiSettings>,
    mut dirty: ResMut<Dirty>,
    mut checks: MessageReader<CheckMsg>,
    ids: Query<&Gf>,
    mut boxes: Query<(&Gf, &mut Checkbox)>,
    fields: Query<(&Gf, &TextField)>,
    mut lines: Query<(&GfLine, &mut Text)>,
    mut seen: Local<Seen>,
) {
    if lines.is_empty() {
        return;
    }
    let now = time.elapsed_secs_f64();
    for m in checks.read() {
        if ids.get(m.entity).is_ok_and(|g| *g == Gf::Fallback) && s.game_fallback != m.on {
            s.game_fallback = m.on;
            dirty.mark(now);
        }
    }
    for (g, mut b) in &mut boxes {
        if *g == Gf::Fallback && b.on != s.game_fallback {
            b.on = s.game_fallback;
        }
    }
    let args = crate::game::args::raw_args();
    for (g, tf) in &fields {
        let i = (*g == Gf::Overlay) as usize;
        if seen.typed[i].as_deref() == Some(tf.value.as_str()) {
            continue;
        }
        seen.typed[i] = Some(tf.value.clone());
        let check = if i == 0 { gds::check_game(&tf.value) } else { gds::check_overlay(&tf.value) };
        let kept = gds::clean(&tf.value).unwrap_or_default();
        let (slot, ok) = if i == 0 { (&mut s.game_dir, !matches!(check, Check::NotFound)) } else { (&mut s.game_overlay, !matches!(check, Check::NotFound)) };
        if ok && *slot != kept {
            *slot = kept;
            dirty.mark(now);
        }
        seen.checks[i] = Some(check);
        // what a command-line option or the environment already gives wins over the setting: say so
        let (flag, env) = if i == 0 { ("--game-dir", "XIVSIM_GAME_DIR") } else { ("--game-overlay", "XIVSIM_GAME_OVERLAY") };
        let by_arg = args.iter().position(|a| a == flag).and_then(|p| args.get(p + 1)).is_some_and(|v| !v.starts_with("--") && !v.trim().is_empty());
        seen.imposed[i] = if by_arg {
            Some(Origin::Arg)
        } else if std::env::var(env).is_ok_and(|v| !v.trim().is_empty()) {
            Some(Origin::Env)
        } else {
            None
        };
        if i == 0 {
            seen.detected = Some(xivsim_extract::locate::find_game().map(|p| gds::check_game(&p.to_string_lossy())).unwrap_or(Check::NotFound));
        }
    }
    // the sentences are written again each frame (the language may have changed) but only touched when their text differs
    let report = xivsim_pack::fallback::report();
    let notice = if report.differing > 0 { tr.t("ui-gf-differs") } else { String::new() };
    for (l, mut t) in &mut lines {
        let text = match l {
            GfLine::Notice => notice.clone(),
            GfLine::Dir | GfLine::Overlay => {
                let i = (*l == GfLine::Overlay) as usize;
                let Some(check) = &seen.checks[i] else { continue };
                let typed = seen.typed[i].clone().unwrap_or_default();
                let parts = status(i == 1, &typed, check, if i == 0 { seen.detected.as_ref() } else { None }, seen.imposed[i]);
                parts.into_iter().map(|(k, v)| if let Some(v) = v { tr.ta(k, vec![("v", TextArg::Raw(v))]) } else { tr.t(k) }).collect::<Vec<_>>().join("  ")
            }
        };
        if t.0 != text {
            t.0 = text;
        }
    }
}

/// One line on screen, once, when a file read from the installation is not the one of the version the pack was made for (the
/// journal has one note per file, the page above the sentence).
pub fn differs_toast(tr: Res<Tr>, mut said: Local<bool>, mut toast: MessageWriter<super::kit::ToastMsg>) {
    if *said || !xivsim_pack::fallback::active() || xivsim_pack::fallback::report().differing == 0 {
        return;
    }
    *said = true;
    toast.write(super::kit::ToastMsg(tr.t("ui-gf-differs")));
}

pub struct GameFilesPlugin;

impl Plugin for GameFilesPlugin {
    fn build(&self, app: &mut App) {
        // after the kit's check box system (it writes the messages read here)
        app.add_systems(Update, (controls.after(super::kit::slider::checkbox_game), differs_toast));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(v: Vec<(&'static str, Option<String>)>) -> Vec<&'static str> {
        v.into_iter().map(|(k, _)| k).collect()
    }

    #[test]
    fn the_status_says_the_version_not_found_or_detected() {
        let ver = Check::Version("2026.11.25.0000.0000".into());
        // typed and read
        let s = status(false, "X:/g", &ver, None, None);
        assert_eq!(s, vec![("ui-gf-version", Some("2026.11.25.0000.0000".to_string()))]);
        assert_eq!(keys(status(false, "X:/g", &Check::NotFound, None, None)), ["ui-gf-notfound"]);
        assert_eq!(keys(status(false, "X:/g", &Check::NoVersion, None, None)), ["ui-gf-noversion"]);
        // nothing typed: the detection answers, or nothing is found
        assert_eq!(status(false, " ", &Check::Empty, Some(&ver), None), vec![("ui-gf-detected", Some("2026.11.25.0000.0000".to_string()))]);
        assert_eq!(keys(status(false, "", &Check::Empty, Some(&Check::NoVersion), None)), ["ui-gf-detected-nover"]);
        assert_eq!(keys(status(false, "", &Check::Empty, Some(&Check::NotFound), None)), ["ui-gf-notfound"]);
        assert_eq!(keys(status(false, "", &Check::Empty, None, None)), ["ui-gf-notfound"]);
        // the benchmark is optional and never detected
        assert_eq!(keys(status(true, "", &Check::Empty, Some(&ver), None)), ["ui-gf-overlay-none"]);
        assert_eq!(keys(status(true, "X:/b", &Check::RawFiles, None, None)), ["ui-gf-raw"]);
        // an option or the environment is said to win over the setting
        assert_eq!(keys(status(false, "X:/g", &ver, None, Some(Origin::Arg))), ["ui-gf-version", "ui-gf-by-arg"]);
        assert_eq!(keys(status(false, "", &Check::Empty, None, Some(Origin::Env))), ["ui-gf-notfound", "ui-gf-by-env"]);
        assert_eq!(keys(status(false, "X:/g", &ver, None, Some(Origin::Setting))), ["ui-gf-version"]);
    }
}
