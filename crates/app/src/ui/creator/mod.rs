//! The character creator / importer (docs/tech/ui.md "Créateur", docs/tech/chara-import.md section 11). Native only: it reads the
//! player's own game folder, which a browser cannot reach (the home board hides its button there).
//!
//! - this file: the state ([`Cr`]), what every action does to it ([`Cr::apply`]) and the work done off the frame (checking the game
//!   folder, reading the creator's tables, building a character for the preview) on worker threads;
//! - [`view`]: the screen (appearance list, tabs, controls, windows) and its systems;
//! - [`preview`]: the 3D preview, built from the same assembler and orbit camera as the model viewer;
//! - [`script`]: `--creator-do`, the capture aid that drives the screen by the same actions as the buttons.
//!
//! Nothing here is invented: every list (faces, hairstyles, colours, items, dyes) is read on demand from the game folder; the
//! appearances are the player's own files (`game::actors::appearance_store`).

mod preview;
mod script;
mod view;

use std::sync::{Arc, Mutex};
use std::time::Instant;

use bevy::prelude::*;
use xivsim_xivformats::appearance::{Appearance, Piece};
use xivsim_xivformats::chara::{CharaFile, CharaGlasses, CharaSlot};
use xivsim_xivformats::chara_dat::CharaDat;
use xivsim_xivformats::creator::{Catalog, Creator, Field};
use xivsim_xivformats::excel::{ColumnType, Language, Sheet};
use xivsim_xivformats::glamourer::Design;
use xivsim_xivformats::items::ItemSheet;
use xivsim_xivformats::library::{Library, LibraryError};
use xivsim_xivformats::wardrobe::{GearSlot, Wardrobe};

use crate::game::actors::appearance_store::{self, DefaultStore};
use crate::game::actors::chara::{GameDir, LayerError};
use crate::game::actors::chara_dat_list::{self, CharaDatEntry};
use crate::ui::kit::text::Tr;
use crate::ui::settings::{Dirty, UiSettings};

/// The game's language of a sim language.
pub fn language(lang: &str) -> Language {
    match lang {
        "ja" => Language::Japanese,
        "fr" => Language::French,
        "de" => Language::German,
        _ => Language::English,
    }
}

/// What the creator reads from the game folder, once.
pub struct Data {
    pub creator: Creator,
    pub wardrobe: Wardrobe,
    pub items: ItemSheet,
    pub language: Language,
    /// the rows of the game's glasses sheet that name a model: (row, name in the interface's language)
    pub glasses: Vec<(u32, String)>,
    /// the item and dye lists were read from the installed game alone (the benchmark folder has no readable item sheet)
    pub items_from_game: bool,
    /// seconds the reading took
    pub secs: f64,
}

/// The glasses the game lists (sheet `Glasses`: the name is the string column at byte 12 of the row, the model the `u32` at byte 24,
/// docs/tech/chara-import.md section 12.6). A row without a name or a model is left out; a sheet that cannot be read gives no list
/// (the creator then offers no glasses, it never invents one).
fn read_glasses(dir: &GameDir, language: Language) -> Vec<(u32, String)> {
    let Ok(sheet) = Sheet::load(dir, "Glasses", language) else { return Vec::new() };
    let cols = &sheet.header.columns;
    let name = cols.iter().position(|c| c.offset == 12 && c.ty == ColumnType::String);
    let model = cols.iter().position(|c| c.offset == 24 && c.ty == ColumnType::U32);
    let (Some(name), Some(model)) = (name, model) else { return Vec::new() };
    sheet
        .row_ids()
        .filter_map(|r| {
            let n = sheet.cell(r, name)?.as_str()?.trim().to_string();
            let m = sheet.cell(r, model)?.as_u64()?;
            (!n.is_empty() && m & 0xFFFF != 0).then_some((r, n))
        })
        .collect()
}

/// `plain`: the installed game alone, when a benchmark folder is laid over `dir`. The benchmark carries no (or cut) item sheets, so
/// the gear lists come from the installed game when the layered ones cannot be read (`items_from_game` says so).
fn load_data(dir: &GameDir, plain: Option<&GameDir>, language: Language) -> Result<Data, String> {
    let t = Instant::now();
    let creator = Creator::load(dir, language).map_err(|e| format!("creator tables: {e}"))?;
    let mut items_from_game = false;
    let (wardrobe, items) = match (Wardrobe::load(dir), ItemSheet::load(dir, Language::English)) {
        (Ok(w), Ok(i)) => (w, i),
        (w, i) => {
            let Some(p) = plain else { return Err(format!("item table: {}", w.err().or(i.err()).map(|e| e.to_string()).unwrap_or_default())) };
            items_from_game = true;
            (Wardrobe::load(p).map_err(|e| format!("item table: {e}"))?, ItemSheet::load(p, Language::English).map_err(|e| format!("item table: {e}"))?)
        }
    };
    let glasses = read_glasses(dir, language);
    Ok(Data { creator, wardrobe, items, language, glasses, items_from_game, secs: t.elapsed().as_secs_f64() })
}

