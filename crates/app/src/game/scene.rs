//! Placeholder world, drawn from the client's view only. Every entity mirrors one item of a view list (players,
//! NPCs, telegraphs, bait previews, tethers, the strat ghost) and is despawned the frame its item leaves the list:
//! the sim already removes what a mechanic or a phase owned when it ends (01 §10.4, §15.3), so nothing outlives it
//! here. Static items: arena floor, death wall and waymarks of the current phase.
//!
//! Sizes (yalms): player capsule 1.7 high with the player hitbox 0.5 as radius
//! (SEQ:686); NPC capsule radius = its hitbox, height = its `height` (ids.toml), drawn translucent so a large hitbox
//! does not hide the ground; telegraphs and previews at their exact shape (01 §10.1: no Waju mesh conversion).
//!
//! Model, level, tether and waymark placeholders disappear as the game assets load. Ground guides and
//! snapshot flashes use the selected training preset. `fx::hide_covered` suppresses a guide while its
//! native omen is playing. Compass ticks, hitboxes, bait previews and the strategy ghost are debug aids.

mod border;

use std::collections::BTreeMap;

use bevy::{color::ColorToComponents, light::NotShadowCaster, prelude::*};
use xivsim_sim_core::view::{NpcView, PlayerView, WorldView};
use xivsim_sim_core::{ArenaShape, DeathwallMode, EntityRef, GameRef, GameSheet, NpcId, Pilot, Shape, Slot, TextArg};

use super::shapes::{bearing_rot, flat_mesh, ring, shape_geometry, telegraph_aid_mesh, to_world};
use super::{Costs, Shown, Static};
use crate::ui::settings::UiSettings;

/// Player capsule height and radius in yalms.
const PLAYER_H: f32 = 1.7;
const PLAYER_R: f32 = 0.5;
/// Separate the flat layers from the floor and each other to avoid depth conflicts.
const Y_FLOOR_MARK: f32 = 0.01;
const Y_TELEGRAPH: f32 = 0.11;
const Y_BAIT: f32 = 0.12;
const Y_FACING: f32 = 0.13;
/// Death wall ring drawn outside the arena edge (placeholder width, chosen).
const WALL_W: f32 = 0.4;
/// Tether height (chest height of the player capsule, chosen).
const TETHER_Y: f32 = 1.0;
/// Placeholder tether line thickness (y; chosen: thick enough to tell two colours apart at the usual camera distance).
const TETHER_W: f32 = 0.22;
/// Placeholder waymark column: radius and height (y), and the size of its letter pastille (UI px); chosen.
const WAYMARK_COLUMN_R: f32 = 0.3;
const WAYMARK_COLUMN_H: f32 = 3.0;
const WAYMARK_PASTILLE: f32 = 34.0;

#[derive(Component)]
pub struct Tag3d {
    /// world point the tag follows
    pub at: Vec3,
    /// screen offset (px) of the tag's top-left corner from that point
    pub offset: Vec2,
    /// visibility decided by `sync` (cast bars), not by `place_tags`
    pub managed: bool,
}

#[derive(Component)]
pub struct CastFill;

/// The debug view (F3, `--debug-draw`): off by default, the game shows none of the [`DebugAid`]s.
#[derive(Resource, Default)]
pub struct DebugDraw {
    pub on: bool,
    init: bool,
}

impl DebugDraw {
    pub fn toggle(&mut self) {
        self.on = !self.on;
        info!("XIVSIM_DEBUG_DRAW {}", if self.on { "on" } else { "off" });
    }
}

/// A drawing the game does not show (placeholder or debug aid): hidden unless [`DebugDraw::on`]. `managed`: another
/// system decides its visibility while the debug view is on (cast bars, bait previews, telegraph shapes); the debug
/// switch only forces it hidden when off. Screen tags ([`Tag3d`] not managed) follow the switch in [`place_tags`].
#[derive(Component)]
pub struct DebugAid {
    pub managed: bool,
}

/// The placeholder capsule of a player or NPC (child of its root): `actors` hides it once the game model is shown and
/// parents the model to the same root; it stays visible when the model cannot be loaded.
#[derive(Component)]
pub struct Placeholder(pub EntityRef);

struct PlayerVis {
    root: Entity,
    body: Entity,
    tag: Entity,
    dead: bool,
}

struct NpcVis {
    root: Entity,
    tag: Entity,
    bar: Entity,
    fill: Entity,
}

// Key the cached geometry by the same f32 dimensions passed to the renderer.
// The bearing and position belong to the instance transform.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ShapeKey {
    Circle(u32),
    Cone(u32, u32),
    Rect(u32, u32),
    Donut(u32, u32),
}

impl From<Shape> for ShapeKey {
    fn from(shape: Shape) -> Self {
        let dim = |v: f64| (v as f32).to_bits();
        match shape {
            Shape::Circle { r } => Self::Circle(dim(r)),
            Shape::Cone { r, angle_deg } => Self::Cone(dim(r), dim(angle_deg)),
            Shape::Rect { length, width } => Self::Rect(dim(length), dim(width)),
            Shape::Donut { inner, outer } => Self::Donut(dim(inner), dim(outer)),
        }
    }
}

type AidMeshKey = (ShapeKey, [u32; 4], bool, u8);

#[derive(Resource, Default)]
pub struct Drawn {
    phase: Option<u8>,
    statics: Vec<Entity>,
    players: BTreeMap<Slot, PlayerVis>,
    npcs: BTreeMap<NpcId, NpcVis>,
    telegraphs: BTreeMap<u64, Entity>,
    baits: BTreeMap<u64, Entity>,
    tethers: Vec<Entity>,
    tether_ids: Vec<u32>,
    nav: Vec<Entity>,
    ghost: Option<(Entity, Entity)>,
    mats: BTreeMap<String, Handle<StandardMaterial>>,
    shape_meshes: BTreeMap<ShapeKey, Handle<Mesh>>,
    aid_meshes: BTreeMap<AidMeshKey, Option<Handle<Mesh>>>,
    aid_material: Option<Handle<StandardMaterial>>,
    aid_preset: u8,
    /// theme keys already reported (XIVSIM_GAP / XIVSIM_DEBUG_ONLY log lines)
    gap_logged: std::collections::BTreeSet<String>,
}

