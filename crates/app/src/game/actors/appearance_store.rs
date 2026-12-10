//! Where the library of saved appearances lives (docs/tech/chara-import.md section 10). The logic is `xivsim_xivformats::library`; this file
//! only gives it a place to keep its texts:
//!
//! - native: one file per appearance, `<id>.appearance.json`, and `library.json` (the active appearance), in the folder `appearances` next to
//!   the interface settings (`%APPDATA%\xivsim\appearances`, `$XDG_CONFIG_HOME` or `~/.config/xivsim/appearances`). A file is written to a
//!   temporary name and renamed over the old one, so a crash never leaves a half-written appearance.
//! - web: the page's `localStorage` (keys `xivsim.appearance.<id>`, the list of ids in `xivsim.appearance.index`, the active one in
//!   `xivsim.appearance.meta`). Same texts as the files; a browser keeps about 5 MB per site, an appearance is about 1.5 KB.
//!
//! No Bevy here. The custom appearances are purely local (never sent to a session by this module).

#![allow(dead_code)]

use xivsim_xivformats::library::{valid_id, Library, LibraryError, Store};

/// The store of this platform.
#[cfg(not(target_arch = "wasm32"))]
pub type DefaultStore = DirStore;
#[cfg(target_arch = "wasm32")]
pub type DefaultStore = WebStore;

/// Opens the library of this platform's default place.
pub fn open_default() -> Result<Library<DefaultStore>, LibraryError> {
    Library::open(default_store())
}

#[cfg(not(target_arch = "wasm32"))]
pub fn default_store() -> DirStore {
    DirStore::new(default_dir())
}

#[cfg(target_arch = "wasm32")]
pub fn default_store() -> WebStore {
    WebStore
}

/// `<config folder>/xivsim/appearances`.
#[cfg(not(target_arch = "wasm32"))]
pub fn default_dir() -> std::path::PathBuf {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    base.join("xivsim").join("appearances")
}

#[cfg(not(target_arch = "wasm32"))]
const SUFFIX: &str = ".appearance.json";
#[cfg(not(target_arch = "wasm32"))]
const META_FILE: &str = "library.json";

/// A folder of appearance files.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug)]
pub struct DirStore {
    dir: std::path::PathBuf,
}

#[cfg(not(target_arch = "wasm32"))]
impl DirStore {
    pub fn new(dir: std::path::PathBuf) -> DirStore {
        DirStore { dir }
    }

    pub fn dir(&self) -> &std::path::Path {
        &self.dir
    }

    fn path(&self, id: &str) -> Result<std::path::PathBuf, String> {
        if !valid_id(id) {
            return Err(format!("{id:?} is not an appearance id"));
        }
        Ok(self.dir.join(format!("{id}{SUFFIX}")))
    }

    fn write_file(&self, path: &std::path::Path, text: &str) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("{}: {e}", path.display())
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Store for DirStore {
    fn ids(&self) -> Result<Vec<String>, String> {
        let rd = match std::fs::read_dir(&self.dir) {
            Ok(rd) => rd,
            // no folder yet: an empty library
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("{}: {e}", self.dir.display())),
        };
        let mut ids: Vec<String> = rd.filter_map(|e| e.ok()).filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(SUFFIX)).map(String::from)).collect();
        ids.sort();
        Ok(ids)
    }

    fn read(&self, id: &str) -> Result<Option<String>, String> {
        let p = self.path(id)?;
        match std::fs::read_to_string(&p) {
            Ok(t) => Ok(Some(t)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{}: {e}", p.display())),
        }
    }

    fn write(&mut self, id: &str, text: &str) -> Result<(), String> {
        let p = self.path(id)?;
        self.write_file(&p, text)
    }

    fn remove(&mut self, id: &str) -> Result<(), String> {
        let p = self.path(id)?;
        match std::fs::remove_file(&p) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("{}: {e}", p.display())),
        }
    }

    fn read_meta(&self) -> Result<Option<String>, String> {
        let p = self.dir.join(META_FILE);
        match std::fs::read_to_string(&p) {
            Ok(t) => Ok(Some(t)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{}: {e}", p.display())),
        }
    }

    fn write_meta(&mut self, text: &str) -> Result<(), String> {
        let p = self.dir.join(META_FILE);
        self.write_file(&p, text)
    }
}

/// The browser's `localStorage`.
#[cfg(target_arch = "wasm32")]
#[derive(Clone, Copy, Debug, Default)]
pub struct WebStore;

