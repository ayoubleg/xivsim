//! Theme switch at run time (docs/tech/ui.md "Thèmes"). The screens read their colours, shapes and fonts from the
//! [`Theme`] when they build, so switching theme must also correct what is already on screen:
//!
//! - the plate materials are rewritten in place (`PlateCache::retheme`);
//! - every colour of a node (text, background, border, gradient stops, shadows, the ink sets of the controls) that
//!   equals a colour token of the old theme is replaced by the same token of the new one (the alpha scales with it,
//!   so `accent.with_alpha(0.35)` stays an accent at 35 %);
//! - texts take the new typography (`StyleTag`), plates their new corners, frame width and shadow room (`PlateGeo`);
//! - labels re-render (capitals or not).
//!
//! A colour that is no token (a mix computed at build time) keeps its value until its screen is rebuilt or its
//! system writes it again from the live theme, which the HUD does every time a state changes.

use bevy::prelude::*;
use bevy::reflect::structs::Struct;
use bevy::text::LetterSpacing;

use super::input::ReticleFrame;
use super::plate::{self, PlateCache, PlateGeo, PlateLook, PlateMaterial};
use super::text::StyleTag;
use super::theme::Theme;
use super::widgets::InkSet;
use crate::ui::settings::UiSettings;

/// The colour tokens of a theme, in field order (the same order in every theme: one struct).
fn palette(t: &Theme) -> Vec<Color> {
    (0..t.field_len()).filter_map(|i| t.field_at(i)?.try_downcast_ref::<Color>().copied()).collect()
}

/// Old token colour -> new token colour, for the tokens that differ.
struct Remap(Vec<(Srgba, Srgba)>);

impl Remap {
    fn new(old: &Theme, new: &Theme) -> Remap {
        Remap(palette(old).into_iter().zip(palette(new)).map(|(o, n)| (o.to_srgba(), n.to_srgba())).filter(|(o, n)| o != n).collect())
    }

    fn color(&self, c: Color) -> Color {
        let s = c.to_srgba();
        // fully transparent: not a token whatever its rgb
        if s.alpha <= 0.0 {
            return c;
        }
        let rgb = |o: &Srgba| (o.red - s.red).abs() < 0.002 && (o.green - s.green).abs() < 0.002 && (o.blue - s.blue).abs() < 0.002;
        if let Some((_, n)) = self.0.iter().find(|(o, _)| rgb(o) && (o.alpha - s.alpha).abs() < 0.01) {
            return Color::Srgba(*n);
        }
        if let Some((o, n)) = self.0.iter().find(|(o, _)| rgb(o)) {
            let a = if o.alpha > 0.0 { (s.alpha / o.alpha * n.alpha).clamp(0.0, 1.0) } else { n.alpha };
            return Color::srgba(n.red, n.green, n.blue, a);
        }
        c
    }
}

/// Spread of the focus frame's shadow: none at all when the theme has no shadow (offset 0 would leave a dark box of the
/// frame's size drawn over the focused control; the game theme has no shadow).
pub fn reticle_spread(theme: &Theme) -> Val {
    if theme.geo.shadow_scale > 0.0 { px(0) } else { px(-1000) }
}

/// The theme what is on screen was built with.
#[derive(Resource, Default)]
pub struct Built(Option<Theme>);

/// Runs in `First`, before [`pick`] and [`retheme`]: a switch then always finds nodes of one theme only, the old one. In the middle of
/// a frame it would also convert what the frame had just built in the new colours (two tokens may share a value: the timeline's
/// background took the colour of the shadow).
pub fn remember(theme: Res<Theme>, mut built: ResMut<Built>) {
    if built.0.is_none() {
        built.0 = Some(theme.clone());
    }
}

/// Keeps the `Theme` resource at the theme the settings name (hot switch from the settings selector).
pub fn pick(s: Option<Res<UiSettings>>, mut theme: ResMut<Theme>, mut last_available: Local<bool>) {
    let Some(s) = s else { return };
    let available = super::gfx::available();
    if !s.is_changed() && *last_available == available {
        return;
    }
    *last_available = available;
    let want = super::theme::selected(&s.theme, available);
    if theme.id != want {
        *theme = Theme::by_id(want);
        theme.activate();
    }
}

