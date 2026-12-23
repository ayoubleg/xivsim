use super::LocalFiles;
use std::collections::{BTreeMap, BTreeSet};
use xivsim_render::bg::GameFiles;
use xivsim_xivformats::layer::asset_type::LAY_LIGHT;
use xivsim_xivformats::lgb::LgbFile;
use xivsim_xivformats::obsb::ObsbFile;

const DAY_SECONDS: f32 = 86_400.0;
const CREATOR_OBSETS: &str = "bgcommon/env/obset/ffxiv_obset/obset_zon_z1/obset_z1_chr/";
const ZONE_NIGHT: &str = "bgcommon/env/obset/common_obset/obset_all/obset_day/obset_day_night.obsb";

pub(super) async fn hidden_lights(
    files: &LocalFiles,
    lgb: &LgbFile,
    weather: u32,
    time: f32,
) -> BTreeSet<u32> {
    let mut hidden = BTreeSet::new();
    if !time.is_finite() {
        return hidden;
    }
    let mut states = BTreeMap::new();
    for light in lgb
        .layers
        .iter()
        .flat_map(|layer| &layer.ob_set_referenced)
        .filter(|reference| reference.asset_type == LAY_LIGHT)
    {
        let path = light.ob_set_asset_path.as_str();
        let enabled = if let Some(&state) = states.get(path) {
            state
        } else {
            let state = match files.read(path).await {
                Ok(bytes) => ObsbFile::parse(&bytes).ok().and_then(|obsb| obsb.enabled_at(weather, time)),
                Err(_) => benchmark_default(path, weather, time.rem_euclid(DAY_SECONDS)),
            };
            states.insert(path, state);
            state
        };
        if enabled == Some(false) {
            hidden.insert(light.instance_id);
        }
    }
    hidden
}

/// The corresponding OBSB keys in the benchmark data, for incomplete local installs.
fn benchmark_default(path: &str, weather: u32, time: f32) -> Option<bool> {
    let day = (21_600.0..64_800.0).contains(&time);
    if path == ZONE_NIGHT && weather == 2 {
        return Some(!day);
    }
    let file = path.strip_prefix(CREATOR_OBSETS)?;
    match (file, weather) {
        ("obset_chr_noon.obsb", 2) | ("obset_z1c1_noon.obsb", 1..=5) => return Some(day),
        ("obset_chr_night.obsb", 2) | ("obset_z1c1_night.obsb", 1..=5) => return Some(!day),
        _ => {}
    }
    let legacy_weather = match file {
        "obset_z1c1_lightset11.obsb" => 1,
        "obset_z1c1_lightset12.obsb" => 2,
        "obset_z1c1_lightset13.obsb" => 3,
        "obset_z1c1_lightset14.obsb" => 4,
        "obset_z1c1_lightset15.obsb" => 5,
        _ => return None,
    };
    matches!(weather, 1..=5 | 11..=15).then_some(!day && weather == legacy_weather)
}
