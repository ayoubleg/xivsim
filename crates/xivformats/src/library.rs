//! The local library of saved appearances: any number of named appearances and the one the player plays with (or none).
//!
//! Logic only, over a [`Store`] (a folder on native, the browser's `localStorage` on the web, memory in tests; the two real stores live
//! in the application). One appearance is one text value ([`crate::appearance::Appearance::to_text`]) under an id; a second small
//! text value ("meta") holds the active id. Both are versioned and keep the fields they do not know, like the appearance itself.
//!
//! - **Ids** are file-name safe (`a-z 0-9 - _`, at most 64 characters), made from the name and made unique with a numeric suffix. They
//!   never change, so renaming an appearance does not move its file. Whatever the player types in a name can therefore never reach a path.
//! - **Names** are free text (Unicode allowed) of 1 to [`MAX_NAME`] characters after trimming, without control characters, and **unique**
//!   ignoring case. [`Library::create`] and [`Library::duplicate`] make a name unique by adding a number; [`Library::rename`] and
//!   [`Library::save`] refuse a name another appearance already has.
//! - A file the library cannot read is skipped and listed in [`Library::skipped`]; it is never deleted or overwritten by the library.
//! - **Default**: nothing active ([`Library::active`] is `None`), which means the role's own default character is shown.

use serde_json::{Map, Value};

use crate::appearance::Appearance;

/// Longest name, in characters.
pub const MAX_NAME: usize = 64;
/// Longest id.
pub const MAX_ID: usize = 64;
/// Tag and version of the meta value.
pub const META_FORMAT: &str = "xivsim-appearance-library";
pub const META_VERSION: u32 = 1;

/// Where the texts live.
pub trait Store {
    /// Every id that has a value.
    fn ids(&self) -> Result<Vec<String>, String>;
    fn read(&self, id: &str) -> Result<Option<String>, String>;
    fn write(&mut self, id: &str, text: &str) -> Result<(), String>;
    /// Removing an id that has no value is not an error.
    fn remove(&mut self, id: &str) -> Result<(), String>;
    fn read_meta(&self) -> Result<Option<String>, String>;
    fn write_meta(&mut self, text: &str) -> Result<(), String>;
}

/// A store in memory (tests, and the base of a web store).
#[derive(Clone, Debug, Default)]
pub struct MemStore {
    pub items: std::collections::BTreeMap<String, String>,
    pub meta: Option<String>,
    /// when set, every write fails with this text (tests)
    pub fail_writes: Option<String>,
}

impl Store for MemStore {
    fn ids(&self) -> Result<Vec<String>, String> {
        Ok(self.items.keys().cloned().collect())
    }
    fn read(&self, id: &str) -> Result<Option<String>, String> {
        Ok(self.items.get(id).cloned())
    }
    fn write(&mut self, id: &str, text: &str) -> Result<(), String> {
        if let Some(e) = &self.fail_writes {
            return Err(e.clone());
        }
        self.items.insert(id.to_string(), text.to_string());
        Ok(())
    }
    fn remove(&mut self, id: &str) -> Result<(), String> {
        self.items.remove(id);
        Ok(())
    }
    fn read_meta(&self) -> Result<Option<String>, String> {
        Ok(self.meta.clone())
    }
    fn write_meta(&mut self, text: &str) -> Result<(), String> {
        if let Some(e) = &self.fail_writes {
            return Err(e.clone());
        }
        self.meta = Some(text.to_string());
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LibraryError {
    #[error("the name is empty")]
    NameEmpty,
    #[error("the name is longer than {MAX_NAME} characters")]
    NameTooLong,
    #[error("the name contains a control character")]
    NameInvalid,
    #[error("another appearance already has this name")]
    NameTaken,
    #[error("no appearance has this id")]
    NotFound,
    #[error("storage: {0}")]
    Store(String),
}

/// One line of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    pub id: String,
    pub name: String,
    pub race: u8,
    pub tribe: u8,
    pub gender: u8,
    pub active: bool,
}

/// Checks a name and returns it trimmed.
pub fn clean_name(name: &str) -> Result<String, LibraryError> {
    let n = name.trim();
    if n.is_empty() {
        return Err(LibraryError::NameEmpty);
    }
    if n.chars().any(char::is_control) {
        return Err(LibraryError::NameInvalid);
    }
    if n.chars().count() > MAX_NAME {
        return Err(LibraryError::NameTooLong);
    }
    Ok(n.to_string())
}

/// Whether `id` is an id the library makes (the stores refuse anything else, so an id can never be a path).
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_ID && id.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'))
}

