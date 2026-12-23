//! Playable fight (`xivsim --phase N ...`): the pack's logic runs in a solo session (host + local client, 04 §1),
//! drawn with placeholder visuals from the client's view only. See docs/tech/app-game.md.
//!
//! Frame order (one chain in `Update`): boot (mount the pack, start the session) -> input (camera rig, PlayerCommands
//! into the outbox) -> session (outbox to the client, host/client poll, interpolated view) -> scene sync (entities
//! mirror the view lists: whatever leaves the view is despawned the same frame) -> camera -> screen tags -> overlay ->
//! screenshots / frame stats / exit.

pub mod actors;
pub mod arena;
pub mod args;
mod audio;
pub mod backdrop;
pub mod bench;
pub(crate) mod control;
pub mod fonts;
pub mod fx;
/// The installed game as the last-rank source of the pack's game files (option, off by default).
#[cfg(not(target_arch = "wasm32"))]
pub mod gamedir_source;
#[cfg(not(target_arch = "wasm32"))]
pub mod embedded;
pub mod load;
pub mod net;
pub(crate) mod overlay;
#[cfg(target_arch = "wasm32")]
mod pace;
pub(crate) mod party;
mod placeholders;
mod scene;
pub mod shapes;
pub mod skinshare;
pub mod solo;
pub mod webio;
#[cfg(target_arch = "wasm32")]
mod web_sqpack;
#[cfg(target_arch = "wasm32")]
mod web_creator;
#[cfg(target_arch = "wasm32")]
pub(crate) mod web_preview;
#[cfg(target_arch = "wasm32")]
#[path = "../ui/creator/camera.rs"]
pub(crate) mod preview_camera;
pub(crate) mod studio;

use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use xivsim_pack::i18n::{LocaleSet, Localizer};
use xivsim_pack::Pack;
use xivsim_session::{HostCtl, RunRequest, TimeState};
use net::{NetInfo, NetRole};
#[cfg(not(target_arch = "wasm32"))]
use net::NetError;
use xivsim_sim_core::view::WorldView;
use xivsim_sim_core::{CommandKind, RunConfig, RunDefs, SimEvent, Slot, Text, TextArg};

use crate::shell::{FightApp, FightEnter, Goto, MpBack, Next, SceneEnter};
use args::GameArgs;
use solo::{Solo, Stage};

/// Engine interface texts (06-i18n.md: `crates/app/locales/<lang>.ftl`), compiled in (the web build has no folder).
pub(crate) const UI_FTL_EN: &str = include_str!("../../locales/en.ftl");

/// True when the command line (or the page URL) asks for the playable fight.
pub fn requested() -> bool {
    args::requested()
}

/// Static data of the client: its own copy of the pack (texts, theme, arena, NPC heights). Never sim state.
#[derive(Resource)]
pub struct Static {
    pub pack: Arc<Pack>,
    pub defs: RunDefs,
    pub loc: Localizer,
    pub lang: String,
    pub waymarks: Vec<Arc<[load::Waymark]>>,
    pub req: RunRequest,
    /// Host-confirmed job overrides. All HUDs resolve actions through the same job table as the simulation.
    pub personal_jobs: std::collections::BTreeMap<Slot, u8>,
    /// The job each seat's look decides when the fight has no explicit assignment.
    pub seat_jobs: actors::seat_jobs::SeatJobs,
}

impl Static {
    /// What to prepare before the session's first view, including the host's
    /// initial fast-forward in a full pull started at a later checkpoint.
    fn opening(&self) -> Option<(&xivsim_sim_core::defs::PhaseDef, f64)> {
        use xivsim_sim_core::RunMode;
        match &self.req.mode {
            RunMode::Mechanic { phase, mechanic } => {
                let (_, p) = self.defs.phase(phase)?;
                let (_, m) = p.mechanic(mechanic)?;
                Some((p, p.starts.get(m.start)?.t))
            }
            RunMode::Phase { phase, start } => {
                let (_, p) = self.defs.phase(phase)?;
                Some((p, p.start(start).map_or(0.0, |(_, s)| s.t)))
            }
            RunMode::FullPull => self.req.begin.as_ref().and_then(|(phase, start)| {
                let (_, p) = self.defs.phase(phase)?;
                Some((p, p.start(start)?.1.t))
            }).or_else(|| self.defs.phases.first().map(|p| (p, 0.0))),
        }
    }

    pub fn waymarks(&self, phase: u8) -> &[load::Waymark] {
        self.waymarks.get(phase as usize).map(AsRef::as_ref).unwrap_or_default()
    }

    fn new(pack: Arc<Pack>, req: RunRequest, lang: &str) -> Result<Static, String> {
        let mut defs = pack.run_defs(&req.strat).map_err(|d| d.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("\n"))?;
        pack.apply_jobs(&mut defs, req.options.get(xivsim_pack::PARTY_JOBS))?;
        let mut ui = LocaleSet::default();
        use crate::ui::kit::text::{UI_FTL_DE, UI_FTL_FR, UI_FTL_JA};
        for (l, src) in [("en", UI_FTL_EN), ("fr", UI_FTL_FR), ("de", UI_FTL_DE), ("ja", UI_FTL_JA)] {
            ui.add(l, &format!("app:locales/{l}.ftl"), src);
        }
        let loc = Localizer::new(&pack, Some(&ui)).map_err(|d| d.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("\n"))?;
        let waymarks = load::phase_waymarks(&pack, &req.strat, defs.phases.iter().map(|p| p.id.as_str()));
        Ok(Static { pack, defs, loc, lang: lang.to_string(), waymarks, req, personal_jobs: Default::default(), seat_jobs: Default::default() })
    }

    /// `ui-*` / pack message with arguments.
    pub fn tr(&self, key: &str, args: Vec<(&str, TextArg)>) -> String {
        self.loc.render(&self.lang, &Text::with(key, args))
    }

    pub fn text(&self, t: &Text) -> String {
        self.loc.render(&self.lang, t)
    }

    pub fn role_short(&self, s: Slot) -> String {
        self.tr(&format!("role-short-{}", s.key()), vec![])
    }
}

impl Static {
    /// The fight this window is built for.
    pub fn key(&self) -> FightKey {
        FightKey { pack: self.pack.id().to_string(), mode: self.req.mode.clone(), strat: self.req.strat.clone() }
    }
}

/// Which fight a window shows: the pack, the mode (phase / start point / mechanic) and the strat. The window is built
/// for one; when the session's differs (the host changed the fight, or did while this link was down) it is built again
/// for the new one, keeping the session.
#[derive(Clone, Debug, PartialEq)]
pub struct FightKey {
    pub pack: String,
    pub mode: xivsim_sim_core::RunMode,
    pub strat: String,
}

/// The fight the session says it plays: the announced change while it loads, else the run the client holds.
pub fn fight_key(c: &xivsim_session::Client) -> Option<FightKey> {
    if c.loading() {
        let f = c.fight()?;
        return Some(FightKey { pack: f.pack.id.clone(), mode: f.mode.clone(), strat: f.strat.clone() });
    }
    let (cfg, p) = (c.run_config()?, c.run_pack()?);
    Some(FightKey { pack: p.id.clone(), mode: cfg.mode.clone(), strat: cfg.strat.clone() })
}

