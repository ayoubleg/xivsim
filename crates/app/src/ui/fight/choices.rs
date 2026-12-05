//! Choices window (docs/tech/ui.md "Fenêtre des choix"): what the dice of a mechanic decide, set in one place.
//!
//! The timeline strip shows one summary tile per mechanic block ("n fixed / m"). A click on that tile opens this window:
//! one line per choice of the mechanic with its label, its current value, every value it can take as a button that sets
//! it (a list when there are many), a die (random) and a lock (keeps the value of this attempt from one try to the
//! next). A choice whose values are assignments of roles to slots (a permutation, an ordered pair: "who gets which
//! debuff") is a grid, roles in rows and slots in columns, where a click assigns directly instead of cycling through
//! every permutation. At the bottom: all random, all default, close. Escape closes, Tab and the arrows move.
//!
//! A change is a `HostCtl::SetChoice` for the NEXT attempt (how the session works): only the host sends it, a guest
//! reads the same window with its controls disabled. Nothing is lost on close: the settings live in the session's lobby
//! (and, until it shows them, in [`ChoiceUi`]).

use std::collections::BTreeMap;

use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
use bevy::prelude::*;
use xivsim_pack::i18n::Localizer;
use xivsim_pack::{ChoiceInfo, ItemLabel, Pack};
use xivsim_session::HostCtl;
use xivsim_sim_core::{ChoiceDecl, ChoiceSetting, MechanicDef, Slot, Text as Msg, TextArg};

use super::super::kit::input::{Disabled, Focus, Focusable, Hit, Interact};
use super::super::kit::plate::Look;
use super::super::kit::text::Style;
use super::super::kit::widgets::{cut, ControlLabel, InkSet, LookSet, Selected, Title, Tooltip};
use super::super::kit::{Activate, Choices, DropState, Kit, NavMsg, PickMsg, StepMsg};
use crate::game::{Outbox, Shown, Static};

/// Focus layer of the window (above the HUD's layer 0 and the pause menu's).
const LAYER: u8 = 12;
/// A choice with more values than this is a list (a selector) instead of a row of buttons.
const MAX_BUTTONS: usize = 12;

/// What the window is about: the mechanic(s) of a block (their label keys) and the choices (keys) it holds.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Target {
    pub labels: Vec<String>,
    pub keys: Vec<String>,
}

/// The choices of the mechanics of a block, without the hidden ones and without doubles; None when there is none.
pub fn target_of(choices: &[ChoiceDecl], mechs: &[&MechanicDef]) -> Option<Target> {
    let shown = |k: &String| choices.iter().any(|c| &c.key == k && !c.hidden);
    let mut keys: Vec<String> = Vec::new();
    for m in mechs {
        for k in m.choices.iter().filter(|k| shown(k)) {
            if !keys.contains(k) {
                keys.push(k.clone());
            }
        }
    }
    if keys.is_empty() {
        return None;
    }
    let labels = mechs.iter().filter(|m| m.choices.iter().any(shown)).map(|m| m.label.clone()).collect();
    Some(Target { labels, keys })
}

/// The window's state, and what the host was asked for the next attempt and the lobby does not show yet.
#[derive(Resource, Default)]
pub struct ChoiceUi {
    /// the window is open on this
    pub open: Option<Target>,
    /// settings sent for the next attempt, until the lobby shows them
    pending: BTreeMap<String, ChoiceSetting>,
    /// choices set to "keep the value of this attempt" (a fixed value the interface marks as locked)
    kept: BTreeMap<String, bool>,
    /// what the window on screen was built for: (target, language, may change)
    built: Option<(Target, String, bool)>,
}

impl ChoiceUi {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Setting of a choice for the next attempt: sent and not yet seen, else the lobby's, else the run's, else the
    /// pack's default.
    pub fn setting(&self, shown: &Shown, choices: &[ChoiceDecl], key: &str) -> ChoiceSetting {
        self.pending
            .get(key)
            .or_else(|| shown.next.as_ref().and_then(|r| r.choices.get(key)))
            .or_else(|| shown.config.as_ref().and_then(|c| c.choices.get(key)))
            .copied()
            .or_else(|| choices.iter().find(|c| c.key == key).map(|c| c.default))
            .unwrap_or(ChoiceSetting::Random)
    }

    pub fn kept(&self, key: &str) -> bool {
        self.kept.get(key).copied().unwrap_or(false)
    }

