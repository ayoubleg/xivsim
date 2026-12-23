//! Theme tokens of the interface: direction **Strike x FFXIV**, dark (docs/tech/ui.md "Jetons").
//!
//! Base: the mockup's Strike direction (`docs/ui-mockup/build/styles/20-strike.css`: slanted plates, hard offset
//! shadows, heavy italic condensed titles, thick framed focus with a pointer), moved toward the game's interface
//! language at the user's request (2026-12-02): dark translucent slate panels with a soft vertical gradient and a thin
//! light frame brighter at the top, warm gold / cream for headers and accents (Strike's hot yellow becomes the game's
//! gold), clean warm-white text with a dark edge readable over the 3D scene, slim bars with a light sheen, the game's
//! role colours (tank blue, healer green, DPS red), compact dense lists. Our own drawing only: no texture or font of
//! the game's interface.
//!
//! Colour meanings: gold = what can be touched (focus, selection, primary button) and headers; amber-gold = time
//! (cursor, clock, cast bar, "kept" token); red = a fail (always with a shape); violet = strat ghost.
//!
//! Themes are data: [`Theme`] is a resource holding every token (colours, [`Geometry`], [`Typo`]), built by
//! [`Theme::by_id`] from [`THEMES`] (`strike`, the default, and `ffxiv`) and swapped at run time (`skin.rs`; docs/tech/ui.md
//! "Thèmes"). Light theme: not done.

use bevy::prelude::*;

use crate::game::fonts::Face;

/// `#rrggbb` to an sRGB colour (compile-time friendly).
pub const fn hex(v: u32) -> Color {
    Color::srgb(((v >> 16) & 0xff) as f32 / 255.0, ((v >> 8) & 0xff) as f32 / 255.0, (v & 0xff) as f32 / 255.0)
}

/// `#rrggbb` with an alpha.
pub const fn hexa(v: u32, a: f32) -> Color {
    Color::srgba(((v >> 16) & 0xff) as f32 / 255.0, ((v >> 8) & 0xff) as f32 / 255.0, (v & 0xff) as f32 / 255.0, a)
}

