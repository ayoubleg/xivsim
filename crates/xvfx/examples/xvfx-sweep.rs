//! Headless sweep over every `.avfx` of one or more pack `game/` folders: parse, prepare (`EffectDef`), step a fixed
//! number of frames with a test camera, build the draw list each frame. Reports, per file, parse errors, panics,
//! non-finite draw data, missing / unreadable textures, and the features the runtime does not honour (by feature),
//! then a census by feature over all files.
//!
//! Usage: `cargo run --release -p xivsim-xvfx --example xvfx-sweep -- <game dir>... [--frames N] [--loop]`
//! (e.g. `packs/tea/game packs/common/game`). Exit code 1 when a file fails to parse or panics.
//! Texture paths are looked up in every given game dir (a vfx/monster effect names textures of its own folder; a
//! vfx/common one may be read from the common layer).

use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use xivsim_xivformats::avfx::AvfxFile;
use xivsim_xivformats::tex::TexFile;
use xivsim_xivformats::{DirSource, GameSource};
use xivsim_xvfx::def::{binder_kind_name, raw_int, EffectDef};
use xivsim_xvfx::draw::Geometry;
use xivsim_xvfx::instance::{ActorFrame, SpawnParams};
use xivsim_xvfx::kinds::{prvt, Camera};
use xivsim_xvfx::math::{Vec3, Xform};
use xivsim_xvfx::Runtime;

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().map(|x| x == "avfx").unwrap_or(false) {
            out.push(p);
        }
    }
}

/// Every source in order: the first that has the file wins.
struct Layers(Vec<DirSource>);

impl GameSource for Layers {
    fn read(&self, game_path: &str) -> xivsim_xivformats::Result<Vec<u8>> {
        let mut last = None;
        for s in &self.0 {
            match s.read(game_path) {
                Ok(b) => return Ok(b),
                Err(e) => last = Some(e),
            }
        }
        Err(last.expect("at least one layer"))
    }
}

#[derive(Default)]
struct Report {
    path: String,
    parse_error: Option<String>,
    panic: Option<String>,
    non_finite: u32,
    max_effects_alive_frames: u32,
    drawn_max: usize,
    /// Polyline items drawn with a mesh, summed over the frames.
    polyline_drawn: u32,
    features: Vec<String>,
    textures_missing: Vec<String>,
    textures_bad: Vec<(String, String)>,
}

/// Features of the file the runtime does not honour (xvfx.md section 3), one name per feature.
fn unsupported(def: &EffectDef) -> Vec<String> {
    let mut f = Vec::new();
    let mut add = |s: String| {
        if !f.contains(&s) {
            f.push(s)
        }
    };
    for b in def.blockers() {
        add(b);
    }
    for (pi, p) in def.file.particles.iter().enumerate() {
        if p.kind == 6 {
            for b in xivsim_xvfx::kinds::polyline::blockers(&def.particles[pi]) {
                add(format!("Polyline blocker: {b}"));
            }
        }
        if p.kind == 4 && p.billboard > 2 {
            add("Laser with RBDT > 2 (hidden)".into());
        }
        if p.kind == 13 && raw_int(&p.raw, "ShT").unwrap_or(0) != 0 {
            add("LightModel shading block ShT".into());
        }
    }
    for b in &def.binders {
        let k = binder_kind_name(b.kind);
        // Point / Linear / LinearAdjust, Target and ByName are honoured with a host actor (instance.rs); a Linear
        // without bStG has no unit for its frame (engine.gd:3912)
        if !matches!(b.kind, 0 | 1 | 4) {
            add(format!("binder {k}"));
        }
        if matches!(b.kind, 1 | 4) && !b.b_stg {
            add("Linear binder without bStG (row nlerp has no unit)".into());
        }
    }
    if !def.file.effectors.is_empty() {
        add(format!("effectors ({}): RadialBlur / camera shake not drawn", def.file.effectors.len()));
    }
    f
}

