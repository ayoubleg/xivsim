use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::{NoFrustumCulling, RenderLayers};
use bevy::camera::CameraOutputMode;
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::PrimitiveTopology;
use bevy::render::render_resource::BlendState;
use bevy::prelude::*;
use xivsim_plugin_api::shape::{Shape, ShapeKind};

use crate::game::control::GameCamera;
use crate::game::fonts::{font_weighted, Face};

#[derive(Resource,Default)]
pub(super) struct Frame {pub shapes:Vec<Shape>}

/// Height above the floor (above the game's own telegraphs and effects at 0.11 .. 0.13).
const LIFT: f32 = 0.2;
/// Line thickness (px) -> yalms (the old sim: 0.03 world units, 2.3 per yalm).
const PIXEL: f32 = 0.03 / 2.3;
/// Narrowest outline drawn, yalms: below it a line vanishes at the game camera's distance.
const MIN_WIDTH: f32 = 0.05;
const SEGMENTS: f32 = 72.0;
/// Game centre: layouts are in game coordinates, the Bevy world is centred on it (`game::shapes::to_world`).
const CENTER: f32 = 100.0;

#[derive(Component)]
pub struct LayerMesh;

#[derive(Component)]
pub struct LayerLabel;

#[derive(Resource, Default)]
pub struct Labels(Vec<Entity>);

/// ABGR to linear RGBA.
fn abgr(c: u32) -> [f32; 4] {
    let s = Color::srgba(
        (c & 0xFF) as f32 / 255.0,
        ((c >> 8) & 0xFF) as f32 / 255.0,
        ((c >> 16) & 0xFF) as f32 / 255.0,
        ((c >> 24) & 0xFF) as f32 / 255.0,
    );
    s.to_linear().to_f32_array()
}

fn p(x: f32, z: f32) -> Vec3 {
    Vec3::new(x - CENTER, LIFT, z - CENTER)
}

/// Floor direction of a Overlay fan angle (the angle `-r` points where the rotation `r` faces).
fn dir(a: f32) -> Vec3 {
    Vec3::new(-a.sin(), 0.0, a.cos())
}

#[derive(Default)]
pub struct Tris {
    pos: Vec<[f32; 3]>,
    col: Vec<[f32; 4]>,
}

impl Tris {
    fn tri(&mut self, a: Vec3, b: Vec3, c: Vec3, col: [f32; 4]) {
        for v in [a, b, c] {
            self.pos.push(v.to_array());
            self.col.push(col);
        }
    }

    fn line(&mut self, a: Vec3, b: Vec3, w: f32, col: [f32; 4]) {
        let d = b - a;
        if d.length_squared() < 1e-6 {
            return;
        }
        let n = Vec3::new(-d.z, 0.0, d.x).normalize() * (w / 2.0);
        self.tri(a - n, a + n, b + n, col);
        self.tri(a - n, b + n, b - n, col);
    }

    fn arrow(&mut self, a: Vec3, b: Vec3, w: f32, col: [f32; 4]) {
        let d = (b - a).normalize_or_zero();
        if d == Vec3::ZERO {
            return;
        }
        let n = Vec3::new(-d.z, 0.0, d.x);
        let head = (w * 4.0).max(0.5);
        self.tri(b, b - d * head + n * head * 0.6, b - d * head - n * head * 0.6, col);
    }

    fn arc(&mut self, c: Vec3, r: f32, a0: f32, a1: f32, n: usize, w: f32, col: [f32; 4]) {
        let (ri, ro) = ((r - w / 2.0).max(0.0), r + w / 2.0);
        for i in 0..n {
            let d0 = dir(a0 + (a1 - a0) * i as f32 / n as f32);
            let d1 = dir(a0 + (a1 - a0) * (i + 1) as f32 / n as f32);
            self.tri(c + d0 * ri, c + d0 * ro, c + d1 * ro, col);
            self.tri(c + d0 * ri, c + d1 * ro, c + d1 * ri, col);
        }
    }

    pub fn len(&self) -> usize {
        self.pos.len()
    }
}

fn fill_of(s: &Shape, col: [f32; 4]) -> [f32; 4] {
    [col[0], col[1], col[2], col[3] * s.fill_intensity.unwrap_or(0.5).clamp(0.05, 1.0) * 0.6]
}