/// Which page of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// asking for the game folder
    Folder,
    /// the folder is good, the creator's tables are being read
    Loading,
    Ready,
}

/// The tabs of the right-hand panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Body,
    Gear,
    Weapons,
}

/// The window on top of the screen, if any.
#[derive(Clone, Debug, PartialEq)]
pub enum Modal {
    None,
    Import,
    Rename,
    Delete,
    /// the item list of a slot
    Chooser(GearSlot),
    /// the swatches of a colour menu
    Swatches(Field),
    /// the thumbnails of a picture menu (faces, hairstyles, tails and ears, face paints)
    Pictures(Field),
}

/// The search window of the items: the text, the page, and the results (rebuilt when the text changes).
#[derive(Clone, Debug, Default)]
pub struct Chooser {
    pub search: String,
    pub page: usize,
    /// items found for the text: (id, name in the interface's language)
    pub found: Vec<(u32, String)>,
}

/// Rows of the search window's page.
pub const PAGE: usize = 12;

/// A line for the status text: a locale key and its arguments.
pub type Say = (String, Vec<(String, String)>);

/// What a worker brings back.
pub enum Job {
    Dir(Result<Arc<GameDir>, Say>),
    Data(Result<Data, String>),
}

/// What every button does. The script ([`script`]) uses the same ones.
#[derive(Clone, Debug)]
pub enum Act {
    Tab(Tab),
    New,
    Duplicate,
    Rename(String),
    Delete,
    UseThis,
    UseNone,
    Select(String),
    ImportDat(u32),
    ImportChara(String),
    ImportDesignClipboard,
    /// a converted skin (`tools/skinfit` output folder) becomes an appearance of the library
    ImportSkin(String),
    ImportDesignFile(String),
    Race(u8),
    Clan(u8),
    Gender(u8),
    Field(Field, u8),
    /// choose an item for a slot (`None` = nothing)
    Item(GearSlot, Option<u32>),
    /// dye 0 / 1 of a slot, by dye id
    Dye(GearSlot, usize, u8),
    Open(Modal),
    Close,
    /// the folder was typed or given
    Dir(String),
    /// the optional benchmark folder was typed (only the text; the next `Dir` checks it with the game folder)
    Overlay(String),
    ChangeDir,
    /// a display switch of the character (hat, weapon, visor, Viera ears)
    Show(Show, bool),
    /// the glasses: a row of the game's glasses sheet, or none
    Glasses(Option<u32>),
    /// "both eyes the same" ticked or not
    EyesSame(bool),
    /// a free RGB colour (8.0 source: skin, hair, highlights, an eye) written into the bytes of the extension
    Rgb(Field, [u8; 3]),
}

/// The display switches the appearance carries (`Extras`): a missing one means "as the game shows it" (hat and weapon shown, visor
/// up, Viera ears shown).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    Hat,
    Weapon,
    Visor,
    VieraEars,
}

impl Show {
    /// The state of the switch in an appearance.
    pub fn read(self, a: &Appearance) -> bool {
        let x = &a.extras;
        match self {
            Show::Hat => x.hat_visible != Some(false),
            Show::Weapon => x.weapon_visible != Some(false),
            Show::Visor => x.visor_toggled == Some(true),
            Show::VieraEars => x.viera_ears_visible != Some(false),
        }
    }

    fn write(self, a: &mut Appearance, on: bool) {
        let x = &mut a.extras;
        match self {
            Show::Hat => x.hat_visible = Some(on),
            Show::Weapon => x.weapon_visible = Some(on),
            Show::Visor => x.visor_toggled = Some(on),
            Show::VieraEars => x.viera_ears_visible = Some(on),
        }
    }
}

/// Race number of the Viera (the ears switch only applies to them).
pub const VIERA: u8 = 8;

