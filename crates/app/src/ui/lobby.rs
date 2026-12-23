//! The session lobby: what a guest sees between typing the code and entering the fight (docs/tech/multiplayer.md,
//! "Salon"). It asks the relay "what is this session?" with the code alone (`game::net::request_info`: pack id and
//! version, fight / phase / mechanic ids, the people here, the free seats), lists them, lets the player pick a seat (a
//! free one, one held by a bot, or spectator) and a nickname, and only then starts the fight window as a guest.
//!
//! The desktop client shows the 3D scene. The browser uses that space to show
//! the announced waymarks without loading a second world (`game::backdrop`).
//! Its data does not depend on the interface theme. The relay is asked when the screen opens and then every
//! [`POLL_S`] seconds (the hosted relay bills every request): nothing is pushed to the screen. The questions stop as
//! soon as the player joins or leaves the screen.

mod map;

use bevy::prelude::*;
use xivsim_pack::i18n::Localizer;
use xivsim_session::{PersonRole, RelayAnswer, SeatKind, SessionInfo, SessionPhase};
use xivsim_sim_core::{Slot, Text as Msg, TextArg};

use crate::game::net::{self, NetError};
use crate::shell::{Goto, Next};

use super::home::{self, Packs};
use super::kit::input::{Disabled, Focus};
use super::kit::plate::Look;
use super::kit::text::{para, Style, Tr};
use super::kit::{self, Activate, Kit};
use super::settings::{Dirty, UiSettings};

/// Seconds between two questions to the relay while the screen is open (after the answer to the last one).
pub const POLL_S: f64 = 10.0;
/// Same after the relay said "too many requests".
const POLL_SLOW_S: f64 = 20.0;

/// What this machine has of the pack the session plays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Local {
    /// the session has not picked a fight yet
    NoFight,
    /// the packs of this machine are still being listed
    Loading,
    /// a copy at this location has the right id and version (and the right base)
    Ready(String),
    /// no copy: "you need pack <id> version <version>" (the base pack when only the base is wrong)
    Missing { id: String, version: String },
    /// the pack is here in another version
    OtherVersion { id: String, host: String, yours: String },
}

/// One copy of a pack on this machine: location, id, declared version, declared version of its base.
pub type Have = (String, String, String, Option<String>);

/// Which of the copies on this machine can play the session's fight. `only` restricts the copies to one location (the
/// browser reads a pack from one place only, see `net::session_location`).
pub fn check_pack(info: &SessionInfo, have: &[Have], only: Option<&str>) -> Local {
    let Some(pack) = &info.pack else { return Local::NoFight };
    let copies: Vec<&Have> = have.iter().filter(|h| h.1 == pack.id && only.is_none_or(|o| h.0 == o)).collect();
    if copies.is_empty() {
        return Local::Missing { id: pack.id.clone(), version: pack.version.clone() };
    }
    let base_ok = |h: &Have| match &info.base {
        Some(b) => h.3.as_deref() == Some(b.version.as_str()),
        None => true,
    };
    if let Some(h) = copies.iter().find(|h| h.2 == pack.version && base_ok(h)) {
        return Local::Ready(h.0.clone());
    }
    match copies.iter().find(|h| h.2 == pack.version) {
        // the fight pack is right, its base is not
        Some(_) => info.base.as_ref().map_or_else(
            || Local::Missing { id: pack.id.clone(), version: pack.version.clone() },
            |b| Local::Missing { id: b.id.clone(), version: b.version.clone() },
        ),
        None => Local::OtherVersion { id: pack.id.clone(), host: pack.version.clone(), yours: copies[0].2.clone() },
    }
}

/// The fight whose scene the lobby shows behind it (`game::backdrop`): `None` while the first answer of the relay is not
/// in (the board's scene stays), `Some(None)` when the session's fight cannot be shown here (no copy of its pack, or
/// another version), else the folder and the pack the session plays.
pub(crate) fn scene_pack(lobby: &Lobby, packs: &Packs) -> Option<Option<(String, std::sync::Arc<xivsim_pack::Pack>)>> {
    lobby.answer.as_ref().and_then(|a| a.info.as_ref())?;
    Some(match local_of(lobby, packs) {
        Local::Ready(dir) => packs.list.iter().find(|(d, _, _)| *d == dir).map(|(d, p, _)| (d.clone(), p.clone())),
        _ => None,
    })
}

/// The seat a newcomer is proposed: the one asked for on the command line when it can be taken, else the first empty
/// seat, else the first one held by a bot, else spectator.
pub fn default_seat(info: &SessionInfo, wanted: Option<Slot>) -> Option<Slot> {
    let free = info.takable();
    wanted.filter(|s| free.contains(s)).or_else(|| Slot::ALL.into_iter().find(|s| info.seats.get(s.index()) == Some(&SeatKind::Empty))).or_else(|| free.first().copied())
}

