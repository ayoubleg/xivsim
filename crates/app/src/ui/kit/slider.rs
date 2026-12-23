//! Slider and check box of the component kit (both themes). Strike: every colour is a theme token, the shapes are plain
//! nodes, so nothing depends on a font glyph. Theme "ffxiv": the same controls dressed with the game's own art, all of it
//! read from `configsystem.uld` (the settings window), see "Game art" below.
//!
//! - **Slider** ([`Kit::slider`]): a plate holding a track with its fill and a thumb, and the value as a number beside
//!   them. The mouse drags the thumb or clicks the track (the value follows the pointer, [`SliderMsg`] with `done` false
//!   while it moves and true at the release); Left / Right step by one (Shift: ten) when it has the focus, keyboard and
//!   pad alike (`Steps`). A `Disabled` slider is dimmed and takes neither the pointer nor the focus.
//! - **Check box** ([`Kit::checkbox`]): a square plate with a tick drawn from two bars; a click or Enter / A sends the
//!   kit's [`Activate`](super::Activate), the kit flips [`Checkbox`] and says so ([`CheckMsg`]).
//!
//! The screens own the values: they write [`Slider::value`] / [`Checkbox::on`] from their setting and read the messages.
//!
//! # Game art (theme "ffxiv"; docs/tech/ui-game-assets.md "Slider and check box")
//!
//! Both come from `ui/uld/configsystem.uld` (textures `checkboxa` and `slidergaugehorizontala`, `_hr1` when it exists):
//! - **Check box**, component 1020 (84 x 20): part list 16 part 0 = the empty box (16 x 16, `checkboxa` 0,0), part list 17
//!   part 0 = the tick (16 x 16, `checkboxa` 16,0). A checked box shows both.
//! - **Slider**, component 1023 (64 x 16): the track is component 1021 (40 x 8), a nine-grid of part list 18 part 1
//!   (`slidergaugehorizontala` 16,0, 40 x 8, grid left / right 8); the fill is a nine-grid of part list 18 part 2 (16,8,
//!   40 x 7, grid 8 / 8) laid over the track from its left end to the thumb; the thumb is component 1022 (16 x 16), part
//!   list 18 part 0 (1,1, 14 x 15) at (1, 1); the value is a text node of 24 x 16 at the right (AXIS_12, centred).
//! Not stored in the files (the game's code does it) [inferred]: how far the thumb travels (here its centre goes from 8 px
//! to 8 px short of the track's far end), the hover / disabled look (the `ListItemA` glow of the buttons, the 80 % multiply
//! of component 1020's dimmed nodes, as for the buttons).

use bevy::prelude::*;

use super::gameskin::DecoNode;
use super::gfx::UldImage;
use super::input::Disabled;
use super::input::{rect_of, Activate, DragMsg, DragPhase, Draggable, Focusable, Hit, Interact, StepMsg, Steps};
use super::plate::Look;
use super::text::{Style, text};
use super::widgets::{cut, Kit, LookSet, Selected};
use super::Theme;

/// `configsystem` part lists of the check box (16 box, 17 tick) and the slider (18: 0 thumb, 1 track, 2 fill).
const ULD: &str = "configsystem";
const BOX_LIST: u32 = 16;
const TICK_LIST: u32 = 17;
const SLIDER_LIST: u32 = 18;
/// The track's and the fill's nine-grid borders (top, bottom, left, right), the thumb's size and its place in the thumb node.
const TRACK_GRID: [i16; 4] = [0, 0, 8, 8];
const GAME_THUMB: f32 = 16.0;
const GAME_TRACK_H: f32 = 8.0;
const GAME_FILL_H: f32 = 7.0;
/// Hover glow of the buttons (`ListItemA`, part list 10 part 0, multiply 50 %, alpha 178): the controls light the same way.
const GLOW_LIST: u32 = 10;

fn game_on(theme: &Theme) -> bool {
    theme.game.is_some() && super::gfx::available()
}

