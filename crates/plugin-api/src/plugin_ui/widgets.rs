use super::*;
pub struct Textures<'a>(pub &'a mut dyn FnMut(u32) -> Option<TextureId>);
impl Textures<'_> {
    pub fn draw(&mut self, ui: &Ui, rect: Rect, id: u32, alpha: f32) -> bool {
        self.image(ui.painter(), rect, id, Color32::WHITE.gamma_multiply(alpha), false)
    }
    pub fn image(&mut self, p: &Painter, rect: Rect, id: u32, color: Color32, flip: bool) -> bool {
        if id == 0 || !p.clip_rect().intersects(rect) {
            return false;
        }
        let Some(tx) = (self.0)(id) else {return false;};
        let uv = if flip {
            Rect::from_min_max(pos2(1., 0.), pos2(0., 1.))
        } else {
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.))
        };
        p.image(tx, rect, uv, color);
        true
    }
}

pub fn triangle(p: &Painter, points: [Pos2; 3], color: Color32) {
    p.add(Shape::convex_polygon(points.into(), color, Stroke::NONE));
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub enum Glyph {
    Close,
    Down,
    Up,
    Menu,
    Cog,
    Plus,
    Copy,
    Paste,
    Delete,
    Check,
    Undo,
    Eye,
    Pause,
    Play,
    Move,
    Edit,
    Save,
    Info,
    Branch,
    Link,
    Export,
    Warning,
}

pub fn paint_glyph(p: &Painter, at: Pos2, glyph: Glyph, c: Color32) {
    let pt = |x, y| at + vec2(x, y);
    let line = |x, y, a, b, w| {
        p.line_segment([pt(x, y), pt(a, b)], Stroke::new(w, c));
    };
    let rect = |x, y, w, h| Rect::from_min_size(pt(x, y), vec2(w, h));
    let block = |x, y, w, h| {
        p.rect_filled(rect(x, y, w, h), 2., c);
    };
    let text = |s: &str| {
        p.text(at, Align2::CENTER_CENTER, s, FontId::proportional(22.), c);
    };
    match glyph {
        Glyph::Close => {
            line(-8., -8., 8., 8., 1.35);
            line(-8., 8., 8., -8., 1.35);
        }
        Glyph::Down => triangle(p, [pt(-9., -6.), pt(9., -6.), pt(0., 10.)], c),
        Glyph::Up => triangle(p, [pt(-9., 6.), pt(9., 6.), pt(0., -10.)], c),
        Glyph::Menu => {
            for y in [-7., 0., 7.] {
                line(-9., y, 9., y, 2.6);
            }
        }
        Glyph::Cog => {
            for i in 0..8 {
                let v = Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4);
                p.line_segment([at + v * 6., at + v * 13.], Stroke::new(5.5, c));
            }
            p.circle_stroke(at, 6.6, Stroke::new(5., c));
        }
        Glyph::Plus => {
            line(-10., 0., 10., 0., 3.);
            line(0., -10., 0., 10., 3.);
        }
        Glyph::Check => {
            line(-10., 0., -4., 6., 4.);
            line(-4., 6., 10., -7., 4.);
        }
        Glyph::Delete => {
            block(-8., -6., 16., 17.);
            block(-10., -10., 20., 2.8);
            block(-4., -12., 8., 3.);
        }
        Glyph::Copy | Glyph::Paste => {
            p.rect_stroke(rect(-10., -10., 12., 16.), 2., Stroke::new(2., c), StrokeKind::Inside);
            block(-4., -6., 14., 17.);
        }
        Glyph::Pause => {
            block(-6., -8., 4., 16.);
            block(2., -8., 4., 16.);
        }
        Glyph::Play => triangle(p, [pt(-6., -9.), pt(-6., 9.), pt(9., 0.)], c),
        Glyph::Move => {
            line(-9., 0., 9., 0., 2.5);
            line(0., -9., 0., 9., 2.5);
            for d in [Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y] {
                triangle(p, [at + d * 12., at + d * 6. + d.rot90() * 4., at + d * 6. - d.rot90() * 4.], c);
            }
        }
        Glyph::Eye => {
            p.circle_stroke(at, 7., Stroke::new(2., c));
            p.circle_filled(at, 3., c);
        }
        Glyph::Info => {
            p.circle_filled(at, 11., c);
            p.text(at, Align2::CENTER_CENTER, "i", font(), Color32::from_gray(25));
        }
        Glyph::Edit => {
            line(-7., 7., 8., -8., 4.);
            line(-9., 10., 8., 10., 1.8);
        }
        Glyph::Save => {
            p.rect_stroke(rect(-9., -10., 18., 20.), 2., Stroke::new(3., c), StrokeKind::Inside);
            block(-4., -9., 8., 5.);
            block(-4., 3., 8., 7.);
        }
        Glyph::Branch => {
            line(-8., -7., 0., 8., 2.);
            line(8., -7., 0., 8., 2.);
            for (x, y) in [(-8., -7.), (8., -7.), (0., 8.)] {
                block(x - 3., y - 3., 6., 6.);
            }
        }
        Glyph::Undo => {
            let points = (0..23).map(|i| at + Vec2::angled(-2.7 + i as f32 * 0.23) * 9.).collect();
            p.add(Shape::line(points, Stroke::new(2.6, c)));
            triangle(p, [pt(-11., -10.), pt(-2., -2.), pt(-11., -2.)], c);
        }
        Glyph::Warning => {
            triangle(p, [pt(0., -11.), pt(-11., 9.), pt(11., 9.)], c);
            p.text(at + vec2(0., 2.), Align2::CENTER_CENTER, "!", font(), Color32::BLACK);
        }
        Glyph::Link => text("↗"),
        Glyph::Export => text("→"),
    }
}

