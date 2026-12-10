//! Draw-call batching of the interface (docs/tech/web.md "Dessins de l'interface").
//!
//! Bevy UI draws its items (rectangles, borders, text runs, images, plates, shadows, gradients) in the order of the node
//! tree, and merges two neighbours into one draw only when they share a pipeline and a texture. A HUD is made of small
//! panels each holding a plate, some text in a few font sizes, a bar, an icon: the neighbours alternate between pipelines
//! and textures all the time, so the pass issues one draw and one pipeline change per item (204 draws and 119 changes on
//! TEA P1 with the Strike theme, which cost the CPU-bound browser build).
//!
//! The picture only depends on the order of the items that overlap each other; two items that touch no common pixel can
//! be drawn in either order. This system reorders the sorted phase of the UI pass so that items of the same kind follow
//! each other whenever that does not move an item across another one it overlaps. The picture is therefore exactly the
//! same (bounds are conservative: the box of the item, grown by a pixel, never smaller than what it paints); only the
//! number of batches changes. It works on the render-world copies of what the interface draws, so every screen and every
//! theme gets it without any change of the HUD code.
//!
//! The order is a greedy topological order of the "must stay behind" graph: after an item, take the first (in tree order)
//! ready item that the current batch accepts, otherwise the first ready item. Off with `XIVSIM_UI_REORDER=0` (native) or
//! `?uireorder=0` in the page address (web), to compare.

use bevy::asset::AssetId;
use bevy::math::{Affine2, FloatOrd, Vec2};
use bevy::prelude::*;
use bevy::render::render_phase::{SortedPhaseItem, ViewSortedRenderPhases};
use bevy::render::sync_world::{MainEntity, MainEntityHashMap};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};
use bevy::ui::{BackgroundGradient, BorderGradient, ComputedNode, UiGlobalTransform};
use bevy::ui_render::box_shadow::ExtractedBoxShadows;
use bevy::ui_render::ui_texture_slice_pipeline::ExtractedUiTextureSlices;
use bevy::ui_render::{ExtractedUiItem, ExtractedUiMaterialNodes, ExtractedUiNodes, TransparentUi};

use super::plate::PlateMaterial;

pub struct UiBatchPlugin;

/// Is the reordering on? (`XIVSIM_UI_REORDER=0` native, `?uireorder=0` in the page address on the web turn it off)
fn enabled() -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::env::var("XIVSIM_UI_REORDER").map_or(true, |v| v != "0")
    }
    #[cfg(target_arch = "wasm32")]
    {
        let search = web_sys::window().and_then(|w| w.location().search().ok()).unwrap_or_default();
        !search.split(['?', '&']).any(|p| p == "uireorder=0")
    }
}

impl Plugin for UiBatchPlugin {
    fn build(&self, app: &mut App) {
        if !enabled() {
            return;
        }
        let Some(render) = app.get_sub_app_mut(RenderApp) else { return };
        render
            .init_resource::<GradientBounds>()
            .add_systems(ExtractSchedule, extract_gradient_bounds)
            .add_systems(
                Render,
                reorder.in_set(RenderSystems::PhaseSort).after(bevy::render::render_phase::sort_phase_system::<TransparentUi>),
            );
    }
}

/// Where the gradients are drawn: `bevy_ui_render` keeps its gradient list private, so the nodes carrying one are
/// measured here (their box, in the same physical pixels and transform as the item).
#[derive(Resource, Default)]
struct GradientBounds(MainEntityHashMap<(Affine2, Vec2)>);

fn extract_gradient_bounds(
    mut out: ResMut<GradientBounds>,
    nodes: Extract<Query<(Entity, &ComputedNode, &UiGlobalTransform), Or<(With<BackgroundGradient>, With<BorderGradient>)>>>,
) {
    out.0.clear();
    for (e, node, tr) in &nodes {
        out.0.insert(MainEntity::from(e), (**tr, node.size()));
    }
}

/// What decides whether two neighbours become one draw.
#[derive(Clone, Copy, PartialEq)]
enum Class {
    /// rectangles, borders, glyph runs (`UiPipeline`, one bind group per texture)
    Std,
    /// nine-slice images (their own pipeline, one bind group per texture)
    Slice,
    /// plates: one draw per run of the same material
    Plate,
    /// box shadows, gradients, unknown: one draw each, nothing to merge but the pipeline switch
    Other(u8),
}

