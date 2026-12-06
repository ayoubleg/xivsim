//! In-fight interface (the default interface of `xivsim --pack ... --phase N`, docs/tech/ui.md "HUD"): party list with
//! job icons, enmity list, target and focus target bars, encounter info, action bar, nameplates, cactbot-style
//! timeline, debrief card. Movable panels (drag the header; layout saved locally).
//!
//! Reads only the session client's view (`game::Shown`) and the pack's static data (`game::Static`); writes only
//! `PlayerCommand`s / host controls into `game::Outbox` (sent by the session step through the client).

mod camtool;
mod changing;
pub mod choices;
mod debrief;
mod gamehud;
mod hud;
pub mod hudlayout;
mod loading;
mod nameplates;
pub mod pause;
mod strip;
mod targeting;
mod timeline;
mod touch;

use bevy::prelude::*;
use xivsim_sim_core::view::{NpcView, WorldView};
use xivsim_sim_core::{EntityRef, GameRef, GameSheet, RunMode, Slot, Text as Msg};

use super::icons::{self, Icons};
use super::kit::{self, input::KeyboardOwner};
use crate::game::{Shown, Static};
use crate::shell::{FightApp, FightEnter};

pub use targeting::Targeting;

/// The fight's interface: icons, HUD, targeting, nameplates, timeline, debrief (the kit and the settings are the
/// app's, `shell`).
pub struct FightUiPlugin;

impl Plugin for FightUiPlugin {
    fn build(&self, app: &mut App) {
        // `--no-ui`: the fight without the interface (frame-cost comparison, docs/tech/ui.md "Coût")
        if crate::game::args::raw_args().iter().any(|a| a == "--no-ui") {
            return;
        }
        app.init_resource::<Icons>()
            .init_resource::<Targeting>()
            .init_resource::<CostClockRes>()
            .init_resource::<Memo>()
            .add_plugins(gamehud::GameHudPlugin)
            .init_resource::<crate::game::control::TouchAxes>()
            .init_resource::<pause::PauseMenu>()
            .init_resource::<HudHidden>()
            .init_resource::<choices::ChoiceUi>()
            .init_resource::<crate::game::overlay::DebugOverlay>()
            .add_systems(FightEnter, (setup, loading::spawn))
            .fight_update(|| loading::update.into_configs())
            .add_plugins(hudlayout::HudLayoutPlugin)
            .fight_post(|| (pause::panel_hotkey, pause::panel_live).chain())
            .fight_post(|| hudlayout::apply.after(gamehud::update).into_configs())
            .fight_post(|| (touch::build, touch::update, touch::compact_layout).chain().after(hud::build))
            .fight_post(|| {
                (
                    (cost_begin, icons::boot, icons::drain, hud::build, strip::build, targeting::input, choices::aid, choices::update, choices::scroll, hudlayout::adopt, hudlayout::mode, hudlayout::drag, hudlayout::tighten, hudlayout::aid, hud_toggle, camtool::update, seat_notice).chain(),
                    (
                        hud::info,
                        hud::party,
                        hud::party_reorder,
                        hud::enmity,
                        hud::target_bars,
                        hud::statuses,
                        (hud::actions, gamehud::build, gamehud::hide_replaced, gamehud::update).chain(),
                        timeline::learn,
                        timeline::widget,
                        strip::update,
                        strip::start_at,
                        strip::clearance,
                        nameplates::update,
                        debrief::update,
                        pause::aid,
                        pause::sync_lang,
                        pause::update,
                        pause::scroll,
                        changing::update,
                        cost_end,
                    )
                        .chain(),
                )
                    .chain()
            });
    }
}

/// The fight is over: what the interface kept of it goes (its panels are despawned with the other entities).
pub fn reset(world: &mut World) {
    crate::game::reset_resource::<Icons>(world);
    crate::game::reset_resource::<Targeting>(world);
    crate::game::reset_resource::<CostClockRes>(world);
    crate::game::reset_resource::<Memo>(world);
    gamehud::reset(world);
    hudlayout::reset(world);
    crate::game::reset_resource::<crate::game::control::TouchAxes>(world);
    crate::game::reset_resource::<pause::PauseMenu>(world);
    crate::game::reset_resource::<HudHidden>(world);
    crate::game::reset_resource::<choices::ChoiceUi>(world);
    crate::game::reset_resource::<crate::game::overlay::DebugOverlay>(world);
    world.remove_resource::<hud::HudRefs>();
    world.remove_resource::<strip::StripRefs>();
}

