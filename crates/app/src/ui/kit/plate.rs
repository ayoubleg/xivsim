//! The one custom UI material of the kit (ENGINE-CONSTRAINTS.md §3): chamfered plates and hexagonal tokens with a 1 px
//! luminous edge, drawn by a signed distance function (`plate.wesl`). Everything else in the kit is native Bevy UI
//! (borders, `BoxShadow` glows, gradients, text).
//!
//! Shape parameters travel through the node itself so a material can be shared by every node of a style: the cut of
//! each corner is the node's `BorderRadius` (resolved to physical pixels and scaled by `UiScale` by Bevy) and the edge
//! width is the node's left border. Materials are cached per [`Look`] (a style in a state), so the number of material
//! assets and draw batches stays small.

use std::collections::HashMap;

use bevy::asset::{load_internal_asset, uuid_handle};
use bevy::prelude::*;
use bevy::reflect::TypePath;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;

use super::theme::Theme;

pub const PLATE_SHADER: Handle<Shader> = uuid_handle!("8c1d3e52-4f7a-4a0b-9d6e-2b7f15c0a3e9");

#[derive(AsBindGroup, Asset, TypePath, Debug, Clone)]
pub struct PlateMaterial {
    #[uniform(0)]
    pub fill_top: Vec4,
    #[uniform(1)]
    pub fill_bottom: Vec4,
    #[uniform(2)]
    pub edge_bright: Vec4,
    #[uniform(3)]
    pub edge_dim: Vec4,
    /// x: 0 chamfer, 1 hexagon; y: diagonal edge gradient; z: inner glow
    #[uniform(4)]
    pub shape: Vec4,
    /// hard offset shadow colour
    #[uniform(5)]
    pub shadow: Vec4,
    /// x: shadow offset px (<= the reserved room `shape.w`)
    #[uniform(6)]
    pub extra: Vec4,
}

impl UiMaterial for PlateMaterial {
    fn fragment_shader() -> ShaderRef {
        PLATE_SHADER.into()
    }
}

pub struct PlatePlugin;

impl Plugin for PlatePlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, PLATE_SHADER, "plate.wesl", Shader::from_wesl);
        app.add_plugins(UiMaterialPlugin::<PlateMaterial>::default()).init_resource::<PlateCache>();
    }
}

/// What a plate looks like: a style of the kit in one interaction state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Look {
    /// big panel: gradient fill, diagonal luminous edge
    Panel,
    /// HUD widget: translucent fill, cyan edge at half strength
    Hud,
    /// secondary button
    Button,
    ButtonHover,
    ButtonDown,
    /// primary button (cyan fill)
    Primary,
    PrimaryHover,
    /// "on" state of a toggle / segmented button
    On,
    /// tab
    Tab,
    TabHover,
    TabOn,
    /// home board cell / list cell
    Cell,
    CellHover,
    CellCurrent,
    /// timeline mechanic block
    Block,
    BlockHover,
    BlockCurrent,
    /// choice tokens: die (random), fixed, kept, and pending (changed for the next attempt)
    TokenDie,
    TokenFixed,
    TokenKept,
    TokenHover,
    /// neutral tag chip
    Chip,
    /// role tag chips / job icon frames (tank blue, healer green, DPS red)
    RoleTank,
    RoleHeal,
    RoleDps,
    /// tooltip / toast / modal
    Tip,
    Toast,
    Modal,
    /// the list of a drop-down (the kit's panel; the game theme draws `DropDownA`'s list frame)
    List,
    /// fail / clean bands of the debrief
    FailBand,
    OkBand,
    /// action button (hexagon) ready / on recast / active
    Action,
    ActionHover,
    ActionCooling,
    /// disabled control
    Disabled,
    /// A control that draws its own art in the game theme (slider, check box: `slider.rs`): in Strike the matching button
    /// look (normal, hover, pressed, disabled), in the game theme an empty plate.
    Bare,
    BareHover,
    BareDown,
    BareOff,
}

/// Outline of a plate (shader `shape.x`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// rectangle with some corners cut at 45 degrees (panels, cells, HUD widgets)
    Cut,
    /// parallelogram leaning right (Strike buttons, tabs, chips, tokens)
    Slant,
    /// rectangle with rounded corners (the FFXIV theme: every plate)
    Round,
}

impl Look {
    /// The look a `Bare*` look stands for in Strike (the other looks stand for themselves).
    pub fn base(self) -> Look {
        match self {
            Look::Bare => Look::Button,
            Look::BareHover => Look::ButtonHover,
            Look::BareDown => Look::ButtonDown,
            Look::BareOff => Look::Disabled,
            l => l,
        }
    }

