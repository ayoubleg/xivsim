//! The default players drawn by the assembler instead of the Meddle exports (docs/tech/chara-import.md section 21.8).
//!
//! On by default (`XIVSIM_PLAYERS=meddle` keeps the pack's exports, `party.toml` `player = "<folder>"`, the export under
//! `players/<folder>/`). Each role's look file, `players/<folder>.json` of the pack (the format of the player's appearance library,
//! `xivformats::appearance`, e.g. what `xivsim-cli replay looks` writes), is assembled like the local player's own character
//! (`Models::set_figure`, the seat's key from `SeatLooks`). Its game files are read from the pack's `game/` folders first, then from
//! the installed game when there is one (`chara::GameDir::pack_first`); `game/assembled.toml` (written by
//! `--collect-assembled-players`) lists what each look needs. Without a game folder, a role whose files the pack lacks, whose entry
//! the manifest lacks or whose figure cannot be built keeps its export (or the capsule when there is none), with one journal note.
//! Nothing is sent to the session.
//!
//! No key was added to `party.toml` for this: its schema refuses unknown keys, so an older program would reject the pack. The look
//! files and the manifest are ignored by an older program, which keeps drawing the export.

use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use xivsim_render::model::load::FileReader;
use xivsim_sim_core::Slot;
#[cfg(not(target_arch = "wasm32"))]
use xivsim_xivformats::appearance::Appearance;

#[cfg(not(target_arch = "wasm32"))]
use super::assembled_manifest::{self, Manifest};
use super::index::{self, GameIndex, ModelKey};
#[cfg(not(target_arch = "wasm32"))]
use super::{chara, local_look};
use super::{Models, FIGURE_OID_BASE};
use crate::game::skinshare::SeatLooks;
use crate::game::{Opts, Static};
#[cfg(not(target_arch = "wasm32"))]
use crate::ui::settings::UiSettings;

/// Environment variable of the switch: `assembled` (the default) or `meddle` (the pack's exports, the way before). On the web the
/// page's `?players=meddle` does the same.
#[cfg(not(target_arch = "wasm32"))]
pub const ENV: &str = "XIVSIM_PLAYERS";

/// Whether a value of [`ENV`] asks for the assembled players: everything but `meddle`.
pub fn wants_assembled(value: Option<&str>) -> bool {
    !value.is_some_and(|v| v.trim().eq_ignore_ascii_case("meddle"))
}

/// The value of the switch: the environment variable (native) or the page's `players` query (web).
fn switch_value() -> Option<String> {
    #[cfg(not(target_arch = "wasm32"))]
    return std::env::var(ENV).ok();
    #[cfg(target_arch = "wasm32")]
    {
        let a = crate::game::args::raw_args();
        a.iter().position(|x| x == "--players").and_then(|i| a.get(i + 1)).cloned()
    }
}

/// The pack file of a role's look: `players/<folder>.json`, the folder being the one `party.toml` names for the role.
pub fn look_path(folder: &str) -> String {
    format!("players/{folder}.json")
}

/// The figure key of a seat: after the 4000 the shared looks of `skinshare` use, below the local player's own.
pub fn oid_of(slot: Slot) -> u32 {
    FIGURE_OID_BASE + 4000 + Slot::ALL.iter().position(|s| *s == slot).unwrap_or(0) as u32
}

#[cfg(not(target_arch = "wasm32"))]
type One = (Slot, GameIndex, Arc<dyn FileReader>, Vec<String>);
/// The assembled figures, and the roles that keep their export with the reason (one note for them all).
#[cfg(not(target_arch = "wasm32"))]
type Built = Result<(Vec<One>, Vec<(Slot, String)>), String>;

/// Where a drive system stands: not started, waiting for the worker (or the page's fetch) with the time it started, done.
#[derive(Default)]
pub enum Load<T> {
    #[default]
    Start,
    /// the inbox, the start time, and what the figures are built from ([`party_key`])
    Wait(Arc<Mutex<Option<T>>>, f64, String),
    Done,
}

/// What the eight figures are built from: the pack layers they are read from, the roles' folders, the game folder and its overlay.
/// A fight that starts with the same key finds the figures of the one before ready ([`Models::take_warm`]); another key releases them.
pub fn party_key(roots: &[String], folders: &[(Slot, String)], game_dir: Option<&str>, overlay: Option<&str>) -> String {
    format!("{roots:?}|{folders:?}|{game_dir:?}|{overlay:?}")
}

