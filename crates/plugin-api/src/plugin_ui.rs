//! Renderer-independent controls used by the host and the plugins.
use egui::*;
mod widgets;
pub use crate::preferences::{self, request as request_preferences};
pub use widgets::*;

pub const RED: Color32 = Color32::from_rgb(122, 40, 40);
pub const BERRY: Color32 = Color32::from_rgb(126, 15, 82);
pub const GOLD: Color32 = Color32::from_rgb(255, 215, 35);
pub const GREY: Color32 = Color32::from_gray(173);
pub const FIELD: Color32 = Color32::from_rgba_premultiplied(40, 40, 40, 138);
pub const LINE: Color32 = Color32::from_rgba_premultiplied(54, 54, 64, 126);
pub const ROW: f32 = 32.;
pub const FONT: f32 = 19.5;
pub const PAD: f32 = 8.;
pub const TOP: f32 = 41.;

// A linear render target transmits more light through the same numeric
// alpha than a desktop UI blended in sRGB. Compensate for bright backdrops.
fn window_alpha(percent: u8) -> u8 {
    let transmission = 1. - f32::from(percent.clamp(30, 100)) / 100.;
    ((1. - transmission.powf(1.65)) * 255.).round() as u8
}

pub fn font() -> FontId {
    FontId::proportional(FONT)
}

pub fn child(ui: &mut Ui, rect: Rect, key: impl std::hash::Hash + std::fmt::Debug) -> Ui {
    let mut inner = ui.new_child(
        UiBuilder::new()
            .id_salt(key)
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );
    inner.set_clip_rect(ui.clip_rect().intersect(rect));
    inner
}

#[derive(Default, Debug, Clone, Copy)]
pub struct WindowResult {
    pub close: bool,
    pub moved: bool,
    pub menu: bool,
    pub collapse: bool,
}

pub struct WindowSpec<'a> {
    pub id: &'static str,
    pub title: &'a str,
    pub menu: bool,
    pub collapsed: bool,
}

pub fn window(
    ctx: &Context,
    spec: WindowSpec<'_>,
    pos: &mut Option<[f32; 2]>,
    size: &mut [f32; 2],
    show: impl FnOnce(&mut Ui),
) -> WindowResult {
    let screen = ctx.content_rect().shrink(6.);
    let limit = screen.size().max(vec2(1., 1.));
    let min = if spec.id == "plugin-launcher" {
        vec2(300., 160.)
    } else {
        vec2(420., 280.)
    }
    .min(limit);
    let extent = Vec2::from(*size).clamp(min, limit);
    let start = screen.center() - extent * 0.5;
    let origin = pos
        .map(Pos2::from)
        .unwrap_or(start)
        .clamp(screen.min, screen.max - extent);
    let mut result = WindowResult::default();
    let prefs = preferences::current(ctx);
    let locked = prefs.lock && spec.id != "plugin-config";
    if prefs.close_on_escape || Popup::is_any_open(ctx) {
        ctx.data_mut(|d| d.insert_temp(Id::new("plugin-escape"), true));
    }
    let h = if spec.collapsed { ROW } else { extent.y };
    Area::new(Id::new(spec.id))
        .fixed_pos(origin)
        .movable(false)
        .constrain(false)
        .order(Order::Middle)
        .show(ctx, |ui| {
            ui.set_min_size(vec2(extent.x, h));
            ui.set_max_size(vec2(extent.x, h));
            let rect = Rect::from_min_size(ui.min_rect().min, vec2(extent.x, h));
            let bar = Rect::from_min_size(rect.min, vec2(extent.x, ROW));
            let painter = ui.painter().clone();
            painter.rect_filled(
                rect,
                4.,
                Color32::from_rgba_unmultiplied(15, 15, 15, window_alpha(prefs.opacity)),
            );
            let width = if spec.menu { 96. } else { ROW };
            let drag = ui.interact(
                Rect::from_min_max(bar.min, bar.max - vec2(width, 0.)),
                ui.id().with("title"),
                Sense::click_and_drag(),
            );
            // Closed areas stay in egui's layer order. Only a visible window
            // may own Escape or keep the active title after another closes.
            let front = ctx.memory(|m| {
                m.layer_ids()
                    .filter(|layer| {
                        layer.order == Order::Middle
                            && m.areas().is_visible(layer)
                            && m.areas().parent_layer(*layer).is_none()
                    })
                    .last()
            }) == Some(ui.layer_id());
            let focused = drag.dragged() || ui.rect_contains_pointer(rect) || spec.menu && front;
            let title_color = if focused {
                Color32::from_rgba_unmultiplied(99, 28, 28, 211)
            } else {
                Color32::from_rgba_unmultiplied(6, 6, 6, 217)
            };
            painter.rect_filled(
                bar,
                CornerRadius {
                    nw: 4,
                    ne: 4,
                    sw: 0,
                    se: 0,
                },
                title_color,
            );
            painter
                .with_clip_rect(Rect::from_min_max(bar.min, bar.max - vec2(width, 0.)))
                .text(
                    bar.left_center() + vec2(4., 0.),
                    Align2::LEFT_CENTER,
                    spec.title,
                    font(),
                    Color32::WHITE,
                );
            if !locked && drag.dragged() {
                *pos = Some(
                    (origin + drag.drag_delta())
                        .clamp(screen.min, screen.max - extent)
                        .into(),
                );
                result.moved = true;
            }
            let labels = preferences::chrome(ctx);
            let close = title_button(ui, bar, 0., Glyph::Close, &labels.close);
            result.close = close.clicked()
                || prefs.close_on_escape
                    && front
                    && !Popup::is_any_open(ctx)
                    && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
            if spec.menu {
                result.collapse = title_button(
                    ui,
                    bar,
                    1.,
                    if spec.collapsed { Glyph::Up } else { Glyph::Down },
                    &labels.collapse,
                )
                .clicked()
                    || drag.double_clicked();
                result.menu = title_button(ui, bar, 2., Glyph::Menu, &labels.title).clicked();
            }
            if spec.collapsed {
                return;
            }
            let inside = Rect::from_min_max(rect.min + vec2(PAD, TOP), rect.max - vec2(PAD, PAD));
            show(&mut child(ui, inside, "client"));
            if locked {
                return;
            }
            let grip = Rect::from_min_size(rect.max - Vec2::splat(18.), Vec2::splat(18.));
            let handle = ui
                .interact(grip, ui.id().with("resize"), Sense::drag())
                .on_hover_cursor(CursorIcon::ResizeNwSe);
            let corner = grip.max - Vec2::splat(1.);
            triangle(
                &painter,
                [corner, corner - vec2(18., 0.), corner - vec2(0., 18.)],
                if handle.hovered() || handle.dragged() {
                    Color32::from_gray(143)
                } else {
                    Color32::from_white_alpha(48)
                },
            );
            if handle.dragged() {
                *pos = Some(origin.into());
                *size = (extent + handle.drag_delta()).clamp(min, screen.max - origin).into();
                result.moved = true;
            }
        });
    result
}

fn title_button(ui: &mut Ui, bar: Rect, n: f32, glyph: Glyph, help: &str) -> Response {
    let area = Rect::from_min_size(bar.right_top() - vec2(ROW * (n + 1.), 0.), Vec2::splat(ROW));
    let r = ui
        .interact(area, ui.id().with(("caption", n as u8)), Sense::click())
        .on_hover_text(help);
    if r.hovered() {
        ui.painter()
            .circle_filled(area.center(), 14., Color32::from_white_alpha(38));
    }
    paint_glyph(ui.painter(), area.center(), glyph, Color32::WHITE);
    r
}