/// The interface is hidden (F6, the `HideUi` action).
#[derive(Resource, Default)]
pub struct HudHidden(pub bool);

/// F6 hides / shows the whole interface (captures, a clear view of the arena): every top-level interface node but the
/// pause menu is taken out of the layout; the fight keeps running and the keys keep working. The interface focus
/// moved to F7 for this (`kit/input.rs`).
fn hud_toggle(keys: Res<ButtonInput<KeyCode>>, binds: Res<crate::ui::keys::Bindings>, mut hidden: ResMut<HudHidden>, mut roots: Query<(&mut Node, Has<pause::PauseRoot>), Without<ChildOf>>, mut panels: Query<&mut Visibility, Or<(With<hud::HudPanel>, With<hudlayout::Elem>)>>) {
    let toggled = binds.just_pressed(crate::ui::keys::Act::HideUi, &keys);
    if toggled {
        hidden.0 = !hidden.0;
        info!("XIVSIM_INPUT hud {}", if hidden.0 { "hidden" } else { "shown" });
    }
    let hidden = hidden.0;
    // the movable panels also go through their visibility: their owners keep rewriting their own display
    if toggled {
        for mut v in &mut panels {
            *v = if hidden { Visibility::Hidden } else { Visibility::Inherited };
        }
    }
    for (mut n, menu) in &mut roots {
        if hidden && !menu && n.display != Display::None {
            n.display = Display::None;
        } else if toggled && !hidden && n.display == Display::None {
            n.display = Display::Flex;
        }
    }
}

/// J with no seat and no followed seat (free camera): a short hint instead of silence.
fn seat_notice(mut outbox: ResMut<crate::game::Outbox>, tr: Res<kit::text::Tr>, mut toast: MessageWriter<kit::ToastMsg>) {
    if outbox.follow_first {
        outbox.follow_first = false;
        toast.write(kit::ToastMsg(tr.t("ui-seat-follow-first")));
    }
}

/// CPU time of the interface's own systems per frame: each system of the HUD and of the kit opens a [`Cost`] span
/// (summed in an atomic, so spans of systems running on other threads add up too). Bevy's UI layout and render are
/// measured by comparing the frame time with `--no-ui`.
#[derive(Default)]
struct CostClock {
    sum_us: u64,
    max_us: u64,
    frames: u32,
    last: f64,
}

fn cost_begin() {}

fn cost_end(mut clock: ResMut<CostClockRes>, time: Res<Time<Real>>) {
    let c = &mut clock.0;
    {
        let us = kit::take_cost_ns() / 1000;
        c.sum_us += us;
        c.max_us = c.max_us.max(us);
        c.frames += 1;
    }
    let now = time.elapsed_secs_f64();
    if now - c.last >= 1.0 && c.frames > 0 {
        info!("XIVSIM_UI_COST {:.3} ms avg, {:.3} ms max over {} frames (interface systems)", c.sum_us as f64 / c.frames as f64 / 1000.0, c.max_us as f64 / 1000.0, c.frames);
        *c = CostClock { last: now, ..default() };
    }
}

#[derive(Resource, Default)]
struct CostClockRes(CostClock);

fn setup(mut owner: ResMut<KeyboardOwner>) {
    owner.tab_targets = true;
    owner.menu_screen = false;
}

/// The hint bar of the fight, the keys of the current mode first: the menu key, then movement and abilities when a
/// seat is piloted, the time controls when this window moves time (not a guest), then the camera and interface keys.
pub fn hints_for(shown: &Shown, free_cam: bool) -> Vec<kit::Hint> {
    use kit::Hint::*;
    let mut h = vec![Home];
    if shown.seat.is_some() {
        h.extend([Move, Sprint, AntiKb]);
    }
    h.push(Target);
    if shown.net.is_none() || shown.moves_time() {
        h.extend([Pause, Seek, Retry]);
    }
    h.extend([Timeline, Follow, FreeCam]);
    if free_cam {
        h.extend([CamCopy, CamFov]);
    }
    h.extend([TopView, Seat, Interface]);
    h
}

