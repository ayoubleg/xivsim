//! The game's own interface art, read at run time from an installation or a mounted pack (docs/tech/ui-game-assets.md): bitmap fonts
//! (FDT + `fontN.tex`), ULD layouts (parts of texture atlases, nine-grids, node trees) and their textures, with the
//! `_hr1` (x2) texture when the interface scale asks for it. Nothing here is embedded in the binary and nothing is
//! drawn by us: files that are missing mean "the game theme is not offered" ([`available`]).
//!
//! - [`GameFiles`]: raw files by game path (native: one loader thread; web: one fetch each, through the pack transport);
//! - [`GameGfx`]: parsed ULDs, decoded textures, baked part images, rendered text images (all cached);
//! - [`GameText`]: a text drawn with a game font (a child image of the node), re-rendered when its string changes;
//! - [`spawn_uld`]: instantiates the node tree of a ULD widget / component as Bevy UI nodes (absolute boxes in the
//!   layout's own coordinates), so a screen has the game's relative positions and sizes, not ours.
//!
//! Colours: a text's colour and edge are rows of the game's `UIColor` sheet (Dark column, values read with `collect sheet
//! UIColor <row>`), see [`ui_color`].

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use xivsim_xivformats::fdt::Fdt;
use xivsim_xivformats::tex::TexFile;
use xivsim_xivformats::uld::{children_of, Node as UNode, NodeData, Uld};

/// 0 = not probed yet, 1 = the game files are there, 2 = absent.
static AVAIL: AtomicU8 = AtomicU8::new(0);
#[cfg(target_arch = "wasm32")]
static MOUNTED: AtomicU8 = AtomicU8::new(0);

/// Public archives can contain the collector's index without any of its art.
/// A real installation has no such index. Check files actually used by the UI.
fn has_art(mut exists: impl FnMut(&str) -> bool) -> bool {
    ["ui/uld/configsystem.uld", "common/font/axis_12.fdt", "common/font/font1.tex"]
        .into_iter().all(&mut exists)
}

pub fn available() -> bool {
    #[cfg(target_arch = "wasm32")]
    if MOUNTED.load(Ordering::Relaxed) == 1 {
        return true;
    }
    AVAIL.load(Ordering::Relaxed) == 1
}