/// The state of the screen.
#[derive(Resource)]
pub struct Cr {
    pub stage: Stage,
    /// a worker is checking the folder / reading the tables
    pub busy: bool,
    pub dir: Option<Arc<GameDir>>,
    pub data: Option<Arc<Data>>,
    pub lib: Option<Library<DefaultStore>>,
    pub sel: Option<String>,
    /// the edited copy of the selected appearance
    pub work: Appearance,
    pub catalog: Option<Arc<Catalog>>,
    pub tab: Tab,
    pub modal: Modal,
    pub chooser: Chooser,
    pub notice: Option<Say>,
    pub folder_error: Option<Say>,
    pub dats: Vec<CharaDatEntry>,
    /// the appearance changed (the preview and the controls follow)
    pub rev: u64,
    /// regions to build again
    pub rebuild_page: bool,
    pub rebuild_left: bool,
    pub rebuild_right: bool,
    pub rebuild_modal: bool,
    pub rebuild_results: bool,
    /// the controls' values are to be copied again from `work`
    pub resync: bool,
    pub inbox: Arc<Mutex<Vec<Job>>>,
    /// written to the library once a slider drag ends
    pub save_later: bool,
    /// the game folder typed by the player (remembered in the settings when it is good)
    pub dir_text: String,
    /// the optional benchmark folder typed by the player (remembered with the game folder; empty = none)
    pub overlay_text: String,
    /// "both eyes the same" is ticked (the right eye then writes the left one too)
    pub eyes_same: bool,
    /// the text last seen in the hexadecimal field of the colour window (a typed colour is applied once per change)
    pub hex_seen: String,
    /// asked to leave the screen
    pub leave: bool,
    /// the language of the texts read from the game
    pub lang: String,
}

impl Cr {
    pub fn new(lang: &str) -> Cr {
        Cr {
            stage: Stage::Folder,
            busy: false,
            dir: None,
            data: None,
            lib: None,
            sel: None,
            work: Appearance::default(),
            catalog: None,
            tab: Tab::Body,
            modal: Modal::None,
            chooser: Chooser::default(),
            notice: None,
            folder_error: None,
            dats: Vec::new(),
            rev: 1,
            rebuild_page: true,
            rebuild_left: true,
            rebuild_right: true,
            rebuild_modal: false,
            rebuild_results: false,
            resync: true,
            inbox: Arc::default(),
            save_later: false,
            dir_text: String::new(),
            overlay_text: String::new(),
            eyes_same: true,
            hex_seen: String::new(),
            leave: false,
            lang: lang.to_string(),
        }
    }

    fn say(&mut self, key: &str, args: &[(&str, String)]) {
        self.notice = Some((key.to_string(), args.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()));
    }

    /// Checks the game folder on a worker (opening the archives takes a moment), then reads the tables.
    pub fn check_dir(&mut self, path: &str) {
        let path = path.trim().to_string();
        self.folder_error = None;
        if path.is_empty() {
            self.folder_error = Some(("ui-creator-folder-err-empty".into(), vec![]));
            return;
        }
        if !std::path::Path::new(&path).is_dir() {
            self.folder_error = Some(("ui-creator-folder-err-missing".into(), vec![]));
            return;
        }
        // the benchmark folder is optional; when given it must exist
        let overlay = self.overlay_text.trim().trim_matches('"').to_string();
        if !overlay.is_empty() && !std::path::Path::new(&overlay).is_dir() {
            self.folder_error = Some(("ui-creator-overlay-err-missing".into(), vec![]));
            return;
        }
        self.busy = true;
        let inbox = self.inbox.clone();
        let (inbox2, lang) = (inbox.clone(), language(&self.lang));
        let r = std::thread::Builder::new().name("creator-dir".into()).spawn(move || {
            let dir = match GameDir::open_layered(&path, Some(&overlay)) {
                Ok(d) => d,
                Err(LayerError::Game) => {
                    inbox.lock().unwrap_or_else(|e| e.into_inner()).push(Job::Dir(Err(("ui-creator-folder-err-nogame".into(), vec![]))));
                    return;
                }
                Err(LayerError::Overlay) => {
                    inbox.lock().unwrap_or_else(|e| e.into_inner()).push(Job::Dir(Err(("ui-creator-overlay-err-nogame".into(), vec![]))));
                    return;
                }
            };
            let first = Job::Dir(Ok(dir.clone()));
            inbox.lock().unwrap_or_else(|e| e.into_inner()).push(first);
            let plain = if overlay.is_empty() { None } else { GameDir::open_plain(&path) };
            let data = load_data(&dir, plain.as_deref(), lang);
            inbox2.lock().unwrap_or_else(|e| e.into_inner()).push(Job::Data(data));
        });
        if r.is_err() {
            self.busy = false;
            self.folder_error = Some(("ui-creator-folder-err-nogame".into(), vec![]));
        }
    }

