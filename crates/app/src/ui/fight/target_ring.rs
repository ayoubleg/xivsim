//! Ground cursor for the current target. Its size follows the encounter hitbox, not the model or camera.
//! The mesh is a fallback while the selected game effect or its textures are unavailable.
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::prelude::*;
use xivsim_sim_core::EntityRef;

use super::{HudHidden, Targeting};
use crate::game::fx::FxState;
use crate::game::shapes::{bearing_rot, sector, to_world};
use crate::game::{Shown, Static};
use crate::ui::settings::UiSettings;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    Directional,
    Omni,
    Friend,
    Party,
}

// R32 140906bf0, 1407b5400 and 1403937d0. See docs/tech/ui-re/target-ring.md.
const DIRECTIONAL_DISREGARD: u32 = 3808;
const MIN_RADIUS: f64 = 0.5;
const FLOOR_OFFSET: f64 = 0.25;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cursor {
    Directional,
    Disregard,
    Omni,
    Disc,
    ClosedDisc,
}

impl Cursor {
    fn select(omni: bool, disregard: bool, disc: bool) -> Self {
        match (disc, omni || disregard, disregard) {
            (true, true, _) => Self::ClosedDisc,
            (true, false, _) => Self::Disc,
            (false, _, true) => Self::Disregard,
            (false, true, false) => Self::Omni,
            _ => Self::Directional,
        }
    }

    fn paths(self) -> [&'static str; 2] {
        match self {
            Self::Directional | Self::Disregard => ["vfx/common/eff/ui_tgl005a_o.avfx", "vfx/common/eff/ui_tgl005b_o.avfx"],
            Self::Omni => ["vfx/common/eff/ui_tgl002a_o.avfx", "vfx/common/eff/ui_tgl002b_o.avfx"],
            Self::Disc => ["vfx/common/eff/ui_tgl003a_o.avfx", "vfx/common/eff/ui_tgl003b_o.avfx"],
            Self::ClosedDisc => ["vfx/common/eff/ui_tgl004a_o.avfx", "vfx/common/eff/ui_tgl004b_o.avfx"],
        }
    }

    // Client FireTrigger numbers 2..5 are one-based. The runtime takes record indices.
    fn trigger(self, previous: Option<Self>) -> Option<i64> {
        match (previous, self) {
            (Some(Self::Directional), Self::Disregard) => Some(3),
            (Some(Self::Disregard), Self::Directional) => Some(4),
            (None, Self::Directional) => Some(1),
            (None, Self::Disregard) => Some(2),
            _ => None,
        }
    }
}

#[derive(Resource, Default)]
pub(crate) struct Selection(pub Option<Ring>);

pub(crate) struct Ring {
    style: Style,
    cursor: Cursor,
    previous: Option<Cursor>,
    pub target: EntityRef,
    pub pos: xivsim_sim_core::Vec2,
    pub y: f64,
    pub angle: f64,
    pub radius: f64,
}

impl Style {
    // Default NamePlateColor / NamePlateEdge bytes, in RGB order.
    // 140105b10 selects the class, 1401061d0 fills the palette, 1407b5400 divides by 255.
    fn palette(self) -> [[u8; 3]; 2] {
        match self {
            Self::Directional | Self::Omni => [[0xff, 0xbd, 0xbf], [0xa4, 0, 0]],
            Self::Friend => [[0xe9, 0xff, 0xe2], [0x2a, 0x5d, 0]],
            Self::Party => [[0xe8, 0xff, 0xfe], [0x08, 0x50, 0x98]],
        }
    }

    fn rgb(self, edge: bool) -> [f32; 3] {
        self.palette()[usize::from(edge)].map(|c| f32::from(c) / f32::from(u8::MAX))
    }
}

impl Ring {
    pub fn paths(&self) -> [&'static str; 2] {
        self.cursor.paths()
    }

    pub fn scale(&self) -> [f64; 3] {
        // 1407b63a0 limits only the vertical extent of the projector.
        [self.radius, self.radius.clamp(1.8, 4.0), self.radius]
    }

    pub fn apply(&self, effect: &mut xivsim_xvfx::instance::EffectInstance, path: &str, new: bool) {
        effect.color_multiplier = self.style.rgb(path == self.paths()[1]);
        if let Some(record) = self.cursor.trigger(if new { None } else { self.previous }) {
            effect.fire_trigger(record);
        }
    }
}

