//! Pause menu: Escape in the fight (once the target is cleared) opens it over the fight; Escape / B closes it.
//! Resume, restart, settings (language, interface scale, telegraph colours, debug text), give the seat back to the bot
//! / take the followed seat, back to the home board, quit. Mouse, keyboard and pad through the kit's focus layer.
//!
//! Alone in a fight and as the host of a session it pauses the run (and resumes it when closed, unless the user had
//! paused before); as a guest it pauses nothing. Alt+F4 and the window's close button are Bevy's own close request:
//! the app exits at once, no confirmation is ever shown.

use bevy::prelude::*;
use xivsim_session::HostCtl;
use xivsim_sim_core::Slot;

use super::super::kit::plate::Look;

use crate::game::net::Peer;

use super::super::kit::input::{Disabled, KeyboardOwner};
use super::super::kit::text::{Tr, LANGS};
use super::super::kit::{Activate, Choices, Focus, Hint, Hints, Kit, PickMsg, StepMsg, Style};
use super::super::home::{self, Packs, Pick};
use super::super::settings::{self, Dirty, UiSettings};
use super::super::video::{self, Vid};
use crate::game::overlay::DebugOverlay;
use crate::game::{Outbox, Shown, Static};

/// Focus layer of the menu (above the HUD's layer 0 and the debrief).
const LAYER: u8 = 10;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    Main,
    Settings,
    /// video and graphics (`ui::video`), reached from the settings page
    Video,
    /// the key bindings (`ui::keys::screen`), reached from the settings page
    Keys,
    /// the players of a relay session (who sits where; the host's kick / seat actions)
    Players,
    /// the host's "change fight / phase": the board's selectors, then everybody restarts at the new point
    Change,
}

/// State of the menu, written by the targeting system (Escape) and by the menu's own buttons.
#[derive(Resource, Default)]
pub struct PauseMenu {
    pub open: bool,
    pub page: Page,
    /// this menu paused the run, so it resumes it on close
    paused_by_menu: bool,
    /// real seconds of the last pause request (repeated until the host's state shows it)
    asked_at: f64,
    /// capture aid (`--ui-menu-nopause`): the run keeps going under the menu
    no_pause: bool,
    /// what the screen was last built for: (page, has a seat, may restart, number of pack options, installed fights)
    built: Option<(Page, bool, bool, usize, usize)>,
    /// the player list the players page was built for (with the local link's reconnect attempt and the session flag)
    built_roster: (Vec<Peer>, u32, bool),
}

impl PauseMenu {
    /// Escape / B: one level back, or open the menu.
    pub fn back(&mut self) {
        match (self.open, self.page) {
            (false, _) => {
                self.open = true;
                self.page = Page::Main;
            }
            (true, Page::Keys) => self.page = Page::Settings,
            (true, Page::Settings | Page::Video | Page::Players | Page::Change) => self.page = Page::Main,
            (true, Page::Main) => self.open = false,
        }
    }
}

#[derive(Component)]
pub struct PauseRoot;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum Btn {
    Resume,
    Restart,
    Settings,
    Seat,
    Home,
    Quit,
    /// the HUD layout mode (the same as F9): the menu closes and the frames of the HUD appear
    Layout,
    /// back to the previous page of the menu
    Back,
    /// the video page of the settings
    Video,
    /// the key bindings page of the settings
    Keys,
    /// the players page (relay sessions)
    Players,
    /// the change page (host and solo: another fight / phase / start point inside this session)
    Change,
    /// the change page's action: the whole session moves to the picked fight
    ChangeApply,
    /// host only: exclude this client from the session
    Kick(u32),
    /// host only: give this client the seat (None = stand it up, it spectates)
    Assign(u32, Option<Slot>),
}

#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sel {
    Lang,
    Scale,
    Telegraph,
    Debug,
    /// training: prevented deaths of the seats a person pilots / of the bot seats (R10 / R12), next attempt
    ImmPlayers,
    ImmBots,
    /// the pack's option number i (`PackOptionDef`), next attempt
    Opt(usize),
    /// a video setting (`ui::video`)
    Vid(Vid),
    /// one of the board's fight selectors (fight, mode, phase, mechanic, start point, strat) on the change page
    Pick(home::Sel),
}