    /// Takes what the workers brought back.
    pub fn pump(&mut self, s: &mut UiSettings, dirty: &mut Dirty, now: f64) {
        let jobs: Vec<Job> = std::mem::take(&mut *self.inbox.lock().unwrap_or_else(|e| e.into_inner()));
        for j in jobs {
            match j {
                Job::Dir(Err(say)) => {
                    self.busy = false;
                    self.folder_error = Some(say);
                    self.rebuild_page = true;
                }
                Job::Dir(Ok(d)) => {
                    self.dir = Some(d);
                    self.stage = Stage::Loading;
                    self.rebuild_page = true;
                }
                Job::Data(Err(e)) => {
                    self.busy = false;
                    self.stage = Stage::Folder;
                    self.folder_error = Some(("ui-creator-folder-err-tables".into(), vec![("why".into(), e)]));
                    self.rebuild_page = true;
                }
                Job::Data(Ok(d)) => {
                    info!("XIVSIM_CREATOR tables read in {:.2} s ({} items, {} dyes)", d.secs, d.wardrobe.len(), d.wardrobe.dyes().len());
                    self.data = Some(Arc::new(d));
                    self.busy = false;
                    self.stage = Stage::Ready;
                    // the folder is good: remembered in the sim's settings
                    if let Some(p) = self.dir_remembered() {
                        if s.game_dir != p {
                            s.game_dir = p;
                            dirty.at = Some(now + 0.5);
                        }
                    }
                    let o = self.overlay_text.trim().trim_matches('"').to_string();
                    if s.game_overlay != o {
                        s.game_overlay = o;
                        dirty.at = Some(now + 0.5);
                    }
                    self.open_library();
                    if self.data.as_ref().is_some_and(|d| d.items_from_game) {
                        self.say("ui-creator-overlay-items-fallback", &[]);
                    }
                    self.rebuild_page = true;
                }
            }
        }
    }

    fn dir_remembered(&self) -> Option<String> {
        Some(self.dir_text.trim().to_string()).filter(|p| !p.is_empty())
    }

    /// Opens the player's library (the game's saved appearances are listed for the import window).
    /// Reads the library again from the disk (another module wrote to it: a converted skin imported or deleted).
    fn reload_library(&mut self) {
        match appearance_store::open_default() {
            Ok(l) => self.lib = Some(l),
            Err(e) => self.say("ui-creator-err-lib", &[("why", e.to_string())]),
        }
        self.rebuild_left = true;
    }

    fn open_library(&mut self) {
        match appearance_store::open_default() {
            Ok(l) => {
                for (id, why) in &l.skipped {
                    warn!("XIVSIM_CREATOR appearance {id} skipped: {why}");
                }
                let first = l.active_id().map(str::to_string).or_else(|| l.list().first().map(|s| s.id.clone()));
                self.lib = Some(l);
                if let Some(id) = first {
                    self.select(&id);
                }
            }
            Err(e) => self.say("ui-creator-err-lib", &[("why", e.to_string())]),
        }
        self.dats = chara_dat_list::list_default();
        self.rebuild_left = true;
    }

    /// The catalog of the edited appearance's clan.
    fn refresh_catalog(&mut self) {
        let c = &self.work.customize;
        self.catalog = self.data.as_ref().and_then(|d| d.creator.catalog(c.race, c.tribe, c.gender)).map(Arc::new);
    }

    pub fn select(&mut self, id: &str) {
        let Some(a) = self.lib.as_ref().and_then(|l| l.get(id)).cloned() else { return };
        self.sel = Some(id.to_string());
        self.work = a;
        // an appearance with two different eye colours opens with the box unticked (the screen must not hide the difference)
        // once per appearance loaded: the settings (8.0 layout) that are kept but not drawn yet
        if let Some(n) = self.work.unrendered_settings_note() {
            info!("XIVSIM_CREATOR {n}");
        }
        self.refresh_catalog();
        self.eyes_same = self.eyes_alike();
        self.changed(false);
        self.rebuild_left = true;
        self.rebuild_right = true;
    }

    /// The two eyes of the edited appearance have the same colour (the free RGB ones on the extended branch, else the two indices).
    fn eyes_alike(&self) -> bool {
        let c = &self.work.customize;
        match self.catalog.as_ref().filter(|cat| cat.is_extended() && c.byte(26) != 0) {
            Some(cat) => cat.rgb_read(c, Field::EyeColor) == cat.rgb_read(c, Field::EyeColorLeft),
            None => c.byte(9) == c.byte(15),
        }
    }

