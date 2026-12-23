//! Ambient lighting of one territory at its scene time. See docs/tech/decor-re/ambient-weather.md.
//! The CPU samples the time tracks once. A change of camera orientation only needs three dot products per SH term.

use xivsim_xivformats::amb::{AmbFile, AmbientSh, SkyLights, WeatherSlots};
use xivsim_xivformats::envb::{EnvbEntry, EnvbFile};

use crate::frame::EnvTone;

const SKY_LIGHTS: &str = "bgcommon/nature/sky/ambient/skylight.amb";

/// Evaluate the quadratic irradiance matrix at one of the six face centres. Only one
/// coordinate is nonzero there, so all four cross terms drop out (R32 140086970).
fn axis_irradiance(c: &[f32; 9], face: usize) -> f32 {
    let sign = if face % 2 == 0 { 1.0 } else { -1.0 };
    let (l1, l2) = match face / 2 {
        0 => (c[3], 0.429043 * c[8]),
        1 => (c[1], -0.511664 * c[8]),
        _ => (c[2], 0.743125 * c[6]),
    };
    0.886227 * c[0] - 0.247708 * c[6] + sign * 1.023328 * l1 + l2
}

/// For one camera orientation the six visibility-weighted lobes are affine in
/// the view direction. Precompute the three derivatives once per weather.
#[derive(Clone, Debug)]
struct Probe {
    base: AmbientSh,
    view: [[[f32; 4]; 3]; 3],
}

impl Probe {
    fn new(base: AmbientSh) -> Self {
        Self { base, view: [[[0.0; 4]; 3]; 3] }
    }

    fn sample(&self, back: [f32; 3]) -> AmbientSh {
        let mut sh = self.base;
        for (c, out) in sh.iter_mut().enumerate() {
            for (i, v) in out[..4].iter_mut().enumerate() {
                *v += self.view[0][c][i] * back[0] + self.view[1][c][i] * back[1] + self.view[2][c][i] * back[2];
            }
        }
        sh
    }
}

