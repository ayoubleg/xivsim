//! HUD layout mode: every element of the combat HUD can be moved with the mouse and hidden (F9, or the pause menu).
//!
//! An element is a root node of the HUD carrying [`Elem`]. Its position is kept as a fraction of the screen from the
//! nearest corner (`HudSlot` in the settings file, per theme: key `"<theme>/<id>"`), so it holds from 720p to 4K at any UI
//! scale; it is clamped to the screen. With no saved slot the element keeps the default of its theme (`default_of`: px
//! offsets from a corner, chosen so the default layout has no overlap at 1280 x 720 and at 3840 x 2160) or the position its
//! owner gave it (strike). In layout mode each element shows a frame, is dragged by it and has a show / hide button; the
//! panel has "reset" (forgets the saved slots of this theme) and "done".

use bevy::prelude::*;

use super::super::kit::input::{rect_of, Draggable, DragMsg, DragPhase, Hit, UiBlock};
use super::super::kit::{Activate, Kit, Theme};
use super::super::settings::{Dirty, HudSlot, UiSettings};
use super::hud::HudPanel;

/// A movable / hideable element of the HUD (on its root node).
#[derive(Component)]
pub struct Elem {
    pub id: &'static str,
    /// false: the element can be hidden but not moved (full-width bars)
    pub movable: bool,
    /// the display the owner gave the node while we hide it
    saved: Option<Display>,
}

impl Elem {
    pub fn new(id: &'static str) -> Elem {
        Elem { id, movable: true, saved: None }
    }

    pub fn fixed(id: &'static str) -> Elem {
        Elem { id, movable: false, saved: None }
    }
}

/// Space occupied by combat panels on the previous layout pass.
/// Measure the top edge rather than guessing at padding or adding heights.
/// This works with the two skins, different UI scales and the F6/F9 toggles.
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct BottomBars<'w, 's> {
    windows: Query<'w, 's, &'static Window, With<bevy::window::PrimaryWindow>>,
    bars: Query<'w, 's, (&'static Elem, &'static ComputedNode, &'static UiGlobalTransform, &'static InheritedVisibility)>,
}

impl BottomBars<'_, '_> {
    /// Keep a top-corner counter next to an anchored panel rather than
    /// drawing the digits through the party or encounter title. Moving or
    /// hiding a panel automatically gives the corner back to the counter.
    pub fn top_corner(&self, left: bool, height: f32) -> f32 {
        let Ok(win) = self.windows.single() else { return 0.0 };
        let width = win.physical_width() as f32;
        let mut inset = 0.0_f32;
        for (elem, node, tf, visibility) in &self.bars {
            if !visibility.get() || !matches!(elem.id, "info" | "party" | "g-party") || node.size().min_element() <= 0.0 { continue; }
            let scale = node.inverse_scale_factor();
            let size = node.size() * scale;
            let min = tf.affine().translation * scale - size * 0.5;
            let gap = if left { min.x } else { width * scale - min.x - size.x };
            if min.y < height + 10.0 && min.y + size.y > 0.0 && gap < 32.0 {
                inset = inset.max(gap + size.x);
            }
        }
        inset
    }

