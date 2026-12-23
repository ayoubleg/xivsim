//! Spawn helpers of the component kit (Signal direction): plates, panels, buttons, tabs, list rows, bars, hexagonal
//! tokens, chips, key glyphs, tooltip, toast, modal, hint bar. Each helper spawns plain Bevy UI nodes as children of
//! `parent` and returns the entity a screen keeps (to update a text, a width, a look).

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use super::input::{Device, Disabled, Focus, Focusable, Hit, Interact, Pointer, Steps, UiBlock};
use super::plate::{Look, PlateCache, PlateLook, PlateMaterial};
use super::text::{label, text, Style, Tr};
use super::theme::Theme;
use crate::ui::keys::{Act, Bindings};

/// Looks of a control per state (normal, hover, pressed, selected).
#[derive(Component, Clone, Copy)]
pub struct LookSet {
    pub normal: Look,
    pub hover: Look,
    pub down: Look,
    pub on: Look,
}

/// Selected / "on" state of a toggle, tab, segmented button.
#[derive(Component, Default, Clone, Copy, PartialEq, Eq)]
pub struct Selected(pub bool);

/// Text colours of a control's label per state (normal, on).
#[derive(Component, Clone, Copy)]
pub struct InkSet {
    pub normal: Color,
    pub on: Color,
    pub disabled: Color,
}

/// The label child of a control (its colour follows [`InkSet`]).
#[derive(Component)]
pub struct ControlLabel(pub Entity);

/// Tooltip text of a node (shown after 450 ms of hover, or at once on keyboard / pad focus).
#[derive(Component, Clone)]
pub struct Tooltip(pub String);

/// Width fraction (0..1) of a bar's fill node.
#[derive(Component, Clone, Copy)]
pub struct BarFill(pub f32);

#[derive(SystemParam)]
pub struct Kit<'w, 's> {
    pub commands: Commands<'w, 's>,
    pub theme: Res<'w, Theme>,
    pub tr: Res<'w, Tr>,
    cache: ResMut<'w, PlateCache>,
    mats: ResMut<'w, Assets<PlateMaterial>>,
}

/// Corner cuts of the Signal shapes (mockup `--shape-*`, px).
pub mod cut {
    pub const PANEL: f32 = 14.0;
    pub const HUD: f32 = 10.0;
    pub const BUTTON: f32 = 8.0;
    pub const CHIP: f32 = 4.0;
    pub const TOKEN: f32 = 7.0;
}

impl Kit<'_, '_> {
    pub fn material(&mut self, look: Look) -> MaterialNode<PlateMaterial> {
        MaterialNode(self.cache.get(look, &self.theme, &mut self.mats))
    }

    /// A plate (Strike x FFXIV): slanted for controls (`cutpx` = horizontal slant), cut corners for surfaces (top-right
    /// for panels, cells and blocks, bottom-left for HUD widgets and tips), thin light frame, hard offset shadow (room
    /// added to the node's right / bottom padding). `node` gives the layout; its border and radius are set here (they
    /// carry the shape).
    pub fn plate(&mut self, parent: Option<Entity>, look: Look, cutpx: f32, mut node: Node) -> Entity {
        node.border = UiRect::all(px(self.theme.geo.edge_px));
        node.border_radius = super::plate::corners(look, cutpx, &self.theme);
        let room = look.pad(&self.theme);
        let slant = super::plate::slant_pad(look, cutpx, &self.theme);
        if room > 0.0 {
            let add = |v: Val| match v {
                Val::Px(p) => px(p + room),
                _ => px(room),
            };
            node.padding.right = add(node.padding.right);
            node.padding.bottom = add(node.padding.bottom);
            // slanted controls: the text stays clear of the slant
            if slant > 0.0 {
                node.padding.left = match node.padding.left {
                    Val::Px(p) => px(p + slant),
                    v => v,
                };
            }
        }
        // the window art of the game theme: the content stays inside the frame's rim
        if matches!(look, Look::Panel | Look::Modal | Look::Hud) {
            let [l, t, r, b] = self.theme.geo.frame_inset;
            let add = |v: Val, d: f32| match v {
                Val::Px(p) => px(p + d),
                _ if d > 0.0 => px(d),
                v => v,
            };
            if l + t + r + b > 0.0 {
                node.padding = UiRect { left: add(node.padding.left, l), top: add(node.padding.top, t), right: add(node.padding.right, r), bottom: add(node.padding.bottom, b) };
            }
        }
        let m = self.material(look);
        let mut e = self.commands.spawn((node, m, PlateLook(look), super::plate::PlateGeo { size: cutpx, room, slant }));
        if let Some(p) = parent {
            e.insert(ChildOf(p));
        }
        e.id()
    }

