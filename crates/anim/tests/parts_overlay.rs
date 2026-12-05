//! Alexander Prime's parts overlay (`parts_idle_sp/sp1.pap`, docs/tech/parts-overlay.md): the engine's composition
//! (`Rig` + `Clip::sample_into` over the reference pose) gives the same model-space bones as the formats crate's own
//! sampler, and the ten `n_figflame_a..e_{l,r}` bones form a closed circle (36 degrees apart) centred on the back axis.
//! Skipped without `packs/tea/game`.

use std::sync::Arc;
use xivsim_anim::{Clip, Rig, Root};
use xivsim_xivformats::anim::{model_space, Clip as FClip, RootMotion};
use xivsim_xivformats::pap::PapFile;
use xivsim_xivformats::sklb::SklbFile;
use xivsim_xivformats::DirSource;

const BASE: &str = "chara/monster/m0354";

/// Least-squares circle through points of a plane: (centre u, centre v, radius).
fn fit_circle(p: &[[f32; 2]]) -> (f32, f32, f32) {
    let n = p.len() as f32;
    let (mx, my) = (p.iter().map(|q| q[0]).sum::<f32>() / n, p.iter().map(|q| q[1]).sum::<f32>() / n);
    let (mut suu, mut suv, mut svv, mut suuu, mut svvv, mut suvv, mut svuu) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for q in p {
        let (u, v) = (q[0] - mx, q[1] - my);
        suu += u * u;
        suv += u * v;
        svv += v * v;
        suuu += u * u * u;
        svvv += v * v * v;
        suvv += u * v * v;
        svuu += v * u * u;
    }
    let det = suu * svv - suv * suv;
    let a = 0.5 * ((suuu + suvv) * svv - (svvv + svuu) * suv) / det;
    let b = 0.5 * ((svvv + svuu) * suu - (suuu + suvv) * suv) / det;
    (a + mx, b + my, (a * a + b * b + (suu + svv) / n).sqrt())
}

#[test]
fn figflame_bones_form_a_closed_ring() {
    let src = DirSource::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/tea/game"));
    let Ok(sk) = SklbFile::read(&src, &format!("{BASE}/skeleton/base/b0001/skl_m0354b0001.sklb")) else {
        eprintln!("SKIPPED: no m0354 files under packs/tea/game");
        return;
    };
    let Ok(pap) = PapFile::read(&src, &format!("{BASE}/animation/a0001/bt_common/parts_idle_sp/sp1.pap")) else {
        eprintln!("SKIPPED: no m0354 parts_idle_sp/sp1.pap");
        return;
    };
    let skel = sk.skeleton();
    let (rig, _) = Rig::from_parts(&[skel]);
    let binding = pap.binding(&pap.animations[0]);
    let clip = Clip::new(&pap.animations[0].name, "sp1", Arc::new(binding.clone()), &skel.bone_names, &rig).unwrap();
    assert_eq!(clip.mapped_tracks, 27);
    for t in [0.0f32, 5.0, 12.5] {
        // reference path: the formats crate's sampler and model space; engine path: the player's
        let reference = model_space(skel, &FClip::new(binding).unwrap().sample_local(skel, t, RootMotion::RemoveHorizontal).unwrap());
        let mut pose = rig.reference.clone();
        clip.sample_into(t, &rig, Root::RemoveHorizontal, &mut pose).unwrap();
        let mut ms = Vec::new();
        rig.model_space(&pose, &mut ms);
        for (i, (a, b)) in reference.iter().zip(&ms).enumerate() {
            for k in 0..16 {
                assert!((a[k] - b[k]).abs() < 1e-4, "t={t} bone {} element {k}: {} vs {}", rig.names[i], a[k], b[k]);
            }
        }
        // the ring: a..e on both sides, in the XY plane of the model (z is the depth behind the back)
        let pts: Vec<[f32; 2]> = "abcde"
            .chars()
            .flat_map(|l| ["l", "r"].map(move |s| format!("n_figflame_{l}_{s}")))
            .map(|n| {
                let b = rig.bone(&n).unwrap_or_else(|| panic!("{n}"));
                [ms[b][12], ms[b][13]]
            })
            .collect();
        let (cx, cy, r) = fit_circle(&pts);
        assert!(cx.abs() < 0.2, "t={t}: ring centre x {cx}");
        assert!((10.8..11.6).contains(&cy), "t={t}: ring centre y {cy}");
        assert!((6.3..6.8).contains(&r), "t={t}: ring radius {r}");
        let mut ang: Vec<f32> = pts.iter().map(|p| (p[1] - cy).atan2(p[0] - cx).to_degrees()).collect();
        ang.sort_by(|a, b| a.partial_cmp(b).unwrap());
        for w in ang.windows(2) {
            assert!((33.0..39.5).contains(&(w[1] - w[0])), "t={t}: angular gap {}", w[1] - w[0]);
        }
        for p in &pts {
            let d = ((p[0] - cx).powi(2) + (p[1] - cy).powi(2)).sqrt();
            assert!((d - r).abs() < 0.2, "t={t}: bone off the circle by {}", d - r);
        }
    }
}
