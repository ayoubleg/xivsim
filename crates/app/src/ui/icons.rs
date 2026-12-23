//! Game icons of the interface, read at run time from the pack's `game/` folders exactly like models and effects
//! (docs/tech/ui.md "Icônes"): status icons (`[status."<sid>"] icon` of the merged `game/index.toml`), waymark icons
//! (`[marker."<n>"] ui_icon`), job icons (ClassJob: `ui/icon/062000/0621<id>_hr1.tex`, gathered by `tools/collect`)
//! and action icons (`[action."<id>"] icon` when the collector wrote one). When a file is missing the
//! widgets show a text tag instead; the party signs have drawn stand-ins (`sign_art.rs`).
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
    /// Additional game textures, keyed by (status id, number of stacks). The base texture is stack 1.
    stack_icons: HashMap<(u32, u32), String>,
    /// status ids the game's table lists with icon 0 (no `icon` in the index): invisible statuses, not shown in the strips
    iconless: std::collections::HashSet<u32>,
    marker: HashMap<u32, String>,
    action: HashMap<u32, String>,
    ui_paths: HashMap<u32, String>,
    premultiplied: HashMap<u32,Handle<Image>>,
    /// stand-ins of the party signs, by icon id (`sign_art.rs`): straight alpha, premultiplied
    signs: HashMap<u32, (Handle<Image>, Handle<Image>)>,
    /// path -> image (None = requested, not there yet / missing)
    images: HashMap<String, Option<Handle<Image>>>,
    inbox: Arc<Mutex<Vec<Done>>>,
    dirs: Vec<String>,
    started: bool,
    #[cfg(not(target_arch = "wasm32"))]
    tx: Option<std::sync::mpsc::Sender<String>>,
}

/// The abbreviations [`classjob_id`] knows, in the game's row order (the class list of a converted skin in the creator).
#[cfg(not(target_arch = "wasm32"))]
pub const CLASSJOBS: [&str; 22] = [
    "PLD", "MNK", "WAR", "DRG", "BRD", "WHM", "BLM", "SMN", "SCH", "NIN", "MCH", "DRK", "AST", "SAM", "RDM", "BLU", "GNB", "DNC", "RPR", "SGE", "VPR", "PCT",
];

/// Job abbreviation of `party.toml` -> ClassJob row id (the game's ids, data not display text).
pub fn classjob_id(abbr: &str) -> Option<u32> {
    xivsim_pack::jobs::id(abbr).map(u32::from)
}

impl Icons {
    fn read_status_icons(&mut self, id: u32, row: &toml::Table) {
        self.stack_icons.retain(|(sid, _), _| *sid != id);
        self.iconless.remove(&id);
        if let Some(path) = row.get("icon").and_then(|v| v.as_str()) {
            self.status.insert(id, path.into());
        } else if row.get("icon_id").and_then(|v| v.as_integer()) == Some(0) {
            self.iconless.insert(id);
            self.status.remove(&id);
        }
        if let Some(paths) = row.get("stack_icons").and_then(|v| v.as_array()) {
            for (i, path) in paths.iter().enumerate() {
                if let Some(path) = path.as_str().filter(|s| !s.is_empty()) {
                    self.stack_icons.insert((id, i as u32 + 2), path.into());
                }
            }
        }
    }

    /// Return the level actually depicted, so a pending or absent texture can use a text counter.
    pub fn status(&mut self, sid: u32, stacks: u32) -> Option<(u32, Handle<Image>)> {
        if stacks >= 2 {
            if let Some(path) = self.stack_icons.get(&(sid, stacks)) {
                if let Some(Some(h)) = self.images.get(path) {
                    return Some((stacks, h.clone()));
                }
                if !self.images.contains_key(path) {
                    self.get(&path.clone());
                }
            }
        }
        let p = self.status.get(&sid)?;
        if let Some(h) = self.images.get(p) {
            return h.clone().map(|img| (1, img));
        }
        let path = p.clone();
        self.get(&path).map(|img| (1, img))
    }