/// The lobby screen's state.
#[derive(Resource, Default)]
pub struct Lobby {
    pub open: bool,
    code: String,
    server: String,
    nick: String,
    /// the seat the command line asked for (`--seat`)
    wanted: Option<Slot>,
    answer: Option<RelayAnswer>,
    /// token of the last failure (`ui-net-err-<token>`), None while the answers are good
    error: Option<String>,
    /// the player's choice (None = spectator); `seat_set` once a choice (or the default) was made for this session
    seat: Option<Slot>,
    seat_set: bool,
    asking: bool,
    next_ask: f64,
    /// the session does not exist: asking again is pointless
    dead: bool,
    /// Join was clicked: the fight window takes over, the relay is not asked any more
    joined: bool,
    /// what the player's own click said (nickname refused, pack missing...), shown above the buttons
    local_error: Option<String>,
    /// Compare the visible values without formatting the relay's entire
    /// answer, looking up archives, or re-parsing markers every frame.
    drawn: Option<Drawn>,
    /// the browser reads the announced pack from here (async load pending / failed for this id)
    #[cfg(target_arch = "wasm32")]
    web_tried: Vec<String>,
    #[cfg(target_arch = "wasm32")]
    web_pending: Vec<String>,
}

struct Drawn {
    answer: Option<RelayAnswer>,
    error: Option<String>,
    local_error: Option<String>,
    seat: Option<Slot>,
    lang: String,
    catalog: (usize, bool),
    diameter: u16,
}

impl Lobby {
    fn needs_draw(&mut self, lang: &str, catalog: (usize, bool), diameter: u16) -> bool {
        if self.drawn.as_ref().is_some_and(|d| {
            d.diameter == diameter && d.catalog == catalog && d.lang == lang && d.seat == self.seat
                && d.error == self.error && d.local_error == self.local_error && d.answer == self.answer
        }) {
            return false;
        }
        self.drawn = Some(Drawn {
            answer: self.answer.clone(), error: self.error.clone(), local_error: self.local_error.clone(),
            seat: self.seat, lang: lang.into(), catalog, diameter,
        });
        true
    }

    /// Opens the screen on session `code` of relay `server`.
    pub fn open(&mut self, code: &str, server: &str, nick: &str, wanted: Option<Slot>) {
        *self = Lobby { open: true, code: net::clean_code(code), server: server.trim().to_string(), nick: nick.trim().to_string(), wanted, next_ask: f64::NEG_INFINITY, ..Default::default() };
    }
}

#[derive(Component)]
struct LobbyRoot;

/// The parts rebuilt when what they show changes: the fight and the people, the seats and the messages.
#[derive(Component)]
struct LobbyLeft;

#[derive(Component)]
struct LobbySeats;

#[derive(Component)]
struct LobbyPreview;

#[derive(Component)]
struct LobbyNick;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum LobbyBtn {
    Join,
    Back,
}

#[derive(Component)]
struct SeatBtn(Option<Slot>);

pub fn install(app: &mut App) {
    use crate::shell::on_home;
    app.init_resource::<Lobby>().add_systems(Update, (lobby_poll, lobby_ui, lobby_react, lobby_sync).chain().run_if(on_home));
    #[cfg(target_arch = "wasm32")]
    app.add_systems(Update, lobby_web_load.run_if(on_home));
}

