//! State deltas (04 §5.2): quantized kinematics of the entities that moved, plus complete, versioned state lists
//! that are resent whole when they change. The client never deduces these lists from events (04 §5.2).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use xivsim_sim_core::view::{HpBar, NpcView, PlayerView, WorldView};
use xivsim_sim_core::world::{AvoidZone, BaitPreview, CastState, FailRecord, Headmarker, RunState, Status, Telegraph, Tether};
use xivsim_sim_core::{geom, NpcId, OptionValue, Pilot, Slot, Text, Vec2};

/// Transport quantization of positions: 1/512 y (04 §5.2, §10.3).
pub const POS_SCALE: f64 = 512.0;
/// Bearing quantization: 1/65536 of a turn (04 §5.2, §10.3).
pub const FACE_STEPS: f64 = 65536.0;
/// Positions are sent relative to this point. 04 §5.2 says "relative to the centre" without naming which: the TEA
/// arena centre (sim-core `geom::CENTER`). An entity outside ±64 y of it is sent exactly (`FarMove`).
pub const DELTA_ORIGIN: Vec2 = geom::CENTER;

/// Entity id of a delta: players 0..8 (Slot order), NPC slot `i` -> 8 + i (NPC slots are never reused, 01 §5.3).
pub fn entity_id_player(s: Slot) -> u32 {
    s.index() as u32
}
pub fn entity_id_npc(id: NpcId) -> u32 {
    8 + id.index
}

