//! Game models on the fight's entities. Reads only the client's view (through the placeholders `scene` spawns) and
//! the pack: every player / NPC capsule gets the game model of its entity, parented to the same root (so it follows
//! the view's position and facing), and the capsule is hidden while the model shows. A model that cannot be loaded
//! leaves the capsule visible and is logged once (`XIVSIM_MODEL_FAIL`). Models load in tasks (native: worker threads;
//! web: HTTP), so the fight never waits for them. docs/tech/render-models.md.
//!
//! Frames: the game's model space is right-handed, Y up, forward +Z, yalms - the same handedness as Bevy and as the
//! world frame of `shapes.rs` (no mirror anywhere). The entity root is turned by `bearing_rot`, which points its -Z at
//! the facing bearing; the model is therefore turned 180 degrees about Y under the root (+Z forward -> root -Z), the
//! rule the Godot sim also uses (tea_player_model.gd:55 `model.rotation.y = PI`).

pub mod animate;
pub mod ghost;
pub mod index;
pub mod pose;
pub mod reader;
pub mod viewer;

#[allow(unused_imports)]
pub use pose::{actor_pose, ActorPose, ActorPoses};

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use xivsim_render::model::load::{self, FileReader};
use xivsim_render::model::{CpuModel, ModelAssets, ModelLighting, ModelPlugin, XivMaterial};
use xivsim_sim_core::EntityRef;

use super::scene::Placeholder;
use super::{Opts, Shown, Static};
use crate::shell::FightApp;
use index::{GameIndex, ModelKey, Spec};

/// Models read and decoded at once. A decoded model holds its textures as RGBA8 with mips (50-90 MB each for the players
/// and bosses), so the 11 models of a phase decoding together peak the wasm memory (which never shrinks) at 600+ MB
/// (docs/tech/perf.md, memory). Web only; native decodes on worker threads and the memory is freed as it goes.
/// `--model-par N` changes the limit (0 = no limit).
mod gate {
    use std::sync::Mutex;
    use std::task::{Poll, Waker};

    static STATE: Mutex<(usize, Vec<Waker>)> = Mutex::new((0, Vec::new()));

    pub fn limit() -> usize {
        let n = if cfg!(target_arch = "wasm32") { 4 } else { 0 };
        let a = crate::game::args::raw_args();
        let n = a.iter().position(|x| x == "--model-par").and_then(|i| a.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(n);
        if n == 0 {
            usize::MAX
        } else {
            n
        }
    }

    pub struct Permit;

    pub async fn acquire(max: usize) -> Permit {
        std::future::poll_fn(|cx| {
            let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
            if s.0 < max {
                s.0 += 1;
                Poll::Ready(())
            } else {
                s.1.push(cx.waker().clone());
                Poll::Pending
            }
        })
        .await;
        Permit
    }

    impl Drop for Permit {
        fn drop(&mut self) {
            let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
            s.0 -= 1;
            for w in s.1.drain(..) {
                w.wake();
            }
        }
    }
}

pub struct ActorsPlugin;

impl Plugin for ActorsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ModelPlugin)
            .init_resource::<Models>()
            .init_resource::<Instances>()
            .init_resource::<ActorPoses>()
            .init_resource::<ghost::DeathWatch>()
            .fight_update(|| {
                (receive_models, attach_models, animate::animate)
                    .chain()
                    .after(super::scene::sync)
                    .before(super::control::place_camera)
                    .before(super::scene::place_tags)
            });
        if std::env::var("XIVSIM_ANIM_CHECK").is_ok_and(|v| v == "1") {
            app.add_systems(PostUpdate, animate::check_pose.after(xivsim_render::model::cpu::write_joints).run_if(crate::shell::in_fight));
        }
    }
}

/// The fight is over: the models loaded for it, the instances and poses go.
pub fn reset(world: &mut World) {
    super::reset_resource::<Models>(world);
    super::reset_resource::<Instances>(world);
    super::reset_resource::<ActorPoses>(world);
    super::reset_resource::<ghost::DeathWatch>(world);
}

/// The model resources without the fight systems (model viewer).
pub struct ActorsPluginViewer;