// Packs read from the page's own origin, on their way to the list (the browser mounts them asynchronously).
#[cfg(target_arch = "wasm32")]
thread_local! {
    static WEB_LOADED: std::cell::RefCell<Vec<(String, Result<xivsim_pack::Pack, String>)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Browser: the pack the session announces is read from where the page says (`packs=full|public`) when the board did not
/// list that very location; the answer joins the list of packs.
#[cfg(target_arch = "wasm32")]
fn lobby_web_load(mut lobby: ResMut<Lobby>, mut packs: ResMut<Packs>) {
    if !lobby.open {
        return;
    }
    for (dir, r) in WEB_LOADED.with(|c| std::mem::take(&mut *c.borrow_mut())) {
        lobby.web_pending.retain(|d| *d != dir);
        match r {
            Ok(p) => packs.add_loaded(dir, p),
            Err(e) => warn!("XIVSIM_HOME {dir}: {e}"),
        }
        lobby.drawn = None;
    }
    if !packs.loaded() {
        return;
    }
    let Some(loc) = lobby.answer.as_ref().and_then(|a| a.info.as_ref()).and_then(only_location) else { return };
    if packs.list.iter().any(|(d, _, _)| *d == loc) || lobby.web_tried.contains(&loc) {
        return;
    }
    lobby.web_tried.push(loc.clone());
    lobby.web_pending.push(loc.clone());
    lobby.drawn = None;
    wasm_bindgen_futures::spawn_local(async move {
        let r = crate::game::load::load_web(loc.clone()).await;
        WEB_LOADED.with(|c| c.borrow_mut().push((loc, r)));
    });
}

/// Asks the relay now and then; takes the answer in.
fn lobby_poll(time: Res<Time<Real>>, mut lobby: ResMut<Lobby>) {
    if !lobby.open || lobby.joined {
        return;
    }
    let now = time.elapsed_secs_f64();
    if let Some((code, r)) = net::take_info() {
        if code == lobby.code {
            lobby.asking = false;
            lobby.next_ask = now + POLL_S;
            match r {
                Ok(a) => {
                    lobby.error = None;
                    lobby.answer = Some(a);
                }
                Err(NetError { token, .. }) => {
                    lobby.answer = None;
                    lobby.dead = token == "session-not-found";
                    if token == "rate-limited" {
                        lobby.next_ask = now + POLL_SLOW_S;
                    }
                    lobby.error = Some(token);
                }
            }
        }
    }
    if !lobby.asking && !lobby.dead && now >= lobby.next_ask {
        lobby.asking = true;
        net::request_info(&lobby.server, &lobby.code);
    }
}

/// The location the browser reads the announced pack from (None natively: the packs are looked up on the disk).
fn only_location(info: &SessionInfo) -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    {
        return info.pack.as_ref().and_then(|p| net::session_location(&p.id));
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = info;
        None
    }
}

/// The copies of packs this machine holds.
fn have_of(packs: &Packs) -> Vec<Have> {
    packs.list.iter().map(|(dir, p, _)| (dir.clone(), p.id().to_string(), p.manifest.pack.version.clone(), p.base_version.clone())).collect()
}

fn local_of(lobby: &Lobby, packs: &Packs) -> Local {
    let Some(info) = lobby.answer.as_ref().and_then(|a| a.info.as_ref()) else { return Local::NoFight };
    if info.pack.is_none() {
        return Local::NoFight;
    }
    let only = only_location(info);
    let l = check_pack(info, &have_of(packs), only.as_deref());
    if matches!(l, Local::Missing { .. }) && !packs.loaded() {
        return Local::Loading;
    }
    #[cfg(target_arch = "wasm32")]
    if matches!(l, Local::Missing { .. }) && !lobby.web_pending.is_empty() {
        return Local::Loading;
    }
    l
}

/// The token of what keeps the player from joining, if anything (`ui-net-err-<token>` or the lobby's own sentence).
fn blocker(lobby: &Lobby, local: &Local) -> Option<String> {
    if let Some(e) = &lobby.error {
        return Some(e.clone());
    }
    let a = lobby.answer.as_ref()?;
    if a.unknown_layout {
        return Some("protocol-mismatch".into());
    }
    let Some(info) = &a.info else { return Some("lobby-waiting".into()) };
    if !info.same_protocol() {
        return Some("protocol-mismatch".into());
    }
    if info.locked {
        return Some("lobby-locked".into());
    }
    if info.people.len() >= info.max_clients as usize {
        return Some("session-full".into());
    }
    match local {
        Local::NoFight => Some("lobby-waiting".into()),
        Local::Loading => Some("lobby-packs".into()),
        Local::Missing { id, version } => Some(format!("need-pack:{id}:{version}")),
        Local::OtherVersion { id, host, yours } => Some(net::pack_version_token(id, host, Some(yours))),
        Local::Ready(_) => None,
    }
}

/// Text of a seat: the pack's short role name (MT, OT, H1...), else the seat key in capitals.
fn seat_text(slot: Slot, loc: Option<&Localizer>, lang: &str) -> String {
    loc.map(|l| l.render(lang, &Msg::key(format!("role-short-{}", slot.key())))).filter(|s| !s.is_empty() && !s.starts_with("role-short")).unwrap_or_else(|| slot.key().to_ascii_uppercase())
}