/// What the window was built for (None until it knows: a guest before the host's run).
#[derive(Resource, Default)]
pub struct Have(pub Option<FightKey>);

/// Set by the session step when the window is torn down only to be built again for another fight: the session (and the
/// connection of every guest) goes through it, see [`Carried`].
#[derive(Resource, Default)]
pub struct Switch {
    keep: bool,
}

/// The session kept while the fight screen is built again for another fight (`reset` puts it here, `boot` takes it).
/// `pack` / `args`: what the host asked for (its pack is mounted already); a guest has neither and reads the pack from
/// the folder next to its own.
pub struct Carried {
    solo: Solo,
    pack: Option<Arc<Pack>>,
    args: Option<GameArgs>,
}

/// A guest that cannot take part in the fight the host moved to: it stays connected and waits (`ui::fight::changing`).
#[derive(Resource, Default, Clone, Debug)]
pub struct PackWait(pub Option<WaitInfo>);

#[derive(Clone, Debug)]
pub struct WaitInfo {
    /// the pack of the host's fight (its version)
    pub host: xivsim_session::PackVersion,
    /// the version this window holds of it, if it has the pack at all
    pub yours: Option<xivsim_session::PackVersion>,
}

/// The host's request from the pause menu: another fight for everyone (the pack is mounted already).
pub struct ChangeAsk {
    pub args: GameArgs,
    pub pack: Arc<Pack>,
    pub req: RunRequest,
}

/// The folder of pack `id` next to the folder of the pack `dir` (native: `packs/<id>`; web: `../packs/<id>`).
pub fn sibling_pack_dir(dir: &str, id: &str) -> String {
    let t = dir.trim_end_matches(['/', '\\']);
    // an archive: the archive `<id>.xpk` next to it
    if xivsim_pack::xpk::is_xpk_location(t) {
        let (parent, file) = match t.rfind(['/', '\\']) {
            Some(i) => (&t[..=i], &t[i + 1..]),
            None => ("", t),
        };
        return if file.eq_ignore_ascii_case(&format!("{id}.xpk")) { dir.to_string() } else { format!("{parent}{id}.xpk") };
    }
    match t.rfind(['/', '\\']) {
        Some(i) if &t[i + 1..] != id => format!("{}{id}", &t[..=i]),
        Some(_) => dir.to_string(),
        None if t == id => dir.to_string(),
        None => id.to_string(),
    }
}

/// Run options.
#[derive(Resource, Clone)]
pub struct Opts(pub GameArgs);

/// Boot state: pack loading (web: async), errors to show.
#[derive(Resource, Default)]
pub struct Boot {
    /// pack mounted by the async loader (web), picked up by `boot`
    inbox: Arc<Mutex<Option<Result<Pack, String>>>>,
    pub error: Option<String>,
    /// the mounted pack, kept while a relay connection is made / a guest waits for the host's run
    pack: Option<Arc<Pack>>,
    /// the host's static data, built before its relay connection completes
    pending: Option<Static>,
    /// connection to the relay in progress (native; a thread fills it)
    #[cfg(not(target_arch = "wasm32"))]
    link: Option<LinkInbox>,
    /// the browser's connection task was started
    #[cfg(target_arch = "wasm32")]
    link_started: bool,
}

#[cfg(not(target_arch = "wasm32"))]
type LinkInbox = Arc<Mutex<Option<Result<net::Linked, NetError>>>>;

/// What this frame shows: the client's interpolated view and session state, copied out of the (non-Send) session.
#[derive(Resource, Default)]
pub struct Shown {
    pub view: Option<WorldView>,
    /// host tick shown (fractional)
    pub tick: f64,
    pub time: Option<TimeState>,
    pub config: Option<RunConfig>,
    /// id of the run the session is on (changes with every attempt: Retry, new run)
    pub run_id: Option<u32>,
    pub stage: Option<Stage>,
    /// text of the last `EndSummary` event received (the line `xivsim-cli` prints as `END ...`)
    pub end_text: Option<String>,
    /// real seconds when the run was first seen ended
    pub ended_at: Option<f64>,
    /// session seat of the local client
    pub seat: Option<Slot>,
    /// events received this frame (in order), for the presentation layers (fx); cleared every frame
    pub events: Vec<xivsim_sim_core::StampedEvent>,
    /// the client's seek epoch (changes on every restore, 04 §4.2)
    pub seek_epoch: u32,
    /// the local client is the session's host (it may move time: pause, speed, seek), from the lobby
    pub is_host: bool,
    /// the local client holds the admin rights the host gave it (time control and member management, never the host's own)
    pub admin: bool,
    /// the relay session this window is in (None = solo fight)
    pub net: Option<NetInfo>,
    /// clients in the session (this one included), from the lobby
    pub peers: usize,
    /// nickname of the client sitting on each seat (Slot order), when it has one: the party list shows it
    pub seat_nicks: [Option<String>; 8],
    /// the session's player list (host first), for the pause menu; empty outside a lobby
    pub roster: Vec<net::Peer>,
    /// the run request of the NEXT attempt as the lobby shows it (training settings, pack options, tokens)
    pub next: Option<RunRequest>,
    /// the host changed the fight and the session waits for everybody to load it: no run is shown meanwhile
    pub loading: bool,
    /// party sign of each seat (Slot order, 0 = none): the board the host shares, or this window's own with an older host
    pub party_signs: [u8; 8],
}

impl Shown {
    /// This window may pause, rewind, speed up and retry for the whole session: the host (or a solo fight) and its admins.
    pub fn moves_time(&self) -> bool {
        self.is_host || self.admin
    }

    pub fn ended(&self) -> bool {
        self.view.as_ref().is_some_and(|v| !matches!(v.run_state, xivsim_sim_core::RunState::Running))
    }
}

/// Intentions of this frame, sent by the session step through the client (never applied to the sim directly).
#[derive(Resource, Default)]
pub struct Outbox {
    pub cmds: Vec<CommandKind>,
    pub ctl: Vec<HostCtl>,
    /// seat change asked this frame: Some(Some(s)) take seat s (human), Some(None) stand up (the bot resumes it)
    pub seat: Option<Option<Slot>>,
    /// the interface asks for what J does (take the followed seat / give the own seat back to the bot)
    pub toggle_seat: bool,
    /// J pressed with no seat and no followed seat: the interface shows a short hint
    pub follow_first: bool,
    /// host: the pause menu asks to move the whole session to another fight / phase / start point
    pub change: Option<ChangeAsk>,
    /// the multiplayer panel: the own nickname asked for (any client; the host checks it like a typed one)
    pub rename: Option<String>,
    /// party signs the modules of this window place now (kept from frame to frame, the client sends the changes)
    pub signs: [u8; 8],
}

/// The solo fight (and web host) starts paused until phase assets and graphics are ready, even with `--no-ui`.
#[derive(Resource, Default)]
pub struct LoadHold(pub bool);

impl LoadHold {
    pub fn release(&mut self, outbox: &mut Outbox) -> bool {
        if !std::mem::take(&mut self.0) {
            return false;
        }
        outbox.ctl.push(HostCtl::Resume);
        true
    }
}

