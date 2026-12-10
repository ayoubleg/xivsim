//! The game's arena in the fight: the layout layers of the current phase (pack `game/index.toml`,
//! `[territory."<id>".phase.<phase>] layers`) drawn with their real models, materials and lights
//! (`xivsim_render::bg`), in place of the placeholder floor, which stays as the fallback (no index entry, a phase
//! without layers, files missing) and while a phase loads. See docs/tech/arena.md.
//!
//! Frame: the level files are in game coordinates; the arena root sits at `to_world(0, 0)` (minus the arena centre),
//! so a game position lands where the sim's own drawings (`shapes::to_world`) put it.
//!
//! Lifetime: the arena of a phase is despawned the frame the view leaves that phase (everything a phase owns goes
//! with it); the loaded assets and the instance tree stay cached, so coming back to a phase (retry, rewind) respawns
//! it without reading files again.

mod anim;
mod decor;
mod files;
mod levelfx;
mod orders;
mod perf;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use bevy::image::{CompressedImageFormatSupport, CompressedImageFormats};
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use xivsim_render::bg::{self, ArenaPlan, BgAssets, BgMaterial, CpuArena, LevelLighting};
use xivsim_sim_core::Vec2 as GVec2;

use super::shapes::to_world;
use super::{Opts, Shown, Static};
use crate::shell::FightApp;
use files::PackGameFiles;
pub use anim::{steady_vfx, LevelSwitch, VfxKey};
pub use decor::Decor;

/// The placeholder ground (outer plane and arena disc of `scene.rs`): hidden while a real arena is shown.
#[derive(Component)]
pub struct PlaceholderFloor;

/// Path of the engine's light attenuation LUT when the index does not name one (an engine file, not a fight file:
/// `g_SamplerAttenuation`, `ref/model_port/14_level_lights_to_engine.md` §4).
const DEFAULT_ATTENUATION_LUT: &str = "common/graphics/texture/-attenuation.tex";

/// Path of the engine's Fresnel LUT of the water shader when the index does not name one (`g_SamplerFresnel`: the exe's string
/// table lists `-fresnel.tex` beside `-noise.tex` and `-caustics.tex`; A8 64 x 64, the PS reads its alpha;
/// docs/tech/decor-re/water.md S2.6).
const DEFAULT_WATER_FRESNEL: &str = "common/graphics/texture/-fresnel.tex";

type Inbox = Arc<Mutex<Option<(CpuArena, anim::AnimPlan)>>>;

#[derive(Resource, Default)]
pub struct ArenaState {
    files: Option<Arc<PackGameFiles>>,
    index: Option<toml::Table>,
    territory: Option<String>,
    /// phase id the current root belongs to
    shown_phase: Option<String>,
    root: Option<Entity>,
    loading: Option<(String, Inbox, f64)>,
    /// instance trees, lights and ambient of loaded phases (models / materials / textures moved to `BgAssets`)
    trees: BTreeMap<String, CpuArena>,
    /// phases without an arena (no index entry or nothing drawable): the placeholder stays
    none: BTreeSet<String>,
    /// weather timeline of the territory (pull s, weather id = ENVB entry) and its transition time
    weather: Option<(Vec<(f64, u32)>, f64)>,
    /// sim arena radius of the shown phase (yalms): what `Decor::ArenaOnly` measures the platform against
    decor_radius: Option<f32>,
    /// sim arena centre of the shown phase in the Bevy world (x, z): with the radius, the death wall circle that bounds
    /// the decor under `Decor::ArenaOnly`
    decor_center: Vec2,
    /// instance-tree node plans of loaded phases (which node places which `.sgb`), for `anim`
    plans: BTreeMap<String, Arc<anim::AnimPlan>>,
    /// the timelines playing on the shown tree
    anim: Option<anim::AnimRun>,
    /// the server's level orders of the pack (`phases/*/decor.toml`, `managed_sg`)
    orders: Option<Arc<orders::Orders>>,
    /// the sky a phase borrows from another one under `Decor::ArenaOnly` (`[arena_only_sky]` of its `decor.toml`), by phase id
    sky: BTreeMap<String, orders::SkySpec>,
}

impl ArenaState {
    /// The sky `phase` shows under `Decor::ArenaOnly` when the pack gives it another phase's: `(phase it is taken from,
    /// instance id of the shared group that holds the sky effects, mask of the order that sets their steady state)`.
    pub fn borrowed_sky(&self, phase: &str) -> Option<(String, u32, u16)> {
        let s = self.sky.get(phase)?;
        Some((s.from.clone(), self.orders.as_ref()?.resolve(s.target)?, s.flag))
    }

