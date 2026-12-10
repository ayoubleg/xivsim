//! Game icons of the interface, read at run time from the pack's `game/` folders exactly like models and effects
//! (docs/tech/ui.md "Icônes"): status icons (`[status."<sid>"] icon` of the merged `game/index.toml`), waymark icons
//! (`[marker."<n>"] ui_icon`), job icons (ClassJob: `ui/icon/062000/0621<id>_hr1.tex`, gathered by `tools/collect`)
//! and action icons (`[action."<id>"] icon` when the collector wrote one). No icon is drawn by us: when a file is
//! missing the widgets show a text tag instead.
//!
//! [`GameIcons`] (native) is the other source: icons read from the player's installed game and its overlay, by icon id, for the
//! creator's pictures; nothing is copied into a pack.
//!
//! Native: one loader thread reads and decodes the `.tex` (mip 0 to RGBA8). Web: one fetch per icon through the pack
//! transport (`game::load::WebFetch`), layer by layer. Results land in an inbox drained by [`drain`]; nothing blocks.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use xivsim_xivformats::tex::TexFile;

use crate::game::{Opts, Static};

/// Decoded icon: (game path, width, height, RGBA8) or an error.
type Done = (String, Result<(u32, u32, Vec<u8>), String>);

#[derive(Resource, Default)]
pub struct Icons {
    /// status id -> icon path; marker number -> ui icon path; action id -> icon path
    status: HashMap<u32, String>,
    /// status ids the game's table lists with icon 0 (no `icon` in the index): invisible statuses, not shown in the strips
    iconless: std::collections::HashSet<u32>,
    marker: HashMap<u32, String>,
    action: HashMap<u32, String>,
    /// path -> image (None = requested, not there yet / missing)
    images: HashMap<String, Option<Handle<Image>>>,
    inbox: Arc<Mutex<Vec<Done>>>,
    dirs: Vec<String>,
    started: bool,
    #[cfg(not(target_arch = "wasm32"))]
    tx: Option<std::sync::mpsc::Sender<String>>,
}

/// Job abbreviation of `party.toml` -> ClassJob row id (the game's ids, data not display text).
pub fn classjob_id(abbr: &str) -> Option<u32> {
    Some(match abbr {
        "PLD" => 19,
        "MNK" => 20,
        "WAR" => 21,
        "DRG" => 22,
        "BRD" => 23,
        "WHM" => 24,
        "BLM" => 25,
        "SMN" => 27,
        "SCH" => 28,
        "NIN" => 30,
        "MCH" => 31,
        "DRK" => 32,
        "AST" => 33,
        "SAM" => 34,
        "RDM" => 35,
        "BLU" => 36,
        "GNB" => 37,
        "DNC" => 38,
        "RPR" => 39,
        "SGE" => 40,
        "VPR" => 41,
        "PCT" => 42,
        _ => return None,
    })
}

/// The game's job icon of a ClassJob row: `062100 + id` (the framed job icons of the party list), high resolution.
pub fn job_icon_path(classjob: u32) -> String {
    let icon = 62100 + classjob;
    format!("ui/icon/{:06}/{:06}_hr1.tex", icon / 1000 * 1000, icon)
}

impl Icons {
    pub fn status(&mut self, sid: u32) -> Option<Handle<Image>> {
        let p = self.status.get(&sid)?.clone();
        self.get(&p)
    }

    /// Whether the strips list this status: the game's table gives it an icon (icon 0 = invisible status, never displayed;
    /// the sim keeps it). Statuses the index does not describe are listed (text tag).
    pub fn lists_status(&self, sid: u32) -> bool {
        !self.iconless.contains(&sid)
    }

    pub fn action(&mut self, aid: u32) -> Option<Handle<Image>> {
        let p = self.action.get(&aid)?.clone();
        self.get(&p)
    }

    pub fn job(&mut self, classjob: u32) -> Option<Handle<Image>> {
        self.get(&job_icon_path(classjob))
    }

    /// The image of a game path once loaded (requests it on first call).
    pub fn get(&mut self, path: &str) -> Option<Handle<Image>> {
        if let Some(h) = self.images.get(path) {
            return h.clone();
        }
        self.images.insert(path.to_string(), None);
        self.request(path.to_string());
        None
    }