impl Plugin for ActorsPluginViewer {
    fn build(&self, app: &mut App) {
        app.add_plugins(ModelPlugin).init_resource::<Models>().init_resource::<Instances>();
    }
}

pub enum ModelState {
    Loading,
    Ready(ModelAssets),
    Failed(String),
}

type Inbox = Arc<Mutex<Vec<(ModelKey, Result<CpuModel, String>, f64)>>>;

/// Loaded / loading models by key, shared by every entity of that key.
#[derive(Resource, Default)]
pub struct Models {
    pub states: BTreeMap<ModelKey, ModelState>,
    pub inbox: Inbox,
    reader: Option<Arc<dyn FileReader>>,
    index: Option<Result<GameIndex, String>>,
    /// animation files of the models and the action timelines (docs/tech/animation.md)
    pub anims: animate::AnimStore,
}

impl Models {
    /// Some model (or its animation files) is still loading, and at least one was asked for.
    #[cfg(target_arch = "wasm32")]
    pub fn pending(&self) -> bool {
        !self.states.is_empty() && (self.states.values().any(|s| matches!(s, ModelState::Loading)) || self.anims.pending())
    }

    /// Creates the reader and reads the index once the pack is mounted.
    pub fn init(&mut self, pack: &xivsim_pack::Pack, pack_dir: &str) {
        if self.reader.is_some() {
            return;
        }
        let roots = reader::layer_roots(pack_dir, pack.base_id.as_deref());
        info!("XIVSIM_MODEL reader roots {roots:?}");
        let reader: Arc<dyn FileReader> = Arc::new(reader::PackReader { roots });
        self.reader = Some(reader.clone());
        self.index = Some(GameIndex::of(pack));
        match &self.index {
            Some(Err(e)) => warn!("XIVSIM_MODEL_FAIL index: {e}"),
            Some(Ok(ix)) => self.anims.start_timelines(reader, ix.action_timelines(), ix.motion_timelines("battle")),
            None => {}
        }
    }

    /// Starts loading `key` if it was never asked for.
    pub fn request(&mut self, pack: &xivsim_pack::Pack, key: &ModelKey, now: f64) {
        if self.states.contains_key(key) {
            return;
        }
        let spec = match &self.index {
            Some(Ok(ix)) => ix.spec(pack, key),
            Some(Err(e)) => Err(e.clone()),
            None => Err("pack not mounted".into()),
        };
        let spec = match spec {
            Ok(s) => s,
            Err(e) => {
                warn!("XIVSIM_MODEL_FAIL {key}: {e}; the placeholder stays");
                self.states.insert(key.clone(), ModelState::Failed(e));
                return;
            }
        };
        let Some(reader) = self.reader.clone() else { return };
        let anim = match &spec {
            Spec::Monster(s) => s.anim.clone(),
            Spec::Player(s) => s.anim.clone(),
        };
        let eid = match &self.index {
            Some(Ok(ix)) => ix.eid(key),
            _ => None,
        };
        self.anims.start(reader.clone(), key, anim, eid);
        self.states.insert(key.clone(), ModelState::Loading);
        let inbox = self.inbox.clone();
        let key = key.clone();
        let task = async move {
            let _permit = gate::acquire(gate::limit()).await;
            let r = match spec {
                Spec::Monster(s) => load::load_monster(reader.as_ref(), s).await,
                Spec::Player(s) => load::load_player(reader.as_ref(), s).await,
            };
            inbox.lock().unwrap_or_else(|e| e.into_inner()).push((key, r, now));
        };
        bevy::tasks::AsyncComputeTaskPool::get().spawn(task).detach();
    }

    pub fn failed(&self, key: &ModelKey) -> bool {
        matches!(self.states.get(key), Some(ModelState::Failed(_)))
    }

    pub fn ready(&self, key: &ModelKey) -> Option<&ModelAssets> {
        match self.states.get(key) {
            Some(ModelState::Ready(a)) => Some(a),
            _ => None,
        }
    }
}

/// Model instances spawned under entity roots, by placeholder entity.
#[derive(Resource, Default)]
pub struct Instances {
    by_placeholder: HashMap<Entity, (Entity, ModelKey)>,
}

