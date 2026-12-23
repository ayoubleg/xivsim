use super::{engine::Engine, Config};
use xivsim_plugin_api::{
    egui::*,
    plugin_ui::{font, Textures},
    LocalPartySigns, Shown,
};

fn color(c: [f32; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(
        (255. * c[0]) as u8,
        (255. * c[1]) as u8,
        (255. * c[2]) as u8,
        (255. * c[3]) as u8,
    )
}

pub fn paint(
    ctx: &Context,
    images: &mut Textures<'_>,
    engine: &Engine,
    cfg: &mut Config,
    shown: &Shown,
    project: &dyn Fn([f32; 3]) -> Option<[f32; 2]>,
    adjust: bool,
) -> bool {
    if engine.soft != [0; 8] {
        if let Some(view) = &shown.view {
            let paint = ctx.layer_painter(LayerId::background());
            let [x, y, z, dx, dy] = cfg.offset;
            let scale = cfg.marker_scale.clamp(0.1, 5.);
            let pulse = (std::f64::consts::PI * shown.tick / f64::from(xivsim_sim_core::TICK_HZ))
                .cos()
                .abs() as f32;
            let y = y + if cfg.bounce { pulse * scale * 0.5 } else { 0. };
            let tint = color(cfg.tint).gamma_multiply(if cfg.blink { pulse } else { 1. });
            let zoom = ctx.zoom_factor();
            for p in &view.players {
                let sign = engine.soft[p.slot.index()];
                let Some(id) = LocalPartySigns::icon(sign) else {
                    continue;
                };
                let Some([px, py]) = project([p.pos.x as f32 + x, p.y as f32 + y, p.pos.z as f32 + z]) else {
                    continue;
                };
                let at = pos2(px / zoom + dx, py / zoom + dy - 40. * scale);
                let rect = Rect::from_center_size(at, Vec2::splat(80. * scale));
                if !images.image(&paint, rect, id, tint, false) {
                    paint.text(
                        at,
                        Align2::CENTER_CENTER,
                        super::config::SIGNS[sign as usize],
                        font(),
                        tint,
                    );
                }
            }
        }
    }
    let Some(hp) = engine.dragons.or_else(|| adjust.then_some([100., 100.])) else {
        return false;
    };
    let [x, y, w, h] = cfg.area;
    let screen = ctx.content_rect();
    let size = vec2(w, h).max(vec2(242., 126.)).min(screen.size());
    let origin = pos2(x, y).clamp(screen.min, screen.max - size);
    let mut changed = false;
    Area::new(Id::new("dragon-difference"))
        .order(if adjust { Order::Foreground } else { Order::Background })
        .fixed_pos(origin)
        .movable(false)
        .interactable(adjust)
        .constrain(false)
        .show(ctx, |ui| {
            let (r, response) = ui.allocate_exact_size(size, if adjust { Sense::drag() } else { Sense::hover() });
            let p = ui.painter();
            p.rect_filled(r, 0., color(cfg.bg));
            let pad = cfg.padding.clamp(0., 24.);
            let diff = (hp[0] - hp[1]).abs();
            let phase = ctx.input(|i| i.time) as f32 * 5.;
            let flash = if diff > 3. {
                (phase * 2.).cos().abs()
            } else if diff > 2. {
                phase.cos().abs()
            } else {
                1.
            };
            let warn = if diff > 3. {
                Color32::from_rgb(255, (255. * flash) as u8, 0)
            } else if diff > 2. {
                Color32::from_rgb(255, (128. + 127. * flash) as u8, 0)
            } else if diff > 1. {
                Color32::YELLOW
            } else {
                Color32::WHITE
            };
            let caption = |at: Pos2, align: Align2, text: &str, sz: f32, ink: Color32| {
                p.text(at + vec2(1., 1.), align, text, FontId::proportional(sz), Color32::BLACK);
                p.text(at, align, text, FontId::proportional(sz), ink);
            };
            for i in 0..2 {
                let side = if i == 0 { 1. } else { -1. };
                let edge = if i == 0 { r.left() + pad } else { r.right() - pad };
                let center = pos2(edge + side * 32., r.center().y);
                let icon = Rect::from_center_size(center, Vec2::splat(64.));
                let tint = if diff > 1. && hp[i] > hp[1 - i] {
                    (if diff > 3. {
                        Color32::RED
                    } else if diff > 2. {
                        Color32::from_rgb(255, 128, 0)
                    } else {
                        Color32::YELLOW
                    })
                    .gamma_multiply(flash)
                } else {
                    Color32::WHITE
                };
                images.image(p, icon, 60496, tint, true);
                images.image(p, icon, [91613, 91113][i], Color32::WHITE, i == 0);
                caption(
                    pos2(edge, r.top() + pad),
                    if i == 0 { Align2::LEFT_TOP } else { Align2::RIGHT_TOP },
                    ["Hraesvelgr", "Nidhogg"][i],
                    18.,
                    Color32::WHITE,
                );
                caption(
                    pos2(center.x, r.bottom() - pad),
                    Align2::CENTER_BOTTOM,
                    &format!("{:.1} %", hp[i]),
                    18.,
                    Color32::WHITE,
                );
            }
            caption(r.center(), Align2::CENTER_CENTER, &format!("{diff:.1} %"), 24., warn);
            if adjust {
                p.rect_stroke(r, 0., Stroke::new(4., Color32::YELLOW), StrokeKind::Inside);
                let grip = Rect::from_min_size(r.max - Vec2::splat(20.), Vec2::splat(20.));
                let resize = ui
                    .interact(grip, ui.id().with("resize"), Sense::drag())
                    .on_hover_cursor(CursorIcon::ResizeNwSe);
                p.rect_filled(grip, 0., Color32::YELLOW);
                if response.dragged() || resize.dragged() {
                    let extent = (size + resize.drag_delta()).max(vec2(242., 126.)).min(screen.size());
                    let pos = (origin + response.drag_delta()).clamp(screen.min, screen.max - extent);
                    cfg.area = [pos.x, pos.y, extent.x, extent.y];
                    changed = true;
                }
            }
        });
    changed
}