    fn request(&mut self, path: String) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(tx) = &self.tx {
            let _ = tx.send(path);
        }
        #[cfg(target_arch = "wasm32")]
        {
            let dirs = self.dirs.clone();
            let out = self.inbox.clone();
            wasm_bindgen_futures::spawn_local(async move {
                use xivsim_pack::remote::Fetch;
                let mut r = Err(format!("{path}: no layer"));
                for d in &dirs {
                    if let Ok(b) = crate::game::load::WebFetch.fetch(&format!("{d}/{path}")).await {
                        r = decode(&b);
                        break;
                    }
                }
                out.lock().unwrap().push((path, r));
            });
        }
    }
}

fn decode(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let t = TexFile::parse(bytes).map_err(|e| e.to_string())?;
    let rgba = t.decode_rgba8(0).map_err(|e| e.to_string())?;
    Ok((t.width(), t.height(), rgba))
}

/// Reads the icon tables of every layer's `game/index.toml` and starts the loader, once the pack is mounted.
pub fn boot(st: Option<Res<Static>>, opts: Res<Opts>, mut icons: ResMut<Icons>, #[cfg(not(target_arch = "wasm32"))] mut gfx: ResMut<super::kit::gfx::GameGfx>) {
    let Some(st) = st else { return };
    if icons.started {
        return;
    }
    icons.started = true;
    // fight layer last so it overrides the base
    let mut layers: Vec<_> = st.pack.layer_files.iter().collect();
    layers.reverse();
    for (_, files) in layers {
        let Some(p) = xivsim_pack::source::PackPath::new("game/index.toml") else { continue };
        let Some(b) = files.get(&p) else { continue };
        let Ok(t) = std::str::from_utf8(&b[..]).unwrap_or("").parse::<toml::Table>() else { continue };
        let read = |section: &str, field: &str, into: &mut HashMap<u32, String>| {
            if let Some(tab) = t.get(section).and_then(|v| v.as_table()) {
                for (k, v) in tab {
                    if let (Ok(id), Some(path)) = (k.parse::<u32>(), v.get(field).and_then(|x| x.as_str())) {
                        into.insert(id, path.to_string());
                    }
                }
            }
        };
        let (mut s, mut m, mut a) = (std::mem::take(&mut icons.status), std::mem::take(&mut icons.marker), std::mem::take(&mut icons.action));
        read("status", "icon", &mut s);
        if let Some(tab) = t.get("status").and_then(|v| v.as_table()) {
            for (k, v) in tab {
                if let (Ok(id), Some(row)) = (k.parse::<u32>(), v.as_table()) {
                    if row.get("icon").is_none() && row.get("icon_id").and_then(|x| x.as_integer()) == Some(0) {
                        icons.iconless.insert(id);
                    }
                }
            }
        }
        read("marker", "ui_icon", &mut m);
        read("action", "icon", &mut a);
        // `[action_icon]` of the base layer (`collect ui`): action id -> icon, for player and boss actions alike
        if let Some(tab) = t.get("action_icon").and_then(|v| v.as_table()) {
            for (k, v) in tab {
                if let (Ok(id), Some(path)) = (k.parse::<u32>(), v.as_str()) {
                    a.entry(id).or_insert_with(|| path.to_string());
                }
            }
        }
        icons.status = s;
        icons.marker = m;
        icons.action = a;
    }
    let dir = opts.0.pack.trim_end_matches('/').to_string();
    // layer roots, fight first: folders, or the two virtual layers of an .xpk
    let roots = xivsim_pack::xpk::layer_roots(&dir, st.pack.base_id.as_deref());
    #[cfg(not(target_arch = "wasm32"))]
    gfx.files.use_pack(&dir, st.pack.base_id.as_deref());
    let dirs: Vec<String> = roots.iter().map(|r| format!("{r}/game")).collect();
    info!("XIVSIM_UI icons: {} status, {} marker, {} action icons in the index; layers {:?}", icons.status.len(), icons.marker.len(), icons.action.len(), dirs);
    icons.dirs = dirs.clone();
    #[cfg(not(target_arch = "wasm32"))]
    {
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        let out = icons.inbox.clone();
        std::thread::Builder::new()
            .name("xivsim-ui-icons".into())
            .spawn(move || {
                while let Ok(path) = rx.recv() {
                    let mut r = Err(format!("{path}: not found in {dirs:?}"));
                    for d in &dirs {
                        if let Ok(b) = xivsim_pack::xpk::read_file(&format!("{d}/{path}")) {
                            r = decode(&b);
                            break;
                        }
                    }
                    out.lock().unwrap().push((path, r));
                }
            })
            .expect("icon loader thread");
        icons.tx = Some(tx);
        // paths asked before the boot
        let pending: Vec<String> = icons.images.iter().filter(|(_, h)| h.is_none()).map(|(p, _)| p.clone()).collect();
        for p in pending {
            icons.request(p);
        }
    }
}