/// Every colour token the kit uses. Field names follow the mockup's CSS variables (`--surface-2` -> `surface_2`).
/// The set is the full vocabulary of the skin (a second skin fills all of it), so some tokens are not read by the
/// current widgets yet.
#[allow(dead_code)]
#[derive(Resource, Clone, Debug, Reflect)]
pub struct Theme {
    /// identifier kept in the settings (`strike`, `ffxiv`), see [`THEMES`]
    #[reflect(ignore)]
    pub id: &'static str,
    /// shape, shadow and edge tokens
    #[reflect(ignore)]
    pub geo: Geometry,
    /// typography tokens
    #[reflect(ignore)]
    pub typo: Typo,
    pub bg: Color,
    pub surface: Color,
    pub surface_2: Color,
    pub surface_3: Color,
    pub ink: Color,
    pub ink_2: Color,
    pub ink_3: Color,
    pub rule: Color,
    pub rule_soft: Color,
    pub edge: Color,
    pub accent: Color,
    pub accent_text: Color,
    pub on_accent: Color,
    pub time: Color,
    pub on_time: Color,
    pub fail: Color,
    pub fail_soft: Color,
    pub ok: Color,
    pub ok_soft: Color,
    pub ghost: Color,
    pub info: Color,
    pub tank: Color,
    pub heal: Color,
    pub dps: Color,
    pub role_ink: Color,
    /// panel fill gradient (top, bottom) and frame (bright top, dim bottom)
    pub panel_top: Color,
    pub panel_bottom: Color,
    pub panel_edge_bright: Color,
    pub panel_edge_dim: Color,
    pub head_ink: Color,
    pub btn_fill: Color,
    pub btn_fill_h: Color,
    pub btn_edge: Color,
    pub btn_ink: Color,
    pub pri_top: Color,
    pub pri_bottom: Color,
    pub pri_fill_h: Color,
    pub pri_edge: Color,
    pub pri_ink: Color,
    pub tab_on_top: Color,
    pub tab_on_bottom: Color,
    pub tab_on_edge: Color,
    pub tab_on_ink: Color,
    pub cell_fill: Color,
    pub cell_fill_h: Color,
    pub cell_edge: Color,
    pub hud_fill: Color,
    pub hud_fill_bottom: Color,
    pub hud_edge: Color,
    pub hud_label: Color,
    pub row_h: Color,
    pub row_me: Color,
    pub bar_track: Color,
    pub cast_from: Color,
    pub cast_to: Color,
    pub frise_top: Color,
    pub frise_bottom: Color,
    pub frise_edge: Color,
    pub ruler_line: Color,
    pub cast_lane: Color,
    pub cast_lane_on: Color,
    pub tok_fill: Color,
    pub tok_edge: Color,
    pub tok_ink: Color,
    pub tokf_fill: Color,
    pub tokf_edge: Color,
    pub tokf_ink: Color,
    pub tokl_fill: Color,
    pub tokl_edge: Color,
    pub tokl_ink: Color,
    pub scrim: Color,
    pub toast_fill: Color,
    pub toast_edge: Color,
    pub tip_fill: Color,
    pub tip_edge: Color,
    pub glyph_fill: Color,
    pub glyph_edge: Color,
    pub glyph_ink: Color,
    /// hard offset shadow of the plates (Strike)
    pub shadow: Color,
    /// dark edge under every text (readability over the 3D scene)
    pub text_edge: Color,
    /// "classic" (cactbot-like) timeline skin: flat bar fill and track
    pub classic_fill: Color,
    pub classic_track: Color,
    /// timeline panel, themed skin. The data model and the fill rule are common to every theme, only the look of a row
    /// differs. `tl_lippe` picks the layout: true = cactbot's "lippe" skin (a row of the height of the text line, a THIN
    /// framed bar at its top, label and countdown over it, an amber blurred glow under the text), false = Strike's own
    /// (a line of text above a thin framed bar). Colours: track, frame (also the glow of the bar), fill, fill when
    /// imminent (Strike only), cast layer (xivsim's own, the CSS has none). All sizes logical px: row height (lippe),
    /// bar height WITHOUT its frame, frame width, frame radius, glow blur, gap between rows.
    pub tl_lippe: bool,
    pub tl_track: Color,
    pub tl_edge: Color,
    pub tl_fill: Color,
    pub tl_fill_soon: Color,
    pub tl_cast: Color,
    pub tl_row_h: f32,
    pub tl_bar_h: f32,
    pub tl_edge_w: f32,
    pub tl_radius: f32,
    pub tl_glow: f32,
    pub tl_gap: f32,
    /// lippe text: colour, horizontal padding, colour / blur radius / offsets of the text-shadow list
    pub tl_text: Color,
    pub tl_pad: f32,
    pub tl_text_glow: Color,
    pub tl_text_blur: f32,
    pub tl_text_shadows: [(f32, f32); 3],
    /// lippe text weight: radius (layout units) the glyphs of the game font are thickened by (faux bold, `Glow::bold`;
    /// the game's fonts have no bold face); 0 = the font's own weight
    pub tl_bold: f32,
    /// the timeline panel has no window around it (no background, frame, title): only its rows, as in cactbot's lippe.
    /// It stays an element of the HUD layout (moved and hidden in layout mode)
    pub tl_bare: bool,
    /// names of hostile entities on their nameplates (the game's enemy tint)
    pub enemy_ink: Color,
    /// party row of the seat the camera follows (tint and frame)
    pub row_follow: Color,
    /// text colour of the "on" state of a toggle / segmented button (on the `On` plate)
    pub on_sel: Color,
    /// soft glow at the top of the home board / gallery background
    pub bg_glow: Color,
    /// panel header band (left end of its gradient) and the rule under it
    pub head_band: Color,
    pub head_rule: Color,
    /// light sheen on the upper half of a bar (top, bottom)
    pub bar_sheen_hi: Color,
    pub bar_sheen_lo: Color,
    /// layout metrics (UI units, before the interface scale): gap between stacked controls, inner padding of a
    /// panel, height of one line of the hint bar
    pub gap: f32,
    pub pad: f32,
    pub hint_height: f32,
    /// choices window: width of the window, height of its scrolling body (percent of the window height), smallest
    /// width of a value button, width of a grid cell, smallest width of a list selector
    pub choice_w: f32,
    pub choice_body_vh: f32,
    pub cell_min: f32,
    pub grid_cell_w: f32,
    pub sel_w: f32,
    /// multiplayer table: smallest width of the panel and widths of the seat, nickname, badge and ping columns (the
    /// actions take the rest); width of the camera tool's panel
    pub players_w: f32,
    pub players_seat_w: f32,
    pub players_nick_w: f32,
    pub players_badge_w: f32,
    pub players_ping_w: f32,
    pub cam_panel_w: f32,
    /// camera tool's panel: distance from the top of the window, percent of its height
    pub cam_panel_top: f32,
    /// touch controls: ring and knob of the virtual stick (fill, frame), smallest touchable size, stick radius (UI units)
    pub stick_fill: Color,
    pub stick_edge: Color,
    pub knob_fill: Color,
    pub knob_edge: Color,
    pub touch_min: f32,
    pub stick_radius: f32,
    /// the game's own interface art (fonts, atlas parts, nine-grids, layouts) this theme draws with, when it does
    #[reflect(ignore)]
    pub game: Option<GameSkin>,
}

