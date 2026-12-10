//! Shadow and visibility bytes of the level files of TEA and DSR (`bg.lgb`), read at the offsets the game uses
//! (`docs/tech/npc-re/chara-visibility-exe.md` section 0 quater A). Skipped when the packs are absent.
//!
//! `cargo test -p xivsim-xivformats --test bg_shadow_flags -- --nocapture` prints the census.

use std::collections::BTreeMap;
use std::path::PathBuf;
use xivsim_xivformats::layer::InstanceKind;
use xivsim_xivformats::lgb::LgbFile;

fn read(rel: &str) -> Option<LgbFile> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs").join(rel);
    LgbFile::parse(&std::fs::read(p).ok()?).ok()
}

const TEA: &str = "tea/game/bg/ex1/02_dra_d2/alx/d2az/level/bg.lgb";
const DSR: &str = "dsr/game/bg/ffxiv/roc_r1/fld/r1fz/level/bg.lgb";

#[derive(Default)]
struct Census {
    bg: usize,
    visible: BTreeMap<u8, usize>,
    shadow: BTreeMap<u8, usize>,
    light_shadow: BTreeMap<u8, usize>,
    clip: BTreeMap<u32, usize>,
    reserved_nonzero: usize,
    lights: usize,
    lights_08: usize,
    lights_04: usize,
    lights_any: usize,
    lights_flag_55_56: usize,
    lights_follow: usize,
    lights_5b: usize,
}

fn census(f: &LgbFile) -> Census {
    let mut c = Census::default();
    for l in &f.layers {
        for o in &l.instances {
            match &o.kind {
                InstanceKind::Bg(b) => {
                    c.bg += 1;
                    *c.visible.entry(b.is_visible).or_default() += 1;
                    *c.shadow.entry(b.render_shadow_enabled).or_default() += 1;
                    *c.light_shadow.entry(b.render_light_shadow_enabled).or_default() += 1;
                    *c.clip.entry(b.render_model_clip_range.to_bits()).or_default() += 1;
                    c.reserved_nonzero += usize::from(b.reserved != [0; 8]);
                }
                InstanceKind::Light(li) => {
                    c.lights += 1;
                    if std::env::var_os("XIVSIM_LIGHT_LIST").is_some() && (li.bg_shadow_enabled != 0 || li.character_shadow_enabled != 0) {
                        println!(
                            "  {} type {} +59 {} +5a {} int {:.1} att {:.1} range {:.1} cone {:.1} weight {} pos {:.1?}",
                            l.name, li.light_type, li.bg_shadow_enabled, li.character_shadow_enabled, li.intensity, li.attenuation, li.range_rate, li.cone_degree, li.rank_weight, o.transform.translation
                        );
                    }
                    c.lights_08 += usize::from(li.bg_shadow_enabled != 0);
                    c.lights_04 += usize::from(li.character_shadow_enabled != 0);
                    c.lights_any += usize::from(li.bg_shadow_enabled != 0 || li.character_shadow_enabled != 0);
                    c.lights_flag_55_56 += usize::from(li.render_flag_20 != 0 || li.render_flag_40 != 0);
                    c.lights_follow += usize::from(li.follows_directional_light != 0);
                    c.lights_5b += usize::from(li.render_byte_11d != 0);
                }
                _ => {}
            }
        }
    }
    c
}

fn report(name: &str, c: &Census) {
    let clip: Vec<(f32, usize)> = c.clip.iter().map(|(k, n)| (f32::from_bits(*k), *n)).collect();
    println!(
        "{name}: bg {} visible {:?} shadow {:?} light_shadow {:?} clip {:?} reserved_nonzero {}; lights {} (+0x59 {}, +0x5a {}, any {}, +0x54 {}, +0x55/56 {}, +0x5b {})",
        c.bg, c.visible, c.shadow, c.light_shadow, clip, c.reserved_nonzero, c.lights, c.lights_08, c.lights_04, c.lights_any, c.lights_follow, c.lights_flag_55_56, c.lights_5b
    );
}

#[test]
fn tea_bg_bytes_at_the_engine_offsets() {
    let Some(f) = read(TEA) else { return };
    let c = census(&f);
    report("TEA", &c);
    assert_eq!(c.bg, 768);
    // the engine's visibility byte is 1 on every model, the old reading (o+24) saw 0
    assert_eq!(c.visible.get(&1), Some(&768));
    assert_eq!(c.shadow.get(&2), Some(&768), "no forced shadow");
    assert_eq!(c.light_shadow.get(&0), Some(&24), "24 models without light shadow");
    assert_eq!(c.light_shadow.get(&2), Some(&744));
    assert_eq!((c.lights, c.lights_08, c.lights_04, c.lights_any), (172, 26, 23, 45));
    assert_eq!((c.lights_follow, c.lights_flag_55_56), (0, 0));
}

#[test]
fn dsr_bg_bytes_are_sensible() {
    let Some(f) = read(DSR) else { return };
    let c = census(&f);
    report("DSR", &c);
    assert!(c.bg > 0);
    assert!(c.visible.keys().all(|v| *v <= 1), "visible {:?}", c.visible);
    assert!(c.shadow.keys().all(|v| *v <= 2) && c.light_shadow.keys().all(|v| *v <= 2));
    assert!(c.clip.keys().all(|k| f32::from_bits(*k).is_finite() && f32::from_bits(*k) >= 0.0));
}
