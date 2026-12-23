//! The game's windows, buttons, glows and fonts as decoration of the kit's own widgets (theme "ffxiv",
//! docs/tech/ui-game-assets.md). The kit keeps its layout (a plate is a node with padding); this module
//! 1. draws the game's art behind a plate: [`Art::Frame`] (the window frame of `SelectString` component 1010: a nine-piece
//!    background `WindowA_BgNormal_*`, the `WindowA_BgSelected_*` rim at the stored alpha and the `WindowA_Gradation` overlay)
//!    for `Look::Panel / Modal / Hud`, and [`Art::Button`] (`ButtonA`, a nine-grid of 16 px sides, `configsystem` component
//!    1010, with the `ListItemA` glow of component 1011) for the buttons, tabs and cells; the plate's own material goes
//!    transparent for those (`plate::material`);
//! 2. draws every text of the kit with the game's AXIS / TrumpGothic / MiedingerMid bitmap fonts (`GameSkin::font`): the
//!    kit's `Text` stays as the layout probe and goes transparent, an image of the FDT-rendered string is laid over it;
//! 3. gives the scroll containers the game's scroll bar (`ScrollBarA`, `configsystem` component 1006).
//!
//! Which parts, sizes and borders: all read from the ULD files. Not in the files (set by the game's code): the hover /
//! pressed / disabled look of a button (here: the `ListItemA` glow with the stored multiply / alpha of component 1011, the
//! stored 80 % multiply of the check box's dimmed state) [inferred]; the colour of the focus cursor.

use bevy::prelude::*;

use super::gfx::{GameGfx, UldImage};
use super::plate::{Look, PlateLook};
use super::text::StyleTag;
use super::theme::Theme;

/// Which game art a look is dressed with (None: the kit's own plate stays).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Art {
    Frame,
    Button,
    /// `tooltips.uld`: the tool tip's nine-grid (also the toast's: the game has no toast art in its files)
    Tip,
    /// `configsystem` component 1015: the list frame of a drop-down
    List,
}

pub fn art_of(look: Look) -> Option<Art> {
    match look {
        Look::Panel | Look::Modal | Look::Hud => Some(Art::Frame),
        Look::Tip | Look::Toast => Some(Art::Tip),
        Look::List => Some(Art::List),
        Look::Button | Look::ButtonHover | Look::ButtonDown | Look::Primary | Look::PrimaryHover | Look::On | Look::Tab | Look::TabHover | Look::TabOn | Look::Cell | Look::CellHover | Look::CellCurrent | Look::Disabled => Some(Art::Button),
        _ => None,
    }
}

/// The ULD and part list the window frame is cut from (`SelectString`, component 1010: lists 4 = bg, 5 = selected rim,
/// 7 = gradation) and the stored alpha of the rim (node 10: 127).
const FRAME_ULD: &str = "selectstring";
const RIM_ALPHA: f32 = 127.0 / 255.0;
/// `configsystem`: button face (list 9, part 0, grid 16 / 16), list-item glow (list 10: part 0 shown dimmed with multiply 50 %
/// and alpha 178 in component 1011; part 1 the dark one), stored multiply of a dimmed check box (80 %).
const BUTTON_ULD: &str = "configsystem";
/// `tooltips`: part list 1 part 0 (`ToolTipS`, 32 x 24), nine-grid top 11 / bottom 11 / left 12 / right 12 (widget node 3).
const TIP_ULD: &str = "tooltips";
const TIP_GRID: [i16; 4] = [11, 11, 12, 12];
/// `configsystem` component 1015 (the list of a drop-down): node 6, part list 12 part 0 (`ListB`, 32 x 32), grid 10 / 12 / 10 / 10.
const LIST_GRID: [i16; 4] = [10, 12, 10, 10];

/// Marks the entities of a decoration (so a screen's queries can skip them).
#[derive(Component)]
pub struct DecoNode;

/// On a plate: its decoration and the look it shows.
#[derive(Component)]
pub struct GameDeco {
    art: Art,
    root: Entity,
    /// button: face, glow, dark glow
    face: Option<Entity>,
    glow: Option<Entity>,
    dark: Option<Entity>,
    frame: Option<FrameDeco>,
    shown: Option<Look>,
}

