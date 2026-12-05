//! What is drawn in place of the game's effects and icons when the pack has no game files (the public pack).
//!
//! The pack declares what carries information (`placeholders.toml`: `[[indicator]]`, `[[companion]]`) and the colours
//! (`placeholders.colors.toml`, written by `tools/placeholder-colors` from the game's own files). The engine draws only
//! primitives and text of its own fonts: a pastille above the holder of a declared status / head marker, the name of an
//! NPC that has no name plate, the ground zone of an NPC's event object. Nothing here knows a fight: all of it is read
//! from the pack. With the game's index present (`game/index.toml`) nothing of this runs: the game's effects are the
//! display, and a pastille would only double them.
//!
//! Every drawing is rebuilt from the view each frame (a pastille goes with its status or marker, a zone with its NPC),
//! so nothing stays drawn after the end of its mechanic.

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;
use xivsim_pack::schema::{CompanionToml, IndicatorToml, PlaceholdersToml, ZoneToml};
use xivsim_sim_core::view::WorldView;
use xivsim_sim_core::{EntityRef, GameRef, GameSheet, NpcId, Text as MsgText};

use super::fx::rules::FxRules;
use super::scene::Tag3d;
use super::shapes::{flat_mesh, ring, sector, to_world};
use super::{Shown, Static};
use crate::ui::kit::Tr;

/// The pack's placeholder data, read once per fight.
#[derive(Resource, Default)]
pub struct PhData {
    loaded: bool,
    /// the pack has no game index: the placeholders are the display
    pub active: bool,
    indicators: Vec<IndicatorToml>,
    zones: Vec<ZoneToml>,
    companions: Vec<CompanionToml>,
    colors: PlaceholdersToml,
    rules: FxRules,
}

fn rgb_of(s: &str) -> Option<[f32; 3]> {
    xivsim_pack::parse_hex_color(s).map(|c| [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0])
}

impl PhData {
    fn load(&mut self, st: &Static) {
        self.loaded = true;
        self.active = st.pack.file("game/index.toml").is_none();
        for name in ["placeholders.toml", "placeholders.colors.toml"] {
            let Some(f) = st.pack.file(name) else { continue };
            match toml::from_str::<PlaceholdersToml>(f.text()) {
                Ok(p) => {
                    self.indicators.extend(p.indicator);
                    self.zones.extend(p.zone);
                    self.companions.extend(p.companion);
                    self.colors.status.extend(p.status);
                    self.colors.tether.extend(p.tether);
                    self.colors.lockon.extend(p.lockon);
                    self.colors.eobj.extend(p.eobj);
                }
                Err(e) => warn!("XIVSIM_PLACEHOLDERS {name}: {e}"),
            }
        }
        if let Some(f) = st.pack.file("fx.toml") {
            if let Ok(r) = FxRules::parse(f.text()) {
                self.rules = r;
            }
        }
        info!("XIVSIM_PLACEHOLDERS active {} ({} indicators, {} colours)", self.active, self.indicators.len(), self.colors.status.len() + self.colors.tether.len() + self.colors.lockon.len());
    }

    /// Colour of the placeholder line of game tether `id`.
    pub fn tether_color(&self, id: u32) -> Option<[f32; 3]> {
        self.colors.tether.get(&id.to_string()).and_then(|c| rgb_of(c))
    }
}

/// One pastille above an entity.
#[derive(Clone, PartialEq)]
struct Chip {
    text: String,
    color: [f32; 3],
}

/// The pastilles of every entity, the zones of the NPCs that carry one.
#[derive(Resource, Default)]
pub struct PhDrawn {
    chips: BTreeMap<EntityRef, (Entity, String)>,
    zones: BTreeMap<NpcId, (Entity, f64)>,
    /// ground zone around the holder of a marker: (holder, index of the `[[zone]]`) -> disc
    holder_zones: BTreeMap<(EntityRef, usize), Entity>,
}

const NEUTRAL: [f32; 3] = [0.8, 0.8, 0.8];

/// Name the pastille shows for a status: the pack's short label when it declares one (message key, four languages), else
/// the game's own name by id (never a hand translation), both in the interface's current language.
fn status_label(st: &Static, lang: &str, ind: &IndicatorToml, sid: u32) -> String {
    match &ind.short {
        Some(k) => st.loc.render(lang, &MsgText::key(k.clone())),
        None => st.loc.game_name(lang, GameRef { sheet: GameSheet::Status, id: sid }),
    }
}

