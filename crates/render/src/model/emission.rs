//! Weapon material timelines. R32 14020da80 copies bone 1..10's translations
//! into the ten material channels, with w = 1. 14043dac0 squares the RGB
//! components *after* animation blending. See docs/tech/npc-re/gear-projection.md.

use std::{collections::BTreeMap, sync::Arc};

use bevy::{asset::RenderAssetUsages, prelude::*, render::storage::ShaderBuffer};
use super::material::NEUTRAL_EMISSION;
use xivsim_xivformats::{havok::Animation, mtrl::MtrlFile, pap::PapFile};

use super::{load::FileReader, XivMaterial};

const CHANNELS: usize = 10;
type Colours = [Vec3; CHANNELS];

/// Decode once on the model loader, never in the per-frame material system.
#[derive(Debug)]
struct Clip {
    duration: f32,
    frames: Vec<Colours>,
}

impl Clip {
    fn read(pap: &PapFile, name: &str) -> Result<Option<Self>, String> {
        let Some(anim) = pap.animation(name) else { return Ok(None) };
        let binding = pap.binding(anim);
        let Animation::SplineCompressed(a) = &binding.animation else {
            return Err(format!("{name}: unsupported animation format"));
        };
        // A material file can also come from a peer. Bound the work and the
        // allocation before trusting the spline header. Idle clips use 1–15 tracks.
        if !(1..=4096).contains(&a.num_frames) || a.number_of_transform_tracks > 64
            || !a.duration.is_finite() || a.duration < 0.0 || binding.additive
        {
            return Err(format!("{name}: invalid or unsupported material clip"));
        }
        let count = a.num_frames as usize;
        let mut frames = Vec::with_capacity(count);
        for i in 0..count {
            let time = a.duration * (i as f32 / (count - 1).max(1) as f32);
            let samples = a.sample(time).map_err(|e| format!("{name}: {e}"))?;
            let mut frame = [Vec3::ONE; CHANNELS];
            for (track, sample) in samples.iter().enumerate() {
                let bone = if binding.track_to_bone.is_empty() {
                    track as i32
                } else {
                    binding.track_to_bone.get(track).copied().unwrap_or(-1)
                };
                if (1..=CHANNELS as i32).contains(&bone) {
                    let c = Vec3::from(sample.translation);
                    if !(c * c).is_finite() { return Err(format!("{name}: invalid emission")); }
                    frame[bone as usize - 1] = c;
                }
            }
            frames.push(frame);
        }
        Ok(Some(Self { duration: a.duration, frames }))
    }

    fn colour(&self, channel: usize, time: f64) -> Vec3 {
        let phase = if self.duration > 0.0 {
            time.rem_euclid(f64::from(self.duration)) / f64::from(self.duration)
        } else { 0.0 };
        let f = phase as f32 * (self.frames.len() - 1) as f32;
        let i = f as usize;
        let j = (i + 1).min(self.frames.len() - 1);
        let c = self.frames[i][channel].lerp(self.frames[j][channel], f.fract());
        c * c
    }
}

#[derive(Debug)]
struct Motion {
    battle: Option<Clip>,
    normal: Option<Clip>,
}

impl Motion {
    fn read(data: &[u8]) -> Result<Self, String> {
        let p = PapFile::parse(data).map_err(|e| e.to_string())?;
        let battle = Clip::read(&p, "csbw_id0")?;
        let normal = Clip::read(&p, "csnw_id0")?;
        if battle.is_none() && normal.is_none() { return Err("no idle clip".into()) }
        Ok(Self { battle, normal })
    }
}

#[derive(Clone, Debug)]
pub(super) struct Track(Arc<Motion>, usize);

impl Track {
    fn colour(&self, battle: bool, time: f64) -> Vec3 {
        let clip = if battle { &self.0.battle } else { &self.0.normal };
        clip.as_ref().map_or(Vec3::ONE, |clip| clip.colour(self.1, time))
    }
}

