//! F5 lists the plugins that actually registered a window in this client.
use super::*;
use crate::{
    game::Shown,
    ui::{
        fight::HudHidden,
        kit::{input::KeyCapture, Tr},
    },
};
use bevy::prelude::{Res, Resource, Update};

#[derive(Resource, Default)]
struct Launcher {
    entries: Vec<(&'static str, &'static str)>,
    open: bool,
    focus: bool,
    position: Option<[f32; 2]>,
    size: [f32; 2],
}

pub(super) fn install(app: &mut App) {
    app.insert_resource(Launcher {
        size: [440., 220.],
        ..Default::default()
    })
    .add_systems(Update, toggle)
    .add_systems(
        EguiPrimaryContextPass,
        draw.after(preferences::sync).before(preferences::editor),
    );
}

pub(crate) fn register(app: &mut App, id: &'static str, name: &'static str) {
    app.world_mut().resource_mut::<Launcher>().entries.push((id, name));
}

fn toggle(
    keys: Res<ButtonInput<KeyCode>>,
    shown: Option<Res<Shown>>,
    capture: Option<Res<KeyCapture>>,
    mut list: ResMut<Launcher>,
) {
    if !shown.is_some_and(|s| s.view.is_some() && !s.loading) {
        if list.open {
            list.open = false;
        }
    } else if keys.just_pressed(KeyCode::F5) && !capture.is_some_and(|c| c.active) {
        list.open = !list.open;
        list.focus = list.open;
    }
}

pub(crate) fn requested(ctx: &Context, id: &'static str) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(Id::new(("plugin-open", id))))
        .unwrap_or_default()
}

fn draw(
    mut contexts: Query<&mut EguiContext, With<PrimaryEguiContext>>,
    mut launcher: ResMut<Launcher>,
    tr: Res<Tr>,
    hidden: Option<Res<HudHidden>>,
) {
    if !launcher.open {
        return;
    }
    let Ok(mut context) = contexts.single_mut() else {
        return;
    };
    let ctx = context.get_mut();
    let prefs = preferences::current(ctx);
    if prefs.hide_with_hud && hidden.is_some_and(|h| h.0) {
        return;
    }
    let l = |key: &str| preferences::label(&tr, prefs.lang(&tr), key);
    let list = &mut *launcher;
    let id = "plugin-launcher";
    if std::mem::take(&mut list.focus) {
        ctx.move_to_top(LayerId::new(Order::Middle, Id::new(id)));
    }
    let mut selected = None;
    let mut settings = false;
    let action = window(
        ctx,
        WindowSpec {
            id,
            title: &l("ui-plugins-list"),
            menu: false,
            collapsed: false,
        },
        &mut list.position,
        &mut list.size,
        |ui| {
            ScrollArea::vertical().show(ui, |ui| {
                if list.entries.is_empty() {
                    ui.colored_label(GREY, l("ui-plugins-none"));
                    ui.add_space(6.);
                }
                for &(plugin, name) in &list.entries {
                    if ui.add_sized([ui.available_width(), ROW], Button::new(name)).clicked() {
                        selected = Some(plugin);
                    }
                }
                ui.separator();
                settings = ui
                    .add_sized([ui.available_width(), ROW], Button::new(l("ui-plugins-title")))
                    .clicked();
            });
        },
    );
    if let Some(plugin) = selected {
        ctx.data_mut(|d| d.insert_temp(Id::new(("plugin-open", plugin)), true));
        ctx.move_to_top(LayerId::new(Order::Middle, Id::new(plugin)));
    }
    if settings {
        preferences::request(ctx);
    }
    if action.close || selected.is_some() || settings {
        list.open = false;
    }
}