#[derive(Clone, Copy)]
struct Info {
    class: Class,
    image: AssetId<Image>,
    plate: Option<AssetId<PlateMaterial>>,
    min: Vec2,
    max: Vec2,
}

impl Info {
    fn overlaps(&self, o: &Info) -> bool {
        self.min.x <= o.max.x && o.min.x <= self.max.x && self.min.y <= o.max.y && o.min.y <= self.max.y
    }
}

/// The batch being built: its class, its texture (none while only untextured items were taken), its plate material.
#[derive(Clone, Copy)]
struct Batch {
    class: Class,
    image: Option<AssetId<Image>>,
    plate: Option<AssetId<PlateMaterial>>,
}

impl Batch {
    fn of(i: &Info) -> Batch {
        Batch { class: i.class, image: (i.image != AssetId::default()).then_some(i.image), plate: i.plate }
    }

    /// Would `i` join this batch without making a new draw (the rule of `prepare_uinodes` and its siblings)?
    fn accepts(&self, i: &Info) -> bool {
        if self.class != i.class {
            return false;
        }
        match i.class {
            Class::Std | Class::Slice => i.image == AssetId::default() || self.image.is_none() || self.image == Some(i.image),
            Class::Plate => self.plate == i.plate,
            Class::Other(_) => true,
        }
    }

    fn take(&mut self, i: &Info) {
        if self.image.is_none() && i.image != AssetId::default() {
            self.image = Some(i.image);
        }
    }
}

/// The box of a `size`-sized quad centred on the origin of `tr`, grown by a pixel.
fn quad(tr: &Affine2, size: Vec2) -> (Vec2, Vec2) {
    let h = size * 0.5;
    boxed(tr, Vec2::new(-h.x, -h.y), Vec2::new(h.x, h.y))
}

fn boxed(tr: &Affine2, lo: Vec2, hi: Vec2) -> (Vec2, Vec2) {
    let mut min = Vec2::splat(f32::MAX);
    let mut max = Vec2::splat(f32::MIN);
    for p in [lo, Vec2::new(hi.x, lo.y), hi, Vec2::new(lo.x, hi.y)] {
        let q = tr.transform_point2(p);
        min = min.min(q);
        max = max.max(q);
    }
    (min - 1.0, max + 1.0)
}

#[derive(Default)]
struct Scratch {
    infos: Vec<Info>,
    succ: Vec<Vec<u32>>,
    indeg: Vec<u32>,
    order: Vec<u32>,
    grid: Vec<Vec<u32>>,
    seen: Vec<u32>,
    ready: Vec<u32>,
}

