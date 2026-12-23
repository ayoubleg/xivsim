//! Solar direction for sky and fog, plus an opt-in directional light diagnostic.
//! For illumination computed from the sky atlas see `weather.rs` and docs/tech/decor-re/ambient-weather.md.
//!
//! What is proven and what is not (docs/tech/decor-re/dsr-p3-light.md section "Piste 4" and the "Implemented" section):
//! - the DIFFUSE term is the one of `directionallighting.shpk` ps_1 (`ref/model_port/lightshpk/directionallighting/ps_1.asm`
//!   l.274 `dp3_sat r0.y, N, cb2[1]` = sat(N . L), l.565 `r0.yzw = occlusion x sat(N . L)`, l.587 `x cb2[2].xyz` =
//!   `m_DiffuseColor`, l.592 `o0.xyz = fade x ...`, with `fade` l.263-267 = 1 for a light without depth fade);
//! - the DIRECTION of light `i` of kind 1 is `140074d90` (`ref/model_port/06_zone_lights.md` section 1.1): pitch =
//!   -a_i x pi/180, yaw = (w7 - 240) x pi/180 for light 1, `dir = (sin yaw cos pitch, sin pitch, -cos yaw cos pitch)`,
//!   negated to get the vector toward the light (section 1.4). The game feeds kind 1 to the SPECULAR pass only
//!   (`g_FakeSpecularParam`); using light 1 for the diffuse term is NOT PROVEN;
//! - R32 `140070760` builds the daytime light colour from squared kind 0 colour 1. Its shadow
//!   visibility and exposure are still missing. The alternative combinations below are only
//!   retained to reproduce the measurements in the earlier notes.

use crate::frame::EnvLight;

/// The light as `bg.wesl` reads it: unit vector toward the light, linear colour; zero colour = no light.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Sun {
    pub dir: [f32; 3],
    pub colour: [f32; 3],
}

/// Which kind 0 blocks add up, and the colour domain. Read from `XIVSIM_SUN` for the measurement runs of
/// docs/tech/decor-re/dsr-p3-light.md: `a` / `ac` (colour 1 / colour 1 + colour 3), suffix `s` = squared (the game squares
/// every colour it hands to the light passes: kind 1 `140074d90`, level lights `14_level_lights_to_engine.md`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunMode {
    pub colour3: bool,
    pub squared: bool,
    pub off: bool,
}

impl SunMode {
    pub fn get() -> SunMode {
        static MODE: std::sync::OnceLock<SunMode> = std::sync::OnceLock::new();
        *MODE.get_or_init(|| match std::env::var("XIVSIM_SUN").ok().as_deref() {
            Some("a") => SunMode { colour3: false, squared: false, off: false },
            Some("as") => SunMode { colour3: false, squared: true, off: false },
            Some("ac") => SunMode { colour3: true, squared: false, off: false },
            Some("acs") => SunMode { colour3: true, squared: true, off: false },
            // Unoccluded daylight overexposes P4 and P6 and clips P7.
            _ => SunMode { colour3: false, squared: false, off: true },
        })
    }
}

/// Vector toward light 1 of kind 1 (`140074d90` l.1119-1140, negated as `1402c563d` does).
pub fn light1_toward(pitch_deg: f32, yaw_base_deg: f32) -> [f32; 3] {
    let k = std::f32::consts::PI / 180.0;
    let pitch = -pitch_deg * k;
    let yaw = (yaw_base_deg - 60.0 - 180.0) * k;
    let stored = [yaw.sin() * pitch.cos(), pitch.sin(), -yaw.cos() * pitch.cos()];
    [-stored[0], -stored[1], -stored[2]]
}

/// Direction of the sky gradient in the LVB frame. R32 14007a4c0 /
/// 14007acb0 use 15 degrees per hour from noon. This is separate from the
/// engine's directional light, whose pitch is remapped by 140070760.
pub fn sky_toward(time: f32, tilt: i32) -> [f32; 3] {
    let hour_angle = (time - 43_200.0) * (std::f32::consts::PI / 43_200.0);
    let (sin, cos) = hour_angle.sin_cos();
    let (slope, up) = (tilt as f32).to_radians().sin_cos();
    [-sin, cos * up, cos * slope]
}

impl Sun {
    pub fn of(l: Option<&EnvLight>) -> Sun {
        let mode = SunMode::get();
        let Some(l) = l.filter(|_| !mode.off) else { return Sun::default() };
        let mut c = l.colour[0];
        if mode.colour3 {
            for (x, y) in c.iter_mut().zip(l.colour[2]) {
                *x += y;
            }
        }
        if mode.squared {
            c = c.map(|x| x * x);
        }
        Sun { dir: light1_toward(l.pitch, l.yaw), colour: c }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Entry 105 of TEA (a1 = 90, w7 = 0): the table of 06_zone_lights.md section 1.4 gives (0, +1, 0) for light 1.
    #[test]
    fn straight_above() {
        let d = light1_toward(90.0, 0.0);
        assert!(d[0].abs() < 1e-6 && (d[1] - 1.0).abs() < 1e-6 && d[2].abs() < 1e-6, "{d:?}");
    }

    /// Entry 71 (a1 = 85, w7 = 0): 06 section 1.4 lists the toward-light vector (-0.075, 0.996, -0.044).
    #[test]
    fn matches_the_reference_table() {
        let d = light1_toward(85.0, 0.0);
        assert!((d[0] + 0.075).abs() < 2e-3 && (d[1] - 0.996).abs() < 2e-3 && (d[2] + 0.044).abs() < 2e-3, "{d:?}");
    }

    #[test]
    fn sky_at_the_duty_scene_hours() {
        assert_eq!(sky_toward(43_200.0, 0), [0.0, 1.0, 0.0]);
        let [x, y, z] = sky_toward(43_200.0, 30);
        assert!(x.abs() < 1e-6 && (y - 0.8660254).abs() < 1e-5 && (z - 0.5).abs() < 1e-6);
        let [x, y, z] = sky_toward(57_600.0, 0);
        assert!((x + 0.8660254).abs() < 1e-5 && (y - 0.5).abs() < 1e-5 && z == 0.0);
    }

    #[test]
    fn black_colour_is_no_light() {
        let l = EnvLight { colour: [[0.0; 3]; 3], pitch: 85.0, yaw: 0.0 };
        assert_eq!(Sun::of(Some(&l)).colour, [0.0; 3]);
        assert_eq!(Sun::of(None), Sun::default());
    }
}
