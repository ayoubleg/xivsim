//! The environment set of TEA (`genv_d2az.envb`, `packs/common/game`): the kind 9 / kind 10 keys of its six entries
//! against the words listed in docs/tech/p4-enrage-stasis-re.md B and ref/apricot_port/constbuf/envb_active_entry_tea.md
//! section 4. Skipped when the pack's game files are not on this machine.

use std::path::{Path, PathBuf};

use xivsim_extract::sqpack::SqPack;
use xivsim_xivformats::envb::{EnvbFile, WindLayer};

fn file() -> Option<Vec<u8>> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packs/common/game/bgcommon/env/global/ex1_genv/genv_dra_d2/genv_d2_alx/genv_d2az.envb");
    std::fs::read(p).ok()
}

#[test]
fn tea_entries() {
    let Some(d) = file() else { return };
    let f = EnvbFile::parse(&d).unwrap();
    assert_eq!(f.entries.keys().copied().collect::<Vec<_>>(), vec![2, 71, 72, 105, 108, 132]);
    assert!(f.entries.values().all(|e| e.sky_light == Some((117, 1.0))));
    assert_eq!(f.entries[&105].tone, Some([2.0, 0.27, 1.0, 3.0, 0.95, 0.75]));
    assert_eq!(f.entries[&72].tone, Some([2.0, 0.3, 1.0, 3.0, 0.95, 0.001]));
    // Beyond Time 72: Sat -0.6, Fade 0.1, Contrast 0.05, Tint (255, 211, 127) strength 0.15
    let s = f.entries[&72].filter.unwrap();
    assert_eq!((s.lut_p1, s.sat, s.fade, s.contrast, s.tint_strength), (0.0, -0.6, 0.1, 0.05, 0.15));
    assert_eq!(s.tint, [1.0, 211.0 / 255.0, 127.0 / 255.0]);
    // 71, 108 and 132 share one filter; 105: Sat 0.1, Contrast 0.15; 2 has the flag: its w3 is the LUT curve
    for id in [71, 108, 132] {
        let s = f.entries[&id].filter.unwrap();
        assert_eq!((s.lut_p1, s.sat, s.fade, s.contrast, s.tint_strength), (0.0, -0.1, 0.05, 0.0, 0.0), "{id}");
    }
    let s = f.entries[&105].filter.unwrap();
    assert_eq!((s.sat, s.fade, s.contrast), (0.1, 0.0, 0.15));
    let s = f.entries[&2].filter.unwrap();
    assert_eq!((s.lut_p1, s.sat, s.fade, s.contrast), (0.3, 0.0, 0.0, 0.0));
}

/// Kind 13 of TEA: no fog in any entry (densities 0, flag 0); entry 105 holds the colour bytes 84 9b a5 ff in file order.
#[test]
fn tea_fog_blocks() {
    let Some(d) = file() else { return };
    let f = EnvbFile::parse(&d).unwrap();
    assert_eq!(f.entries.len(), 6);
    for (id, e) in &f.entries {
        let k = e.fog.unwrap_or_else(|| panic!("entry {id} has no kind 13"));
        assert!(k.v007, "{id}");
        assert_eq!((k.v[10], k.v[15], k.v[25]), (0.0, 0.0, 0.0), "{id}: no fog in TEA");
    }
    let k = f.entries[&105].fog.unwrap();
    assert_eq!(k.time, 43200.0);
    assert_eq!(k.v[0..4], [132.0 / 255.0, 155.0 / 255.0, 165.0 / 255.0, 1.0]);
    assert_eq!((k.v[4], k.v[5]), (20.0, 4.5));
    assert_eq!((k.v[11], k.v[13], k.v[18], k.v[20]), (-0.25, 10.0, 100.0, 16.0));
}

