//! The headless pack tests exercise combat and MapEffects without reading the
//! client's level VFX rules. Keep the native placement contract in a data test.

use serde::Deserialize;
use std::{collections::BTreeSet, fs, io::ErrorKind, path::PathBuf};
use xivsim_xivformats::{layer::InstanceKind, lgb::LgbFile};

const EFFECT_DIR: &str = "bg/ffxiv/roc_r1/common/vfx/eff/";
const SQUARE: &[&str] = &["p1", "p3", "p4", "p6"];
const ROUND: &[&str] = &["p2", "p5", "p7"];
const COURT: &[&str] = &["p3", "p4", "p6"];
const BORDER_PREFIX: &str = "bg/ffxiv/roc_r1/common/vfx/eff/b2416";
const FIRE: [&str; 4] = [
    "b2427fire1_h1.avfx",
    "b2427fire2_h1.avfx",
    "b2427fire3_h1.avfx",
    "b2427fire4_h1.avfx",
];

#[derive(Deserialize)]
struct Rules {
    level_obsets: bool,
    level_start: Vec<LevelStart>,
    level_phases: Vec<PhaseRule>,
}

#[derive(Deserialize)]
struct PhaseRule {
    avfx: String,
    phases: Vec<String>,
}

#[derive(Deserialize)]
struct LevelStart {
    avfx: String,
    instances: Vec<u32>,
    #[serde(default)]
    phases: Vec<String>,
    #[serde(default)]
    obset_phases: Vec<String>,
    #[serde(default)]
    hides_deathwall: bool,
    trigger: Option<i64>,
}

fn pack() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs/dsr")
}

fn rules() -> Rules {
    toml::from_str(&fs::read_to_string(pack().join("fx.toml")).expect("DSR effect rules"))
        .expect("valid DSR effect rules")
}

fn assert_phases(label: &str, actual: &[String], expected: &[&str]) {
    let mut actual: Vec<_> = actual.iter().map(String::as_str).collect();
    let mut expected = expected.to_vec();
    actual.sort_unstable();
    expected.sort_unstable();
    assert_eq!(actual, expected, "{label}");
}