/// A slider: its value between `min` and `max` (whole numbers).
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slider {
    pub value: i32,
    pub min: i32,
    pub max: i32,
}

/// The value of a slider changed by the player: `done` is false while the thumb is being dragged (apply it, do not save
/// yet) and true for the last value of a drag, a click, or a key step.
#[derive(Message, Clone, Copy, Debug)]
pub struct SliderMsg {
    pub entity: Entity,
    pub value: i32,
    pub done: bool,
}

/// The parts of a slider (the track gives the pointer its scale).
#[derive(Component)]
pub struct SliderParts {
    /// the strike track, its fill and thumb (hidden in the game theme)
    track: Entity,
    fill: Entity,
    thumb: Entity,
    text: Entity,
    /// the span the thumb's centre travels (the pointer's scale): the whole track in Strike, inset by half a thumb in the game
    lane: Entity,
    /// the box holding the number
    num: Entity,
    game: SliderGame,
}

/// The game art of a slider (shown in the game theme only).
#[derive(Clone, Copy)]
struct SliderGame {
    glow: Entity,
    track: Entity,
    fill: Entity,
    thumb: Entity,
    thumb_img: Entity,
}

/// The game art of a check box.
#[derive(Component)]
pub struct CheckGame {
    glow: Entity,
    boxed: Entity,
    mark: Entity,
}

/// A check box: checked or not.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checkbox {
    pub on: bool,
}

/// The tick of a check box.
#[derive(Component)]
pub struct CheckTick;

/// Width of the thumb and height of the track (px).
const THUMB_W: f32 = 12.0;
const THUMB_H: f32 = 20.0;
const TRACK_H: f32 = 8.0;