fn phase_line(lobby_info: &SessionInfo, packs: &Packs, tr: &Tr) -> Vec<String> {
    let mut out = Vec::new();
    let Some(pack) = &lobby_info.pack else {
        out.push(tr.t("ui-lobby-no-fight"));
        return out;
    };
    let found = packs.list.iter().find(|(_, p, _)| p.id() == pack.id);
    let raw = |s: &str| TextArg::Raw(s.to_string());
    let name = found
        .and_then(|(_, p, l)| p.manifest.pack.name.as_ref().map(|n| l.render(&tr.lang, &Msg::key(n))))
        .unwrap_or_else(|| pack.id.clone());
    out.push(tr.ta("ui-lobby-fight", vec![("fight", raw(&name))]));
    if let Some(f) = &lobby_info.fight {
        let phase = f.phase.as_ref().map(|id| {
            found.and_then(|(_, p, l)| p.phases.iter().find(|ph| &ph.id == id).map(|ph| l.render(&tr.lang, &Msg::key(&ph.label)))).unwrap_or_else(|| id.clone())
        });
        match f.kind.as_str() {
            "mechanic" => {
                if let Some(p) = &phase {
                    out.push(tr.ta("ui-lobby-phase", vec![("phase", raw(p))]));
                }
                if let Some(id) = &f.mechanic {
                    let m = found
                        .and_then(|(_, p, l)| {
                            let ph = p.phases.iter().find(|ph| Some(&ph.id) == f.phase.as_ref())?;
                            ph.mechanics.iter().find(|m| &m.key == id).map(|m| l.render(&tr.lang, &Msg::key(&m.label)))
                        })
                        .unwrap_or_else(|| id.clone());
                    out.push(tr.ta("ui-lobby-mech", vec![("mech", raw(&m))]));
                }
            }
            "phase" => {
                if let Some(p) = &phase {
                    out.push(tr.ta("ui-lobby-phase", vec![("phase", raw(p))]));
                }
                out.push(tr.t("ui-lobby-whole-phase"));
            }
            _ => {
                if let Some(p) = &phase {
                    out.push(tr.ta("ui-lobby-phase", vec![("phase", raw(p))]));
                }
                out.push(tr.t("ui-lobby-whole-fight"));
            }
        }
    }
    out.push(tr.ta("ui-home-pack-version", vec![("pack", raw(&pack.id)), ("version", raw(&pack.version))]));
    out
}

fn state_key(s: SessionPhase) -> &'static str {
    match s {
        SessionPhase::Lobby => "ui-lobby-state-lobby",
        SessionPhase::Running => "ui-lobby-state-running",
        SessionPhase::Paused => "ui-lobby-state-paused",
        SessionPhase::Seeking => "ui-lobby-state-seeking",
        SessionPhase::Loading => "ui-lobby-state-loading",
    }
}

/// The sentence of a blocker token.
fn blocker_text(token: &str, tr: &Tr, server: &str) -> String {
    let raw = |s: String| TextArg::Raw(s);
    if let Some(rest) = token.strip_prefix("need-pack:") {
        let (id, version) = rest.split_once(':').unwrap_or((rest, "?"));
        return tr.ta("ui-lobby-need-pack", vec![("pack", raw(id.into())), ("version", raw(version.into()))]);
    }
    if token.starts_with("pack-version:") {
        let [pack, host, yours] = net::split_pack_version_token(token).unwrap_or_default();
        return tr.ta("ui-net-err-pack-version", vec![("pack", raw(pack)), ("host", raw(host)), ("yours", raw(yours))]);
    }
    match token {
        "lobby-waiting" => tr.t("ui-lobby-waiting"),
        "lobby-packs" => tr.t("ui-lobby-packs"),
        t => {
            let key = if net::KNOWN.contains(&t) || t == "code-missing" { t } else { "other" };
            tr.ta(&format!("ui-net-err-{key}"), vec![("server", raw(server.to_string()))])
        }
    }
}

