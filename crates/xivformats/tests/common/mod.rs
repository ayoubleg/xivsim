//! Shared helpers of the integration tests: where the game files and the reference exports are, and a JSON diff.
#![allow(dead_code)]

pub mod xvfx_json;

use serde_json::Value;
use std::path::PathBuf;

/// The 4 effects of the VFX spike (docs/phase0/vfx-spike-brief.md §2.2), as game paths.
pub const SPIKE_AVFX: [&str; 4] = [
    "vfx/monster/gimmick2/eff/d2ac2_b4_g12c0c.avfx",
    "vfx/monster/m0354/eff/m0354sp01c0c.avfx",
    "vfx/monster/m0361/eff/m0361sp_16c0t.avfx",
    "vfx/monster/gimmick3/eff/d2az_b0_g03t0c.avfx",
];

/// `packs/tea/game` of this repository, when it holds the spike files (it is gitignored: absent in CI).
pub fn game_dir() -> Option<PathBuf> {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs/tea/game");
    d.join(SPIKE_AVFX[0]).is_file().then_some(d)
}

/// The Waju-Sims export (`*.xvfx.json` + `tex/*.png`) made by the trusted C# exporter. `XIVSIM_XVFX_DIR` overrides, else `<WAJU_DIR>/waju-sim/assets/tea/xvfx`; none set: `None` (test skipped).
pub fn xvfx_dir() -> Option<PathBuf> {
    let d = std::env::var_os("XIVSIM_XVFX_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("WAJU_DIR").map(|w| PathBuf::from(w).join("waju-sim/assets/tea/xvfx")))?;
    d.join("hit").is_dir().then_some(d)
}

/// One difference between two JSON trees.
#[derive(Debug)]
pub struct Diff {
    pub path: String,
    pub ours: String,
    pub theirs: String,
}

fn short(v: Option<&Value>) -> String {
    match v {
        None => "<absent>".into(),
        Some(v) => {
            let s = v.to_string();
            if s.len() > 120 {
                format!("{}...", &s[..120])
            } else {
                s
            }
        }
    }
}

/// Numbers: integers compare exactly; otherwise both sides are rounded to f32 (the C# exporter writes f32 with the
/// shortest round-trip text, we hold the exact f32).
fn num_eq(a: &serde_json::Number, b: &serde_json::Number) -> bool {
    match (a.as_i64(), b.as_i64()) {
        (Some(x), Some(y)) => x == y,
        _ => {
            let (x, y) = (a.as_f64().unwrap(), b.as_f64().unwrap());
            (x as f32).to_bits() == (y as f32).to_bits() || (x as f32 == 0.0 && y as f32 == 0.0)
        }
    }
}

/// Recursive comparison; every difference is appended to `out`.
pub fn diff(ours: &Value, theirs: &Value, path: &str, out: &mut Vec<Diff>) {
    match (ours, theirs) {
        (Value::Object(a), Value::Object(b)) => {
            let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
            keys.sort();
            keys.dedup();
            for k in keys {
                let p = format!("{path}/{k}");
                match (a.get(k), b.get(k)) {
                    (Some(x), Some(y)) => diff(x, y, &p, out),
                    (x, y) => out.push(Diff { path: p, ours: short(x), theirs: short(y) }),
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                out.push(Diff {
                    path: format!("{path}[len]"),
                    ours: a.len().to_string(),
                    theirs: b.len().to_string(),
                });
            }
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                diff(x, y, &format!("{path}[{i}]"), out);
            }
        }
        (Value::Number(a), Value::Number(b)) if num_eq(a, b) => {}
        (a, b) if a == b => {}
        (a, b) => out.push(Diff { path: path.to_string(), ours: short(Some(a)), theirs: short(Some(b)) }),
    }
}

/// FNV-1a 64-bit (pixel hashes).
pub fn fnv1a64(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}
