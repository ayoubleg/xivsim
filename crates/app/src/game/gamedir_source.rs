//! The installed game as the last-rank source of the pack's game files (docs/tech/game-dir-source.md). On by default when a game
//! folder is known, off with `--no-game-fallback`, `XIVSIM_GAME_FALLBACK=0` or the "read the game for what the pack lacks" box of
//! the settings (`UiSettings::game_fallback`, section "Game files", `ui::gamefiles`).
//!
//! The folders follow one order, the same for the game folder and the benchmark (8.0) folder: the command-line option
//! (`--game-dir`, `--game-overlay`), then the environment (`XIVSIM_GAME_DIR`, `XIVSIM_GAME_OVERLAY`), then the setting the
//! player made (`UiSettings::game_dir`, `game_overlay`, the very ones the character creator remembers), then, for the game
//! folder only, the detection of the usual install places. The switch has the same order ([`enabled`]).
//!
//! The rule of resolution is in `xivsim_pack::fallback` (the pack's layers first, the installation for the game files none of
//! them holds); this file only builds the reader over the archives, the same one the assembler uses (`actors::chara::GameDir`),
//! and installs it. Native only. With the option off, nothing is installed and every read is the one it always was.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicUsize, Ordering};

use bevy::prelude::*;
use xivsim_pack::fallback::{self, GameFallback};

use super::actors::chara::GameDir;
use crate::shell::FightEnter;
use crate::ui::settings::UiSettings;

/// Environment switch (`1`, `true`, `yes`, `on` to force it on; `0`, `false`, `no`, `off` to turn it off).
pub const ENV: &str = "XIVSIM_GAME_FALLBACK";
/// Command-line switch.
pub const FLAG: &str = "--game-fallback";

/// Command-line switch that turns the source off.
pub const FLAG_OFF: &str = "--no-game-fallback";

fn truthy(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// Whether the option is asked for explicitly: the flag, or a truthy value of [`ENV`]. Pure.
pub fn requested(args: &[String], env: Option<&str>) -> bool {
    args.iter().any(|a| a == FLAG) || env.and_then(truthy) == Some(true)
}

/// Whether the source is on: `--no-game-fallback`, then `--game-fallback`, then a value of [`ENV`], then the player's setting
/// (on by default). Pure.
pub fn enabled(args: &[String], env: Option<&str>, setting: bool) -> bool {
    if args.iter().any(|a| a == FLAG_OFF) {
        return false;
    }
    if args.iter().any(|a| a == FLAG) {
        return true;
    }
    env.and_then(truthy).unwrap_or(setting)
}

/// Where a folder came from, in the order of priority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Arg,
    Env,
    Setting,
    Detected,
}

/// A folder and where it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chosen {
    pub path: String,
    pub origin: Origin,
}

/// A path as typed or given: trimmed, without quotes; empty is nothing.
pub fn clean(v: &str) -> Option<String> {
    Some(v.trim().trim_matches('"').trim().to_string()).filter(|v| !v.is_empty())
}

/// The value after `flag`; a flag followed by another option has none. Pure.
fn flag_value(args: &[String], flag: &str) -> Option<String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).filter(|v| !v.starts_with("--")).and_then(|v| clean(v))
}

/// A folder by priority: the option, the environment, the setting, then `detect` (lazily: it looks at the disk). Pure but for
/// `detect`.
pub fn choose(arg: Option<String>, env: Option<String>, setting: &str, detect: impl FnOnce() -> Option<String>) -> Option<Chosen> {
    let found = |path: String, origin| Chosen { path, origin };
    arg.and_then(|v| clean(&v))
        .map(|p| found(p, Origin::Arg))
        .or_else(|| env.and_then(|v| clean(&v)).map(|p| found(p, Origin::Env)))
        .or_else(|| clean(setting).map(|p| found(p, Origin::Setting)))
        .or_else(|| detect().map(|p| found(p, Origin::Detected)))
}

