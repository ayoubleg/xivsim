//! Decor performance counters (`XIVSIM_PERF=1`): one `XIVSIM_PERF ...` line per second (docs/tech/perf-decor.md).
//!
//! Counts what the level draws (entities, visible after culling, triangles, distinct meshes), the lights, the CPU frame
//! time and, through Bevy's `RenderDiagnosticsPlugin`, the GPU time per render pass. Test switches, to find where the
//! time goes (a measurement tool, not a setting; none changes anything unless its variable is set):
//! `XIVSIM_PERF_NOSHADOW=1` shadow maps off, `XIVSIM_PERF_NOLIGHTS=1` level lights not sent to the bg shader,
//! `XIVSIM_PERF_NOBG=1` every level mesh hidden, `XIVSIM_PERF_NOVSYNC=1` no wait for the display,
//! `XIVSIM_PERF_DECOR_EACH_FRAME=1` the decor mode goes through every instance each frame (`decor_apply_ms` is its
//! cost per frame).

use bevy::light::DirectionalLight;
use bevy::prelude::*;
use xivsim_render::bg::BgMaterial;

use super::decor;
use crate::shell::FightApp;

fn on(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| v != "0" && !v.is_empty())
}

pub fn enabled() -> bool {
    on("XIVSIM_PERF")
}

pub fn register(app: &mut App) {
    if !enabled() {
        return;
    }
    if !app.is_plugin_added::<bevy::render::diagnostic::RenderDiagnosticsPlugin>() {
        app.add_plugins(bevy::render::diagnostic::RenderDiagnosticsPlugin);
    }
    app.fight_update(|| (switches, report).chain().after(decor::apply));
}

