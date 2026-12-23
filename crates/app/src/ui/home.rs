//! Home board (`xivsim` with no fight flag, or `--home`; web: the page without fight parameters). A fight selector
//! (the packs found under `packs/`; native: the folder is listed; web: the archives the hosting site lists in `/api/site`
//! (the full one of each fight when it has one), else the ids of `packs/index.json`, else `packs/tea` alone; default:
//! the last fight started, else a complete install, preferring TEA on ties) over one panel of the picked fight, with selectors for
//! phase, mechanic (or the whole phase from a start point), strat and seat (or spectate), and Start. Settings: language
//! EN / FR applied live, UI scale, telegraph display preset, key list.
//!
//! Start opens the fight with the chosen options in the same window (`shell`: the board goes away, the fight is built
//! from the options the board turns into a command line). The fight's pause menu (Escape) comes back here the same way.

mod modal;
mod updates;

use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use xivsim_pack::i18n::Localizer;
use xivsim_pack::Pack;
use xivsim_sim_core::{Slot, Text as Msg};

use crate::game::args::GameArgs;
use crate::shell::{Goto, Next};

use super::kit::input::{Focus, KeyboardOwner};
use super::kit::plate::Look;
use super::kit::text::{Style, Tr, LANGS};
use super::kit::slider::Checkbox;
use super::kit::widgets::cut;
use super::kit::{self, Activate, CheckMsg, Choices, Hint, Hints, Kit, NavMsg, PickMsg, StepMsg};
use super::settings::{self, Dirty, UiSettings};
use super::video::{self, Vid};

pub fn requested() -> bool {
    let a = crate::game::args::raw_args();
    if a.iter().any(|x| x == "--home") {
        return true;
    }
    // no screen asked at all: the home board (the VFX viewer needs --vfx)
    !crate::game::requested() && !a.iter().any(|x| x == "--vfx" || x == "--model" || x == "--ui-gallery")
}

type Loaded = Vec<Result<(String, Pack), String>>;

#[derive(Resource, Default)]
pub(crate) struct Packs {
    inbox: Arc<Mutex<Option<Loaded>>>,
    /// the installed fights: pack folder, mounted pack, its texts
    pub(crate) list: Vec<(String, Arc<Pack>, Localizer)>,
    built: bool,
    /// the packs were asked for (once per run of the app: they stay loaded when a fight is left for the board)
    asked: bool,
    /// The local installation can be selected or disabled after the web board has mounted.
    #[cfg(target_arch = "wasm32")]
    requested_local: bool,
    /// the first listing of the packs came in (the list may be empty: nothing installed)
    listed: bool,
    /// the packs this sim refused for its version gate (P020 / P021): the mount error of each, said on the board
    refused: Vec<String>,
}

/// The id of the pack an error text of its mount talks about (`<id>:pack.toml:...`), empty when it does not say.
/// The button that opens the character creator.
#[derive(Component)]
struct CreatorBtn;

#[cfg(target_arch = "wasm32")]
#[derive(Component)]
struct GameFilesBtn;

#[cfg(target_arch = "wasm32")]
fn open_game_files(mut acts: MessageReader<Activate>, q: Query<(), With<GameFilesBtn>>) {
    if acts.read().any(|a| q.contains(a.0)) {
        crate::game::webio::open_game_files();
    }
}

fn open_creator(mut acts: MessageReader<Activate>, q: Query<(), With<CreatorBtn>>, #[cfg(not(target_arch = "wasm32"))] mut goto: ResMut<Goto>) {
    if acts.read().any(|a| q.contains(a.0)) {
        #[cfg(not(target_arch = "wasm32"))]
        { goto.0 = Some(Next::Creator); }
        #[cfg(target_arch = "wasm32")]
        crate::game::webio::open_library();
    }
}

fn pack_of(e: &str) -> &str {
    e.find(":pack.toml").map(|i| e[..i].rsplit(|c: char| c.is_whitespace()).next().unwrap_or("")).unwrap_or("")
}

/// The translated line a pack that does not match the version of this sim gets on the board (the machine tokens of
/// `xivsim_pack::gate` are read, never the raw diagnostic): a pack too recent for the sim (refused), a pack too old for
/// its format (refused), a pack made for a newer sim that plays in a degraded way. `None` = nothing to say. Pure.
pub(crate) fn gate_line(error: Option<&str>, degraded: Option<&str>, pack: &str) -> Option<(&'static str, Vec<(&'static str, xivsim_sim_core::TextArg)>)> {
    use xivsim_sim_core::TextArg::Raw;
    let sim = ("sim", Raw(xivsim_pack::SIM_VERSION.to_string()));
    let id = ("pack", Raw(pack.to_string()));
    if let Some(e) = error {
        if let Some(v) = xivsim_pack::gate::needs_newer_sim(e) {
            return Some(if v.is_empty() { ("ui-home-pack-needs-newer-any", vec![id, sim]) } else { ("ui-home-pack-needs-newer", vec![id, ("version", Raw(v.to_string())), sim]) });
        }
        if let Some(f) = xivsim_pack::gate::pack_outdated(e) {
            return Some(("ui-home-pack-outdated", vec![id, ("format", Raw(f.to_string()))]));
        }
    }
    degraded.and_then(xivsim_pack::gate::degraded_for).map(|v| ("ui-home-pack-degraded", vec![id, ("version", Raw(v.to_string())), sim]))
}

/// The lines the gate has to say on the board: the refused packs, then the picked pack when it plays degraded.
fn gate_lines(packs: &Packs, picked: &Pack, tr: &Tr) -> String {
    let mut out: Vec<String> = packs.refused.iter().filter_map(|e| gate_line(Some(e), None, pack_of(e))).map(|(k, a)| tr.ta(k, a)).collect();
    let warned = picked.mount_warnings.iter().map(|d| d.to_string()).collect::<Vec<_>>().join("\n");
    out.extend(gate_line(None, Some(&warned), picked.id()).map(|(k, a)| tr.ta(k, a)));
    out.join("\n")
}

impl Packs {
    /// The packs of this machine have been listed (so "no copy of pack X" is an answer, not "not yet").
    pub(crate) fn loaded(&self) -> bool {
        self.listed
    }

    /// A pack mounted on request (the lobby reads the announced one in the browser): added to the list once.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn add_loaded(&mut self, dir: String, p: Pack) {
        if self.list.iter().any(|(d, _, _)| *d == dir) {
            return;
        }
        match Localizer::new(&p, None) {
            Ok(l) => self.list.push((dir, Arc::new(p), l)),
            Err(e) => warn!("XIVSIM_HOME {dir}: {e:?}"),
        }
    }
}

/// What the home board is for: a fight alone, a session the player creates, or a session the player joins.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Mode {
    #[default]
    Solo,
    Host,
    Join,
}

impl Mode {
    const ALL: [Mode; 3] = [Mode::Solo, Mode::Host, Mode::Join];

    pub(crate) fn key(self) -> &'static str {
        match self {
            Mode::Solo => "solo",
            Mode::Host => "host",
            Mode::Join => "join",
        }
    }

    pub(crate) fn from_key(k: &str) -> Mode {
        Mode::ALL.into_iter().find(|m| m.key() == k).unwrap_or_default()
    }

    fn index(self) -> usize {
        Mode::ALL.iter().position(|m| *m == self).unwrap_or(0)
    }
}

/// The mode a launch asks for (`--host`, `--join` / `--code`), else the one the board was left on.
pub(crate) fn launch_mode(args: &[String], saved: &str) -> Mode {
    if args.iter().any(|a| a == "--host") {
        Mode::Host
    } else if args.iter().any(|a| a == "--join" || a == "--code") {
        Mode::Join
    } else {
        Mode::from_key(saved)
    }
}

/// What the selectors point at (the board's, and the pause menu's "change fight" page: same selectors, same code).
#[derive(Resource, Default)]
pub(crate) struct Pick {
    pub(crate) pack: usize,
    pub(crate) phase: usize,
    /// 0 = whole phase (from a start point), 1.. = mechanic index + 1
    pub(crate) mech: usize,
    pub(crate) start: usize,
    pub(crate) strat: usize,
    /// 0 = spectate, 1..=8 = seat
    pub(crate) seat: usize,
    /// the fight runs on through the next phases after this start point (the whole fight is one session)
    pub(crate) chain: bool,
    /// solo / create a session / join one (the board shows the cards of its mode)
    pub(crate) mode: Mode,
    inited: bool,
}

/// A card or row that exists only in these modes of the board.
#[derive(Component)]
struct OnlyIn(&'static [Mode]);

/// The board's title: "choose a fight" to play or create, "join a session" to join.
#[derive(Component)]
struct HomeTitle;

fn title_sync(pick: Res<Pick>, mut q: Query<&mut super::kit::text::I18n, With<HomeTitle>>) {
    let key = if pick.mode == Mode::Join { "ui-home-title-join" } else { "ui-home-title" };
    for mut t in &mut q {
        if t.key != key {
            t.key = key.to_string();
        }
    }
}

/// The row of the board's own mode, one step through the fight selectors' wrap.
fn apply_mode(pick: Res<Pick>, mut q: Query<(&OnlyIn, &mut Node)>) {
    for (o, mut n) in &mut q {
        let d = if o.0.contains(&pick.mode) { Display::Flex } else { Display::None };
        if n.display != d {
            n.display = d;
        }
    }
}

#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Sel {
    /// solo / create a session / join one
    Mode,
    /// which installed fight (pack) the panel below is about
    Fight,
    /// the fight runs on through the next phases (default), or stops with this one
    Chain,
    Phase,
    Mech,
    Start,
    Strat,
    Seat,
    Tanks,
    Lang,
    Scale,
    Telegraph,
    /// the keyboard layout the key names are printed for (`UiSettings::kb_layout`: by language, else QWERTY / AZERTY / QWERTZ)
    KbLayout,
    /// training: prevented deaths of the seats a person pilots / of the bot seats (R10 / R12)
    ImmPlayers,
    ImmBots,
    AutoCheckUpdates,
    /// the pack's own option number i (`[[option]]` of its pack.toml)
    Opt(usize),
    /// a video setting (`ui::video`)
    Vid(Vid),
}

