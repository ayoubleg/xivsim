//! The counter is an overlay on the native-resolution interface, independent of
//! the 3D render scale. The nine size choices include the theme's own number size.
use bevy::prelude::*;
use xivsim_sim_core::TextArg;

use super::super::fight::hudlayout::BottomBars;
use super::super::kit::{gameskin::GameFontSize, text::{text, Style, Tr}, Theme};
use super::UiSettings;

#[derive(Component)]
pub(super) struct FpsText;

pub(super) const POSITIONS: [&str; 8] = ["tr", "tc", "tl", "cr", "cl", "br", "bc", "bl"];
const COLORS: [(&str, [u8; 3]); 8] = [
    ("theme", [0; 3]), ("white", [255, 255, 255]), ("green", [134, 255, 113]),
    ("cyan", [89, 228, 255]), ("gold", [255, 218, 112]), ("orange", [255, 160, 72]),
    ("pink", [255, 140, 202]), ("red", [255, 100, 100]),
];
const SIZES: [u8; 9] = [0, 12, 14, 16, 18, 20, 24, 28, 32];

pub(super) fn choices(v: super::Vid, tr: &Tr, s: &UiSettings) -> (Vec<String>, usize) {
    let name = |id: &str| tr.t(&format!("ui-vid-counter-{id}"));
    match v {
        super::Vid::FpsPosition => (POSITIONS.iter().map(|p| name(p)).collect(), index(s.fps_position, POSITIONS.len())),
        super::Vid::FpsColor => (COLORS.iter().map(|(c, _)| name(c)).collect(), index(s.fps_color, COLORS.len())),
        super::Vid::FpsSize => (
            SIZES.iter().map(|&size| if size == 0 { name("theme") } else { format!("{size} px") }).collect(),
            SIZES.iter().position(|&n| n == s.fps_size).unwrap_or_default(),
        ),
        _ => unreachable!("not a counter setting"),
    }
}

fn index(i: u8, n: usize) -> usize {
    if (i as usize) < n { i as usize } else { 0 }
}

pub(super) fn pick(v: super::Vid, i: usize, s: &mut UiSettings) {
    match v {
        super::Vid::FpsPosition => s.fps_position = i.min(POSITIONS.len() - 1) as u8,
        super::Vid::FpsColor => s.fps_color = i.min(COLORS.len() - 1) as u8,
        super::Vid::FpsSize => s.fps_size = SIZES[i.min(SIZES.len() - 1)],
        _ => unreachable!("not a counter setting"),
    }
}

pub(crate) fn normalize(s: &mut UiSettings) {
    s.fps_position = index(s.fps_position, POSITIONS.len()) as u8;
    s.fps_color = index(s.fps_color, COLORS.len()) as u8;
    if !SIZES.contains(&s.fps_size) {
        s.fps_size = 0;
    }
}

fn placement(position: u8) -> (Node, Val2) {
    let mut node = Node { position_type: PositionType::Absolute, ..default() };
    let mut delta = Val2::ZERO;
    match position {
        2 | 4 | 7 => node.left = px(10),
        1 | 6 => { node.left = percent(50); delta.x = percent(-50); }
        _ => node.right = px(10),
    }
    match position {
        5..=7 => node.bottom = px(6),
        3 | 4 => { node.top = percent(50); delta.y = percent(-50); }
        _ => node.top = px(6),
    }
    (node, delta)
}

pub(super) fn spawn(mut commands: Commands, theme: Res<Theme>) {
    commands.spawn((
        placement(0).0, GlobalZIndex(5100), Visibility::Hidden,
        text("", Style::Num, theme.ink_2), FpsText, GameFontSize::default(),
    ));
}