/// Kind 13 of DSR (`genv_r1fz.envb`): 13 entries; entry 1 is the only P1-candidate with fog (density, flag): colour bytes
/// ff ac 4c 72 in file order = orange (255, 172, 76) read as r, g, b, a.
#[test]
fn dsr_fog_blocks() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs/dsr/game");
    let Ok(d) = std::fs::read(root.join("bgcommon/env/global/ffxiv_genv/genv_roc_r1/genv_r1_fld/genv_r1fz.envb")) else { return };
    let f = EnvbFile::parse(&d).unwrap();
    assert_eq!(f.entries.len(), 13);
    assert!(f.entries.values().all(|e| e.fog.is_some_and(|k| k.v007 && k.time == 57600.0)));
    let k = f.entries[&1].fog.unwrap();
    assert_eq!(k.v[0..4], [1.0, 172.0 / 255.0, 76.0 / 255.0, 114.0 / 255.0]);
    assert_eq!(k.v[4..10], [300.0, 0.5, 1000.0, 1.0, 0.0, 0.0]);
    assert_eq!(k.v[10..21], [0.2, -0.25, 0.2, 800.0, 0.0, 0.0, -0.25, 0.0, 100.0, 1.0, 16.0]);
    assert_eq!(k.v[21..25], [1.0; 4]);
    assert_eq!(k.v[25], 1.0);
    // entry 2 (the pack's P1 weather): same layout, no density, flag 0, colour bytes 39 15 0c 88
    let k = f.entries[&2].fog.unwrap();
    assert_eq!((k.v[10], k.v[15], k.v[25]), (0.0, 0.0, 0.0));
    assert_eq!(k.v[0..4], [57.0 / 255.0, 21.0 / 255.0, 12.0 / 255.0, 136.0 / 255.0]);
    // fog entries: 1, 47, 105, 146 (density 0.2, flag 1)
    let fogged: Vec<u32> = f.entries.iter().filter(|(_, e)| e.fog.is_some_and(|k| k.v[10] > 0.0 && k.v[25] > 0.0)).map(|(i, _)| *i).collect();
    assert_eq!(fogged, vec![1, 47, 105, 146]);
}

/// Kind 7 (light shaft) of DSR: colour blocks (r, g, b, a, float I), then the scale float `f4` (0.1 in 1 / 47 / 105 / 146, 1.0
/// elsewhere) and `f5` (1.0). Entry 1: colour0 (102, 81, 51), radiance (76, 64, 45), both I = 1.
#[test]
fn dsr_shaft_blocks() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs/dsr/game");
    let Ok(d) = std::fs::read(root.join("bgcommon/env/global/ffxiv_genv/genv_roc_r1/genv_r1_fld/genv_r1fz.envb")) else { return };
    let f = EnvbFile::parse(&d).unwrap();
    let k = f.entries[&1].shaft.unwrap();
    assert_eq!((k.time, k.scale, k.f5), (57600.0, 0.1, 1.0));
    assert_eq!(k.colour, [102.0 / 255.0, 81.0 / 255.0, 51.0 / 255.0]);
    assert_eq!(k.radiance, [76.0 / 255.0, 64.0 / 255.0, 45.0 / 255.0]);
    assert_eq!(f.entries[&3].shaft.unwrap().scale, 1.0);
    // kind 9 k5 of entry 1 (0.01 > 0): the word that switches the exposure factor S on (fog-tint.md section 0)
    assert_eq!(f.entries[&1].tone.unwrap()[5], 0.01);
    // the colours are byte / 255 whatever the intensity float (the game's parser ignores it): every channel is a whole byte
    for (id, e) in &f.entries {
        if let Some(s) = e.shaft {
            for c in s.colour.iter().chain(&s.radiance) {
                assert!(((c * 255.0).round() - c * 255.0).abs() < 1e-3, "{id}: {c}");
            }
        }
    }
    let k = f.entries[&47].shaft.unwrap();
    assert_eq!((k.scale, k.colour), (0.1, [10.0 / 255.0, 74.0 / 255.0, 102.0 / 255.0]));
    // the interior entries may lack the block: a weather without kind 7 has no tint (the mesh is not drawn)
    for id in [1, 2, 3, 47, 59, 66, 67, 105, 146, 170] {
        assert!(f.entries[&id].shaft.is_some(), "{id}");
    }
}

