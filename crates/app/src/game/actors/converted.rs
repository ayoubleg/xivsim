//! Converted skins (the output of `tools/skinfit`) drawn as player models: the local player's own, chosen in the library or on the command
//! line, and the ones other players share through the session (docs/tech/skin-share.md sections 11.5, 11.7 and 15).
//!
//! A skin is a folder of files relative to its root (a glb, textures, the manifest `<Name>_blob.json`, the index snippet). Here it becomes a
//! `[player."skin-<n>"]` of the pack's index, read through [`SkinReader`]: the paths of its own folder (`players/skin-<n>/...`) come from the
//! skin's files (a folder on disk, or the cache of files received), every other path (the race's skeleton and clips, the attach tables) from
//! the pack, exactly as for the players of the pack. The table of the player is the snippet reduced to known keys and game paths
//! (`skinshare::skinload::player_table_of`); nothing the skin says can name a file outside its own folder or the game's `chara/` tree.
//!
//! The figure is built on the first request of its model (the pack is known then), never before the files were all checked.

// the page only receives and draws the skins of others: choosing a local skin is native
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]

use std::sync::Arc;

use bevy::tasks::BoxedFuture;
use xivsim_pack::Pack;
use xivsim_render::model::load::FileReader;
use xivsim_skinshare::FileSource;

use super::index::{GameIndex, ModelKey};
use super::{LocalFigure, Models};

/// The key of the local player's own converted skin.
pub const LOCAL_KEY: &str = "skin-local";

/// Keys of converted skins (the local one, `skin-local`, and the shared ones, `skin-<n>`).
pub fn is_skin_key(k: &ModelKey) -> bool {
    matches!(k, ModelKey::Player(n) if n.starts_with("skin-"))
}

/// `job` when it is a ClassJob abbreviation the program knows.
pub fn known_class(job: Option<&str>) -> Option<String> {
    job.filter(|j| crate::ui::icons::classjob_id(j).is_some()).map(String::from)
}

/// The class a skin is shown with: the player's choice, else the `job` of its (reduced) snippet table.
pub fn class_of_table(table: &toml::Table, chosen: Option<&str>) -> Option<String> {
    known_class(chosen).or_else(|| known_class(table.get("job").and_then(|v| v.as_str())))
}

/// The files of a skin, by path relative to its root.
pub type SkinFiles = Arc<dyn FileSource + Send + Sync>;

/// What is known of a skin before its model is requested.
pub struct SkinPending {
    pub files: SkinFiles,
    /// the reduced `[player]` table of its snippet
    pub table: toml::Table,
}

/// The local player's converted skin: where its files are (to announce them) and its key.
#[derive(Clone, Debug)]
pub struct LocalSkin {
    pub dir: std::path::PathBuf,
    pub key: String,
    /// the class the seat is shown with (a ClassJob abbreviation): the player's own choice, else the `job` of the skin's snippet
    pub job: Option<String>,
}

/// Reads a skin's own folder from its files and everything else from the pack.
pub struct SkinReader {
    prefix: String,
    files: SkinFiles,
    base: Arc<dyn FileReader>,
}

impl FileReader for SkinReader {
    fn read(&self, path: &str) -> BoxedFuture<'static, Result<Vec<u8>, String>> {
        match path.strip_prefix(&self.prefix) {
            Some(rel) => {
                let r = self.files.read(rel).ok_or_else(|| format!("{path}: not in the skin"));
                Box::pin(async move { r })
            }
            None => self.base.read(path),
        }
    }
}

/// The pack's index with the skin as one more player. `Err` = the skin cannot be drawn (the role's character shows instead).
fn skin_index(pack: &Pack, name: &str, table: &toml::Table) -> Result<GameIndex, String> {
    let text = pack.file("game/index.toml").ok_or("the pack has no game/index.toml")?;
    let mut root: toml::Table = toml::from_str(text.text()).map_err(|e| format!("game/index.toml: {e}"))?;
    let mut t = table.clone();
    t.insert("folder".into(), toml::Value::String(format!("players/{name}")));
    let stem = t.get("source").and_then(|v| v.as_str()).unwrap_or("skin").to_string();
    // the loader takes the text after the first `_` of the source as the stem of the export's files
    t.insert("source".into(), toml::Value::String(format!("x_{stem}")));
    let players = root.entry("player").or_insert_with(|| toml::Value::Table(toml::Table::new()));
    players.as_table_mut().ok_or("[player] is not a table")?.insert(name.to_string(), toml::Value::Table(t));
    let index = GameIndex::from_root(root);
    let race = table.get("race").and_then(|v| v.as_str()).unwrap_or("?");
    if index.race_anim(race).is_none() {
        return Err(format!("the pack has no animation data for race {race}"));
    }
    Ok(index)
}

