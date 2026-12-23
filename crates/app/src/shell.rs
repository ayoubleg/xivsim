//! One window, one app, several screens: the home board and the fight (docs/tech/ui.md "Écrans").
//!
//! [`Screen`] says which one is shown. A change is asked with [`Goto`] and applied between two frames by [`transition`]:
//! the screen that goes away is torn down (its entities despawned, its resources and its systems reset), the next one is
//! built. The command line (`--pack`, `--phase`, `--full-pull`, `--shot`...) still starts straight in the fight
//! ([`Start::Fight`]); with none of them the app starts on the home board ([`Start::Home`]).
//!
//! The fight's systems live in their own schedules ([`FightUpdate`], [`FightPost`]) that are built when the fight starts
//! and dropped when it ends: a system's `Local` state (what a panel last drew, the cached entities of a list...) is
//! therefore born again with every fight, nothing of the previous one can leak into the next. Entities are cleaned by
//! comparison with the ones that existed before the first screen ([`Persistent`]: the window, the kit's tooltip, hint
//! bar and focus frame, the FPS counter).

use std::collections::HashSet;

use bevy::ecs::observer::Observer;
use bevy::ecs::resource::IsResource;
use bevy::ecs::schedule::{ScheduleConfigs, ScheduleLabel, Schedules};
use bevy::ecs::system::ScheduleSystem;
use bevy::prelude::*;
use bevy::window::{Monitor, PresentMode};

use crate::game::args::GameArgs;
use crate::ui::kit::{self, input::KeyboardOwner, Hints};
use crate::ui::settings::{self, Dirty, UiSettings};

/// The screen that is shown.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Home,
    Fight,
    /// the character creator (native only: it reads the player's game folder)
    #[cfg(not(target_arch = "wasm32"))]
    Creator,
}

/// How the app starts.
pub enum Start {
    Home,
    Fight(Box<GameArgs>),
}

/// Where a relay session that ended leaves the home board: the reason (`ui-net-err-<token>`) and what its fields hold.
#[derive(Clone, Debug, Default)]
pub struct MpBack {
    pub token: String,
    pub nick: String,
    pub server: String,
    pub code: String,
}

/// The screen asked for.
pub enum Next {
    Home(Option<MpBack>),
    Fight(Box<GameArgs>),
    #[cfg(not(target_arch = "wasm32"))]
    Creator,
}

/// A change of screen asked by a system, applied at the start of the next frame (see [`transition`]).
#[derive(Resource, Default)]
pub struct Goto(pub Option<Next>);

/// Entities that outlive the screens.
#[derive(Resource, Default)]
pub struct Persistent(HashSet<Entity>);

/// Run when the fight starts, once its resources exist (camera, overlay, loading, keyboard mode).
#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct FightEnter;

/// Run when the home board is shown.
#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct HomeEnter;

/// The fight's systems of `Update` (rebuilt for every fight).
#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct FightUpdate;

/// The fight's systems of `PostUpdate`, before the UI layout (rebuilt for every fight).
#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct FightPost;

/// Run when the character creator is shown.
#[cfg(not(target_arch = "wasm32"))]
#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct CreatorEnter;

/// Run when the lobby scene is built (the fight's world behind the home board, `game::backdrop`).
#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct SceneEnter;

/// The lobby scene's systems of `Update`: the fight's world without its interface and its input (rebuilt for every scene).
#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct SceneUpdate;

type Configs = ScheduleConfigs<ScheduleSystem>;
type Builder = Box<dyn Fn() -> Configs + Send + Sync>;

/// Where a registered system runs: in the fight and in the lobby scene (the world of the fight), in the fight only (its
/// interface, input and report), or in the lobby scene only.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Both,
    Fight,
    Scene,
}

#[derive(Resource, Default)]
struct Builders {
    update: Vec<(Kind, Builder)>,
    post: Vec<(Kind, Builder)>,
    /// systems registered now belong to the fight's interface: they run in the fight only
    ui: bool,
}