/// A game font: family (0 AXIS, 1 MiedingerMid, 2 Meidinger, 3 TrumpGothic, 4 Jupiter) and size, i.e. the FDT
/// `common/font/<family>_<size>.fdt` ([`super::gfx::font_name`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GFont(pub u8, pub u8);

impl GFont {
    pub fn name(&self) -> String {
        super::gfx::font_name(self.0, self.1)
    }
}

/// A part of a ULD atlas: the ULD (`ui/uld/<uld>.uld`), its part list and part number, and for a nine-grid its
/// borders (top, bottom, left, right) in the layout's pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GPart {
    pub uld: &'static str,
    pub list: u32,
    pub part: u32,
    pub grid: Option<[i16; 4]>,
}

const fn gp(uld: &'static str, list: u32, part: u32) -> GPart {
    GPart { uld, list, part, grid: None }
}

const fn gg(uld: &'static str, list: u32, part: u32, grid: [i16; 4]) -> GPart {
    GPart { uld, list, part, grid: Some(grid) }
}

/// The game's art a theme draws with, as data: which font each text style of the kit uses, which part / nine-grid each
/// component of the kit is cut from, and which ULD lays out each HUD element (positions and sizes are the ULD's own).
/// Sources: `docs/tech/ui-game-assets.md` (element -> ULD -> textures, fonts per element, parts and grids).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GameSkin {
    // fonts of the kit's text styles (window titles TrumpGothic_23, bodies AXIS_12 / 14, figures MiedingerMid)
    pub h1: GFont,
    pub h2: GFont,
    pub label: GFont,
    pub button: GFont,
    pub body: GFont,
    pub small: GFont,
    pub num: GFont,
    pub num_big: GFont,
    pub tiny: GFont,
    // parts of the kit's components
    /// 48 x 48 frame of an action / status icon (`IconA_Frame`)
    pub icon_frame: GPart,
    /// 160 x 20 gauge: frame, track, fills (grids of 7 px)
    pub gauge_frame: GPart,
    pub gauge_track: GPart,
    pub gauge_fill: GPart,
    /// row background of a list entry (grid of 20 px, `PartyList_Bg`)
    pub row_bg: GPart,
    /// 204 x 20 cast gauge frame and its 188 x 7 fill of the enemy / target cast bar (`PartyList_GaugeCast`)
    pub cast_frame: GPart,
    pub cast_fill: GPart,
    // ULD of each HUD element
    pub cast_bar: &'static str,
    pub target_info: &'static str,
    pub party_list: &'static str,
    pub enemy_list: &'static str,
    pub action_bar: &'static str,
    pub status: &'static str,
}

impl GameSkin {
    pub const FFXIV: GameSkin = GameSkin {
        h1: GFont(3, 34),
        h2: GFont(3, 23),
        label: GFont(0, 12),
        button: GFont(0, 14),
        body: GFont(0, 14),
        small: GFont(0, 12),
        num: GFont(1, 12),
        num_big: GFont(1, 18),
        // Meidinger has capitals only: the labels that carry letters use AXIS (the game's text face)
        tiny: GFont(0, 12),
        icon_frame: gp("castbar", 1, 0),
        gauge_frame: gp("castbar", 2, 0),
        gauge_track: gp("castbar", 2, 5),
        gauge_fill: gg("castbar", 2, 2, [0, 0, 7, 7]),
        row_bg: gg("partylist", 7, 0, [20, 20, 20, 20]),
        cast_frame: gp("targetinfocastbar", 2, 1),
        cast_fill: gp("targetinfocastbar", 2, 0),
        cast_bar: "castbar",
        target_info: "targetinfo",
        party_list: "partylist",
        enemy_list: "enemylist",
        action_bar: "actionbar",
        status: "status",
    };