fn chips_of(data: &PhData, st: &Static, lang: &str, v: &WorldView, who: EntityRef, statuses: &[xivsim_sim_core::Status]) -> Vec<Chip> {
    let mut out: Vec<Chip> = Vec::new();
    let mut seen: BTreeSet<(String, u8)> = BTreeSet::new();
    for s in statuses {
        if !seen.insert((s.name.clone(), s.variant)) {
            continue;
        }
        // (an indicator with a `param` only matches the status carrying that parameter)
        let Some(ind) = data.indicators.iter().find(|i| i.status.as_deref() == Some(s.name.as_str()) && i.param.is_none_or(|p| s.param == Some(p))) else { continue };
        let color = ind
            .color
            .as_deref()
            .and_then(|c| st.pack.theme.npc.get(c))
            .map(|c| [c[0] as f32, c[1] as f32, c[2] as f32])
            .or_else(|| data.colors.status.get(&s.sid.to_string()).and_then(|c| rgb_of(c)))
            .unwrap_or(NEUTRAL);
        let glyph = ind.glyphs.get(s.variant as usize).or_else(|| ind.glyphs.first()).cloned();
        let name = (ind.name || glyph.is_none()).then(|| status_label(st, lang, ind, s.sid));
        let text = match (glyph, name) {
            (Some(g), Some(n)) => format!("{g} {n}"),
            (Some(g), None) => g,
            (None, Some(n)) => n,
            (None, None) => continue,
        };
        out.push(Chip { text, color });
    }
    for h in v.headmarkers.iter().filter(|h| h.tgt == who) {
        if let Some(icon) = h.icon {
            let Some(ind) = data.indicators.iter().find(|i| i.icon == Some(icon)) else { continue };
            if ind.life_s.is_some_and(|l| v.run_tick.saturating_sub(h.tick) as f64 / 60.0 > l) {
                continue;
            }
            let color = data.colors.lockon.get(&icon.to_string()).and_then(|c| rgb_of(c)).unwrap_or(NEUTRAL);
            out.push(Chip { text: ind.glyphs.first().cloned().unwrap_or_default(), color });
        } else if let Some(m) = &h.marker {
            let Some((ind, rest)) = data.indicators.iter().find_map(|i| m.strip_prefix(i.marker.as_deref()?).map(|r| (i, r))) else { continue };
            let color = ind
                .color_icon_base
                .zip(rest.parse::<u32>().ok())
                .and_then(|(b, n)| data.colors.lockon.get(&(b + n).to_string()))
                .and_then(|c| rgb_of(c))
                .unwrap_or(NEUTRAL);
            out.push(Chip { text: rest.to_string(), color });
        }
    }
    // the same text in the same colour twice (a number shown by a status and by a marker) is one pastille
    let mut seen_chips: Vec<Chip> = Vec::new();
    out.retain(|c| {
        if seen_chips.contains(c) {
            false
        } else {
            seen_chips.push(c.clone());
            true
        }
    });
    out
}

/// Row height of the pastille stack (px) and the room left under it: above the name plate of the interface (about 30 px
/// tall at the head point), or just above the point when the entity has no plate.
const ROW: f32 = 24.0;
const ABOVE_PLATE: f32 = 34.0;
const ABOVE_POINT: f32 = 6.0;

fn contrast(c: [f32; 3]) -> Color {
    if 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2] > 0.55 {
        Color::srgb(0.05, 0.05, 0.07)
    } else {
        Color::WHITE
    }
}

/// Spawns the container of the pastilles of one entity (a screen node following a world point, placed by `place_tags`).
/// The first chip is the top of the column; `gap` is the room under the bottom one.
fn spawn_chips(commands: &mut Commands, at: Vec3, chips: &[Chip], gap: f32) -> Entity {
    let rows = chips.len().max(1) as f32;
    let root = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: Val::Px(360.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(2.0),
                ..default()
            },
            Tag3d { at, offset: Vec2::new(-180.0, -(gap + ROW * rows - 2.0)), managed: true },
            GlobalZIndex(40),
            Visibility::Inherited,
        ))
        .id();
    for c in chips {
        let back = Color::srgb(c.color[0], c.color[1], c.color[2]);
        commands
            .spawn((
                Node {
                    min_width: Val::Px(24.0),
                    height: Val::Px(22.0),
                    padding: UiRect::axes(Val::Px(8.0), Val::Px(0.0)),
                    border: UiRect::all(Val::Px(2.0)),
                    border_radius: BorderRadius::MAX,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                BackgroundColor(back),
                BorderColor::all(contrast(c.color)),
                ChildOf(root),
            ))
            .with_child((Text::new(c.text.clone()), super::fonts::font_weighted(super::fonts::Face::Text, 14.0, 700), TextColor(contrast(c.color))));
    }
    root
}

