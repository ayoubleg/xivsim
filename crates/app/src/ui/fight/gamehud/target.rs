//! TargetInfo. The ULD gives the two gauges and the two chevrons. The addon
//! supplies their visibility, widths and colours (docs/tech/ui-re/target-hud.md).

use super::{edit, set_text, set_width, show, GameText, Spawned, UldImage};
use bevy::prelude::*;

#[derive(Clone, Copy)]
struct Paint {
    fill: [u8; 3],
    edge: [u8; 3],
}

// Fill colours measured in ref/ui_hud/game_4k/target_bar.png. The outlines
// approximate the darker pixels on the same crop, which are alpha blended.
const ENEMY: Paint = Paint { fill: [255, 189, 191], edge: [132, 21, 21] };
const PARTY: Paint = Paint { fill: [64, 159, 255], edge: [13, 35, 91] };

pub(super) fn enemy_letter(i: usize) -> char {
    char::from_u32(0xe071 + i.min(25) as u32).unwrap_or(' ')
}

pub(super) fn seat_number(i: usize) -> char {
    char::from_u32(0xe090 + i.min(7) as u32).unwrap_or(' ')
}

// The container [3,4] is mirrored about its origin (scaleX = -1). A negative
// scale on a group is different from the per-image flip handled by the kit.
pub(super) fn mirror_arrow(commands: &mut Commands, tg: &Spawned) {
    if let Some(e) = tg.get(&[3, 4]) {
        commands.entity(e).insert(UiTransform {
            scale: Vec2::new(-1.0, 1.0),
            translation: Val2::px(-44.0, 0.0),
            ..default()
        });
    }
}

fn name_start(has_hp: bool) -> f32 {
    if has_hp { 64.0 } else { 12.0 }
}

pub(super) fn name_room(has_hp: bool, casting: bool) -> f32 {
    let end = if casting { 246.0 } else { 450.0 };
    (end - name_start(has_hp) - 8.0).min(420.0)
}

fn decimal(n: f64, lang: &str) -> String {
    let n = format!("{n:.1}");
    if matches!(lang, "fr" | "de") { n.replace('.', ",") } else { n }
}

fn percentage(pct: f64, lang: &str) -> String {
    if pct <= 0.0 || pct >= 100.0 {
        return if pct <= 0.0 { "0%" } else { "100%" }.into();
    }
    // A live target must not read as dead, and a damaged one must not read as full.
    format!("{}%", decimal(pct.clamp(0.1, 99.9), lang))
}

fn amounts(pct: f64, max: u64, lang: &str) -> String {
    let short = |n: u64| {
        if n >= 1_000_000 {
            format!("{}M", decimal(n as f64 / 1_000_000.0, lang))
        } else {
            n.to_string()
        }
    };
    let hp = (max as f64 * pct.clamp(0.0, 100.0) / 100.0).round() as u64;
    format!("{}/{}", short(hp), short(max))
}

fn color_node(images: &mut Query<&mut UldImage>, entity: Option<Entity>, color: [u8; 3], base: i16) {
    if let Some(mut img) = entity.and_then(|e| images.get_mut(e).ok()) {
        let add = color.map(|x| i16::from(x) - base);
        if img.add != add {
            img.add = add;
            img.drawn = None;
        }
    }
}

fn gauge(
    tg: &Spawned,
    nodes: &mut Query<&mut Node>,
    images: &mut Query<&mut UldImage>,
    secondary: bool,
    fraction: Option<f32>,
    paint: Paint,
) {
    let group = if secondary { tg.get(&[3, 8]) } else { tg.get(&[19]) };
    show(nodes, group, fraction.is_some());
    let Some(f) = fraction else { return };
    let part = |id| if secondary { tg.get(&[3, 8, id]) } else { tg.get(&[19, id]) };
    let w = if secondary { 152.0 } else { 440.0 };
    // SetFillColor and SetBackdropColor tint white gauge parts by signed
    // additions. A value of zero hides the nine-grid, including its end caps.
    for id in [4, 5] {
        let e = part(id);
        show(nodes, e, f > 0.0);
        set_width(nodes, e, w * f.clamp(0.0, 1.0));
        color_node(images, e, paint.fill, 255);
    }
    color_node(images, part(6), paint.edge, 0);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn refresh(
    tg: &Spawned,
    nodes: &mut Query<&mut Node>,
    texts: &mut Query<&mut GameText>,
    images: &mut Query<&mut UldImage>,
    hostile: bool,
    pct: Option<f64>,
    max: Option<u64>,
    other: Option<(String, bool)>,
    lang: &str,
) {
    let paint = if hostile { ENEMY } else { PARTY };
    for (e, color) in [(tg.get(&[16]), paint), (tg.get(&[17]), paint), (tg.get(&[21, 22]), paint), (tg.get(&[3, 7]), PARTY)] {
        if let Some(mut t) = e.and_then(|e| texts.get_mut(e).ok()) {
            let ink = Some((color.fill, color.edge));
            if t.paint != ink {
                t.paint = ink;
            }
        }
    }
    gauge(tg, nodes, images, false, pct.map(|p| (p / 100.0) as f32), paint);
    show(nodes, tg.get(&[20]), pct.is_some());
    color_node(images, tg.get(&[20]), paint.edge, 0);
    show(nodes, tg.get(&[17]), pct.is_some());
    if let Some(p) = pct {
        set_text(texts, tg.get(&[17]), &percentage(p, lang));
    }
    edit(nodes, tg.get(&[16]), |n| n.left = px(name_start(pct.is_some())));
    let values = pct.zip(max.filter(|m| *m > 0));
    show(nodes, tg.get(&[21]), values.is_some());
    if let Some((p, m)) = values {
        set_text(texts, tg.get(&[21, 22]), &amounts(p, m, lang));
    }
    show(nodes, tg.get(&[3]), other.is_some());
    if let Some((name, alive)) = other {
        // The layout stores the overlapping rest pose. Separate the tips as
        // in the combat capture, inside the gap between the two gauges.
        edit(nodes, tg.get(&[3, 4, 5]), |n| n.left = px(2.0));
        edit(nodes, tg.get(&[3, 4, 6]), |n| n.left = px(21.0));
        set_text(texts, tg.get(&[3, 7]), &name);
        gauge(tg, nodes, images, true, Some(if alive { 1.0 } else { 0.0 }), PARTY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_can_use_the_missing_hp_column_but_never_cover_the_cast() {
        assert_eq!(name_room(true, true), 174.0);
        assert_eq!(name_room(false, true), 226.0);
        assert_eq!(name_room(true, false), 378.0);
        assert_eq!(name_room(false, false), 420.0);
    }

    #[test]
    fn hp_from_the_pack_curve_matches_the_reference_format() {
        assert_eq!(percentage(98.1, "fr"), "98,1%");
        assert_eq!(amounts(98.1, 3_356_051, "fr"), "3,3M/3,4M");
        assert_eq!(amounts(98.1, 3_356_051, "en"), "3.3M/3.4M");
        assert_eq!(amounts(0.0, 45_000, "de"), "0/45000");
        assert_eq!(percentage(0.01, "en"), "0.1%");
        assert_eq!(percentage(99.98, "en"), "99.9%");
        assert_eq!(percentage(100.0, "ja"), "100%");
    }
}
