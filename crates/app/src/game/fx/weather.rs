//! The territory's weather as the sim sets it (`WorldView::weather`, script `weather(id, transition_s)`): the active
//! entry of the territory's environment file (tone map, adaptation, colour filter with its tint), blended from the
//! previous entry over the transition (the EnvManager blends the keyset outputs linearly over the time sent with the
//! weather change, ref/apricot_port/constbuf/envb_active_entry_tea.md section 1).
//!
//! Everything is a function of the view's run tick: a pause holds the blend, a seek lands on the right entry.

use xivsim_render::frame::EnvTone;
use xivsim_sim_core::Weather;

/// The entry shown at run tick `run_tick` (fractional) for the weather `w`. `None`: the environment file has no such id.
pub fn env_at(w: &Weather, run_tick: f64) -> Option<EnvTone> {
    let cur = EnvTone::of(w.id)?;
    let t = (run_tick - w.at_run_tick as f64) / 60.0;
    match w.from.and_then(EnvTone::of) {
        Some(prev) if w.transition_s > 0.0 && t < w.transition_s => Some(prev.lerp(cur, (t / w.transition_s).max(0.0) as f32)),
        _ => Some(cur),
    }
}

/// (GPU volume id, preferred path, legacy fallback). Weather ids do not index sky textures.
/// Keep author overrides, including the manually chosen hour of the DSR opening.
pub(super) fn sky_plan(weather: u32, sky: Option<u32>, hour: Option<f32>, path: &str) -> (u32, String, Option<String>) {
    let volume = |id| format!("bgcommon/nature/sky/texture/sky_{id:03}.tex");
    if let Some(id) = sky.filter(|&id| (1..600).contains(&id) && id != weather && hour.is_none()) {
        if path == volume(weather) {
            return (id, volume(id), Some(path.to_owned()));
        }
    }
    let id = path.rsplit('/').next().and_then(|p| p.strip_prefix("sky_")).and_then(|p| p.strip_suffix(".tex")).and_then(|s| s.parse().ok()).unwrap_or(weather);
    (id, path.to_owned(), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sky_id_is_independent_of_weather_and_respects_pinned_paths() {
        let path = "bgcommon/nature/sky/texture/sky_066.tex";
        assert_eq!(sky_plan(66, Some(131), None, path), (131, "bgcommon/nature/sky/texture/sky_131.tex".into(), Some(path.into())));
        assert_eq!(sky_plan(66, Some(131), Some(18.0), path), (66, path.into(), None));
        assert_eq!(sky_plan(66, Some(131), None, "pack/sky_332.tex"), (332, "pack/sky_332.tex".into(), None));
        assert_eq!(sky_plan(66, Some(600), None, path), (66, path.into(), None));
        assert_eq!(sky_plan(66, None, None, path), (66, path.into(), None));
    }

    #[test]
    fn blends_over_the_transition_then_holds() {
        // Temporal Stasis: 71 -> 72 over 1.0 s (built-in copy of genv_d2az.envb when no file is installed)
        let w = Weather { id: 72, from: Some(71), at_run_tick: 600, transition_s: 1.0 };
        assert_eq!(env_at(&w, 600.0).unwrap().filter, EnvTone::of(71).unwrap().filter);
        let half = env_at(&w, 630.0).unwrap();
        assert!((half.filter[1] - (-0.35)).abs() < 1e-6 && (half.tint[3] - 0.075).abs() < 1e-6);
        assert_eq!(env_at(&w, 660.0).unwrap(), EnvTone::of(72).unwrap());
        assert_eq!(env_at(&w, 9000.0).unwrap().tint, [1.0, 211.0 / 255.0, 127.0 / 255.0, 0.15]);
        // the first weather of a run is shown at once; an unknown id shows nothing
        let first = Weather { id: 108, from: None, at_run_tick: 0, transition_s: 1.0 };
        assert_eq!(env_at(&first, 0.0).unwrap().id, 108);
        assert!(env_at(&Weather { id: 7, from: None, at_run_tick: 0, transition_s: 0.0 }, 0.0).is_none());
    }
}
