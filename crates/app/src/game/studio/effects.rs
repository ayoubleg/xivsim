//! Effects placed directly in the creator layouts and inside their shared groups.
use super::LocalFiles;
use crate::game::arena::anim::{preview_vfx_targets, VfxKey};
use bevy::{
    log::{info, warn},
    tasks::BoxedFuture,
};
use std::collections::{BTreeMap, BTreeSet};
use xivsim_render::bg::{cpu::MAX_SGB_DEPTH, GameFiles};
use xivsim_render::frame::VfxWorld;
use xivsim_render::model::load::{read_many, FileReader, READ_AHEAD};
use xivsim_xivformats::avfx::AvfxFile;
use xivsim_xivformats::layer::{mat_mul, InstanceKind, Layer, Mat4, IDENTITY};
use xivsim_xivformats::lgb::LgbFile;
use xivsim_xivformats::sgb::{disabled_instances, SgbFile};
use xivsim_xivformats::tex::TexFile;
use xivsim_xvfx::instance::SpawnParams;
use xivsim_xvfx::math::Xform;
use xivsim_xvfx::FPS;

impl FileReader for LocalFiles {
    fn read(&self, path: &str) -> BoxedFuture<'static, Result<Vec<u8>, String>> {
        GameFiles::read(self, path)
    }
}

fn game_path(path: &str) -> String {
    path.to_ascii_lowercase().replace('\\', "/")
}

struct EffectPlacement {
    path: String,
    matrix: Mat4,
    auto_play: bool,
    cue: Option<VfxKey>,
}

struct GroupPlacement {
    matrix: Mat4,
    ancestors: Vec<String>,
    layer: String,
    instances: Vec<u32>,
}

pub(super) struct Loaded {
    pub world: VfxWorld,
    pub timeline: TimelineEffects,
}

struct TimelineEffect {
    definition: usize,
    host: Xform,
    playing: Option<u64>,
}

#[derive(Default)]
pub(super) struct TimelineEffects(BTreeMap<VfxKey, TimelineEffect>);

impl TimelineEffects {
    pub(super) fn restart(&mut self, world: &mut VfxWorld, starts: BTreeMap<VfxKey, f64>, now: f64) {
        for (key, at) in starts {
            let Some(effect) = self.0.get_mut(&key) else { continue };
            if let Some(old) = effect.playing.take() {
                world.rt.effects.retain(|e| e.id != old);
                world.playing.remove(&old);
            }
            let id = world.spawn(effect.definition, SpawnParams { host: effect.host, ..Default::default() });
            let mut age = (now - at).max(0.0);
            loop {
                let delta = age.min(1.0 / FPS);
                world.rt.step_only(id, delta);
                if world.rt.effect(id).is_none() {
                    world.playing.remove(&id);
                    break;
                }
                age -= delta;
                if age <= 0.0 {
                    effect.playing = Some(id);
                    break;
                }
            }
        }
    }
}

#[derive(Default)]
struct Placements {
    effects: Vec<EffectPlacement>,
    groups: BTreeMap<String, Vec<GroupPlacement>>,
}

impl Placements {
    fn collect(&mut self, layer: &Layer, parent: &GroupPlacement, cues: &BTreeSet<u32>) {
        let hidden = disabled_instances(layer);
        for instance in &layer.instances {
            let id = instance.instance_id;
            let enabled = !hidden.contains(&id);
            match &instance.kind {
                InstanceKind::Vfx(vfx) if !vfx.asset_path.is_empty() => {
                    let auto_play = enabled && vfx.is_auto_play != 0;
                    let cue = cues.contains(&id).then(|| (parent.layer.clone(), parent.instances.clone(), id));
                    if auto_play || cue.is_some() {
                        self.effects.push(EffectPlacement {
                            path: game_path(&vfx.asset_path),
                            matrix: mat_mul(&parent.matrix, &instance.transform.matrix()),
                            auto_play,
                            cue,
                        });
                    }
                }
                InstanceKind::SharedGroup(group)
                    if enabled && parent.ancestors.len() < MAX_SGB_DEPTH && !group.asset_path.is_empty() =>
                {
                    let path = game_path(&group.asset_path);
                    if parent.ancestors.contains(&path) {
                        continue;
                    }
                    let mut ancestors = parent.ancestors.clone();
                    ancestors.push(path.clone());
                    let mut instances = parent.instances.clone();
                    instances.push(id);
                    self.groups.entry(path).or_default().push(GroupPlacement {
                        matrix: mat_mul(&parent.matrix, &instance.transform.matrix()),
                        ancestors,
                        layer: parent.layer.clone(),
                        instances,
                    });
                }
                _ => {}
            }
        }
    }