    pub fn is_bare(self) -> bool {
        self.base() != self
    }

    /// Outline of this look in a theme: Strike's own, or rounded rectangles when the theme says so.
    pub fn shape(self, t: &Theme) -> Shape {
        if t.geo.round {
            Shape::Round
        } else {
            self.base().strike_shape()
        }
    }

    fn strike_shape(self) -> Shape {
        match self {
            Look::Button
            | Look::ButtonHover
            | Look::ButtonDown
            | Look::Primary
            | Look::PrimaryHover
            | Look::On
            | Look::Tab
            | Look::TabHover
            | Look::TabOn
            | Look::Chip
            | Look::RoleTank
            | Look::RoleHeal
            | Look::RoleDps
            | Look::TokenDie
            | Look::TokenFixed
            | Look::TokenKept
            | Look::TokenHover
            | Look::Disabled => Shape::Slant,
            _ => Shape::Cut,
        }
    }

    /// Room reserved for the shadow at the right and bottom of the node, px: the same for every state of a control,
    /// so a state change never moves the layout (a pressed button slides into its shadow instead).
    pub fn pad(self, t: &Theme) -> f32 {
        let base = match self.base() {
            Look::Panel | Look::Modal | Look::List => 5.0,
            Look::Hud | Look::Toast => 3.0,
            Look::Button | Look::ButtonHover | Look::ButtonDown | Look::Primary | Look::PrimaryHover | Look::On | Look::Disabled => 3.0,
            Look::Action | Look::ActionHover | Look::ActionCooling => 2.0,
            Look::Tab | Look::TabHover | Look::TabOn => 2.0,
            _ => 0.0,
        };
        (base * t.geo.shadow_scale).round()
    }

    /// Hard offset shadow, px (Strike `--psx/--psy`): buttons 3 (1 pressed), big panels 5, HUD widgets 3.
    pub fn shadow(self, t: &Theme) -> f32 {
        match self.base() {
            Look::ButtonDown => (1.0 * t.geo.shadow_scale).round().min(self.pad(t)),
            Look::Tab | Look::TabHover => 0.0,
            _ => self.pad(t),
        }
    }