/// Turns finished CPU models into Bevy assets (main thread) and logs what was approximated.
pub fn receive_models(
    mut models: ResMut<Models>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut mats: ResMut<Assets<XivMaterial>>,
    mut ibms: ResMut<Assets<bevy::mesh::skinning::SkinnedMeshInverseBindposes>>,
    lighting: Res<ModelLighting>,
    real: Res<Time<Real>>,
) {
    let done: Vec<_> = std::mem::take(&mut *models.inbox.lock().unwrap_or_else(|e| e.into_inner()));
    for (key, r, started) in done {
        crate::game::bench::mark("model_first");
        crate::game::bench::mark_last("model_last");
        let secs = real.elapsed_secs_f64() - started;
        let state = match r {
            Ok(mut cpu) => {
                let tris: usize = cpu.meshes.iter().map(|m| m.indices.len() / 3).sum();
                let (lo, hi) = cpu.bounds().unwrap_or((Vec3::ZERO, Vec3::ZERO));
                info!(
                    "XIVSIM_MODEL {key} {}: {} parts, {tris} triangles, {} materials, {} textures, scale {}, bounds {:?}..{:?} (x scale: height {:.3} y), {secs:.2} s",
                    cpu.name,
                    cpu.meshes.len(),
                    cpu.materials.len(),
                    cpu.textures.len(),
                    cpu.scale,
                    lo,
                    hi,
                    (hi.y - lo.y) * cpu.scale
                );
                for n in &cpu.notes {
                    info!("XIVSIM_MODEL_NOTE {key}: {n}");
                }
                #[cfg(feature = "memstat")]
                crate::memstat::event(&format!("model {key} received ({:.1} MB textures)", cpu.textures.iter().map(|t| t.mips.iter().map(|m| m.len()).sum::<usize>()).sum::<usize>() as f64 / 1048576.0));
                let a = cpu.to_assets(&mut meshes, &mut images, &mut mats, &mut ibms, &lighting);
                #[cfg(feature = "memstat")]
                crate::memstat::event(&format!("model {key} converted"));
                ModelState::Ready(a)
            }
            Err(e) => {
                warn!("XIVSIM_MODEL_FAIL {key}: {e}; the placeholder stays");
                ModelState::Failed(e)
            }
        };
        models.states.insert(key, state);
    }
}

/// Spawns one model instance (child of `parent`): rotated 180 degrees about Y (game +Z forward -> root -Z), scaled.
pub fn spawn_instance(commands: &mut Commands, parent: Option<Entity>, a: &ModelAssets) -> Entity {
    let mut e = commands.spawn((
        Transform::from_rotation(Quat::from_rotation_y(std::f32::consts::PI)).with_scale(Vec3::splat(a.scale)),
        Visibility::Inherited,
    ));
    if let Some(p) = parent {
        e.insert(ChildOf(p));
    }
    let id = e.id();
    a.spawn(commands, id);
    id
}