impl Drawn {
    pub fn entity_count(&self) -> usize {
        self.statics.len()
            + self.players.len() * 3
            + self.npcs.len() * 4
            + self.telegraphs.len()
            + self.baits.len()
            + self.tethers.len()
            + self.nav.len()
            + self.ghost.map(|_| 2).unwrap_or(0)
    }

    fn mat(&mut self, mats: &mut Assets<StandardMaterial>, rgba: [f32; 4], unlit: bool) -> Handle<StandardMaterial> {
        let key = format!("{:?}{unlit}", rgba);
        self.mats
            .entry(key)
            .or_insert_with(|| {
                mats.add(StandardMaterial {
                    base_color: Color::srgba(rgba[0], rgba[1], rgba[2], rgba[3]),
                    unlit,
                    alpha_mode: if rgba[3] < 1.0 { AlphaMode::Blend } else { AlphaMode::Opaque },
                    cull_mode: None,
                    double_sided: true,
                    perceptual_roughness: 1.0,
                    ..default()
                })
            })
            .clone()
    }

    fn shape_mesh(&mut self, meshes: &mut Assets<Mesh>, shape: &Shape) -> Handle<Mesh> {
        let key = ShapeKey::from(*shape);
        self.shape_meshes.entry(key).or_insert_with(|| meshes.add(flat_mesh(shape_geometry(shape), 0.0))).clone()
    }

    fn aid_mesh(&mut self, meshes: &mut Assets<Mesh>, shape: Shape, rgba: [f32; 4], flash: bool) -> Option<Handle<Mesh>> {
        let key = (ShapeKey::from(shape), rgba.map(f32::to_bits), flash, self.aid_preset);
        if let Some(mesh) = self.aid_meshes.get(&key) {
            return mesh.clone();
        }
        // The entities hold their own handles, so clearing the cache can only release unused meshes.
        if self.aid_meshes.len() >= 128 {
            self.aid_meshes.clear();
        }
        let mesh = telegraph_aid_mesh(shape, aid_palette(rgba, flash, self.aid_preset)).map(|mesh| meshes.add(mesh));
        self.aid_meshes.insert(key, mesh.clone());
        mesh
    }
}

/// Role colours of the party list (placeholder: tank blue, healer green, DPS red, the game's role colours).
fn role_rgb(s: Slot) -> [f32; 3] {
    match s {
        Slot::T1 | Slot::T2 => [0.25, 0.4, 0.9],
        Slot::H1 | Slot::H2 => [0.25, 0.75, 0.3],
        _ => [0.85, 0.25, 0.25],
    }
}

fn theme(map: &BTreeMap<String, [f64; 4]>, key: &str, fallback: [f32; 4]) -> [f32; 4] {
    map.get(key).map(|c| [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32]).unwrap_or(fallback)
}

/// Fallback telegraph colour = SEQ:687 AOE_COLOR (also `theme.toml` `aoe`).
const AOE: [f32; 4] = [1.0, 0.45, 0.15, 0.6];

fn aid_palette([r, g, b, a]: [f32; 4], flash: bool, preset: u8) -> [[f32; 4]; 4] {
    let rgb = match preset {
        2 if b > r => [0.20, 0.65, 1.0],
        2 => [1.0, 0.53, 0.09],
        _ => [r, g, b],
    };
    let (mut opacity, white_mix) = if flash {
        ([0.28, 0.46, 0.75, 0.94], [0.12, 0.27, 0.56, 0.78])
    } else {
        ([0.10, 0.26, 0.61, 0.90], [0.0, 0.07, 0.28, 0.50])
    };
    if preset == 1 {
        opacity = opacity.map(|x: f32| (x * 1.4).min(1.0));
    } else if preset == 0 {
        // Preserve a pack's ability to disable the guide with zero alpha.
        opacity = opacity.map(|x| x * (0.72 + 0.28 * a.clamp(0.0, 1.0)) * (a / 0.1).clamp(0.0, 1.0));
    }
    std::array::from_fn(|i| {
        let [r, g, b] = rgb.map(|x| x + (1.0 - x) * white_mix[i]);
        Color::srgba(r, g, b, opacity[i]).to_linear().to_f32_array()
    })
}

/// A screen text following a world point (centred 260 px box; `offset_y` from the point, px).
fn spawn_tag(commands: &mut Commands, size: f32, color: Color, text: String, at: Vec3, offset_y: f32) -> Entity {
    commands
        .spawn((
            Node { position_type: PositionType::Absolute, width: Val::Px(260.0), ..default() },
            Text::new(text),
            super::fonts::font_weighted(super::fonts::Face::Text, size, 500),
            TextColor(color),
            TextLayout::justify(Justify::Center),
            Tag3d { at, offset: Vec2::new(-130.0, offset_y), managed: false },
            Visibility::Hidden,
        ))
        .id()
}