/// The seats whose figure the fight before left ready, when everything the key names is unchanged and every role has one: they are
/// put on their seats at once, nothing is read or built. Otherwise the kept figures are released and `None` comes back.
fn adopt_warm(models: &mut Models, looks: &mut SeatLooks, key: &str, folders: &[(Slot, String)]) -> Option<usize> {
    let warm = models.warm_party(key);
    if !folders.is_empty() && warm.len() == folders.len() && folders.iter().all(|(s, _)| warm.contains(s)) {
        for slot in &warm {
            looks.set_party(*slot, Some(ModelKey::Npc(oid_of(*slot))));
        }
        return Some(warm.len());
    }
    models.forget_party();
    None
}

/// Starts the assembly of the eight looks on a worker thread, then mounts the results as figures and puts them on their seats.
#[cfg(not(target_arch = "wasm32"))]
pub fn drive(mut models: ResMut<Models>, mut looks: ResMut<SeatLooks>, mut load: Local<Load<Built>>, real: Res<Time<Real>>, settings: Res<UiSettings>, st: Option<Res<Static>>, opts: Res<Opts>) {
    match &*load {
        Load::Done => {}
        Load::Start => {
            if !wants_assembled(switch_value().as_deref()) {
                *load = Load::Done;
                return;
            }
            let Some(st) = st else { return };
            // the game folder is optional: a pack that holds the files (`game/assembled.toml`) is enough
            let dir = local_look::game_dir(&settings);
            let overlay = local_look::game_overlay(&settings);
            // the player files of a pack are not held in memory (`pack::is_logic_path`): read from the layers' roots on the worker
            let roots = super::reader::layer_roots(&opts.0.pack, st.pack.base_id.as_deref());
            let folders: Vec<(Slot, String)> = Slot::ALL.iter().filter_map(|s| index::player_of(&st.pack, *s).map(|f| (*s, f))).collect();
            let key = party_key(&roots, &folders, dir.as_deref(), overlay.as_deref());
            if let Some(n) = adopt_warm(&mut models, &mut looks, &key, &folders) {
                info!("XIVSIM_PARTY {n} assembled players kept ready from before this fight");
                *load = Load::Done;
                return;
            }
            let inbox: Arc<Mutex<Option<Built>>> = Arc::default();
            let out = inbox.clone();
            let spawned = std::thread::Builder::new().name("assembled-party".into()).spawn(move || {
                let manifest = read_manifest(&roots);
                let r = if packed_party(&roots, &folders, &manifest) {
                    // Same resolved indexes as the web renderer. No live appearance
                    // resolution or second mount of the game archives is needed.
                    build(roots, None, None, &folders, Vec::new(), &manifest)
                } else {
                    let texts = read_looks(&roots, &folders);
                    build(roots, dir.as_deref(), overlay.as_deref(), &folders, texts, &manifest)
                };
                *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
            });
            *load = match spawned {
                Ok(_) => {
                    looks.set_party_pending(true);
                    Load::Wait(inbox, real.elapsed_secs_f64(), key)
                }
                Err(e) => {
                    warn!("XIVSIM_PARTY thread: {e}");
                    Load::Done
                }
            };
        }
        Load::Wait(inbox, started, key) => {
            let Some(r) = inbox.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
            let secs = real.elapsed_secs_f64() - started;
            models.warm_key = Some(key.clone());
            match r {
                Ok((list, kept)) => {
                    let n = list.len();
                    if !kept.is_empty() {
                        let which: Vec<String> = kept.iter().map(|(s, why)| format!("{} ({why})", s.key())).collect();
                        info!("XIVSIM_PARTY {} role(s) keep their export, the pack lacks files for the assembled player and no game folder is given: {}", kept.len(), which.join(", "));
                    }
                    for (slot, index, reader, notes) in list {
                        for note in &notes {
                            info!("XIVSIM_PARTY {slot:?} note {note}");
                        }
                        let oid = oid_of(slot);
                        models.set_figure(oid, reader, index);
                        looks.set_party(slot, Some(ModelKey::Npc(oid)));
                    }
                    if n > 0 {
                        info!("XIVSIM_PARTY {n} assembled players mounted ({secs:.2} s of reading and assembling)");
                    }
                }
                Err(e) => warn!("XIVSIM_PARTY {e}: the exports are drawn"),
            }
            looks.set_party_pending(false);
            *load = Load::Done;
        }
    }
}