/// The game folder and the benchmark folder for the command line `args` and the player's settings (`game_dir`, `game_overlay`).
/// The environment is read here; the detection is the read-only search of the usual install places.
/// The one place where this order is applied (the settings screen, the character creator, the local player's look, the skins of the
/// session and the game-file source all call it through [`folders`], or [`local_look::game_dir`](super::actors::local_look::game_dir)).
pub fn folders(args: &[String], game_dir: &str, game_overlay: &str) -> (Option<Chosen>, Option<Chosen>) {
    folders_in(args, (std::env::var("XIVSIM_GAME_DIR").ok(), std::env::var("XIVSIM_GAME_OVERLAY").ok()), game_dir, game_overlay, || {
        xivsim_extract::locate::find_game().map(|p| p.to_string_lossy().into_owned())
    })
}

/// [`folders`] with the environment values and the detection given (pure but for `detect`): what the tests drive.
pub fn folders_in(args: &[String], env: (Option<String>, Option<String>), game_dir: &str, game_overlay: &str, detect: impl FnOnce() -> Option<String>) -> (Option<Chosen>, Option<Chosen>) {
    let game = choose(flag_value(args, "--game-dir"), env.0, game_dir, detect);
    let overlay = choose(flag_value(args, "--game-overlay"), env.1, game_overlay, || None);
    (game, overlay)
}

/// What reading a folder said (the check the settings show while typing: only the version file is read, nothing is written).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    /// nothing given
    Empty,
    /// a game folder; its `ffxivgame.ver`
    Version(String),
    /// a game folder without a readable version file
    NoVersion,
    /// the benchmark folder holds raw files by game path, no archives
    RawFiles,
    /// not a game folder (the folder, its `game` folder or its `sqpack` folder must hold `sqpack/ffxiv`), or not there
    NotFound,
}

/// The content of `ffxivgame.ver` of the game folder `root` (the folder that holds `sqpack`), trimmed.
fn read_version(root: &Path) -> Option<String> {
    std::fs::read_to_string(root.join("ffxivgame.ver")).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Version of the installed game at `given` (the install root, its `game` folder or its `sqpack` folder).
pub fn installed_version(given: &str) -> Option<String> {
    xivsim_extract::locate::game_dir(Path::new(given.trim())).and_then(|r| read_version(&r))
}

/// Checks the game folder `given`: [`Check::Version`] when it holds `sqpack/ffxiv` and a version file.
pub fn check_game(given: &str) -> Check {
    let Some(g) = clean(given) else { return Check::Empty };
    match xivsim_extract::locate::game_dir(Path::new(&g)) {
        None => Check::NotFound,
        Some(root) => read_version(&root).map_or(Check::NoVersion, Check::Version),
    }
}

/// Checks the benchmark folder `given`: archives (read like a game folder) or a folder of raw files by game path.
pub fn check_overlay(given: &str) -> Check {
    let Some(g) = clean(given) else { return Check::Empty };
    let p = Path::new(&g);
    if let Some(root) = xivsim_extract::locate::game_dir(p) {
        return read_version(&root).map_or(Check::NoVersion, Check::Version);
    }
    let holds = std::fs::read_dir(p).map(|mut d| d.next().is_some()).unwrap_or(false);
    if holds {
        Check::RawFiles
    } else {
        Check::NotFound
    }
}

/// What is installed now: the game folder and the benchmark folder it was opened with.
struct Mounted {
    game: String,
    overlay: Option<String>,
    dir: std::sync::Weak<GameDir>,
}

fn current() -> &'static Mutex<Option<Mounted>> {
    static C: Mutex<Option<Mounted>> = Mutex::new(None);
    &C
}

// A change of directory can leave the theme available but replace its font and
// texture data. Readers invalidate their caches only on a real mount change.
static REVISION: AtomicUsize = AtomicUsize::new(0);

pub fn ui_revision() -> usize {
    REVISION.load(Ordering::Relaxed)
}

/// The archives of the installation, asked for the game files the pack does not hold.
pub struct Install(pub Arc<GameDir>);

impl GameFallback for Install {
    fn read(&self, game_path: &str) -> Option<Vec<u8>> {
        self.0.read_game(game_path).ok()
    }
    fn exists(&self, game_path: &str) -> bool {
        self.0.has_game_file(game_path)
    }
}