    /// The level to show is still being read or built (loading screen). The level read ahead for a change of decor inside
    /// a phase (`[start_decor]`) does not count.
    pub fn busy(&self) -> bool {
        self.loading.as_ref().is_some_and(|(pid, _, _)| self.shown_phase.as_ref() == Some(pid))
    }

    /// A level is being read or built, or none was asked for yet (web load pacing, `game/pace.rs`).
    #[cfg(target_arch = "wasm32")]
    pub fn load_pending(&self) -> bool {
        self.loading.is_some() || (self.trees.is_empty() && self.none.is_empty())
    }

    /// The phase whose level is shown (the "decor phase"): the sim's phase, or the one a `[start_decor]` of its `decor.toml`
    /// names until its instant (R28: P1's room during TEA's Limit Cut). What depends on the room (level effects) follows it.
    #[allow(dead_code)] // for the level effects (`fx/`), which still read the sim's phase
    pub fn decor_phase(&self) -> Option<&str> {
        self.shown_phase.as_deref()
    }

    /// Starts reading the level of phase `pid` in the background (one at a time; nothing when it is loaded, known to be
    /// empty, or another load runs).
    fn start_load(&mut self, pid: &str, bc_supported: bool, bg_assets: &BgAssets, now: f64) {
        if self.loading.is_some() || self.trees.contains_key(pid) || self.none.contains(pid) {
            return;
        }
        let plan = match (&self.index, &self.territory) {
            (Some(i), Some(t)) => plan_of(i, t, pid),
            _ => None,
        };
        match plan {
            Some(mut plan) if !plan.layers.is_empty() => {
                plan.bc_supported = bc_supported;
                plan.have_models = bg_assets.models.keys().cloned().collect();
                plan.have_materials = bg_assets.materials.keys().cloned().collect();
                plan.have_textures = bg_assets.textures.keys().cloned().collect();
                info!("XIVSIM_ARENA loading {pid}: layers {:?}, BC upload {}", plan.layers, plan.bc_supported);
                let inbox: Inbox = Arc::default();
                let out = inbox.clone();
                let files = self.files.clone().expect("set by update");
                let layers = plan.layers.clone();
                let hide: Vec<String> = plan.hide_models.iter().map(|p| p.to_ascii_lowercase()).collect();
                let common = self.index.as_ref().zip(self.territory.as_ref()).map(|(i, t)| common_layers(i, t)).unwrap_or_default();
                bevy::tasks::AsyncComputeTaskPool::get()
                    .spawn(async move {
                        let cpu = bg::cpu::load_arena(files.as_ref(), plan).await;
                        let plan = anim::build(files.as_ref(), &layers, &common, &hide, &cpu).await;
                        *out.lock().unwrap_or_else(|e| e.into_inner()) = Some((cpu, plan));
                    })
                    .detach();
                self.loading = Some((pid.to_string(), inbox, now));
            }
            _ => {
                info!("XIVSIM_ARENA {pid}: no layers in the pack index, placeholder floor kept");
                self.none.insert(pid.to_string());
            }
        }
    }
}

pub struct ArenaPlugin;

impl Plugin for ArenaPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(bg::BgPlugin)
            .insert_resource(Decor::from_flag(false))
            .init_resource::<ArenaState>()
            .init_resource::<LevelSwitch>()
            .init_resource::<decor::PlatformEdge>()
            .init_resource::<BgAssets>()
            .add_systems(Update, apply_light_shadow_cap)
            .fight_update(|| (update, anim::tick, anim::scroll_clock, decor::apply, decor::hide_level_fx).chain().after(super::scene::sync));
        perf::register(app);
    }
}

/// The video setting of the shadows (0 off, 1 low, 2 high) -> the ceiling of the level lights that carry a shadow map
/// (`bg::shadow_lights::ceiling_of`; 0 off, 1 = 8 lights, 3 = 14, 2 = 20). `XIVSIM_LIGHT_SHADOWS=n` (0 to 3) overrides it, for measurements.
fn apply_light_shadow_cap(settings: Option<Res<crate::ui::settings::UiSettings>>, mut cap: ResMut<bg::shadow_lights::LightShadowCap>) {
    let forced = std::env::var("XIVSIM_LIGHT_SHADOWS").ok().and_then(|v| v.parse::<u8>().ok());
    let want = forced.unwrap_or_else(|| settings.map_or(0, |s| s.gfx_shadows)).min(3);
    if cap.0 != want {
        cap.0 = want;
    }
}

