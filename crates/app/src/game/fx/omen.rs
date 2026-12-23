//! Omen size: StartCast -> StartOmen[Directional] -> CalculateOmenSize -> LoadOmen (unit
//! `ref/apricot_port/time/14090d530_omen_scale_and_lockon_loaders.md` sections 1, 3, 4, 7, 11).
//! The result is the diagonal of the host matrix M of the omen's root (yalm).

use super::index::ActionEntry;
use xivsim_sim_core::{NpcId, Shape, Telegraph, Vec2, TICK_HZ};

/// One script warning represents one ground effect. A single cast can
/// provide several spots, but simultaneous casts must not each draw the
/// whole group. Keep the output slot stable when a better owner appears.
#[derive(Default)]
pub(super) struct Owners(Vec<Option<Claim>>);

#[derive(Clone, Copy)]
struct Claim {
    priority: (f64, f64, f64, NpcId),
    slot: usize,
}

impl Owners {
    pub fn reset(&mut self, warnings: usize) {
        self.0.clear();
        self.0.resize(warnings, None);
    }

    /// Only call after matching the shape and resolving a usable effect.
    /// Prefer the exact cast tick, the helper on the spot, then the right
    /// facing for coincident cones. Break ties independently of iteration.
    pub fn claim(&mut self, warning: usize, t: &Telegraph, window: &Window, caster: (NpcId, Vec2, f64), next: usize) -> Option<usize> {
        let (id, pos, face) = caster;
        let angle = match t.shape {
            Shape::Cone { .. } | Shape::Rect { .. } => ((t.bearing - face + 180.0).rem_euclid(360.0) - 180.0).abs(),
            _ => 0.0,
        };
        let priority = ((t.spawned_tick as f64 - window.start).abs(), t.origin.distance_squared(pos), angle, id);
        let slot = match self.0[warning] {
            Some(old) if old.priority <= priority => return None,
            Some(old) => old.slot,
            None => next,
        };
        self.0[warning] = Some(Claim { priority, slot });
        Some(slot)
    }
}

/// StartCast receives a delay independent of cast time. BattleNpc clears both
/// omens 0.2 s before completion (14090df31..14090e52e, constant 14211eddc).
/// All comparisons are in phase ticks, including on seeks.
pub struct Window {
    pub start: f64,
    pub end: f64,
}

impl Window {
    pub fn new(tick: u64, duration: f64, last: Option<f64>) -> Self {
        let hz = f64::from(TICK_HZ);
        let delay = (duration - last.unwrap_or(duration)).max(0.0);
        Self { start: tick as f64 + (delay * hz).round(), end: tick as f64 + (duration - 0.2).max(0.0) * hz }
    }

    pub fn age(&self, now: f64) -> Option<f64> {
        (self.start <= now && now < self.end).then_some((now - self.start) / f64::from(TICK_HZ))
    }

    /// There is no source id on a scripted warning. A cast can own a fan
    /// of cones or several ground circles, but two attackers can also cast
    /// the same action on the same tick. Match position for caster-relative
    /// omens and start tick + radius for ground spots. Never adopt a hit.
    pub fn covers(&self, a: &ActionEntry, cone: bool, caster: Vec2, t: &Telegraph) -> bool {
        if t.flash || (t.spawned_tick as f64 - self.start).abs() > 1.0 || !matches_shape(a, cone, &t.shape) {
            return false;
        }
        if is_directional(a.cast_type, a.target_area) || dash(a) {
            if t.origin.distance(caster) >= 1.0 {
                return false;
            }
        }
        // Compare unscaled dimensions. The large-scale flag affects the
        // emitter's transform, not the size of the danger zone in yalms.
        match t.shape {
            Shape::Circle { r } if a.cast_type == 2 => (r - a.range).abs() < 0.1,
            Shape::Rect { width, .. } if a.width > 0.0 => (width - a.width).abs() < 0.1,
            _ => true,
        }
    }
}

