//! The three requests run independently. A meter belongs to one batch, never
//! to an estimated wall-clock duration or a sum of unrelated file counts.
use super::{preview::Pv, Cr, Stage};
use crate::game::studio::Backdrop;
use crate::ui::kit::{text::{Style, Tr}, widgets::BarFill, Kit};
use bevy::prelude::*;
use xivsim_render::progress::LoadSnapshot;

#[derive(Clone, Copy)]
enum Source {
    Tables,
    Character,
    Decor,
}

#[derive(Component)]
pub(super) struct Meter {
    source: Source,
    detail: Entity,
    fill: Entity,
    last: Option<LoadSnapshot>,
    started: Option<f64>,
}

#[derive(Component)]
pub(super) struct PreviewColumn;

pub(super) fn directory(kit: &mut Kit, body: Entity) {
    meter(kit, body, Source::Tables);
}

pub(super) fn indexing(kit: &mut Kit, page: Entity) {
    let column = kit.node(page, Node {
        align_self: AlignSelf::Center, width: px(500), max_width: percent(94),
        flex_grow: 1., flex_direction: FlexDirection::Column,
        justify_content: JustifyContent::Center, row_gap: px(8), ..default()
    });
    meter(kit, column, Source::Tables);
    meter(kit, column, Source::Decor);
}

pub(super) fn preview(kit: &mut Kit, between_panels: Entity) {
    // Not a UiBlock. Camera gestures can start over a progress bar.
    let column = kit.node(between_panels, Node {
        align_self: AlignSelf::Stretch, flex_grow: 1., flex_basis: px(0), min_width: px(0),
        flex_direction: FlexDirection::Column, align_items: AlignItems::Center,
        justify_content: JustifyContent::FlexEnd, padding: UiRect::bottom(px(18)),
        row_gap: px(8), ..default()
    });
    kit.commands.entity(column).insert(PreviewColumn);
    meter(kit, column, Source::Character);
    meter(kit, column, Source::Decor);
}

fn meter(kit: &mut Kit, parent: Entity, source: Source) {
    let th = kit.theme.clone();
    let panel = kit.node(parent, Node {
        width: percent(100), max_width: px(500), display: Display::None,
        flex_direction: FlexDirection::Column, row_gap: px(7),
        padding: UiRect::axes(px(16), px(12)), border: UiRect::all(px(1)),
        border_radius: BorderRadius::all(px(6)), ..default()
    });
    kit.commands.entity(panel).insert((
        BackgroundColor(th.panel_bottom.with_alpha(0.94)),
        BorderColor::all(th.panel_edge_bright.with_alpha(0.7)),
    ));
    let head = kit.node(panel, Node {
        justify_content: JustifyContent::SpaceBetween, align_items: AlignItems::Center,
        flex_wrap: FlexWrap::Wrap, column_gap: px(12), ..default()
    });
    let key = match source {
        Source::Tables => "ui-creator-load-game",
        Source::Character => "ui-creator-load-character",
        Source::Decor => "ui-creator-load-decor",
    };
    kit.label(head, key, false, Style::Body, th.head_ink);
    let detail = kit.text(head, "", Style::Body, th.ink);
    kit.commands.entity(detail).insert(TextLayout::default());
    let (_, fill) = kit.bar(panel, true, 10.);
    // Drive both width and offset here, including when a batch has no known size yet.
    kit.commands.entity(fill).remove::<BarFill>();
    kit.commands.entity(panel).insert(Meter { source, detail, fill, last: None, started: None });
}

fn bar(snapshot: LoadSnapshot, time: f64) -> (Val, Val) {
    if snapshot.total == 0 {
        // A moving highlight conveys activity without inventing a percentage.
        let x = 0.5 - 0.5 * (time * 3.8).cos();
        (percent(27), percent(73. * x as f32))
    } else {
        (percent(100. * snapshot.done.min(snapshot.total) as f32 / snapshot.total as f32), px(0))
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn sync(
    cr: Res<Cr>,
    pv: Res<Pv>,
    room: Res<Backdrop>,
    real: Res<Time<Real>>,
    tr: Res<Tr>,
    mut meters: Query<(Entity, &mut Meter)>,
    mut columns: Query<&mut Node, With<PreviewColumn>>,
    mut nodes: Query<&mut Node, Without<PreviewColumn>>,
    mut texts: Query<&mut Text>,
) {
    let now = real.elapsed_secs_f64();
    let decor = room.progress(&cr.studio);
    let blank = !pv.has_instance() && !room.has_content();
    for mut column in &mut columns {
        let align = if blank { JustifyContent::Center } else { JustifyContent::FlexEnd };
        if column.justify_content != align {
            column.justify_content = align;
        }
    }
    for (entity, mut meter) in &mut meters {
        let batch = match meter.source {
            Source::Tables if cr.busy => Some(cr.tables_progress.snapshot()),
            Source::Character if cr.sel.is_some() && !pv.failed && (pv.busy || !pv.settled(cr.rev)) => {
                Some(if pv.busy { pv.progress.snapshot() } else { LoadSnapshot::default() })
            }
            Source::Decor => decor,
            _ => None,
        };
        // Suppress flicker on a quick recolour or a cached room switch. First loads
        // always get immediate feedback, even before a worker reports its first file.
        let instant = cr.stage != Stage::Ready || match meter.source {
            Source::Tables => true,
            Source::Character => !pv.has_instance(),
            Source::Decor => !room.has_room(),
        };
        if batch.is_none() {
            meter.started = None;
        }
        let batch = batch.filter(|_| now - *meter.started.get_or_insert(now) >= 0.15 || instant);
        let visible = if batch.is_some() { Display::Flex } else { Display::None };
        if let Ok(mut node) = nodes.get_mut(entity) {
            if node.display != visible {
                node.display = visible;
            }
        }
        let Some(batch) = batch else {
            meter.last = None;
            continue;
        };
        if meter.last != Some(batch) || tr.is_changed() {
            let mut label = tr.t(&format!("ui-creator-load-{}", batch.step.key()));
            if batch.total > 0 {
                label.push_str(&format!("  {} / {}", batch.done, batch.total));
            }
            if let Ok(mut text) = texts.get_mut(meter.detail) {
                text.0 = label;
            }
            meter.last = Some(batch);
        }
        if let Ok(mut fill) = nodes.get_mut(meter.fill) {
            let (width, left) = bar(batch, now);
            if fill.width != width || fill.left != left {
                fill.width = width;
                fill.left = left;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_render::progress::LoadStep;

    #[test]
    fn file_progress_is_determined_by_the_batch_only() {
        let batch = LoadSnapshot { step: LoadStep::Textures, done: 3, total: 4 };
        assert_eq!(bar(batch, 0.), (percent(75), px(0)));
        assert_eq!(bar(batch, 120.), bar(batch, 0.));
        assert_eq!(bar(LoadSnapshot { done: 0, ..batch }, 0.).0, percent(0));
        assert_eq!(bar(LoadSnapshot { done: 4, ..batch }, 0.).0, percent(100));
        let unknown = LoadSnapshot::default();
        assert_ne!(bar(unknown, 0.).1, bar(unknown, 0.5).1);
        assert_eq!(bar(unknown, 0.).0, bar(unknown, 0.5).0);
    }
}