#[derive(Component)]
struct SelValue(Sel);

/// Summary lines of the picked fight (phases / strats, local progress): redrawn when the fight changes.
#[derive(Component)]
struct PackMeta;

#[derive(Component)]
struct PackProgress;

/// What the version gate says about the packs (refused, or the picked one plays degraded): hidden when empty.
#[derive(Component)]
struct GateNote;

fn gate_sync(packs: Res<Packs>, pick: Res<Pick>, tr: Res<Tr>, mut q: Query<(&mut Text, &mut Node), With<GateNote>>) {
    let line = packs.list.get(pick.pack).map(|(_, p, _)| gate_lines(&packs, p, &tr)).unwrap_or_default();
    let d = if line.is_empty() { Display::None } else { Display::Flex };
    for (mut t, mut n) in &mut q {
        if t.0 != line {
            t.0 = line.clone();
        }
        if n.display != d {
            n.display = d;
        }
    }
}

/// Only show selectors the chosen encounter supports.
#[derive(Component)]
enum OptRow {
    Pack(usize),
    Tanks,
}

fn tank_selection(p: &Pack, s: &UiSettings) -> (Vec<[String; 2]>, usize) {
    let pairs = p.tank_pairs();
    let current = s.tank_pairs.get(p.id()).and_then(|saved| pairs.iter().position(|pair| pair == saved)).unwrap_or(0);
    (pairs, current)
}

/// Selectors back to the first choice of the picked fight (its default strat), as at the first start of the board.
pub(crate) fn reset_for(pick: &mut Pick, p: &Pack) {
    pick.phase = 0;
    pick.mech = 0;
    pick.start = 0;
    pick.strat = p.manifest.pack.default_strat.as_ref().and_then(|d| p.strats.keys().position(|k| k == d)).unwrap_or(0);
}

impl Sel {
    /// The on / off settings: a check box, not a selector (the check boxes carry their `Sel`).
    pub(crate) fn is_toggle(self) -> bool {
        match self {
            Sel::ImmPlayers | Sel::ImmBots | Sel::AutoCheckUpdates | Sel::Opt(_) => true,
            Sel::Vid(v) => video::is_toggle(v),
            _ => false,
        }
    }
}

/// The value of an on / off setting of the board (None for a selector).
fn toggle_value(sel: Sel, p: &Pack, s: &UiSettings) -> Option<bool> {
    match sel {
        Sel::ImmPlayers => Some(s.immortal_players),
        Sel::ImmBots => Some(s.immortal_bots),
        Sel::AutoCheckUpdates => Some(s.auto_check_updates),
        Sel::Opt(i) => Some(opt_value(p, s, i)),
        Sel::Vid(v) => video::toggled(v, s),
        _ => None,
    }
}

/// Text of a pack option's name (from the pack's own texts, redrawn when the language changes).
#[derive(Component)]
struct OptLabel(usize);

/// Current value of the pack's option number `i`: what the user set (kept on this machine), else the default the pack
/// gives while the game files are missing (`placeholders.toml` `[options]`), else the pack's default.
fn opt_value(p: &Pack, s: &UiSettings, i: usize) -> bool {
    let Some(o) = p.manifest.option.get(i) else { return false };
    s.pack_options.get(&format!("{}/{}", p.id(), o.id)).copied().unwrap_or_else(|| {
        crate::game::load::placeholder_options(p).into_iter().find(|(k, _)| *k == o.id).map_or_else(|| o.default.as_bool().unwrap_or(false), |(_, on)| on)
    })
}

