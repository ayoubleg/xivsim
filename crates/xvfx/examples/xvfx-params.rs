//! Prints the parsed parameters of chosen particles of an AVFX: draw state, curves (keys), data scalars, the fresnel
//! colour curves, the UV sets, the emitter/timeline wiring. Usage:
//! `cargo run -p xivsim-xvfx --example xvfx-params -- <pack game dir> <avfx path> [particle index ...]`

use xivsim_xivformats::avfx::curve::{Curve, CurveColor};
use xivsim_xivformats::avfx::chunk::ChunkList;
use xivsim_xivformats::avfx::AvfxFile;
use xivsim_xivformats::DirSource;

fn curve(name: &str, c: &Curve) {
    let keys: Vec<String> = c.keys.iter().take(8).map(|k| format!("(t{},ty{},{:.3},{:.3},{:.3})", k.time, k.kind, k.data[0], k.data[1], k.data[2])).collect();
    println!("      {name}: pre {} post {} ran {} | {} keys {}", c.pre, c.post, c.random, c.keys.len(), keys.join(" "));
}

fn color(name: &str, c: &CurveColor) {
    for (n, cv) in [("RGB", &c.rgb), ("A", &c.a), ("SclR", &c.scl_r), ("SclG", &c.scl_g), ("SclB", &c.scl_b), ("SclA", &c.scl_a), ("Bri", &c.bri), ("RanR", &c.ran_r), ("RanG", &c.ran_g), ("RanB", &c.ran_b), ("RanA", &c.ran_a), ("RanBri", &c.ran_bri)] {
        if let Some(cv) = cv {
            curve(&format!("{name}.{n}"), cv);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: xvfx-params <game dir> <avfx path> [particle index ...]");
        std::process::exit(2);
    }
    let f = AvfxFile::load(&DirSource::new(&args[0]), &args[1]).expect("load");
    let want: Vec<usize> = args[2..].iter().filter_map(|s| s.parse().ok()).collect();
    println!("header {:?}", f.header);
    println!("SPFR raw {:?}", f.root().child("SPFR").map(|c| c.raw().to_vec()));
    for (i, t) in f.textures.iter().enumerate() {
        println!("tex {i}: {t}");
    }
    for p in &f.particles {
        if !want.is_empty() && !want.contains(&p.index) {
            continue;
        }
        println!(
            "p{} kind {} DwPr {} DpOf {} DsDt {} DsDw {} DsSp {} bATM {} RMT {} RBDT {} cull {} life {} model_list {:?}",
            p.index, p.kind, p.draw_priority, p.depth_offset, p.depth_test, p.depth_write, p.depth_sort, p.apply_tone_map, p.draw_mode, p.billboard, p.culling, p.life, p.model_list
        );
        if let Some(c) = &p.scale {
            println!("   scale: {c:?}");
        }
        if let Some(c) = &p.color {
            color("   Color", c);
        }
        if let Some(c) = &p.fres_color_b {
            color("   ColB", c);
        }
        if let Some(c) = &p.fres_color_e {
            color("   ColE", c);
        }
        for (k, c) in &p.data_curves {
            curve(&format!("   Data/{k}"), c);
        }
        println!("   data {:?}", p.data);
        println!("   data_int {:?}", p.data_int);
        for u in &p.uv_sets {
            println!("   uv {u:?}");
        }
        for t in &p.textures {
            println!("   tex {t:?}");
        }
    }
    for t in &f.timelines {
        println!("timeline {t:?}");
    }
    for b in &f.binders {
        println!("binder {b:?}");
    }
}