fn finite(v: &[f32]) -> bool {
    v.iter().all(|x| x.is_finite())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut dirs = Vec::new();
    let mut frames = 300u32;
    let mut looping = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--frames" => {
                frames = args.get(i + 1).and_then(|v| v.parse().ok()).unwrap_or(frames);
                i += 1;
            }
            "--loop" => looping = true,
            d => dirs.push(PathBuf::from(d)),
        }
        i += 1;
    }
    if dirs.is_empty() {
        eprintln!("usage: xvfx-sweep <game dir>... [--frames N] [--loop]");
        std::process::exit(2);
    }
    let layers = Layers(dirs.iter().map(DirSource::new).collect());
    // silence the default panic printer: panics are reported per file
    std::panic::set_hook(Box::new(|_| {}));
    let cam = Camera::look_at(Vec3::new(0.0, 10.0, -25.0), Vec3::new(0.0, 1.0, 0.0));
    let mut reports = Vec::new();
    for d in &dirs {
        let mut files = Vec::new();
        walk(d, &mut files);
        files.sort();
        for f in files {
            let rel = f.strip_prefix(d).unwrap().to_string_lossy().replace('\\', "/");
            let mut r = Report { path: rel.clone(), ..Default::default() };
            let file = match catch_unwind(|| AvfxFile::load(&layers, &rel)) {
                Ok(Ok(file)) => file,
                Ok(Err(e)) => {
                    r.parse_error = Some(e.to_string());
                    reports.push(r);
                    continue;
                }
                Err(p) => {
                    r.panic = Some(format!("parse: {}", panic_text(&p)));
                    reports.push(r);
                    continue;
                }
            };
            for t in &file.textures {
                match layers.read(t) {
                    Err(_) => r.textures_missing.push(t.clone()),
                    Ok(b) => match TexFile::parse(&b) {
                        Err(e) => r.textures_bad.push((t.clone(), e.to_string())),
                        Ok(tf) => {
                            if let Err(e) = tf.decode_rgba8(0) {
                                r.textures_bad.push((t.clone(), format!("decode: {e}")));
                            }
                        }
                    },
                }
            }
            let run = catch_unwind(AssertUnwindSafe(|| {
                let def = EffectDef::new(file);
                r.features = unsupported(&def);
                let mut rt = Runtime::new();
                rt.camera = Some(cam);
                // a caster at the origin and a target 10 yalm ahead, each with one bind-point record (the fallback 46)
                // 1.2 yalm above its feet: exercises ByName, Target, Linear and the Polyline connect-target path
                let actor = |z: f32| ActorFrame {
                    root: Xform::new(Default::default(), Vec3::new(0.0, 0.0, z)),
                    points: vec![(46, Xform::new(Default::default(), Vec3::new(0.0, 1.2, z)))],
                };
                rt.spawn(def, SpawnParams { looping, caster: Some(actor(0.0)), target: Some(actor(10.0)), ..Default::default() });
                for _ in 0..frames {
                    rt.step(1.0 / 30.0);
                    if !rt.effects.is_empty() {
                        r.max_effects_alive_frames += 1;
                    }
                    let list = rt.draw_list_cam(&cam);
                    r.drawn_max = r.drawn_max.max(list.items.len());
                    r.polyline_drawn += list.items.iter().filter(|i| i.kind == prvt::POLYLINE && matches!(i.geometry, Geometry::Mesh { .. })).count() as u32;
                    for it in &list.items {
                        let m = &it.world;
                        let ok_m = finite(&[m.origin.x, m.origin.y, m.origin.z]) && finite(&it.color);
                        let ok_g = match &it.geometry {
                            Geometry::Mesh { pos, .. } => pos.iter().all(|p| finite(p)),
                            Geometry::Lines { pos, .. } => pos.iter().all(|p| finite(p)),
                            _ => true,
                        };
                        if !ok_m || !ok_g {
                            r.non_finite += 1;
                        }
                    }
                }
            }));
            if let Err(p) = run {
                r.panic = Some(panic_text(&p));
            }
            reports.push(r);
        }
    }
    // per file
    let mut census: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let (mut n_parse, mut n_panic, mut n_nan, mut n_tex) = (0, 0, 0, 0);
    for r in &reports {
        let mut line = format!("{}", r.path);
        if let Some(e) = &r.parse_error {
            n_parse += 1;
            line += &format!(" PARSE-ERROR {e}");
        }
        if let Some(p) = &r.panic {
            n_panic += 1;
            line += &format!(" PANIC {p}");
        }
        if r.non_finite > 0 {
            n_nan += 1;
            line += &format!(" NON-FINITE {}", r.non_finite);
        }
        if !r.textures_missing.is_empty() || !r.textures_bad.is_empty() {
            n_tex += 1;
            line += &format!(" TEX missing {:?} bad {:?}", r.textures_missing, r.textures_bad);
        }
        line += &format!(" | alive {} frames, max drawn {}", r.max_effects_alive_frames, r.drawn_max);
        if r.polyline_drawn > 0 {
            line += &format!(", polyline draws {}", r.polyline_drawn);
        }
        if !r.features.is_empty() {
            line += &format!(" | unsupported: {}", r.features.join("; "));
        }
        println!("{line}");
        for f in &r.features {
            census.entry(f.clone()).or_default().push(r.path.clone());
        }
    }
    println!();
    println!(
        "TOTAL {} files: {} parse errors, {} panics, {} with non-finite draw data, {} with texture problems",
        reports.len(),
        n_parse,
        n_panic,
        n_nan,
        n_tex
    );
    println!("UNSUPPORTED FEATURES (files using them):");
    for (f, files) in &census {
        println!("  {:4}  {f}", files.len());
    }
    if n_parse + n_panic > 0 {
        std::process::exit(1);
    }
}

fn panic_text(p: &Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = p.downcast_ref::<String>() {
        s.clone()
    } else if let Some(s) = p.downcast_ref::<&str>() {
        s.to_string()
    } else {
        "panic".into()
    }
}