// ---------------------------------------------------------------------------------------------------------------------
// Names and numbers from the client view (game names by id through the pack's localizer)
// ---------------------------------------------------------------------------------------------------------------------

pub fn game_name(st: &Static, lang: &str, sheet: GameSheet, id: u32) -> String {
    st.loc.game_name(lang, GameRef { sheet, id })
}

pub fn pack_text(st: &Static, lang: &str, key: &str) -> String {
    st.loc.render(lang, &Msg::key(key))
}

/// Display name of an NPC (its label, the game's BNpcName, or the pack's name key).
pub fn npc_name(st: &Static, lang: &str, n: &NpcView) -> String {
    match &n.label {
        Some(t) => st.loc.render(lang, t),
        None if n.name_id > 0 => game_name(st, lang, GameSheet::BNpcName, n.name_id),
        None => st.defs.npc_defs.get(&n.def).and_then(|d| d.name.clone()).map(|k| pack_text(st, lang, &k)).unwrap_or_else(|| n.def.clone()),
    }
}

/// Short role tag of a seat (pack `role-short-*`: MT, OT, H1...).
pub fn role_short(st: &Static, lang: &str, s: Slot) -> String {
    pack_text(st, lang, &format!("role-short-{}", s.key()))
}

/// ClassJob row of a seat (party.toml `job`), None when the pack does not know it.
pub fn seat_job(st: &Static, s: Slot) -> Option<u32> {
    st.pack.party_roles.get(s.key()).and_then(|r| r.job.as_deref()).and_then(icons::classjob_id)
}

/// The NPCs the enmity list shows: visible, not a player's body, targetable or casting (a chakram you cannot target
/// is listed while it casts, so its cast can be read; a def flagged `enemy_list` in the pack's ids.toml stays listed, greyed, in
/// every phase, R34). Tab only cycles the targetable ones.
pub fn hostiles<'a>(st: &Static, v: &'a WorldView) -> Vec<&'a NpcView> {
    let mut l: Vec<&NpcView> = v
        .npcs
        .iter()
        .filter(|n| {
            n.body_of.is_none()
                && n.visible
                && (n.targetable
                    || st.defs.npc_defs.get(&n.def).is_some_and(|d| d.enemy_list)
                    || n.cast.as_ref().is_some_and(|c| c.cast_s > 0.0))
        })
        .collect();
    l.sort_by_key(|n| (n.id.index, n.id.gen));
    l
}

/// One row of the enmity list as data, independent of the theme (the ffxiv HUD draws it from the game's layout; any theme may
/// read it): what the list shows, decided once here.
#[derive(Clone, Debug, PartialEq)]
pub struct EnmityRow {
    pub id: xivsim_sim_core::NpcId,
    /// rank in the list: 0 = A, 1 = B... (the lettered mark)
    pub rank: usize,
    pub name: String,
    /// false: listed for its casts or by decision (R34) but cannot be targeted: shown dimmed
    pub targetable: bool,
    /// the local player's current target
    pub targeted: bool,
    /// the action being cast (name, seconds done, seconds total), with or without a cast bar
    pub cast: Option<(String, f64, f64)>,
    /// hp percent when the entity has an hp bar
    pub hp_pct: Option<f64>,
    /// who holds its aggro
    pub aggro: Option<xivsim_sim_core::Slot>,
}

pub fn enmity_rows(st: &Static, lang: &str, v: &WorldView, memo: &mut Memo, target: Option<EntityRef>) -> Vec<EnmityRow> {
    hostiles(st, v)
        .into_iter()
        .enumerate()
        .map(|(rank, n)| EnmityRow {
            id: n.id,
            rank,
            name: npc_name(st, lang, n),
            targetable: n.targetable,
            targeted: target == Some(EntityRef::Npc(n.id)),
            cast: cast_listed(v, n).map(|(aid, done, total)| (memo.game(st, lang, GameSheet::Action, aid), done, total)),
            hp_pct: n.hp.as_ref().map(|h| h.pct),
            aggro: n.aggro,
        })
        .collect()
}

