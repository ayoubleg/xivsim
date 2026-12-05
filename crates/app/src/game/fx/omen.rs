//! Omen size: StartCast -> StartOmen[Directional] -> CalculateOmenSize -> LoadOmen (unit
//! `ref/apricot_port/time/14090d530_omen_scale_and_lockon_loaders.md` sections 1, 3, 4, 7), transcribed from the Godot
//! sim (`xiv_vfx_engine.gd:1143-1219`: `omen_is_directional`, `omen_calculate_size`, `omen_ground_size`,
//! `omen_load_scale`, `omen_host_scale`). The result is the diagonal of the host matrix M of the omen's root (yalm).

use super::index::ActionEntry;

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
    let (sx, sz) = if is_directional(a.cast_type, a.target_area) {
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
