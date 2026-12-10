//! Texts of the extractor in the languages of the sim (en, fr, de, ja): `crates/extract/locales/<lang>.ftl`, compiled
//! in. The current language is one for the process: the system's, unless `--lang` or the window's switch chose another
//! (the switch is remembered).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

use xivsim_pack::i18n::{LocaleSet, Localizer};
use xivsim_sim_core::{Text, TextArg};

/// Languages, in the order of the window's switch; the first one is the fallback.
pub const LANGS: [&str; 4] = ["en", "fr", "de", "ja"];
const FILES: [&str; 4] = [
    include_str!("../locales/en.ftl"),
    include_str!("../locales/fr.ftl"),
    include_str!("../locales/de.ftl"),
    include_str!("../locales/ja.ftl"),
];

static CURRENT: AtomicUsize = AtomicUsize::new(usize::MAX);

fn localizer() -> &'static Localizer {
    static L: OnceLock<Localizer> = OnceLock::new();
    L.get_or_init(|| {
        let mut set = LocaleSet::default();
        for (lang, text) in LANGS.iter().zip(FILES) {
            set.add(lang, format!("extract:locales/{lang}.ftl"), text);
        }
        Localizer::from_parts(&set, Default::default()).expect("crates/extract/locales/*.ftl parse (unit test)")
    })
}

/// Index in [`LANGS`] of a language tag such as `fr`, `fr_FR.UTF-8` or `ja-JP`.
fn index_of(tag: &str) -> Option<usize> {
    let primary = tag.trim().split(['-', '_', '.']).next()?.to_ascii_lowercase();
    LANGS.iter().position(|l| *l == primary)
}

fn saved_file() -> Option<std::path::PathBuf> {
    crate::locate::config_dir().map(|d| d.join("extract-lang.txt"))
}

fn default_index() -> usize {
    saved_file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| index_of(&t))
        .or_else(|| system_tags().iter().find_map(|t| index_of(t)))
        .unwrap_or(0)
}

/// Language tags of the system, preferred first. No system library beyond the C one: the macOS build links against
/// `libSystem` only (docs/tech/extract.md).
fn system_tags() -> Vec<String> {
    let env = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|n| std::env::var(n).ok()).filter(|s| !s.is_empty());
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(unused_mut))]
    let mut v: Vec<String> = env.collect();
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetUserDefaultLocaleName(name: *mut u16, len: i32) -> i32;
        }
        let mut name = [0u16; 85]; // LOCALE_NAME_MAX_LENGTH
        // SAFETY: the buffer has the length that is passed; the result is the number of units written, 0 on failure
        let n = unsafe { GetUserDefaultLocaleName(name.as_mut_ptr(), name.len() as i32) };
        if n > 1 {
            v.push(String::from_utf16_lossy(&name[..n as usize - 1]));
        }
    }
    // a program started from the Finder has no LANG: ask the preferences (`("fr-FR", "en-US")`)
    #[cfg(target_os = "macos")]
    if let Ok(o) = std::process::Command::new("defaults").args(["read", "-g", "AppleLanguages"]).output() {
        v.extend(String::from_utf8_lossy(&o.stdout).split(['"', ',', '(', ')', '\n']).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string));
    }
    v
}

/// The current language.
pub fn lang() -> &'static str {
    let mut i = CURRENT.load(Ordering::Relaxed);
    if i >= LANGS.len() {
        i = default_index();
        CURRENT.store(i, Ordering::Relaxed);
    }
    LANGS[i]
}

/// Chooses the language for this run; false when the tag names none of [`LANGS`].
pub fn set_lang(tag: &str) -> bool {
    match index_of(tag) {
        Some(i) => {
            CURRENT.store(i, Ordering::Relaxed);
            true
        }
        None => false,
    }
}

/// [`set_lang`], remembered for the next runs.
pub fn choose_lang(tag: &str) {
    if set_lang(tag) {
        if let Some(f) = saved_file() {
            if let Some(d) = f.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let _ = std::fs::write(f, tag);
        }
    }
}

/// Name of a language, written in that language.
pub fn lang_name(lang: &str) -> String {
    localizer().render(lang, &Text::key("lang-name"))
}

/// The message `key` in the current language.
pub fn t(key: &str) -> String {
    localizer().render(lang(), &Text::key(key))
}

/// The message `key` with its `{ $name }` arguments.
pub fn ta(key: &str, args: &[(&str, String)]) -> String {
    let args = args.iter().map(|(n, v)| (*n, TextArg::Raw(v.clone()))).collect();
    localizer().render(lang(), &Text::with(key, args))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use xivsim_pack::i18n::{message_ids, parse_ftl};

    #[test]
    fn every_language_has_the_same_keys() {
        let keys: Vec<BTreeSet<String>> = FILES.iter().map(|t| message_ids(&parse_ftl("t", t).unwrap()).into_iter().collect()).collect();
        for (lang, k) in LANGS.iter().zip(&keys) {
            assert_eq!(k, &keys[0], "{lang}");
        }
    }

    #[test]
    fn arguments_are_filled_in() {
        let m = localizer().render("fr", &Text::with("needs-value", vec![("option", TextArg::Raw("--game".into()))]));
        assert_eq!(m, "--game attend une valeur");
    }

    #[test]
    fn language_tags() {
        assert_eq!(index_of("fr_FR.UTF-8"), Some(1));
        assert_eq!(index_of("ja-JP"), Some(3));
        assert_eq!(index_of("zz"), None);
    }
}