/// Kind 7 of TEA (`genv_d2az.envb`): printed for the record; the test only checks that the walk does not fail.
#[test]
fn tea_shaft_blocks_parse() {
    let Some(d) = file() else { return };
    let f = EnvbFile::parse(&d).unwrap();
    eprintln!("{:?}", f.entries.iter().map(|(i, e)| (*i, e.shaft)).collect::<Vec<_>>());
}

/// The environment set of DSR (`genv_r1fz.envb`, territory 968): 13 entries = the 13 weather ids of `r1fz.lvb` (u16 at 0x13c, read 06/12:
/// 1, 2, 3, 44, 45, 46, 66, 67, 47, 59, 146, 170, 105). The tone words below were read from the file with an independent walk (scratch script).
/// Skipped when the pack's game files are not on this machine.
#[test]
fn dsr_entries() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs/dsr/game");
    let Ok(d) = std::fs::read(root.join("bgcommon/env/global/ffxiv_genv/genv_roc_r1/genv_r1_fld/genv_r1fz.envb")) else { return };
    let f = EnvbFile::parse(&d).unwrap();
    let ids = f.entries.keys().copied().collect::<Vec<_>>();
    assert_eq!(ids, vec![1, 2, 3, 44, 45, 46, 47, 59, 66, 67, 105, 146, 170]);
    for (id, sky) in [(66, 131), (3, 130), (46, 24), (47, 332), (170, 130)] {
        assert_eq!(f.entries[&id].sky_light, Some((sky, 1.0)));
    }
    if let Ok(lvb) = std::fs::read(root.join("bg/ffxiv/roc_r1/fld/r1fz/level/r1fz.lvb")) {
        let mut lvb_ids: Vec<u32> = (0..13).map(|i| u32::from(u16::from_le_bytes([lvb[0x13c + 2 * i], lvb[0x13d + 2 * i]]))).collect();
        lvb_ids.sort_unstable();
        assert_eq!(lvb_ids, ids);
    }
    // the ids the pack plays: P1 2, P2 45, P3 3, then 46 and 47 (AsuMech)
    assert_eq!(f.entries[&2].tone, Some([2.0, 0.45, 0.75, 4.0, 0.95, 0.5]));
    assert_eq!(f.entries[&45].tone, Some([2.0, 0.3, 0.8, 1.5, 0.95, 0.001]));
    assert_eq!(f.entries[&3].tone, Some([2.0, 0.4, 0.9, 3.0, 0.95, 0.1]));
    assert_eq!(f.entries[&46].tone, Some([2.0, 0.25, 0.5, 5.0, 0.95, 1.0]));
    assert_eq!(f.entries[&47].tone, Some([2.0, 0.2, 0.8, 2.0, 0.95, 0.01]));
    for id in &ids {
        assert!(f.entries[id].tone.is_some() && f.entries[id].filter.is_some(), "{id}");
    }
}

fn near(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5)
}

/// Kind 0 of DSR (loader 140083ee0; values read with an independent walk of the file): colour block 1 / 2 / 3 = `byte * I / 255`.
#[test]
fn dsr_light_blocks() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs/dsr/game");
    let Ok(d) = std::fs::read(root.join("bgcommon/env/global/ffxiv_genv/genv_roc_r1/genv_r1_fld/genv_r1fz.envb")) else { return };
    let f = EnvbFile::parse(&d).unwrap();
    assert!(f.entries.values().all(|e| e.light.is_some_and(|k| k.v007 && k.time == 57600.0 && k.w[3] == 0.5)));
    // 3 (P4, P6): colour 1 (178, 209, 255) x 1.5, the other two black
    let k = f.entries[&3].light.unwrap();
    assert!(near(k.colour[0], [178.0 * 1.5 / 255.0, 209.0 * 1.5 / 255.0, 1.5]));
    assert_eq!((k.colour[1], k.colour[2], k.intensity), ([0.0; 3], [0.0; 3], [1.5, 1.0, 1.0]));
    // 59 (P3): (255, 173, 127) x 1.2, black, (153, 187, 255) x 0.7; w2 0.8, w3 0.7
    let k = f.entries[&59].light.unwrap();
    assert!(near(k.colour[0], [1.2, 173.0 * 1.2 / 255.0, 127.0 * 1.2 / 255.0]));
    assert_eq!(k.colour[1], [0.0; 3]);
    assert!(near(k.colour[2], [153.0 * 0.7 / 255.0, 187.0 * 0.7 / 255.0, 0.7]));
    assert_eq!((k.w[0], k.w[1], k.w[7]), (0.8, 0.7, 0.5));
    // 45 (P2) and 44: no colour at all
    for id in [44, 45] {
        assert_eq!(f.entries[&id].light.unwrap().colour, [[0.0; 3]; 3], "{id}");
    }
    // 46 (P5), 47 (P7)
    assert!(near(f.entries[&46].light.unwrap().colour[0], [178.0 * 1.4 / 255.0, 209.0 * 1.4 / 255.0, 1.4]));
    assert!(near(f.entries[&47].light.unwrap().colour[0], [153.0 / 255.0, 199.0 / 255.0, 1.0]));
    // kind 1: three directional lights, angles of 3 / 59
    let d3 = f.entries[&3].dirs.unwrap();
    assert_eq!((d3.pitch, d3.yaw), ([85.0, 20.0, -85.0], 0.0));
    assert!(near(d3.colour[0], [178.0 * 0.2 / 255.0, 218.0 * 0.2 / 255.0, 0.2]));
    assert_eq!(f.entries[&59].dirs.unwrap().pitch, [85.0, 25.0, 25.0]);
}