/// The session card: what its fields start with, and the last error (a token, `ui-net-err-<token>`).
#[derive(Resource, Default)]
struct Mp {
    nick: String,
    server: String,
    code: String,
    error: Option<String>,
    /// opened with a code and a nickname (`--join`, `?join=`): the lobby opens by itself
    auto_lobby: bool,
    /// the seat asked for on the command line, proposed again in the lobby
    seat: Option<Slot>,
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum MpField {
    Nick,
    Server,
    Code,
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum MpBtn {
    Host,
    Join,
    /// fills the session code from the clipboard
    Paste,
}

#[derive(Component)]
struct MpError;

#[derive(Component)]
struct StartBtn;

/// A card of the board: never wider than the window (percent widths do not resolve in the wrapping row).
#[derive(Component)]
struct Card;

/// The whole board (scrolls with the wheel when it does not fit).
#[derive(Component)]
pub(crate) struct HomePage;

/// Only one board is visible. Both need the same wheel, finger and keyboard scroll.
#[derive(Component)]
pub(crate) struct BoardScroll;

/// The board's 2D camera: it makes way for the lobby scene's 3D camera (`game::backdrop`) and comes back with no scene.
#[derive(Component)]
pub(crate) struct HomeCamera;

/// The pack the lobby scene shows behind the board: on the lobby screen the one the session plays (when this machine has
/// the right version of it), else the picked fight's. None: nothing to show.
pub(crate) fn scene_pack(world: &World) -> Option<(String, Arc<Pack>)> {
    let packs = world.get_resource::<Packs>()?;
    let lobby = world.get_resource::<super::lobby::Lobby>()?;
    if lobby.open {
        if let Some(found) = super::lobby::scene_pack(lobby, packs) {
            return found;
        }
    }
    let pick = world.get_resource::<Pick>()?;
    if !pick.inited {
        return None;
    }
    packs.list.get(pick.pack).map(|(d, p, _)| (d.clone(), p.clone()))
}

/// The board's systems run on the home screen, unless the run only renders the lobby scene (`--lobby-shot`).
fn board_on(screen: Res<crate::shell::Screen>, bd: Res<crate::game::backdrop::Backdrop>) -> bool {
    *screen == crate::shell::Screen::Home && bd.shot.is_none()
}

fn scroll_page(
    mut wheel: MessageReader<bevy::input::mouse::MouseWheel>,
    mut page: Query<(Entity, &mut ScrollPosition, &mut Node, &ComputedNode, &UiGlobalTransform, Has<HomePage>), With<BoardScroll>>,
    touch: Res<kit::touch::TouchMode>,
    compact: Res<kit::touch::Compact>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    scale: Res<UiScale>,
    mut cards: Query<&mut Node, (With<Card>, Without<BoardScroll>)>,
    drop: Res<kit::DropState>,
    theme: Res<kit::Theme>,
    focus: Res<Focus>,
    nodes: Query<(&ComputedNode, &UiGlobalTransform), Without<BoardScroll>>,
    mut last: Local<Option<(Entity, Option<Entity>, Vec2)>>,
    settings_window: Res<modal::WindowState>,
) {
    use bevy::input::mouse::MouseScrollUnit;
    let mut dy: f32 = wheel.read().map(|w| if w.unit == MouseScrollUnit::Line { w.y * 40.0 } else { w.y }).sum();
    // a finger drags the page (physical px to UI units)
    let drag = touch.drag;
    let Some((entity, mut sp, mut node, n, tf, home)) = page.iter_mut().find(|(_, _, node, ..)| node.display != Display::None) else { return };
    dy += drag.y * n.inverse_scale_factor();
    let pad = match (home, compact.on) {
        (true, false) => UiRect::new(px(48), px(48), px(32), px(64)),
        (false, false) => UiRect::new(px(24), px(24), px(24), px(64)),
        (true, true) => UiRect::new(px(12), px(12), px(16), px(24)),
        (false, true) => UiRect::new(px(6), px(6), px(10), px(40)),
    };
    if node.padding != pad {
        node.padding = pad;
    }
    if let Ok(w) = windows.single() {
        let avail = (w.width() / scale.0.max(0.1) - if compact.on { 24.0 } else { 96.0 }).max(0.0);
        let (maxw, minw) = (theme.geo.panel_max.min(avail), theme.geo.panel_min.min(avail));
        // Fit two cards side by side in landscape whenever there is room for their minimum widths.
        let basis = if compact.on && !compact.portrait { minw } else { (theme.geo.panel_min * 1.25).min(avail) };
        for mut n in &mut cards {
            if n.max_width != px(maxw) {
                n.max_width = px(maxw);
            }
            if n.min_width != px(minw) {
                n.min_width = px(minw);
            }
            if n.flex_basis != px(basis) {
                n.flex_basis = px(basis);
            }
        }
    }
    let max = ((n.content_size().y - n.size().y) * n.inverse_scale_factor()).max(0.0);
    if sp.y > max {
        sp.y = max;
    }
    if settings_window.open.is_some() || drop.open {
        return;
    }
    // Reveal keyboard or pad focus again if the viewport was resized while the control was focused.
    let focused = focus.entity.filter(|_| focus.visible);
    let view = (entity, focused, n.size() * n.inverse_scale_factor());
    if *last != Some(view) {
        *last = Some(view);
        if let Some((fnode, ftf)) = focused.and_then(|f| nodes.get(f).ok()).filter(|(node, _)| node.size().y > 0.0) {
            let (fmin, fsize) = kit::input::rect_of(fnode, ftf);
            let (amin, asize) = kit::input::rect_of(n, tf);
            let over = (amin.y + 4.0) - fmin.y;
            let under = (fmin.y + fsize.y) - (amin.y + asize.y - 4.0);
            if over > 0.0 {
                sp.y = (sp.y - over).max(0.0);
            } else if under > 0.0 {
                sp.y = (sp.y + under).min(max);
            }
        }
    }
    if dy != 0.0 {
        sp.y = (sp.y - dy).clamp(0.0, max);
    }
}

/// Local progress of the picked mechanic / start point.
#[derive(Component)]
struct ProgressLine;

/// Progress key of the current pick (same as the fight records, `settings::progress_key`).
fn pick_key(pick: &Pick, p: &Pack) -> Option<String> {
    let ph = p.phases.get(pick.phase)?;
    let mode = match pick.mech {
        0 => xivsim_sim_core::RunMode::Phase { phase: ph.id.clone(), start: ph.starts.get(pick.start)?.key.clone() },
        m => xivsim_sim_core::RunMode::Mechanic { phase: ph.id.clone(), mechanic: ph.mechanics.get(m - 1)?.key.clone() },
    };
    settings::progress_key(p.id(), &mode)
}

/// The home board's resources and systems (gated by the screen, see `shell`).
pub fn install(app: &mut App) {
    use crate::shell::HomeEnter;
    let args = crate::game::args::raw_args();
    let get = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let s = app.world().resource::<UiSettings>().clone();
    let shot = get("--screenshot");
    let exit_after: Option<f64> = get("--exit-after").and_then(|v| v.parse().ok());
    // "Play together": what the last session left, else the values kept from last time
    let mp = Mp {
        nick: get("--nick").unwrap_or_else(|| s.nick.clone()),
        server: get("--server").or_else(|| Some(s.server.clone()).filter(|v| !v.is_empty() && v != crate::game::net::OLD_DEFAULT_SERVER)).unwrap_or_else(crate::game::net::default_server),
        // `?join=CODE` without a nickname lands here: the code is kept, the nickname asked for
        code: get("--code").or_else(|| get("--join")).map(|c| crate::game::net::clean_code(&c)).unwrap_or_default(),
        error: get("--mp-error").or_else(|| (get("--join").is_some() && get("--nick").is_none_or(|n| n.trim().is_empty() || n.starts_with("--"))).then(|| "nickname-missing".to_string())),
        // a code and a nickname together: straight to the lobby (without a nickname the board asks for it first)
        auto_lobby: get("--join").is_some_and(|c| !crate::game::net::clean_code(&c).is_empty()) && get("--nick").is_some_and(|n| !n.trim().is_empty() && !n.starts_with("--")),
        seat: get("--seat").and_then(|s| crate::game::args::parse_seat(&s)),
    };
    let mode = launch_mode(&args, &s.home_mode);
    app.init_resource::<Packs>()
        .insert_resource(Pick { mode, ..default() })
        .insert_resource(mp)
        .insert_resource(Shot { path: shot, exit_after })
        .add_systems(HomeEnter, setup)
        .add_systems(Update, (receive, build, react, mp_react, paste_react, scroll_page, take_shot, apply_mode, title_sync, gate_sync).run_if(board_on));
    app.add_systems(Update, open_creator.run_if(board_on));
    #[cfg(target_arch = "wasm32")]
    app.add_systems(Update, open_game_files.run_if(board_on));
    super::lobby::install(app);
    // key bindings: the table of the actions, the screen that changes them (home window and pause page)
    let bindings = super::keys::Bindings::from_saved(&s.keys);
    app.insert_resource(bindings);
    super::keys::screen::install(app);
    modal::install(app);
    updates::install(app);
    super::party::install(app);
}

/// Before the board is shown (again): it is built anew, the packs are asked for once, a relay session that ended
/// leaves its reason and its fields.
pub fn before_enter(world: &mut World, back: Option<crate::shell::MpBack>) {
    {
        let mut packs = world.resource_mut::<Packs>();
        packs.built = false;
        request_packs(&mut packs);
    }
    // the lobby of a session left behind is closed; the board is shown as it was
    world.resource_mut::<super::lobby::Lobby>().open = false;
    if let Some(b) = back {
        // a session that ended came from "join" when a code is known, else from "create"
        if !b.code.is_empty() {
            world.resource_mut::<Pick>().mode = Mode::Join;
        }
        let mut mp = world.resource_mut::<Mp>();
        mp.error = Some(b.token);
        mp.nick = b.nick;
        mp.server = b.server;
        mp.code = b.code;
        mp.auto_lobby = false;
    }
}

#[derive(Resource)]
struct Shot {
    path: Option<String>,
    exit_after: Option<f64>,
}

fn setup(mut commands: Commands, mut hints: ResMut<Hints>, mut owner: ResMut<KeyboardOwner>, mut touch: ResMut<kit::touch::TouchMode>, bd: Res<crate::game::backdrop::Backdrop>) {
    commands.spawn((Camera2d, HomeCamera));
    // a run that only renders the lobby scene has no board and no hint bar
    if bd.shot.is_some() {
        return;
    }
    touch.drag_scroll = true;
    touch.drag = Vec2::ZERO;
    touch.zone = None;
    owner.menu_screen = true;
    owner.tab_targets = false;
    hints.0 = vec![Hint::Navigate, Hint::Step, Hint::Confirm, Hint::Back];
}

/// Folder of the packs: `packs/` next to the exe, else the first `packs/` found going up from the exe, then from the
/// current directory (a dev build lives in `target/<profile>/`). Web: served next to the page.
pub(crate) fn pack_root() -> String {
    if cfg!(target_arch = "wasm32") {
        return "../packs".into();
    }
    let mut starts: Vec<std::path::PathBuf> = Vec::new();
    if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) {
        starts.push(d);
    }
    if let Ok(d) = std::env::current_dir() {
        starts.push(d);
    }
    for s in starts {
        for d in s.ancestors() {
            let c = d.join("packs");
            if c.is_dir() {
                return c.to_string_lossy().replace('\\', "/");
            }
        }
    }
    "packs".into()
}

fn start_loading(inbox: &Arc<Mutex<Option<Loaded>>>) {
    #[cfg(target_arch = "wasm32")]
    let inbox = Arc::downgrade(inbox);
    let root = pack_root();
    #[cfg(not(target_arch = "wasm32"))]
    {
        // the folders of `packs/`, then the `.xpk` archives next to it and next to the executable
        let out: Loaded = crate::game::load::discover_native(&root).into_iter().map(|(loc, r)| r.map(|p| (loc, p))).collect();
        *inbox.lock().unwrap() = Some(out);
    }
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_futures::spawn_local(async move {
        let mut out: Loaded = Vec::new();
        // the archives the hosting site lists (`/api/site`: the full one of each fight when it has one), else the public folders
        let site = crate::game::load::web_site_archives().await;
        let ids = if site.is_empty() { crate::game::load::web_pack_ids(&root).await } else { Vec::new() };
        // the fight the page was opened on keeps its archive; the other fights stay the public folders
        let mut page: Option<(String, String)> = None;
        let mut first = None;
        if let Some(loc) = crate::game::load::page_archive() {
            let r = crate::game::load::load_web(loc.clone()).await;
            if let Ok(p) = &r {
                page = Some((loc.clone(), p.id().to_string()));
            }
            first = Some((loc, r));
        }
        let at = page.as_ref().map(|(l, i)| (l.as_str(), i.as_str()));
        let dirs = if site.is_empty() { crate::game::load::web_pack_locations(&root, &ids, at) } else { crate::game::load::site_locations(&site, at) };
        for dir in dirs {
            match first.take_if(|(l, _)| *l == dir) {
                Some((_, r)) => out.push(r.map(|p| (dir, p))),
                None => out.push(crate::game::load::load_web(dir.clone()).await.map(|p| (dir, p))),
            }
        }
        // an archive that did not mount is reported like any other pack
        if let Some((_, Err(e))) = first {
            out.push(Err(e));
        }
        // A later source selection replaces the inbox. Ignore obsolete results
        // for the lobby as well as for the board.
        if let Some(inbox) = inbox.upgrade() {
            crate::game::net::remember_archives(&site, at);
            *inbox.lock().unwrap() = Some(out);
        }
    });
}

fn request_packs(packs: &mut Packs) {
    #[cfg(target_arch = "wasm32")]
    {
        let local = crate::game::webio::local_combat();
        if packs.asked && packs.requested_local != local {
            // Same fight ids and logic. Keep the current selection while the
            // matching full or public archives are being opened.
            packs.inbox = Arc::default();
            packs.asked = false;
            packs.listed = false;
        }
        packs.requested_local = local;
    }
    if !std::mem::replace(&mut packs.asked, true) {
        start_loading(&packs.inbox);
    }
}

fn receive(mut packs: ResMut<Packs>) {
    ensure_packs(&mut packs);
}

/// The fight list is wanted outside the board (the pause menu's "change fight" page): asked once, then picked up as
/// it arrives (the board's own system only runs on the board).
pub(crate) fn ensure_packs(packs: &mut Packs) {
    request_packs(packs);
    drain_packs(packs);
}

/// The selectors' own moves: one step (or a jump to a choice) of the fight, mode, phase, mechanic, start point and
/// strat selectors. Returns true when the selector changed something.
pub(crate) fn step(sel: Sel, d: i32, pick: &mut Pick, packs: &Packs) -> bool {
    let Some((_, p, _)) = packs.list.get(pick.pack) else { return false };
    let ph = p.phases.get(pick.phase);
    let wrap = |v: usize, d: i32, n: usize| if n == 0 { 0 } else { (v as i32 + d).rem_euclid(n as i32) as usize };
    match sel {
        Sel::Fight => {
            pick.pack = wrap(pick.pack, d, packs.list.len());
            if let Some((_, np, _)) = packs.list.get(pick.pack) {
                reset_for(pick, np);
            }
        }
        Sel::Chain => pick.chain = !pick.chain,
        Sel::Phase => {
            pick.phase = wrap(pick.phase, d, p.phases.len());
            pick.mech = 0;
            pick.start = 0;
        }
        Sel::Mech => pick.mech = wrap(pick.mech, d, ph.map(|ph| ph.mechanics.len() + 1).unwrap_or(1)),
        Sel::Start => pick.start = wrap(pick.start, d, ph.map(|ph| ph.starts.len()).unwrap_or(1)),
        Sel::Strat => pick.strat = wrap(pick.strat, d, p.strats.len()),
        Sel::Seat => pick.seat = wrap(pick.seat, d, 9),
        _ => return false,
    }
    true
}

/// The selectors point at the fight that is running (the pause menu's "change fight" page opens on it).
pub(crate) fn point_at(pick: &mut Pick, packs: &Packs, pack: &str, mode: &xivsim_sim_core::RunMode, at: Option<&(usize, String)>, strat: &str, seat: Option<Slot>) {
    use xivsim_sim_core::RunMode;
    let Some(pi) = packs.list.iter().position(|(_, p, _)| p.id() == pack) else { return };
    let p = &packs.list[pi].1;
    pick.pack = pi;
    reset_for(pick, p);
    pick.strat = p.strats.keys().position(|k| k == strat).unwrap_or(pick.strat);
    pick.chain = matches!(mode, RunMode::FullPull);
    pick.seat = seat.map(|s| s.index() + 1).unwrap_or(0);
    match mode {
        RunMode::Mechanic { phase, mechanic } => {
            if let Some((i, ph)) = p.phases.iter().enumerate().find(|(_, ph)| &ph.id == phase) {
                pick.phase = i;
                pick.mech = ph.mechanics.iter().position(|m| &m.key == mechanic).map(|m| m + 1).unwrap_or(0);
            }
        }
        RunMode::Phase { phase, start } => {
            if let Some((i, ph)) = p.phases.iter().enumerate().find(|(_, ph)| &ph.id == phase) {
                pick.phase = i;
                pick.start = ph.starts.iter().position(|s| &s.key == start).unwrap_or(0);
            }
        }
        RunMode::FullPull => {
            if let Some((n, key)) = at {
                if let Some(ph) = p.phases.get(*n) {
                    pick.phase = *n;
                    pick.start = ph.starts.iter().position(|s| &s.key == key).unwrap_or(0);
                }
            }
        }
    }
}

fn drain_packs(packs: &mut Packs) {
    let Some(list) = packs.inbox.lock().unwrap().take() else { return };
    packs.listed = true;
    packs.refused.clear();
    for r in list {
        match r {
            // a base pack (no phase) is not a fight
            Ok((dir, p)) if !p.phases.is_empty() => match Localizer::new(&p, None) {
                Ok(l) => {
                    #[cfg(target_arch = "wasm32")]
                    if let Some(old) = packs.list.iter_mut().find(|(_, old, _)| old.id() == p.id()) {
                        *old = (dir, Arc::new(p), l);
                        continue;
                    }
                    packs.list.push((dir, Arc::new(p), l));
                }
                Err(e) => warn!("XIVSIM_HOME {dir}: {e:?}"),
            },
            Ok(_) => {}
            Err(e) => {
                warn!("XIVSIM_HOME pack: {e}");
                if gate_line(Some(&e), None, "").is_some() {
                    packs.refused.push(e);
                }
            }
        }
    }
}

fn seat_key(i: usize) -> Option<Slot> {
    if i == 0 { None } else { Slot::ALL.get(i - 1).copied() }
}

/// Every choice of a selector (their texts) and the current one.
pub(crate) fn choices_of(sel: Sel, pick: &Pick, packs: &Packs, tr: &Tr, s: &UiSettings) -> (Vec<String>, usize) {
    let Some((_, p, loc)) = packs.list.get(pick.pack) else { return (Vec::new(), 0) };
    let t = |k: &str| loc.render(&tr.lang, &Msg::key(k));
    let ph = p.phases.get(pick.phase);
    let on_off = |on: bool| (vec![tr.t("ui-set-opt-off"), tr.t("ui-set-opt-on")], on as usize);
    match sel {
        Sel::Mode => (vec![tr.t("ui-home-mode-solo"), tr.t("ui-home-mode-host"), tr.t("ui-home-mode-join")], pick.mode.index()),
        Sel::Fight => (packs.list.iter().map(|(_, p, l)| p.manifest.pack.name.as_ref().map(|n| l.render(&tr.lang, &Msg::key(n))).unwrap_or_else(|| p.id().to_string())).collect(), pick.pack),
        Sel::Chain => (vec![tr.t("ui-home-chain-on"), tr.t("ui-home-chain-off")], !pick.chain as usize),
        Sel::Phase => (p.phases.iter().map(|ph| t(&ph.label)).collect(), pick.phase),
        Sel::Mech => {
            let mut v = vec![tr.t("ui-home-whole-phase")];
            v.extend(ph.iter().flat_map(|ph| ph.mechanics.iter().map(|m| t(&m.label))));
            (v, pick.mech)
        }
        Sel::Start => (ph.map(|ph| ph.starts.iter().map(|s| t(&s.label)).collect()).unwrap_or_default(), pick.start),
        Sel::Strat => (p.strats.values().map(|s| t(&s.label)).collect(), pick.strat),
        Sel::Seat => ((0..9).map(|i| seat_key(i).map(|s| t(&format!("role-short-{}", s.key()))).unwrap_or_else(|| tr.t("ui-home-spectate"))).collect(), pick.seat),
        Sel::Tanks => {
            let (pairs, current) = tank_selection(p, s);
            if pairs.is_empty() { return (vec!["—".into()], 0); }
            (pairs.iter().map(|pair| pair.join(" / ")).collect(), current)
        }
        Sel::Lang => (LANGS.iter().map(|l| tr.t(&format!("ui-lang-{l}"))).collect(), LANGS.iter().position(|l| *l == tr.lang).unwrap_or(0)),
        Sel::Scale => (settings::scale_labels(tr),settings::scale_index(s.scale)),
        Sel::Telegraph => ((0..settings::TELEGRAPH_PRESETS).map(|i| tr.t(&format!("ui-tg-preset-{i}"))).collect(), s.telegraph_preset as usize),
        Sel::KbLayout => {
            let auto = tr.ta("ui-keys-layout-auto", vec![("layout", xivsim_sim_core::TextArg::Raw(super::keys::Layout::for_lang(&tr.lang).id().to_ascii_uppercase()))]);
            let mut v = vec![auto];
            v.extend(super::keys::Layout::ALL.iter().map(|l| l.id().to_ascii_uppercase()));
            (v, super::keys::Layout::from_id(&s.kb_layout).map_or(0, |l| 1 + super::keys::Layout::ALL.iter().position(|x| *x == l).unwrap_or(0)))
        }
        Sel::ImmPlayers => on_off(s.immortal_players),
        Sel::ImmBots => on_off(s.immortal_bots),
        Sel::AutoCheckUpdates => on_off(s.auto_check_updates),
        Sel::Opt(i) => on_off(opt_value(p, s, i)),
        Sel::Vid(v) => video::choices(v, tr, s),
    }
}

fn fit_control(kit: &mut Kit, control: Entity, width: Val) {
    kit.commands.entity(control).entry::<Node>().and_modify(move |mut n| {
        n.width = width;
        n.min_width = px(0);
        n.max_width = percent(100);
    });
}

fn row(kit: &mut Kit, parent: Entity, label: &str, sel: Sel, sel_w: f32) -> Entity {
    // narrow card: the selector wraps under its label
    let r = kit.node(parent, Node { column_gap: px(12), row_gap: px(4), flex_wrap: FlexWrap::Wrap, align_items: AlignItems::Center, justify_content: JustifyContent::SpaceBetween, ..default() });
    let ink = kit.theme.ink_2;
    let label = kit.label(r, label, true, Style::Label, ink);
    kit.setting_label(label);
    if sel == Sel::Tanks {
        kit.commands.entity(r).insert(OptRow::Tanks);
    }
    let tip = match sel {
        Sel::Vid(v) => v.help().map(|k| (super::kit::widgets::Tooltip(kit.tr.t(k)), super::kit::widgets::TipKey(k.to_string()))),
        _ => None,
    };
    if sel.is_toggle() {
        // an on / off setting is a check box (the board's react system fills in its state)
        let b = kit.toggle_cell(r, false, 0, sel_w);
        kit.commands.entity(b).insert(sel);
        if let Some(t) = tip {
            kit.commands.entity(b).insert(t);
        }
        return b;
    }
    let (s, v) = kit.setting_selector(r, 0, sel_w);
    kit.commands.entity(s).insert(sel);
    if matches!(sel, Sel::Vid(Vid::Theme)) {
        kit.commands.entity(s).insert(kit::dropdown::CloseOnChoiceCountChange);
    }
    kit.commands.entity(v).insert(SelValue(sel));
    if let Some(t) = tip {
        kit.commands.entity(s).insert(t);
    }
    s
}

/// The preview starts loading immediately. Don't send a fresh DSR install to the
/// game archives for an unrelated embedded TEA preview.
fn initial_pack<'a>(last: &str, ids: impl Iterator<Item = &'a str> + Clone, complete: impl Fn(usize) -> bool) -> usize {
    if let Some(saved) = ids.clone().position(|id| id == last) {
        return saved;
    }
    ids.enumerate().min_by_key(|&(i, id)| (!complete(i), id != "tea")).map_or(0, |(i, _)| i)
}