/// CPU time of the session step and of the scene sync, for the frame report.
#[derive(Resource, Default)]
pub struct Costs {
    pub session_us: u64,
    pub sync_us: u64,
}

/// The fight's resources, and its systems (built again for every fight, `shell`). Nothing runs before [`before_enter`].
pub fn install(app: &mut App) {
    app.init_resource::<Boot>()
        .init_resource::<Shown>()
        .init_resource::<Outbox>()
        .init_resource::<LoadHold>()
        .init_resource::<Costs>()
        .init_resource::<Have>()
        .init_resource::<Switch>()
        .init_resource::<PackWait>()
        .init_resource::<control::Rig>()
        .add_systems(PostUpdate, control::mouse::confine)
        .init_resource::<scene::Drawn>()
        .init_resource::<scene::DebugDraw>()
        .init_resource::<placeholders::PhData>()
        .init_resource::<placeholders::PhDrawn>()
        .init_resource::<FrameStats>()
        .insert_resource(backdrop::Backdrop::from_args(&args::raw_args()))
        .add_systems(FightEnter, (start_loading, control::setup_camera, overlay::setup))
        .add_systems(SceneEnter, control::setup_camera)
        // An invitation can replace the preview as soon as the session's pack arrives.
        // Swap cameras and lights at the screen boundary, before Update queues any
        // deferred graphics commands against them (notably on their first frame).
        .add_systems(PreUpdate, backdrop::drive.after(crate::shell::transition).run_if(crate::shell::on_home))
        .fight_only_update(|| {
            (
                boot,
                control::read_input,
                session_step,
                scene::sync,
                placeholders::sync,
                control::place_camera,
                scene::place_tags,
                scene::report_fallbacks,
                overlay::update,
                shots,
                frame_stats,
            )
                .chain()
        })
        // the lobby scene (behind the home board, game/backdrop.rs): the same world, no input of the player, no interface
        .scene_update(|| {
            (
                boot,
                session_step,
                backdrop::time,
                scene::sync,
                placeholders::sync,
                control::place_camera,
                backdrop::camera,
                scene::place_tags,
                backdrop::hide,
                backdrop::shot,
                scene::report_fallbacks,
            )
                .chain()
        });
    // the installed game as the last-rank source of the game files (docs/tech/game-dir-source.md; off unless `--game-fallback`)
    #[cfg(not(target_arch = "wasm32"))]
    gamedir_source::install_if_requested(app);
    // game models on the entities (docs/tech/render-models.md)
    bench::register(app);
    // measurement switches (docs/tech/perf.md): `--read-seq` reads the model files one at a time, `--no-pace` keeps the frame rate while loading
    if args::raw_args().iter().any(|a| a == "--read-seq") {
        xivsim_render::model::load::READ_AHEAD_NOW.store(1, std::sync::atomic::Ordering::Relaxed);
    }
    #[cfg(target_arch = "wasm32")]
    pace::register(app, args::raw_args().iter().any(|a| a == "--no-pace"));
    // web: the loaders cut their decoding in slices (docs/tech/web.md, "Chargement sans tâche longue")
    #[cfg(target_arch = "wasm32")]
    let _ = xivsim_render::model::load::YIELD.set(|| Box::pin(webio::sleep_ms(0)));
    app.add_plugins(actors::ActorsPlugin);
    // the personal looks of the players, shared through the session (docs/tech/skin-share.md)
    app.add_plugins(skinshare::SkinSharePlugin);
    // the game's arena of the current phase, placeholder floor as fallback (docs/tech/arena.md)
    app.add_plugins(arena::ArenaPlugin);
    // game VFX driven by the view and its events (docs/tech/vfx-in-fight.md)
    fx::install(app);
    // sound effects, only when an audio pack sits next to the fight's pack (docs/tech/audio.md)
    audio::install(app);
    // the interface (docs/tech/ui.md): HUD, targeting, nameplates, timeline, debrief
    app.interface_scope(true).add_plugins(crate::ui::fight::FightUiPlugin).interface_scope(false);
    crate::plugin_ui::install(app);

}

/// The fight is about to start with these options.
pub fn before_enter(world: &mut World, a: GameArgs) {
    // `--decor` on the command line wins over the setting (as `ui::video::apply_decor` has it at start)
    if a.decor_arena_only {
        world.insert_resource(arena::Decor::from_flag(true));
    } else if args::raw_args().iter().any(|x| x == "--decor") {
        world.insert_resource(arena::Decor::from_flag(false));
    }
    #[cfg(not(target_arch = "wasm32"))]
    let a = GameArgs { pack: load::resolve_native(&a.pack), ..a };
    world.insert_resource(Opts(a));
}

/// The fight is over (the schedules are dropped, the entities despawned): its session, its static data, everything
/// it kept in resources goes, so that the next fight starts from the same state as the first.
pub fn reset(world: &mut World) {
    let keep = world.get_resource::<Switch>().is_some_and(|s| s.keep);
    let solo = world.remove_non_send::<Solo>();
    // the host's window is built again for another fight, not closed: its session goes with it
    if let (true, Some(mut solo)) = (keep, solo) {
        let (args, pack) = match solo.change.take() {
            Some((a, p)) => (Some(a), Some(p)),
            None => (None, None),
        };
        world.insert_non_send(Carried { solo, pack, args });
    }
    world.remove_resource::<Static>();
    world.remove_resource::<Opts>();
    reset_resource::<Have>(world);
    reset_resource::<Switch>(world);
    reset_resource::<PackWait>(world);
    reset_resource::<Boot>(world);
    reset_resource::<Shown>(world);
    reset_resource::<Outbox>(world);
    reset_resource::<LoadHold>(world);
    reset_resource::<Costs>(world);
    reset_resource::<control::Rig>(world);
    reset_resource::<scene::Drawn>(world);
    reset_resource::<scene::DebugDraw>(world);
    reset_resource::<placeholders::PhData>(world);
    reset_resource::<placeholders::PhDrawn>(world);
    reset_resource::<FrameStats>(world);
    actors::reset(world);
    skinshare::reset(world);
    arena::reset(world);
    fx::reset(world);
    audio::reset(world);
    crate::ui::fight::reset(world);
}

/// A resource that exists is put back to its initial value.
pub(crate) fn reset_resource<T: Resource + Default>(world: &mut World) {
    if world.contains_resource::<T>() {
        world.insert_resource(T::default());
    }
}

/// Native: mount the folder now. Web: download the logic files over HTTP (pack manifest), mounted by `boot`.
fn start_loading(opts: Res<Opts>, boot: Res<Boot>, carried: Option<NonSend<Carried>>, mut hold: ResMut<LoadHold>) {
    // FightEnter never runs for the menu preview. Native network sessions keep their own clock.
    hold.0 = opts.0.net.is_none();
    // the host's new fight was mounted when it asked for it
    if carried.is_some_and(|c| c.pack.is_some()) {
        return;
    }
    let dir = opts.0.pack.clone();
    let inbox = boot.inbox.clone();
    #[cfg(not(target_arch = "wasm32"))]
    {
        *inbox.lock().unwrap() = Some(load::load_native(&dir));
    }
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_futures::spawn_local(async move {
        let r = load::load_web(dir).await;
        *inbox.lock().unwrap() = Some(r);
    });
}