    pub fn node(&mut self, parent: Entity, node: Node) -> Entity {
        self.commands.spawn((node, ChildOf(parent))).id()
    }

    pub fn text(&mut self, parent: Entity, s: impl Into<String>, style: Style, color: Color) -> Entity {
        self.commands.spawn((text(s, style, color), ChildOf(parent))).id()
    }

    pub fn label(&mut self, parent: Entity, key: &str, upper: bool, style: Style, color: Color) -> Entity {
        self.commands.spawn((label(key, upper, style, color), ChildOf(parent))).id()
    }

    /// Big panel with a header band (title key in spaced capitals) and a body; returns (panel, body).
    pub fn panel(&mut self, parent: Option<Entity>, title: Option<&str>, look: Look, node: Node) -> (Entity, Entity) {
        self.panel_ex(parent, title.map(Title::Key), look, node)
    }

    /// [`Kit::panel`] with a title that is a localized key or a ready text.
    pub fn panel_ex(&mut self, parent: Option<Entity>, title: Option<Title>, look: Look, node: Node) -> (Entity, Entity) {
        let cutpx = if look == Look::Hud { cut::HUD } else { cut::PANEL };
        let root = self.plate(parent, look, cutpx, Node { flex_direction: FlexDirection::Column, ..node });
        self.commands.entity(root).insert(UiBlock);
        if let Some(key) = title {
            let head = self.node(
                root,
                Node {
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::SpaceBetween,
                    padding: UiRect::axes(px(10), px(5)),
                    column_gap: px(8),
                    border: UiRect::bottom(px(1)),
                    ..default()
                },
            );
            let line = self.theme.head_rule;
            self.commands.entity(head).insert(BorderColor::all(line));
            let ink = if look == Look::Hud { self.theme.hud_label } else { self.theme.head_ink };
            let st = if look == Look::Hud { Style::Label } else { Style::H2 };
            self.commands.entity(head).insert((
                BackgroundGradient(vec![Gradient::Linear(LinearGradient::to_right(vec![
                    ColorStop::percent(self.theme.head_band, 0.0),
                    ColorStop::percent(Color::NONE, 70.0),
                ]))]),
                PanelHead,
            ));
            match key {
                Title::Key(k) => {
                    self.label(head, k, true, st, ink);
                }
                Title::Raw(s) => {
                    // as written: the pack's names keep their case (an upper-cased beta is a capital B)
                    self.text(head, s, st, ink);
                }
            }
        }
        let body = self.node(root, Node { flex_direction: FlexDirection::Column, padding: UiRect::all(px(8)), row_gap: px(4), ..default() });
        (root, body)
    }

    /// Button. `primary`: cyan fill and glow (one per screen). Returns the button entity (`Activate` carries it).
    pub fn button(&mut self, parent: Entity, key: &str, primary: bool) -> Entity {
        self.button_ex(parent, Some(key), None, primary, 0)
    }

    /// Button with a localized key or a raw text, on a focus layer.
    pub fn button_ex(&mut self, parent: Entity, key: Option<&str>, raw: Option<&str>, primary: bool, layer: u8) -> Entity {
        let (normal, hover) = if primary { (Look::Primary, Look::PrimaryHover) } else { (Look::Button, Look::ButtonHover) };
        let b = self.plate(
            Some(parent),
            normal,
            cut::BUTTON,
            Node { padding: UiRect::axes(px(14), px(7)), align_items: AlignItems::Center, justify_content: JustifyContent::Center, column_gap: px(6), ..default() },
        );
        let ink = if primary { self.theme.pri_ink } else { self.theme.btn_ink };
        let mut ec = self.commands.entity(b);
        ec.insert((
            Hit,
            Focusable { layer },
            Interact::default(),
            Selected(false),
            LookSet { normal, hover, down: if primary { Look::Primary } else { Look::ButtonDown }, on: Look::On },
            InkSet { normal: ink, on: self.theme.on_sel, disabled: self.theme.ink_3 },
        ));
        let l = match (key, raw) {
            (Some(k), _) => self.label(b, k, true, Style::Button, ink),
            (None, Some(r)) => self.text(b, r, Style::Button, ink),
            _ => self.text(b, "", Style::Button, ink),
        };
        self.commands.entity(b).insert(ControlLabel(l));
        b
    }

    /// Small square-ish icon button with a symbol (transport controls).
    pub fn icon_button(&mut self, parent: Entity, symbol: &str, tip_key: &str, layer: u8) -> Entity {
        self.icon_button_styled(parent, symbol, tip_key, layer, Style::Num)
    }