    async fn expand_groups(&mut self, files: &LocalFiles) {
        let mut cache = BTreeMap::new();
        while !self.groups.is_empty() {
            let groups = std::mem::take(&mut self.groups);
            let missing: Vec<_> = groups
                .keys()
                .filter(|path| !cache.contains_key(*path))
                .cloned()
                .collect();
            for paths in missing.chunks(READ_AHEAD) {
                for (path, data) in paths.iter().zip(read_many(files, paths).await) {
                    let file = available(path, data, SgbFile::parse).map(|file| {
                        let cues = preview_vfx_targets(&file.clips());
                        (file, cues)
                    });
                    cache.insert(path.clone(), file);
                }
            }
            for (path, placements) in groups {
                let Some(Some((file, cues))) = cache.get(&path) else {
                    continue;
                };
                for placement in placements {
                    for layer in file.layers() {
                        self.collect(layer, &placement, cues);
                    }
                }
            }
        }
    }
}

/// A missing effect dependency omits that resource while the rest of the room loads.
fn available<T, E: std::fmt::Display>(
    path: &str,
    data: Result<Vec<u8>, String>,
    parse: impl FnOnce(&[u8]) -> Result<T, E>,
) -> Option<T> {
    match data.and_then(|data| parse(&data).map_err(|error| error.to_string())) {
        Ok(file) => Some(file),
        Err(error) => {
            warn!("XIVSIM_CREATOR VFX {path}: {error}");
            None
        }
    }
}

pub(super) async fn load(files: &LocalFiles, base: &str, bg: &LgbFile) -> Loaded {
    let path = format!("{base}/level/vfx.lgb");
    let vfx = available(&path, GameFiles::read(files, &path).await, LgbFile::parse);
    let mut placements = Placements::default();
    for layout in vfx.iter().chain(std::iter::once(bg)) {
        for layer in &layout.layers {
            let root = GroupPlacement {
                matrix: IDENTITY,
                ancestors: Vec::new(),
                layer: layer.name.clone(),
                instances: Vec::new(),
            };
            placements.collect(layer, &root, &BTreeSet::new());
        }
    }
    placements.expand_groups(files).await;

    let mut world = VfxWorld::new();
    let mut loaded = BTreeMap::new();
    let mut textures = BTreeSet::new();
    let paths: Vec<_> = placements
        .effects
        .iter()
        .map(|effect| effect.path.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    files.progress.begin(xivsim_render::progress::LoadStep::Effects, paths.len());
    for paths in paths.chunks(READ_AHEAD) {
        for (path, data) in paths.iter().zip(read_many(files, paths).await) {
            let Some(mut file) = available(path, data, AvfxFile::parse) else {
                files.progress.advance();
                continue;
            };
            for texture in &mut file.textures {
                *texture = game_path(texture);
            }
            let pending: Vec<_> = file
                .textures
                .iter()
                .filter(|name| !name.is_empty() && textures.insert((*name).clone()))
                .cloned()
                .collect();
            let images = read_many(files, &pending).await;
            let images = pending
                .into_iter()
                .zip(images)
                .map(|(name, data)| {
                    let image = available(&name, data, TexFile::parse);
                    (name, image)
                })
                .collect();
            let index = world.add(path, file, images);
            files.progress.advance();
            loaded.insert(path.as_str(), index);
            info!(
                "XIVSIM_CREATOR VFX {path}: {} particles, {} models",
                world.effects[index].def.particles.len(),
                world.effects[index].def.file.models.len()
            );
        }
    }

    let mut timeline = TimelineEffects::default();
    for placement in placements.effects {
        let Some(&index) = loaded.get(placement.path.as_str()) else {
            continue;
        };
        // Layout models use the creator's world coordinates. Unlike a
        // character mount, their local X already points east. Apply only
        // the scene Z conversion (see the column of stars in z1c1).
        let mut host = crate::game::fx::level::local_host(&placement.matrix);
        let b = &host.basis;
        host.basis = xivsim_xvfx::math::Basis::from_columns(b.column(0).scale(-1.0), b.column(1), b.column(2));
        let playing = placement.auto_play.then(|| {
            world.spawn(index, SpawnParams {
                host,
                // A scheduled placement restarts from its layout timeline.
                looping: placement.cue.is_none(),
                ..Default::default()
            })
        });
        if let Some(key) = placement.cue {
            timeline.0.insert(key, TimelineEffect { definition: index, host, playing });
        }
    }
    for (path, reason) in &world.texture_errors {
        warn!("XIVSIM_CREATOR VFX {path}: {reason}");
    }
    info!(
        "XIVSIM_CREATOR VFX {} effects, {} unique textures in {base}",
        world.live(),
        textures.len()
    );
    Loaded { world, timeline }
}
