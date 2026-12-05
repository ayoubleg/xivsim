//! Bench mode of the fight (`--bench-out <file.json> [--bench-secs N] [--bench-warm S]`, docs/tech/perf.md).
//!
//! Without interaction: once the fight shows its first view, the frame times are recorded in two windows, `load` (the
//! first `--bench-warm` seconds, default 5: models and effects decode, pipelines compile) and `steady` (the next
//! `--bench-secs`, default 20); then one JSON file is written and the app exits. Per frame it also sums the CPU cost of
//! the session step (sim, scripts, bots), the scene sync and the interface systems, and the per-pass render
//! diagnostics (`render/<pass>/elapsed_cpu|gpu`). Start-up milestones (`mark`) are written in the same file.
//! Nothing runs without `--bench-out`.

use bevy::diagnostic::DiagnosticsStore;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use super::{Costs, Shown};
use crate::shell::FightApp;

use bevy::platform::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();
static MARKS: Mutex<Vec<(&'static str, f64)>> = Mutex::new(Vec::new());

/// Records a start-up milestone (ms since the process start); the first call of a name wins, `mark_last` keeps the latest.
pub fn mark(name: &'static str) {
    let t = START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0;
    let mut m = MARKS.lock().unwrap_or_else(|e| e.into_inner());
    if !m.iter().any(|(n, _)| *n == name) {
        m.push((name, t));
    }
}

/// Like [`mark`], the latest call wins (the last model decoded...).
pub fn mark_last(name: &'static str) {
    let t = START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0;
    let mut m = MARKS.lock().unwrap_or_else(|e| e.into_inner());
    match m.iter_mut().find(|(n, _)| *n == name) {
        Some(e) => e.1 = t,
        None => m.push((name, t)),
    }
}

fn arg(name: &str) -> Option<String> {
    let a = super::args::raw_args();
    a.iter().position(|x| x == name).and_then(|i| a.get(i + 1)).cloned()
}

#[derive(Default)]
struct Win {
    dt_ms: Vec<f32>,
    session_us: u64,
    sync_us: u64,
    ui_us: u64,
    gpu: BTreeMap<String, (f64, u32)>,
    cpu: BTreeMap<String, (f64, u32)>,
    entities: u64,
}

#[derive(Resource)]
struct Bench {
    out: String,
    warm: f64,
    secs: f64,
    first: Option<f64>,
    ui_last: u64,
    load: Win,
    steady: Win,
    size: (u32, u32),
}

pub fn register(app: &mut App) {
    let Some(out) = arg("--bench-out") else { return };
    mark("bench_register");
    if !app.is_plugin_added::<bevy::render::diagnostic::RenderDiagnosticsPlugin>() {
        app.add_plugins(bevy::render::diagnostic::RenderDiagnosticsPlugin);
    }
    app.insert_resource(Bench {
        out,
        warm: arg("--bench-warm").and_then(|v| v.parse().ok()).unwrap_or(5.0),
        secs: arg("--bench-secs").and_then(|v| v.parse().ok()).unwrap_or(20.0),
        first: None,
        ui_last: 0,
        load: Win::default(),
        steady: Win::default(),
        size: (0, 0),
    });
    app.fight_update(|| (frame,).chain());
}

fn quantile(v: &[f32], q: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v[(((v.len() - 1) as f64) * q).round() as usize] as f64
}

fn win_json(w: &Win) -> serde_json::Value {
    let mut s = w.dt_ms.clone();
    s.sort_by(|a, b| a.total_cmp(b));
    let n = s.len().max(1) as f64;
    let avg = s.iter().map(|x| *x as f64).sum::<f64>() / n;
    let per = |us: u64| us as f64 / n / 1000.0;
    let pass = |m: &BTreeMap<String, (f64, u32)>| -> serde_json::Value {
        m.iter().map(|(k, (sum, c))| (k.clone(), serde_json::json!(((sum / (*c).max(1) as f64) * 1000.0).round() / 1000.0))).collect::<serde_json::Map<_, _>>().into()
    };
    serde_json::json!({
        "frames": s.len(),
        "avg_ms": avg, "fps": if avg > 0.0 { 1000.0 / avg } else { 0.0 },
        "p50_ms": quantile(&s, 0.5), "p95_ms": quantile(&s, 0.95), "p99_ms": quantile(&s, 0.99),
        "worst_ms": s.last().copied().unwrap_or(0.0),
        "session_ms": per(w.session_us), "sync_ms": per(w.sync_us), "ui_systems_ms": per(w.ui_us),
        "entities_avg": w.entities as f64 / n,
        "gpu_ms": pass(&w.gpu), "render_cpu_ms": pass(&w.cpu),
    })
}

fn frame(
    real: Res<Time<Real>>,
    shown: Res<Shown>,
    costs: Res<Costs>,
    store: Res<DiagnosticsStore>,
    all: Query<Entity>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut b: ResMut<Bench>,
    mut commands: Commands,
) {
    let now = real.elapsed_secs_f64();
    let ui_total = crate::ui::kit::total_cost_ns() / 1000;
    let ui = ui_total - b.ui_last;
    b.ui_last = ui_total;
    if shown.view.is_none() {
        return;
    }
    let first = *b.first.get_or_insert_with(|| {
        mark("first_view");
        now
    });
    let t = now - first;
    let (warm, secs) = (b.warm, b.secs);
    let dt = real.delta_secs_f64() * 1000.0;
    if let Ok(w) = window.single() {
        b.size = (w.physical_width(), w.physical_height());
    }
    let ents = all.iter().count() as u64;
    let w = if t < warm { &mut b.load } else { &mut b.steady };
    w.dt_ms.push(dt as f32);
    w.session_us += costs.session_us;
    w.sync_us += costs.sync_us;
    w.ui_us += ui;
    w.entities += ents;
    for d in store.iter() {
        let p = d.path().as_str();
        let Some(v) = d.value() else { continue };
        let (map, key) = if let Some(k) = p.strip_suffix("/elapsed_gpu") {
            (&mut w.gpu, k)
        } else if let Some(k) = p.strip_suffix("/elapsed_cpu") {
            (&mut w.cpu, k)
        } else {
            continue;
        };
        let e = map.entry(key.trim_start_matches("render/").to_string()).or_insert((0.0, 0));
        e.0 += v;
        e.1 += 1;
    }
    if t >= warm + secs {
        let marks: serde_json::Map<String, serde_json::Value> = MARKS.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(n, t)| (n.to_string(), serde_json::json!(t))).collect();
        let doc = serde_json::json!({
            "args": super::args::raw_args(),
            "window": [b.size.0, b.size.1],
            "marks_ms": marks,
            "load": win_json(&b.load),
            "steady": win_json(&b.steady),
        });
        // no file system in a browser: the JSON goes to the console on one line (`XIVSIM_BENCH_JSON {...}`)
        #[cfg(target_arch = "wasm32")]
        info!("XIVSIM_BENCH_JSON [{}] {doc}", b.out);
        #[cfg(not(target_arch = "wasm32"))]
        match std::fs::write(&b.out, serde_json::to_string_pretty(&doc).unwrap_or_default()) {
            Ok(()) => info!("XIVSIM_BENCH written {}", b.out),
            Err(e) => error!("XIVSIM_BENCH {}: {e}", b.out),
        }
        commands.write_message(AppExit::Success);
    }
}
