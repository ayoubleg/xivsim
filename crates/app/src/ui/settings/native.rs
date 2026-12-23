//! Resolve the native configuration once. A shortcut can start in a different
//! working directory, so always use the running program's directory.
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::{read_settings, UiSettings};
use bevy::prelude::warn;

const NAME: &str = "settings.json";

struct Config {
    path: Option<PathBuf>,
    seed: Option<PathBuf>,
    legacy: Option<PathBuf>,
}

fn profile() -> Option<PathBuf> {
    let dir = |key| {
        std::env::var_os(key)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let base = if cfg!(windows) { dir("APPDATA") } else { None }
        .or_else(|| dir("XDG_CONFIG_HOME").filter(|p| p.is_absolute()))
        .or_else(|| dir("HOME").map(|p| p.join(".config")))?;
    Some(base.join("xivsim"))
}

// Use the same directory for the temporary file so that rename replaces
// atomically, even when the executable is on a removable drive.
fn scratch(path: &Path) -> io::Result<(PathBuf, File)> {
    let tmp = path.with_file_name(format!(".xivsim-settings.{}.tmp", std::process::id()));
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(&tmp)?;
    Ok((tmp, file))
}

// A shared Downloads folder might already contain another program's settings.json.
// Recognise a complete xivsim config or a hand-written subset of our settings.
fn compatible(path: &Path) -> bool {
    let Ok(meta) = path.symlink_metadata() else {
        return true;
    };
    if !meta.is_file() {
        return false;
    }
    let Ok(text) = fs::read_to_string(path) else {
        return false;
    };
    let Ok(serde_json::Value::Object(fields)) = serde_json::from_str(&text) else {
        return false;
    };
    let Ok(mut settings) = read_settings(&text) else {
        return false;
    };
    if fields.contains_key("gfx_v") && fields.contains_key("scale_v") {
        return true;
    }
    // The keys we do not know are kept in `extra`: they must not vouch for the file.
    settings.extra.clear();
    let Ok(serde_json::Value::Object(known)) = serde_json::to_value(settings) else {
        return false;
    };
    fields.keys().all(|key| known.contains_key(key))
}

fn writable(path: &Path) -> bool {
    if path.metadata().is_ok_and(|m| m.permissions().readonly()) {
        return false;
    }
    let Ok((tmp, file)) = scratch(path) else {
        return false;
    };
    drop(file);
    fs::remove_file(tmp).is_ok()
}

impl Config {
    fn choose(local: Option<PathBuf>, user: Option<PathBuf>, read_only: bool) -> Self {
        let local = local.filter(|path| compatible(path));
        let fallback = user.as_ref().map(|p| p.join(NAME));
        let legacy = user.map(|p| p.join("ui.json"));
        let (path, seed) = if local.as_deref().is_some_and(|p| read_only || writable(p)) {
            (local, fallback)
        } else {
            (fallback, local)
        };
        Self { path, seed, legacy }
    }

    fn read(&self, initialize: bool) -> UiSettings {
        let mut settings = UiSettings::default();
        for path in [&self.path, &self.seed, &self.legacy].into_iter().flatten() {
            match fs::read_to_string(path) {
                Ok(data) => match read_settings(&data) {
                    Ok(s) => {
                        settings = s;
                        break;
                    }
                    Err(e) => warn!("XIVSIM_UI invalid settings {}: {e}", path.display()),
                },
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => warn!("XIVSIM_UI reading {}: {e}", path.display()),
            }
        }
        let settings = settings.migrated();
        // Seed a new install before any command-line overrides or background muting.
        // Leave the original user file and any malformed local file untouched.
        if initialize
            && self
                .path
                .as_deref()
                .is_some_and(|p| p.try_exists().ok() == Some(false))
        {
            if let Ok(text) = serde_json::to_string(&settings) {
                self.write(&text);
            }
        }
        settings
    }

    fn write(&self, text: &str) {
        let Some(path) = self.path.as_deref() else {
            return;
        };
        if let Err(e) = replace(path, text) {
            warn!("XIVSIM_UI saving {}: {e}", path.display());
        }
    }
}

fn replace(path: &Path, text: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let (tmp, mut file) = scratch(path)?;
    let result = file.write_all(text.as_bytes());
    drop(file);
    let result = result.and_then(|_| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

fn config() -> &'static Config {
    static CONFIG: OnceLock<Config> = OnceLock::new();
    CONFIG.get_or_init(|| {
        // Test harnesses with a scratch profile must not access the real settings.
        if let Some(path) = std::env::var_os("XIVSIM_CONFIG_FILE").filter(|p| !p.is_empty()) {
            return Config {
                path: Some(path.into()),
                seed: None,
                legacy: None,
            };
        }
        let path = std::env::current_exe().ok().map(|p| p.with_file_name(NAME));
        Config::choose(path, profile(), read_only())
    })
}

fn read_only() -> bool {
    std::env::args_os().any(|a| a == "--no-ui-save" || a == "--ui-scale")
}

pub(super) fn load() -> UiSettings {
    config().read(!read_only())
}

pub(super) fn save(text: &str) {
    config().write(text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_file_migrates_once_and_wins_over_the_profile() {
        let dir = std::env::temp_dir().join(format!("xivsim-settings-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let profile = dir.join("profile");
        let local = dir.join(NAME);
        fs::create_dir(&profile).unwrap();
        let old = r#"{"lang":"fr","last_pack":"dsr","music_on":false,"game_dir":"D:/game","game_overlay":"E:/bench"}"#;
        fs::write(profile.join("ui.json"), old).unwrap();
        let choose = || Config::choose(Some(local.clone()), Some(profile.clone()), false);
        assert_eq!(choose().read(false).lang, "fr");
        assert!(!local.exists());
        let first = choose().read(true);
        assert_eq!(first.last_pack, "dsr");
        let saved = read_settings(&fs::read_to_string(&local).unwrap()).unwrap();
        assert_eq!(
            (saved.game_dir.as_str(), saved.game_overlay.as_str()),
            ("D:/game", "E:/bench")
        );
        assert!(!saved.music_on);
        choose().write(r#"{"lang":"ja","gfx_v":7}"#);
        assert_eq!(choose().read(true).lang, "ja");
        assert_eq!(fs::read_to_string(profile.join("ui.json")).unwrap(), old);
        assert!(!profile.join(NAME).exists());

        // A directory cannot be replaced with a file. It stands in for a read-only install, even as root.
        let blocked = Config::choose(Some(dir.clone()), Some(profile.clone()), false);
        assert_eq!(blocked.read(true).lang, "fr");
        blocked.write(r#"{"lang":"de"}"#);
        assert_eq!(blocked.read(true).lang, "de");
        assert_eq!(choose().read(true).lang, "ja");
        fs::write(&local, r#"{"another_app":true}"#).unwrap();
        let unrelated = choose();
        assert_eq!(unrelated.read(true).lang, "de");
        unrelated.write(r#"{"lang":"fr","gfx_v":7}"#);
        assert_eq!(
            fs::read_to_string(&local).unwrap(),
            r#"{"another_app":true}"#
        );
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    }
}