/// The id a name suggests: lower-case ASCII letters and digits, other runs becoming one `-`; `appearance` when nothing is left. Names
/// the system reserves as file names get a prefix.
pub fn slug_of(name: &str) -> String {
    let mut s = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
    }
    let s = s.trim_matches('-');
    let mut s: String = s.chars().take(40).collect();
    s = s.trim_matches('-').to_string();
    if s.is_empty() {
        s = "appearance".into();
    }
    // names Windows reserves as devices (with or without an extension)
    let reserved = matches!(s.as_str(), "con" | "prn" | "aux" | "nul") || (s.len() == 4 && (s.starts_with("com") || s.starts_with("lpt")) && s.as_bytes()[3].is_ascii_digit());
    if reserved {
        s = format!("a-{s}");
    }
    s
}

struct Entry {
    id: String,
    appearance: Appearance,
}

/// The library over a store.
pub struct Library<S: Store> {
    store: S,
    entries: Vec<Entry>,
    active: Option<String>,
    meta_unknown: Map<String, Value>,
    meta_version: u32,
    /// ids whose text could not be read, with the reason (left untouched)
    pub skipped: Vec<(String, String)>,
}

impl<S: Store> Library<S> {
    /// Reads every appearance of the store. Only a failure to list the store is an error.
    pub fn open(store: S) -> Result<Library<S>, LibraryError> {
        let ids = store.ids().map_err(LibraryError::Store)?;
        let mut lib = Library { store, entries: Vec::new(), active: None, meta_unknown: Map::new(), meta_version: META_VERSION, skipped: Vec::new() };
        for id in ids {
            if !valid_id(&id) {
                continue;
            }
            match lib.store.read(&id) {
                Ok(Some(text)) => match Appearance::parse(&text) {
                    Ok(a) => lib.entries.push(Entry { id, appearance: a }),
                    Err(e) => lib.skipped.push((id, e.to_string())),
                },
                Ok(None) => {}
                Err(e) => lib.skipped.push((id, e)),
            }
        }
        lib.entries.sort_by(|a, b| a.appearance.name.to_lowercase().cmp(&b.appearance.name.to_lowercase()).then(a.id.cmp(&b.id)));
        // two files with the same name (made by hand): the listing keeps both, `create` etc. see the name as taken
        if let Ok(Some(text)) = lib.store.read_meta() {
            if let Ok(Value::Object(m)) = serde_json::from_str::<Value>(&text) {
                lib.active = m.get("active").and_then(Value::as_str).map(String::from);
                lib.meta_version = m.get("version").and_then(Value::as_u64).map(|v| v.clamp(1, u32::MAX as u64) as u32).unwrap_or(1);
                lib.meta_unknown = m.into_iter().filter(|(k, _)| !["format", "version", "active"].contains(&k.as_str())).collect();
            }
        }
        if lib.active.as_deref().is_some_and(|id| lib.index(id).is_none()) {
            lib.active = None;
        }
        Ok(lib)
    }

    /// The store (to read back what was written, in tests).
    pub fn store(&self) -> &S {
        &self.store
    }