pub const FLAG_HAS_FACE: u8 = 1;
/// position in `ViewDelta::far` (out of the i16 range)
pub const FLAG_FAR: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityMove {
    pub id: u32,
    pub x: i16,
    pub z: i16,
    pub y: i16,
    pub face: u16,
    pub flags: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FarMove {
    pub id: u32,
    pub x: f64,
    pub z: f64,
    pub y: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ListUpdate<T> {
    pub version: u32,
    pub items: T,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClockView {
    pub phase: u8,
    pub phase_tick: u64,
    pub run_tick: u64,
    pub pull_offset: f64,
    pub frame: u64,
    pub run_state: RunState,
    /// R10 / R12 (`WorldView::immortal_players`, `immortal_bots`, `prevented_deaths_players`, `prevented_deaths_bots`)
    #[serde(default)]
    pub immortal_players: bool,
    #[serde(default)]
    pub immortal_bots: bool,
    #[serde(default)]
    pub prevented_deaths_players: u32,
    #[serde(default)]
    pub prevented_deaths_bots: u32,
    /// `WorldView::time_stops`
    #[serde(default)]
    pub time_stops: Vec<xivsim_sim_core::TimeStop>,
    /// `WorldView::weather`
    #[serde(default)]
    pub weather: Option<xivsim_sim_core::Weather>,
}

/// `PlayerView` without its kinematics.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerMeta {
    pub slot: Slot,
    pub pilot: Pilot,
    pub alive: bool,
    pub speed: f64,
    pub sliding: bool,
    pub slide_walk: bool,
    pub statuses: Vec<Status>,
    pub ghost: Option<Vec2>,
    pub destination: Option<Vec2>,
    /// player actions' recasts (`PlayerView::recasts`), for the interface
    #[serde(default)]
    pub recasts: BTreeMap<String, u64>,
    /// `PlayerView::immortal` / `prevented_deaths`
    #[serde(default)]
    pub immortal: bool,
    #[serde(default)]
    pub prevented_deaths: u32,
}

/// `NpcView` without its kinematics.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NpcMeta {
    pub id: NpcId,
    pub key: String,
    pub def: String,
    pub oid: u32,
    pub name_id: u32,
    pub journal_id: String,
    pub hitbox: f64,
    pub visible: bool,
    pub targetable: bool,
    pub label: Option<Text>,
    pub label_tag: Option<String>,
    pub statuses: Vec<Status>,
    pub cast: Option<CastState>,
    pub body_of: Option<Slot>,
    /// persistent tint (`NpcView::tint`)
    #[serde(default)]
    pub tint: Option<String>,
    /// aggro holder (`NpcView::aggro`)
    #[serde(default)]
    pub aggro: Option<Slot>,
    /// R8 expected-HP checkpoints and max HP (`NpcView::hp`); the client recomputes the percent from its clock
    #[serde(default)]
    pub hp: Option<(Vec<(u64, f64)>, Option<u64>)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewDelta {
    pub clock: ClockView,
    pub moves: Vec<EntityMove>,
    pub far: Vec<FarMove>,
    pub players: Option<ListUpdate<Vec<PlayerMeta>>>,
    pub npcs: Option<ListUpdate<Vec<NpcMeta>>>,
    pub telegraphs: Option<ListUpdate<Vec<Telegraph>>>,
    pub baits: Option<ListUpdate<Vec<BaitPreview>>>,
    pub tethers: Option<ListUpdate<Vec<Tether>>>,
    pub headmarkers: Option<ListUpdate<Vec<Headmarker>>>,
    pub avoid_zones: Option<ListUpdate<Vec<AvoidZone>>>,
    /// (fails, fail_count)
    pub fails: Option<ListUpdate<(Vec<FailRecord>, u32)>>,
    pub choices: Option<ListUpdate<BTreeMap<String, u32>>>,
    /// R9: the pack options in effect (`WorldView::options`)
    #[serde(default)]
    pub options: Option<ListUpdate<BTreeMap<String, OptionValue>>>,
    /// `WorldView::map_orders` (the level orders the scripts sent), the LAST field of the frame: a client that does not
    /// know it stops reading before it (empty in nearly every frame, one byte), a frame of a host that does not send it
    /// gives the empty list (`tail`, docs/tech/multiplayer.md "Evolution des messages")
    #[serde(default, deserialize_with = "xivsim_sim_core::serde_util::tail")]
    pub map_orders: Vec<xivsim_sim_core::MapOrderRec>,
    /// `WorldView::model_states` (the NPC model states the scripts set), appended the same way as
    /// `map_orders` (a frame that ends before it gives the empty list)
    #[serde(default, deserialize_with = "xivsim_sim_core::serde_util::tail")]
    pub model_states: Vec<xivsim_sim_core::ModelStateRec>,
    /// Like model states, append at the end so an older sender yields no cues.
    #[serde(default, deserialize_with = "xivsim_sim_core::serde_util::tail")]
    pub tank_cues: Vec<xivsim_sim_core::TankCue>,
    #[serde(default, deserialize_with = "xivsim_sim_core::serde_util::tail")]
    pub personal_jobs: BTreeMap<Slot, u8>,
}

// ---------------------------------------------------------------------------------------------------------------------
// Quantization
// ---------------------------------------------------------------------------------------------------------------------

/// Quantized kinematics of one entity (what the client will see), or the exact value when out of range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kin {
    Near(EntityMove),
    Far(EntityMove, FarMove),
}

fn q16(v: f64) -> Option<i16> {
    let q = (v * POS_SCALE).round();
    if q.is_finite() && q >= i16::MIN as f64 && q <= i16::MAX as f64 {
        Some(q as i16)
    } else {
        None
    }
}

pub fn quantize_face(deg: f64) -> u16 {
    let q = (deg.rem_euclid(360.0) / 360.0 * FACE_STEPS).round() as i64;
    q.rem_euclid(FACE_STEPS as i64) as u16
}

pub fn dequantize_face(q: u16) -> f64 {
    q as f64 * 360.0 / FACE_STEPS
}

pub fn quantize(id: u32, pos: Vec2, y: f64, face: Option<f64>) -> Kin {
    let (fq, mut flags) = match face {
        Some(f) if f.is_finite() => (quantize_face(f), FLAG_HAS_FACE),
        _ => (0, 0),
    };
    match (q16(pos.x - DELTA_ORIGIN.x), q16(pos.z - DELTA_ORIGIN.z), q16(y)) {
        (Some(x), Some(z), Some(yq)) => Kin::Near(EntityMove { id, x, z, y: yq, face: fq, flags }),
        _ => {
            flags |= FLAG_FAR;
            Kin::Far(EntityMove { id, x: 0, z: 0, y: 0, face: fq, flags }, FarMove { id, x: pos.x, z: pos.z, y })
        }
    }
}

/// (pos, y, face) of a received move.
pub fn dequantize(m: &EntityMove, far: Option<&FarMove>) -> (Vec2, f64, Option<f64>) {
    let face = if m.flags & FLAG_HAS_FACE != 0 { Some(dequantize_face(m.face)) } else { None };
    match far {
        Some(f) if m.flags & FLAG_FAR != 0 => (Vec2::new(f.x, f.z), f.y, face),
        _ => (
            Vec2::new(DELTA_ORIGIN.x + m.x as f64 / POS_SCALE, DELTA_ORIGIN.z + m.z as f64 / POS_SCALE),
            m.y as f64 / POS_SCALE,
            face,
        ),
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Host side
// ---------------------------------------------------------------------------------------------------------------------

/// Version counter of each state list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ListVersions {
    pub players: u32,
    pub npcs: u32,
    pub telegraphs: u32,
    pub baits: u32,
    pub tethers: u32,
    pub headmarkers: u32,
    pub avoid_zones: u32,
    pub fails: u32,
    pub choices: u32,
    pub options: u32,
}

/// The view as the network sees it, computed once per send tick for every client.
#[derive(Clone, Debug, PartialEq)]
pub struct Projection {
    pub clock: ClockView,
    pub kin: BTreeMap<u32, Kin>,
    pub players: Vec<PlayerMeta>,
    pub npcs: Vec<NpcMeta>,
    pub telegraphs: Vec<Telegraph>,
    pub baits: Vec<BaitPreview>,
    pub tethers: Vec<Tether>,
    pub headmarkers: Vec<Headmarker>,
    pub avoid_zones: Vec<AvoidZone>,
    pub fails: (Vec<FailRecord>, u32),
    pub choices: BTreeMap<String, u32>,
    pub options: BTreeMap<String, OptionValue>,
    pub map_orders: Vec<xivsim_sim_core::MapOrderRec>,
    pub model_states: Vec<xivsim_sim_core::ModelStateRec>,
    pub tank_cues: Vec<xivsim_sim_core::TankCue>,
    pub personal_jobs: BTreeMap<Slot, u8>,
}

pub fn player_meta(p: &PlayerView) -> PlayerMeta {
    PlayerMeta {
        slot: p.slot,
        pilot: p.pilot,
        alive: p.alive,
        speed: p.speed,
        sliding: p.sliding,
        slide_walk: p.slide_walk,
        statuses: p.statuses.clone(),
        ghost: p.ghost,
        destination: p.destination,
        recasts: p.recasts.clone(),
        immortal: p.immortal,
        prevented_deaths: p.prevented_deaths,
    }
}

pub fn npc_meta(n: &NpcView) -> NpcMeta {
    NpcMeta {
        id: n.id,
        key: n.key.clone(),
        def: n.def.clone(),
        oid: n.oid,
        name_id: n.name_id,
        journal_id: n.journal_id.clone(),
        hitbox: n.hitbox,
        visible: n.visible,
        targetable: n.targetable,
        label: n.label.clone(),
        label_tag: n.label_tag.clone(),
        statuses: n.statuses.clone(),
        cast: n.cast.clone(),
        body_of: n.body_of,
        tint: n.tint.clone(),
        aggro: n.aggro,
        hp: n.hp.as_ref().map(|h| (h.points.clone(), h.max_hp)),
    }
}

impl Projection {
    pub fn of(v: &WorldView) -> Projection {
        let mut kin = BTreeMap::new();
        for p in &v.players {
            let id = entity_id_player(p.slot);
            kin.insert(id, quantize(id, p.pos, p.y, p.face));
        }
        for n in &v.npcs {
            let id = entity_id_npc(n.id);
            kin.insert(id, quantize(id, n.pos, n.y, Some(n.face)));
        }
        Projection {
            clock: ClockView {
                phase: v.phase,
                phase_tick: v.phase_tick,
                run_tick: v.run_tick,
                pull_offset: v.pull_offset,
                frame: v.frame,
                run_state: v.run_state,
                immortal_players: v.immortal_players,
                immortal_bots: v.immortal_bots,
                prevented_deaths_players: v.prevented_deaths_players,
                prevented_deaths_bots: v.prevented_deaths_bots,
                time_stops: v.time_stops.clone(),
                weather: v.weather,
            },
            kin,
            players: v.players.iter().map(player_meta).collect(),
            npcs: v.npcs.iter().map(npc_meta).collect(),
            telegraphs: v.telegraphs.clone(),
            baits: v.baits.clone(),
            tethers: v.tethers.clone(),
            headmarkers: v.headmarkers.clone(),
            avoid_zones: v.avoid_zones.clone(),
            fails: (v.fails.clone(), v.fail_count),
            choices: v.choices.clone(),
            options: v.options.clone(),
            map_orders: v.map_orders.clone(),
            model_states: v.model_states.clone(),
            tank_cues: v.tank_cues.clone(),
            personal_jobs: v.personal_jobs.clone(),
        }
    }
}

/// Host-wide list versions: bumped when a list differs from the previous projection.
#[derive(Clone, Debug, Default)]
pub struct Versioner {
    last: Option<Projection>,
    pub versions: ListVersions,
}

impl Versioner {
    /// New run or restore: every list counts as changed.
    pub fn reset(&mut self) {
        self.last = None;
        let v = &mut self.versions;
        for x in [
            &mut v.players,
            &mut v.npcs,
            &mut v.telegraphs,
            &mut v.baits,
            &mut v.tethers,
            &mut v.headmarkers,
            &mut v.avoid_zones,
            &mut v.fails,
            &mut v.choices,
            &mut v.options,
        ] {
            *x += 1;
        }
    }

    pub fn update(&mut self, p: Projection) -> &Projection {
        if let Some(l) = &self.last {
            let v = &mut self.versions;
            let bump = |changed: bool, x: &mut u32| {
                if changed {
                    *x += 1
                }
            };
            bump(l.players != p.players, &mut v.players);
            bump(l.npcs != p.npcs, &mut v.npcs);
            bump(l.telegraphs != p.telegraphs, &mut v.telegraphs);
            bump(l.baits != p.baits, &mut v.baits);
            bump(l.tethers != p.tethers, &mut v.tethers);
            bump(l.headmarkers != p.headmarkers, &mut v.headmarkers);
            bump(l.avoid_zones != p.avoid_zones, &mut v.avoid_zones);
            bump(l.fails != p.fails, &mut v.fails);
            bump(l.choices != p.choices, &mut v.choices);
            bump(l.options != p.options, &mut v.options);
        }
        self.last = Some(p);
        self.last.as_ref().expect("just set")
    }
}

/// What one client was last sent (04 §5.2: the client's baseline).
#[derive(Clone, Debug, Default)]
pub struct Baseline {
    pub kin: BTreeMap<u32, Kin>,
    /// None = nothing sent yet: every list goes out
    pub versions: Option<ListVersions>,
}

impl Baseline {
    /// After a `FullState` / `RunStarted` built from this projection.
    pub fn set_full(&mut self, p: &Projection, versions: ListVersions) {
        self.kin = p.kin.clone();
        self.versions = Some(versions);
    }

    /// Delta from this baseline to `p`; the baseline becomes `p`.
    pub fn delta(&mut self, p: &Projection, versions: ListVersions) -> ViewDelta {
        let mut moves = Vec::new();
        let mut far = Vec::new();
        for (id, k) in &p.kin {
            if self.kin.get(id) != Some(k) {
                match k {
                    Kin::Near(m) => moves.push(*m),
                    Kin::Far(m, f) => {
                        moves.push(*m);
                        far.push(*f);
                    }
                }
            }
        }
        self.kin = p.kin.clone();
        let old = self.versions;
        let changed = |f: fn(&ListVersions) -> u32| old.map(|o| f(&o) != f(&versions)).unwrap_or(true);
        let d = ViewDelta {
            clock: p.clock.clone(),
            moves,
            far,
            players: changed(|v| v.players)
                .then(|| ListUpdate { version: versions.players, items: p.players.clone() }),
            npcs: changed(|v| v.npcs).then(|| ListUpdate { version: versions.npcs, items: p.npcs.clone() }),
            telegraphs: changed(|v| v.telegraphs)
                .then(|| ListUpdate { version: versions.telegraphs, items: p.telegraphs.clone() }),
            baits: changed(|v| v.baits).then(|| ListUpdate { version: versions.baits, items: p.baits.clone() }),
            tethers: changed(|v| v.tethers)
                .then(|| ListUpdate { version: versions.tethers, items: p.tethers.clone() }),
            headmarkers: changed(|v| v.headmarkers)
                .then(|| ListUpdate { version: versions.headmarkers, items: p.headmarkers.clone() }),
            avoid_zones: changed(|v| v.avoid_zones)
                .then(|| ListUpdate { version: versions.avoid_zones, items: p.avoid_zones.clone() }),
            fails: changed(|v| v.fails).then(|| ListUpdate { version: versions.fails, items: p.fails.clone() }),
            choices: changed(|v| v.choices)
                .then(|| ListUpdate { version: versions.choices, items: p.choices.clone() }),
            options: changed(|v| v.options)
                .then(|| ListUpdate { version: versions.options, items: p.options.clone() }),
            map_orders: p.map_orders.clone(),
            model_states: p.model_states.clone(),
            tank_cues: p.tank_cues.clone(),
            personal_jobs: p.personal_jobs.clone(),
        };
        self.versions = Some(versions);
        d
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Client side
// ---------------------------------------------------------------------------------------------------------------------

/// Applies a delta to the client's copy of the view.
pub fn apply_delta(view: &mut WorldView, d: &ViewDelta) {
    view.phase = d.clock.phase;
    view.phase_tick = d.clock.phase_tick;
    view.run_tick = d.clock.run_tick;
    view.pull_offset = d.clock.pull_offset;
    view.frame = d.clock.frame;
    view.run_state = d.clock.run_state;
    view.immortal_players = d.clock.immortal_players;
    view.immortal_bots = d.clock.immortal_bots;
    view.prevented_deaths_players = d.clock.prevented_deaths_players;
    view.prevented_deaths_bots = d.clock.prevented_deaths_bots;
    view.time_stops.clone_from(&d.clock.time_stops);
    view.weather = d.clock.weather;
    view.map_orders.clone_from(&d.map_orders);
    view.model_states.clone_from(&d.model_states);
    view.tank_cues.clone_from(&d.tank_cues);
    view.personal_jobs.clone_from(&d.personal_jobs);
    if let Some(u) = &d.players {
        let old = std::mem::take(&mut view.players);
        view.players = u
            .items
            .iter()
            .map(|m| {
                let prev = old.iter().find(|p| p.slot == m.slot);
                PlayerView {
                    slot: m.slot,
                    pilot: m.pilot,
                    pos: prev.map(|p| p.pos).unwrap_or(DELTA_ORIGIN),
                    y: prev.map(|p| p.y).unwrap_or(0.0),
                    face: prev.and_then(|p| p.face),
                    alive: m.alive,
                    speed: m.speed,
                    sliding: m.sliding,
                    slide_walk: m.slide_walk,
                    statuses: m.statuses.clone(),
                    ghost: m.ghost,
                    destination: m.destination,
                    recasts: m.recasts.clone(),
                    immortal: m.immortal,
                    prevented_deaths: m.prevented_deaths,
                }
            })
            .collect();
    }
    if let Some(u) = &d.npcs {
        let old = std::mem::take(&mut view.npcs);
        view.npcs = u
            .items
            .iter()
            .map(|m| {
                let prev = old.iter().find(|n| n.id == m.id);
                NpcView {
                    id: m.id,
                    key: m.key.clone(),
                    def: m.def.clone(),
                    oid: m.oid,
                    name_id: m.name_id,
                    journal_id: m.journal_id.clone(),
                    pos: prev.map(|n| n.pos).unwrap_or(DELTA_ORIGIN),
                    y: prev.map(|n| n.y).unwrap_or(0.0),
                    face: prev.map(|n| n.face).unwrap_or(0.0),
                    hitbox: m.hitbox,
                    visible: m.visible,
                    targetable: m.targetable,
                    label: m.label.clone(),
                    label_tag: m.label_tag.clone(),
                    statuses: m.statuses.clone(),
                    cast: m.cast.clone(),
                    body_of: m.body_of,
                    tint: m.tint.clone(),
                    aggro: m.aggro,
                    hp: m.hp.as_ref().map(|(points, max_hp)| HpBar { pct: 0.0, max_hp: *max_hp, points: points.clone() }),
                }
            })
            .collect();
    }
    // R8: the expected-HP percent follows the clock
    let tick = view.phase_tick;
    for n in &mut view.npcs {
        if let Some(h) = n.hp.as_mut() {
            h.pct = h.pct_at(tick);
        }
    }
    for m in &d.moves {
        let far = d.far.iter().find(|f| f.id == m.id);
        let (pos, y, face) = dequantize(m, far);
        if m.id < 8 {
            if let Some(p) = view.players.iter_mut().find(|p| entity_id_player(p.slot) == m.id) {
                p.pos = pos;
                p.y = y;
                p.face = face;
            }
        } else if let Some(n) = view.npcs.iter_mut().find(|n| entity_id_npc(n.id) == m.id) {
            n.pos = pos;
            n.y = y;
            n.face = face.unwrap_or(n.face);
        }
    }
    if let Some(u) = &d.telegraphs {
        view.telegraphs = u.items.clone();
    }
    if let Some(u) = &d.baits {
        view.baits = u.items.clone();
    }
    if let Some(u) = &d.tethers {
        view.tethers = u.items.clone();
    }
    if let Some(u) = &d.headmarkers {
        view.headmarkers = u.items.clone();
    }
    if let Some(u) = &d.avoid_zones {
        view.avoid_zones = u.items.clone();
    }
    if let Some(u) = &d.fails {
        view.fails = u.items.0.clone();
        view.fail_count = u.items.1;
    }
    if let Some(u) = &d.choices {
        view.choices = u.items.clone();
    }
    if let Some(u) = &d.options {
        view.options = u.items.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantization_round_trip() {
        let k = quantize(3, Vec2::new(112.3456, 87.001), 1.25, Some(359.999));
        let Kin::Near(m) = k else { panic!("near expected") };
        let (p, y, f) = dequantize(&m, None);
        assert!((p.x - 112.3456).abs() <= 0.5 / POS_SCALE);
        assert!((p.z - 87.001).abs() <= 0.5 / POS_SCALE);
        assert!((y - 1.25).abs() <= 0.5 / POS_SCALE);
        let f = f.unwrap();
        assert!(f < 360.0 && (f < 0.01 || f > 359.99), "{f}");
        let k = quantize(9, Vec2::new(300.0, 100.0), 0.0, None);
        let Kin::Far(m, fm) = k else { panic!("far expected") };
        let (p, _, f) = dequantize(&m, Some(&fm));
        assert_eq!(p, Vec2::new(300.0, 100.0));
        assert_eq!(f, None);
    }
}