#[allow(clippy::too_many_arguments)]
fn reorder(
    mut phases: ResMut<ViewSortedRenderPhases<TransparentUi>>,
    nodes: Res<ExtractedUiNodes>,
    plates: Res<ExtractedUiMaterialNodes<PlateMaterial>>,
    shadows: Res<ExtractedBoxShadows>,
    slices: Res<ExtractedUiTextureSlices>,
    grads: Res<GradientBounds>,
    mut s: Local<Scratch>,
) {
    for phase in phases.values_mut() {
        let n = phase.items.len();
        if n < 3 {
            continue;
        }
        s.infos.clear();
        for ((render, main), _) in phase.items.iter() {
            let everywhere = Info { class: Class::Other(255), image: AssetId::default(), plate: None, min: Vec2::splat(f32::MIN), max: Vec2::splat(f32::MAX) };
            let info = if let Some(n) = nodes.uinodes.get(main).and_then(|(_, subs)| subs.get(render)) {
                let (min, max) = match &n.item {
                    ExtractedUiItem::Node { rect, .. } => quad(&n.transform, rect.size()),
                    ExtractedUiItem::Glyphs { glyphs } => {
                        let mut lo = Vec2::splat(f32::MAX);
                        let mut hi = Vec2::splat(f32::MIN);
                        for g in glyphs {
                            let h = g.rect.size() * 0.5;
                            lo = lo.min(g.translation - h);
                            hi = hi.max(g.translation + h);
                        }
                        if glyphs.is_empty() { (Vec2::ZERO, Vec2::ZERO) } else { boxed(&n.transform, lo, hi) }
                    }
                };
                Info { class: Class::Std, image: n.image, plate: None, min, max }
            } else if let Some(p) = plates.uinodes.get(main).and_then(|(_, subs)| subs.get(render)) {
                let (min, max) = quad(&p.transform, p.rect.size());
                Info { class: Class::Plate, image: AssetId::default(), plate: Some(p.material), min, max }
            } else if let Some(b) = shadows.box_shadows.get(main).and_then(|(_, subs)| subs.get(render)) {
                let (min, max) = quad(&b.transform, b.bounds);
                Info { class: Class::Other(1), min, max, ..everywhere }
            } else if let Some(t) = slices.slices.get(main).and_then(|(_, subs)| subs.get(render)) {
                let (min, max) = quad(&t.transform, t.rect.size());
                Info { class: Class::Slice, image: t.image, plate: None, min, max }
            } else if let Some((tr, size)) = grads.0.get(main) {
                let (min, max) = quad(tr, *size);
                Info { class: Class::Other(2), min, max, ..everywhere }
            } else {
                everywhere
            };
            s.infos.push(info);
        }

        plan(&mut s);
        let order = &s.order;

        // new sort keys = the new ranks, then the phase's own sort
        let mut rank = vec![0u32; n];
        for (r, &i) in order.iter().enumerate() {
            rank[i as usize] = r as u32;
        }
        for (i, item) in phase.items.values_mut().enumerate() {
            item.sort_key = FloatOrd(rank[i] as f32);
        }
        TransparentUi::sort(&mut phase.items);
    }
}