impl Models {
    /// Registers a skin under `key` (`skin-...`): its model is built on its first request. A key that was registered is replaced.
    pub fn set_skin(&mut self, key: &str, files: SkinFiles, table: toml::Table) {
        self.skins.remove(key);
        self.states.remove(&ModelKey::Player(key.to_string()));
        self.skin_pending.insert(key.to_string(), SkinPending { files, table });
    }

    /// The local player's own skin: registered under [`LOCAL_KEY`] and remembered with its folder (the sender announces it from there).
    /// `class` = the class the player chose for it (`None`: the snippet's own); the combat and the creator's preview mount a skin here.
    pub fn set_local_skin(&mut self, dir: std::path::PathBuf, files: SkinFiles, table: toml::Table, class: Option<String>) {
        let job = class_of_table(&table, class.as_deref());
        self.set_skin(LOCAL_KEY, files, table);
        self.local_skin = Some(LocalSkin { dir, key: LOCAL_KEY.to_string(), job });
    }

    /// A skin no seat shows any more: its model and files go.
    pub fn drop_skin(&mut self, key: &str) {
        self.skins.remove(key);
        self.skin_pending.remove(key);
        self.states.remove(&ModelKey::Player(key.to_string()));
    }

    /// The key of the local player's skin, while it is usable.
    pub fn local_skin_key(&self) -> Option<ModelKey> {
        let k = ModelKey::Player(self.local_skin.as_ref()?.key.clone());
        (!self.failed(&k)).then_some(k)
    }

    /// The own reader and index of the figure a key stands for: a player's assembled look (an oid of `FIGURE_OID_BASE` up, or the local
    /// one) or a converted skin.
    pub(super) fn figure_of_key(&self, key: &ModelKey) -> Option<&LocalFigure> {
        match key {
            ModelKey::Player(n) => self.skins.get(n),
            k => k.npc_oid().and_then(|o| self.figure(o)),
        }
    }

    /// Builds the reader and the index of a registered skin the first time its model is asked for.
    pub(super) fn prepare_skin(&mut self, pack: &Pack, key: &ModelKey) {
        let ModelKey::Player(name) = key else { return };
        let Some(p) = self.skin_pending.get(name) else { return };
        let Some(base) = self.reader.clone() else { return };
        let index = skin_index(pack, name, &p.table);
        if let Err(e) = &index {
            bevy::log::warn!("XIVSIM_SKIN the skin {name} cannot be drawn: {e}");
        }
        let reader: Arc<dyn FileReader> = Arc::new(SkinReader { prefix: format!("players/{name}/"), files: p.files.clone(), base });
        self.skin_pending.remove(name);
        self.skins.insert(name.clone(), LocalFigure { reader, index: Some(index) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    struct Files(BTreeMap<String, Vec<u8>>);
    impl FileSource for Files {
        fn read(&self, path: &str) -> Option<Vec<u8>> {
            self.0.get(path).cloned()
        }
    }
    struct Base;
    impl FileReader for Base {
        fn read(&self, path: &str) -> BoxedFuture<'static, Result<Vec<u8>, String>> {
            let r = Ok(format!("pack:{path}").into_bytes());
            Box::pin(async move { r })
        }
    }

    #[test]
    fn the_skin_reads_its_own_folder_and_the_pack_the_rest() {
        let files: SkinFiles = Arc::new(Files(BTreeMap::from([("A.glb".to_string(), b"glb".to_vec())])));
        let r = SkinReader { prefix: "players/skin-1/".into(), files, base: Arc::new(Base) };
        assert_eq!(bevy::tasks::block_on(r.read("players/skin-1/A.glb")).unwrap(), b"glb");
        assert!(bevy::tasks::block_on(r.read("players/skin-1/B.glb")).is_err(), "not in the skin, and not the pack's either");
        assert!(bevy::tasks::block_on(r.read("players/skin-1/../skin-2/A.glb")).is_err(), "no way out of the skin's folder");
        assert_eq!(bevy::tasks::block_on(r.read("chara/human/c0101/skeleton/base/b0001/skl_c0101b0001.sklb")).unwrap(), b"pack:chara/human/c0101/skeleton/base/b0001/skl_c0101b0001.sklb");
    }

    #[test]
    fn only_the_skin_keys_are_skins() {
        assert!(is_skin_key(&ModelKey::Player("skin-local".into())) && is_skin_key(&ModelKey::Player("skin-7".into())));
        assert!(!is_skin_key(&ModelKey::Player("r1".into())) && !is_skin_key(&ModelKey::Npc(3)));
    }
}