    /// The game font of a kit text style.
    pub fn font(&self, s: super::text::Style) -> GFont {
        use super::text::Style::*;
        match s {
            H1 => self.h1,
            H2 => self.h2,
            Label => self.label,
            Button => self.button,
            Body => self.body,
            Small => self.small,
            Num => self.num,
            NumBig => self.num_big,
            Tiny => self.tiny,
        }
    }
}

impl Theme {
    /// Strike x FFXIV, dark (the default theme).
    pub fn strike_xiv_dark() -> Theme {
        let gold = hex(0xf0c45a);
        Theme {
            id: "strike",
            geo: Geometry::STRIKE,
            typo: Typo::strike(),
            on_sel: hex(0x1a1407),
            bg_glow: hex(0x2a2a30),
            head_band: hexa(0xf0c45a, 0.16),
            head_rule: hexa(0xf0c45a, 0.35),
            bar_sheen_hi: Color::srgba(1.0, 1.0, 1.0, 0.35),
            bar_sheen_lo: Color::srgba(1.0, 1.0, 1.0, 0.05),
            bg: hex(0x0d0e11),
            surface: hex(0x1b1d22),
            surface_2: hex(0x24272e),
            surface_3: hex(0x393e49),
            ink: hex(0xf6f2e9),
            ink_2: hex(0xd5cfc2),
            ink_3: hex(0xa7a093),
            rule: hex(0x494d56),
            rule_soft: hex(0x2a2c32),
            edge: hexa(0xffffff, 0.22),
            accent: gold,
            accent_text: hex(0xf6d27e),
            on_accent: hex(0x1a1407),
            time: hex(0xffcf5c),
            on_time: hex(0x1a1200),
            fail: hex(0xff4b36),
            fail_soft: hex(0x4a1610),
            ok: hex(0x62d67f),
            ok_soft: hex(0x123a20),
            ghost: hex(0xc49cff),
            info: hex(0x5fb4ff),
            tank: hex(0x4a7be0),
            heal: hex(0x52ad42),
            dps: hex(0xd0473e),
            role_ink: hex(0xffffff),
            panel_top: hexa(0x2c2f36, 0.94),
            panel_bottom: hexa(0x131418, 0.94),
            panel_edge_bright: hexa(0xfff0d0, 0.62),
            panel_edge_dim: hexa(0xffffff, 0.14),
            head_ink: hex(0xf5dfaa),
            btn_fill: hex(0x2d3038),
            btn_fill_h: hex(0x484d59),
            btn_edge: hexa(0xffffff, 0.28),
            btn_ink: hex(0xf6f2e9),
            pri_top: hex(0xf8d673),
            pri_bottom: hex(0xdda836),
            pri_fill_h: hex(0xffe28e),
            pri_edge: hex(0xfff3c4),
            pri_ink: hex(0x1a1407),
            tab_on_top: hex(0xf6d06a),
            tab_on_bottom: hex(0xdda836),
            tab_on_edge: hex(0xfff3c4),
            tab_on_ink: hex(0x1a1407),
            cell_fill: hex(0x22252b),
            cell_fill_h: hex(0x393e49),
            cell_edge: hexa(0xffffff, 0.16),
            hud_fill: hexa(0x25282e, 0.82),
            hud_fill_bottom: hexa(0x101114, 0.82),
            hud_edge: hexa(0xfff0d0, 0.45),
            hud_label: hex(0xf5dfaa),
            row_h: hexa(0xffffff, 0.08),
            row_me: hexa(0xf0c45a, 0.22),
            bar_track: hexa(0x050506, 0.7),
            cast_from: hex(0xd98f22),
            cast_to: hex(0xffe08a),
            frise_top: hexa(0x22252b, 0.94),
            frise_bottom: hexa(0x111215, 0.94),
            frise_edge: hexa(0xfff0d0, 0.4),
            ruler_line: hex(0xa7a093),
            cast_lane: hexa(0xffffff, 0.06),
            cast_lane_on: hexa(0xf0c45a, 0.3),
            tok_fill: hex(0x393e49),
            tok_edge: hexa(0xffffff, 0.32),
            tok_ink: hex(0xf6f2e9),
            tokf_fill: hex(0xf6f2e9),
            tokf_edge: hex(0xffffff),
            tokf_ink: hex(0x15161a),
            tokl_fill: gold,
            tokl_edge: hex(0xfff3c4),
            tokl_ink: hex(0x1a1407),
            scrim: hexa(0x000000, 0.66),
            toast_fill: hexa(0x24272e, 0.96),
            toast_edge: gold,
            tip_fill: hexa(0x121317, 0.97),
            tip_edge: hexa(0xfff0d0, 0.5),
            glyph_fill: hex(0xf6f2e9),
            glyph_edge: hex(0xf6f2e9),
            glyph_ink: hex(0x15161a),
            shadow: hexa(0x000000, 0.6),
            text_edge: hexa(0x000000, 0.85),
            classic_fill: hex(0x3f8fd8),
            classic_track: hexa(0x000000, 0.55),
            // Strike's own look (not cactbot's): a line of text above a thin framed bar, amber on dark, the bar
            // turning gold when imminent.
            tl_lippe: false,
            tl_track: hex(0x2a1d08),
            tl_edge: hex(0xaa6e03),
            tl_fill: hex(0xe6e6e6),
            tl_fill_soon: hex(0xffcf5c),
            tl_cast: hex(0xff7a2e),
            tl_row_h: 0.0,
            tl_bar_h: 4.0,
            tl_edge_w: 1.0,
            tl_radius: 0.0,
            tl_glow: 0.0,
            tl_gap: 5.0,
            tl_text: hex(0xffffff),
            tl_pad: 0.0,
            tl_text_glow: Color::NONE,
            tl_text_blur: 0.0,
            tl_text_shadows: [(0.0, 0.0); 3],
            tl_bold: 0.0,
            tl_bare: false,
            enemy_ink: hex(0xffb9a6),
            row_follow: hexa(0x5fb4ff, 0.2),
            gap: 8.0,
            pad: 14.0,
            hint_height: 28.0,
            choice_w: 940.0,
            choice_body_vh: 64.0,
            cell_min: 44.0,
            grid_cell_w: 112.0,
            sel_w: 300.0,
            players_w: 1100.0,
            players_seat_w: 64.0,
            players_nick_w: 190.0,
            players_badge_w: 140.0,
            players_ping_w: 76.0,
            cam_panel_w: 280.0,
            cam_panel_top: 40.0,
            stick_fill: hexa(0x131418, 0.45),
            stick_edge: hexa(0xfff0d0, 0.5),
            knob_fill: hexa(0xf0c45a, 0.55),
            knob_edge: hexa(0xfff3c4, 0.9),
            touch_min: 44.0,
            stick_radius: 56.0,
            game: None,
        }
    }

