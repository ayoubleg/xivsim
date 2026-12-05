//! Tether (Channeling effect, Linear binder from a source to a target): the texture along the link must not repeat
//! more than the file's own UvSt scale asks for. Regression: the link's UV extent along its length.

use xivsim_xivformats::avfx::AvfxFile;
use xivsim_xivformats::DirSource;
use xivsim_xvfx::def::EffectDef;
use xivsim_xvfx::draw::Geometry;
use xivsim_xvfx::instance::{ActorFrame, SpawnParams};
use xivsim_xvfx::math::{Vec3, Xform};
use xivsim_xvfx::Runtime;

fn frame(x: f32) -> ActorFrame {
    ActorFrame { root: Xform::new(xivsim_xvfx::math::Basis::IDENTITY, Vec3::new(x, 0.0, 0.0)), points: Vec::new() }
}

/// Per polyline mesh of the effect after 2 s, for a link of the given length: (particle, along-link extent of the raw
/// strip coordinate, texture repeats along the link of each enabled colour layer = |its set's scale_y| x that extent).
fn extents(path: &str, len: f32) -> Vec<(usize, f32, Vec<f32>)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/common/game");
    let src = DirSource::new(dir.to_str().unwrap());
    let def = EffectDef::new(AvfxFile::load(&src, path).unwrap());
    let mut rt = Runtime::new();
    rt.spawn(def, SpawnParams { caster: Some(frame(0.0)), target: Some(frame(len)), ..Default::default() });
    let cam = xivsim_xvfx::kinds::Camera::look_at(Vec3::new(len / 2.0, 14.0, -16.0), Vec3::new(len / 2.0, 0.0, 0.0));
    for _ in 0..60 {
        rt.camera = Some(cam);
        rt.step(1.0 / 30.0);
    }
    let mut out = Vec::new();
    for it in rt.draw_list_cam(&cam).items {
        if let Geometry::Mesh { uv, .. } = &it.geometry {
            let (mut lo, mut hi) = (f32::MAX, f32::MIN);
            for q in uv {
                lo = lo.min(q[1]);
                hi = hi.max(q[1]);
            }
            let ext = hi - lo;
            let layers = it
                .textures
                .iter()
                .filter(|t| t.enabled && t.slot.starts_with("TC"))
                .map(|t| it.uv.get(t.uv_set.max(0) as usize).map_or(1.0, |u| u.scale[1].abs()) * ext)
                .collect();
            out.push((it.particle, ext, layers));
        }
    }
    out
}

/// Bounding box (min, max per axis) of every mesh vertex of the effect for a link on the x axis from 0 to `len`, at
/// ground height 0 and at the head height `y` (the link must follow its two ends, wherever they stand).
fn bbox(path: &str, len: f32, y: f32) -> Vec<([f32; 3], [f32; 3])> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/common/game");
    let src = DirSource::new(dir.to_str().unwrap());
    let def = EffectDef::new(AvfxFile::load(&src, path).unwrap());
    let mut rt = Runtime::new();
    let f = |x: f32| ActorFrame { root: Xform::new(xivsim_xvfx::math::Basis::IDENTITY, Vec3::new(x, y, 0.0)), points: Vec::new() };
    rt.spawn(def, SpawnParams { host: f(0.0).root, caster: Some(f(0.0)), target: Some(f(len)), ..Default::default() });
    let cam = xivsim_xvfx::kinds::Camera::look_at(Vec3::new(len / 2.0, 14.0, -16.0), Vec3::new(len / 2.0, 0.0, 0.0));
    for _ in 0..60 {
        rt.camera = Some(cam);
        rt.step(1.0 / 30.0);
    }
    let mut out = Vec::new();
    for it in rt.draw_list_cam(&cam).items {
        if let Geometry::Mesh { pos, .. } = &it.geometry {
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for p in pos {
                let w = it.world.xform(Vec3::new(p[0], p[1], p[2]));
                let w = [w.x, w.y, w.z];
                for k in 0..3 {
                    lo[k] = lo[k].min(w[k]);
                    hi[k] = hi[k].max(w[k]);
                }
            }
            eprintln!("  item world origin {:?} basis cols {:?} {:?} {:?}", it.world.origin, it.world.basis.column(0), it.world.basis.column(1), it.world.basis.column(2));
            out.push((lo, hi));
        }
    }
    out
}

#[test]
fn tether_geometry_follows_the_link() {
    let path = "vfx/channeling/eff/chn_water01f.avfx";
    for y in [0.0f32, 1.5] {
        let b = bbox(path, 12.0, y);
        eprintln!("chn_water01f len 12 ends at y={y}: {b:?}");
        assert!(!b.is_empty());
        for (lo, hi) in b {
            assert!(lo[0] > -2.0 && hi[0] < 14.0, "x range {lo:?} {hi:?} leaves the link");
            assert!(lo[1] > y - 0.6 && hi[1] < y + 0.6, "y range {lo:?} {hi:?} leaves the ends' height");
            assert!(lo[2] > -2.0 && hi[2] < 2.0, "z range {lo:?} {hi:?} leaves the link");
        }
    }
}

/// The along-link coordinate of a Linear-bound Polyline (flag CTg) advances by `link length / Len` over the link (the
/// file's Len, 32 yalm for the Channeling tethers), and every colour layer scales it by ITS OWN UvSt set: layers with
/// a small along-link scale are stretched (the white cloud), the ones with a large scale repeat (the hex border).
/// Regression: the vertex used to carry set 0's baked UV for every layer, so every layer repeated like set 0
/// (14-28 times per 32 yalm) and the cloud was crushed into dozens of tiny twists.
#[test]
fn tether_layers_use_their_own_uv_set() {
    for len in [6.0f32, 12.0, 24.0] {
        let e = extents("vfx/channeling/eff/chn_beta0h.avfx", len);
        eprintln!("beta0h len {len}: {e:?}");
        assert!(!e.is_empty());
        for (p, ext, layers) in &e {
            assert!((ext - len / 32.0).abs() < 0.02, "particle {p}: along-link extent {ext} for a link of {len} (Len 32)");
            if layers.len() >= 2 {
                let (lo, hi) = layers.iter().fold((f32::MAX, f32::MIN), |(l, h), r| (l.min(*r), h.max(*r)));
                assert!(hi > lo * 1.5, "particle {p}: every layer repeats alike {layers:?}");
            }
        }
    }
}

#[test]
fn tether_uv_dump() {
    for p in ["chn_alpha0h", "chn_beta0h", "chn_m0598_0c", "chn_nomal01f", "chn_water01f", "chn_tergetfix1f"] {
        for len in [6.0f32, 12.0] {
            eprintln!("{p} len {len}: {:?}", extents(&format!("vfx/channeling/eff/{p}.avfx"), len));
        }
    }
}