/// Mirrors the view. Spawns on first sight, updates transforms every frame, despawns what left the view.
#[allow(clippy::too_many_arguments)]
pub fn sync(
    mut commands: Commands,
    shown: Res<Shown>,
    st: Option<Res<Static>>,
    opts: Res<super::Opts>,
    mut drawn: ResMut<Drawn>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut tfs: Query<&mut Transform>,
    mut texts: Query<&mut Text>,
    mut tags: Query<&mut Tag3d>,
    mut nodes: Query<&mut Node>,
    mut vis: Query<&mut Visibility>,
    mut costs: ResMut<Costs>,
    mut debug: ResMut<DebugDraw>,
    ph: Res<super::placeholders::PhData>,
    settings: Option<Res<UiSettings>>,
) {
    let t0 = bevy::platform::time::Instant::now();
    if !debug.init {
        debug.init = true;
        debug.on = opts.0.debug_draw;
    }
    let (Some(st), Some(v)) = (st, &shown.view) else { return };
    let debug_nav = opts.0.debug_nav;
    let d = &mut *drawn;
    // telegraphs shown last frame although no game effect stands for them: logged once per theme key (the list of
    // fallbacks still drawn by default, docs/night/game-look.md)
    for t in &v.telegraphs {
        if let Some(e) = d.telegraphs.get(&t.seq) {
            if vis.get(*e).is_ok_and(|x| *x != Visibility::Hidden) && !d.gap_logged.contains(&t.color) {
                d.gap_logged.insert(t.color.clone());
                info!("XIVSIM_GAP telegraph {:?} ({:?}, flash {}, stand-in of {:?}): training aid visible", t.color, t.owner, t.flash, t.standin_of);
            }
        }
    }

    // --- static layer of the phase: floor, death wall, waymarks -----------------------------------------------------
    if d.phase != Some(v.phase) {
        for e in d.statics.drain(..) {
            commands.entity(e).despawn();
        }
        d.phase = Some(v.phase);
        let arena = st.defs.phases.get(v.phase as usize).map(|p| p.arena).unwrap_or(st.defs.arena);
        let r = arena.shape.half_extent() as f32;
        let c = to_world(arena.center, 0.0);
        // outer ground, then the arena disc (game floor colours are not reproduced: placeholder greys)
        let outer = d.mat(&mut mats, [0.09, 0.09, 0.1, 1.0], false);
        let floor = d.mat(&mut mats, [0.32, 0.31, 0.29, 1.0], false);
        d.statics.push(
            commands
                .spawn((
                    Mesh3d(meshes.add(Plane3d::default().mesh().size(400.0, 400.0))),
                    MeshMaterial3d(outer),
                    Transform::from_xyz(0.0, -0.02, 0.0),
                    super::arena::PlaceholderFloor,
                ))
                .id(),
        );
        d.statics.push(
            commands
                .spawn((
                    Mesh3d(meshes.add(match arena.shape {
                        ArenaShape::Circle { .. } => flat_mesh(super::shapes::sector(r, 360.0), 0.0),
                        ArenaShape::Square { .. } => Plane3d::default().mesh().size(2.0 * r, 2.0 * r).build(),
                    })),
                    MeshMaterial3d(floor),
                    Transform::from_translation(c),
                    super::arena::PlaceholderFloor,
                ))
                .id(),
        );
        // The visible trim and any crossing penalty are independent. A real level
        // effect still takes priority when the pack starts one.
        let tint = st.pack.theme.telegraph.get("arena_edge").copied();
        if arena.deathwall != DeathwallMode::Off || tint.is_some() {
            let wall = if tint.is_some() {
                mats.add(StandardMaterial { unlit: true, alpha_mode: AlphaMode::Blend, cull_mode: None, ..default() })
            } else {
                d.mat(&mut mats, [0.85, 0.12, 0.1, 0.85], true)
            };
            d.statics.push(
                commands
                    .spawn((
                        Mesh3d(meshes.add(border::mesh(arena.shape, WALL_W, tint))),
                        MeshMaterial3d(wall),
                        // Clear the uneven stones of the square courtyard.
                        Transform::from_translation(c + Vec3::Y * 0.085),
                        NotShadowCaster,
                        bevy::light::NotShadowReceiver,
                        // fx hides it while the level's border effect plays (docs/tech/vfx-in-fight.md)
                        super::fx::DeathWallShape,
                    ))
                    .id(),
            );
        }
        // compass ticks: 8 short marks inside the edge, north one longer (orientation check on screenshots; debug aid,
        // the game draws none)
        let tick_mat = d.mat(&mut mats, [0.9, 0.9, 0.9, 0.6], true);
        for i in 0..8 {
            let b = i as f64 * 45.0;
            let len = if i == 0 { 2.0 } else { 0.8 };
            let m = meshes.add(flat_mesh(shape_geometry(&Shape::Rect { length: len, width: 0.15 }), 0.0));
            let reach = match arena.shape {
                ArenaShape::Square { .. } if i % 2 == 1 => r * std::f32::consts::SQRT_2,
                _ => r,
            };
            let at = c + super::shapes::bearing_vec(b) * (reach - 0.2);
            d.statics.push(
                commands
                    .spawn((
                        Mesh3d(m),
                        MeshMaterial3d(tick_mat.clone()),
                        NotShadowCaster,
                        Transform::from_translation(at + Vec3::Y * Y_FLOOR_MARK).with_rotation(bearing_rot(b + 180.0)),
                        DebugAid { managed: false },
                        Visibility::Hidden,
                    ))
                    .id(),
            );
        }
        // waymarks (waymarks/<strat>.json): coloured discs with their letter
        for (wi, w) in st.waymarks(v.phase).iter().enumerate() {
            let rgb = super::load::waymark_rgb(w.label);
            let m = d.mat(&mut mats, [rgb[0], rgb[1], rgb[2], 0.55], true);
            let mesh = if w.label.chars().all(|c| c.is_ascii_digit()) {
                meshes.add(flat_mesh(shape_geometry(&Shape::Rect { length: 2.0, width: 2.0 }), 0.0))
            } else {
                meshes.add(flat_mesh(ring(0.8, 1.1, 48), 0.0))
            };
            let p = to_world(w.pos, 0.0) + Vec3::Y * (Y_FLOOR_MARK * 2.0);
            // squares are centred: the rect mesh starts at its origin, shift by half its length
            let p = if w.label.chars().all(|c| c.is_ascii_digit()) { p + Vec3::Z * 1.0 } else { p };
            // fx hides it while the game's field-marker effect plays (docs/tech/vfx-in-fight.md)
            d.statics.push(commands.spawn((Mesh3d(mesh), MeshMaterial3d(m), Transform::from_translation(p), NotShadowCaster, super::fx::WaymarkShape(wi))).id());
            // a thin translucent column in the marker's colour, with its letter / number above it: the letter is white on a
            // dark pastille rimmed in the marker's colour (readable whatever the colour, the floor or the light). Column and
            // pastille are part of the placeholder: shown and hidden with the disc by fx (managed, not by place_tags)
            let col_m = d.mat(&mut mats, [rgb[0], rgb[1], rgb[2], 0.4], true);
            let col_e = commands
                .spawn((
                    Mesh3d(meshes.add(Cylinder::new(WAYMARK_COLUMN_R, WAYMARK_COLUMN_H))),
                    MeshMaterial3d(col_m),
                    NotShadowCaster,
                    Transform::from_translation(to_world(w.pos, WAYMARK_COLUMN_H as f64 * 0.5)),
                    super::fx::WaymarkShape(wi),
                ))
                .id();
            d.statics.push(col_e);
            let top = to_world(w.pos, WAYMARK_COLUMN_H as f64 + 0.35);
            let tag = commands
                .spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        width: Val::Px(WAYMARK_PASTILLE),
                        height: Val::Px(WAYMARK_PASTILLE),
                        border: UiRect::all(Val::Px(3.0)),
                        border_radius: BorderRadius::MAX,
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.04, 0.04, 0.06, 0.85)),
                    BorderColor::all(Color::srgb(rgb[0], rgb[1], rgb[2])),
                    Tag3d { at: top, offset: Vec2::splat(-WAYMARK_PASTILLE * 0.5), managed: true },
                    GlobalZIndex(35),
                    Visibility::Inherited,
                    super::fx::WaymarkShape(wi),
                ))
                .with_child((Text::new(w.label.to_string()), super::fonts::font_weighted(super::fonts::Face::Text, 20.0, 700), TextColor(Color::WHITE)))
                .id();
            d.statics.push(tag);
        }
    }

    // --- players ------------------------------------------------------------------------------------------------------
    for p in &v.players {
        if !d.players.contains_key(&p.slot) {
            let rgb = role_rgb(p.slot);
            let body_m = d.mat(&mut mats, [rgb[0], rgb[1], rgb[2], 1.0], false);
            let face_m = d.mat(&mut mats, [1.0, 1.0, 1.0, 0.9], true);
            let caps = meshes.add(Capsule3d::new(PLAYER_R, PLAYER_H - 2.0 * PLAYER_R));
            let tri = meshes.add(flat_mesh(shape_geometry(&Shape::Cone { r: 1.0, angle_deg: 40.0 }), 0.0));
            let mut body = Entity::PLACEHOLDER;
            let root = commands
                .spawn((Transform::default(), Visibility::default()))
                .with_children(|c| {
                    // the capsule is the fallback body (hidden by `actors` once the game model is shown)
                    body = c
                        .spawn((Mesh3d(caps), MeshMaterial3d(body_m), Transform::from_xyz(0.0, PLAYER_H * 0.5, 0.0), Placeholder(EntityRef::Player(p.slot))))
                        .id();
                    // facing indicator on the ground, from the capsule edge forward (model forward = -Z): debug aid
                    c.spawn((Mesh3d(tri), MeshMaterial3d(face_m), Transform::from_xyz(0.0, Y_FACING, 0.0), DebugAid { managed: false }, Visibility::Hidden));
                })
                .id();
            let light = Color::srgb(rgb[0] * 0.5 + 0.5, rgb[1] * 0.5 + 0.5, rgb[2] * 0.5 + 0.5);
            let tag = spawn_tag(&mut commands, 14.0, light, String::new(), Vec3::ZERO, -18.0);
            commands.entity(tag).insert(DebugAid { managed: false });
            d.players.insert(p.slot, PlayerVis { root, body, tag, dead: false });
        }
        let (root, body, was_dead) = {
            let pv = &d.players[&p.slot];
            (pv.root, pv.body, pv.dead)
        };
        let drawn = super::party::drawn_pos(v, p);
        if let Ok(mut tf) = tfs.get_mut(root) {
            *tf = Transform::from_translation(to_world(drawn, p.y)).with_rotation(bearing_rot(p.face.unwrap_or(0.0)));
        }
        if was_dead == p.alive {
            // dead: grey capsule; alive again (rewind): role colour
            let rgb = if p.alive { role_rgb(p.slot) } else { [0.25, 0.25, 0.25] };
            let h = d.mat(&mut mats, [rgb[0], rgb[1], rgb[2], 1.0], false);
            commands.entity(body).insert(MeshMaterial3d(h));
            d.players.get_mut(&p.slot).unwrap().dead = !p.alive;
        }
        let pv = &d.players[&p.slot];
        let label = player_label(&st, v, p, shown.seat);
        set_tag(&mut texts, &mut tags, pv.tag, label, to_world(drawn, p.y + PLAYER_H as f64 + 0.3));
    }

    // --- NPCs ---------------------------------------------------------------------------------------------------------
    let live: Vec<NpcId> = v.npcs.iter().filter(|n| n.visible).map(|n| n.id).collect();
    let gone: Vec<NpcId> = d.npcs.keys().filter(|k| !live.contains(k)).copied().collect();
    for k in gone {
        let n = d.npcs.remove(&k).unwrap();
        for e in [n.root, n.tag, n.bar] {
            commands.entity(e).despawn();
        }
    }
    for n in v.npcs.iter().filter(|n| n.visible) {
        if !d.npcs.contains_key(&n.id) {
            let def = st.defs.npc_defs.get(&n.def);
            let height = def.map(|d| d.height).unwrap_or(2.0) as f32;
            let color = def.and_then(|d| d.color.as_deref()).map(|c| theme(&st.pack.theme.npc, c, [0.7, 0.7, 0.7, 1.0])).unwrap_or([0.7, 0.7, 0.7, 1.0]);
            let r = (n.hitbox as f32).max(0.05);
            let body_m = d.mat(&mut mats, [color[0], color[1], color[2], 0.35], false);
            let ring_m = d.mat(&mut mats, [color[0], color[1], color[2], 0.9], true);
            let face_m = d.mat(&mut mats, [1.0, 0.95, 0.6, 0.9], true);
            // fallback body: a cylinder of the hitbox's footprint (the game's radius, not a sphere) and the pack's height,
            // with its footprint ring and a wedge showing where it faces; all three go once the game model is shown
            let caps = meshes.add(Cylinder::new(r, height.max(0.1)));
            let hit_ring = meshes.add(flat_mesh(ring((r - 0.12).max(0.0), r, 64), 0.0));
            let nose = meshes.add(flat_mesh(shape_geometry(&Shape::Cone { r: (r + 1.0).max(1.5) as f64, angle_deg: 20.0 }), 0.0));
            let cap_y = height.max(0.1) * 0.5;
            let me = Placeholder(EntityRef::Npc(n.id));
            let root = commands
                .spawn((Transform::default(), Visibility::default()))
                .with_children(|c| {
                    // the cylinder is the fallback body (hidden once the game model or the model effect is shown)
                    c.spawn((Mesh3d(caps), MeshMaterial3d(body_m), Transform::from_xyz(0.0, cap_y, 0.0), Placeholder(me.0)));
                    c.spawn((Mesh3d(hit_ring), MeshMaterial3d(ring_m), Transform::from_xyz(0.0, Y_FACING, 0.0), Placeholder(me.0)));
                    c.spawn((Mesh3d(nose), MeshMaterial3d(face_m), Transform::from_xyz(0.0, Y_FACING + 0.005, 0.0), Placeholder(me.0)));
                })
                .id();
            let tag = spawn_tag(&mut commands, 15.0, Color::srgb(1.0, 0.9, 0.7), String::new(), Vec3::ZERO, -20.0);
            commands.entity(tag).insert(DebugAid { managed: false });
            // cast bar: a dark frame with a fill (width = progress), above the name
            let mut fill = Entity::PLACEHOLDER;
            let bar = commands
                .spawn((
                    Node { position_type: PositionType::Absolute, width: Val::Px(140.0), height: Val::Px(8.0), ..default() },
                    BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.7)),
                    Tag3d { at: Vec3::ZERO, offset: Vec2::new(-70.0, -32.0), managed: true },
                    Visibility::Hidden,
                    DebugAid { managed: true },
                ))
                .with_children(|c| {
                    fill = c
                        .spawn((Node { width: Val::Percent(0.0), height: Val::Percent(100.0), ..default() }, BackgroundColor(Color::srgb(1.0, 0.7, 0.2)), CastFill))
                        .id();
                })
                .id();
            d.npcs.insert(n.id, NpcVis { root, tag, bar, fill });
        }
        let nv = &d.npcs[&n.id];
        if let Ok(mut tf) = tfs.get_mut(nv.root) {
            *tf = Transform::from_translation(to_world(n.pos, n.y)).with_rotation(bearing_rot(n.face));
        }
        let height = st.defs.npc_defs.get(&n.def).map(|d| d.height).unwrap_or(2.0).max(2.0 * n.hitbox);
        let head = to_world(n.pos, n.y + height + 0.5);
        set_tag(&mut texts, &mut tags, nv.tag, npc_label(&st, v, n), head);
        // cast bar
        let progress = n.cast.as_ref().filter(|c| c.bar && c.cast_s > 0.0).map(|c| {
            ((v.phase_tick.saturating_sub(c.start_tick)) as f64 / 60.0 / c.cast_s).clamp(0.0, 1.0)
        });
        if let Ok(mut t) = tags.get_mut(nv.bar) {
            t.at = head;
        }
        if let Ok(mut vv) = vis.get_mut(nv.bar) {
            *vv = if progress.is_some() { Visibility::Inherited } else { Visibility::Hidden };
        }
        if let (Some(pr), Ok(mut node)) = (progress, nodes.get_mut(nv.fill)) {
            node.width = Val::Percent((pr * 100.0) as f32);
        }
    }

    // --- telegraphs (casts and resolved hits) -------------------------------------------------------------------------
    let preset = settings.map_or(0, |s| match s.telegraph_preset {
        p @ (1 | 2) => p,
        _ => 0,
    });
    let preset_changed = d.aid_preset != preset;
    d.aid_preset = preset;
    let seqs: Vec<u64> = v.telegraphs.iter().map(|t| t.seq).collect();
    d.telegraphs.retain(|s, e| {
        let keep = seqs.contains(s);
        if !keep {
            commands.entity(*e).despawn();
        }
        keep
    });
    for t in &v.telegraphs {
        let entity = d.telegraphs.get(&t.seq).copied();
        if entity.is_some() && !preset_changed {
            continue;
        }
        let mut rgba = theme(&st.pack.theme.telegraph, &t.color, AOE);
        if t.color == "aoe" && rgba[0] > 2.0 * rgba[1] && rgba[0] > 2.0 * rgba[2] {
            rgba = [1.0, 0.48, 0.14, rgba[3]];
        }
        let Some(mesh) = d.aid_mesh(&mut meshes, t.shape, rgba, t.flash) else { continue };
        if let Some(e) = entity {
            commands.entity(e).insert(Mesh3d(mesh));
            continue;
        }
        let m = d.aid_material.get_or_insert_with(|| {
            mats.add(StandardMaterial { unlit: true, alpha_mode: AlphaMode::Blend, cull_mode: None, ..default() })
        }).clone();
        let ec = commands.spawn((
            Mesh3d(mesh),
            MeshMaterial3d(m),
            // Training overlays must stay out of depth-only shadow passes.
            NotShadowCaster,
            Transform::from_translation(to_world(t.origin, Y_TELEGRAPH as f64)).with_rotation(bearing_rot(t.bearing)),
            // fx hides the shape while the game's omen effect stands for it (docs/tech/vfx-in-fight.md)
            super::fx::TelegraphShape(t.seq),
        ));
        let e = ec.id();
        d.telegraphs.insert(t.seq, e);
    }

    // --- bait previews: on whoever `pick` names now, from `origin` towards them (SEQ:766-783) ------------------------
    let seqs: Vec<u64> = v.baits.iter().map(|b| b.seq).collect();
    d.baits.retain(|s, e| {
        let keep = seqs.contains(s);
        if !keep {
            commands.entity(*e).despawn();
        }
        keep
    });
    for b in &v.baits {
        let e = match d.baits.get(&b.seq) {
            Some(e) => *e,
            None => {
                let rgba = theme(&st.pack.theme.telegraph, &b.color, AOE);
                let m = d.mat(&mut mats, rgba, true);
                let mesh = d.shape_mesh(&mut meshes, &b.shape);
                // The game shows nothing before the bait resolves. Keep this preview in the debug view.
                let e = commands.spawn((Mesh3d(mesh), MeshMaterial3d(m), NotShadowCaster, Transform::default(), Visibility::Hidden, DebugAid { managed: true })).id();
                d.baits.insert(b.seq, e);
                e
            }
        };
        let target = b.last_pick.and_then(|s| v.players.iter().find(|p| p.slot == s)).map(|p| p.pos);
        let placed = target.map(|tp| {
            let at = b.last_origin.unwrap_or(tp);
            let bearing = match b.last_origin {
                Some(o) if tp.distance(o) > 0.01 / 2.3 => xivsim_sim_core::geom::bearing_of(tp - o),
                _ => 0.0,
            };
            (at, bearing)
        });
        if let Ok(mut vv) = vis.get_mut(e) {
            *vv = if placed.is_some() { Visibility::Inherited } else { Visibility::Hidden };
        }
        if let (Some((at, bearing)), Ok(mut tf)) = (placed, tfs.get_mut(e)) {
            *tf = Transform::from_translation(to_world(at, Y_BAIT as f64)).with_rotation(bearing_rot(bearing));
        }
    }

    // --- tethers -------------------------------------------------------------------------------------------------------
    let pos_of = |r: &EntityRef| -> Option<Vec3> {
        match r {
            EntityRef::Player(s) => v.players.iter().find(|p| p.slot == *s).map(|p| to_world(super::party::drawn_pos(v, p), p.y + TETHER_Y as f64)),
            EntityRef::Npc(id) => v.npcs.iter().find(|n| n.id == *id).map(|n| to_world(n.pos, n.y + TETHER_Y as f64)),
        }
    };
    while d.tethers.len() > v.tethers.len() {
        let e = d.tethers.pop().unwrap();
        d.tether_ids.pop();
        commands.entity(e).despawn();
    }
    while d.tethers.len() < v.tethers.len() {
        // light grey until its id's colour is known (a neutral line, never one of the pack's colours); opaque and unlit
        let m = d.mat(&mut mats, [0.8, 0.8, 0.8, 1.0], true);
        // fx hides the line while the game's Channeling effect of tether i plays (docs/tech/vfx-in-fight.md)
        let e = commands
            .spawn((Mesh3d(meshes.add(Cuboid::new(TETHER_W, TETHER_W, 1.0))), MeshMaterial3d(m), NotShadowCaster, Transform::default(), super::fx::TetherShape(d.tethers.len())))
            .id();
        d.tethers.push(e);
        d.tether_ids.push(u32::MAX);
    }
    for (i, t) in v.tethers.iter().enumerate() {
        // the line takes the colour of its tether id in the pack's placeholders (the game's colour, computed from its files)
        if d.tether_ids[i] != t.tether {
            d.tether_ids[i] = t.tether;
            if let Some(c) = ph.tether_color(t.tether) {
                // opaque and unlit: the colour on screen is the colour of the data, whatever the light
                let m = d.mat(&mut mats, [c[0], c[1], c[2], 1.0], true);
                commands.entity(d.tethers[i]).insert(MeshMaterial3d(m));
            } else {
                let m = d.mat(&mut mats, [0.8, 0.8, 0.8, 1.0], true);
                commands.entity(d.tethers[i]).insert(MeshMaterial3d(m));
            }
        }
        let (Some(a), Some(b)) = (pos_of(&t.src), pos_of(&t.tgt)) else { continue };
        if let Ok(mut tf) = tfs.get_mut(d.tethers[i]) {
            let len = (b - a).length().max(0.01);
            *tf = Transform::from_translation((a + b) * 0.5).looking_at(b, Vec3::Y).with_scale(Vec3::new(1.0, 1.0, len));
            if (b - a).normalize_or_zero().abs_diff_eq(Vec3::Y, 1e-4) {
                *tf = Transform::from_translation((a + b) * 0.5);
            }
        }
    }

    // --- debug layer (--debug-nav): bot destinations and avoid zones ----------------------------------------------------
    if debug_nav {
        let mut want: Vec<(Vec3, f32)> = v
            .players
            .iter()
            .filter(|p| p.pilot == Pilot::Bot)
            .filter_map(|p| p.destination.map(|d| (to_world(d, Y_BAIT as f64), 0.25)))
            .collect();
        want.extend(v.avoid_zones.iter().map(|z| (to_world(z.center, Y_BAIT as f64), z.r as f32)));
        while d.nav.len() > want.len() {
            let e = d.nav.pop().unwrap();
            commands.entity(e).despawn();
        }
        while d.nav.len() < want.len() {
            let m = d.mat(&mut mats, [1.0, 1.0, 1.0, 0.5], true);
            let e = commands.spawn((Mesh3d(meshes.add(flat_mesh(ring(0.9, 1.0, 48), 0.0))), MeshMaterial3d(m), NotShadowCaster, Transform::default())).id();
            d.nav.push(e);
        }
        for (i, (at, r)) in want.iter().enumerate() {
            if let Ok(mut tf) = tfs.get_mut(d.nav[i]) {
                *tf = Transform::from_translation(*at).with_scale(Vec3::new(*r, 1.0, *r));
            }
        }
    }

    // --- strat ghost of the local seat -----------------------------------------------------------------------------------
    let ghost = shown.seat.and_then(|s| v.players.iter().find(|p| p.slot == s)).and_then(|p| p.ghost);
    match (ghost, d.ghost) {
        (Some(g), None) => {
            let m = d.mat(&mut mats, [0.4, 1.0, 0.9, 0.35], true);
            let e = commands
                .spawn((
                    Mesh3d(meshes.add(flat_mesh(ring(0.35, 0.6, 32), 0.0))),
                    MeshMaterial3d(m),
                    NotShadowCaster,
                    Transform::from_translation(to_world(g, Y_BAIT as f64)),
                    DebugAid { managed: false },
                    Visibility::Hidden,
                ))
                .id();
            let tag = spawn_tag(&mut commands, 12.0, Color::srgb(0.4, 1.0, 0.9), st.tr("ui-game-ghost", vec![]), to_world(g, 0.2), 4.0);
            commands.entity(tag).insert(DebugAid { managed: false });
            d.ghost = Some((e, tag));
        }
        (None, Some((e, tag))) => {
            commands.entity(e).despawn();
            commands.entity(tag).despawn();
            d.ghost = None;
        }
        (Some(g), Some((e, tag))) => {
            if let Ok(mut tf) = tfs.get_mut(e) {
                tf.translation = to_world(g, Y_BAIT as f64);
            }
            if let Ok(mut t) = tags.get_mut(tag) {
                t.at = to_world(g, 0.2);
            }
        }
        (None, None) => {}
    }
    costs.sync_us = t0.elapsed().as_micros() as u64;
}