    /// Role colour of a seat (tank / healer / dps).
    pub fn role(&self, slot: xivsim_sim_core::Slot) -> Color {
        use xivsim_sim_core::Slot::*;
        match slot {
            T1 | T2 => self.tank,
            H1 | H2 => self.heal,
            _ => self.dps,
        }
    }
}

impl Default for Theme {
    fn default() -> Theme {
        Theme::strike_xiv_dark()
    }
}

/// Identifiers of the themes in the settings selector. Strike is always available.
pub const THEMES: [&str; 2] = ["strike", "ffxiv"];

/// An unset preference follows the available art. Temporary absence of the
/// files must never overwrite a player's saved choice in either direction.
pub fn selected(preference: &str, has_game_ui: bool) -> &'static str {
    match preference {
        "" | "ffxiv" if has_game_ui => "ffxiv",
        _ => "strike",
    }
}

#[test]
fn theme_uses_available_game_art_by_default_and_respects_explicit_choices() {
    assert_eq!(selected("", true), "ffxiv");
    assert_eq!(selected("", false), "strike");
    assert_eq!(selected("strike", true), "strike");
    assert_eq!(selected("ffxiv", false), "strike");
    assert_eq!(selected("ffxiv", true), "ffxiv");
    assert_eq!(selected("unknown", true), "strike");
}

/// The themes the settings offer: every theme, except the ones that draw with the game's files when those are absent
/// (the public version has none: "ffxiv" is then not offered and a saved choice of it falls back to the default).
pub fn offered() -> Vec<&'static str> {
    THEMES.iter().copied().filter(|t| *t != "ffxiv" || super::gfx::available()).collect()
}