    /// Whether the strips list this status: the game's table gives it an icon (icon 0 = invisible status, never displayed;
    /// the sim keeps it). Statuses the index does not describe are listed (text tag).
    pub fn lists_status(&self, sid: u32) -> bool {
        !self.iconless.contains(&sid)
    }

    pub fn action(&mut self, aid: u32) -> Option<Handle<Image>> {
        let p = self.action.get(&aid)?;
        if let Some(h) = self.images.get(p) {
            return h.clone();
        }
        let path = p.clone();
        self.get(&path)
    }

    pub fn job(&mut self, classjob: u32) -> Option<Handle<Image>> {
        self.ui_icon(62100 + classjob)
    }

    /// These textures are sampled by the premultiplied-alpha window renderer.
    pub fn plugin_icon(&mut self, id:u32)->Option<Handle<Image>> {
        self.ui_icon(id)?;
        self.premultiplied.get(&id).cloned()
    }

    /// Framed job icons and party signs share the same high-resolution icon directory.
    pub fn ui_icon(&mut self, id: u32) -> Option<Handle<Image>> {
        let p = self.ui_paths.entry(id).or_insert_with(|| game_icon_path(id, true));
        if let Some(h) = self.images.get(p.as_str()) {
            return h.clone();
        }
        let path = p.clone();
        self.get(&path)
    }

    /// Picture of a party sign (1 to 17), and whether it is the game's own: the drawn one stands in when the pack has no game file.
    pub fn sign(&mut self, sign: u8) -> Option<(Handle<Image>, bool)> {
        let id = xivsim_plugin_api::LocalPartySigns::icon(sign)?;
        match self.ui_icon(id) {
            Some(img) => Some((img, true)),
            None => self.signs.get(&id).map(|(img, _)| (img.clone(), false)),
        }
    }

