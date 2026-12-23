//! Decor performance counters (`XIVSIM_PERF=1`): one `XIVSIM_PERF ...` line per second (docs/tech/perf-decor.md).
//!
//! Counts what the level draws (entities, visible after culling, triangles, distinct meshes), the lights, the CPU frame
//! time and, through Bevy's `RenderDiagnosticsPlugin`, the GPU time per render pass. Test switches, to find where the
//! time goes (a measurement tool, not a setting; none changes anything unless its variable is set):
//! `XIVSIM_PERF_NOSHADOW=1` shadow maps off, `XIVSIM_PERF_NOLIGHTS=1` level lights not sent to the bg shader,
//! `XIVSIM_PERF_NOBG=1` every level mesh hidden, `XIVSIM_PERF_NOVSYNC=1` no wait for the display,
//! `XIVSIM_PERF_DECOR_EACH_FRAME=1` the decor mode goes through every instance each frame (`decor_apply_ms` is its
//! cost per frame). The line also gives `main_cpu_ms` and `cpu[...]`: the CPU time per frame of each main schedule (`first`, `pre`,
//! `fixed`, `update`, `spawn`, `post`, `last`) and of the render world (`r_total` = its whole schedule, then the stages `r_assets`,
//! `r_specialize`, `r_queue`, `r_sort`, `r_prepare`, `r_render`; it runs on its own thread, so it overlaps the main schedules).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

use bevy::app::{MainScheduleOrder, SubApp};
use bevy::ecs::schedule::ScheduleLabel;
use bevy::light::DirectionalLight;
use bevy::prelude::*;
use bevy::render::{Render, RenderApp, RenderSystems};
use xivsim_render::bg::BgMaterial;

use super::decor;
use crate::shell::FightApp;

fn on(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| v != "0" && !v.is_empty())
}

pub fn enabled() -> bool {
    on("XIVSIM_PERF") || crate::game::args::raw_args().iter().any(|a| a == "--bench-out")
}