/// Shape, shadow and edge tokens of a theme: how the plates are drawn, independent of their colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    /// true: plates are plain rectangles with rounded corners; false: Strike's slanted controls and cut corners
    pub round: bool,
    /// rounded corner radius = the kit's size class (`widgets::cut`, px) times this, at least `round_min`
    pub corner_scale: f32,
    pub round_min: f32,
    /// multiplier of the hard offset shadow of the plates (0 = none; the room it takes goes too)
    pub shadow_scale: f32,
    /// light frame width of the plates, px
    pub edge_px: f32,
    /// multiplier of the plates' sheen (soft light under the top edge)
    pub sheen_scale: f32,
    /// width of the keyboard / pad focus frame, px
    pub focus_px: f32,
    /// board layout (home): width a panel asks for, the least it shrinks to and the most it grows to, logical px.
    /// Panels wrap under each other when the width does not fit; the page scrolls when the height does not.
    pub panel_basis: f32,
    pub panel_min: f32,
    pub panel_max: f32,
    /// room the window art takes inside the node (left, top, right, bottom, px): a plate with the game's window frame keeps
    /// its content out of the frame's rim. ffxiv: the gradation node of `SelectString` component 1010 sits 4 / 4 / 4 / 12
    /// inside the background (ui-game-assets.md); 0 for the kit's own plates.
    pub frame_inset: [f32; 4],
    /// the same for the drop-down list art (`configsystem` component 1015: rows at 9, 7, 9 from the edges, 12 below);
    /// 0 for the kit's own list (the list then keeps its own padding)
    pub list_inset: [f32; 4],
}

impl Geometry {
    /// Strike: slanted controls, cut corners, hard 3 / 5 px shadow, 1 px frame, thick focus frame.
    pub const STRIKE: Geometry = Geometry { round: false, corner_scale: 1.0, round_min: 0.0, shadow_scale: 1.0, edge_px: 1.0, sheen_scale: 1.0, focus_px: 3.0, panel_basis: 460.0, panel_min: 320.0, panel_max: 560.0, frame_inset: [0.0; 4], list_inset: [0.0; 4] };
    /// FFXIV: slate rectangles with slightly rounded corners, no drop shadow, thin frame, discreet sheen, thin focus.
    pub const FFXIV: Geometry = Geometry { round: true, corner_scale: 0.4, round_min: 2.0, shadow_scale: 0.0, edge_px: 1.0, sheen_scale: 0.55, focus_px: 2.0, panel_basis: 460.0, panel_min: 320.0, panel_max: 560.0, frame_inset: [4.0, 4.0, 4.0, 12.0], list_inset: [9.0, 7.0, 9.0, 12.0] };
}

/// One text style: face, size (px), weight, italic (synthesized), letter spacing (px).
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub face: Face,
    pub size: f32,
    pub weight: u16,
    pub italic: bool,
    pub spacing: f32,
}

const fn spec(face: Face, size: f32, weight: u16, italic: bool, spacing: f32) -> Spec {
    Spec { face, size, weight, italic, spacing }
}

/// Typography tokens of a theme (the kit's nine text styles, `text::Style`).
#[derive(Clone, Copy, Debug)]
pub struct Typo {
    pub h1: Spec,
    pub h2: Spec,
    pub label: Spec,
    pub button: Spec,
    pub body: Spec,
    pub small: Spec,
    pub num: Spec,
    pub num_big: Spec,
    pub tiny: Spec,
    /// titles, labels and buttons written in capitals (the `upper` flag of the kit's labels)
    pub caps: bool,
    /// text shadow offset, px
    pub shadow: Vec2,
}

impl Typo {
    /// Strike: heavy italic condensed titles and buttons, Barlow text, mono figures, capitals.
    pub const fn strike() -> Typo {
        Typo {
            h1: spec(Face::Condensed, 46.0, 700, true, 0.5),
            h2: spec(Face::Condensed, 20.0, 700, true, 0.4),
            label: spec(Face::Condensed, 13.0, 700, false, 1.0),
            button: spec(Face::Condensed, 15.0, 700, true, 0.6),
            body: spec(Face::Text, 14.0, 500, false, 0.0),
            small: spec(Face::Text, 12.0, 500, false, 0.0),
            num: spec(Face::Mono, 12.0, 600, false, 0.0),
            num_big: spec(Face::Mono, 20.0, 700, false, 0.0),
            tiny: spec(Face::Condensed, 12.0, 700, false, 0.0),
            caps: true,
            shadow: Vec2::new(1.0, 1.0),
        }
    }

