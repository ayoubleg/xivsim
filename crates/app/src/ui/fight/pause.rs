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
use super::super::kit::slider::Checkbox;
use super::super::kit::{Activate, CheckMsg, Choices, Focus, Hint, Hints, Kit, PickMsg, StepMsg, Style};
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
    /// audio: sound effects and music, switches and volumes (`ui::audiomenu`), next to the video page
    Audio,
    /// the game files the fights read: game folder, benchmark folder, switch (`ui::gamefiles`, native only)
    Files,
    /// the key bindings (`ui::keys::screen`), reached from the settings page
    Keys,
    /// the local party display settings, reached from the settings page
    Party,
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
    /// Keep the fight paused while the plugin settings window owns input.
    pub(crate) plugins: bool,
    /// this menu paused the run, so it resumes it on close
    paused_by_menu: bool,
    /// real seconds of the last pause request (repeated until the host's state shows it)
    asked_at: f64,
    /// capture aid (`--ui-menu-nopause`): the run keeps going under the menu
    no_pause: bool,
    /// what the screen was last built for: (page, has a seat, may restart, number of pack options, installed fights)
    built: Option<(Page, bool, bool, usize, usize)>,
    /// the player list the players page was built for (with the local link's reconnect attempt and the session flag)
    built_roster: (Vec<Peer>, u32, bool, bool, Option<u32>, bool, bool),
    /// the nickname editor of the multiplayer page is open for this client id, and the last try was refused
    rename: Option<u32>,
    rename_bad: bool,
    /// the copy button that was just used (link = true) and when its "Copied" ends (real seconds)
    copied: Option<(bool, f64)>,
}