pub fn dash(a: &ActionEntry) -> bool {
    matches!(a.cast_type, 8 | 16 | 17)
}

/// A circular collision primitive has no heading. Its directional AVFX
/// (e.g. the three Exaflare arrows) still takes the casting actor's yaw.
/// For fans and lines each scripted arm has its own bearing.
pub fn bearing(a: &ActionEntry, facing: f64, t: &Telegraph) -> f64 {
    if is_directional(a.cast_type, a.target_area) && matches!(t.shape, Shape::Circle { .. } | Shape::Donut { .. }) {
        facing
    } else {
        t.bearing
    }
}

/// Telegraphs do not record a caster. Never replace a different family of shape just
/// because it appeared during this cast. The ring fan in the AVFX identifies a cone.
pub fn matches_shape(a: &ActionEntry, cone: bool, shape: &Shape) -> bool {
    if cone {
        return matches!(shape, Shape::Cone { .. });
    }
    let kind = if a.omen_type == 0 { a.cast_type } else { a.omen_type };
    match kind {
        4 | 8 | 11 | 12 | 16 | 17 => matches!(shape, Shape::Rect { .. }),
        10 => matches!(shape, Shape::Donut { .. }),
        _ => matches!(shape, Shape::Circle { .. }),
    }
}

/// Section 1: StartOmenDirectional when !TargetArea, or CastType in {3, 4}, or CastType in {12, 13, 14}.
pub fn is_directional(cast_type: i64, target_area: bool) -> bool {
    !target_area || cast_type == 3 || cast_type == 4 || (12..=14).contains(&cast_type)
}

/// Section 3 (CalculateOmenSize): (sx, sz) in yalm, `None` for a type without omen. `radius` = GetRadius(true) of the
/// caster (0.5 for a player, the hitbox radius of an NPC, section 5); `dash_len` for types 8 / 16 / 17.
pub fn calculate_size(cast_type: i64, range: f64, width: f64, omen_type: i64, large_scale: bool, radius: f64, dash_len: f64) -> Option<(f64, f64)> {
    let v = if omen_type == 0 { cast_type } else { omen_type };
    let (mut sx, mut sz) = match v {
        2 | 10 | 13 | 14 => (range, range),
        3 | 5 => (range + radius, range + radius),
        4 => (width * 0.5, range + radius),
        11 | 12 => (width * 0.5, range),
        8 | 16 | 17 => (width * 0.5, dash_len),
        _ => return None,
    };
    if large_scale {
        sx *= 0.1;
        sz *= 0.1;
    }
    Some((sx, sz))
}

/// Section 4 (LoadOmen): t = max(gy * 4, sx); RestrictYScale: t = clamp(t, 1, 4) * 1.8; sy = min(t, k) when k > 0.
pub fn load_scale(sx: f64, gy: f64, sz: f64, restrict_y: bool, k: i64) -> [f64; 3] {
    let mut t = (gy * 4.0).max(sx);
    if restrict_y {
        t = t.clamp(1.0, 4.0) * 1.8;
    }
    let sy = if k > 0 { t.min(k as f64) } else { t };
    [sx, sy, sz]
}