/// R32 140301300: +0xe8 points to the additional data, +0xfd gives its size.
/// 14043dac0 combines bits 0..1 and 12..13. Higher channels have no sample.
fn channel(flags: u32) -> usize {
    ((flags & 3) | ((flags >> 10) & 12)) as usize
}

pub(super) async fn load(
    reader: &dyn FileReader,
    sources: &[(String, Vec<String>)],
    mtrls: &BTreeMap<String, (String, MtrlFile)>,
    notes: &mut Vec<String>,
) -> BTreeMap<String, Track> {
    let mut tracks = BTreeMap::new();
    if sources.is_empty() { return tracks }
    let paths: Vec<_> = sources.iter().map(|(p, _)| format!("game/{p}")).collect();
    for ((path, materials), bytes) in sources.iter().zip(super::load::read_many(reader, &paths).await) {
        let motion = match bytes.and_then(|data| Motion::read(&data)) {
            Ok(motion) => Arc::new(motion),
            Err(e) => {
                notes.push(format!("{path}: {e}; static material"));
                continue;
            }
        };
        for file in materials {
            let name = file.rsplit('/').next().unwrap_or(file);
            let Some((_, mat)) = mtrls.get(name) else { continue };
            let index = channel(mat.table_flags());
            if index < CHANNELS {
                tracks.insert(name.to_string(), Track(motion.clone(), index));
            }
        }
    }
    tracks
}

#[derive(Debug)]
struct Binding {
    track: Track,
    material: Handle<XivMaterial>,
    parts: Vec<Entity>,
    current: Vec4,
}

/// Only instances with an active material animation receive this component.
/// All submeshes sharing a material use a single instance-local copy.
#[derive(Component, Default, Debug)]
pub struct EmissionPlayer {
    bindings: Vec<Binding>,
    battle: bool,
    time: f64,
}

impl EmissionPlayer {
    pub(super) fn bind(&mut self, mesh: Entity, source: &Handle<XivMaterial>, track: &Track) {
        if let Some(b) = self.bindings.iter_mut().find(|b| b.material == *source) {
            b.parts.push(mesh);
        } else {
            self.bindings.push(Binding {
                track: track.clone(), material: source.clone(), parts: vec![mesh], current: Vec4::ONE,
            });
        }
    }

    pub(super) fn active(&self) -> bool { !self.bindings.is_empty() }

    /// The clock is the same replayable phase time as the held skeleton.
    pub fn set_time(&mut self, battle: bool, time: f64) {
        self.battle = battle;
        self.time = time;
    }
}

