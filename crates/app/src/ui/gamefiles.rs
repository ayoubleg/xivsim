//! The "Game files" settings (home window and pause menu page, native only): the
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
use std::collections::BTreeSet;
use xivsim_pack::{extracted, gamemanifest, xpk, Pack, PackPath};
use xivsim_sim_core::TextArg;

use super::kit::field::TextField;
use super::kit::slider::{CheckMsg, Checkbox};
use super::kit::text::{para, Tr};
use super::kit::{Kit, Look, Style};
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

#[derive(Component)]
struct Draft;

pub(super) struct Form {
    game: Entity,
    overlay: Entity,
    fallback: Entity,
}

impl Form {
    pub(super) fn first(&self) -> Entity {
        self.game
    }

    pub(super) fn apply(&self, fields: &Query<&TextField>, boxes: &Query<&Checkbox>, s: &mut UiSettings) -> bool {
        let mut changed = false;
        if let Ok(f) = fields.get(self.game) {
            changed |= store_folder(&mut s.game_dir, &f.value, &gds::check_game(&f.value));
        }
        if let Ok(f) = fields.get(self.overlay) {
            changed |= store_folder(&mut s.game_overlay, &f.value, &gds::check_overlay(&f.value));
        }
        if let Ok(b) = boxes.get(self.fallback) {
            changed |= s.game_fallback != b.on;
            s.game_fallback = b.on;
        }
        changed
    }
}

fn store_folder(slot: &mut String, typed: &str, check: &Check) -> bool {
    if *check == Check::NotFound {
        return false;
    }
    let path = gds::clean(typed).unwrap_or_default();
    if *slot == path {
        return false;
    }
    *slot = path;
    true
}

/// A combat pack can supply its game data in an archive, a folder, or an adjacent extraction.
/// The mount already indexed all three sources. Only manifests and extraction stamps are read here.
pub(super) fn complete_pack(loc: &str, pack: &Pack) -> bool {
    let loc = loc.trim_end_matches(['/', '\\']);
    let archive = xpk::is_xpk_location(loc);
    let public = archive && xpk::open_cached(loc).is_ok_and(|a| a.meta.public);
    let game = PackPath::new("game").expect("static pack path");
    let has_game_data = pack.layer_paths.iter().any(|(_, paths)| {
        paths.range(game.clone()..).take_while(|path| path.starts_with("game/")).any(|path| is_game_asset(path.as_str()))
    });
    if !has_game_data {
        return false;
    }

    let extraction_manifest = PackPath::new(extracted::MANIFEST).expect("static pack path");
    let reference_manifest = PackPath::new(gamemanifest::FILE).expect("static pack path");
    if public && !pack.layer_paths.iter().any(|(_, paths)| paths.contains(&extraction_manifest)) {
        return false;
    }
    pack.layer_paths.iter().all(|(id, paths)| {
        let is_fight = id == pack.id();
        let root = if archive {
            let prefix = if is_fight { xpk::PREFIX_FIGHT } else { xpk::PREFIX_BASE };
            format!("{loc}{}{prefix}", xpk::VIRTUAL_MARK)
        } else if is_fight {
            loc.to_string()
        } else {
            let parent = loc.rfind(['/', '\\']).map_or(".", |i| &loc[..i]);
            format!("{parent}/{id}")
        };
        if paths.contains(&extraction_manifest) {
            let Ok(bytes) = xpk::read_file(&format!("{root}/{}", extracted::MANIFEST)) else { return false };
            let state = extracted::layer_state(Some(&bytes), &extracted::layer_dir(loc, id));
            matches!(state, extracted::LayerState::Ready(stamp) if stamp.missing.is_empty())
                && extracted::GameManifest::parse(&bytes).is_ok_and(|m| has_manifest_files(paths, m.files.keys()))
        } else if paths.contains(&reference_manifest) {
            let Ok(bytes) = xpk::read_file(&format!("{root}/{}", gamemanifest::FILE)) else { return false };
            let Ok(text) = std::str::from_utf8(&bytes) else { return false };
            has_manifest_files(paths, gamemanifest::Manifest::parse(text).files.keys())
        } else {
            true
        }
    })
}

fn is_game_asset(path: &str) -> bool {
    path.starts_with("game/") &&
        !matches!(path, "game/index.toml" | "game/ui_index.toml" | extracted::MANIFEST | gamemanifest::FILE)
}

