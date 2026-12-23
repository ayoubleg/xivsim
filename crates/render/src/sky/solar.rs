//! The daytime solar disk and ray constants of `Sun.shcd`.

use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;

// Reproducible starting state for the benchmark's xorshift128. The client shares its live RNG.
const OPTICS_SEED: [u32; 4] = [123_456_789, 362_436_069, 521_288_629, 88_675_123];

struct Optics {
    ray_phase: f32,
    ghost_blue: f32,
}

fn optics() -> &'static Optics {
    static OPTICS: OnceLock<Optics> = OnceLock::new();
    OPTICS.get_or_init(|| {
        // Bench80 140066660 advances the RNG once, then draws a phase and a flare tint.
        let mut state = OPTICS_SEED;
        let mut draw = || {
            let t = state[0] ^ (state[0] << 11);
            let last = state[3] ^ (state[3] >> 19) ^ t ^ (t >> 8);
            state = [state[1], state[2], state[3], last];
            f32::from_bits(0x3f80_0000 | (last >> 9)) - 1.0
        };
        draw();
        Optics {
            ray_phase: draw() * TAU / 6.0,
            ghost_blue: draw().powi(5),
        }
    })
}

/// Place a distant light using the render camera, with no parallax from the eye position.
/// The pixel shader works in top-left UVs, measured in units of viewport height.
pub(crate) fn project(
    direction: [f32; 3],
    visibility: f32,
    clip_from_world: bevy::math::Mat4,
    clip_from_view: bevy::math::Mat4,
) -> [[f32; 4]; 5] {
    const HIDDEN: [[f32; 4]; 5] = [[0.; 4]; 5];
    if visibility <= 0. { return HIDDEN; }
    let p = clip_from_world * bevy::math::Vec3::from_array(direction).extend(0.);
    if !p.is_finite() || p.w <= 1e-5 { return HIDDEN; }
    let sy = clip_from_view.y_axis.y.abs();
    let sx = clip_from_view.x_axis.x.abs();
    if !(sx > 0. && sy > 0.) { return HIDDEN; }
    let fov = 2. * sy.recip().atan();
    let [rays, falloff, disk, tint] = parameters(direction[1], visibility, fov);
    if tint[3] <= 0. { return HIDDEN; }
    [[sy / sx, 1., 0.5 + 0.5 * p.x / p.w, 0.5 - 0.5 * p.y / p.w], rays, falloff, disk, tint]
}

/// c0..c3 of `LensFlareVS.shcd`, followed by the visibility crop (UV extent and origin).
/// This path draws on the full gamma2 scene and retains the scale of the quarter-size pass.
pub(crate) fn flare(
    sun: &[[f32; 4]; 5],
    direction_y: f32,
    vertical_fov_rad: f32,
    size: (u32, u32),
) -> Option<[[f32; 4]; 5]> {
    let [[aspect, _, u, v], _, _, _, [r, g, b, halo]] = *sun;
    let (width, height) = size;
    if width == 0
        || height == 0
        || !(0.0 < vertical_fov_rad && vertical_fov_rad < PI)
        || !(-1.0..=1.0).contains(&direction_y)
        || ![aspect, r, g, b, halo].into_iter().all(f32::is_finite)
        || aspect <= 0.0
        || halo <= 0.0
        || !(0.0..=1.0).contains(&u)
        || !(0.0..=1.0).contains(&v)
    {
        return None;
    }

    let tint_gain = 0.08;
    let green = tint_gain * g;
    let cutoff = 1.0 - direction_y;
    // At most all 16 depth samples are clear. Skip the draw if even that
    // maximum cannot pass the visibility cutoff in flare.wgsl.
    if green / tint_gain <= cutoff {
        return None;
    }

    // Bench80 14037bc0f and 14037bcbc. 1403650a0 stores the size in c0.z and the
    // horizon-dependent cutoff in c0.w. The full-screen pass uses the default quarter scale.
    let quarter = 4.0;
    let width = width as f32;
    let height = height as f32;
    let fov_gain = ((PI / 8.0).sin() / (0.5 * vertical_fov_rad).sin()).powi(2);
    let ghost_size = 0.01 * fov_gain * width.hypot(height) / quarter;
    let crop_height = 0.04 / vertical_fov_rad;
    let crop_width = crop_height / aspect;
    let blue = optics().ghost_blue;

    Some([
        [2.0 * u - 1.0, 1.0 - 2.0 * v, ghost_size, cutoff],
        [tint_gain * r, green, tint_gain * b, 1.0],
        [0.0, 1.0 - 0.75 * blue, blue, 0.2],
        [quarter / width, quarter / height, 0.0, 0.0],
        [crop_width, crop_height, u - 0.5 * crop_width, v - 0.5 * crop_height],
    ])
}