#[test]
fn dsr_native_vfx_keep_their_placements_rooms_and_start_mode() {
    let rules = rules();
    let theme: toml::Value =
        toml::from_str(&fs::read_to_string(pack().join("theme.toml")).expect("DSR theme"))
            .expect("valid DSR theme");
    assert!(
        theme["telegraph"].get("arena_edge").is_none(),
        "the original VFX replace the themed arena edge"
    );
    assert!(
        rules.level_obsets,
        "weather must select the native switches"
    );

    let index: toml::Value = toml::from_str(
        &fs::read_to_string(pack().join("game/index.toml")).expect("DSR game index"),
    )
    .expect("valid DSR game index");
    let native: BTreeSet<_> = index["territory"]["968"]["layer"]["vfx.lgb:VFX_001"]["vfx"]
        .as_array()
        .expect("VFX_001 asset list")
        .iter()
        .map(|path| path.as_str().expect("VFX asset path"))
        .collect();

    let borders: &[(&str, &[u32], &[&str], &[&str])] = &[
        ("b2416dmg2a_h1.avfx", &[9158766], SQUARE, &[]),
        ("b2416dmg2b_h1.avfx", &[9158767], SQUARE, &[]),
        ("b2416dmgf2_h1.avfx", &[9068445], SQUARE, &[]),
        ("b2416crst2_h1.avfx", &[9090397], ROUND, &["p6"]),
        ("b2416crst3_h1.avfx", &[9090398], ROUND, &["p6"]),
        (
            "b2416crst5_h1.avfx",
            &[
                9161227, 9161228, 9161230, 9161231, 9161232, 9161233, 9161236, 9161237,
            ],
            ROUND,
            &["p6"],
        ),
        ("b2416dmgf1_h1.avfx", &[9068444], &["p5", "p7"], &["p2", "p6"]),
        ("b2416dmgf3_h1.avfx", &[9158422], &["p2"], &[]),
    ];
    let scenery: &[(&str, &[u32], &[&str], &[&str])] = &[
        (FIRE[0], &[9091298, 9091299, 9093082, 9093089], COURT, &[]),
        (FIRE[1], &[9091275, 9093081], COURT, &[]),
        ("b2426sky_h1.avfx", &[9064490], &[], &["p2"]),
        ("b2435riko1_h1.avfx", &[9234887], &[], &["p6"]),
    ];

    let mut expected_border_paths = BTreeSet::new();
    for (border, expected) in [(true, borders), (false, scenery)] {
        for &(name, instances, phases, obset_phases) in expected {
            let path = format!("{EFFECT_DIR}{name}");
            assert!(
                native.contains(path.as_str()),
                "{path} is absent from VFX_001"
            );
            let mut matching = rules.level_start.iter().filter(|rule| rule.avfx == path);
            let rule = matching
                .next()
                .unwrap_or_else(|| panic!("missing start for {name}"));
            assert!(matching.next().is_none(), "duplicate start for {name}");
            let mut actual = rule.instances.clone();
            actual.sort_unstable();
            assert_eq!(actual.as_slice(), instances, "{name} instance IDs");
            assert_phases(name, &rule.phases, phases);
            assert_phases(name, &rule.obset_phases, obset_phases);
            assert_eq!(rule.trigger, None, "{name} uses its own AVFX scheduler");
            assert_eq!(rule.hides_deathwall, border, "{name}");
            if border {
                assert!(
                    rules.level_phases.iter().all(|rule| rule.avfx != path),
                    "{name} has a second room filter"
                );
                expected_border_paths.insert(path);
            }
        }
    }
    let active_borders: BTreeSet<_> = rules
        .level_start
        .iter()
        .filter(|rule| rule.hides_deathwall || rule.avfx.starts_with(BORDER_PREFIX))
        .map(|rule| rule.avfx.clone())
        .collect();
    assert_eq!(
        active_borders, expected_border_paths,
        "approved native border starts"
    );

    for (index, name) in FIRE.into_iter().enumerate() {
        let path = format!("{EFFECT_DIR}{name}");
        assert!(
            native.contains(path.as_str()),
            "{path} is absent from VFX_001"
        );
        let filters: Vec<_> = rules
            .level_phases
            .iter()
            .filter(|rule| rule.avfx == path)
            .collect();
        assert_eq!(filters.len(), 1, "{name} room filter");
        assert_phases(name, &filters[0].phases, COURT);
        if index >= 2 {
            assert!(
                rules.level_start.iter().all(|rule| rule.avfx != path),
                "{name} is automatic"
            );
        }
    }
}

#[test]
fn dsr_native_vfx_match_the_lgb_when_pack_assets_are_available() {
    // The exported pack asset is optional in a checkout. The data test above
    // always runs, and neither test reads an installed game directory.
    let path = pack().join("game/bg/ffxiv/roc_r1/fld/r1fz/level/vfx.lgb");
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return,
        Err(error) => panic!("{}: {error}", path.display()),
    };
    let lgb = LgbFile::parse(&bytes).expect("valid DSR vfx.lgb");
    let layer = lgb.layer("VFX_001").expect("native VFX_001 layer");
    let rules = rules();
    for rule in &rules.level_start {
        let native_fire = FIRE
            .iter()
            .any(|name| rule.avfx == format!("{EFFECT_DIR}{name}"));
        if !rule.hides_deathwall && !native_fire && rule.obset_phases.is_empty() {
            continue;
        }
        for id in &rule.instances {
            let instance = layer
                .instances
                .iter()
                .find(|instance| instance.instance_id == *id)
                .unwrap_or_else(|| panic!("missing LGB placement {id}"));
            let InstanceKind::Vfx(effect) = &instance.kind else {
                panic!("placement {id} is not VFX")
            };
            assert_eq!(effect.asset_path, rule.avfx, "LGB placement {id}");
            assert_eq!(effect.is_auto_play, 0, "explicit start for placement {id}");
        }
    }
    let fire_autoplay: Vec<_> = layer
        .instances
        .iter()
        .filter_map(|instance| {
            let InstanceKind::Vfx(effect) = &instance.kind else {
                return None;
            };
            FIRE.iter()
                .any(|name| effect.asset_path == format!("{EFFECT_DIR}{name}"))
                .then_some(effect.is_auto_play)
        })
        .collect();
    assert_eq!(fire_autoplay.len(), 14, "native fire placements");
    assert_eq!(
        fire_autoplay.into_iter().filter(|&auto| auto == 1).count(),
        8,
        "AutoPlay fire placements"
    );
}