impl Kit<'_, '_> {
    /// Slider with its value as text beside the track, on focus layer `layer`; `min_width` is the whole control's.
    /// Returns the slider entity (it carries [`Slider`]; the screen adds its own marker).
    pub fn slider(&mut self, parent: Entity, min: i32, max: i32, value: i32, layer: u8, min_width: f32) -> Entity {
        let th = self.theme.clone();
        let game = game_on(&th);
        let s = self.plate(
            Some(parent),
            Look::Bare,
            cut::CHIP,
            Node { min_width: px(min_width), max_width: percent(100), padding: UiRect::axes(px(12), px(6)), column_gap: px(12), align_items: AlignItems::Center, ..default() },
        );
        let glow = self.game_image(s, glow_image(), true);
        let track = self
            .commands
            .spawn((
                Node { flex_grow: 1.0, flex_basis: px(0), min_width: px(40), height: px(TRACK_H), border: UiRect::all(px(1)), ..default() },
                BackgroundColor(th.bar_track),
                BorderColor::all(th.edge),
                ChildOf(s),
            ))
            .id();
        // the game's track, under the Strike fill (hidden in Strike)
        let mut tr = UldImage::new(ULD, SLIDER_LIST, 1);
        tr.nine = Some(TRACK_GRID);
        let game_track = self.game_image(track, tr, false);
        let fill = self.commands.spawn((Node { height: percent(100), width: percent(0), ..default() }, BackgroundColor(th.accent), ChildOf(track))).id();
        let mut fl = UldImage::new(ULD, SLIDER_LIST, 2);
        fl.nine = Some(TRACK_GRID);
        let game_fill = self.game_image(track, fl, false);
        let lane = self
            .commands
            // above the game's track and fill (its siblings, `ZIndex(1)`): the thumb it holds is drawn over them
            .spawn((Node { position_type: PositionType::Absolute, left: px(0), right: px(0), top: px(0), bottom: px(0), ..default() }, ZIndex(2), ChildOf(track)))
            .id();
        let thumb = self
            .commands
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: percent(0),
                    top: px((TRACK_H - THUMB_H) * 0.5 - 1.0),
                    width: px(THUMB_W),
                    height: px(THUMB_H),
                    margin: UiRect::left(px(-THUMB_W * 0.5)),
                    border: UiRect::all(px(2)),
                    ..default()
                },
                BackgroundColor(th.ink),
                BorderColor::all(th.accent),
                ChildOf(lane),
            ))
            .id();
        // the game's thumb (component 1022: a 16 x 16 node holding the 14 x 15 part at 1, 1)
        let game_thumb = self
            .commands
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: percent(0),
                    top: px((GAME_TRACK_H - GAME_THUMB) * 0.5),
                    width: px(GAME_THUMB),
                    height: px(GAME_THUMB),
                    margin: UiRect::left(px(-GAME_THUMB * 0.5)),
                    display: Display::None,
                    ..default()
                },
                DecoNode,
                ZIndex(1),
                ChildOf(lane),
            ))
            .id();
        let thumb_img = self.game_image(game_thumb, UldImage::new(ULD, SLIDER_LIST, 0), false);
        self.commands.entity(thumb_img).insert(Node { position_type: PositionType::Absolute, left: px(1), top: px(1), width: px(14), height: px(15), ..default() });
        let vn = self.commands.spawn((Node { min_width: px(if game { 24 } else { 34 }), justify_content: if game { JustifyContent::Center } else { JustifyContent::FlexEnd }, ..default() }, ChildOf(s))).id();
        // the game's number is AXIS_12 (`GameSkin::small`), Strike's the monospace figures
        let t = self.commands.spawn((text(value.to_string(), if game { Style::Small } else { Style::Num }, th.ink), ChildOf(vn))).id();
        self.commands.entity(s).insert((
            Hit,
            Draggable,
            Focusable { layer },
            Steps,
            Interact::default(),
            Selected(false),
            LookSet { normal: Look::Bare, hover: Look::BareHover, down: Look::BareHover, on: Look::BareHover },
            Slider { value: value.clamp(min, max), min, max },
            SliderParts { track, fill, thumb, text: t, lane, num: vn, game: SliderGame { glow, track: game_track, fill: game_fill, thumb: game_thumb, thumb_img } },
        ));
        s
    }

    /// A check box centred in a cell of the width a selector has (`width`): a settings row's right-hand control. The centre of
    /// the cell is the one of the selectors above and below, so the arrows' spatial navigation (nearest centre) goes from a
    /// row to the next. Returns the check box.
    pub fn toggle_cell(&mut self, parent: Entity, on: bool, layer: u8, width: f32) -> Entity {
        let cell = self.node(parent, Node { width: px(width), max_width: percent(50), justify_content: JustifyContent::Center, ..default() });
        self.checkbox(cell, on, layer)
    }

    /// An image of the game's art on `parent`, laid over all of it (`full`: the control's glow, under its content) or over its
    /// whole box (track, fill), hidden until the game theme shows it (`slider_visuals` / `checkbox_game`).
    fn game_image(&mut self, parent: Entity, img: UldImage, glow: bool) -> Entity {
        let mut node = Node { position_type: PositionType::Absolute, left: px(0), right: px(0), top: px(0), bottom: px(0), display: Display::None, ..default() };
        let mut e = self.commands.spawn((img, ImageNode::default(), DecoNode, ChildOf(parent)));
        // the glow lies under the control's art and content, the art above the glow
        e.insert(ZIndex(if glow { -10 } else { 1 }));
        // a fill is as tall as its part, not as its track
        if !glow {
            node.bottom = Val::Auto;
            node.height = percent(100);
        }
        e.insert(node);
        e.id()
    }

    /// Check box on focus layer `layer`.
    pub fn checkbox(&mut self, parent: Entity, on: bool, layer: u8) -> Entity {
        let th = self.theme.clone();
        let b = self.plate(Some(parent), Look::Bare, cut::CHIP, Node { width: px(28), height: px(28), padding: UiRect::ZERO, align_items: AlignItems::Center, justify_content: JustifyContent::Center, ..default() });
        let glow = self.game_image(b, glow_image(), true);
        // the game's box and tick (component 1020: 16 x 16 parts), centred in the plate
        let boxed = self.game_image(b, UldImage::new(ULD, BOX_LIST, 0), false);
        let mark = self.game_image(b, UldImage::new(ULD, TICK_LIST, 0), false);
        for e in [boxed, mark] {
            self.commands.entity(e).insert(Node { position_type: PositionType::Absolute, left: percent(50), top: percent(50), width: px(16), height: px(16), margin: UiRect { left: px(-8), top: px(-8), ..default() }, display: Display::None, ..default() });
        }
        // the tick: a short stroke down to the right, then a long one up to the right
        let tick = self
            .commands
            .spawn((
                Node { width: px(16), height: px(16), flex_shrink: 0.0, ..default() },
                if on { Visibility::Inherited } else { Visibility::Hidden },
                CheckTick,
                ChildOf(b),
            ))
            .id();
        for (left, top, w, h, deg) in [(3.0, 7.5, 3.0, 6.0, -45.0), (7.5, 1.5, 3.0, 13.0, 45.0)] {
            self.commands.spawn((
                Node { position_type: PositionType::Absolute, left: px(left), top: px(top), width: px(w), height: px(h), ..default() },
                UiTransform::from_rotation(Rot2::degrees(deg)),
                BackgroundColor(th.accent),
                ChildOf(tick),
            ));
        }
        self.commands.entity(b).insert((
            Hit,
            Focusable { layer },
            Interact::default(),
            Selected(false),
            LookSet { normal: Look::Bare, hover: Look::BareHover, down: Look::BareDown, on: Look::Bare },
            Checkbox { on },
            CheckGame { glow, boxed, mark },
        ));
        b
    }
}

