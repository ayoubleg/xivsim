//! Completes a public pack from the user's own game (docs/tech/extract.md): reads the list of game files of each layer
//! of the pack (`game/files.toml`), reads each file from the game's sqpack ([`sqpack`]) and writes it NEXT TO the pack
//! (`extracted/<layer id>/game/<game path>`, see `xivsim_pack::extracted`). The pack itself is only read.
//!
//! The game may be newer than the one the pack was built with: a file whose bytes differ from the recorded SHA-256 is
//! extracted all the same and only reported; a file the game no longer has is reported and the rest is extracted.

pub mod chara_overlay;
pub mod i18n;
pub mod locate;
pub mod overlay;
pub mod sqpack;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use xivsim_pack::extracted::{sha256_hex, GameManifest, Stamp, FORMAT, STAMP};
#[cfg(not(target_arch = "wasm32"))]
use xivsim_pack::{extracted::{layer_dir, MANIFEST}, xpk};

pub use locate::Game;

use i18n::{t, ta};

/// One layer of a pack to complete.
#[derive(Clone, Debug)]
pub struct Layer {
    pub id: String,
    /// bytes of its `game/files.toml`
    pub manifest: Vec<u8>,
}

/// The layers of the pack at `pack` (an `.xpk` or a pack folder) that list game files, fight layer first.
#[cfg(not(target_arch = "wasm32"))]
pub fn pack_layers(pack: &Path) -> Result<Vec<Layer>, String> {
    let loc = pack.to_string_lossy().replace('\\', "/");
    let loc = loc.trim_end_matches('/');
    let mut roots: Vec<(String, String)> = Vec::new(); // (layer root, id)
    if xpk::is_xpk_location(loc) {
        let a = xpk::open_cached(loc).map_err(|e| format!("{loc}: {e}"))?;
        roots.push((format!("{loc}{}{}", xpk::VIRTUAL_MARK, xpk::PREFIX_FIGHT), a.meta.id.clone()));
        if let Some(b) = &a.meta.base {
            roots.push((format!("{loc}{}{}", xpk::VIRTUAL_MARK, xpk::PREFIX_BASE), b.clone()));
        }
    } else {
        #[derive(serde::Deserialize)]
        struct PackToml {
            pack: PackHead,
        }
        #[derive(serde::Deserialize)]
        struct PackHead {
            id: String,
            #[serde(default)]
            base: Option<String>,
        }
        let file = format!("{loc}/pack.toml");
        let text = std::fs::read_to_string(&file).map_err(|e| ta("err-not-a-pack", &[("file", file.clone()), ("detail", e.to_string())]))?;
        let head: PackToml = toml::from_str(&text).map_err(|e| format!("{file}: {e}"))?;
        roots.push((loc.to_string(), head.pack.id));
        if let Some(b) = head.pack.base {
            let parent = loc.rfind('/').map_or(".", |i| &loc[..i]);
            roots.push((format!("{parent}/{b}"), b));
        }
    }
    let mut layers = Vec::new();
    for (root, id) in roots {
        match xpk::read_file(&format!("{root}/{MANIFEST}")) {
            Ok(manifest) => layers.push(Layer { id, manifest }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{root}/{MANIFEST}: {e}")),
        }
    }
    if layers.is_empty() {
        let public = xpk::is_xpk_location(loc) && xpk::open_cached(loc).is_ok_and(|a| a.meta.public);
        return Err(ta(if public { "err-old-public" } else { "err-no-list" }, &[("pack", loc.to_string())]));
    }
    Ok(layers)
}

/// True for an `.xpk` built with `--public`.
#[cfg(not(target_arch = "wasm32"))]
pub fn is_public_pack(pack: &Path) -> bool {
    let loc = pack.to_string_lossy().replace('\\', "/");
    xpk::is_xpk_location(&loc) && xpk::open_cached(&loc).is_ok_and(|a| a.meta.public)
}

/// Files of the running extraction, for a progress bar: `done` out of `total` (the layers add up).
#[derive(Debug, Default)]
pub struct Progress {
    pub done: AtomicUsize,
    pub total: AtomicUsize,
}

/// What happened for one layer.
#[derive(Clone, Debug, Default)]
pub struct LayerReport {
    pub id: String,
    pub dir: PathBuf,
    pub total: usize,
    /// read from the game and written
    pub written: usize,
    /// already on disk with the expected bytes
    pub kept: usize,
    pub bytes: u64,
    /// extracted, but not the bytes the pack was built with
    pub changed: Vec<String>,
    /// not in the game
    pub missing: Vec<String>,
    /// could not be read or written (path, reason)
    pub failed: Vec<(String, String)>,
    pub reference_version: Option<String>,
}

enum Outcome {
    Written(u64, bool),
    Kept(u64),
    Missing,
    Failed(String),
}

fn one_file(game: &Game, out: &Path, path: &str, want: &xivsim_pack::extracted::FileRef) -> Outcome {
    let mut target = out.join("game");
    for c in path.split('/') {
        // a manifest is data from outside: never leave the output folder
        if c.is_empty() || c == "." || c == ".." || c.contains(['\\', ':']) {
            return Outcome::Failed("not a game path".into());
        }
        target.push(c);
    }
    if let Ok(md) = std::fs::metadata(&target) {
        if md.len() == want.size && std::fs::read(&target).is_ok_and(|b| sha256_hex(&b) == want.sha256) {
            return Outcome::Kept(want.size);
        }
    }
    let bytes = match game.sqpack.read(path) {
        Ok(b) => b,
        Err(sqpack::ReadError::NotFound) => return Outcome::Missing,
        Err(e) => return Outcome::Failed(e.to_string()),
    };
    let same = bytes.len() as u64 == want.size && sha256_hex(&bytes) == want.sha256;
    if let Some(p) = target.parent() {
        if let Err(e) = std::fs::create_dir_all(p) {
            return Outcome::Failed(format!("{}: {e}", p.display()));
        }
    }
    // a file that is already what the game has is left alone (same content after a patch that did not touch it)
    if !std::fs::read(&target).is_ok_and(|old| old == bytes) {
        if let Err(e) = std::fs::write(&target, &bytes) {
            return Outcome::Failed(format!("{}: {e}", target.display()));
        }
    }
    Outcome::Written(bytes.len() as u64, same)
}

/// Extracts the files of `layer` into `out` (`extracted/<id>`), then writes `extract.toml`.
pub fn extract_layer(game: &Game, layer: &Layer, out: &Path, threads: usize, progress: &Progress) -> Result<LayerReport, String> {
    let manifest = GameManifest::parse(&layer.manifest)?;
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    // the stamp of a previous run no longer describes the folder while files are being replaced
    let stamp_path = out.join(STAMP);
    let _ = std::fs::remove_file(&stamp_path);
    let files: Vec<(&String, &xivsim_pack::extracted::FileRef)> = manifest.files.iter().collect();
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<(usize, Outcome)>> = Mutex::default();
    std::thread::scope(|s| {
        for _ in 0..threads.max(1).min(files.len().max(1)) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some((path, want)) = files.get(i) else { break };
                let o = one_file(game, out, path, want);
                results.lock().unwrap().push((i, o));
                progress.done.fetch_add(1, Ordering::Relaxed);
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|r| r.0);
    let mut r = LayerReport { id: layer.id.clone(), dir: out.to_path_buf(), total: files.len(), reference_version: manifest.game_version.clone(), ..Default::default() };
    for (i, o) in results {
        let path = files[i].0.clone();
        match o {
            Outcome::Written(n, same) => {
                r.written += 1;
                r.bytes += n;
                if !same {
                    r.changed.push(path);
                }
            }
            Outcome::Kept(n) => {
                r.kept += 1;
                r.bytes += n;
            }
            Outcome::Missing => r.missing.push(path),
            Outcome::Failed(e) => r.failed.push((path, e)),
        }
    }
    if let Some((p, e)) = r.failed.first() {
        // an I/O or format error is not a state to record as extracted: say it and let the next run retry
        return Err(ta("err-files-failed", &[("count", r.failed.len().to_string()), ("path", p.clone()), ("detail", e.clone())]));
    }
    let stamp = Stamp {
        format: FORMAT,
        manifest_sha256: sha256_hex(&layer.manifest),
        game_version: game.version.clone(),
        files: (r.written + r.kept) as u64,
        changed: r.changed.clone(),
        missing: r.missing.clone(),
    };
    let text = format!(
        "# Written by xivsim-extract: the game files of this folder complete the public pack next to it. Do not share them.\n{}",
        toml::to_string(&stamp).map_err(|e| e.to_string())?
    );
    std::fs::write(&stamp_path, text).map_err(|e| format!("{}: {e}", stamp_path.display()))?;
    Ok(r)
}

/// Extracts every layer of `pack` next to it (or under `out_root/<id>` when given).
#[cfg(not(target_arch = "wasm32"))]
pub fn extract_pack(game: &Game, pack: &Path, out_root: Option<&Path>, threads: usize, progress: &Progress) -> Result<Vec<LayerReport>, String> {
    let loc = pack.to_string_lossy().replace('\\', "/");
    let layers = pack_layers(pack)?;
    for layer in &layers {
        progress.total.fetch_add(GameManifest::parse(&layer.manifest)?.files.len(), Ordering::Relaxed);
    }
    let mut reports = Vec::new();
    for layer in layers {
        let out = match out_root {
            Some(r) => r.join(&layer.id),
            None => PathBuf::from(layer_dir(&loc, &layer.id)),
        };
        reports.push(extract_layer(game, &layer, &out, threads, progress)?);
    }
    Ok(reports)
}

pub fn default_threads() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4)
}

