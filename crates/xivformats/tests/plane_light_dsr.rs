//! The two plane lights (type 4) of DSR phase 1, read from `packs/dsr/game/.../r1fz/level/bg.lgb`, against the raw values
//! of `docs/tech/decor-re/plane-light.md` S4. Skipped when the pack is absent.

use std::path::PathBuf;
use xivsim_xivformats::layer::InstanceKind;
use xivsim_xivformats::lgb::LgbFile;

fn bg_lgb() -> Option<Vec<u8>> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs/dsr/game/bg/ffxiv/roc_r1/fld/r1fz/level/bg.lgb");
    std::fs::read(p).ok()
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn the_two_plane_lights_of_dsr_have_the_values_of_the_note() {
    let Some(bytes) = bg_lgb() else { return };
    let lgb = LgbFile::parse(&bytes).unwrap();
    // (layer, instance id, position, euler, scale, colour rgb, texture)
    let cases = [
        ("r1fz_b00_a3_light", 9271166u32, [100.0, -1.124, 100.0], [-1.5708, 0.0, 0.0], [50.0, 50.0, 1.0], [76u8, 238, 255], "bg/ffxiv/roc_r1/fld/r1fz/texture/r1fz_b1_lmk01_i.tex"),
        ("r1fz_c00_light02", 8600173, [100.0, 0.05, 100.0], [-1.5708, -0.3927, 0.0], [80.0, 80.0, 1.0], [135, 255, 189], ""),
    ];
    for (layer, id, pos, rot, scale, rgb, tex) in cases {
        let l = lgb.layer(layer).unwrap_or_else(|| panic!("no layer {layer}"));
        let o = l.instances.iter().find(|o| o.instance_id == id).unwrap_or_else(|| panic!("{layer}: no instance {id}"));
        let InstanceKind::Light(li) = &o.kind else { panic!("{layer}: instance {id} is not a light") };
        assert_eq!(li.light_type, 4, "{layer}");
        for i in 0..3 {
            assert!(near(o.transform.translation[i], pos[i]), "{layer} position {:?}", o.transform.translation);
            assert!(near(o.transform.rotation[i], rot[i]), "{layer} rotation {:?}", o.transform.rotation);
            assert!(near(o.transform.scale[i], scale[i]), "{layer} scale {:?}", o.transform.scale);
        }
        assert!(near(li.attenuation, 2.0) && near(li.range_rate, 1.0), "{layer}");
        assert!(near(li.attenuation_cone_coefficient, 0.5) && near(li.cone_degree, 45.0), "{layer}");
        assert_eq!(&li.color[..3], &rgb, "{layer}");
        assert!(near(li.intensity, 1.5), "{layer}");
        assert_eq!(li.texture_path, tex, "{layer}");
        assert_eq!((li.specular_enabled, li.follows_directional_light), (1, 0), "{layer}");
        assert!(near(li.plane_light_rotation_x, 0.0) && near(li.plane_light_rotation_y, 0.0), "{layer}");
    }
}
