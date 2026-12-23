//! `xivsim --ui-gallery`: every component of the kit in every state, on the Signal background, to compare with the
//! mockup (docs/ui-mockup/shots). Options: `--size WxH`, `--lang en|fr|de|ja`, `--screenshot <file.png>` (taken after
//! `--shot-at <s>`, default 2 s), `--exit-after <s>`, `--gallery-modal` (opens the modal). Web: `?ui-gallery&lang=fr`.

use bevy::prelude::*;
use bevy::window::{PresentMode, WindowResolution};

use super::kit::input::{Disabled, PinnedState};
use super::kit::widgets::{cut, Selected};
use super::kit::{self, Activate, Focus, Focusable, Hint, Hints, Interact, Kit, Look, NavMsg, Style, ToastMsg, Tooltip};

pub fn requested() -> bool {
    crate::game::args::raw_args().iter().any(|a| a == "--ui-gallery")
}

#[derive(Resource, Clone)]
struct GalleryOpts {
    shot: Option<String>,
    shot_at: f64,
    exit_after: Option<f64>,
    modal: bool,
}

pub fn run() {
    let args = crate::game::args::raw_args();
    let get = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let (w, h) = get("--size").and_then(|s| s.split_once('x').map(|(a, b)| (a.parse().unwrap_or(1440), b.parse().unwrap_or(900)))).unwrap_or((1440, 900));
    let lang = get("--lang").unwrap_or_else(|| "en".into());
    // `--ui-theme <id>` picks the theme (default: the first of `kit::theme::THEMES`)
    let theme = kit::Theme::by_id(&get("--ui-theme").unwrap_or_default());
    theme.activate();
    let opts = GalleryOpts {
        shot: get("--screenshot"),
        shot_at: get("--shot-at").and_then(|s| s.parse().ok()).unwrap_or(2.0),
        exit_after: get("--exit-after").and_then(|s| s.parse().ok()),
        modal: args.iter().any(|a| a == "--gallery-modal"),
    };
    App::new()
        .add_plugins(crate::default_plugins().set(WindowPlugin {
            primary_window: Some(crate::game::args::window(Window {
                title: "xivsim - ui gallery".into(),
                present_mode: PresentMode::AutoNoVsync,
                resolution: WindowResolution::new(w, h).with_scale_factor_override(1.0),
                canvas: Some("#xivsim".into()),
                fit_canvas_to_parent: true,
                ..default()
            })),
            ..default()
        }))
        .add_plugins(kit::KitPlugin { lang })
        .insert_resource(ClearColor(theme.bg))
        .insert_resource(theme)
        .insert_resource(opts)
        .init_resource::<super::keys::Bindings>()
        .add_systems(Startup, (crate::game::fonts::setup, setup, build).chain())
        .add_systems(Update, (react, shot, cycle_theme))
        .run();
}

/// F8 switches to the next theme (a hot switch, like the settings selector does in the app).
fn cycle_theme(keys: Res<ButtonInput<KeyCode>>, mut theme: ResMut<kit::Theme>) {
    if keys.just_pressed(KeyCode::F8) {
        let i = kit::theme::THEMES.iter().position(|t| *t == theme.id).unwrap_or(0);
        *theme = kit::Theme::by_id(kit::theme::THEMES[(i + 1) % kit::theme::THEMES.len()]);
    }
}

#[derive(Component)]
struct FocusMe;

/// The text field that has the focus at start (its caret and the others' hint show side by side).
#[derive(Component)]
struct FocusField;

#[derive(Component)]
struct OpenModal;

#[derive(Component)]
struct ToastButton;

#[derive(Component)]
struct ModalClose;

/// A heading + row of samples.
fn section(kit: &mut Kit, parent: Entity, key: &str) -> Entity {
    let s = kit.node(parent, Node { flex_direction: FlexDirection::Column, row_gap: px(6), ..default() });
    let ink = kit.theme.time;
    kit.label(s, key, true, Style::Label, ink);
    kit.node(s, Node { flex_direction: FlexDirection::Row, column_gap: px(12), row_gap: px(8), align_items: AlignItems::Center, flex_wrap: FlexWrap::Wrap, ..default() })
}

/// A sample with a caption under it.
fn sample(kit: &mut Kit, parent: Entity, caption: &str) -> Entity {
    let c = kit.node(parent, Node { flex_direction: FlexDirection::Column, row_gap: px(4), align_items: AlignItems::FlexStart, ..default() });
    let s = kit.node(c, Node { ..default() });
    let ink = kit.theme.ink_3;
    kit.label(c, caption, false, Style::Small, ink);
    s
}

