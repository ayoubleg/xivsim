//! The saved appearance files of the game's own folder (`FFXIV_CHARA_NN.dat`), listed for a future interface
//! (docs/tech/chara-import.md section 6). Read only; native only. Data only: no display text is produced here.

use std::path::{Path, PathBuf};

use xivsim_xivformats::chara_dat::CharaDat;

/// One appearance file found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CharaDatEntry {
    /// the `NN` of the file name
    pub number: u32,
    pub path: PathBuf,
    pub comment: String,
    /// 1 Hyur .. 8 Viera
    pub race: u8,
    /// 1 Midlander .. 16 Veena
    pub tribe: u8,
    /// 0 masculine, 1 feminine
    pub gender: u8,
}

/// Folder where the game keeps these files on this platform, when it can be found. Windows: the user's Documents folder (the
/// shell's own setting, which may be moved off the profile) then `My Games\FINAL FANTASY XIV - A Realm Reborn`. Other
/// platforms: `$HOME/Documents/<same>` (not verified on those platforms).
pub fn default_dir() -> Option<PathBuf> {
    const SUB: &str = "My Games/FINAL FANTASY XIV - A Realm Reborn";
    let docs = documents_dir()?;
    let p = docs.join(SUB);
    p.is_dir().then_some(p)
}

#[cfg(windows)]
fn documents_dir() -> Option<PathBuf> {
    use std::os::windows::process::CommandExt;
    // the shell folder setting, as the registry stores it (`%USERPROFILE%\Documents` unless the user moved it)
    let out = std::process::Command::new("reg")
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .args(["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders", "/v", "Personal"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let value = text.lines().find(|l| l.trim_start().starts_with("Personal"))?.split("REG_EXPAND_SZ").nth(1).or_else(|| text.lines().find(|l| l.trim_start().starts_with("Personal"))?.split("REG_SZ").nth(1))?.trim().to_string();
    let profile = std::env::var("USERPROFILE").unwrap_or_default();
    let expanded = value.replace("%USERPROFILE%", &profile);
    let p = PathBuf::from(expanded);
    if p.is_dir() {
        return Some(p);
    }
    let fallback = Path::new(&profile).join("Documents");
    fallback.is_dir().then_some(fallback)
}

#[cfg(not(windows))]
fn documents_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    let p = Path::new(&home).join("Documents");
    p.is_dir().then_some(p)
}

/// `FFXIV_CHARA_NN.dat` -> NN (copies such as `FFXIV_CHARA_01 - Copy.dat` are not the game's slots).
fn slot_number(name: &str) -> Option<u32> {
    let n = name.strip_prefix("FFXIV_CHARA_")?.strip_suffix(".dat").or_else(|| name.strip_prefix("FFXIV_CHARA_")?.strip_suffix(".DAT"))?;
    (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then(|| n.parse().ok()).flatten()
}

/// The readable appearance files of `dir`, by number. A file that does not parse is skipped.
pub fn list(dir: &Path) -> Vec<CharaDatEntry> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<CharaDatEntry> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let number = slot_number(e.file_name().to_str()?)?;
            let dat = CharaDat::parse(&std::fs::read(e.path()).ok()?).ok()?;
            let c = &dat.customize;
            Some(CharaDatEntry { number, path: e.path(), comment: dat.comment.clone(), race: c.race, tribe: c.tribe, gender: c.gender })
        })
        .collect();
    out.sort_by_key(|e| e.number);
    out
}

/// [`list`] of [`default_dir`].
pub fn list_default() -> Vec<CharaDatEntry> {
    default_dir().map(|d| list(&d)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_numbered_slots_count() {
        assert_eq!(slot_number("FFXIV_CHARA_01.dat"), Some(1));
        assert_eq!(slot_number("FFXIV_CHARA_12.dat"), Some(12));
        assert_eq!(slot_number("FFXIV_CHARA_01 - Copy.dat"), None);
        assert_eq!(slot_number("FFXIV_CHARA_.dat"), None);
        assert_eq!(slot_number("other.dat"), None);
    }

    #[test]
    fn lists_a_synthetic_folder_in_slot_order() {
        let dir = std::env::temp_dir().join(format!("xivsim-chara-dat-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mk = |race: u8| {
            let mut b = vec![0u8; xivsim_xivformats::chara_dat::SIZE];
            b[0..4].copy_from_slice(&xivsim_xivformats::chara_dat::SIGNATURE.to_le_bytes());
            b[0x10] = race;
            b[0x14] = 1;
            b[0x30..0x32].copy_from_slice(b"hi");
            b
        };
        std::fs::write(dir.join("FFXIV_CHARA_02.dat"), mk(3)).unwrap();
        std::fs::write(dir.join("FFXIV_CHARA_01.dat"), mk(2)).unwrap();
        std::fs::write(dir.join("FFXIV_CHARA_03.dat"), [1u8, 2, 3]).unwrap();
        std::fs::write(dir.join("FFXIV_CHARA_04 - Copy.dat"), mk(1)).unwrap();
        let l = list(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(l.iter().map(|e| (e.number, e.race, e.comment.as_str())).collect::<Vec<_>>(), vec![(1, 2, "hi"), (2, 3, "hi")]);
    }
}
