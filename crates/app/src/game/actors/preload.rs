//! Which NPC models a phase will draw, known at its start (docs/tech/perf-decor.md "Premières apparitions").
//!
//! A model is read, decoded and turned into assets in tasks, but until now it was only asked for when its NPC first appeared: the
//! turn into assets (textures, meshes, materials, skeleton) then landed in the middle of the fight, as one long frame. The pack
//! does not list the NPCs of a phase, but its scripts name them: `spawn_npc("thordan", ..)`, an array of names, a parameter. The
//! phase's files are read for the NPC keys of `ids.toml`, the same way the web build reads them for the actions it must load.

use std::collections::{BTreeMap, BTreeSet};

use xivsim_pack::Pack;
use xivsim_sim_core::NpcDef;

use super::index::{GameIndex, ModelKey};

/// The NPC keys of `ids.toml` that appear (as a whole word) in `texts`, sorted.
pub fn npc_keys_in<'a>(texts: impl IntoIterator<Item = &'a str>, npcs: &BTreeMap<String, NpcDef>) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for text in texts {
        for tok in text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|t| !t.is_empty()) {
            if npcs.contains_key(tok) {
                found.insert(tok.to_string());
            }
        }
    }
    found
}

/// The models the NPCs of phase `phase_id` need, in oid order, without the NPCs that have no character model (helpers, markers).
pub fn phase_models(pack: &Pack, index: &GameIndex, phase_id: &str) -> Vec<ModelKey> {
    let Some(phase) = pack.phase(phase_id) else { return Vec::new() };
    let prefix = format!("{}/", phase.dir.trim_end_matches('/'));
    let local = pack.files.iter().filter(|(p, _)| p.as_str().starts_with(&prefix)).map(|(_, f)| f.text());
    let shared = phase.scripts.iter().filter(|p| p.as_str().starts_with("mechanics/")).filter_map(|p| pack.files.get(p)).map(|f| f.text());
    let keys = npc_keys_in(local.chain(shared), &pack.ids.npcs);
    let oids: BTreeSet<u32> = keys.iter().filter_map(|k| pack.ids.npcs.get(k)).map(|n| n.oid).collect();
    oids.into_iter().map(ModelKey::Npc).filter(|k| index.spec(pack, k).is_ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn npc(oid: u32) -> NpcDef {
        NpcDef { oid, name_id: 0, name: Some("n".into()), hitbox: 1.0, height: 1.0, color: None, visible: true, targetable: true, enemy_list: false }
    }

    #[test]
    fn the_keys_of_a_script_are_found_as_whole_words() {
        let npcs = BTreeMap::from([("thordan".to_string(), npc(1)), ("comet".to_string(), npc(2)), ("tear".to_string(), npc(3))]);
        let script = r#"spawn_npc("thordan", center(), 0.0); let names = ["comet", "tears"]; // teardown"#;
        let found = npc_keys_in([script], &npcs);
        assert_eq!(found.into_iter().collect::<Vec<_>>(), vec!["comet".to_string(), "thordan".to_string()]);
    }

    /// The phases of the packs of the repository: every phase that spawns NPCs lists models, the ones the spawns name are among them,
    /// and an NPC without a character model is left out.
    #[test]
    fn the_models_of_the_real_phases_are_listed() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs");
        let pack = xivsim_pack::mount_dir(root.join("dsr")).expect("dsr mounts");
        let index = GameIndex::of(&pack).expect("index");
        let p2 = phase_models(&pack, &index, "p2");
        // Thordan and the knights of P2 have models; `helper` (kind none) does not
        let thordan = pack.ids.npcs.get("thordan").expect("thordan").oid;
        assert!(p2.contains(&ModelKey::Npc(thordan)), "{p2:?}");
        let helper = pack.ids.npcs.get("helper").map(|n| n.oid);
        if let Some(h) = helper {
            assert!(!p2.contains(&ModelKey::Npc(h)));
        }
        // sorted, no repeats
        let mut sorted = p2.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(p2, sorted);
        // another phase lists another set
        let p1 = phase_models(&pack, &index, "p1");
        assert!(!p1.is_empty() && p1 != p2);
    }
}