/// The hover glow of the buttons (`ListItemA`, a nine-grid with 16 px sides).
fn glow_image() -> UldImage {
    let mut g = UldImage::new(ULD, GLOW_LIST, 0);
    g.nine = Some([0, 0, 16, 1]);
    g.mul = [50; 3];
    g.alpha = 178.0 / 255.0;
    g
}

/// The value a pointer position (UI units) points at on a track, in `min..=max`.
fn value_at(x: f32, left: f32, width: f32, s: &Slider) -> i32 {
    let k = if width > 0.0 { ((x - left) / width).clamp(0.0, 1.0) } else { 0.0 };
    (s.min as f32 + k * (s.max - s.min) as f32).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_maps_to_whole_values_inside_the_range() {
        let s = Slider { value: 0, min: 0, max: 100 };
        assert_eq!(value_at(100.0, 100.0, 200.0, &s), 0);
        assert_eq!(value_at(200.0, 100.0, 200.0, &s), 50);
        assert_eq!(value_at(300.0, 100.0, 200.0, &s), 100);
        // outside the track: held to the ends; a step of the pointer is a step of one
        assert_eq!(value_at(-50.0, 100.0, 200.0, &s), 0);
        assert_eq!(value_at(999.0, 100.0, 200.0, &s), 100);
        assert_eq!(value_at(100.0 + 2.0 * 1.4, 100.0, 200.0, &s), 1);
        // a track with no width does not divide by zero
        assert_eq!(value_at(5.0, 5.0, 0.0, &s), 0);
    }
}

/// Drags, clicks on the track and key steps change a slider's value.
pub fn slider_input(
    mut drags: MessageReader<DragMsg>,
    mut steps: MessageReader<StepMsg>,
    mut out: MessageWriter<SliderMsg>,
    mut sliders: Query<(&mut Slider, &SliderParts, Has<Disabled>)>,
    tracks: Query<(&ComputedNode, &UiGlobalTransform)>,
) {
    for d in drags.read() {
        let Ok((mut s, parts, disabled)) = sliders.get_mut(d.entity) else { continue };
        let Ok((n, tf)) = tracks.get(parts.lane) else { continue };
        if disabled {
            continue;
        }
        let (min, size) = rect_of(n, tf);
        let v = value_at(d.pos.x, min.x, size.x, &s);
        if s.value != v {
            s.value = v;
        }
        out.write(SliderMsg { entity: d.entity, value: v, done: d.phase == DragPhase::End });
    }
    for m in steps.read() {
        let Ok((mut s, _, disabled)) = sliders.get_mut(m.entity) else { continue };
        if disabled {
            continue;
        }
        let v = (s.value + m.dir * if m.big { 10 } else { 1 }).clamp(s.min, s.max);
        if v != s.value {
            s.value = v;
        }
        out.write(SliderMsg { entity: m.entity, value: v, done: true });
    }
}