    /// (fixed, total) of these choices: the block's summary.
    pub fn summary(&self, shown: &Shown, choices: &[ChoiceDecl], keys: &[String]) -> (usize, usize) {
        let fixed = keys.iter().filter(|k| matches!(self.setting(shown, choices, k), ChoiceSetting::Fixed(_))).count();
        (fixed, keys.len())
    }

    /// Sets a choice for the next attempt (the caller checked it is the host).
    pub fn set(&mut self, outbox: &mut Outbox, key: &str, setting: ChoiceSetting, kept: bool) {
        info!("XIVSIM_INPUT choice {key} -> {setting:?}{}", if kept { " (locked)" } else { "" });
        self.kept.insert(key.to_string(), kept && matches!(setting, ChoiceSetting::Fixed(_)));
        self.pending.insert(key.to_string(), setting);
        outbox.ctl.push(HostCtl::SetChoice { key: key.to_string(), setting });
    }

    /// What the lobby shows is no longer pending.
    fn retire(&mut self, shown: &Shown) {
        if let Some(r) = &shown.next {
            self.pending.retain(|k, s| r.choices.get(k) != Some(s));
        }
    }
}

/// "Retry" (R22): the same start point as the launch (the host rebuilds the run from the lobby's request, a chained
/// run seeks to its start again, `strip::start_at`), the fixed and locked choices kept. The seed is drawn again when
/// a choice is left to chance, so the dice give another result; with every choice fixed the attempt is the same.
pub fn retry(outbox: &mut Outbox, st: Option<&Static>, shown: &Shown) {
    let random = st.is_some_and(|st| any_random(shown, &st.defs.choices));
    outbox.ctl.push(HostCtl::Retry { new_seed: random, keep_log: false });
}

/// Is a choice the player sees left to chance for the next attempt (what the lobby says, else the run's, else the default)?
fn any_random(shown: &Shown, choices: &[ChoiceDecl]) -> bool {
    let none = ChoiceUi::default();
    choices.iter().filter(|c| !c.hidden).any(|c| none.setting(shown, choices, &c.key) == ChoiceSetting::Random)
}

// ---------------------------------------------------------------------------------------------------------------------
// What a choice looks like
// ---------------------------------------------------------------------------------------------------------------------

/// How a choice is set.
#[derive(Debug, PartialEq)]
pub enum Kind<'a> {
    /// a button per value
    Values,
    /// a list (many values)
    List,
    /// assignments of roles to slots: rows = the values the tuples hold, columns = the slots
    Grid { vals: Vec<String>, tuples: &'a [Vec<String>], slots: usize },
}

pub fn kind<'a>(pack: &'a Pack, decl: &ChoiceDecl) -> Kind<'a> {
    let Some(info) = pack.choice_info.get(&decl.key).filter(|i| !i.items.is_empty()) else {
        return if decl.options.len() <= MAX_BUTTONS { Kind::Values } else { Kind::List };
    };
    let k = info.items[0].len();
    let distinct = |t: &Vec<String>| t.iter().enumerate().all(|(i, x)| !t[..i].contains(x));
    if k < 2 || !info.items.iter().all(|t| t.len() == k && distinct(t)) {
        return Kind::List;
    }
    let mut vals: Vec<String> = Vec::new();
    for t in &info.items {
        for it in t {
            if !vals.contains(it) {
                vals.push(it.clone());
            }
        }
    }
    // every arrangement of k of the values: a grid says it all; a combination (order does not matter) is a list
    let n = vals.len();
    let arrangements: usize = ((n - k + 1)..=n).product();
    if info.items.len() == arrangements {
        Kind::Grid { vals, tuples: &info.items, slots: k }
    } else {
        Kind::List
    }
}

/// The option that gives `item` the slot `pos` of option `cur` (the item that held it takes the slot `item` leaves).
pub fn assign(tuples: &[Vec<String>], cur: usize, pos: usize, item: &str) -> Option<usize> {
    let mut t = tuples.get(cur)?.clone();
    if pos >= t.len() {
        return None;
    }
    match t.iter().position(|x| x == item) {
        Some(from) => t.swap(pos, from),
        None => t[pos] = item.to_string(),
    }
    tuples.iter().position(|x| *x == t)
}

/// A role key as its short label (MT, H1...), anything else as it is.
fn item_text(loc: &Localizer, lang: &str, it: &str) -> String {
    if Slot::from_key(it).is_some() {
        loc.render(lang, &Msg::key(format!("role-short-{it}")))
    } else {
        it.to_string()
    }
}