/// A connected end of the relay session, ready to become the session's transport.
struct Link {
    transport: Box<dyn xivsim_session::Transport>,
    code: String,
    nick: String,
}

enum LinkState {
    /// no relay session asked: a solo fight
    Solo,
    /// the connection thread is still working
    Pending,
    Ready(Link),
}

/// Starts (once) and polls the relay connection. On failure the home board is opened again with the reason (it shows
/// it in plain words) and this window closes.
#[cfg(not(target_arch = "wasm32"))]
fn link_step(world: &mut World, a: &GameArgs) -> LinkState {
    let Some(n) = &a.net else { return LinkState::Solo };
    let inbox = {
        let mut boot = world.resource_mut::<Boot>();
        boot.link
            .get_or_insert_with(|| {
                let i = LinkInbox::default();
                net::connect(n.clone(), i.clone());
                i
            })
            .clone()
    };
    let Some(r) = inbox.lock().unwrap().take() else { return LinkState::Pending };
    match r {
        Ok(l) => LinkState::Ready(Link { transport: Box::new(l.transport), code: l.code, nick: l.nick }),
        Err(e) => {
            error!("XIVSIM_NET_ERROR {} ({})", e.token, e.detail);
            world.resource_mut::<Boot>().error = Some(format!("{}: {}", e.token, e.detail));
            world.resource_mut::<Goto>().0 = Some(back_home(a, &e.token));
            LinkState::Pending
        }
    }
}

/// The home board again, with the reason a session ended or could not start (`ui-net-err-<token>`) and the nickname,
/// the server and the code the fight was started with in its fields.
fn back_home(a: &GameArgs, token: &str) -> Next {
    let Some(n) = &a.net else { return Next::Home(None) };
    let code = match &n.role {
        NetRole::Guest { code } if token != "host-left" => code.clone(),
        _ => String::new(),
    };
    Next::Home(Some(MpBack { token: token.to_string(), nick: n.nick.clone(), server: n.server.clone(), code }))
}

#[cfg(target_arch = "wasm32")]
fn link_step(world: &mut World, a: &GameArgs) -> LinkState {
    let Some(n) = &a.net else { return LinkState::Solo };
    if !std::mem::replace(&mut world.resource_mut::<Boot>().link_started, true) {
        net::connect_web(n.clone());
    }
    match net::take_web() {
        None => LinkState::Pending,
        Some(Ok(l)) => LinkState::Ready(Link { transport: Box::new(l.transport), code: l.code, nick: l.nick }),
        Some(Err(e)) => {
            error!("XIVSIM_NET_ERROR {} ({})", e.token, e.detail);
            world.resource_mut::<Boot>().error = Some(format!("{}: {}", e.token, e.detail));
            world.resource_mut::<Goto>().0 = Some(back_home(a, &e.token));
            LinkState::Pending
        }
    }
}

/// Creates the session once the pack is mounted (exclusive: the session is a non-Send resource). A guest has its
/// session before it has `Static`: that waits for the host's run (`boot_guest_static`).
fn boot(world: &mut World) {
    if world.contains_resource::<Static>() || world.resource::<Boot>().error.is_some() || world.resource::<PackWait>().0.is_some() {
        return;
    }
    let a = world.resource::<Opts>().0.clone();
    if world.contains_non_send::<Carried>() {
        boot_carried(world, &a);
        return;
    }
    if world.contains_non_send::<Solo>() {
        boot_guest_static(world, &a);
        return;
    }
    // the pack
    bench::mark("boot_first_call");
    if world.resource::<Boot>().pack.is_none() {
        let Some(r) = world.resource::<Boot>().inbox.lock().unwrap().take() else { return };
        match r {
            Ok(p) => {
                bench::mark("pack_mounted");
                world.resource_mut::<Boot>().pack = Some(Arc::new(p));
            }
            Err(e) => {
                error!("XIVSIM_GAME_ERROR {e}");
                world.resource_mut::<Boot>().error = Some(e);
                return;
            }
        }
    }
    let pack = world.resource::<Boot>().pack.clone().expect("pack mounted");
    let guest = matches!(&a.net, Some(n) if matches!(n.role, NetRole::Guest { .. }));
    // the host's own run, checked before anything touches the network
    if !guest && world.resource::<Boot>().pending.is_none() {
        match load::run_request(&pack, &a).and_then(|req| Static::new(pack.clone(), req, &a.lang)) {
            Ok(st) => {
                info!(
                    "XIVSIM_GAME pack {} {} logic {} strat {} mode {:?} seat {:?} seed {:?} choices {:?}",
                    st.pack.id(),
                    st.pack.manifest.pack.version,
                    &st.pack.logic_hash_hex()[..12],
                    st.req.strat,
                    st.req.mode,
                    a.seat,
                    st.req.seed,
                    st.req.choices
                );
                world.resource_mut::<Boot>().pending = Some(st);
            }
            Err(e) => {
                error!("XIVSIM_GAME_ERROR {e}");
                world.resource_mut::<Boot>().error = Some(e);
                return;
            }
        }
    }
    let link = match link_step(world, &a) {
        LinkState::Pending => return,
        LinkState::Solo => None,
        LinkState::Ready(l) => Some(l),
    };
    if world.resource::<Boot>().error.is_some() {
        return;
    }
    let equipped = a.seat.and_then(|_| actors::seat_jobs::starting_job(&a.pack, &pack));
    if guest {
        let l = link.expect("a guest has a link");
        info!("XIVSIM_NET guest {} in session {}", l.nick, l.code);
        // the delay of the others' motion: from the measured round trip unless `--net-delay MS` fixes it
        let mut solo = Solo::guest(pack, l.transport, &l.nick, a.seat, a.net_delay_s);
        solo.equipped = equipped;
        solo.net = Some(NetInfo::new(l.code, false, a.net.as_ref().map(|n| n.server.clone()).unwrap_or_default()));
        world.insert_non_send(solo);
        return;
    }
    let st = world.resource_mut::<Boot>().pending.take().expect("static data built");
    let (nick, relay, net) = match link {
        Some(l) => {
            info!("XIVSIM_NET host {} session {}", l.nick, l.code);
            // test scripts read the code from there (the other window types it)
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(f) = &a.session_code_file {
                if let Err(e) = std::fs::write(f, &l.code) {
                    error!("XIVSIM_NET cannot write {f}: {e}");
                }
            }
            (Some(l.nick), Some(l.transport), Some(NetInfo::new(l.code, true, a.net.as_ref().map(|n| n.server.clone()).unwrap_or_default())))
        }
        None => (a.solo_nick.clone(), None, None),
    };
    let mut solo = Solo::hosted(st.pack.clone(), st.req.clone(), a.seat, a.speed, a.interp_delay_s, nick, relay);
    solo.equipped = equipped;
    solo.net = net;
    if world.resource::<LoadHold>().0 || (cfg!(target_arch = "wasm32") && !world.resource::<backdrop::Backdrop>().active()) {
        solo.hold_start = true;
        world.resource_mut::<LoadHold>().0 = true;
    }
    world.insert_resource(Have(Some(st.key())));
    #[cfg(target_arch = "wasm32")]
    let record_run = a.net.is_none() && a.journal.as_deref() == Some("1");
    #[cfg(not(target_arch = "wasm32"))]
    let record_run = a.journal.is_some();
    if record_run {
        match Localizer::new(&st.pack, None) {
            Ok(l) => solo.host.as_mut().expect("host").set_journal(Some(xivsim_session::JournalSpec { text: Arc::new(l), include_extensions: true })),
            Err(e) => warn!("XIVSIM_JOURNAL off: {e:?}"),
        }
    }
    world.insert_non_send(solo);
    world.insert_resource(st);
}

