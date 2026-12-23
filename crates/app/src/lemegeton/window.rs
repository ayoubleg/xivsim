use super::{config::*, engine::Engine, priority::Party};
use xivsim_plugin_api::{plugin_ui::{self as kit,*}, LocalPartySigns, egui::*};
use std::collections::BTreeSet;

const WHITE: Color32 = Color32::WHITE;
const MUTE: Color32 = Color32::from_gray(160);
const GREEN: Color32 = Color32::from_rgb(39, 238, 32);
const FIGHTS: [(&str, &str); 2] = [
    ("tea", "The Epic of Alexander (Ultimate)"),
    ("dsr", "Dragonsong's Reprise (Ultimate)"),
];
const TABS: [(&str, Color32); 5] = [
    ("Status", WHITE),
    ("Content", WHITE),
    ("Other", WHITE),
    ("Settings", WHITE),
    ("About", WHITE),
];

#[derive(Default)]
pub struct Panel {
    pub open: bool,
    pub adjust: bool,
    expanded: BTreeSet<String>,
    advanced: BTreeSet<String>,
    tab: usize,
    first: bool,
    preset: String,
    save: Option<String>,
    message: String,
    help: bool,
    reset: bool,
    preview: Option<String>,
    pref: bool,
}

fn sub(ui: &mut Ui, depth: f32, show: impl FnOnce(&mut Ui)) {
    let width = ui.available_width();
    let x = (depth * 30.).min((width - 200.).max(0.));
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        ui.add_space(x);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.x = 8.;
            ui.set_width((width - x).max(1.));
            show(ui);
        });
    });
}

fn row(ui: &mut Ui, text: &str, ink: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.), Sense::hover());
    ui.painter().text(r.left_center(), Align2::LEFT_CENTER, text, font(), ink);
}

fn strip(ui: &mut Ui, body: impl FnOnce(&mut Ui), end: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        body(ui);
        ui.with_layout(Layout::right_to_left(Align::Center), end);
    });
}

fn link(ui: &mut Ui, name: &str, color: Color32, url: &str) -> bool {
    ui.add(Button::new(RichText::new(name).color(WHITE)).fill(color)).clicked() && !xivsim_plugin_api::open_external(url)
}

fn flag(ui: &mut Ui, label: &str, value: &mut bool, changed: &mut bool) {
    *changed |= check(ui, label, value).changed();
}

impl Panel {
    pub fn new(args: &[String], catalog: &Catalog) -> Self {
        let module = args
            .windows(2)
            .find(|a| a[0] == "--lemegeton-module")
            .and_then(|a| catalog.find(&a[1]));
        let mut panel = Self {
            open: module.is_some() || args.iter().any(|a| a == "--lemegeton-panel"),
            tab: 1,
            first: module.is_none(),
            ..Default::default()
        };
        panel.expanded.insert("ultimate".into());
        if let Some(m) = module {
            panel.expanded.insert(m.fight.clone());
            panel.expanded.insert(m.id.clone());
            if m.id == "WrothAM" {
                panel.expanded.insert("DoubleDragons".into());
            }
        }
        panel
    }