/// Rows 1 through 4 of `cSunParam`. The caller supplies the projected position in row 0.
///
/// `direction_y` is the world-space Y from `sky_toward`, and `visibility` is ENVB kind 13
/// word p7. As in the renderer's sky pass, the optional scene camera bias is zero.
pub(crate) fn parameters(
    direction_y: f32,
    visibility: f32,
    vertical_fov_rad: f32,
) -> [[f32; 4]; 4] {
    const HIDDEN: [[f32; 4]; 4] = [[0.0; 4]; 4];
    if !direction_y.is_finite()
        || !(0.0 < vertical_fov_rad && vertical_fov_rad < PI)
    {
        return HIDDEN;
    }

    let up = direction_y.clamp(-1.0, 1.0);
    // R32 140070760: EM+7ac. The day branch fades out just below the horizon.
    let gain = (1.0 - (1.0 - visibility).powi(2)) * (1.0 + up / 0.1).clamp(0.0, 1.0);
    if !gain.is_finite() || gain <= 0.0 {
        return HIDDEN;
    }

    // R32 140074d90: R+45cc would read the camera-biased, normalized Y if a bias were active.
    let rays = 0.5 * (1.0 - (1.0 - up).powf(3.5)) * gain.sqrt();
    let spread = (0.7 + 0.3 * rays.min(1.0)).powi(2);
    let falloff = -(vertical_fov_rad / 0.1).powi(2);
    let disk_clear = -(vertical_fov_rad / 0.04).powi(2);
    let [red, green, blue] = color_from_elevation(up.asin()).map(|channel| channel * gain);
    // R+45a8..45b4: interpolate from white to the day's disk tint by EM+7ac.
    let disk = [2.0_f32.sqrt(), 1.0, 0.5_f32.sqrt()].map(|channel| (1.0 - gain) + gain * channel);

    [
        [3.0, optics().ray_phase, 20.0 * rays * rays, rays],
        [falloff * spread, falloff, falloff / spread, disk_clear],
        [disk[0], disk[1], disk[2], 1.0],
        [red, green, blue, 0.1],
    ]
}