/// Looks for the game's interface files under the packs folder (native: the file; web: one fetch). Idempotent.
pub fn probe(root: &str) {
    if AVAIL.load(Ordering::Relaxed) != 0 {
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let ok = has_art(|path| std::path::Path::new(&format!("{root}/common/game/{path}")).is_file());
        AVAIL.store(if ok { 1 } else { 2 }, Ordering::Relaxed);
    }
    #[cfg(target_arch = "wasm32")]
    {
        let local = crate::game::webio::has_ui();
        MOUNTED.store(local as u8, Ordering::Relaxed);
        AVAIL.store(2, Ordering::Relaxed);
        // The archive and a connected local installation both supply their own files.
        // Probing a loose folder on the hosted /play home screen would generate a 404.
        if local || crate::game::load::page_archive().is_some() {
            return;
        }
        let url = format!("{root}/common/game/ui_index.toml");
        wasm_bindgen_futures::spawn_local(async move {
            use xivsim_pack::remote::Fetch;
            // Code-only invitations and the hosted lobby have no ?pack= yet.
            // Their catalog is prefetched by the page. A loose UI index is
            // only meaningful on a server serving unpacked folders.
            if crate::game::load::web_site_archives().await.is_empty() && crate::game::load::WebFetch.fetch(&url).await.is_ok() {
                AVAIL.store(1, Ordering::Relaxed);
            }
        });
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// files

enum Slot {
    Pending,
    Ready(Arc<Vec<u8>>),
    Missing,
}

type Inbox = Arc<Mutex<Vec<(String, Option<Vec<u8>>)>>>;

/// Raw files of `packs/common/game/` by lower-case game path, loaded on first use without blocking.
pub struct GameFiles {
    root: String,
    slots: HashMap<String, Slot>,
    inbox: Inbox,
    #[cfg(not(target_arch = "wasm32"))]
    tx: Option<std::sync::mpsc::Sender<String>>,
    #[cfg(target_arch = "wasm32")]
    roots: Arc<Vec<String>>,
}

impl GameFiles {
    fn new(root: String, roots: Vec<String>) -> GameFiles {
        let inbox: Inbox = Arc::default();
        #[cfg(not(target_arch = "wasm32"))]
        let tx = {
            let (tx, rx) = std::sync::mpsc::channel::<String>();
            let out = inbox.clone();
            std::thread::Builder::new()
                .name("xivsim-ui-gamefiles".into())
                .spawn(move || {
                    while let Ok(p) = rx.recv() {
                        // layer roots may be folders or virtual roots inside an .xpk (`xpk::read_file` reads both)
                        let b = roots.iter().find_map(|r| xivsim_pack::xpk::read_file(&format!("{r}/game/{p}")).ok());
                        out.lock().unwrap().push((p, b));
                    }
                })
                .ok()
                .map(|_| tx)
        };
        GameFiles {
            root,
            slots: HashMap::new(),
            inbox,
            #[cfg(not(target_arch = "wasm32"))]
            tx,
            #[cfg(target_arch = "wasm32")]
            roots: Arc::new(roots),
        }
    }

    /// The file when it is loaded (asks for it on the first call).
    pub fn get(&mut self, path: &str) -> Option<Arc<Vec<u8>>> {
        // During a theme change a widget may still ask for a font after the local
        // folder was disconnected. Never probe a loose URL or cache a miss while
        // no UI source is mounted (including while the initial probe is pending).
        if !available() {
            return None;
        }
        let key = path.to_ascii_lowercase();
        match self.slots.get(&key) {
            Some(Slot::Ready(b)) => return Some(b.clone()),
            Some(_) => return None,
            None => {}
        }
        self.slots.insert(key.clone(), Slot::Pending);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(tx) = &self.tx {
            let _ = tx.send(key);
        }
        #[cfg(target_arch = "wasm32")]
        {
            // Capture the source together with its inbox, before yielding to JS.
            let local = crate::game::webio::has_ui();
            let (out, roots) = (self.inbox.clone(), self.roots.clone());
            wasm_bindgen_futures::spawn_local(async move {
                use xivsim_pack::remote::Fetch;
                let mut b = None;
                if local {
                    b = crate::game::webio::local_file(&format!("game/{key}")).await.ok().flatten();
                }
                for root in roots.iter() {
                    if b.is_some() { break; }
                    let url = format!("{root}/game/{key}");
                    if let Some(result) = xivsim_pack::xpk_remote::read_virtual(&url).await {
                        b = result.ok().flatten();
                    } else if AVAIL.load(Ordering::Relaxed) == 1 {
                        b = crate::game::load::WebFetch.fetch(&url).await.ok();
                    }
                }
                out.lock().unwrap().push((key, b));
            });
        }
        None
    }

    /// True once the file is known not to exist (so a caller can fall back).
    pub fn missing(&self, path: &str) -> bool {
        matches!(self.slots.get(&path.to_ascii_lowercase()), Some(Slot::Missing))
    }

    fn drain(&mut self) {
        let done: Vec<_> = std::mem::take(&mut *self.inbox.lock().unwrap());
        for (p, b) in done {
            self.slots.insert(p, b.map(|b| Slot::Ready(Arc::new(b))).unwrap_or(Slot::Missing));
        }
    }

    #[allow(dead_code)]
    pub fn root(&self) -> &str {
        &self.root
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// fonts and text

/// `UIColor` sheet rows used by the HUD's texts (Dark column, 0xRRGGBBAA as stored in the game): fill and edge colours.
pub fn ui_color(id: u32) -> [u8; 4] {
    let v: u32 = match id {
        1 | 50 => 0xFFFFFFFF,
        7 | 51 => 0x000000FF,
        23 => 0x9D835BFF,
        36 => 0x316186FF,
        54 => 0x8E6A0CFF,
        _ => 0xFFFFFFFF,
    };
    v.to_be_bytes()
}

/// The FDT name of a node's font family (0 AXIS, 1 MiedingerMid, 2 Meidinger, 3 TrumpGothic, 4/5 Jupiter) and size.
pub fn font_name(family: u8, size: u8) -> String {
    let fam = ["axis", "miedingermid", "meidinger", "trumpgothic", "jupiter", "jupiter"][family.min(5) as usize];
    let sz = if (family, size) == (3, 19) { 184 } else { size as u32 };
    format!("{fam}_{sz}")
}

struct FontData {
    fdt: Fdt,
}

/// One decoded font texture page set: RGBA8 of `fontN.tex`.
struct FontTex {
    w: usize,
    px: Vec<u8>,
}

/// A decoded texture (RGBA8, straight alpha).
pub struct Decoded {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone)]
pub struct Rendered {
    pub image: Handle<Image>,
    pub size: UVec2,
}

/// Transparent margin around a rendered text (room for the edge).
pub const PAD: i32 = 2;

#[derive(Hash, PartialEq, Eq, Clone)]
struct TextKey {
    font: String,
    text: String,
    fill: [u8; 4],
    edge: [u8; 4],
    /// resampling factor in thousandths
    z: u32,
    /// edge width in physical pixels (1..=PAD)
    edge_px: i32,
}

#[derive(Hash, PartialEq, Eq, Clone)]
struct PartKey {
    uld: String,
    list: u32,
    part: u32,
    mul: [i16; 3],
    add: [i16; 3],
    hr: bool,
}

/// A clock has very few repeated strings over a whole fight. Keep the image on
/// the label that owns it. When the dimensions match, Bevy updates the texture
/// in place. A second label must never observe the first label's pixels.
#[derive(Component, Default)]
pub struct StreamingText(Option<Handle<Image>>);

impl StreamingText {
    fn write(&mut self, images: &mut Assets<Image>, mut image: Image) -> Handle<Image> {
        image.asset_usage = RenderAssetUsages::default();
        if let Some(h) = &self.0 {
            if let Some(mut slot) = images.get_mut(h) {
                *slot = image;
                return h.clone();
            }
        }
        let h = images.add(image);
        self.0 = Some(h.clone());
        h
    }
}

/// The timeline counts down the same few seconds on several rows. Sharing
/// those exact bitmaps avoids repeating the Gaussian blur for each occurrence.
#[derive(Default)]
struct TimerGlows {
    style: Option<(String, f32, f32, Glow)>,
    entries: HashMap<String, (Rendered, i32)>,
    pixels: u64,
}

impl TimerGlows {
    fn select(&mut self, font: &str, z: f32, sc: f32, glow: &Glow) {
        if self.style.as_ref().is_some_and(|(f, scale, screen, g)| f == font && *scale == z && *screen == sc && g == glow) {
            return;
        }
        self.entries.clear();
        self.pixels = 0;
        self.style = Some((font.to_owned(), z, sc, glow.clone()));
    }

    fn remember(&mut self, text: &str, bitmap: &(Rendered, i32)) {
        const PIXELS: u64 = 1024 * 1024; // ≤4 MiB of RGBA pixels at every interface scale.
        let size = bitmap.0.size;
        let area = u64::from(size.x) * u64::from(size.y);
        if area > PIXELS { return; }
        if self.entries.len() >= 256 || self.pixels + area > PIXELS {
            self.entries.clear();
            self.pixels = 0;
        }
        self.entries.insert(text.to_string(), bitmap.clone());
        self.pixels += area;
    }
}

#[derive(Resource)]
pub struct GameGfx {
    pub files: GameFiles,
    ulds: HashMap<String, Option<Arc<Uld>>>,
    fonts: HashMap<String, Option<FontData>>,
    font_tex: HashMap<usize, FontTex>,
    textures: HashMap<String, Option<Arc<Decoded>>>,
    texts: HashMap<TextKey, Option<Rendered>>,
    timer_glows: TimerGlows,
    parts: HashMap<PartKey, Option<Rendered>>,
    /// the high resolution (x2) textures are used (interface scale x device scale >= 1.5)
    pub hr: bool,
    /// physical pixels per logical unit of the layout (interface scale x the window's device scale)
    pub sc: f32,
    picts: HashMap<(char, u32, [u8; 4], [u8; 4]), Handle<Image>>,
}

impl Default for GameGfx {
    fn default() -> GameGfx {
        GameGfx::new(crate::ui::home::pack_root())
    }
}

fn image_of(w: u32, h: u32, rgba: Vec<u8>) -> Image {
    let mut img = Image::new(Extent3d { width: w, height: h, depth_or_array_layers: 1 }, TextureDimension::D2, rgba, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::RENDER_WORLD);
    img.sampler = ImageSampler::linear();
    img
}

/// Text bitmaps are laid on whole physical pixels (1:1): nearest sampling keeps a one pixel rounding slip from smearing.
fn nearest_image(w: u32, h: u32, rgba: Vec<u8>, _enlarged: bool) -> Image {
    let mut img = image_of(w, h, rgba);
    img.sampler = ImageSampler::nearest();
    img
}

/// An 8-bit mask resampled from `sw x sh` to `dw x dh`: area average when reducing (no pixel skipped), bilinear when
/// enlarging; each axis on its own.
fn resample_alpha(src: &[u8], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<u8> {
    // one axis: weights of the source samples each destination sample takes
    fn axis(sn: usize, dn: usize) -> Vec<Vec<(usize, f32)>> {
        let r = sn as f32 / dn as f32;
        (0..dn)
            .map(|d| {
                if r >= 1.0 {
                    let (a, b) = (d as f32 * r, (d + 1) as f32 * r);
                    let (i0, i1) = (a.floor() as usize, (b.ceil() as usize).min(sn));
                    (i0..i1).map(|i| (i, ((i + 1) as f32).min(b) - (i as f32).max(a))).filter(|w| w.1 > 0.0).map(|(i, w)| (i, w / r)).collect()
                } else {
                    let c = ((d as f32 + 0.5) * r - 0.5).clamp(0.0, (sn - 1) as f32);
                    let i = c.floor() as usize;
                    let f = c - i as f32;
                    let j = (i + 1).min(sn - 1);
                    vec![(i, 1.0 - f), (j, f)]
                }
            })
            .collect()
    }
    let (wx, wy) = (axis(sw, dw), axis(sh, dh));
    // horizontal pass, then vertical
    let mut mid = vec![0f32; dw * sh];
    for y in 0..sh {
        for (x, ws) in wx.iter().enumerate() {
            mid[y * dw + x] = ws.iter().map(|&(i, w)| src[y * sw + i] as f32 * w).sum();
        }
    }
    let mut out = vec![0u8; dw * dh];
    for (y, ws) in wy.iter().enumerate() {
        for x in 0..dw {
            let v: f32 = ws.iter().map(|&(j, w)| mid[j * dw + x] * w).sum();
            out[y * dw + x] = v.round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// FDT sizes of each font family (`font_name`): the sheets the game ships and the pack collects.
const FAMILIES: [(&str, &[u32]); 5] = [("axis", &[12, 14, 18, 36, 96]), ("miedingermid", &[10, 12, 14, 18, 36]), ("meidinger", &[16, 20, 40]), ("trumpgothic", &[184, 23, 34, 68]), ("jupiter", &[16, 20, 23, 45, 46, 90])];

/// Transport controls, fold arrows and selector arrows missing from the game fonts.
pub fn has_pictogram(c: char) -> bool {
    matches!(c, '\u{23EA}' | '\u{23EF}' | '\u{23E9}' | '\u{25B4}' | '\u{25BE}' | '\u{25C0}' | '\u{25B6}')
}

/// Whether the point (u, v) of the unit square (y down) is inside the pictogram `c`.
fn pictogram_covers(c: char, u: f32, v: f32) -> bool {
    // point in triangle by edge signs
    let tri = |a: (f32, f32), b: (f32, f32), p: (f32, f32), q: (f32, f32)| {
        let s = |p1: (f32, f32), p2: (f32, f32), p3: (f32, f32)| (p1.0 - p3.0) * (p2.1 - p3.1) - (p2.0 - p3.0) * (p1.1 - p3.1);
        let (d1, d2, d3) = (s(q, a, b), s(q, b, p), s(q, p, a));
        !((d1 < 0.0 || d2 < 0.0 || d3 < 0.0) && (d1 > 0.0 || d2 > 0.0 || d3 > 0.0))
    };
    match c {
        '\u{23EA}' | '\u{23E9}' => {
            let x = if c == '\u{23EA}' { 1.0 - u } else { u };
            tri((0.03, 0.10), (0.03, 0.90), (0.50, 0.50), (x, v))
                || tri((0.51, 0.10), (0.51, 0.90), (0.98, 0.50), (x, v))
        }
        '\u{23EF}' => tri((0.04, 0.1), (0.04, 0.9), (0.56, 0.5), (u, v)) || ((0.66..=0.78).contains(&u) || (0.84..=0.96).contains(&u)) && (0.1..=0.9).contains(&v),
        '\u{25B4}' => tri((0.1, 0.75), (0.9, 0.75), (0.5, 0.2), (u, v)),
        '\u{25BE}' => tri((0.1, 0.25), (0.9, 0.25), (0.5, 0.8), (u, v)),
        // the selector's step arrows
        '\u{25C0}' => tri((0.8, 0.1), (0.8, 0.9), (0.2, 0.5), (u, v)),
        '\u{25B6}' => tri((0.2, 0.1), (0.2, 0.9), (0.8, 0.5), (u, v)),
        _ => false,
    }
}

/// A string drawn for the screen it is shown on: the bitmap, its place and sizes in layout (logical) units.
#[derive(Clone)]
pub struct Fit {
    pub image: Handle<Image>,
    /// the bitmap with its margin, logical units (a whole number of physical pixels)
    pub size: Vec2,
    /// margin around the text in the bitmap, logical
    pub pad: f32,
    /// the text's own box (width of the line, line height times the lines), logical
    pub text: Vec2,
    /// Vertical centre of the font's visible body relative to the line-box centre, in logical units.
    pub optical_offset: Option<f32>,
}

impl GameGfx {
    pub fn new(root: String) -> GameGfx {
        let roots = vec![format!("{root}/common")];
        Self::with_files(GameFiles::new(root, roots))
    }

    fn with_files(files: GameFiles) -> GameGfx {
        GameGfx { files, ulds: HashMap::new(), fonts: HashMap::new(), font_tex: HashMap::new(), textures: HashMap::new(), texts: HashMap::new(), timer_glows: TimerGlows::default(), parts: HashMap::new(), hr: false, sc: 1.0, picts: HashMap::new() }
    }

    /// The sheet of the family of `font` to draw from, and the factor `z` (physical pixels per sheet pixel) it is resampled by.
    /// The layouts are in logical units, shown at `sc` physical pixels each, so the text must be `size x sc` physical pixels
    /// high. AtkFontManager::FontSet::PickFont (140651cb0) walks the descending sheets
    /// while size + 0.5 >= requested height. The largest is also the out-of-range fallback.
    pub fn pick_font(&self, font: &str) -> (String, f32) {
        let Some((fam, sz)) = font.rsplit_once('_') else { return (font.to_string(), 1.0) };
        let Ok(nominal) = sz.parse::<u32>() else { return (font.to_string(), 1.0) };
        let Some((_, sizes)) = FAMILIES.iter().find(|(f, _)| *f == fam) else { return (font.to_string(), 1.0) };
        // the FDT headers' own sizes: TrumpGothic_184 is 18.4 and AXIS_96 is 9.6 (not 96)
        let real = |s: u32| match (fam, s) {
            ("trumpgothic", 184) => 18.4,
            ("axis", 96) => 9.6,
            _ => s as f32,
        };
        let target = real(nominal) * self.sc;
        let by_size = |a: &u32, b: &u32| real(*a).total_cmp(&real(*b));
        let sheet = sizes.iter().copied().filter(|&s| real(s) + 0.5 >= target).min_by(by_size).or_else(|| sizes.iter().copied().max_by(by_size));
        let s = sheet.unwrap_or(nominal);
        (format!("{fam}_{s}"), target / real(s))
    }

    /// Centre of a reference glyph's ink in its FDT line box, scanned in the sheet.
    fn glyph_center(&mut self, font: &str, c: char) -> Option<f32> {
        let g = *self.font(font)?.fdt.glyph(c)?;
        if !self.page(g.texture_file()) {
            return None;
        }
        let tex = self.font_tex.get(&g.texture_file())?;
        let ch = g.channel();
        let (mut top, mut bot) = (i32::MAX, i32::MIN);
        for gy in 0..g.height as i32 {
            let ink = (0..g.width as usize).any(|gx| tex.px.get(((g.y as usize + gy as usize) * tex.w + g.x as usize + gx) * 4 + ch).copied().unwrap_or(0) > 100);
            if ink {
                top = top.min(gy);
                bot = bot.max(gy + 1);
            }
        }
        (top <= bot).then(|| g.offset_y as f32 + (top + bot) as f32 * 0.5)
    }

    /// `text` in the sheet [`GameGfx::pick_font`] chooses for `font`, ready to be laid on the screen.
    pub fn text_fit(&mut self, images: &mut Assets<Image>, font: &str, text: &str, fill: [u8; 4], edge: [u8; 4], stream: Option<&mut StreamingText>) -> Option<Fit> {
        self.text_fit_w(images, font, text, fill, edge, 1, stream)
    }

    /// [`Self::text_fit`] with an edge `edge_px` physical pixels wide (1..=[`PAD`]).
    pub fn text_fit_w(&mut self, images: &mut Assets<Image>, font: &str, text: &str, fill: [u8; 4], edge: [u8; 4], edge_px: i32, stream: Option<&mut StreamingText>) -> Option<Fit> {
        let (name, z) = self.pick_font(font);
        let r = self.text_image_m(images, &name, text, fill, edge, z, edge_px, stream)?;
        let sc = self.sc.max(0.1);
        let k = z / sc;
        // the bitmap is already at the physical size, with `PAD` physical pixels of margin
        let text_box = Vec2::new((r.size.x as i32 - 2 * PAD) as f32 / sc, (r.size.y as i32 - 2 * PAD) as f32 / sc);
        // Most labels are mixed-case. A lowercase reference keeps their body centred with a stable baseline as values change.
        let line_height = self.line_height(&name)? as f32;
        let optical_offset = self.glyph_center(&name, 'x').or_else(|| self.glyph_center(&name, 'H')).map(|y| (y - line_height * 0.5) * k);
        Some(Fit { image: r.image, size: Vec2::new(r.size.x as f32 / sc, r.size.y as f32 / sc), pad: PAD as f32 / sc, text: text_box, optical_offset })
    }

    /// A pictogram the game's fonts have no glyph for, as a fitted bitmap 0.85 line high in `font` (as drawn at this scale), in `fill` with the text's `edge`. Shapes are in a unit square (see [`pictogram_covers`]); the bitmap is
    /// rasterised at the physical size, so it is sharp like the text.
    pub fn pictogram_fit(&mut self, images: &mut Assets<Image>, c: char, font: &str, fill: [u8; 4], edge: [u8; 4]) -> Option<Fit> {
        let (name, z) = self.pick_font(font);
        // about the height of the line (an icon, not a letter: the capitals' height made it a speck)
        let s = ((self.line_height(&name)? as f32 * z * 0.85).round() as u32).max(6);
        let sc = self.sc.max(0.1);
        let key = (c, s, fill, edge);
        let handle = match self.picts.get(&key) {
            Some(h) => h.clone(),
            None => {
                let n = (s as i32 + 2 * PAD) as usize;
                let mut cov = vec![0f32; n * n];
                const SS: i32 = 4;
                for y in 0..n as i32 {
                    for x in 0..n as i32 {
                        let mut hit = 0;
                        for sy in 0..SS {
                            for sx in 0..SS {
                                let u = ((x - PAD) as f32 + (sx as f32 + 0.5) / SS as f32) / s as f32;
                                let v = ((y - PAD) as f32 + (sy as f32 + 0.5) / SS as f32) / s as f32;
                                if pictogram_covers(c, u, v) {
                                    hit += 1;
                                }
                            }
                        }
                        cov[y as usize * n + x as usize] = hit as f32 / (SS * SS) as f32;
                    }
                }
                let mut out = vec![0u8; n * n * 4];
                for y in 0..n as i32 {
                    for x in 0..n as i32 {
                        let cv = cov[y as usize * n + x as usize];
                        let mut d = cv;
                        for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                            let (nx, ny) = (x + dx, y + dy);
                            if nx >= 0 && ny >= 0 && nx < n as i32 && ny < n as i32 {
                                d = d.max(cov[ny as usize * n + nx as usize]);
                            }
                        }
                        let ea = d * edge[3] as f32 / 255.0;
                        let fa = cv * fill[3] as f32 / 255.0;
                        let oa = fa + ea * (1.0 - fa);
                        let o = &mut out[(y as usize * n + x as usize) * 4..][..4];
                        if oa > 0.0 {
                            for k in 0..3 {
                                o[k] = ((fill[k] as f32 * fa + edge[k] as f32 * ea * (1.0 - fa)) / oa).round() as u8;
                            }
                        }
                        o[3] = (oa * 255.0).round() as u8;
                    }
                }
                let h = images.add(nearest_image(n as u32, n as u32, out, false));
                self.picts.insert(key, h.clone());
                h
            }
        };
        let total = (s as i32 + 2 * PAD) as f32;
        Some(Fit { image: handle, size: Vec2::splat(total / sc), pad: PAD as f32 / sc, text: Vec2::splat(s as f32 / sc), optical_offset: Some(0.0) })
    }

    /// Width in layout units of `text` as drawn for `font` at this scale (the sheet [`GameGfx::pick_font`] chooses, not the
    /// nominal one); None until the font is loaded.
    pub fn drawn_width(&mut self, font: &str, text: &str) -> Option<f32> {
        let (name, z) = self.pick_font(font);
        let sc = self.sc.max(0.1);
        Some(self.font(&name)?.fdt.layout(text).1 as f32 * z / sc)
    }

    /// `text` cut with an ellipsis so that it is drawn at most `room` layout units wide in `font`.
    pub fn ellipsize(&mut self, font: &str, text: &str, room: f32) -> String {
        match self.drawn_width(font, text) {
            Some(w) if w > room => {}
            _ => return text.to_string(),
        }
        let dots = if self.covers(&self.pick_font(font).0, "\u{2026}") == Some(true) { "\u{2026}" } else { "..." };
        let mut cut: Vec<char> = text.chars().collect();
        while !cut.is_empty() {
            cut.pop();
            let s: String = cut.iter().collect::<String>().trim_end().to_string() + dots;
            if self.drawn_width(font, &s).is_some_and(|w| w <= room) {
                return s;
            }
        }
        String::new()
    }

    /// The parsed ULD `ui/uld/<name>.uld` once loaded.
    pub fn uld(&mut self, name: &str) -> Option<Arc<Uld>> {
        let key = name.to_ascii_lowercase();
        if let Some(u) = self.ulds.get(&key) {
            return u.clone();
        }
        let b = self.files.get(&format!("ui/uld/{key}.uld"))?;
        let u = Uld::parse(&b).map_err(|e| warn!("XIVSIM_UI uld {key}: {e}")).ok().map(Arc::new);
        self.ulds.insert(key, u.clone());
        u
    }

    fn font(&mut self, name: &str) -> Option<&FontData> {
        if !self.fonts.contains_key(name) {
            let b = self.files.get(&format!("common/font/{name}.fdt"))?;
            let f = Fdt::parse(&b).map_err(|e| warn!("XIVSIM_UI font {name}: {e}")).ok().map(|fdt| FontData { fdt });
            self.fonts.insert(name.to_string(), f);
        }
        self.fonts.get(name)?.as_ref()
    }

    /// Font texture `font{file+1}.tex`, decoded (asked for when missing).
    fn page(&mut self, file: usize) -> bool {
        if self.font_tex.contains_key(&file) {
            return true;
        }
        let Some(b) = self.files.get(&format!("common/font/font{}.tex", file + 1)) else { return false };
        match TexFile::parse(&b).and_then(|t| t.decode_rgba8(0).map(|px| (t.width() as usize, px))) {
            Ok((w, px)) => {
                self.font_tex.insert(file, FontTex { w, px });
                true
            }
            Err(e) => {
                warn!("XIVSIM_UI font texture {file}: {e}");
                false
            }
        }
    }

    /// `text` drawn with the game font `font_name` in `fill` with a 1 px `edge`, as an RGBA image with [`PAD`] of margin;
    /// None until the font files are loaded. The glyph coverage is resampled by `z` (area filter when reducing, linear when
    /// enlarging, never repeated pixels) before the margin and the 1 px edge are added, so the edge stays one physical pixel.
    pub fn text_image_m(&mut self, images: &mut Assets<Image>, font: &str, text: &str, fill: [u8; 4], edge: [u8; 4], z: f32, edge_px: i32, stream: Option<&mut StreamingText>) -> Option<Rendered> {
        let edge_px = edge_px.clamp(1, PAD);
        let key = stream.is_none().then(|| TextKey { font: font.to_string(), text: text.to_string(), fill, edge, z: (z * 1000.0).round() as u32, edge_px });
        if let Some(r) = key.as_ref().and_then(|k| self.texts.get(k)) {
            return r.clone();
        }
        let (cov, rw, rh) = self.coverage(font, text, z)?;
        let (w, h) = (rw + 2 * PAD, rh + 2 * PAD);
        let cov = {
            let mut padded = vec![0u8; (w * h) as usize];
            for y in 0..rh {
                let (s, d) = ((y * rw) as usize, ((y + PAD) * w + PAD) as usize);
                padded[d..d + rw as usize].copy_from_slice(&cov[s..s + rw as usize]);
            }
            padded
        };
        let mut out = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let c = cov[(y * w + x) as usize] as f32 / 255.0;
                let mut d = 0f32;
                // the edge: the coverage dilated by `edge_px` (a square, corners of the 2 px ring left out so it stays round)
                for dy in -edge_px..=edge_px {
                    for dx in -edge_px..=edge_px {
                        if (dx, dy) == (0, 0) || (edge_px > 1 && dx.abs() == edge_px && dy.abs() == edge_px) {
                            continue;
                        }
                        let (nx, ny) = (x + dx, y + dy);
                        if nx >= 0 && ny >= 0 && nx < w && ny < h {
                            d = d.max(cov[(ny * w + nx) as usize] as f32 / 255.0);
                        }
                    }
                }
                let d = d.max(c);
                let ea = d * edge[3] as f32 / 255.0;
                let fa = c * fill[3] as f32 / 255.0;
                let oa = fa + ea * (1.0 - fa);
                let o = &mut out[((y * w + x) * 4) as usize..][..4];
                if oa > 0.0 {
                    for k in 0..3 {
                        o[k] = ((fill[k] as f32 * fa + edge[k] as f32 * ea * (1.0 - fa)) / oa).round() as u8;
                    }
                }
                o[3] = (oa * 255.0).round() as u8;
            }
        }
        let bitmap = nearest_image(w as u32, h as u32, out, z != 1.0);
        let image = match stream {
            Some(s) => s.write(images, bitmap),
            None => images.add(bitmap),
        };
        let r = Rendered { image, size: UVec2::new(w as u32, h as u32) };
        if let Some(key) = key {
            // Static labels keep their own handles even if this cache is cleared.
            if self.texts.len() >= 4000 { self.texts.clear(); }
            self.texts.insert(key, Some(r.clone()));
        }
        Some(r)
    }

    /// Glyph coverage of `text` in the FDT sheet `font`, resampled by `z` to the physical size: `(alpha, width, height)`,
    /// no margin. None until the font files are loaded.
    fn coverage(&mut self, font: &str, text: &str, z: f32) -> Option<(Vec<u8>, i32, i32)> {
        let fdt = self.font(font)?.fdt.clone();
        let (placed, width) = fdt.layout(text);
        let mut need: Vec<usize> = placed.iter().map(|p| fdt.glyphs[p.glyph].texture_file()).collect();
        need.sort_unstable();
        need.dedup();
        let mut all = true;
        for f in &need {
            all &= self.page(*f);
        }
        if !all {
            return None;
        }
        let lines = text.split('\n').count() as i32;
        // the pen's end is where the next glyph would start: a glyph whose `next_offset_x` is negative (the f's hook) reaches
        // past it, so the bitmap is as wide as the ink, or the overhang is cut off
        let ink = placed.iter().map(|p| p.x + fdt.glyphs[p.glyph].width as i32).max().unwrap_or(0);
        let (w, h) = (width.max(ink).max(1), (fdt.line_height as i32 * lines).max(1));
        let mut cov = vec![0u8; (w * h) as usize];
        for p in &placed {
            let g = fdt.glyphs[p.glyph];
            let Some(tex) = self.font_tex.get(&g.texture_file()) else { continue };
            let ch = g.channel();
            for gy in 0..g.height as i32 {
                for gx in 0..g.width as i32 {
                    let (tx, ty) = (g.x as usize + gx as usize, g.y as usize + gy as usize);
                    let a = tex.px.get((ty * tex.w + tx) * 4 + ch).copied().unwrap_or(0);
                    let (x, y) = (p.x + gx, p.y + gy);
                    if x < 0 || y < 0 || x >= w || y >= h {
                        continue;
                    }
                    let c = &mut cov[(y * w + x) as usize];
                    *c = (*c).max(a);
                }
            }
        }
        let (rw, rh) = if (z - 1.0).abs() < 1e-3 { (w, h) } else { (((w as f32 * z).round() as i32).max(1), ((h as f32 * z).round() as i32).max(1)) };
        let cov = if (rw, rh) == (w, h) { cov } else { resample_alpha(&cov, w as usize, h as usize, rw as usize, rh as usize) };
        Some((cov, rw, rh))
    }

    /// [`Self::text_fit`] with a blurred halo instead of the edge (a CSS `text-shadow` list: `glow.shadows` offsets and
    /// `glow.blur` the CSS blur radius, in layout units, so a Gaussian of sigma blur / 2; both scaled by the final scale,
    /// sharp at any scale) and no outline. The bitmap carries the halo's margin instead of [`PAD`].
    pub fn text_glow_fit(&mut self, images: &mut Assets<Image>, font: &str, text: &str, fill: [u8; 4], glow: &Glow) -> Option<Fit> {
        let (name, z) = self.pick_font(font);
        let sc = self.sc.max(0.1);
        let timer = fill == glow.fill && !text.is_empty() && text.len() <= 8
            && text.bytes().all(|c| c.is_ascii_digit() || matches!(c, b',' | b'.' | b':'));
        let (r, m) = if timer {
            self.timer_glows.select(&name, z, sc, glow);
            if let Some(bitmap) = self.timer_glows.entries.get(text) {
                bitmap.clone()
            } else {
                let bitmap = self.glow_image(images, &name, text, fill, glow, z)?;
                self.timer_glows.remember(text, &bitmap);
                bitmap
            }
        } else {
            self.glow_image(images, &name, text, fill, glow, z)?
        };
        let text_box = Vec2::new((r.size.x as i32 - 2 * m) as f32 / sc, (r.size.y as i32 - 2 * m) as f32 / sc);
        Some(Fit { image: r.image, size: Vec2::new(r.size.x as f32 / sc, r.size.y as f32 / sc), pad: m as f32 / sc, text: text_box, optical_offset: None })
    }

    /// The text in `fill` over its blurred halo, as one RGBA image; returns it with its margin in physical pixels (the
    /// text's origin is at (margin, margin)). The shadows are composited like the browser does (each one over the
    /// previous, all under the text). None until the font files are loaded.
    fn glow_image(&mut self, images: &mut Assets<Image>, font: &str, text: &str, fill: [u8; 4], glow: &Glow, z: f32) -> Option<(Rendered, i32)> {
        let (color, blur, shadows) = (glow.color, glow.blur, &glow.shadows);
        let (cov, rw, rh) = self.coverage(font, text, z)?;
        let sc = self.sc.max(0.1);
        let sigma = (blur * sc / 2.0).max(0.01);
        let half = (sigma * 3.0).ceil() as i32;
        let offs: Vec<(i32, i32)> = shadows.iter().map(|(x, y)| ((x * sc).round() as i32, (y * sc).round() as i32)).collect();
        let reach = offs.iter().map(|(x, y)| x.abs().max(y.abs())).max().unwrap_or(0);
        // faux bold: the coverage dilated by `glow.bold` layout units (physical radius, fractions blend), so it stays
        // proportional to the final scale and sharp at any resolution; the halo follows the thickened glyphs
        let bold = (glow.bold * sc).max(0.0);
        let br = bold.ceil() as i32;
        let m = half + reach + br + 1;
        let (w, h) = (rw + 2 * m, rh + 2 * m);
        let (wu, hu) = (w as usize, h as usize);
        let mut plane = vec![0f32; wu * hu];
        for y in 0..rh {
            for x in 0..rw {
                plane[((y + m) * w + x + m) as usize] = cov[(y * rw + x) as usize] as f32 / 255.0;
            }
        }
        if br > 0 {
            let src = plane.clone();
            for y in 0..h {
                for x in 0..w {
                    let mut a = 0f32;
                    for dy in -br..=br {
                        for dx in -br..=br {
                            let wt = (bold - ((dx * dx + dy * dy) as f32).sqrt() + 1.0).clamp(0.0, 1.0);
                            if wt <= 0.0 {
                                continue;
                            }
                            let (nx, ny) = (x + dx, y + dy);
                            if nx >= 0 && ny >= 0 && nx < w && ny < h {
                                a = a.max(src[(ny * w + nx) as usize] * wt);
                            }
                        }
                    }
                    plane[(y * w + x) as usize] = a;
                }
            }
        }
        let body = plane.clone();
        // separable Gaussian
        let kernel: Vec<f32> = {
            let k: Vec<f32> = (-half..=half).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
            let s: f32 = k.iter().sum();
            k.into_iter().map(|v| v / s).collect()
        };
        let mut tmp = vec![0f32; wu * hu];
        for y in 0..hu {
            for x in 0..wu {
                let mut a = 0.0;
                for (i, k) in kernel.iter().enumerate() {
                    let nx = x as i32 + i as i32 - half;
                    if nx >= 0 && nx < w {
                        a += k * plane[y * wu + nx as usize];
                    }
                }
                tmp[y * wu + x] = a;
            }
        }
        for y in 0..hu {
            for x in 0..wu {
                let mut a = 0.0;
                for (i, k) in kernel.iter().enumerate() {
                    let ny = y as i32 + i as i32 - half;
                    if ny >= 0 && ny < h {
                        a += k * tmp[ny as usize * wu + x];
                    }
                }
                plane[y * wu + x] = a;
            }
        }
        let ca = color[3] as f32 / 255.0;
        let mut out = vec![0u8; wu * hu * 4];
        for y in 0..h {
            for x in 0..w {
                let mut keep = 1.0f32;
                for (ox, oy) in &offs {
                    let (sx, sy) = (x - ox, y - oy);
                    if sx >= 0 && sy >= 0 && sx < w && sy < h {
                        keep *= 1.0 - plane[(sy * w + sx) as usize] * ca;
                    }
                }
                let ga = 1.0 - keep;
                let c = body[(y * w + x) as usize];
                let fa = c * fill[3] as f32 / 255.0;
                let oa = fa + ga * (1.0 - fa);
                let o = &mut out[((y * w + x) * 4) as usize..][..4];
                if oa > 0.0 {
                    for k in 0..3 {
                        o[k] = ((fill[k] as f32 * fa + color[k] as f32 * ga * (1.0 - fa)) / oa).round() as u8;
                    }
                }
                o[3] = (oa * 255.0).round() as u8;
            }
        }
        Some((Rendered { image: images.add(nearest_image(w as u32, h as u32, out, z != 1.0)), size: UVec2::new(w as u32, h as u32) }, m))
    }

    /// Width of `text` in the font, pixels (None until the font is loaded).
    pub fn text_width(&mut self, font: &str, text: &str) -> Option<i32> {
        Some(self.font(font)?.fdt.layout(text).1)
    }

    /// True when every character of `text` has a glyph in the font (spaces and line breaks aside); None until it is loaded.
    /// The game fonts have no arrows, symbols or pad glyphs: such a text falls back on the kit's font.
    pub fn covers(&mut self, font: &str, text: &str) -> Option<bool> {
        let f = &self.font(font)?.fdt;
        Some(text.chars().all(|c| c.is_whitespace() || f.glyph(c).is_some()))
    }

    /// Width in px of `text` as the theme draws it: with the FDT font of `style` when the theme is a game theme (the
    /// screens that size a box to its label measure with this, not with the kit font). None for the kit's own fonts
    /// or while the font files load.
    pub fn measure(&mut self, theme: &super::theme::Theme, style: super::text::Style, text: &str) -> Option<f32> {
        let skin = theme.game.filter(|_| available())?;
        self.drawn_width(&skin.font(style).name(), text)
    }

    /// Whether the theme's font of `style` draws `c` (true for the kit's own fonts, which carry the symbols we use).
    pub fn draws(&mut self, theme: &super::theme::Theme, style: super::text::Style, c: char) -> bool {
        match theme.game.filter(|_| available()) {
            Some(skin) => self.covers(&skin.font(style).name(), &c.to_string()).unwrap_or(true),
            None => true,
        }
    }

    /// Pixels under the baseline in a line of the font (line height less ascent, both from the FDT header).
    pub fn descent(&mut self, font: &str) -> Option<i32> {
        let f = &self.font(font)?.fdt;
        Some(f.line_height as i32 - f.ascent as i32)
    }

    pub fn line_height(&mut self, font: &str) -> Option<i32> {
        Some(self.font(font)?.fdt.line_height as i32)
    }

    // -----------------------------------------------------------------------------------------------------------------
    // parts

    fn texture(&mut self, path: &str) -> Option<Arc<Decoded>> {
        let key = path.to_ascii_lowercase();
        if let Some(t) = self.textures.get(&key) {
            return t.clone();
        }
        let b = self.files.get(&key)?;
        let t = TexFile::parse(&b).and_then(|t| t.decode_rgba8(0).map(|rgba| Decoded { w: t.width(), h: t.height(), rgba })).map_err(|e| warn!("XIVSIM_UI texture {key}: {e}")).ok().map(Arc::new);
        self.textures.insert(key, t.clone());
        t
    }

    /// Part `part` of list `list` of the ULD, cut out of its atlas (the `_hr1` texture, x2, when `self.hr` and it exists),
    /// with the node's multiply (percent) and add colours baked in. The returned size is in the layout's own pixels.
    pub fn part_image(&mut self, images: &mut Assets<Image>, uld_name: &str, list: u32, part: u32, mul: [i16; 3], add: [i16; 3]) -> Option<Rendered> {
        let key = PartKey { uld: uld_name.to_ascii_lowercase(), list, part, mul, add, hr: self.hr };
        if let Some(r) = self.parts.get(&key) {
            return r.clone();
        }
        let uld = self.uld(uld_name)?;
        let p = *uld.part(list, part)?;
        let path = uld.asset(p.asset_id)?.path.clone();
        let stem = path.strip_suffix(".tex").or_else(|| path.strip_suffix(".TEX")).unwrap_or(&path).to_string();
        let hr_path = format!("{stem}_hr1.tex");
        let (tex, k) = if self.hr {
            match self.texture(&hr_path) {
                Some(t) => (t, 2u32),
                None if self.files.missing(&hr_path) => (self.texture(&format!("{stem}.tex"))?, 1),
                None => return None,
            }
        } else {
            (self.texture(&format!("{stem}.tex"))?, 1)
        };
        let (u0, v0, w, h) = (p.u as u32 * k, p.v as u32 * k, p.w as u32 * k, p.h as u32 * k);
        let mut out = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let (sx, sy) = (u0 + x, v0 + y);
                if sx >= tex.w || sy >= tex.h {
                    continue;
                }
                let s = &tex.rgba[((sy * tex.w + sx) * 4) as usize..][..4];
                let o = &mut out[((y * w + x) * 4) as usize..][..4];
                for c in 0..3 {
                    o[c] = (s[c] as i32 * mul[c] as i32 / 100 + add[c] as i32).clamp(0, 255) as u8;
                }
                o[3] = s[3];
            }
        }
        let r = Rendered { image: images.add(image_of(w, h, out)), size: UVec2::new(p.w as u32, p.h as u32) };
        self.parts.insert(key, Some(r.clone()));
        Some(r)
    }

    /// Where the solid body of a part lies vertically, as the fraction of the part's height at its centre: the rows of its
    /// middle column that are opaque (the art of a button has a highlight line above and a shadow below the pill, so its
    /// body is not centred in the part). None until the atlas is loaded.
    pub fn body_center(&mut self, uld_name: &str, list: u32, part: u32) -> Option<f32> {
        let uld = self.uld(uld_name)?;
        let p = *uld.part(list, part)?;
        let path = uld.asset(p.asset_id)?.path.to_ascii_lowercase();
        let tex = self.texture(&path)?;
        let x = p.u as u32 + p.w as u32 / 2;
        let rows: Vec<u32> = (0..p.h as u32).filter(|y| tex.rgba.get((((p.v as u32 + y) * tex.w + x) * 4 + 3) as usize).copied().unwrap_or(0) >= 250).collect();
        let (a, b) = (*rows.first()?, *rows.last()?);
        Some((a + b + 1) as f32 / 2.0 / p.h as f32)
    }

    /// Where the colored body of a part lies horizontally, as (left, width) in the layout's pixels: the columns of the
    /// part (x1 atlas) holding a pixel of alpha >= 128. A gauge's art has transparent margins (the enemy list's HP fill,
    /// 60 wide, is colored from x 4 to x 56 only), so a share of its width is not a share of its content. None until
    /// the atlas is loaded.
    pub fn colored_span(&mut self, uld_name: &str, list: u32, part: u32) -> Option<(f32, f32)> {
        let uld = self.uld(uld_name)?;
        let p = *uld.part(list, part)?;
        let path = uld.asset(p.asset_id)?.path.to_ascii_lowercase();
        let tex = self.texture(&path)?;
        let cols: Vec<u32> = (0..p.w as u32)
            .filter(|x| (0..p.h as u32).any(|y| tex.rgba.get((((p.v as u32 + y) * tex.w + p.u as u32 + x) * 4 + 3) as usize).copied().unwrap_or(0) >= 128))
            .collect();
        let (a, b) = (*cols.first()?, *cols.last()?);
        Some((a as f32, (b + 1 - a) as f32))
    }

    /// Source size of a part in the layout's pixels, whether or not its texture is loaded yet.
    pub fn part_size(&mut self, uld_name: &str, list: u32, part: u32) -> Option<UVec2> {
        let uld = self.uld(uld_name)?;
        let p = uld.part(list, part)?;
        Some(UVec2::new(p.w as u32, p.h as u32))
    }
}

/// Use the board's pack before starting a fight. A direct launch or a guest
/// switches to the active fight's roots as soon as its archive has mounted.
/// Keep the same source through loading screens and the character creator.
fn sync_sources(
    mut gfx: ResMut<GameGfx>,
    st: Option<Res<crate::game::Static>>,
    opts: Option<Res<crate::game::Opts>>,
    packs: Option<Res<crate::ui::home::Packs>>,
    pick: Option<Res<crate::ui::home::Pick>>,
    mut last: Local<Option<(String, Option<String>, usize)>>,
    mut texts: Query<&mut GameText>,
    mut images: Query<&mut UldImage>,
) {
    let active = st.as_ref().zip(opts.as_ref()).map(|(st, opts)| (opts.0.pack.as_str(), st.pack.base_id.as_deref()))
        .or_else(|| {
            let (loc, pack, _) = packs.as_ref()?.list.get(pick.as_ref()?.pack)?;
            Some((loc.as_str(), pack.base_id.as_deref()))
        });
    #[cfg(not(target_arch = "wasm32"))]
    let revision = crate::game::gamedir_source::ui_revision();
    #[cfg(target_arch = "wasm32")]
    let revision = crate::game::webio::ui_revision();
    if let Some((loc, base, old)) = last.as_ref() {
        if *old == revision && active.is_none_or(|(l, b)| l == loc && b == base.as_deref()) {
            return;
        }
    }

    let root = gfx.files.root.clone();
    let (loc, base) = active.map(|(loc, base)| (loc.to_string(), base.map(str::to_string)))
        .or_else(|| last.as_ref().map(|(l, b, _)| (l.clone(), b.clone())))
        .unwrap_or_else(|| (format!("{root}/common"), None));
    let roots = xivsim_pack::xpk::layer_roots(&loc, base.as_deref());
    #[cfg(not(target_arch = "wasm32"))]
    {
        // layer_roots marks the last layer as eligible for installation reads.
        // file_exists and read_file therefore use exactly the same priority.
        let ok = has_art(|path| roots.iter().any(|r| xivsim_pack::xpk::file_exists(&format!("{r}/game/{path}"))));
        AVAIL.store(if ok { 1 } else { 2 }, Ordering::Relaxed);
    }
    #[cfg(target_arch = "wasm32")]
    {
        let ok = crate::game::webio::has_ui() || has_art(|path| roots.iter().any(|r| {
            let full = format!("{r}/game/{path}");
            let Some((url, name)) = xivsim_pack::xpk::virtual_split(&full) else { return false };
            xivsim_pack::xpk_remote::registered(url).is_some_and(|a| a.has(name.trim_start_matches('/')))
        }));
        MOUNTED.store(ok as u8, Ordering::Relaxed);
    }
    // Drop decoded assets and negative entries together. Outstanding reads
    // own the previous inbox and cannot populate the replacement cache.
    *gfx = GameGfx::with_files(GameFiles::new(root, roots));
    *last = Some((loc, base, revision));
    for mut text in &mut texts { text.drawn = None; }
    for mut image in &mut images { image.drawn = None; }
    info!("XIVSIM_UI game interface available: {}", available());
}

/// Drain requested files and update the logical-to-physical scale.
pub fn pump(mut gfx: ResMut<GameGfx>, scale: Res<UiScale>, windows: Query<&Window, With<bevy::window::PrimaryWindow>>) {
    gfx.files.drain();
    let dpr = windows.single().map(|w| w.scale_factor()).unwrap_or(1.0);
    // the game ships the art twice (x1 and `_hr1`, x2): above one physical pixel per layout unit the x2 file is reduced,
    // the x1 file is never stretched (before: x2 only from 1.5, so 1.0 < scale < 1.5 stretched the x1 atlas)
    let hr = scale.0 * dpr > 1.001;
    if (gfx.sc - scale.0 * dpr).abs() > 1e-4 {
        gfx.sc = scale.0 * dpr;
    }
    if gfx.hr != hr {
        gfx.hr = hr;
        // baked parts are per resolution: images already shown re-resolve through `UldImage`
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// components: text and images drawn from the game's art

/// A text in a game font. The entity is the box; its child holds the image. `size: None` = the box takes the text's size.
#[derive(Component, Clone)]
pub struct GameText {
    pub font: String,
    pub text: String,
    pub color: u32,
    pub edge: u32,
    /// 0..8 (top-left, top, top-right, left, centre, right, bottom-left, bottom, bottom-right) inside a fixed-size box
    pub align: u8,
    pub tint: Color,
    /// Dynamic target colours set by the addon instead of the ULD's static UIColor ids.
    pub paint: Option<([u8; 3], [u8; 3])>,
    drawn: Option<(String, String, TextStyleKey)>,
    img: Option<Entity>,
    /// the box has its own size (a ULD node): the text is aligned inside it; else the box fits the text
    pub fixed: bool,
    /// width of the edge in physical pixels (1, or up to [`PAD`] for a text that must stay legible over others)
    pub edge_px: u8,
    /// a text drawn in `Glow::fill` over a blurred halo instead of in the palette colour with an outline (`color`,
    /// `edge` and `edge_px` are then unused)
    pub glow: Option<Glow>,
}

#[derive(Clone, PartialEq)]
struct TextStyleKey {
    fill: [u8; 4],
    edge: [u8; 4],
    edge_px: u8,
    scale: f32,
    bounds: Option<(Val, Val, u8)>,
}

/// A text-shadow halo: the text's own colour, the halo's colour, the CSS blur radius and the offsets of the shadows,
/// all sizes in layout units (see [`GameGfx::text_glow_fit`]).
#[derive(Clone, PartialEq)]
pub struct Glow {
    pub fill: [u8; 4],
    pub color: [u8; 4],
    pub blur: f32,
    pub shadows: Vec<(f32, f32)>,
    /// faux bold: radius, in layout units, the glyph coverage is thickened by (0 = the font's own weight)
    pub bold: f32,
}

impl GameText {
    pub fn new(font: &str, text: impl Into<String>, color: u32, edge: u32) -> GameText {
        GameText { font: font.to_string(), text: text.into(), color, edge, align: 0, tint: Color::WHITE, paint: None, drawn: None, img: None, fixed: false, edge_px: 1, glow: None }
    }

    pub fn set(&mut self, text: &str) {
        if self.text != text {
            self.text = text.to_string();
        }
    }
}

/// Draws the texts whose string changed (and the ones still waiting for their font files).
pub fn texts(mut gfx: ResMut<GameGfx>, mut images: ResMut<Assets<Image>>, mut q: Query<(Entity, &mut GameText, &mut Node)>, mut nodes: Query<&mut Node, Without<GameText>>, mut commands: Commands) {
    for (e, mut t, mut node) in &mut q {
        let mut fill = ui_color(t.color);
        let mut edge = ui_color(t.edge);
        if let Some((ink, outline)) = t.paint {
            fill[..3].copy_from_slice(&ink);
            edge[..3].copy_from_slice(&outline);
        }
        let a = t.tint.to_srgba();
        fill = [(fill[0] as f32 * a.red) as u8, (fill[1] as f32 * a.green) as u8, (fill[2] as f32 * a.blue) as u8, (fill[3] as f32 * a.alpha) as u8];
        edge[3] = (edge[3] as f32 * a.alpha) as u8;
        let style = TextStyleKey { fill, edge, edge_px: t.edge_px, scale: gfx.sc, bounds: t.fixed.then_some((node.width, node.height, t.align)) };
        if t.img.is_some() && t.drawn.as_ref().is_some_and(|(text, font, old)| text == &t.text && font == &t.font && old == &style) {
            continue;
        }
        let key = Some((t.text.clone(), t.font.clone(), style));
        let r = if t.text.is_empty() {
            None
        } else if let Some(g) = &t.glow {
            gfx.text_glow_fit(&mut images, &t.font, &t.text, g.fill, g)
        } else {
            gfx.text_fit_w(&mut images, &t.font, &t.text, fill, edge, t.edge_px as i32, None)
        };
        let img = match t.img {
            Some(i) => i,
            None => {
                let i = commands.spawn((ImageNode::default(), Node { position_type: PositionType::Absolute, ..default() }, ChildOf(e))).id();
                t.img = Some(i);
                // the image exists from the next frame only: its box (position, size) can be written then, not now (a text
                // first set to a non-empty string was left at the box's corner, e.g. a right-aligned value at its left)
                if !t.text.is_empty() {
                    continue;
                }
                i
            }
        };
        if t.text.is_empty() {
            commands.entity(img).try_insert(ImageNode::default());
            t.drawn = key;
            if !t.fixed {
                node.width = px(0);
            }
            continue;
        }
        let Some(r) = r else { continue };
        let (w, h) = (r.size.x, r.size.y);
        let (tw, th) = (r.text.x, r.text.y);
        let pad = r.pad;
        let (left, top) = if t.fixed {
            let (bw, bh) = match (node.width, node.height) {
                (Val::Px(a), Val::Px(b)) => (a, b),
                _ => (tw, th),
            };
            let ax = match t.align % 3 {
                0 => 0.0,
                1 => (bw - tw) / 2.0,
                _ => bw - tw,
            };
            let ay = match t.align / 3 {
                0 => 0.0,
                1 => (bh - th) / 2.0,
                _ => bh - th,
            };
            (ax - pad, ay - pad)
        } else {
            node.width = px(tw);
            node.height = px(th);
            (-pad, -pad)
        };
        if let Ok(mut n) = nodes.get_mut(img) {
            n.left = px(left);
            n.top = px(top);
            n.width = px(w);
            n.height = px(h);
        }
        commands.entity(img).try_insert(ImageNode::new(r.image));
        t.drawn = key;
    }
}

/// An image / nine-grid of a ULD part on this node (the node's size is the layout's). Resolved when the atlas is loaded
/// and again when the resolution changes.
#[derive(Component, Clone)]
pub struct UldImage {
    pub uld: String,
    pub list: u32,
    pub part: u32,
    /// nine-grid borders (top, bottom, left, right) in the layout's pixels
    pub nine: Option<[i16; 4]>,
    pub mul: [i16; 3],
    pub add: [i16; 3],
    pub alpha: f32,
    /// last resolution drawn (None = not yet)
    pub drawn: Option<bool>,
    pub flip_x: bool,
    /// Share of the part's width shown, from its left edge (1 = all). A gauge fill is cut there, not squeezed: the node
    /// is as wide as the share of the part (the caller sizes it), the part's texels are drawn 1:1 from the left edge.
    pub crop_x: f32,
    /// last crop drawn
    pub drawn_crop: f32,
}

impl UldImage {
    pub fn new(uld: &str, list: u32, part: u32) -> UldImage {
        UldImage { uld: uld.to_string(), list, part, nine: None, mul: [100; 3], add: [0; 3], alpha: 1.0, drawn: None, flip_x: false, crop_x: 1.0, drawn_crop: 1.0 }
    }
}

pub fn images(mut gfx: ResMut<GameGfx>, mut imgs: ResMut<Assets<Image>>, mut q: Query<(&mut UldImage, &mut ImageNode)>) {
    let hr = gfx.hr;
    for (mut u, mut node) in &mut q {
        if u.drawn == Some(hr) && u.drawn_crop == u.crop_x {
            continue;
        }
        let Some(r) = gfx.part_image(&mut imgs, &u.uld, u.list, u.part, u.mul, u.add) else { continue };
        let k = if hr { 2.0 } else { 1.0 };
        node.rect = (u.crop_x < 1.0).then(|| Rect::new(0.0, 0.0, (r.size.x as f32 * k * u.crop_x).max(1.0), r.size.y as f32 * k));
        u.drawn_crop = u.crop_x;
        node.image = r.image;
        node.color = Color::srgba(1.0, 1.0, 1.0, u.alpha);
        node.flip_x = u.flip_x;
        node.image_mode = match u.nine {
            Some([t, b, l, rr]) => {
                use bevy::ui::widget::NodeImageMode;
                // a nine-grid with 0 top / bottom borders stretches vertically only between its left / right borders
                let (t, b) = if t == 0 && b == 0 { (0.0, 0.0) } else { (t as f32, b as f32) };
                NodeImageMode::Sliced(TextureSlicer { border: BorderRect { min_inset: Vec2::new(l as f32 * k, t * k), max_inset: Vec2::new(rr as f32 * k, b * k) }, center_scale_mode: SliceScaleMode::Stretch, sides_scale_mode: SliceScaleMode::Stretch, max_corner_scale: 1.0 })
            }
            None => bevy::ui::widget::NodeImageMode::Stretch,
        };
        u.drawn = Some(hr);
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// ULD instantiation

/// What of a ULD to build.
#[derive(Clone, Copy)]
pub enum Root {
    Widget(usize),
    Component(u32),
}

/// Overrides of the stored visibility: node paths (ids from the root, through component instances) forced shown / hidden.
#[derive(Default, Clone)]
pub struct Opts {
    pub show: Vec<Vec<u32>>,
    pub hide: Vec<Vec<u32>>,
    /// show every image / nine-grid node whatever its stored flag
    pub show_all_images: bool,
    /// nodes built as empty boxes: their children / component contents are not spawned (the screen fills them itself)
    pub skip: Vec<Vec<u32>>,
    /// image nodes drawn with another part: (path, part list, part)
    pub parts: Vec<(Vec<u32>, u32, u32)>,
    /// nodes drawn with another multiply colour (percent per channel): the tints the game applies in code
    pub tint: Vec<(Vec<u32>, [i16; 3])>,
}

/// An image node of a ULD with no atlas part (part list 0): the screen puts an icon (action, status, job) in it.
#[derive(Component)]
pub struct IconSlot;

pub struct Spawned {
    pub root: Entity,
    pub map: HashMap<Vec<u32>, Entity>,
}

impl Spawned {
    pub fn get(&self, path: &[u32]) -> Option<Entity> {
        self.map.get(path).copied()
    }
}

/// Builds the node tree of `root` of the ULD under `parent`: one absolute box per node at its own position and size, in
/// drawing order. Returns None until the ULD is loaded. Texts are [`GameText`] with the node's font and colours (empty
/// until the screen fills them); images and nine-grids are [`UldImage`].
pub fn spawn_uld(commands: &mut Commands, gfx: &mut GameGfx, uld_name: &str, root: Root, parent: Entity, opts: &Opts) -> Option<Spawned> {
    let uld = gfx.uld(uld_name)?;
    let (nodes, size): (&[UNode], (f32, f32)) = match root {
        Root::Widget(i) => {
            let w = uld.widgets.get(i)?;
            (&w.nodes, w.nodes.iter().find(|n| n.parent == 0).map(|n| (n.w as f32, n.h as f32)).unwrap_or((0.0, 0.0)))
        }
        Root::Component(id) => {
            let c = uld.component(id)?;
            (&c.nodes, c.nodes.iter().find(|n| n.parent == 0).map(|n| (n.w as f32, n.h as f32)).unwrap_or((0.0, 0.0)))
        }
    };
    let top = commands.spawn((Node { position_type: PositionType::Absolute, width: px(size.0), height: px(size.1), ..default() }, ChildOf(parent))).id();
    let mut map = HashMap::new();
    map.insert(Vec::new(), top);
    // the root node (parent 0) is the box itself; its children are built inside
    if let Some(r) = nodes.iter().find(|n| n.parent == 0) {
        build_children(commands, &uld, uld_name, nodes, r.id as i32, top, &mut Vec::new(), 1.0, opts, &mut map, 0);
    }
    Some(Spawned { root: top, map })
}

#[allow(clippy::too_many_arguments)]
fn build_children(commands: &mut Commands, uld: &Arc<Uld>, uld_name: &str, nodes: &[UNode], parent: i32, under: Entity, path: &mut Vec<u32>, alpha: f32, opts: &Opts, map: &mut HashMap<Vec<u32>, Entity>, depth: usize) {
    for n in children_of(nodes, parent) {
        if n.kind == 8 {
            continue;
        }
        path.push(n.id);
        let forced = opts.show.iter().any(|p| p == path);
        let hidden = opts.hide.iter().any(|p| p == path);
        let image = matches!(n.data, NodeData::Image { .. } | NodeData::NineGrid { .. });
        // nine-grids of mode 2 are the glow / pulse overlays the addons animate in (several are stored with alpha 0 or
        // in front of the text): shown only on request [inferred from the party list and target bar components]
        let glow = matches!(n.data, NodeData::NineGrid { mode: 2, .. });
        let visible = ((n.visible() && !glow) || forced || (opts.show_all_images && image)) && !hidden;
        let a = alpha * n.alpha as f32 / 255.0;
        let (w, h) = (n.w as f32 * n.scale_x.abs(), n.h as f32 * n.scale_y.abs());
        let mut node = Node { position_type: PositionType::Absolute, left: px(n.x as f32), top: px(n.y as f32), width: px(w), height: px(h), ..default() };
        if !visible {
            node.display = Display::None;
        }
        let e = commands.spawn((node, ChildOf(under))).id();
        map.insert(path.clone(), e);
        match &n.data {
            // part list 0 = no atlas: the code of the addon puts an icon there (marked, filled by the screen)
            NodeData::Image { part_list: 0, .. } => {
                commands.entity(e).insert((IconSlot, ImageNode::default()));
            }
            NodeData::Image { part_list, part, flip, .. } => {
                let (pl, pt) = opts.parts.iter().find(|(p, _, _)| p == path).map(|(_, l, p)| (*l, *p)).unwrap_or((*part_list, *part));
                let mut u = UldImage::new(uld_name, pl, pt);
                u.mul = n.multiply;
                u.add = n.add;
                u.alpha = a;
                u.flip_x = *flip & 1 != 0 || n.scale_x < 0.0;
                commands.entity(e).insert((u, ImageNode::default()));
            }
            NodeData::NineGrid { part_list, part, top, bottom, left, right, .. } => {
                let (pl, pt) = opts.parts.iter().find(|(p, _, _)| p == path).map(|(_, l, p)| (*l, *p)).unwrap_or((*part_list, *part));
                let mut u = UldImage::new(uld_name, pl, pt);
                u.mul = opts.tint.iter().find(|(p, _)| p == path).map(|(_, t)| *t).unwrap_or(n.multiply);
                u.add = n.add;
                u.alpha = a;
                u.nine = Some([*top, *bottom, *left, *right]);
                commands.entity(e).insert((u, ImageNode::default()));
            }
            NodeData::Text { color, alignment, font, font_size, edge_color, .. } => {
                let mut t = GameText::new(&font_name(*font, *font_size), "", *color, *edge_color);
                t.align = *alignment;
                t.fixed = true;
                t.tint = Color::srgba(1.0, 1.0, 1.0, a);
                // a text is read over the bars of its own widget (the name above a gauge is not cut by the gauge's track)
                commands.entity(e).insert((t, ZIndex(1)));
            }
            NodeData::None => {}
        }
        let skip = opts.skip.iter().any(|p| p == path);
        if n.child > 0 && !skip {
            build_children(commands, uld, uld_name, nodes, n.id as i32, e, path, a, opts, map, depth);
        }
        if let Some(cid) = n.component_id() {
            if depth < 6 && !skip {
                if let Some(c) = uld.component(cid) {
                    // a gauge-like component stretches the children as wide as its root to the instance's width
                    let root = c.nodes.iter().find(|x| x.parent == 0);
                    let (cw, _ch) = root.map(|r| (r.w as f32, r.h as f32)).unwrap_or((w, h));
                    let inner = commands.spawn((Node { position_type: PositionType::Absolute, left: px(0), top: px(0), width: px(w), height: px(h), ..default() }, ChildOf(e))).id();
                    if let Some(r) = root {
                        build_component(commands, uld, uld_name, &c.nodes, r.id as i32, inner, path, a, opts, map, depth + 1, (cw, w));
                    }
                }
            }
        }
        path.pop();
    }
}

/// Like [`build_children`] for the inside of a component instance: top-level children as wide as the component's root
/// (and at x = 0) take the instance's width.
#[allow(clippy::too_many_arguments)]
fn build_component(commands: &mut Commands, uld: &Arc<Uld>, uld_name: &str, nodes: &[UNode], parent: i32, under: Entity, path: &mut Vec<u32>, alpha: f32, opts: &Opts, map: &mut HashMap<Vec<u32>, Entity>, depth: usize, widths: (f32, f32)) {
    let before = map.len();
    build_children(commands, uld, uld_name, nodes, parent, under, path, alpha, opts, map, depth);
    let _ = before;
    // stretch pass is applied by `stretch_gauges` through `Stretch` (the child's own width compared to the root's)
    commands.entity(under).insert(Stretch { from: widths.0, to: widths.1 });
}

/// Marks the inside box of a component instance whose root is `from` wide and the instance `to` wide.
#[derive(Component)]
pub struct Stretch {
    pub from: f32,
    pub to: f32,
}

/// Applies [`Stretch`] once the children exist: direct children as wide as the root and at x = 0 take the new width.
pub fn stretch_gauges(mut commands: Commands, q: Query<(Entity, &Stretch, &Children)>, mut nodes: Query<&mut Node>) {
    for (e, s, kids) in &q {
        if (s.from - s.to).abs() > 0.5 {
            for k in kids.iter() {
                if let Ok(mut n) = nodes.get_mut(k) {
                    if matches!((n.left, n.width), (Val::Px(l), Val::Px(w)) if l.abs() < 0.5 && (w - s.from).abs() < 0.5) {
                        n.width = px(s.to);
                    }
                }
            }
        }
        commands.entity(e).remove::<Stretch>();
    }
}

/// A gauge fill cut at `frac` (0..=1) of its colored body, which spans `span` layout units from `left` in a part `total`
/// wide, on a screen showing `sc` physical pixels per unit. Returns the node's width (the cut edge, in layout units, from
/// the part's left edge, so it is a whole number of physical pixels past the body's start) and the matching `crop_x`.
/// 0 % shows nothing, any HP left shows at least one physical pixel of body, and the whole body shows only at 100 %.
pub fn gauge_cut(left: f32, span: f32, total: f32, frac: f32, sc: f32) -> (f32, f32) {
    let sc = sc.max(0.1);
    let frac = if frac.is_finite() { frac.clamp(0.0, 1.0) } else { 0.0 };
    if frac <= 0.0 {
        return (0.0, 0.0);
    }
    let full = (span * sc).round().max(1.0);
    let phys = if frac >= 1.0 { full } else { (span * frac * sc).round().clamp(1.0, (full - 1.0).max(1.0)) };
    let w = (left + phys / sc).min(total);
    (w, w / total)
}

pub struct GfxPlugin;

impl Plugin for GfxPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (sync_sources, pump, texts, images, stretch_gauges).chain().run_if(resource_exists::<GameGfx>));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_art_needs_real_layout_and_font_files_not_a_collector_index() {
        assert!(has_art(|path| path != "ui_index.toml"));
        assert!(!has_art(|path| path == "ui_index.toml"));
        for missing in [".uld", ".tex", ".fdt"] {
            assert!(!has_art(|path| !path.ends_with(missing)));
        }
    }

    #[test]
    fn streaming_text_is_local_to_one_label_and_survives_width_changes() {
        let mut images = Assets::<Image>::default();
        let mut t = StreamingText::default();
        let mut other = StreamingText::default();
        let first = t.write(&mut images, nearest_image(2, 1, vec![1; 8], false));
        let independent = other.write(&mut images, nearest_image(2, 1, vec![2; 8], false));
        assert_ne!(independent, first);
        for width in [2, 2, 3, 5, 2] {
            let h = t.write(&mut images, nearest_image(width, 1, vec![8; width as usize * 4], false));
            assert_eq!(h, first);
            assert_eq!(images.get(&h).unwrap().width(), width);
            assert_eq!(images.get(&h).unwrap().data.as_ref().unwrap()[0], 8);
        }
        assert_eq!(images.get(&independent).unwrap().data.as_ref().unwrap()[0], 2);
        assert_eq!(images.len(), 2);
    }

    #[test]
    fn countdown_cache_respects_ui_scale_font_and_shadow_style() {
        let mut cache = TimerGlows::default();
        let mut glow = Glow { color: [0; 4], fill: [255; 4], blur: 3.0, bold: 0.1, shadows: vec![(1.0, 1.0)] };
        let bitmap = (Rendered { image: Handle::default(), size: UVec2::new(28, 27) }, 4);
        cache.select("axis_96", 0.25, 1.0, &glow);
        cache.remember("1,1", &bitmap);
        cache.select("axis_96", 0.25, 1.0, &glow);
        assert_eq!(cache.entries.get("1,1").unwrap().1, 4);
        cache.select("axis_96", 0.25, 1.1, &glow);
        assert!(cache.entries.is_empty());
        cache.remember("2", &bitmap);
        glow.shadows[0].0 = -1.0;
        cache.select("axis_96", 0.25, 1.1, &glow);
        assert!(cache.entries.is_empty());
        cache.remember("2", &bitmap);
        cache.select("axis_14", 0.25, 1.1, &glow);
        assert!(cache.entries.is_empty());
        for i in 0..1100 {
            cache.remember(&i.to_string(), &bitmap);
        }
        assert!(cache.entries.len() <= 256 && cache.pixels <= 1024 * 1024);
    }

    #[test]
    fn font_sheet_tolerates_half_a_physical_pixel() {
        let mut gfx = GameGfx::new(String::new());
        gfx.sc = 14.5 / 14.0;
        assert_eq!(gfx.pick_font("axis_14").0, "axis_14");
        gfx.sc = 14.51 / 14.0;
        assert_eq!(gfx.pick_font("axis_14").0, "axis_18");
        gfx.sc = 1.0;
        assert_eq!(gfx.pick_font("axis_10").0, "axis_96");
        assert_eq!(gfx.pick_font("trumpgothic_184"), ("trumpgothic_184".into(), 1.0));
        gfx.sc = 3.0;
        assert_eq!(gfx.pick_font("axis_18"), ("axis_36".into(), 1.5));
    }

    /// Reads the part's atlas next to the packs; None when the game files are not extracted here.
    fn part_pixels(uld_name: &str, list: u32, part: u32) -> Option<(u32, u32, Vec<u8>)> {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/common/game/");
        let uld = Uld::parse(&std::fs::read(format!("{root}ui/uld/{uld_name}.uld")).ok()?).ok()?;
        let p = *uld.part(list, part)?;
        let path = uld.asset(p.asset_id)?.path.to_ascii_lowercase();
        let tex = TexFile::parse(&std::fs::read(format!("{root}{path}")).ok()?).ok()?;
        let rgba = tex.decode_rgba8(0).ok()?;
        let tw = tex.width();
        let mut out = Vec::new();
        for y in 0..p.h as u32 {
            for x in 0..p.w as u32 {
                let i = (((p.v as u32 + y) * tw + p.u as u32 + x) * 4) as usize;
                out.extend_from_slice(&rgba[i..i + 4]);
            }
        }
        Some((p.w as u32, p.h as u32, out))
    }

    /// Columns of alpha >= 128 of a part: (first, count).
    fn span_of(w: u32, h: u32, px: &[u8]) -> (u32, u32) {
        let cols: Vec<u32> = (0..w).filter(|x| (0..h).any(|y| px[((y * w + x) * 4 + 3) as usize] >= 128)).collect();
        (cols[0], cols[cols.len() - 1] + 1 - cols[0])
    }

    /// Measured in the game's file (enemylist.uld, list 2): the HP fill (part 5) is colored from x 4 to x 56 of its 60
    /// columns, the track (part 6) holds the same 52 columns between its two border columns (x 3 and x 56).
    #[test]
    fn enemy_gauge_extent_is_measured_in_the_file() {
        let Some((w, h, fill)) = part_pixels("enemylist", 2, 5) else { return };
        assert_eq!((w, h), (60, 16));
        assert_eq!(span_of(w, h, &fill), (4, 52));
        let (w, h, track) = part_pixels("enemylist", 2, 6).unwrap();
        // the track's border columns are the lighter ones at x 3 and x 56, the fill's body is between them
        assert!(track[((h / 2 * w + 3) * 4) as usize] > 120 && track[((h / 2 * w + 56) * 4) as usize] > 120);
    }

    fn cut(frac: f32, sc: f32) -> (f32, f32) {
        gauge_cut(4.0, 52.0, 60.0, frac, sc)
    }

    #[test]
    fn gauge_cut_maps_fraction_to_pixels() {
        for sc in [1.0f32, 1.1, 1.283, 2.0, 2.2, 3.0] {
            let body_px = |f: f32| ((cut(f, sc).0 - 4.0) * sc).round();
            let full = (52.0 * sc).round();
            // nothing at 0 %, one physical pixel at the least while there is HP
            assert_eq!(cut(0.0, sc), (0.0, 0.0));
            assert!(body_px(0.01) >= 1.0, "1 % at {sc}");
            assert!(body_px(0.07) >= 1.0, "7 % at {sc}");
            // plain proportion in the middle, within a pixel
            assert!((body_px(0.5) - full * 0.5).abs() <= 1.0, "50 % at {sc}");
            // full only at 100 %
            assert!(body_px(0.99) < full, "99 % at {sc}");
            assert_eq!(body_px(1.0), full);
            assert!((cut(1.0, sc).0 - 56.0).abs() < 0.5 / sc + 1e-4, "100 % ends at the body's right edge");
            // the crop is the node's width over the part's
            let (w, c) = cut(0.5, sc);
            assert!((c - w / 60.0).abs() < 1e-6);
            // monotonic
            let mut last = 0.0;
            for i in 0..=100 {
                let w = cut(i as f32 / 100.0, sc).0;
                assert!(w >= last);
                last = w;
            }
        }
        // a bad value shows nothing instead of a full bar
        assert_eq!(cut(f32::NAN, 1.0), (0.0, 0.0));
        assert_eq!(cut(2.0, 1.0), cut(1.0, 1.0));
    }
}

#[cfg(test)]
mod pictogram_tests {
    use super::*;

    #[test]
    fn transport_arrows_are_two_mirrored_triangles() {
        for c in ['\u{23EA}', '\u{23EF}', '\u{23E9}'] {
            assert!(has_pictogram(c));
        }
        for x in [0.10, 0.58] {
            assert!(pictogram_covers('\u{23E9}', x, 0.25));
            assert!(!pictogram_covers('\u{23EA}', x, 0.25));
            assert!(pictogram_covers('\u{23EA}', 1.0 - x, 0.25));
        }
    }

    /// The selector's step arrows are drawn as pictograms (no game font has them) and point the right way.
    #[test]
    fn step_arrows_are_pictograms() {
        for c in ['\u{25C0}', '\u{25B6}', '\u{25B4}', '\u{25BE}'] {
            assert!(has_pictogram(c));
        }
        assert!(pictogram_covers('\u{25B4}', 0.2, 0.7) && !pictogram_covers('\u{25B4}', 0.2, 0.3));
        assert!(pictogram_covers('\u{25BE}', 0.2, 0.3) && !pictogram_covers('\u{25BE}', 0.2, 0.7));
        assert!(pictogram_covers('\u{25C0}', 0.3, 0.5) && !pictogram_covers('\u{25C0}', 0.9, 0.5));
        assert!(pictogram_covers('\u{25B6}', 0.7, 0.5) && !pictogram_covers('\u{25B6}', 0.1, 0.5));
    }
}