/// Full packs supply the ready-made manifest. Public packs keep the appearance JSONs.
/// A local worker can resolve them without sending installation files to the server.
#[cfg(target_arch = "wasm32")]
pub fn drive(mut models: ResMut<Models>, mut looks: ResMut<SeatLooks>, mut load: Local<Load<WebBuilt>>, real: Res<Time<Real>>, st: Option<Res<Static>>, opts: Res<Opts>) {
    match &*load {
        Load::Done => {}
        Load::Start => {
            if !wants_assembled(switch_value().as_deref()) {
                *load = Load::Done;
                return;
            }
            let Some(st) = st else { return };
            let roots = super::reader::layer_roots(&opts.0.pack, st.pack.base_id.as_deref());
            let folders: Vec<(Slot, String)> = Slot::ALL.iter().filter_map(|s| index::player_of(&st.pack, *s).map(|f| (*s, f))).collect();
            let key = party_key(&roots, &folders, None, None);
            if let Some(n) = adopt_warm(&mut models, &mut looks, &key, &folders) {
                info!("XIVSIM_PARTY {n} assembled players kept ready from before this fight");
                *load = Load::Done;
                return;
            }
            let inbox: Arc<Mutex<Option<WebBuilt>>> = Arc::default();
            let out = inbox.clone();
            let reader = Arc::new(super::reader::PackReader { roots });
            bevy::tasks::AsyncComputeTaskPool::get()
                .spawn(async move {
                    let r = web_build(reader.as_ref(), &folders).await;
                    *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
                })
                .detach();
            looks.set_party_pending(true);
            *load = Load::Wait(inbox, real.elapsed_secs_f64(), key);
        }
        Load::Wait(inbox, started, key) => {
            let Some(r) = inbox.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
            let secs = real.elapsed_secs_f64() - started;
            models.warm_key = Some(key.clone());
            match r {
                Ok((list, kept, reader)) => {
                    let n = list.len();
                    if !kept.is_empty() {
                        let which: Vec<String> = kept.iter().map(|(s, why)| format!("{} ({why})", s.key())).collect();
                        info!("XIVSIM_PARTY {} role(s) keep their export, the pack lacks the assembled player: {}", kept.len(), which.join(", "));
                    }
                    for (slot, index) in list {
                        let oid = oid_of(slot);
                        models.set_figure(oid, reader.clone(), index);
                        looks.set_party(slot, Some(ModelKey::Npc(oid)));
                    }
                    if n > 0 {
                        info!("XIVSIM_PARTY {n} assembled players mounted ({secs:.2} s to read the manifest)");
                    }
                }
                Err(e) => info!("XIVSIM_PARTY {e}: the exports are drawn"),
            }
            looks.set_party_pending(false);
            *load = Load::Done;
        }
    }
}

/// The figures to mount, the roles that keep their export with the reason, and the reader of the figures' files.
#[cfg(target_arch = "wasm32")]
type WebBuilt = Result<(Vec<(Slot, GameIndex)>, Vec<(Slot, String)>, Arc<dyn FileReader>), String>;

/// A reader that spells a game path the way the pack's `game/` folders do (lower case, forward slashes), as the archives do.
#[cfg(target_arch = "wasm32")]
struct LowerReader(Arc<super::reader::PackReader>);

#[cfg(target_arch = "wasm32")]
impl FileReader for LowerReader {
    fn read(&self, path: &str) -> bevy::tasks::BoxedFuture<'static, Result<Vec<u8>, String>> {
        self.0.read(&path.replace('\\', "/").trim_start_matches('/').to_ascii_lowercase())
    }
}

#[cfg(target_arch = "wasm32")]
async fn web_build(reader: &super::reader::PackReader, folders: &[(Slot, String)]) -> WebBuilt {
    use super::assembled_manifest;
    let manifest = match reader.read(assembled_manifest::PATH).await {
        Ok(bytes) => {
            let text = String::from_utf8(bytes).map_err(|e| format!("{}: {e}", assembled_manifest::PATH))?;
            assembled_manifest::Manifest::parse(&text)?
        }
        Err(_) => assembled_manifest::Manifest::default(),
    };
    let (mut out, mut kept) = (Vec::new(), Vec::new());
    for (slot, folder) in folders {
        let made = async {
            let resolved;
            let text = if let Some(entry) = manifest.players.get(folder) {
                &entry.index
            } else {
                let bytes = reader.read(&look_path(folder)).await?;
                resolved = crate::game::webio::party_index(&bytes).await?;
                &resolved
            };
            crate::game::skinshare::figure_index_with(text, oid_of(*slot), false)
        }.await;
        match made {
            Ok(ix) => out.push((*slot, ix)),
            Err(e) => kept.push((*slot, e)),
        }
    }
    let shared = Arc::new(super::reader::PackReader { roots: reader.roots.clone() });
    Ok((out, kept, Arc::new(LowerReader(shared))))
}