#[derive(Component)]
pub struct SelValue(Sel);

/// Text of a pack option's name (the pack's own texts, redrawn when the language changes).
#[derive(Component)]
pub struct OptLabel(usize);

/// What the lobby says the next attempt uses for a session setting (on / off).
fn next_value(sel: Sel, shown: &Shown, st: Option<&Static>) -> bool {
    let Some(r) = &shown.next else { return false };
    match sel {
        Sel::ImmPlayers => r.immortal_players,
        Sel::ImmBots => r.immortal_bots,
        Sel::Opt(i) => {
            let Some(o) = st.and_then(|st| st.defs.options.get(i)) else { return false };
            match r.options.get(&o.id).unwrap_or(&o.default) {
                xivsim_sim_core::OptionValue::Bool(b) => *b,
            }
        }
        _ => false,
    }
}

/// Every choice of a selector (their texts) and the current one; `on` = the lobby's value of an on / off session setting.
fn choices_of(sel: Sel, tr: &Tr, s: &UiSettings, debug: bool, on: bool) -> (Vec<String>, usize) {
    match sel {
        Sel::Lang => (LANGS.iter().map(|l| tr.t(&format!("ui-lang-{l}"))).collect(), LANGS.iter().position(|l| *l == tr.lang).unwrap_or(0)),
        Sel::Scale => (settings::scale_labels(tr),settings::scale_index(s.scale)),
        Sel::Telegraph => ((0..3).map(|i| tr.t(&format!("ui-tg-preset-{i}"))).collect(), s.telegraph_preset as usize),
        Sel::Debug => (vec![tr.t("ui-pause-off"), tr.t("ui-pause-on")], debug as usize),
        Sel::ImmPlayers | Sel::ImmBots | Sel::Opt(_) => (vec![tr.t("ui-set-opt-off"), tr.t("ui-set-opt-on")], on as usize),
        Sel::Vid(v) => video::choices(v, tr, s),
        // the board's selectors: their choices come from the pick and the installed fights (`home::choices_of`)
        Sel::Pick(_) => (Vec::new(), 0),
    }
}

/// The run request of the fight the change page picked, for the session that is running: everything the board's
/// selectors decide, with the lobby's training settings and a seed the host draws.
fn change_request(pick: &Pick, packs: &Packs, opts: &crate::game::Opts, shown: &Shown, lang: &str, s: &UiSettings) -> Option<crate::game::ChangeAsk> {
    let (dir, p, _) = packs.list.get(pick.pack)?;
    let list = home::fight_args(dir, p, pick, lang, s);
    let n = home::to_game_args(&list).map_err(|e| warn!("XIVSIM_CHANGE cannot read the picked fight: {e}")).ok()?;
    let mut args = opts.0.with_fight(&n);
    args.seat = shown.seat;
    let mut req = crate::game::load::run_request(p, &args).map_err(|e| warn!("XIVSIM_CHANGE cannot build the picked fight: {e}")).ok()?;
    // the host draws the seed; the training settings of the session carry on (the lobby's, not the board's)
    req.seed = None;
    req.focus = shown.seat;
    if let Some(next) = &shown.next {
        req.immortal_players = next.immortal_players;
        req.immortal_bots = next.immortal_bots;
        if next.pack == req.pack {
            req.options = next.options.clone();
        }
    }
    Some(crate::game::ChangeAsk { args, pack: p.clone(), req })
}