fn color_from_elevation(elevation: f32) -> [f32; 3] {
    // R32 14007d2b0 with the defaults of 14007a1f0, at λ = 0.725, 0.545, 0.465 μm.
    // The extinction coefficients sum Rayleigh, aerosol and ozone. Only the red band adds water absorption.
    let optical_angle = (0.15 * elevation + 0.04)
        .max(3.0 * elevation - 2.0)
        .max(0.0);
    let air_mass = 0.987_589_5
        / (optical_angle.sin() + 0.15 * (optical_angle.to_degrees() + 3.885).powf(-1.253));
    let red_water = 0.301_964_55 / (1.0 + 27.177_124 * air_mass).powf(0.45);
    let transmission = [0.072_155_33 + red_water, 0.183_150_17, 0.264_387_85]
        .map(|extinction| (-air_mass * extinction).exp());

    // 14007a4c0: normalize to luminance, fade by elevation, then multiply by the spectrum (14007cc50).
    let height = (1.0 + elevation).powi(2).min(1.0);
    let [red, green, blue] = transmission;
    let luminance = 0.29891 * red + 0.58661 * green + 0.11448 * blue;
    let scale = height * 0.782_829_46 / luminance.max(0.001);
    let spectrum = [1410.0, 1890.0, 2010.0];
    let color: [f32; 3] = std::array::from_fn(|i| {
        let transmission = height * transmission[i] + (1.0 - height) * luminance;
        // A+98 intensity 0.01, divided by 10 when 140070760 writes EM+6b0.
        transmission * scale * spectrum[i] * 0.001
    });

    let mean = color.iter().sum::<f32>() / 3.0;
    let saturation = color.map(|c| (c / mean.max(0.001) - 1.0).powi(2));
    let weight = (saturation.iter().sum::<f32>() / 3.0).min(1.0);
    color.map(|channel| weight * channel + (1.0 - weight) * mean)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() <= 2e-5 * expected.abs().max(1.0),
            "{actual} != {expected}"
        );
    }

    #[test]
    fn projection_follows_rotation_and_fov_without_translation() {
        use bevy::math::{Mat4, Vec3};
        let m = bevy::math::proj::perspective_infinite_reverse(42_f32.to_radians(), 16. / 9., 0.1);
        let sun = Vec3::new(0.1, 0.1, -1.).normalize().to_array();
        let a = project(sun, 1., m, m);
        assert!(a[0][2] > 0.5 && a[0][3] < 0.5);
        close(a[0][0], 16. / 9.);
        close((a[0][2] - 0.5) * a[0][0], 0.5 - a[0][3]);
        assert_eq!(a, project(sun, 1., m * Mat4::from_translation(Vec3::splat(1e3)), m));
        assert_eq!(project(sun, 0., m, m), [[0.; 4]; 5]);
        assert_eq!(project([0., 0., 1.], 1., m, m), [[0.; 4]; 5]);
        assert_eq!(project([0., -0.5, -0.866], 1., m, m), [[0.; 4]; 5]);
    }

    #[test]
    fn benchmark_daylight() {
        // Reference evaluation of the R32 tables and formulas at the three outdoor lobby times.
        for (hour, minute, tilt, rgb, rays) in [
            (14, 20, 35, [1.265_790, 1.263_301, 1.253_818], 0.489_788),
            (9, 30, 40, [1.260_030, 1.226_290, 1.183_860], 0.481_100),
            (12, 10, 50, [1.257_591, 1.230_989, 1.194_656], 0.486_297),
        ] {
            let hour_angle = ((hour as f32 + minute as f32 / 60.0 - 12.0) * 15.0).to_radians();
            let up = hour_angle.cos() * (tilt as f32).to_radians().cos();
            let p = parameters(up, 1.0, 0.9);
            close(p[0][3], rays);
            close(p[0][2], 20.0 * rays * rays);
            for (actual, expected) in p[3].into_iter().zip(rgb) {
                close(actual, expected);
            }
        }
    }

    #[test]
    fn disks_and_rays_follow_vertical_fov() {
        let zenith = parameters(1.0, 1.0, 0.5);
        assert_eq!(zenith[0], [3.0, optics().ray_phase, 5.0, 0.5]);
        close(zenith[1][0], -25.0 * 0.85_f32.powi(2));
        close(zenith[1][1], -25.0);
        close(zenith[1][2], -25.0 / 0.85_f32.powi(2));
        close(zenith[1][3], -156.25);
        close(zenith[2][0], 2.0_f32.sqrt());
        close(zenith[2][2], 0.5_f32.sqrt());
        let wider = parameters(1.0, 1.0, 1.0);
        for (fixed, scaled) in zenith[1].into_iter().zip(wider[1]) {
            close(scaled, 4.0 * fixed);
        }
        assert_eq!(zenith[3], wider[3]);
    }

    #[test]
    fn flare_constant_layout_and_quarter_scale() {
        let fov = PI / 4.0;
        let sun = [
            [16.0 / 9.0, 1.0, 0.75, 0.625],
            [0.0; 4],
            [0.0; 4],
            [1.4, 1.0, 0.7, 1.0],
            [1.25, 1.0, 0.75, 0.1],
        ];
        let [c0, c1, c2, c3, window] = flare(&sun, 0.6, fov, (2560, 1440)).unwrap();
        assert_eq!(&c0[..2], &[0.5, -0.25]);
        close(c0[2], 7.343_024);
        close(c0[3], 0.4);
        close(c1[0], 0.1);
        close(c1[1], 0.08);
        close(c1[2], 0.06);
        close(c1[3], 1.0);
        close(c2[0], 0.0);
        close(c2[1], 0.949_798_17);
        close(c2[2], 0.066_935_76);
        close(c2[3], 0.2);
        close(c3[0], 1.0 / 640.0);
        close(c3[1], 1.0 / 360.0);
        close(window[0], 0.028_647_89);
        close(window[1], 0.050_929_58);
        close(window[2] + 0.5 * window[0], 0.75);
        close(window[3] + 0.5 * window[1], 0.625);
        close(optics().ray_phase, 0.111_742_29);

        let tighter = flare(&sun, 0.6, fov / 2.0, (2560, 1440)).unwrap();
        assert!(tighter[0][2] > c0[2]);
        close(tighter[4][1], 2.0 * window[1]);
        close(tighter[0][3], c0[3]);
    }

    #[test]
    fn flare_rejects_hidden_sun_and_invalid_camera() {
        let sun = [[1.0, 1.0, 0.5, 0.5]; 5];
        let size = (1920, 1080);
        assert!(flare(&sun, 0.6, 0.75, size).is_some());
        assert!(flare(&[[0.0; 4]; 5], 0.6, 0.75, size).is_none());
        assert!(flare(&sun, 0.6, f32::NAN, size).is_none());
        assert!(flare(&sun, 0.6, 0.75, (0, 1080)).is_none());
        let mut offscreen = sun;
        offscreen[0][2] = 1.01;
        assert!(flare(&offscreen, 0.6, 0.75, size).is_none());
    }

    #[test]
    fn flare_skips_the_draw_when_clear_sky_cannot_pass_the_cutoff() {
        let mut sun = [[1.0, 1.0, 0.5, 0.5]; 5];
        let size = (1920, 1080);
        sun[4][1] = 0.25;
        assert!(flare(&sun, 0.5, PI / 4.0, size).is_none());
        sun[4][1] = 0.5;
        assert!(flare(&sun, 0.5, PI / 4.0, size).is_none());
        sun[4][1] = 0.75;
        assert!(flare(&sun, 0.5, PI / 4.0, size).is_some());
    }

    #[test]
    fn weather_gain_scales_irradiance_and_ray_strength() {
        let clear = parameters(0.6, 1.0, 0.7);
        let dimmed = parameters(0.6, 0.5, 0.7);
        close(dimmed[3][0], clear[3][0] * 0.75);
        close(dimmed[0][3], clear[0][3] * 0.75_f32.sqrt());
        close(dimmed[2][0], 0.25 + 0.75 * 2.0_f32.sqrt());
    }

    #[test]
    fn horizon_and_night() {
        let horizon = parameters(0.0, 1.0, 0.7);
        assert_eq!(horizon[0][3], 0.0);
        assert!(horizon[3][0] > 0.0);
        let twilight = parameters(-0.05, 1.0, 0.7);
        close(twilight[2][0], 0.5 + 0.5 * 2.0_f32.sqrt());
        assert!(twilight[3][0] > 0.0);
        for (up, visibility, fov) in [
            (-0.1, 1.0, 0.7),
            (-0.8, 1.0, 0.7),
            (0.7, 0.0, 0.7),
            (0.7, 1.0, 0.0),
        ] {
            assert_eq!(parameters(up, visibility, fov), [[0.0; 4]; 4]);
        }
    }
}