/// The fight is over: the level, its caches and the orders played on it are dropped (the next fight reads its own).
pub fn reset(world: &mut World) {
    super::reset_resource::<ArenaState>(world);
    super::reset_resource::<LevelSwitch>(world);
    super::reset_resource::<BgAssets>(world);
}

/// `(lgb path, layer name)` of a phase from the index; `None` when the index has no entry for it.
fn plan_of(index: &toml::Table, territory: &str, phase: &str) -> Option<ArenaPlan> {
    let t = index.get("territory")?.as_table()?.get(territory)?.as_table()?;
    let phase_table = t.get("phase")?.as_table()?.get(phase)?.as_table()?;
    let keys = phase_table.get("layers")?.as_array()?;
    let hide_models: Vec<String> = phase_table.get("hide_models").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let lgbs: Vec<&str> = t.get("lgb").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default();
    let layer_tables = t.get("layer").and_then(|v| v.as_table());
    let mut layers = Vec::new();
    for k in keys.iter().filter_map(|k| k.as_str()) {
        let (file, name) = k.split_once(':')?;
        let lgb = layer_tables
            .and_then(|l| l.get(k))
            .and_then(|l| l.get("lgb"))
            .and_then(|v| v.as_str())
            .or_else(|| lgbs.iter().copied().find(|p| p.rsplit('/').next() == Some(file)))?;
        layers.push((lgb.to_string(), name.to_string()));
    }
    let strs = |key: &str| -> Vec<String> {
        t.get(key).and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
    };
    Some(ArenaPlan {
        label: phase.to_string(),
        layers,
        hide_models,
        ambient: strs("ambient"),
        attenuation_lut: Some(t.get("light_attenuation").and_then(|v| v.as_str()).unwrap_or(DEFAULT_ATTENUATION_LUT).to_string()),
        water_fresnel: Some(t.get("water_fresnel").and_then(|v| v.as_str()).unwrap_or(DEFAULT_WATER_FRESNEL).to_string()),
        ..Default::default()
    })
}

/// The layers of `[territory."<id>".layer.*]` with no `phase` key: present in every phase and not drawn (`vfx.lgb:VFX_002`,
/// the arena border's shared group). Their groups are only given to the animation, so the server's orders find them.
fn common_layers(index: &toml::Table, territory: &str) -> Vec<(String, String)> {
    let Some(t) = index.get("territory").and_then(|t| t.as_table()).and_then(|t| t.get(territory)).and_then(|t| t.as_table()) else { return Vec::new() };
    let lgbs: Vec<&str> = t.get("lgb").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default();
    let mut out = Vec::new();
    for (k, lv) in t.get("layer").and_then(|v| v.as_table()).into_iter().flatten() {
        if lv.get("phase").is_some() {
            continue;
        }
        let Some((file, name)) = k.split_once(':') else { continue };
        let lgb = lv.get("lgb").and_then(|v| v.as_str()).or_else(|| lgbs.iter().copied().find(|p| p.rsplit('/').next() == Some(file)));
        if let Some(lgb) = lgb {
            out.push((lgb.to_string(), name.to_string()));
        }
    }
    out
}

/// The territory's weather timeline from the index (`[territory."<id>".weather] schedule = [[pull s, weather id], ...]`,
/// `transition_s`): the active ENVB entry is the weather id the server last sent (ref/apricot_port/constbuf/
/// envb_active_entry_tea.md sections 1-2). `None` without an entry.
fn weather_of(index: &toml::Table, territory: &str) -> Option<(Vec<(f64, u32)>, f64)> {
    let w = index.get("territory")?.as_table()?.get(territory)?.as_table()?.get("weather")?.as_table()?;
    let sched: Vec<(f64, u32)> = w
        .get("schedule")?
        .as_array()?
        .iter()
        .filter_map(|e| {
            let a = e.as_array()?;
            let t = a.first().and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)))?;
            let id = a.get(1).and_then(|v| v.as_integer())? as u32;
            Some((t, id))
        })
        .collect();
    let tr = w.get("transition_s").and_then(|v| v.as_float()).unwrap_or(1.0);
    (!sched.is_empty()).then_some((sched, tr))
}