/// Kind 0 / 1 of TEA: the first colour is black in the six entries (the only coloured block is entry 2's second one,
/// (223, 223, 223) x 0.3); kind 1 holds the three fake-specular lights of ref/model_port/06_zone_lights.md section 1.1.
#[test]
fn tea_light_blocks() {
    let Some(d) = file() else { return };
    let f = EnvbFile::parse(&d).unwrap();
    for (id, e) in &f.entries {
        let k = e.light.unwrap_or_else(|| panic!("{id} has no kind 0"));
        assert_eq!(k.colour[0], [0.0; 3], "{id}");
        assert_eq!(k.colour[2], [0.0; 3], "{id}");
        assert_eq!(k.w[3], 0.5, "{id}");
        assert!(e.dirs.is_some(), "{id}");
    }
    assert!(near(f.entries[&2].light.unwrap().colour[1], [223.0 * 0.3 / 255.0; 3]));
    for id in [71, 72, 105, 108, 132] {
        assert_eq!(f.entries[&id].light.unwrap().colour[1], [0.0; 3], "{id}");
    }
    assert_eq!(f.entries[&71].dirs.unwrap().pitch, [85.0, 25.0, -85.0]);
    assert_eq!(f.entries[&105].dirs.unwrap().pitch, [90.0, -50.0, -50.0]);
    assert_eq!(f.entries[&2].dirs.unwrap().pitch, [75.0, -75.0, 0.0]);
}

/// Kind 2 (clouds) of DSR: one key per entry at time 57600; the cloud numbers of each weather (`alt`, `main`), then the two colour
/// blocks. Entry 1 (P1 weather): no band, sheet 1, colours (255, 188, 89) I 0.6 and (255, 149, 25) I 0.15.
#[test]
fn dsr_cloud_keys() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs/dsr/game");
    let Ok(d) = std::fs::read(root.join("bgcommon/env/global/ffxiv_genv/genv_roc_r1/genv_r1_fld/genv_r1fz.envb")) else { return };
    let f = EnvbFile::parse(&d).unwrap();
    // the two night / interior entries (44, 45) have no kind 2 block
    assert_eq!(f.entries.iter().filter(|(_, e)| e.cloud.is_some()).count(), 11);
    assert!(f.entries.values().filter_map(|e| e.cloud).all(|k| k.time == 57600.0));
    assert!(f.entries[&44].cloud.is_none() && f.entries[&45].cloud.is_none());
    let k = f.entries[&1].cloud.unwrap();
    assert_eq!((k.alt, k.main, k.f3, k.f4), (0, 1, 1.0, 2.3));
    assert_eq!(k.colour[0], [255.0 * 0.6 / 255.0, 188.0 * 0.6 / 255.0, 89.0 * 0.6 / 255.0]);
    assert_eq!(k.intensity, [0.6, 0.15]);
    let k = f.entries[&2].cloud.unwrap();
    assert_eq!((k.alt, k.main, k.f3, k.f4), (6, 10, 1.0, 2.0));
}