/// Only trust a self-contained XPK. Loose looks remain editable and missing
/// resources in legacy packs can still resolve against the installation.
#[cfg(not(target_arch = "wasm32"))]
fn packed_party(roots: &[String], folders: &[(Slot, String)], manifest: &Manifest) -> bool {
    use xivsim_pack::xpk;
    if roots.iter().any(|r| xpk::virtual_split(r).is_none()) {
        return false;
    }
    let Some((loc, _)) = roots.first().and_then(|r| xpk::virtual_split(r)) else { return false };
    let Ok(archive) = xpk::open_cached(loc) else { return false };
    !archive.meta.public && folders.iter().all(|(_, folder)| {
        manifest.players.get(folder).is_some_and(|entry| {
            !entry.files.is_empty() && entry.files.iter().all(|f| {
                archive.has(&format!("fight/game/{f}")) || archive.has(&format!("common/game/{f}"))
            })
        })
    })
}

/// The look file of each role, from the first pack layer that has it (fight pack first, then its base); a role without one is left out.
#[cfg(not(target_arch = "wasm32"))]
fn read_looks(roots: &[String], folders: &[(Slot, String)]) -> Vec<(Slot, String)> {
    let mut out = Vec::new();
    for (slot, folder) in folders {
        let path = look_path(folder);
        let found = roots.iter().find_map(|r| xivsim_pack::xpk::read_file(&format!("{r}/{path}")).ok());
        if let Some(t) = found.and_then(|b| String::from_utf8(b).ok()) {
            out.push((*slot, t));
        }
    }
    out
}

/// `game/assembled.toml` from the first pack layer that has it; an absent or unreadable one is an empty manifest (older pack).
#[cfg(not(target_arch = "wasm32"))]
fn read_manifest(roots: &[String]) -> Manifest {
    let text = roots.iter().find_map(|r| xivsim_pack::xpk::read_file(&format!("{r}/{}", assembled_manifest::PATH)).ok());
    text.and_then(|b| String::from_utf8(b).ok()).and_then(|t| Manifest::parse(&t).map_err(|e| warn!("XIVSIM_PARTY {e}")).ok()).unwrap_or_default()
}

