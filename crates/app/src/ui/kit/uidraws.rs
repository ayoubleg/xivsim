//! Diagnostic of the interface's draw calls (docs/tech/web.md "Dessins de l'interface"). Off unless the environment
//! variable `XIVSIM_UI_DRAWS` is set (native only: the browser build reads the same numbers from its WebGPU calls).
//!
//! `XIVSIM_UI_DRAWS=<frames>` prints one summary line per `<frames>` frames: the draws of the UI pass (batches of
//! `TransparentUi` items with a non empty range), the pipeline changes between them, and the cause of each batch break
//! (a node of another kind, another texture). `XIVSIM_UI_DRAWS=dump` also prints every draw once, with the HUD element it
//! belongs to, which makes the causes readable.

use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use bevy::render::render_phase::ViewSortedRenderPhases;
use bevy::render::sync_world::MainEntity;
use bevy::render::{Render, RenderApp, RenderSystems};
use bevy::ui_render::{ExtractedUiItem, ExtractedUiNodes, TransparentUi};

/// What the render world saw of one draw.
#[derive(Clone, Debug)]
struct Draw {
    /// main-world entity of the first item of the batch
    entity: Entity,
    /// 0 standard node (rectangle, border, image), 1 text glyphs, 2 another pipeline (material, shadow, gradient, slice)
    kind: u8,
    /// texture of the batch (`Debug` of the asset id), standard items only
    image: String,
    pipeline: u32,
    /// items merged into this draw
    items: u32,
}

#[derive(Resource, Clone, Default)]
struct DrawLog(Arc<Mutex<Vec<Draw>>>);

pub struct UiDrawsPlugin;

impl Plugin for UiDrawsPlugin {
    fn build(&self, app: &mut App) {
        let Ok(mode) = std::env::var("XIVSIM_UI_DRAWS") else { return };
        let log = DrawLog::default();
        app.insert_resource(log.clone()).insert_resource(Mode { every: mode.parse().unwrap_or(300), dump: mode == "dump" });
        app.add_systems(PostUpdate, report.after(bevy::ui::UiSystems::PostLayout));
        app.sub_app_mut(RenderApp).insert_resource(log).add_systems(Render, record.in_set(RenderSystems::Render));
    }
}

#[derive(Resource)]
struct Mode {
    every: u32,
    dump: bool,
}

fn record(phases: Res<ViewSortedRenderPhases<TransparentUi>>, nodes: Res<ExtractedUiNodes>, log: Res<DrawLog>) {
    let mut out = Vec::new();
    for phase in phases.values() {
        let mut i = 0;
        while i < phase.items.len() {
            let item = &phase.items[i];
            let n = item.batch_range.len();
            if n == 0 {
                i += 1;
                continue;
            }
            let main: MainEntity = item.entity.1;
            let std = nodes.uinodes.get(&main).and_then(|(_, subs)| subs.get(&item.entity.0));
            let (kind, image) = match std {
                Some(node) => (if matches!(node.item, ExtractedUiItem::Glyphs { .. }) { 1 } else { 0 }, format!("{:?}", node.image)),
                None => (2, String::new()),
            };
            out.push(Draw { entity: main.id(), kind, image, pipeline: item.pipeline.id() as u32, items: n as u32 });
            i += n;
        }
    }
    *log.0.lock().unwrap() = out;
}

fn root_of(mut e: Entity, parents: &Query<&ChildOf>) -> (Entity, usize) {
    let mut depth = 0;
    while let Ok(p) = parents.get(e) {
        e = p.parent();
        depth += 1;
    }
    (e, depth)
}

#[allow(clippy::too_many_arguments)]
fn report(
    log: Res<DrawLog>,
    mode: Res<Mode>,
    mut frame: Local<u32>,
    mut dumped: Local<bool>,
    parents: Query<&ChildOf>,
    labels: Query<(Option<&crate::ui::fight::hudlayout::Elem>, Option<&GlobalZIndex>)>,
    texts: Query<&Text>,
    sizes: Query<&ComputedNode>,
) {
    *frame += 1;
    if *frame % mode.every.max(1) != 0 {
        return;
    }
    let draws = log.0.lock().unwrap().clone();
    if draws.is_empty() {
        return;
    }
    let label = |e: Entity| -> String {
        let (root, _) = root_of(e, &parents);
        match labels.get(root) {
            Ok((Some(el), z)) => format!("elem:{}/z{}", el.id, z.map_or(0, |z| z.0)),
            Ok((_, z)) => format!("root{}/z{}", root.index(), z.map_or(0, |z| z.0)),
            Err(_) => "?".into(),
        }
    };
    let mut changes = 0;
    let mut cause = std::collections::BTreeMap::<String, u32>::new();
    let mut per_root = std::collections::BTreeMap::<String, u32>::new();
    for (i, d) in draws.iter().enumerate() {
        if i > 0 && draws[i - 1].pipeline != d.pipeline {
            changes += 1;
        }
        let why = match (i.checked_sub(1).map(|j| &draws[j]), d.kind) {
            (None, _) => "first".to_string(),
            (Some(_), 2) => "other pipeline".to_string(),
            (Some(p), _) if p.kind == 2 => "std after other".to_string(),
            (Some(p), k) => format!("std texture change ({} -> {})", if p.kind == 1 { "glyph" } else { "image" }, if k == 1 { "glyph" } else { "image" }),
        };
        *cause.entry(why).or_default() += 1;
        *per_root.entry(label(d.entity)).or_default() += 1;
    }
    let items: u32 = draws.iter().map(|d| d.items).sum();
    println!("XIVSIM_UI_DRAWS draws={} pipeline_changes={} items={} causes={:?} per_root={:?}", draws.len(), changes, items, cause, per_root);
    if mode.dump && !*dumped {
        *dumped = true;
        for (i, d) in draws.iter().enumerate() {
            let text = texts.get(d.entity).map(|t| t.0.chars().take(24).collect::<String>()).unwrap_or_default();
            let size = sizes.get(d.entity).map(|c| format!("{:.0}x{:.0}", c.size.x, c.size.y)).unwrap_or_default();
            println!("XIVSIM_UI_DRAW {i:3} kind={} items={:3} pipe={} img={} {} {size} {text:?}", d.kind, d.items, d.pipeline, d.image, label(d.entity));
        }
    }
}