fn build(mut kit: Kit, mut packs: ResMut<Packs>, mut focus: ResMut<Focus>, set: Res<UiSettings>, mut pick: ResMut<Pick>, mp: Res<Mp>, video_tab: Res<video::sections::Current>, lobby: Res<super::lobby::Lobby>) {
    if packs.built || packs.list.is_empty() && packs.inbox.lock().unwrap().is_some() {
        return;
    }
    if packs.list.is_empty() {
        return;
    }
    packs.built = true;
    // the pack's default strat first (the board comes back with the last pick)
    if !std::mem::replace(&mut pick.inited, true) {
        pick.chain = true;
        pick.pack = initial_pack(&set.last_pack, packs.list.iter().map(|(_, p, _)| p.id()), |i| {
            #[cfg(not(target_arch = "wasm32"))]
            {
                let (loc, pack, _) = &packs.list[i];
                super::gamefiles::complete_pack(loc, pack)
            }
            #[cfg(target_arch = "wasm32")]
            { let _ = i; true }
        });
        if let Some((_, p, _)) = packs.list.get(pick.pack) {
            reset_for(&mut pick, p);
        }
    }
    pick.pack = pick.pack.min(packs.list.len() - 1);
    let th = kit.theme.clone();
    // (`set` is the settings card below)
    let ui_set: UiSettings = (*set).clone();
    let page = kit
        .commands
        .spawn((
            HomePage,
            BoardScroll,
            ScrollPosition::default(),
            // the board is taller than a small window or a large interface scale: the wheel scrolls it
            Node { width: percent(100), height: percent(100), flex_direction: FlexDirection::Column, padding: UiRect::new(px(48), px(48), px(32), px(64)), row_gap: px(18), overflow: Overflow::scroll_y(), ..default() },
            BackgroundGradient(vec![Gradient::Radial(RadialGradient::new(UiPosition::TOP, RadialGradientShape::FarthestCorner, vec![ColorStop::percent(th.bg_glow, 0.0), ColorStop::percent(Color::NONE, 60.0)]))]),
        ))
        .id();
    let head = kit.node(page, Node { flex_direction: FlexDirection::Column, flex_shrink: 0.0, ..default() });
    kit.label(head, "ui-home-kicker", true, Style::Label, th.accent);
    let title = kit.label(head, "ui-home-title", true, Style::H1, th.ink);
    kit.commands.entity(title).insert((HomeTitle, TextLayout::default()));
    // the board is a grid of equal columns that share the same top, width and inner margins; nothing scrolls at 1080p:
    // 1. what the board is for + the fight, 2. the session (create / join only), 3. the settings then the sound, 4. the graphics
    let cols = kit.node(page, Node { column_gap: px(24), row_gap: px(18), flex_wrap: FlexWrap::Wrap, align_items: AlignItems::FlexStart, flex_shrink: 0.0, ..default() });
    let col = Node { flex_grow: 1.0, flex_basis: px(th.geo.panel_min * 1.25), min_width: px(th.geo.panel_min), max_width: px(th.geo.panel_max), flex_direction: FlexDirection::Column, row_gap: px(18), ..default() };
    // every card of the grid: the same inner margin and row spacing
    let inner = Node { flex_direction: FlexDirection::Column, padding: UiRect::all(px(14)), row_gap: px(10), ..default() };
    let col_fight = kit.node(cols, col.clone());
    kit.commands.entity(col_fight).insert(Card);
    // first of all, what the board is for: a fight alone, a session to create, a session to join
    let (_, modeb) = kit.panel(Some(col_fight), None, Look::Panel, default());
    kit.commands.entity(modeb).insert(inner.clone());
    let mode_sel = row(&mut kit, modeb, "ui-home-mode", Sel::Mode, 240.0);
    // On the web the creator also opens the local SqPack picker.
    {
        let b = kit.button(modeb, "ui-home-creator", false);
        kit.commands.entity(b).insert(CreatorBtn);
    }
    // one panel: the fight selector on top, then the settings of the picked fight (the selectors drive `Pick`); solo and create
    let (card, body) = kit.panel(Some(col_fight), None, Look::Panel, default());
    kit.commands.entity(card).insert(OnlyIn(&[Mode::Solo, Mode::Host]));
    kit.commands.entity(body).insert(inner.clone());
    row(&mut kit, body, "ui-home-fight", Sel::Fight, 240.0);
    let meta = kit.text(body, "", Style::Small, th.ink_3);
    kit.commands.entity(meta).insert((PackMeta, TextLayout::default()));
    // local progress over the pack: mechanics cleared at least once / all mechanics
    let prog = kit.text(body, "", Style::Small, th.accent);
    kit.commands.entity(prog).insert((PackProgress, TextLayout::default()));
    let gate = kit.text(body, "", Style::Small, th.fail);
    kit.commands.entity(gate).insert((GateNote, Node { display: Display::None, max_width: px(th.geo.panel_max - 32.0), ..default() }, TextLayout::default()));
    row(&mut kit, body, "ui-home-chain", Sel::Chain, 240.0);
    let note = kit.label(body, "ui-home-chain-note", false, Style::Small, th.ink_3);
    let right_wrap = TextLayout::new(Justify::Right, bevy::text::LineBreak::WordOrCharacter);
    kit.commands.entity(note).insert((Node { width: percent(100), ..default() }, right_wrap));
    row(&mut kit, body, "ui-home-phase", Sel::Phase, 240.0);
    row(&mut kit, body, "ui-home-mech", Sel::Mech, 240.0);
    let pr = kit.text(body, "", Style::Small, th.ink_2);
    kit.commands.entity(pr).insert((ProgressLine, Node { width: percent(100), ..default() }, right_wrap));
    row(&mut kit, body, "ui-home-start", Sel::Start, 240.0);
    row(&mut kit, body, "ui-home-strat", Sel::Strat, 240.0);
    row(&mut kit, body, "ui-home-seat", Sel::Seat, 240.0);
    if packs.list.iter().any(|(_, p, _)| !p.tank_pairs().is_empty()) {
        row(&mut kit, body, "ui-home-tanks", Sel::Tanks, 240.0);
    }
    // the options the picked fight declares (its pack's, not the sim's); rows for the most options any fight declares,
    // the picked fight shows its own (`react`)
    {
        let most = packs.list.iter().map(|(_, p, _)| p.manifest.option.len()).max().unwrap_or(0);
        if most > 0 {
            let h = kit.label(body, "ui-set-pack-options", true, Style::Label, th.accent);
            kit.commands.entity(h).insert(OptRow::Pack(0));
            for i in 0..most {
                let r = kit.node(body, Node { column_gap: px(12), row_gap: px(4), flex_wrap: FlexWrap::Wrap, align_items: AlignItems::Center, justify_content: JustifyContent::SpaceBetween, ..default() });
                kit.commands.entity(r).insert(OptRow::Pack(i));
                let ink = kit.theme.ink_2;
                let l = kit.text(r, "", Style::Label, ink);
                kit.commands.entity(l).insert((OptLabel(i), TextLayout::default()));
                let b = kit.toggle_cell(r, false, 0, 120.0);
                kit.commands.entity(b).insert(Sel::Opt(i));
            }
        }
    }
    let b = kit.button(body, "ui-home-go", true);
    kit.commands.entity(b).insert((StartBtn, OnlyIn(&[Mode::Solo])));
    // the session: nickname, relay address; create (the fight picked in the card on the left) or join with a code or a link
    let col_session = kit.node(cols, col.clone());
    kit.commands.entity(col_session).insert((Card, OnlyIn(&[Mode::Host, Mode::Join])));
    let (_, mpb) = kit.panel(Some(col_session), Some("ui-home-session"), Look::Panel, default());
    kit.commands.entity(mpb).insert(inner.clone());
    let wrap = Node { max_width: px(288), ..default() };
    let l = kit.label(mpb, "ui-home-session-host-text", false, Style::Small, th.ink_2);
    kit.commands.entity(l).insert((wrap.clone(), TextLayout::default(), OnlyIn(&[Mode::Host])));
    let l = kit.label(mpb, "ui-home-session-join-text", false, Style::Small, th.ink_2);
    kit.commands.entity(l).insert((wrap.clone(), TextLayout::default(), OnlyIn(&[Mode::Join])));
    kit.label(mpb, "ui-home-mp-nick", true, Style::Label, th.hud_label);
    let f = kit.field(mpb, "ui-home-mp-nick-hint", &mp.nick, 20, kit::field::accept_nick, false, 288.0, 0);
    fit_control(&mut kit, f, percent(100));
    kit.commands.entity(f).insert(MpField::Nick);
    // join: the code, or the invitation link pasted whole
    let code_box = kit.node(mpb, Node { flex_direction: FlexDirection::Column, row_gap: px(8), ..default() });
    kit.commands.entity(code_box).insert(OnlyIn(&[Mode::Join]));
    kit.label(code_box, "ui-home-mp-code", true, Style::Label, th.hud_label);
    let code_row = kit.node(code_box, Node { column_gap: px(th.gap), row_gap: px(4), flex_wrap: FlexWrap::Wrap, align_items: AlignItems::Center, ..default() });
    let f = kit.field_ex(code_row, "ui-home-mp-code-hint", &mp.code, crate::game::net::CODE_LEN, kit::field::accept_code, true, 190.0, 0, crate::game::net::extract_code);
    fit_control(&mut kit, f, px(190));
    kit.commands.entity(f).insert(MpField::Code);
    let b = kit.button(code_row, "ui-home-mp-paste", false);
    kit.commands.entity(b).insert(MpBtn::Paste);
    kit.label(mpb, "ui-home-mp-server", true, Style::Label, th.hud_label);
    let f = kit.field(mpb, "ui-home-mp-server-hint", &mp.server, 60, kit::field::accept_addr, false, 288.0, 0);
    fit_control(&mut kit, f, percent(100));
    kit.commands.entity(f).insert(MpField::Server);
    let b = kit.button(mpb, "ui-home-mp-host", false);
    kit.commands.entity(b).insert((MpBtn::Host, OnlyIn(&[Mode::Host])));
    let b = kit.button(mpb, "ui-home-mp-continue", true);
    kit.commands.entity(b).insert((MpBtn::Join, OnlyIn(&[Mode::Join])));
    let e = kit.commands.spawn((super::kit::text::para("", Style::Small, th.fail), wrap, ChildOf(mpb), MpError)).id();
    let _ = e;
    // the sim's settings (kept in `UiSettings`, the same for every fight and every theme), the sound under them
    let col_set = kit.node(cols, col.clone());
    kit.commands.entity(col_set).insert(Card);
    let (_, set) = kit.panel(Some(col_set), Some("ui-tab-settings"), Look::Panel, default());
    kit.commands.entity(set).insert(inner.clone());
    row(&mut kit, set, "ui-set-lang", Sel::Lang, 240.0);
    row(&mut kit, set, "ui-set-scale", Sel::Scale, 240.0);
    for v in Vid::interface() {
        row(&mut kit, set, v.label(), Sel::Vid(v), 240.0);
    }
    row(&mut kit, set, "ui-set-telegraph", Sel::Telegraph, 240.0);
    // keyboard: the layout the key names are printed for, and the window that rebinds the keys (it has the layout too)
    row(&mut kit, set, "ui-set-kb-layout", Sel::KbLayout, 240.0);
    let b = kit.button(set, "ui-set-keys-open", false);
    kit.commands.entity(b).insert(modal::Open::Keys);
    let b = kit.button(set, "ui-party-title", false);
    kit.commands.entity(b).insert(modal::Open::Party);
    // training settings of the fights started from here (a session host's choice reaches everyone); they are passed to
    // the fight window on Start / Host
    row(&mut kit, set, "ui-set-immortal-players", Sel::ImmPlayers, 120.0);
    row(&mut kit, set, "ui-set-immortal-bots", Sel::ImmBots, 120.0);
    // audio settings under them (sound is only heard from the installed game or an audio pack next to the fight's pack)
    let (_, aud) = kit.panel(Some(col_set), Some("ui-set-audio"), Look::Panel, default());
    kit.commands.entity(aud).insert(inner.clone());
    super::audiomenu::rows(&mut kit, aud, &ui_set, 0, 240.0);
    // Both clients expose the local game-file setup beside the other settings.
    let b = kit.button(set, "ui-gf-title", false);
    #[cfg(not(target_arch = "wasm32"))]
    kit.commands.entity(b).insert(modal::Open::GameFiles);
    #[cfg(target_arch = "wasm32")]
    kit.commands.entity(b).insert(GameFilesBtn);
    row(&mut kit, set, "ui-set-auto-updates", Sel::AutoCheckUpdates, 60.0);
    let b = kit.button(set, "ui-update-check", false);
    kit.commands.entity(b).insert(updates::CheckNow);
    // graphical settings: their own column, the same grid
    let col_gfx = kit.node(cols, col);
    kit.commands.entity(col_gfx).insert(Card);
    let (_, gfx) = kit.panel(Some(col_gfx), Some("ui-set-video"), Look::Panel, default());
    kit.commands.entity(gfx).insert(inner);
    video::sections::build(&mut kit, gfx, 0, video_tab.0, ui_set.gfx_character_light, 240.0, |kit, parent, v| {
        row(kit, parent, v.label(), Sel::Vid(v), 240.0)
    });
    // A code can open the lobby before the catalog arrives. Building the
    // board behind it must not move keyboard focus to a hidden selector.
    if !lobby.open && !mp.auto_lobby {
        focus.request = Some(mode_sel);
    }
}

