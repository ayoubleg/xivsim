//! Bench mode of the fight (`--bench-out <file.json> [--bench-secs N] [--bench-warm S]`, docs/tech/perf.md).
//!
//! Without interaction: once the fight shows its first view, the frame times are recorded in two windows, `load` (the
//! first `--bench-warm` seconds, default 5: models and effects decode, pipelines compile) and `steady` (the next
//! `--bench-secs`, default 20); then one JSON file is written and the app exits. Per frame it also sums the CPU cost of
//! the session step (sim, scripts, bots), the scene sync and the interface systems, and the per-pass render
//! diagnostics (`render/<pass>/elapsed_cpu|gpu`). Start-up milestones (`mark`) are written in the same file.
//! An independent loading trace is available with `XIVSIM_IO_PROBE` on native builds.

use bevy::diagnostic::DiagnosticsStore;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use super::arena::perf::{cpu_totals, CpuTotals, STAGE_COUNT};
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

/// Trace frame intervals while files are being decoded, including the character creator.
/// Enabled by XIVSIM_IO_PROBE on native builds only. Group messages to keep the logger
/// out of the hot path. Times refer to the end of the last interval in Bevy real time.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn loading_frames(
    time: Res<Time<Real>>,
    fx: Option<Res<super::fx::FxState>>,
    arena: Option<Res<super::arena::ArenaState>>,
    models: Option<Res<super::actors::Models>>,
    scene: Option<Res<xivsim_render::VfxScene>>,
    shown: Option<Res<Shown>>,
    mut state: Local<(Vec<u32>, f64, Option<bool>)>,
) {
    let now = time.elapsed_secs_f64();
    let (intervals, last, previous) = &mut *state;
    intervals.push(time.delta().as_micros().min(u32::MAX as u128) as u32);
    let loading = shown.as_ref().is_some_and(|s| s.view.is_some()) && (
        arena.as_ref().is_some_and(|a| a.busy())
            || fx.as_ref().is_some_and(|fx| fx.busy())
            || scene.as_ref().is_some_and(|s| s.world.has_uploads())
            || models.as_ref().is_some_and(|m| m.states.values().any(|s| matches!(s, super::actors::ModelState::Loading)))
    );
    if now - *last >= 0.25 || *previous != Some(loading) {
        info!("XIVSIM_IO_FRAME end={now:.6} loading={loading} us={intervals:?}");
        intervals.clear();
        *last = now;
        *previous = Some(loading);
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
    /// frames over 20 ms: (seconds since the first view, ms)
    long: Vec<(f32, f32)>,
    /// `XIVSIM_BENCH_FRAMES=<csv>`: one row per frame (time, frame ms, session / sync / ui us, then the CPU us of each schedule and render stage)
    rows: Vec<[u32; STAGE_COUNT + 7]>,
}

/// Stage deltas for the same interval as the frame delta, including the first steady frame.
fn stage_us(prev: &CpuTotals, now: &CpuTotals) -> [u32; STAGE_COUNT] {
    std::array::from_fn(|i| (now[i].1.saturating_sub(prev[i].1) / 1000) as u32)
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
    /// cumulative CPU of the schedules / render stages (`arena::perf`) when the steady window began
    cpu0: Option<CpuTotals>,
    last_stages: CpuTotals,
    frames_path: Option<std::ffi::OsString>,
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
        cpu0: None,
        last_stages: cpu_totals(),
        frames_path: std::env::var_os("XIVSIM_BENCH_FRAMES"),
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
    // "1 % low" / "0.1 % low": the frame rate of the slowest 1 % / 0.1 % of the frames (mean of their times)
    let low = |frac: f64| {
        let k = ((s.len() as f64 * frac).ceil() as usize).clamp(1, s.len().max(1));
        let tail = &s[s.len().saturating_sub(k)..];
        let m = tail.iter().map(|x| *x as f64).sum::<f64>() / tail.len().max(1) as f64;
        if m > 0.0 { 1000.0 / m } else { 0.0 }
    };
    let per = |us: u64| us as f64 / n / 1000.0;
    let pass = |m: &BTreeMap<String, (f64, u32)>| -> serde_json::Value {
        m.iter().map(|(k, (sum, c))| (k.clone(), serde_json::json!(((sum / (*c).max(1) as f64) * 1000.0).round() / 1000.0))).collect::<serde_json::Map<_, _>>().into()
    };
    serde_json::json!({
        "frames": s.len(),
        "avg_ms": avg, "fps": if avg > 0.0 { 1000.0 / avg } else { 0.0 },
        "fps_low1": low(0.01), "fps_low01": low(0.001),
        "p50_ms": quantile(&s, 0.5), "p95_ms": quantile(&s, 0.95), "p99_ms": quantile(&s, 0.99),
        "worst_ms": s.last().copied().unwrap_or(0.0),
        "session_ms": per(w.session_us), "sync_ms": per(w.sync_us), "ui_systems_ms": per(w.ui_us),
        "entities_avg": w.entities as f64 / n,
        "long_frames_over_20ms": w.long.iter().map(|(t, ms)| serde_json::json!([(*t * 100.0).round() / 100.0, (*ms * 10.0).round() / 10.0])).collect::<Vec<_>>(),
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
    mut nframe: Local<u32>,
    mut ents_cache: Local<u64>,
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
    // the instrument must not slow the frame: the entity count and the diagnostics are read on some frames only
    *nframe += 1;
    if *nframe % 30 == 1 {
        *ents_cache = all.iter().count() as u64;
    }
    let ents = *ents_cache;
    let read_diag = *nframe % 8 == 0;
    let totals = cpu_totals();
    let previous = std::mem::replace(&mut b.last_stages, totals);
    if t >= warm && b.cpu0.is_none() {
        b.cpu0 = Some(previous);
    }
    let detailed = t >= warm && b.frames_path.is_some();
    let w = if t < warm { &mut b.load } else { &mut b.steady };
    w.dt_ms.push(dt as f32);
    if dt > 20.0 {
        w.long.push((t as f32, dt as f32));
    }
    if detailed {
        let mut row = [0; STAGE_COUNT + 7];
        row[..5].copy_from_slice(&[(t * 1000.0) as u32, (dt * 1000.0) as u32, costs.session_us as u32, costs.sync_us as u32, ui as u32]);
        row[5..5 + STAGE_COUNT].copy_from_slice(&stage_us(&previous, &totals));
        // GPU time of the last frame read back (a frame or two late): the effects pass and the sum of every pass, in us
        let (mut gpu_all, mut gpu_vfx) = (0.0, 0.0);
        for d in store.iter() {
            let p = d.path().as_str();
            if let (Some(k), Some(v)) = (p.strip_suffix("/elapsed_gpu"), d.value()) {
                gpu_all += v;
                if k.ends_with("xivsim_vfx") {
                    gpu_vfx += v;
                }
            }
        }
        row[5 + STAGE_COUNT] = (gpu_all * 1000.0) as u32;
        row[6 + STAGE_COUNT] = (gpu_vfx * 1000.0) as u32;
        w.rows.push(row);
    }
    w.session_us += costs.session_us;
    w.sync_us += costs.sync_us;
    w.ui_us += ui;
    w.entities += ents;
    if read_diag {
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
    }
    if t >= warm + secs {
        let marks: serde_json::Map<String, serde_json::Value> = MARKS.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(n, t)| (n.to_string(), serde_json::json!(t))).collect();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = &b.frames_path {
            let names = totals.map(|(n, _)| n);
            let mut csv = format!("t_ms,dt_us,session_us,sync_us,ui_us,{},gpu_all_us,gpu_vfx_us\n", names.join(","));
            for r in &b.steady.rows {
                csv.push_str(&r.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","));
                csv.push('\n');
            }
            if let Err(e) = std::fs::write(path, csv) {
                error!("XIVSIM_BENCH {path:?}: {e}");
            }
        }
        let mut steady = win_json(&b.steady);
        // CPU per frame of each main schedule and render-world stage over the steady window (`cpu[...]` of the `XIVSIM_PERF` line)
        let nf = b.steady.dt_ms.len().max(1) as f64;
        let cpu_stages: serde_json::Map<String, serde_json::Value> = match &b.cpu0 {
            Some(c0) => totals.iter().zip(c0).map(|((n, e), (_, s))| (n.to_string(), serde_json::json!(((e.saturating_sub(*s)) as f64 / 1e6 / nf * 1000.0).round() / 1000.0))).collect(),
            None => Default::default(),
        };
        steady["cpu_stages_ms"] = cpu_stages.clone().into();
        let g = |k: &str| steady[k].as_f64().unwrap_or(0.0);
        let gpu_sum: f64 = b.steady.gpu.values().map(|(s, c)| s / (*c).max(1) as f64).sum();
        let stage = |k: &str| cpu_stages.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0);
        let main_cpu: f64 = ["first", "pre", "fixed", "update", "spawn", "post", "last"].iter().map(|k| stage(k)).sum();
        info!(
            "XIVSIM_BENCH_SUMMARY frames={} size={}x{} fps_avg={:.1} low1={:.1} low01={:.1} p50={:.2} p95={:.2} p99={:.2} worst={:.1} ms | gpu_sum={gpu_sum:.2} main_cpu={main_cpu:.2} render_thread={:.2} (assets {:.2} specialize {:.2} queue {:.2} sort {:.2} prepare {:.2} render {:.2}) entities={:.0}",
            b.steady.dt_ms.len(), b.size.0, b.size.1, g("fps"), g("fps_low1"), g("fps_low01"), g("p50_ms"), g("p95_ms"), g("p99_ms"), g("worst_ms"),
            stage("r_total"), stage("r_assets"), stage("r_specialize"), stage("r_queue"), stage("r_sort"), stage("r_prepare"), stage("r_render"), g("entities_avg")
        );
        let doc = serde_json::json!({
            "args": super::args::raw_args(),
            "window": [b.size.0, b.size.1],
            "compute_threads": bevy::tasks::ComputeTaskPool::get().thread_num(),
            "io_threads": bevy::tasks::IoTaskPool::get().thread_num(),
            "marks_ms": marks,
            "load": win_json(&b.load),
            "steady": steady,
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