fn has_manifest_files<'a>(paths: &BTreeSet<PackPath>, mut files: impl Iterator<Item = &'a String>) -> bool {
    files.all(|path| PackPath::join("game", path).is_some_and(|p| paths.contains(&p)))
}

/// Return the current or suggested value for a player who still needs to confirm their game folder.
pub(super) fn setup_path(s: &UiSettings) -> Option<String> {
    let args = crate::game::args::raw_args();
    let env = std::env::var(gds::ENV).ok();
    if !gds::enabled(&args, env.as_deref(), s.game_fallback) {
        return None;
    }
    let (game, _) = gds::folders(&args, &s.game_dir, &s.game_overlay);
    path_to_confirm(&s.game_dir, game.as_ref(), gds::check_game, || {
        xivsim_extract::locate::find_game().map(|p| p.to_string_lossy().into_owned())
    })
}

fn path_to_confirm(
    saved: &str,
    game: Option<&gds::Chosen>,
    check: impl Fn(&str) -> Check,
    detect: impl FnOnce() -> Option<String>,
) -> Option<String> {
    match game {
        Some(chosen) if chosen.origin == Origin::Detected => Some(chosen.path.clone()),
        Some(chosen) if matches!(check(&chosen.path), Check::Version(_) | Check::NoVersion) => None,
        Some(chosen) if chosen.origin == Origin::Setting => Some(detect().unwrap_or_else(|| saved.to_owned())),
        _ => Some(saved.to_owned()),
    }
}

/// A line of text of the page, written by [`controls`].
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum GfLine {
    Dir,
    Overlay,
    /// the installed game differs from the pack's reference version
    Notice,
    /// what to do when the packs are public ones and no game folder is usable (inside the highlighted band [`GfNeed`])
    Need,
}

/// The highlighted band of the page (hidden unless [`needs_game_folder`]).
#[derive(Component)]
pub struct GfNeed;