/// Asks for the game folder on the terminal until one holds the game; `None` on an empty line or without a terminal.
#[cfg(not(target_arch = "wasm32"))]
fn ask_game(first_error: &str) -> Option<Game> {
    use std::io::{BufRead, IsTerminal, Write};
    if !std::io::stdin().is_terminal() {
        return None;
    }
    eprintln!("{first_error}");
    loop {
        eprint!("{} ", t("ask-folder"));
        let _ = std::io::stderr().flush();
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line).ok()?;
        let path = line.trim().trim_matches(|c| c == '"' || c == '\'').trim();
        if path.is_empty() {
            return None;
        }
        match Game::open_plain(Some(Path::new(path))) {
            Ok(g) => return Some(g),
            Err(e) => eprintln!("{e}"),
        }
    }
}

/// Process exit codes of the command.
pub const EXIT_OK: i32 = 0;
pub const EXIT_USAGE: i32 = 1;
/// extracted, but some files are not in the game
pub const EXIT_MISSING: i32 = 2;

/// The help text, in the current language.
pub fn usage() -> String {
    format!("{}\n\n{}\n{}", t("usage-line"), t("usage-about"), t("usage-defaults"))
}

#[cfg(not(target_arch = "wasm32"))]
fn usage_error(detail: String) -> i32 {
    eprintln!("{}\n{}", ta("error", &[("detail", detail)]), usage());
    EXIT_USAGE
}