/// A guest knows what is played once the host's run has started: the static data is built from its configuration.
fn boot_guest_static(world: &mut World, a: &GameArgs) {
    let Some(pack) = world.resource::<Boot>().pack.clone() else { return };
    // joined while the host was loading another fight: the pack in hand may be the wrong one
    if let Some(wait) = other_fight_than(&world.non_send::<Solo>().client, &pack) {
        let key = fight_key(&world.non_send::<Solo>().client);
        info!("XIVSIM_CHANGE joined during a change to {}: this window holds {:?}", wait.host.id, wait.yours.as_ref().map(|y| &y.version));
        let mine: Vec<_> = wait.yours.iter().cloned().collect();
        world.non_send_mut::<Solo>().client.fight_ready(mine);
        world.insert_resource(Have(key));
        world.insert_resource(PackWait(Some(wait)));
        return;
    }
    let (mismatch, req) = {
        let solo = world.non_send::<Solo>();
        let mismatch = solo.client.pack_mismatch().map(|(p, host, yours)| (p.clone(), host.version.clone(), yours.as_ref().map(|y| y.version.clone())));
        (mismatch, guest_req(&solo.client, &pack))
    };
    if let Some((id, host, yours)) = mismatch {
        let msg = format!("pack {id:?}: the host has version {host}, this copy has {}", yours.as_deref().unwrap_or("none"));
        error!("XIVSIM_NET_ERROR pack-mismatch ({msg})");
        world.resource_mut::<Boot>().error = Some(msg);
        // back to the home board with a plain sentence that names the pack and both versions (`ui-net-err-pack-version`)
        let token = net::pack_version_token(&id, &host, yours.as_deref());
        world.resource_mut::<Goto>().0 = Some(back_home(a, &token));
        return;
    }
    let Some(req) = req else { return };
    let version = xivsim_session::pack_run::pack_versions(&pack);
    match Static::new(pack, req, &a.lang) {
        Ok(st) => {
            world.insert_resource(Have(Some(st.key())));
            let mut solo = world.non_send_mut::<Solo>();
            if solo.client.loading() {
                solo.client.fight_ready(version);
            }
            world.insert_resource(st);
        }
        Err(e) => {
            error!("XIVSIM_GAME_ERROR {e}");
            world.resource_mut::<Boot>().error = Some(e);
        }
    }
}

/// The run request a client builds from what the session says of the fight (a guest never sends it): the mode and
/// strat of the announced change while it loads, else of the run it holds with its choices and seed.
fn guest_req(c: &xivsim_session::Client, pack: &Pack) -> Option<RunRequest> {
    let key = fight_key(c)?;
    let mut req = RunRequest::new(pack.id(), key.mode, &key.strat);
    if let (false, Some(cfg)) = (c.loading(), c.run_config()) {
        req.choices = cfg.choices.clone();
        req.options = cfg.options.clone();
        req.seed = Some(cfg.seed);
    }
    Some(req)
}

/// `Some` = the pack in hand (or none) is not the one of the fight the host announced / runs: what to tell the guest.
fn other_fight_than(c: &xivsim_session::Client, pack: &Pack) -> Option<WaitInfo> {
    let host = if c.loading() { c.fight().map(|f| f.pack.clone()) } else { None }?;
    let mine = xivsim_session::pack_run::pack_version(pack);
    let differs = mine.id != host.id || mine.version != host.version;
    let yours = (mine.id == host.id).then_some(mine);
    differs.then_some(WaitInfo { host, yours })
}

/// The window was built again for the fight the host moved the session to (`Switch`): the carried session is put back,
/// the pack mounted, the static data built; then the host is told this window is ready (`FightReady`). A guest that
/// does not have the pack, or has another version, stays connected and waits (`PackWait`) instead of leaving.
fn boot_carried(world: &mut World, a: &GameArgs) {
    let carried_pack = world.non_send_mut::<Carried>().pack.take();
    let loaded: Option<Arc<Pack>> = match carried_pack {
        Some(p) => Some(p),
        None => {
            let Some(r) = world.resource::<Boot>().inbox.lock().unwrap().take() else { return };
            match r {
                Ok(p) => Some(Arc::new(p)),
                Err(e) => {
                    warn!("XIVSIM_CHANGE cannot mount {}: {e}", a.pack);
                    None
                }
            }
        }
    };
    let Some(Carried { mut solo, args, .. }) = world.remove_non_send::<Carried>() else { return };
    let key = fight_key(&solo.client);
    let announced = if solo.client.loading() { solo.client.fight().map(|f| f.pack.clone()) } else { solo.client.run_pack().cloned() };
    let mine = loaded.as_ref().map(|p| xivsim_session::pack_run::pack_version(p));
    let usable = args.is_some()
        || match (&mine, &announced) {
            (Some(m), Some(h)) => m.id == h.id && m.version == h.version,
            _ => false,
        };
    let built = match (usable, loaded.clone()) {
        (true, Some(pack)) => {
            let req = match &args {
                Some(a) => load::run_request(&pack, a),
                None => guest_req(&solo.client, &pack).ok_or_else(|| "the session says nothing of the fight yet".to_string()),
            };
            Some(req.and_then(|r| Static::new(pack, r, &a.lang)))
        }
        _ => None,
    };
    match built {
        Some(Ok(st)) => {
            info!("XIVSIM_CHANGE window built for pack {} mode {:?} strat {}", st.pack.id(), st.req.mode, st.req.strat);
            let version = xivsim_session::pack_run::pack_versions(&st.pack);
            solo.set_packs(version.clone());
            solo.client.fight_ready(version);
            if world.resource::<LoadHold>().0 {
                // In solo, FightReady starts the new run. Pause it in the same host poll.
                solo.client.host_ctl(HostCtl::Pause);
            }
            world.insert_resource(Have(Some(st.key())));
            world.insert_non_send(solo);
            world.resource_mut::<Boot>().pack = Some(st.pack.clone());
            world.insert_resource(st);
        }
        Some(Err(e)) => {
            error!("XIVSIM_GAME_ERROR {e}");
            world.resource_mut::<Boot>().error = Some(e);
            world.insert_non_send(solo);
        }
        None => {
            let Some(host) = announced else {
                world.insert_non_send(solo);
                return;
            };
            let yours = mine.filter(|m| m.id == host.id);
            info!("XIVSIM_CHANGE pack {} {}: this window has {:?}; it stays in the session and waits", host.id, host.version, yours.as_ref().map(|y| &y.version));
            let held: Vec<_> = yours.iter().cloned().collect();
            solo.client.fight_ready(held);
            world.insert_resource(Have(key));
            world.insert_resource(PackWait(Some(WaitInfo { host, yours })));
            world.insert_non_send(solo);
        }
    }
}