/// Builds the figure of every role. For each role: its look file is assembled live (files from the pack's layers, then the game
/// folder when there is one); with no look file the pack's own description (`assembled.toml`) is used. A role that the pack
/// cannot complete (a file missing, no game folder to fill in, no description) keeps its export: it comes back in the second list.
#[cfg(not(target_arch = "wasm32"))]
fn build(roots: Vec<String>, game_dir: Option<&str>, overlay: Option<&str>, folders: &[(Slot, String)], texts: Vec<(Slot, String)>, manifest: &Manifest) -> Built {
    let dir = chara::GameDir::pack_first(roots, game_dir, overlay, manifest.present());
    let one = |slot: Slot, folder: &String| -> Result<One, (Slot, String)> {
        let text = texts.iter().find(|(s, _)| *s == slot).map(|(_, t)| t);
        // without the game folder the pack must hold every file of the look
        if !dir.has_game() {
            match manifest.missing(folder, |f| dir.has_game_file(f)) {
                None => return Err((slot, "no assembled.toml entry".into())),
                Some(m) if !m.is_empty() => return Err((slot, format!("{} file(s) missing", m.len()))),
                Some(_) => {}
            }
        }
        let made = match text.map(|t| Appearance::parse(t)) {
            Some(Ok(a)) => chara::load_appearance_in(dir.clone(), &a).map(|(index, reader, notes)| (index.root_text(), reader, notes)),
            Some(Err(e)) => Err(format!("look file not read ({e})")),
            None => match manifest.players.get(folder) {
                Some(e) => Ok((e.index.clone(), Arc::new(chara::GameDirReader(dir.clone())) as Arc<dyn FileReader>, Vec::new())),
                None => Err("no look file and no assembled.toml entry".into()),
            },
        };
        // the index describes the character under the local key: the figure of the seat has its own
        made.and_then(|(root, reader, notes)| crate::game::skinshare::figure_index_with(&root, oid_of(slot), false).map(|ix| (slot, ix, reader, notes))).map_err(|e| (slot, e))
    };
    // the eight looks resolve side by side (each is many small file reads); the results keep the seats' order
    let results: Vec<Result<One, (Slot, String)>> = std::thread::scope(|sc| {
        let hs: Vec<_> = folders.iter().map(|(slot, folder)| sc.spawn(|| one(*slot, folder))).collect();
        hs.into_iter().zip(folders).map(|(h, (slot, _))| h.join().unwrap_or_else(|_| Err((*slot, "assembly panicked".into())))).collect()
    });
    let (mut out, mut kept) = (Vec::new(), Vec::new());
    for r in results {
        match r {
            Ok(x) => out.push(x),
            Err(k) => kept.push(k),
        }
    }
    Ok((out, kept))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn only_the_word_meddle_switches_it_off() {
        assert!(wants_assembled(None));
        assert!(!wants_assembled(Some("meddle")));
        assert!(!wants_assembled(Some(" Meddle ")));
        assert!(wants_assembled(Some("")));
        assert!(wants_assembled(Some("assembled")));
    }

    /// A pack folder under the temp dir holding `game/<path>` for each path given (and nothing else).
    fn temp_pack(tag: &str, files: &[&str]) -> String {
        let root = std::env::temp_dir().join(format!("xivsim-assembled-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for f in files {
            let p = root.join("game").join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, f.as_bytes()).unwrap();
        }
        std::fs::create_dir_all(&root).unwrap();
        root.to_string_lossy().into_owned()
    }

    fn manifest_of(folder: &str, files: &[&str]) -> Manifest {
        let mut m = Manifest::default();
        let index = "[npc.\"4294967294\"]\nkind = \"human\"\nrace = \"c0101\"\n".to_string();
        m.players.insert(folder.into(), assembled_manifest::Entry { index, files: files.iter().map(|f| f.to_string()).collect(), present: vec!["a/only-found.mdl".into()] });
        m
    }

    #[test]
    fn a_file_is_taken_from_the_pack_layers_first_and_a_missing_one_is_not_found_without_the_game() {
        let fight = temp_pack("fight", &["a/shared.bin"]);
        let base = temp_pack("base", &["a/shared.bin", "a/base-only.bin"]);
        let dir = chara::GameDir::pack_first(vec![fight.clone(), base.clone()], None, None, ["a/only-found.mdl".to_string()].into());
        assert!(!dir.has_game());
        assert_eq!(dir.read_game("A\\Shared.bin").unwrap(), b"a/shared.bin", "game paths are lower-cased, either slash");
        assert!(dir.has_game_file("a/base-only.bin") && dir.read_game("a/base-only.bin").is_ok(), "the base layer answers after the fight layer");
        assert!(dir.read_game("a/nowhere.bin").is_err() && !dir.has_game_file("a/nowhere.bin"));
        assert!(dir.has_game_file("a/only-found.mdl") && dir.read_game("a/only-found.mdl").is_err(), "found by the resolver, never read");
        for r in [fight, base] {
            let _ = std::fs::remove_dir_all(r);
        }
    }

    #[test]
    fn without_a_game_folder_a_role_the_pack_cannot_complete_keeps_its_export() {
        let pack = temp_pack("kept", &["a/b.bin"]);
        let folders: Vec<(Slot, String)> = vec![(Slot::ALL[0], "mt".into()), (Slot::ALL[1], "ot".into()), (Slot::ALL[2], "h1".into())];
        // mt: complete; ot: a file missing; h1: no entry (an older pack)
        let mut m = manifest_of("mt", &["a/b.bin"]);
        m.players.insert("ot".into(), manifest_of("ot", &["a/b.bin", "a/gone.bin"]).players.remove("ot").unwrap());
        let (made, kept) = build(vec![pack.clone()], None, None, &folders, Vec::new(), &m).unwrap();
        assert_eq!(made.iter().map(|x| x.0).collect::<Vec<_>>(), vec![Slot::ALL[0]], "the complete pack gives the figure of its own description");
        assert_eq!(kept.iter().map(|x| x.0).collect::<Vec<_>>(), vec![Slot::ALL[1], Slot::ALL[2]]);
        assert!(kept[0].1.contains("1 file"), "{:?}", kept[0]);
        let _ = std::fs::remove_dir_all(pack);
    }

    #[test]
    fn the_look_file_sits_beside_the_export_folder() {
        assert_eq!(look_path("mt"), "players/mt.json");
    }

    #[test]
    fn every_seat_has_its_own_figure_key_clear_of_the_others() {
        let mut keys: Vec<u32> = Slot::ALL.iter().map(|s| oid_of(*s)).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), 8);
        assert!(keys.iter().all(|k| super::super::is_figure_oid(*k) && *k < chara::CHARA_OID));
        assert!(keys.iter().all(|k| *k >= FIGURE_OID_BASE + 4000), "the shared looks of skinshare use the first 4000");
    }
}