/// Registration of the fight's systems: `f` builds the systems again for every fight.
pub trait FightApp {
    fn fight_update(&mut self, f: impl Fn() -> Configs + Send + Sync + 'static) -> &mut Self;
    fn fight_post(&mut self, f: impl Fn() -> Configs + Send + Sync + 'static) -> &mut Self;
    /// A system of the fight that the lobby scene does not run (input, report).
    fn fight_only_update(&mut self, f: impl Fn() -> Configs + Send + Sync + 'static) -> &mut Self;
    /// A system of the lobby scene that the fight does not run.
    fn scene_update(&mut self, f: impl Fn() -> Configs + Send + Sync + 'static) -> &mut Self;
    /// Until the next call with `false`, what `fight_update` / `fight_post` register is the fight's interface: the lobby
    /// scene does not run it.
    fn interface_scope(&mut self, on: bool) -> &mut Self;
}

impl FightApp for App {
    fn fight_update(&mut self, f: impl Fn() -> Configs + Send + Sync + 'static) -> &mut Self {
        let mut b = self.world_mut().get_resource_or_insert_with(Builders::default);
        let kind = if b.ui { Kind::Fight } else { Kind::Both };
        b.update.push((kind, Box::new(f)));
        self
    }

    fn fight_post(&mut self, f: impl Fn() -> Configs + Send + Sync + 'static) -> &mut Self {
        let mut b = self.world_mut().get_resource_or_insert_with(Builders::default);
        let kind = if b.ui { Kind::Fight } else { Kind::Both };
        b.post.push((kind, Box::new(f)));
        self
    }

    fn fight_only_update(&mut self, f: impl Fn() -> Configs + Send + Sync + 'static) -> &mut Self {
        self.world_mut().get_resource_or_insert_with(Builders::default).update.push((Kind::Fight, Box::new(f)));
        self
    }

    fn scene_update(&mut self, f: impl Fn() -> Configs + Send + Sync + 'static) -> &mut Self {
        self.world_mut().get_resource_or_insert_with(Builders::default).update.push((Kind::Scene, Box::new(f)));
        self
    }

    fn interface_scope(&mut self, on: bool) -> &mut Self {
        self.world_mut().get_resource_or_insert_with(Builders::default).ui = on;
        self
    }
}

/// The lobby scene's `Update` systems, as new instances (nothing is left of the last scene in their `Local`s).
pub fn build_scene_schedule(world: &mut World) {
    world.resource_scope(|world: &mut World, builders: Mut<Builders>| {
        let mut update = Schedule::new(SceneUpdate);
        for (kind, b) in &builders.update {
            if *kind != Kind::Fight {
                update.add_systems(b());
            }
        }
        world.resource_mut::<Schedules>().insert(update);
    });
}

/// The lobby scene is gone: its schedule goes.
pub fn drop_scene_schedule(world: &mut World) {
    world.resource_mut::<Schedules>().remove(SceneUpdate);
}

/// The entities that outlive the screens (the window, the kit's tooltip, hint bar and focus frame...).
pub fn persistent(world: &World) -> HashSet<Entity> {
    world.resource::<Persistent>().0.clone()
}

/// Run condition of the home board's systems.
pub fn on_home(screen: Res<Screen>) -> bool {
    *screen == Screen::Home
}

/// Run condition of the fight's systems that live in the normal schedules.
pub fn in_fight(screen: Res<Screen>) -> bool {
    *screen == Screen::Fight
}

/// Only the synchronous worker pool shares the frame budget with the render
/// thread. The I/O limit can be reduced independently to compare scene loading. Zero restores
/// Bevy's automatic sizing for comparisons on high core count CPUs.
fn frame_workers() -> bevy::app::TaskPoolPlugin {
    let pools = bevy::app::TaskPoolPlugin::default();
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut pools = pools;
        // Terrain parsing and shader compilation share this pool. Leave most
        // cores to the OS, file reads and frame work on smaller machines.
        pools.task_pool_options.async_compute.max_threads = 12;
        pools.task_pool_options.async_compute.percent = 0.375;
        let limit = std::env::var("XIVSIM_COMPUTE_THREADS").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(8);
        if limit != 0 {
            pools.task_pool_options.compute.max_threads = limit;
        }
        if let Ok(limit) = std::env::var("XIVSIM_IO_THREADS").unwrap_or_default().parse::<usize>() {
            let io = &mut pools.task_pool_options.io;
            if limit > 0 {
                io.max_threads = limit.min(io.max_threads);
            }
        }
        pools
    }
    #[cfg(target_arch = "wasm32")]
    pools
}

/// Builds and runs the app.
pub fn run(start: Start) -> AppExit {
    let raw = crate::game::args::raw_args();
    let get = |k: &str| raw.iter().position(|a| a == k).and_then(|i| raw.get(i + 1)).cloned();
    let (w, h) = match &start {
        Start::Fight(a) => (a.width, a.height),
        Start::Home => get("--size").and_then(|s| s.split_once('x').map(|(a, b)| (a.parse().unwrap_or(1440), b.parse().unwrap_or(900)))).unwrap_or((1440, 900)),
    };
    let mut s = if raw.iter().any(|a| a == "--no-ui-save") { UiSettings::default() } else { settings::load() };
    // `--lang` forces the language of this run (capture aid in a fight: the saved language otherwise wins)
    if let Some(l) = get("--lang") {
        s.lang = l;
    }
    if let Start::Fight(a) = &start {
        if s.lang.is_empty() {
            s.lang = a.lang.clone();
        }
    }
    if s.lang.is_empty() {
        s.lang = "en".into();
    }
    // capture aid: `--ui-scale <percent>` (50..200) forces the interface scale setting for this run; `settings::flush` then
    // writes nothing, so the user's `settings.json` is left alone
    if let Some(v) = get("--ui-scale").and_then(|v| v.parse::<f32>().ok()) {
        s.scale = (v / 100.0).clamp(0.5, 2.0);
    }
    // capture aid: `--ui-theme <id>` forces the interface theme for this run (`kit::theme::THEMES`)
    if let Some(t) = get("--ui-theme") {
        s.theme = t;
    }
    // capture / bench aid: `--ui-quality <0..2>` forces the graphics quality of this run (video.rs `QUALITIES`)
    if let Some(q) = get("--ui-quality").and_then(|v| v.parse::<u8>().ok()) {
        crate::ui::video::apply_preset(&mut s, q.min(2));
    }
    // measurement aid: `XIVSIM_GFX=...` sets fine graphics settings for this run (video.rs `env_override`)
    crate::ui::video::env_override(&mut s);
    // The menu must describe the room actually shown on a direct launch.
    if let Some(decor) = get("--decor") {
        s.decor_arena = decor == "arena";
        s.quality = crate::ui::video::detect_preset(&s);
    }
    crate::game::bench::mark("app_build_start");
    let theme = kit::Theme::by_id(&s.theme);
    theme.activate();
    let lang = s.lang.clone();
    let mut app = App::new();
    app.add_plugins(crate::default_plugins().set(frame_workers()).set(WindowPlugin {
        primary_window: Some(crate::game::args::window(Window {
            title: "xivsim".into(),
            present_mode: PresentMode::AutoNoVsync,
            desired_maximum_frame_latency: crate::ui::video::frame_latency(&s),
            resolution: crate::ui::resolution(w, h),
            canvas: Some("#xivsim".into()),
            fit_canvas_to_parent: true,
            ..default()
        })),
        ..default()
    }))
    .add_plugins((kit::KitPlugin { lang }, crate::ui::video::VideoPlugin, crate::ui::audiomenu::AudioMenuPlugin))
    .insert_resource(ClearColor(kit::theme::hex(0x0d0e11)));
    #[cfg(not(target_arch = "wasm32"))]
    app.add_plugins((crate::ui::gamefiles::GameFilesPlugin, crate::ui::picker::PickerPlugin));
    app.insert_resource(s)
    .insert_resource(theme)
    .insert_resource(Screen::Home)
    .init_resource::<Goto>()
    .init_resource::<Persistent>()
    .init_resource::<Builders>()
    .init_resource::<Dirty>()
    .insert_resource(StartSpec(Some(start)))
    .add_systems(Startup, crate::game::fonts::setup)
    .add_systems(PostStartup, first_screen)
    .add_systems(PreUpdate, transition)
    .add_systems(Update, (settings::apply_scale, run_fight_update))
    .add_systems(PostUpdate, run_fight_post.before(bevy::ui::UiSystems::Prepare))
    .add_systems(Last, settings::flush);
    // measurement mode: an unfocused window is not slowed to 60 Hz (`args::bench_uncapped`)
    #[cfg(not(target_arch = "wasm32"))]
    if crate::game::args::bench_uncapped() {
        app.insert_resource(bevy::winit::WinitSettings::continuous());
    }
    // in a browser, quitting only stops the app: the tab has to be closed
    #[cfg(target_arch = "wasm32")]
    app.add_systems(Last, close_tab.after(settings::flush));
    #[cfg(not(target_arch = "wasm32"))]
    if std::env::var_os("XIVSIM_IO_PROBE").is_some() {
        app.add_systems(Last, crate::game::bench::loading_frames);
    }
    #[cfg(feature = "memstat")]
    app.add_plugins(crate::memstat::MemStat);
    // the home board (its resources and systems, gated by the screen)
    crate::ui::home::install(&mut app);
    // the character creator (native: it reads the player's game folder)
    #[cfg(not(target_arch = "wasm32"))]
    crate::ui::creator::install(&mut app);
    // the fight: its resources now, its systems every time a fight starts
    crate::game::install(&mut app);
    crate::game::bench::mark("app_run");
    app.run()
}

/// On the website (/play/), "Quit" closes the tab the sim was opened in; a tab the browser refuses to close goes back
/// to the site's front page.
#[cfg(target_arch = "wasm32")]
fn close_tab(mut exits: MessageReader<AppExit>) {
    if exits.read().next().is_none() {
        return;
    }
    let Some(window) = web_sys::window() else { return };
    if !window.location().pathname().is_ok_and(|p| p.starts_with("/play/")) {
        return;
    }
    let _ = window.close();
    if !window.closed().unwrap_or(false) {
        let _ = window.location().assign("/");
    }
}

#[derive(Resource)]
struct StartSpec(Option<Start>);

/// After the plugins' own startup: what exists now stays, then the first screen is built.
fn first_screen(world: &mut World) {
    let keep: HashSet<Entity> = world.query::<Entity>().iter(world).collect();
    world.resource_mut::<Persistent>().0 = keep;
    let Some(start) = world.resource_mut::<StartSpec>().0.take() else { return };
    // capture aid: `--creator` opens the character creator straight away (native)
    #[cfg(not(target_arch = "wasm32"))]
    let creator_first = matches!(start, Start::Home) && crate::game::args::raw_args().iter().any(|a| a == "--creator");
    world.resource_mut::<Goto>().0 = Some(match start {
        #[cfg(not(target_arch = "wasm32"))]
        Start::Home if creator_first => Next::Creator,
        Start::Home => Next::Home(None),
        Start::Fight(a) => Next::Fight(a),
    });
    transition(world);
}

fn run_fight_update(world: &mut World) {
    if *world.resource::<Screen>() == Screen::Fight {
        let _ = world.try_run_schedule(FightUpdate);
    }
}

fn run_fight_post(world: &mut World) {
    if *world.resource::<Screen>() == Screen::Fight {
        let _ = world.try_run_schedule(FightPost);
    }
}

/// Applies the screen change asked for, if any: tears the current screen down, builds the next one.
pub fn transition(world: &mut World) {
    let Some(next) = world.resource_mut::<Goto>().0.take() else { return };
    if world.get_resource::<ScreenBuilt>().is_some() {
        exit_screen(world);
        #[cfg(not(target_arch = "wasm32"))]
        kit::script::advance(world);
    } else {
        world.insert_resource(ScreenBuilt);
    }
    // a key pressed or a button activated on the old screen must not act on the new one (nor on entities that are gone)
    world.resource_mut::<ButtonInput<KeyCode>>().clear();
    world.resource_mut::<ButtonInput<MouseButton>>().clear();
    world.resource_mut::<Messages<kit::Activate>>().clear();
    world.resource_mut::<Messages<kit::DragMsg>>().clear();
    world.resource_mut::<Messages<kit::StepMsg>>().clear();
    world.resource_mut::<Messages<kit::NavMsg>>().clear();
    world.resource_mut::<Messages<kit::PickMsg>>().clear();
    match next {
        Next::Home(back) => enter_home(world, back),
        Next::Fight(a) => enter_fight(world, *a),
        #[cfg(not(target_arch = "wasm32"))]
        Next::Creator => enter_creator(world),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn enter_creator(world: &mut World) {
    info!("XIVSIM_SCREEN creator");
    world.insert_resource(Screen::Creator);
    world.insert_resource(ClearColor(kit::theme::hex(0x0d0e11)));
    crate::ui::creator::before_enter(world);
    world.run_schedule(CreatorEnter);
}

/// A screen was built at least once (the first one has nothing to tear down).
#[derive(Resource)]
struct ScreenBuilt;

fn enter_home(world: &mut World, back: Option<MpBack>) {
    info!("XIVSIM_SCREEN home");
    world.insert_resource(Screen::Home);
    world.insert_resource(ClearColor(kit::theme::hex(0x0d0e11)));
    crate::ui::home::before_enter(world, back);
    world.run_schedule(HomeEnter);
}

fn enter_fight(world: &mut World, a: GameArgs) {
    info!("XIVSIM_SCREEN fight pack {} phase {:?} select {:?}", a.pack, a.phase, a.select);
    world.insert_resource(Screen::Fight);
    world.insert_resource(ClearColor(Color::BLACK));
    crate::game::before_enter(world, a);
    // the fight's systems, new instances: nothing is left of the last fight in them
    world.resource_scope(|world: &mut World, builders: Mut<Builders>| {
        let mut schedules = world.resource_mut::<Schedules>();
        let mut update = Schedule::new(FightUpdate);
        for (kind, b) in &builders.update {
            if *kind != Kind::Scene {
                update.add_systems(b());
            }
        }
        schedules.insert(update);
        let mut post = Schedule::new(FightPost);
        for (_, b) in &builders.post {
            post.add_systems(b());
        }
        schedules.insert(post);
    });
    world.run_schedule(FightEnter);
}

fn exit_screen(world: &mut World) {
    match *world.resource::<Screen>() {
        Screen::Home => info!("XIVSIM_SCREEN leaving home"),
        #[cfg(not(target_arch = "wasm32"))]
        Screen::Creator => {
            info!("XIVSIM_SCREEN leaving creator");
            crate::ui::creator::leave(world);
        }
        Screen::Fight => {
            info!("XIVSIM_SCREEN leaving fight");
            let mut schedules = world.resource_mut::<Schedules>();
            schedules.remove(FightUpdate);
            schedules.remove(FightPost);
        }
    }
    despawn_scene(world);
    if *world.resource::<Screen>() == Screen::Fight {
        crate::game::reset(world);
    } else if crate::game::backdrop::end(world) {
        // the home board leaves with the lobby scene's world still built: it goes too, the fight starts from a clean one
        info!("XIVSIM_SCREEN lobby scene ended");
    }
    // what pointed at the entities that are gone
    let mut pointer = world.resource_mut::<kit::input::Pointer>();
    pointer.hovered = None;
    pointer.pressed = None;
    world.insert_resource(kit::input::Focus::default());
    world.insert_resource(kit::DropState::default());
    world.insert_resource(Hints::default());
    *world.resource_mut::<KeyboardOwner>() = KeyboardOwner::default();
}

/// Every entity that is not one of the [`Persistent`] ones (nor a window, a monitor, an observer or a resource, which
/// belong to the engine), with its children.
fn despawn_scene(world: &mut World) {
    // The FFXIV skin attaches its image nodes after the startup snapshot. The
    // persistent text (notably the FPS counter) still references those images
    // on the next screen. Keep only the attached decoration, never stale IDs
    // from a previous theme or ordinary screen content under a shared root.
    let mut keep = persistent(world);
    let mut pending: Vec<_> = keep.iter().copied().collect();
    while let Some(parent) = pending.pop() {
        if let Some(children) = world.get::<Children>(parent) {
            for child in children.iter() {
                if world.get::<kit::gameskin::DecoNode>(child).is_some() && keep.insert(child) {
                    pending.push(child);
                }
            }
        }
    }
    let mut q = world.query_filtered::<(Entity, Option<&ChildOf>), (Without<Window>, Without<Monitor>, Without<Observer>, Without<IsResource>)>();
    let doomed: Vec<(Entity, Option<Entity>)> = q.iter(world).filter(|(e, _)| !keep.contains(e)).map(|(e, p)| (e, p.map(|p| p.parent()))).collect();
    let all: HashSet<Entity> = doomed.iter().map(|(e, _)| *e).collect();
    // the roots of what goes: their children follow them
    let roots: Vec<Entity> = doomed.iter().filter(|(_, p)| p.is_none_or(|p| !all.contains(&p))).map(|(e, _)| *e).collect();
    let n = all.len();
    for e in roots {
        let _ = world.try_despawn(e);
    }
    let left = world.query::<Entity>().iter(world).count();
    info!("XIVSIM_SCREEN despawned {n} entities, {left} left");
}

#[cfg(test)]
mod tests {
    use super::*;
    use kit::gameskin::DecoNode;

    #[test]
    fn screen_transitions_preserve_late_game_font_images_only_on_persistent_widgets() {
        let mut world = World::new();
        let counter = world.spawn_empty().id();
        world.insert_resource(Persistent(HashSet::from([counter])));
        let bitmap = world.spawn((DecoNode, ChildOf(counter))).id();
        let piece = world.spawn((DecoNode, ChildOf(bitmap))).id();
        let transient = world.spawn(ChildOf(counter)).id();
        let transient_bitmap = world.spawn((DecoNode, ChildOf(transient))).id();
        despawn_scene(&mut world);
        assert!(world.get_entity(piece).is_ok());
        assert!(world.get_entity(transient).is_err());
        assert!(world.get_entity(transient_bitmap).is_err());
        world.despawn(bitmap);
        let replacement = world.spawn((DecoNode, ChildOf(counter))).id();
        despawn_scene(&mut world);
        assert!(world.get_entity(replacement).is_ok());
        assert_eq!(persistent(&world), HashSet::from([counter]));
    }
}