/// Sends the outbox, polls host and client with the real clock, copies the interpolated view out.
pub(crate) fn session_step(
    solo: Option<NonSendMut<Solo>>,
    st: Option<ResMut<Static>>,
    real: Res<Time<Real>>,
    opts: Res<Opts>,
    mut outbox: ResMut<Outbox>,
    mut shown: ResMut<Shown>,
    mut costs: ResMut<Costs>,
    (mut gone, mut trace, mut goto, mut cfg_seen): (Local<bool>, Local<f64>, ResMut<Goto>, Local<String>),
    (have, mut switch, mut switching): (Res<Have>, ResMut<Switch>, Local<bool>),
    hold: Res<LoadHold>,
) {
    let Some(mut solo) = solo else { return };
    let t0 = bevy::platform::time::Instant::now();
    let now = real.elapsed_secs_f64();
    if solo.stage == Stage::Running {
        let cmds = std::mem::take(&mut outbox.cmds);
        if !cmds.is_empty() {
            solo.client.send_input(cmds);
        }
        let admin = solo.is_admin();
        for c in outbox.ctl.drain(..) {
            // time (pause, speed, seek, retry) and the members belong to the host, and to the admins it named; the host
            // checks the right again on every command
            if !solo.is_guest() || admin {
                solo.client.host_ctl(c);
            } else {
                info!("XIVSIM_NET guest: {c:?} not sent (only the host and its admins manage the session)");
            }
        }
        if let Some(n) = outbox.rename.take() {
            info!("XIVSIM_INPUT rename self -> {n}");
            solo.client.rename(&n);
        }
        if let Some(s) = outbox.seat.take() {
            solo.client.take_seat(s);
        }
        // another fight for the whole session: the host's (or an admin's, inside the pack being played) to ask
        if let Some(ch) = outbox.change.take() {
            if !solo.is_guest() {
                info!("XIVSIM_CHANGE asked: pack {} mode {:?} strat {}", ch.req.pack, ch.req.mode, ch.req.strat);
                solo.begin_change(ch.args, ch.pack, ch.req);
            } else if admin && solo.client.run_pack().is_some_and(|p| p.id == ch.req.pack) {
                info!("XIVSIM_CHANGE asked by an admin: mode {:?} strat {}", ch.req.mode, ch.req.strat);
                solo.client.host_ctl(HostCtl::ChangeFight(ch.req));
            }
        }
    } else {
        outbox.seat = None;
        outbox.cmds.clear();
        outbox.ctl.clear();
        outbox.rename = None;
        outbox.change = None;
    }
    let epoch = solo.client.seek_epoch();
    solo.poll(now);
    // a guest whose link dropped tries to come back (its rejoin token gives the seat back)
    if solo.is_guest() && !*gone {
        if solo.link_lost() {
            if let Some(n) = opts.0.net.clone() {
                match solo.retry.step(now, &n) {
                    net::Retry::Ready(t) => {
                        info!("XIVSIM_NET link back after {} attempt(s): rejoining with the token", solo.retry.attempt);
                        solo.reattach(t);
                    }
                    net::Retry::GiveUp(tok) => {
                        *gone = true;
                        error!("XIVSIM_NET session lost: {tok}");
                        goto.0 = Some(back_home(&opts.0, tok));
                    }
                    net::Retry::Waiting => {}
                }
                let attempt = solo.retry.attempt.max(1);
                if let Some(ni) = solo.net.as_mut() {
                    if ni.reconnecting != attempt {
                        info!("XIVSIM_NET link lost: coming back (attempt {attempt})");
                    }
                    ni.reconnecting = attempt;
                }
            }
        } else if solo.retry.attempt > 0 && *solo.client.status() == xivsim_session::ClientStatus::Welcomed {
            info!("XIVSIM_NET rejoined: seat {:?}", solo.client.lobby().and_then(|l| solo.client.id().and_then(|i| l.seat_of(i))));
            solo.retry = Default::default();
            if let Some(ni) = solo.net.as_mut() {
                ni.reconnecting = 0;
            }
        }
    }
    // a guest whose host is gone (or refused it) has nothing left to show: back to the home board, with the reason
    if let (true, Stage::Failed(d), false) = (solo.is_guest(), &solo.stage, *gone) {
        *gone = true;
        let token = net::failure_token(d, solo.retry.attempt > 0);
        error!("XIVSIM_NET session ended: {d} ({token})");
        goto.0 = Some(back_home(&opts.0, token));
    }
    if let Some(e) = solo.change_error.take() {
        error!("XIVSIM_CHANGE refused: {e}");
    }
    // the session plays another fight than the one this window is built for (the host changed it, or did while this
    // link was down): the window is built again for it, the session goes through (`Switch`, `Carried`, `boot_carried`)
    if !*switching && !*gone {
        let want = fight_key(&solo.client);
        let host_asked = solo.change.is_some() && solo.client.loading();
        let differs = matches!((&want, &have.0), (Some(w), Some(h)) if w != h);
        if host_asked || differs {
            let args = match (&solo.change, host_asked) {
                (Some((a, _)), true) => a.clone(),
                _ => {
                    let mut a = opts.0.clone();
                    if let Some(k) = &want {
                        a.pack = net::announced_pack_location(&a.pack, &k.pack);
                        a.strat = Some(k.strat.clone());
                        a.at = None;
                    }
                    a
                }
            };
            info!("XIVSIM_CHANGE window to be built again for {want:?}");
            switch.keep = true;
            *switching = true;
            goto.0 = Some(Next::Fight(Box::new(args)));
        }
    }
    // a guest has nothing to show before the host's run tells which fight this is (`boot_guest_static`)
    let Some(mut st) = st else {
        costs.session_us = t0.elapsed().as_micros() as u64;
        return;
    };
    if solo.client.seek_epoch() != epoch {
        // a seek dropped the unread events (04 §4.2): the end text is the new branch's
        shown.end_text = None;
        shown.ended_at = None;
    }
    let events = solo.events();
    for e in &events {
        if let SimEvent::EndSummary { text } = &e.ev {
            shown.end_text = Some(st.text(text));
        }
    }
    shown.events = events;
    shown.seek_epoch = solo.client.seek_epoch();
    solo.client.place_signs(outbox.signs);
    shown.party_signs = solo.client.signs().unwrap_or(outbox.signs);
    let iv = solo.client.view_at(now);
    shown.tick = iv.as_ref().map(|v| v.tick).unwrap_or(0.0);
    shown.view = iv.map(|v| v.view);
    if let Some(view) = &shown.view {
        if st.personal_jobs != view.personal_jobs {
            st.personal_jobs.clone_from(&view.personal_jobs);
        }
    }
    shown.time = solo.client.time().cloned();
    shown.config = solo.client.run_config().cloned();
    shown.run_id = solo.client.run_id();
    // the old run is over and the new one has not started: nothing of the old one is shown with the new one's pack
    shown.loading = solo.client.loading();
    // A full-pull seek simulates earlier phases to preserve rewind history.
    // Those intermediate views must not start loading actors and rooms.
    if hold.0 && st.req.begin.is_some() && shown.time.as_ref().is_some_and(|t| t.seeking) {
        shown.view = None;
    }
    if shown.loading {
        shown.view = None;
        shown.config = None;
        shown.run_id = None;
    }
    // training settings and pack options of the attempt that is running (changed from the settings, applied on a restart)
    if let Some(c) = &shown.config {
        // A guest may already have loaded the pack before the host announces the jobs.
        let jobs = c.options.get(xivsim_pack::PARTY_JOBS);
        if jobs != st.req.options.get(xivsim_pack::PARTY_JOBS) {
            let st = &mut *st;
            match st.pack.apply_jobs(&mut st.defs, jobs) {
                Ok(_) => {
                    st.req.options = c.options.clone();
                }
                Err(e) => warn!("XIVSIM_GAME {e}"),
            }
        }
        let now_cfg = format!("immortal players={} bots={} options={:?}", c.immortal_players, c.immortal_bots, c.options);
        if *cfg_seen != now_cfg {
            info!("XIVSIM_GAME run config {now_cfg}");
            *cfg_seen = now_cfg;
        }
    }
    shown.stage = Some(solo.stage.clone());
    shown.seat = match (solo.client.lobby(), solo.client.id()) {
        (Some(l), Some(id)) => l.seat_of(id),
        _ => None,
    };
    shown.is_host = match (solo.client.lobby(), solo.client.id()) {
        (Some(l), Some(id)) => l.clients.iter().any(|c| c.id == id && c.is_host),
        _ => false,
    };
    shown.admin = solo.is_admin();
    shown.net = solo.net.clone();
    shown.next = solo.client.lobby().and_then(|l| l.run.clone());
    // session trace, once a second: what this window sees of the humans (position, pause) and of the lobby
    if shown.net.is_some() && now - *trace >= 1.0 {
        *trace = now;
        if let Some(v) = &shown.view {
            let humans: Vec<String> = v.players.iter().filter(|p| p.pilot != xivsim_sim_core::Pilot::Bot).map(|p| format!("{}=({:.1},{:.1})", p.slot.key(), p.pos.x, p.pos.z)).collect();
            info!(
                "XIVSIM_NET view t={:.1} paused={} host={} peers={} humans=[{}]",
                v.phase_tick as f64 / 60.0,
                shown.time.as_ref().is_some_and(|t| t.paused),
                solo.host.is_some(),
                solo.client.lobby().map(|l| l.clients.len()).unwrap_or(0),
                humans.join(" ")
            );
        }
    }
    shown.peers = solo.client.lobby().map(|l| l.clients.len()).unwrap_or(0);
    let roster = solo.client.lobby().map(|l| net::roster(l, solo.client.id())).unwrap_or_default();
    if shown.roster != roster {
        shown.roster = roster;
    }
    // The same names can stay in the roster for the whole fight.
    for slot in Slot::ALL {
        let name = solo.client.lobby().and_then(|l| {
            l.clients.iter().find(|c| c.seat == Some(slot) && !c.nickname.is_empty()).map(|c| c.nickname.as_str())
        });
        let saved = &mut shown.seat_nicks[slot.index()];
        if saved.as_deref() != name {
            *saved = name.map(str::to_owned);
        }
    }
    if shown.ended() {
        if shown.ended_at.is_none() {
            shown.ended_at = Some(now);
            log_verdict(&shown, &st);
            // the host's command log (what reached the sim from this client and from the session itself)
            if let Some(h) = &solo.host {
                let log = h.command_log();
                info!("XIVSIM_COMMANDS {} {:?}", log.len(), log.iter().take(20).collect::<Vec<_>>());
            }
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(path) = opts.0.journal.clone() {
                if let Some(j) = solo.host.as_mut().and_then(|h| h.take_journal()) {
                    match std::fs::write(&path, j) {
                        Ok(()) => info!("XIVSIM_JOURNAL {path}"),
                        Err(e) => error!("XIVSIM_JOURNAL {path}: {e}"),
                    }
                }
            }
            // Opt-in solo regression run. Keep the result in this tab, never send a journal to the site.
            #[cfg(target_arch = "wasm32")]
            if opts.0.net.is_none() && opts.0.journal.as_deref() == Some("1") {
                if let (Some(w), Some(j)) = (web_sys::window(), solo.host.as_mut().and_then(|h| h.take_journal())) {
                    if js_sys::Reflect::set(&w, &"xivsimJournal".into(), &j.into()).unwrap_or(false) {
                        info!("XIVSIM_JOURNAL ready");
                    }
                }
            }
        }
    } else {
        shown.ended_at = None;
    }
    costs.session_us = t0.elapsed().as_micros() as u64;
}