#[allow(clippy::too_many_arguments)]
pub fn update(
    shown: Res<Shown>,
    st: Option<Res<Static>>,
    mut menu: ResMut<PauseMenu>,
    mut kit: Kit,
    roots: Query<Entity, With<PauseRoot>>,
    btns: Query<&Btn>,
    mut sels: Query<(&Sel, &mut Choices)>,
    (mut vals, mut labels): (Query<(&SelValue, &mut Text)>, Query<(&OptLabel, &mut Text), Without<SelValue>>),
    (mut acts, mut steps, mut picks): (MessageReader<Activate>, MessageReader<StepMsg>, MessageReader<PickMsg>),
    mut outbox: ResMut<Outbox>,
    mut focus: ResMut<Focus>,
    mut hints: ResMut<Hints>,
    (mut s, mut dirty, mut debug, real): (ResMut<UiSettings>, ResMut<Dirty>, ResMut<DebugOverlay>, Res<Time<Real>>),
    (mut exit, mut goto, mut layout): (MessageWriter<AppExit>, ResMut<crate::shell::Goto>, MessageWriter<super::hudlayout::LayoutToggle>),
    (mut owner, choices, mut pick, mut packs, opts): (ResMut<KeyboardOwner>, Res<super::choices::ChoiceUi>, ResMut<Pick>, ResMut<Packs>, Res<crate::game::Opts>),
) {
    let _cost = super::super::kit::Cost::start();
    let now = real.elapsed_secs_f64();
    // while open the interface owns the keyboard: arrows and Enter drive the menu, Escape / B always go back (the
    // choices window is such a screen too)
    let owns = menu.open || choices.is_open();
    if owner.menu_screen != owns {
        owner.menu_screen = owns;
    }
    // the host moves time (a solo fight is its own host); a guest's menu pauses nothing
    let may_pause = (shown.net.is_none() || shown.is_host) && !menu.no_pause;
    let paused = shown.time.as_ref().is_some_and(|t| t.paused);

    // an arrow / Left / Right steps by one; a pick in the list jumps to its choice
    let mut moves: Vec<(Sel, i32)> = steps.read().filter_map(|m| sels.get(m.entity).ok().map(|(s, _)| (*s, m.dir))).collect();
    moves.extend(picks.read().filter_map(|m| sels.get(m.entity).ok().map(|(s, c)| (*s, m.index as i32 - c.current as i32))));
    moves.retain(|(_, d)| *d != 0);
    for a in acts.read() {
        let Ok(b) = btns.get(a.0) else { continue };
        match b {
            Btn::Resume => menu.open = false,
            Btn::Restart => {
                if may_pause {
                    super::choices::retry(&mut outbox, st.as_deref(), &shown);
                    menu.open = false;
                }
            }
            Btn::Settings => menu.page = Page::Settings,
            Btn::Back => menu.back(),
            Btn::Video => menu.page = Page::Video,
            Btn::Keys => menu.page = Page::Keys,
            Btn::Players => menu.page = Page::Players,
            Btn::Change if may_pause => {
                // the selectors start on the fight that is running; the installed fights are listed on first use
                home::ensure_packs(&mut packs);
                if let (Some(st), Some(_)) = (st.as_deref(), packs.list.first()) {
                    home::point_at(&mut pick, &packs, st.pack.id(), &st.req.mode, opts.0.at.as_ref(), &st.req.strat, shown.seat);
                }
                menu.page = Page::Change;
            }
            Btn::ChangeApply if may_pause => {
                if let Some(ask) = change_request(&pick, &packs, &opts, &shown, &kit.tr.lang, &s) {
                    info!("XIVSIM_INPUT change fight -> pack {} mode {:?} strat {}", ask.req.pack, ask.req.mode, ask.req.strat);
                    outbox.change = Some(ask);
                    menu.open = false;
                }
            }
            Btn::Change | Btn::ChangeApply => {}
            // only the host's menu has these buttons; the relay refuses anyone else anyway
            Btn::Kick(id) if shown.is_host => {
                info!("XIVSIM_INPUT kick client {id}");
                outbox.ctl.push(HostCtl::Kick { client: *id });
            }
            Btn::Assign(id, slot) if shown.is_host => {
                info!("XIVSIM_INPUT assign client {id} -> {slot:?}");
                outbox.ctl.push(HostCtl::AssignSeat { client: *id, slot: *slot });
            }
            Btn::Kick(_) | Btn::Assign(..) => {}
            Btn::Seat => {
                outbox.toggle_seat = true;
                menu.open = false;
            }
            Btn::Layout => {
                layout.write(super::hudlayout::LayoutToggle);
                menu.open = false;
            }
            Btn::Home => goto.0 = Some(crate::shell::Next::Home(None)),
            Btn::Quit => {
                exit.write(AppExit::Success);
            }
        }
    }
    let wrap = |v: usize, d: i32, n: usize| (v as i32 + d).rem_euclid(n as i32) as usize;
    for (sel, d) in moves {
        match sel {
            Sel::Lang => {
                let i = LANGS.iter().position(|l| *l == kit.tr.lang).unwrap_or(0);
                let l = LANGS[wrap(i, d, LANGS.len())].to_string();
                s.lang = l;
            }
            Sel::Scale => s.scale = settings::step_scale(s.scale, d),
            Sel::Telegraph => s.telegraph_preset = wrap(s.telegraph_preset as usize, d, 3) as u8,
            Sel::Debug => debug.0 = !debug.0,
            Sel::Pick(_) if !may_pause => continue,
            Sel::Pick(h) => {
                home::step(h, d, &mut pick, &packs);
                continue;
            }
            Sel::Vid(v) => {
                let (items, cur) = video::choices(v, &kit.tr, &s);
                video::pick(v, wrap(cur, d, items.len()), &mut s);
            }
            // session settings of the NEXT attempt: the host (or the solo player) sends them, a guest only reads
            Sel::ImmPlayers | Sel::ImmBots | Sel::Opt(_) if !may_pause => {
                info!("XIVSIM_INPUT setting {sel:?} refused (guest: read-only)");
                continue;
            }
            Sel::ImmPlayers => {
                let on = !next_value(sel, &shown, st.as_deref());
                info!("XIVSIM_INPUT setting {sel:?} -> {on}");
                outbox.ctl.push(HostCtl::SetImmortalPlayers(on));
                s.immortal_players = on;
            }
            Sel::ImmBots => {
                let on = !next_value(sel, &shown, st.as_deref());
                info!("XIVSIM_INPUT setting {sel:?} -> {on}");
                outbox.ctl.push(HostCtl::SetImmortalBots(on));
                s.immortal_bots = on;
            }
            Sel::Opt(i) => {
                let Some(o) = st.as_ref().and_then(|st| st.defs.options.get(i)) else { continue };
                let on = !next_value(sel, &shown, st.as_deref());
                info!("XIVSIM_INPUT setting {sel:?} ({}) -> {on}", o.id);
                outbox.ctl.push(HostCtl::SetOption { key: o.id.clone(), value: xivsim_sim_core::OptionValue::Bool(on) });
                s.pack_options.insert(format!("{}/{}", st.as_ref().map(|st| st.pack.id()).unwrap_or_default(), o.id), on);
            }
        }
        dirty.mark(now);
    }

    // time: paused while open (the request is repeated if something resumed the run), resumed on close when the menu
    // was what paused it
    if menu.open && may_pause && !paused && shown.time.is_some() && now - menu.asked_at > 0.4 {
        outbox.ctl.push(HostCtl::Pause);
        menu.asked_at = now;
        menu.paused_by_menu = true;
    }
    if !menu.open && menu.paused_by_menu {
        menu.paused_by_menu = false;
        if may_pause && paused {
            outbox.ctl.push(HostCtl::Resume);
        }
    }

    // the screen
    let n_opts = st.as_ref().map(|st| st.defs.options.len()).unwrap_or(0);
    if menu.open && menu.page == Page::Change {
        home::ensure_packs(&mut packs);
    }
    let want = menu.open.then_some((menu.page, shown.seat.is_some(), may_pause, n_opts, packs.list.len()));
    if menu.built != want {
        info!("XIVSIM_INPUT menu {:?} host_paused={paused}", want.map(|w| w.0));
    }
    let players_key = (shown.roster.clone(), shown.net.as_ref().map_or(0, |n| n.reconnecting), shown.is_host);
    let roster_changed = menu.open && menu.page == Page::Players && menu.built_roster != players_key;
    if menu.built != want || roster_changed {
        for r in &roots {
            kit.commands.entity(r).despawn();
        }
        menu.built = want;
        menu.built_roster = players_key.clone();
        if let Some((page, has_seat, may, n, fights)) = want {
            let roles: Vec<String> = Slot::ALL.iter().map(|s| st.as_ref().map(|st| super::role_short(st, &kit.tr.lang, *s)).unwrap_or_else(|| s.key().to_string())).collect();
            let ctx = PlayersCtx { peers: players_key.0, host: players_key.2, reconnecting: players_key.1, in_session: shown.net.is_some(), roles };
            build(&mut kit, &mut focus, page, has_seat, may, n, fights, &ctx);
        }
    }
    let wanted_hints = match (menu.open, menu.page) {
        (false, _) if choices.is_open() => vec![Hint::Navigate, Hint::Confirm, Hint::Back],
        (false, _) => super::hints_for(&shown),
        (true, Page::Main | Page::Players) => vec![Hint::Navigate, Hint::Confirm, Hint::Back],
        (true, Page::Settings | Page::Video | Page::Change) => vec![Hint::Navigate, Hint::Step, Hint::Confirm, Hint::Back],
        (true, Page::Keys) => vec![Hint::Navigate, Hint::Confirm, Hint::Back],
    };
    if hints.0 != wanted_hints {
        hints.0 = wanted_hints;
    }
    // selector values (the language applies live)
    if menu.open {
        let choose = |sel: Sel| match sel {
            Sel::Pick(h) => home::choices_of(h, &pick, &packs, &kit.tr, &s),
            _ => choices_of(sel, &kit.tr, &s, debug.0, next_value(sel, &shown, st.as_deref())),
        };
        for (sv, mut t) in &mut vals {
            let (items, cur) = choose(sv.0);
            let v = items.get(cur).cloned().unwrap_or_default();
            if t.0 != v {
                t.0 = v;
            }
        }
        for (sel, mut c) in &mut sels {
            let (items, cur) = choose(*sel);
            Choices::set(&mut c, items, cur);
        }
        if let Some(st) = &st {
            for (l, mut t) in &mut labels {
                let v = st.defs.options.get(l.0).map(|o| super::pack_text(st, &kit.tr.lang, &o.label)).unwrap_or_default();
                if t.0 != v {
                    t.0 = v;
                }
            }
        }
    }
}