/// Builds the screen when it opens, rebuilds its dynamic parts when what they show changes, removes it when it closes.
#[allow(clippy::too_many_arguments)]
fn lobby_ui(
    mut kit: Kit,
    mut lobby: ResMut<Lobby>,
    packs: Res<Packs>,
    tr: Res<Tr>,
    mut focus: ResMut<Focus>,
    roots: Query<Entity, With<LobbyRoot>>,
    left: Query<Entity, With<LobbyLeft>>,
    seats: Query<Entity, With<LobbySeats>>,
    preview: Query<Entity, With<LobbyPreview>>,
    (windows, scale): (Query<&Window, With<bevy::window::PrimaryWindow>>, Res<UiScale>),
    children: Query<&Children>,
    mut page: Query<&mut Node, With<home::HomePage>>,
    mut buttons: Query<(Entity, &LobbyBtn, &mut super::kit::input::Interact, Has<Disabled>)>,
    mut commands: Commands,
) {
    let have_root = roots.iter().next();
    if !lobby.open {
        if let Some(r) = have_root {
            commands.entity(r).despawn();
        }
        for mut n in &mut page {
            if n.display != Display::Flex {
                n.display = Display::Flex;
            }
        }
        return;
    }
    for mut n in &mut page {
        if n.display != Display::None {
            n.display = Display::None;
        }
    }
    let th = &*kit.theme;
    if have_root.is_none() {
        let root = kit
            .commands
            .spawn((
                LobbyRoot,
                home::BoardScroll,
                ScrollPosition::default(),
                Node {
                    position_type: PositionType::Absolute, width: percent(100), height: percent(100),
                    flex_wrap: FlexWrap::Wrap, justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::FlexStart, padding: UiRect::all(px(24)),
                    column_gap: px(16), row_gap: px(16), overflow: Overflow::scroll_y(), ..default()
                },
            ))
            .id();
        if cfg!(target_arch = "wasm32") {
            let glow = Gradient::Radial(RadialGradient::new(
                UiPosition::CENTER, RadialGradientShape::FarthestCorner,
                vec![ColorStop::percent(th.bg_glow, 0.), ColorStop::percent(th.bg, 80.)],
            ));
            kit.commands.entity(root).insert(BackgroundGradient(vec![glow]));
        }
        let th = kit.theme.clone();
        let col = Node { flex_direction: FlexDirection::Column, row_gap: px(14), width: px(340), max_width: percent(100), flex_shrink: 0.0, ..default() };
        // left: the fight and the people
        let lcol = kit.node(root, col.clone());
        let (_, lbody) = kit.panel(Some(lcol), Some("ui-lobby-panel-session"), Look::Panel, Node { width: percent(100), ..default() });
        let dyn_left = kit.node(lbody, Node { flex_direction: FlexDirection::Column, row_gap: px(6), padding: UiRect::all(px(8)), ..default() });
        kit.commands.entity(dyn_left).insert(LobbyLeft);
        if cfg!(target_arch = "wasm32") {
            let middle = kit.node(root, Node { align_self: AlignSelf::Center, ..default() });
            kit.commands.entity(middle).insert(LobbyPreview);
        }
        // right: the role, the nickname, the buttons
        let rcol = kit.node(root, col);
        let (_, rbody) = kit.panel(Some(rcol), Some("ui-lobby-panel-role"), Look::Panel, Node { width: percent(100), ..default() });
        let dyn_seats = kit.node(rbody, Node { flex_direction: FlexDirection::Column, row_gap: px(6), padding: UiRect::all(px(8)), ..default() });
        kit.commands.entity(dyn_seats).insert(LobbySeats);
        let (_, ybody) = kit.panel(Some(rcol), Some("ui-lobby-panel-you"), Look::Hud, Node { width: percent(100), ..default() });
        kit.commands.entity(ybody).insert(Node { flex_direction: FlexDirection::Column, padding: UiRect::all(px(12)), row_gap: px(8), ..default() });
        kit.label(ybody, "ui-lobby-nick", true, Style::Label, th.hud_label);
        let nick = lobby.nick.clone();
        let f = kit.field(ybody, "ui-home-mp-nick-hint", &nick, 20, kit::field::accept_nick, false, 296.0, 0);
        kit.commands.entity(f).insert(LobbyNick);
        let row = kit.node(ybody, Node { column_gap: px(th.gap), flex_wrap: FlexWrap::Wrap, row_gap: px(6), ..default() });
        let join = kit.button(row, "ui-lobby-join", true);
        kit.commands.entity(join).insert(LobbyBtn::Join);
        let back = kit.button(row, "ui-lobby-back", false);
        kit.commands.entity(back).insert(LobbyBtn::Back);
        focus.request = Some(back);
        lobby.drawn = None;
        return;
    }
    let (Some(l), Some(s)) = (left.iter().next(), seats.iter().next()) else { return };
    let diagram = preview.iter().next();
    let diameter = diagram.and_then(|_| windows.single().ok())
        .map_or(0, |w| map::diameter(w.size() / scale.0.max(0.1)));
    if !lobby.needs_draw(&tr.lang, (packs.list.len(), packs.loaded()), diameter) {
        return;
    }
    let th = kit.theme.clone();
    let local = local_of(&lobby, &packs);
    let block = blocker(&lobby, &local);
    // the Join button follows the blockers
    for (e, b, mut i, was_off) in &mut buttons {
        if *b == LobbyBtn::Join {
            let off = block.is_some() || lobby.answer.as_ref().and_then(|a| a.info.as_ref()).is_none();
            if off == was_off {
                continue;
            }
            if off {
                commands.entity(e).insert(Disabled);
            } else {
                commands.entity(e).remove::<Disabled>();
            }
            // the kit redraws a button's look when its interaction changes: flag it so the new state shows at once
            i.set_changed();
        }
    }
    for p in [l, s].into_iter().chain(diagram) {
        if let Ok(ch) = children.get(p) {
            for c in ch.iter() {
                commands.entity(c).despawn();
            }
        }
    }
    let info = lobby.answer.as_ref().and_then(|a| a.info.clone());
    let ink = th.ink;
    let ink2 = th.ink_2;
    let wrap = Node { max_width: px(300), ..default() };
    match &info {
        None => {
            // nothing known yet, or the session could not be reached
            let t = match &lobby.error {
                Some(e) => blocker_text(e, &tr, &lobby.server),
                None => tr.t("ui-lobby-checking"),
            };
            let color = if lobby.error.is_some() { th.fail } else { ink2 };
            kit.commands.spawn((para(t, Style::Body, color), wrap.clone(), ChildOf(l)));
        }
        Some(info) => {
            if let (Some(parent), Local::Ready(dir), Some(fight)) = (diagram, &local, &info.fight) {
                map::draw(&mut kit, parent, &packs, dir, fight, diameter);
            }
            for (i, line) in phase_line(info, &packs, &tr).into_iter().enumerate() {
                let style = if i == 0 { Style::H2 } else { Style::Body };
                kit.commands.spawn((para(line, style, if i == 0 { ink } else { ink2 }), wrap.clone(), ChildOf(l)));
            }
            kit.commands.spawn((para(tr.t(state_key(info.state)), Style::Small, th.accent), wrap.clone(), ChildOf(l)));
            let loc = packs.list.iter().find(|(_, p, _)| info.pack.as_ref().is_some_and(|k| p.id() == k.id)).map(|(_, _, l)| l);
            kit.label(l, "ui-lobby-people", true, Style::Label, th.hud_label);
            let count = info.people.len();
            kit.text(l, tr.ta("ui-lobby-people-count", vec![("count", TextArg::Int(count as i64)), ("max", TextArg::Int(info.max_clients as i64))]), Style::Small, th.ink_3);
            for p in &info.people {
                let row = kit.node(l, Node { column_gap: px(8), align_items: AlignItems::Center, ..default() });
                let (key, look) = match p.role {
                    PersonRole::Host => ("ui-lobby-role-host", Look::Chip),
                    PersonRole::Admin => ("ui-lobby-role-admin", Look::Chip),
                    PersonRole::Guest => ("ui-lobby-role-guest", Look::Chip),
                };
                let chip = tr.t(key);
                kit.chip(row, &chip, look);
                kit.text(row, net::display_nick(&p.nick), Style::Body, ink);
                let seat = p.seat.map(|s| seat_text(s, loc, &tr.lang)).unwrap_or_else(|| tr.t("ui-lobby-seat-spectator"));
                kit.text(row, seat, Style::Small, th.ink_3);
            }
            for s in Slot::ALL {
                if info.seats.get(s.index()) == Some(&SeatKind::Bot) {
                    let row = kit.node(l, Node { column_gap: px(8), align_items: AlignItems::Center, ..default() });
                    let chip = tr.t("ui-lobby-role-bot");
                    kit.chip(row, &chip, Look::Chip);
                    kit.text(row, seat_text(s, loc, &tr.lang), Style::Small, th.ink_3);
                }
            }
        }
    }
    // the seats
    if let Some(info) = &info {
        let loc = packs.list.iter().find(|(_, p, _)| info.pack.as_ref().is_some_and(|k| p.id() == k.id)).map(|(_, _, l)| l);
        kit.commands.spawn((para(tr.t("ui-lobby-pick-role"), Style::Small, ink2), wrap.clone(), ChildOf(s)));
        for slot in Slot::ALL {
            let sitter = info.sitter(slot);
            let kind = info.seats.get(slot.index()).copied().unwrap_or(SeatKind::Human);
            let who = match (kind, sitter) {
                (SeatKind::Human, Some(p)) => net::display_nick(&p.nick),
                (SeatKind::Human, None) => tr.t("ui-lobby-seat-taken"),
                (SeatKind::Bot, _) => tr.t("ui-lobby-seat-bot"),
                (SeatKind::Empty, _) => tr.t("ui-lobby-seat-free"),
            };
            let text = format!("{}  \u{00B7}  {who}", seat_text(slot, loc, &tr.lang));
            let b = kit.button_ex(s, None, Some(&text), false, 0);
            kit.commands.entity(b).insert(SeatBtn(Some(slot)));
            if kind == SeatKind::Human {
                kit.commands.entity(b).insert(Disabled);
            } else if lobby.seat == Some(slot) {
                kit.commands.entity(b).insert(kit::Selected(true));
            }
        }
        let spec = tr.t("ui-lobby-seat-spectator");
        let b = kit.button_ex(s, None, Some(&spec), false, 0);
        kit.commands.entity(b).insert(SeatBtn(None));
        if lobby.seat.is_none() {
            kit.commands.entity(b).insert(kit::Selected(true));
        }
    }
    // why Join is off, or what the click said
    let msg = lobby.local_error.clone().or_else(|| if info.is_some() { block.clone() } else { None });
    if let Some(m) = msg {
        let t = blocker_text(&m, &tr, &lobby.server);
        kit.commands.spawn((para(t, Style::Small, th.fail), wrap, ChildOf(s)));
    }
}

