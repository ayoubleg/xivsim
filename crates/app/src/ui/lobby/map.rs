//! North-up view of the announced starting preset. The browser does not
//! instantiate a second 3D world behind the lobby. The real fight and this
//! diagram use the same arena, preset inheritance and marker colours.
use bevy::prelude::*;
use xivsim_pack::Pack;
use xivsim_session::FightInfo;
use xivsim_sim_core::{ArenaDef, ArenaShape, Text as Msg};

use super::{Kit, Style};
use crate::game::load;
use crate::ui::home::Packs;

/// Space left after the two controls, their gaps and room for the compass.
/// A narrow screen should keep all of the seats and the Join button usable.
pub(super) fn diameter(view: Vec2) -> u16 {
    let edge = (view.x - 852.).min(view.y - 310.).min(520.);
    if edge < 300. {
        0
    } else {
        (edge as u16 / 8) * 8
    }
}

fn phase(pack: &Pack, fight: &FightInfo) -> Option<usize> {
    match fight.phase.as_deref() {
        Some(id) => pack.phases.iter().position(|p| p.id == id),
        // A custom full-run entry point does not include a phase id.
        None if fight.kind == "full" && fight.start.is_none() && !pack.phases.is_empty() => Some(0),
        None => None,
    }
}

fn normalized(arena: &ArenaDef, mark: &load::Waymark) -> Option<Vec2> {
    let d = mark.pos - arena.center;
    let r = arena.shape.half_extent();
    let p = Vec2::new((d.x / r) as f32, (d.z / r) as f32);
    (p.is_finite() && p.abs().max_element() <= 1.08).then_some(p)
}

fn box_at(center: Vec2, w: f32, h: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: px(center.x - 0.5 * w),
        top: px(center.y - 0.5 * h),
        width: px(w),
        height: px(h),
        align_items: AlignItems::Center,
        justify_content: JustifyContent::Center,
        ..default()
    }
}

fn outline(
    kit: &mut Kit,
    parent: Entity,
    center: Vec2,
    size: f32,
    round: bool,
    line: Color,
    fill: Color,
) -> Entity {
    let node = Node {
        border: UiRect::all(px(2)),
        border_radius: if round {
            BorderRadius::MAX
        } else {
            BorderRadius::all(px(4))
        },
        ..box_at(center, size, size)
    };
    kit.commands
        .spawn((
            node,
            BorderColor::all(line),
            BackgroundColor(fill),
            ChildOf(parent),
        ))
        .id()
}

