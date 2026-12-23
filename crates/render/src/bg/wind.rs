//! The vegetation animation of bg.shpk. See docs/tech/decor-re/waving.md.
//! The CPU carries one pair of counters per placement. The vertex shader combines
//! that phase with the linear COLOR1 mask for each vertex, including in the depth pass.

use bevy::prelude::*;
use xivsim_xivformats::envb::WindKey;

use super::BgWindInstance;

/// The component curve in Bench80 140073f20, used after two different wind transforms.
pub(super) fn compress(v: f32) -> f32 {
    if v.abs() <= 1.0 { v } else { v.signum() * (1.0 + v.abs().ln()) }
}

/// 140494520 / 140494b90. The lookup takes the length of the *unscaled* mixed wind.
fn strength(speed: f32) -> f32 {
    let curve = [(8., 0.4), (15., 0.55), (20., 0.7), (30., 1.)];
    for [(a, x), (b, y)] in curve.windows(2).map(|p| [p[0], p[1]]) {
        if speed < b {
            return x + (y - x) * ((speed - a) / (b - a)).max(0.);
        }
    }
    1.
}

/// 140073f20 writes the vector at Graphics + 0x29480. 1402932d0 rotates that
/// vector and world up to view space. Our vertex pass applies both before the view.
fn displacement(key: Option<WindKey>) -> Vec3 {
    let Some(key) = key else { return Vec3::ZERO };
    let v = Vec3::from_array(key.world_velocity());
    let speed = v.length();
    if !speed.is_finite() { return Vec3::ZERO; }
    Vec3::from_array(v.to_array().map(|x| compress(2. * x))) * strength(speed)
}

// 141eb50f8 is the benchmark's C runtime rand(). A local stream (default seed)
// keeps the layout stable on reload and never consumes the encounter RNG. The
// original process may have advanced its stream before creating the first model.
struct Stream(u32);

impl Stream {
    fn next(&mut self) -> u16 {
        self.0 = self.0.wrapping_mul(214013).wrapping_add(2531011);
        ((self.0 >> 16) & 0x7fff) as u16
    }
}

struct Wave {
    initial: [u16; 2],
}

/// 140295b20 initializes 256 values. 140290210 then seeds the phase (+0x20)
/// and the continuous noise-table position (+0x22) independently for each model.
pub(super) struct Animation {
    random: Stream,
    noise: [f32; 256],
    seeds: Vec<Wave>,
    pub rows: Vec<BgWindInstance>,
    pub direction: Vec3,
    last: Option<(u16, Vec3)>,
}

impl Default for Animation {
    fn default() -> Self {
        let mut random = Stream(1);
        let noise = std::array::from_fn(|_| f32::from(random.next()) / 32767.);
        Self { random, noise, seeds: Vec::new(), rows: Vec::new(), direction: Vec3::ZERO, last: None }
    }
}

impl Animation {
    /// Storage tag zero is reserved. All submeshes in one placement share a tag.
    pub fn place(&mut self, sky: u8) -> u32 {
        self.seeds.push(Wave { initial: [self.random.next(), self.random.next()] });
        self.rows.push(BgWindInstance { sky_visibility: f32::from(sky) / 255. + 0.001, ..default() });
        self.rows.len() as u32
    }

    /// The benchmark advances each 16-bit counter by truncating dt * 512
    /// (140291290, environment + 0xbf0 = 1). Sample the held clock in the same
    /// units so that scrubbing, pause and high refresh rates cannot desync it.
    pub fn sample(&mut self, clock: f64, wind: Option<WindKey>) -> bool {
        if self.rows.is_empty() || !clock.is_finite() { return false; }
        let ticks = (clock * 512.).rem_euclid(65536.) as u16;
        let direction = displacement(wind);
        if self.last == Some((ticks, direction)) { return false; }
        self.last = Some((ticks, direction));
        self.direction = direction;
        for (row, seed) in self.rows.iter_mut().zip(&self.seeds) {
            let phase = seed.initial[0].wrapping_add(ticks);
            let noise = seed.initial[1].wrapping_add(ticks);
            let i = (noise >> 8) as usize;
            let f = f32::from(noise & 255) / 256.;
            row.phase = f32::from(phase & 2047) * (std::f32::consts::TAU / 2048.);
            row.noise = self.noise[i] + (self.noise[(i + 1) & 255] - self.noise[i]) * f;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_xivformats::envb::WindLayer;

    #[test]
    fn response_uses_the_mixed_velocity_not_the_cloud_gain() {
        let layer = |degrees: f32, speed| WindLayer { azimuth: degrees.to_radians(), elevation: 0., speed };
        let key = WindKey { time: 43200., layers: [layer(-90., 8.), layer(-60., 1.)] };
        let d = displacement(Some(key));
        assert!((d.x - (-1.4673)).abs() < 0.001 && (d.z + 0.044444).abs() < 0.0001);
        assert_eq!(d.y, 0.);
        assert_eq!(displacement(None), Vec3::ZERO);
        for (speed, expected) in [(0., 0.4), (8., 0.4), (15., 0.55), (17.5, 0.625), (20., 0.7), (30., 1.), (31., 1.)] {
            assert!((strength(speed) - expected).abs() < 1e-6);
        }
    }

    #[test]
    fn placements_have_independent_phases_and_a_reversible_clock() {
        let mut waves = Animation::default();
        assert!(!waves.sample(0., None));
        assert_eq!(waves.place(255), 1);
        assert_eq!(waves.place(127), 2);
        assert!(waves.sample(0., None));
        let start = waves.rows[0];
        assert!((start.sky_visibility - 1.001).abs() < 1e-6);
        assert_ne!(start.phase, waves.rows[1].phase);
        assert!(!waves.sample(0., None));
        assert!(waves.sample(1., None));
        assert!((waves.rows[0].phase - start.phase).sin() > 0.999);
        assert_ne!(waves.rows[0].noise, start.noise);
        assert!(waves.sample(128., None));
        assert_eq!(start.phase, waves.rows[0].phase);
        assert_eq!(start.noise, waves.rows[0].noise);
        assert!(!waves.sample(0., None));
    }
}