#[allow(clippy::too_many_arguments)]
fn react(
    packs: Res<Packs>,
    mut pick: ResMut<Pick>,
    mut s: ResMut<UiSettings>,
    mut dirty: ResMut<Dirty>,
    mut tr: ResMut<Tr>,
    mut steps: MessageReader<StepMsg>,
    mut picks: MessageReader<PickMsg>,
    mut acts: MessageReader<Activate>,
    mut nav: MessageReader<NavMsg>,
    mut sels: Query<(&Sel, &mut Choices)>,
    starts: Query<(), With<StartBtn>>,
    mut vals: Query<(&SelValue, &mut Text), Without<ProgressLine>>,
    (time, mut goto, mut settings_window, mut lobby): (Res<Time<Real>>, ResMut<Goto>, ResMut<modal::WindowState>, ResMut<super::lobby::Lobby>),
    mut prog: Query<&mut Text, With<ProgressLine>>,
    mut labels: Query<(&OptLabel, &mut Text), (Without<ProgressLine>, Without<SelValue>)>,
    (mut meta, mut cleared, mut rows, mut checks, mut boxes, mut last_theme_available): (
        Query<&mut Text, (With<PackMeta>, Without<PackProgress>, Without<ProgressLine>, Without<SelValue>, Without<OptLabel>)>,
        Query<&mut Text, (With<PackProgress>, Without<PackMeta>, Without<ProgressLine>, Without<SelValue>, Without<OptLabel>)>,
        Query<(&OptRow, &mut Node)>,
        MessageReader<CheckMsg>,
        Query<(&Sel, &mut Checkbox)>,
        Local<bool>,
    ),
) {
    for n in nav.read() {
        if *n == NavMsg::Back {
            if settings_window.open.is_some() {
                settings_window.open = None;
            } else if lobby.open {
                lobby.open = false;
            }
        }
    }
    let Some((_, p, _)) = packs.list.get(pick.pack) else { return };
    // an arrow / Left / Right steps by one; a pick in the list jumps to its choice
    let mut moves: Vec<(Sel, i32)> = steps.read().filter_map(|m| sels.get(m.entity).ok().map(|(s, _)| (*s, m.dir))).collect();
    moves.extend(picks.read().filter_map(|m| sels.get(m.entity).ok().map(|(s, c)| (*s, m.index as i32 - c.current as i32))));
    // a check box flipped by the player: the setting flips with it
    moves.extend(checks.read().filter_map(|m| boxes.get(m.entity).ok().map(|(s, _)| (*s, 1))));
    moves.retain(|(_, d)| *d != 0);
    let mut go = false;
    for a in acts.read() {
        if starts.get(a.0).is_ok() {
            go = true;
        }
    }
    let wrap = |v: usize, d: i32, n: usize| if n == 0 { 0 } else { (v as i32 + d).rem_euclid(n as i32) as usize };
    let mut changed = !moves.is_empty() || tr.is_changed();
    let before = (pick.pack, pick.phase, pick.mech, pick.start, pick.strat, pick.seat, pick.chain);
    for (sel, d) in moves {
        match sel {
            Sel::Mode => {
                pick.mode = Mode::ALL[wrap(pick.mode.index(), d, Mode::ALL.len())];
                s.home_mode = pick.mode.key().to_string();
                dirty.mark(time.elapsed_secs_f64());
            }
            Sel::Fight | Sel::Chain | Sel::Phase | Sel::Mech | Sel::Start | Sel::Strat | Sel::Seat => {
                step(sel, d, &mut pick, &packs);
                if sel == Sel::Fight {
                    changed = true;
                    break;
                }
            }
            Sel::Lang => {
                let i = LANGS.iter().position(|l| *l == tr.lang).unwrap_or(0);
                let l = LANGS[wrap(i, d, LANGS.len())].to_string();
                tr.lang = l.clone();
                s.lang = l;
                dirty.mark(time.elapsed_secs_f64());
            }
            Sel::Scale => {
                s.scale = settings::step_scale(s.scale, d);
                dirty.mark(time.elapsed_secs_f64());
            }
            Sel::Telegraph => {
                s.telegraph_preset = wrap(s.telegraph_preset as usize, d, settings::TELEGRAPH_PRESETS) as u8;
                dirty.mark(time.elapsed_secs_f64());
            }
            Sel::KbLayout => {
                let cur = super::keys::Layout::from_id(&s.kb_layout).map_or(0, |l| 1 + super::keys::Layout::ALL.iter().position(|x| *x == l).unwrap_or(0));
                s.kb_layout = match wrap(cur, d, super::keys::Layout::ALL.len() + 1) {
                    0 => String::new(),
                    n => super::keys::Layout::ALL[n - 1].id().to_string(),
                };
                dirty.mark(time.elapsed_secs_f64());
            }
            Sel::ImmPlayers => {
                s.immortal_players = !s.immortal_players;
                dirty.mark(time.elapsed_secs_f64());
            }
            Sel::ImmBots => {
                s.immortal_bots = !s.immortal_bots;
                dirty.mark(time.elapsed_secs_f64());
            }
            Sel::AutoCheckUpdates => {
                s.auto_check_updates = !s.auto_check_updates;
                dirty.mark(time.elapsed_secs_f64());
            }
            Sel::Tanks => {
                let (pairs, cur) = tank_selection(p, &s);
                if !pairs.is_empty() {
                    s.tank_pairs.insert(p.id().into(), pairs[wrap(cur, d, pairs.len())].clone());
                    dirty.mark(time.elapsed_secs_f64());
                }
            }
            Sel::Opt(i) => {
                if let Some(o) = p.manifest.option.get(i) {
                    let now = opt_value(p, &s, i);
                    s.pack_options.insert(format!("{}/{}", p.id(), o.id), !now);
                    dirty.mark(time.elapsed_secs_f64());
                }
            }
            Sel::Vid(v) => {
                let (items, cur) = video::choices(v, &tr, &s);
                video::pick(v, wrap(cur, d, items.len()), &mut s);
                dirty.mark(time.elapsed_secs_f64());
            }
        }
        changed = true;
    }
    // the check boxes show the settings (the fight may have changed: its options are the ones shown)
    if let Some((_, p, _)) = packs.list.get(pick.pack) {
        for (sel, mut b) in &mut boxes {
            if let Some(on) = toggle_value(*sel, p, &s) {
                if b.on != on {
                    b.on = on;
                }
            }
        }
    }
    if before != (pick.pack, pick.phase, pick.mech, pick.start, pick.strat, pick.seat, pick.chain) {
        info!("XIVSIM_INPUT home pick pack={} phase={} mech={} start={} strat={} seat={} chain={}", pick.pack, pick.phase, pick.mech, pick.start, pick.strat, pick.seat, pick.chain);
    }
    // the fight may have changed above
    let Some((dir, p, loc)) = packs.list.get(pick.pack) else { return };
    let theme_available = kit::gfx::available();
    let theme_availability_changed = std::mem::replace(&mut *last_theme_available, theme_available) != theme_available;
    let refresh = changed || vals.iter().any(|(_, t)| t.0.is_empty());
    if refresh || theme_availability_changed {
        let needs_update = |sel| refresh || matches!(sel, Sel::Vid(Vid::Theme));
        for (sv, mut t) in &mut vals {
            if needs_update(sv.0) {
                let (items, cur) = choices_of(sv.0, &pick, &packs, &tr, &s);
                let v = items.get(cur).cloned().unwrap_or_default();
                if t.0 != v {
                    t.0 = v;
                }
            }
        }
        for (sel, mut c) in &mut sels {
            if needs_update(*sel) {
                let (items, cur) = choices_of(*sel, &pick, &packs, &tr, &s);
                Choices::set(&mut c, items, cur);
            }
        }
    }
    if refresh {
        let meta_line = tr.ta("ui-home-pack-meta", vec![("phases", xivsim_sim_core::TextArg::Int(p.phases.len() as i64)), ("strats", xivsim_sim_core::TextArg::Int(p.strats.len() as i64))]);
        // the declared version, the one a session compares with the host's
        let version_line = tr.ta("ui-home-pack-version", vec![("pack", xivsim_sim_core::TextArg::Raw(p.id().to_string())), ("version", xivsim_sim_core::TextArg::Raw(p.manifest.pack.version.clone()))]);
        let meta_line = format!("{meta_line} - {version_line}");
        for mut t in &mut meta {
            if t.0 != meta_line {
                t.0 = meta_line.clone();
            }
        }
        // local progress over the pack: mechanics cleared at least once / all mechanics
        let all: Vec<String> = p.phases.iter().flat_map(|ph| ph.mechanics.iter().map(move |m| format!("{}/{}/m:{}", p.id(), ph.id, m.key))).collect();
        let done = all.iter().filter(|k| s.progress.get(*k).is_some_and(|g| g.clean > 0)).count();
        let done_line = tr.ta("ui-home-pack-progress", vec![("cleared", xivsim_sim_core::TextArg::Int(done as i64)), ("total", xivsim_sim_core::TextArg::Int(all.len() as i64))]);
        for mut t in &mut cleared {
            if t.0 != done_line {
                t.0 = done_line.clone();
            }
        }
        for (r, mut n) in &mut rows {
            let visible = match r {
                OptRow::Pack(i) => p.manifest.option.len() > *i,
                OptRow::Tanks => !p.tank_pairs().is_empty(),
            };
            let d = if visible { Display::Flex } else { Display::None };
            if n.display != d {
                n.display = d;
            }
        }
        for (l, mut t) in &mut labels {
            let v = p.manifest.option.get(l.0).map(|o| loc.render(&tr.lang, &Msg::key(&o.label))).unwrap_or_default();
            if t.0 != v {
                t.0 = v;
            }
        }
        let g = pick_key(&pick, p).and_then(|k| s.progress.get(&k).copied()).unwrap_or_default();
        let line = if g.tries == 0 {
            tr.t("ui-home-progress-none")
        } else {
            tr.ta("ui-home-progress", vec![("tries", xivsim_sim_core::TextArg::Int(g.tries as i64)), ("clean", xivsim_sim_core::TextArg::Int(g.clean as i64))])
        };
        for mut t in &mut prog {
            if t.0 != line {
                t.0 = line.clone();
            }
        }
    }
    if go {
        let args = fight_args(dir, p, &pick, &tr.lang, &s);
        info!("XIVSIM_HOME start {args:?}");
        remember(&mut s, &mut dirty, p.id(), time.elapsed_secs_f64());
        match to_game_args(&args) {
            Ok(a) => goto.0 = Some(Next::Fight(Box::new(a))),
            Err(e) => error!("XIVSIM_HOME cannot start {args:?}: {e}"),
        }
    }
}