/// Pastilles and zones, from the view. After `scene::sync`, before `place_tags`.
#[allow(clippy::too_many_arguments)]
pub fn sync(
    mut commands: Commands,
    shown: Res<Shown>,
    st: Option<Res<Static>>,
    mut data: ResMut<PhData>,
    mut drawn: ResMut<PhDrawn>,
    mut tags: Query<&mut Tag3d>,
    mut tfs: Query<&mut Transform>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    time: Res<Time<Real>>,
    tr: Res<Tr>,
) {
    let (Some(st), Some(v)) = (st, &shown.view) else { return };
    if !data.loaded {
        data.load(&st);
    }
    if !data.active {
        return;
    }
    // the interface's language now (the switch is live; `st.lang` is the one the window was built with)
    let lang = tr.lang.as_str();
    // --- pastilles ---------------------------------------------------------------------------------------------------
    // (world point, chips top to bottom, room under the bottom one)
    let mut want: BTreeMap<EntityRef, (Vec3, Vec<Chip>, f32)> = BTreeMap::new();
    for p in &v.players {
        if !p.alive {
            continue;
        }
        let chips = chips_of(&data, &st, lang, v, EntityRef::Player(p.slot), &p.statuses);
        if !chips.is_empty() {
            // the head point of the interface's name plate (ui/fight/targeting.rs `screen_points`): the stack goes over it
            want.insert(EntityRef::Player(p.slot), (to_world(p.pos, p.y + 2.35), chips, ABOVE_PLATE));
        }
    }
    for n in v.npcs.iter().filter(|n| n.visible) {
        let who = EntityRef::Npc(n.id);
        let mut chips = chips_of(&data, &st, lang, v, who, &n.statuses);
        let height = def_height(&st, n);
        // the interface's name plate goes to the targetable NPCs that are not a player's body (ui/fight/targeting.rs)
        let plate = n.targetable && n.body_of.is_none();
        let gap = if plate { ABOVE_PLATE } else { ABOVE_POINT };
        let y = n.y + height + if plate { 0.6 } else { 0.5 };
        // the words a label of a declared tag carries (a projection's revealed words)
        if let (Some(tag), Some(label)) = (&n.label_tag, &n.label) {
            if let Some(ind) = data.indicators.iter().find(|i| i.label_tag.as_deref() == Some(tag.as_str())) {
                let color = ind.color.as_deref().and_then(|c| st.pack.theme.npc.get(c)).map(|c| [c[0] as f32, c[1] as f32, c[2] as f32]).unwrap_or(NEUTRAL);
                chips.push(Chip { text: st.loc.render(lang, label), color });
            }
        }
        // the name of an NPC the interface gives no plate to (not targetable): a pastille in its colour, under the others
        if !n.targetable {
            let def = st.defs.npc_defs.get(&n.def);
            let color = def.and_then(|d| d.color.as_deref()).and_then(|c| st.pack.theme.npc.get(c)).map(|c| [c[0] as f32, c[1] as f32, c[2] as f32]).unwrap_or(NEUTRAL);
            let name = crate::ui::fight::npc_name(&st, lang, n);
            if !chips.iter().any(|c| c.text == name) {
                chips.push(Chip { text: name, color });
            }
        }
        if !chips.is_empty() {
            want.insert(who, (to_world(n.pos, y), chips, gap));
        }
    }
    let gone: Vec<EntityRef> = drawn.chips.keys().filter(|k| !want.contains_key(k)).copied().collect();
    for k in gone {
        if let Some((e, _)) = drawn.chips.remove(&k) {
            commands.entity(e).despawn();
        }
    }
    for (who, (at, chips, gap)) in want {
        let sig: String = chips.iter().map(|c| format!("{}|{:?};", c.text, c.color)).collect::<String>() + gap.to_string().as_str();
        match drawn.chips.get(&who) {
            Some((e, s)) if *s == sig => {
                if let Ok(mut t) = tags.get_mut(*e) {
                    t.at = at;
                }
            }
            old => {
                if let Some((e, _)) = old {
                    commands.entity(*e).despawn();
                }
                let e = spawn_chips(&mut commands, at, &chips, gap);
                drawn.chips.insert(who, (e, sig));
            }
        }
    }

    // --- ground zones around the holder of a marker ([[zone]]): follow the holder, go with the marker ------------------------
    let mut live_hz: BTreeSet<(EntityRef, usize)> = BTreeSet::new();
    for h in &v.headmarkers {
        for (zi, z) in data.zones.iter().enumerate() {
            let hit = match (z.icon, z.marker.as_deref()) {
                (Some(i), _) => h.icon == Some(i),
                (_, Some(m)) => h.marker.as_deref() == Some(m),
                _ => false,
            };
            if !hit || z.life_s.is_some_and(|l| v.run_tick.saturating_sub(h.tick) as f64 / 60.0 > l) {
                continue;
            }
            let at = match h.tgt {
                EntityRef::Player(s) => v.players.iter().find(|p| p.slot == s && p.alive).map(|p| to_world(p.pos, p.y)),
                EntityRef::Npc(id) => v.npcs.iter().find(|n| n.id == id && n.visible).map(|n| to_world(n.pos, n.y)),
            };
            let Some(at) = at else { continue };
            let at = at + Vec3::Y * 0.04;
            live_hz.insert((h.tgt, zi));
            let e = *drawn.holder_zones.entry((h.tgt, zi)).or_insert_with(|| {
                let icon = z.color_icon.or(z.icon);
                let col = z
                    .color
                    .as_deref()
                    .and_then(|c| st.pack.theme.telegraph.get(c))
                    .map(|c| [c[0] as f32, c[1] as f32, c[2] as f32])
                    .or_else(|| icon.and_then(|i| data.colors.lockon.get(&i.to_string())).and_then(|s| rgb_of(s)))
                    .unwrap_or(NEUTRAL);
                spawn_disc(&mut commands, &mut meshes, &mut mats, col, z.inner_radius.unwrap_or(0.0) as f32, z.radius as f32, at)
            });
            if let Ok(mut tf) = tfs.get_mut(e) {
                tf.translation = at;
            }
        }
    }
    let gone: Vec<(EntityRef, usize)> = drawn.holder_zones.keys().filter(|k| !live_hz.contains(k)).copied().collect();
    for k in gone {
        if let Some(e) = drawn.holder_zones.remove(&k) {
            commands.entity(e).despawn();
        }
    }

    // --- ground zones of the event objects an NPC carries (fx.toml [companions] + [[companion]]) ----------------------------
    let phase = st.defs.phases.get(v.phase as usize).map(|p| p.id.as_str()).unwrap_or("");
    let mut live: BTreeSet<NpcId> = BTreeSet::new();
    for n in v.npcs.iter().filter(|n| n.visible) {
        let Some(c) = data.rules.companions_of(n.oid, phase).iter().find_map(|e| data.companions.iter().find(|c| c.eobj == *e)) else { continue };
        live.insert(n.id);
        let at = to_world(n.pos, n.y) + Vec3::Y * 0.05;
        let age = time.elapsed_secs_f64();
        let entry = drawn.zones.entry(n.id).or_insert_with(|| {
            let col = data.colors.eobj.get(&c.eobj.to_string()).and_then(|s| rgb_of(s)).unwrap_or(NEUTRAL);
            (spawn_disc(&mut commands, &mut meshes, &mut mats, col, 0.0, c.radius as f32, at), age)
        });
        // appears with its NPC, growing for half a second
        let k = (((age - entry.1) / 0.5) as f32).clamp(0.15, 1.0);
        if let Ok(mut tf) = tfs.get_mut(entry.0) {
            *tf = Transform::from_translation(at).with_scale(Vec3::new(k, 1.0, k));
        }
    }
    let gone: Vec<NpcId> = drawn.zones.keys().filter(|k| !live.contains(k)).copied().collect();
    for k in gone {
        if let Some((e, _)) = drawn.zones.remove(&k) {
            commands.entity(e).despawn();
        }
    }
}