/// Fills `s.order` (indices into `s.infos`) with the new drawing order.
fn plan(s: &mut Scratch) {
    {
        let n = s.infos.len();
        // what must stay behind what: j after i when i comes first in the tree order and they overlap
        let Scratch { infos, succ, indeg, order, grid, seen, ready } = s;
        if succ.len() < n {
            succ.resize_with(n, Vec::new);
        }
        for l in succ.iter_mut().take(n) {
            l.clear();
        }
        indeg.clear();
        indeg.resize(n, 0);
        // candidates through a coarse grid over the items that have a box (the "everywhere" ones meet everything)
        let wide = |i: &Info| i.min.x < -1.0e8;
        let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
        for i in infos.iter().filter(|i| !wide(i)) {
            lo = lo.min(i.min);
            hi = hi.max(i.max);
        }
        let cell = ((hi - lo).max_element() / 48.0).max(64.0);
        let dims = if lo.x <= hi.x { ((hi - lo) / cell).floor().as_ivec2() + 1 } else { bevy::math::IVec2::ONE };
        let cells = (dims.x * dims.y) as usize;
        if grid.len() < cells {
            grid.resize_with(cells, Vec::new);
        }
        for g in grid.iter_mut().take(cells) {
            g.clear();
        }
        seen.clear();
        seen.resize(n, 0);
        let range = |i: &Info| {
            let a = ((i.min - lo) / cell).floor().as_ivec2().clamp(bevy::math::IVec2::ZERO, dims - 1);
            let b = ((i.max - lo) / cell).floor().as_ivec2().clamp(bevy::math::IVec2::ZERO, dims - 1);
            (a, b)
        };
        let mut wides: Vec<u32> = Vec::new();
        for j in 0..n {
            let stamp = j as u32 + 1;
            let link = |i: usize, succ: &mut Vec<Vec<u32>>, indeg: &mut Vec<u32>, seen: &mut Vec<u32>| {
                if seen[i] != stamp {
                    seen[i] = stamp;
                    if infos[i].overlaps(&infos[j]) {
                        succ[i].push(j as u32);
                        indeg[j] += 1;
                    }
                }
            };
            if wide(&infos[j]) {
                for i in 0..j {
                    link(i, succ, indeg, seen);
                }
                wides.push(j as u32);
                continue;
            }
            for &w in &wides {
                link(w as usize, succ, indeg, seen);
            }
            let (a, b) = range(&infos[j]);
            for cy in a.y..=b.y {
                for cx in a.x..=b.x {
                    let c = (cy * dims.x + cx) as usize;
                    for k in 0..grid[c].len() {
                        link(grid[c][k] as usize, succ, indeg, seen);
                    }
                    grid[c].push(j as u32);
                }
            }
        }

        // `ready` stays sorted: the first ready item is the earliest in the tree order
        ready.clear();
        ready.extend((0..n as u32).filter(|&i| indeg[i as usize] == 0));
        order.clear();
        let mut batch: Option<Batch> = None;
        while !ready.is_empty() {
            let at = batch.and_then(|b| ready.iter().position(|&i| b.accepts(&infos[i as usize]))).unwrap_or(0);
            let pick = ready.remove(at);
            let info = &infos[pick as usize];
            match &mut batch {
                Some(b) if b.accepts(info) => b.take(info),
                _ => batch = Some(Batch::of(info)),
            }
            order.push(pick);
            for k in 0..succ[pick as usize].len() {
                let j = succ[pick as usize][k] as usize;
                indeg[j] -= 1;
                if indeg[j] == 0 {
                    let p = ready.partition_point(|&r| r < j as u32);
                    ready.insert(p, j as u32);
                }
            }
        }
        debug_assert_eq!(order.len(), n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(class: Class, x: f32, y: f32, image: Option<AssetId<Image>>) -> Info {
        Info { class, image: image.unwrap_or_default(), plate: None, min: Vec2::new(x, y), max: Vec2::new(x + 10.0, y + 10.0) }
    }

    /// Items that overlap keep their relative order, whatever the grouping does with the others.
    #[test]
    fn overlapping_items_keep_their_order() {
        let mut s = Scratch::default();
        // a plate, text on it, another plate far away, text on that one, and a gradient over the first plate
        s.infos = vec![
            item(Class::Plate, 0.0, 0.0, None),
            item(Class::Std, 1.0, 1.0, None),
            item(Class::Plate, 100.0, 0.0, None),
            item(Class::Std, 101.0, 1.0, None),
            item(Class::Other(2), 2.0, 2.0, None),
        ];
        plan(&mut s);
        let pos = |i: u32| s.order.iter().position(|&o| o == i).unwrap();
        assert_eq!(s.order.len(), 5);
        for (a, b) in [(0, 1), (1, 4), (0, 4), (2, 3)] {
            assert!(pos(a) < pos(b), "{a} must stay before {b}: {:?}", s.order);
        }
        // the two plates, free of each other, now follow each other
        assert_eq!(pos(0).abs_diff(pos(2)), 1, "{:?}", s.order);
    }

    /// Many random boxes, some "everywhere": no overlapping pair is ever swapped.
    #[test]
    fn random_boxes_never_swap_an_overlap() {
        let mut seed = 12345u32;
        let mut rnd = move || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        let mut s = Scratch::default();
        for _ in 0..20 {
            s.infos.clear();
            for k in 0..300 {
                let class = [Class::Std, Class::Plate, Class::Other(2), Class::Slice][(rnd() * 4.0) as usize % 4];
                let mut i = item(class, rnd() * 1800.0, rnd() * 900.0, None);
                i.max += Vec2::new(rnd() * 200.0, rnd() * 60.0);
                if k % 97 == 5 {
                    i.min = Vec2::splat(f32::MIN);
                    i.max = Vec2::splat(f32::MAX);
                }
                s.infos.push(i);
            }
            plan(&mut s);
            assert_eq!(s.order.len(), 300);
            let mut pos = vec![0; 300];
            for (r, &i) in s.order.iter().enumerate() {
                pos[i as usize] = r;
            }
            for j in 0..300 {
                for i in 0..j {
                    if s.infos[i].overlaps(&s.infos[j]) {
                        assert!(pos[i] < pos[j]);
                    }
                }
            }
        }
    }

    #[test]
    fn a_chain_of_overlaps_is_not_reordered() {
        let mut s = Scratch::default();
        s.infos = (0..6).map(|i| item(if i % 2 == 0 { Class::Plate } else { Class::Std }, 0.0, 0.0, None)).collect();
        plan(&mut s);
        assert_eq!(s.order, vec![0, 1, 2, 3, 4, 5]);
    }
}