/// The fight the board comes back to next time.
fn remember(s: &mut UiSettings, dirty: &mut Dirty, id: &str, now: f64) {
    if s.last_pack != id {
        s.last_pack = id.to_string();
        dirty.mark(now);
    }
}

/// The options of a fight as the game parses them (the command line they stand for).
pub(crate) fn to_game_args(args: &[(String, String)]) -> Result<GameArgs, String> {
    let mut list = vec![String::new()];
    for (k, v) in args {
        list.push(format!("--{k}"));
        if !v.is_empty() {
            list.push(v.clone());
        }
    }
    GameArgs::from_list(&list)
}

/// The command line of the fight the selectors point at (solo; a host adds `--host --nick ..`).
pub(crate) fn fight_args(dir: &str, p: &Pack, pick: &Pick, lang: &str, set: &UiSettings) -> Vec<(String, String)> {
    let ph = &p.phases[pick.phase.min(p.phases.len() - 1)];
    let mut args: Vec<(String, String)> = vec![("pack".into(), dir.to_string()), ("lang".into(), lang.to_string())];
    if pick.chain && p.phases.len() > 1 {
        // the whole fight is one session: it starts at the picked point (a seek over the phases before it) and goes on
        args.push(("full-pull".into(), String::new()));
        let start_key = match pick.mech {
            0 => ph.starts.get(pick.start).map(|sp| sp.key.clone()),
            m => ph.mechanics.get(m - 1).and_then(|me| ph.starts.get(me.start)).map(|sp| sp.key.clone()),
        };
        if let Some(key) = start_key.filter(|_| pick.phase > 0 || pick.start > 0 || pick.mech > 0) {
            args.push(("at".into(), format!("{}:{key}", ph.index + 1)));
        }
    } else {
        args.push(("phase".into(), format!("{}", ph.index + 1)));
        match pick.mech {
            0 => {
                if let Some(sp) = ph.starts.get(pick.start) {
                    args.push(("start".into(), sp.key.clone()));
                }
            }
            m => {
                if let Some(me) = ph.mechanics.get(m - 1) {
                    args.push(("mech".into(), me.key.clone()));
                }
            }
        }
    }
    if let Some(st) = p.strats.keys().nth(pick.strat) {
        args.push(("strat".into(), st.clone()));
    }
    if let Some(seat) = seat_key(pick.seat) {
        args.push(("seat".into(), seat.key().to_string()));
    }
    let (pairs, current) = tank_selection(p, set);
    if let Some(pair) = pairs.get(current) {
        args.push(("tanks".into(), pair.join(".")));
    }
    if set.immortal_players {
        args.push(("immortal-players".into(), String::new()));
    }
    if set.immortal_bots {
        args.push(("immortal-bots".into(), String::new()));
    }
    for (i, o) in p.manifest.option.iter().enumerate() {
        args.push(("option".into(), format!("{}={}", o.id, if opt_value(p, set, i) { "on" } else { "off" })));
    }
    args
}