#[cfg(target_arch = "wasm32")]
const KEY: &str = "xivsim.appearance.";

#[cfg(target_arch = "wasm32")]
fn storage() -> Result<web_sys::Storage, String> {
    web_sys::window().and_then(|w| w.local_storage().ok().flatten()).ok_or_else(|| "no local storage in this browser".to_string())
}

#[cfg(target_arch = "wasm32")]
impl WebStore {
    fn index(&self) -> Result<Vec<String>, String> {
        let s = storage()?;
        let text = s.get_item(&format!("{KEY}index")).map_err(|e| format!("{e:?}"))?.unwrap_or_default();
        Ok(text.split('\n').filter(|x| !x.is_empty()).map(String::from).collect())
    }

    fn set_index(&self, ids: &[String]) -> Result<(), String> {
        storage()?.set_item(&format!("{KEY}index"), &ids.join("\n")).map_err(|e| format!("{e:?}"))
    }
}

#[cfg(target_arch = "wasm32")]
impl Store for WebStore {
    fn ids(&self) -> Result<Vec<String>, String> {
        self.index()
    }

    fn read(&self, id: &str) -> Result<Option<String>, String> {
        if !valid_id(id) {
            return Err(format!("{id:?} is not an appearance id"));
        }
        storage()?.get_item(&format!("{KEY}item.{id}")).map_err(|e| format!("{e:?}"))
    }

    fn write(&mut self, id: &str, text: &str) -> Result<(), String> {
        if !valid_id(id) {
            return Err(format!("{id:?} is not an appearance id"));
        }
        storage()?.set_item(&format!("{KEY}item.{id}"), text).map_err(|e| format!("{e:?}"))?;
        let mut ids = self.index()?;
        if !ids.iter().any(|i| i == id) {
            ids.push(id.to_string());
            self.set_index(&ids)?;
        }
        Ok(())
    }

    fn remove(&mut self, id: &str) -> Result<(), String> {
        if !valid_id(id) {
            return Err(format!("{id:?} is not an appearance id"));
        }
        storage()?.remove_item(&format!("{KEY}item.{id}")).map_err(|e| format!("{e:?}"))?;
        let ids: Vec<String> = self.index()?.into_iter().filter(|i| i != id).collect();
        self.set_index(&ids)
    }

    fn read_meta(&self) -> Result<Option<String>, String> {
        storage()?.get_item(&format!("{KEY}meta")).map_err(|e| format!("{e:?}"))
    }

    fn write_meta(&mut self, text: &str) -> Result<(), String> {
        storage()?.set_item(&format!("{KEY}meta"), text).map_err(|e| format!("{e:?}"))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use xivsim_xivformats::appearance::Appearance;

    fn temp(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("xivsim-appearance-test-{tag}-{}", std::process::id()))
    }

    #[test]
    fn the_folder_store_round_trips_and_refuses_paths() {
        let dir = temp("dir");
        let _ = std::fs::remove_dir_all(&dir);
        let mut lib = Library::open(DirStore::new(dir.clone())).unwrap();
        assert!(lib.is_empty(), "a missing folder is an empty library");
        let id = lib.create("Café ../x", Appearance::new("", 2, 3, 1)).unwrap();
        lib.set_active(Some(&id)).unwrap();
        let name = format!("{id}{SUFFIX}");
        assert!(dir.join(&name).is_file() && dir.join(META_FILE).is_file());
        // nothing but the two kinds of file, no temporary left
        let mut files: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        files.sort();
        let mut expected = vec![META_FILE.to_string(), name];
        expected.sort();
        assert_eq!(files, expected);
        // a stray file and a file of another kind are ignored
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        std::fs::write(dir.join("Bad Id.appearance.json"), "{}").unwrap();
        let lib2 = Library::open(DirStore::new(dir.clone())).unwrap();
        assert_eq!(lib2.len(), 1);
        assert_eq!(lib2.active().map(|a| a.customize.race), Some(2));
        // the store itself refuses what is not an id
        let mut s = DirStore::new(dir.clone());
        assert!(s.read("../outside").is_err());
        assert!(s.write("a/b", "x").is_err());
        assert!(s.remove("..").is_err());
        let mut lib3 = lib2;
        lib3.delete(&id).unwrap();
        assert!(!dir.join(format!("{id}{SUFFIX}")).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
