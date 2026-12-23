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
use xivsim_pack::{AxisOn, ChoiceInfo, ItemLabel, Pack};
use xivsim_session::HostCtl;
use xivsim_sim_core::{ChoiceDecl, ChoiceSetting, MechanicDef, Slot, Text as Msg, TextArg};

use super::super::kit::gfx::GameGfx;
use super::super::kit::input::{Disabled, Focus, Hit};
use super::super::kit::slider::Checkbox;
use super::super::kit::text::Style;
use super::super::kit::widgets::{Selected, Title, Tooltip};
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
        self.override_for(shown, key)
            .or_else(|| choices.iter().find(|c| c.key == key).map(|c| c.default))
            .unwrap_or(ChoiceSetting::Random)
    }

    fn override_for(&self, shown: &Shown, key: &str) -> Option<ChoiceSetting> {
        self.pending
            .get(key)
            .or_else(|| shown.next.as_ref().and_then(|r| r.choices.get(key)))
            .or_else(|| shown.config.as_ref().and_then(|c| c.choices.get(key)))
            .copied()
    }

    /// The strip displays only how many choices are fixed. Its caller already has each declaration.
    pub(super) fn fixed(&self, shown: &Shown, choice: &ChoiceDecl) -> bool {
        matches!(self.override_for(shown, &choice.key).unwrap_or(choice.default), ChoiceSetting::Fixed(_))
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

/// Setting the attempt IN PROGRESS runs with: the run's own configuration (every client has it, the host's lobby may
/// already say something else for the next attempt), else the pack's default.
pub fn running_setting(shown: &Shown, choices: &[ChoiceDecl], key: &str) -> ChoiceSetting {
    shown.config.as_ref().and_then(|c| c.choices.get(key)).copied().or_else(|| choices.iter().find(|c| c.key == key).map(|c| c.default)).unwrap_or(ChoiceSetting::Random)
}

/// The value the attempt in progress has for a choice: what it drew, else the value it is fixed to (the draw takes it
/// when the mechanic comes); None while the dice have not rolled.
pub fn now_value(running: ChoiceSetting, resolved: Option<u32>) -> Option<u32> {
    resolved.or(match running {
        ChoiceSetting::Fixed(i) => Some(i),
        ChoiceSetting::Random => None,
    })
}

/// Does the attempt in progress go another way than what is set for the next one? (a fixed value the attempt does not
/// have, or a die where the attempt is fixed): the choice then says both, and the window offers a retry.
pub fn differs(next: ChoiceSetting, running: ChoiceSetting, resolved: Option<u32>) -> bool {
    match next {
        ChoiceSetting::Fixed(i) => now_value(running, resolved) != Some(i),
        ChoiceSetting::Random => matches!(running, ChoiceSetting::Fixed(_)),
    }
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

/// The choices shown as ONE roles x ranks grid with `key` (`numbers_grid` in the pack): `key` and its rank choices, when all
/// of them are in the window; else `key` alone.
fn group(pack: &Pack, key: &str, keys: &[String]) -> Vec<String> {
    match pack.choice_info.get(key).and_then(|i| i.numbers.as_ref()) {
        Some(n) if n.ranks.iter().all(|r| keys.contains(r)) => std::iter::once(key.to_string()).chain(n.ranks.iter().cloned()).collect(),
        _ => vec![key.to_string()],
    }
}

/// Is the option `i` of `key` the one a choice it must differ from (`differs_from`) is fixed to?
fn taken(pack: &Pack, setting: &dyn Fn(&str) -> ChoiceSetting, key: &str, i: u32) -> bool {
    xivsim_pack::differs_peers(&pack.choice_info, key).iter().any(|p| setting(p) == ChoiceSetting::Fixed(i))
}

/// Is `key` one of the rank choices a numbers grid of the window swallows?
fn is_swallowed(pack: &Pack, key: &str, keys: &[String]) -> bool {
    keys.iter().any(|k| k != key && group(pack, k, keys).len() > 1 && pack.choice_info.get(k).and_then(|i| i.numbers.as_ref()).is_some_and(|n| n.ranks.iter().any(|r| r == key)))
}

/// The rank of each role (in `Slot::ALL` order) for the options `opts` of the choices of a numbers grid (the roles holding
/// the first ranks, the order of those ranks, then the order of the others, the roles of each group in role order).
pub fn numbers_of(pack: &Pack, key: &str, opts: &[usize]) -> Option<Vec<usize>> {
    let info = pack.choice_info.get(key)?;
    let ranks = &info.numbers.as_ref()?.ranks;
    if opts.len() != ranks.len() + 1 {
        return None;
    }
    let first = info.items.get(opts[0])?;
    let orders: Vec<&Vec<String>> = ranks.iter().zip(&opts[1..]).map(|(r, o)| pack.choice_info.get(r)?.items.get(*o)).collect::<Option<_>>()?;
    let mut rest = 0;
    let mut out = Vec::new();
    for s in Slot::ALL {
        match first.iter().position(|r| r == s.key()) {
            Some(j) => out.push(orders[0].get(j)?.parse().ok()?),
            None => {
                out.push(orders[1].get(rest)?.parse().ok()?);
                rest += 1;
            }
        }
    }
    Some(out)
}

/// The options of the choices of a numbers grid that give each role (in `Slot::ALL` order) its rank: the inverse of [`numbers_of`].
pub fn numbers_options(pack: &Pack, key: &str, nums: &[usize]) -> Option<Vec<usize>> {
    let info = pack.choice_info.get(key)?;
    let ranks = &info.numbers.as_ref()?.ranks;
    let k = info.items.first()?.len();
    let roles = |low: bool| -> Vec<(String, usize)> { Slot::ALL.iter().zip(nums).filter(|(_, n)| (**n <= k) == low).map(|(s, n)| (s.key().to_string(), *n)).collect() };
    let (low, high) = (roles(true), roles(false));
    let first = info.items.iter().position(|t| t.iter().eq(low.iter().map(|(r, _)| r)))?;
    let order = |r: &String, g: &[(String, usize)]| pack.choice_info.get(r)?.items.iter().position(|t| t.iter().eq(g.iter().map(|(_, n)| n.to_string()).collect::<Vec<_>>().iter()));
    Some(vec![first, order(ranks.first()?, &low)?, order(ranks.get(1)?, &high)?])
}

/// The options after a click on the cell (role index, rank) of a numbers grid: the role takes the rank and the role that
/// held it takes the rank the role leaves.
pub fn numbers_click(pack: &Pack, key: &str, cur: &[usize], role: usize, rank: usize) -> Option<Vec<usize>> {
    let mut nums = numbers_of(pack, key, cur)?;
    let holder = nums.iter().position(|n| *n == rank)?;
    if role >= nums.len() {
        return None;
    }
    nums.swap(role, holder);
    numbers_options(pack, key, &nums)
}

/// The ranks of a numbers grid as a line, by rank: "1 MT · 2 H1 ...".
fn numbers_text(loc: &Localizer, lang: &str, nums: &[usize]) -> String {
    let mut by_rank: Vec<(usize, &str)> = nums.iter().copied().zip(Slot::ALL.iter().map(|s| s.key())).collect();
    by_rank.sort();
    by_rank.iter().map(|(n, r)| format!("{n} {}", item_text(loc, lang, r))).collect::<Vec<_>>().join(" \u{B7} ")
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

/// The roles the ranks (the items 1..n) of a choice stand for now, when the pack says so (`axis_from`, `axis_on =
/// "items"`): what its parents are set to, else what this attempt drew for them. None when a parent has no value yet.
fn rank_roles(pack: &Pack, key: &str, value: &dyn Fn(&str) -> Option<usize>) -> Option<Vec<String>> {
    let on = pack.choice_info.get(key)?.axis.as_ref()?.on;
    if on != AxisOn::Items {
        return None;
    }
    xivsim_pack::axis_roles(&pack.choice_info, key, value)
}

/// What labels one head of a grid: the position of a slot (a column) or a value (a row), by its role when the pack names
/// the roles of the axis and the choices it depends on have a value, else `fallback`.
fn head_text(loc: &Localizer, lang: &str, roles: Option<&[String]>, slot: Option<usize>, item: &str, fallback: &str) -> String {
    let at = match slot {
        Some(j) => Some(j),
        None => item.parse::<usize>().ok().and_then(|r| r.checked_sub(1)),
    };
    match at.and_then(|i| roles?.get(i)) {
        Some(role) => item_text(loc, lang, role),
        None => fallback.to_string(),
    }
}

/// Label of the value `i` of a choice (a value no draw gives, only a hand, is marked); `roles`: see [`rank_roles`].
fn option_text(st: &Static, lang: &str, decl: &ChoiceDecl, i: u32, roles: Option<&[String]>) -> String {
    let l = roles
        .and_then(|r| st.loc.generated_label_in(lang, &decl.key, i as usize, Some(r)))
        .or_else(|| st.loc.option_label(&st.pack, lang, &decl.key, i as usize))
        .unwrap_or_else(|| format!("{i}"));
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
fn current_text(kit_tr: &super::super::kit::Tr, st: &Static, lang: &str, decl: &ChoiceDecl, setting: ChoiceSetting, kept: bool, running: ChoiceSetting, resolved: Option<u32>, roles: Option<&[String]>) -> String {
    let arg = |i: u32| vec![("v", TextArg::Raw(option_text(st, lang, decl, i, roles)))];
    // the attempt in progress is not going where the next one will: both are said (never only the next one)
    if differs(setting, running, resolved) {
        let now = match now_value(running, resolved) {
            Some(v) => option_text(st, lang, decl, v, roles),
            None => kit_tr.t("ui-choice-now-undrawn"),
        };
        let next = match setting {
            ChoiceSetting::Random => kit_tr.t("ui-choice-next-random"),
            ChoiceSetting::Fixed(i) if kept => kit_tr.ta("ui-choice-next-kept", arg(i)),
            ChoiceSetting::Fixed(i) => kit_tr.ta("ui-choice-next-fixed", arg(i)),
        };
        return kit_tr.ta("ui-choice-cur-differs", vec![("now", TextArg::Raw(now)), ("next", TextArg::Raw(next))]);
    }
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
    /// cell of a numbers grid: its choice, role index (`Slot::ALL` order), rank
    Num(String, usize, usize),
    AllRandom,
    AllDefault,
    /// retry now, with what is set for the next attempt (shown only while the attempt in progress differs from it)
    Retry,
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
    /// the current value of a numbers grid (its choice and the rank choices it swallows)
    Nums(String),
    /// a head of a grid named by a role of the choice's axis: (choice, slot or None for a row, row value, text without roles)
    Head(String, Option<usize>, String, String),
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
    (mut sels, mut selected, mut lives, mut boxes, vals, mut retry_btns): (Query<(&Sel, &mut Choices)>, Query<(&Ctl, &mut Selected)>, Query<(&Live, &mut Text)>, Query<(&Ctl, &mut Checkbox)>, Query<(Entity, &Ctl, Has<Disabled>)>, Query<(&Ctl, &mut Node)>),
    mut outbox: ResMut<Outbox>,
    mut focus: ResMut<Focus>,
    mut gfx: ResMut<GameGfx>,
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
        if *c == Ctl::Retry {
            // the window stays open: the fresh attempt shows the choices as they are now
            retry(&mut outbox, Some(&*st), &shown);
            continue;
        }
        match c.clone() {
            Ctl::Die(k) => {
                for g in group(&st.pack, &k, &keys) {
                    ui.set(&mut outbox, &g, ChoiceSetting::Random, false);
                }
            }
            Ctl::Lock(k) => {
                let g = group(&st.pack, &k, &keys);
                let all_kept = g.iter().all(|x| ui.kept(x) && matches!(ui.setting(&shown, defs, x), ChoiceSetting::Fixed(_)));
                for x in &g {
                    match (ui.setting(&shown, defs, x), all_kept) {
                        (_, true) => ui.set(&mut outbox, x, ChoiceSetting::Random, false),
                        (ChoiceSetting::Fixed(i), false) => ui.set(&mut outbox, x, ChoiceSetting::Fixed(i), true),
                        (ChoiceSetting::Random, false) => {
                            let i = base_option(ChoiceSetting::Random, resolved(x), default_of(x)) as u32;
                            // the draw of this attempt may be what the other choice is fixed to: no lock then
                            if taken(&st.pack, &|y: &str| ui.setting(&shown, defs, y), x, i) {
                                continue;
                            }
                            ui.set(&mut outbox, x, ChoiceSetting::Fixed(i), true)
                        }
                    }
                }
            }
            Ctl::Num(k, role, rank) => {
                let g = group(&st.pack, &k, &keys);
                let cur: Vec<usize> = g.iter().map(|x| base_option(ui.setting(&shown, defs, x), resolved(x), default_of(x))).collect();
                if let Some(next) = numbers_click(&st.pack, &k, &cur, role, rank) {
                    for (x, i) in g.iter().zip(next) {
                        ui.set(&mut outbox, x, ChoiceSetting::Fixed(i as u32), true);
                    }
                }
            }
            // a value set by hand is kept from one attempt to the next: the lock goes on with it
            Ctl::Val(k, i) => ui.set(&mut outbox, &k, ChoiceSetting::Fixed(i), true),
            Ctl::Cell(k, pos, item) => {
                if let Some(tuples) = st.pack.choice_info.get(&k).map(|c| &c.items) {
                    let cur = base_option(ui.setting(&shown, defs, &k), resolved(&k), default_of(&k));
                    if let Some(i) = assign(tuples, cur, pos, &item) {
                        ui.set(&mut outbox, &k, ChoiceSetting::Fixed(i as u32), true);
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
            Ctl::Retry | Ctl::Close => {}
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
            ui.set(&mut outbox, &k, ChoiceSetting::Fixed(i as u32), true);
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
            build(&mut kit, &mut focus, &mut gfx, &st, &t, &l, h);
        }
    }
    if ui.open.is_none() {
        return;
    }

    // what the controls say now
    for (c, mut s) in &mut selected {
        let on = match c {
            Ctl::Die(k) => group(&st.pack, k, &keys).iter().all(|x| ui.setting(&shown, defs, x) == ChoiceSetting::Random),
            Ctl::Lock(k) => group(&st.pack, k, &keys).iter().all(|x| ui.kept(x) && matches!(ui.setting(&shown, defs, x), ChoiceSetting::Fixed(_))),
            Ctl::Val(k, i) => ui.setting(&shown, defs, k) == ChoiceSetting::Fixed(*i),
            _ => continue,
        };
        if s.0 != on {
            s.0 = on;
        }
    }
    // the check boxes of the grids show what is set (a click flips a box by itself: this puts it back to the setting)
    // a value another choice fixed to the same thing cannot be fixed (`differs_from`): its button is greyed out
    if host {
        for (e, c, off) in &vals {
            let Ctl::Val(k, i) = c else { continue };
            let clash = taken(&st.pack, &|x: &str| ui.setting(&shown, defs, x), k, *i);
            if clash && !off {
                kit.commands.entity(e).insert(Disabled);
            } else if !clash && off {
                kit.commands.entity(e).remove::<Disabled>();
            }
        }
    }
    // (a choice left to chance shows what this attempt drew)
    let drawn = |k: &str| match ui.setting(&shown, defs, k) {
        ChoiceSetting::Random => resolved(k).map(ChoiceSetting::Fixed).unwrap_or(ChoiceSetting::Random),
        s => s,
    };
    for (c, mut b) in &mut boxes {
        let on = match c {
            Ctl::Cell(k, pos, item) => cell_on(&st.pack, drawn(k), k, *pos, item),
            Ctl::Num(k, role, rank) => {
                let g = group(&st.pack, k, &keys);
                let opts: Vec<usize> = g.iter().filter_map(|x| if let ChoiceSetting::Fixed(i) = drawn(x) { Some(i as usize) } else { None }).collect();
                opts.len() == g.len() && numbers_of(&st.pack, k, &opts).is_some_and(|n| n.get(*role) == Some(rank))
            }
            _ => continue,
        };
        if b.on != on {
            b.on = on;
        }
    }
    // the option each choice has now (what is set, else what this attempt drew): the roles the axes stand for follow it
    let value = |k: &str| match ui.setting(&shown, defs, k) {
        ChoiceSetting::Fixed(i) => Some(i as usize),
        ChoiceSetting::Random => resolved(k).map(|r| r as usize),
    };
    // the "retry with this choice" button shows while a choice of the window goes another way in the attempt in progress
    let gap = keys.iter().any(|k| differs(ui.setting(&shown, defs, k), running_setting(&shown, defs, k), resolved(k)));
    let want_display = if gap && host { Display::Flex } else { Display::None };
    for (c, mut n) in &mut retry_btns {
        if *c == Ctl::Retry && n.display != want_display {
            n.display = want_display;
        }
    }
    for (l, mut t) in &mut lives {
        let s = match l {
            Live::Cur(k) | Live::Sel(k) => {
                let Some(decl) = defs.iter().find(|c| &c.key == k) else { continue };
                let roles = rank_roles(&st.pack, k, &value);
                current_text(&kit.tr, &st, &lang, decl, ui.setting(&shown, defs, k), ui.kept(k), running_setting(&shown, defs, k), resolved(k), roles.as_deref())
            }
            Live::Head(k, slot, item, fallback) => {
                let roles = xivsim_pack::axis_roles(&st.pack.choice_info, k, &value);
                head_text(&st.loc, &lang, roles.as_deref(), *slot, item, fallback)
            }
            Live::Nums(k) => {
                let g = group(&st.pack, k, &keys);
                let settings: Vec<ChoiceSetting> = g.iter().map(|x| ui.setting(&shown, defs, x)).collect();
                let opts: Vec<usize> = g.iter().zip(&settings).map(|(x, s)| base_option(*s, resolved(x), default_of(x))).collect();
                let v = numbers_of(&st.pack, k, &opts).map(|n| numbers_text(&st.loc, &lang, &n)).unwrap_or_default();
                let arg = vec![("v", TextArg::Raw(v))];
                let running: Vec<ChoiceSetting> = g.iter().map(|x| running_setting(&shown, defs, x)).collect();
                if g.iter().zip(&settings).zip(&running).any(|((x, s), r)| differs(*s, *r, resolved(x))) {
                    // what the attempt in progress has (its draws, else its fixed values), and the ranks of the next one
                    let now: Option<Vec<usize>> = g.iter().zip(&running).map(|(x, r)| now_value(*r, resolved(x)).map(|v| v as usize)).collect();
                    let now = match now.and_then(|o| numbers_of(&st.pack, k, &o)) {
                        Some(n) => numbers_text(&st.loc, &lang, &n),
                        None => kit.tr.t("ui-choice-now-undrawn"),
                    };
                    let next = match settings.iter().all(|s| matches!(s, ChoiceSetting::Fixed(_))) {
                        false => kit.tr.t("ui-choice-next-random"),
                        true if g.iter().all(|x| ui.kept(x)) => kit.tr.ta("ui-choice-next-kept", arg),
                        true => kit.tr.ta("ui-choice-next-fixed", arg),
                    };
                    kit.tr.ta("ui-choice-cur-differs", vec![("now", TextArg::Raw(now)), ("next", TextArg::Raw(next))])
                } else if !settings.iter().any(|s| matches!(s, ChoiceSetting::Fixed(_))) {
                    if g.iter().all(|x| resolved(x).is_some()) { kit.tr.ta("ui-choice-cur-random-now", arg) } else { kit.tr.t("ui-choice-cur-random") }
                } else if g.iter().all(|x| ui.kept(x) && matches!(ui.setting(&shown, defs, x), ChoiceSetting::Fixed(_))) {
                    kit.tr.ta("ui-choice-cur-kept", arg)
                } else {
                    kit.tr.ta("ui-choice-cur-fixed", arg)
                }
            }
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
        // a list whose ranks stand for roles says them
        let items = match (rank_roles(&st.pack, &s.key, &value), defs.iter().find(|d| d.key == s.key)) {
            (Some(roles), Some(decl)) => (0..decl.options.len() as u32).map(|i| option_text(&st, &lang, decl, i, Some(&roles))).collect(),
            _ => s.items.clone(),
        };
        Choices::set(&mut c, items, cur);
    }
}

/// A head of a grid: its text, and what keeps it up to date when it is named by roles.
struct Head {
    text: String,
    live: Option<Live>,
}

/// A grid of check boxes: `cols` heads over the columns, `rows` heads at the left, a check box per cell carrying
/// `ctl(row, col)`. The columns are as wide as a check box, or as a short head wrapped on a few lines when a column is
/// named with words (`short_heads`: the heads are roles, said by `Live::Head` once they are known, so no room for words).
fn build_grid(kit: &mut Kit, parent: Entity, cols: Vec<Head>, rows: Vec<Head>, short_heads: bool, ctl: &dyn Fn(usize, usize) -> Ctl, host: bool, first: &mut Option<Entity>) {
    let th = kit.theme.clone();
    let long = |h: &[Head]| h.iter().any(|h| h.text.chars().count() > 4);
    let col_w = if !short_heads && long(&cols) { th.grid_cell_w * 0.7 } else { 36.0 };
    let corner = if long(&rows) { th.grid_cell_w * 0.5 } else { 30.0 };
    let gap = px(th.gap * 0.25);
    let n_cols = cols.len();
    let grid =kit.node(parent, Node { flex_direction: FlexDirection::Column, row_gap: gap, ..default() });
    let head_row = kit.node(grid, Node { column_gap: gap, align_items: AlignItems::FlexEnd, padding: UiRect::bottom(px(th.gap * 0.5)), flex_shrink: 0.0, ..default() });
    kit.node(head_row, Node { width: px(corner), flex_shrink: 0.0, ..default() });
    for h in cols {
        let c = kit.node(head_row, Node { width: px(col_w), flex_shrink: 0.0, justify_content: JustifyContent::Center, ..default() });
        let t = kit.text(c, h.text, Style::Tiny, th.head_ink);
        // the head is as wide as its column (a text whose width is left to its content has none to wrap or centre in once
        // the game's fonts draw it: the bitmap would start at the middle of the column, and a long head never wraps)
        kit.commands.entity(t).insert(TextLayout::justify(Justify::Center)).entry::<Node>().and_modify(|mut n| n.width = percent(100));
        if let Some(l) = h.live {
            kit.commands.entity(t).insert(l);
        }
    }
    for (r, h) in rows.into_iter().enumerate() {
        let line = kit.node(grid, Node { column_gap: gap, align_items: AlignItems::Center, ..default() });
        let l = kit.node(line, Node { width: px(corner), flex_shrink: 0.0, ..default() });
        let t = kit.text(l, h.text, Style::Body, th.ink);
        if let Some(live) = h.live {
            kit.commands.entity(t).insert(live);
        }
        for c in 0..n_cols {
            let cell = kit.node(line, Node { width: px(col_w), flex_shrink: 0.0, justify_content: JustifyContent::Center, ..default() });
            let b = kit.checkbox(cell, false, LAYER);
            kit.commands.entity(b).insert(ctl(r, c));
            if !host {
                kit.commands.entity(b).insert(Disabled);
            }
            first.get_or_insert(b);
        }
    }
}

/// Spawns the window.
fn build(kit: &mut Kit, focus: &mut Focus, gfx: &mut GameGfx, st: &Static, target: &Target, lang: &str, host: bool) {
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
        // the rank choices of a numbers grid are part of its grid
        if is_swallowed(&st.pack, key, &target.keys) {
            continue;
        }
        let numbers = (group(&st.pack, key, &target.keys).len() > 1).then(|| st.pack.choice_info.get(key).and_then(|i| i.numbers.clone())).flatten();
        let row =kit.node(scroll, Node { flex_direction: FlexDirection::Column, row_gap: px(th.gap * 0.5), padding: UiRect::axes(px(th.gap), px(th.gap * 0.75)), border: UiRect::bottom(px(1)), flex_shrink: 0.0, ..default() });
        kit.commands.entity(row).insert(BorderColor::all(th.rule_soft));
        // label, current value, die, lock
        let head = kit.node(row, Node { align_items: AlignItems::Center, column_gap: px(th.gap), ..default() });
        let text = kit.node(head, Node { flex_grow: 1.0, flex_basis: px(0), min_width: px(0), flex_wrap: FlexWrap::Wrap, align_items: AlignItems::Center, column_gap: px(th.gap), ..default() });
        kit.text(text, super::pack_text(st, lang, numbers.as_ref().map(|n| n.label.as_str()).unwrap_or(&decl.label)), Style::Body, th.ink);
        let cur = kit.text(text, "", Style::Num, th.accent_text);
        kit.commands.entity(cur).insert(if numbers.is_some() { Live::Nums(key.clone()) } else { Live::Cur(key.clone()) });
        // a text whose width is left to its content has no width to wrap in (with the game's fonts its layout probe is
        // 0 wide: the bitmap stays on one line and pushes the die and the lock out of the window; with the other
        // faces a long value runs under them): the value takes the room left in its zone, at least half of it, else
        // it goes under the label
        kit.commands.entity(cur).insert(TextLayout::default()).entry::<Node>().and_modify(|mut n| {
            n.flex_grow = 1.0;
            n.flex_basis = percent(50);
            n.min_width = px(0);
        });
        // the glyph before the word only where the theme's font draws it (the game's fonts have neither)
        let (die_g, lock_g) = (if gfx.draws(&th, Style::Button, '\u{2684}') { "\u{2684} " } else { "" }, if gfx.draws(&th, Style::Button, '\u{1F512}') { "\u{1F512} " } else { "" });
        // (U+1F512 is in the bundled Noto Sans Symbols 2, the fallback of the strike and base faces; U+21BA was in none of them)
        let die = kit.button_ex(head, None, Some(&format!("{die_g}{}", kit.tr.t("ui-choice-random"))), false, LAYER);
        let lock = kit.button_ex(head, None, Some(&format!("{lock_g}{}", kit.tr.t("ui-choice-lock"))), false, LAYER);
        let (die_tip, lock_tip) = (kit.tr.t("ui-choice-random-tip"), kit.tr.t("ui-choice-lock-tip"));
        kit.commands.entity(die).insert((Ctl::Die(key.clone()), Tooltip(die_tip)));
        kit.commands.entity(lock).insert((Ctl::Lock(key.clone()), Tooltip(lock_tip)));
        if !host {
            kit.commands.entity(die).insert(Disabled);
            kit.commands.entity(lock).insert(Disabled);
        }
        // the values
        if numbers.is_some() {
            // roles in columns, ranks in rows: one cell per (role, rank)
            let cols: Vec<Head> = Slot::ALL.iter().map(|s| Head { text: item_text(&st.loc, lang, s.key()), live: None }).collect();
            let ranks = group(&st.pack, key, &target.keys)[1..].iter().filter_map(|r| st.pack.choice_info.get(r)).flat_map(|i| i.items.first().cloned().unwrap_or_default()).collect::<Vec<String>>();
            let mut ranks: Vec<usize> = ranks.iter().filter_map(|r| r.parse().ok()).collect();
            ranks.sort();
            let rows: Vec<Head> = ranks.iter().map(|r| Head { text: r.to_string(), live: None }).collect();
            let (k, ranks) = (key.clone(), ranks.clone());
            build_grid(kit, row, cols, rows, false, &|r, c| Ctl::Num(k.clone(), c, ranks[r]), host, &mut first);
            continue;
        }
        match kind(&st.pack, decl) {
            Kind::Values => {
                let line = kit.node(row, Node { flex_wrap: FlexWrap::Wrap, column_gap: px(th.gap * 0.5), row_gap: px(th.gap * 0.5), ..default() });
                for i in 0..decl.options.len() as u32 {
                    let b = kit.button_ex(line, None, Some(&option_text(st, lang, decl, i, None)), false, LAYER);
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
                let items: Vec<String> = (0..decl.options.len() as u32).map(|i| option_text(st, lang, decl, i, None)).collect();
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
                // the roles of the axis label the columns or the rows, as the pack says
                let axis_on = st.pack.choice_info.get(key).and_then(|i| i.axis.as_ref()).map(|a| a.on);
                let cols: Vec<Head> = (0..slots)
                    .map(|j| {
                        let name = names.as_ref().map(|n| n[j].clone()).unwrap_or_else(|| kit.tr.ta("ui-choice-slot", vec![("n", TextArg::Int(j as i64 + 1))]));
                        let live = (axis_on == Some(AxisOn::Slots)).then(|| Live::Head(key.clone(), Some(j), String::new(), name.clone()));
                        Head { text: name, live }
                    })
                    .collect();
                let rows: Vec<Head> = vals
                    .iter()
                    .map(|v| {
                        let text = item_text(&st.loc, lang, v);
                        let live = (axis_on == Some(AxisOn::Items)).then(|| Live::Head(key.clone(), None, v.clone(), text.clone()));
                        Head { text, live }
                    })
                    .collect();
                let k = key.clone();
                build_grid(kit, row, cols, rows, axis_on == Some(AxisOn::Slots), &|r, c| Ctl::Cell(k.clone(), c, vals[r].clone()), host, &mut first);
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
    // retry with what is set now: only where the attempt in progress goes another way (the window shows it as it opens)
    let retry_btn = kit.button_ex(foot, Some("ui-choice-retry"), None, false, LAYER);
    let retry_tip = kit.tr.t("ui-choice-retry-tip");
    kit.commands.entity(retry_btn).insert((Ctl::Retry, Tooltip(retry_tip))).entry::<Node>().and_modify(|mut n| n.display = Display::None);
    if !host {
        kit.commands.entity(retry_btn).insert(Disabled);
    }
    kit.node(foot, Node { flex_grow: 1.0, ..default() });
    let close =kit.button_ex(foot, Some("ui-choice-close"), None, true, LAYER);
    kit.commands.entity(close).insert(Ctl::Close);
    focus.request = if host { first.or(Some(close)) } else { Some(close) };
}

/// Capture aid: `--ui-choices <mechanic key>` opens the window on that mechanic's choices once the run shows.
pub fn aid(st: Option<Res<Static>>, shown: Res<Shown>, mut ui: ResMut<ChoiceUi>, mut outbox: ResMut<Outbox>, mut done: Local<bool>) {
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
    // `--ui-choice-next <choice>=<option>`: sets a choice for the NEXT attempt, locked, as a click on its button would (the
    // attempt in progress keeps its own, `--choice`): the window then shows the two
    if let Some((k, v)) = raw.iter().position(|a| a == "--ui-choice-next").and_then(|i| raw.get(i + 1)).and_then(|s| s.split_once('=')) {
        if let Ok(v) = v.trim().parse::<u32>() {
            ui.set(&mut outbox, k, ChoiceSetting::Fixed(v), true);
        }
    }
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
    fn the_numbers_grid_is_a_permutation_of_eight_and_a_click_swaps_two_roles() {
        let Some((pack, _)) = tea() else { return };
        for key in ["p2_lc_low", "p3_wh_low"] {
            let n = pack.choice_info[key].numbers.clone().expect("numbers_grid");
            let sizes = [pack.choice_info[key].items.len(), pack.choice_info[&n.ranks[0]].items.len(), pack.choice_info[&n.ranks[1]].items.len()];
            assert_eq!(sizes[0] * sizes[1] * sizes[2], 40320, "70 x 24 x 24 = 8!");
            // every option triple gives a permutation of 1..8 and back (sampled over the whole space)
            for (a, b, c) in (0..sizes[0]).step_by(7).flat_map(|a| (0..sizes[1]).step_by(5).flat_map(move |b| (0..sizes[2]).step_by(11).map(move |c| (a, b, c)))) {
                let nums = numbers_of(&pack, key, &[a, b, c]).expect("numbers");
                let mut sorted = nums.clone();
                sorted.sort();
                assert_eq!(sorted, (1..=8).collect::<Vec<_>>());
                assert_eq!(numbers_options(&pack, key, &nums), Some(vec![a, b, c]));
            }
            // a click gives the role the rank and the holder the rank it leaves
            let cur = [3, 7, 12];
            let before = numbers_of(&pack, key, &cur).unwrap();
            for (role, rank) in [(0, 8), (5, 1), (7, 4), (2, before[2])] {
                let after = numbers_of(&pack, key, &numbers_click(&pack, key, &cur, role, rank).expect("click")).unwrap();
                assert_eq!(after[role], rank);
                let holder = before.iter().position(|n| *n == rank).unwrap();
                assert_eq!(after[holder], before[role]);
                assert_eq!(after.iter().zip(&before).filter(|(x, y)| x != y).count(), if holder == role { 0 } else { 2 });
            }
        }
    }

    #[test]
    fn a_value_the_other_choice_is_fixed_to_cannot_be_fixed() {
        let Some((pack, _)) = tea() else { return };
        let set = |a: ChoiceSetting| move |k: &str| if k == "p4_beta_db" { a } else { ChoiceSetting::Random };
        // both ways: the declared peer and the one declaring it
        assert!(taken(&pack, &set(ChoiceSetting::Fixed(3)), "p4_beta_lb", 3));
        assert!(!taken(&pack, &set(ChoiceSetting::Fixed(3)), "p4_beta_lb", 2));
        assert!(!taken(&pack, &set(ChoiceSetting::Random), "p4_beta_lb", 3));
        let set_lb = |k: &str| if k == "p4_beta_lb" { ChoiceSetting::Fixed(5) } else { ChoiceSetting::Random };
        assert!(taken(&pack, &set_lb, "p4_beta_db", 5));
        assert!(!taken(&pack, &set_lb, "p4_beta_light_ranks", 5));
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
    fn the_attempt_in_progress_is_compared_with_the_next_one() {
        use ChoiceSetting::{Fixed, Random};
        // drew Stack (1), the host locked Spread (0) for later: they differ
        assert!(differs(Fixed(0), Random, Some(1)));
        assert!(differs(Fixed(0), Fixed(1), Some(1)));
        // same value, whatever the way it came
        assert!(!differs(Fixed(1), Random, Some(1)));
        assert!(!differs(Fixed(1), Fixed(1), None));
        // not drawn yet: a fixed attempt has its value; a die has none, a next value is then another way
        assert_eq!(now_value(Fixed(2), None), Some(2));
        assert_eq!(now_value(Random, None), None);
        assert!(differs(Fixed(0), Random, None));
        assert!(!differs(Fixed(2), Fixed(2), None));
        // a die for the next one where the attempt is fixed differs; die and die, never
        assert!(differs(Random, Fixed(3), Some(3)));
        assert!(!differs(Random, Random, Some(3)));
        assert!(!differs(Random, Random, None));
    }

    #[test]
    fn the_running_setting_is_the_runs_not_the_lobbys() {
        let Some((_, defs)) = tea() else { return };
        let key = "p4_beta_lb";
        let mut shown = Shown::default();
        let default = defs.choices.iter().find(|c| c.key == key).unwrap().default;
        assert_eq!(running_setting(&shown, &defs.choices, key), default);
        let mut cfg = xivsim_sim_core::RunConfig::new(xivsim_sim_core::RunMode::FullPull, "x");
        cfg.choices.insert(key.to_string(), ChoiceSetting::Fixed(4));
        shown.config = Some(cfg);
        let mut next = xivsim_session::RunRequest::new("tea", xivsim_sim_core::RunMode::FullPull, "x");
        next.choices.insert(key.to_string(), ChoiceSetting::Fixed(2));
        shown.next = Some(next);
        // the lobby says 2 for the next attempt, the attempt in progress has 4
        assert_eq!(running_setting(&shown, &defs.choices, key), ChoiceSetting::Fixed(4));
        let ui = ChoiceUi::default();
        assert_eq!(ui.setting(&shown, &defs.choices, key), ChoiceSetting::Fixed(2));
        assert!(differs(ui.setting(&shown, &defs.choices, key), running_setting(&shown, &defs.choices, key), Some(4)));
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