#[cfg(not(target_arch = "wasm32"))]
fn fail(detail: String) -> i32 {
    eprintln!("{}", ta("error", &[("detail", detail)]));
    EXIT_USAGE
}

/// The list of files of a warning (the first ten, then where the whole list is).
#[cfg(not(target_arch = "wasm32"))]
fn print_files(key: &str, files: &[String], stamp: &Path) {
    for p in files.iter().take(10) {
        println!("    {}", ta(key, &[("path", p.clone())]));
    }
    if files.len() > 10 {
        println!("    {}", ta("more-files", &[("count", (files.len() - 10).to_string()), ("file", stamp.display().to_string())]));
    }
}

/// `.xpk` files next to the executable, in the current folder and in `./packs`.
#[cfg(not(target_arch = "wasm32"))]
pub fn default_packs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        dirs.push(d.join("packs"));
        dirs.push(d);
    }
    dirs.push(PathBuf::from("packs"));
    dirs.push(PathBuf::from("."));
    let mut v: Vec<PathBuf> = Vec::new();
    for d in dirs {
        for (p, _) in xpk::discover(&d) {
            let same = |a: &PathBuf| a.canonicalize().ok() == p.canonicalize().ok();
            if !v.iter().any(same) {
                v.push(p);
            }
        }
    }
    v
}

