//! Headless run of one AVFX through the xvfx runtime (no GPU): steps N frames at the AVFX rate (30 fps, `xivsim_xvfx::FPS`,
//! in the simulation) and prints, per frame, the live particle nodes per particle type, the drawn items, the live Powder /
//! Line items, the RNG state and a checksum of the draw list, followed by a per-particle census compatible with
//! `REF/cmp/census/*.md` (spawned, first spawn, alive frames, drawn frames).
//!
//! Usage: `cargo run -p xivsim-xvfx --example xvfx-dump -- <pack game dir> <avfx path> [--frames N] [--every K] [--loop] [--stats]`
//! With `--stats`, the peaks of slot count and live nodes are printed on stderr. These are counts, not process memory.
//!
//! The draw list is built with a fixed TEST camera (engine space: eye (0, 10, -25) looking at (0, 1, 0)); it only
//! exercises the camera-dependent builders, it is not a reference view.

use std::collections::BTreeMap;
use xivsim_xivformats::avfx::AvfxFile;
use xivsim_xivformats::DirSource;
use xivsim_xvfx::def::EffectDef;
use xivsim_xvfx::draw::{DrawList, Geometry};
use xivsim_xvfx::instance::{Node, SpawnParams};
use xivsim_xvfx::kinds::Camera;
use xivsim_xvfx::math::Vec3;
use xivsim_xvfx::Runtime;

fn type_name(t: i32) -> &'static str {
    match t {
        0 => "Parameter",
        1 => "Powder",
        2 => "Windmill",
        3 => "Line",
        4 => "Laser",
        5 => "Model",
        6 => "Polyline",
        8 => "Quad",
        9 => "Polygon",
        10 => "Decal",
        11 => "DecalRing",
        12 => "Disc",
        13 => "LightModel",
        _ => "Other",
    }
}