fn set_tag(texts: &mut Query<&mut Text>, tags: &mut Query<&mut Tag3d>, e: Entity, s: String, at: Vec3) {
    if let Ok(mut t) = texts.get_mut(e) {
        if t.0 != s {
            t.0 = s;
        }
    }
    if let Ok(mut t) = tags.get_mut(e) {
        t.at = at;
    }
}

/// Head markers and visual markers on an entity (text tags: the game icons are not drawn yet).
fn markers(st: &Static, v: &WorldView, who: EntityRef) -> Vec<String> {
    v.headmarkers
        .iter()
        .filter(|h| h.tgt == who)
        .map(|h| match (&h.icon, &h.marker) {
            (Some(id), _) => st.tr("ui-game-headmarker", vec![("id", TextArg::Int(*id as i64))]),
            (None, Some(m)) => st.tr("ui-game-marker", vec![("name", TextArg::Raw(m.clone()))]),
            (None, None) => String::new(),
        })
        .collect()
}

/// Status names with their remaining time (the party list's icon timer: run clock, `Status::elapsed`).
pub fn status_texts(st: &Static, v: &WorldView, statuses: &[xivsim_sim_core::Status]) -> Vec<String> {
    statuses
        .iter()
        .map(|s| {
            let name = if s.sid > 0 { st.loc.game_name(&st.lang, GameRef { sheet: GameSheet::Status, id: s.sid }) } else { s.name.clone() };
            let name = if s.stacks > 1 { format!("{name} x{}", s.stacks) } else { name };
            if s.duration > 0.0 && s.duration < 3600.0 {
                let left = (s.duration - s.elapsed(v.run_tick) as f64 / 60.0).max(0.0);
                st.tr("ui-game-status", vec![("name", TextArg::Raw(name)), ("left", TextArg::Num { value: left, decimals: 0 })])
            } else {
                st.tr("ui-game-status-forever", vec![("name", TextArg::Raw(name))])
            }
        })
        .collect()
}

