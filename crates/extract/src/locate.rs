//! Finding the game installation: the folder the user gives, or the usual locations of each system.

use std::path::{Path, PathBuf};

use crate::sqpack::SqPack;

/// An installation of the game opened for reading.
pub struct Game {
    /// the `game` folder (holds `sqpack/` and `ffxivgame.ver`)
    pub root: PathBuf,
    /// content of `ffxivgame.ver` (`unknown` when the file is absent)
    pub version: String,
    pub sqpack: SqPack,
}

/// The `game` folder for a path the user gave: the install root, its `game` folder or its `sqpack` folder.
pub fn game_dir(given: &Path) -> Option<PathBuf> {
    let has = |p: &Path| p.join("sqpack").join("ffxiv").is_dir();
    if has(given) {
        return Some(given.to_path_buf());
    }
    if has(&given.join("game")) {
        return Some(given.join("game"));
    }
    if given.join("ffxiv").is_dir() && given.file_name().is_some_and(|n| n.eq_ignore_ascii_case("sqpack")) {
        return given.parent().map(Path::to_path_buf);
    }
    None
}

const SE: &str = "SquareEnix/FINAL FANTASY XIV - A Realm Reborn";
const STEAM: &str = "steamapps/common/FINAL FANTASY XIV Online";

/// Steam library folders named by `libraryfolders.vdf` of the Steam root `steam` (lines `"path"  "<folder>"`).
fn steam_libraries(steam: &Path) -> Vec<PathBuf> {
    let mut v = vec![steam.to_path_buf()];
    for f in ["steamapps/libraryfolders.vdf", "config/libraryfolders.vdf"] {
        let Ok(text) = std::fs::read_to_string(steam.join(f)) else { continue };
        for line in text.lines() {
            let mut q = line.split('"');
            if q.nth(1) == Some("path") {
                if let Some(p) = q.nth(1) {
                    v.push(PathBuf::from(p.replace("\\\\", "\\")));
                }
            }
        }
    }
    v
}

/// Places where the game usually is on this system, most likely first.
pub fn candidates() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    let mut steam_roots: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles(x86)", "ProgramFiles", "ProgramW6432"] {
            if let Some(p) = std::env::var_os(var).map(PathBuf::from) {
                v.push(p.join(SE));
                steam_roots.push(p.join("Steam"));
            }
        }
        // other drives: the same folder names at the root or under a games folder
        for d in 'C'..='Z' {
            for sub in ["", "Games/", "Jeux/", "Program Files (x86)/", "SteamLibrary/"] {
                v.push(PathBuf::from(format!("{d}:/{sub}{SE}")));
                v.push(PathBuf::from(format!("{d}:/{sub}FINAL FANTASY XIV - A Realm Reborn")));
            }
            steam_roots.push(PathBuf::from(format!("{d}:/SteamLibrary")));
        }
    } else if let Some(h) = &home {
        if cfg!(target_os = "macos") {
            let sup = h.join("Library/Application Support");
            // official client (a Wine bottle), XIV on Mac, Steam
            v.push(sup.join("FINAL FANTASY XIV ONLINE/Bottles/published_Final_Fantasy/drive_c/Program Files (x86)").join(SE));
            v.push(sup.join("XIV on Mac/ffxiv"));
            steam_roots.push(sup.join("Steam"));
        } else {
            // XIVLauncher.Core (native and Flatpak), Steam (Proton), Lutris' default prefix
            v.push(h.join(".xlcore/ffxiv"));
            v.push(h.join(".var/app/dev.goats.xivlauncher/.xlcore/ffxiv"));
            v.push(h.join("Games/final-fantasy-xiv-online/drive_c/Program Files (x86)").join(SE));
            for s in [".steam/steam", ".local/share/Steam", ".var/app/com.valvesoftware.Steam/.local/share/Steam"] {
                steam_roots.push(h.join(s));
            }
        }
    }
    for s in steam_roots {
        for lib in steam_libraries(&s) {
            v.push(lib.join(STEAM));
        }
    }
    v
}