/// True when the player has only public packs (no game files inside) and no usable game folder is given or found: the page
/// then draws the band that says what to do. Pure over the status lines.
pub fn needs_game_folder(only_public: bool, first_status_key: Option<&str>) -> bool {
    only_public && first_status_key == Some("ui-gf-notfound")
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
    if typed.trim().is_empty() && !matches!(imposed, Some(Origin::Arg | Origin::Env)) {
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
    Some(form(kit, parent, s, layer, control_w, false).first())
}

pub(super) fn form(kit: &mut Kit, parent: Entity, s: &UiSettings, layer: u8, control_w: f32, draft: bool) -> Form {
    let th = kit.theme.clone();
    let wrap = Node { max_width: px(control_w + 140.0), ..default() };
    let [game, overlay] = [(Gf::Dir, "ui-gf-dir", "ui-gf-dir-hint", &s.game_dir, GfLine::Dir), (Gf::Overlay, "ui-gf-overlay", "ui-gf-overlay-hint", &s.game_overlay, GfLine::Overlay)].map(|(g, label, hint, value, line)| {
        kit.label(parent, label, true, Style::Label, th.ink_2);
        // the field and its "Browse..." button (the system's folder dialog) on one line
        let r = kit.node(parent, Node { column_gap: px(th.gap), row_gap: px(4), flex_wrap: FlexWrap::Wrap, align_items: AlignItems::Center, ..default() });
        let f = kit.field(r, hint, value, 260, accept_path, false, control_w + 30.0, layer);
        kit.commands.entity(f).insert(g);
        if draft {
            kit.commands.entity(f).insert(Draft);
        }
        #[cfg(not(target_arch = "wasm32"))]
        kit.browse_button(r, f, super::picker::Kind::Folder, if g == Gf::Dir { "ui-pick-title-game" } else { "ui-pick-title-overlay" }, layer);
        kit.commands.spawn((para("", Style::Small, th.ink_3), wrap.clone(), ChildOf(parent), line));
        // which folder to give: the `game` folder of the installation, the one that holds `sqpack`
        if g == Gf::Dir {
            kit.commands.spawn((para(kit.tr.t("ui-gf-dir-which"), Style::Small, th.ink_3), wrap.clone(), ChildOf(parent)));
            // shown only while the game folder is missing and the packs are the public ones (they have no game files of their own)
            if !draft {
                let (outer, body) = kit.panel(Some(parent), None, Look::FailBand, Node { display: Display::None, ..default() });
                kit.commands.entity(outer).insert(GfNeed);
                kit.commands.spawn((para(kit.tr.t("ui-gf-needed"), Style::Small, th.ink), wrap.clone(), ChildOf(body), GfLine::Need));
            }
        }
        f
    });
    let r = kit.node(parent, Node { column_gap: px(th.gap), row_gap: px(4), flex_wrap: FlexWrap::Wrap, align_items: AlignItems::Center, justify_content: JustifyContent::SpaceBetween, ..default() });
    kit.label(r, "ui-gf-fallback", true, Style::Label, th.ink_2);
    let c = kit.toggle_cell(r, s.game_fallback, layer, control_w);
    kit.commands.entity(c).insert(Gf::Fallback);
    if draft {
        kit.commands.entity(c).insert(Draft);
    }
    kit.commands.spawn((para("", Style::Small, th.fail), wrap.clone(), ChildOf(parent), GfLine::Notice));
    kit.commands.spawn((para(kit.tr.t("ui-gf-applies"), Style::Small, th.ink_3), wrap, ChildOf(parent)));
    Form { game, overlay, fallback: c }
}

/// What the page last showed, so that the disk is read when a field changes and not at every frame.
#[derive(Default)]
pub struct Seen {
    typed: [Option<(Entity, String)>; 2],
    checks: [Option<Check>; 2],
    detected: Option<Check>,
    imposed: [Option<Origin>; 2],
}

/// The player's edits go to the settings (a folder only once it reads as one, or is cleared; the switch at once); the status
/// lines follow what was typed and the language.
#[allow(clippy::too_many_arguments)]
fn controls(
    time: Res<Time<Real>>,
    tr: Res<Tr>,
    mut s: ResMut<UiSettings>,
    mut dirty: ResMut<Dirty>,
    mut checks: MessageReader<CheckMsg>,
    ids: Query<&Gf, Without<Draft>>,
    mut boxes: Query<(&Gf, &mut Checkbox), Without<Draft>>,
    fields: Query<(Entity, &Gf, &TextField, Has<Draft>)>,
    mut lines: Query<(&GfLine, &mut Text)>,
    mut bands: Query<&mut Node, With<GfNeed>>,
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
    for (entity, g, tf, draft) in &fields {
        let i = (*g == Gf::Overlay) as usize;
        if seen.typed[i].as_ref().is_some_and(|(previous, value)| *previous == entity && *value == tf.value) {
            continue;
        }
        seen.typed[i] = Some((entity, tf.value.clone()));
        let check = if i == 0 { gds::check_game(&tf.value) } else { gds::check_overlay(&tf.value) };
        let slot = if i == 0 { &mut s.game_dir } else { &mut s.game_overlay };
        if !draft && store_folder(slot, &tf.value, &check) {
            dirty.mark(now);
        }
        // Show the source the next fight will actually read, even when the editor is blank.
        // The text field above still validates and stores the player's own setting independently.
        let game_dir = if draft && i == 0 { &tf.value } else { &s.game_dir };
        let game_overlay = if draft && i == 1 { &tf.value } else { &s.game_overlay };
        let (game, overlay) = gds::folders(&args, game_dir, game_overlay);
        let selected = if i == 0 { game } else { overlay };
        let imposed = selected.as_ref().filter(|v| matches!(v.origin, Origin::Arg | Origin::Env));
        seen.imposed[i] = imposed.map(|v| v.origin);
        seen.checks[i] = Some(match imposed {
            Some(v) if i == 0 => gds::check_game(&v.path),
            Some(v) => gds::check_overlay(&v.path),
            None => check,
        });
        if i == 0 {
            seen.detected = selected.filter(|v| v.origin == Origin::Detected).map(|v| gds::check_game(&v.path));
        }
    }
    // the sentences are written again each frame (the language may have changed) but only touched when their text differs
    let report = xivsim_pack::fallback::report();
    let notice = if report.differing > 0 { tr.t("ui-gf-differs") } else { String::new() };
    // the highlighted band: only public packs and no usable game folder
    let first = seen.checks[0].as_ref().and_then(|c| {
        let typed = seen.typed[0].as_ref().map_or("", |(_, value)| value.as_str());
        status(false, typed, c, seen.detected.as_ref(), seen.imposed[0]).first().map(|(k, _)| *k)
    });
    let show = needs_game_folder(crate::game::load::only_public_packs(), first);
    for mut n in &mut bands {
        let want = if show { Display::Flex } else { Display::None };
        if n.display != want {
            n.display = want;
        }
    }
    for (l, mut t) in &mut lines {
        let text = match l {
            GfLine::Need => tr.t("ui-gf-needed"),
            GfLine::Notice => notice.clone(),
            GfLine::Dir | GfLine::Overlay => {
                let i = (*l == GfLine::Overlay) as usize;
                let Some(check) = &seen.checks[i] else { continue };
                let typed = seen.typed[i].as_ref().map_or("", |(_, value)| value.as_str());
                let parts = status(i == 1, typed, check, if i == 0 { seen.detected.as_ref() } else { None }, seen.imposed[i]);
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
    fn setup_only_asks_about_missing_or_unconfirmed_paths() {
        let game = |origin| gds::Chosen { path: "X:/game".into(), origin };
        let valid = |_: &str| Check::NoVersion;
        assert_eq!(path_to_confirm("", None, valid, || None), Some(String::new()));
        assert_eq!(path_to_confirm("", Some(&game(Origin::Detected)), valid, || None), Some("X:/game".into()));
        for origin in [Origin::Arg, Origin::Env, Origin::Setting] {
            assert_eq!(path_to_confirm("X:/saved", Some(&game(origin)), valid, || None), None);
        }
        let saved = game(Origin::Setting);
        assert_eq!(path_to_confirm("X:/saved", Some(&saved), |_| Check::NotFound, || None), Some("X:/saved".into()));
        assert_eq!(
            path_to_confirm("X:/saved", Some(&saved), |_| Check::NotFound, || Some("Y:/detected".into())),
            Some("Y:/detected".into())
        );
    }

    #[test]
    fn game_indexes_and_manifests_do_not_count_as_assets() {
        assert!(!is_game_asset("pack.toml"));
        assert!(!is_game_asset("game/index.toml"));
        assert!(!is_game_asset("game/ui_index.toml"));
        assert!(!is_game_asset(extracted::MANIFEST));
        assert!(!is_game_asset(gamemanifest::FILE));
        assert!(is_game_asset("game/vfx/ability.avfx"));
    }

    #[test]
    fn completeness_checks_every_manifest_path_against_the_mounted_layer() {
        let mut paths = BTreeSet::from([PackPath::new("game/vfx/ability.avfx").unwrap()]);
        let manifest = ["vfx/ability.avfx".to_string(), "chara/model.mdl".to_string()];
        assert!(!has_manifest_files(&paths, manifest.iter()));
        paths.insert(PackPath::new("game/chara/model.mdl").unwrap());
        assert!(has_manifest_files(&paths, manifest.iter()));
    }

    #[test]
    fn accepting_a_draft_keeps_the_previous_value_for_invalid_folders() {
        let mut path = "X:/previous".to_string();
        assert!(!store_folder(&mut path, "X:/missing", &Check::NotFound));
        assert_eq!(path, "X:/previous");
        assert!(store_folder(&mut path, " \"X:/game\" ", &Check::NoVersion));
        assert_eq!(path, "X:/game");
        assert!(store_folder(&mut path, "", &Check::Empty));
        assert!(path.is_empty());
    }

    #[test]
    fn the_band_shows_only_for_public_packs_without_a_usable_game_folder() {
        assert!(needs_game_folder(true, Some("ui-gf-notfound")));
        assert!(!needs_game_folder(false, Some("ui-gf-notfound")));
        assert!(!needs_game_folder(true, Some("ui-gf-version")));
        assert!(!needs_game_folder(true, None));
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
        let active = status(false, "", &ver, None, Some(Origin::Arg));
        assert_eq!(keys(active.clone()), ["ui-gf-version", "ui-gf-by-arg"]);
        assert!(!needs_game_folder(true, active.first().map(|(key, _)| *key)));
        assert_eq!(keys(status(false, "X:/g", &ver, None, Some(Origin::Setting))), ["ui-gf-version"]);
    }
}