    /// The same stand-in for the module windows, by icon id.
    pub fn sign_stand_in(&self, id: u32) -> Option<Handle<Image>> {
        self.signs.get(&id).map(|(_, img)| img.clone())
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
pub fn boot(st: Option<Res<Static>>, opts: Res<Opts>, mut icons: ResMut<Icons>) {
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
        let (mut m, mut a) = (std::mem::take(&mut icons.marker), std::mem::take(&mut icons.action));
        if let Some(tab) = t.get("status").and_then(|v| v.as_table()) {
            for (k, v) in tab {
                if let (Ok(id), Some(row)) = (k.parse::<u32>(), v.as_table()) {
                    icons.read_status_icons(id, row);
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
        icons.marker = m;
        icons.action = a;
    }
    let dir = opts.0.pack.trim_end_matches('/').to_string();
    // layer roots, fight first: folders, or the two virtual layers of an .xpk
    let roots = xivsim_pack::xpk::layer_roots(&dir, st.pack.base_id.as_deref());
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
    premultiplied: HashMap<u32,Handle<Image>>,
    inbox: Arc<Mutex<Vec<(u32, Option<(u32, u32, Vec<u8>)>)>>>,
    tx: Option<std::sync::mpsc::Sender<u32>>,
    /// address of the source the loader reads (a new source starts a new loader and forgets the icons)
    bound: usize,
}

/// The game path of an icon id (`ui/icon/044000/044123.tex`; `hr` = the high-resolution file).
pub fn game_icon_path(id: u32, hr: bool) -> String {
    format!("ui/icon/{:06}/{:06}{}.tex", id / 1000 * 1000, id, if hr { "_hr1" } else { "" })
}

#[cfg(not(target_arch = "wasm32"))]
impl GameIcons {
    pub fn plugin_icon(&mut self,id:u32)->Option<Handle<Image>> {
        self.get(id)?;
        self.premultiplied.get(&id).cloned()
    }

    /// Reads the icons from this source from now on (a no-op for the source already in use).
    pub fn bind(&mut self, source: Arc<dyn xivsim_xivformats::source::GameSource + Send + Sync>) {
        let at = Arc::as_ptr(&source) as *const () as usize;
        if self.bound == at && self.tx.is_some() {
            return;
        }
        self.bound = at;
        self.icons.clear();
        self.premultiplied.clear();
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

// Keep the game HUD's straight-alpha image intact. Only prepare the small set
// of icons used by the overlay, once on decode. Neither copy retains CPU pixels.
fn for_windows(id:u32,w:u32,h:u32,rgba:&[u8],cache:&mut HashMap<u32,Handle<Image>>,images:&mut Assets<Image>){
    if !matches!(id,33237|60496|61201..=61234|62019..=62042|62581..=62587|63937..=63939|91113|91613) {return}
    let mut px=rgba.to_vec();
    for color in px.chunks_exact_mut(4){
        let a=u16::from(color[3]);
        for channel in &mut color[..3] {*channel=((u16::from(*channel)*a+127)/255) as u8;}
    }
    cache.insert(id,images.add(Image::new(
        Extent3d{width:w,height:h,depth_or_array_layers:1},TextureDimension::D2,px,
        TextureFormat::Rgba8UnormSrgb,RenderAssetUsages::RENDER_WORLD)));
}

/// Turns the icons the loader read into images ([`GameIcons`]).
#[cfg(not(target_arch = "wasm32"))]
pub fn drain_game(mut icons: ResMut<GameIcons>, mut images: ResMut<Assets<Image>>) {
    let done = std::mem::take(&mut *icons.inbox.lock().unwrap());
    for (id, r) in done {
        let state = match r {
            Some((w, h, rgba)) => {
                for_windows(id,w,h,&rgba,&mut icons.premultiplied,&mut images);
                GameIcon::Ready(images.add(Image::new(
                Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                TextureDimension::D2,
                rgba,
                TextureFormat::Rgba8UnormSrgb,
                RenderAssetUsages::RENDER_WORLD,
            )))},
            None => GameIcon::Missing,
        };
        icons.icons.insert(id, state);
    }
}

/// Turns decoded icons into images.
pub fn drain(mut icons: ResMut<Icons>, mut images: ResMut<Assets<Image>>) {
    // one stand-in a frame: no hitch when the fight opens
    let sign = icons.signs.len() as u8 + 1;
    if let (Some(id), Some(rgba)) = (xivsim_plugin_api::LocalPartySigns::icon(sign), super::sign_art::raster(sign)) {
        let size = super::sign_art::SIZE as u32;
        let mut window = HashMap::new();
        for_windows(id, size, size, &rgba, &mut window, &mut images);
        if let Some(window) = window.remove(&id) {
            let extent = Extent3d { width: size, height: size, depth_or_array_layers: 1 };
            let img = Image::new(extent, TextureDimension::D2, rgba, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::RENDER_WORLD);
            let img = images.add(img);
            icons.signs.insert(id, (img, window));
        }
    }
    let done: Vec<Done> = std::mem::take(&mut *icons.inbox.lock().unwrap());
    for (path, r) in done {
        match r {
            Ok((w, h, rgba)) => {
                if let Some(id)=path.rsplit('/').next().and_then(|n|n.get(..6)).and_then(|id|id.parse().ok()) {
                    for_windows(id,w,h,&rgba,&mut icons.premultiplied,&mut images);
                }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stacked_statuses_use_the_base_icon_until_the_requested_level_is_ready() {
        let mut icons = Icons::default();
        let row: toml::Table = toml::from_str(r#"icon = "one.tex"
            stack_icons = ["two.tex", "three.tex"]"#).unwrap();
        icons.read_status_icons(7, &row);
        icons.images.insert("one.tex".into(), Some(Handle::default()));
        icons.images.insert("two.tex".into(), None);
        icons.images.insert("three.tex".into(), Some(Handle::default()));
        assert_eq!(icons.status(7, 0).unwrap().0, 1);
        assert_eq!(icons.status(7, 1).unwrap().0, 1);
        assert_eq!(icons.status(7, 2).unwrap().0, 1);
        assert_eq!(icons.status(7, 3).unwrap().0, 3);
        icons.images.insert("two.tex".into(), Some(Handle::default()));
        assert_eq!(icons.status(7, 2).unwrap().0, 2);
        assert_eq!(icons.status(7, 4).unwrap().0, 1);
    }
}
