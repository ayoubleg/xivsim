//! A weather change can expose a whole platform at once. Bevy specializes a
//! material on the first *visible* mesh with its vertex layout. Submit one
//! degenerate triangle during scene preparation, so even the first frame of a
//! switch has both a depth and a colour pass. No pixels or shadows are drawn.

use super::{BgAssets, BgDraw, CpuArena};
use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::mesh::{Indices, VertexFormat};
use bevy::prelude::*;
use std::collections::BTreeSet;

#[derive(Component)]
pub(super) struct Warmup(u8);

pub(super) fn retire(mut commands: Commands, mut probes: Query<(Entity, &mut Warmup)>) {
    for (entity, mut frames) in &mut probes {
        frames.0 -= 1;
        if frames.0 == 0 {
            commands.entity(entity).try_despawn();
        }
    }
}

fn triangle(mesh: &Mesh) -> Option<Mesh> {
    let mut tiny = Mesh::new(mesh.primitive_topology(), RenderAssetUsages::RENDER_WORLD);
    for (attribute, _) in mesh.attributes() {
        match attribute.format {
            VertexFormat::Float32 => tiny.insert_attribute(*attribute, vec![0.0_f32]),
            VertexFormat::Float32x2 => tiny.insert_attribute(*attribute, vec![[0.0_f32; 2]]),
            VertexFormat::Float32x3 => tiny.insert_attribute(*attribute, vec![[0.0_f32; 3]]),
            VertexFormat::Float32x4 => tiny.insert_attribute(*attribute, vec![[0.0_f32; 4]]),
            _ => return None,
        }
    }
    tiny.insert_indices(Indices::U16(vec![0; 3]));
    Some(tiny)
}

/// Submit only models hidden by the opening weather. Children of the level
/// root are automatically removed if the player leaves during preparation.
pub fn warm_hidden(
    commands: &mut Commands,
    root: Entity,
    tree: &CpuArena,
    assets: &BgAssets,
    meshes: &mut Assets<Mesh>,
) {
    let mut seen = BTreeSet::new();
    for (i, node) in tree.nodes.iter().enumerate() {
        if !tree.switches.hidden(i) {
            continue;
        }
        let Some(parts) = node.model.as_ref().and_then(|path| assets.models.get(path)) else { continue };
        for (mesh, material) in parts {
            if !seen.insert(mesh.id()) {
                continue;
            }
            let Some(probe) = meshes.get(mesh).and_then(triangle) else { continue };
            // Keep the probe through extraction, mesh and texture uploads and
            // material preparation. Once queued, compilation is independent.
            let mut e = commands.spawn((ChildOf(root), NoFrustumCulling, Mesh3d(meshes.add(probe)), Warmup(32)));
            match material {
                BgDraw::Bg(m) => e.insert(MeshMaterial3d(m.clone())),
                BgDraw::Shaft(m) => e.insert(MeshMaterial3d(m.clone())),
                BgDraw::Vfog(m) => e.insert(MeshMaterial3d(m.clone())),
                BgDraw::Water(m) => e.insert(MeshMaterial3d(m.clone())),
                BgDraw::River(m) => e.insert(MeshMaterial3d(m.clone())),
            };
        }
    }
}
