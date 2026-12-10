//! `game/assembled.toml` of the common pack: the assembled default players (docs/tech/chara-import.md section 31).
//!
//! Written by `xivsim --collect-assembled-players` (`collect_assembled.rs`), read by the app on every platform (no GPU, no archives):
//! for each player folder, the look's resolved description (`index`, what the web build draws from, it has no archives to resolve
//! against), the game files the look needs (`files`, all of them in the pack's `game/` folders) and the game paths that were only
//! found to exist while resolving it (`present`, never read). An older pack has no such file: its players keep their exports.

#[cfg(not(target_arch = "wasm32"))]
use std::collections::BTreeSet;
use std::collections::BTreeMap;

/// Pack path of the manifest.
pub const PATH: &str = "game/assembled.toml";

/// One look.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    /// the resolved `[npc]` / `[race]` description (`chara::index_root`, as text)
    pub index: String,
    /// every game file the look reads (lower-case game paths)
    pub files: Vec<String>,
    /// game paths the resolver found to exist without reading them
    pub present: Vec<String>,
}

/// The manifest: player folder -> look.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Manifest {
    pub players: BTreeMap<String, Entry>,
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Manifest, String> {
        let root: toml::Table = toml::from_str(text).map_err(|e| format!("{PATH}: {e}"))?;
        let strs = |v: Option<&toml::Value>| -> Vec<String> { v.and_then(|v| v.as_array()).into_iter().flatten().filter_map(|s| s.as_str().map(String::from)).collect() };
        let mut players = BTreeMap::new();
        for (folder, v) in root.get("player").and_then(|p| p.as_table()).into_iter().flatten() {
            let Some(t) = v.as_table() else { continue };
            let index = t.get("index").and_then(|i| i.as_str()).ok_or_else(|| format!("{PATH}: player {folder} has no index"))?.to_string();
            players.insert(folder.clone(), Entry { index, files: strs(t.get("files")), present: strs(t.get("present")) });
        }
        Ok(Manifest { players })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn to_text(&self) -> String {
        let mut all = toml::Table::new();
        let mut players = toml::Table::new();
        for (folder, e) in &self.players {
            let arr = |v: &[String]| toml::Value::Array(v.iter().map(|s| toml::Value::String(s.clone())).collect());
            let mut t = toml::Table::new();
            t.insert("index".into(), toml::Value::String(e.index.clone()));
            t.insert("files".into(), arr(&e.files));
            t.insert("present".into(), arr(&e.present));
            players.insert(folder.clone(), toml::Value::Table(t));
        }
        all.insert("player".into(), toml::Value::Table(players));
        toml::to_string(&all).unwrap_or_default()
    }

    /// The paths asked about while resolving, across the looks.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn present(&self) -> BTreeSet<String> {
        self.players.values().flat_map(|e| e.present.iter().cloned()).collect()
    }

    /// The files of `folder` that `has` does not answer for: empty = the pack is complete for that look. `None` = no such look.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn missing(&self, folder: &str, has: impl Fn(&str) -> bool) -> Option<Vec<String>> {
        Some(self.players.get(folder)?.files.iter().filter(|f| !has(f)).cloned().collect())
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    fn sample() -> Manifest {
        let mut m = Manifest::default();
        m.players.insert("mt".into(), Entry { index: "[npc.\"1\"]\nkind = \"human\"\n".into(), files: vec!["a/b.mdl".into(), "a/c.tex".into()], present: vec!["a/d.mdl".into()] });
        m
    }

    #[test]
    fn the_manifest_round_trips() {
        let m = sample();
        assert_eq!(Manifest::parse(&m.to_text()).unwrap(), m);
    }

    #[test]
    fn a_missing_file_is_named_and_an_unknown_look_is_none() {
        let m = sample();
        assert_eq!(m.missing("mt", |f| f != "a/c.tex"), Some(vec!["a/c.tex".to_string()]));
        assert_eq!(m.missing("mt", |_| true), Some(vec![]));
        assert_eq!(m.missing("ot", |_| true), None);
    }

    #[test]
    fn a_pack_without_the_file_parses_as_nothing_to_read() {
        assert!(Manifest::parse("").unwrap().players.is_empty());
        assert!(Manifest::parse("[player.mt]\nfiles = []\n").is_err(), "a look without its description is refused");
    }
}