pub fn icon_button(ui: &mut Ui, glyph: Glyph, help: &str) -> Response {
    let (r, x) = ui.allocate_exact_size(Vec2::splat(ROW), Sense::click());
    ui.painter().rect_filled(
        r,
        4.,
        if x.hovered() {
            Color32::from_gray(110)
        } else {
            Color32::from_gray(81)
        },
    );
    paint_glyph(ui.painter(), r.center(), glyph, Color32::WHITE);
    x.on_hover_text(help)
}

pub fn check(ui: &mut Ui, name: &str, on: &mut bool) -> Response {
    let galley = ui.painter().layout_no_wrap(name.into(), font(), Color32::WHITE);
    let w = if name.is_empty() { ROW } else { ROW + 4. + galley.size().x };
    let (rect, mut res) = ui.allocate_exact_size(vec2(w, ROW), Sense::click());
    let boxrect = Rect::from_min_size(rect.min, Vec2::splat(ROW));
    if res.clicked() {
        *on = !*on;
        res.mark_changed();
    }
    ui.painter()
        .rect_filled(boxrect, 4., if res.hovered() { Color32::from_gray(77) } else { FIELD });
    if *on {
        paint_glyph(ui.painter(), boxrect.center(), Glyph::Check, Color32::from_gray(220));
    }
    ui.painter()
        .galley(rect.left_center() + vec2(ROW + 4., -galley.size().y * 0.5), galley, Color32::WHITE);
    res
}

pub fn tabs(ui: &mut Ui, selected: &mut usize, tabs: &[(&str, Color32)], accent: Color32) {
    let left = ui.cursor().min;
    let available = ui.available_width();
    let font = font();
    let width: f32 = tabs
        .iter()
        .map(|(name, _)| ui.painter().layout_no_wrap((*name).into(), font.clone(), Color32::WHITE).size().x + 12.)
        .sum();
    let height = if width > available { 42. } else { ROW };
    ui.allocate_ui_with_layout(vec2(available, height), Layout::left_to_right(Align::Min), |ui| {
        ui.spacing_mut().item_spacing = vec2(4., 0.);
        egui::ScrollArea::horizontal()
            .id_salt("tabs")
            .max_height(height)
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (i, &(name, ink)) in tabs.iter().enumerate() {
                        let text = ui.painter().layout_no_wrap(name.into(), font.clone(), ink);
                        let (r, x) = ui.allocate_exact_size(vec2(text.size().x + 8., 31.), Sense::click());
                        if x.clicked() {
                            *selected = i;
                        }
                        let bg = if *selected == i {
                            accent
                        } else if x.hovered() {
                            Color32::from_gray(100)
                        } else {
                            Color32::from_gray(52)
                        };
                        ui.painter().rect_filled(
                            r,
                            CornerRadius {
                                nw: 4,
                                ne: 4,
                                sw: 0,
                                se: 0,
                            },
                            bg,
                        );
                        ui.painter().galley(r.left_center() + vec2(4., -text.size().y * 0.5), text, ink);
                    }
                });
            });
    });
    let y = left.y + 31.;
    ui.painter()
        .line_segment([pos2(left.x, y), pos2(left.x + available, y)], Stroke::new(1., accent));
}