/// Fill, thumb, number and colours of the sliders (dimmed when disabled, lit under the pointer or the focus).
#[allow(clippy::type_complexity)]
pub fn slider_visuals(
    theme: Res<Theme>,
    sliders: Query<(&Slider, &SliderParts, &Interact, Has<Disabled>)>,
    mut nodes: Query<&mut Node>,
    mut backs: Query<&mut BackgroundColor>,
    mut borders: Query<&mut BorderColor>,
    mut texts: Query<(&mut Text, &mut TextColor)>,
    mut imgs: Query<&mut UldImage>,
    sizes: Query<&ComputedNode>,
) {
    let game = game_on(&theme);
    for (s, p, i, disabled) in &sliders {
        let frac = if s.max > s.min { (s.value - s.min) as f32 / (s.max - s.min) as f32 } else { 0.0 };
        let lit = i.hover || i.focused || i.down;
        let g = p.game;
        // which art shows: the game's (track, fill, thumb, number box and glow) or Strike's
        let inset = if game { GAME_THUMB * 0.5 } else { 0.0 };
        if let Ok(mut n) = nodes.get_mut(p.lane) {
            if n.left != px(inset) {
                n.left = px(inset);
                n.right = px(inset);
            }
        }
        if let Ok(mut n) = nodes.get_mut(p.track) {
            let edge = px(if game { 0.0 } else { 1.0 });
            if n.border.left != edge {
                n.border = UiRect::all(edge);
            }
        }
        if let Ok(mut n) = nodes.get_mut(p.num) {
            let (w, j) = if game { (24.0, JustifyContent::Center) } else { (34.0, JustifyContent::FlexEnd) };
            if n.min_width != px(w) {
                n.min_width = px(w);
                n.justify_content = j;
            }
        }
        for (e, on) in [(p.fill, !game), (p.thumb, !game), (g.track, game), (g.fill, game && s.value > s.min), (g.thumb, game), (g.glow, game && lit && !disabled)] {
            show(&mut nodes, e, on);
        }
        if let Ok(mut n) = nodes.get_mut(p.fill) {
            let w = percent(frac * 100.0);
            if n.width != w {
                n.width = w;
            }
        }
        // the game's fill runs from the track's left end to the thumb's centre
        let lane_w = sizes.get(p.lane).map(|c| c.size().x * c.inverse_scale_factor).unwrap_or(0.0);
        if let Ok(mut n) = nodes.get_mut(g.fill) {
            let (w, h) = (px(GAME_THUMB * 0.5 + frac * lane_w), px(GAME_FILL_H));
            if n.width != w || n.height != h {
                n.width = w;
                n.height = h;
            }
        }
        for e in [p.thumb, g.thumb] {
            if let Ok(mut n) = nodes.get_mut(e) {
                let l = percent(frac * 100.0);
                if n.left != l {
                    n.left = l;
                }
            }
        }
        // a disabled slider is the same art at 80 %
        let mul = if disabled { [80; 3] } else { [100; 3] };
        for e in [g.track, g.fill, g.thumb_img] {
            if let Ok(mut u) = imgs.get_mut(e) {
                if u.mul != mul {
                    u.mul = mul;
                    u.drawn = None;
                }
            }
        }
        if let Ok(mut b) = backs.get_mut(p.track) {
            let want = if game { Color::NONE } else { theme.bar_track };
            if b.0 != want {
                b.0 = want;
            }
        }
        if let Ok(mut b) = borders.get_mut(p.track) {
            let want = if game { Color::NONE } else { theme.edge };
            if b.top != want {
                *b = BorderColor::all(want);
            }
        }
        let (fill, thumb, thumb_edge, ink) = if disabled {
            (theme.ink_3, theme.ink_3, theme.edge, theme.ink_3)
        } else if lit {
            (theme.accent_text, theme.ink, theme.accent_text, theme.ink)
        } else {
            (theme.accent, theme.ink, theme.accent, theme.ink)
        };
        if let Ok(mut b) = backs.get_mut(p.fill) {
            if b.0 != fill {
                b.0 = fill;
            }
        }
        if let Ok(mut b) = backs.get_mut(p.thumb) {
            if b.0 != thumb {
                b.0 = thumb;
            }
        }
        if let Ok(mut b) = borders.get_mut(p.thumb) {
            if b.top != thumb_edge {
                *b = BorderColor::all(thumb_edge);
            }
        }
        if let Ok((mut t, mut c)) = texts.get_mut(p.text) {
            let v = s.value.to_string();
            if t.0 != v {
                t.0 = v;
            }
            if c.0 != ink {
                c.0 = ink;
            }
        }
    }
}

