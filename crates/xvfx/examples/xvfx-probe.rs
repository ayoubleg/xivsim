//! Prints, after N frames of one AVFX, every draw item's world matrix (engine rows: right, up, forward, translation)
//! for cameras orbiting the effect at several yaws and pitches: shows which particles turn with the camera and how.
//!
//! Usage: `cargo run -p xivsim-xvfx --example xvfx-probe -- <pack game dir> <avfx path> [--frames N] [--dist d]
//! [--look-y y] [--particles 1,4,6]`
//!
//! Camera (engine space, left-handed): eye = target - dist * (sin(yaw) cos(pitch), -sin(pitch), cos(yaw) cos(pitch)),
//! target = (0, look_y, 0). Yaw 0 = looking along +Z.

use xivsim_xivformats::avfx::AvfxFile;
use xivsim_xivformats::DirSource;
use xivsim_xvfx::def::EffectDef;
use xivsim_xvfx::instance::SpawnParams;
use xivsim_xvfx::kinds::Camera;
use xivsim_xvfx::math::Vec3;
use xivsim_xvfx::Runtime;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: xvfx-probe <game dir> <avfx path> [--frames N] [--dist d] [--look-y y] [--particles a,b]");
        std::process::exit(2);
    }
    let mut frames = 90usize;
    let mut dist = 12.0f32;
    let mut look_y = 1.5f32;
    let mut only: Option<Vec<usize>> = None;
    let mut i = 2;
    while i + 1 < args.len() {
        match args[i].as_str() {
            "--frames" => frames = args[i + 1].parse().unwrap_or(frames),
            "--dist" => dist = args[i + 1].parse().unwrap_or(dist),
            "--look-y" => look_y = args[i + 1].parse().unwrap_or(look_y),
            "--particles" => only = Some(args[i + 1].split(',').filter_map(|s| s.parse().ok()).collect()),
            _ => {}
        }
        i += 2;
    }
    let file = AvfxFile::load(&DirSource::new(&args[0]), &args[1]).expect("load");
    let def = EffectDef::new(file);
    // the scale / rotation / position keys (time:value, post mode) that move the matrices printed below
    let keys = |c: &xivsim_xvfx::curve::Curve3Def| -> String {
        if !c.present {
            return "-".into();
        }
        let ax = |k: &xivsim_xvfx::curve::KeyCurve| {
            let v: Vec<String> = k.t.iter().zip(&k.v).map(|(t, v)| format!("{t}:{v:.3}")).collect();
            format!("[{}]{}", v.join(" "), if k.post != 0 { format!("post{}", k.post) } else { String::new() })
        };
        format!("x{} y{} z{} AC{}", ax(&c.k[0]), ax(&c.k[1]), ax(&c.k[2]), c.axis_connect)
    };
    for e in &def.emitters {
        println!("e{} RBDT {} scale {} rot {} pos {}", e.index, e.billboard, keys(&e.scale), keys(&e.rot), keys(&e.pos));
    }
    for p in &def.particles {
        println!("p{} RBDT {} scale {} rot {} pos {}", p.index, p.src.billboard, keys(&p.scale), keys(&p.rot), keys(&p.pos));
    }
    let mut rt = Runtime::new();
    rt.spawn(def, SpawnParams::default());
    let target = Vec3::new(0.0, look_y, 0.0);
    let cams: Vec<(f32, f32)> = [10.0f32, 35.0, 60.0].iter().flat_map(|&p| [0.0f32, 90.0, 180.0, 270.0].map(move |y| (y, p))).collect();
    let cam_of = |yaw: f32, pitch: f32| {
        let (y, p) = (yaw.to_radians(), pitch.to_radians());
        let look = Vec3::new(y.sin() * p.cos(), -p.sin(), y.cos() * p.cos());
        Camera::look_at(target - look.scale(f64::from(dist)), target)
    };
    for f in 0..frames {
        rt.camera = Some(cam_of(0.0, 35.0));
        rt.step(1.0 / 30.0);
        let _ = f;
    }
    let f3 = |v: Vec3| format!("({:7.3} {:7.3} {:7.3})", v.x, v.y, v.z);
    for (yaw, pitch) in cams {
        let cam = cam_of(yaw, pitch);
        // the emitter billboards are built during the step: one more step with this camera
        rt.camera = Some(cam);
        rt.step(1.0 / 30.0);
        let list = rt.draw_list_cam(&cam);
        println!("== yaw {yaw:5.1} pitch {pitch:4.1}  eye {}  fwd {}", f3(cam.eye), f3(cam.forward));
        for it in &list.items {
            if only.as_ref().is_some_and(|o| !o.contains(&it.particle)) {
                continue;
            }
            let b = &it.world.basis;
            // a built mesh (Disc grid, Quad...): the normal of its first triangle in world space, |n . forward| = 1 when it
            // faces the camera, 0 when seen edge-on
            let facing = match &it.geometry {
                xivsim_xvfx::draw::Geometry::Mesh { pos, idx, .. } if idx.len() >= 3 => {
                    let p = |i: u32| it.world.xform(Vec3::from_arr(pos[i as usize]));
                    let (a, b2, c) = (p(idx[0]), p(idx[1]), p(idx[2]));
                    let n = xivsim_xvfx::kinds::cross(b2 - a, c - a).normalized();
                    format!(" mesh n {} |n.fwd| {:.3}", f3(n), (n.x * cam.forward.x + n.y * cam.forward.y + n.z * cam.forward.z).abs())
                }
                _ => String::new(),
            };
            println!(
                "  p{:<2} kind {:2} rbdt {:2} X {} Y {} Z {} T {}{facing}",
                it.particle,
                it.kind,
                it.state.billboard,
                f3(b.column(0)),
                f3(b.column(1)),
                f3(b.column(2)),
                f3(it.world.origin)
            );
            let _ = &facing;
        }
    }
}