fn button(kit: &mut Kit, parent: Entity, key: &str, b: Btn, primary: bool, enabled: bool) -> Entity {
    let e = kit.button_ex(parent, Some(key), None, primary, LAYER);
    kit.commands.entity(e).insert((b, Node { padding: UiRect::axes(px(kit.theme.pad), px(kit.theme.gap)), width: percent(100), justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() }));
    if !enabled {
        kit.commands.entity(e).insert(Disabled);
    }
    e
}

/// One selector row of the settings page: a label (interface key, or the pack option's own text) and an on / off value;
/// `enabled` false = read-only (a guest).
fn sel_row(kit: &mut Kit, body: Entity, label: Option<&str>, opt: Option<usize>, sel: Sel, enabled: bool) -> Entity {
    let th = kit.theme.clone();
    let r = kit.node(body, Node { column_gap: px(th.gap), align_items: AlignItems::Center, justify_content: JustifyContent::SpaceBetween, ..default() });
    match (label, opt) {
        (Some(k), _) => {
            kit.label(r, k, true, Style::Label, th.ink_2);
        }
        (None, Some(i)) => {
            let l = kit.text(r, "", Style::Label, th.ink_2);
            kit.commands.entity(l).insert(OptLabel(i));
        }
        _ => {}
    }
    let (s, v) = kit.selector(r, "", LAYER, SEL_WIDTH);
    kit.commands.entity(s).insert(sel);
    kit.commands.entity(v).insert(SelValue(sel));
    if !enabled {
        kit.commands.entity(s).insert(Disabled);
    }
    s
}

