//! The 4 AVFX files of the VFX spike, parsed from `packs/tea/game` and compared field by field with the
//! `.xvfx.json` files the C# exporter wrote (`Waju-Sims/waju-sim/assets/tea/xvfx/hit`). Skipped (with a message) when
//! the game files or the reference exports are absent, so CI without game files stays green.
//!
//! Run with `cargo test -p xivsim-xivformats --test spike_avfx -- --nocapture` to see the report.

mod common;

use common::{diff, game_dir, xvfx_dir, Diff, SPIKE_AVFX};
use xivsim_xivformats::avfx::chunk::Chunk;
use xivsim_xivformats::avfx::AvfxFile;
use xivsim_xivformats::{DirSource, GameSource};

fn stem(game_path: &str) -> &str {
    let name = game_path.rsplit('/').next().unwrap();
    name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name)
}

/// The comparison is not vacuous: values, missing keys, array lengths and f32 rounding are all caught.
#[test]
fn json_diff_detects_changes() {
    let a = serde_json::json!({"x": [1, 2.5, {"k": "s"}], "f": 0.1, "i": 537987347});
    let mut out = Vec::new();
    diff(&a, &a.clone(), "", &mut out);
    assert!(out.is_empty());
    // C# writes the shortest f32 text: 0.1f is "0.1"; our f32 0.1 widened to f64 is 0.10000000149011612.
    let widened = serde_json::json!({"x": [1, 2.5, {"k": "s"}], "f": 0.1f32 as f64, "i": 537987347});
    diff(&widened, &a, "", &mut out);
    assert!(out.is_empty());
    for b in [
        serde_json::json!({"x": [1, 2.5, {"k": "t"}], "f": 0.1, "i": 537987347}),
        serde_json::json!({"x": [1, 2.5], "f": 0.1, "i": 537987347}),
        serde_json::json!({"x": [1, 2.5, {"k": "s"}], "f": 0.1000001, "i": 537987347}),
        serde_json::json!({"x": [1, 2.5, {"k": "s"}], "f": 0.1, "i": 537987348}),
        serde_json::json!({"x": [1, 2.5, {"k": "s"}], "f": 0.1}),
    ] {
        let mut o = Vec::new();
        diff(&b, &a, "", &mut o);
        assert!(!o.is_empty(), "missed a change: {b}");
    }
}

#[test]
fn spike_avfx_round_trip_bytes() {
    let Some(game) = game_dir() else {
        eprintln!("SKIPPED: packs/tea/game holds no spike files");
        return;
    };
    let src = DirSource::new(game);
    for path in SPIKE_AVFX {
        let bytes = src.read(path).unwrap();
        let tree = Chunk::parse_file(&bytes).unwrap();
        assert_eq!(tree.to_bytes(), bytes, "{path}: the chunk tree does not rebuild the file");
        assert!(tree.trailing.is_empty(), "{path}: {} bytes after the root chunk", tree.trailing.len());
        let nonzero_pad = count_nonzero_padding(&tree.root);
        eprintln!("{path}: {} bytes rebuilt exactly; chunks with non-zero padding: {nonzero_pad}", bytes.len());
    }
}

/// One AVFX made outside the game (a donut effect shipped by a third-party tool): a file written by another tool also
/// parses, rebuilds byte for byte, and gives a typed view. The file is given by the environment variable
/// `XIVSIM_THIRD_PARTY_AVFX`; without it the test is skipped.
#[test]
fn third_party_avfx_round_trip() {
    let Some(p) = std::env::var_os("XIVSIM_THIRD_PARTY_AVFX").map(std::path::PathBuf::from) else {
        eprintln!("SKIPPED: XIVSIM_THIRD_PARTY_AVFX not set");
        return;
    };
    let Ok(bytes) = std::fs::read(&p) else {
        eprintln!("SKIPPED: {} absent", p.display());
        return;
    };
    let tree = Chunk::parse_file(&bytes).unwrap();
    assert_eq!(tree.to_bytes(), bytes);
    let f = AvfxFile::parse(&bytes).unwrap();
    eprintln!(
        "fxdonut.avfx: {} particles, {} emitters, {} textures {:?}",
        f.particles.len(),
        f.emitters.len(),
        f.textures.len(),
        f.textures
    );
}

fn count_nonzero_padding(c: &Chunk) -> usize {
    let me = usize::from(c.padding.iter().any(|b| *b != 0));
    me + c.kids().iter().map(count_nonzero_padding).sum::<usize>()
}