/// Cast of an NPC as shown: (action id, done s, total s), only casts with a cast bar.
pub fn cast_of(v: &WorldView, n: &NpcView) -> Option<(u32, f64, f64)> {
    let c = n.cast.as_ref().filter(|c| c.bar && c.cast_s > 0.0)?;
    let done = (v.phase_tick.saturating_sub(c.start_tick) as f64 / 60.0).min(c.cast_s);
    Some((c.aid, done, c.cast_s))
}

/// Cast of an NPC for the enmity list: any cast, with or without a cast bar (the list exists to read the casts of
/// entities the game would not give a bar, or that cannot be targeted).
pub fn cast_listed(v: &WorldView, n: &NpcView) -> Option<(u32, f64, f64)> {
    let c = n.cast.as_ref().filter(|c| c.cast_s > 0.0)?;
    let done = (v.phase_tick.saturating_sub(c.start_tick) as f64 / 60.0).min(c.cast_s);
    Some((c.aid, done, c.cast_s))
}

/// Label keys of the phase and of the mechanic / start point of the run.
pub fn phase_label_keys(st: &Static, shown: &Shown) -> (Option<String>, Option<String>) {
    let Some(v) = &shown.view else { return (None, None) };
    let phase = st.defs.phases.get(v.phase as usize).and_then(|p| st.pack.phase(&p.id)).map(|p| p.label.clone());
    let mech = match shown.config.as_ref().map(|c| &c.mode) {
        Some(RunMode::Mechanic { phase, mechanic }) => st.pack.phase(phase).and_then(|p| p.mechanics.iter().find(|m| &m.key == mechanic)).map(|m| m.label.clone()),
        Some(RunMode::Phase { phase, start }) => st.pack.phase(phase).and_then(|p| p.starts.iter().find(|s| &s.key == start)).map(|s| s.label.clone()),
        _ => None,
    };
    (phase, mech)
}

pub fn find_npc<'a>(v: &'a WorldView, e: EntityRef) -> Option<&'a NpcView> {
    match e {
        EntityRef::Npc(id) => v.npcs.iter().find(|n| n.id == id),
        _ => None,
    }
}

/// Sets a text only when it changed (no relayout otherwise).
pub fn set_text(q: &mut Query<&mut Text>, e: Entity, s: &str) {
    if let Ok(mut t) = q.get_mut(e) {
        if t.0 != s {
            t.0 = s.to_string();
        }
    }
}

pub fn num(v: f64, d: u8) -> xivsim_sim_core::TextArg {
    xivsim_sim_core::TextArg::Num { value: v, decimals: d }
}

/// Formatted strings of the HUD, kept while their inputs do not change: Fluent formatting and name lookups cost tens
/// of microseconds each, and the HUD shows the same countdown values for many frames. Emptied when the language
/// changes (or when it grows past a few thousand entries).
#[derive(Resource, Default)]
pub struct Memo {
    lang: String,
    nums: std::collections::HashMap<(&'static str, i64, u8), String>,
    names: std::collections::HashMap<(u8, u32), String>,
    texts: std::collections::HashMap<String, String>,
}

impl Memo {
    fn check(&mut self, lang: &str) {
        if self.lang != lang || self.nums.len() > 8000 {
            self.nums.clear();
            self.names.clear();
            self.texts.clear();
            self.lang = lang.to_string();
        }
    }

    /// `key` with one numeric argument `arg` (shown with `d` decimals).
    pub fn num(&mut self, tr: &kit::Tr, key: &'static str, arg: &'static str, v: f64, d: u8) -> String {
        self.check(&tr.lang);
        let q = (v * 10f64.powi(d as i32)).round() as i64;
        self.nums.entry((key, q, d)).or_insert_with(|| tr.ta(key, vec![(arg, num(q as f64 / 10f64.powi(d as i32), d))])).clone()
    }

    pub fn game(&mut self, st: &Static, lang: &str, sheet: GameSheet, id: u32) -> String {
        self.check(lang);
        self.names.entry((sheet as u8, id)).or_insert_with(|| game_name(st, lang, sheet, id)).clone()
    }

    pub fn pack(&mut self, st: &Static, lang: &str, key: &str) -> String {
        self.check(lang);
        if let Some(s) = self.texts.get(key) {
            return s.clone();
        }
        let s = pack_text(st, lang, key);
        self.texts.insert(key.to_string(), s.clone());
        s
    }
}
