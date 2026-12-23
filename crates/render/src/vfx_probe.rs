//! Probe of the effects pass: which draws cover how many pixels (`XIVSIM_VFX_PROBE=1`, no effect without the variable).
//!
//! Once per second the render world prints one `XIVSIM_VFX_PROBE` line: the mean over the frames of the second of the
//! cumulative screen area of every draw (sum of the projected triangle areas, each scaled by the share of its bounding
//! box that lies on the screen; a triangle with a vertex behind the camera counts 0), in screens of the target (1.0 =
//! the whole target covered once), then the draws that cover the most, labelled by effect file and particle index
//! (`FramePacket::probe`, filled by `VfxWorld::build` under the same variable). The area is geometry only: it does not
//! know what the depth test or the alpha test later reject, so it is the upper bound of the pixels a draw shades.
//! `docs/tech/perf-decor.md`, pass 7.

use crate::frame::{DrawCmd, FramePacket, GeomRef, ModelUpload};
use bevy::math::{Mat4, Vec4};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// `XIVSIM_VFX_PROBE` is set.
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("XIVSIM_VFX_PROBE").is_some())
}

#[derive(Default, Clone)]
struct Acc {
    area: f64,
    tris: u64,
    draws: u32,
    /// draws of this particle that sit at the place (world matrix translation, quarter yalms) of another draw of the same
    /// frame: the same particle drawn twice at one place
    dups: u32,
    /// the draw of the largest area this second: (blend, depth test, depth write, layers, alpha, flags)
    best: (f64, String),
}

struct State {
    models: HashMap<u32, (Vec<[f32; 3]>, Vec<u32>)>,
    acc: HashMap<String, Acc>,
    frames: u32,
    total: f64,
    /// area of the draws whose colour alpha is under the alpha test
    dead: f64,
    draws: u64,
    batches: u64,
    t0: Instant,
    last: Instant,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let s = g.get_or_insert_with(|| State {
        models: HashMap::new(),
        acc: HashMap::new(),
        frames: 0,
        total: 0.0,
        dead: 0.0,
        draws: 0,
        batches: 0,
        t0: Instant::now(),
        last: Instant::now(),
    });
    f(s)
}

/// Keeps the CPU copy of a static model (positions, indices) the probe projects.
pub fn model_uploaded(up: &ModelUpload) {
    if on() {
        with(|s| {
            s.models.insert(up.id, (up.vertices.iter().map(|v| v.pos).collect(), up.indices.clone()));
        });
    }
}

fn tri_area(clip: &[Vec4; 3], size: (f32, f32)) -> f64 {
    if clip.iter().any(|c| c.w <= 1.0e-4) {
        return 0.0;
    }
    let mut p = [[0.0f32; 2]; 3];
    for (i, c) in clip.iter().enumerate() {
        p[i] = [(c.x / c.w * 0.5 + 0.5) * size.0, (0.5 - c.y / c.w * 0.5) * size.1];
    }
    let area = 0.5 * ((p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[2][0] - p[0][0]) * (p[1][1] - p[0][1])).abs();
    let (x0, x1) = (p.iter().map(|q| q[0]).fold(f32::MAX, f32::min), p.iter().map(|q| q[0]).fold(f32::MIN, f32::max));
    let (y0, y1) = (p.iter().map(|q| q[1]).fold(f32::MAX, f32::min), p.iter().map(|q| q[1]).fold(f32::MIN, f32::max));
    let (bw, bh) = ((x1 - x0).max(1.0e-3), (y1 - y0).max(1.0e-3));
    let (ow, oh) = ((x1.min(size.0) - x0.max(0.0)).max(0.0), (y1.min(size.1) - y0.max(0.0)).max(0.0));
    f64::from(area) * f64::from(ow / bw) * f64::from(oh / bh)
}