/// A translucent disc (a donut from `inner` when it is above 0) with a brighter edge ring on the ground (unlit: its colour
/// is the colour of the data); a donut's bright ring is on its inner edge, the border of the part that is safe.
fn spawn_disc(commands: &mut Commands, meshes: &mut Assets<Mesh>, mats: &mut Assets<StandardMaterial>, col: [f32; 3], inner: f32, r: f32, at: Vec3) -> Entity {
    let mut mat = |a: f32| mats.add(StandardMaterial { base_color: Color::srgba(col[0], col[1], col[2], a), unlit: true, alpha_mode: AlphaMode::Blend, cull_mode: None, double_sided: true, ..default() });
    let (fill, edge) = (mat(0.30), mat(0.85));
    let body = if inner > 0.0 { ring(inner, r, 96) } else { sector(r, 360.0) };
    let rim = if inner > 0.0 { ring(inner, inner + 0.15, 96) } else { ring((r - 0.15).max(0.0), r, 96) };
    commands
        .spawn((Transform::from_translation(at), Visibility::Inherited))
        .with_children(|p| {
            p.spawn((Mesh3d(meshes.add(flat_mesh(body, 0.0))), MeshMaterial3d(fill), Transform::default()));
            p.spawn((Mesh3d(meshes.add(flat_mesh(rim, 0.0))), MeshMaterial3d(edge), Transform::from_xyz(0.0, 0.01, 0.0)));
        })
        .id()
}

fn def_height(st: &Static, n: &xivsim_sim_core::view::NpcView) -> f64 {
    st.defs.npc_defs.get(&n.def).map(|d| d.height).unwrap_or(2.0).max(2.0 * n.hitbox)
}