fn pose(shown: &Shown, st: &Static, fx: &FxState, target: EntityRef) -> Option<Ring> {
    let v = shown.view.as_ref()?;
    let (style, pos, y, angle, radius, omni, se_pack, statuses) = match target {
        EntityRef::Player(slot) => {
            let p = v.players.iter().find(|p| p.slot == slot && p.alive)?;
            (Style::Party, crate::game::party::drawn_pos(v, p), p.y, p.face.unwrap_or_default(),
                MIN_RADIUS, false, None, &p.statuses)
        }
        EntityRef::Npc(id) => {
            let n = v.npcs.iter().find(|n| n.id == id && n.visible && n.targetable)?;
            let entry = fx.ring_npc(n.oid);
            if entry.is_some_and(|e| e.hide_target_ring) {
                return None;
            }
            let omni = entry.is_some_and(|e| e.omnidirectional);
            let style = if st.pack.ids.off_enemy_list.contains(&n.def) {
                Style::Friend
            } else if omni {
                Style::Omni
            } else {
                Style::Directional
            };
            (style, n.pos, n.y, n.face, n.hitbox, omni, entry.and_then(|e| e.se_pack), &n.statuses)
        }
    };
    let disc = matches!(st.pack.manifest.pack.territory, Some(925 | 926)) || se_pack == Some(30);
    let disregard = statuses.iter().any(|s| s.sid == DIRECTIONAL_DISREGARD);
    let cursor = Cursor::select(omni, disregard, disc);
    radius.is_finite().then_some(Ring {
        style, cursor, previous: None, target, pos, y: y + FLOOR_OFFSET, angle,
        radius: radius.max(MIN_RADIUS),
    })
}

#[derive(Component)]
pub(super) struct TargetRing(Style);

pub(super) fn prepare(
    mut selected: ResMut<Selection>,
    shown: Res<Shown>,
    st: Option<Res<Static>>,
    fx: Res<FxState>,
    hidden: Res<HudHidden>,
    settings: Res<UiSettings>,
    targeting: Res<Targeting>,
) {
    let previous = selected.0.take();
    selected.0 = if settings.target_ring && !hidden.0 {
        targeting.target.and_then(|t| {
            let mut ring = pose(&shown, st.as_deref()?, &fx, t)?;
            ring.previous = previous.filter(|r| r.target == t).map(|r| r.cursor);
            Some(ring)
        })
    } else {
        None
    };
}

pub(super) fn update(
    mut commands: Commands,
    selected: Res<Selection>,
    covered: Res<crate::game::fx::FxCovered>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut ring: Query<(
        &mut TargetRing,
        &mut Visibility,
        &mut Transform,
        &mut Mesh3d,
    )>,
) {
    let want = selected.0.as_ref().filter(|_| !covered.target_ring).map(|r| {
        let tr = Transform::from_translation(to_world(r.pos, r.y))
            .with_rotation(bearing_rot(r.angle))
            .with_scale(Vec3::splat(r.radius as f32));
        (r.style, tr)
    });
    if let Ok((mut style, mut visible, mut transform, mut handle)) = ring.single_mut() {
        let Some((next, tr)) = want else {
            visible.set_if_neq(Visibility::Hidden);
            return;
        };
        visible.set_if_neq(Visibility::Inherited);
        transform.set_if_neq(tr);
        if style.0 != next {
            style.0 = next;
            handle.0 = meshes.add(geometry(next));
        }
    } else if let Some((style, tr)) = want {
        let material = StandardMaterial {
            unlit: true,
            cull_mode: None,
            alpha_mode: AlphaMode::Blend,
            ..default()
        };
        commands.spawn((
            TargetRing(style),
            Mesh3d(meshes.add(geometry(style))),
            MeshMaterial3d(materials.add(material)),
            tr,
            NotShadowCaster,
            NotShadowReceiver,
        ));
    }
}

/// Without game files, outline the hitbox only. Do not synthesize AVFX layers.
fn geometry(style: Style) -> Mesh {
    use bevy::{asset::RenderAssetUsages, mesh::PrimitiveTopology};
    let (vertices, _) = sector(1.0, 360.0);
    let points: Vec<_> = vertices.into_iter().skip(1).map(|[x, z]| [x, 0.0, z]).collect();
    let [red, green, blue] = style.rgb(false);
    let colors = vec![[red, green, blue, 1.0]; points.len()];
    let normals = vec![Vec3::Y.to_array(); points.len()];
    Mesh::new(PrimitiveTopology::LineStrip, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, points)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
}