/// Token (`ui-net-err-<token>`) of a nickname the relay would refuse, checked before leaving the home board.
pub(super) fn nick_error(nick: &str) -> Option<&'static str> {
    match xivsim_session::validate_nickname(nick) {
        Ok(_) => None,
        Err(xivsim_session::RejectReason::NicknameMissing) => Some("nickname-missing"),
        Err(_) => Some("nickname-invalid"),
    }
}

/// "Play together": Host starts the picked fight as a session, Join enters the session of the typed code. The fight
/// window does the talking to the relay; when that fails it comes back here with the reason (`--mp-error`).
#[allow(clippy::too_many_arguments)]
fn mp_react(
    packs: Res<Packs>,
    pick: Res<Pick>,
    tr: Res<Tr>,
    mut mp: ResMut<Mp>,
    mut s: ResMut<UiSettings>,
    mut dirty: ResMut<Dirty>,
    mut acts: MessageReader<Activate>,
    btns: Query<&MpBtn>,
    fields: Query<(&MpField, &super::kit::field::TextField)>,
    mut err: Query<&mut Text, With<MpError>>,
    (time, mut goto, mut lobby): (Res<Time<Real>>, ResMut<Goto>, ResMut<super::lobby::Lobby>),
) {
    // opened with a code and a nickname: the lobby opens at once (once)
    if std::mem::take(&mut mp.auto_lobby) {
        match nick_error(&mp.nick) {
            Some(e) => mp.error = Some(e.into()),
            None => {
                let server = if mp.server.is_empty() { crate::game::net::default_server() } else { mp.server.clone() };
                lobby.open(&mp.code, &server, &mp.nick, mp.seat);
            }
        }
    }
    let mut want = None;
    for a in acts.read() {
        if let Some(b) = btns.get(a.0).ok().filter(|b| **b != MpBtn::Paste) {
            want = Some(*b);
        }
    }
    let field = |k: MpField| fields.iter().find(|(f, _)| **f == k).map(|(_, t)| t.value.trim().to_string()).unwrap_or_default();
    if let Some(b) = want {
        let (nick, server, code) = (field(MpField::Nick), field(MpField::Server), field(MpField::Code));
        let server = if server.is_empty() { crate::game::net::default_server() } else { server };
        mp.error = None;
        if let Some(e) = nick_error(&nick) {
            mp.error = Some(e.into());
        } else if b == MpBtn::Join && code.is_empty() {
            mp.error = Some("code-missing".into());
        } else if b == MpBtn::Join {
            // the session says which fight it is: the lobby screen asks the relay and shows it before anybody enters
            s.nick = nick.clone();
            s.server = server.clone();
            dirty.mark(time.elapsed_secs_f64());
            lobby.open(&code, &server, &nick, mp.seat);
        } else if let Some((dir, p, _)) = packs.list.get(pick.pack) {
            let mut args = match b {
                MpBtn::Host => {
                    let mut a = fight_args(dir, p, &pick, &tr.lang, &s);
                    a.push(("host".into(), String::new()));
                    a
                }
                MpBtn::Paste | MpBtn::Join => return,
            };
            // test scripts: the host writes its session code to this file (handed on as given)
            let raw = crate::game::args::raw_args();
            if let Some(f) = raw.iter().position(|a| a == "--session-code-file").and_then(|i| raw.get(i + 1)) {
                args.push(("session-code-file".into(), f.clone()));
            }
            args.push(("nick".into(), nick.clone()));
            args.push(("server".into(), server.clone()));
            s.nick = nick;
            s.server = server;
            s.last_pack = p.id().to_string();
            dirty.mark(time.elapsed_secs_f64());
            info!("XIVSIM_HOME session {args:?}");
            match to_game_args(&args) {
                Ok(a) => goto.0 = Some(Next::Fight(Box::new(a))),
                Err(e) => mp.error = Some(format!("other: {e}")),
            }
        }
    }
    // the error line (language changes apply live)
    let line = match &mp.error {
        Some(t) if t.starts_with("pack-version:") => {
            let [pack, host, yours] = crate::game::net::split_pack_version_token(t).unwrap_or_default();
            let raw = |s: String| xivsim_sim_core::TextArg::Raw(s);
            tr.ta("ui-net-err-pack-version", vec![("pack", raw(pack)), ("host", raw(host)), ("yours", raw(yours))])
        }
        Some(t) => {
            let key = if crate::game::net::KNOWN.contains(&t.as_str()) || t == "code-missing" { t.as_str() } else { "other" };
            tr.ta(&format!("ui-net-err-{key}"), vec![("server", xivsim_sim_core::TextArg::Raw(field(MpField::Server)))])
        }
        None => String::new(),
    };
    for mut t in &mut err {
        if t.0 != line {
            t.0 = line.clone();
        }
    }
}