/// Buttons: a seat is chosen, Join starts the fight window as a guest, Back leaves the screen.
#[allow(clippy::too_many_arguments)]
fn lobby_react(
    mut acts: MessageReader<Activate>,
    mut lobby: ResMut<Lobby>,
    packs: Res<Packs>,
    tr: Res<Tr>,
    mut s: ResMut<UiSettings>,
    mut dirty: ResMut<Dirty>,
    seat_btns: Query<&SeatBtn>,
    btns: Query<&LobbyBtn>,
    nick: Query<&kit::field::TextField, With<LobbyNick>>,
    (time, mut goto): (Res<Time<Real>>, ResMut<Goto>),
) {
    for a in acts.read() {
        if !lobby.open {
            continue;
        }
        if let Ok(b) = seat_btns.get(a.0) {
            lobby.seat = b.0;
            lobby.seat_set = true;
            lobby.local_error = None;
            continue;
        }
        match btns.get(a.0) {
            Ok(LobbyBtn::Back) => lobby.open = false,
            Ok(LobbyBtn::Join) => {
                let nick = nick.iter().next().map(|f| f.value.trim().to_string()).unwrap_or_default();
                if let Some(e) = home::nick_error(&nick) {
                    lobby.local_error = Some(e.into());
                    continue;
                }
                let local = local_of(&lobby, &packs);
                let Local::Ready(dir) = local else { continue };
                let mut args = vec![("pack".to_string(), dir), ("lang".to_string(), tr.lang.clone()), ("join".to_string(), lobby.code.clone())];
                if let Some(seat) = lobby.seat {
                    args.push(("seat".into(), seat.key().to_string()));
                }
                args.push(("nick".into(), nick.clone()));
                args.push(("server".into(), lobby.server.clone()));
                s.nick = nick;
                s.server = lobby.server.clone();
                dirty.mark(time.elapsed_secs_f64());
                info!("XIVSIM_HOME join {args:?}");
                match home::to_game_args(&args) {
                    Ok(a) => {
                        lobby.joined = true;
                        goto.0 = Some(Next::Fight(Box::new(a)));
                    }
                    Err(e) => lobby.local_error = Some(format!("other: {e}")),
                }
            }
            Err(_) => {}
        }
    }
}