/// A usual install folder of this system, quoted in the error about a wrong folder.
fn example() -> String {
    if cfg!(windows) {
        format!("C:/Program Files (x86)/{SE}")
    } else if cfg!(target_os = "macos") {
        "~/Library/Application Support/XIV on Mac/ffxiv".to_string()
    } else {
        "~/.xlcore/ffxiv".to_string()
    }
}

/// The user's configuration folder of xivsim.
pub fn config_dir() -> Option<PathBuf> {
    let var = |n: &str| std::env::var_os(n).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(windows) {
        var("APPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|h| h.join(".config")))
    };
    base.map(|b| b.join("xivsim"))
}

/// File that remembers the game folder that last worked (`<user config>/xivsim/extract-game.txt`).
fn saved_file() -> Option<PathBuf> {
    config_dir().map(|d| d.join("extract-game.txt"))
}

/// The game folder remembered from an earlier run, if it still holds the game.
pub fn saved_game() -> Option<PathBuf> {
    let text = std::fs::read_to_string(saved_file()?).ok()?;
    game_dir(Path::new(text.trim()))
}

/// Remembers `root` for the next run. Best effort: a read-only profile only means asking again.
pub fn save_game(root: &Path) {
    if let Some(f) = saved_file() {
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(f, root.to_string_lossy().as_bytes());
    }
}

/// The game folder found without being told: the remembered one, else the first usual location that holds the game.
pub fn find_game() -> Option<PathBuf> {
    saved_game().or_else(|| candidates().iter().find_map(|c| game_dir(c)))
}

impl Game {
    /// Opens the installation at `given`, else the one [`find_game`] finds.
    pub fn open(given: Option<&Path>) -> Result<Game, String> {
        let mut g = Game::open_plain(given)?;
        // the optional overlay (docs/tech/chara-import.md section 20.5): the folders of `XIVSIM_GAME_OVERLAY`, else the private
        // `chara_8.0` pack when it sits next to the other packs
        if let Some(o) = crate::overlay::Overlay::from_env_or_pack() {
            g.sqpack = g.sqpack.with_overlay(o?);
        }
        Ok(g)
    }

    /// The installation alone: no overlay, not the one of the environment nor the `chara_8.0` pack. What the extraction of game files
    /// into a pack must read.
    pub fn open_plain(given: Option<&Path>) -> Result<Game, String> {
        let root = match given {
            Some(g) => game_dir(g).ok_or_else(|| crate::i18n::ta("err-no-game-there", &[("path", g.display().to_string()), ("example", example())]))?,
            None => find_game().ok_or_else(|| crate::i18n::t("err-no-game"))?,
        };
        let version = std::fs::read_to_string(root.join("ffxivgame.ver")).map(|s| s.trim().to_string()).ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "unknown".into());
        let sqpack = SqPack::open(&root.join("sqpack"));
        Ok(Game { root, version, sqpack })
    }

    /// Opens the installation at `given` with `overlay` laid over it (the explicit form of the environment variable).
    pub fn open_with_overlay(given: Option<&Path>, overlay: &Path) -> Result<Game, String> {
        let mut g = Game::open(given)?;
        let root = g.root.join("sqpack");
        g.sqpack = SqPack::open(&root).with_overlay(crate::overlay::Overlay::open(overlay)?);
        Ok(g)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_dir_accepts_root_game_and_sqpack() {
        let t = std::env::temp_dir().join(format!("xivsim_extract_locate_{}", std::process::id()));
        let game = t.join("game");
        std::fs::create_dir_all(game.join("sqpack/ffxiv")).unwrap();
        assert_eq!(game_dir(&t), Some(game.clone()));
        assert_eq!(game_dir(&game), Some(game.clone()));
        assert_eq!(game_dir(&game.join("sqpack")), Some(game.clone()));
        assert_eq!(game_dir(&t.join("nope")), None);
        std::fs::remove_dir_all(&t).unwrap();
    }
}