/// The whole command (`xivsim-extract`, `xivsim-cli pack extract`): parses `args`, prints, returns the exit code.
#[cfg(not(target_arch = "wasm32"))]
pub fn run(args: &[String]) -> i32 {
    // the sub-command that builds the local `chara_8.0` pack (docs/tech/chara-overlay.md)
    if args.first().map(String::as_str) == Some("chara-overlay") {
        return chara_overlay::run(&args[1..]);
    }
    // the language first: every other message, the help included, is written in it
    if let Some(i) = args.iter().position(|a| a == "--lang") {
        if let Some(v) = args.get(i + 1) {
            if !i18n::set_lang(v) {
                return usage_error(ta("unknown-lang", &[("value", v.clone())]));
            }
        }
    }
    let (mut game, mut out, mut threads, mut packs) = (None::<PathBuf>, None::<PathBuf>, None::<usize>, Vec::<PathBuf>::new());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" => {
                println!("{}", usage());
                return EXIT_OK;
            }
            "--game" | "--out" | "--threads" | "--lang" => {
                let Some(v) = it.next() else {
                    return usage_error(ta("needs-value", &[("option", a.clone())]));
                };
                match a.as_str() {
                    "--game" => game = Some(PathBuf::from(v)),
                    "--out" => out = Some(PathBuf::from(v)),
                    "--threads" => match v.parse::<usize>() {
                        Ok(n) if n > 0 => threads = Some(n),
                        _ => return usage_error(t("needs-number")),
                    },
                    _ => {}
                }
            }
            s if s.starts_with("--") => return usage_error(ta("unknown-option", &[("option", s.to_string())])),
            s => packs.push(PathBuf::from(s)),
        }
    }
    if packs.is_empty() {
        packs = default_packs();
        if packs.is_empty() {
            return usage_error(t("no-pack-given"));
        }
    }
    let given = game.is_some();
    let game = match Game::open_plain(game.as_deref()) {
        Ok(g) => g,
        // not found by itself: ask, when someone can answer
        Err(e) => match (!given).then(|| ask_game(&e)).flatten() {
            Some(g) => g,
            None => return fail(e),
        },
    };
    locate::save_game(&game.root);
    println!("{}", ta("game-line", &[("path", game.root.display().to_string()), ("version", game.version.clone())]));
    let threads = threads.unwrap_or_else(default_threads);
    let mut code = EXIT_OK;
    for pack in &packs {
        let t0 = std::time::Instant::now();
        let reports = match extract_pack(&game, pack, out.as_deref(), threads, &Progress::default()) {
            Ok(r) => r,
            Err(e) => return fail(e),
        };
        println!("{}", ta("pack-done", &[("pack", pack.display().to_string()), ("seconds", format!("{:.1}", t0.elapsed().as_secs_f64()))]));
        for r in &reports {
            println!(
                "  {}",
                ta(
                    "layer-line",
                    &[
                        ("id", r.id.clone()),
                        ("files", (r.written + r.kept).to_string()),
                        ("mib", format!("{:.1}", r.bytes as f64 / 1048576.0)),
                        ("dir", r.dir.display().to_string()),
                        ("written", r.written.to_string()),
                        ("kept", r.kept.to_string()),
                    ]
                )
            );
            for (files, warning, item) in [(&r.changed, "warn-changed", "item-changed"), (&r.missing, "warn-missing", "item-missing")] {
                if files.is_empty() {
                    continue;
                }
                let reference = r.reference_version.clone().unwrap_or_else(|| t("unknown-version"));
                println!("  {}", ta(warning, &[("count", files.len().to_string()), ("reference", reference), ("version", game.version.clone())]));
                print_files(item, files, &r.dir.join(STAMP));
            }
            if !r.missing.is_empty() {
                code = EXIT_MISSING;
            }
        }
    }
    code
}
