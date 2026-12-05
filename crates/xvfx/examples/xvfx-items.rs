//! Prints the draw items of one AVFX after N frames: particle, type, colour, fade, fresnel, distortion, blend, world
//! scale and translation. Usage: `cargo run -p xivsim-xvfx --example xvfx-items -- <pack game dir> <avfx path> [frames]`

use xivsim_xivformats::avfx::AvfxFile;
use xivsim_xivformats::DirSource;
use xivsim_xvfx::def::EffectDef;
use xivsim_xvfx::draw::Geometry;
use xivsim_xvfx::instance::SpawnParams;
use xivsim_xvfx::kinds::Camera;
use xivsim_xvfx::math::Vec3;
use xivsim_xvfx::Runtime;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let frames: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(90);
    let file = AvfxFile::load(&DirSource::new(&args[0]), &args[1]).expect("load");
    let def = EffectDef::new(file);
    let cam = Camera::look_at(Vec3::new(0.0, 10.0, -25.0), Vec3::new(0.0, 1.0, 0.0));
    let mut rt = Runtime::new();
    let _id = rt.spawn(def.clone(), SpawnParams::default());
    for _ in 0..frames {
        rt.step(1.0 / 30.0);
    }
    let dl = rt.draw_list_cam(&cam);
    for it in &dl.items {
        let fres = match &it.geometry {
            Geometry::Model { fresnel: Some(f), .. } => format!("fresnel mode {} pow {:.3} B {:?} E {:?}", f.mode, f.power, f.col_b, f.col_e),
            Geometry::Model { .. } => "model, no fresnel".into(),
            _ => String::new(),
        };
        println!(
            "p{} kind {} age {:.0} color {:?} fade {} blend {} dist {} {} uv {:?}",
            it.particle, it.kind, it.age, it.color, it.fade, it.state.blend, it.distortion, fres, it.uv
        );
    }
}