#[test]
fn cursor_transitions_use_the_avfx_scheduler() {
    use Cursor::*;
    assert_eq!(Cursor::select(false, false, false), Directional);
    assert_eq!(Cursor::select(true, false, false), Omni);
    assert_eq!(Cursor::select(true, true, false), Disregard);
    assert_eq!(Cursor::select(false, false, true), Disc);
    assert_eq!(Cursor::select(true, false, true), ClosedDisc);
    assert_eq!(Directional.trigger(Some(Disregard)), Some(4));
    assert_eq!(Disregard.trigger(Some(Directional)), Some(3));
    assert_eq!(Directional.trigger(Some(Directional)), None);
    assert_eq!(Omni.trigger(None), None);
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn target_ring_assets() {
    use xivsim_xvfx::{def::EffectDef, instance::SpawnParams, kinds::Camera, math::Vec3, Runtime};
    let Some(dir) = std::env::var_os("XIVSIM_GAME_DIR") else { return };
    let game = xivsim_extract::Game::open_plain(Some(std::path::Path::new(&dir))).unwrap();
    let cam = Camera::look_at(Vec3::new(0.0, 10.0, -25.0), Vec3::new(0.0, 1.0, 0.0));
    for cursor in [Cursor::Directional, Cursor::Disregard, Cursor::Omni, Cursor::Disc, Cursor::ClosedDisc] {
        for path in cursor.paths() {
            let bytes = game.sqpack.read(path).unwrap();
            let file = xivsim_xivformats::avfx::AvfxFile::parse(&bytes).unwrap();
            for texture in &file.textures {
                assert!(game.sqpack.read(texture).is_ok(), "{texture}");
            }
            let def = EffectDef::new(file);
            for radius in [1.0, 5.0, 12.0] {
                let target = Ring {
                    cursor, style: Style::Directional, previous: None, radius,
                    target: EntityRef::Player(xivsim_sim_core::Slot::T1),
                    pos: xivsim_sim_core::Vec2::new(0., 0.), angle: 0., y: FLOOR_OFFSET,
                };
                let mut rt = Runtime::new();
                let id = rt.spawn(def.clone(), SpawnParams { scale: target.scale(), looping: true, ..Default::default() });
                target.apply(rt.effect_mut(id).unwrap(), path, true);
                for _ in 0..30 { rt.step(1.0 / 30.0); }
                let dl = rt.draw_list_cam(&cam);
                if matches!(cursor, Cursor::Disc | Cursor::ClosedDisc) {
                    assert!(dl.items.iter().any(|i| i.kind == xivsim_xvfx::kinds::prvt::DISC), "{path}");
                    continue;
                }
                let (item, ring) = dl.items.iter().find_map(|i| match &i.geometry {
                    xivsim_xvfx::draw::Geometry::DecalBox { ring: Some(r) } => Some((i, r)),
                    _ => None,
                }).expect("enemy decal");
                assert_eq!(ring.fan_half, 0.0);
                // The authored colour varies across AVFX and must survive the host multiplier.
                let tint = rt.effect(id).unwrap().color_multiplier;
                let expected_rgb = if path == cursor.paths()[1] { [164, 0, 0] } else { [255, 189, 191] };
                assert_eq!(tint, expected_rgb.map(|v| v as f32 / 255.0));
                rt.effect_mut(id).unwrap().color_multiplier = [1.0; 3];
                let untinted = rt.draw_list_cam(&cam);
                let base = untinted.items.iter().find(|i| i.serial == item.serial).unwrap();
                for channel in 0..3 {
                    assert_eq!(item.color[channel], base.color[channel] * tint[channel]);
                }
                assert_eq!(item.color[3], base.color[3]);
                // ui_tgl005/002: side emitter X=2, SS=0.12. Ring X=2, WID=0.25, SS=0.30.
                let diameter = 2.0 * radius as f32;
                let side = dl.items.iter().find(|i| i.world.origin.x > 0.9 * radius as f32).unwrap();
                let side_width = side.world.basis.column(0).length();
                let expected = 1.0 + 0.12 * (diameter - 1.0);
                assert!((side_width - expected).abs() < 0.001, "{path} {radius} side {side_width}");
                assert!((ring.wid_eff - 0.25 * (0.30 + 0.70 / diameter)).abs() < 0.001, "{path} {ring:?}");
                assert!((item.world.basis.column(0).length() - diameter).abs() < 0.01);
                assert!(dl.items.iter().any(|i| i.world.origin.z > 0.9 * radius as f32), "{path}");
            }
        }
    }
}