pub(super) fn update(
    mut players: Query<&mut EmissionPlayer>,
    mut meshes: Query<&mut MeshMaterial3d<XivMaterial>>,
    mut materials: ResMut<Assets<XivMaterial>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
) {
    let buffer = |tint: Vec4| ShaderBuffer::new(vec![tint], RenderAssetUsages::default());
    if !buffers.contains(&NEUTRAL_EMISSION) {
        buffers.insert(NEUTRAL_EMISSION.id(), buffer(Vec4::ONE)).expect("fixed neutral emission id");
    }
    for mut player in &mut players {
        let (battle, time) = (player.battle, player.time);
        for b in &mut player.bindings {
            let tint = b.track.colour(battle, time).extend(1.0);
            if tint == b.current { continue }
            let Some(mat) = materials.get(&b.material) else { continue };
            if mat.emission_tint == NEUTRAL_EMISSION {
                // Isolate this actor once. The meshes share the copy for the
                // rest of its life, including a return to the neutral colour.
                let mut local = mat.clone();
                local.emission_tint = buffers.add(buffer(tint));
                b.material = materials.add(local);
                for e in b.parts.drain(..) {
                    if let Ok(mut mesh) = meshes.get_mut(e) { mesh.0 = b.material.clone(); }
                }
            } else if let Some(mut slot) = buffers.get_mut(&mat.emission_tint) {
                *slot = buffer(tint);
            } else {
                continue;
            }
            b.current = tint;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_channels_skip_table_and_dye_bits() {
        assert_eq!(channel(0x053c), 0);
        assert_eq!(channel(0x8535), 1);
        assert_eq!(channel(0x2535), 9);
        assert_eq!(channel(0x3537), 15);
    }

    #[test]
    fn clip_loops_at_replay_time_and_squares_after_sampling() {
        let mut dark = [Vec3::ONE; CHANNELS];
        dark[1] = Vec3::new(0.0, 0.5, 1.0);
        let clip = Clip { duration: 4.0, frames: vec![[Vec3::ONE; CHANNELS], dark, [Vec3::ONE; CHANNELS]] };
        let track = Track(Arc::new(Motion { battle: Some(clip), normal: None }), 1);
        assert_eq!(track.colour(true, 1.0), Vec3::new(0.25, 0.5625, 1.0));
        assert_eq!(track.colour(true, 2.0), Vec3::new(0.0, 0.25, 1.0));
        assert_eq!(track.colour(true, 5.0), track.colour(true, 1.0));
        assert_eq!(track.colour(false, 2.0), Vec3::ONE);
    }

    #[test]
    fn submeshes_share_one_local_tint_without_changing_a_second_actor() {
        use super::super::material::{AlphaKind, MODEL_LIGHTS, XivMaterialUniform};
        use bevy::ecs::system::RunSystemOnce;
        let mut world = World::new();
        let mut mats = Assets::<XivMaterial>::default();
        let shared = mats.add(XivMaterial {
            params: XivMaterialUniform::default(), lights: MODEL_LIGHTS, level_lights: super::super::material::LEVEL_LIGHTS, emission_tint: NEUTRAL_EMISSION,
            local_lights: false,
            diffuse: None, normal: None, mask: None, index: None, decal: None, decal2: None,
            decal3: None, env: None, tile_orb: None, tile_norm: None, sphere: None,
            cull_back: true, alpha: AlphaKind::Opaque,
        });
        world.insert_resource(mats);
        world.insert_resource(Assets::<ShaderBuffer>::default());
        let normal = Clip { duration: 0.0, frames: vec![[Vec3::splat(0.5); CHANNELS]] };
        let track = Track(Arc::new(Motion { battle: None, normal: Some(normal) }), 0);
        let mut player = EmissionPlayer::default();
        let [a, b, other] = std::array::from_fn(|_| world.spawn(MeshMaterial3d(shared.clone())).id());
        player.bind(a, &shared, &track);
        player.bind(b, &shared, &track);
        let root = world.spawn(player).id();
        world.run_system_once(update).unwrap();
        let id = |w: &World, e| w.get::<MeshMaterial3d<XivMaterial>>(e).unwrap().0.id();
        let local = id(&world, a);
        assert_eq!(local, id(&world, b));
        assert_ne!(local, shared.id());
        assert_eq!(id(&world, other), shared.id());
        let handle = |w: &World, id| w.resource::<Assets<XivMaterial>>().get(id).unwrap().emission_tint.clone();
        let tint = |w: &World, id| {
            let buffer = w.resource::<Assets<ShaderBuffer>>().get(&handle(w, id)).unwrap();
            let bevy::render::storage::ShaderBufferData::Initialized { data, buffer_size } = &buffer.data else { panic!("no tint") };
            assert_eq!(*buffer_size, 16);
            bytemuck::pod_read_unaligned::<Vec4>(data)
        };
        let local_buffer = handle(&world, local);
        assert_ne!(local_buffer, NEUTRAL_EMISSION);
        assert_eq!(tint(&world, local), Vec4::new(0.25, 0.25, 0.25, 1.0));
        assert_eq!(tint(&world, shared.id()), Vec4::ONE);
        world.get_mut::<EmissionPlayer>(root).unwrap().set_time(true, 4.0);
        world.run_system_once(update).unwrap();
        assert_eq!(id(&world, a), local);
        assert_eq!(tint(&world, local), Vec4::ONE);
        assert_eq!(handle(&world, local), local_buffer);
        assert_eq!(world.resource::<Assets<ShaderBuffer>>().len(), 2);
        assert_eq!(world.resource::<Assets<XivMaterial>>().len(), 2);
    }
}