type BgQuery<'w, 's> = Query<'w, 's, (&'static Mesh3d, &'static ViewVisibility, &'static mut Visibility), With<MeshMaterial3d<BgMaterial>>>;

type UiRoots<'w, 's> = Query<'w, 's, (&'static Node, &'static mut Visibility), (Without<ChildOf>, Without<bevy::window::Window>, Without<MeshMaterial3d<BgMaterial>>)>;

fn switches(mut lights: Query<&mut DirectionalLight>, mut bg: BgQuery, mut windows: Query<&mut bevy::window::Window>, mut ui: UiRoots) {
    // XIVSIM_PERF_NOVSYNC: the window presents without waiting for the display, so `frame_ms` is the frame's own cost
    // (with the display's limit every run reads 16.7 ms)
    if on("XIVSIM_PERF_NOVSYNC") {
        for mut w in &mut windows {
            if w.present_mode != bevy::window::PresentMode::AutoNoVsync {
                w.present_mode = bevy::window::PresentMode::AutoNoVsync;
            }
        }
    }
    if on("XIVSIM_PERF_NOSHADOW") {
        for mut l in &mut lights {
            if l.shadow_maps_enabled {
                l.shadow_maps_enabled = false;
            }
        }
    }
    // XIVSIM_PERF_NOUI: every root interface node hidden (what `prepare_uinodes` and the layout then cost shows in the frame)
    if on("XIVSIM_PERF_NOUI") {
        for (_, mut v) in &mut ui {
            if *v != Visibility::Hidden {
                *v = Visibility::Hidden;
            }
        }
    }
    if on("XIVSIM_PERF_NOBG") {
        for (_, _, mut v) in &mut bg {
            if *v != Visibility::Hidden {
                *v = Visibility::Hidden;
            }
        }
    }
}

#[derive(Default)]
struct Window {
    frames: u32,
    secs: f64,
    max: f64,
    last: f64,
    /// frame times (seconds) of the window, for the median and the 95th percentile of the `XIVSIM_PERF` line
    times: Vec<f64>,
}

fn report(
    real: Res<Time<Real>>,
    meshes: Res<Assets<Mesh>>,
    store: Res<bevy::diagnostic::DiagnosticsStore>,
    lighting: Option<Res<xivsim_render::bg::LevelLighting>>,
    bg: BgQuery,
    all: Query<Entity>,
    mut w: Local<Window>,
) {
    let dt = real.delta_secs_f64();
    w.frames += 1;
    w.secs += dt;
    w.max = w.max.max(dt);
    w.times.push(dt);
    let now = real.elapsed_secs_f64();
    if now - w.last < 1.0 {
        return;
    }
    w.last = now;
    let total = bg.iter().count();
    let mut visible = 0usize;
    let mut tris = 0usize;
    let mut distinct = std::collections::HashSet::new();
    for (m, vv, _) in &bg {
        if vv.get() {
            visible += 1;
            tris += meshes.get(&m.0).map_or(0, |m| m.indices().map_or(0, |i| i.len()) / 3);
            distinct.insert(m.0.id());
        }
    }
    let nlights = lighting.as_ref().map_or(0, |l| l.lights.len());
    if let Some(l) = lighting.filter(|_| on("XIVSIM_PERF_LIGHTS") && w.frames > 0) {
        let mut rs: Vec<f32> = l.lights.iter().map(|g| g.pos_range[3]).collect();
        rs.sort_by(|a, b| a.total_cmp(b));
        let q = |f: f32| rs.get(((rs.len() as f32 - 1.0) * f) as usize).copied().unwrap_or(0.0);
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for g in &l.lights {
            for i in 0..3 {
                lo[i] = lo[i].min(g.pos_range[i]);
                hi[i] = hi[i].max(g.pos_range[i]);
            }
        }
        let types: Vec<f32> = l.lights.iter().map(|g| g.color[3]).collect();
        info!("XIVSIM_PERF_LIGHTS n={} R min={:.1} p25={:.1} med={:.1} p75={:.1} p90={:.1} max={:.1} bbox={lo:?}..{hi:?} types2={} types3={} types5={}", rs.len(), q(0.0), q(0.25), q(0.5), q(0.75), q(0.9), q(1.0), types.iter().filter(|t| **t == 2.0).count(), types.iter().filter(|t| **t == 3.0).count(), types.iter().filter(|t| **t == 5.0).count());
    }
    let mut gpu = String::new();
    let mut gpu_total = 0.0;
    let mut cpu_pass = 0.0;
    for d in store.iter() {
        let p = d.path().as_str();
        let Some(avg) = d.average() else { continue };
        if p.ends_with("elapsed_gpu") {
            gpu_total += avg;
            // our own passes are small (screen fog, clouds, depth copy): always listed
            if avg > 0.2 || p.contains("xivsim_") {
                gpu += &format!(" {}={avg:.2}", p.trim_start_matches("render/").trim_end_matches("/elapsed_gpu"));
            }
        } else if p.ends_with("elapsed_cpu") {
            cpu_pass += avg;
        }
    }
    w.times.sort_by(|a, b| a.total_cmp(b));
    let pct = |p: f64| w.times.get(((w.times.len() as f64 - 1.0) * p).round() as usize).copied().unwrap_or(0.0) * 1000.0;
    let (p50, p95) = (pct(0.5), pct(0.95));
    info!(
        "XIVSIM_PERF p50_ms={p50:.2} p95_ms={p95:.2} fps={:.1} frame_ms={:.2} max_ms={:.1} decor_apply_ms={:.4} entities={} bg_mesh={total} bg_visible={visible} bg_distinct_meshes={} tris_visible={tris} lights={nlights} gpu_ms={gpu_total:.2} render_cpu_ms={cpu_pass:.2} gpu_passes[{}]",
        w.frames as f64 / w.secs,
        w.secs / w.frames as f64 * 1000.0,
        w.max * 1000.0,
        decor::take_cost() / w.frames as f64,
        all.iter().count(),
        distinct.len(),
        gpu.trim()
    );
    w.frames = 0;
    w.secs = 0.0;
    w.max = 0.0;
    w.times.clear();
}