pub(super) fn draw(
    kit: &mut Kit,
    root: Entity,
    packs: &Packs,
    dir: &str,
    fight: &FightInfo,
    diameter: u16,
) {
    if diameter == 0 {
        return;
    }
    let Some((_, pack, loc)) = packs.list.iter().find(|(d, ..)| d == dir) else {
        return;
    };
    let Some(i) = phase(pack, fight) else { return };
    let ph = &pack.phases[i];
    let ids = pack.phases.iter().take(i + 1).map(|p| p.id.as_str());
    let Some(preset) = load::phase_waymarks(pack, &fight.strat, ids).pop() else {
        return;
    };
    let marks: Vec<_> = preset
        .iter()
        .filter_map(|m| normalized(&ph.arena, m).map(|p| (p, m.label)))
        .collect();
    if marks.is_empty() {
        return;
    }

    let d = f32::from(diameter);
    let r = d / 2.;
    let c = Vec2::splat(r);
    let round = matches!(ph.arena.shape, ArenaShape::Circle { .. });
    let th = kit.theme.clone();
    let heading = loc.render(&kit.tr.lang, &Msg::key(&ph.label));
    let strat = kit.tr.t("ui-lobby-waymarks");
    let col = kit.node(
        root,
        Node {
            width: px(d + 72.),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: px(8),
            ..default()
        },
    );
    kit.text(
        col,
        format!("{strat}   ·   {}", fight.strat.to_uppercase()),
        Style::Label,
        th.hud_label,
    );
    kit.text(col, heading, Style::H1, th.ink);
    let field = kit.node(
        col,
        Node {
            width: px(d),
            height: px(d),
            flex_shrink: 0.,
            margin: UiRect::top(px(64)),
            ..default()
        },
    );
    // The north cue sits outside the playable boundary. Draw all lines
    // behind the markers, including when a marker is exactly on an axis.
    let north = kit.node(field, box_at(Vec2::new(r, -37.), 34., 30.));
    kit.text(north, "N", Style::H2, th.accent_text);
    let line = th.hud_label;
    outline(
        kit,
        field,
        c,
        d + 18.,
        round,
        line.with_alpha(0.20),
        Color::NONE,
    );
    outline(
        kit,
        field,
        c,
        d,
        round,
        line.with_alpha(0.68),
        th.bg.with_alpha(0.60),
    );
    for f in [0.3333, 0.6667] {
        outline(
            kit,
            field,
            c,
            d * f,
            round,
            line.with_alpha(0.13),
            Color::NONE,
        );
    }
    for (w, h) in [(d, 2.), (2., d)] {
        kit.commands.spawn((
            box_at(c, w, h),
            BackgroundColor(line.with_alpha(0.20)),
            ChildOf(field),
        ));
    }
    for i in 0..32 {
        let angle = std::f32::consts::TAU * i as f32 / 32.;
        let u = Vec2::new(angle.sin(), -angle.cos());
        let tick = if i % 4 == 0 { 14. } else { 6. };
        let off = if round { u } else { u / u.abs().max_element() };
        kit.commands.spawn((
            box_at(c + off * (r - 3. - tick * 0.5), 2., tick),
            UiTransform::from_rotation(Rot2::radians(angle)),
            BackgroundColor(line.with_alpha(if i % 4 == 0 { 0.65 } else { 0.29 })),
            ChildOf(field),
        ));
    }
    let dot = outline(kit, field, c, 14., false, th.accent, th.bg);
    kit.commands
        .entity(dot)
        .insert(UiTransform::from_rotation(Rot2::degrees(45.)));
    for (p, label) in marks {
        let [red, green, blue] = load::waymark_rgb(label);
        let color = Color::srgb(red, green, blue);
        let pos = c + p * r;
        let size = (d * 0.094).clamp(34., 48.);
        let circle = label.as_bytes()[0].is_ascii_alphabetic();
        outline(
            kit,
            field,
            pos,
            size + 8.,
            circle,
            color.with_alpha(0.25),
            th.bg,
        );
        let marker = outline(kit, field, pos, size, circle, color, color.with_alpha(0.23));
        kit.text(marker, label, Style::H2, Color::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_sim_core::Vec2 as Ground;

    #[test]
    fn stays_between_the_panels() {
        assert_eq!(diameter(Vec2::new(1920., 1080.)), 520);
        assert_eq!(diameter(Vec2::new(960., 540.)), 0);
        assert_eq!(diameter(Vec2::new(680., 340.)), 0);
        for w in 300..2600 {
            let d = diameter(Vec2::new(w as f32, 800.));
            if d > 0 {
                assert!(usize::from(d) + 2 * 340 + 72 + 48 + 32 <= w);
            }
        }
    }

    #[test]
    fn coordinates_are_relative_to_the_arenas_center_with_north_at_the_top() {
        let arena = ArenaDef {
            center: Ground::new(9., 7.),
            shape: ArenaShape::Square { half_width: 22. },
            ..default()
        };
        let at = |x, z| {
            normalized(
                &arena,
                &load::Waymark {
                    index: 0,
                    label: "A",
                    pos: Ground::new(x, z),
                },
            )
        };
        assert_eq!(at(9., -15.), Some(Vec2::NEG_Y));
        assert_eq!(at(31., 29.), Some(Vec2::ONE));
        assert_eq!(at(100., 100.), None);
        assert_eq!(at(f64::NAN, 9.), None);
    }

    #[test]
    fn starting_floor_matches_the_announced_phase() {
        let pack =
            load::load_native(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/dsr")).unwrap();
        let mut f = FightInfo {
            kind: "full".into(),
            phase: None,
            start: None,
            mechanic: None,
            strat: "lpdu".into(),
        };
        assert_eq!(phase(&pack, &f), Some(0));
        f.start = Some("unknown".into());
        assert_eq!(phase(&pack, &f), None);
        f.phase = Some("p6".into());
        assert_eq!(phase(&pack, &f), Some(6));
        f.phase = Some("absent".into());
        assert_eq!(phase(&pack, &f), None);
    }
}