/// Triangles of every non-text shape.
pub fn build(shapes: &[Shape]) -> Tris {
    let mut t = Tris::default();
    for s in shapes {
        let col = abgr(s.color);
        let width = (s.thick.max(1.0) * PIXEL).max(MIN_WIDTH);
        match s.kind {
            ShapeKind::Fan => {
                let c = p(s.x, s.z);
                let (r0, r1) = (s.r0, s.r1);
                let span = s.a1 - s.a0;
                let full = span >= std::f32::consts::TAU - 1e-3;
                let n = ((SEGMENTS * span / std::f32::consts::TAU) as usize).max(4);
                if s.filled {
                    let fill = fill_of(s, col);
                    for i in 0..n {
                        let d0 = dir(s.a0 + span * i as f32 / n as f32);
                        let d1 = dir(s.a0 + span * (i + 1) as f32 / n as f32);
                        t.tri(c + d0 * r0, c + d0 * r1, c + d1 * r1, fill);
                        if r0 > 0.0 {
                            t.tri(c + d0 * r0, c + d1 * r1, c + d1 * r0, fill);
                        }
                    }
                }
                if s.thick > 0.0 {
                    t.arc(c, r1, s.a0, s.a1, n, width, col);
                    if r0 > 0.0 {
                        t.arc(c, r0, s.a0, s.a1, n, width, col);
                    }
                    if !full {
                        t.line(c + dir(s.a0) * r0, c + dir(s.a0) * r1, width, col);
                        t.line(c + dir(s.a1) * r0, c + dir(s.a1) * r1, width, col);
                    }
                }
            }
            ShapeKind::Dot => {
                let r = width.max(0.12);
                t.arc(p(s.x, s.z), r / 2.0, 0.0, std::f32::consts::TAU, 16, r, col);
            }
            ShapeKind::Line => {
                let (a, b) = (p(s.x, s.z), p(s.x2, s.z2));
                if s.half_width > 0.0 {
                    let hw = s.half_width;
                    if s.filled {
                        t.line(a, b, hw * 2.0, fill_of(s, col));
                    }
                    let d = b - a;
                    if d.length_squared() < 1e-6 {
                        continue;
                    }
                    let nrm = Vec3::new(-d.z, 0.0, d.x).normalize() * hw;
                    if s.thick > 0.0 {
                        t.line(a - nrm, b - nrm, width, col);
                        t.line(a + nrm, b + nrm, width, col);
                        t.line(a - nrm, a + nrm, width, col);
                        t.line(b - nrm, b + nrm, width, col);
                    }
                } else {
                    t.line(a, b, width, col);
                }
                if s.end_b != 0 {
                    t.arrow(a, b, width, col);
                }
                if s.end_a != 0 {
                    t.arrow(b, a, width, col);
                }
            }
            ShapeKind::Text => {}
        }
    }
    t
}

/// Render layer of the overlay: the scene's cameras (layer 0) and lights never see it, the overlay camera sees nothing else.
const OVERLAY_LAYER: usize = 31;

/// The overlay's own camera: a child of the game camera (same view and projection), drawn AFTER the game camera's whole
/// chain (scene, game post-processing, tone map, filters), cleared to transparent, no tone map, no MSAA, no fog, no
/// lights, its own depth buffer (nothing of the scene occludes the layer, like the original tool's 2D draw list), and
/// blended (premultiplied) over the finished frame. The interface is drawn by the camera of the highest order, so it
/// lands on this one: the overlay sits just under it. Under a render scale below 100 % the interface stays with the
/// upscaler (`ui::video`), and the overlay (order 2) is above it.
#[derive(Component)]
pub struct OverlayCam;

#[allow(clippy::type_complexity)]
pub fn ensure_camera(
    mut commands: Commands,
    game: Query<(Entity, Ref<Projection>), (With<GameCamera>, Without<OverlayCam>)>,
    mut mine: Query<(&mut Projection, &mut Camera), With<OverlayCam>>,
    scaled: Query<(), With<xivsim_render::upscale::UpscaleCamera>>,
) {
    let order = if scaled.is_empty() { 1 } else { 2 };
    let Ok((game, proj)) = game.single() else { return };
    if let Ok((mut p, mut cam)) = mine.single_mut() {
        if proj.is_changed() {
            *p = (*proj).clone();
        }
        if cam.order != order {
            cam.order = order;
        }
        return;
    }
    commands.spawn((
        Camera3d::default(),
        Camera {
            order,
            clear_color: ClearColorConfig::Custom(Color::NONE),
            output_mode: CameraOutputMode::Write { blend_state: Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING), clear_color: ClearColorConfig::None },
            ..default()
        },
        (*proj).clone(),
        Transform::IDENTITY,
        Tonemapping::None,
        DebandDither::Disabled,
        Msaa::Off,
        RenderLayers::layer(OVERLAY_LAYER),
        OverlayCam,
        ChildOf(game),
    ));
}

pub fn setup(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>) {
    let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, Vec::<[f32; 3]>::new())
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, Vec::<[f32; 4]>::new());
    commands.spawn((
        Mesh3d(meshes.add(mesh)),
        MeshMaterial3d(mats.add(StandardMaterial {
            base_color: Color::WHITE,
            unlit: true,
            fog_enabled: false,
            alpha_mode: AlphaMode::Blend,
            cull_mode: None,
            double_sided: true,
            ..default()
        })),
        Transform::IDENTITY,
        Visibility::Hidden,
        NoFrustumCulling,
        RenderLayers::layer(OVERLAY_LAYER),
        NotShadowCaster,
        NotShadowReceiver,
        LayerMesh,
    ));
}