    pub fn icon_button_styled(&mut self, parent: Entity, symbol: &str, tip_key: &str, layer: u8, style: Style) -> Entity {
        let b = self.plate(
            Some(parent),
            Look::Button,
            cut::CHIP,
            Node { width: px(30), height: px(26), align_items: AlignItems::Center, justify_content: JustifyContent::Center, ..default() },
        );
        let ink = self.theme.btn_ink;
        let tip = self.tr.t(tip_key);
        self.commands.entity(b).insert((
            Hit,
            Focusable { layer },
            Interact::default(),
            Selected(false),
            LookSet { normal: Look::Button, hover: Look::ButtonHover, down: Look::ButtonDown, on: Look::On },
            InkSet { normal: ink, on: self.theme.on_sel, disabled: self.theme.ink_3 },
            Tooltip(tip),
            TipKey(tip_key.to_string()),
        ));
        let l = self.text(b, symbol, style, ink);
        self.commands.entity(b).insert(ControlLabel(l));
        b
    }

    /// Tab (top corners cut); `on` = current tab.
    pub fn tab(&mut self, parent: Entity, key: &str, on: bool) -> Entity {
        let b = self.plate(
            Some(parent),
            if on { Look::TabOn } else { Look::Tab },
            10.0,
            Node { padding: UiRect::axes(px(16), px(7)), align_items: AlignItems::Center, ..default() },
        );
        let ink = self.theme.ink_2;
        self.commands.entity(b).insert((
            Hit,
            Focusable::default(),
            Interact::default(),
            Selected(on),
            LookSet { normal: Look::Tab, hover: Look::TabHover, down: Look::TabOn, on: Look::TabOn },
            InkSet { normal: ink, on: self.theme.tab_on_ink, disabled: self.theme.ink_3 },
        ));
        let l = self.label(b, key, true, Style::Button, ink);
        self.commands.entity(b).insert(ControlLabel(l));
        b
    }

    /// List row: hover band, focusable; children laid out in a row.
    pub fn row(&mut self, parent: Entity, layer: u8) -> Entity {
        self.commands
            .spawn((
                Node {
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    column_gap: px(8),
                    padding: UiRect::axes(px(6), px(3)),
                    min_height: px(24),
                    ..default()
                },
                BackgroundColor(Color::NONE),
                Hit,
                Focusable { layer },
                Interact::default(),
                RowBg,
                ChildOf(parent),
            ))
            .id()
    }

    /// Bar (track + fill). `cast`: amber gradient with a glow (cast bars); otherwise a cyan fill. Returns (track, fill).
    pub fn bar(&mut self, parent: Entity, cast: bool, height: f32) -> (Entity, Entity) {
        let track = self
            .commands
            .spawn((
                Node { height: px(height), flex_grow: 1.0, overflow: Overflow::clip(), ..default() },
                BackgroundColor(self.theme.bar_track),
                ChildOf(parent),
            ))
            .id();
        let fill = self.commands.spawn((Node { width: percent(0), height: percent(100), ..default() }, BarFill(0.0), ChildOf(track))).id();
        // FFXIV-style slim bar: dark track with a thin light frame, gradient fill, light sheen on its upper half
        self.commands.entity(track).insert((Node { height: px(height), flex_grow: 1.0, overflow: Overflow::clip(), border: UiRect::all(px(1)), ..default() }, BorderColor::all(self.theme.edge)));
        if cast {
            self.commands.entity(fill).insert(BackgroundGradient(vec![Gradient::Linear(LinearGradient::to_right(vec![
                ColorStop::auto(self.theme.cast_from),
                ColorStop::auto(self.theme.cast_to),
            ]))]));
        } else {
            self.commands.entity(fill).insert(BackgroundColor(self.theme.accent));
        }
        self.commands.spawn((
            Node { position_type: PositionType::Absolute, left: px(0), right: px(0), top: px(0), height: percent(50), ..default() },
            BackgroundGradient(vec![Gradient::Linear(LinearGradient::to_bottom(vec![
                ColorStop::auto(self.theme.bar_sheen_hi),
                ColorStop::auto(self.theme.bar_sheen_lo),
            ]))]),
            ChildOf(fill),
        ));
        (track, fill)
    }

    /// Hexagonal choice token with a text; `look` = TokenDie / TokenFixed / TokenKept.
    pub fn token(&mut self, parent: Entity, look: Look, s: &str, layer: u8) -> Entity {
        let t = self.plate(
            Some(parent),
            look,
            cut::TOKEN,
            Node { height: px(20), padding: UiRect::axes(px(10), px(0)), align_items: AlignItems::Center, justify_content: JustifyContent::Center, min_width: px(30), ..default() },
        );
        let ink = match look {
            Look::TokenFixed => self.theme.tokf_ink,
            Look::TokenKept => self.theme.tokl_ink,
            _ => self.theme.tok_ink,
        };
        self.commands.entity(t).insert((
            Hit,
            Focusable { layer },
            Interact::default(),
            Selected(false),
            LookSet { normal: look, hover: Look::TokenHover, down: look, on: look },
            InkSet { normal: ink, on: ink, disabled: self.theme.ink_3 },
            UiTransform::default(),
        ));
        let l = self.text(t, s, Style::Num, ink);
        self.commands.entity(t).insert(ControlLabel(l));
        t
    }