// Two independent multi-key tracks. Their offsets are relative to the beginning
// of their own tables, including the non-first entry. No local game data needed.
#[test]
fn outdoor_tracks_follow_the_hour_and_cross_midnight() {
    fn push(bytes: &mut Vec<u8>, words: &[u32]) {
        for word in words { bytes.extend_from_slice(&word.to_le_bytes()); }
    }
    let mut bytes=vec![0;20];
    push(&mut bytes,&[0,12,1,16,2,2,0]);
    // Directory at 48. Tone keys at 80 and 108, glare keys at 144 and 164.
    push(&mut bytes,&[24,2,9,76,2,8]);
    push(&mut bytes,&[8,36]);
    for (time,k) in [(21_600_f32,1_f32),(64_800_f32,3_f32)] {
        push(&mut bytes,&[time.to_bits(),k.to_bits(),0,0,0,0,0]);
    }
    push(&mut bytes,&[8,28]);
    for (time,k) in [(0_f32,1_f32),(43_200_f32,5_f32)] {
        push(&mut bytes,&[time.to_bits(),0,0,k.to_bits(),0]);
    }
    for (time,tone,glare) in [(0.0,2.0,1.0),(21_600.,1.,3.),(43_200.,2.,5.),(64_800.,3.,3.),(86_400.,2.,1.),(-21_600.,3.,3.)] {
        let f=EnvbFile::parse_at(&bytes,time).unwrap();
        assert_eq!(f.entries[&2].tone.unwrap()[0],tone);
        assert_eq!(f.entries[&2].glare.unwrap()[0],glare);
    }
    assert_eq!(EnvbFile::parse(&bytes).unwrap().entries[&2].tone.unwrap()[0],1.0);
    assert!(EnvbFile::parse_at(&bytes,f32::NAN).is_err());
    bytes[76..80].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(EnvbFile::parse_at(&bytes,43_200.).is_err());
}

#[test]
fn constant_duty_tracks_keep_their_keys_at_any_time() {
    let Some(bytes)=file() else { return };
    let entries=EnvbFile::parse(&bytes).unwrap();
    // TEA has one key per track. Preserve its exact original values for all requests.
    for time in [0.,43_200.,79_200.] {
        assert_eq!(EnvbFile::parse_at(&bytes,time).unwrap(),entries);
    }
}

fn wind_entry(keys: &[&[u32]]) -> Vec<u8> {
    let mut bytes = vec![0; 20];
    let mut words = vec![0, 12, 1, 16, 1, 2, 0, 12, keys.len() as u32, 6];
    let mut offset = (keys.len() * 4) as u32;
    for key in keys {
        words.push(offset);
        offset += (key.len() * 4) as u32;
    }
    words.extend(keys.iter().flat_map(|key| key.iter()).copied());
    for word in words {
        bytes.extend(word.to_le_bytes());
    }
    bytes
}

fn wind_v007(time: f32, primary: (f32, f32), secondary: (f32, f32)) -> [u32; 11] {
    [
        time.to_bits(), primary.0.to_bits(), 0, primary.1.to_bits(), 0x5637_3030,
        secondary.0.to_bits(), 512.0_f32.to_bits(), secondary.1.to_bits(), 128.0_f32.to_bits(), 0, 0,
    ]
}