/// The change page's body: it scrolls when the window is too small for it (`scroll`).
#[derive(Component)]
pub struct ChangeBody;

/// The wheel scrolls the change page's body (the board does the same with its page).
pub fn scroll(mut wheel: MessageReader<bevy::input::mouse::MouseWheel>, mut body: Query<(&mut ScrollPosition, &ComputedNode), With<ChangeBody>>, drop: Res<super::super::kit::DropState>) {
    use bevy::input::mouse::MouseScrollUnit;
    let dy: f32 = wheel.read().map(|w| if w.unit == MouseScrollUnit::Line { w.y * 40.0 } else { w.y }).sum();
    if dy == 0.0 || drop.open {
        return;
    }
    for (mut sp, n) in &mut body {
        let max = ((n.content_size().y - n.size().y) * n.inverse_scale_factor()).max(0.0);
        sp.y = (sp.y - dy).clamp(0.0, max);
    }
}

/// Smallest width of the menu's selectors.
const SEL_WIDTH: f32 = 170.0;

/// What the players page draws (copied out of the session so the page is rebuilt only when it changes).
struct PlayersCtx {
    peers: Vec<Peer>,
    /// the local client is the host: it gets the kick / seat buttons
    host: bool,
    /// the local link's reconnect attempt (0 = up)
    reconnecting: u32,
    in_session: bool,
    /// role tag of each seat, Slot order
    roles: Vec<String>,
}