/// The home board mounts packs at startup. Each fight must pick up any changes made
/// since then before loading its pack, even if the debounced settings save has not run.
pub fn install_if_requested(app: &mut App) {
    apply_settings(app.world().resource::<UiSettings>());
    app.add_systems(FightEnter, refresh.before(super::start_loading))
        .add_systems(Update, (refresh_home, report));
}

fn refresh_home(settings: Res<UiSettings>, screen: Res<crate::shell::Screen>, mut last: Local<Option<(String, String, bool)>>) {
    if *screen != crate::shell::Screen::Home || (!settings.is_changed() && !screen.is_changed()) {
        return;
    }
    let key = (settings.game_dir.clone(), settings.game_overlay.clone(), settings.game_fallback);
    if last.as_ref() != Some(&key) {
        apply_settings(&settings);
        *last = Some(key);
    }
}

fn refresh(settings: Res<UiSettings>) {
    apply_settings(&settings);
}

fn clear_installation() {
    fallback::uninstall();
    fallback::set_installed_version(None);
    *current().lock().unwrap_or_else(|e| e.into_inner()) = None;
    REVISION.fetch_add(1, Ordering::Relaxed);
}

fn apply_settings(settings: &UiSettings) {
    let args = super::args::raw_args();
    let env = std::env::var(ENV).ok();
    if !enabled(&args, env.as_deref(), settings.game_fallback) {
        if fallback::active() {
            clear_installation();
            info!("XIVSIM_GAMEDIR the installation is no longer read (turned off)");
        }
        return;
    }
    let (game, overlay) = folders(&args, &settings.game_dir, &settings.game_overlay);
    let Some(game) = game.map(|g| g.path) else {
        if requested(&args, env.as_deref()) {
            warn!("XIVSIM_GAMEDIR {FLAG} needs the game folder (--game-dir, XIVSIM_GAME_DIR or the settings): the pack is read alone");
        }
        if fallback::active() {
            clear_installation();
        }
        return;
    };
    let overlay = overlay.map(|o| o.path);
    let same = current().lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|m| m.game == game && m.overlay == overlay);
    if fallback::active() && same {
        return;
    }
    let t = std::time::Instant::now();
    // open_layered(_, None) can still read the overlay named in the environment. If the
    // requested overlay is unavailable, fall all the way back to the installation alone.
    let dir = GameDir::open_layered(&game, overlay.as_deref()).or_else(|e| GameDir::open_plain(&game).ok_or(e));
    match dir {
        Ok(d) => {
            // Remember only the source actually opened. Retry a failed overlay next fight.
            let has_overlay = d.has_overlay();
            fallback::set_installed_version(installed_version(&game));
            let dir = Arc::downgrade(&d);
            fallback::install(Arc::new(Install(d)));
            *current().lock().unwrap_or_else(|e| e.into_inner()) = Some(Mounted { game, overlay: overlay.filter(|_| has_overlay), dir });
            REVISION.fetch_add(1, Ordering::Relaxed);
            info!("XIVSIM_GAMEDIR game files not in the pack are read from the installation (opened in {:.1} ms{})",
                t.elapsed().as_secs_f64() * 1e3, if has_overlay { ", with an overlay" } else { "" });
        }
        Err(e) => {
            clear_installation();
            warn!("XIVSIM_GAMEDIR the game folder cannot be used ({e:?}): the pack is read alone");
        }
    }
}