fn abs() -> Node {
    Node { position_type: PositionType::Absolute, ..default() }
}

fn piece(commands: &mut Commands, parent: Entity, n: Node, mut u: UldImage, alpha: f32) -> Entity {
    u.alpha = alpha;
    commands.spawn((n, u, ImageNode::default(), DecoNode, ChildOf(parent))).id()
}

/// The nine pieces of a window background of part list `list` of `FRAME_ULD`: corners at their own size, edges and
/// centre stretched. Sizes come from the parts (0: top-left corner, 1: top edge, 3: left edge, 6: bottom-left corner).
/// The pieces are spawned with no size: [`snap_frames`] lays them on whole physical pixels once the plate has its size.
fn frame_pieces(commands: &mut Commands, gfx: &mut GameGfx, parent: Entity, list: u32, alpha: f32) -> Option<FrameArt> {
    let c = gfx.part_size(FRAME_ULD, list, 0)?;
    let v = gfx.part_size(FRAME_ULD, list, 6)?;
    let mut cells = [Entity::PLACEHOLDER; 9];
    for (p, cell) in cells.iter_mut().enumerate() {
        *cell = piece(commands, parent, Node { width: px(0), height: px(0), ..abs() }, UldImage::new(FRAME_ULD, list, p as u32), alpha);
    }
    Some(FrameArt { cells, corner: Vec2::new(c.x as f32, c.y as f32), bottom: v.y as f32 })
}

/// The window frame of a plate: opaque background, translucent rim, gradation; `snapped`: size (physical pixels) and
/// scale the pieces were last laid for.
struct FrameDeco {
    bg: FrameArt,
    rim: FrameArt,
    gradation: Entity,
    snapped: Option<(UVec2, u32)>,
}

/// The nine pieces of one frame layer (`frame_pieces`) with the sizes of its corner parts in layout pixels.
struct FrameArt {
    cells: [Entity; 9],
    /// top-left corner part: width of the side columns, height of the top row
    corner: Vec2,
    /// bottom-left corner part: height of the bottom row
    bottom: f32,
}

/// Nine cells (left, top, width, height) in physical pixels that tile a `w x h` rectangle exactly: the side columns and the
/// top / bottom rows are `cw`, `top`, `bot` layout pixels at `k` physical pixels each, rounded once to whole pixels; the
/// edges and the centre take the rest. A rectangle smaller than its two rows or columns shares them in proportion.
fn tile9(w: f32, h: f32, cw: f32, top: f32, bot: f32, k: f32) -> [(f32, f32, f32, f32); 9] {
    let (w, h) = (w.round().max(0.0), h.round().max(0.0));
    let split = |total: f32, a: f32, b: f32| -> (f32, f32) {
        let (a, b) = ((a * k).round(), (b * k).round());
        if a + b <= total {
            (a, b)
        } else {
            let a2 = (total * a / (a + b)).round();
            (a2, total - a2)
        }
    };
    let (cl, cr) = split(w, cw, cw);
    let (rt, rb) = split(h, top, bot);
    let xs = [0.0, cl, w - cr];
    let ws = [cl, w - cl - cr, cr];
    let ys = [0.0, rt, h - rb];
    let hs = [rt, h - rt - rb, rb];
    let mut out = [(0.0, 0.0, 0.0, 0.0); 9];
    for (i, o) in out.iter_mut().enumerate() {
        let (r, c) = (i / 3, i % 3);
        *o = (xs[c], ys[r], ws[c], hs[r]);
    }
    out
}