    /// Hexagonal action button (Sprint / anti-knockback), with an overlay text for the recast.
    pub fn action(&mut self, parent: Entity, s: &str) -> (Entity, Entity) {
        let a = self.plate(
            Some(parent),
            Look::Action,
            20.0,
            Node { width: px(46), height: px(42), align_items: AlignItems::Center, justify_content: JustifyContent::Center, ..default() },
        );
        let ink = self.theme.ink;
        self.commands.entity(a).insert((
            Hit,
            Focusable::default(),
            Interact::default(),
            Selected(false),
            LookSet { normal: Look::Action, hover: Look::ActionHover, down: Look::ActionHover, on: Look::ActionCooling },
            InkSet { normal: ink, on: self.theme.ink_3, disabled: self.theme.ink_3 },
            UiTransform::default(),
        ));
        let l = self.text(a, s, Style::Tiny, ink);
        self.commands.entity(a).insert(ControlLabel(l));
        (a, l)
    }

    /// Tag chip (slanted plate) of a look (`Look::Chip`, or a role look for MT / H1 ...), with a text.
    pub fn chip(&mut self, parent: Entity, s: &str, look: Look) -> Entity {
        let c = self.plate(
            Some(parent),
            look,
            cut::CHIP,
            Node { padding: UiRect::axes(px(6), px(0)), min_width: px(30), height: px(18), justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() },
        );
        let ink = self.theme.role_ink;
        self.text(c, s, Style::Tiny, ink);
        c
    }

    /// Key / button glyph (keyboard key or pad button name).
    pub fn glyph(&mut self, parent: Entity, s: &str) -> Entity {
        let g = self
            .commands
            .spawn((
                Node {
                    padding: UiRect::axes(px(4), px(0)),
                    min_width: px(18),
                    height: px(18),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    border: UiRect::all(px(1)),
                    border_radius: BorderRadius::all(px(3)),
                    ..default()
                },
                BackgroundColor(self.theme.glyph_fill),
                BorderColor::all(self.theme.glyph_edge),
                ChildOf(parent),
            ))
            .id();
        self.text(g, s, Style::Num, self.theme.glyph_ink);
        g
    }

    /// Settings labels need a real line box even when the game font is drawn as an
    /// overlay. Reserve enough space for the label to wrap its control onto a new line.
    pub fn setting_label(&mut self, label: Entity) {
        self.commands.entity(label).insert((
            Node { flex_basis: px(130), flex_grow: 1.0, min_width: px(0), max_width: percent(100), ..default() },
            TextLayout::default(),
        ));
    }

    /// A selector sharing a wrapping row with a settings label (home and pause).
    pub fn setting_selector(&mut self, parent: Entity, layer: u8, width: f32) -> (Entity, Entity) {
        let (s, v) = self.selector(parent, "", layer, width);
        self.commands.entity(s).entry::<Node>().and_modify(move |mut n| {
            n.width = px(width);
            n.min_width = px(0);
            n.flex_grow = 1.0;
        });
        self.commands.entity(v).insert((
            Node { width: percent(100), min_width: px(0), ..default() },
            TextLayout::new(Justify::Center, bevy::text::LineBreak::WordOrCharacter),
        ));
        (s, v)
    }