/// Verdict line of the log (compared with `xivsim-cli run` by the proof script).
fn log_verdict(shown: &Shown, st: &Static) {
    let Some(v) = &shown.view else { return };
    info!(
        "XIVSIM_VERDICT state={:?} fail_count={} end_text={:?} phase_time={:.3} dead={:?} choices={:?}",
        v.run_state,
        v.fail_count,
        shown.end_text.as_deref().unwrap_or(""),
        v.phase_tick as f64 / 60.0,
        v.fails.iter().filter_map(|f| f.death_of.map(|s| s.key())).collect::<Vec<_>>(),
        v.choices
    );
    for f in &v.fails {
        info!("XIVSIM_FAIL t={:.2} {}", f.phase_tick as f64 / 60.0, st.text(&f.text));
    }
}

/// `--shot t:file` at phase time t, `--shot-end file` once the verdict is shown. Native: PNG on disk; web: a console
/// line the browser driver turns into a page screenshot (web/game_check.mjs).
///
/// Capture gate: while a model, an effect file or a pipeline is still loading the host is held on pause (by this
/// system only), so the phase time of a shot is the time the picture shows; it resumes once everything has been
/// ready for `READY_FRAMES` frames. After the last shot, with `--exit-after`, the app quits 2 s later.
#[derive(Default)]
struct ShotGate {
    first_view_at: Option<f64>,
    held: bool,
    ready_frames: u32,
    last_shot_at: Option<f64>,
    had_shots: bool,
}

const READY_FRAMES: u32 = 60;