/// Runs after the UI changes fonts and ink on a live theme switch. A custom
/// choice persists across that switch. Never mark layout dirty on each frame.
pub(super) fn style(
    s: Res<UiSettings>,
    theme: Res<Theme>,
    hud: BottomBars,
    mut last_inset: Local<f32>,
    mut q: Query<(&mut Node, &mut UiTransform, &mut TextFont, &mut TextColor, &mut GameFontSize), With<FpsText>>,
) {
    // Both full-width bars can be hidden or resized. Leave their keys and
    // timeline legible, using the laid-out height in logical pixels.
    let inset = match (s.show_fps, s.fps_position) {
        (true, 0 | 2) => hud.top_corner(s.fps_position == 2, f32::from(s.fps_size.max(18))),
        (true, 5..=7) => hud.inset().0,
        _ => 0.0,
    };
    if !s.is_changed() && !theme.is_changed() && *last_inset == inset { return; }
    *last_inset = inset;
    let Ok((mut node, mut transform, mut font, mut color, mut game_size)) = q.single_mut() else { return };
    let (mut layout, translation) = placement(s.fps_position);
    match s.fps_position {
        0 => layout.right = px(10.0 + inset),
        2 => layout.left = px(10.0 + inset),
        _ => if let Val::Px(ref mut y) = layout.bottom { *y += inset; },
    }
    // The FDT text renderer owns the measured width and height.
    if (node.left, node.top, node.right, node.bottom) != (layout.left, layout.top, layout.right, layout.bottom) {
        (node.left, node.top, node.right, node.bottom) = (layout.left, layout.top, layout.right, layout.bottom);
    }
    if transform.translation != translation { transform.translation = translation; }
    let ink = match COLORS.get(s.fps_color as usize) {
        Some(("theme", _)) | None => theme.ink_2,
        Some((_, [r, g, b])) => Color::srgb_u8(*r, *g, *b),
    };
    if color.0 != ink { color.0 = ink; }
    let size = if s.fps_size == 0 { Style::Num.font().font_size } else { bevy::text::FontSize::Px(f32::from(s.fps_size)) };
    if font.font_size != size { font.font_size = size; }
    if game_size.0 != s.fps_size { game_size.0 = s.fps_size; }
}

pub(super) fn update(
    s: Res<UiSettings>,
    tr: Res<Tr>,
    time: Res<Time<Real>>,
    mut q: Query<(&mut Text, &mut Visibility), With<FpsText>>,
    mut acc: Local<(f32, u32)>,
) {
    let Ok((mut text, mut visibility)) = q.single_mut() else { return };
    if !s.show_fps {
        if *visibility != Visibility::Hidden {
            *visibility = Visibility::Hidden;
            *acc = (0.0, 0);
        }
        return;
    }
    if *visibility == Visibility::Hidden {
        *visibility = Visibility::Inherited;
        text.0 = tr.ta("ui-vid-fps", vec![("n", TextArg::Raw("–".into()))]);
    }
    let dt = time.delta_secs();
    if dt <= 0.0 { return; }
    acc.0 += dt;
    acc.1 += 1;
    if acc.0 < 0.5 { return; }
    let fps = (acc.1 as f32 / acc.0).round() as i64;
    *acc = (0.0, 0);
    let line = tr.ta("ui-vid-fps", vec![("n", TextArg::Int(fps))]);
    if text.0 != line { text.0 = line; }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{Vid, pick};

    #[test]
    fn anchors_clear_both_edges_when_moved_and_center_on_the_text() {
        let (tr, offset) = placement(0);
        assert_eq!((tr.left, tr.top, tr.right, tr.bottom, offset), (Val::Auto, px(6), px(10), Val::Auto, Val2::ZERO));
        let (bc, offset) = placement(6);
        assert_eq!((bc.left, bc.top, bc.right, bc.bottom), (percent(50), Val::Auto, Val::Auto, px(6)));
        assert_eq!(offset, Val2::new(percent(-50), px(0)));
        let (cl, offset) = placement(4);
        assert_eq!((cl.left, cl.top, cl.right, cl.bottom), (px(10), percent(50), Val::Auto, Val::Auto));
        assert_eq!(offset, Val2::new(px(0), percent(-50)));
    }

    #[test]
    fn choices_round_trip_without_changing_the_graphics_preset() {
        let mut s = UiSettings::default();
        for v in [Vid::FpsSize, Vid::FpsPosition, Vid::FpsColor] {
            for lang in ["fr", "en", "ja", "de"] {
                let tr = Tr::new(lang);
                for (i, label) in choices(v, &tr, &s).0.iter().enumerate() {
                    assert!(!label.starts_with("ui-") && !label.is_empty(), "{lang} {label}");
                    pick(v, i, &mut s);
                    assert_eq!(choices(v, &tr, &s).1, i);
                }
            }
        }
        let loaded: UiSettings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        let loaded = loaded.migrated();
        assert_eq!((loaded.fps_size, loaded.fps_position, loaded.fps_color, loaded.quality), (32, 7, 7, UiSettings::default().quality));
        let bad: UiSettings = serde_json::from_str(r#"{"fps_size":200,"fps_position":250,"fps_color":255}"#).unwrap();
        let bad = bad.migrated();
        assert_eq!((bad.fps_size, bad.fps_position, bad.fps_color), (0, 0, 0));
    }
}