fn player_label(st: &Static, v: &WorldView, p: &PlayerView, seat: Option<Slot>) -> String {
    let mut lines = vec![st.role_short(p.slot)];
    if seat == Some(p.slot) {
        lines[0] = format!("{} {}", lines[0], st.tr("ui-game-you", vec![]));
    }
    let m = markers(st, v, EntityRef::Player(p.slot));
    if !m.is_empty() {
        lines.push(m.join(" "));
    }
    let s = status_texts(st, v, &p.statuses);
    if !s.is_empty() {
        lines.push(s.join(" | "));
    }
    if p.pilot == Pilot::Human && seat != Some(p.slot) {
        // another human (multiplayer later)
    }
    lines.join("\n")
}

/// Display name of an NPC (its label, the game's BNpcName, or the pack's name key).
pub fn npc_name(st: &Static, n: &NpcView) -> String {
    match &n.label {
        Some(t) => st.text(t),
        None if n.name_id > 0 => st.loc.game_name(&st.lang, GameRef { sheet: GameSheet::BNpcName, id: n.name_id }),
        None => st.defs.npc_defs.get(&n.def).and_then(|d| d.name.clone()).map(|k| st.tr(&k, vec![])).unwrap_or_else(|| n.def.clone()),
    }
}

fn npc_label(st: &Static, v: &WorldView, n: &NpcView) -> String {
    let mut lines = vec![npc_name(st, n)];
    if let Some(c) = &n.cast {
        if c.bar {
            lines.push(st.loc.game_name(&st.lang, GameRef { sheet: GameSheet::Action, id: c.aid }));
        }
    }
    let m = markers(st, v, EntityRef::Npc(n.id));
    if !m.is_empty() {
        lines.push(m.join(" "));
    }
    let s = status_texts(st, v, &n.statuses);
    if !s.is_empty() {
        lines.push(s.join(" | "));
    }
    lines.join("\n")
}