/// Gives each placeholder its model once ready; hides the capsule; removes instances whose entity left the view.
#[allow(clippy::too_many_arguments)]
pub fn attach_models(
    mut commands: Commands,
    st: Option<Res<Static>>,
    shown: Res<Shown>,
    opts: Res<Opts>,
    real: Res<Time<Real>>,
    mut models: ResMut<Models>,
    mut inst: ResMut<Instances>,
    mut watch: ResMut<ghost::DeathWatch>,
    placeholders: Query<(Entity, &Placeholder, &ChildOf)>,
    mut vis: Query<&mut Visibility>,
    alive: Query<()>,
) {
    let (Some(st), Some(v)) = (st, &shown.view) else { return };
    models.init(&st.pack, &opts.0.pack);
    let now = real.elapsed_secs_f64();
    // NPCs that died and were removed stay as ghosts for their linger (the view no longer lists them)
    let epoch = (shown.seek_epoch, v.phase);
    let phase_now = (v.phase_tick as f64 + shown.tick.fract()) / 60.0;
    for (id, r) in watch.events(epoch, phase_now, &v.npcs, &shown.events) {
        if r.memo.linger <= 0.0 {
            continue;
        }
        let Some(a) = models.ready(&r.memo.key) else { continue };
        let root = commands
            .spawn((
                Transform::from_translation(super::shapes::to_world(r.memo.pos, r.memo.y)).with_rotation(super::shapes::bearing_rot(r.memo.face)),
                Visibility::default(),
            ))
            .id();
        let inst_e = spawn_instance(&mut commands, Some(root), a);
        let mut run = animate::AnimRun::new(EntityRef::Npc(id), r.memo.key.clone(), r.memo.model_id.clone());
        run.ghost = Some(ghost::Ghost {
            pos: r.memo.pos,
            face: r.memo.face,
            died: r.memo.died.unwrap_or(r.at),
            until: r.at + r.memo.linger,
            epoch,
        });
        info!("XIVSIM_ANIM_PLAY ghost {id:?} {} removed at phase t={:.2} at ({:.1}, {:.1}), dead since {:.2}, stays {:.1} s", r.memo.key, r.at, r.memo.pos.x, r.memo.pos.z, r.memo.died.unwrap_or(r.at), r.memo.linger);
        commands.entity(inst_e).insert((run, xivsim_render::model::JointPose::default()));
    }
    let mut seen = Vec::new();
    for (e, ph, child_of) in &placeholders {
        let key = match ph.0 {
            EntityRef::Player(s) => index::player_of(&st.pack, s).map(ModelKey::Player),
            EntityRef::Npc(id) => v.npcs.iter().find(|n| n.id == id).and_then(|n| match n.body_of {
                Some(s) => index::player_of(&st.pack, s).map(ModelKey::Player),
                // a status whose param names a Transformation row draws the model of that row (True Heart gold)
                None => Some(match &models.index {
                    Some(Ok(ix)) => ix.npc_key(n.oid, &n.statuses),
                    _ => ModelKey::Npc(n.oid),
                }),
            }),
        };
        let Some(key) = key else { continue };
        if let EntityRef::Npc(id) = ph.0 {
            if let Some(n) = v.npcs.iter().find(|n| n.id == id) {
                let model_id = match (key.npc_oid(), &models.index) {
                    (Some(oid), Some(Ok(ix))) => ix.model_id(oid),
                    _ => None,
                };
                watch.note(id, key.clone(), model_id, n.pos, n.y, n.face);
            }
        }
        seen.push(e);
        models.request(&st.pack, &key, now);
        // a key change (an NPC taking a player's body, a transformation) replaces the instance; the same NPC changing its
        // look keeps the old one until the new files are read (the game swaps the model, it never shows nothing)
        if let Some((old, k)) = inst.by_placeholder.get(&e).cloned() {
            if k == key || (k.npc_oid().is_some() && k.npc_oid() == key.npc_oid() && models.ready(&key).is_none() && !models.failed(&key)) {
                continue;
            }
            if alive.get(old).is_ok() {
                commands.entity(old).despawn();
            }
            inst.by_placeholder.remove(&e);
            if let Ok(mut vv) = vis.get_mut(e) {
                *vv = Visibility::Inherited;
            }
        }
        let Some(a) = models.ready(&key) else { continue };
        let id = spawn_instance(&mut commands, Some(child_of.parent()), a);
        let model_id = match (key.npc_oid(), &models.index) {
            (Some(oid), Some(Ok(ix))) => ix.model_id(oid),
            _ => None,
        };
        commands.entity(id).insert((animate::AnimRun::new(ph.0, key.clone(), model_id), xivsim_render::model::JointPose::default()));
        if a.hide_body {
            info!("XIVSIM_MODEL {key}: body mesh not drawn (models.toml draw = false), joints spawned; capsule hidden (its look is its model effect)");
        }
        inst.by_placeholder.insert(e, (id, key));
        if let Ok(mut vv) = vis.get_mut(e) {
            *vv = Visibility::Hidden;
        }
    }
    // placeholders gone with their root: the instance went with it (recursive despawn); forget it
    inst.by_placeholder.retain(|ph, (id, _)| {
        let keep = seen.contains(ph);
        if !keep && alive.get(*id).is_ok() {
            commands.entity(*id).despawn();
        }
        keep
    });
}
