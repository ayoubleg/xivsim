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

pub(super) mod anim;
mod decor;
mod files;
mod levelfx;
mod orders;
pub(crate) mod perf;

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
pub use anim::{steady_vfx, LevelSwitch, Since, VfxKey};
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
    /// One native full XPK at a time. Live entities and orders never cross a scene boundary.
    source: Option<(String, usize)>,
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
    weather_override: Option<u32>,
    /// Optional per-weather settings for outdoor levels.
    lighting: BTreeMap<u32, WeatherLighting>,
    /// Arena of the shown phase (yalms) that `Decor::ArenaOnly` measures the platform against
    decor_shape: Option<xivsim_sim_core::ArenaShape>,
    /// sim arena centre of the shown phase in the Bevy world (x, z): with the shape this bounds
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
    fn source_for(loc: &str, base: Option<&str>) -> Option<(String, usize)> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            use xivsim_pack::xpk;
            if xpk::is_xpk_location(loc) {
                let archive = xpk::open_cached(loc).ok()?;
                if !archive.meta.public && xpk::layer_roots(loc, base).iter().all(|r| xpk::virtual_split(r).is_some()) {
                    return Some((archive.meta.content_hash.clone(), super::gamedir_source::ui_revision()));
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        let _ = (loc, base);
        None
    }

    fn bind_source(&mut self, source: Option<(String, usize)>, assets: &mut BgAssets) {
        if self.source.is_some() && self.source != source {
            self.loading = None;
            self.trees.clear();
            self.plans.clear();
            *assets = BgAssets::default();
        }
        self.source = source;
    }

    /// The sky `phase` shows under `Decor::ArenaOnly` when the pack gives it another phase's: `(phase it is taken from,
    /// instance id of the shared group that holds the sky effects, mask of the order that sets their steady state)`.
    pub fn borrowed_sky(&self, phase: &str) -> Option<(String, u32, u16)> {
        let s = self.sky.get(phase)?;
        Some((s.from.clone(), self.orders.as_ref()?.resolve(s.target)?, s.flag))
    }

    /// The level to show is still being read or built (loading screen). The level read ahead for a change of decor inside
    /// a phase (`[start_decor]`) does not count.
    pub fn busy(&self) -> bool {
        self.shown_phase.as_ref().is_some_and(|pid| self.root.is_none() && !self.none.contains(pid))
    }

    /// A level is being read or built, or none was asked for yet (web load pacing, `game/pace.rs`).
    #[cfg(target_arch = "wasm32")]
    pub fn load_pending(&self) -> bool {
        self.loading.is_some() || (self.trees.is_empty() && self.none.is_empty())
    }

    /// The actual room, including borrowed opening rooms and mid-phase changes.
    pub fn decor_phase(&self) -> Option<&str> {
        self.shown_phase.as_deref()
    }

    pub fn upcoming_room(&self, phase: u8, tick: u64) -> Option<&str> {
        self.orders.as_ref()?.upcoming_room(phase, tick)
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
                // All phases in this state use the same territory, sky atlas and scene clock.
                plan.cached_weather = self.trees.values().find(|tree| tree.weather.time.is_some()).map(|tree| tree.weather.clone());
                plan.have_models = bg_assets.models.keys().cloned().collect();
                plan.have_materials = bg_assets.materials.keys().cloned().collect();
                plan.have_textures = bg_assets.textures.keys().cloned().collect();
                info!("XIVSIM_ARENA loading {pid}: layers {:?}, BC upload {}", plan.layers, plan.bc_supported);
                let inbox: Inbox = Arc::default();
                let out = Arc::downgrade(&inbox);
                let files = self.files.clone().expect("set by update");
                let layers = plan.layers.clone();
                let hide: Vec<String> = plan.hide_models.iter().map(|p| p.to_ascii_lowercase()).collect();
                let common = self.index.as_ref().zip(self.territory.as_ref()).map(|(i, t)| common_layers(i, t)).unwrap_or_default();
                bevy::tasks::AsyncComputeTaskPool::get()
                    .spawn(async move {
                        let cpu = bg::cpu::load_arena(files.as_ref(), plan).await;
                        let Some(out) = out.upgrade() else { return };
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
            .fight_update(|| (update, anim::tick, sync_lights, decor::apply, decor::hide_level_fx)
                .chain().after(super::scene::sync).before(super::fx::sync))
            .fight_update(|| (update_daylight, anim::scroll_clock).after(super::fx::sync));
        perf::register(app);
    }
}

/// The video setting of the shadows (0 off, 1 low, 2 high) -> the ceiling of the level lights that carry a shadow map
/// (`bg::shadow_lights::ceiling_of`; 0 off, 1 = 8 lights, 3 = 14, 2 = 20), only when the EXPERIMENTAL setting of the level light shadows
/// is on (`gfx_level_shadows`, off by default); otherwise 0 and the decor reads the directional map as before the level maps.
/// `XIVSIM_LIGHT_SHADOWS=n` (0 to 3) overrides both, for measurements.
fn apply_light_shadow_cap(settings: Option<Res<crate::ui::settings::UiSettings>>, mut cap: ResMut<bg::shadow_lights::LightShadowCap>) {
    let forced = std::env::var("XIVSIM_LIGHT_SHADOWS").ok().and_then(|v| v.parse::<u8>().ok());
    let want = forced.unwrap_or_else(|| settings.map_or(0, |s| if s.gfx_level_shadows { s.gfx_shadows } else { 0 })).min(3);
    if cap.0 != want {
        cap.0 = want;
    }
}

/// A full XPK has immutable assets shared by the preview, retries and later pulls.
/// Keep only the same data reused on a phase rewind. Rebuild the live scene every time.
pub fn reset(world: &mut World) {
    let mut keep = false;
    if let Some(mut arena) = world.get_resource_mut::<ArenaState>() {
        let old = std::mem::take(&mut *arena);
        if old.source.is_some() && (!old.trees.is_empty() || old.loading.is_some()) {
            arena.source = old.source;
            arena.loading = old.loading;
            arena.trees = old.trees;
            arena.plans = old.plans;
            keep = true;
        }
    }
    super::reset_resource::<LevelSwitch>(world);
    if !keep {
        super::reset_resource::<BgAssets>(world);
    }
    super::reset_resource::<xivsim_render::model::ModelLighting>(world);
    clear_level_lighting(world);
}

pub(super) fn clear_level_lighting(world: &mut World) {
    // The global bindings survive a change of screens. Empty them as well as dropping
    // the entities so the next fight (including a pack without a level) owns its lights.
    if world.contains_resource::<LevelLighting>() {
        world.resource_scope(|world, mut lighting: Mut<LevelLighting>| {
            world.resource_scope(|world, mut buffers: Mut<Assets<ShaderBuffer>>| {
                let mut images = world.resource_mut::<Assets<Image>>();
                lighting.set(&CpuArena::default(), None, [0.; 3], &mut buffers, &mut images);
            });
        });
    }
}

/// `(lgb path, layer name)` of a phase from the index; `None` when the index has no entry for it.
fn plan_of(index: &toml::Table, territory: &str, phase: &str) -> Option<ArenaPlan> {
    let t = index.get("territory")?.as_table()?.get(territory)?.as_table()?;
    let phase_table = t.get("phase")?.as_table()?.get(phase)?.as_table()?;
    let keys = phase_table.get("layers")?.as_array()?;
    let extra = phase_table.get("obset_layers").and_then(toml::Value::as_array);
    let hide_models: Vec<String> = phase_table.get("hide_models").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let lgbs: Vec<&str> = t.get("lgb").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default();
    let layer_tables = t.get("layer").and_then(|v| v.as_table());
    let mut layers = Vec::new();
    for k in keys.iter().chain(extra.into_iter().flatten()) {
        let k = k.as_str()?;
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
        obset_start: extra.map(|_| keys.len()),
        hide_models,
        ambient: strs("ambient"),
        lvb: t.get("lvb").and_then(|v| v.as_str()).map(String::from),
        envb: strs("lvb_refs").into_iter().find(|p| p.ends_with(".envb")),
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

#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct WeatherLighting {
    daylight: bool,
    fog_exposure: Option<f32>,
}

fn lighting_of(index: &toml::Table, territory: &str) -> BTreeMap<u32, WeatherLighting> {
    let rows = index.get("territory").and_then(|v| v.get(territory))
        .and_then(|t| t.get("weather")).and_then(|w| w.get("lighting")).and_then(toml::Value::as_table);
    rows.into_iter().flatten().filter_map(|(key, row)| {
        let daylight = row.get("daylight").and_then(toml::Value::as_bool).unwrap_or(false);
        // The game clamps its runtime exposure S to this interval. Leave the
        // engine default alone unless the pack supplies a measured value.
        let fog_exposure = row.get("fog_exposure")
            .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|n| n as f64)))
            .filter(|s| (0.1..=2.0).contains(s)).map(|s| s as f32);
        Some((key.parse().ok()?, WeatherLighting { daylight, fog_exposure }))
    }).collect()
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
    let Some(st) = st else { return };
    let a = &mut *arena;
    if a.files.is_none() {
        a.bind_source(ArenaState::source_for(&opts.0.pack, st.pack.base_id.as_deref()), &mut bg_assets);
        a.weather_override = std::env::var("XIVSIM_WEATHER").ok().and_then(|v| v.trim().parse().ok());
        a.files = Some(Arc::new(PackGameFiles::new(&opts.0.pack, st.pack.base_id.as_deref())));
        a.index = st.pack.file("game/index.toml").and_then(|f| std::str::from_utf8(&f.bytes).ok().and_then(|s| s.parse::<toml::Table>().ok()));
        a.territory = st.pack.manifest.pack.territory.map(|t| t.to_string());
        if a.index.is_none() || a.territory.is_none() {
            info!("XIVSIM_ARENA none: the pack has no game/index.toml or no territory, placeholder floor kept");
        }
        if let (Some(i), Some(t)) = (&a.index, &a.territory) {
            a.lighting = lighting_of(i, t);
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
    let bc = support.map(|s| s.0.contains(CompressedImageFormats::BC)).unwrap_or(false);
    let Some(v) = &shown.view else {
        // Start the foreground room in parallel with the host's opening seek.
        // Respect borrowed opening rooms and explicit mid-phase room changes.
        if opts.0.net.is_none() && a.shown_phase.is_none() {
            if let Some((phase, time)) = st.opening() {
                let tick = (time * f64::from(xivsim_sim_core::TICK_HZ)).round() as u64;
                let room = a.orders.as_ref().and_then(|o| o.decor_phase(phase.index, tick)).unwrap_or(&phase.id).to_owned();
                a.start_load(&room, bc, &bg_assets, real.elapsed_secs_f64());
            }
        }
        return;
    };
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
    // Sample the room independently of the mechanic clock.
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
        let counts = (cpu.models.len(), cpu.materials.len(), cpu.textures.len());
        let warn = bg_assets.add(&mut cpu, &lighting, &mut buffers, &mut meshes, &mut images, &mut materials, &mut shafts, &mut vfogs, &mut waters);
        cpu.check_alternate_models(|path| bg_assets.models.get(path).is_some_and(|parts| !parts.is_empty()));
        #[cfg(feature = "memstat")]
        crate::memstat::event(&format!("arena {pid} converted"));
        super::bench::mark_last("arena_loaded_last");
        info!(
            "XIVSIM_ARENA loaded {pid}: {} nodes, {} BG instances ({} with IsVisible = 0, {} left out by hide_models), {} new models, {} new materials, {} new textures, {} lights ({} skipped: {:?}), ambient {}, LUT {}; read+parse {:.2} s, assets {:.0} ms",
            cpu.nodes.len(),
            cpu.bg_instances,
            cpu.invisible_instances,
            cpu.hidden_by_plan,
            counts.0,
            counts.1,
            counts.2,
            cpu.lights.len(),
            cpu.skipped_lights.len(),
            cpu.skipped_lights.iter().map(|(_, s)| *s).collect::<BTreeSet<_>>(),
            cpu.sh.is_some(),
            cpu.lut.as_ref().map(|l| l.len()).unwrap_or(0),
            read_s,
            t1.elapsed().as_secs_f64() * 1000.0
        );
        for w in std::mem::take(&mut cpu.warnings).into_iter().chain(warn) {
            warn!("XIVSIM_ARENA {pid}: {w}");
        }
        if cpu.nodes.iter().any(|n| n.model.as_ref().is_some_and(|m| bg_assets.models.get(m).is_some_and(|p| !p.is_empty()))) {
            a.plans.insert(pid.clone(), Arc::new(plan));
            a.trees.insert(pid, cpu);
        } else {
            warn!("XIVSIM_ARENA {pid}: nothing drawable, placeholder floor kept");
            a.none.insert(pid);
        }
    }

    // phase change: the previous arena goes now
    let mut previous = None;
    if a.shown_phase != phase {
        if let Some(r) = a.root.take() {
            previous = a.shown_phase.take();
            commands.entity(r).despawn();
        }
        a.anim = None;
        a.shown_phase = phase.clone();
    }

    // Sample the placed objects from the view even on a direct start, pause or
    // rewind. The colour transition is continuous, the visibility track is not.
    let weather = a.weather_override.or_else(|| v.weather.map(|w| w.id));
    if let Some(tree) = phase.as_ref().and_then(|p| a.trees.get_mut(p)) {
        tree.select_weather(weather);
    }
    if let Some(pid) = phase.as_ref().filter(|_| a.root.is_none()) {
        if let Some(tree) = a.trees.get(pid) {
            let off = offset();
            let arena_def = st.defs.phases.iter().find(|p| &p.id == pid).map(|p| p.arena).unwrap_or(st.defs.arena);
            a.decor_shape = Some(arena_def.shape);
            let c = to_world(arena_def.center, 0.0);
            a.decor_center = Vec2::new(c.x, c.z);
            let (root, empty) = bg::spawn_tree(&mut commands, tree, &mut bg_assets, off, [arena_def.center.x as f32, arena_def.center.z as f32]);
            bg::warm_hidden(&mut commands, root, tree, &bg_assets, &mut meshes);
            let old = previous.as_ref().and_then(|id| a.trees.get(id));
            let cube_changed = lighting.set(tree, old, off.to_array(), &mut buffers, &mut images);
            if let Some(mut ml) = model_lighting {
                if cube_changed && tree.env_cube.is_some() {
                    ml.env_revision = ml.env_revision.wrapping_add(1);
                }
                // the characters read the level's own environment cube (the one `lighting.set` just bound for the decor)
                let env = tree.env_cube.is_some().then(|| lighting.env.clone());
                fill_model_lighting(&mut ml, tree, off, Some(c + Vec3::Y), env);
            }
            info!("XIVSIM_ARENA shown {pid}: {} nodes, {} instances without a drawable mesh, {} lights", tree.nodes.len(), empty, tree.lights.len());
            a.anim = a.plans.get(pid).map(|p| anim::AnimRun::new(root, tree, p.clone()));
            a.root = Some(root);
        }
    }
    // Preload the next explicit room and the phase's own level for an opening in a borrowed room.
    let next = a.upcoming_room(v.phase, v.phase_tick).map(str::to_owned);
    for pid in phase.iter().chain(next.iter()).chain(sim_phase.iter()) {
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

/// Apply weather and nested group visibility together, after this frame's
/// timeline orders. A hidden group must not keep lighting the party.
fn sync_lights(
    mut arena: ResMut<ArenaState>,
    mut lighting: ResMut<LevelLighting>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    models: Option<ResMut<xivsim_render::model::ModelLighting>>,
) {
    let a = &mut *arena;
    let (Some(pid), Some(anim)) = (&a.shown_phase, &a.anim) else { return };
    let Some(tree) = a.trees.get_mut(pid) else { return };
    if tree.select_lights(&anim.shown_hidden, &anim.object_visibility) {
        let off = offset().to_array();
        lighting.set_lights(tree, off, &mut buffers);
        if let Some(mut ml) = models {
            ml.set_level_lights(tree, off);
        }
        info!("XIVSIM_ARENA {pid}: {} active lights", tree.lights.len());
    }
}

/// Shared ingredients of a preview and a fight, both expressed in world space.
/// A pack without a complete light map keeps the standalone fallback.
pub(super) fn fill_model_lighting(ml: &mut xivsim_render::model::ModelLighting, tree: &CpuArena, offset: Vec3, centre: Option<Vec3>, env: Option<Handle<Image>>) {
    ml.env = env;
    let camera = if tree.weather.reduced_camera_light { 0.15 } else { 0.75 };
    ml.camera_diffuse = camera;
    ml.camera_specular = camera;
    if let Some(sh) = &tree.sh {
        ml.sh = sh.map(|c| [c[0], c[1], c[2], c[3]]);
    }
    ml.set_level_lights(tree, offset.to_array());
    ml.set_directional(tree.weather.directional, centre);
}

/// The weather can change without loading a new room. Resolve its light after
/// the fight updated the ENVB key, while keeping the level's static light grid.
fn update_daylight(
    arena: Res<ArenaState>,
    scene: Option<Res<xivsim_render::VfxScene>>,
    mut level: ResMut<LevelLighting>,
    models: Option<ResMut<xivsim_render::model::ModelLighting>>,
) {
    let Some(scene) = scene.filter(|_| arena.root.is_some()) else { return };
    let w = &level.weather;
    let profile = arena.lighting.get(&scene.env.id).copied().unwrap_or_default();
    static DAYLIGHT: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    // The unoccluded sun overexposes other rooms. Allow only the weathers
    // selected in the index, with a diagnostic override for fixed-camera runs.
    let on = DAYLIGHT.get_or_init(|| match std::env::var("XIVSIM_DAYLIGHT").as_deref() {
        Ok("1") => Some(true),
        Ok("0") => Some(false),
        _ => None,
    }).unwrap_or(profile.daylight);
    let sun = w.time.zip(scene.env.light)
        .filter(|_| w.sky_visible && on && bg::sun::SunMode::get().off)
        .map(|(time, light)| bg::daylight::source(time, w.tilt, light))
        .filter(|s| s.colour.iter().any(|&v| v > 0.0));
    if w.directional == sun && w.fog_exposure == profile.fog_exposure {
        return;
    }
    info!("XIVSIM_ARENA directional weather {} time {:?} tilt {}: {:?}", scene.env.id, w.time, w.tilt, sun);
    level.weather.directional = sun;
    level.weather.fog_exposure = profile.fog_exposure;
    level.weather.directional_shadows = sun.is_some();
    if let Some(mut ml) = models {
        ml.set_directional(sun, Some(Vec3::new(arena.decor_center.x, 1.0, arena.decor_center.y)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_reset_keeps_only_the_full_archives_assets_until_the_source_changes() {
        let mut world = World::new();
        let key = Some(("dsr".to_owned(), 3));
        let mut arena = ArenaState { source: key.clone(), shown_phase: Some("p3".into()), ..default() };
        arena.trees.insert("p3".into(), CpuArena::default());
        arena.loading = Some(("p4".into(), Arc::default(), 0.0));
        arena.none.insert("absent".into());
        world.insert_resource(arena);
        world.init_resource::<BgAssets>();
        world.resource_mut::<BgAssets>().textures.insert("floor.tex".into(), Handle::default());
        reset(&mut world);
        let mut arena = world.remove_resource::<ArenaState>().unwrap();
        let mut assets = world.resource_mut::<BgAssets>();
        assert_eq!(arena.decor_phase(), None);
        assert!(arena.none.is_empty());
        arena.bind_source(key, &mut assets);
        assert_eq!(arena.loading.as_ref().unwrap().0, "p4");
        assert!(arena.trees.contains_key("p3"));
        assert!(assets.textures.contains_key("floor.tex"));
        arena.bind_source(Some(("dsr".into(), 4)), &mut assets);
        assert!(arena.loading.is_none());
        assert!(arena.trees.is_empty() && assets.textures.is_empty());
        arena.trees.insert("p1".into(), CpuArena::default());
        arena.bind_source(Some(("tea".into(), 4)), &mut assets);
        assert!(arena.trees.is_empty());
    }

    #[test]
    fn another_room_loading_cannot_release_a_pending_floor_or_block_a_placeholder() {
        let mut state = ArenaState { shown_phase: Some("p3".into()), loading: Some(("p2".into(), Arc::default(), 0.0)), ..default() };
        assert!(state.busy());
        state.none.insert("p3".into());
        assert!(!state.busy());
    }

    #[test]
    fn outdoor_lighting_is_scoped_to_one_territory_and_weather() {
        let idx = r#"
[territory."968".weather.lighting."2"]
daylight = true
fog_exposure = 1.05
[territory."968".weather.lighting."3"]
fog_exposure = 99
"#.parse().unwrap();
        let lighting = lighting_of(&idx, "968");
        assert_eq!(lighting[&2], WeatherLighting { daylight: true, fog_exposure: Some(1.05) });
        assert_eq!(lighting[&3], WeatherLighting::default());
        assert!(!lighting.contains_key(&66));
        assert!(lighting_of(&idx, "887").is_empty());
    }

    #[test]
    fn plan_from_the_index_layout() {
        let idx: toml::Table = r#"
[territory."887"]
lgb = ["bg/x/level/bg.lgb", "bg/x/level/vfx.lgb"]
ambient = ["bg/x/level/envl/a.amb"]
lvb = "bg/x/level/x.lvb"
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
        assert_eq!(p.lvb.as_deref(), Some("bg/x/level/x.lvb"));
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