    /// The edited appearance changed: the preview and the controls follow; `save` writes it to the library.
    fn changed(&mut self, save: bool) {
        self.rev += 1;
        self.resync = true;
        if save {
            self.commit();
        }
    }

    /// Writes the edited appearance to the library.
    pub fn commit(&mut self) {
        self.save_later = false;
        let (Some(id), Some(lib)) = (self.sel.clone(), self.lib.as_mut()) else { return };
        if let Err(e) = lib.save(&id, self.work.clone()) {
            let key = if e == LibraryError::NameTaken { "ui-creator-err-name-taken" } else { "ui-creator-err-lib" };
            self.say(key, &[("why", e.to_string())]);
        }
    }

    fn new_look(&self, tr: &Tr, race: u8, tribe: u8, gender: u8) -> Appearance {
        let mut a = Appearance::new(&tr.t("ui-creator-new-name"), race, tribe, gender);
        if let Some(c) = self.data.as_ref().and_then(|d| d.creator.catalog(race, tribe, gender)) {
            a.customize = c.default_customize();
        }
        a
    }

    fn add(&mut self, a: Appearance) -> bool {
        let Some(lib) = self.lib.as_mut() else { return false };
        let name = a.name.clone();
        match lib.create(&name, a) {
            Ok(id) => {
                self.select(&id);
                true
            }
            Err(e) => {
                self.say("ui-creator-err-lib", &[("why", e.to_string())]);
                false
            }
        }
    }

    fn import_done(&mut self, name_of: &str) {
        self.say("ui-creator-imported", &[("name", name_of.to_string())]);
        self.modal = Modal::None;
        self.rebuild_modal = true;
    }

    fn import_failed(&mut self, why: String) {
        self.say("ui-creator-import-err", &[("why", why)]);
    }

    /// The results of the search window for its text (every item of the slot when empty).
    pub fn search(&mut self, slot: GearSlot) {
        let Some(d) = self.data.clone() else { return };
        let found = d.wardrobe.find(slot, &self.chooser.search, d.language, true);
        self.chooser.found = found.iter().map(|i| (i.id, i.name(d.language).to_string())).collect();
        self.chooser.page = self.chooser.page.min(self.chooser.found.len().saturating_sub(1) / PAGE);
        self.rebuild_results = true;
    }