fn shots(
    mut opts: ResMut<Opts>,
    hold: Res<LoadHold>,
    shown: Res<Shown>,
    real: Res<Time<Real>>,
    models: Option<Res<actors::Models>>,
    fx: Option<Res<fx::FxState>>,
    mut outbox: ResMut<Outbox>,
    mut gate: Local<ShotGate>,
    mut exit: MessageWriter<AppExit>,
    mut commands: Commands,
) {
    if hold.0 {
        return;
    }
    let Some(v) = &shown.view else { return };
    let t = v.phase_tick as f64 / 60.0;
    let now = real.elapsed_secs_f64();
    gate.had_shots |= !opts.0.shots.is_empty() || !opts.0.phase_shots.is_empty() || opts.0.shot_end.is_some();
    if opts.0.shots.is_empty() && opts.0.phase_shots.is_empty() && opts.0.shot_end.is_none() {
        if let (true, Some(at), Some(_)) = (gate.had_shots, gate.last_shot_at, opts.0.exit_after) {
            if now - at > 2.0 {
                exit.write(AppExit::Success);
            }
        }
        return;
    }
    let first = *gate.first_view_at.get_or_insert(now);
    let busy = now - first < 1.5
        || models.is_some_and(|m| m.states.values().any(|s| matches!(s, actors::ModelState::Loading)))
        || fx.is_some_and(|f| f.busy());
    gate.ready_frames = if busy { 0 } else { gate.ready_frames + 1 };
    let paused = shown.time.as_ref().is_some_and(|t| t.paused);
    if busy && !gate.held && !paused {
        outbox.ctl.push(HostCtl::Pause);
        gate.held = true;
    } else if gate.held && gate.ready_frames >= READY_FRAMES {
        outbox.ctl.push(HostCtl::Resume);
        gate.held = false;
    }
    if gate.held || gate.ready_frames < READY_FRAMES {
        return;
    }
    gate.last_shot_at = Some(now);
    let mut due = Vec::new();
    let mut keep = Vec::new();
    for (at, path) in opts.0.shots.drain(..) {
        if t >= at - 1e-6 {
            due.push(path);
        } else {
            keep.push((at, path));
        }
    }
    opts.0.shots = keep;
    // a later phase of a full pull: the shot waits for its phase
    let phase = u32::from(v.phase) + 1;
    let mut keep = Vec::new();
    for (n, at, path) in opts.0.phase_shots.drain(..) {
        if u32::from(n) == phase && t >= at - 1e-6 {
            due.push(path);
        } else {
            keep.push((n, at, path));
        }
    }
    opts.0.phase_shots = keep;
    // the end shot waits half a second so the overlay shows the verdict
    if shown.ended_at.is_some_and(|e| real.elapsed_secs_f64() - e > 0.5) {
        if let Some(p) = opts.0.shot_end.take() {
            due.push(p);
        }
    }
    for path in due {
        info!("XIVSIM_SHOT {path} phase_t={t:.3} real_t={:.3}", real.elapsed_secs_f64());
        #[cfg(not(target_arch = "wasm32"))]
        {
            use bevy::render::view::screenshot::{save_to_disk, Screenshot};
            commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
        }
        #[cfg(target_arch = "wasm32")]
        let _ = (&mut commands, path);
    }
}

/// Frames before this many real seconds are left out of the summary (pipelines compile, pack mounts).
const WARMUP_SECS: f64 = 2.0;

/// A frame longer than this (30 fps) counts as a hitch in the run summary.
const SLOW_FRAME_SECS: f64 = 0.033;

#[derive(Resource, Default)]
struct FrameStats {
    window_frames: u32,
    window_secs: f64,
    window_max: f64,
    run_frames: u64,
    run_secs: f64,
    run_max: f64,
    /// frames longer than [`SLOW_FRAME_SECS`] in the run (hitches)
    run_slow: u64,
    session_us: u64,
    sync_us: u64,
    done: bool,
}

/// Frame time (`Time<Real>` delta) per second and over the run, CPU cost of the session and scene sync, exit.
fn frame_stats(
    real: Res<Time<Real>>,
    opts: Res<Opts>,
    shown: Res<Shown>,
    costs: Res<Costs>,
    drawn: Res<scene::Drawn>,
    mut stats: ResMut<FrameStats>,
    mut commands: Commands,
) {
    let dt = real.delta_secs_f64();
    let now = real.elapsed_secs_f64();
    if dt <= 0.0 || stats.done {
        return;
    }
    stats.window_frames += 1;
    stats.window_secs += dt;
    stats.window_max = stats.window_max.max(dt);
    if now > WARMUP_SECS && shown.view.is_some() && !shown.ended() {
        stats.run_frames += 1;
        stats.run_secs += dt;
        stats.run_max = stats.run_max.max(dt);
        stats.run_slow += u64::from(dt > SLOW_FRAME_SECS);
        stats.session_us += costs.session_us;
        stats.sync_us += costs.sync_us;
    }
    if stats.window_secs >= 1.0 {
        let avg = 1000.0 * stats.window_secs / stats.window_frames as f64;
        let (players, npcs, tele) = shown
            .view
            .as_ref()
            .map(|v| (v.players.len(), v.npcs.len(), v.telegraphs.len() + v.baits.len()))
            .unwrap_or_default();
        info!(
            "XIVSIM_FRAME {avg:.3} ms avg ({:.0} fps), max {:.3} ms; session {:.3} ms sync {:.3} ms; players {players} npcs {npcs} telegraphs {tele} entities {} t={:.2}",
            1000.0 / avg,
            1000.0 * stats.window_max,
            costs.session_us as f64 / 1000.0,
            costs.sync_us as f64 / 1000.0,
            drawn.entity_count(),
            shown.view.as_ref().map(|v| v.phase_tick as f64 / 60.0).unwrap_or(0.0)
        );
        stats.window_frames = 0;
        stats.window_secs = 0.0;
        stats.window_max = 0.0;
    }
    let after = opts.0.exit_after.is_some_and(|l| now >= l);
    let on_end = match (opts.0.exit_on_end, shown.ended_at) {
        (Some(d), Some(e)) => now - e >= d && opts.0.shot_end.is_none(),
        _ => false,
    };
    if after || on_end {
        stats.done = true;
        let n = stats.run_frames.max(1) as f64;
        let avg = if stats.run_frames > 0 { 1000.0 * stats.run_secs / n } else { 0.0 };
        info!(
            "XIVSIM_SUMMARY frames={} avg_frame_ms={avg:.3} avg_fps={:.1} max_frame_ms={:.3} frames_over_33ms={} session_ms={:.3} sync_ms={:.3} (first {WARMUP_SECS} s and the time after the end excluded)",
            stats.run_frames,
            if avg > 0.0 { 1000.0 / avg } else { 0.0 },
            1000.0 * stats.run_max,
            stats.run_slow,
            stats.session_us as f64 / n / 1000.0,
            stats.sync_us as f64 / n / 1000.0
        );
        if !shown.ended() {
            info!("XIVSIM_VERDICT none (run still going at exit)");
        }
        commands.write_message(AppExit::Success);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pack_folder_next_to_the_current_one() {
        assert_eq!(sibling_pack_dir("packs/tea", "dsr"), "packs/dsr");
        assert_eq!(sibling_pack_dir("/data/packs/tea/", "dsr"), "/data/packs/dsr");
        assert_eq!(sibling_pack_dir(r"..\packs\tea", "dsr"), r"..\packs\dsr");
        assert_eq!(sibling_pack_dir("../packs/tea", "tea"), "../packs/tea");
        assert_eq!(sibling_pack_dir("tea", "dsr"), "dsr");
        assert_eq!(sibling_pack_dir("dist/tea.xpk", "dsr"), "dist/dsr.xpk");
        assert_eq!(sibling_pack_dir("dist/tea.xpk", "tea"), "dist/tea.xpk");
    }
}