    fn index(&self, id: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.id == id)
    }

    fn name_taken(&self, name: &str, except: Option<&str>) -> bool {
        let low = name.to_lowercase();
        self.entries.iter().any(|e| Some(e.id.as_str()) != except && e.appearance.name.to_lowercase() == low)
    }

    /// `base`, or `base 2`, `base 3`... : the first free name (the number is added inside the length limit).
    pub fn unique_name(&self, base: &str) -> Result<String, LibraryError> {
        let base = clean_name(base)?;
        if !self.name_taken(&base, None) {
            return Ok(base);
        }
        for n in 2.. {
            let suffix = format!(" {n}");
            let keep = MAX_NAME - suffix.chars().count();
            let cand: String = base.chars().take(keep).collect::<String>().trim_end().to_string() + &suffix;
            if !self.name_taken(&cand, None) {
                return Ok(cand);
            }
        }
        unreachable!()
    }

    fn fresh_id(&self, name: &str) -> String {
        let base = slug_of(name);
        if self.index(&base).is_none() && !self.skipped.iter().any(|(i, _)| *i == base) {
            return base;
        }
        for n in 2.. {
            let suffix = format!("-{n}");
            let cand = format!("{}{suffix}", &base[..base.len().min(MAX_ID - suffix.len())]);
            if self.index(&cand).is_none() && !self.skipped.iter().any(|(i, _)| *i == cand) {
                return cand;
            }
        }
        unreachable!()
    }

    fn sort(&mut self) {
        self.entries.sort_by(|a, b| a.appearance.name.to_lowercase().cmp(&b.appearance.name.to_lowercase()).then(a.id.cmp(&b.id)));
    }

    fn put(&mut self, id: &str, a: &Appearance) -> Result<(), LibraryError> {
        self.store.write(id, &a.to_text()).map_err(LibraryError::Store)
    }

    // ---- reading ----

    /// The appearances by name (case ignored).
    pub fn list(&self) -> Vec<Summary> {
        self.entries
            .iter()
            .map(|e| Summary {
                id: e.id.clone(),
                name: e.appearance.name.clone(),
                race: e.appearance.customize.race,
                tribe: e.appearance.customize.tribe,
                gender: e.appearance.customize.gender,
                active: self.active.as_deref() == Some(e.id.as_str()),
            })
            .collect()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The appearance with this id.
    pub fn get(&self, id: &str) -> Option<&Appearance> {
        self.index(id).map(|i| &self.entries[i].appearance)
    }

    /// The id of the appearance with this name (case ignored).
    pub fn find_by_name(&self, name: &str) -> Option<&str> {
        let low = name.trim().to_lowercase();
        self.entries.iter().find(|e| e.appearance.name.to_lowercase() == low).map(|e| e.id.as_str())
    }

    /// An id or a name (the id wins).
    pub fn resolve(&self, key: &str) -> Option<&str> {
        self.entries.iter().find(|e| e.id == key).map(|e| e.id.as_str()).or_else(|| self.find_by_name(key))
    }

    // ---- writing ----

    /// Adds an appearance under `name` (made unique by a number when taken) and returns its id. The stored name is `a.name` replaced by it.
    pub fn create(&mut self, name: &str, mut a: Appearance) -> Result<String, LibraryError> {
        a.name = self.unique_name(name)?;
        let id = self.fresh_id(&a.name);
        self.put(&id, &a)?;
        self.entries.push(Entry { id: id.clone(), appearance: a });
        self.sort();
        Ok(id)
    }

    /// Replaces the content of an appearance (its name comes from `a.name`, which must be free or its own).
    pub fn save(&mut self, id: &str, mut a: Appearance) -> Result<(), LibraryError> {
        let i = self.index(id).ok_or(LibraryError::NotFound)?;
        a.name = clean_name(&a.name)?;
        if self.name_taken(&a.name, Some(id)) {
            return Err(LibraryError::NameTaken);
        }
        self.put(id, &a)?;
        self.entries[i].appearance = a;
        self.sort();
        Ok(())
    }

    pub fn rename(&mut self, id: &str, name: &str) -> Result<(), LibraryError> {
        let mut a = self.get(id).ok_or(LibraryError::NotFound)?.clone();
        a.name = name.to_string();
        self.save(id, a)
    }

    /// A copy under `name` (or `<old name> copy` when none is given), made unique; returns the new id.
    pub fn duplicate(&mut self, id: &str, name: Option<&str>) -> Result<String, LibraryError> {
        let a = self.get(id).ok_or(LibraryError::NotFound)?.clone();
        let wanted = name.map(String::from).unwrap_or_else(|| format!("{} copy", a.name));
        self.create(&wanted, a)
    }

    /// Deletes an appearance; when it was the active one, nothing is active afterwards.
    pub fn delete(&mut self, id: &str) -> Result<(), LibraryError> {
        let i = self.index(id).ok_or(LibraryError::NotFound)?;
        self.store.remove(id).map_err(LibraryError::Store)?;
        self.entries.remove(i);
        if self.active.as_deref() == Some(id) {
            self.set_active(None)?;
        }
        Ok(())
    }

    // ---- the active appearance ----

    pub fn active_id(&self) -> Option<&str> {
        self.active.as_deref()
    }

    /// The appearance the player plays with; `None` = no custom appearance, the role's default character is shown.
    pub fn active(&self) -> Option<&Appearance> {
        self.active.as_deref().and_then(|id| self.get(id))
    }

    /// Designates the active appearance (`None` = no custom appearance).
    pub fn set_active(&mut self, id: Option<&str>) -> Result<(), LibraryError> {
        if let Some(id) = id {
            self.index(id).ok_or(LibraryError::NotFound)?;
        }
        let mut m = self.meta_unknown.clone();
        m.insert("format".into(), Value::String(META_FORMAT.into()));
        m.insert("version".into(), Value::from(self.meta_version.max(META_VERSION)));
        m.insert("active".into(), id.map(|i| Value::String(i.into())).unwrap_or(Value::Null));
        let text = serde_json::to_string_pretty(&Value::Object(m)).unwrap_or_default() + "\n";
        self.store.write_meta(&text).map_err(LibraryError::Store)?;
        self.active = id.map(String::from);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib() -> Library<MemStore> {
        Library::open(MemStore::default()).unwrap()
    }

    fn a(race: u8) -> Appearance {
        Appearance::new("", race, 1, 0)
    }

    #[test]
    fn a_whole_session_survives_a_reopen() {
        let mut l = lib();
        assert!(l.is_empty() && l.active().is_none());
        let x = l.create("Warrior", a(1)).unwrap();
        let y = l.create("Miqo main", a(4)).unwrap();
        l.rename(&x, "Tank").unwrap();
        let z = l.duplicate(&y, None).unwrap();
        l.set_active(Some(&z)).unwrap();
        let mut edited = l.get(&x).unwrap().clone();
        edited.customize.hair = 77;
        l.save(&x, edited).unwrap();
        assert_eq!(l.list().iter().map(|s| (s.name.as_str(), s.active)).collect::<Vec<_>>(), vec![("Miqo main", false), ("Miqo main copy", true), ("Tank", false)]);

        let store = l.store().clone();
        let l2 = Library::open(store).unwrap();
        assert_eq!(l2.list(), l.list());
        assert_eq!(l2.get(&x).unwrap().customize.hair, 77);
        assert_eq!(l2.active().unwrap().name, "Miqo main copy");
        assert!(l2.skipped.is_empty());

        let mut l3 = l2;
        l3.delete(&z).unwrap();
        assert!(l3.active().is_none() && l3.active_id().is_none());
        let l4 = Library::open(l3.store().clone()).unwrap();
        assert!(l4.active().is_none());
        assert_eq!(l4.len(), 2);
        let mut l5 = l4;
        assert_eq!(l5.delete("nothing-here"), Err(LibraryError::NotFound));
        assert_eq!(l5.set_active(Some("nothing-here")), Err(LibraryError::NotFound));
    }

    #[test]
    fn duplicate_names_are_made_unique_or_refused() {
        let mut l = lib();
        let x = l.create("Hero", a(1)).unwrap();
        let y = l.create("hero", a(2)).unwrap();
        let z = l.create("  HERO ", a(3)).unwrap();
        let names: Vec<_> = l.list().into_iter().map(|s| s.name).collect();
        assert_eq!(names, vec!["Hero", "hero 2", "HERO 3"]);
        assert_ne!(x, y);
        assert_ne!(y, z);
        // rename and save refuse a taken name, but accept the appearance's own name in another case
        assert_eq!(l.rename(&y, "HERO"), Err(LibraryError::NameTaken));
        l.rename(&x, "HERO ").unwrap();
        assert_eq!(l.get(&x).unwrap().name, "HERO");
        assert_eq!(l.duplicate(&x, Some("hero 2")).map(|id| l.get(&id).unwrap().name.clone()), Ok("hero 2 2".to_string()));
        // the long-name case keeps the limit
        let long = "x".repeat(MAX_NAME);
        let p = l.create(&long, a(1)).unwrap();
        let q = l.create(&long, a(1)).unwrap();
        assert_eq!(l.get(&p).unwrap().name.chars().count(), MAX_NAME);
        assert_eq!(l.get(&q).unwrap().name.chars().count(), MAX_NAME);
        assert_ne!(l.get(&p).unwrap().name, l.get(&q).unwrap().name);
    }

    #[test]
    fn forbidden_names_and_hostile_ids() {
        let mut l = lib();
        assert_eq!(l.create("", a(1)), Err(LibraryError::NameEmpty));
        assert_eq!(l.create("   \t ", a(1)), Err(LibraryError::NameEmpty));
        assert_eq!(l.create("a\nb", a(1)), Err(LibraryError::NameInvalid));
        assert_eq!(l.create("a\u{0}b", a(1)), Err(LibraryError::NameInvalid));
        assert_eq!(l.create(&"y".repeat(MAX_NAME + 1), a(1)), Err(LibraryError::NameTooLong));
        // punctuation, path characters and Unicode are fine in a name: the file name comes from the id, never from the name
        for hostile in ["../../etc/passwd", "C:\\Windows\\x", "con", "NUL", "COM1", "a/b:c*d?e\"f<g>h|i", "日本語の名前", "...", "  ", "."] {
            if hostile.trim().is_empty() {
                continue;
            }
            let id = l.create(hostile, a(1)).unwrap();
            assert!(valid_id(&id), "{hostile:?} -> {id:?}");
            assert!(!id.contains('.') && !id.contains('/') && !id.contains('\\'), "{id}");
            assert!(!["con", "nul", "com1", "prn", "aux"].contains(&id.as_str()), "{id}");
            assert_eq!(l.get(&id).unwrap().name, hostile.trim());
        }
        assert_eq!(l.list().len(), 9);
        // ids of the same slug are told apart
        let ids: std::collections::BTreeSet<_> = l.list().into_iter().map(|s| s.id).collect();
        assert_eq!(ids.len(), 9);
        // a store never sees an id it did not make
        assert!(!valid_id("../x") && !valid_id("A") && !valid_id("") && !valid_id("a b") && !valid_id(&"a".repeat(MAX_ID + 1)));
    }

    #[test]
    fn unreadable_files_are_skipped_and_left_alone() {
        let mut store = MemStore::default();
        store.items.insert("broken".into(), "{ not json".into());
        store.items.insert("other-format".into(), r#"{"format":"x"}"#.into());
        store.items.insert("Bad Id".into(), "{}".into());
        store.items.insert("good".into(), a(2).to_text());
        store.meta = Some(r#"{"format":"xivsim-appearance-library","version":3,"active":"gone","future":[1]}"#.into());
        let mut l = Library::open(store).unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(l.skipped.len(), 2);
        // the active id points at nothing: no active appearance
        assert!(l.active().is_none());
        // a new appearance does not take the id of a skipped file
        let id = l.create("broken", a(1)).unwrap();
        assert_eq!(id, "broken-2");
        assert_eq!(l.store().items["broken"], "{ not json");
        // the meta keeps what a newer program put in it
        l.set_active(Some("good")).unwrap();
        let meta: Value = serde_json::from_str(l.store().meta.as_ref().unwrap()).unwrap();
        assert_eq!(meta["future"][0], 1);
        assert_eq!(meta["version"], 3);
        assert_eq!(meta["active"], "good");
    }

    #[test]
    fn a_failing_store_leaves_the_library_unchanged() {
        let mut l = lib();
        let id = l.create("one", a(1)).unwrap();
        l.set_active(Some(&id)).unwrap();
        // not a Store method: poke the test store through a rebuilt library
        let mut store = l.store().clone();
        store.fail_writes = Some("disk full".into());
        let mut l = Library::open(store).unwrap();
        assert_eq!(l.create("two", a(1)), Err(LibraryError::Store("disk full".into())));
        assert_eq!(l.rename(&id, "uno"), Err(LibraryError::Store("disk full".into())));
        assert_eq!(l.set_active(None), Err(LibraryError::Store("disk full".into())));
        assert_eq!(l.len(), 1);
        assert_eq!(l.get(&id).unwrap().name, "one");
        assert_eq!(l.active_id(), Some(id.as_str()));
    }

    #[test]
    fn resolve_takes_an_id_or_a_name() {
        let mut l = lib();
        let id = l.create("My Hero!", a(1)).unwrap();
        assert_eq!(id, "my-hero");
        assert_eq!(l.resolve("my-hero"), Some("my-hero"));
        assert_eq!(l.resolve("my hero!"), Some("my-hero"));
        assert_eq!(l.resolve("nobody"), None);
    }
}