/// The ENVB entry at pull time `t`: the last scheduled id, blended from the previous one over the transition (the
/// EnvManager blends the keyset outputs linearly over the transition time sent with the weather change).
fn env_at(sched: &[(f64, u32)], transition: f64, t: f64) -> Option<xivsim_render::frame::EnvTone> {
    use xivsim_render::frame::EnvTone;
    let i = sched.iter().rposition(|(t0, _)| *t0 <= t).unwrap_or(0);
    let cur = EnvTone::of(sched[i].1)?;
    if i == 0 || transition <= 0.0 || t - sched[i].0 >= transition {
        return Some(cur);
    }
    let prev = EnvTone::of(sched[i - 1].1)?;
    Some(prev.lerp(cur, ((t - sched[i].0) / transition) as f32))
}

/// Game-frame offset of the arena root (game -> Bevy world).
fn offset() -> Vec3 {
    to_world(GVec2::new(0.0, 0.0), 0.0)
}

#[allow(clippy::too_many_arguments)]
fn update(
    mut commands: Commands,
    shown: Res<Shown>,
    st: Option<Res<Static>>,
    opts: Res<Opts>,
    mut arena: ResMut<ArenaState>,
    mut bg_assets: ResMut<BgAssets>,
    mut lighting: ResMut<LevelLighting>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    (mut materials, mut shafts, mut vfogs, mut waters): (ResMut<Assets<BgMaterial>>, ResMut<Assets<bg::ShaftMaterial>>, ResMut<Assets<bg::VfogMaterial>>, ResMut<Assets<bg::WaterMaterial>>),
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    support: Option<Res<CompressedImageFormatSupport>>,
    real: Res<Time<Real>>,
    mut placeholders: Query<&mut Visibility, With<PlaceholderFloor>>,
    model_lighting: Option<ResMut<xivsim_render::model::ModelLighting>>,
    vfx_scene: Option<ResMut<xivsim_render::VfxScene>>,
) {
    let (Some(st), Some(v)) = (st, &shown.view) else { return };
    let a = &mut *arena;
    if a.files.is_none() {
        a.files = Some(Arc::new(PackGameFiles::new(&opts.0.pack, st.pack.base_id.as_deref())));
        a.index = st.pack.file("game/index.toml").and_then(|f| std::str::from_utf8(&f.bytes).ok().and_then(|s| s.parse::<toml::Table>().ok()));
        a.territory = st.pack.manifest.pack.territory.map(|t| t.to_string());
        if a.index.is_none() || a.territory.is_none() {
            info!("XIVSIM_ARENA none: the pack has no game/index.toml or no territory, placeholder floor kept");
        }
        if let (Some(i), Some(t)) = (&a.index, &a.territory) {
            let (o, problems) = orders::Orders::build(i, t, &st.pack, &st.defs);
            for p in &problems {
                warn!("XIVSIM_ARENA orders: {p}");
            }
            info!("XIVSIM_ARENA orders: {} managed groups, {} orders", o.managed.len(), o.list.len());
            a.orders = Some(Arc::new(o));
            let (sky, problems) = orders::sky_specs(&st.pack, &st.defs);
            for p in &problems {
                warn!("XIVSIM_ARENA sky: {p}");
            }
            a.sky = sky;
        }
        a.weather = match (&a.index, &a.territory) {
            (Some(i), Some(t)) => weather_of(i, t),
            _ => None,
        };
        info!("XIVSIM_ARENA weather schedule {:?}", a.weather);
    }
    // the active ENVB entry (tone map, adaptation, colour filter) follows the territory's weather at this pull time;
    // without a schedule the post chain keeps its default entry and no colour filter
    if let (Some((sched, tr)), Some(mut scene)) = (&a.weather, vfx_scene) {
        let pull = v.pull_offset + v.phase_tick as f64 / 60.0;
        if let Some(env) = env_at(sched, *tr, pull) {
            if scene.env != env || !scene.color_filter {
                if scene.env.id != env.id {
                    info!("XIVSIM_ARENA weather {} -> {} at pull {pull:.2} s", scene.env.id, env.id);
                }
                scene.env = env;
                scene.color_filter = true;
            }
        }
    }
    // the phase whose level is shown: the sim's, unless its `decor.toml` starts it in another phase's level (`[start_decor]`)
    let sim_phase = st.defs.phases.get(v.phase as usize).map(|p| p.id.clone());
    let phase = a.orders.as_ref().and_then(|o| o.decor_phase(v.phase, v.phase_tick)).map(String::from).or_else(|| sim_phase.clone());

    // a finished load: assets, tree cache
    let done = a.loading.as_ref().and_then(|(_, inbox, _)| inbox.lock().unwrap_or_else(|e| e.into_inner()).take());
    if let Some((mut cpu, plan)) = done {
        let (pid, _, t0) = a.loading.take().unwrap();
        let read_s = real.elapsed_secs_f64() - t0;
        let t1 = bevy::platform::time::Instant::now();
        #[cfg(feature = "memstat")]
        crate::memstat::event(&format!("arena {pid} received"));
        let warn = bg_assets.add(&cpu, &lighting, &mut meshes, &mut images, &mut materials, &mut shafts, &mut vfogs, &mut waters);
        #[cfg(feature = "memstat")]
        crate::memstat::event(&format!("arena {pid} converted"));
        super::bench::mark_last("arena_loaded_last");
        info!(
            "XIVSIM_ARENA loaded {pid}: {} nodes, {} BG instances ({} with IsVisible = 0, {} left out by hide_models), {} new models, {} new materials, {} new textures, {} lights ({} skipped: {:?}), ambient {}, LUT {}; read+parse {:.2} s, assets {:.0} ms",
            cpu.nodes.len(),
            cpu.bg_instances,
            cpu.invisible_instances,
            cpu.hidden_by_plan,
            cpu.models.len(),
            cpu.materials.len(),
            cpu.textures.len(),
            cpu.lights.len(),
            cpu.skipped_lights.len(),
            cpu.skipped_lights.iter().map(|(_, s)| *s).collect::<BTreeSet<_>>(),
            cpu.sh.is_some(),
            cpu.lut.as_ref().map(|l| l.len()).unwrap_or(0),
            read_s,
            t1.elapsed().as_secs_f64() * 1000.0
        );
        for w in cpu.warnings.iter().chain(warn.iter()) {
            warn!("XIVSIM_ARENA {pid}: {w}");
        }
        cpu.models.clear();
        cpu.materials.clear();
        cpu.textures.clear();
        if cpu.nodes.iter().any(|n| n.model.as_ref().is_some_and(|m| bg_assets.models.get(m).is_some_and(|p| !p.is_empty()))) {
            a.plans.insert(pid.clone(), Arc::new(plan));
            a.trees.insert(pid, cpu);
        } else {
            warn!("XIVSIM_ARENA {pid}: nothing drawable, placeholder floor kept");
            a.none.insert(pid);
        }
    }

    // phase change: the previous arena goes now
    if a.shown_phase != phase {
        if let Some(r) = a.root.take() {
            commands.entity(r).despawn();
        }
        a.anim = None;
        a.shown_phase = phase.clone();
    }

    if let (None, Some(pid)) = (a.root, phase.as_ref()) {
        if let Some(tree) = a.trees.get(pid) {
            let off = offset();
            let arena_def = st.defs.phases.get(v.phase as usize).map(|p| p.arena).unwrap_or(st.defs.arena);
            let xivsim_sim_core::ArenaShape::Circle { r: arena_r } = arena_def.shape;
            a.decor_radius = Some(arena_r as f32);
            let c = to_world(arena_def.center, 0.0);
            a.decor_center = Vec2::new(c.x, c.z);
            let (root, empty) = bg::spawn_tree(&mut commands, tree, &bg_assets, off, [arena_def.center.x as f32, arena_def.center.z as f32]);
            lighting.set(tree, off.to_array(), &mut buffers, &mut images);
            if let Some(ml) = model_lighting {
                // the characters read the level's own environment cube (the one `lighting.set` just bound for the decor)
                let env = tree.env_cube.is_some().then(|| lighting.env.clone());
                fill_model_lighting(ml, tree, st.defs.phases.get(v.phase as usize).map(|p| p.arena.center), env);
            }
            info!("XIVSIM_ARENA shown {pid}: {} nodes, {} instances without a drawable mesh, {} lights", tree.nodes.len(), empty, tree.lights.len());
            a.anim = a.plans.get(pid).map(|p| anim::AnimRun::new(root, tree, p.clone()));
            a.root = Some(root);
        }
    }
    // read the level to show, then the phase's own when it starts in another one's (ready for the change, no stall)
    let bc = support.map(|s| s.0.contains(CompressedImageFormats::BC)).unwrap_or(false);
    for pid in phase.iter().chain(sim_phase.iter()) {
        a.start_load(pid, bc, &bg_assets, real.elapsed_secs_f64());
    }

    let hide = a.root.is_some();
    for mut vis in &mut placeholders {
        let want = if hide { Visibility::Hidden } else { Visibility::Inherited };
        if *vis != want {
            *vis = want;
        }
    }
}