/// What the player's own game files say about one icon.
#[cfg(not(target_arch = "wasm32"))]
enum GameIcon {
    /// asked, not read yet
    Loading,
    Ready(Handle<Image>),
    /// the game has no such file (the screen then shows the number)
    Missing,
}

/// Icons read from the player's installed game and its overlay (the creator's pictures: faces, hairstyles, tails and ears, face
/// paints), by icon id, on demand and cached; nothing is copied into a pack. Native only: a browser has no game folder.
///
/// The file is `ui/icon/<id / 1000 * 1000>/<id>.tex` (`_hr1` first when the game has the high-resolution one), read through the same
/// [`GameSource`] as the creator's tables, so the overlay's files win over the installed game's. One loader thread reads and decodes;
/// [`drain_game`] turns the results into images.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Resource, Default)]
pub struct GameIcons {
    icons: HashMap<u32, GameIcon>,
    inbox: Arc<Mutex<Vec<(u32, Option<(u32, u32, Vec<u8>)>)>>>,
    tx: Option<std::sync::mpsc::Sender<u32>>,
    /// address of the source the loader reads (a new source starts a new loader and forgets the icons)
    bound: usize,
}

/// The game path of an icon id (`ui/icon/044000/044123.tex`; `hr` = the high-resolution file).
#[cfg(not(target_arch = "wasm32"))]
pub fn game_icon_path(id: u32, hr: bool) -> String {
    format!("ui/icon/{:06}/{:06}{}.tex", id / 1000 * 1000, id, if hr { "_hr1" } else { "" })
}

#[cfg(not(target_arch = "wasm32"))]
impl GameIcons {
    /// Reads the icons from this source from now on (a no-op for the source already in use).
    pub fn bind(&mut self, source: Arc<dyn xivsim_xivformats::source::GameSource + Send + Sync>) {
        let at = Arc::as_ptr(&source) as *const () as usize;
        if self.bound == at && self.tx.is_some() {
            return;
        }
        self.bound = at;
        self.icons.clear();
        let (tx, rx) = std::sync::mpsc::channel::<u32>();
        self.inbox = Arc::default();
        let out = self.inbox.clone();
        std::thread::Builder::new()
            .name("xivsim-game-icons".into())
            .spawn(move || {
                while let Ok(id) = rx.recv() {
                    let read = |hr: bool| source.read(&game_icon_path(id, hr)).ok().and_then(|b| decode(&b).ok());
                    let r = read(true).or_else(|| read(false));
                    out.lock().unwrap().push((id, r));
                }
            })
            .expect("game icon loader thread");
        self.tx = Some(tx);
    }

    /// The image of an icon once read; asks for it on the first call. `None` while it loads and when the game has none.
    pub fn get(&mut self, id: u32) -> Option<Handle<Image>> {
        if id == 0 {
            return None;
        }
        match self.icons.get(&id) {
            Some(GameIcon::Ready(h)) => Some(h.clone()),
            Some(_) => None,
            None => {
                if let Some(tx) = &self.tx {
                    self.icons.insert(id, GameIcon::Loading);
                    let _ = tx.send(id);
                }
                None
            }
        }
    }
}

/// Turns the icons the loader read into images ([`GameIcons`]).
#[cfg(not(target_arch = "wasm32"))]
pub fn drain_game(mut icons: ResMut<GameIcons>, mut images: ResMut<Assets<Image>>) {
    let done = std::mem::take(&mut *icons.inbox.lock().unwrap());
    for (id, r) in done {
        let state = match r {
            Some((w, h, rgba)) => GameIcon::Ready(images.add(Image::new(
                Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                TextureDimension::D2,
                rgba,
                TextureFormat::Rgba8UnormSrgb,
                RenderAssetUsages::RENDER_WORLD,
            ))),
            None => GameIcon::Missing,
        };
        icons.icons.insert(id, state);
    }
}

/// Turns decoded icons into images.
pub fn drain(mut icons: ResMut<Icons>, mut images: ResMut<Assets<Image>>) {
    let done: Vec<Done> = std::mem::take(&mut *icons.inbox.lock().unwrap());
    for (path, r) in done {
        match r {
            Ok((w, h, rgba)) => {
                let img = Image::new(
                    Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                    TextureDimension::D2,
                    rgba,
                    TextureFormat::Rgba8UnormSrgb,
                    RenderAssetUsages::RENDER_WORLD,
                );
                let handle = images.add(img);
                icons.images.insert(path, Some(handle));
            }
            Err(e) => warn!("XIVSIM_UI icon {path}: {e}"),
        }
    }
}