/// Names of the slots of a grid ("Blue (apart)", "Tether"...): the text of the choice's message before each of its
/// placeholders. None when the pack does not word them that way.
pub fn slot_names(loc: &Localizer, info: &ChoiceInfo, lang: &str, slots: usize) -> Option<Vec<String>> {
    let ItemLabel::Message { key } = info.item_label.as_ref()? else { return None };
    let mark = |i: usize| format!("\u{1}{i}\u{1}");
    let args: Vec<(&str, TextArg)> = ["a", "b", "c", "d", "e", "f"].iter().take(slots).enumerate().map(|(i, n)| (*n, TextArg::Raw(mark(i)))).collect();
    let s: String = loc.render(lang, &Msg::with(key.clone(), args)).chars().filter(|c| !matches!(c, '\u{2066}'..='\u{2069}')).collect();
    let mut out = Vec::new();
    let mut rest = s.as_str();
    for i in 0..slots {
        let (before, after) = rest.split_once(&mark(i))?;
        let name = before.trim_matches(|c: char| c.is_whitespace() || "\u{B7},;:|/-".contains(c));
        if name.is_empty() {
            return None;
        }
        out.push(name.to_string());
        rest = after;
    }
    Some(out)
}

/// Label of the value `i` of a choice (a value no draw gives, only a hand, is marked).
fn option_text(st: &Static, lang: &str, decl: &ChoiceDecl, i: u32) -> String {
    let l = st.loc.option_label(&st.pack, lang, &decl.key, i as usize).unwrap_or_else(|| format!("{i}"));
    if decl.never_rolled.contains(&i) {
        format!("\u{270B}{l}")
    } else {
        l
    }
}

/// Is the grid cell (slot `pos`, value `item`) the current setting's?
fn cell_on(pack: &Pack, setting: ChoiceSetting, key: &str, pos: usize, item: &str) -> bool {
    let ChoiceSetting::Fixed(i) = setting else { return false };
    pack.choice_info.get(key).and_then(|c| c.items.get(i as usize)).is_some_and(|t| t.get(pos).is_some_and(|x| x == item))
}

/// The option a click on the grid starts from: the fixed one, else the one this attempt drew, else the default.
fn base_option(setting: ChoiceSetting, resolved: Option<u32>, default: ChoiceSetting) -> usize {
    match (setting, resolved, default) {
        (ChoiceSetting::Fixed(i), _, _) => i as usize,
        (_, Some(r), _) => r as usize,
        (_, _, ChoiceSetting::Fixed(d)) => d as usize,
        _ => 0,
    }
}