/// Screen placement of the tags (after the camera moved this frame), then the debug switch: runs after every system
/// that sets the visibility of a placeholder (scene sync, fx `hide_covered`), so a debug aid stays hidden when the debug
/// view is off whatever those decided.
#[allow(clippy::type_complexity)]
pub fn place_tags(
    cam: Query<(&Camera, &GlobalTransform), With<super::control::GameCamera>>,
    mut q: Query<(&Tag3d, &mut Node, &mut Visibility, Has<DebugAid>)>,
    mut aids: Query<(&DebugAid, &mut Visibility), Without<Tag3d>>,
    shown: Res<Shown>,
    debug: Res<DebugDraw>,
    scale: Res<UiScale>,
    opts: Res<super::Opts>,
    drawn: Res<Drawn>,
    mut commands: Commands,
) {
    // `--isolate` (capture aid): nothing of the placeholder world is drawn (floor, death wall, waymarks and their letters,
    // telegraph shapes, baits, tethers): only the level and the one model stay, and the two renders of a matte agree
    if opts.0.isolate.is_some() {
        let all = drawn.statics.iter().chain(drawn.telegraphs.values()).chain(drawn.baits.values()).chain(drawn.tethers.iter());
        for e in all {
            if let Ok(mut c) = commands.get_entity(*e) {
                c.insert(Visibility::Hidden);
            }
        }
        for (_, _, mut vis, _) in &mut q {
            *vis = Visibility::Hidden;
        }
        for (_, mut vis) in &mut aids {
            *vis = Visibility::Hidden;
        }
        return;
    }
    let Ok((camera, gt)) = cam.single() else { return };
    // viewport logical px -> UI units (the interface's scale: without it a tag lands at 1/scale of its point's place)
    let k = 1.0 / scale.0.max(0.01);
    for (t, mut node, mut vis, aid) in &mut q {
        if shown.view.is_none() {
            continue;
        }
        match camera.world_to_viewport_with_depth(gt, t.at) {
            Ok(p) if p.z > 0.0 => {
                // (written only when it moved: an untouched node keeps Bevy from laying it out and measuring its text again)
                let (l, tp) = (Val::Px(p.x * k + t.offset.x), Val::Px(p.y * k + t.offset.y));
                if node.left != l {
                    node.left = l;
                }
                if node.top != tp {
                    node.top = tp;
                }
                if !t.managed && *vis == Visibility::Hidden && (debug.on || !aid) {
                    *vis = Visibility::Inherited;
                }
            }
            _ => {
                if !t.managed {
                    *vis = Visibility::Hidden;
                }
            }
        }
        if aid && !debug.on && *vis != Visibility::Hidden {
            *vis = Visibility::Hidden;
        }
    }
    for (a, mut vis) in &mut aids {
        let want = if debug.on { Visibility::Inherited } else { Visibility::Hidden };
        if (!a.managed || !debug.on) && *vis != want {
            *vis = want;
        }
    }
}

