//! Memory probe of the web build (feature `memstat`, docs/tech/perf.md; not in ship builds): a counting allocator
//! (live and peak bytes of the Rust heap) and a once-a-second `XIVSIM_MEM` console line with the wasm linear memory,
//! and what the main-world asset stores still hold (CPU copies of images and meshes).

use bevy::prelude::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

pub struct Counting;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let n = LIVE.fetch_add(l.size(), Relaxed) + l.size();
        PEAK.fetch_max(n, Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size(), Relaxed);
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let n = LIVE.fetch_add(l.size(), Relaxed) + l.size();
        PEAK.fetch_max(n, Relaxed);
        unsafe { System.alloc_zeroed(l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        let n = LIVE.fetch_add(new, Relaxed) + new;
        LIVE.fetch_sub(l.size(), Relaxed);
        PEAK.fetch_max(n.saturating_sub(l.size()), Relaxed);
        unsafe { System.realloc(p, l, new) }
    }
}

fn linear_mb() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        (core::arch::wasm32::memory_size(0) * 65536) as f64 / 1048576.0
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        0.0
    }
}

fn report(images: Res<Assets<Image>>, meshes: Res<Assets<Mesh>>, time: Res<Time<Real>>, mut last: Local<f32>, mut stepped: Local<usize>) {
    let t = time.elapsed_secs();
    if PEAK.load(Relaxed) > *stepped + 40 * 1048576 {
        *stepped = PEAK.load(Relaxed);
        event("peak step");
    }
    if t - *last < 1.0 {
        return;
    }
    *last = t;
    let img_bytes: usize = images.iter().map(|(_, i)| i.data.as_ref().map_or(0, |d| d.len())).sum();
    let mesh_bytes: usize = meshes.iter().map(|(_, m)| m.get_vertex_buffer_size() + m.indices().map_or(0, |i| i.len() * 4)).sum();
    let mb = |n: usize| n as f64 / 1048576.0;
    info!(
        "XIVSIM_MEM t={t:.1} live={:.0} peak={:.0} linear={:.0} images={} img_cpu={:.1} meshes={} mesh_cpu={:.1}",
        mb(LIVE.load(Relaxed)),
        mb(PEAK.load(Relaxed)),
        linear_mb(),
        images.len(),
        mb(img_bytes),
        meshes.len(),
        mb(mesh_bytes)
    );
}

/// One `XIVSIM_MEM_EV` line at a load stage (also the render crate's `PROBE` hook).
pub fn event(label: &str) {
    let mb = |n: usize| n as f64 / 1048576.0;
    info!("XIVSIM_MEM_EV {label} | live={:.0} peak={:.0} linear={:.0}", mb(LIVE.load(Relaxed)), mb(PEAK.load(Relaxed)), linear_mb());
}

pub struct MemStat;

impl Plugin for MemStat {
    fn build(&self, app: &mut App) {
        let _ = xivsim_render::model::load::PROBE.set(event);
        app.add_systems(Last, report);
    }
}