/// The current value as the window says it.
fn current_text(kit_tr: &super::super::kit::Tr, st: &Static, lang: &str, decl: &ChoiceDecl, setting: ChoiceSetting, kept: bool, resolved: Option<u32>) -> String {
    let arg = |i: u32| vec![("v", TextArg::Raw(option_text(st, lang, decl, i)))];
    match setting {
        ChoiceSetting::Random => match resolved {
            Some(r) => kit_tr.ta("ui-choice-cur-random-now", arg(r)),
            None => kit_tr.t("ui-choice-cur-random"),
        },
        ChoiceSetting::Fixed(i) if kept => kit_tr.ta("ui-choice-cur-kept", arg(i)),
        ChoiceSetting::Fixed(i) => kit_tr.ta("ui-choice-cur-fixed", arg(i)),
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The window
// ---------------------------------------------------------------------------------------------------------------------

/// Root of the window (scrim).
#[derive(Component)]
pub struct ChoiceRoot;

/// The scrolling body.
#[derive(Component)]
pub struct ChoiceScroll;

/// A tile (or anything) that opens the window on a mechanic's choices.
#[derive(Component, Clone)]
pub struct OpensChoices(pub Target);

/// A control of the window.
#[derive(Component, Clone, Debug, PartialEq)]
pub enum Ctl {
    Die(String),
    Lock(String),
    /// a value of a choice
    Val(String, u32),
    /// grid cell: choice, slot, value
    Cell(String, usize, String),
    AllRandom,
    AllDefault,
    Close,
}

/// A list selector of a choice (its values, for the list that opens).
#[derive(Component)]
pub struct Sel {
    key: String,
    items: Vec<String>,
}

/// A text the window keeps up to date.
#[derive(Component)]
pub enum Live {
    /// the current value of a choice
    Cur(String),
    /// the shown value of a list selector
    Sel(String),
    /// the mark of a grid cell
    Cell(String, usize, String),
}

#[allow(clippy::too_many_arguments)]
pub fn update(
    st: Option<Res<Static>>,
    shown: Res<Shown>,
    mut kit: Kit,
    mut ui: ResMut<ChoiceUi>,
    roots: Query<Entity, With<ChoiceRoot>>,
    (mut acts, mut steps, mut picks, mut nav): (MessageReader<Activate>, MessageReader<StepMsg>, MessageReader<PickMsg>, MessageReader<NavMsg>),
    (ctls, openers): (Query<&Ctl>, Query<&OpensChoices>),
    (mut sels, mut selected, mut lives): (Query<(&Sel, &mut Choices)>, Query<(&Ctl, &mut Selected)>, Query<(&Live, &mut Text)>),
    mut outbox: ResMut<Outbox>,
    mut focus: ResMut<Focus>,
) {
    let _cost = super::super::kit::Cost::start();
    let Some(st) = st else { return };
    let host = shown.is_host;
    let lang = kit.tr.lang.clone();
    ui.retire(&shown);
    let defs = &st.defs.choices;
    let resolved = |k: &str| shown.view.as_ref().and_then(|v| v.choices.get(k).copied());
    let default_of = |k: &str| defs.iter().find(|c| c.key == k).map(|c| c.default).unwrap_or(ChoiceSetting::Random);
    let keys = ui.open.as_ref().map(|t| t.keys.clone()).unwrap_or_default();

    let mut close = false;
    for a in acts.read() {
        if let Ok(o) = openers.get(a.0) {
            if ui.open.is_none() {
                info!("XIVSIM_INPUT choices opened ({} choices)", o.0.keys.len());
                ui.open = Some(o.0.clone());
            }
            continue;
        }
        let Ok(c) = ctls.get(a.0) else { continue };
        if *c == Ctl::Close {
            close = true;
            continue;
        }
        if !host {
            continue;
        }
        match c.clone() {
            Ctl::Die(k) => ui.set(&mut outbox, &k, ChoiceSetting::Random, false),
            Ctl::Lock(k) => match (ui.setting(&shown, defs, &k), ui.kept(&k)) {
                (ChoiceSetting::Fixed(_), true) => ui.set(&mut outbox, &k, ChoiceSetting::Random, false),
                (ChoiceSetting::Fixed(i), false) => ui.set(&mut outbox, &k, ChoiceSetting::Fixed(i), true),
                (ChoiceSetting::Random, _) => {
                    let i = base_option(ChoiceSetting::Random, resolved(&k), default_of(&k)) as u32;
                    ui.set(&mut outbox, &k, ChoiceSetting::Fixed(i), true)
                }
            },
            Ctl::Val(k, i) => ui.set(&mut outbox, &k, ChoiceSetting::Fixed(i), false),
            Ctl::Cell(k, pos, item) => {
                if let Some(tuples) = st.pack.choice_info.get(&k).map(|c| &c.items) {
                    let cur = base_option(ui.setting(&shown, defs, &k), resolved(&k), default_of(&k));
                    if let Some(i) = assign(tuples, cur, pos, &item) {
                        ui.set(&mut outbox, &k, ChoiceSetting::Fixed(i as u32), false);
                    }
                }
            }
            Ctl::AllRandom => {
                for k in &keys {
                    ui.set(&mut outbox, k, ChoiceSetting::Random, false);
                }
            }
            Ctl::AllDefault => {
                for k in &keys {
                    ui.set(&mut outbox, k, default_of(k), false);
                }
            }
            Ctl::Close => {}
        }
    }
    // a list selector: an arrow steps, a pick in its list jumps
    if host {
        let mut moves: Vec<(String, usize)> = Vec::new();
        for m in steps.read() {
            if let Ok((s, c)) = sels.get(m.entity) {
                let n = c.items.len().max(1) as i32;
                moves.push((s.key.clone(), (c.current as i32 + m.dir).rem_euclid(n) as usize));
            }
        }
        for p in picks.read() {
            if let Ok((s, _)) = sels.get(p.entity) {
                moves.push((s.key.clone(), p.index));
            }
        }
        for (k, i) in moves {
            ui.set(&mut outbox, &k, ChoiceSetting::Fixed(i as u32), false);
        }
    } else {
        steps.clear();
        picks.clear();
    }
    for n in nav.read() {
        if *n == NavMsg::Back && ui.open.is_some() {
            close = true;
        }
    }
    if close {
        info!("XIVSIM_INPUT choices closed");
        ui.open = None;
    }

    // the window on screen follows what it is for (target, language, who may change)
    let want = ui.open.clone().map(|t| (t, lang.clone(), host));
    if ui.built != want {
        for r in &roots {
            kit.commands.entity(r).despawn();
        }
        ui.built = want.clone();
        if let Some((t, l, h)) = want {
            build(&mut kit, &mut focus, &st, &t, &l, h);
        }
    }
    if ui.open.is_none() {
        return;
    }

    // what the controls say now
    for (c, mut s) in &mut selected {
        let on = match c {
            Ctl::Die(k) => ui.setting(&shown, defs, k) == ChoiceSetting::Random,
            Ctl::Lock(k) => ui.kept(k) && matches!(ui.setting(&shown, defs, k), ChoiceSetting::Fixed(_)),
            Ctl::Val(k, i) => ui.setting(&shown, defs, k) == ChoiceSetting::Fixed(*i),
            Ctl::Cell(k, pos, item) => cell_on(&st.pack, ui.setting(&shown, defs, k), k, *pos, item),
            _ => continue,
        };
        if s.0 != on {
            s.0 = on;
        }
    }
    for (l, mut t) in &mut lives {
        let s = match l {
            Live::Cur(k) | Live::Sel(k) => {
                let Some(decl) = defs.iter().find(|c| &c.key == k) else { continue };
                current_text(&kit.tr, &st, &lang, decl, ui.setting(&shown, defs, k), ui.kept(k), resolved(k))
            }
            Live::Cell(k, pos, item) => (if cell_on(&st.pack, ui.setting(&shown, defs, k), k, *pos, item) { "\u{25CF}" } else { "\u{25CB}" }).to_string(),
        };
        if t.0 != s {
            t.0 = s;
        }
    }
    for (s, mut c) in &mut sels {
        let cur = match ui.setting(&shown, defs, &s.key) {
            ChoiceSetting::Fixed(i) => i as usize,
            ChoiceSetting::Random => resolved(&s.key).unwrap_or(0) as usize,
        };
        Choices::set(&mut c, s.items.clone(), cur);
    }
}

/// Spawns the window.
fn build(kit: &mut Kit, focus: &mut Focus, st: &Static, target: &Target, lang: &str, host: bool) {
    let th = kit.theme.clone();
    let names: Vec<String> = target.labels.iter().map(|l| super::pack_text(st, lang, l)).collect();
    let title = kit.tr.ta("ui-choice-title", vec![("name", TextArg::Raw(names.join(", ")))]);
    let (root, body) = kit.modal_ex(Title::Raw(title), LAYER, Node { width: px(th.choice_w), max_width: percent(96), max_height: percent(94), ..default() });
    // `Hit`: the scrim takes the pointer, so what is under the window (the tile that opened it) shows no tooltip
    kit.commands.entity(root).insert((ChoiceRoot, Hit));
    kit.label(body, if host { "ui-choice-note" } else { "ui-choice-note-guest" }, false, Style::Small, th.ink_3);
    let scroll = kit.node(body, Node { flex_direction: FlexDirection::Column, row_gap: px(th.gap * 0.5), max_height: vh(th.choice_body_vh), overflow: Overflow::scroll_y(), ..default() });
    kit.commands.entity(scroll).insert((ScrollPosition::default(), ChoiceScroll));
    let mut first: Option<Entity> = None;
    for key in &target.keys {
        let Some(decl) = st.defs.choices.iter().find(|c| &c.key == key) else { continue };
        let row = kit.node(scroll, Node { flex_direction: FlexDirection::Column, row_gap: px(th.gap * 0.5), padding: UiRect::axes(px(th.gap), px(th.gap * 0.75)), border: UiRect::bottom(px(1)), flex_shrink: 0.0, ..default() });
        kit.commands.entity(row).insert(BorderColor::all(th.rule_soft));
        // label, current value, die, lock
        let head = kit.node(row, Node { align_items: AlignItems::Center, column_gap: px(th.gap), ..default() });
        let text = kit.node(head, Node { flex_grow: 1.0, flex_basis: px(0), flex_wrap: FlexWrap::Wrap, align_items: AlignItems::Center, column_gap: px(th.gap), ..default() });
        kit.text(text, super::pack_text(st, lang, &decl.label), Style::Body, th.ink);
        let cur = kit.text(text, "", Style::Num, th.accent_text);
        kit.commands.entity(cur).insert(Live::Cur(key.clone()));
        let die = kit.button_ex(head, None, Some(&format!("\u{2684} {}", kit.tr.t("ui-choice-random"))), false, LAYER);
        let lock = kit.button_ex(head, None, Some(&format!("\u{21BA} {}", kit.tr.t("ui-choice-lock"))), false, LAYER);
        let (die_tip, lock_tip) = (kit.tr.t("ui-choice-random-tip"), kit.tr.t("ui-choice-lock-tip"));
        kit.commands.entity(die).insert((Ctl::Die(key.clone()), Tooltip(die_tip)));
        kit.commands.entity(lock).insert((Ctl::Lock(key.clone()), Tooltip(lock_tip)));
        if !host {
            kit.commands.entity(die).insert(Disabled);
            kit.commands.entity(lock).insert(Disabled);
        }
        // the values
        match kind(&st.pack, decl) {
            Kind::Values => {
                let line = kit.node(row, Node { flex_wrap: FlexWrap::Wrap, column_gap: px(th.gap * 0.5), row_gap: px(th.gap * 0.5), ..default() });
                for i in 0..decl.options.len() as u32 {
                    let b = kit.button_ex(line, None, Some(&option_text(st, lang, decl, i)), false, LAYER);
                    let min = th.cell_min;
                    kit.commands.entity(b).insert(Ctl::Val(key.clone(), i)).entry::<Node>().and_modify(move |mut n| {
                        n.min_width = px(min);
                        n.flex_shrink = 0.0;
                    });
                    if !host {
                        kit.commands.entity(b).insert(Disabled);
                    }
                    first.get_or_insert(b);
                }
            }
            Kind::List => {
                let items: Vec<String> = (0..decl.options.len() as u32).map(|i| option_text(st, lang, decl, i)).collect();
                let (s, v) = kit.selector(row, "", LAYER, th.sel_w);
                kit.commands.entity(s).insert(Sel { key: key.clone(), items });
                kit.commands.entity(v).insert(Live::Sel(key.clone()));
                if !host {
                    kit.commands.entity(s).insert(Disabled);
                }
                first.get_or_insert(s);
            }
            Kind::Grid { vals, slots, .. } => {
                let names = st.pack.choice_info.get(key).and_then(|i| slot_names(&st.loc, i, lang, slots));
                let grid = kit.node(row, Node { flex_direction: FlexDirection::Column, row_gap: px(th.gap * 0.25), ..default() });
                let corner = th.grid_cell_w * 0.5;
                let head_row = kit.node(grid, Node { column_gap: px(th.gap * 0.25), align_items: AlignItems::Center, ..default() });
                kit.node(head_row, Node { width: px(corner), flex_shrink: 0.0, ..default() });
                for j in 0..slots {
                    let c = kit.node(head_row, Node { width: px(th.grid_cell_w), flex_shrink: 0.0, justify_content: JustifyContent::Center, ..default() });
                    let name = names.as_ref().map(|n| n[j].clone()).unwrap_or_else(|| kit.tr.ta("ui-choice-slot", vec![("n", TextArg::Int(j as i64 + 1))]));
                    kit.text(c, name, Style::Tiny, th.head_ink);
                }
                for v in &vals {
                    let r = kit.node(grid, Node { column_gap: px(th.gap * 0.25), align_items: AlignItems::Center, ..default() });
                    let l = kit.node(r, Node { width: px(corner), flex_shrink: 0.0, ..default() });
                    kit.text(l, item_text(&st.loc, lang, v), Style::Body, th.ink);
                    for j in 0..slots {
                        let ink = th.btn_ink;
                        let cell = kit.plate(Some(r), Look::Button, cut::CHIP, Node { width: px(th.grid_cell_w), flex_shrink: 0.0, padding: UiRect::axes(px(th.pad), px(th.gap * 0.5)), justify_content: JustifyContent::Center, align_items: AlignItems::Center, ..default() });
                        let mark = kit.text(cell, "\u{25CB}", Style::Num, ink);
                        kit.commands.entity(mark).insert(Live::Cell(key.clone(), j, v.clone()));
                        kit.commands.entity(cell).insert((
                            Hit,
                            Focusable { layer: LAYER },
                            Interact::default(),
                            Selected(false),
                            LookSet { normal: Look::Button, hover: Look::ButtonHover, down: Look::ButtonDown, on: Look::On },
                            InkSet { normal: ink, on: th.on_sel, disabled: th.ink_3 },
                            ControlLabel(mark),
                            Ctl::Cell(key.clone(), j, v.clone()),
                        ));
                        if !host {
                            kit.commands.entity(cell).insert(Disabled);
                        }
                        first.get_or_insert(cell);
                    }
                }
            }
        }
    }
    // footer
    let foot = kit.node(body, Node { column_gap: px(th.gap), align_items: AlignItems::Center, ..default() });
    for (key, ctl) in [("ui-choice-all-random", Ctl::AllRandom), ("ui-choice-all-default", Ctl::AllDefault)] {
        let b = kit.button_ex(foot, Some(key), None, false, LAYER);
        kit.commands.entity(b).insert(ctl);
        if !host {
            kit.commands.entity(b).insert(Disabled);
        }
    }
    kit.node(foot, Node { flex_grow: 1.0, ..default() });
    let close = kit.button_ex(foot, Some("ui-choice-close"), None, true, LAYER);
    kit.commands.entity(close).insert(Ctl::Close);
    focus.request = if host { first.or(Some(close)) } else { Some(close) };
}

/// Capture aid: `--ui-choices <mechanic key>` opens the window on that mechanic's choices once the run shows.
pub fn aid(st: Option<Res<Static>>, shown: Res<Shown>, mut ui: ResMut<ChoiceUi>, mut done: Local<bool>) {
    if *done {
        return;
    }
    let raw = crate::game::args::raw_args();
    let Some(key) = raw.iter().position(|a| a == "--ui-choices").and_then(|i| raw.get(i + 1)) else {
        *done = true;
        return;
    };
    let (Some(st), Some(_)) = (st, &shown.view) else { return };
    *done = true;
    let mech = st.defs.phases.iter().flat_map(|p| p.mechanics.iter()).find(|m| &m.key == key);
    ui.open = mech.and_then(|m| target_of(&st.defs.choices, &[m]));
}

/// The wheel scrolls the window's body; the control the keyboard moves to stays in view.
pub fn scroll(
    ui: Res<ChoiceUi>,
    drop: Res<DropState>,
    focus: Res<Focus>,
    mut wheel: MessageReader<MouseWheel>,
    mut areas: Query<(Entity, &mut ScrollPosition, &ComputedNode, &UiGlobalTransform), With<ChoiceScroll>>,
    nodes: Query<(&ComputedNode, &UiGlobalTransform)>,
    parents: Query<&ChildOf>,
    mut last: Local<Option<Entity>>,
) {
    let _cost = super::super::kit::Cost::start();
    let dy: f32 = wheel.read().map(|w| if w.unit == MouseScrollUnit::Line { w.y * 40.0 } else { w.y }).sum();
    if ui.open.is_none() {
        *last = None;
        return;
    }
    for (area, mut sp, n, tf) in &mut areas {
        let k = n.inverse_scale_factor();
        let max = ((n.content_size().y - n.size().y) * k).max(0.0);
        if dy != 0.0 && !drop.open {
            sp.y = (sp.y - dy).clamp(0.0, max);
        }
        if *last != focus.entity {
            *last = focus.entity;
            let Some(f) = focus.entity else { continue };
            // only a control inside the body
            let mut up = Some(f);
            let mut inside = false;
            while let Some(e) = up {
                if e == area {
                    inside = true;
                    break;
                }
                up = parents.get(e).ok().map(|p| p.parent());
            }
            let Ok((fnode, ftf)) = nodes.get(f) else { continue };
            if !inside {
                continue;
            }
            let (fmin, fsize) = super::super::kit::input::rect_of(fnode, ftf);
            let (amin, asize) = super::super::kit::input::rect_of(n, tf);
            let over = (amin.y + 4.0) - fmin.y;
            let under = (fmin.y + fsize.y) - (amin.y + asize.y - 4.0);
            if over > 0.0 {
                sp.y = (sp.y - over).max(0.0);
            } else if under > 0.0 {
                sp.y = (sp.y + under).min(max);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_session::HostCtl;

    fn tea() -> Option<(Pack, xivsim_sim_core::RunDefs)> {
        let pack = crate::game::load::load_native(concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/tea")).ok()?;
        let strat = pack.strats.keys().next()?.clone();
        let defs = pack.run_defs(&strat).ok()?;
        Some((pack, defs))
    }

    fn perms() -> Vec<Vec<String>> {
        let items: Vec<String> = ["t1", "t2", "h1", "h2"].iter().map(|s| s.to_string()).collect();
        xivsim_pack::choices::permutations(&items)
    }

    #[test]
    fn a_click_on_the_grid_swaps_the_two_slots() {
        let p = perms();
        let cur = 0; // t1 t2 h1 h2
        // h1 takes slot 0: h1 t2 t1 h2
        let i = assign(&p, cur, 0, "h1").unwrap();
        assert_eq!(p[i], ["h1", "t2", "t1", "h2"]);
        // already there: unchanged
        assert_eq!(assign(&p, cur, 0, "t1"), Some(cur));
        assert!(assign(&p, cur, 9, "t1").is_none());
        // an ordered pair: a value that is in neither slot replaces it
        let pairs = xivsim_pack::choices::ordered_pairs(&["m1", "m2", "r1", "r2"].iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let a = assign(&pairs, 0, 1, "r2").unwrap(); // (m1, m2) -> (m1, r2)
        assert_eq!(pairs[a], ["m1", "r2"]);
    }

    #[test]
    fn the_summary_counts_the_fixed_choices() {
        let Some((_, defs)) = tea() else { return };
        let ch = &defs.choices;
        let shown = Shown::default();
        let ui = ChoiceUi::default();
        let keys: Vec<String> = ch.iter().filter(|c| !c.hidden).take(4).map(|c| c.key.clone()).collect();
        let (fixed, total) = ui.summary(&shown, ch, &keys);
        assert_eq!(total, 4);
        assert_eq!(fixed, keys.iter().filter(|k| matches!(ch.iter().find(|c| &c.key == *k).unwrap().default, ChoiceSetting::Fixed(_))).count());
    }

    /// Fate Calibration beta (P4) has ten choices: open the window on it, change two, close: the state changed, the
    /// host got both, and nothing else was touched.
    #[test]
    fn fate_calibration_beta_two_choices_changed_then_closed() {
        let Some((pack, defs)) = tea() else { return };
        let phase = defs.phases.last().expect("P4");
        let m = phase.mechanics.iter().find(|m| m.key == "fate_calibration_beta").expect("mechanic");
        let target = target_of(&defs.choices, &[m]).expect("choices");
        assert!(target.keys.len() > 3, "more than three choices: {:?}", target.keys);
        let mut ui = ChoiceUi { open: Some(target.clone()), ..default() };
        let mut outbox = Outbox::default();
        let shown = Shown::default();
        let (a, b) = (target.keys[0].clone(), target.keys[1].clone());
        let before = (ui.setting(&shown, &defs.choices, &a), ui.setting(&shown, &defs.choices, &b));
        ui.set(&mut outbox, &a, ChoiceSetting::Fixed(2), false);
        ui.set(&mut outbox, &b, ChoiceSetting::Fixed(1), true);
        ui.open = None;
        // the settings survive the window
        assert_eq!(ui.setting(&shown, &defs.choices, &a), ChoiceSetting::Fixed(2));
        assert_eq!(ui.setting(&shown, &defs.choices, &b), ChoiceSetting::Fixed(1));
        assert!(ui.kept(&b) && !ui.kept(&a));
        assert_ne!((ui.setting(&shown, &defs.choices, &a), ui.setting(&shown, &defs.choices, &b)), before);
        let sent: Vec<_> = outbox.ctl.iter().filter_map(|c| if let HostCtl::SetChoice { key, setting } = c { Some((key.clone(), *setting)) } else { None }).collect();
        assert_eq!(sent, vec![(a, ChoiceSetting::Fixed(2)), (b, ChoiceSetting::Fixed(1))]);
        // a pack role choice is buttons; the P3 permutations are grids; the combinations are a list
        let k = |key: &str| kind(&pack, defs.choices.iter().find(|c| c.key == key).unwrap());
        assert_eq!(k("p4_beta_lb"), Kind::Values);
        assert!(matches!(k("p3_stasis_sup"), Kind::Grid { slots: 4, .. }));
        assert!(matches!(k("p3_inc_dps"), Kind::Grid { slots: 2, .. }));
        assert_eq!(k("p3_inc_tethers"), Kind::List);
    }

    #[test]
    fn retry_draws_again_only_while_a_choice_is_random() {
        let Some((_, defs)) = tea() else { return };
        let mut shown = Shown::default();
        assert!(any_random(&shown, &defs.choices), "the pack's defaults leave dice");
        // everything fixed by the lobby: the same attempt again
        let mut req = xivsim_session::RunRequest::new("tea", xivsim_sim_core::RunMode::FullPull, "x");
        for c in &defs.choices {
            req.choices.insert(c.key.clone(), ChoiceSetting::Fixed(0));
        }
        shown.next = Some(req);
        assert!(!any_random(&shown, &defs.choices));
        let mut outbox = Outbox::default();
        retry(&mut outbox, None, &shown);
        assert!(matches!(outbox.ctl[0], HostCtl::Retry { new_seed: false, keep_log: false }));
    }
}