    /// What an action does. `s` / `dirty` keep the game folder in the sim's settings.
    pub fn apply(&mut self, act: Act, tr: &Tr, s: &mut UiSettings, dirty: &mut Dirty, now: f64) {
        self.notice = None;
        match act {
            Act::Tab(t) => {
                self.tab = t;
                self.rebuild_right = true;
            }
            Act::Open(m) => {
                if let Modal::Chooser(slot) = &m {
                    self.chooser = Chooser::default();
                    let slot = *slot;
                    self.search(slot);
                }
                self.modal = m;
                self.rebuild_modal = true;
            }
            Act::Close => {
                self.modal = Modal::None;
                self.rebuild_modal = true;
            }
            Act::Dir(p) => {
                self.dir_text = p.clone();
                self.check_dir(&p);
                self.rebuild_page = true;
            }
            Act::Overlay(p) => self.overlay_text = p,
            Act::Show(which, on) => {
                which.write(&mut self.work, on);
                self.changed(true);
            }
            Act::Glasses(row) => {
                self.work.extras.glasses = row.map(|r| CharaGlasses { row: r, set: 0, variant: 0 });
                self.changed(true);
            }
            Act::EyesSame(on) => {
                self.eyes_same = on;
                if on {
                    // the left eye takes the right one's colour (on the extended branch byte 15 is the pupil: the RGB bytes are copied)
                    match self.catalog.clone().filter(|cat| cat.is_extended() && self.work.customize.byte(26) != 0) {
                        Some(cat) => {
                            if let Some(v) = cat.rgb_read(&self.work.customize, Field::EyeColor) {
                                cat.rgb_write(&mut self.work.customize, Field::EyeColorLeft, v);
                            }
                        }
                        None => {
                            let right = self.work.customize.byte(9);
                            self.work.customize.set_byte(15, right);
                        }
                    }
                }
                self.changed(true);
                self.rebuild_right = true;
            }
            Act::ChangeDir => {
                self.stage = Stage::Folder;
                self.busy = false;
                self.rebuild_page = true;
            }
            Act::New => {
                let a = self.new_look(tr, 1, 1, 0);
                self.add(a);
            }
            Act::Duplicate => {
                let (Some(id), Some(lib)) = (self.sel.clone(), self.lib.as_mut()) else { return };
                match lib.duplicate(&id, None) {
                    Ok(n) => self.select(&n),
                    Err(e) => self.say("ui-creator-err-lib", &[("why", e.to_string())]),
                }
            }
            Act::Rename(name) => {
                let (Some(id), Some(lib)) = (self.sel.clone(), self.lib.as_mut()) else { return };
                match lib.rename(&id, &name) {
                    Ok(()) => {
                        self.work.name = lib.get(&id).map(|a| a.name.clone()).unwrap_or(name);
                        self.modal = Modal::None;
                        self.rebuild_modal = true;
                        self.rebuild_left = true;
                    }
                    Err(LibraryError::NameTaken) => self.say("ui-creator-err-name-taken", &[]),
                    Err(e) => self.say("ui-creator-err-lib", &[("why", e.to_string())]),
                }
            }
            Act::Delete => {
                let (Some(id), Some(_)) = (self.sel.clone(), self.lib.as_ref()) else { return };
                // (also removes the files of a converted skin that no other entry uses)
                match crate::game::skinshare::folder::delete(&id) {
                    Ok(()) => self.reload_library(),
                    Err(e) => self.say("ui-creator-err-lib", &[("why", e)]),
                }
                self.modal = Modal::None;
                self.rebuild_modal = true;
                self.sel = None;
                let next = self.lib.as_ref().and_then(|l| l.list().first().map(|s| s.id.clone()));
                if let Some(n) = next {
                    self.select(&n);
                } else {
                    self.catalog = None;
                    self.rebuild_right = true;
                }
                self.rebuild_left = true;
            }
            Act::ImportSkin(path) => {
                let path = path.trim().trim_matches('"').to_string();
                match crate::game::skinshare::folder::import(std::path::Path::new(&path), None) {
                    Ok(id) => {
                        self.reload_library();
                        self.modal = Modal::None;
                        self.rebuild_modal = true;
                        self.select(&id);
                    }
                    Err(why) => self.say("ui-creator-err-skin", &[("why", why)]),
                }
            }
            Act::UseThis | Act::UseNone => {
                let id = if matches!(act, Act::UseThis) { self.sel.clone() } else { None };
                if let Some(lib) = self.lib.as_mut() {
                    if let Err(e) = lib.set_active(id.as_deref()) {
                        self.say("ui-creator-err-lib", &[("why", e.to_string())]);
                    }
                }
                self.rebuild_left = true;
            }
            Act::Select(id) => self.select(&id),
            Act::ImportDat(n) => {
                let Some(e) = self.dats.iter().find(|e| e.number == n).cloned() else { return };
                let name = tr.ta("ui-creator-game-appearance", vec![("n", xivsim_sim_core::TextArg::Raw(n.to_string()))]);
                let r = std::fs::read(&e.path).map_err(|e| e.to_string()).and_then(|b| CharaDat::parse(&b).map_err(|e| e.to_string()));
                match r {
                    Ok(dat) => {
                        let a = Appearance::from_dat(&dat, &name);
                        if self.add(a) {
                            self.import_done(&name);
                        }
                    }
                    Err(e) => self.import_failed(e),
                }
            }
            Act::ImportChara(path) => {
                let name = tr.t("ui-creator-chara-name");
                let r = std::fs::read_to_string(path.trim().trim_matches('"')).map_err(|e| e.to_string()).and_then(|t| CharaFile::parse(&t).map_err(|e| e.to_string()));
                match r {
                    Ok(f) => {
                        let a = Appearance::from_chara(&f, &name);
                        if self.add(a) {
                            self.import_done(&name);
                        }
                    }
                    Err(e) => self.import_failed(e),
                }
            }
            Act::ImportDesignClipboard => match crate::ui::kit::field::clipboard_text() {
                Some(t) => self.import_design(&t, tr),
                None => self.import_failed(tr.t("ui-creator-import-clip-empty")),
            },
            Act::ImportDesignFile(path) => match std::fs::read_to_string(path.trim().trim_matches('"')) {
                Ok(t) => self.import_design(&t, tr),
                Err(e) => self.import_failed(e.to_string()),
            },
            Act::Race(race) => {
                // the first clan of the race, same gender when it has one
                let Some(d) = self.data.clone() else { return };
                let g = self.work.customize.gender;
                let clans = d.creator.clans_of_race(race);
                if let Some(c) = clans.iter().find(|c| c.gender == g).or(clans.first()) {
                    self.change_clan(c.race, c.tribe, c.gender);
                }
            }
            Act::Clan(tribe) => {
                let (race, g) = (self.work.customize.race, self.work.customize.gender);
                self.change_clan(race, tribe, g);
            }
            Act::Gender(g) => {
                let (race, tribe) = (self.work.customize.race, self.work.customize.tribe);
                self.change_clan(race, tribe, g);
            }
            Act::Rgb(f, v) => {
                let Some(cat) = self.catalog.clone().filter(|c| c.is_extended()) else { return };
                cat.rgb_write(&mut self.work.customize, f, v);
                // both eyes together: the left one follows the right one
                if f == Field::EyeColor && self.eyes_same {
                    cat.rgb_write(&mut self.work.customize, Field::EyeColorLeft, v);
                }
                self.changed(true);
            }
            // the right eye alone (the field would write the left one too while they are equal)
            Act::Field(Field::EyeColor, v) if !self.eyes_same => {
                self.work.customize.set_byte(9, v);
                self.changed(true);
            }
            Act::Field(f, v) => {
                match self.catalog.clone() {
                    Some(cat) => match cat.control(f) {
                        Some(c) => c.apply(&mut self.work.customize, v),
                        None => f.apply(&mut self.work.customize, v),
                    },
                    None => f.apply(&mut self.work.customize, v),
                }
                self.changed(true);
            }
            Act::Item(slot, id) => {
                let Some(d) = self.data.clone() else { return };
                let (d1, d2) = self.dyes_of(slot);
                match (slot, id.and_then(|i| d.wardrobe.get(i))) {
                    (GearSlot::Piece(s), Some(item)) => self.work.set_piece(s, Some(item.piece(d1, d2))),
                    (GearSlot::Piece(s), None) => self.work.set_piece(s, None),
                    (GearSlot::MainHand, Some(item)) => {
                        let (main, other) = item.weapons(slot, d1, d2);
                        self.work.main_hand = Some(main);
                        if other.is_some() {
                            self.work.off_hand = other;
                        } else if item.two_handed {
                            self.work.off_hand = None;
                        }
                    }
                    (GearSlot::OffHand, Some(item)) => self.work.off_hand = Some(item.weapons(slot, d1, d2).0),
                    (GearSlot::MainHand, None) => self.work.main_hand = None,
                    (GearSlot::OffHand, None) => self.work.off_hand = None,
                }
                self.modal = Modal::None;
                self.rebuild_modal = true;
                self.changed(true);
                self.rebuild_right = true;
            }
            Act::Dye(slot, which, id) => {
                let (mut d1, mut d2) = self.dyes_of(slot);
                if which == 0 {
                    d1 = id;
                } else {
                    d2 = id;
                }
                match slot {
                    GearSlot::Piece(s) => self.work.set_dyes(s, d1, d2),
                    GearSlot::MainHand => {
                        if let Some(w) = self.work.main_hand.as_mut() {
                            (w.dye, w.dye2) = (d1, d2);
                        }
                    }
                    GearSlot::OffHand => {
                        if let Some(w) = self.work.off_hand.as_mut() {
                            (w.dye, w.dye2) = (d1, d2);
                        }
                    }
                }
                self.changed(true);
            }
        }
        // (settings are only touched by the folder step)
        let _ = (s, dirty, now);
    }