/// The Paste button: the clipboard's first line replaces the session code (through the field's filter). Natively the
/// system clipboard is read at once; in the browser the Clipboard API answers later, so the code field takes the focus
/// and the field's own editing picks the text up when it arrives (`kit::field::web_paste`).
fn paste_react(mut acts: MessageReader<Activate>, btns: Query<&MpBtn>, mut fields: Query<(Entity, &MpField, &mut kit::field::TextField)>, mut focus: ResMut<Focus>) {
    if !acts.read().any(|a| btns.get(a.0).is_ok_and(|b| *b == MpBtn::Paste)) {
        return;
    }
    let Some((e, _, mut f)) = fields.iter_mut().find(|(_, k, _)| **k == MpField::Code) else { return };
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = &mut focus;
        if let Some(text) = kit::field::clipboard_text() {
            f.value.clear();
            f.push_text(&text);
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        f.value.clear();
        focus.request = Some(e);
        kit::field::web_paste::hook();
        kit::field::web_paste::request();
    }
    let _ = (e, &mut f);
}

fn take_shot(mut sh: ResMut<Shot>, time: Res<Time<Real>>, mut commands: Commands, mut exit: MessageWriter<AppExit>) {
    let now = time.elapsed_secs_f64();
    if now >= 2.5 {
        if let Some(path) = sh.path.take() {
            info!("XIVSIM_SHOT {path}");
            #[cfg(not(target_arch = "wasm32"))]
            {
                use bevy::render::view::screenshot::{save_to_disk, Screenshot};
                commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
            }
            #[cfg(target_arch = "wasm32")]
            let _ = (&mut commands, path);
        }
    }
    if sh.exit_after.is_some_and(|e| now >= e) {
        exit.write(AppExit::Success);
    }
    let _ = cut::CHIP;
}

#[cfg(test)]
mod gate_tests {
    use super::*;

    #[test]
    fn preview_prefers_the_saved_fight_then_a_complete_pack_then_tea() {
        let ids = ["dsr", "tea"];
        assert_eq!(initial_pack("tea", ids.into_iter(), |_| panic!("saved selection should not inspect game files")), 1);
        assert_eq!(initial_pack("", ids.into_iter(), |i| i == 0), 0);
        assert_eq!(initial_pack("removed", ids.into_iter(), |i| i == 0), 0);
        assert_eq!(initial_pack("", ids.into_iter(), |_| true), 1);
        assert_eq!(initial_pack("", ids.into_iter(), |_| false), 1);
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn tank_choice_reaches_the_run_and_is_scoped_to_its_fight() {
        use crate::game::load::{load_native, run_request};
        use xivsim_pack::PARTY_JOBS;
        use xivsim_sim_core::OptionValue;
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/dsr");
        let pack = load_native(dir).unwrap();
        let mut settings = UiSettings::default();
        let pick = Pick { seat: 2, ..Default::default() };
        let select = |s: &UiSettings| to_game_args(&fight_args(dir, &pack, &pick, "fr", s)).unwrap();
        let default_args = select(&settings);
        assert_eq!(default_args.tanks, Some(["WAR".into(), "PLD".into()]));
        assert!(!run_request(&pack, &default_args).unwrap().options.contains_key(PARTY_JOBS));
        let pair = ["PLD".to_owned(), "WAR".to_owned()];
        settings.tank_pairs.insert("dsr".into(), pair.clone());
        let mut args = select(&settings);
        let request = run_request(&pack, &args).unwrap();
        assert_eq!(request.options[PARTY_JOBS], OptionValue::Jobs([19, 21, 33, 40, 41, 42, 31, 25]));
        assert_eq!(request.focus, Some(xivsim_sim_core::Slot::T2));
        args.tanks = Some(["DRK".into(), "DRK".into()]);
        assert!(run_request(&pack, &args).is_err());
        let tea = load_native(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/tea")).unwrap();
        assert_eq!(tea.tank_pairs()[0], ["WAR", "GNB"]);
        let tea_args = to_game_args(&fight_args("tea", &tea, &pick, "fr", &settings)).unwrap();
        assert_eq!(tea_args.tanks, Some(["WAR".into(), "GNB".into()]));
        assert!(run_request(&tea, &tea_args).is_ok());
        let mut jobs = default_args;
        jobs.tanks = Some(pair);
        jobs.jobs = Some(["PLD", "WAR", "WHM", "SCH", "NIN", "RDM", "VPR", "DNC"].map(String::from));
        let request = run_request(&pack, &jobs).unwrap();
        let rows = [19, 21, 24, 28, 30, 35, 41, 38];
        assert_eq!(request.options[PARTY_JOBS], OptionValue::Jobs(rows));
        let mut defs = pack.run_defs("lpdu").unwrap();
        pack.apply_jobs(&mut defs, request.options.get(PARTY_JOBS)).unwrap();
        for s in xivsim_sim_core::Slot::ALL {
            assert_eq!(defs.job_for(s, &Default::default()), Some(rows[s.index()]));
            assert_eq!(defs.role_actions[s.key()].iter().any(|k| k == "starstorm"), s == xivsim_sim_core::Slot::M2);
        }
        jobs.tanks = Some(["WAR".into(), "DRK".into()]);
        assert!(run_request(&pack, &jobs).is_err());
    }

    #[test]
    fn each_gate_case_has_its_own_translated_line() {
        let newer = "error P020 tea:pack.toml:9:1 this pack needs sim version 9.0.0 or later (this sim is 0.1.4) [needs-sim=9.0.0]";
        let (k, a) = gate_line(Some(newer), None, pack_of(newer)).unwrap();
        assert_eq!(k, "ui-home-pack-needs-newer");
        assert!(a.iter().any(|(n, _)| *n == "sim") && a.iter().any(|(n, _)| *n == "version"));
        assert_eq!(pack_of(newer), "tea");
        assert_eq!(gate_line(Some("[needs-sim=]"), None, "x").unwrap().0, "ui-home-pack-needs-newer-any");
        assert_eq!(gate_line(Some("[pack-outdated-below-format=3]"), None, "x").unwrap().0, "ui-home-pack-outdated");
        assert_eq!(gate_line(None, Some("warning P022 x:pack.toml [degraded-below-sim=9.1.0]"), "x").unwrap().0, "ui-home-pack-degraded");
        assert!(gate_line(Some("error P011 x"), Some("warning P014 y"), "x").is_none());
    }
}