/// Adds the draws of this frame; prints the line when a second has passed.
pub fn frame(packet: &FramePacket, clip_from_engine: Mat4, size: (u32, u32)) {
    if !on() || packet.probe.len() != packet.cmds.len() {
        return;
    }
    let sz = (size.0 as f32, size.1 as f32);
    with(|s| {
        let mut verts: Vec<Vec4> = Vec::new();
        let mut places = std::collections::HashSet::new();
        for (i, cmd) in packet.cmds.iter().enumerate() {
            let DrawCmd { key, geom, draw, .. } = *cmd;
            let d = &packet.draws[draw as usize];
            let m = clip_from_engine * Mat4::from_cols_array(&d.world);
            let (area, tris) = match geom {
                GeomRef::Static { model, first_index, index_count } => match s.models.get(&model) {
                    Some((pos, idx)) => {
                        verts.clear();
                        verts.extend(pos.iter().map(|p| m * Vec4::new(p[0], p[1], p[2], 1.0)));
                        let ix = &idx[first_index as usize..((first_index + index_count) as usize).min(idx.len())];
                        (ix.chunks_exact(3).map(|t| tri_area(&[verts[t[0] as usize], verts[t[1] as usize], verts[t[2] as usize]], sz)).sum::<f64>(), ix.len() as u64 / 3)
                    }
                    None => (0.0, 0),
                },
                GeomRef::Dynamic { first_index, index_count } => {
                    let ix = &packet.indices[first_index as usize..(first_index + index_count) as usize];
                    let v = |i: u32| {
                        let p = packet.vertices[i as usize].pos;
                        m * Vec4::new(p[0], p[1], p[2], 1.0)
                    };
                    (ix.chunks_exact(3).map(|t| tri_area(&[v(t[0]), v(t[1]), v(t[2])], sz)).sum::<f64>(), ix.len() as u64 / 3)
                }
                GeomRef::DynamicLines { vertex_count, .. } => (0.0, u64::from(vertex_count / 2)),
            };
            let layers = d.layer.iter().filter(|l| l[0] & 1 != 0).count();
            // Low input alpha is a diagnostic only. Vertex and Fresnel multipliers can raise it.
            let dead = d.color[3] >= 0.0 && d.color[3] < 0.0039;
            if dead {
                s.dead += area;
            }
            let e = s.acc.entry(packet.probe[i].clone()).or_default();
            e.area += area;
            e.tris += tris;
            e.draws += 1;
            if !places.insert((packet.probe[i].as_str(), [(d.world[12] * 4.0) as i32, (d.world[13] * 4.0) as i32, (d.world[14] * 4.0) as i32])) {
                e.dups += 1;
            }
            if area >= e.best.0 {
                let info = format!(
                    "{:?} z{}{} {}L{}{}{}{}{} a{:.4} cull{:?}",
                    key.blend,
                    u8::from(key.depth_test),
                    u8::from(key.depth_write),
                    layers,
                    if d.td[0] != 0.0 { " TD" } else { "" },
                    if d.params[0] > 0.0 { " soft" } else { "" },
                    if d.params[2] > 0.0 { " fres" } else { "" },
                    if key.decal { " decal" } else { "" },
                    if dead { " low_alpha" } else { "" },
                    d.color[3],
                    key.cull,
                );
                e.best = (area, info);
            }
            s.total += area;
        }
        let (early, late) = packet.cmds.split_at(packet.layers_before_0 as usize);
        s.batches += (crate::frame::batches(early, true).count() + crate::frame::batches(late, true).count()) as u64;
        s.draws += packet.cmds.len() as u64;
        s.frames += 1;
        if s.last.elapsed().as_secs_f32() >= 1.0 {
            let n = f64::from(s.frames.max(1));
            let screen = f64::from(sz.0) * f64::from(sz.1);
            let mut rows: Vec<(&String, &Acc)> = s.acc.iter().collect();
            rows.sort_by(|a, b| b.1.area.total_cmp(&a.1.area));
            let top: Vec<String> = rows
                .iter()
                .take(8)
                .map(|(k, a)| format!("{k} [{}] area={:.3} tris={} draws={} same_place={}", a.best.1, a.area / n / screen, a.tris as f64 / n, f64::from(a.draws) / n, f64::from(a.dups) / n))
                .collect();
            bevy::log::info!(
                "XIVSIM_VFX_PROBE t={:.1} frames={} draws={:.0} batches={:.0} area={:.2} low_alpha={:.2} screens | {}",
                s.t0.elapsed().as_secs_f32(),
                s.frames,
                s.draws as f64 / n,
                s.batches as f64 / n,
                s.total / n / screen,
                s.dead / n / screen,
                top.join(" ; ")
            );
            s.acc.clear();
            s.frames = 0;
            s.total = 0.0;
            s.dead = 0.0;
            s.draws = 0;
            s.batches = 0;
            s.last = Instant::now();
        }
    });
}