/// The character shaders' light inputs from the level of this phase: SH ambient (first four coefficients of the
/// `.amb` key, `22_player_lighting_inputs.md` §1) and, standing for the scene-light accumulation the character pass
/// reads, the diffuse light a surface facing up receives at the arena centre from the level lights (the shader's
/// own formula, `LevelLight::diffuse_at`) with the irradiance-weighted direction (an approximation of the model code,
/// OPEN there).
fn fill_model_lighting(mut ml: ResMut<xivsim_render::model::ModelLighting>, tree: &CpuArena, center: Option<GVec2>, env: Option<Handle<Image>>) {
    ml.env = env;
    if let Some(sh) = &tree.sh {
        ml.sh = [[sh[0][0], sh[0][1], sh[0][2], sh[0][3]], [sh[1][0], sh[1][1], sh[1][2], sh[1][3]], [sh[2][0], sh[2][1], sh[2][2], sh[2][3]]];
    }
    let Some(c) = center else { return };
    let p = [c.x as f32, 1.0, c.z as f32];
    let lut = tree.lut.clone().unwrap_or_default();
    let (mut sum, mut dir) = (Vec3::ZERO, Vec3::ZERO);
    for l in &tree.lights {
        let e = Vec3::from(l.diffuse_at(p, [0.0, 1.0, 0.0], &lut));
        if e.max_element() <= 0.0 {
            continue;
        }
        sum += e;
        dir += (Vec3::from(l.position) - Vec3::from(p)).normalize_or_zero() * e.dot(Vec3::new(0.29891, 0.58661, 0.11448));
    }
    if sum.max_element() > 0.0 {
        ml.sun_color = sum;
        ml.sun_specular = sum;
        ml.sun_dir = dir.normalize_or(Vec3::Y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_from_the_index_layout() {
        let idx: toml::Table = r#"
[territory."887"]
lgb = ["bg/x/level/bg.lgb", "bg/x/level/vfx.lgb"]
ambient = ["bg/x/level/envl/a.amb"]
[territory."887".phase.p1]
layers = ["bg.lgb:boss1", "bg.lgb:boss1_light"]
[territory."887".layer."bg.lgb:boss1"]
lgb = "bg/x/level/bg.lgb"
"#
        .parse()
        .unwrap();
        let p = plan_of(&idx, "887", "p1").unwrap();
        assert_eq!(p.layers, vec![("bg/x/level/bg.lgb".to_string(), "boss1".to_string()), ("bg/x/level/bg.lgb".to_string(), "boss1_light".to_string())]);
        assert_eq!(p.ambient, vec!["bg/x/level/envl/a.amb".to_string()]);
        assert_eq!(p.attenuation_lut.as_deref(), Some(DEFAULT_ATTENUATION_LUT));
        assert_eq!(p.water_fresnel.as_deref(), Some(DEFAULT_WATER_FRESNEL));
        assert!(plan_of(&idx, "887", "p2").is_none());
        assert!(plan_of(&idx, "1", "p1").is_none());
    }

    #[test]
    fn weather_schedule_picks_and_blends_the_envb_entry() {
        let idx: toml::Table = "[territory.\"887\".weather]\nschedule = [[0.0, 105], [148.0, 71]]\ntransition_s = 1.0\n".parse().unwrap();
        let (s, tr) = weather_of(&idx, "887").unwrap();
        assert_eq!(s, vec![(0.0, 105), (148.0, 71)]);
        assert_eq!(env_at(&s, tr, 10.0).unwrap().id, 105);
        assert_eq!(env_at(&s, tr, 10.0).unwrap().k[5], 0.75);
        // half way through the 1 s transition: k5 between 0.75 and 0.1
        let mid = env_at(&s, tr, 148.5).unwrap();
        assert_eq!(mid.id, 71);
        assert!((mid.k[5] - 0.425).abs() < 1e-6);
        assert_eq!(env_at(&s, tr, 400.0).unwrap().k[5], 0.1);
        assert!(weather_of(&idx, "1").is_none());
    }
}