/// What the installation served so far, every 5 s while it changes (journal for the measurements), and the files that are not
/// the reference version's: one journal note each (at most [`fallback::DIFF_CAP`]), the version note once.
fn report(time: Res<Time<Real>>, mut last: Local<(f64, u64)>, mut said_version: Local<bool>) {
    if !fallback::active() {
        return;
    }
    let now = time.elapsed_secs_f64();
    let (files, bytes, secs) = fallback::stats();
    if now - last.0 >= 5.0 && files != last.1 {
        *last = (now, files);
        if let Some(d) = current().lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.dir.upgrade()) {
            d.report_texture_cache();
        }
        info!("XIVSIM_GAMEDIR served {files} files, {:.1} MiB, {secs:.2} s of reading (all threads)", bytes as f64 / 1048576.0);
    }
    for d in fallback::take_new_diffs() {
        if !*said_version {
            *said_version = true;
            let r = fallback::report();
            info!("XIVSIM_GAMEDIR note the installed game ({}) differs from the pack's reference version ({})", r.installed_version.as_deref().unwrap_or("unknown"), r.reference_version.as_deref().unwrap_or("unknown"));
        }
        info!("XIVSIM_GAMEDIR note {} is not the reference file ({})", d.path, if d.what == xivsim_pack::gamemanifest::Verdict::Size { "other size" } else { "same size, other content" });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn the_switch_follows_the_option_then_the_environment_then_the_setting() {
        // the setting decides when nothing else speaks (on by default)
        assert!(enabled(&list("xivsim --phase 1"), None, true));
        assert!(!enabled(&list("xivsim --phase 1"), None, false));
        assert!(enabled(&list("xivsim"), Some(""), true));
        assert!(enabled(&list("xivsim"), Some("maybe"), true));
        // the environment beats the setting, both ways
        assert!(enabled(&list("xivsim"), Some("1"), false));
        assert!(!enabled(&list("xivsim"), Some("0"), true));
        assert!(!enabled(&list("xivsim"), Some(" Off "), true));
        // the option beats the environment, both ways; off beats on
        assert!(!enabled(&list("xivsim --no-game-fallback"), Some("1"), true));
        assert!(enabled(&list("xivsim --game-fallback"), Some("0"), false));
        assert!(!enabled(&list("xivsim --game-fallback --no-game-fallback"), None, true));
    }

    #[test]
    fn asked_for_only_by_the_flag_or_a_truthy_value() {
        assert!(!requested(&list("xivsim --phase 1"), None));
        assert!(!requested(&list("xivsim --phase 1"), Some("0")));
        assert!(!requested(&list("xivsim --phase 1"), Some("")));
        assert!(requested(&list("xivsim --game-fallback --phase 1"), None));
        assert!(requested(&list("xivsim"), Some("1")));
        assert!(requested(&list("xivsim"), Some(" True ")));
    }

    fn pick(args: &[String], flag: &str, env: Option<String>, setting: &str, detected: Option<&str>) -> Option<Chosen> {
        choose(flag_value(args, flag), env, setting, || detected.map(String::from))
    }

    #[test]
    fn folders_come_from_the_option_then_the_environment_then_the_setting_then_the_detection() {
        let all = |args: &str, env: Option<&str>, setting: &str, det: Option<&str>| pick(&list(args), "--game-dir", env.map(String::from), setting, det);
        let who = |c: Option<Chosen>| c.map(|c| (c.path, c.origin));
        let t = |p: &str, o| Some((p.to_string(), o));
        assert_eq!(who(all("x --game-dir D:/g", Some("E:/h"), "F:/s", Some("G:/d"))), t("D:/g", Origin::Arg));
        assert_eq!(who(all("x", Some("E:/h"), "F:/s", Some("G:/d"))), t("E:/h", Origin::Env));
        assert_eq!(who(all("x", None, "F:/s", Some("G:/d"))), t("F:/s", Origin::Setting));
        assert_eq!(who(all("x", None, "  ", Some("G:/d"))), t("G:/d", Origin::Detected));
        assert_eq!(who(all("x", None, "", None)), None);
        // quotes and blanks around a path are dropped; empty values are nothing, not a folder
        assert_eq!(who(all("x --game-dir \"D:/g\"", None, "", None)), t("D:/g", Origin::Arg));
        assert_eq!(who(all("x", Some("  "), " \"F:/s\" ", None)), t("F:/s", Origin::Setting));
        // a flag that swallowed the next option is no value
        assert_eq!(who(all("x --game-dir --phase 1", None, "F:/s", None)), t("F:/s", Origin::Setting));
        // the detection is only looked at when nothing else gave a folder
        let mut looked = false;
        let _ = choose(None, None, "F:/s", || {
            looked = true;
            None
        });
        assert!(!looked);
    }

    /// The creator and the local player's look read `folders` (through `local_look::game_dir` / `game_overlay`): the environment
    /// beats what the creator remembered (they used to read the setting first), the overlay has the same order and no detection.
    #[test]
    fn the_shared_function_puts_the_environment_before_the_creators_setting() {
        let env = |g: Option<&str>, o: Option<&str>| (g.map(String::from), o.map(String::from));
        let (g, o) = folders_in(&list("x"), env(Some("E:/h"), Some("E:/b")), "F:/s", "F:/o", || Some("G:/d".into()));
        assert_eq!((g.unwrap().path, o.unwrap().path), ("E:/h".to_string(), "E:/b".to_string()));
        let (g, o) = folders_in(&list("x --game-dir D:/g --game-overlay D:/o"), env(Some("E:/h"), Some("E:/b")), "F:/s", "F:/o", || None);
        assert_eq!((g.unwrap().path, o.unwrap().path), ("D:/g".to_string(), "D:/o".to_string()));
        let (g, o) = folders_in(&list("x"), env(None, None), "F:/s", "F:/o", || Some("G:/d".into()));
        assert_eq!((g.unwrap().path, o.unwrap().path), ("F:/s".to_string(), "F:/o".to_string()));
        let (g, o) = folders_in(&list("x"), env(None, None), "", "", || Some("G:/d".into()));
        assert_eq!((g.map(|c| (c.path, c.origin)), o), (Some(("G:/d".to_string(), Origin::Detected)), None));
    }

    #[test]
    fn the_version_file_is_what_a_game_folder_is_checked_by() {
        let t = std::env::temp_dir().join(format!("xivsim-gds-check-{}", std::process::id()));
        let game = t.join("game");
        std::fs::create_dir_all(game.join("sqpack/ffxiv")).unwrap();
        let g = |p: &Path| p.to_string_lossy().into_owned();
        assert_eq!(check_game(&g(&game)), Check::NoVersion);
        std::fs::write(game.join("ffxivgame.ver"), "2026.11.25.0000.0000\r\n").unwrap();
        assert_eq!(check_game(&g(&game)), Check::Version("2026.11.25.0000.0000".into()));
        // the install root, with the quotes of a pasted path, is the same game folder
        assert_eq!(check_game(&format!("  \"{}\" ", g(&t))), Check::Version("2026.11.25.0000.0000".into()));
        assert_eq!(installed_version(&g(&t)).as_deref(), Some("2026.11.25.0000.0000"));
        assert_eq!(check_game(&g(&t.join("nowhere"))), Check::NotFound);
        assert_eq!(check_game("   "), Check::Empty);
        // the benchmark: a game-like folder reads its version, a folder of raw files is accepted, an empty one is not
        let raw = t.join("raw");
        std::fs::create_dir_all(raw.join("chara")).unwrap();
        assert_eq!(check_overlay(&g(&raw)), Check::RawFiles);
        assert_eq!(check_overlay(&g(&game)), Check::Version("2026.11.25.0000.0000".into()));
        std::fs::create_dir_all(t.join("empty")).unwrap();
        assert_eq!(check_overlay(&g(&t.join("empty"))), Check::NotFound);
        assert_eq!(check_overlay(""), Check::Empty);
        let _ = std::fs::remove_dir_all(&t);
    }

    // ---- measurements (docs/tech/game-dir-source.md): `cargo test -p xivsim-app --bin xivsim measure_ -- --ignored --nocapture`,
    // read only on the game folder (`XIVSIM_GAME_DIR`) and on the real packs; nothing is written

    /// Game files of a layer with their size, from its `game/files.json` (`{"files": [[path, size], ...]}`; paths start with `game/`).
    fn layer_files(layer: &str) -> Vec<(String, u64)> {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs").join(layer).join("game/files.json");
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap();
        v["files"].as_array().unwrap().iter().filter_map(|e| Some((e[0].as_str()?.strip_prefix("game/")?.to_string(), e[1].as_u64()?))).filter(|(p, _)| fallback::serves(p)).collect()
    }

    fn pack_file(layer: &str, p: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs").join(layer).join("game").join(p)
    }

    /// (b) the time to open the archives and to load the index of each (category, expansion) group a fight touches.
    #[test]
    #[ignore]
    fn measure_index_open() {
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else { return };
        let t = std::time::Instant::now();
        let dir = GameDir::open_plain(&game).unwrap();
        println!("MEASURE open_plain {:.2} ms", t.elapsed().as_secs_f64() * 1e3);
        let mut groups = std::collections::BTreeMap::new();
        for layer in ["tea", "common", "dsr"] {
            for (p, _) in layer_files(layer) {
                if let Some(c) = xivsim_extract::sqpack::category(&p) {
                    groups.entry((c, xivsim_extract::sqpack::expansion(&p))).or_insert(p);
                }
            }
        }
        let mut total = 0.0;
        for ((cat, ex), p) in &groups {
            let t = std::time::Instant::now();
            let there = dir.has_game_file(p);
            let ms = t.elapsed().as_secs_f64() * 1e3;
            total += ms;
            println!("MEASURE index cat {cat:02x} ex {ex} first lookup {ms:.1} ms (found {there})");
        }
        println!("MEASURE index groups {} total {total:.1} ms", groups.len());
    }

    /// (e) read throughput per file: the archives (blocks inflated) against the raw file of the pack, hot and as first read.
    #[test]
    #[ignore]
    fn measure_read_throughput() {
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else { return };
        let dir = GameDir::open_plain(&game).unwrap();
        let mut all: Vec<(String, u64, &str)> = Vec::new();
        for layer in ["tea", "dsr", "common"] {
            for (p, s) in layer_files(layer) {
                if pack_file(layer, &p).is_file() {
                    all.push((p, s, if layer == "tea" { "tea" } else if layer == "dsr" { "dsr" } else { "common" }));
                }
            }
        }
        all.sort_by_key(|e| std::cmp::Reverse(e.1));
        let mut shown = 0;
        let (mut by_ext, mut n_same, mut n_diff) = (std::collections::BTreeMap::<String, (u64, f64, f64, f64, u32)>::new(), 0, 0);
        for (p, s, layer) in all.iter().filter(|e| e.1 >= 64 * 1024).take(120) {
            let f = pack_file(layer, p);
            let t = std::time::Instant::now();
            let raw = std::fs::read(&f).unwrap();
            let t_raw = t.elapsed().as_secs_f64();
            let t = std::time::Instant::now();
            let first = dir.read_archive(p);
            let t_first = t.elapsed().as_secs_f64();
            let t = std::time::Instant::now();
            let again = dir.read_archive(p);
            let t_hot = t.elapsed().as_secs_f64();
            let same = first.as_deref() == Some(&raw[..]) && again.is_some();
            if same { n_same += 1 } else { n_diff += 1 }
            let ext = p.rsplit('.').next().unwrap_or("").to_string();
            let e = by_ext.entry(ext).or_default();
            *e = (e.0 + s, e.1 + t_raw, e.2 + t_first, e.3 + t_hot, e.4 + 1);
            if shown < 8 {
                shown += 1;
                println!("MEASURE file {p} {:.2} MiB raw {:.1} ms first {:.1} ms hot {:.1} ms same {same}", *s as f64 / 1048576.0, t_raw * 1e3, t_first * 1e3, t_hot * 1e3);
            }
        }
        for (ext, (bytes, raw, first, hot, n)) in &by_ext {
            let mib = *bytes as f64 / 1048576.0;
            println!("MEASURE ext .{ext} n {n} {mib:.1} MiB: raw file {:.0} MiB/s, archive first {:.0} MiB/s, archive hot {:.0} MiB/s", mib / raw, mib / first, mib / hot);
        }
        println!("MEASURE identical bytes {n_same} different {n_diff}");
    }

    /// (f) a size + hash check of every game file of a fight (the `tea` and `common` layers): the hash on bytes in memory, the
    /// read, and an index-only presence check (the archives have no size lookup without reading yet).
    #[test]
    #[ignore]
    fn measure_verify_cost() {
        let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else { return };
        let dir = GameDir::open_plain(&game).unwrap();
        let mut files = layer_files("tea");
        files.extend(layer_files("common"));
        let (mut t_read, mut t_hash, mut bytes, mut missing) = (0.0f64, 0.0f64, 0u64, 0u32);
        let (mut worst_hash, mut worst_total) = ((0.0f64, String::new(), 0usize), (0.0f64, String::new(), 0usize));
        let mut h_all = 0usize;
        for (p, _) in &files {
            let t = std::time::Instant::now();
            let Some(b) = dir.read_archive(p) else {
                missing += 1;
                continue;
            };
            let tr = t.elapsed().as_secs_f64();
            let t = std::time::Instant::now();
            let h = fallback::sha256_hex(&b);
            let th = t.elapsed().as_secs_f64();
            h_all += h.len();
            t_read += tr;
            t_hash += th;
            bytes += b.len() as u64;
            if th > worst_hash.0 {
                worst_hash = (th, p.clone(), b.len());
            }
            if tr + th > worst_total.0 {
                worst_total = (tr + th, p.clone(), b.len());
            }
        }
        let mib = bytes as f64 / 1048576.0;
        println!("MEASURE verify files {} (missing in the game {missing}) {mib:.1} MiB; read {:.0} ms; sha256 {:.0} ms = {:.0} MiB/s; hex {h_all}", files.len(), t_read * 1e3, t_hash * 1e3, mib / t_hash);
        println!("MEASURE verify worst hash {} {:.2} MiB {:.1} ms", worst_hash.1, worst_hash.2 as f64 / 1048576.0, worst_hash.0 * 1e3);
        println!("MEASURE verify worst read+hash {} {:.2} MiB {:.1} ms", worst_total.1, worst_total.2 as f64 / 1048576.0, worst_total.0 * 1e3);
        // presence alone (index lookups, nothing read)
        let t = std::time::Instant::now();
        let n = files.iter().filter(|(p, _)| dir.has_game_file(p)).count();
        println!("MEASURE verify exists-only over {} files {:.1} ms ({n} present)", files.len(), t.elapsed().as_secs_f64() * 1e3);
    }

    /// (5) the 8.0 benchmark as a second installation: the files of `packs/chara_8.0/game` read from the benchmark's archives
    /// (`XIVSIM_BENCH_DIR`, the folder that holds `sqpack/`) against the pack's raw files.
    #[test]
    #[ignore]
    fn measure_benchmark_overlay() {
        let (Ok(game), Ok(bench)) = (std::env::var("XIVSIM_GAME_DIR"), std::env::var("XIVSIM_BENCH_DIR")) else { return };
        let t = std::time::Instant::now();
        let dir = GameDir::open_layered(&game, Some(&bench)).map_err(|e| format!("{e:?}")).unwrap();
        println!("MEASURE bench open {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/chara_8.0/game");
        let mut files = Vec::new();
        let mut stack = vec![root.clone()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                if e.path().is_dir() { stack.push(e.path()) } else { files.push(e.path()) }
            }
        }
        let (mut n, mut same, mut missing, mut bytes, mut t_arc, mut t_raw) = (0, 0, 0, 0u64, 0.0f64, 0.0f64);
        let mut first = true;
        for f in files {
            let rel = f.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
            if !fallback::serves(&rel) {
                continue;
            }
            let t = std::time::Instant::now();
            let raw = std::fs::read(&f).unwrap();
            t_raw += t.elapsed().as_secs_f64();
            let t = std::time::Instant::now();
            let got = dir.read_archive(&rel);
            let dt = t.elapsed().as_secs_f64();
            if first {
                println!("MEASURE bench first read (indexes of its chunks) {:.1} ms", dt * 1e3);
                first = false;
            }
            t_arc += dt;
            n += 1;
            bytes += raw.len() as u64;
            match got {
                Some(b) if b == raw => same += 1,
                Some(_) => {}
                None => missing += 1,
            }
        }
        let mib = bytes as f64 / 1048576.0;
        println!("MEASURE bench files {n} {mib:.1} MiB: identical {same}, absent {missing}; archives {t_arc:.2} s ({:.0} MiB/s), raw pack files {t_raw:.2} s ({:.0} MiB/s)", mib / t_arc, mib / t_raw);
    }

    #[test]
    fn without_the_option_nothing_is_installed() {
        // this test binary never turns the option on: the pack alone answers
        assert!(!fallback::active());
        assert!(xivsim_pack::xpk::read_file("no/such/root/game/bg/a.mdl").is_err());
    }
}
