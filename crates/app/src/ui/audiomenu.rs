//! Audio settings for the home board and pause menu. Effects and arena ambience share a check box and have
//! independent volume sliders. Music has its own check box and volume slider. The sliders use percentages in
//! [`UiSettings`], apply live while dragged, and mark the settings for saving on release.

use bevy::prelude::*;

use super::kit::input::Disabled;
use super::kit::slider::{CheckMsg, Checkbox, Slider, SliderMsg};
use super::kit::widgets::Selected;
use super::kit::{Kit, Style};
use super::settings::{Dirty, UiSettings};

/// One control of the audio page.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aud {
    /// effects and arena ambience on / off (check box)
    Sound,
    /// their general volume (slider)
    SoundVolume,
    /// music on / off (check box)
    Music,
    /// its volume (slider)
    MusicVolume,
    /// arena ambience volume (slider)
    Ambience,
}

impl Aud {
    /// The controls of the page, in order.
    pub const ALL: [Aud; 5] = [Aud::Sound, Aud::SoundVolume, Aud::Music, Aud::MusicVolume, Aud::Ambience];

    /// Interface key of the control's name.
    pub fn label(self) -> &'static str {
        match self {
            Aud::Sound => "ui-vid-sound",
            Aud::SoundVolume => "ui-vid-volume",
            Aud::Music => "ui-vid-music",
            Aud::MusicVolume => "ui-vid-music-volume",
            Aud::Ambience => "ui-vid-ambience-volume",
        }
    }

    pub fn is_slider(self) -> bool {
        matches!(self, Aud::SoundVolume | Aud::MusicVolume | Aud::Ambience)
    }

    /// The check box a volume depends on (it is dimmed while that box is unchecked).
    fn gate(self) -> Option<Aud> {
        match self {
            Aud::SoundVolume | Aud::Ambience => Some(Aud::Sound),
            Aud::MusicVolume => Some(Aud::Music),
            _ => None,
        }
    }

    fn checked(self, s: &UiSettings) -> bool {
        match self {
            Aud::Sound => s.sound_on,
            Aud::Music => s.music_on,
            _ => false,
        }
    }

    fn value(self, s: &UiSettings) -> i32 {
        match self {
            Aud::SoundVolume => s.sound_volume as i32,
            Aud::MusicVolume => s.music_volume as i32,
            Aud::Ambience => s.ambience as i32,
            _ => 0,
        }
    }

    fn set_checked(self, on: bool, s: &mut UiSettings) {
        let slot = match self {
            Aud::Sound => &mut s.sound_on,
            Aud::Music => &mut s.music_on,
            _ => return,
        };
        if *slot != on {
            *slot = on;
        }
    }

    fn set_value(self, v: i32, s: &mut UiSettings) {
        let v = v.clamp(0, 100) as u8;
        let slot = match self {
            Aud::SoundVolume => &mut s.sound_volume,
            Aud::MusicVolume => &mut s.music_volume,
            Aud::Ambience => &mut s.ambience,
            _ => return,
        };
        if *slot != v {
            *slot = v;
        }
    }
}

/// Spawns the rows of the audio page into `parent` (a label at the left, the control at the right) on focus layer `layer`;
/// returns the first control (for the initial focus).
pub fn rows(kit: &mut Kit, parent: Entity, s: &UiSettings, layer: u8, control_w: f32) -> Option<Entity> {
    let th = kit.theme.clone();
    let mut first = None;
    for a in Aud::ALL {
        let r = kit.node(parent, Node { column_gap: px(th.gap), row_gap: px(4), flex_wrap: FlexWrap::Wrap, align_items: AlignItems::Center, justify_content: JustifyContent::SpaceBetween, ..default() });
        kit.label(r, a.label(), true, Style::Label, th.ink_2);
        // the check box sits in the middle of the sliders' column: the arrows' spatial navigation (nearest centre) then goes
        // from a row to the next one instead of skipping the slider that lies far to its left
        let c = if a.is_slider() {
            kit.slider(r, 0, 100, a.value(s), layer, control_w)
        } else {
            kit.toggle_cell(r, a.checked(s), layer, control_w)
        };
        kit.commands.entity(c).insert(a);
        first.get_or_insert(c);
    }
    first
}

/// Player changes go to the settings (a volume live, the save at the release); the controls follow the settings (and a
/// volume is dimmed while its box is unchecked).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn controls(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut s: ResMut<UiSettings>,
    mut dirty: ResMut<Dirty>,
    mut checks: MessageReader<CheckMsg>,
    mut slides: MessageReader<SliderMsg>,
    ids: Query<&Aud>,
    mut boxes: Query<(&Aud, &mut Checkbox)>,
    mut sliders: Query<(Entity, &Aud, &mut Slider, &mut Selected, Has<Disabled>)>,
) {
    let now = time.elapsed_secs_f64();
    for m in checks.read() {
        if let Ok(a) = ids.get(m.entity) {
            a.set_checked(m.on, &mut s);
            dirty.mark(now);
        }
    }
    for m in slides.read() {
        if let Ok(a) = ids.get(m.entity) {
            a.set_value(m.value, &mut s);
            if m.done {
                dirty.mark(now);
            }
        }
    }
    for (a, mut b) in &mut boxes {
        let on = a.checked(&s);
        if b.on != on {
            b.on = on;
        }
    }
    for (e, a, mut sl, mut sel, disabled) in &mut sliders {
        let v = a.value(&s);
        if sl.value != v {
            sl.value = v;
        }
        let off = a.gate().is_some_and(|g| !g.checked(&s));
        if off != disabled {
            if off {
                commands.entity(e).insert(Disabled);
            } else {
                commands.entity(e).remove::<Disabled>();
            }
            // the plate's look follows `Selected` / `Interact` changes: nudge it
            sel.set_changed();
        }
    }
}

pub struct AudioMenuPlugin;

impl Plugin for AudioMenuPlugin {
    fn build(&self, app: &mut App) {
        // after the kit's slider and check box systems (they write the messages read here)
        app.add_systems(Update, controls.after(super::kit::slider::checkbox_game));
    }
}