#[test]
fn clear_coast_wind_uses_both_speeds_in_world_axes() {
    // Evercold z1c5, weather 2 (fair skies), single noon key. z1c2 and z1c3 carry the same key.
    let bytes = wind_entry(&[&wind_v007(43_200.0, (90.0, 8.0), (120.0, 1.0))]);
    let wind = EnvbFile::parse(&bytes).unwrap().entries[&2].wind.unwrap();
    assert_eq!(wind.time, 43_200.0);
    assert_eq!(wind.layers, [
        WindLayer { azimuth: -90.0_f32.to_radians(), elevation: 0.0, speed: 8.0 },
        WindLayer { azimuth: -60.0_f32.to_radians(), elevation: 0.0, speed: 1.0 },
    ]);
    let [x, y, z] = wind.world_velocity();
    assert!((x - (-7.207336)).abs() < 1e-6 && y == 0.0 && (z + 1.0 / 18.0).abs() < 1e-6);
    let [cloud_x, cloud_y, cloud_z] = wind.cloud_velocity();
    assert!((cloud_x - (-0.57719)).abs() < 1e-4 && cloud_y == 0.0 && cloud_z < 0.0);

    let legacy = wind_entry(&[&[0, 90.0_f32.to_bits(), 0, 8.0_f32.to_bits()]]);
    let old = EnvbFile::parse(&legacy).unwrap().entries[&2].wind.unwrap();
    assert_eq!(old.layers[0], wind.layers[0]);
    assert_eq!(old.layers[1], WindLayer::default());
    assert_eq!(EnvbFile::parse(&wind_entry(&[])).unwrap().entries[&2].wind, None);
}

#[test]
fn wind_tracks_cross_midnight_and_hold_the_direction_of_the_active_key() {
    let first = wind_v007(21_600.0, (350.0, 2.0), (350.0, 1.0));
    let second = wind_v007(64_800.0, (10.0, 6.0), (10.0, 3.0));
    let bytes = wind_entry(&[&first, &second]);
    for time in [0.0, 43_200.0, 86_400.0] {
        let wind = EnvbFile::parse_at(&bytes, time).unwrap().entries[&2].wind.unwrap();
        assert_eq!(wind.time, time.rem_euclid(86_400.0));
        assert_eq!(wind.layers.map(|layer| layer.speed), [4.0, 2.0]);
        assert!(wind.layers.iter().all(|layer| (layer.azimuth - std::f32::consts::PI).abs() < 1e-6));
    }

    let calm = wind_v007(64_800.0, (90.0, 0.0), (90.0, 0.0));
    let bytes = wind_entry(&[&first, &calm]);
    let wind = EnvbFile::parse_at(&bytes, 43_200.0).unwrap().entries[&2].wind.unwrap();
    assert_eq!(wind.layers.map(|layer| layer.speed), [1.0, 1.0]);
    assert!(wind.layers.iter().all(|layer| (layer.azimuth - 170.0_f32.to_radians()).abs() < 1e-6));
}

#[test]
fn tea_pack_has_wind_and_a_calm_weather() {
    let Some(bytes) = file() else { return };
    let entries = EnvbFile::parse(&bytes).unwrap().entries;
    for (id, wind) in entries.iter().map(|(id, entry)| (*id, entry.wind.unwrap())) {
        assert_eq!(wind.layers.map(|layer| layer.azimuth), [-90.0_f32.to_radians(), -60.0_f32.to_radians()]);
        assert_eq!(wind.layers.map(|layer| layer.speed), if id == 72 { [0.0, 0.0] } else { [3.0, 1.0] });
    }
    assert_eq!(entries[&72].wind.unwrap().world_velocity(), [0.0; 3]);
}

#[test]
fn evercold_fair_skies_wind_from_sqpack() {
    let Some(directory) = std::env::var_os("XIVSIM_BENCH_GAME_DIR") else { return };
    let game = xivsim_extract::locate::game_dir(Path::new(&directory)).expect("Evercold game directory");
    let sqpack = SqPack::open(&game.join("sqpack"));
    for zone in ["z1c2", "z1c3", "z1c5"] {
        let path = format!("bgcommon/env/global/ffxiv_genv/genv_zon_z1/genv_z1_chr/genv_{zone}.envb");
        let bytes = sqpack.read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let wind = EnvbFile::parse_at(&bytes, 43_800.0).unwrap().entries[&2].wind.unwrap();
        assert_eq!(wind.time, 43_200.0, "{zone}");
        assert_eq!(wind.layers.map(|layer| layer.azimuth), [-90.0_f32.to_radians(), -60.0_f32.to_radians()], "{zone}");
        assert_eq!(wind.layers.map(|layer| layer.speed), [8.0, 1.0], "{zone}");
    }
}