/// The players page: one line per person (role or spectator, nickname, state) and, for the host, the actions.
fn players_page(kit: &mut Kit, body: Entity, ctx: &PlayersCtx, first: &mut Option<Entity>) {
    let th = kit.theme.clone();
    if ctx.peers.is_empty() {
        kit.label(body, "ui-players-none", false, Style::Small, th.ink_3);
    }
    let free = crate::game::net::free_seat(&ctx.peers);
    for p in &ctx.peers {
        let row = kit.node(body, Node { column_gap: px(th.gap), align_items: AlignItems::Center, min_width: px(PLAYERS_WIDTH), ..default() });
        match p.seat {
            Some(s) => {
                kit.chip(row, &ctx.roles[s.index()], super::super::kit::plate::role_look(s));
            }
            None => {
                let t = kit.tr.t("ui-players-spectator");
                kit.chip(row, &t, Look::Chip);
            }
        }
        // the nickname is another person's text: drawn as is (already cut and cleaned), never as a message
        let nick = kit.text(row, p.nick.clone(), Style::Body, if p.me { th.accent_text } else { th.ink });
        kit.commands.entity(nick).insert(Node { flex_grow: 1.0, flex_basis: px(0), min_width: px(0), overflow: Overflow::clip(), ..default() });
        if p.host {
            kit.label(row, "ui-players-host", false, Style::Small, th.ink_3);
        }
        if p.me {
            kit.label(row, "ui-players-you", false, Style::Small, th.ink_3);
        }
        // state: everyone listed is connected (a client that left is not in the lobby); the local link may be coming back
        let state = kit.node(row, Node { width: px(STATE_WIDTH), justify_content: JustifyContent::FlexEnd, ..default() });
        if p.me && ctx.reconnecting > 0 {
            let t = kit.tr.ta("ui-players-reconnecting", vec![("n", xivsim_sim_core::TextArg::Raw(ctx.reconnecting.to_string()))]);
            kit.text(state, t, Style::Small, th.fail);
        } else {
            kit.label(state, "ui-players-connected", false, Style::Small, th.ok);
        }
        // the host's actions (a column of its own so the lines stay aligned)
        if ctx.host {
            let acts = kit.node(row, Node { width: px(ACTIONS_WIDTH), column_gap: px(th.gap), justify_content: JustifyContent::FlexEnd, ..default() });
            if !p.me && !p.host {
                match (p.seat, free) {
                    (Some(_), _) => {
                        let b = button_small(kit, acts, "ui-players-free", Btn::Assign(p.id, None));
                        first.get_or_insert(b);
                    }
                    (None, Some(s)) => {
                        let b = button_small(kit, acts, "ui-players-seat", Btn::Assign(p.id, Some(s)));
                        first.get_or_insert(b);
                    }
                    (None, None) => {}
                }
                let b = button_small(kit, acts, "ui-players-kick", Btn::Kick(p.id));
                first.get_or_insert(b);
            }
        }
    }
    if !ctx.host && ctx.in_session {
        kit.label(body, "ui-players-host-decides", true, Style::Small, th.ink_3);
    }
}

/// A button of a player line: the pause menu's button without the full-width stretch.
fn button_small(kit: &mut Kit, parent: Entity, key: &str, b: Btn) -> Entity {
    let e = kit.button_ex(parent, Some(key), None, false, LAYER);
    kit.commands.entity(e).insert(b);
    e
}

/// Smallest width of a player line.
const PLAYERS_WIDTH: f32 = 640.0;
/// Width of the state column and of the host's action column of the players page.
const STATE_WIDTH: f32 = 110.0;
const ACTIONS_WIDTH: f32 = 270.0;