    fn import_design(&mut self, text: &str, tr: &Tr) {
        let Some(d) = self.data.clone() else { return };
        let name = tr.t("ui-creator-design-name");
        match Design::parse_text(text) {
            Ok(design) => {
                let (a, warnings) = Appearance::from_design(&design, &d.items, Some(&name));
                for w in &warnings {
                    info!("XIVSIM_CREATOR design: {w}");
                }
                let shown = a.name.clone();
                if self.add(a) {
                    self.import_done(&shown);
                    if !warnings.is_empty() {
                        self.say("ui-creator-import-warn", &[("n", warnings.len().to_string())]);
                    }
                }
            }
            Err(e) => self.import_failed(e.to_string()),
        }
    }

    /// Race, clan or gender changed: a new customisation of the clan's starting values; the worn pieces stay (the assembler picks the
    /// model of the race for each).
    fn change_clan(&mut self, race: u8, tribe: u8, gender: u8) {
        let Some(d) = self.data.clone() else { return };
        let Some(cat) = d.creator.catalog(race, tribe, gender) else { return };
        self.work.customize = cat.default_customize();
        self.eyes_same = true;
        self.catalog = Some(Arc::new(cat));
        self.changed(true);
        self.rebuild_right = true;
    }

    /// The two dyes of the thing worn or held in a slot.
    pub fn dyes_of(&self, slot: GearSlot) -> (u8, u8) {
        match slot {
            GearSlot::Piece(s) => self.work.piece(s).map(|p: &Piece| (p.dye, p.dye2)).unwrap_or((0, 0)),
            GearSlot::MainHand => self.work.main_hand.as_ref().map(|w| (w.dye, w.dye2)).unwrap_or((0, 0)),
            GearSlot::OffHand => self.work.off_hand.as_ref().map(|w| (w.dye, w.dye2)).unwrap_or((0, 0)),
        }
    }

