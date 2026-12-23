//! Same category bar on the home board and in combat. Hidden panels use
//! Display::None so the focus navigator and pointer ignore their controls.
use bevy::prelude::*;
use xivsim_render::model::CharacterLight;

use super::super::kit::slider::{Slider, SliderMsg};
use super::super::kit::widgets::{TipKey, Tooltip};
use super::super::kit::{Activate, Focusable, Kit, Selected, Style};
use super::super::settings::{Dirty, UiSettings};
use super::Vid;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Category {
    Image,
    Room,
    Display,
    Counter,
}

impl Category {
    const ALL: [Category; 4] = [Self::Image, Self::Room, Self::Display, Self::Counter];

    fn key(self) -> &'static str {
        match self {
            Self::Image => "ui-vid-tab-image",
            Self::Room => "ui-vid-tab-room",
            Self::Display => "ui-vid-tab-display",
            Self::Counter => "ui-vid-tab-counter",
        }
    }

    fn includes(self, setting: Vid) -> bool {
        self == match setting {
            Vid::Theme | Vid::PlateLabel | Vid::TargetRing => return false,
            Vid::WindowMode | Vid::WindowSize | Vid::Scale | Vid::Upscale | Vid::VSync | Vid::Latency | Vid::FpsLimit | Vid::Overview | Vid::ZoomLimits => Self::Display,
            Vid::FpsPosition | Vid::FpsColor | Vid::FpsSize | Vid::ShowFps => Self::Counter,
            Vid::Decor | Vid::Fog | Vid::Sky | Vid::Clouds | Vid::Shafts | Vid::Water | Vid::Lights | Vid::DecorAnim | Vid::LevelFx => Self::Room,
            Vid::Quality | Vid::Shadows | Vid::LevelShadows | Vid::Reflections | Vid::CharacterLight | Vid::Detail | Vid::Glare | Vid::VfxDensity | Vid::Aa | Vid::Sharpen => Self::Image,
        }
    }
}

#[derive(Component)]
pub(super) struct Tab(Entity, Category);

#[derive(Component)]
pub(super) struct Pane(Entity, Category);

#[derive(Component)]
pub(super) struct CharacterLightSlider;

/// Keep the current category while switching back to combat. Each group is
/// scoped to its own panel even during the handoff from the board to a fight.
#[derive(Resource)]
pub struct Current(pub Category);

impl Default for Current {
    fn default() -> Self {
        let args = crate::game::args::raw_args();
        let initial = args.windows(2).find(|a| a[0] == "--ui-video-tab").map(|a| a[1].as_str());
        Self(match initial {
            Some("room") => Category::Room,
            Some("display") => Category::Display,
            Some("fps") => Category::Counter,
            _ => Category::Image,
        })
    }
}

pub fn build(
    kit: &mut Kit, parent: Entity, layer: u8, current: Category,
    light_value: u8, control_width: f32,
    mut draw: impl FnMut(&mut Kit, Entity, Vid) -> Entity,
) -> Entity {
    let tabs = kit.node(parent, Node {
        width: percent(100), column_gap: px(4), row_gap: px(4), flex_wrap: FlexWrap::Wrap,
        align_items: AlignItems::Center, flex_shrink: 0.0, ..default()
    });
    let items = Vid::graphics();
    let mut first = None;
    for cat in Category::ALL {
        let selected = cat == current;
        let button = kit.tab(tabs, cat.key(), selected);
        kit.commands.entity(button).insert((Tab(parent, cat), Focusable { layer }));
        let panel = kit.node(parent, Node {
            display: if selected { Display::Flex } else { Display::None },
            flex_direction: FlexDirection::Column,
            row_gap: px(kit.theme.gap), flex_shrink: 0.0, ..default()
        });
        kit.commands.entity(panel).insert(Pane(parent, cat));
        for v in items.iter().copied().filter(|v| cat.includes(*v)) {
            let control = if v == Vid::CharacterLight {
                let row = kit.node(panel, Node {
                    column_gap: px(kit.theme.gap), row_gap: px(4), flex_wrap: FlexWrap::Wrap,
                    align_items: AlignItems::Center, justify_content: JustifyContent::SpaceBetween, ..default()
                });
                kit.label(row, v.label(), true, Style::Label, kit.theme.ink_2);
                let slider = kit.slider(row, 0, 100, i32::from(light_value), layer, control_width);
                let help = "ui-vid-character-light-help";
                kit.commands.entity(slider).insert((CharacterLightSlider, Tooltip(kit.tr.t(help)), TipKey(help.into())));
                slider
            } else {
                draw(kit, panel, v)
            };
            if selected { first.get_or_insert(control); }
        }
    }
    first.expect("every graphics category has a control")
}

pub(super) fn character_light(
    mut changes: MessageReader<SliderMsg>,
    mut sliders: Query<&mut Slider, With<CharacterLightSlider>>,
    mut settings: ResMut<UiSettings>,
    mut light: ResMut<CharacterLight>,
    mut dirty: ResMut<Dirty>,
    time: Res<Time<Real>>,
) {
    for msg in changes.read().filter(|msg| sliders.contains(msg.entity)) {
        super::pick(Vid::CharacterLight, msg.value.clamp(0, 100) as usize, &mut settings);
        if msg.done {
            dirty.mark(time.elapsed_secs_f64());
        }
    }
    let value = settings.gfx_character_light.min(100);
    if light.0 != value {
        light.0 = value;
    }
    for mut slider in &mut sliders {
        if slider.value != i32::from(value) {
            slider.value = i32::from(value);
        }
    }
}

pub(super) fn select(
    mut clicks: MessageReader<Activate>,
    mut tabs: Query<(&Tab, &mut Selected)>,
    mut panels: Query<(&Pane, &mut Node)>,
    mut current: ResMut<Current>,
    mut scrolls: Query<&mut ScrollPosition>,
) {
    for Activate(id) in clicks.read() {
        let Ok((&Tab(group, selected), _)) = tabs.get(*id) else { continue };
        current.0 = selected;
        for (tab, mut active) in &mut tabs {
            if tab.0 == group { active.0 = tab.1 == selected; }
        }
        for (panel, mut node) in &mut panels {
            if panel.0 == group {
                node.display = if panel.1 == selected { Display::Flex } else { Display::None };
            }
        }
        if let Ok(mut scroll) = scrolls.get_mut(group) { scroll.y = 0.0; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn graphics_controls_are_reachable_in_exactly_one_category() {
        let items = Vid::graphics();
        for v in &items {
            assert_eq!(Category::ALL.iter().filter(|c| c.includes(*v)).count(), 1, "{v:?}");
        }
        for c in Category::ALL {
            assert!(items.iter().any(|v| c.includes(*v)), "{c:?}");
        }
        assert!(Category::Room.includes(Vid::Decor));
        assert!(Category::Display.includes(Vid::Overview));
        assert!(Category::Display.includes(Vid::ZoomLimits));
        assert!(Category::Counter.includes(Vid::FpsPosition));
    }
}
