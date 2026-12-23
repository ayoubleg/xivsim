//! The local player's own character in a fight (docs/tech/chara-import.md section 11): the active appearance of the player's
//! library, drawn on the seat the player sits on, for the player's own screen only. Nothing of it is sent to the session (the
//! other players see the pack's character of the role): `Models::local` is the hook a later step reads to share it.
//!
//! The appearance is read at the start of a fight on a worker thread (files of the game folder: tens of milliseconds to some
//! seconds), then mounted on [`Models`]; until then the seat shows the pack's character, which the own character replaces
//! when it is ready (`attach_models` keeps the old one until the new one is read). No active appearance, no game folder, or a
//! game folder that cannot be read: nothing changes.

use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use xivsim_render::model::load::FileReader;

use super::index::GameIndex;
use super::{appearance_store, chara, Models};
use crate::ui::settings::UiSettings;

/// What the worker brings back: nothing to draw (no active appearance), the figure the fight before left ready (same key), or the
/// character's index and reader with the key it was built from.
type Built = Result<Outcome, String>;

pub enum Outcome {
    None,
    Kept,
    Made(GameIndex, Arc<dyn FileReader>, Vec<String>, String),
}

/// What the local figure is built from: the active appearance (all its fields), the game folder and its overlay. A fight that starts
/// with the same key finds the figure of the one before ready ([`Models::take_warm`]); another key releases it.
pub fn look_key(a: &xivsim_xivformats::appearance::Appearance, game_dir: &str, overlay: Option<&str>) -> String {
    format!("{a:?}|{game_dir}|{overlay:?}")
}

/// The game folder of this run, by the one order of `gamedir_source::folders`: `--game-dir`, then `XIVSIM_GAME_DIR`, then the
/// one the creator remembered, then the detection of the usual install places.
pub fn game_dir(s: &UiSettings) -> Option<String> {
    super::super::gamedir_source::folders(&crate::game::args::raw_args(), &s.game_dir, &s.game_overlay).0.map(|c| c.path)
}

/// The optional benchmark folder laid over the game folder, same order (`--game-overlay`, `XIVSIM_GAME_OVERLAY`, the creator's
/// setting; no detection); `None` when none is given.
pub fn game_overlay(s: &UiSettings) -> Option<String> {
    super::super::gamedir_source::folders(&crate::game::args::raw_args(), &s.game_dir, &s.game_overlay).1.map(|c| c.path)
}

/// Progress of the load in a fight (a new one for every fight: the system is built again with it).
#[derive(Default)]
pub enum Load {
    #[default]
    Start,
    Wait(Arc<Mutex<Option<Built>>>, f64),
    /// the active appearance is a converted skin (docs/tech/skin-share.md section 15): its folder is checked, not assembled
    WaitSkin(SkinInbox, f64),
    Done,
}

type SkinInbox = Arc<Mutex<Option<Result<(std::path::PathBuf, crate::game::skinshare::folder::Checked), String>>>>;

/// Starts the load of the active appearance, then mounts the result on the models.
pub fn drive(mut models: ResMut<Models>, mut load: Local<Load>, real: Res<Time<Real>>, settings: Res<UiSettings>) {
    match &*load {
        Load::Done => {}
        Load::Start => {
            // a converted skin (`--appearance-skin <folder>` or the active appearance of the library) needs no game folder
            if let Some(folder) = crate::game::skinshare::folder::chosen() {
                models.forget_local();
                let inbox: SkinInbox = Arc::default();
                let out = inbox.clone();
                let spawned = std::thread::Builder::new().name("local-skin".into()).spawn(move || {
                    let r = crate::game::skinshare::folder::check_folder(&folder).map(|c| (folder, c));
                    *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
                });
                *load = match spawned {
                    Ok(_) => Load::WaitSkin(inbox, real.elapsed_secs_f64()),
                    Err(e) => {
                        warn!("XIVSIM_LOCAL_LOOK thread: {e}");
                        Load::Done
                    }
                };
                return;
            }
            let Some(dir) = game_dir(&settings) else {
                models.forget_local();
                *load = Load::Done;
                return;
            };
            let overlay = game_overlay(&settings);
            let inbox: Arc<Mutex<Option<Built>>> = Arc::default();
            let out = inbox.clone();
            let kept_key = models.warm_local_key.clone();
            let spawned = std::thread::Builder::new().name("local-look".into()).spawn(move || {
                let r = build(&dir, overlay.as_deref(), kept_key.as_deref());
                *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
            });
            *load = match spawned {
                Ok(_) => Load::Wait(inbox, real.elapsed_secs_f64()),
                Err(e) => {
                    warn!("XIVSIM_LOCAL_LOOK thread: {e}");
                    Load::Done
                }
            };
        }
        Load::WaitSkin(inbox, started) => {
            let Some(r) = inbox.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
            let secs = real.elapsed_secs_f64() - *started;
            match r {
                Ok((folder, c)) => {
                    info!("XIVSIM_LOCAL_LOOK converted skin {} checked in {secs:.2} s: {}; sharing: {}", folder.display(), crate::game::skinshare::folder::summary(&c), c.sharing.err().unwrap_or("allowed by its author"));
                    models.set_local_skin(folder, c.src, c.table, crate::game::skinshare::folder::chosen_class());
                }
                Err(e) => warn!("XIVSIM_LOCAL_LOOK the converted skin is not usable: {e}; the role's character is shown"),
            }
            *load = Load::Done;
        }
        Load::Wait(inbox, started) => {
            let Some(r) = inbox.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
            let secs = real.elapsed_secs_f64() - started;
            match r {
                Ok(Outcome::Made(index, reader, notes, key)) => {
                    for n in &notes {
                        info!("XIVSIM_LOCAL_LOOK note {n}");
                    }
                    info!("XIVSIM_LOCAL_LOOK appearance of the library mounted for the local player ({secs:.2} s)");
                    models.forget_local();
                    models.set_local(reader, index);
                    models.warm_local_key = Some(key);
                }
                Ok(Outcome::Kept) => info!("XIVSIM_LOCAL_LOOK appearance of the library kept ready from before this fight ({secs:.2} s)"),
                Ok(Outcome::None) => {
                    models.forget_local();
                    info!("XIVSIM_LOCAL_LOOK no active appearance: the role's character is shown");
                }
                Err(e) => {
                    models.forget_local();
                    warn!("XIVSIM_LOCAL_LOOK {e}: the role's character is shown");
                }
            }
            *load = Load::Done;
        }
    }
}

fn build(game_dir: &str, overlay: Option<&str>, kept_key: Option<&str>) -> Built {
    let lib = appearance_store::open_default().map_err(|e| format!("appearance library: {e}"))?;
    let Some(a) = lib.active().cloned() else { return Ok(Outcome::None) };
    let key = look_key(&a, game_dir, overlay);
    if kept_key == Some(key.as_str()) {
        return Ok(Outcome::Kept);
    }
    if let Some(n) = a.unrendered_settings_note() {
        info!("XIVSIM_LOCAL_LOOK {n}");
    }
    // (a benchmark folder that cannot be read must not take the character away: the installed game alone answers then)
    let dir = chara::GameDir::open_layered(game_dir, overlay).or_else(|_| chara::GameDir::open_layered(game_dir, None)).map_err(|e| format!("game folder: {e:?}"))?;
    chara::load_appearance_in(dir, &a).map(|(index, reader, notes)| Outcome::Made(index, reader, notes, key))
}