    /// Return the inset in UI units and as a fraction of the window height.
    pub fn inset(&self) -> (f32, f32) {
        let Ok(win) = self.windows.single() else { return (0.0, 0.0) };
        let h = win.physical_height() as f32;
        if h <= 0.0 { return (0.0, 0.0); }
        let mut result = (0.0, 0.0);
        for (elem, node, tf, visibility) in &self.bars {
            if !visibility.get() || !matches!(elem.id, "help" | "frise") || node.size().y <= 0.0 { continue; }
            let top = tf.affine().translation.y - node.size().y * 0.5;
            if top > 0.0 && top < h && (h - top) / h > result.1 {
                result = ((h - top) * node.inverse_scale_factor(), (h - top) / h);
            }
        }
        result
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Corner {
    Tl,
    Tr,
    /// centred horizontally, offset from the top / bottom (default layouts only)
    Tc,
    Bc,
}

/// Default position of an element in a theme: corner and px offsets (UI units, before the scale). None: the owner's own
/// position stays (kit panels, strike). The game HUD's elements stack so nothing overlaps: party list (408 high) with the
/// enmity list under it, target bar at the top centre, the hotbar and the player's cast bar above the timeline strip
/// (which starts 198 px from the bottom edge, 1280 x 720 design).
fn default_of(theme: &str, id: &str) -> Option<(Corner, f32, f32)> {
    if id == "tank" {
        return Some((Corner::Tc, 0.0, 144.0));
    }
    if theme != "ffxiv" {
        return None;
    }
    Some(match id {
        "g-party" => (Corner::Tl, 20.0, 58.0),
        // right column under the "info" panel (same slot as the strike theme's enmity panel, y = 146): 8 rows of 36 end at
        // 146 + 288 = 434, above the frise (508) and the help bar (678); the party list is on the left, so no overlap at all.
        // `apply` lowers it to ENEMY_GAP under the info panel when that panel ends lower (game fonts make it taller)
        "g-enemy" => (Corner::Tr, 14.0, 146.0),
        "g-target" => (Corner::Tc, 0.0, 50.0),
        "g-bar" => (Corner::Bc, 0.0, 206.0),
        "g-cast" => (Corner::Bc, 0.0, 286.0),
        _ => return None,
    })
}

/// Space between the encounter panel and the enmity list under it (game theme default) [choix].
const ENEMY_GAP: f32 = 12.0;
/// Space kept between the party list and the frise below it, and the highest the list may sit (the kit's HUD margin) [choix].
const FRISE_GAP: f32 = 8.0;
const PARTY_MIN_TOP: f32 = 12.0;
/// Top of a panel stacked under one that ends at `bottom`, `gap` apart; rounded up to whole units so a sub-pixel change of
/// the panel above does not move it.
fn stack_top(bottom: f32, gap: f32) -> f32 {
    (bottom + gap).ceil()
}

/// The layout UI: mode flag, its panel and buttons.
#[derive(Resource, Default)]
pub struct LayoutUi {
    pub edit: bool,
    panel: Option<Entity>,
    reset: Option<Entity>,
    done: Option<Entity>,
    /// elements that have their overlay: (element, overlay, toggle button, toggle label)
    overlays: Vec<(Entity, Entity, Entity, Entity)>,
}

#[derive(Component)]
pub struct Handle(Entity);
#[derive(Component)]
pub struct Toggle(Entity);
#[derive(Component)]
pub struct Overlay;

fn key(theme: &Theme, id: &str) -> String {
    format!("{}/{}", theme.id, id)
}

/// Screen size in UI units.
fn screen(windows: &Query<&Window, With<bevy::window::PrimaryWindow>>, scale: &UiScale) -> Vec2 {
    windows.single().map(|w| Vec2::new(w.width(), w.height()) / scale.0.max(0.01)).unwrap_or(Vec2::new(1280.0, 720.0))
}

fn corner_of(centre: Vec2, scr: Vec2) -> u8 {
    match (centre.x > scr.x * 0.5, centre.y > scr.y * 0.5) {
        (false, false) => 0,
        (true, false) => 1,
        (false, true) => 2,
        (true, true) => 3,
    }
}

/// Puts the node where `slot` says (fractions of the screen from its corner).
fn place(n: &mut Mut<Node>, t: &mut Mut<UiTransform>, slot: &HudSlot) {
    let (x, y) = (percent(slot.x * 100.0), percent(slot.y * 100.0));
    let (l, r, tp, b) = match slot.corner {
        0 => (x, Val::Auto, y, Val::Auto),
        1 => (Val::Auto, x, y, Val::Auto),
        2 => (x, Val::Auto, Val::Auto, y),
        _ => (Val::Auto, x, Val::Auto, y),
    };
    set(n, l, r, tp, b);
    if n.margin != UiRect::ZERO {
        n.margin = UiRect::ZERO;
    }
    if t.translation != Val2::ZERO {
        t.translation = Val2::ZERO;
    }
}

fn set(n: &mut Mut<Node>, l: Val, r: Val, t: Val, b: Val) {
    if n.position_type != PositionType::Absolute {
        n.position_type = PositionType::Absolute;
    }
    if n.left != l {
        n.left = l;
    }
    if n.right != r {
        n.right = r;
    }
    if n.top != t {
        n.top = t;
    }
    if n.bottom != b {
        n.bottom = b;
    }
}

fn place_default(n: &mut Mut<Node>, t: &mut Mut<UiTransform>, c: Corner, dx: f32, dy: f32) {
    match c {
        Corner::Tl => set(n, px(dx), Val::Auto, px(dy), Val::Auto),
        Corner::Tr => set(n, Val::Auto, px(dx), px(dy), Val::Auto),
        Corner::Tc | Corner::Bc => {
            let (top, bottom) = if c == Corner::Tc { (px(dy), Val::Auto) } else { (Val::Auto, px(dy)) };
            set(n, percent(50), Val::Auto, top, bottom);
            let want = Val2::new(percent(-50), px(0));
            if t.translation != want {
                t.translation = want;
            }
        }
    }
    if n.margin != UiRect::ZERO {
        n.margin = UiRect::ZERO;
    }
}

/// Kit panels join the layout through their `HudPanel` id.
pub fn adopt(mut commands: Commands, q: Query<(Entity, &HudPanel), Without<Elem>>) {
    for (e, p) in &q {
        commands.entity(e).insert((Elem::new(p.id), UiTransform::default()));
    }
}

/// Positions and visibility of every element, each frame (writes only what differs).
#[allow(clippy::too_many_arguments)]
pub fn apply(
    theme: Res<Theme>,
    s: Res<UiSettings>,
    ui: Res<LayoutUi>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    scale: Res<UiScale>,
    mut q: Query<(&mut Elem, &mut Node, Option<&mut UiTransform>, &ComputedNode, &UiGlobalTransform, &InheritedVisibility)>,
) {
    let scr = screen(&windows, &scale);
    // top of the timeline frise at the bottom: the party list's default slot must end above it (a big interface scale
    // leaves fewer units of height: 1080 at 200 % in 4K)
    let panel_rect = |id| {
        q.iter()
            .find(|(el, n, _, _, _, visibility)| el.id == id && n.display != Display::None && visibility.get())
            .map(|(_, _, _, cn, gt, _)| rect_of(cn, gt))
            .filter(|(_, size)| size.y > 0.0)
    };
    let strip_top = panel_rect("frise").map(|(p, _)| p.y);
    // bottom of the encounter panel ("info", top right) as laid out: its height follows its fonts and lines (game fonts,
    // session line), so the enmity list's default slot is taken under it rather than at a fixed y
    let info_bottom = panel_rect("info").map(|(p, s)| p.y + s.y);
    let target_bottom = ["target", "g-target"].iter()
        .filter_map(|id| panel_rect(id).map(|(p, size)| p.y + size.y))
        .fold(0.0_f32, f32::max);
    // lowest bottom of the right column above the timeline: the encounter panel, the kit's enmity panel, the game HUD's list
    let column_bottom = info_bottom.map(|info| {
        ["enmity", "g-enemy"]
            .iter()
            .filter_map(|id| panel_rect(id).map(|(p, s)| p.y + s.y))
            .fold(info, f32::max)
    });
    for (mut el, mut node, tf, cn, gt, _) in &mut q {
        let slot = s.hud.get(&key(&theme, el.id)).copied();
        // a slot that only says "hidden" (corner 255) has no position
        let placed = slot.filter(|s| s.corner != 255);
        if let Some(mut tf) = tf {
            if el.movable {
                match &placed {
                    Some(sl) => {
                        // clamp to the screen with the size the layout gave it
                        let (_, size) = rect_of(cn, gt);
                        let mut sl = *sl;
                        if size.x > 0.0 && size.y > 0.0 {
                            sl.x = sl.x.clamp(0.0, (1.0 - size.x / scr.x).max(0.0));
                            sl.y = sl.y.clamp(0.0, (1.0 - size.y / scr.y).max(0.0));
                        }
                        place(&mut node, &mut tf, &sl);
                    }
                    None => {
                        if let Some((c, dx, mut dy)) = default_of(theme.id, el.id) {
                            if el.id == "tank" {
                                dy = dy.max(stack_top(target_bottom, theme.gap));
                            }
                            if el.id == "g-enemy" {
                                if let Some(b) = info_bottom {
                                    // rounded to whole units so a sub-pixel change of the panel does not move the list
                                    dy = dy.max((b + ENEMY_GAP).ceil());
                                }
                            }
                            if el.id == "g-party" {
                                if let Some(top) = strip_top {
                                    // as high as the room above the frise asks, never above the margin the other panels keep
                                    let (_, size) = rect_of(cn, gt);
                                    dy = dy.min((top - FRISE_GAP - size.y).floor()).max(PARTY_MIN_TOP);
                                }
                            }
                            place_default(&mut node, &mut tf, c, dx, dy);
                        }
                    }
                }
            }
        }
        // the right column stacks under the real height of the panels above it (encounter, then enmity, then timeline),
        // a theme gap apart, until the user moved the panel himself
        if matches!(el.id, "enmity" | "timeline") && placed.is_none() && !s.layout.contains_key(el.id) {
            let above = if el.id == "enmity" { info_bottom } else { column_bottom };
            if let Some(b) = above {
                let want = stack_top(b, theme.gap);
                if node.top != px(want) {
                    node.top = px(want);
                }
            }
        }
        // hidden: out of the layout (the owner's display is kept to give back); in layout mode everything shows
        let hidden = slot.is_some_and(|s| s.hidden) && !ui.edit;
        if hidden {
            if el.saved.is_none() {
                el.saved = Some(node.display);
            }
            if node.display != Display::None {
                node.display = Display::None;
            }
        } else if el.saved.is_some() {
            if let Some(d) = el.saved.take() {
                node.display = d;
            }
        }
    }
}

/// F9 toggles the layout mode (the pause menu's button sends the same).
#[derive(Message)]
pub struct LayoutToggle;

#[allow(clippy::too_many_arguments)]
pub fn mode(
    mut kit: Kit,
    keys: Res<ButtonInput<KeyCode>>,
    mut toggle: MessageReader<LayoutToggle>,
    mut acts: MessageReader<Activate>,
    mut ui: ResMut<LayoutUi>,
    mut s: ResMut<UiSettings>,
    mut dirty: ResMut<Dirty>,
    time: Res<Time<Real>>,
    elems: Query<(Entity, &Elem)>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<&mut Text>,
    toggles: Query<&Toggle>,
    labels: Query<&super::super::kit::widgets::ControlLabel>,
    binds: Res<crate::ui::keys::Bindings>,
) {
    let mut flip = binds.just_pressed(crate::ui::keys::Act::HudLayout, &keys);
    for _ in toggle.read() {
        flip = true;
    }
    let theme_id = kit.theme.id;
    for a in acts.read() {
        if Some(a.0) == ui.done {
            flip = true;
        } else if Some(a.0) == ui.reset {
            let p = format!("{theme_id}/");
            s.hud.retain(|k, _| !k.starts_with(&p));
            dirty.mark(time.elapsed_secs_f64());
        } else if let Ok(t) = toggles.get(a.0) {
            if let Ok((_, el)) = elems.get(t.0) {
                let k = format!("{theme_id}/{}", el.id);
                let mut slot = s.hud.get(&k).copied().unwrap_or(HudSlot { corner: 255, ..default() });
                slot.hidden = !slot.hidden;
                s.hud.insert(k, slot);
                dirty.mark(time.elapsed_secs_f64());
            }
        }
    }
    if flip {
        ui.edit = !ui.edit;
    }
    // the panel (once), shown only in the mode
    if ui.panel.is_none() {
        let (root, body) = kit.panel_ex(None, Some(super::super::kit::widgets::Title::Key("ui-hudlayout-title")), super::super::kit::Look::Panel, Node { position_type: PositionType::Absolute, left: percent(50), top: px(8), margin: UiRect::left(px(-170)), width: px(340), display: Display::None, ..default() });
        kit.commands.entity(root).insert(GlobalZIndex(7000));
        let ink = kit.theme.ink_2;
        kit.label(body, "ui-hudlayout-info", false, super::super::kit::Style::Small, ink);
        let row = kit.node(body, Node { column_gap: px(8), ..default() });
        let reset = kit.button_ex(row, Some("ui-hudlayout-reset"), None, false, 0);
        let done = kit.button_ex(row, Some("ui-hudlayout-done"), None, true, 0);
        ui.panel = Some(root);
        ui.reset = Some(reset);
        ui.done = Some(done);
    }
    if let Some(p) = ui.panel {
        if let Ok(mut n) = nodes.get_mut(p) {
            let d = if ui.edit { Display::Flex } else { Display::None };
            if n.display != d {
                n.display = d;
            }
        }
    }
    // an overlay per element; one its owner despawned with the element's children (the enmity rows, the hotbar) is rebuilt
    ui.overlays.retain(|o| nodes.get(o.1).is_ok());
    let have: Vec<Entity> = ui.overlays.iter().map(|o| o.0).collect();
    for (e, el) in &elems {
        if have.contains(&e) {
            continue;
        }
        let acc = kit.theme.accent;
        let ov = kit.commands.spawn((Node { position_type: PositionType::Absolute, left: px(0), right: px(0), top: px(0), bottom: px(0), border: UiRect::all(px(2)), display: Display::None, ..default() }, BackgroundColor(acc.with_alpha(0.12)), BorderColor::all(acc), Hit, Draggable, UiBlock, Handle(e), Overlay, GlobalZIndex(6900), ChildOf(e))).id();
        let tg = kit.button_ex(ov, None, Some(&kit.tr.t("ui-hudlayout-hide")), false, 0);
        kit.commands.entity(tg).insert((Toggle(e), Node { position_type: PositionType::Absolute, right: px(2), top: px(2), padding: UiRect::axes(px(8), px(2)), ..default() }));
        let _ = el;
        ui.overlays.push((e, ov, tg, tg));
    }
    for (e, ov, tg, _) in &ui.overlays {
        if let Ok(mut n) = nodes.get_mut(*ov) {
            let d = if ui.edit { Display::Flex } else { Display::None };
            if n.display != d {
                n.display = d;
            }
        }
        // the toggle's label follows the state
        let hidden = elems.get(*e).ok().is_some_and(|(_, el)| s.hud.get(&format!("{theme_id}/{}", el.id)).is_some_and(|x| x.hidden));
        if let Some(Ok(mut t)) = labels.get(*tg).ok().map(|l| texts.get_mut(l.0)) {
            let want = kit.tr.t(if hidden { "ui-hudlayout-show" } else { "ui-hudlayout-hide" });
            if t.0 != want {
                t.0 = want;
            }
        }
    }
}

/// Capture aid: `--ui-layout-do "<phase s>:<verb>[:<id>[:<x>:<y>]],..."` does what the buttons and the mouse do, at the phase
/// time: `edit` (enter / leave the mode), `hide <id>`, `show <id>`, `move <id> <x> <y>` (fractions of the screen from the top-left
/// corner, saved like a drag), `reset`. The settings are marked dirty, so a saved layout can be proved by a second launch.
pub fn aid(
    theme: Res<Theme>,
    shown: Res<crate::game::Shown>,
    mut ui: ResMut<LayoutUi>,
    mut s: ResMut<UiSettings>,
    mut dirty: ResMut<Dirty>,
    time: Res<Time<Real>>,
    mut todo: Local<Option<Vec<(f64, Vec<String>)>>>,
) {
    let steps = todo.get_or_insert_with(|| {
        let raw = crate::game::args::raw_args();
        let spec = raw.iter().position(|a| a == "--ui-layout-do").and_then(|i| raw.get(i + 1)).cloned().unwrap_or_default();
        spec.split(',')
            .filter_map(|st| {
                let mut p = st.split(':').map(str::to_string);
                let t = p.next()?.parse::<f64>().ok()?;
                Some((t, p.collect()))
            })
            .collect()
    });
    let Some(now) = shown.view.as_ref().map(|v| v.phase_tick as f64 / 60.0) else { return };
    while steps.first().is_some_and(|(t, _)| *t <= now) {
        let (_, a) = steps.remove(0);
        let id = a.get(1).cloned().unwrap_or_default();
        let k = format!("{}/{}", theme.id, id);
        let num = |i: usize| a.get(i).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
        match a.first().map(String::as_str) {
            Some("edit") => ui.edit = !ui.edit,
            Some("hide") | Some("show") => {
                let mut slot = s.hud.get(&k).copied().unwrap_or(HudSlot { corner: 255, ..default() });
                slot.hidden = a[0] == "hide";
                s.hud.insert(k, slot);
            }
            Some("move") => {
                let hidden = s.hud.get(&k).is_some_and(|x| x.hidden);
                s.hud.insert(k, HudSlot { corner: 0, x: num(2), y: num(3), hidden });
            }
            Some("reset") => {
                let p = format!("{}/", theme.id);
                s.hud.retain(|k, _| !k.starts_with(&p));
            }
            _ => {}
        }
        dirty.mark(time.elapsed_secs_f64());
    }
}

/// The game HUD's roots are the ULD's boxes (the party list's is 380 x 408 for a column of rows that fills about two
/// thirds of it): in the game theme the frame of an element hugs what it draws (the union of its images and texts) rather
/// than the root's box.
#[allow(clippy::too_many_arguments)]
pub fn tighten(
    theme: Res<Theme>,
    ui: Res<LayoutUi>,
    kids: Query<&Children>,
    roots: Query<(&ComputedNode, &UiGlobalTransform), With<Elem>>,
    visuals: Query<(&ComputedNode, &UiGlobalTransform, &InheritedVisibility), Or<(With<ImageNode>, With<Text>)>>,
    mut nodes: Query<&mut Node>,
) {
    if !ui.edit || theme.game.is_none() {
        return;
    }
    for (root, ov, _, _) in &ui.overlays {
        let (Ok((cn, gt)), Ok(_)) = (roots.get(*root), nodes.get(*ov)) else { continue };
        let (rmin, rsize) = rect_of(cn, gt);
        if rsize.x <= 0.0 || rsize.y <= 0.0 {
            continue;
        }
        let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
        let mut stack: Vec<Entity> = kids.get(*root).map(|c| c.iter().filter(|e| e != ov).collect()).unwrap_or_default();
        while let Some(e) = stack.pop() {
            if let Ok((vc, vg, vis)) = visuals.get(e) {
                if vis.get() && vc.size().x > 0.0 && vc.size().y > 0.0 {
                    let (min, size) = rect_of(vc, vg);
                    lo = lo.min(min);
                    hi = hi.max(min + size);
                }
            }
            if let Ok(c) = kids.get(e) {
                stack.extend(c.iter());
            }
        }
        // no drawing found (or nothing but the element's own box): the whole box
        let (l, t, r, b) = if lo.x < hi.x && lo.y < hi.y {
            let lo = (lo - rmin).clamp(Vec2::ZERO, rsize);
            let hi = (hi - rmin).clamp(Vec2::ZERO, rsize);
            (lo.x, lo.y, rsize.x - hi.x, rsize.y - hi.y)
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };
        if let Ok(mut n) = nodes.get_mut(*ov) {
            let want = [px(l.round()), px(t.round()), px(r.round()), px(b.round())];
            if [n.left, n.top, n.right, n.bottom] != want {
                n.left = want[0];
                n.top = want[1];
                n.right = want[2];
                n.bottom = want[3];
            }
        }
    }
}

/// Dragging an element's frame; the slot is saved when the drag ends.
#[allow(clippy::too_many_arguments)]
pub fn drag(
    mut drags: MessageReader<DragMsg>,
    handles: Query<&Handle>,
    mut elems: Query<(&Elem, &mut Node, &ComputedNode, &UiGlobalTransform, Option<&mut UiTransform>)>,
    theme: Res<Theme>,
    mut s: ResMut<UiSettings>,
    mut dirty: ResMut<Dirty>,
    time: Res<Time<Real>>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    scale: Res<UiScale>,
    mut start: Local<Option<(Entity, Vec2, Vec2)>>,
) {
    let scr = screen(&windows, &scale);
    for d in drags.read() {
        let Ok(h) = handles.get(d.entity) else { continue };
        let Ok((el, mut node, cn, gt, tf)) = elems.get_mut(h.0) else { continue };
        if !el.movable {
            continue;
        }
        match d.phase {
            DragPhase::Start => {
                let (min, _) = rect_of(cn, gt);
                *start = Some((h.0, min, d.pos));
            }
            DragPhase::Move => {
                if let Some((e, min, p0)) = *start {
                    if e == h.0 {
                        let (_, size) = rect_of(cn, gt);
                        let at = (min + (d.pos - p0)).clamp(Vec2::ZERO, (scr - size).max(Vec2::ZERO));
                        set(&mut node, px(at.x), Val::Auto, px(at.y), Val::Auto);
                        node.margin = UiRect::ZERO;
                        if let Some(mut t) = tf {
                            t.translation = Val2::ZERO;
                        }
                        // the slot follows the drag (`apply` runs every frame and would put a default back); it is
                        // written to the file when the drag ends
                        let c = corner_of(at + size * 0.5, scr);
                        let (fx, fy) = match c {
                            0 => (at.x, at.y),
                            1 => (scr.x - (at.x + size.x), at.y),
                            2 => (at.x, scr.y - (at.y + size.y)),
                            _ => (scr.x - (at.x + size.x), scr.y - (at.y + size.y)),
                        };
                        let k = key(&theme, el.id);
                        let hidden = s.hud.get(&k).is_some_and(|x| x.hidden);
                        s.hud.insert(k, HudSlot { corner: c, x: (fx / scr.x).max(0.0), y: (fy / scr.y).max(0.0), hidden });
                    }
                }
            }
            DragPhase::End => {
                if let Some((e, _, _)) = *start {
                    if e == h.0 {
                        let (min, size) = rect_of(cn, gt);
                        let c = corner_of(min + size * 0.5, scr);
                        let (fx, fy) = match c {
                            0 => (min.x, min.y),
                            1 => (scr.x - (min.x + size.x), min.y),
                            2 => (min.x, scr.y - (min.y + size.y)),
                            _ => (scr.x - (min.x + size.x), scr.y - (min.y + size.y)),
                        };
                        let k = key(&theme, el.id);
                        let hidden = s.hud.get(&k).is_some_and(|x| x.hidden);
                        s.hud.insert(k, HudSlot { corner: c, x: (fx / scr.x).max(0.0), y: (fy / scr.y).max(0.0), hidden });
                        dirty.mark(time.elapsed_secs_f64());
                    }
                }
                *start = None;
            }
        }
    }
}

pub struct HudLayoutPlugin;

impl Plugin for HudLayoutPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LayoutUi>().add_message::<LayoutToggle>();
    }
}

pub fn reset(world: &mut World) {
    crate::game::reset_resource::<LayoutUi>(world);
}

#[cfg(test)]
mod tests {
    use super::stack_top;

    /// A panel under a taller one starts lower: the stack follows the real height, with the theme gap.
    #[test]
    fn stack_follows_the_panel_above() {
        let gap = 8.0;
        assert_eq!(stack_top(120.0, gap), 128.0);
        assert!(stack_top(120.0 + 86.0, gap) > stack_top(120.0, gap));
        assert_eq!(stack_top(120.2, gap), 129.0);
    }
}