    /// Selector "◀ value ▶" (game options menu style): focusable. The left arrow steps back, the right arrow steps
    /// forward (`StepMsg`, as Left / Right on the keyboard), the value (or Enter) opens the list of every choice
    /// (`dropdown`); the screen answers a pick (`PickMsg`) and keeps the choices in the `Choices` component. Returns
    /// (selector, value text).
    pub fn selector(&mut self, parent: Entity, value: &str, layer: u8, min_width: f32) -> (Entity, Entity) {
        let s = self.plate(
            Some(parent),
            Look::Button,
            cut::CHIP,
            Node { align_items: AlignItems::Stretch, min_width: px(min_width), max_width: percent(100), justify_content: JustifyContent::SpaceBetween, ..default() },
        );
        let accent = self.theme.accent;
        let arrow_node = Node { padding: UiRect::axes(px(10), px(4)), align_items: AlignItems::Center, justify_content: JustifyContent::Center, ..default() };
        let l = self.commands.spawn((arrow_node.clone(), ChildOf(s))).id();
        let la = self.text(l, "\u{25C0}", Style::Num, accent);
        let vn = self.commands.spawn((Node { flex_grow: 1.0, min_width: px(0), padding: UiRect::axes(px(4), px(4)), align_items: AlignItems::Center, justify_content: JustifyContent::Center, ..default() }, ChildOf(s))).id();
        let v = self.text(vn, value, Style::Body, self.theme.ink);
        let r = self.commands.spawn((arrow_node, ChildOf(s))).id();
        let ra = self.text(r, "\u{25B6}", Style::Num, accent);
        for label in [la, v, ra] {
            self.commands.entity(label).insert(super::gameskin::ButtonFace(s));
        }
        self.commands.entity(s).insert((
            Hit,
            Focusable { layer },
            Steps,
            Interact::default(),
            Selected(false),
            LookSet { normal: Look::Button, hover: Look::ButtonHover, down: Look::ButtonDown, on: Look::On },
            super::dropdown::SelectorParts { left: l, left_text: la, value_text: v, right: r, right_text: ra },
            super::dropdown::Choices::default(),
        ));
        (s, v)
    }

    /// Modal on focus layer `layer`: a scrim over everything and a centred panel. Returns (root, body).
    pub fn modal(&mut self, title: &str, layer: u8) -> (Entity, Entity) {
        self.modal_ex(Title::Key(title), layer, Node { min_width: px(380), max_width: px(560), ..default() })
    }

    /// [`Kit::modal`] with a ready title and the layout of its panel (a wide window).
    pub fn modal_ex(&mut self, title: Title, layer: u8, node: Node) -> (Entity, Entity) {
        let root = self
            .commands
            .spawn((
                Node { position_type: PositionType::Absolute, width: percent(100), height: percent(100), align_items: AlignItems::Center, justify_content: JustifyContent::Center, ..default() },
                BackgroundColor(self.theme.scrim),
                GlobalZIndex(5_000 + layer as i32),
                UiBlock,
                ModalRoot,
            ))
            .id();
        let (_, body) = self.panel_ex(Some(root), Some(title), Look::Modal, node);
        self.commands.entity(body).insert(Node { flex_direction: FlexDirection::Column, padding: UiRect::all(px(14)), row_gap: px(10), ..default() });
        (root, body)
    }
}

/// Title of a panel: a localized key (re-rendered on a language change) or a ready text.
pub enum Title<'a> {
    Key(&'a str),
    Raw(String),
}

#[derive(Component)]
pub struct PanelHead;

#[derive(Component)]
pub struct RowBg;

#[derive(Component)]
pub struct ModalRoot;

/// Localized tooltip key (re-rendered on language change).
#[derive(Component, Clone)]
pub struct TipKey(pub String);

/// Look and label colour from the interaction state.
pub fn control_looks(
    theme: Res<Theme>,
    // a control that becomes disabled (or is enabled again) is restyled at once: the second query reaches the ones that lost `Disabled`
    mut qs: ParamSet<(
        Query<(&Interact, &Selected, &LookSet, &mut PlateLook, Option<&InkSet>, Option<&ControlLabel>, Has<Disabled>), Or<(Changed<Interact>, Changed<Selected>, Added<LookSet>, Added<Disabled>)>>,
        Query<(&Interact, &Selected, &LookSet, &mut PlateLook, Option<&InkSet>, Option<&ControlLabel>, Has<Disabled>)>,
    )>,
    mut enabled: RemovedComponents<Disabled>,
    mut inks: Query<&mut TextColor>,
    mut rows: Query<(&Interact, &mut BackgroundColor), (With<RowBg>, Changed<Interact>)>,
) {
    let _cost = super::Cost::start();
    let revived: Vec<Entity> = enabled.read().collect();
    let mut restyle = |(i, sel, set, mut look, ink, lab, disabled): (&Interact, &Selected, &LookSet, Mut<PlateLook>, Option<&InkSet>, Option<&ControlLabel>, bool)| {
        let l = if disabled {
            if set.normal.is_bare() { Look::BareOff } else { Look::Disabled }
        } else if i.down {
            set.down
        } else if sel.0 {
            set.on
        } else if i.hover || i.focused {
            set.hover
        } else {
            set.normal
        };
        if look.0 != l {
            look.0 = l;
        }
        if let (Some(ink), Some(lab)) = (ink, lab) {
            if let Ok(mut c) = inks.get_mut(lab.0) {
                let want = if disabled { ink.disabled } else if sel.0 { ink.on } else { ink.normal };
                if c.0 != want {
                    c.0 = want;
                }
            }
        }
    };
    for row in &mut qs.p0() {
        restyle(row);
    }
    for e in revived {
        if let Ok(row) = qs.p1().get_mut(e) {
            restyle(row);
        }
    }
    for (i, mut bg) in &mut rows {
        let want = if i.hover || i.focused { theme.row_h } else { Color::NONE };
        if bg.0 != want {
            bg.0 = want;
        }
    }
}

