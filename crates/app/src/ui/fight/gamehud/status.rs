//! The party has one 40-unit line per member. Only TargetInfo may wrap.

use super::{game_name, set_text, GameSheet, GameText, Hit, Icons, Interact, Static};
use crate::ui::kit::Tooltip;
use bevy::prelude::*;
use xivsim_sim_core::{Status, TICK_HZ};

#[derive(Default)]
pub(super) struct Strip {
    lang: String,
    cells: Vec<Cell>,
}

#[derive(Clone, Copy)]
pub(super) enum Layout {
    Member,
    Target,
}

impl Layout {
    fn position(self, i: usize) -> Option<(f32, f32)> {
        let (cols, rows) = match self {
            Self::Member => (6, 1),
            Self::Target => (15, 2),
        };
        (i < cols * rows).then_some(((i % cols) as f32 * 25.0, (i / cols) as f32 * 41.0))
    }
}

struct Cell {
    root: Entity,
    text: Entity,
    sid: u32,
    icon_level: u32,
    label: Label,
}

#[derive(PartialEq, Eq, Debug)]
enum Label {
    Time(u32),
    TimedStacks(u32, u32),
    Stacks(u32),
    Empty,
}

impl Label {
    fn new(duration: f64, elapsed: u64, stacks: u32, icon_level: u32) -> Self {
        if duration > 0.0 && duration < 3600.0 {
            let seconds = (duration - elapsed as f64 / TICK_HZ as f64).max(0.0).ceil() as u32;
            if stacks > 1 && stacks != icon_level { Self::TimedStacks(stacks, seconds) } else { Self::Time(seconds) }
        } else if stacks > 1 {
            Self::Stacks(stacks)
        } else {
            Self::Empty
        }
    }

    fn text(&self) -> String {
        match self {
            Self::Time(t) => t.to_string(),
            Self::TimedStacks(n, t) => format!("{n}×{t}"),
            Self::Stacks(n) => format!("x{n}"),
            Self::Empty => String::new(),
        }
    }
}

fn rect(x: f32, y: f32, h: f32) -> Node {
    Node { position_type: PositionType::Absolute, left: px(x), top: px(y), width: px(24), height: px(h), ..default() }
}

#[allow(clippy::too_many_arguments)]
impl Strip {
    pub(super) fn sync(
        &mut self,
        commands: &mut Commands,
        texts: &mut Query<&mut GameText>,
        icons: &mut Icons,
        st: &Static,
        lang: &str,
        parent: Entity,
        layout: Layout,
        statuses: &[Status],
        tick: u64,
    ) {
        let translate = self.lang != lang;
        if translate {
            lang.clone_into(&mut self.lang);
        }
        let mut count = 0;
        for s in statuses {
            let Some((x, y)) = layout.position(count) else { break };
            // A script marker (TEA Enumeration / Ice Missile) can have a timer but no
            // game status. A countdown must always belong to a visible icon here.
            if s.sid == 0 || !icons.lists_status(s.sid) {
                continue;
            }
            // A second stack changes the texture with the same status id and often the same timer.
            let Some((icon_level, img)) = icons.status(s.sid, s.stacks) else { continue };
            let label = Label::new(s.duration, s.elapsed(tick), s.stacks, icon_level);
            let name = || game_name(st, lang, GameSheet::Status, s.sid);
            if let Some(cell) = self.cells.get_mut(count).filter(|cell| cell.sid == s.sid && cell.icon_level == icon_level) {
                if translate {
                    commands.entity(cell.root).insert(Tooltip(name()));
                }
                if cell.label != label {
                    set_text(texts, Some(cell.text), &label.text());
                    cell.label = label;
                }
            } else {
                let cell = spawn(commands, parent, x, y, s.sid, icon_level, img, name(), label);
                if let Some(prev) = self.cells.get_mut(count) {
                    commands.entity(prev.root).despawn();
                    *prev = cell;
                } else {
                    self.cells.push(cell);
                }
            }
            count += 1;
        }
        for cell in self.cells.drain(count..) {
            commands.entity(cell.root).despawn();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn(commands: &mut Commands, parent: Entity, x: f32, y: f32, sid: u32, icon_level: u32, img: Handle<Image>, name: String, label: Label) -> Cell {
    let root = commands.spawn((rect(x, y, 41.0), ChildOf(parent), Hit, Interact::default(), Tooltip(name))).id();
    commands.spawn((ImageNode::new(img), rect(0.0, 0.0, 32.0), ZIndex(-1), ChildOf(root)));
    let mut t = GameText::new("axis_12", label.text(), 50, 51);
    t.align = 4;
    t.fixed = true;
    let text = commands.spawn((t, rect(0.0, 23.0, 18.0), ChildOf(root))).id();
    Cell { root, text, sid, icon_level, label }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_target_statuses_wrap() {
        assert_eq!(Layout::Member.position(5), Some((125.0, 0.0)));
        assert_eq!(Layout::Member.position(6), None);
        assert_eq!(Layout::Target.position(15), Some((0.0, 41.0)));
        assert_eq!(Layout::Target.position(30), None);
    }

    #[test]
    fn countdown_uses_run_ticks_and_keeps_permanent_stacks() {
        assert_eq!(Label::new(28.28, 16, 0, 1), Label::Time(29));
        assert_eq!(Label::new(28.28, 17, 0, 1), Label::Time(28));
        assert_eq!(Label::new(1.0, 61, 0, 1), Label::Time(0));
        assert_eq!(Label::new(0.0, 900, 2, 1).text(), "x2");
        assert_eq!(Label::new(3600.0, 900, 1, 1), Label::Empty);
        assert_eq!(Label::new(37.0, 0, 2, 1).text(), "2×37");
        assert_eq!(Label::new(37.0, 0, 2, 2).text(), "37");
    }
}