pub const STAGE_COUNT: usize = SLOTS.len();
pub type CpuTotals = [(&'static str, u64); STAGE_COUNT];

/// Cumulative CPU time (ns) of each slot of [`SLOTS`] since the start, for the bench summary (`bench.rs`).
pub fn cpu_totals() -> CpuTotals {
    std::array::from_fn(|i| (SLOTS[i], SUM[i].load(Ordering::Relaxed)))
}

// --- CPU time per schedule of the main world and per stage of the render world ------------------------------------------
// (`cpu[...]` of the `XIVSIM_PERF` line, ms per frame). A marker schedule is inserted before and after each main schedule; in the render
// world a marker system sits before / after each stage of the chain of `RenderSystems`. The render world runs on its own thread, so
// the counters are atomics. Nothing is registered without `XIVSIM_PERF`.

/// Names of the slots, in order: the main schedules, then the render world (`r_total` = the whole render schedule).
const SLOTS: [&str; 14] =
    ["first", "pre", "fixed", "update", "spawn", "post", "last", "r_total", "r_assets", "r_specialize", "r_queue", "r_sort", "r_prepare", "r_render"];
static EPOCH: OnceLock<bevy::platform::time::Instant> = OnceLock::new();
static START: [AtomicU64; SLOTS.len()] = [const { AtomicU64::new(0) }; SLOTS.len()];
static SUM: [AtomicU64; SLOTS.len()] = [const { AtomicU64::new(0) }; SLOTS.len()];

fn mark(slot: usize, begin: bool) {
    let now = EPOCH.get_or_init(bevy::platform::time::Instant::now).elapsed().as_nanos() as u64;
    if begin {
        START[slot].store(now, Ordering::Relaxed);
    } else {
        SUM[slot].fetch_add(now.saturating_sub(START[slot].load(Ordering::Relaxed)), Ordering::Relaxed);
    }
}

#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
struct Mark(usize, bool);

fn wrap_main<L: ScheduleLabel + Clone>(app: &mut App, slot: usize, label: L) {
    for begin in [true, false] {
        app.add_schedule(Schedule::new(Mark(slot, begin)));
        app.add_systems(Mark(slot, begin), move || mark(slot, begin));
    }
    let mut order = app.world_mut().resource_mut::<MainScheduleOrder>();
    order.insert_before(label.clone(), Mark(slot, true));
    order.insert_after(label, Mark(slot, false));
}

fn wrap_render(render: &mut SubApp) {
    use RenderSystems as S;
    // one stage: (slot, the set it follows, the set); a stage ends right after its set
    let stage = |render: &mut SubApp, slot: usize, from: S, set: S| {
        render.add_systems(Render, ((move || mark(slot, true)).after(from).before(set.clone()), (move || mark(slot, false)).after(set)));
    };
    render.add_systems(Render, ((|| mark(7, true)).before(S::ExtractCommands), (|| mark(7, false)).after(S::PostCleanup)));
    stage(render, 8, S::ExtractCommands, S::PrepareAssets);
    stage(render, 9, S::CreateViews, S::Specialize);
    stage(render, 10, S::PrepareViews, S::Queue);
    stage(render, 11, S::Queue, S::PhaseSort);
    stage(render, 12, S::PhaseSort, S::Prepare);
    stage(render, 13, S::Prepare, S::Render);
}

pub fn register(app: &mut App) {
    if !enabled() {
        return;
    }
    if !app.is_plugin_added::<bevy::render::diagnostic::RenderDiagnosticsPlugin>() {
        app.add_plugins(bevy::render::diagnostic::RenderDiagnosticsPlugin);
    }
    wrap_main(app, 0, First);
    wrap_main(app, 1, PreUpdate);
    wrap_main(app, 2, RunFixedMainLoop);
    wrap_main(app, 3, Update);
    wrap_main(app, 4, SpawnScene);
    wrap_main(app, 5, PostUpdate);
    wrap_main(app, 6, Last);
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        wrap_render(render);
    }
    app.fight_update(|| (switches, report, long_frames).chain().after(decor::apply));
    if on("XIVSIM_PERF_CENSUS") {
        app.add_systems(Last, census);
    }
}

/// `XIVSIM_PERF_CENSUS=1`: once, 20 s after the start, the entities grouped by the set of components they carry (the 14 biggest groups,
/// with their components): what the entities of the scene are (docs/tech/perf-decor.md).
fn census(world: &World, real: Res<Time<Real>>, mut done: Local<bool>) {
    if *done || real.elapsed_secs_f64() < 20.0 {
        return;
    }
    *done = true;
    let comps = world.components();
    let mut groups: Vec<(usize, String)> = world
        .archetypes()
        .iter()
        .filter(|a| a.len() > 0)
        .map(|a| {
            let mut names: Vec<String> = a.components().iter().filter_map(|c| comps.get_name(*c)).map(|n| n.shortname().to_string()).collect();
            names.sort();
            (a.len() as usize, names.join(" "))
        })
        .collect();
    let total: usize = groups.iter().map(|g| g.0).sum();
    groups.sort_by(|a, b| b.0.cmp(&a.0));
    info!("XIVSIM_CENSUS {total} entities in {} archetypes", groups.len());
    for (n, names) in groups.iter().take(14) {
        info!("XIVSIM_CENSUS {n:6} {names}");
    }
}

/// `XIVSIM_LONG_FRAME <ms> ...`: one line per frame longer than `XIVSIM_LONG_FRAME_MS` (default 25 ms), with the host tick shown and the
/// entity count before / after, to put beside the `XIVSIM_MODEL` / `XIVSIM_FX` lines of the same instant.
fn long_frames(real: Res<Time<Real>>, shown: Res<crate::game::Shown>, all: Query<Entity>, mut last: Local<usize>, mut frame: Local<u32>) {
    let limit: f64 = std::env::var("XIVSIM_LONG_FRAME_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(25.0);
    let ms = real.delta_secs_f64() * 1000.0;
    // counting every entity costs about a millisecond a frame: only on a long frame and every 30th one (the instrument must not slow the frame)
    *frame += 1;
    if ms > limit && real.elapsed_secs_f64() > 1.0 {
        let n = all.iter().count();
        info!("XIVSIM_LONG_FRAME {ms:.1} ms process_s={:.2} phase_s={:.2} entities {} -> {n}", real.elapsed_secs_f64(), shown.tick / 60.0, *last);
        *last = n;
    } else if *frame % 30 == 0 {
        *last = all.iter().count();
    }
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
    mut prev: Local<[u64; SLOTS.len()]>,
    xiv: Query<(&ViewVisibility, Option<&bevy::mesh::skinning::SkinnedMesh>), With<MeshMaterial3d<xivsim_render::model::XivMaterial>>>,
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
            if avg > 0.05 || p.contains("xivsim_") {
                gpu += &format!(" {}={avg:.2}", p.trim_start_matches("render/").trim_end_matches("/elapsed_gpu"));
            }
        } else if p.ends_with("elapsed_cpu") {
            cpu_pass += avg;
        }
    }
    w.times.sort_by(|a, b| a.total_cmp(b));
    let pct = |p: f64| w.times.get(((w.times.len() as f64 - 1.0) * p).round() as usize).copied().unwrap_or(0.0) * 1000.0;
    let (p50, p95) = (pct(0.5), pct(0.95));
    let mut cpu = String::new();
    let mut main_cpu = 0.0;
    for (i, name) in SLOTS.iter().enumerate() {
        // the sums are cumulative (the bench mode reads them too): this window is the difference to the previous report
        let cur = SUM[i].load(Ordering::Relaxed);
        let ms = cur.saturating_sub(prev[i]) as f64 / 1e6 / f64::from(w.frames.max(1));
        prev[i] = cur;
        if i < 7 {
            main_cpu += ms;
        }
        cpu += &format!(" {name}={ms:.2}");
    }
    // the models: meshes drawn with the model material (the shadow casters), visible ones, skinned ones
    let (xt, xv, xs) = xiv.iter().fold((0, 0, 0), |a, (v, s)| (a.0 + 1, a.1 + usize::from(v.get()), a.2 + usize::from(s.is_some())));
    info!(
        "XIVSIM_PERF xiv_meshes={xt} xiv_visible={xv} xiv_skinned={xs} p50_ms={p50:.2} p95_ms={p95:.2} fps={:.1} frame_ms={:.2} max_ms={:.1} decor_apply_ms={:.4} entities={} bg_mesh={total} bg_visible={visible} bg_distinct_meshes={} tris_visible={tris} lights={nlights} gpu_ms={gpu_total:.2} render_cpu_ms={cpu_pass:.2} main_cpu_ms={main_cpu:.2} cpu[{}] gpu_passes[{}]",
        w.frames as f64 / w.secs,
        w.secs / w.frames as f64 * 1000.0,
        w.max * 1000.0,
        decor::take_cost() / w.frames as f64,
        all.iter().count(),
        distinct.len(),
        cpu.trim(),
        gpu.trim()
    );
    w.frames = 0;
    w.secs = 0.0;
    w.max = 0.0;
    w.times.clear();
}