#[allow(clippy::too_many_arguments)]
fn build(kit: &mut Kit, focus: &mut Focus, page: Page, has_seat: bool, may_pause: bool, n_opts: usize, fights: usize, players: &PlayersCtx) {
    let th = kit.theme.clone();
    let (root, body) = match page {
        Page::Players => kit.modal_ex(super::super::kit::widgets::Title::Key("ui-players-title"), LAYER, Node { min_width: px(PLAYERS_WIDTH + 40.0), max_width: px(760), ..default() }),
        // never wider than the window, and its body scrolls when the window is short
        Page::Change => kit.modal_ex(super::super::kit::widgets::Title::Key("ui-pause-change"), LAYER, Node { min_width: px(300), max_width: percent(94), max_height: percent(92), ..default() }),
        Page::Keys => kit.modal_ex(super::super::kit::widgets::Title::Key("ui-keys-title"), LAYER, super::super::keys::screen::panel_node()),
        _ => kit.modal(
            match page {
                Page::Main => "ui-pause-title",
                Page::Settings => "ui-pause-settings",
                Page::Video => "ui-set-video",
                Page::Players | Page::Change | Page::Keys => unreachable!(),
            },
            LAYER,
        ),
    };
    kit.commands.entity(root).insert(PauseRoot);
    let mut body_node = Node { flex_direction: FlexDirection::Column, padding: UiRect::all(px(th.pad)), row_gap: px(th.gap), ..default() };
    if page == Page::Keys {
        body_node = super::super::keys::screen::body_node(&th);
    }
    if page == Page::Change {
        body_node.overflow = Overflow::scroll_y();
        body_node.min_height = px(0);
        kit.commands.entity(body).insert((ChangeBody, ScrollPosition::default()));
    }
    kit.commands.entity(body).insert(body_node);
    let mut first = None;
    match page {
        Page::Change => {
            if fights == 0 {
                kit.label(body, "ui-change-loading-packs", false, Style::Small, th.ink_3);
            } else {
                for (key, h) in [
                    ("ui-home-fight", home::Sel::Fight),
                    ("ui-home-chain", home::Sel::Chain),
                    ("ui-home-phase", home::Sel::Phase),
                    ("ui-home-mech", home::Sel::Mech),
                    ("ui-home-start", home::Sel::Start),
                    ("ui-home-strat", home::Sel::Strat),
                ] {
                    let s = sel_row(kit, body, Some(key), None, Sel::Pick(h), may_pause);
                    first.get_or_insert(s);
                }
                let note = kit.tr.t("ui-change-note");
                kit.commands.spawn((super::super::kit::text::para(note, Style::Small, th.ink_3), Node { max_width: px(520), ..default() }, ChildOf(body)));
                let go = button(kit, body, "ui-change-apply", Btn::ChangeApply, true, may_pause);
                first.get_or_insert(go);
            }
            let back = button(kit, body, "ui-pause-back", Btn::Back, false, true);
            first.get_or_insert(back);
        }
        Page::Main => {
            first = Some(button(kit, body, "ui-pause-resume", Btn::Resume, true, true));
            button(kit, body, "ui-pause-restart", Btn::Restart, false, may_pause);
            // the host's (and the solo player's) way to another fight / phase / start point without leaving the session
            button(kit, body, "ui-pause-change", Btn::Change, false, may_pause);
            if !may_pause {
                kit.label(body, "ui-change-host-only", false, Style::Small, th.ink_3);
            }
            button(kit, body, "ui-pause-settings", Btn::Settings, false, true);
            button(kit, body, "ui-set-video", Btn::Video, false, true);
            if players.in_session {
                button(kit, body, "ui-pause-players", Btn::Players, false, true);
            }
            button(kit, body, if has_seat { "ui-pause-seat-bot" } else { "ui-pause-seat-take" }, Btn::Seat, false, true);
            button(kit, body, "ui-pause-layout", Btn::Layout, false, true);
            button(kit, body, "ui-pause-home", Btn::Home, false, true);
            button(kit, body, "ui-pause-quit", Btn::Quit, false, true);
        }
        Page::Settings => {
            let mut rows: Vec<(&str, Sel)> = vec![("ui-set-lang", Sel::Lang), ("ui-set-scale", Sel::Scale), ("ui-set-telegraph", Sel::Telegraph), ("ui-pause-debug", Sel::Debug)];
            rows.extend(Vid::interface().into_iter().map(|v| (v.label(), Sel::Vid(v))));
            for (key, sel) in rows {
                let r = kit.node(body, Node { column_gap: px(th.gap), align_items: AlignItems::Center, justify_content: JustifyContent::SpaceBetween, ..default() });
                kit.label(r, key, true, Style::Label, th.ink_2);
                let (s, v) = kit.selector(r, "", LAYER, SEL_WIDTH);
                kit.commands.entity(s).insert(sel);
                kit.commands.entity(v).insert(SelValue(sel));
                first.get_or_insert(s);
            }
            // the next attempt's training settings and the pack's options: the host's to change, read-only for a guest
            sel_row(kit, body, Some("ui-set-immortal-players"), None, Sel::ImmPlayers, may_pause);
            sel_row(kit, body, Some("ui-set-immortal-bots"), None, Sel::ImmBots, may_pause);
            for i in 0..n_opts {
                sel_row(kit, body, None, Some(i), Sel::Opt(i), may_pause);
            }
            kit.label(body, if may_pause { "ui-set-next" } else { "ui-set-host-decides" }, true, Style::Small, th.ink_3);
            button(kit, body, "ui-set-keys-open", Btn::Keys, false, true);
            button(kit, body, "ui-pause-back", Btn::Back, false, true);
        }
        Page::Keys => {
            first = Some(super::super::keys::screen::fill(kit, body));
            button(kit, body, "ui-pause-back", Btn::Back, false, true);
        }
        Page::Players => {
            players_page(kit, body, players, &mut first);
            let back = button(kit, body, "ui-pause-back", Btn::Back, false, true);
            first.get_or_insert(back);
        }
        Page::Video => {
            for v in Vid::graphics() {
                let r = kit.node(body, Node { column_gap: px(th.gap), align_items: AlignItems::Center, justify_content: JustifyContent::SpaceBetween, ..default() });
                kit.label(r, v.label(), true, Style::Label, th.ink_2);
                let (s, val) = kit.selector(r, "", LAYER, SEL_WIDTH);
                kit.commands.entity(s).insert(Sel::Vid(v));
                kit.commands.entity(val).insert(SelValue(Sel::Vid(v)));
                first.get_or_insert(s);
            }
            button(kit, body, "ui-pause-back", Btn::Back, false, true);
        }
    }
    focus.request = first;
}