/// The whole path for an action: diag(sx, sy, sz) of the omen host matrix, `None` when the cast type has no omen.
/// `gy` = |local player y - omen y| (0 on a flat arena).
pub fn host_scale(a: &ActionEntry, radius: f64, dash_len: f64, gy: f64) -> Option<[f64; 3]> {
    // Section 7: StartOmen takes the same CalculateOmenSize path for ground-targeted dashes.
    let (sx, sz) = if is_directional(a.cast_type, a.target_area) || dash(a) {
        calculate_size(a.cast_type, a.range, a.width, a.omen_type, a.omen_flag1, radius, dash_len)?
    } else {
        // section 7 (StartOmen, ground AoE): raw EffectRange
        (a.range, a.range)
    };
    Some(load_scale(sx, gy, sz, a.omen_flag0, a.omen_k))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn warning() -> Telegraph {
        Telegraph {
            seq: 1, shape: Shape::Circle { r: 5.0 }, origin: Vec2::new(8.0, 0.0), bearing: 0.0,
            spawned_tick: 10, life_s: 2.95, color: String::new(), flash: false,
            standin_of: None, owner: xivsim_sim_core::Owner { phase: 1 },
        }
    }

    #[test]
    fn grounded_spots_can_share_a_cast_but_helpers_own_only_their_own() {
        let caster = Vec2::new(0.0, 0.0);
        let cast = Window::new(10, 3.0, None);
        let mine = ActionEntry { cast_type: 2, range: 5.0, ..Default::default() };
        let mut t = warning();
        assert!(cast.covers(&mine, false, t.origin, &t));
        assert!(!cast.covers(&mine, false, caster, &t));
        let sluice = ActionEntry { target_area: true, ..mine };
        assert!(cast.covers(&sluice, false, caster, &t));
        t.spawned_tick += 2;
        assert!(!cast.covers(&sluice, false, caster, &t));
        t.spawned_tick = 10;
        t.flash = true;
        assert!(!cast.covers(&sluice, false, caster, &t));
        t.flash = false;
        t.shape = Shape::Circle { r: 6.0 };
        assert!(!cast.covers(&sluice, false, caster, &t));
        t.shape = Shape::Donut { inner: 1.0, outer: 5.0 };
        assert!(!cast.covers(&sluice, false, caster, &t));
    }

    #[test]
    fn simultaneous_towers_and_stakes_claim_one_effect_per_spot() {
        let mut owners = Owners::default();
        let cast = Window::new(10, 5.0, None);
        let spots: Vec<_> = (0..13).map(|i| Telegraph {
            seq: 100 + i, origin: Vec2::new(i as f64 * 4.0, 0.0),
            shape: match i {
                0..8 => Shape::Circle { r: 3.0 },
                8..12 => Shape::Circle { r: 9.0 },
                _ => Shape::Donut { inner: 18.0, outer: 30.0 },
            },
            ..warning()
        }).collect();
        for reverse in [false, true] {
            owners.reset(spots.len());
            let mut out = Vec::new();
            for i in 0..spots.len() {
                let i = if reverse { spots.len() - 1 - i } else { i };
                let (cast_type, range) = match i { 0..8 => (2, 3.0), 8..12 => (2, 9.0), _ => (10, 30.0) };
                let a = ActionEntry { cast_type, range, target_area: true, ..Default::default() };
                let me = (NpcId { index: i as u32, gen: 0 }, spots[i].origin, 0.0);
                for (j, t) in spots.iter().enumerate().filter(|(_, t)| cast.covers(&a, false, me.1, t)) {
                    if let Some(slot) = owners.claim(j, t, &cast, me, out.len()) {
                        if slot == out.len() { out.push((i, j)) } else { out[slot] = (i, j) }
                    }
                }
            }
            assert_eq!(out.len(), 13);
            assert!(out.iter().all(|(caster, spot)| caster == spot));
        }
    }

    #[test]
    fn coincident_helpers_use_bearing_and_one_caster_can_still_cover_a_fan() {
        let mut owners = Owners::default();
        owners.reset(2);
        let cast = Window::new(10, 5.0, None);
        let mut t = Telegraph { shape: Shape::Rect { width: 4.0, length: 10.0 }, bearing: 359.0, ..warning() };
        let a = (NpcId { index: 1, gen: 0 }, t.origin, 90.0);
        let b = (NpcId { index: 2, gen: 0 }, t.origin, 1.0);
        assert_eq!(owners.claim(0, &t, &cast, a, 3), Some(3));
        assert_eq!(owners.claim(0, &t, &cast, b, 4), Some(3));
        assert_eq!(owners.claim(0, &t, &cast, a, 4), None);
        t.bearing = 15.0;
        assert_eq!(owners.claim(1, &t, &cast, b, 4), Some(4));
    }

    #[test]
    fn a_circle_cannot_turn_a_directional_effect_to_zero() {
        let a = ActionEntry { cast_type: 2, range: 6.0, ..Default::default() };
        let mut t = warning();
        for heading in [90.0, 0.0, 270.0] {
            assert_eq!(bearing(&a, heading, &t), heading);
        }
        assert_eq!(bearing(&ActionEntry { target_area: true, ..Default::default() }, 90.0, &t), 0.0);
        t.shape = Shape::Cone { r: 6.0, angle_deg: 30.0 };
        t.bearing = 315.0;
        assert_eq!(bearing(&a, 90.0, &t), 315.0);
    }

    #[test]
    fn three_spiral_thrusts_start_late_and_keep_their_own_bearings() {
        let cast = Window::new(10, 5.7, Some(3.0));
        let line = ActionEntry { cast_type: 12, range: 52.0, width: 16.0, ..Default::default() };
        let t = Telegraph { spawned_tick: 172, shape: Shape::Rect { width: 16.0, length: 52.0 }, ..warning() };
        assert_eq!(cast.age(171.0), None);
        assert_eq!(cast.age(172.0), Some(0.0));
        assert_eq!(cast.age(232.0), Some(1.0));
        assert_eq!(cast.age(340.0), None);
        assert!(cast.covers(&line, false, t.origin, &t));
        assert!(!cast.covers(&line, false, Vec2::new(0.0, 0.0), &t));
        assert_eq!(Window::new(10, 1.0, Some(3.0)).start, 10.0);
    }

    #[test]
    fn dash_lines_use_half_width_and_target_distance_even_on_the_ground() {
        for cast_type in [8, 16, 17] {
            let a = ActionEntry { cast_type, width: 6.0, target_area: true, ..Default::default() };
            assert_eq!(host_scale(&a, 2.0, 15.0, 0.0), Some([3.0, 3.0, 15.0]));
            assert!(matches_shape(&a, false, &Shape::Rect { length: 15.0, width: 6.0 }));
            assert!(!matches_shape(&a, false, &Shape::Circle { r: 3.0 }));
        }
        let circle = ActionEntry { cast_type: 2, range: 8.0, target_area: true, omen_flag1: true, ..Default::default() };
        assert_eq!(host_scale(&circle, 2.0, 15.0, 0.0), Some([8.0; 3]));
        assert!(!matches_shape(&circle, false, &Shape::Rect { length: 15.0, width: 6.0 }));
    }

    #[test]
    fn protean_cone_and_circle() {
        // 18466 Protean Wave: cast type 13, range 40, RestrictYScale (omen_flag0) -> (40, 4 * 1.8, 40)
        let a = ActionEntry { cast_type: 13, range: 40.0, omen_flag0: true, ..Default::default() };
        assert_eq!(host_scale(&a, 3.5, 0.0, 0.0), Some([40.0, 7.2, 40.0]));
        // cast type 5 (circle on the caster) adds the hitbox radius
        let c = ActionEntry { cast_type: 5, range: 6.0, ..Default::default() };
        assert_eq!(host_scale(&c, 2.0, 0.0, 0.0), Some([8.0, 8.0, 8.0]));
        // line (type 4): half width across, range + radius along
        let l = ActionEntry { cast_type: 4, range: 70.0, width: 6.0, ..Default::default() };
        assert_eq!(host_scale(&l, 1.0, 0.0, 0.0), Some([3.0, 3.0, 71.0]));
        // single target (type 1): no omen
        assert_eq!(host_scale(&ActionEntry { cast_type: 1, ..Default::default() }, 1.0, 0.0, 0.0), None);
    }
}