/// The tick follows the box's state.
pub fn checkbox_visuals(boxes: Query<(&Checkbox, &Children), Changed<Checkbox>>, mut ticks: Query<&mut Visibility, With<CheckTick>>) {
    for (c, ch) in &boxes {
        for e in ch.iter() {
            if let Ok(mut v) = ticks.get_mut(e) {
                let want = if c.on { Visibility::Inherited } else { Visibility::Hidden };
                if *v != want {
                    *v = want;
                }
            }
        }
    }
}

fn show(nodes: &mut Query<&mut Node>, e: Entity, on: bool) {
    if let Ok(mut n) = nodes.get_mut(e) {
        let want = if on { Display::Flex } else { Display::None };
        if n.display != want {
            n.display = want;
        }
    }
}

/// The game theme's check box: the box part, the tick part when checked, the glow under the pointer / focus; the box is the
/// part's own 16 px in a 24 px plate (Strike's plate is 28 px with its drawn tick).
#[allow(clippy::type_complexity)]
pub fn checkbox_game(
    theme: Res<Theme>,
    boxes: Query<(Entity, &Checkbox, &CheckGame, &Interact, Has<Disabled>, &Children)>,
    mut nodes: Query<&mut Node>,
    mut imgs: Query<&mut UldImage>,
    ticks: Query<(), With<CheckTick>>,
) {
    let game = game_on(&theme);
    for (e, c, g, i, disabled, children) in &boxes {
        let side = px(if game { 24.0 } else { 28.0 });
        if let Ok(mut n) = nodes.get_mut(e) {
            if n.width != side {
                n.width = side;
                n.height = side;
            }
        }
        for ch in children.iter() {
            if ticks.contains(ch) {
                show(&mut nodes, ch, !game);
            }
        }
        show(&mut nodes, g.boxed, game);
        show(&mut nodes, g.mark, game && c.on);
        show(&mut nodes, g.glow, game && (i.hover || i.focused || i.down) && !disabled);
        let mul = if disabled { [80; 3] } else { [100; 3] };
        for img in [g.boxed, g.mark] {
            if let Ok(mut u) = imgs.get_mut(img) {
                if u.mul != mul {
                    u.mul = mul;
                    u.drawn = None;
                }
            }
        }
    }
}

/// A click or Enter / A on a check box flips it and says so ([`CheckMsg`], with the new state).
pub fn checkbox_flip(mut acts: MessageReader<Activate>, mut boxes: Query<&mut Checkbox, Without<Disabled>>, mut out: MessageWriter<CheckMsg>) {
    for a in acts.read() {
        if let Ok(mut c) = boxes.get_mut(a.0) {
            c.on = !c.on;
            out.write(CheckMsg { entity: a.0, on: c.on });
        }
    }
}

/// A check box was flipped by the player.
#[derive(Message, Clone, Copy, Debug)]
pub struct CheckMsg {
    pub entity: Entity,
    pub on: bool,
}