    /// The name of what is in a slot: the item in the interface's language, else its model.
    pub fn item_name(&self, slot: GearSlot, tr: &Tr) -> String {
        let (item, set, variant) = match slot {
            GearSlot::Piece(s) => match self.work.piece(s) {
                Some(p) => (p.item, p.set, p.variant),
                None => return tr.t("ui-creator-none"),
            },
            GearSlot::MainHand | GearSlot::OffHand => {
                let w = if slot == GearSlot::MainHand { self.work.main_hand.as_ref() } else { self.work.off_hand.as_ref() };
                match w.filter(|w| !w.is_empty()) {
                    Some(w) => (w.item, w.set, w.variant),
                    None => return tr.t("ui-creator-none"),
                }
            }
        };
        match self.data.as_ref().and_then(|d| d.wardrobe.get(item).map(|i| i.name(d.language).to_string())) {
            Some(n) if !n.is_empty() => n,
            _ => tr.ta("ui-creator-model", vec![("set", xivsim_sim_core::TextArg::Raw(set.to_string())), ("variant", xivsim_sim_core::TextArg::Raw(variant.to_string()))]),
        }
    }
}

/// Every equipment slot the Gear tab lists, in the game's order.
pub const GEAR: [CharaSlot; 10] = CharaSlot::ALL;

/// The key of a slot's name in the locale files.
pub fn slot_key(slot: GearSlot) -> &'static str {
    match slot {
        GearSlot::Piece(CharaSlot::Head) => "ui-creator-slot-head",
        GearSlot::Piece(CharaSlot::Body) => "ui-creator-slot-body",
        GearSlot::Piece(CharaSlot::Hands) => "ui-creator-slot-hands",
        GearSlot::Piece(CharaSlot::Legs) => "ui-creator-slot-legs",
        GearSlot::Piece(CharaSlot::Feet) => "ui-creator-slot-feet",
        GearSlot::Piece(CharaSlot::Ears) => "ui-creator-slot-ears",
        GearSlot::Piece(CharaSlot::Neck) => "ui-creator-slot-neck",
        GearSlot::Piece(CharaSlot::Wrists) => "ui-creator-slot-wrists",
        GearSlot::Piece(CharaSlot::LeftRing) => "ui-creator-slot-ring-left",
        GearSlot::Piece(CharaSlot::RightRing) => "ui-creator-slot-ring-right",
        GearSlot::MainHand => "ui-creator-slot-main",
        GearSlot::OffHand => "ui-creator-slot-off",
    }
}

/// Before the screen is shown: a fresh state; the game folder the sim already knows is checked at once.
pub fn before_enter(world: &mut World) {
    let lang = world.resource::<UiSettings>().lang.clone();
    let known = crate::game::actors::local_look::game_dir(world.resource::<UiSettings>());
    let mut cr = Cr::new(&lang);
    cr.overlay_text = crate::game::actors::local_look::game_overlay(world.resource::<UiSettings>()).unwrap_or_default();
    if let Some(d) = known {
        cr.dir_text = d.clone();
        cr.check_dir(&d);
    }
    // the fights' list is needed once, to ask the models' loader for a character (`Models::request` takes a pack)
    {
        let mut packs = world.resource_mut::<crate::ui::home::Packs>();
        crate::ui::home::ensure_packs(&mut packs);
    }
    world.insert_resource(cr);
    world.insert_resource(preview::Pv::default());
    world.insert_resource(script::Script::from_args());
    world.insert_resource(crate::ui::icons::GameIcons::default());
}

/// The screen is left: the preview's models and the state go.
pub fn leave(world: &mut World) {
    world.remove_resource::<Cr>();
    world.remove_resource::<preview::Pv>();
    world.remove_resource::<script::Script>();
    world.remove_resource::<crate::ui::icons::GameIcons>();
    *world.resource_mut::<crate::game::actors::Models>() = Default::default();
}

/// Registers the screen's systems (gated by the screen).
pub fn install(app: &mut App) {
    use crate::shell::CreatorEnter;
    app.init_resource::<crate::game::actors::animate::ViewerClip>().add_systems(CreatorEnter, view::setup);
    view::install_systems(app);
    preview::install(app);
}