    /// (fill top, fill bottom, edge bright, edge dim, vertical edge gradient, sheen)
    fn colors(self, t: &Theme) -> (Color, Color, Color, Color, bool, f32) {
        match self.base() {
            Look::Panel => (t.panel_top, t.panel_bottom, t.panel_edge_bright, t.panel_edge_dim, true, 0.18),
            Look::Hud => (t.hud_fill, t.hud_fill_bottom, t.hud_edge, t.panel_edge_dim, true, 0.12),
            Look::Button => (t.btn_fill_h, t.btn_fill, t.btn_edge, t.btn_edge, true, 0.25),
            Look::ButtonHover => (lighten(t.btn_fill_h, 0.06), t.btn_fill_h, t.accent, t.accent, false, 0.35),
            Look::ButtonDown => (t.btn_fill, t.btn_fill, t.accent, t.accent, false, 0.0),
            Look::Primary => (t.pri_top, t.pri_bottom, t.pri_edge, t.pri_bottom, true, 0.45),
            Look::PrimaryHover => (t.pri_fill_h, t.pri_top, t.pri_edge, t.pri_edge, false, 0.55),
            Look::On => (t.pri_top, t.pri_bottom, t.pri_edge, t.pri_bottom, true, 0.4),
            Look::Tab => (t.btn_fill, t.surface, t.edge, t.rule_soft, true, 0.1),
            Look::TabHover => (t.btn_fill_h, t.btn_fill, t.accent, t.edge, true, 0.25),
            Look::TabOn => (t.tab_on_top, t.tab_on_bottom, t.tab_on_edge, t.tab_on_bottom, true, 0.45),
            Look::Cell => (t.cell_fill_h, t.cell_fill, t.cell_edge, t.rule_soft, true, 0.12),
            Look::CellHover => (lighten(t.cell_fill_h, 0.05), t.cell_fill_h, t.accent, t.accent, true, 0.25),
            Look::CellCurrent => (hexa_mix(t.accent, t.cell_fill, 0.28), t.cell_fill, t.accent, t.accent, false, 0.2),
            Look::Block => (t.surface_3, t.surface_2, t.edge, t.rule_soft, true, 0.12),
            Look::BlockHover => (lighten(t.surface_3, 0.06), t.surface_2, t.accent, t.accent, false, 0.25),
            Look::BlockCurrent => (hexa_mix(t.accent, t.surface_2, 0.35), t.surface_2, t.accent, t.accent, false, 0.25),
            Look::TokenDie => (t.tok_fill, darken(t.tok_fill, 0.8), t.tok_edge, t.tok_edge, false, 0.25),
            Look::TokenFixed => (t.tokf_fill, darken(t.tokf_fill, 0.85), t.tokf_edge, t.tokf_edge, false, 0.3),
            Look::TokenKept => (t.tokl_fill, darken(t.tokl_fill, 0.8), t.tokl_edge, t.tokl_edge, false, 0.35),
            Look::TokenHover => (t.btn_fill_h, t.btn_fill, t.accent, t.accent, false, 0.4),
            Look::Chip => (t.surface_3, t.surface_2, t.edge, t.edge, false, 0.2),
            Look::RoleTank => (lighten(t.tank, 0.1), darken(t.tank, 0.6), lighten(t.tank, 0.45), t.tank, true, 0.35),
            Look::RoleHeal => (lighten(t.heal, 0.1), darken(t.heal, 0.6), lighten(t.heal, 0.45), t.heal, true, 0.35),
            Look::RoleDps => (lighten(t.dps, 0.1), darken(t.dps, 0.6), lighten(t.dps, 0.45), t.dps, true, 0.35),
            Look::Tip => (t.tip_fill, t.tip_fill, t.tip_edge, t.panel_edge_dim, true, 0.08),
            Look::Toast => (t.toast_fill, t.panel_bottom, t.toast_edge, t.toast_edge, false, 0.15),
            Look::Modal | Look::List => (t.panel_top, t.panel_bottom, t.panel_edge_bright, t.panel_edge_dim, true, 0.18),
            Look::FailBand => (t.fail, darken(t.fail, 0.65), lighten(t.fail, 0.25), t.fail, true, 0.3),
            Look::OkBand => (t.ok, darken(t.ok, 0.65), lighten(t.ok, 0.25), t.ok, true, 0.3),
            Look::Action => (t.surface_3, t.bg, t.panel_edge_bright, t.edge, true, 0.3),
            Look::ActionHover => (lighten(t.surface_3, 0.08), t.surface, t.accent, t.accent, false, 0.45),
            Look::ActionCooling => (t.surface, t.bg, t.edge, t.rule_soft, true, 0.0),
            Look::Disabled => (t.surface, t.surface, t.rule, t.rule, false, 0.0),
            Look::Bare | Look::BareHover | Look::BareDown | Look::BareOff => unreachable!("`base` maps the bare looks away"),
        }
    }
}

fn lighten(c: Color, k: f32) -> Color {
    let s = c.to_srgba();
    Color::srgba(s.red + (1.0 - s.red) * k, s.green + (1.0 - s.green) * k, s.blue + (1.0 - s.blue) * k, s.alpha)
}

/// `a` over `b` at strength `k` (opaque result).
fn hexa_mix(a: Color, b: Color, k: f32) -> Color {
    let (a, b) = (a.to_srgba(), b.to_srgba());
    Color::srgba(b.red + (a.red - b.red) * k, b.green + (a.green - b.green) * k, b.blue + (a.blue - b.blue) * k, b.alpha.max(0.9))
}

fn darken(c: Color, k: f32) -> Color {
    let s = c.to_srgba();
    Color::srgba(s.red * k, s.green * k, s.blue * k, s.alpha)
}

fn v4(c: Color) -> Vec4 {
    let l = c.to_linear();
    Vec4::new(l.red, l.green, l.blue, l.alpha)
}

/// Material handles per [`Look`] (created on first use, rebuilt when the theme changes).
#[derive(Resource, Default)]
pub struct PlateCache {
    map: HashMap<Look, Handle<PlateMaterial>>,
}

impl PlateCache {
    pub fn get(&mut self, look: Look, theme: &Theme, assets: &mut Assets<PlateMaterial>) -> Handle<PlateMaterial> {
        if let Some(h) = self.map.get(&look) {
            return h.clone();
        }
        let h = assets.add(material(look, theme));
        self.map.insert(look, h.clone());
        h
    }

    /// Rewrites every cached material from a new theme (handles stay valid): the hook for switching to another skin
    /// at run time (docs/tech/ui.md "Habillage"); the default theme never changes, so nothing calls it yet.
    pub fn retheme(&mut self, theme: &Theme, assets: &mut Assets<PlateMaterial>) {
        for (look, h) in &self.map {
            if let Some(mut m) = assets.get_mut(h) {
                *m = material(*look, theme);
            }
        }
    }
}