pub fn line(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1., LINE));
}

/// One-line combo with a square arrow well. Return the selected index on change.
pub fn combo<S: AsRef<str>>(
    ui: &mut Ui,
    key: impl std::hash::Hash + std::fmt::Debug,
    width: f32,
    current: &str,
    items: &[S],
) -> Option<usize> {
    ui.push_id(key, |ui| {
        let (r, button) = ui.allocate_exact_size(vec2(width.max(42.), ROW), Sense::click());
        let p = ui.painter();
        p.rect_filled(r, 4., if button.hovered() { Color32::from_gray(65) } else { FIELD });
        let arrow = Rect::from_min_size(r.right_top() - vec2(ROW, 0.), Vec2::splat(ROW));
        p.rect_filled(
            arrow,
            CornerRadius {
                nw: 0,
                ne: 4,
                sw: 0,
                se: 4,
            },
            Color32::from_gray(if button.hovered() { 108 } else { 83 }),
        );
        paint_glyph(p, arrow.center(), Glyph::Down, Color32::WHITE);
        let clip = Rect::from_min_max(r.min, arrow.left_bottom()).intersect(ui.clip_rect());
        p.with_clip_rect(clip)
            .text(r.left_center() + vec2(4., 0.), Align2::LEFT_CENTER, current, font(), Color32::WHITE);
        let mut choice = None;
        Popup::menu(&button).width(width.max(100.)).show(|ui| {
            ScrollArea::vertical().max_height(310.).show(ui, |ui| {
                ui.set_min_width((width - 18.).max(80.));
                for (i, label) in items.iter().enumerate() {
                    let label = label.as_ref();
                    if ui.selectable_label(label == current, label).clicked() {
                        choice = Some(i);
                        ui.close();
                    }
                }
            });
        });
        choice
    })
    .inner
}

pub fn header(ui: &mut Ui, label: &str, open: &mut bool, diamond: Option<(u32, &mut Textures<'_>)>) -> Response {
    let (r, res) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    if res.clicked() {
        *open = !*open;
    }
    ui.painter().rect_filled(
        r,
        4.,
        if res.hovered() {
            Color32::from_gray(92)
        } else {
            Color32::from_rgba_unmultiplied(150, 150, 150, 79)
        },
    );
    let c = r.left_center() + vec2(16., 0.);
    if *open {
        paint_glyph(ui.painter(), c, Glyph::Down, Color32::WHITE);
    } else {
        paint_glyph(ui.painter(), c, Glyph::Play, Color32::WHITE);
    }
    let mut pad = 36.;
    if let Some((id, images)) = diamond {
        let icon = Rect::from_min_size(r.min + vec2(20., 2.), vec2(20., 20.));
        if !images.draw(ui, icon, id, 1.) {
            let at = icon.center();
            let color = match id {
                63937 => Color32::from_rgb(63, 184, 255),
                63939 => Color32::from_rgb(185, 74, 240),
                _ => Color32::from_rgb(240, 55, 47),
            };
            ui.painter().add(Shape::convex_polygon(
                vec![at - vec2(0., 6.), at + vec2(6., 0.), at + vec2(0., 6.), at - vec2(6., 0.)],
                color,
                Stroke::new(1., Color32::BLACK),
            ));
        }
        pad = 54.;
    }
    ui.painter()
        .text(r.left_center() + vec2(pad, 0.), Align2::LEFT_CENTER, label, font(), Color32::WHITE);
    res
}