/// Rebuilds the mesh from this frame's shapes.
pub fn update_mesh(frame: Res<Frame>, mut meshes: ResMut<Assets<Mesh>>, mut q: Query<(&Mesh3d, &mut Visibility), With<LayerMesh>>) {
    let Ok((h, mut vis)) = q.single_mut() else { return };
    let t = build(&frame.shapes);
    if t.len() == 0 {
        if *vis != Visibility::Hidden {
            *vis = Visibility::Hidden;
        }
        return;
    }
    if let Some(mut m) = meshes.get_mut(&h.0) {
        m.insert_attribute(Mesh::ATTRIBUTE_POSITION, t.pos);
        m.insert_attribute(Mesh::ATTRIBUTE_COLOR, t.col);
    }
    *vis = Visibility::Inherited;
}

pub(super) fn srgb_of(c: u32) -> Color {
    Color::srgba(
        (c & 0xFF) as f32 / 255.0,
        ((c >> 8) & 0xFF) as f32 / 255.0,
        ((c >> 16) & 0xFF) as f32 / 255.0,
        ((c >> 24) & 0xFF) as f32 / 255.0,
    )
}

/// Screen texts at the world points of the text shapes (a pool of UI nodes below the interface).
#[allow(clippy::type_complexity)]
pub fn update_labels(
    mut commands: Commands,
    frame: Res<Frame>,
    mut pool: ResMut<Labels>,
    cam: Query<(&Camera, &GlobalTransform), With<GameCamera>>,
    mut q: Query<(&mut Node, &mut Text, &mut TextColor, &mut TextFont, &mut BackgroundColor, &mut Visibility), With<LayerLabel>>,
) {
    let texts: Vec<&Shape> = frame.shapes.iter().filter(|s| s.kind == ShapeKind::Text && !s.text.is_empty()).collect();
    while pool.0.len() < texts.len() {
        let e = commands
            .spawn((
                Node { position_type: PositionType::Absolute, width: Val::Px(320.0), ..default() },
                Text::new(""),
                font_weighted(Face::Text, 18.0, 700),
                TextColor(Color::WHITE),
                TextLayout::justify(Justify::Center),
                BackgroundColor(Color::NONE),
                GlobalZIndex(-100),
                Visibility::Hidden,
                LayerLabel,
            ))
            .id();
        pool.0.push(e);
    }
    let cam = cam.single().ok();
    for (i, e) in pool.0.iter().enumerate() {
        let Ok((mut node, mut text, mut color, mut font, mut bg, mut vis)) = q.get_mut(*e) else { continue };
        let shown = (|| {
            let (camera, gt) = cam?;
            let s = texts.get(i)?;
            let at = p(s.x, s.z).with_y(0.65 + s.h);
            let v = camera.world_to_viewport_with_depth(gt, at).ok().filter(|v| v.z > 0.0)?;
            // "short|long": the long part
            let full = match s.text.find('|') {
                Some(b) if b + 1 < s.text.len() => &s.text[b + 1..],
                _ => s.text.as_str(),
            };
            if text.0 != full {
                text.0 = full.to_string();
            }
            color.0 = srgb_of(s.text_color);
            let size = 18.0 * s.text_scale.clamp(0.5, 3.0);
            if font.font_size != FontSize::Px(size) {
                font.font_size = FontSize::Px(size);
            }
            let b = srgb_of(s.text_bg);
            bg.0 = b.with_alpha(b.alpha().min(0.55));
            node.left = Val::Px(v.x - 160.0);
            node.top = Val::Px(v.y - size);
            Some(())
        })();
        let want = if shown.is_some() { Visibility::Inherited } else { Visibility::Hidden };
        if *vis != want {
            *vis = want;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blank(kind: ShapeKind) -> Shape {
        Shape {
            kind,
            x: 100.0,
            z: 100.0,
            h: 0.0,
            x2: 110.0,
            z2: 100.0,
            r0: 0.0,
            r1: 5.0,
            a0: 0.0,
            a1: std::f32::consts::TAU,
            half_width: 0.0,
            thick: 2.0,
            color: 0xFF00_00FF,
            filled: false,
            fill_intensity: None,
            end_a: 0,
            end_b: 0,
            text: String::new(),
            text_color: 0,
            text_bg: 0,
            text_scale: 1.0,
        }
    }

    #[test]
    fn circle_outline_and_fill() {
        let mut s = blank(ShapeKind::Fan);
        let outline = build(std::slice::from_ref(&s)).len();
        assert!(outline > 0);
        s.filled = true;
        assert!(build(&[s]).len() > outline);
    }

    #[test]
    fn line_with_arrow_has_more_triangles() {
        let mut s = blank(ShapeKind::Line);
        let plain = build(std::slice::from_ref(&s)).len();
        s.end_b = 1;
        assert_eq!(build(&[s]).len(), plain + 3);
    }

    #[test]
    fn text_makes_no_triangle() {
        assert_eq!(build(&[blank(ShapeKind::Text)]).len(), 0);
    }

    #[test]
    fn fan_angle_points_where_rotation_faces() {
        // rotation r faces (sin r, cos r); a fan angle -r points there
        let r = 0.7f32;
        let d = dir(-r);
        assert!((d.x - r.sin()).abs() < 1e-6 && (d.z - r.cos()).abs() < 1e-6);
    }
}