/// Lays the pieces of every window frame on whole physical pixels. A piece's own inset / size in logical pixels is
/// rounded by the layout on its own, so with a window height that is not a whole number of physical pixels (a text
/// line's height, an interface scale of 0.75 / 1.5 / 1.25) the middle row ended a pixel before or after the bottom row and
/// a line of what lies behind (or of the translucent rim missing) showed across the window. Here the plate's final
/// size (whole physical pixels) is cut once into nine cells that share their edges exactly; each piece gets its cell as
/// an inset and a size that are whole physical pixels (the layout's rounding then changes nothing).
pub fn snap_frames(
    mut decos: Query<&mut GameDeco>,
    roots: Query<&ComputedNode, With<DecoNode>>,
    mut nodes: Query<&mut Node, With<DecoNode>>,
) {
    for mut d in &mut decos {
        let root = d.root;
        let Some(frame) = &mut d.frame else { continue };
        let Ok(c) = roots.get(root) else { continue };
        let inv = c.inverse_scale_factor;
        if inv <= 0.0 {
            continue;
        }
        let k = 1.0 / inv;
        let key = (c.size().round().as_uvec2(), k.to_bits());
        if frame.snapped == Some(key) {
            continue;
        }
        frame.snapped = Some(key);
        let (w, h) = (key.0.x as f32, key.0.y as f32);
        for layer in [&frame.bg, &frame.rim] {
            let cells = tile9(w, h, layer.corner.x, layer.corner.y, layer.bottom, k);
            for (e, (x, y, cw, ch)) in layer.cells.iter().zip(cells) {
                if let Ok(mut n) = nodes.get_mut(*e) {
                    n.left = px(x * inv);
                    n.top = px(y * inv);
                    n.width = px(cw * inv);
                    n.height = px(ch * inv);
                }
            }
        }
        // the gradation (node 9 of the layout: 4 px at left / top / right, 12 at the bottom of the 144 x 144 background)
        if let Ok(mut n) = nodes.get_mut(frame.gradation) {
            let (l, t, b) = ((4.0 * k).round(), (4.0 * k).round(), (12.0 * k).round());
            n.left = px(l * inv);
            n.top = px(t * inv);
            n.width = px((w - 2.0 * l).max(0.0) * inv);
            n.height = px((h - t - b).max(0.0) * inv);
        }
    }
}