/// The language setting (changed on the menu's settings page) applies live to the interface texts.
pub fn sync_lang(s: Res<UiSettings>, mut tr: ResMut<Tr>) {
    if !s.lang.is_empty() && tr.lang != s.lang && LANGS.contains(&s.lang.as_str()) {
        tr.lang = s.lang.clone();
    }
}

/// Capture aid: `--ui-menu-at <phase s>` opens the menu once the run reaches that phase time (`--ui-menu-settings-at`
/// on the settings page, `--ui-menu-video-at` on the graphical settings page).
pub fn aid(shown: Res<Shown>, mut menu: ResMut<PauseMenu>, mut done: Local<bool>) {
    if *done {
        return;
    }
    let raw = crate::game::args::raw_args();
    let get = |k: &str| raw.iter().position(|a| a == k).and_then(|i| raw.get(i + 1)).and_then(|v| v.parse::<f64>().ok());
    let (main, settings, players, video, keys) = (get("--ui-menu-at"), get("--ui-menu-settings-at"), get("--ui-menu-players-at"), get("--ui-menu-video-at"), get("--ui-menu-keys-at"));
    let Some(at) = main.or(settings).or(players).or(video).or(keys) else {
        *done = true;
        return;
    };
    if shown.view.as_ref().is_some_and(|v| v.phase_tick as f64 / 60.0 >= at) {
        *done = true;
        menu.no_pause = raw.iter().any(|a| a == "--ui-menu-nopause");
        menu.open = true;
        menu.page = if keys.is_some() && main.is_none() && settings.is_none() && players.is_none() && video.is_none() {
            Page::Keys
        } else if video.is_some() && main.is_none() && settings.is_none() && players.is_none() {
            Page::Video
        } else if settings.is_some() {
            Page::Settings
        } else if players.is_some() {
            Page::Players
        } else {
            Page::Main
        };
    }
}