/// Frames a fallback must stay visible before it is reported (models and effect files load asynchronously: a capsule
/// or a tether line is shown for a moment while its game asset loads; 5 s at 60 Hz, chosen).
const FALLBACK_REPORT_FRAMES: u32 = 300;

/// Reports, once per kind, every fallback the default view keeps showing because the game asset that stands for it is
/// missing (`XIVSIM_GAP` log lines, the gap list of docs/night/game-look.md): a capsule without its model, a tether
/// line without its Channeling effect, a waymark disc without its field-marker effect, the death-wall ring without the
/// level's border effect, the placeholder floor without the level. Runs after every system that sets their visibility.
#[allow(clippy::type_complexity)]
pub fn report_fallbacks(
    q: Query<(
        Entity,
        &Visibility,
        Option<&Placeholder>,
        Has<super::fx::TetherShape>,
        Has<super::fx::WaymarkShape>,
        Has<super::fx::DeathWallShape>,
        Has<super::arena::PlaceholderFloor>,
        Has<Mesh3d>,
    )>,
    parents: Query<&ChildOf>,
    roots: Query<&Visibility>,
    mut seen: Local<BTreeMap<Entity, u32>>,
    mut logged: Local<std::collections::BTreeSet<String>>,
) {
    let mut alive = std::collections::BTreeSet::new();
    for (e, vis, ph, tether, waymark, wall, floor, mesh) in &q {
        if ph.is_none() && !tether && !(waymark && mesh) && !wall && !floor {
            continue;
        }
        // a capsule hides with its root (the NPC is not visible): only its own and its root's visibility count
        let root_hidden = parents.get(e).ok().and_then(|c| roots.get(c.parent()).ok()).is_some_and(|v| *v == Visibility::Hidden);
        if *vis == Visibility::Hidden || root_hidden {
            continue;
        }
        alive.insert(e);
        let n = seen.entry(e).or_insert(0);
        *n += 1;
        if *n != FALLBACK_REPORT_FRAMES {
            continue;
        }
        let kind = match (ph, tether, waymark && mesh, wall, floor) {
            (Some(p), ..) => format!("capsule {:?}", p.0),
            (_, true, ..) => "tether line (no Channeling effect)".to_string(),
            (_, _, true, ..) => "waymark disc (no field-marker effect)".to_string(),
            (_, _, _, true, _) => "death-wall ring (no border effect)".to_string(),
            (_, _, _, _, true) => "placeholder floor (no level)".to_string(),
            _ => continue,
        };
        if logged.insert(kind.clone()) {
            info!("XIVSIM_GAP fallback shown: {kind}");
        }
    }
    seen.retain(|e, _| alive.contains(e));
}