impl PauseMenu {
    /// Escape / B: one level back, or open the menu.
    pub fn back(&mut self) {
        if self.plugins {
            self.plugins = false;
            return;
        }
        match (self.open, self.page) {
            (false, _) => {
                self.open = true;
                self.page = Page::Main;
            }
            (true, Page::Keys | Page::Party) => self.page = Page::Settings,
            (true, Page::Players) if self.rename.is_some() => self.rename = None,
            (true, Page::Settings | Page::Video | Page::Audio | Page::Files | Page::Players | Page::Change) => self.page = Page::Main,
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
    Plugins,
    Seat,
    Home,
    Quit,
    /// the HUD layout mode (the same as F9): the menu closes and the frames of the HUD appear
    Layout,
    /// back to the previous page of the menu
    Back,
    /// the video page of the settings
    Video,
    /// the audio page
    Audio,
    /// the game files settings
    Files,
    /// the key bindings page of the settings
    Keys,
    /// the party display page of the settings
    Party,
    /// the players page (relay sessions)
    Players,
    /// the change page (host and solo: another fight / phase / start point inside this session)
    Change,
    /// the change page's action: the whole session moves to the picked fight
    ChangeApply,
    /// host only: exclude this client from the session
    Kick(u32),
    /// host or admin: exclude this client and keep it from joining this session again
    Ban(u32),
    /// host or admin: move this client to the next role it can take (then spectator)
    Role(u32),
    /// open the nickname editor for this client (the own nickname for anybody, another one for the host or an admin)
    Rename(u32),
    RenameApply,
    RenameCancel,
    /// host only: give (true) or take (false) the admin rights
    Admin(u32, bool),
    /// the session code / the invitation link to the clipboard
    CopyCode,
    CopyLink,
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

impl Sel {
    /// The on / off settings: check boxes, not selectors (the check boxes carry their `Sel`).
    fn is_toggle(self) -> bool {
        match self {
            Sel::Debug | Sel::ImmPlayers | Sel::ImmBots | Sel::Opt(_) => true,
            Sel::Vid(v) => video::is_toggle(v),
            _ => false,
        }
    }
}

/// The control at the right of a settings row: a check box for an on / off setting, else a selector (which also gets its
/// value text). Returns the control, with `sel` on it.
fn sel_control(kit: &mut Kit, row: Entity, sel: Sel) -> Entity {
    let tip = match sel {
        Sel::Vid(v) => v.help().map(|k| (super::super::kit::widgets::Tooltip(kit.tr.t(k)), super::super::kit::widgets::TipKey(k.to_string()))),
        _ => None,
    };
    if sel.is_toggle() {
        let b = kit.toggle_cell(row, false, LAYER, SEL_WIDTH);
        kit.commands.entity(b).insert(sel);
        if let Some(t) = tip {
            kit.commands.entity(b).insert(t);
        }
        return b;
    }
    let (s, v) = kit.setting_selector(row, LAYER, SEL_WIDTH);
    kit.commands.entity(s).insert(sel);
    if matches!(sel, Sel::Vid(Vid::Theme)) {
        kit.commands.entity(s).insert(super::super::kit::dropdown::CloseOnChoiceCountChange);
    }
    kit.commands.entity(v).insert(SelValue(sel));
    if let Some(t) = tip {
        kit.commands.entity(s).insert(t);
    }
    s
}

/// The state an on / off setting shows: the debug text's, the lobby's for the next attempt's session settings, the
/// settings file's for the video ones.
fn toggle_value(sel: Sel, s: &UiSettings, debug: bool, next: bool) -> Option<bool> {
    match sel {
        Sel::Debug => Some(debug),
        Sel::ImmPlayers | Sel::ImmBots | Sel::Opt(_) => Some(next),
        Sel::Vid(v) => video::toggled(v, s),
        _ => None,
    }
}

/// What the lobby says the next attempt uses for a session setting (on / off).
fn next_value(sel: Sel, shown: &Shown, st: Option<&Static>) -> bool {
    let Some(r) = &shown.next else { return false };
    match sel {
        Sel::ImmPlayers => r.immortal_players,
        Sel::ImmBots => r.immortal_bots,
        Sel::Opt(i) => {
            let Some(o) = st.and_then(|st| st.defs.options.get(i)) else { return false };
            matches!(r.options.get(&o.id).unwrap_or(&o.default), xivsim_sim_core::OptionValue::Bool(true))
        }
        _ => false,
    }
}

/// Every choice of a selector (their texts) and the current one; `on` = the lobby's value of an on / off session setting.
fn choices_of(sel: Sel, tr: &Tr, s: &UiSettings, debug: bool, on: bool) -> (Vec<String>, usize) {
    match sel {
        Sel::Lang => (LANGS.iter().map(|l| tr.t(&format!("ui-lang-{l}"))).collect(), LANGS.iter().position(|l| *l == tr.lang).unwrap_or(0)),
        Sel::Scale => (settings::scale_labels(tr),settings::scale_index(s.scale)),
        Sel::Telegraph => ((0..settings::TELEGRAPH_PRESETS).map(|i| tr.t(&format!("ui-tg-preset-{i}"))).collect(), s.telegraph_preset as usize),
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
    (mut vals, mut labels, mut checks, mut boxes): (Query<(&SelValue, &mut Text)>, Query<(&OptLabel, &mut Text), Without<SelValue>>, MessageReader<CheckMsg>, Query<(&Sel, &mut Checkbox)>),
    (mut acts, mut steps, mut picks): (MessageReader<Activate>, MessageReader<StepMsg>, MessageReader<PickMsg>),
    mut outbox: ResMut<Outbox>,
    mut focus: ResMut<Focus>,
    mut hints: ResMut<Hints>,
    (mut s, mut dirty, mut debug, real): (ResMut<UiSettings>, ResMut<Dirty>, ResMut<DebugOverlay>, Res<Time<Real>>),
    (mut exit, mut goto, mut layout): (MessageWriter<AppExit>, ResMut<crate::shell::Goto>, MessageWriter<super::hudlayout::LayoutToggle>),
    (mut owner, choices, mut pick, mut packs, opts): (ResMut<KeyboardOwner>, Res<super::choices::ChoiceUi>, ResMut<Pick>, ResMut<Packs>, Res<crate::game::Opts>),
    (rename_field, rig, video_tab, mut last_theme_available): (
        Query<&super::super::kit::field::TextField, With<RenameField>>,
        Res<crate::game::control::Rig>,
        Res<video::sections::Current>,
        Local<bool>,
    ),
) {
    let _cost = super::super::kit::Cost::start();
    let now = real.elapsed_secs_f64();
    // while open the interface owns the keyboard: arrows and Enter drive the menu, Escape / B always go back (the
    // choices window is such a screen too)
    if !menu.open {
        menu.plugins = false;
    }
    let owns = menu.open || choices.is_open();
    if owner.menu_screen != owns {
        owner.menu_screen = owns;
    }
    // the host moves time (a solo fight is its own host); a guest's menu pauses nothing
    let may_pause = (shown.net.is_none() || shown.moves_time()) && !menu.no_pause;
    let paused = shown.time.as_ref().is_some_and(|t| t.paused);

    // an arrow / Left / Right steps by one; a pick in the list jumps to its choice
    let mut moves: Vec<(Sel, i32)> = steps.read().filter_map(|m| sels.get(m.entity).ok().map(|(s, _)| (*s, m.dir))).collect();
    moves.extend(picks.read().filter_map(|m| sels.get(m.entity).ok().map(|(s, c)| (*s, m.index as i32 - c.current as i32))));
    // a check box flipped by the player: the setting flips with it
    moves.extend(checks.read().filter_map(|m| boxes.get(m.entity).ok().map(|(s, _)| (*s, 1))));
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
            Btn::Plugins => menu.plugins = true,
            Btn::Back => menu.back(),
            Btn::Video => menu.page = Page::Video,
            Btn::Audio => menu.page = Page::Audio,
            #[cfg(not(target_arch = "wasm32"))]
            Btn::Files => menu.page = Page::Files,
            #[cfg(target_arch = "wasm32")]
            Btn::Files => crate::game::webio::open_game_files(),
            Btn::Keys => menu.page = Page::Keys,
            Btn::Party => menu.page = Page::Party,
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
            // the buttons only exist where the right exists; the host checks it again on every command
            Btn::Kick(id) if shown.moves_time() => {
                info!("XIVSIM_INPUT kick client {id}");
                outbox.ctl.push(HostCtl::Kick { client: *id });
            }
            Btn::Ban(id) if shown.moves_time() => {
                info!("XIVSIM_INPUT ban client {id}");
                outbox.ctl.push(HostCtl::Ban { client: *id });
            }
            Btn::Role(id) if shown.moves_time() => {
                if let Some(slot) = crate::game::net::next_seat(&shown.roster, *id) {
                    info!("XIVSIM_INPUT role of client {id} -> {slot:?}");
                    outbox.ctl.push(HostCtl::AssignSeat { client: *id, slot });
                }
            }
            Btn::Admin(id, on) if shown.is_host => {
                info!("XIVSIM_INPUT admin rights of client {id} -> {on}");
                outbox.ctl.push(HostCtl::SetAdmin { client: *id, admin: *on });
            }
            Btn::Kick(_) | Btn::Ban(_) | Btn::Role(_) | Btn::Admin(..) => {}
            Btn::Rename(id) => {
                menu.rename = Some(*id);
                menu.rename_bad = false;
            }
            Btn::RenameCancel => menu.rename = None,
            Btn::RenameApply => {
                let typed = rename_field.iter().next().map(|f| f.value.clone()).unwrap_or_default();
                match (menu.rename, xivsim_session::validate_nickname(&typed)) {
                    (Some(id), Ok(nick)) => {
                        let me = shown.roster.iter().find(|p| p.me).map(|p| p.id);
                        if Some(id) == me {
                            outbox.rename = Some(nick);
                        } else if shown.moves_time() {
                            info!("XIVSIM_INPUT force nickname of client {id} -> {nick}");
                            outbox.ctl.push(HostCtl::SetNickname { client: id, nickname: nick });
                        }
                        menu.rename = None;
                        menu.rename_bad = false;
                    }
                    (Some(_), Err(_)) => menu.rename_bad = true,
                    (None, _) => {}
                }
            }
            Btn::CopyCode | Btn::CopyLink => {
                // the same code, link and clipboard as the Encounter panel's buttons
                let link = matches!(b, Btn::CopyLink);
                let text = shown.net.as_ref().and_then(|n| if link { crate::game::net::invite_link(n) } else { Some(n.code.clone()) });
                if let Some(text) = text {
                    if super::super::kit::field::set_clipboard_text(&text) {
                        menu.copied = Some((link, now + 1.5));
                        info!("XIVSIM_INPUT copied {}", if link { "link" } else { "code" });
                    }
                }
            }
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
            Sel::Telegraph => s.telegraph_preset = wrap(s.telegraph_preset as usize, d, settings::TELEGRAPH_PRESETS) as u8,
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
    let want = (menu.open && !menu.plugins).then_some((menu.page, shown.seat.is_some(), may_pause, n_opts, packs.list.len()));
    if menu.built != want {
        info!("XIVSIM_INPUT menu {:?} host_paused={paused}", want.map(|w| w.0));
    }
    // a new ping measure never rebuilds the page (the texts are refreshed in place, `panel_live`)
    let players_open = menu.open && menu.page == Page::Players;
    let steady: Vec<Peer> = shown.roster.iter().filter(|_| players_open).cloned().map(|mut p| {
        p.ping_ms = None;
        p
    }).collect();
    let players_key = (steady, shown.net.as_ref().map_or(0, |n| n.reconnecting), shown.is_host, shown.admin, menu.rename, menu.rename_bad, players_open && shown.net.as_ref().is_some_and(|n| crate::game::net::invite_link(n).is_some()));
    let roster_changed = players_open && menu.built_roster != players_key;
    if menu.built != want || roster_changed {
        for r in &roots {
            kit.commands.entity(r).despawn();
        }
        menu.built = want;
        menu.built_roster = players_key.clone();
        if let Some((page, has_seat, may, n, fights)) = want {
            let roles: Vec<String> = Slot::ALL.iter().map(|s| st.as_ref().map(|st| super::role_short(st, &kit.tr.lang, *s)).unwrap_or_else(|| s.key().to_string())).collect();
            // lines drawn with the ping the host last published (the key above leaves it out on purpose)
            let peers = with_bots(&shown.roster);
            let ctx = PlayersCtx {
                peers,
                host: players_key.2,
                manage: shown.moves_time() && shown.net.is_some(),
                reconnecting: players_key.1,
                in_session: shown.net.is_some(),
                roles,
                code: shown.net.as_ref().map(|n| (n.code.clone(), shown.peers)),
                link: players_key.6,
                rename: menu.rename,
                rename_bad: menu.rename_bad,
            };
            build(&mut kit, &mut focus, &s, page, has_seat, may, n, fights, &ctx, video_tab.0, st.as_ref().map(|st| &st.loc));
        }
    }
    let wanted_hints = match (menu.open, menu.page) {
        (true, _) if menu.plugins => vec![],
        (false, _) if choices.is_open() => vec![Hint::Navigate, Hint::Confirm, Hint::Back],
        (false, _) => super::hints_for(&shown, st.as_deref(), rig.free),
        (true, Page::Main | Page::Players) => vec![Hint::Navigate, Hint::Confirm, Hint::Back],
        (true, Page::Settings | Page::Video | Page::Audio | Page::Files | Page::Change) =>vec![Hint::Navigate, Hint::Step, Hint::Confirm, Hint::Back],
        (true, Page::Keys | Page::Party) => vec![Hint::Navigate, Hint::Confirm, Hint::Back],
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
        // Most graphics rows are in hidden categories. Avoid formatting all
        // their translated alternatives twice per frame while playing online.
        let theme_available = super::super::kit::gfx::available();
        let theme_availability_changed = std::mem::replace(&mut *last_theme_available, theme_available) != theme_available;
        let refresh = |sel| {
            !matches!(sel, Sel::Vid(v) if v != Vid::WindowSize)
                || kit.tr.is_changed()
                || s.is_changed()
                || (theme_availability_changed && matches!(sel, Sel::Vid(Vid::Theme)))
        };
        for (sv, mut t) in &mut vals {
            if !t.is_added() && !refresh(sv.0) {
                continue;
            }
            let (items, cur) = choose(sv.0);
            let v = items.get(cur).cloned().unwrap_or_default();
            if t.0 != v {
                t.0 = v;
            }
        }
        for (sel, mut c) in &mut sels {
            if !c.is_added() && !refresh(*sel) {
                continue;
            }
            let (items, cur) = choose(*sel);
            Choices::set(&mut c, items, cur);
        }
        for (sel, mut b) in &mut boxes {
            if let Some(on) = toggle_value(*sel, &s, debug.0, next_value(*sel, &shown, st.as_deref())) {
                if b.on != on {
                    b.on = on;
                }
            }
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
    let r = kit.node(body, Node { column_gap: px(th.gap), row_gap: px(4), flex_wrap: FlexWrap::Wrap, align_items: AlignItems::Center, justify_content: JustifyContent::SpaceBetween, ..default() });
    match (label, opt) {
        (Some(k), _) => {
            let l = kit.label(r, k, true, Style::Label, th.ink_2);
            kit.setting_label(l);
        }
        (None, Some(i)) => {
            let l = kit.text(r, "", Style::Label, th.ink_2);
            kit.setting_label(l);
            kit.commands.entity(l).insert(OptLabel(i));
        }
        _ => {}
    }
    let s = sel_control(kit, r, sel);
    if !enabled {
        kit.commands.entity(s).insert(Disabled);
    }
    s
}

/// A pause page body that scrolls when the window is too small for it.
#[derive(Component)]
pub struct ScrollBody;

/// The wheel or a vertical swipe scrolls the active page. Closing the menu
/// gives the next drag back to the camera, including after a visit to Home.
pub fn scroll(
    mut wheel: MessageReader<bevy::input::mouse::MouseWheel>,
    mut body: Query<(&mut ScrollPosition, &ComputedNode), With<ScrollBody>>,
    drop: Res<super::super::kit::DropState>,
    menu: Res<PauseMenu>,
    mut touch: ResMut<super::super::kit::touch::TouchMode>,
) {
    use bevy::input::mouse::MouseScrollUnit;
    if touch.drag_scroll != menu.open {
        touch.drag_scroll = menu.open;
        touch.drag = Vec2::ZERO;
    }
    let dy: f32 = wheel.read().map(|w| if w.unit == MouseScrollUnit::Line { w.y * 40.0 } else { w.y }).sum();
    if !menu.open || drop.open {
        return;
    }
    for (mut sp, n) in &mut body {
        let k = n.inverse_scale_factor();
        let max = ((n.content_size().y - n.size().y) * k).max(0.0);
        let y = (sp.y - dy - touch.drag.y * k).clamp(0.0, max);
        if y != sp.y { sp.y = y; }
    }
}

/// Smallest width of the menu's selectors.
const SEL_WIDTH: f32 = 170.0;

/// What the multiplayer page draws (copied out of the session so the page is rebuilt only when it changes).
struct PlayersCtx {
    peers: Vec<Peer>,
    /// the local client is the host: it also grants and takes the admin rights
    host: bool,
    /// the local client may remove, ban, re-seat and rename the others (the host, or an admin)
    manage: bool,
    /// the local link's reconnect attempt (0 = up)
    reconnecting: u32,
    in_session: bool,
    /// role tag of each seat, Slot order
    roles: Vec<String>,
    /// session code and member count, for the header (None = no session)
    code: Option<(String, usize)>,
    /// the invitation link exists (a page that serves the game, see `net::invite_link`)
    link: bool,
    /// the nickname editor is open for this client id
    rename: Option<u32>,
    rename_bad: bool,
}

/// The roster with a bot line for every seat no person holds (the lobby only lists the seats it assigned to bots; the
/// sim plays the others with bots as well), so the eight seats are always on the page: people first, then the bots in
/// seat order.
fn with_bots(roster: &[Peer]) -> Vec<Peer> {
    let mut v = roster.to_vec();
    for s in Slot::ALL {
        if !v.iter().any(|p| p.seat == Some(s)) {
            v.push(Peer { id: 0, nick: String::new(), host: false, admin: false, bot: true, seat: Some(s), me: false, ping_ms: None });
        }
    }
    v.sort_by_key(|p| (p.bot, if p.bot { p.seat.map_or(0, |s| s.index()) } else { 0 }));
    v
}

/// Round trip of a line, as drawn: "– " until the host has measured it (bots and the host's own line never are).
fn ping_text(tr: &Tr, p: &Peer) -> String {
    match p.ping_ms {
        Some(ms) => tr.ta("ui-players-ping", vec![("ms", xivsim_sim_core::TextArg::Int(ms as i64))]),
        None => tr.t("ui-players-ping-none"),
    }
}

/// The ping text of the line of this client, refreshed in place (a new measure never rebuilds the page).
#[derive(Component)]
pub struct PingText(u32);

/// The field of the nickname editor.
#[derive(Component)]
pub struct RenameField;

/// The multiplayer page: the session code with its copy buttons, then one line per participant (role or spectator,
/// nickname, host / admin / guest / bot, ping) and, for those who may, the actions on that participant.
fn players_page(kit: &mut Kit, body: Entity, ctx: &PlayersCtx, first: &mut Option<Entity>) {
    let th = kit.theme.clone();
    if let Some((code, n)) = &ctx.code {
        let head = kit.node(body, Node { column_gap: px(th.gap), align_items: AlignItems::Center, justify_content: JustifyContent::SpaceBetween, ..default() });
        let t = kit.tr.ta("ui-hud-session", vec![("code", xivsim_sim_core::TextArg::Raw(code.clone())), ("n", xivsim_sim_core::TextArg::Int(*n as i64))]);
        kit.text(head, t, Style::Body, th.ink);
        let copies = kit.node(head, Node { column_gap: px(th.gap), align_items: AlignItems::Center, ..default() });
        let b = button_small(kit, copies, "ui-hud-copy-code", Btn::CopyCode);
        first.get_or_insert(b);
        if ctx.link {
            button_small(kit, copies, "ui-hud-copy-link", Btn::CopyLink);
        }
    }
    if ctx.peers.is_empty() {
        kit.label(body, "ui-players-none", false, Style::Small, th.ink_3);
    }
    // the table: one column per kind of information, the same widths on the header and on every line
    let table = kit.node(body, Node { flex_direction: FlexDirection::Column, row_gap: px(th.gap * 0.5), ..default() });
    let line = |kit: &mut Kit| kit.node(table, Node { column_gap: px(th.gap), align_items: AlignItems::Center, min_height: px(th.touch_min * 0.75), ..default() });
    let cell = |kit: &mut Kit, row: Entity, w: f32, end: bool| {
        kit.node(row, Node { width: px(w), flex_shrink: 0.0, align_items: AlignItems::Center, column_gap: px(th.gap * 0.5), overflow: Overflow::clip(), justify_content: if end { JustifyContent::FlexEnd } else { JustifyContent::FlexStart }, ..default() })
    };
    let rest = |kit: &mut Kit, row: Entity| {
        kit.node(row, Node { flex_grow: 1.0, flex_basis: px(0), min_width: px(0), align_items: AlignItems::Center, column_gap: px(th.gap * 0.5), row_gap: px(th.gap * 0.5), flex_wrap: FlexWrap::Wrap, justify_content: JustifyContent::FlexEnd, ..default() })
    };
    if !ctx.peers.is_empty() {
        let head = line(kit);
        for (key, w, end) in [("ui-players-col-seat", th.players_seat_w, false), ("ui-players-col-player", th.players_nick_w, false), ("ui-players-col-status", th.players_badge_w, false), ("ui-players-col-ping", th.players_ping_w, true)] {
            let c = cell(kit, head, w, end);
            kit.label(c, key, false, Style::Small, th.ink_3);
        }
        let c = rest(kit, head);
        kit.label(c, "ui-players-col-actions", false, Style::Small, th.ink_3);
        kit.commands.spawn((Node { height: px(1), ..default() }, BackgroundColor(th.rule), ChildOf(table)));
    }
    for p in &ctx.peers {
        let row = line(kit);
        let c = cell(kit, row, th.players_seat_w, false);
        match p.seat {
            Some(s) => {
                kit.chip(c, &ctx.roles[s.index()], super::super::kit::plate::role_look(s));
            }
            None => {
                let t = kit.tr.t("ui-players-spectator");
                kit.chip(c, &t, Look::Chip);
            }
        }
        // the nickname is another person's text: drawn as is (already cut and cleaned), never as a message; a bot has none
        let c = cell(kit, row, th.players_nick_w, false);
        if p.bot {
            kit.label(c, "ui-players-ping-none", false, Style::Body, th.ink_3);
        } else {
            kit.text(c, p.nick.clone(), Style::Body, if p.me { th.accent_text } else { th.ink });
        }
        let c = cell(kit, row, th.players_badge_w, false);
        let kind = if p.bot {
            "ui-players-bot"
        } else if p.host {
            "ui-players-host"
        } else if p.admin {
            "ui-players-admin"
        } else {
            "ui-players-guest"
        };
        kit.label(c, kind, false, Style::Small, if p.admin || p.host { th.accent_text } else { th.ink_3 });
        if p.host && p.admin {
            kit.label(c, "ui-players-admin", false, Style::Small, th.accent_text);
        }
        if p.me {
            kit.label(c, "ui-players-you", false, Style::Small, th.ink_2);
        }
        // state: the ping the host measured; the local link may be coming back
        let state = cell(kit, row, th.players_ping_w, true);
        if p.me && ctx.reconnecting > 0 {
            let t = kit.tr.ta("ui-players-reconnecting", vec![("n", xivsim_sim_core::TextArg::Raw(ctx.reconnecting.to_string()))]);
            kit.text(state, t, Style::Small, th.fail);
        } else if !p.bot {
            let t = ping_text(&kit.tr, p);
            let e = kit.text(state, t, Style::Small, th.ok);
            kit.commands.entity(e).insert(PingText(p.id));
        }
        // the actions column. The host's rights are checked again by the host on every command: a button here is only
        // a convenience. Bots have no client to act on.
        let acts = rest(kit, row);
        if p.bot {
            continue;
        }
        let others = ctx.manage && !p.me && !p.host;
        if !(others || p.me) {
            continue;
        }
        if others {
            let b = button_small(kit, acts, "ui-players-role", Btn::Role(p.id));
            first.get_or_insert(b);
        }
        if others || p.me {
            let b = button_small(kit, acts, "ui-players-rename", Btn::Rename(p.id));
            first.get_or_insert(b);
        }
        if others {
            if ctx.host {
                let key = if p.admin { "ui-players-admin-take" } else { "ui-players-admin-give" };
                button_small(kit, acts, key, Btn::Admin(p.id, !p.admin));
            }
            button_small(kit, acts, "ui-players-kick", Btn::Kick(p.id));
            button_small(kit, acts, "ui-players-ban", Btn::Ban(p.id));
        }
    }
    if let Some(id) = ctx.rename.filter(|id| ctx.peers.iter().any(|p| !p.bot && p.id == *id)) {
        let who = ctx.peers.iter().find(|p| p.id == id).map(|p| p.nick.clone()).unwrap_or_default();
        let ed = kit.node(body, Node { flex_direction: FlexDirection::Column, row_gap: px(th.gap * 0.5), ..default() });
        let t = kit.tr.ta("ui-players-rename-for", vec![("nick", xivsim_sim_core::TextArg::Raw(who.clone()))]);
        kit.text(ed, t, Style::Small, th.ink_2);
        let line = kit.node(ed, Node { column_gap: px(th.gap), align_items: AlignItems::Center, flex_wrap: FlexWrap::Wrap, ..default() });
        let f = kit.field(line, "ui-players-nick-hint", &who, 20, super::super::kit::field::accept_nick, false, 260.0, LAYER);
        kit.commands.entity(f).insert(RenameField);
        *first = Some(f);
        button_small(kit, line, "ui-players-rename-apply", Btn::RenameApply);
        button_small(kit, line, "ui-players-rename-cancel", Btn::RenameCancel);
        if ctx.rename_bad {
            kit.label(ed, "ui-net-err-nickname-invalid", false, Style::Small, th.fail);
        }
    }
    if !ctx.manage && ctx.in_session {
        kit.label(body, "ui-players-host-decides", true, Style::Small, th.ink_3);
    }
}

/// A button of a player line: the pause menu's button without the full-width stretch.
fn button_small(kit: &mut Kit, parent: Entity, key: &str, b: Btn) -> Entity {
    let e = kit.button_ex(parent, Some(key), None, false, LAYER);
    kit.commands.entity(e).insert(b);
    e
}

#[allow(clippy::too_many_arguments)]
fn build(kit: &mut Kit, focus: &mut Focus, settings: &UiSettings, page: Page, has_seat: bool, may_pause: bool, n_opts: usize, fights: usize, players: &PlayersCtx, video_tab: video::sections::Category, loc: Option<&xivsim_pack::i18n::Localizer>) {
    let th = kit.theme.clone();
    let (root, body) = match page {
        Page::Players => kit.modal_ex(super::super::kit::widgets::Title::Key("ui-players-title"), LAYER, Node { width: px(th.players_w), max_width: percent(96), max_height: percent(92), ..default() }),
        // never wider than the window, and its body scrolls when the window is short
        Page::Change => kit.modal_ex(super::super::kit::widgets::Title::Key("ui-pause-change"), LAYER, Node { min_width: px(300), max_width: percent(94), max_height: percent(92), ..default() }),
        Page::Video => kit.modal_ex(super::super::kit::widgets::Title::Key("ui-set-video"), LAYER, Node { width: px(610), max_width: percent(94), max_height: percent(92), ..default() }),
        Page::Audio => kit.modal_ex(super::super::kit::widgets::Title::Key("ui-set-audio"), LAYER, Node { width: px(560), max_width: percent(94), max_height: percent(92), ..default() }),
        Page::Keys => kit.modal_ex(super::super::kit::widgets::Title::Key("ui-keys-title"), LAYER, super::super::keys::screen::panel_node()),
        Page::Party => kit.modal_ex(super::super::kit::widgets::Title::Key("ui-party-title"), LAYER, crate::ui::party::panel_node()),
        Page::Settings => kit.modal_ex(super::super::kit::widgets::Title::Key("ui-pause-settings"), LAYER, Node { width: px(560), max_width: percent(94), max_height: percent(92), ..default() }),
        Page::Main | Page::Files => kit.modal_ex(
            super::super::kit::widgets::Title::Key(if page == Page::Main { "ui-pause-title" } else { "ui-gf-title" }),
            LAYER,
            Node { min_width: px(300), max_width: percent(94), max_height: percent(92), ..default() },
        ),
    };
    kit.commands.entity(root).insert(PauseRoot);
    let mut body_node = Node { flex_direction: FlexDirection::Column, padding: UiRect::all(px(th.pad)), row_gap: px(th.gap), ..default() };
    if page == Page::Keys {
        body_node = super::super::keys::screen::body_node(&th);
    }
    if page == Page::Party {
        body_node = crate::ui::party::body_node(&th);
    }
    if matches!(page, Page::Main | Page::Files | Page::Players | Page::Change | Page::Video | Page::Audio | Page::Settings) {
        body_node.overflow = Overflow::scroll_y();
        body_node.min_height = px(0);
        body_node.flex_shrink = 1.0;
        kit.commands.entity(body).insert((ScrollBody, ScrollPosition::default()));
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
            button(kit, body, "ui-plugins-menu", Btn::Plugins, false, true);
            button(kit, body, "ui-set-video", Btn::Video, false, true);
            button(kit, body, "ui-set-audio", Btn::Audio, false, true);
            button(kit, body, "ui-gf-title", Btn::Files, false, true);
            if players.in_session {
                button(kit, body, "ui-pause-multiplayer", Btn::Players, false, true);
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
                let s = sel_row(kit, body, Some(key), None, sel, true);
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
            button(kit, body, "ui-party-title", Btn::Party, false, true);
            button(kit, body, "ui-pause-back", Btn::Back, false, true);
        }
        Page::Keys => {
            first = Some(super::super::keys::screen::fill(kit, body));
            button(kit, body, "ui-pause-back", Btn::Back, false, true);
        }
        Page::Party => {
            first = Some(crate::ui::party::fill(kit, body, settings, loc));
            button(kit, body, "ui-pause-back", Btn::Back, false, true);
        }
        Page::Players => {
            players_page(kit, body, players, &mut first);
            let back = button(kit, body, "ui-pause-back", Btn::Back, false, true);
            first.get_or_insert(back);
        }
        Page::Video => {
            first = Some(video::sections::build(kit, body, LAYER, video_tab, settings.gfx_character_light, SEL_WIDTH, |kit, parent, v| {
                let r = kit.node(parent, Node { column_gap: px(th.gap), flex_wrap: FlexWrap::Wrap, align_items: AlignItems::Center, justify_content: JustifyContent::SpaceBetween, ..default() });
                let l = kit.label(r, v.label(), true, Style::Label, th.ink_2);
                kit.setting_label(l);
                sel_control(kit, r, Sel::Vid(v))
            }));
            button(kit, body, "ui-pause-back", Btn::Back, false, true);
        }
        Page::Audio => {
            first = super::super::audiomenu::rows(kit, body, settings, LAYER, SEL_WIDTH + 30.0);
            button(kit, body, "ui-pause-back", Btn::Back, false, true);
        }
        Page::Files => {
            #[cfg(not(target_arch = "wasm32"))]
            {
                first = super::super::gamefiles::rows(kit, body, settings, LAYER, SEL_WIDTH + 30.0);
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
/// on the settings page, `--ui-menu-video-at` on the graphical settings page, `--ui-menu-party-at` on the party settings page).
pub fn aid(shown: Res<Shown>, mut menu: ResMut<PauseMenu>, mut done: Local<bool>) {
    if *done {
        return;
    }
    let raw = crate::game::args::raw_args();
    let get = |k: &str| raw.iter().position(|a| a == k).and_then(|i| raw.get(i + 1)).and_then(|v| v.parse::<f64>().ok());
    let (main, settings, players, video, keys, audio) = (get("--ui-menu-at"), get("--ui-menu-settings-at"), get("--ui-menu-players-at"), get("--ui-menu-video-at"), get("--ui-menu-keys-at"), get("--ui-menu-audio-at"));
    let files = get("--ui-menu-files-at");
    let party = get("--ui-menu-party-at");
    let Some(at) = main.or(settings).or(players).or(video).or(keys).or(audio).or(files).or(party) else {
        *done = true;
        return;
    };
    if shown.view.as_ref().is_some_and(|v| v.phase_tick as f64 / 60.0 >= at) {
        *done = true;
        menu.no_pause = raw.iter().any(|a| a == "--ui-menu-nopause");
        menu.open = true;
        menu.page = if files.is_some() && audio.is_none() && main.is_none() && settings.is_none() && players.is_none() && video.is_none() && keys.is_none() {
            Page::Files
        } else if audio.is_some() && main.is_none() && settings.is_none() && players.is_none() && video.is_none() && keys.is_none() {
            Page::Audio
        } else if keys.is_some() && main.is_none() && settings.is_none() && players.is_none() && video.is_none() {
            Page::Keys
        } else if video.is_some() && main.is_none() && settings.is_none() && players.is_none() {
            Page::Video
        } else if settings.is_some() {
            Page::Settings
        } else if players.is_some() {
            Page::Players
        } else if party.is_some() && main.is_none() {
            Page::Party
        } else {
            Page::Main
        };
    }
}

/// The key bound to the multiplayer panel opens it from the fight, and closes it again. Typing in a text field is not
/// a key press for the panel.
pub fn panel_hotkey(keys: Res<ButtonInput<KeyCode>>, binds: Res<crate::ui::keys::Bindings>, shown: Res<Shown>, focus: Res<Focus>, fields: Query<(), With<super::super::kit::field::TextField>>, mut menu: ResMut<PauseMenu>) {
    if shown.net.is_none() || !binds.just_pressed(crate::ui::keys::Act::Multiplayer, &keys) {
        return;
    }
    if focus.entity.is_some_and(|e| fields.contains(e)) {
        return;
    }
    if menu.open && menu.page == Page::Players {
        menu.open = false;
    } else {
        menu.open = true;
        menu.page = Page::Players;
    }
}

/// Live parts of the multiplayer page: the pings (a new measure only changes a text) and the "Copied" labels.
pub fn panel_live(shown: Res<Shown>, mut menu: ResMut<PauseMenu>, tr: Res<Tr>, real: Res<Time<Real>>, mut pings: Query<(&PingText, &mut Text)>, btns: Query<(&Btn, &super::super::kit::widgets::ControlLabel)>, mut labels: Query<&mut super::super::kit::text::I18n>) {
    if !menu.open || menu.page != Page::Players {
        return;
    }
    for (p, mut t) in &mut pings {
        if let Some(peer) = shown.roster.iter().find(|q| !q.bot && q.id == p.0) {
            let v = ping_text(&tr, peer);
            if t.0 != v {
                t.0 = v;
            }
        }
    }
    let now = real.elapsed_secs_f64();
    if menu.copied.is_some_and(|(_, until)| now >= until) {
        menu.copied = None;
    }
    for (b, label) in &btns {
        let (link, key) = match b {
            Btn::CopyCode => (false, "ui-hud-copy-code"),
            Btn::CopyLink => (true, "ui-hud-copy-link"),
            _ => continue,
        };
        let key = if menu.copied.is_some_and(|(l, _)| l == link) { "ui-hud-copied" } else { key };
        if let Ok(mut l) = labels.get_mut(label.0) {
            if l.key != key {
                l.key = key.to_string();
            }
        }
    }
}
