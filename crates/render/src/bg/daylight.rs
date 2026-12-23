//! Directional source for outdoor levels and character previews.
//! Benchmark 14006f8b0 and 14006f710. The three angles in ENVB kind 1
//! describe specular lights, not the source of the projected shadow.

use super::sun::Sun;
use crate::frame::EnvLight;

pub fn source(time: f32, tilt_deg: i32, light: EnvLight) -> Sun {
    let day = (21_600.0..=64_800.0).contains(&time);
    // The daylight arc is centred on noon. The moon's arc wraps at midnight.
    let phase = time / 21_600.0;
    let hour = if day {
        phase - 2.0
    } else if phase > 1.0 {
        phase - 4.0
    } else {
        phase
    };
    let (sin, cos) = (hour * std::f32::consts::FRAC_PI_2).sin_cos();
    let (slope, up) = (tilt_deg as f32).to_radians().sin_cos();
    // Rotate around X first, then remap elevation. Keep azimuth, including
    // the zero-length horizontal projection directly under the zenith.
    let y_min = 10_f32.to_radians().sin();
    let y = (1.0 - (1.0 - cos).powi(2)) * up * (1.0 - y_min) + y_min;
    let (x, z) = (-sin, cos * slope);
    let scale = (1.0 - y * y).max(0.0).sqrt() / (x * x + z * z).sqrt().max(1.0e-6);
    // ENVB kind 0, offsets o1 (day) and o6 (night) in file order.
    let colour = light.colour[if day { 0 } else { 2 }].map(|v| v * v);
    Sun {
        dir: [x * scale, y, z * scale],
        colour,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn light() -> EnvLight {
        EnvLight {
            colour: [[2.0; 3], [3.0; 3], [0.5; 3]],
            pitch: 0.,
            yaw: 0.,
        }
    }

    #[test]
    fn only_the_relevant_kind_zero_colour_and_arc_apply() {
        let noon = source(43_200., 0, light());
        let midnight = source(0., 0, light());
        assert_eq!(noon.dir, [0., 1., 0.]);
        assert_eq!(noon.dir, midnight.dir);
        assert_eq!(midnight, source(86_400., 0, light()));
        assert_eq!(noon.colour, [4.; 3]);
        assert_eq!(midnight.colour, [0.25; 3]);
        assert!(source(21_600., 0, light()).dir[0] > 0.98);
        assert!(source(64_800., 0, light()).dir[0] < -0.98);
    }

    #[test]
    fn cast_shadows_match_both_times_in_the_three_outdoor_views() {
        for (tilt, yaw, times, side) in [
            (50, 310_f32, [43800., 1200.], -1.),
            (35, 0., [51600., 900.], 1.),
            (40, 110., [34200., 77400.], 1.),
        ] {
            for time in times {
                let [x, y, z] = source(time, tilt, light()).dir;
                assert!((x * x + y * y + z * z - 1.).abs() < 1e-5 && y > 0.);
                let (s, c) = (-yaw.to_radians()).sin_cos();
                assert!(-(c * x + s * z) * side > 0., "tilt {tilt} at {time}");
            }
        }
    }
}