fn material(look: Look, theme: &Theme) -> PlateMaterial {
    let (ft, fb, eb, ed, vert, sheen) = look.colors(theme);
    let kind = match look.shape(theme) {
        Shape::Cut => 0.0,
        // (the shader also knows the hexagon, kind 1: no look of the kit uses it)
        Shape::Slant => 2.0,
        Shape::Round => 3.0,
    };
    // the looks dressed with the game's own art (`gameskin`) leave the plate empty: the art is the surface
    // (so do the bare looks: their controls draw their own game art, `slider.rs`)
    if theme.game.is_some() && (super::gameskin::art_of(look).is_some() || look.is_bare()) && super::gfx::available() {
        // (the tool tip's art is a thin frame: its dark fill stays under it, or the text floats over the scene)
        let fill = if look == Look::Tip { v4(ft) } else { Vec4::ZERO };
        return PlateMaterial {
            fill_top: fill,
            fill_bottom: if look == Look::Tip { v4(fb) } else { Vec4::ZERO },
            edge_bright: Vec4::ZERO,
            edge_dim: Vec4::ZERO,
            shape: Vec4::new(kind, 0.0, 0.0, look.pad(theme)),
            shadow: Vec4::ZERO,
            extra: Vec4::ZERO,
        };
    }
    PlateMaterial {
        fill_top: v4(ft),
        fill_bottom: v4(fb),
        edge_bright: v4(eb),
        edge_dim: v4(ed),
        shape: Vec4::new(kind, if vert { 1.0 } else { 0.0 }, sheen * theme.geo.sheen_scale, look.pad(theme)),
        shadow: v4(theme.shadow),
        extra: Vec4::new(look.shadow(theme), 0.0, 0.0, 0.0),
    }
}

/// The corner sizes a plate node carries for the shader, from the kit's size class `size` (`widgets::cut`, px).
pub fn corners(look: Look, size: f32, t: &Theme) -> BorderRadius {
    match look.shape(t) {
        Shape::Round => BorderRadius::all(px((size * t.geo.corner_scale).max(t.geo.round_min))),
        Shape::Cut => match look {
            Look::Hud | Look::Tip | Look::Toast => BorderRadius::px(0.0, 0.0, 0.0, size),
            Look::Action | Look::ActionHover | Look::ActionCooling => BorderRadius::px(0.0, size, 0.0, size),
            _ => BorderRadius::px(0.0, size, 0.0, 0.0),
        },
        Shape::Slant => BorderRadius::all(px(size)),
    }
}

/// Left padding a slanted control adds so its text stays clear of the slant (0 for the other shapes).
pub fn slant_pad(look: Look, size: f32, t: &Theme) -> f32 {
    if look.pad(t) > 0.0 && look.shape(t) == Shape::Slant { size * 0.5 } else { 0.0 }
}

/// What a plate node reserved at its creation (class size, shadow room, slant padding): the theme switch compares it
/// with the new theme's values and corrects the node (`skin`).
#[derive(Component, Clone, Copy, Debug)]
pub struct PlateGeo {
    pub size: f32,
    pub room: f32,
    pub slant: f32,
}

/// Role look of a seat.
pub fn role_look(slot: xivsim_sim_core::Slot) -> Look {
    use xivsim_sim_core::Slot::*;
    match slot {
        T1 | T2 => Look::RoleTank,
        H1 | H2 => Look::RoleHeal,
        _ => Look::RoleDps,
    }
}

/// The current look of a plate node; [`apply_looks`] swaps its material when it changes.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlateLook(pub Look);

pub fn apply_looks(
    mut q: Query<(&PlateLook, &mut MaterialNode<PlateMaterial>), Changed<PlateLook>>,
    theme: Res<Theme>,
    mut cache: ResMut<PlateCache>,
    mut assets: ResMut<Assets<PlateMaterial>>,
) {
    for (look, mut node) in &mut q {
        let h = cache.get(look.0, &theme, &mut assets);
        if node.0 != h {
            node.0 = h;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every tool tip has a dark fill under its art in both themes (the game theme's art is a thin frame: without the fill the text
    /// floats over the controls below it).
    #[test]
    fn tool_tip_has_a_fill_in_every_theme() {
        for id in super::super::theme::THEMES {
            let t = Theme::by_id(id);
            let (top, bottom, ..) = Look::Tip.colors(&t);
            assert!(top.to_srgba().alpha > 0.5 && bottom.to_srgba().alpha > 0.5, "{id}: tool tip fill is not opaque enough");
        }
    }
}