    /// FFXIV: a humanist grotesque like the game's (Barlow, OFL, already bundled), upright, mixed case.
    pub const fn ffxiv() -> Typo {
        Typo {
            h1: spec(Face::Text, 36.0, 600, false, 0.3),
            h2: spec(Face::Text, 17.0, 600, false, 0.2),
            label: spec(Face::Condensed, 14.0, 600, false, 0.3),
            button: spec(Face::Text, 14.0, 600, false, 0.2),
            body: spec(Face::Text, 14.0, 500, false, 0.0),
            small: spec(Face::Text, 12.0, 500, false, 0.0),
            num: spec(Face::Text, 12.0, 600, false, 0.0),
            num_big: spec(Face::Text, 20.0, 600, false, 0.0),
            tiny: spec(Face::Condensed, 12.5, 600, false, 0.2),
            caps: false,
            shadow: Vec2::new(1.0, 1.0),
        }
    }

    /// A title as the theme writes it (capitals or not).
    pub fn case(&self, s: impl Into<String>) -> String {
        let s = s.into();
        if self.caps { s.to_uppercase() } else { s }
    }

    pub fn of(&self, s: super::text::Style) -> Spec {
        use super::text::Style::*;
        match s {
            H1 => self.h1,
            H2 => self.h2,
            Label => self.label,
            Button => self.button,
            Body => self.body,
            Small => self.small,
            Num => self.num,
            NumBig => self.num_big,
            Tiny => self.tiny,
        }
    }
}

/// What the text helpers read without a `Theme` in hand: the typography and the text edge of the active theme.
#[derive(Clone, Copy)]
pub struct Active {
    pub typo: Typo,
    pub edge: Color,
}

static ACTIVE: std::sync::RwLock<Option<Active>> = std::sync::RwLock::new(None);

/// The typography and text edge of the active theme (Strike until one is activated).
pub fn active() -> Active {
    ACTIVE.read().ok().and_then(|a| *a).unwrap_or(Active { typo: Typo::strike(), edge: hexa(0x000000, 0.85) })
}

impl Theme {
    /// The theme of this identifier (the default, Strike, for an unknown one).
    pub fn by_id(id: &str) -> Theme {
        match id {
            "ffxiv" => Theme::ffxiv(),
            _ => Theme::strike_xiv_dark(),
        }
    }

    /// Makes this theme the one the text helpers read (call when it becomes the `Theme` resource).
    pub fn activate(&self) {
        if let Ok(mut a) = ACTIVE.write() {
            *a = Some(Active { typo: self.typo, edge: self.text_edge });
        }
    }

    /// Interface key of the theme's name in the settings selector.
    pub fn name_key(id: &str) -> String {
        format!("ui-theme-{id}")
    }

