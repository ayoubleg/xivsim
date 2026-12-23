use super::*;
use crate::ui::settings::{Dirty, UiSettings};
use crate::ui::{
    fight::pause::PauseMenu,
    kit::{text::LANGS, Tr},
};
use bevy::prelude::{Res, ResMut, Resource, Time};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Preferences {
    scale: u16,
    pub(super) opacity: u8,
    language: u8,
    pub hide_with_hud: bool,
    pub close_on_escape: bool,
    pub lock: bool,
    pub shortcut: bool,
    pub pos: Option<[f32; 2]>,
    pub size: [f32; 2],
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            scale: 100,
            opacity: 93,
            language: 0,
            hide_with_hud: true,
            close_on_escape: true,
            lock: false,
            shortcut: false,
            pos: None,
            size: [1486., 1120.],
        }
    }
}

#[derive(Resource, Default)]
pub struct Editor {
    open: bool,
    query: String,
    draft: Preferences,
    tab: usize,
    collapsed: bool,
    from_pause: bool,
}

pub use xivsim_plugin_api::preferences::{chrome,request,Chrome,WindowStyle};

pub fn current(ctx: &Context) -> Preferences {
    ctx.data(|d| d.get_temp::<Preferences>(Id::new("plugin-preferences")))
        .unwrap_or_default()
}

impl Preferences {
    // Persisted values 0, 1 and 2 mean game language, English and French.
    pub(super) fn lang<'a>(&self, tr: &'a Tr) -> &'a str {
        match self.language {
            0 => &tr.lang,
            id => LANGS.get(usize::from(id - 1)).copied().unwrap_or(&tr.lang),
        }
    }
}

pub(super) fn label(tr: &Tr, lang: &str, key: &str) -> String {
    tr.loc.render(lang, &xivsim_sim_core::Text::key(key))
}

pub fn sync(
    mut contexts: Query<&mut EguiContext, With<PrimaryEguiContext>>,
    settings: Option<Res<UiSettings>>,
    tr: Res<Tr>,
) {
    let (Ok(mut bevy), Some(settings)) = (contexts.single_mut(), settings) else {
        return;
    };
    let ctx = bevy.get_mut();
    let config = &settings.plugin_windows;
    let lang = config.lang(&tr);
    if chrome(ctx).lang != lang {
        let labels = Arc::new(Chrome {
            lang: lang.to_owned(),
            title: label(&tr, lang, "ui-plugins-title"),
            close: label(&tr, lang, "ui-close"),
            collapse: label(&tr, lang, "ui-plugins-collapse"),
        });
        ctx.data_mut(|d| d.insert_temp(Id::new("plugin-chrome"), labels));
    }
    let zoom = f32::from(config.scale.clamp(60, 180)) / 100.;
    if (ctx.zoom_factor() - zoom).abs() > 0.001 {
        ctx.set_zoom_factor(zoom);
    }
    ctx.data_mut(|d| {
        d.insert_temp(Id::new("plugin-preferences"),config.clone());
        d.insert_temp(Id::new("plugin-style"),WindowStyle{
            opacity:config.opacity,close_on_escape:config.close_on_escape,lock:config.lock,
        });
    });
}