fn pin(kit: &mut Kit, e: Entity, i: Interact) {
    kit.commands.entity(e).insert((i, PinnedState));
}

fn setup(mut commands: Commands, mut hints: ResMut<Hints>) {
    commands.spawn(Camera2d);
    hints.0 = vec![Hint::Navigate, Hint::Confirm, Hint::Back];
}

fn build(mut kit: Kit, mut focus: ResMut<Focus>, opts: Res<GalleryOpts>) {
    let t = kit.theme.clone();
    // page: grid background (two faint tiled line gradients would need an image; the radial glow is native)
    let page = kit
        .commands
        .spawn((
            Node { width: percent(100), height: percent(100), flex_direction: FlexDirection::Column, padding: UiRect::new(px(40), px(40), px(28), px(40)), row_gap: px(16), ..default() },
            BackgroundGradient(vec![Gradient::Radial(RadialGradient::new(
                UiPosition::TOP,
                RadialGradientShape::FarthestCorner,
                vec![ColorStop::percent(t.bg_glow, 0.0), ColorStop::percent(Color::NONE, 60.0)],
            ))]),
        ))
        .id();
    let head = kit.node(page, Node { flex_direction: FlexDirection::Column, row_gap: px(2), ..default() });
    kit.label(head, "ui-gal-kicker", true, Style::Label, t.time);
    kit.label(head, "ui-gal-title", true, Style::H1, t.ink);
    kit.label(head, "ui-gal-intro", false, Style::Body, t.ink_2);

    let cols = kit.node(page, Node { flex_direction: FlexDirection::Row, column_gap: px(28), ..default() });
    let left = kit.node(cols, Node { flex_direction: FlexDirection::Column, row_gap: px(16), flex_basis: percent(50), ..default() });
    let right = kit.node(cols, Node { flex_direction: FlexDirection::Column, row_gap: px(16), flex_basis: percent(50), ..default() });

    // buttons
    let s = section(&mut kit, left, "ui-gal-buttons");
    let st = [
        ("ui-gal-normal", Interact::default(), false, false),
        ("ui-gal-hover", Interact { hover: true, ..default() }, false, false),
        ("ui-gal-pressed", Interact { down: true, hover: true, ..default() }, false, false),
        ("ui-gal-selected", Interact::default(), true, false),
        ("ui-gal-disabled", Interact::default(), false, true),
    ];
    for (cap, i, sel, dis) in st {
        let c = sample(&mut kit, s, cap);
        let b = kit.button(c, "ui-gal-button", false);
        pin(&mut kit, b, i);
        if sel {
            kit.commands.entity(b).insert(Selected(true));
        }
        if dis {
            kit.commands.entity(b).insert(Disabled);
        }
    }
    let c = sample(&mut kit, s, "ui-gal-primary");
    let b = kit.button(c, "ui-gal-start", true);
    pin(&mut kit, b, Interact::default());
    let c = sample(&mut kit, s, "ui-gal-primary-hover");
    let b = kit.button(c, "ui-gal-start", true);
    pin(&mut kit, b, Interact { hover: true, ..default() });
    let c = sample(&mut kit, s, "ui-gal-focused");
    let b = kit.button(c, "ui-gal-open-modal", false);
    kit.commands.entity(b).insert((FocusMe, OpenModal, Tooltip(kit.tr.t("ui-gal-tooltip-text"))));
    let c = sample(&mut kit, s, "ui-gal-live");
    let b = kit.button(c, "ui-gal-toast", false);
    kit.commands.entity(b).insert(ToastButton);

    // tabs
    let s = section(&mut kit, left, "ui-gal-tabs");
    let tabs = kit.node(s, Node { column_gap: px(2), border: UiRect::bottom(px(1)), ..default() });
    kit.commands.entity(tabs).insert(BorderColor::all(t.rule));
    kit.tab(tabs, "ui-tab-fights", false);
    let on = kit.tab(tabs, "ui-tab-practice", true);
    let _ = on;
    let hv = kit.tab(tabs, "ui-tab-settings", false);
    pin(&mut kit, hv, Interact { hover: true, ..default() });
    // text fields: empty and focused (caret), empty (hint), filled
    let s = section(&mut kit, left, "ui-home-mp-nick-hint");
    let empty = kit.field(s, "ui-home-mp-nick-hint", "", 20, kit::field::accept_nick, false, 200.0, 0);
    kit.commands.entity(empty).insert(FocusField);
    kit.field(s, "ui-home-mp-nick-hint", "", 20, kit::field::accept_nick, false, 200.0, 0);
    kit.field(s, "ui-home-mp-nick-hint", "Waju", 20, kit::field::accept_nick, false, 200.0, 0);

    // list rows with role chips
    let s = section(&mut kit, left, "ui-gal-rows");
    let (_, body) = kit.panel(Some(s), Some("ui-hud-party"), Look::Hud, Node { width: px(280), ..default() });
    for (i, slot) in [xivsim_sim_core::Slot::T1, xivsim_sim_core::Slot::H1, xivsim_sim_core::Slot::M1, xivsim_sim_core::Slot::R2].into_iter().enumerate() {
        let r = kit.row(body, 0);
        let fill = t.role(slot);
        let _ = fill;
        kit.chip(r, &slot.key().to_uppercase(), kit::plate::role_look(slot));
        let name = if i == 2 { "ui-gal-you" } else { "ui-gal-bot" };
        kit.label(r, name, false, Style::Body, t.ink);
        if i == 1 {
            pin(&mut kit, r, Interact { hover: true, ..default() });
        }
    }

    // bars
    let s = section(&mut kit, left, "ui-gal-bars");
    let col = kit.node(s, Node { flex_direction: FlexDirection::Column, row_gap: px(8), width: px(360), ..default() });
    for f in [0.35f32, 0.8] {
        let r = kit.node(col, Node { column_gap: px(8), align_items: AlignItems::Center, ..default() });
        let (_, fill) = kit.bar(r, true, 6.0);
        kit.commands.entity(fill).insert(kit::widgets::BarFill(f));
        kit.text(r, format!("{:.1}", f * 6.0), Style::Num, t.time);
    }
    let r = kit.node(col, Node { column_gap: px(8), align_items: AlignItems::Center, ..default() });
    let (_, fill) = kit.bar(r, false, 4.0);
    kit.commands.entity(fill).insert(kit::widgets::BarFill(0.55));

    // panels
    let s = section(&mut kit, right, "ui-gal-panels");
    let (_, body) = kit.panel(Some(s), Some("ui-gal-panel"), Look::Panel, Node { width: px(300), ..default() });
    kit.label(body, "ui-gal-panel-text", false, Style::Body, t.ink_2);
    let (_, body) = kit.panel(Some(s), Some("ui-gal-hud"), Look::Hud, Node { width: px(220), ..default() });
    kit.label(body, "ui-gal-hud-text", false, Style::Small, t.ink_2);

    // tokens
    let s = section(&mut kit, right, "ui-gal-tokens");
    for (cap, look, txt) in [
        ("ui-gal-token-die", Look::TokenDie, "\u{2684} 3 / 10"),
        ("ui-gal-token-fixed", Look::TokenFixed, "10 / 10"),
        ("ui-gal-token-kept", Look::TokenKept, "\u{21BA} 3"),
        ("ui-gal-hover", Look::TokenDie, "\u{2684} ?"),
    ] {
        let c = sample(&mut kit, s, cap);
        let tk = kit.token(c, look, txt, 0);
        if cap == "ui-gal-hover" {
            pin(&mut kit, tk, Interact { hover: true, ..default() });
        }
    }

    // actions
    let s = section(&mut kit, right, "ui-gal-actions");
    for (cap, i, cooling, txt) in [
        ("ui-gal-ready", Interact::default(), false, "SPR"),
        ("ui-gal-hover", Interact { hover: true, ..default() }, false, "ARM"),
        ("ui-gal-cooling", Interact::default(), true, "42"),
    ] {
        let c = sample(&mut kit, s, cap);
        let (a, _) = kit.action(c, txt);
        pin(&mut kit, a, i);
        if cooling {
            kit.commands.entity(a).insert(Selected(true));
        }
    }

    // chips and glyphs
    let s = section(&mut kit, right, "ui-gal-chips");
    for slot in xivsim_sim_core::Slot::ALL {
        kit.chip(s, &slot.key().to_uppercase(), kit::plate::role_look(slot));
    }
    for g in ["ENTER", "ESC", "TAB", "1", "2", "A", "B", "X", "Y", "LT", "RT"] {
        kit.glyph(s, g);
    }

    // selector
    let s = section(&mut kit, right, "ui-gal-selector");
    let (sel, _) = kit.selector(s, "LPDU", 0, 150.0);
    // a long list (the list scrolls with the wheel and stays inside the window)
    kit.commands.entity(sel).insert(kit::Choices { items: (1..=40).map(|i| format!("LPDU {i}")).collect(), current: 0 });

    // modal look, inline
    let s = section(&mut kit, right, "ui-gal-tooltip");
    let tip = kit.plate(Some(s), Look::Tip, cut::CHIP, Node { padding: UiRect::axes(px(8), px(5)), ..default() });
    kit.label(tip, "ui-gal-tooltip-text", false, Style::Small, t.ink);
    let toast = kit.plate(Some(s), Look::Toast, cut::BUTTON, Node { padding: UiRect::axes(px(16), px(8)), ..default() });
    kit.label(toast, "ui-gal-toast-text", false, Style::Body, t.ink);
    let band = kit.plate(Some(s), Look::FailBand, cut::BUTTON, Node { padding: UiRect::axes(px(12), px(6)), ..default() });
    kit.label(band, "ui-debrief-fail", true, Style::Button, t.ink);
    let band = kit.plate(Some(s), Look::OkBand, cut::BUTTON, Node { padding: UiRect::axes(px(12), px(6)), ..default() });
    kit.label(band, "ui-debrief-clean", true, Style::Button, t.on_accent);

    focus.visible = true;
    focus.device = kit::input::Device::Keyboard;
    let _ = toast;
    if opts.modal {
        open_modal(&mut kit);
    }
}