    pub fn draw(&mut self, ctx: &Context, catalog: &Catalog, cfg: &mut Config, engine: &mut Engine, images: &mut Textures<'_>) -> bool {
        if !self.open {
            self.adjust = false;
            return cfg.shortcut && self.shortcut(ctx, cfg, images);
        }
        if self.first && !engine.fight.is_empty() {
            self.first = false;
            self.expanded.insert(engine.fight.clone());
        }
        let mut edited = false;
        let (mut pos, mut size) = (cfg.pos, cfg.size);
        let spec = WindowSpec {
            id: "lemegeton",
            title: "Lemegeton",
            menu: false,
            collapsed: false,
        };
        let result = kit::window(ctx, spec, &mut pos, &mut size, |ui| {
            tabs(ui, &mut self.tab, &TABS, BERRY);
            let area = ui.available_rect_before_wrap();
            let split = area.bottom() - 36.;
            let mut body = child(ui, Rect::from_min_max(area.min, pos2(area.right(), split - 4.)), "body");
            ScrollArea::vertical().id_salt(("pages",self.tab)).auto_shrink(false).show(&mut body,|ui|{
                if self.help {
                    row(ui,"Troubleshooting",GOLD);
                    ui.label("Enable Ultimate Raids, the encounter and the individual module. Check the quick toggles in Settings. Soft markers and the dragon indicator require overlays.");
                    ui.label("Click a header to expand it. Right-click a header to enable or disable it. Use the cog to test a module and adjust its timing.");
                    if ui.button("Back").clicked(){self.help=false;}
                    line(ui);
                }
                if !self.message.is_empty() {ui.colored_label(GOLD,&self.message);}
                match self.tab {
                    0=>self.status(ui,cfg,engine),
                    1=>self.content(ui,catalog,cfg,engine,images,&mut edited),
                    2=>self.other(ui,engine),
                    3=>self.settings(ui,catalog,cfg,engine,&mut edited),
                    _=>self.about(ui,catalog),
                }
            });
            let mut footer = child(ui, Rect::from_min_max(pos2(area.left(), split), area.max), "footer");
            line(&mut footer);
            let caption = format!("v{}", catalog.version);
            strip(
                &mut footer,
                |ui| {
                    ui.colored_label(Color32::from_gray(100), caption);
                },
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.;
                    if link(ui, "GitHub", BERRY, "https://github.com/paissaheavyindustries/Lemegeton")
                        || link(ui, "Discord", BERRY, "https://discord.gg/6f9MY55")
                    {
                        self.message = "Unable to open link.".into();
                    }
                    if ui
                        .add(Button::new("Troubleshooting").fill(Color32::from_rgb(166, 65, 66)))
                        .clicked()
                    {
                        self.help = !self.help;
                    }
                },
            );
        });
        if result.close {
            self.open = false;
        }
        if result.moved {
            cfg.pos = pos;
            cfg.size = size;
            edited = true;
        }
        if self.reset {
            engine.reset();
            self.reset = false;
        }
        if let Some(id) = self.preview.take() {
            let allowed = if id == "DoubleDragons" || cfg.soft || cfg.modules[&id].soft {
                cfg.overlays
            } else {
                cfg.automarkers
            };
            if allowed {
                engine.test(&id, cfg);
                self.message.clear();
            } else {
                self.message = "Enable the corresponding quick toggle in Settings before testing.".into();
            }
        }
        if self.pref {
            ctx.data_mut(|d| d.insert_temp(Id::new("preferences-open"), true));
            self.pref = false;
        }
        edited
    }

    fn shortcut(&mut self, ctx: &Context, cfg: &mut Config, images: &mut Textures<'_>) -> bool {
        let limit = ctx.content_rect();
        let size = Vec2::splat(40. * f32::from(cfg.scale.clamp(50, 300)) / 100.).min(limit.size());
        let origin = cfg
            .icon_pos
            .map(Pos2::from)
            .unwrap_or_else(|| pos2(limit.width() * 0.29, 22.))
            .clamp(limit.min, limit.max - size);
        let mut changed = false;
        Area::new(Id::new("lemegeton-icon"))
            .order(Order::Background)
            .movable(false)
            .fixed_pos(origin)
            .constrain(false)
            .show(ctx, |ui| {
                let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
                let alpha = if response.hovered() || response.dragged() { 1. } else { 0.5 };
                if !images.draw(ui, rect, 33237, alpha) {
                    ui.painter().rect_filled(rect, 6., BERRY.gamma_multiply(alpha));
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        "L",
                        FontId::proportional(0.77 * size.y),
                        WHITE.gamma_multiply(alpha),
                    );
                }
                if response.clicked() {
                    self.open = true;
                }
                if response.dragged_by(PointerButton::Secondary) {
                    cfg.icon_pos = Some((origin + response.drag_delta()).clamp(limit.min, limit.max - size).into());
                    changed = true;
                }
                response.on_hover_text("Open Lemegeton\nDrag with the right mouse button to move.");
            });
        changed
    }

    fn branch(
        &mut self,
        ui: &mut Ui,
        key: &str,
        name: &str,
        enabled: &mut bool,
        parent: bool,
        images: &mut Textures<'_>,
        edited: &mut bool,
    ) -> bool {
        let mut open = self.expanded.contains(key);
        let gem = if !*enabled {
            63938
        } else if !parent {
            63939
        } else {
            63937
        };
        let res = header(ui, name, &mut open, Some((gem, images)));
        if res.secondary_clicked() {
            *enabled = !*enabled;
            *edited = true;
            self.reset = true;
        }
        if res.clicked() {
            if open {
                self.expanded.insert(key.into());
            } else {
                self.expanded.remove(key);
            }
        }
        open
    }

    fn content(
        &mut self,
        ui: &mut Ui,
        catalog: &Catalog,
        cfg: &mut Config,
        engine: &mut Engine,
        images: &mut Textures<'_>,
        edited: &mut bool,
    ) {
        if !self.branch(ui, "ultimate", "Ultimate Raids", &mut cfg.enabled, true, images, edited) {
            return;
        }
        sub(ui, 1., |ui| {
            if check(ui, "Enabled", &mut cfg.enabled).changed() {
                *edited = true;
                self.reset = true;
            }
            for (fight, title) in FIGHTS {
                let on = if fight == "dsr" { &mut cfg.dsr } else { &mut cfg.tea };
                if !self.branch(ui, fight, title, on, cfg.enabled, images, edited) {
                    continue;
                }
                sub(ui, 1., |ui| {
                    if check(ui, "Enabled", on).changed() {
                        *edited = true;
                        self.reset = true;
                    }
                    for def in catalog.modules.iter().filter(|m| m.fight == fight) {
                        let Some(m) = cfg.modules.get_mut(&def.id) else { continue };
                        ui.push_id(&def.id, |ui| {
                            if !self.branch(ui, &def.id, &def.name, &mut m.enabled, cfg.enabled && *on, images, edited) {
                                return;
                            }
                            sub(ui, 1., |ui| {
                                strip(
                                    ui,
                                    |ui| {
                                        if check(ui, "Enabled", &mut m.enabled).changed() {
                                            *edited = true;
                                            self.reset = true;
                                        }
                                    },
                                    |ui| {
                                        if icon_button(ui, Glyph::Cog, "Advanced settings").clicked() && !self.advanced.remove(&def.id) {
                                            self.advanced.insert(def.id.clone());
                                        }
                                    },
                                );
                                if cfg.advanced || self.advanced.contains(&def.id) {
                                    self.details(ui, def, m, engine, edited);
                                }
                                if def.id == "DoubleDragons" {
                                    let mut open = !self.expanded.contains("overlay-closed");
                                    if header(ui, "Overlay configuration", &mut open, None).clicked() {
                                        if open {
                                            self.expanded.remove("overlay-closed");
                                        } else {
                                            self.expanded.insert("overlay-closed".into());
                                        }
                                    }
                                    if open {
                                        sub(ui, 1., |ui| {
                                            ui.horizontal(|ui| {
                                                *edited |= ui.color_edit_button_rgba_unmultiplied(&mut cfg.bg).changed();
                                                ui.label("Background color");
                                            });
                                            ui.add_space(16.);
                                            ui.label("Padding");
                                            ui.spacing_mut().slider_width = (ui.available_width() * 0.73).max(84.);
                                            *edited |= ui.add(Slider::new(&mut cfg.padding, 0.0..=20.).integer()).changed();
                                        });
                                    }
                                } else {
                                    let mut update = false;
                                    self.markers(ui, def, m, images, &mut update);
                                    if !def.priority.is_empty() {
                                        self.priority(ui, def, m, &engine.party, images, &mut update);
                                    }
                                    if update {
                                        *edited = true;
                                        self.reset = true;
                                    }
                                }
                            });
                        });
                    }
                });
            }
        });
    }
    fn markers(&mut self, ui: &mut Ui, def: &Module, m: &mut ModuleConfig, images: &mut Textures<'_>, edited: &mut bool) {
        line(ui);
        row(ui, "Marker configuration", WHITE);
        ui.add_space(18.);
        let mut presets = vec!["Manual".to_string()];
        presets.extend(def.presets.keys().chain(m.custom.keys()).cloned());
        let manual = m.preset.is_empty();
        let current = if manual { "Manual" } else { &m.preset };
        let mut selection = None;
        ui.horizontal(|ui| {
            let width = 250.0_f32.min((ui.available_width() - 42.).max(60.));
            if let Some(i) = combo(ui, "presets", width, current, &presets) {
                selection = Some(if i == 0 { String::new() } else { presets[i].clone() });
            }
            if manual {
                if icon_button(ui, Glyph::Save, "Save as preset").clicked() {
                    self.save = Some(def.id.clone());
                    self.preset.clear();
                }
            } else if m.custom.contains_key(&m.preset) && icon_button(ui, Glyph::Delete, "Delete preset").clicked() {
                m.custom.remove(&m.preset);
                selection = Some(String::new());
            }
        });
        if let Some(name) = selection {
            m.select(def, &name);
            *edited = true;
            self.save = None;
        }
        if self.save.as_deref() == Some(&def.id) {
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.preset)
                        .hint_text("Preset name")
                        .desired_width(200.)
                        .char_limit(64),
                );
                let name = self.preset.trim();
                let valid = !name.is_empty() && presets.iter().all(|n| !n.eq_ignore_ascii_case(name));
                if ui.add_enabled(valid, Button::new("Save")).clicked() {
                    m.custom.insert(name.into(), m.signs.clone());
                    m.preset = name.into();
                    self.save = None;
                    *edited = true;
                }
                if ui.button("Cancel").clicked() {
                    self.save = None;
                }
            });
        }
        ui.add_space(28.);
        let manual = m.preset.is_empty();
        let available = ui.available_width();
        let columns = (((available + 12.) / 220.).floor() as usize).max(1);
        let width = (available / columns as f32).min(220.);
        let items = SIGN_ORDER.map(|v| SIGNS[v as usize]);
        for (n, items_row) in def.fields.chunks(columns).enumerate() {
            let (r, _) = ui.allocate_exact_size(vec2(available, 76.), Sense::hover());
            if !ui.is_rect_visible(r) {
                continue;
            }
            for (col, field) in items_row.iter().enumerate() {
                let idx = n * columns + col;
                let origin = r.min + vec2(width * col as f32, 0.);
                let mut cell = child(ui, Rect::from_min_size(origin, vec2(width, 76.)), &field.id);
                let label = cell
                    .painter()
                    .text(origin, Align2::LEFT_TOP, &field.label, font(), if manual { WHITE } else { MUTE });
                if label.width() > width {
                    cell.interact(label.intersect(cell.clip_rect()), cell.id().with("hint"), Sense::hover())
                        .on_hover_text(&field.label);
                }
                let sign = m.signs[idx];
                let icon = LocalPartySigns::icon(match sign {
                    18 => 1,
                    19 => 6,
                    20 => 9,
                    n => n,
                })
                .unwrap_or_default();
                let icon_box = Rect::from_min_size(origin + vec2(0., 26.), Vec2::splat(40.));
                if !images.draw(&cell, icon_box, icon, if manual { 1. } else { 0.8 }) && sign != 0 {
                    fallback_sign(&cell, icon_box, sign);
                }
                cell.add_space(29.);
                cell.horizontal(|ui| {
                    ui.add_space(40.);
                    ui.add_enabled_ui(manual, |ui| {
                        if let Some(index) = combo(ui, "sign", (width - 50.).min(150.), SIGNS[sign as usize], &items) {
                            m.set_sign(idx, SIGN_ORDER[index]);
                            *edited = true;
                        }
                    })
                    .response
                    .on_disabled_hover_text("Select Manual to edit marker assignments.");
                });
            }
        }
    }

    fn priority(&mut self, ui: &mut Ui, def: &Module, m: &mut ModuleConfig, party: &Party, images: &mut Textures<'_>, edited: &mut bool) {
        line(ui);
        row(ui, "Priority configuration", WHITE);
        ui.add_space(18.);
        let labels = [
            "Party list order",
            "Custom party list order",
            "Alphabetical",
            "By trinity",
            "By role",
            "By job",
            "Conga line (west to east)",
            "Conga line (north to south)",
            "By player",
            "Clock positions",
        ];
        let current = PRIORITIES.iter().position(|(key, _)| *key == m.priority).unwrap_or(0);
        if let Some(i) = combo(ui, "priority", 250_f32.min(ui.available_width()), labels[current], &labels) {
            m.priority = PRIORITIES[i].0.into();
            *edited = true;
        }
        ui.add_space(22.);
        if m.priority == "Clockspots" {
            ui.horizontal(|ui| {
                ui.label("Start from");
                if let Some(i) = combo(ui, "direction", 100., DIRECTIONS[m.start], &DIRECTIONS) {
                    m.start = i;
                    *edited = true;
                }
                flag(ui, "Counterclockwise", &mut m.reverse, edited);
            });
            return;
        }
        if matches!(m.priority.as_str(), "Player" | "PartyListCustom") {
            ui.horizontal_wrapped(|ui| {
                for conga in [false, true] {
                    if ui
                        .button(if conga { "Fill from conga line" } else { "Fill from party list" })
                        .clicked()
                    {
                        let mut seats = party.order;
                        if conga {
                            seats.sort_by(|&a, &b| party.pos[a][0].total_cmp(&party.pos[b][0]));
                        }
                        let order = seats
                            .into_iter()
                            .map(|i| {
                                if m.priority == "Player" {
                                    party.names[i].clone()
                                } else {
                                    (party.order.iter().position(|&n| n == i).unwrap_or(i) + 1).to_string()
                                }
                            })
                            .collect();
                        m.orders.insert(m.priority.clone(), order);
                        *edited = true;
                    }
                }
            });
        }
        let mut items = m.order();
        if items.is_empty() {
            if m.priority != "Player" {
                flag(ui, "Reverse order", &mut m.reverse, edited);
            }
            return;
        }
        let span = if m.priority == "Player" { 215. } else { 170. };
        let cols = ((ui.available_width() / span).floor() as usize).max(1);
        let mut change = None;
        for (n, slice) in items.chunks(cols).enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.;
                for (j, key) in slice.iter().enumerate() {
                    let i = n * cols + j;
                    let (r, response) = ui.allocate_exact_size(vec2(span - 10., 50.), Sense::click_and_drag());
                    response.dnd_set_drag_payload((def.id.clone(), i));
                    if let Some(payload) = response.dnd_release_payload::<(String, usize)>() {
                        if payload.0 == def.id && payload.1 < items.len() {
                            change = Some((payload.1, i));
                        }
                    }
                    let p = ui.painter();
                    let bg = if response.contains_pointer() {
                        Color32::from_gray(98)
                    } else {
                        Color32::from_rgba_unmultiplied(150, 150, 150, 79)
                    };
                    p.rect_filled(r, 0., bg);
                    p.text(
                        r.left_center() + vec2(5., 0.),
                        Align2::LEFT_CENTER,
                        (i + 1).to_string(),
                        font(),
                        WHITE,
                    );
                    let icon = match key.as_str() {
                        "Tank" => 62581,
                        "Healer" => 62582,
                        "DPS" => 62583,
                        "Melee" => 62584,
                        "Ranged" => 62586,
                        "Caster" => 62587,
                        _ => JOBS.iter().find(|(k, _)| *k == key).map_or(0, |(_, n)| 62000 + *n),
                    };
                    let at = r.right_center() - vec2(20., 0.);
                    if icon != 0 && !images.draw(ui, Rect::from_center_size(at, Vec2::splat(32.)), icon, 1.) {
                        let color = match icon {
                            62581 => Color32::from_rgb(77, 102, 172),
                            62582 => Color32::from_rgb(79, 142, 65),
                            _ => Color32::from_rgb(149, 71, 68),
                        };
                        p.rect_filled(Rect::from_center_size(at, Vec2::splat(26.)), 3., color);
                        p.text(at, Align2::CENTER_CENTER, key.chars().next().unwrap_or('?'), font(), WHITE);
                    }
                    p.with_clip_rect(ui.clip_rect().intersect(r.shrink2(vec2(22., 0.)))).text(
                        r.right_center() - vec2(if icon != 0 { 40. } else { 24. }, 0.),
                        Align2::RIGHT_CENTER,
                        key,
                        font(),
                        WHITE,
                    );
                    response.on_hover_cursor(CursorIcon::Grab).on_hover_text("Drag to reorder");
                }
            });
        }
        if let Some((from, to)) = change {
            let item = items.remove(from);
            items.insert(to, item);
            m.orders.insert(m.priority.clone(), items);
            *edited = true;
        }
    }

    fn details(&mut self, ui: &mut Ui, def: &Module, m: &mut ModuleConfig, engine: &mut Engine, edited: &mut bool) {
        line(ui);
        if def.id == "DoubleDragons" {
            check(ui, "Move and resize overlay", &mut self.adjust);
        } else {
            let mut changed = false;
            flag(ui, "Self-marking only", &mut m.only_me, &mut changed);
            flag(ui, "Use soft markers", &mut m.soft, &mut changed);
            flag(ui, "Inherit timing settings", &mut m.inherit, &mut changed);
            if !m.inherit {
                timings(ui, &mut m.delays, &mut changed);
            }
            if changed {
                *edited = true;
                self.reset = true;
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Test").clicked() {
                self.preview = Some(def.id.clone());
            }
            if ui.button("Clear").clicked() {
                engine.clear();
            }
            if ui.button("Reset to defaults").clicked() {
                *m = ModuleConfig::new(def);
                *edited = true;
                self.reset = true;
            }
        });
    }
    fn settings(&mut self, ui: &mut Ui, catalog: &Catalog, cfg: &mut Config, engine: &mut Engine, edited: &mut bool) {
        row(ui, "Quick toggles", GOLD);
        let mut changed = false;
        flag(ui, "Enable automarkers", &mut cfg.automarkers, &mut changed);
        flag(ui, "Enable overlays", &mut cfg.overlays, &mut changed);
        flag(ui, "Use soft markers for all automarkers", &mut cfg.soft, &mut changed);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Clear all markers").clicked() {
                engine.clear();
            }
            for (fight, label) in [("dsr", "DSR"), ("tea", "TEA")] {
                if ui.button(format!("Enable all ({label})")).clicked() {
                    cfg.enable_all(catalog, fight, true);
                    changed = true;
                }
                if ui.button(format!("Disable all ({label})")).clicked() {
                    cfg.enable_all(catalog, fight, false);
                    changed = true;
                }
            }
        });
        if changed {
            *edited = true;
            self.reset = true;
            self.message.clear();
        }
        line(ui);
        row(ui, "Interface", GOLD);
        flag(ui, "Show shortcut icon", &mut cfg.shortcut, edited);
        flag(ui, "Show advanced settings", &mut cfg.advanced, edited);
        *edited |= ui
            .add(Slider::new(&mut cfg.scale, 50..=300).suffix(" %").text("Shortcut scale"))
            .changed();
        ui.horizontal_wrapped(|ui| {
            if ui.button("Reset window and shortcut positions").clicked() {
                cfg.icon_pos = None;
                cfg.pos = None;
                cfg.size = Config::default().size;
                *edited = true;
            }
            if ui.button(preferences::chrome(ui.ctx()).title.as_str()).clicked() {
                self.pref = true;
            }
        });
        line(ui);
        row(ui, "Automarker timing", GOLD);
        timings(ui, &mut cfg.delays, edited);
        line(ui);
        row(ui, "Soft markers", GOLD);
        ui.horizontal(|ui| {
            *edited |= ui.color_edit_button_rgba_unmultiplied(&mut cfg.tint).changed();
            ui.label("Marker tint");
        });
        flag(ui, "Bounce", &mut cfg.bounce, edited);
        flag(ui, "Blink", &mut cfg.blink, edited);
        *edited |= ui.add(Slider::new(&mut cfg.marker_scale, 0.1..=5.).text("Marker scale")).changed();
        for (i, key) in ["World X", "World Y", "World Z", "Screen X", "Screen Y"].iter().enumerate() {
            let limit = if i < 3 { 10. } else { 300. };
            *edited |= ui.add(Slider::new(&mut cfg.offset[i], -limit..=limit).text(*key)).changed();
        }
    }

    fn status(&mut self, ui: &mut Ui, cfg: &Config, engine: &Engine) {
        row(ui, "Status", GOLD);
        row(
            ui,
            if cfg.automarkers {
                "Automarkers enabled"
            } else {
                "Automarkers disabled"
            },
            if cfg.automarkers { GREEN } else { MUTE },
        );
        row(
            ui,
            if cfg.overlays { "Overlays enabled" } else { "Overlays disabled" },
            if cfg.overlays { GREEN } else { MUTE },
        );
        let encounter = FIGHTS
            .iter()
            .find(|(k, _)| *k == engine.fight)
            .map_or("Outside a supported duty", |s| s.1);
        row(ui, encounter, if cfg.active(&engine.fight) { GREEN } else { MUTE });
        if !cfg.active(&engine.fight) {
            ui.label("Enable the duty under Content → Ultimate Raids and select its modules.");
        }
        line(ui);
        row(ui, "Party list", GOLD);
        for i in engine.party.order {
            let job = JOBS.iter().find(|(_, id)| *id == engine.party.jobs[i]).map_or("", |x| x.0);
            let name = &engine.party.names[i];
            let sign = engine.hard[i].max(engine.soft[i]);
            row(
                ui,
                &format!("{name}    {job}    {}", SIGNS[sign as usize]),
                if i == engine.party.viewer { GREEN } else { WHITE },
            );
        }
    }
    fn other(&mut self, ui: &mut Ui, engine: &mut Engine) {
        row(ui, "Marker history", GOLD);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Clear all markers").clicked() {
                engine.clear();
            }
            if ui.button("Clear history").clicked() {
                engine.history.clear();
            }
        });
        line(ui);
        if engine.history.is_empty() {
            ui.colored_label(GREY, "No markers applied.");
        }
        for entry in engine.history.iter().rev() {
            row(ui, entry, WHITE);
        }
    }
    fn about(&mut self, ui: &mut Ui, catalog: &Catalog) {
        row(ui, &format!("Lemegeton v{}  ·  xivsim", catalog.version), GOLD);
        ui.label("Native simulator adaptation of Lemegeton by Paissa Heavy Industries. Markers are local to this client.");
        if ui.button(preferences::chrome(ui.ctx()).title.as_str()).clicked() {
            self.pref = true;
        }
        line(ui);
        ui.colored_label(GREY, include_str!("LICENSE"));
    }
}

fn timings(ui: &mut Ui, values: &mut [f32; 4], edited: &mut bool) {
    for (n, title) in ["Initial delay", "Delay between markers"].iter().enumerate() {
        ui.horizontal_wrapped(|ui| {
            ui.label(*title);
            for k in 2 * n..2 * n + 2 {
                if k % 2 != 0 {
                    ui.label("to");
                }
                if ui
                    .add(DragValue::new(&mut values[k]).speed(0.01).range(0.0..=300.).suffix(" s"))
                    .changed()
                {
                    if values[2 * n] > values[2 * n + 1] {
                        values[k ^ 1] = values[k];
                    }
                    *edited = true;
                }
            }
        });
    }
}
fn fallback_sign(ui: &Ui, rect: Rect, sign: u8) {
    let (label, color) = match sign {
        1..=5 => (sign.to_string(), GOLD),
        15..=17 => ((sign - 9).to_string(), GOLD),
        6..=8 => (format!("B{}", sign - 5), Color32::from_rgb(207, 163, 231)),
        9..=10 => (format!("⊘{}", sign - 8), Color32::from_rgb(250, 142, 163)),
        _ => ("◆".to_string(), WHITE),
    };
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(24.), color);
}