    /// FFXIV: the language of the game's own HUD, drawn by us. Dark translucent slate windows with a thin light frame
    /// and slightly rounded corners, plain white-cream text with a dark edge, gold for the active and for headers,
    /// discreet rectangular buttons, no slant, no drop shadow, Barlow in mixed case.
    pub fn ffxiv() -> Theme {
        let gold = hex(0xe5ca89);
        let frame = 0xc8b48c;
        Theme {
            id: "ffxiv",
            geo: Geometry::FFXIV,
            typo: Typo::ffxiv(),
            bg: hex(0x0b0c0f),
            surface: hex(0x242426),
            surface_2: hex(0x303033),
            surface_3: hex(0x444342),
            ink: hex(0xf5f2ea),
            ink_2: hex(0xd7d1c5),
            ink_3: hex(0xaba595),
            rule: hex(0x3b3e46),
            rule_soft: hex(0x2a2c33),
            edge: hexa(frame, 0.3),
            accent: gold,
            accent_text: hex(0xf0d890),
            on_accent: hex(0x1a1407),
            on_sel: hex(0xfff0c8),
            time: hex(0xf0c860),
            on_time: hex(0x1a1200),
            panel_top: hexa(0x39383a, 0.88),
            panel_bottom: hexa(0x212123, 0.9),
            panel_edge_bright: hexa(frame, 0.62),
            panel_edge_dim: hexa(frame, 0.2),
            head_ink: hex(0xffedbb),
            head_band: hexa(0xffffff, 0.05),
            head_rule: hexa(frame, 0.32),
            bg_glow: hex(0x23262d),
            btn_fill: hex(0x38383b),
            btn_fill_h: hex(0x57534c),
            btn_edge: hexa(frame, 0.42),
            btn_ink: hex(0xf5f2ea),
            pri_top: hex(0x745a2b),
            pri_bottom: hex(0x3a2a12),
            pri_fill_h: hex(0x6a5829),
            pri_edge: hex(0xe5ca89),
            pri_ink: hex(0xfff0c8),
            tab_on_top: hex(0x695127),
            tab_on_bottom: hex(0x392b14),
            tab_on_edge: hex(0xe5ca89),
            tab_on_ink: hex(0xf6e2a4),
            cell_fill: hex(0x1d1f25),
            cell_fill_h: hex(0x444342),
            cell_edge: hexa(frame, 0.2),
            hud_fill: hexa(0x252426, 0.74),
            hud_fill_bottom: hexa(0x121214, 0.8),
            hud_edge: hexa(frame, 0.45),
            hud_label: hex(0xffedbb),
            row_h: hexa(0xffffff, 0.07),
            row_me: hexa(0xe5ca89, 0.16),
            bar_track: hexa(0x000000, 0.6),
            cast_from: hex(0xcf9a2e),
            cast_to: hex(0xffe9a8),
            frise_top: hexa(0x323134, 0.88),
            frise_bottom: hexa(0x1b1a1c, 0.9),
            frise_edge: hexa(frame, 0.4),
            ruler_line: hex(0xaba595),
            cast_lane_on: hexa(0xe5ca89, 0.3),
            tokl_fill: hex(0xb89a52),
            tokl_edge: hex(0xf0dca4),
            toast_fill: hexa(0x38383b, 0.95),
            toast_edge: gold,
            tip_fill: hexa(0x121214, 0.96),
            tip_edge: hexa(frame, 0.5),
            bar_sheen_hi: Color::srgba(1.0, 1.0, 1.0, 0.28),
            bar_sheen_lo: Color::srgba(1.0, 1.0, 1.0, 0.04),
            knob_fill: hexa(0xe5ca89, 0.5),
            stick_edge: hexa(frame, 0.5),
            game: Some(GameSkin::FFXIV),
            // the timeline: cactbot's lippe skin to the letter (`ui/raidboss/skins/lippe/lippe.css`, `raidboss.css`;
            // CSS px = layout units 1:1)
            tl_lippe: true,
            // lippe.css `timer-bar::part(timerbar-bg)`: background-color #312008
            tl_track: hex(0x312008),
            // lippe.css `timerbar-bg`: border 1px solid #aa6e03 (also the colour of its box-shadow)
            tl_edge: hex(0xaa6e03),
            // lippe.css `timerbar-fg`: background-color #fff
            tl_fill: hex(0xffffff),
            tl_fill_soon: hex(0xffffff),
            // xivsim's own (the CSS has no cast layer): the orange of the game's cast bars
            tl_cast: hex(0xff7a2e),
            // raidboss.css `.timer-bar`: height 18px
            tl_row_h: 18.0,
            // lippe.css `timerbar-bg` / `timerbar-fg`: height 5px
            tl_bar_h: 5.0,
            // lippe.css `timerbar-bg`: border 1px
            tl_edge_w: 1.0,
            // lippe.css `timerbar-bg`: border-radius 1px
            tl_radius: 1.0,
            // lippe.css `timerbar-bg`: box-shadow 0 0 8px 0 #aa6e03 (blur 8)
            tl_glow: 8.0,
            // raidboss.css `.timer-bar`: margin-bottom 2
            tl_gap: 2.0,
            // raidboss.css `.text`: color white (bold arial, 14px)
            tl_text: hex(0xffffff),
            // timerbar.ts `.timerbar-lefttext` / `-righttext`: padding 0 0.4em, 14px font = 5.6
            tl_pad: 5.6,
            // lippe.css `timer-bar::part(text)`: text-shadow 0 0 3px #aa6e03, 0 1px 3px #aa6e03, 0 -1px 3px #aa6e03
            tl_text_glow: hex(0xaa6e03),
            tl_text_blur: 3.0,
            tl_text_shadows: [(0.0, 0.0), (0.0, 1.0), (0.0, -1.0)],
            // raidboss.css `.text`: font-weight bold. The game's fonts (AXIS, Meidinger...) have no bold face and none of
            // the loaded ones is a bolder AXIS (Meidinger / Trump are other designs, caps and figures), so the AXIS body
            // glyphs are thickened. 0.45 layout units is a house value [choix], tuned on captures
            tl_bold: 0.45,
            // lippe shows bare rows, no window
            tl_bare: true,
            // same lippe values as the base theme (see there): only the font and the panel frame differ per theme
            ..Theme::strike_xiv_dark()
        }
    }
}

impl Default for Geometry {
    fn default() -> Geometry {
        Geometry::STRIKE
    }
}

impl Default for Typo {
    fn default() -> Typo {
        Typo::strike()
    }
}