/// The seat proposed once the first answer is in, and again when the chosen one was taken by somebody.
fn lobby_sync(mut lobby: ResMut<Lobby>) {
    if !lobby.open {
        return;
    }
    let Some(info) = lobby.answer.as_ref().and_then(|a| a.info.as_ref()) else { return };
    let taken = lobby.seat.is_some_and(|s| !matches!(info.seats.get(s.index()), Some(SeatKind::Bot | SeatKind::Empty)));
    if !lobby.seat_set || taken {
        lobby.seat = default_seat(info, lobby.wanted);
        lobby.seat_set = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_session::{PackVersion, PersonInfo, INFO_SCHEMA, PROTOCOL_VERSION};

    #[test]
    fn only_a_visible_change_redraws_the_lobby() {
        let mut lobby = Lobby::default();
        assert!(lobby.needs_draw("fr", (0, false), 0));
        lobby.asking = true;
        assert!(!lobby.needs_draw("fr", (0, false), 0));
        lobby.answer = Some(RelayAnswer { peers: 1, info: Some(info()), unknown_layout: false });
        assert!(lobby.needs_draw("fr", (0, false), 0));
        assert!(lobby.needs_draw("fr", (1, true), 0));
        assert!(lobby.needs_draw("fr", (1, true), 320));
        assert!(!lobby.needs_draw("fr", (1, true), 320));
        lobby.local_error = Some("nickname-missing".into());
        assert!(lobby.needs_draw("fr", (1, true), 320));
        assert!(lobby.needs_draw("de", (1, true), 320));
    }

    fn info() -> SessionInfo {
        SessionInfo {
            schema: INFO_SCHEMA,
            protocol: PROTOCOL_VERSION,
            app_version: "x".into(),
            max_clients: 8,
            pack: Some(PackVersion { id: "tea".into(), version: "3".into() }),
            base: Some(PackVersion { id: "common".into(), version: "2".into() }),
            fight: None,
            state: SessionPhase::Running,
            locked: false,
            people: vec![PersonInfo { nick: "Hoster".into(), role: PersonRole::Host, seat: Some(Slot::R1) }],
            seats: vec![SeatKind::Bot, SeatKind::Bot, SeatKind::Bot, SeatKind::Bot, SeatKind::Bot, SeatKind::Bot, SeatKind::Human, SeatKind::Empty],
        }
    }

    fn have(dir: &str, id: &str, v: &str, base: Option<&str>) -> Have {
        (dir.into(), id.into(), v.into(), base.map(str::to_string))
    }

    #[test]
    fn the_pack_in_hand_must_match_id_version_and_base() {
        let i = info();
        assert_eq!(check_pack(&i, &[], None), Local::Missing { id: "tea".into(), version: "3".into() });
        assert_eq!(check_pack(&i, &[have("packs/dsr", "dsr", "3", Some("2"))], None), Local::Missing { id: "tea".into(), version: "3".into() });
        assert_eq!(check_pack(&i, &[have("packs/tea", "tea", "3", Some("2"))], None), Local::Ready("packs/tea".into()));
        // a folder and an archive: the right one is found whatever the order
        let both = [have("packs/tea", "tea", "2", Some("2")), have("tea.xpk", "tea", "3", Some("2"))];
        assert_eq!(check_pack(&i, &both, None), Local::Ready("tea.xpk".into()));
        assert_eq!(check_pack(&i, &[have("packs/tea", "tea", "2", Some("2"))], None), Local::OtherVersion { id: "tea".into(), host: "3".into(), yours: "2".into() });
        // right pack, wrong base: the base is what is asked for
        assert_eq!(check_pack(&i, &[have("packs/tea", "tea", "3", Some("1"))], None), Local::Missing { id: "common".into(), version: "2".into() });
        // the browser reads one place only
        assert_eq!(check_pack(&i, &[have("../packs/tea", "tea", "3", Some("2"))], Some("/files/tea.xpk")), Local::Missing { id: "tea".into(), version: "3".into() });
        assert_eq!(check_pack(&i, &[have("/files/tea.xpk", "tea", "3", Some("2"))], Some("/files/tea.xpk")), Local::Ready("/files/tea.xpk".into()));
        let mut none = info();
        none.pack = None;
        assert_eq!(check_pack(&none, &[], None), Local::NoFight);
    }

    #[test]
    fn the_proposed_seat_is_a_free_one() {
        let i = info();
        // the empty seat first, then the wished one when it can be taken
        assert_eq!(default_seat(&i, None), Some(Slot::R2));
        assert_eq!(default_seat(&i, Some(Slot::H1)), Some(Slot::H1));
        // a seat a person holds cannot be wished
        assert_eq!(default_seat(&i, Some(Slot::R1)), Some(Slot::R2));
        let mut full = info();
        full.seats = vec![SeatKind::Human; 8];
        assert_eq!(default_seat(&full, None), None);
        let mut bots = info();
        bots.seats[Slot::R2.index()] = SeatKind::Bot;
        assert_eq!(default_seat(&bots, None), Some(Slot::T1));
    }

    #[test]
    fn what_keeps_a_player_out_is_named() {
        let mut lobby = Lobby { open: true, answer: Some(RelayAnswer { peers: 1, info: Some(info()), unknown_layout: false }), ..Default::default() };
        let ready = Local::Ready("packs/tea".into());
        assert_eq!(blocker(&lobby, &ready), None);
        assert_eq!(blocker(&lobby, &Local::Missing { id: "tea".into(), version: "3".into() }).as_deref(), Some("need-pack:tea:3"));
        assert_eq!(blocker(&lobby, &Local::NoFight).as_deref(), Some("lobby-waiting"));
        lobby.answer.as_mut().unwrap().info.as_mut().unwrap().locked = true;
        assert_eq!(blocker(&lobby, &ready).as_deref(), Some("lobby-locked"));
        lobby.answer.as_mut().unwrap().info.as_mut().unwrap().locked = false;
        lobby.answer.as_mut().unwrap().info.as_mut().unwrap().protocol += 1;
        assert_eq!(blocker(&lobby, &ready).as_deref(), Some("protocol-mismatch"));
        lobby.answer.as_mut().unwrap().info.as_mut().unwrap().protocol -= 1;
        let people = (0..8).map(|i| PersonInfo { nick: format!("P{i}"), role: PersonRole::Guest, seat: None }).collect();
        lobby.answer.as_mut().unwrap().info.as_mut().unwrap().people = people;
        assert_eq!(blocker(&lobby, &ready).as_deref(), Some("session-full"));
        lobby.error = Some("session-not-found".into());
        assert_eq!(blocker(&lobby, &ready).as_deref(), Some("session-not-found"));
    }
}