#[allow(clippy::too_many_arguments)]
pub fn retheme(
    theme: Res<Theme>,
    mut built: ResMut<Built>,
    mut cache: ResMut<PlateCache>,
    mut mats: ResMut<Assets<PlateMaterial>>,
    mut texts: Query<(&StyleTag, &mut TextFont, &mut LetterSpacing, &mut TextShadow)>,
    mut inks: Query<&mut TextColor>,
    mut backs: Query<&mut BackgroundColor>,
    mut borders: Query<&mut BorderColor>,
    mut grads: Query<&mut BackgroundGradient>,
    mut shadows: Query<&mut BoxShadow, Without<ReticleFrame>>,
    mut frames: Query<(&mut Node, &mut BoxShadow), (With<ReticleFrame>, Without<PlateLook>)>,
    mut sets: Query<&mut InkSet>,
    mut plates: Query<(&PlateLook, &mut PlateGeo, &mut Node), Without<ReticleFrame>>,
) {
    if !theme.is_changed() {
        return;
    }
    let Some(old) = built.0.replace(theme.clone()).filter(|old| old.id != theme.id) else { return };
    let _cost = super::Cost::start();
    theme.activate();
    let map = Remap::new(&old, &theme);
    cache.retheme(&theme, &mut mats);
    for (tag, mut font, mut spacing, mut shadow) in &mut texts {
        let f = tag.0.font();
        font.font = f.font;
        font.font_size = f.font_size;
        font.weight = f.weight;
        font.style = f.style;
        *spacing = LetterSpacing::Px(tag.0.spacing());
        *shadow = super::text::edge();
    }
    for mut c in &mut inks {
        c.0 = map.color(c.0);
    }
    for mut c in &mut backs {
        c.0 = map.color(c.0);
    }
    for mut b in &mut borders {
        b.top = map.color(b.top);
        b.right = map.color(b.right);
        b.bottom = map.color(b.bottom);
        b.left = map.color(b.left);
    }
    for mut g in &mut grads {
        for gr in &mut g.0 {
            match gr {
                Gradient::Linear(l) => l.stops.iter_mut().for_each(|s| s.color = map.color(s.color)),
                Gradient::Radial(r) => r.stops.iter_mut().for_each(|s| s.color = map.color(s.color)),
                Gradient::Conic(c) => c.stops.iter_mut().for_each(|s| s.color = map.color(s.color)),
            }
        }
    }
    for mut b in &mut shadows {
        for s in &mut b.0 {
            s.color = map.color(s.color);
        }
    }
    for (mut node, mut b) in &mut frames {
        node.border = UiRect::all(px(theme.geo.focus_px));
        for s in &mut b.0 {
            s.color = map.color(s.color);
            s.x_offset = px(3.0 * theme.geo.shadow_scale);
            s.y_offset = px(3.0 * theme.geo.shadow_scale);
            s.spread_radius = reticle_spread(&theme);
        }
    }
    for mut i in &mut sets {
        i.normal = map.color(i.normal);
        i.on = map.color(i.on);
        i.disabled = map.color(i.disabled);
    }
    for (look, mut geo, mut node) in &mut plates {
        node.border = UiRect::all(px(theme.geo.edge_px));
        node.border_radius = plate::corners(look.0, geo.size, &theme);
        let room = look.0.pad(&theme);
        let slant = plate::slant_pad(look.0, geo.size, &theme);
        let shift = |v: Val, d: f32| match v {
            Val::Px(p) => px((p + d).max(0.0)),
            v => v,
        };
        if room != geo.room {
            node.padding.right = shift(node.padding.right, room - geo.room);
            node.padding.bottom = shift(node.padding.bottom, room - geo.room);
        }
        if slant != geo.slant {
            node.padding.left = shift(node.padding.left, slant - geo.slant);
        }
        geo.room = room;
        geo.slant = slant;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two themes have the same colour tokens, and a token of the first maps to the same token of the second.
    #[test]
    fn tokens_map_between_themes() {
        let (a, b) = (Theme::strike_xiv_dark(), Theme::ffxiv());
        let (pa, pb) = (palette(&a), palette(&b));
        assert_eq!(pa.len(), pb.len());
        assert!(pa.len() > 80, "reflection finds the colour tokens");
        let m = Remap::new(&a, &b);
        assert_eq!(m.color(a.panel_top), b.panel_top);
        assert_eq!(m.color(a.cast_from), b.cast_from);
        // a token at another alpha keeps the ratio
        let c = m.color(a.head_rule).to_srgba();
        assert!((c.alpha - b.head_rule.to_srgba().alpha).abs() < 1e-3);
        // transparent stays transparent
        assert_eq!(m.color(Color::NONE), Color::NONE);
    }

    /// A node built before the switch is converted once, one built after it keeps its colour, also at the start of the program.
    #[test]
    fn a_switch_converts_only_what_the_old_theme_built() {
        #[derive(Component)]
        struct Late;
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<PlateMaterial>()
            .init_asset::<Image>()
            .init_resource::<PlateCache>()
            .init_resource::<Built>()
            .insert_resource(Theme::ffxiv())
            .add_systems(First, (remember, retheme).chain())
            .add_systems(Update, |theme: Res<Theme>, late: Query<(), With<Late>>, mut c: Commands| {
                if late.is_empty() {
                    c.spawn((Late, BackgroundColor(theme.bar_track)));
                }
            });
        let color = |app: &mut App| app.world_mut().query_filtered::<&BackgroundColor, With<Late>>().single(app.world()).unwrap().0;
        app.update();
        app.update();
        assert_eq!(color(&mut app), Theme::ffxiv().bar_track, "started in the game theme");
        app.insert_resource(Theme::strike_xiv_dark());
        app.update();
        assert_eq!(color(&mut app).to_srgba(), Theme::strike_xiv_dark().bar_track.to_srgba());
    }

    /// The identifiers of the themes build themselves.
    #[test]
    fn ids_round_trip() {
        for id in super::super::theme::THEMES {
            assert_eq!(Theme::by_id(id).id, id);
        }
    }
}