/// Builds the decorations of the plates that have none, shows the state of the buttons, and hides / shows them with the theme.
#[allow(clippy::too_many_arguments)]
pub fn decorate(
    mut commands: Commands,
    theme: Res<Theme>,
    mut gfx: ResMut<GameGfx>,
    mut plates: Query<(Entity, &PlateLook, Option<&mut GameDeco>)>,
    mut nodes: Query<&mut Node, With<DecoNode>>,
    mut imgs: Query<&mut UldImage>,
    mut last_on: Local<Option<bool>>,
) {
    let on = theme.game.is_some() && super::gfx::available();
    // theme on / off: show or hide every decoration
    let flip = *last_on != Some(on);
    *last_on = Some(on);
    if flip {
        for (_, _, d) in &plates {
            if let Some(Ok(mut n)) = d.map(|d| nodes.get_mut(d.root)) {
                n.display = if on { Display::Flex } else { Display::None };
            }
        }
    }
    if !on {
        return;
    }
    for (e, look, deco) in &mut plates {
        let Some(art) = art_of(look.0) else { continue };
        match deco {
            None => {
                // the layout files must be there before the first decoration is built
                let uld = match art {
                    Art::Frame => FRAME_ULD,
                    Art::Tip => TIP_ULD,
                    Art::Button | Art::List => BUTTON_ULD,
                };
                if gfx.uld(uld).is_none() {
                    continue;
                }
                let root = commands.spawn((Node { left: px(0), right: px(0), top: px(0), bottom: px(0), ..abs() }, ZIndex(-10), DecoNode, ChildOf(e))).id();
                let mut d = GameDeco { art, root, face: None, glow: None, dark: None, frame: None, shown: None };
                match art {
                    Art::Frame => {
                        let (Some(bg), Some(rim)) = (frame_pieces(&mut commands, &mut gfx, root, 4, 1.0), frame_pieces(&mut commands, &mut gfx, root, 5, RIM_ALPHA)) else {
                            commands.entity(root).despawn();
                            continue;
                        };
                        // the gradation (node 9 of the layout: at (4, 4), 136 x 128 inside the 144 x 144 background);
                        // `snap_frames` sizes it
                        let mut g = UldImage::new(FRAME_ULD, 7, 0);
                        g.alpha = 1.0;
                        let gradation = commands.spawn((Node { width: px(0), height: px(0), ..abs() }, g, ImageNode::default(), DecoNode, ChildOf(root))).id();
                        d.frame = Some(FrameDeco { bg, rim, gradation, snapped: None });
                    }
                    Art::Tip | Art::List => {
                        // one nine-grid over the whole plate; part and borders as the files store them
                        let (list, borders) = if art == Art::Tip { (1, TIP_GRID) } else { (12, LIST_GRID) };
                        let mut f = UldImage::new(uld, list, 0);
                        f.nine = Some(borders);
                        let face = commands.spawn((Node { left: px(0), right: px(0), top: px(0), bottom: px(0), ..abs() }, f, ImageNode::default(), DecoNode, ChildOf(root))).id();
                        d.face = Some(face);
                    }
                    Art::Button => {
                        let mut f = UldImage::new(BUTTON_ULD, 9, 0);
                        f.nine = Some([0, 0, 16, 16]);
                        let face = commands.spawn((Node { left: px(0), right: px(0), top: px(0), bottom: px(0), ..abs() }, f, ImageNode::default(), DecoNode, ChildOf(root))).id();
                        let mut gl = UldImage::new(BUTTON_ULD, 10, 0);
                        gl.nine = Some([0, 0, 16, 1]);
                        gl.mul = [50; 3];
                        gl.alpha = 178.0 / 255.0;
                        let glow = commands.spawn((Node { left: px(0), right: px(0), top: px(0), bottom: px(0), display: Display::None, ..abs() }, gl, ImageNode::default(), DecoNode, ChildOf(root))).id();
                        let mut dk = UldImage::new(BUTTON_ULD, 10, 1);
                        dk.nine = Some([0, 0, 16, 1]);
                        let dark = commands.spawn((Node { left: px(0), right: px(0), top: px(0), bottom: px(0), display: Display::None, ..abs() }, dk, ImageNode::default(), DecoNode, ChildOf(root))).id();
                        d.face = Some(face);
                        d.glow = Some(glow);
                        d.dark = Some(dark);
                    }
                }
                commands.entity(e).try_insert(d);
            }
            Some(mut d) if d.shown != Some(look.0) => {
                if d.art == Art::Button {
                    let (glow, dark, dim) = match look.0 {
                        Look::ButtonHover | Look::PrimaryHover | Look::TabHover | Look::CellHover | Look::On | Look::TabOn | Look::CellCurrent | Look::Primary => (true, false, false),
                        Look::ButtonDown => (false, true, false),
                        Look::Disabled => (false, false, true),
                        _ => (false, false, false),
                    };
                    for (ent, show) in [(d.glow, glow), (d.dark, dark)] {
                        if let Some(Ok(mut n)) = ent.map(|x| nodes.get_mut(x)) {
                            n.display = if show { Display::Flex } else { Display::None };
                        }
                    }
                    if let Some(Ok(mut u)) = d.face.map(|x| imgs.get_mut(x)) {
                        let mul = if dim { [80; 3] } else { [100; 3] };
                        if u.mul != mul {
                            u.mul = mul;
                            u.drawn = None;
                        }
                    }
                }
                d.shown = Some(look.0);
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// fonts

/// A kit text drawn with a game font: the `Text` is the layout probe (transparent), `img` the FDT-rendered string.
#[derive(Component)]
pub struct GameFace {
    img: Entity,
    /// the colour the screen gave the text (the `Text` itself is kept transparent)
    fill: Color,
    drawn: Option<(String, FaceStyle)>,
}

/// A custom logical font size, shared with the kit's layout probe. Zero uses
/// the style's nominal size. GameGfx::pick_font selects a real sheet for it.
#[derive(Component, Default, PartialEq, Eq)]
pub struct GameFontSize(pub u8);

/// The bright outline used by labels directly over the character preview.
#[derive(Component)]
pub struct LobbyGlow;

/// A control face shared by a label and its pictograms when their hit areas wrap the text nodes.
#[derive(Component)]
pub struct ButtonFace(pub(super) Entity);

/// Compare the cheap inputs before allocating a font name or walking glyphs.
/// Most labels and their parent plate do not change between successive frames.
#[derive(Clone, Copy, PartialEq)]
struct FaceStyle {
    nominal: super::theme::GFont,
    size: u8,
    fill: [u8; 4],
    edge: [u8; 4],
    wrap: Option<(i32, bevy::text::Justify)>,
    scale: u32,
    plate_height: i32,
    lobby_glow: bool,
}

fn rgba8(c: Color) -> [u8; 4] {
    let s = c.to_srgba();
    [(s.red * 255.0).round() as u8, (s.green * 255.0).round() as u8, (s.blue * 255.0).round() as u8, (s.alpha * 255.0).round() as u8]
}

/// Word-wraps `text` to `w` pixels with the game font (lines already broken by '\n' are kept).
fn wrap(gfx: &mut GameGfx, font: &str, text: &str, w: i32) -> Option<String> {
    let mut out = String::new();
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let mut cur = String::new();
        for word in line.split(' ') {
            let cand = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if !cur.is_empty() && gfx.text_width(font, &cand)? > w {
                out.push_str(&cur);
                out.push('\n');
                cur = word.to_string();
            } else {
                cur = cand;
            }
        }
        out.push_str(&cur);
    }
    Some(out)
}

#[allow(clippy::too_many_arguments)]
pub fn fonts(
    mut commands: Commands,
    theme: Res<Theme>,
    mut gfx: ResMut<GameGfx>,
    mut images: ResMut<Assets<Image>>,
    mut texts: Query<(Entity, Ref<Text>, &StyleTag, &mut TextColor, &mut TextShadow, &TextLayout, &ComputedNode, &mut Node, Option<&mut GameFace>, Option<&ChildOf>, Option<&GameFontSize>, Option<&mut super::gfx::StreamingText>, Option<&ButtonFace>, Has<LobbyGlow>), Without<DecoNode>>,
    plates: Query<(&PlateLook, &ComputedNode), Without<Text>>,
    mut img_nodes: Query<&mut Node, (With<DecoNode>, Without<StyleTag>)>,
    mut last_on: Local<Option<bool>>,
) {
    let on = theme.game.is_some() && super::gfx::available();
    let Some(skin) = theme.game.filter(|_| on) else {
        // the theme went back to the kit's own fonts: the texts get their colour and shadow back, the images go
        if *last_on == Some(true) {
            *last_on = Some(false);
            for (e, _, _, mut c, mut sh, _, _, mut n, f, _, _, _, _, _) in &mut texts {
                if let Some(f) = f {
                    c.0 = f.fill;
                    *sh = super::text::edge();
                    commands.entity(f.img).try_despawn();
                    if matches!(n.width, Val::Px(_)) {
                        n.width = Val::Auto;
                        n.height = Val::Auto;
                    }
                    commands.entity(e).try_remove::<GameFace>();
                }
            }
        }
        return;
    };
    *last_on = Some(true);
    let edge = rgba8(theme.text_edge);
    for (e, text, tag, mut color, mut shadow, layout, computed, mut node, face, parent, size, mut stream, button_face, lobby_glow) in &mut texts {
        let tc = color.0.to_srgba();
        let transparent = tc.alpha <= 0.001;
        match face {
            None => {
                // first time: remember the colour, take the Text out of sight
                let img = commands.spawn((abs(), ImageNode::default(), DecoNode, ChildOf(e))).id();
                // (`try_`: a screen may have despawned this text earlier in the frame, e.g. an enmity row rebuilt)
                commands.entity(e).try_insert(GameFace { img, fill: color.0, drawn: None });
                shadow.color = Color::NONE;
                if !transparent {
                    color.0 = Color::srgba(tc.red, tc.green, tc.blue, 0.0);
                }
                // the node lays itself out with the game font's size from the next frame
            }
            Some(mut f) => {
                if !transparent {
                    f.fill = color.0;
                    color.0 = Color::srgba(tc.red, tc.green, tc.blue, 0.0);
                }
                if shadow.color != Color::NONE {
                    shadow.color = Color::NONE;
                }
                let wrapping = !matches!(layout.linebreak, bevy::text::LineBreak::NoWrap);
                let wrap_w = (computed.size().x * computed.inverse_scale_factor()).round() as i32;
                let fill = rgba8(f.fill);
                let plate = button_face.map(|f| f.0).or_else(|| parent.map(ChildOf::parent))
                    .and_then(|e| plates.get(e).ok()).filter(|(l, _)| art_of(l.0) == Some(Art::Button));
                let plate_height = plate.map_or(0, |(_, c)| c.size().y.round() as i32);
                if plate.is_some() && plate_height <= 0 {
                    continue;
                }
                let style = FaceStyle {
                    nominal: skin.font(tag.0), size: size.map_or(0, |s| s.0), fill, edge,
                    wrap: wrapping.then_some((wrap_w, layout.justify)),
                    scale: gfx.sc.to_bits(), plate_height, lobby_glow,
                };
                if f.drawn.as_ref().is_some_and(|(s, old)| *old == style && *s == text.0) {
                    continue;
                }
                let mut family = style.nominal;
                let mut font = family.name();
                // characters the style's font lacks (the figures' font has no arrows): AXIS, the game's text font, has them
                let mut covered = gfx.covers(&font, &text.0);
                if covered == Some(false) {
                    let alt = skin.small.name();
                    if gfx.covers(&alt, &text.0) == Some(true) {
                        family = skin.small;
                        font = alt;
                        covered = Some(true);
                    }
                }
                // a lone pictogram the game's fonts have no glyph for (play / pause, fold): drawn by `GameGfx::pictogram_fit`
                let picto = match (text.0.chars().next(), text.0.chars().nth(1)) {
                    (Some(c), None) if super::gfx::has_pictogram(c) => Some(c),
                    _ => None,
                };
                // characters no game font has (pad symbols): the kit's font draws this text
                if picto.is_none() && covered == Some(false) {
                    if color.0 != f.fill {
                        color.0 = f.fill;
                    }
                    *shadow = super::text::edge();
                    if let Ok(mut n) = img_nodes.get_mut(f.img) {
                        n.display = Display::None;
                    }
                    if matches!(node.width, Val::Px(_)) {
                        node.width = Val::Auto;
                        node.height = Val::Auto;
                    }
                    f.drawn = None;
                    continue;
                }
                if style.size != 0 {
                    font = super::gfx::font_name(family.0, style.size);
                }
                let key = (text.0.clone(), style);
                if text.0.is_empty() {
                    if let Ok(mut n) = img_nodes.get_mut(f.img) {
                        n.display = Display::None;
                    }
                    f.drawn = Some(key);
                    continue;
                }
                let shown = if picto.is_some() {
                    text.0.clone()
                } else if wrapping && wrap_w > 0 {
                    // the line breaks are measured in the sheet the text is drawn with
                    let (picked, z) = gfx.pick_font(&font);
                    let k = z / gfx.sc.max(0.1);
                    match wrap(&mut gfx, &picked, &text.0, (wrap_w as f32 / k) as i32) {
                        Some(s) => s,
                        None => continue,
                    }
                } else {
                    text.0.clone()
                };
                let fitted = match picto {
                    Some(c) => gfx.pictogram_fit(&mut images, c, &font, fill, edge),
                    None if lobby_glow => gfx.text_glow_fit(&mut images, &font, &shown, fill, &super::gfx::Glow {
                        fill,
                        color: [0, 115, 222, 255],
                        blur: 2.4,
                        bold: 0.18,
                        shadows: vec![(0., 0.), (-0.8, 0.), (0.8, 0.), (0., -0.8), (0., 0.8)],
                    }),
                    None => gfx.text_fit(&mut images, &font, &shown, fill, edge, stream.as_deref_mut()),
                };
                let Some(r) = fitted else { continue };
                let pad = r.pad;
                let (tw, th) = (r.text.x, r.text.y);
                let lift = match (plate, r.optical_offset) {
                    (Some((_, c)), Some(optical_offset)) => {
                        let Some(body) = gfx.body_center(BUTTON_ULD, 9, 0) else { continue };
                        let h = c.size().y * c.inverse_scale_factor();
                        (body - 0.5) * h - optical_offset
                    }
                    (Some(_), None) => continue,
                    _ => 0.0,
                };
                let lift = (lift * gfx.sc).round() / gfx.sc.max(0.1);
                if !wrapping {
                    // a single line takes the game font's size (the screens leave such a text's size to its content)
                    if matches!(node.width, Val::Auto | Val::Px(_)) {
                        node.width = px(tw);
                    }
                    if matches!(node.height, Val::Auto | Val::Px(_)) {
                        node.height = px(th);
                    }
                } else if wrap_w > 0 && node.min_height != px(th) {
                    // a wrapped text: the probe breaks its lines with the kit's font, the bitmap with the game's (wider
                    // glyphs, more lines): the node is at least as tall as the bitmap, or the next text lies over it
                    node.min_height = px(th);
                }
                // a wrapped text keeps the justification the screen asked for (the bitmap is one block, left-aligned): a
                // single line moves inside the probe's width
                let shift = if wrapping && wrap_w > 0 && !shown.contains('\n') {
                    let free = (wrap_w as f32 - tw).max(0.0);
                    match layout.justify {
                        bevy::text::Justify::Right => free,
                        bevy::text::Justify::Center => (free / 2.0).floor(),
                        _ => 0.0,
                    }
                } else {
                    0.0
                };
                if let Ok(mut n) = img_nodes.get_mut(f.img) {
                    n.display = Display::Flex;
                    n.left = px(-pad + shift);
                    n.top = px(-pad + lift);
                    n.width = px(r.size.x);
                    n.height = px(r.size.y);
                }
                commands.entity(f.img).try_insert(ImageNode::new(r.image));
                f.drawn = Some(key);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// scroll bars

/// The thumb of a scroll container's bar (a child of the container: it scrolls with the content, so its `top` adds the
/// scroll offset back).
#[derive(Component)]
pub struct ScrollThumb;

/// The bar of the game (`ScrollBarA`, `configsystem` component 1006: 8 px wide, nine-grid with 4 px ends, part list 6) on every
/// container that scrolls vertically and has more content than room.
pub fn scrollbars(
    mut commands: Commands,
    theme: Res<Theme>,
    mut gfx: ResMut<GameGfx>,
    areas: Query<(Entity, &ScrollPosition, &ComputedNode, &Node, Option<&Children>), Without<ScrollThumb>>,
    mut thumbs: Query<(&mut Node, &ChildOf), With<ScrollThumb>>,
) {
    let on = theme.game.is_some() && super::gfx::available();
    if !on {
        for (mut n, _) in &mut thumbs {
            if n.display != Display::None {
                n.display = Display::None;
            }
        }
        return;
    }
    let Some(part) = gfx.part_size(BUTTON_ULD, 6, 0) else { return };
    for (e, sp, c, node, kids) in &areas {
        if !matches!(node.overflow.y, OverflowAxis::Scroll) {
            continue;
        }
        let k = c.inverse_scale_factor();
        let (view, content) = (c.size().y * k, c.content_size().y * k);
        let max = content - view;
        let existing = kids.and_then(|kids| kids.iter().find(|x| thumbs.contains(*x)));
        if max <= 0.5 || view <= 0.0 {
            if let Some(Ok((mut n, _))) = existing.map(|t| thumbs.get_mut(t)) {
                if n.display != Display::None {
                    n.display = Display::None;
                }
            }
            continue;
        }
        let h = (view / content * view).max(part.y as f32).min(view);
        let top = sp.y + (sp.y / max).clamp(0.0, 1.0) * (view - h);
        match existing {
            Some(t) => {
                if let Ok((mut n, _)) = thumbs.get_mut(t) {
                    if n.display != Display::Flex || n.top != px(top) || n.height != px(h) {
                        n.display = Display::Flex;
                        n.top = px(top);
                        n.height = px(h);
                    }
                }
            }
            None => {
                let mut u = UldImage::new(BUTTON_ULD, 6, 0);
                u.nine = Some([4, 4, 0, 0]);
                commands.spawn((Node { right: px(1), top: px(top), width: px(part.x as f32), height: px(h), ..abs() }, u, ImageNode::default(), ScrollThumb, ZIndex(10), ChildOf(e)));
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// baselines

/// On a row whose items are aligned on their baseline: the room added under it (see [`baselines`]).
#[derive(Component)]
pub struct BaselineRow(f32);

/// The layout aligns a text with no baseline of its own on its bottom edge, which is right for a font with the same
/// descent only. A game text's baseline is `ascent` under the top of its box (FDT header): its bottom margin takes the
/// descent away (the margin box then ends on the baseline, so the row aligns the baselines of its texts whatever their
/// fonts), and the row keeps the deepest descent as padding so the next line starts under the descenders.
pub fn baselines(
    theme: Res<Theme>,
    mut gfx: ResMut<GameGfx>,
    mut rows: Query<(Entity, &mut Node, &Children, Option<&mut BaselineRow>), Without<GameFace>>,
    mut texts: Query<(&StyleTag, &mut Node), With<GameFace>>,
    mut commands: Commands,
) {
    let skin = theme.game.filter(|_| super::gfx::available());
    for (e, mut row, kids, mark) in &mut rows {
        let baseline = row.align_items == AlignItems::Baseline;
        if !baseline && mark.is_none() {
            continue;
        }
        let mut deepest = 0.0f32;
        for k in kids.iter() {
            let Ok((tag, mut n)) = texts.get_mut(k) else { continue };
            let d = match (skin, baseline) {
                (Some(s), true) => gfx.descent(&s.font(tag.0).name()).unwrap_or(0) as f32,
                _ => 0.0,
            };
            let want = px(-d);
            if n.margin.bottom != want {
                n.margin.bottom = want;
            }
            deepest = deepest.max(d);
        }
        let had = mark.as_ref().map_or(0.0, |m| m.0);
        if (deepest - had).abs() > f32::EPSILON {
            let base = match row.padding.bottom {
                Val::Px(p) => p - had,
                _ => 0.0,
            };
            row.padding.bottom = px(base + deepest);
            match mark {
                Some(mut m) => m.0 = deepest,
                None => {
                    commands.entity(e).try_insert(BaselineRow(deepest));
                }
            }
        }
    }
}

/// A decoration whose plate was despawned in the same frame it was built (a screen rebuilding its rows: the plate's
/// despawn is queued before the decoration's spawn) has no parent left and, with its insets at 0, covers the whole window as
/// an opaque frame: in a spectator run it was the grey rectangle over the scene. Such orphans go.
fn orphans(mut commands: Commands, q: Query<Entity, (With<DecoNode>, Without<ChildOf>)>) {
    for e in &q {
        commands.entity(e).try_despawn();
    }
}

pub struct GameSkinPlugin;

impl Plugin for GameSkinPlugin {
    fn build(&self, app: &mut App) {
        // before the layout (so a new decoration and a text's size are laid out the same frame)
        app.add_systems(PostUpdate, (orphans, decorate, snap_frames, fonts, baselines, scrollbars).chain().after(super::skin::retheme).before(bevy::ui::UiSystems::Prepare).run_if(resource_exists::<GameGfx>));
    }
}

#[cfg(test)]
mod tests {
    use super::tile9;

    /// The nine cells share their edges exactly and cover the rectangle, at every size and scale, so no row or column
    /// of a window frame is left uncovered or covered twice (the translucent rim would show it as a line).
    #[test]
    fn frame_cells_tile_exactly() {
        for k in [0.5_f32, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0] {
            for w in [1.0_f32, 7.0, 31.0, 48.0, 333.0, 719.0] {
                for h in [1.0_f32, 5.0, 40.0, 61.0, 200.0, 999.0] {
                    let cells = tile9(w, h, 16.0, 24.0, 18.0, k);
                    let mut area = 0.0;
                    for (i, (x, y, cw, ch)) in cells.iter().enumerate() {
                        assert!(*cw >= 0.0 && *ch >= 0.0 && x.fract() == 0.0 && y.fract() == 0.0 && cw.fract() == 0.0 && ch.fract() == 0.0, "cell {i} at k {k}, {w}x{h}");
                        area += cw * ch;
                    }
                    assert_eq!(area, w * h, "area at k {k}, {w}x{h}");
                    for r in 0..3 {
                        // each row: columns abut
                        assert_eq!(cells[r * 3].0 + cells[r * 3].2, cells[r * 3 + 1].0);
                        assert_eq!(cells[r * 3 + 1].0 + cells[r * 3 + 1].2, cells[r * 3 + 2].0);
                        assert_eq!(cells[r * 3 + 2].0 + cells[r * 3 + 2].2, w);
                    }
                    for c in 0..3 {
                        assert_eq!(cells[c].1 + cells[c].3, cells[3 + c].1);
                        assert_eq!(cells[3 + c].1 + cells[3 + c].3, cells[6 + c].1);
                        assert_eq!(cells[6 + c].1 + cells[6 + c].3, h);
                    }
                }
            }
        }
    }
}