pub fn editor(
    mut contexts: Query<&mut EguiContext, With<PrimaryEguiContext>>,
    settings: Option<ResMut<UiSettings>>,
    dirty: Option<ResMut<Dirty>>,
    time: Res<Time>,
    mut editor: ResMut<Editor>,
    tr: Res<Tr>,
    mut pause: Option<ResMut<PauseMenu>>,
    hidden: Option<Res<crate::ui::fight::HudHidden>>,
) {
    let (Ok(mut bevy), Some(mut settings)) = (contexts.single_mut(), settings) else {
        return;
    };
    let state = &mut *editor;
    let from_pause = pause.as_deref().is_some_and(|p| p.open && p.plugins);
    let requested = from_pause && !state.from_pause;
    if state.from_pause && !from_pause {
        state.open = false;
    }
    state.from_pause = from_pause;
    if !from_pause && settings.plugin_windows.hide_with_hud && hidden.is_some_and(|h| h.0) {
        return;
    }
    let ctx = bevy.get_mut();
    let mut show = ctx
        .data_mut(|d| d.remove_temp::<bool>(Id::new("preferences-open")))
        .unwrap_or(false)
        || requested;
    if settings.plugin_windows.shortcut {
        let anchor = ctx.content_rect().right_top() + vec2(-44., 16.);
        Area::new(Id::new("settings-icon"))
            .order(Order::Background)
            .fixed_pos(anchor)
            .movable(false)
            .show(ctx, |ui| {
                if icon_button(ui, Glyph::Menu, &chrome(ctx).title).clicked() {
                    show = true;
                }
            });
    }
    if show {
        if !state.open {
            state.draft = settings.plugin_windows.clone();
            state.query.clear();
        }
        state.open = true;
        state.collapsed = false;
        ctx.move_to_top(LayerId::new(Order::Middle, Id::new("plugin-config")));
    }
    if !state.open {
        return;
    }
    let cfg = &mut state.draft;
    let lang = cfg.lang(&tr);
    let l = |key: &str| label(&tr, lang, key);
    let mut save = false;
    let mut discard = false;
    let title = l("ui-plugins-title");
    let (mut pos, mut size) = (cfg.pos, cfg.size);
    let action = window(
        ctx,
        WindowSpec {
            id: "plugin-config",
            title: &title,
            menu: true,
            collapsed: state.collapsed,
        },
        &mut pos,
        &mut size,
        |ui| {
            ui.add_sized(
                [ui.available_width(), ROW],
                TextEdit::singleline(&mut state.query)
                    .hint_text(l("ui-plugins-search"))
                    .margin(Margin::symmetric(4, 4)),
            );
            ui.add_space(4.);
            let search = state.query.trim().to_lowercase();
            let all = !search.is_empty();
            let white = Color32::WHITE;
            if all {
                tabs(ui, &mut 0, &[(&l("ui-plugins-results"), white)], RED);
            } else {
                tabs(
                    ui,
                    &mut state.tab,
                    &[
                        (&l("ui-plugins-general"), white),
                        (&l("ui-plugins-appearance"), white),
                        (&l("ui-plugins-about"), white),
                    ],
                    RED,
                );
            }
            let matches = |v: &str| !all || v.to_lowercase().contains(&search);
            let area = ui.available_rect_before_wrap();
            let split = area.bottom() - 62.;
            let mut body = child(
                ui,
                Rect::from_min_max(area.min, pos2(area.right(), split)),
                "preferences",
            );
            ScrollArea::vertical()
                .id_salt((state.tab, all))
                .auto_shrink(false)
                .show(&mut body, |ui| {
                    let mut found = false;
                    let mut toggle = |ui: &mut Ui, name: &str, desc: &str, field: &mut bool| {
                        if matches(name) || matches(desc) {
                            found = true;
                            check(ui, name, field);
                            ui.colored_label(GREY, desc);
                            ui.add_space(10.);
                        }
                    };
                    let mut other = false;
                    if state.tab == 0 || all {
                        let name = l("ui-set-lang");
                        if matches(&name) {
                            other = true;
                            ui.label(name);
                            let labels = [
                                l("ui-plugins-game-language"),
                                l("ui-lang-en"),
                                l("ui-lang-fr"),
                                l("ui-lang-de"),
                                l("ui-lang-ja"),
                            ];
                            if let Some(i) = combo(
                                ui,
                                "language",
                                (ui.available_width() * 0.65).max(162.),
                                labels.get(usize::from(cfg.language)).unwrap_or(&labels[0]),
                                &labels,
                            ) {
                                cfg.language = i as u8;
                            }
                            ui.colored_label(GREY, l("ui-plugins-language-help"));
                            ui.add_space(15.);
                        }
                        toggle(
                            ui,
                            &l("ui-plugins-escape"),
                            &l("ui-plugins-escape-help"),
                            &mut cfg.close_on_escape,
                        );
                        toggle(
                            ui,
                            &l("ui-plugins-hud"),
                            &l("ui-plugins-hud-help"),
                            &mut cfg.hide_with_hud,
                        );
                        toggle(
                            ui,
                            &l("ui-plugins-shortcut"),
                            &l("ui-plugins-shortcut-help"),
                            &mut cfg.shortcut,
                        );
                    }
                    if state.tab == 1 || all {
                        let scale = l("ui-plugins-scale");
                        let opacity = l("ui-plugins-opacity");
                        ui.spacing_mut().slider_width = (ui.available_width() * 0.45).max(110.);
                        if matches(&scale) {
                            other = true;
                            ui.label(scale);
                            ui.add(Slider::new(&mut cfg.scale, 60..=180).suffix(" %"));
                            ui.add_space(16.);
                        }
                        if matches(&opacity) {
                            other = true;
                            ui.label(opacity);
                            ui.add(Slider::new(&mut cfg.opacity, 30..=100).suffix(" %"));
                            ui.add_space(16.);
                        }
                        toggle(ui, &l("ui-plugins-lock"), &l("ui-plugins-lock-help"), &mut cfg.lock);
                    }
                    if state.tab == 2 && !all {
                        ui.label("xivsim");
                        ui.label(format!("F5  ·  {}", l("ui-plugins-list")));
                        if ui.button(l("ui-plugins-reset")).clicked() {
                            *cfg = Preferences::default();
                        }
                    }
                    if all && !found && !other {
                        ui.colored_label(GREY, l("ui-plugins-empty"));
                    }
                });
            let mut footer = child(ui, Rect::from_min_max(pos2(area.left(), split + 5.), area.max), "save");
            footer.with_layout(Layout::right_to_left(Align::Center), |ui| {
                footer_buttons(ui, &l("ui-plugins-save"), &l("ui-close"), &mut save, &mut discard);
            });
        },
    );
    if action.moved {
        cfg.pos = pos;
        cfg.size = size;
    }
    if action.collapse {
        state.collapsed = !state.collapsed;
    }
    if action.menu {
        state.tab = 1;
        state.query.clear();
    }
    if save {
        settings.plugin_windows = cfg.clone();
        if let Some(mut d) = dirty {
            d.mark(time.elapsed_secs_f64());
        }
    }
    if save || discard || action.close {
        state.open = false;
        if state.from_pause {
            if let Some(ref mut p) = pause {
                p.plugins = false;
            }
            state.from_pause = false;
        }
    }
}

fn footer_buttons(ui: &mut Ui, label: &str, close: &str, save: &mut bool, discard: &mut bool) {
    ui.add_space(28.);
    let width = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font(), Color32::WHITE)
        .size()
        .x
        + 62.;
    for (w, icon) in [(width.max(104.), Glyph::Save), (56., Glyph::Close)] {
        let (r, x) = ui.allocate_exact_size(vec2(w, 50.), Sense::click());
        ui.painter()
            .rect_filled(r, 24., if x.hovered() { RED } else { Color32::from_gray(87) });
        paint_glyph(ui.painter(), r.left_center() + vec2(27., 0.), icon, Color32::WHITE);
        if w > 60. {
            ui.painter().text(
                r.left_center() + vec2(46., 0.),
                Align2::LEFT_CENTER,
                label,
                font(),
                Color32::WHITE,
            );
            *save = x.clicked();
        } else {
            *discard = x.on_hover_text(close).clicked();
        }
    }
}
