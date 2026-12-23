//! Immediate-mode plugin windows. They share the game's camera, texture cache,
//! pointer and keyboard and never create native windows of their own.
use crate::game::control::GameCamera;
use bevy::{
    camera::RenderTarget,
    prelude::{App, ButtonInput, Camera, Commands, Entity, IntoScheduleConfigs, KeyCode, PreUpdate, Query, ResMut, With},
    render::{Render, RenderApp, RenderSystems},
};
use bevy_egui::egui::{self, *};
use bevy_egui::{EguiContext, EguiGlobalSettings, EguiPlugin, EguiPreUpdateSet, EguiPrimaryContextPass, PrimaryEguiContext};

pub(crate) mod launcher;
pub(crate) mod preferences;
pub(crate) mod runtime;
mod overlay;
pub use preferences::Preferences;
pub use xivsim_plugin_api::plugin_ui::*;

pub fn install(app: &mut App) {
    if crate::game::args::raw_args().iter().any(|a| a == "--no-ui") {
        return;
    }
    app.add_plugins(EguiPlugin {
        bindless_mode_array_size: None,
        ..Default::default()
    });
    launcher::install(app);
    runtime::install(app);
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render.add_systems(Render, clear_stale_views.in_set(RenderSystems::PrepareViews));
    }
    let mut options = app.world_mut().resource_mut::<EguiGlobalSettings>();
    options.auto_create_primary_context = false;
    options.enable_absorb_bevy_input_system = true;
    app.add_systems(PreUpdate, attach.before(EguiPreUpdateSet::InitContexts))
        .add_systems(PreUpdate, consume_escape.after(EguiPreUpdateSet::ProcessInput))
        .init_resource::<preferences::Editor>()
        .add_systems(EguiPrimaryContextPass, (configure, preferences::sync, preferences::editor).chain());
}

// A camera can survive losing its UI context when the final window pass
// changes. Its render-world link refers to a one-frame view. Discard that
// link before the renderer tries to use last frame's entity for transforms.
fn clear_stale_views(
    mut commands: Commands,
    cameras: Query<(Entity, &bevy_egui::render::EguiCameraView)>,
    views: Query<(), With<bevy_egui::EguiPixelsPerPoint>>,
) {
    for (camera, view) in &cameras {
        if !views.contains(view.0) {
            commands.entity(camera).remove::<bevy_egui::render::EguiCameraView>();
        }
    }
}

// Only cameras with the same render target participate in UI ordering.
// Render after the last window pass, including the upscaler and overlays.
fn attach(
    mut commands: Commands,
    game: Query<(), With<GameCamera>>,
    cameras: Query<(Entity, &Camera, &RenderTarget)>,
    previous: Query<Entity, With<PrimaryEguiContext>>,
) {
    let next = if game.is_empty() {
        None
    } else {
        cameras
            .iter()
            .filter(|(_, c, t)| c.is_active && matches!(t, RenderTarget::Window(_)))
            .max_by_key(|(_, c, _)| c.order)
            .map(|(e, _, _)| e)
    };
    for old in &previous {
        if next != Some(old) {
            commands.entity(old).remove_with_requires::<PrimaryEguiContext>();
        }
    }
    if let Some(e) = next.filter(|e| !previous.contains(*e)) {
        // the home page may drop this camera in the same frame, when its scene changes
        commands.entity(e).try_insert(PrimaryEguiContext);
    }
}

// Input has already reached the editor. Don't also clear the game target or
// open its pause menu when Escape is closing a window.
pub(crate) fn consume_escape(mut contexts: Query<&mut EguiContext, With<PrimaryEguiContext>>, mut keys: ResMut<ButtonInput<KeyCode>>) {
    let Ok(mut bevy) = contexts.single_mut() else { return };
    let ctx = bevy.get_mut();
    let open = ctx
        .data_mut(|d| d.remove_temp::<bool>(Id::new("plugin-escape")))
        .unwrap_or_default();
    if open && keys.just_pressed(KeyCode::Escape) {
        keys.reset(KeyCode::Escape);
    }
}

pub fn configure(mut contexts: Query<&mut EguiContext, With<PrimaryEguiContext>>) {
    let Ok(mut bevy) = contexts.single_mut() else { return };
    let ctx = bevy.get_mut();
    let key = Id::new("plugin-ui-fonts");
    if ctx.data_mut(|d| d.get_temp::<bool>(key).is_some()) {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(key, true));
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "ui".into(),
        FontData::from_static(include_bytes!("../../assets/fonts/Barlow-SemiBold.ttf")).into(),
    );
    fonts.font_data.insert(
        "jp".into(),
        FontData::from_owned(crate::game::fonts::japanese()).into(),
    );
    fonts.font_data.insert(
        "symbols".into(),
        FontData::from_owned(crate::game::fonts::symbols()).into(),
    );
    let family = fonts.families.entry(FontFamily::Proportional).or_default();
    family.insert(0, "ui".into());
    family.extend(["symbols".into(), "jp".into()]);
    ctx.set_fonts(fonts);
    ctx.global_style_mut(|s| {
        s.animation_time = 0.;
        s.override_font_id = Some(font());
        s.spacing.item_spacing = vec2(8., 4.);
        s.spacing.button_padding = vec2(4., 3.);
        s.spacing.interact_size = vec2(24., ROW);
        s.spacing.icon_width = 26.;
        s.spacing.icon_spacing = 4.;
        s.spacing.indent = 30.;
        s.spacing.scroll = egui::style::ScrollStyle::solid();
        s.spacing.scroll.bar_width = 10.;
        s.visuals = Visuals::dark();
        let v = &mut s.visuals;
        v.override_text_color = Some(Color32::WHITE);
        v.window_corner_radius = 4.into();
        v.window_fill = Color32::from_rgba_unmultiplied(15, 15, 15, 238);
        v.window_shadow = egui::epaint::Shadow::NONE;
        v.popup_shadow = egui::epaint::Shadow::NONE;
        v.window_stroke = Stroke::NONE;
        v.panel_fill = v.window_fill;
        v.extreme_bg_color = FIELD;
        v.text_edit_bg_color = Some(FIELD);
        v.selection.bg_fill = RED;
        v.selection.stroke = Stroke::new(1., Color32::WHITE);
        for (w, fill) in [
            (&mut v.widgets.noninteractive, Color32::from_gray(46)),
            (&mut v.widgets.inactive, Color32::from_rgba_unmultiplied(181, 181, 181, 102)),
            (&mut v.widgets.hovered, Color32::from_rgba_unmultiplied(93, 20, 20, 241)),
            (&mut v.widgets.active, RED),
            (&mut v.widgets.open, RED),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::NONE;
            w.fg_stroke = Stroke::new(1., Color32::WHITE);
            w.corner_radius = 4.into();
            w.expansion = 0.;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1., LINE);
    });
}