/// FNV-1a 64 over the bits of every float of the draw list (matrices, colours, geometry) and the item identities.
fn checksum(dl: &DrawList) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: u32| {
        for byte in b.to_le_bytes() {
            h ^= u64::from(byte);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for it in &dl.items {
        eat(it.particle as u32);
        eat(it.serial as u32);
        for f in it.world.to_engine() {
            eat(f.to_bits());
        }
        for f in it.color {
            eat(f.to_bits());
        }
        eat(it.fade.to_bits());
        match &it.geometry {
            Geometry::Default => eat(0),
            Geometry::Model { index, morph, fresnel } => {
                eat(1);
                eat(*index as u32);
                eat(morph.map(|m| m.0 as u32).unwrap_or(u32::MAX));
                if let Some(f) = fresnel {
                    eat(f.power.to_bits());
                    for c in f.col_b.iter().chain(f.col_e.iter()) {
                        eat(c.to_bits());
                    }
                }
            }
            Geometry::Mesh { pos, uv, col, idx } => {
                eat(2);
                for p in pos {
                    p.iter().for_each(|f| eat(f.to_bits()));
                }
                for u in uv {
                    u.iter().for_each(|f| eat(f.to_bits()));
                }
                for c in col {
                    c.iter().for_each(|f| eat(f.to_bits()));
                }
                idx.iter().for_each(|i| eat(*i));
            }
            Geometry::Lines { pos, col } => {
                eat(3);
                for p in pos {
                    p.iter().for_each(|f| eat(f.to_bits()));
                }
                for c in col {
                    c.iter().for_each(|f| eat(f.to_bits()));
                }
            }
            Geometry::DecalBox { ring } => {
                eat(4);
                if let Some(r) = ring {
                    eat(r.wid_eff.to_bits());
                    eat(r.box_scale.to_bits());
                    eat(r.mode as u32);
                }
            }
        }
    }
    h
}

#[derive(Default)]
struct Census {
    kind: i32,
    spawned: usize,
    first_spawn: Option<f64>,
    alive: Option<(f64, f64)>,
    drawn: Option<(f64, f64)>,
}

fn span(s: &mut Option<(f64, f64)>, t: f64) {
    *s = Some(match *s {
        None => (t, t),
        Some((a, _)) => (a, t),
    });
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: xvfx-dump <game dir> <avfx path> [--frames N] [--every K] [--loop] [--stats]");
        std::process::exit(2);
    }
    let mut frames = 200u64;
    let mut looping = false;
    let mut stats = false;
    let mut every = 1u64;
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--loop" => looping = true,
            "--stats" => stats = true,
            "--frames" => {
                frames = args[i + 1].parse().expect("--frames N");
                i += 1;
            }
            "--every" => {
                every = args[i + 1].parse().expect("--every K");
                i += 1;
            }
            a => panic!("unknown argument {a}"),
        }
        i += 1;
    }
    let src = DirSource::new(&args[0]);
    let file = AvfxFile::load(&src, &args[1]).expect("load avfx");
    let def = EffectDef::new(file);
    let cam = Camera::look_at(Vec3::new(0.0, 10.0, -25.0), Vec3::new(0.0, 1.0, 0.0));
    let mut rt = Runtime::new();
    let id = rt.spawn(def.clone(), SpawnParams { looping, ..Default::default() });
    println!("# {}  ({} particles, {} emitters; step 1/30 s; test camera eye (0,10,-25) -> (0,1,0))", args[1], def.particles.len(), def.emitters.len());
    let mut census: BTreeMap<usize, Census> = def.particles.iter().map(|p| (p.index, Census { kind: p.kind, ..Census::default() })).collect();
    let mut seen = std::collections::BTreeSet::new();
    let mut total: u64 = 0xcbf2_9ce4_8422_2325;
    let mut last_line = String::new();
    let mut created: Vec<(u32, u32)> = Vec::new();
    let (mut high, mut live_peak) = (0, 0);
    for f in 1..=frames {
        rt.step(1.0 / 30.0);
        let Some(e) = rt.effect(id) else {
            println!("frame {f:4}: effect ended (freed)");
            break;
        };
        if stats {
            high = high.max(e.slots.len());
            live_peak = live_peak.max(e.stats.emitters + e.stats.particles);
        }
        let t = e.t;
        created = e.created.clone();
        let mut live: BTreeMap<&'static str, usize> = BTreeMap::new();
        for s in e.slots.iter().flatten() {
            let Node::Particle(p) = &s.node else { continue };
            if seen.insert(s.serial) {
                let c = census.get_mut(&p.def).expect("def");
                c.spawned += 1;
                c.first_spawn.get_or_insert(t);
            }
            if p.dead {
                continue;
            }
            *live.entry(type_name(def.particles[p.def].kind)).or_default() += 1;
            span(&mut census.get_mut(&p.def).expect("def").alive, t);
        }
        let dl = rt.draw_list_cam(&cam);
        let mut drawn: BTreeMap<&'static str, usize> = BTreeMap::new();
        let mut items: BTreeMap<&'static str, usize> = BTreeMap::new();
        for it in &dl.items {
            let has_geo = !matches!(it.geometry, Geometry::Default);
            if has_geo {
                *drawn.entry(type_name(it.kind)).or_default() += 1;
                span(&mut census.get_mut(&it.particle).expect("def").drawn, t);
            }
            if matches!(it.kind, 1 | 3) {
                *items.entry(type_name(it.kind)).or_default() += it.items;
            }
        }
        let cs = checksum(&dl);
        total ^= cs;
        total = total.wrapping_mul(0x0000_0100_0000_01b3);
        let fmt = |m: &BTreeMap<&'static str, usize>| m.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(", ");
        let line = format!(
            "frame {f:4} t {t:6.1}: emitters {:3} particles {:3} [{}] drawn {:3} [{}] items [{}] rng {:08x} sum {cs:016x}",
            e.stats.emitters,
            e.stats.particles,
            fmt(&live),
            dl.items.iter().filter(|i| !matches!(i.geometry, Geometry::Default)).count(),
            fmt(&drawn),
            fmt(&items),
            rt.rng.s[3]
        );
        if f % every == 0 || f == 1 {
            println!("{line}");
            if std::env::var("XVFX_DUMP_COLORS").is_ok() {
                for it in dl.items.iter().filter(|i| !matches!(i.geometry, Geometry::Default)) {
                    let tex: Vec<String> = it.textures.iter().filter(|t| t.enabled).map(|t| format!("{}:{}[c2a {} cc {} ca {} uv {}]", t.slot, t.path.as_deref().unwrap_or("-").rsplit('/').next().unwrap_or("-"), t.color_to_alpha as u8, t.calc_color, t.calc_alpha, t.uv_set)).collect();
                    println!(
                        "    p{} {} colour [{:.3}, {:.3}, {:.3}, {:.3}] fade {:.3} blend {} ztest {} zwrite {} soft {}({}) dpof {} zb {}/{} cull {} rbdt {} pos [{:.2} {:.2} {:.2}] size [{:.2} {:.2} {:.2}] tex {}",
                        it.particle,
                        type_name(it.kind),
                        it.color[0],
                        it.color[1],
                        it.color[2],
                        it.color[3],
                        it.fade,
                        it.state.blend,
                        it.state.depth_test,
                        it.state.depth_write,
                        it.state.soft,
                        it.state.soft_range,
                        it.state.depth_offset,
                        it.state.zbias_scale,
                        it.state.zbias_distance,
                        it.state.culling,
                        it.state.billboard,
                        it.world.origin.x,
                        it.world.origin.y,
                        it.world.origin.z,
                        it.world.basis.column(0).length(),
                        it.world.basis.column(1).length(),
                        it.world.basis.column(2).length(),
                        tex.join(" ")
                    );
                }
            }
        }
        last_line = line;
    }
    if stats {
        eprintln!("peak {high} slots, {live_peak} live, {} bytes/slot", std::mem::size_of::<Option<xivsim_xvfx::instance::Slot>>());
    }
    println!("last: {last_line}");
    println!("run checksum {total:016x}, final rng {:08x} {:08x} {:08x} {:08x}", rt.rng.s[0], rt.rng.s[1], rt.rng.s[2], rt.rng.s[3]);
    println!();
    println!("| particle | type | created (hidden by setup) | first spawn (t) | alive (t) | drawn (t) |");
    println!("|---|---|---|---|---|---|");
    let r = |s: Option<(f64, f64)>| s.map(|(a, b)| format!("{a:.0}-{b:.0}")).unwrap_or_else(|| "-".into());
    for (pi, c) in &census {
        let (n, h) = created.get(*pi).copied().unwrap_or((c.spawned as u32, 0));
        println!(
            "| p{pi} | {} | {}{} | {} | {} | {} |",
            type_name(c.kind),
            n,
            if h > 0 { format!(" ({h} hidden)") } else { String::new() },
            c.first_spawn.map(|v| format!("{v:.0}")).unwrap_or_else(|| "-".into()),
            r(c.alive),
            r(c.drawn)
        );
    }
}