fn open_modal(kit: &mut Kit) {
    let (root, body) = kit.modal("ui-gal-modal-title", 1);
    let ink = kit.theme.ink_2;
    kit.label(body, "ui-gal-modal-text", false, Style::Body, ink);
    let row = kit.node(body, Node { column_gap: px(10), justify_content: JustifyContent::FlexEnd, ..default() });
    let b = kit.button_ex(row, Some("ui-close"), None, false, 1);
    kit.commands.entity(b).insert(ModalClose);
    let ok = kit.button_ex(row, Some("ui-ok"), None, true, 1);
    kit.commands.entity(ok).insert(ModalClose);
    kit.commands.entity(root).insert(GalleryModal);
}

#[derive(Component)]
struct GalleryModal;

#[allow(clippy::too_many_arguments)]
fn react(
    mut kit: Kit,
    mut acts: MessageReader<Activate>,
    mut nav: MessageReader<NavMsg>,
    q: Query<(Has<OpenModal>, Has<ToastButton>, Has<ModalClose>)>,
    modal: Query<Entity, With<GalleryModal>>,
    focus_me: Query<Entity, With<FocusMe>>,
    focus_field: Query<Entity, With<FocusField>>,
    mut focus: ResMut<Focus>,
    mut toast: MessageWriter<ToastMsg>,
    mut started: Local<bool>,
) {
    if !*started {
        if let Some(e) = focus_field.iter().next().or_else(|| focus_me.single().ok()) {
            focus.request = Some(e);
            *started = true;
        }
    }
    for a in acts.read() {
        let Ok((open, t, close)) = q.get(a.0) else { continue };
        if open {
            open_modal(&mut kit);
        }
        if t {
            toast.write(ToastMsg(kit.tr.t("ui-gal-toast-text")));
        }
        if close {
            for m in &modal {
                kit.commands.entity(m).despawn();
            }
        }
    }
    for n in nav.read() {
        if *n == NavMsg::Back {
            for m in &modal {
                kit.commands.entity(m).despawn();
            }
        }
    }
    let _ = Focusable::default();
}

fn shot(mut opts: ResMut<GalleryOpts>, time: Res<Time<Real>>, mut commands: Commands, mut exit: MessageWriter<AppExit>) {
    let now = time.elapsed_secs_f64();
    if now >= opts.shot_at {
        if let Some(path) = opts.shot.take() {
            info!("XIVSIM_SHOT {path}");
            #[cfg(not(target_arch = "wasm32"))]
            {
                use bevy::render::view::screenshot::{save_to_disk, Screenshot};
                commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
            }
            #[cfg(target_arch = "wasm32")]
            let _ = (&mut commands, path);
        }
    }
    if opts.exit_after.is_some_and(|e| now >= e) {
        exit.write(AppExit::Success);
    }
}