/// Sky as six coloured directional lobes (140070760), attenuated by each location's
/// sky visibility (14006fa90). Store only the L0/L1 terms actually read by the shaders.
fn add_sky(local: &mut Probe, visibility: &[f32; 9], sky: &AmbientSh, env: &EnvbEntry, gain: f32) {
    let Some(light) = env.light else { return };
    let power = light.w[0] * light.w[0];
    let (fog, mix) = env.fog.map(|f| ([f.v[0], f.v[1], f.v[2]], f.v[8].clamp(0.0, 1.0))).unwrap_or_default();
    for c in local.base.iter_mut().flatten() {
        *c *= power;
    }
    for face in 0..6 {
        let visibility = axis_irradiance(visibility, face).clamp(0.0, 1.0);
        if visibility == 0.0 {
            continue;
        }
        let weight = match face {
            2 => 0.5,
            3 => 0.0,
            _ => 0.125,
        };
        let mut rgb = [0.0; 3];
        for i in 0..3 {
            let from_sky = axis_irradiance(&sky[i], face) * gain * weight;
            rgb[i] = from_sky + (fog[i] / 6.0 - from_sky) * mix;
        }
        let y = 0.29891 * rgb[0] + 0.58661 * rgb[1] + 0.11448 * rgb[2];
        // The duty keys have neutral hue (w12 == 0.5). Split 1 - 0.25 * (1 - dot(view, face)).
        // The sky intensity applies once to the face and again to the full irradiance.
        let l1 = [3, 1, 2][face / 2];
        let sign = if face % 2 == 0 { 1.0 } else { -1.0 };
        for (i, v) in rgb.into_iter().enumerate() {
            let value = (y + (v - y) * light.w[1]).max(0.0) * power * power * visibility;
            for (k, term) in [(0, 1.128380 * value), (l1, 1.954412 * sign * value)] {
                local.base[i][k] += 0.75 * term;
                local.view[face / 2][i][k] += sign * 0.25 * term;
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct WeatherAmbient {
    pub time: Option<f32>,
    pub tilt: i32,
    pub reduced_camera_light: bool,
    pub project_decals_on_water: bool,
    /// At least one nonzero sky visibility coefficient in the ambient volume.
    pub sky_visible: bool,
    /// Optional per-level directional source, independent of global duty diagnostics.
    pub directional: Option<super::sun::Sun>,
    /// Sample a matching Bevy directional shadow map for this source.
    pub directional_shadows: bool,
    /// Optional calibrated exposure S for fog where the runtime light reading is unavailable.
    pub fog_exposure: Option<f32>,
    pub(crate) fallback: Option<AmbientSh>,
    keys: Vec<(u32, Probe)>,
}

impl WeatherAmbient {
    pub(super) async fn load(files: &dyn super::cpu::GameFiles, plan: &super::cpu::ArenaPlan, lvb: Option<&[u8]>, amb: &AmbFile) -> Self {
        if let Some(weather) = plan.cached_weather.as_ref() {
            return weather.clone();
        }
        let Some(mut slots) = lvb.and_then(WeatherSlots::from_lvb) else { return Self::default() };
        if let Some(time) = plan.time_override {
            slots.time = time;
        }
        let mut weather = Self::from_files(slots, amb);
        let Some(visibility) = amb.sky_visibility().filter(|v| v.iter().all(|x| x.is_finite()) && v.iter().any(|&x| x != 0.0)) else {
            // Enclosed interiors have no visible sky. Avoid reading the global atlas.
            return weather;
        };
        weather.sky_visible = true;
        let Some(path) = plan.envb.as_deref() else { return weather };
        let Some(env) = files.read(path).await.ok().and_then(|d| EnvbFile::parse_at(&d, slots.time).ok()) else { return weather };
        let Ok(bytes) = files.read(SKY_LIGHTS).await else { return weather };
        let Some(atlas) = SkyLights::parse(&bytes) else { return weather };
        for (id, sh) in &mut weather.keys {
            let Some(entry) = env.entries.get(id) else { continue };
            let Some((sky_id, gain)) = entry.sky_light else { continue };
            let Some(sky) = atlas.sample(sky_id, slots.time) else { continue };
            add_sky(sh, &visibility, &sky, entry, gain);
        }
        weather
    }

    pub fn from_files(scene: WeatherSlots, amb: &AmbFile) -> Self {
        let mut keys = Vec::new();
        for (slot, &id) in scene.ids.iter().enumerate() {
            if id != 0 && !keys.iter().any(|&(known, _)| known == u32::from(id)) {
                if let Some(sh) = amb.sample(slot, scene.time) {
                    keys.push((u32::from(id), Probe::new(sh)));
                }
            }
        }
        Self { time: Some(scene.time), tilt: scene.tilt, reduced_camera_light: scene.reduced_camera_light, project_decals_on_water: scene.project_decals_on_water, keys, ..Self::default() }
    }

    pub fn sample(&self, env: &EnvTone, back: [f32; 3]) -> Option<AmbientSh> {
        let key = |id| self.keys.iter().find(|k| k.0 == id).map(|k| k.1.sample(back)).or(self.fallback);
        let b = key(env.id)?;
        let Some((a, t)) = env.blend_from.and_then(|(id, t)| key(id).map(|k| (k, t))) else {
            return Some(b);
        };
        Some(std::array::from_fn(|c| std::array::from_fn(|i| a[c][i] + t * (b[c][i] - a[c][i]))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_xivformats::amb::AmbKey;

    #[test]
    fn only_visible_sky_contributes_and_camera_direction_weights_opposite_faces() {
        let light = xivsim_xivformats::envb::LightKey {
            time: 57_600.0,
            colour: [[0.0; 3]; 3],
            intensity: [0.0; 3],
            w: [1.0, 1.0, 0.0, 0.5, 1.0, 0.0, 0.0, 0.5],
            v007: true,
        };
        let env = EnvbEntry { light: Some(light), ..Default::default() };
        let mut sky = [[0.0; 9]; 3];
        sky[2][0] = 1.0;
        let mut probe = Probe::new([[0.0; 9]; 3]);
        add_sky(&mut probe, &[0.0; 9], &sky, &env, 1.0);
        assert_eq!(probe.sample([0.0, 1.0, 0.0]), [[0.0; 9]; 3]);

        // Visibility for +Y only. This isolates both the 1/2 weight and the camera factor.
        let mut open = [0.0; 9];
        open[1] = 1.0;
        add_sky(&mut probe, &open, &sky, &env, 1.0);
        let above = probe.sample([0.0, 1.0, 0.0]);
        let below = probe.sample([0.0, -1.0, 0.0]);
        assert!((above[2][0] - 0.5).abs() < 1e-5);
        assert!((above[2][1] - 0.8660254).abs() < 1e-5);
        assert!((below[2][0] - 0.25).abs() < 1e-5);
        assert_eq!(above[0], [0.0; 9]);
        assert_eq!(above[2][2..], [0.0; 7]);
    }

    #[test]
    fn use_scene_slots_not_sorted_ids_then_blend_once() {
        let mut scene = WeatherSlots { ids: [0; 32], time: 43_200.0, tilt: 0, reduced_camera_light: false, project_decals_on_water: false };
        scene.ids[2] = 105;
        scene.ids[7] = 71;
        let mut amb = AmbFile { magic: 0x424d41, version: 1, header: vec![0; 43], keys: Vec::new() };
        amb.header[13] = 2;
        amb.header[18] = 1;
        for (time, v) in [(0.0, 0.0), (64_800.0, 3.0), (0.0, 6.0)] {
            amb.keys.push(AmbKey { time, sh: [[v; 9]; 3] });
        }
        let w = WeatherAmbient::from_files(scene, &amb);
        let a = EnvTone::builtin(105).unwrap();
        let b = EnvTone::builtin(71).unwrap();
        assert_eq!(w.sample(&a, [0.0; 3]), Some([[2.0; 9]; 3]));
        assert_eq!(w.sample(&a.lerp(b, 0.25), [0.0; 3]), Some([[3.0; 9]; 3]));
        assert_eq!(w.sample(&a.lerp(b, 1.0), [0.0; 3]), Some([[6.0; 9]; 3]));
        assert!(w.sample(&EnvTone::builtin(2).unwrap(), [0.0; 3]).is_none());
    }
}