/// Bar fills follow their fraction.
pub fn bar_fills(mut q: Query<(&BarFill, &mut Node), Changed<BarFill>>) {
    for (f, mut n) in &mut q {
        n.width = percent(f.0.clamp(0.0, 1.0) * 100.0);
    }
}

pub fn retranslate_tips(tr: Res<Tr>, mut q: Query<(&TipKey, &mut Tooltip)>) {
    if tr.is_changed() {
        for (k, mut t) in &mut q {
            t.0 = tr.t(&k.0);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Tooltip
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Component)]
pub struct TooltipNode;

pub fn spawn_tooltip(mut kit: Kit) {
    let t = kit.plate(None, Look::Tip, cut::CHIP, Node { position_type: PositionType::Absolute, padding: UiRect::axes(px(8), px(5)), max_width: px(320), ..default() });
    let ink = kit.theme.ink;
    kit.commands.entity(t).insert((GlobalZIndex(9_000), Visibility::Hidden, TooltipNode));
    let s = kit.commands.spawn((super::text::para("", Style::Small, ink), ChildOf(t))).id();
    kit.commands.entity(t).insert(ControlLabel(s));
}

/// Shows the tooltip of the hovered node after 450 ms, or of the focused node at once (keyboard / pad).
pub fn tooltip(
    p: Res<Pointer>,
    focus: Res<Focus>,
    time: Res<Time<Real>>,
    tips: Query<(&Tooltip, &ComputedNode, &UiGlobalTransform)>,
    mut tip: Query<(&mut Node, &mut Visibility, &ControlLabel), With<TooltipNode>>,
    mut texts: Query<&mut Text>,
) {
    let _cost = super::Cost::start();
    let Ok((mut node, mut vis, lab)) = tip.single_mut() else { return };
    let src = if focus.visible { focus.entity } else { p.hovered.filter(|_| time.elapsed_secs_f64() - p.hover_since > 0.45) };
    let Some((t, n, tf)) = src.and_then(|e| tips.get(e).ok()) else {
        if *vis != Visibility::Hidden {
            *vis = Visibility::Hidden;
        }
        return;
    };
    let (min, size) = super::input::rect_of(n, tf);
    node.left = px(min.x);
    node.top = px(min.y + size.y + 6.0);
    if let Ok(mut s) = texts.get_mut(lab.0) {
        if s.0 != t.0 {
            s.0 = t.0.clone();
        }
    }
    if *vis != Visibility::Inherited {
        *vis = Visibility::Inherited;
    }
}

/// Width of the tool tip's text in the game themes. The game's text is a bitmap laid over its node, and a text node that holds
/// it is no layout leaf any more: inside the tip (a box that shrinks to its content) it measured 0 x 0, so the box was only its
/// padding, the dark fill a small square and the text one long line over the controls below. The width is given here, from the
/// game font's own measure, up to the room the box leaves it (the text then wraps inside it).
pub fn tooltip_width(
    theme: Res<Theme>,
    gfx: Option<ResMut<super::gfx::GameGfx>>,
    tip: Query<(&ControlLabel, &Node), With<TooltipNode>>,
    mut texts: Query<(&Text, &mut Node), Without<TooltipNode>>,
) {
    let Some(mut gfx) = gfx else { return };
    let Ok((lab, plate)) = tip.single() else { return };
    let Ok((t, mut n)) = texts.get_mut(lab.0) else { return };
    if theme.game.is_none() || !super::gfx::available() {
        if n.width != Val::Auto {
            n.width = Val::Auto;
        }
        return;
    }
    let Some(w) = gfx.measure(&theme, Style::Small, &t.0) else { return };
    let (Val::Px(max), Val::Px(l), Val::Px(r)) = (plate.max_width, plate.padding.left, plate.padding.right) else { return };
    let want = px(w.ceil().min(max - l - r).max(1.0));
    if n.width != want {
        n.width = want;
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Toast
// ---------------------------------------------------------------------------------------------------------------------

/// Show a short message at the top of the screen for 2.5 s (already localized text).
#[derive(Message, Clone)]
pub struct ToastMsg(pub String);

#[derive(Component)]
pub struct ToastNode {
    until: f64,
}

pub fn toasts(mut kit: Kit, mut msgs: MessageReader<ToastMsg>, time: Res<Time<Real>>, q: Query<(Entity, &ToastNode)>) {
    let now = time.elapsed_secs_f64();
    for (e, t) in &q {
        if now > t.until {
            kit.commands.entity(e).despawn();
        }
    }
    for m in msgs.read() {
        for (e, _) in &q {
            kit.commands.entity(e).despawn();
        }
        let wrap = kit
            .commands
            .spawn((
                Node { position_type: PositionType::Absolute, top: px(64), width: percent(100), justify_content: JustifyContent::Center, ..default() },
                GlobalZIndex(8_000),
                ToastNode { until: now + 2.5 },
            ))
            .id();
        let t = kit.plate(Some(wrap), Look::Toast, cut::BUTTON, Node { padding: UiRect::axes(px(16), px(8)), ..default() });
        let ink = kit.theme.ink;
        kit.text(t, m.0.clone(), Style::Body, ink);
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Hint bar
// ---------------------------------------------------------------------------------------------------------------------

/// One entry of the hint bar: what a key / pad button does on the current screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hint {
    Navigate,
    Confirm,
    Back,
    Interface,
    Move,
    Sprint,
    AntiKb,
    Hotbar(Act, &'static str),
    Pause,
    Seek,
    Retry,
    Step,
    Home,
    Target,
    Timeline,
    Follow,
    FreeCam,
    TopView,
    Seat,
    /// camera tool (free camera): copy the pose, change the FOV
    CamCopy,
    CamFov,
}

impl Hint {
    /// (keyboard glyphs, pad glyphs, i18n key of the action). The keys of rebindable actions are the ones really bound
    /// (the same text the keys screen shows); the fixed ones (Enter, Esc, F7, arrows of the menus) are the localized key caps.
    pub fn glyphs(self, binds: &Bindings, tr: &Tr) -> (Vec<String>, Vec<String>, &'static str) {
        let cap = |id: &str| tr.t(id);
        // key caps are upper case; a key left at its default and having a dedicated short cap word shows that word
        let bound = |a: Act, cap_id: Option<&str>| match (cap_id, binds.get(a) == a.def().default) {
            (Some(id), true) => tr.t(id),
            _ => binds.text(a, tr).to_uppercase(),
        };
        let v = |s: &[&str]| s.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // pad glyphs: key-cap words (the symbols ✚ ⧉ ☰ are in neither the kit's font nor the game's FDT fonts: blank squares)
        let dpad = cap("ui-cap-dpad");
        match self {
            Hint::Navigate => (v(&["\u{2191}\u{2193}\u{2190}\u{2192}"]), vec![dpad], "ui-hint-navigate"),
            Hint::Confirm => (vec![cap("ui-cap-enter")], v(&["A"]), "ui-hint-confirm"),
            Hint::Back => (vec![cap("ui-cap-esc")], v(&["B"]), "ui-hint-back"),
            Hint::Interface => (v(&["F7"]), vec![dpad], "ui-hint-interface"),
            Hint::Move => {
                let moves = [Act::MoveForward, Act::MoveLeft, Act::MoveBack, Act::MoveRight];
                let key = if moves.iter().all(|a| binds.get(*a) == a.def().default) { cap("ui-cap-wasd") } else { binds.text_of(&moves, tr).to_uppercase() };
                (vec![key], v(&["L"]), "ui-hint-move")
            }
            Hint::Sprint => (vec![bound(Act::Slot1, None)], v(&["X"]), "ui-hint-sprint"),
            Hint::AntiKb => (vec![bound(Act::Slot2, None)], v(&["Y"]), "ui-hint-antikb"),
            Hint::Hotbar(slot, label) => (binds.get(slot).map(|_| bound(slot, None)).into_iter().collect(), vec![], label),
            Hint::Pause => (vec![bound(Act::Pause, None)], v(&["VIEW"]), "ui-hint-pause"),
            Hint::Seek => (vec![bound(Act::SeekBack, None), bound(Act::SeekFwd, None)], vec![], "ui-hint-seek"),
            Hint::Retry => (vec![bound(Act::Restart, Some("ui-cap-home"))], v(&["VIEW"]), "ui-hint-retry"),
            Hint::Step => (v(&["\u{2190}", "\u{2192}"]), vec![dpad], "ui-hint-step"),
            Hint::Home => (vec![cap("ui-cap-esc")], v(&["MENU"]), "ui-hint-home"),
            Hint::Target => (vec![bound(Act::TargetNext, None), bound(Act::Focus, None)], v(&["RB", "LB"]), "ui-hint-target"),
            Hint::Timeline => (vec![bound(Act::Timeline, None)], vec![], "ui-hint-timeline"),
            Hint::Follow => (vec![bound(Act::CamPrevSeat, Some("ui-cap-pgup")), bound(Act::CamNextSeat, Some("ui-cap-pgdn"))], vec![], "ui-hint-follow"),
            Hint::FreeCam => (vec![bound(Act::CamFree, None)], vec![], "ui-hint-freecam"),
            Hint::TopView => (vec![bound(Act::CamTop, None)], vec![], "ui-hint-topview"),
            Hint::Seat => (vec![bound(Act::TakeSeat, None)], vec![], "ui-hint-seat"),
            Hint::CamCopy => (vec![bound(Act::CamCopy, None)], vec![], "ui-hint-camcopy"),
            Hint::CamFov => (vec![bound(Act::CamFovDown, None), bound(Act::CamFovUp, None)], vec![], "ui-hint-camfov"),
        }
    }
}

/// The hints of the current screen (set by the screen; the bar redraws when they or the device change).
#[derive(Resource, Default, PartialEq)]
pub struct Hints(pub Vec<Hint>);

#[derive(Component)]
pub struct HintBar;

pub fn spawn_hint_bar(mut commands: Commands, theme: Res<Theme>) {
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: px(0),
            right: px(0),
            bottom: px(0),
            // one line, or more when the keys do not fit the width (the lines wrap, the bar grows upward)
            min_height: px(theme.hint_height),
            padding: UiRect::axes(px(theme.pad), px(theme.gap * 0.25)),
            column_gap: px(theme.gap * 2.0),
            row_gap: px(theme.gap * 0.25),
            flex_wrap: FlexWrap::Wrap,
            align_items: AlignItems::Center,
            border: UiRect::top(px(1)),
            ..default()
        },
        BackgroundColor(theme.bg.with_alpha(0.92)),
        BorderColor::all(theme.rule),
        GlobalZIndex(900),
        UiBlock,
        HintBar,
        crate::ui::fight::hudlayout::Elem::fixed("help"),
    ));
}

pub fn hint_bar(mut kit: Kit, hints: Res<Hints>, binds: Res<Bindings>, focus: Res<Focus>, bar: Query<(Entity, Option<&Children>), With<HintBar>>, mut last: Local<Option<(Vec<(Vec<String>, &'static str)>, String)>>) {
    let _cost = super::Cost::start();
    let Ok((root, children)) = bar.single() else { return };
    // (capture aid: `--ui-pad-hints` shows the pad glyphs without a pad, the script of inputs cannot press a pad)
    let pad = focus.device == Device::Pad || crate::game::args::raw_args().iter().any(|a| a == "--ui-pad-hints");
    // what is shown now (the bound keys follow the keys screen, the key caps the language), redrawn when it changes
    let shown: Vec<(Vec<String>, &'static str)> = hints
        .0
        .iter()
        .map(|h| {
            let (k, p, action) = h.glyphs(&binds, &kit.tr);
            (if pad { p } else { k }, action)
        })
        .collect();
    let key = (shown.clone(), kit.tr.lang.clone());
    if last.as_ref() == Some(&key) {
        return;
    }
    *last = Some(key);
    if let Some(ch) = children {
        for c in ch.iter() {
            kit.commands.entity(c).despawn();
        }
    }
    let dpad = kit.tr.t("ui-cap-dpad");
    for (gl, action) in shown {
        if gl.is_empty() {
            continue;
        }
        let item = kit.node(root, Node { column_gap: px(4), align_items: AlignItems::Center, ..default() });
        for g in &gl {
            // the strike theme keeps the symbols (its font has them); the game theme's fonts do not
            let g = if kit.theme.game.is_none() {
                match g.as_str() {
                    "VIEW" => "\u{29C9}",
                    "MENU" => "\u{2630}",
                    o if o == dpad => "\u{271A}",
                    o => o,
                }
            } else {
                g.as_str()
            };
            kit.glyph(item, g);
        }
        let ink = kit.theme.ink_2;
        let l = kit.label(item, action, false, Style::Small, ink);
        kit.commands.entity(l).insert(Node { margin: UiRect::left(px(3)), ..default() });
    }
}

/// "Snap" of a token or action when it changes (scale 1.18 -> 1 in 0.18 s, mockup "jetons qui claquent").
#[derive(Component)]
pub struct Snap {
    pub t: f32,
}

pub fn snaps(mut commands: Commands, time: Res<Time<Real>>, mut q: Query<(Entity, &mut Snap, &mut UiTransform)>) {
    for (e, mut s, mut tf) in &mut q {
        s.t += time.delta_secs();
        let k = (s.t / 0.18).min(1.0);
        let scale = 1.0 + 0.18 * (1.0 - k) * (1.0 - k);
        tf.scale = Vec2::splat(scale);
        if k >= 1.0 {
            tf.scale = Vec2::ONE;
            commands.entity(e).remove::<Snap>();
        }
    }
}