#[test]
fn spike_avfx_matches_csharp_export() {
    let (Some(game), Some(xvfx)) = (game_dir(), xvfx_dir()) else {
        eprintln!("SKIPPED: game files or the Waju-Sims xvfx export are absent");
        return;
    };
    let src = DirSource::new(game);
    let mut total = 0usize;
    let mut report: Vec<(String, Vec<Diff>)> = Vec::new();
    for path in SPIKE_AVFX {
        let file = AvfxFile::load(&src, path).unwrap();
        let json_path = xvfx.join("hit").join(format!("{}.xvfx.json", stem(path)));
        let theirs: serde_json::Value = serde_json::from_slice(&std::fs::read(&json_path).unwrap()).unwrap();
        // The exporter writes PNG names, not game paths (VfxExport.cs:40-57: "tex/<stem>.png", or
        // "tex/<parent dir>_<stem>.png" when the name was taken). Accept those two forms for the same stem.
        let their_tex: Vec<String> = theirs["textures"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap_or("").to_string())
            .collect();
        let tex: Vec<String> = file
            .textures
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let s = stem(t);
                let parent = t.rsplit('/').nth(1).unwrap_or("");
                let a = format!("tex/{s}.png");
                let b = format!("tex/{parent}_{s}.png");
                match their_tex.get(i) {
                    Some(x) if *x == a || *x == b => x.clone(),
                    _ => a,
                }
            })
            .collect();
        let ours = common::xvfx_json::build(&file, path, tex);
        // typed fields read the way the Godot sim reads the JSON (bATM: int(raw.bATM) != 0, mesh_particle.gd:697)
        for (p, tp) in file.particles.iter().zip(theirs["particles"].as_array().unwrap()) {
            let godot = tp["raw"].get("bATM").and_then(|v| v.as_i64()).unwrap_or(0) != 0;
            assert_eq!(p.apply_tone_map, godot, "{path} particle {} bATM", p.index);
        }
        if path.contains("d2ac2_b4_g12c0c") {
            let n = file.particles.iter().filter(|p| p.apply_tone_map).count();
            assert_eq!(n, 16, "brief §2.3: 16 particles of d2ac2 have bATM");
        }
        let mut theirs = theirs;
        let derived = derive_additive_keys(&mut theirs);
        if derived > 0 {
            eprintln!("{path}: {derived} EXPORT2 keys absent from the reference JSON, derived from its own `raw` dump");
        }
        let mut diffs = Vec::new();
        diff(&ours, &theirs, "", &mut diffs);
        let leaves = count_leaves(&theirs);
        eprintln!(
            "{path}: {} textures, {} models, {} emitters, {} particles, {} effectors, {} binders, {} timelines; {leaves} JSON leaves compared, {} differences",
            file.textures.len(),
            file.models.len(),
            file.emitters.len(),
            file.particles.len(),
            file.effectors.len(),
            file.binders.len(),
            file.timelines.len(),
            diffs.len()
        );
        total += diffs.len();
        report.push((path.to_string(), diffs));
    }
    for (path, diffs) in &report {
        for d in diffs.iter().take(40) {
            eprintln!("  {path} {} ours={} theirs={}", d.path, d.ours, d.theirs);
        }
        if diffs.len() > 40 {
            eprintln!("  {path} ... {} more", diffs.len() - 40);
        }
    }
    assert_eq!(total, 0, "differences with the C# export (listed above)");
}

/// The reference files were written by an older AvfxJson.cs, before the EXPORT2 additive keys `emitters[].vel_rot`,
/// `binders[].curves` and `particles[].smpl_present` (AvfxJson.cs:122-150, 398; VfxExport.cs `ExportReuse` keeps files
/// that already have `raw`). Those keys repeat data the file already holds in its generic `raw` dump, so they are
/// rebuilt from that dump here (same rules as AvfxJson.cs) and compared like the rest. Returns how many were added.
fn derive_additive_keys(theirs: &mut serde_json::Value) -> usize {
    use serde_json::{Map, Value};
    let mut n = 0;
    for e in theirs["emitters"].as_array_mut().unwrap() {
        if e.get("vel_rot").is_none() {
            let raw = e["raw"].clone();
            let mut vr = Map::new();
            for t in ["VRX", "VRXR", "VRY", "VRYR", "VRZ", "VRZR"] {
                vr.insert(t.into(), raw.get(t).cloned().unwrap_or(Value::Null));
            }
            e.as_object_mut().unwrap().insert("vel_rot".into(), Value::Object(vr));
            n += 1;
        }
    }
    for p in theirs["particles"].as_array_mut().unwrap() {
        if p.get("smpl_present").is_none() {
            let present = p["raw"].get("Smpl").is_some();
            p.as_object_mut().unwrap().insert("smpl_present".into(), Value::Bool(present));
            n += 1;
        }
    }
    fn is_curve(v: &Value) -> bool {
        v.get("keys").is_some() && v.get("pre").is_some() && v.get("post").is_some()
    }
    fn walk(v: &Value, path: &str, out: &mut Map<String, Value>) {
        if let Value::Object(m) = v {
            for (k, x) in m {
                let p = if path.is_empty() { k.clone() } else { format!("{path}/{k}") };
                if is_curve(x) {
                    out.insert(p, x.clone());
                } else {
                    walk(x, &p, out);
                }
            }
        }
    }
    for b in theirs["binders"].as_array_mut().unwrap() {
        if b.get("curves").is_none() {
            let mut c = Map::new();
            walk(&b["raw"], "", &mut c);
            b.as_object_mut().unwrap().insert("curves".into(), Value::Object(c));
            n += 1;
        }
    }
    n
}

fn count_leaves(v: &serde_json::Value) -> usize {
    match v {
        serde_json::Value::Object(m) => m.values().map(count_leaves).sum(),
        serde_json::Value::Array(a) => a.iter().map(count_leaves).sum(),
        _ => 1,
    }
}
