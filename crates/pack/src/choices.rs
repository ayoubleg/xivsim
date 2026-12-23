//! choices.toml (03 §3.4): declarations, the "roles" shorthand and generated options.

use xivsim_sim_core::{ChoiceDecl, ChoiceSetting, Slot};

use crate::diag::Diagnostic;
use crate::schema::{AxisFromToml, ChoiceToml, DefaultToml, ItemLabelToml, ItemsToml, OptionsToml};

/// Everything the UI and the scripts need about one choice beyond [`ChoiceDecl`].
#[derive(Clone, Debug, PartialEq)]
pub struct ChoiceInfo {
    pub key: String,
    /// Generated options: the item tuple of each option, enumerated once at load (read by `choice_items`, 02 §5.2).
    /// Empty for declared options.
    pub items: Vec<Vec<String>>,
    /// How the UI labels a generated option (03 §3.4).
    pub item_label: Option<ItemLabel>,
    /// The role each option stands for, when every option of a declared list is one (`role-short-t1`, `role-m2`...).
    pub option_roles: Vec<String>,
    /// Where the roles of the slots / ranks of this choice come from (`axis_from`).
    pub axis: Option<Axis>,
    /// Shown with its `ranks` choices as one roles x ranks grid (`numbers_grid`).
    pub numbers: Option<NumbersGrid>,
    /// The choice this one must differ from (`differs_from`), as declared (see [`differs_peers`] for both ways).
    pub differs: Option<String>,
}

/// The choices whose value `key` cannot take: the one it declares and the ones that declare it.
pub fn differs_peers<'a>(infos: &'a std::collections::BTreeMap<String, ChoiceInfo>, key: &'a str) -> Vec<&'a str> {
    let mut out: Vec<&str> = infos.get(key).and_then(|i| i.differs.as_deref()).into_iter().collect();
    out.extend(infos.values().filter(|i| i.differs.as_deref() == Some(key)).map(|i| i.key.as_str()));
    out
}

/// `differs_from` checks: the peer exists, has the same number of options, and the defaults do not clash.
pub fn check_differs(infos: &Infos, decls: &[ChoiceDecl]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (key, info) in infos {
        let Some(peer) = &info.differs else { continue };
        let (Some(a), Some(b)) = (decls.iter().find(|d| &d.key == key), decls.iter().find(|d| &d.key == peer)) else {
            out.push((key.clone(), format!("differs_from: unknown choice {peer:?}")));
            continue;
        };
        if peer == key || a.options != b.options || !info.items.is_empty() {
            out.push((key.clone(), format!("differs_from {peer:?}: the two choices need the same declared options")));
        } else if let (ChoiceSetting::Fixed(x), ChoiceSetting::Fixed(y)) = (a.default, b.default) {
            if x == y {
                out.push((key.clone(), format!("differs_from {peer:?}: both defaults are the option {x}")));
            }
        }
    }
    out
}

/// One attribution of the ranks 1..n to the roles, written as several choices.
#[derive(Clone, Debug, PartialEq)]
pub struct NumbersGrid {
    /// i18n key of the title
    pub label: String,
    /// the permutation choices: the ranks of the roles of the combination first, then those of the other roles
    pub ranks: Vec<String>,
}

/// The roles a choice's slots (the positions of its item tuples) or ranks (its items, 1..n) stand for.
#[derive(Clone, Debug, PartialEq)]
pub struct Axis {
    pub from: Vec<String>,
    pub rest: bool,
    pub on: AxisOn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AxisOn {
    /// the positions of each tuple
    Slots,
    /// the items themselves are ranks 1..n into the axis
    Items,
}

type Infos = std::collections::BTreeMap<String, ChoiceInfo>;

fn role_order(roles: &mut Vec<String>) {
    roles.sort_by_key(|r| Slot::from_key(r).map(|s| Slot::ALL.iter().position(|x| *x == s).unwrap_or(0)));
    roles.dedup();
}

/// The roles a choice designates for the option `value`: its role items (or its ranks into its own axis), or, for a
/// declared list whose options are roles, that role.
fn designated(infos: &Infos, key: &str, value: &dyn Fn(&str) -> Option<usize>, depth: u8) -> Option<Vec<String>> {
    let info = infos.get(key)?;
    let v = value(key)?;
    if info.items.is_empty() {
        return info.option_roles.get(v).map(|r| vec![r.clone()]);
    }
    let tuple = info.items.get(v)?;
    if info.axis.is_some() {
        let own = axis_roles_at(infos, key, value, depth + 1)?;
        tuple.iter().map(|r| own.get(r.parse::<usize>().ok()?.checked_sub(1)?).cloned()).collect()
    } else {
        tuple.iter().map(|r| Slot::from_key(r).map(|_| r.clone())).collect()
    }
}

fn axis_roles_at(infos: &Infos, key: &str, value: &dyn Fn(&str) -> Option<usize>, depth: u8) -> Option<Vec<String>> {
    if depth > 8 {
        return None;
    }
    let axis = infos.get(key)?.axis.as_ref()?;
    let mut set: Vec<String> = Vec::new();
    for p in &axis.from {
        set.extend(designated(infos, p, value, depth)?);
    }
    let mut roles = if axis.rest {
        let universe = axis.from.first().and_then(|p| axis_roles_at(infos, p, value, depth + 1)).unwrap_or_else(role_keys);
        universe.into_iter().filter(|r| !set.contains(r)).collect()
    } else {
        set
    };
    role_order(&mut roles);
    Some(roles)
}

/// The roles (in role order) the axis of choice `key` stands for now, `value(choice)` being the option each choice has
/// (the setting, or the draw of the attempt). None when the choice has no axis or a parent has no value.
pub fn axis_roles(infos: &Infos, key: &str, value: &dyn Fn(&str) -> Option<usize>) -> Option<Vec<String>> {
    axis_roles_at(infos, key, value, 0)
}

/// How many roles the axis of `key` has (it does not depend on the values), None when a parent is unknown.
fn axis_len(infos: &Infos, key: &str, depth: u8) -> Option<usize> {
    if depth > 8 {
        return None;
    }
    let axis = infos.get(key)?.axis.as_ref()?;
    let mut n = 0;
    for p in &axis.from {
        let i = infos.get(p)?;
        n += if i.items.is_empty() { 1 } else { i.items[0].len() };
    }
    if axis.rest {
        let universe = match axis.from.first().filter(|p| infos.get(*p).is_some_and(|i| i.axis.is_some())) {
            Some(p) => axis_len(infos, p, depth + 1)?,
            None => Slot::ALL.len(),
        };
        universe.checked_sub(n)
    } else {
        Some(n)
    }
}

/// Problems of the `axis_from` declarations (C002): unknown or cyclic parents, an axis that does not fit the slots or the
/// ranks of the choice. Messages by choice key.
pub fn check_axes(infos: &Infos) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (key, info) in infos {
        let Some(axis) = &info.axis else { continue };
        let bad = |m: String| (key.clone(), format!("choice {key}: {m}"));
        if let Some(p) = axis.from.iter().find(|p| !infos.contains_key(*p)) {
            out.push(bad(format!("axis_from {p:?} is not a choice of the pack")));
            continue;
        }
        // acyclic: following the axes upwards ends
        let mut seen: Vec<String> = Vec::new();
        let mut stack: Vec<String> = axis.from.clone();
        let mut cyclic = false;
        while let Some(p) = stack.pop() {
            if p == *key {
                cyclic = true;
                break;
            }
            if seen.contains(&p) {
                continue;
            }
            seen.push(p.clone());
            if let Some(a) = infos.get(&p).and_then(|i| i.axis.as_ref()) {
                stack.extend(a.from.iter().cloned());
            }
        }
        if cyclic {
            out.push(bad("axis_from goes round in a circle".to_string()));
            continue;
        }
        for p in &axis.from {
            let i = &infos[p];
            let roles_ok = if i.items.is_empty() {
                !i.option_roles.is_empty()
            } else if i.axis.is_some() {
                true
            } else {
                i.items.iter().flatten().all(|r| Slot::from_key(r).is_some())
            };
            if !roles_ok {
                out.push(bad(format!("axis_from {p:?} designates no roles (role items, ranks into its own axis, or role options)")));
            }
        }
        let Some(len) = axis_len(infos, key, 0) else {
            out.push(bad("axis_from: the axis has no size".to_string()));
            continue;
        };
        let want = match axis.on {
            AxisOn::Slots => info.items.first().map(|t| t.len()),
            AxisOn::Items => {
                let mut vals: Vec<&String> = info.items.iter().flatten().collect();
                vals.sort();
                vals.dedup();
                let ranks = (1..=vals.len()).all(|r| vals.iter().any(|v| **v == r.to_string()));
                ranks.then_some(vals.len())
            }
        };
        match want {
            Some(w) if w == len => {}
            Some(w) => out.push(bad(format!("the axis has {len} roles but the choice has {w} {}", if axis.on == AxisOn::Slots { "slots" } else { "ranks" }))),
            None => out.push(bad("axis_from is for generated options (slots = the positions of the tuples; items = ranks 1..n)".to_string())),
        }
    }
    out
}

/// `numbers_grid` checks: the choice holds roles (a combination of k of the eight), `ranks` are two permutation choices
/// (of 1..k, then of k+1..n) and together they number every role once.
pub fn check_numbers(infos: &Infos) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (key, info) in infos {
        let Some(n) = &info.numbers else { continue };
        let mut bad = |m: String| out.push((key.clone(), format!("numbers_grid: {m}")));
        let roles_ok = !info.items.is_empty() && info.items.iter().flatten().all(|r| Slot::from_key(r).is_some());
        if !roles_ok {
            bad("the choice must be a generated list of roles".to_string());
            continue;
        }
        let k = info.items[0].len();
        let total = Slot::ALL.len();
        if n.ranks.len() != 2 {
            bad("`ranks` needs two permutation choices".to_string());
            continue;
        }
        for (i, r) in n.ranks.iter().enumerate() {
            let want = if i == 0 { k } else { total - k };
            let first = if i == 0 { 1 } else { k + 1 };
            let ok = infos.get(r).is_some_and(|ri| {
                let mut vals: Vec<usize> = ri.items.first().map(|t| t.iter().filter_map(|x| x.parse().ok()).collect()).unwrap_or_default();
                vals.sort();
                ri.items.first().is_some_and(|t| t.len() == want) && vals == (first..first + want).collect::<Vec<_>>()
            });
            if !ok {
                bad(format!("{r:?} must be a permutation of the ranks {first} to {}", first + want - 1));
            }
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub enum ItemLabel {
    /// items labelled one by one (`item` = "role" | "role-short" | "raw") and joined with `join`
    Join { join: String, item: String },
    /// one message receiving the items as `$a`, `$b`, ...
    Message { key: String },
}

fn role_keys() -> Vec<String> {
    Slot::ALL.iter().map(|s| s.key().to_string()).collect()
}

fn items_of(i: &ItemsToml) -> Result<Vec<String>, String> {
    match i {
        ItemsToml::Word(w) if w == "roles" => Ok(role_keys()),
        ItemsToml::Word(w) => Err(format!("unknown item list {w:?} (expected \"roles\" or an array)")),
        ItemsToml::List(l) => Ok(l.clone()),
    }
}

/// Godot `_perms` (tea_p3_seq.gd:242-251): for each index i in order, item i followed by every permutation of the
/// rest.
pub fn permutations(items: &[String]) -> Vec<Vec<String>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut out = Vec::new();
    for i in 0..items.len() {
        let mut rest = items.to_vec();
        let first = rest.remove(i);
        for p in permutations(&rest) {
            let mut v = vec![first.clone()];
            v.extend(p);
            out.push(v);
        }
    }
    out
}

/// Godot `_combos` (tea_p3_seq.gd:254-265): combinations with the first item, then without it.
pub fn combinations(items: &[String], k: usize) -> Vec<Vec<String>> {
    if k == 0 {
        return vec![Vec::new()];
    }
    if items.len() < k {
        return Vec::new();
    }
    let first = items[0].clone();
    let rest = &items[1..];
    let mut out = Vec::new();
    for c in combinations(rest, k - 1) {
        let mut v = vec![first.clone()];
        v.extend(c);
        out.push(v);
    }
    out.extend(combinations(rest, k));
    out
}

/// `(a, b)`, `a != b`, a outer loop, b inner loop (Godot `_inc_dps_options`, tea_p3_seq.gd:275-281).
pub fn ordered_pairs(items: &[String]) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    for a in items {
        for b in items {
            if a != b {
                out.push(vec![a.clone(), b.clone()]);
            }
        }
    }
    out
}

/// Builds the sim-core declaration and the extra info of one `[[choice]]`. Errors are C001 / C002 messages.
pub fn build(c: &ChoiceToml, strict: bool) -> Result<(ChoiceDecl, ChoiceInfo), (&'static str, String)> {
    let mut items = Vec::new();
    let options: Vec<String> = match &c.options {
        OptionsToml::Word(w) if w == "roles" => Slot::ALL.iter().map(|s| format!("role-{}", s.key())).collect(),
        OptionsToml::Word(w) => return Err(("C001", format!("choice {}: unknown options shorthand {w:?}", c.key))),
        OptionsToml::List(l) => l.clone(),
        OptionsToml::Generator(g) => {
            let n = [g.permutations.is_some(), g.combinations.is_some(), g.ordered_pairs.is_some()]
                .iter()
                .filter(|b| **b)
                .count();
            if n != 1 {
                return Err(("C002", format!("choice {}: exactly one generator is expected, {n} given", c.key)));
            }
            let generated = if let Some(p) = &g.permutations {
                permutations(&items_of(p).map_err(|e| ("C002", format!("choice {}: {e}", c.key)))?)
            } else if let Some(cb) = &g.combinations {
                let of = items_of(&cb.of).map_err(|e| ("C002", format!("choice {}: {e}", c.key)))?;
                if cb.k < 1 || cb.k as usize > of.len() {
                    return Err(("C002", format!("choice {}: k = {} out of 1..={}", c.key, cb.k, of.len())));
                }
                combinations(&of, cb.k as usize)
            } else {
                let l = g.ordered_pairs.as_ref().map(items_of).transpose();
                ordered_pairs(&l.map_err(|e| ("C002", format!("choice {}: {e}", c.key)))?.unwrap_or_default())
            };
            if generated.iter().any(|v| v.is_empty()) || generated.is_empty() {
                return Err(("C002", format!("choice {}: empty item list", c.key)));
            }
            items = generated;
            // Option identifiers of a generated choice: the items joined with "+" (raw identifiers, not i18n keys;
            // the UI labels them with item_label).
            items.iter().map(|v| v.join("+")).collect()
        }
    };
    if c.key.starts_with('_') {
        return Err(("C001", format!("choice {}: the \"_\" prefix is reserved to hidden rolls", c.key)));
    }
    // `strict` = the pack declares the format of 0.1.4 or later; an older pack keeps its `player_dependent`, which only
    // ever marked the choice (the caller says so in a warning) and changed nothing in the simulation
    if c.player_dependent && strict {
        return Err(("C003", format!(
            "choice {}: player_dependent is refused: an attribution choice covers every role (ranks in role order, a \
             combination, a permutation...), never the player alone", c.key)));
    }
    if options.len() < 2 {
        return Err(("C001", format!("choice {}: at least 2 options are needed, {} given", c.key, options.len())));
    }
    let default = match &c.default {
        None => ChoiceSetting::Random,
        Some(DefaultToml::Word(w)) if w == "random" => ChoiceSetting::Random,
        Some(DefaultToml::Word(w)) => return Err(("C001", format!("choice {}: default {w:?} is not \"random\"", c.key))),
        Some(DefaultToml::Index(i)) => {
            if *i < 0 || *i as usize >= options.len() {
                return Err(("C001", format!("choice {}: default {i} out of 0..{}", c.key, options.len())));
            }
            ChoiceSetting::Fixed(*i as u32)
        }
    };
    let item_label = match &c.item_label {
        None => None,
        Some(l) => Some(item_label(&c.key, l)?),
    };
    if item_label.is_some() && items.is_empty() {
        return Err(("C002", format!("choice {}: item_label is only for generated options", c.key)));
    }
    let mut never_rolled = Vec::new();
    for &i in &c.never_rolled {
        if i < 0 || i as usize >= options.len() {
            return Err(("C001", format!("choice {}: never_rolled index {i} out of 0..{}", c.key, options.len())));
        }
        if matches!(default, ChoiceSetting::Fixed(d) if d as i64 == i) {
            return Err(("C001", format!("choice {}: the default {i} cannot be never_rolled", c.key)));
        }
        never_rolled.push(i as u32);
    }
    if never_rolled.len() >= options.len() {
        return Err(("C001", format!("choice {}: never_rolled leaves no option to draw", c.key)));
    }
    let decl = ChoiceDecl { key: c.key.clone(), label: c.label.clone(), options, default, hidden: false, never_rolled };
    let option_roles: Vec<String> = if items.is_empty() {
        let roles: Vec<Option<String>> =
            decl.options.iter().map(|o| o.rsplit('-').next().filter(|k| Slot::from_key(k).is_some()).map(str::to_string)).collect();
        if roles.iter().all(|r| r.is_some()) { roles.into_iter().flatten().collect() } else { Vec::new() }
    } else {
        Vec::new()
    };
    let axis = match &c.axis_from {
        None if c.axis_rest || c.axis_on.is_some() => {
            return Err(("C002", format!("choice {}: axis_rest and axis_on need axis_from", c.key)));
        }
        None => None,
        Some(f) => {
            let from = match f {
                AxisFromToml::One(k) => vec![k.clone()],
                AxisFromToml::Many(l) => l.clone(),
            };
            if from.is_empty() || from.iter().any(|k| *k == c.key) {
                return Err(("C002", format!("choice {}: axis_from needs other choices", c.key)));
            }
            let on = match c.axis_on.as_deref() {
                None | Some("slots") => AxisOn::Slots,
                Some("items") => AxisOn::Items,
                Some(o) => return Err(("C002", format!("choice {}: axis_on {o:?} is not \"slots\" or \"items\"", c.key))),
            };
            Some(Axis { from, rest: c.axis_rest, on })
        }
    };
    let numbers = c.numbers_grid.as_ref().map(|n| NumbersGrid { label: n.label.clone(), ranks: n.ranks.clone() });
    let info = ChoiceInfo { key: c.key.clone(), items, item_label, option_roles, axis, numbers, differs: c.differs_from.clone() };
    Ok((decl, info))
}

fn item_label(key: &str, l: &ItemLabelToml) -> Result<ItemLabel, (&'static str, String)> {
    match (&l.message, &l.item) {
        (Some(m), None) if l.join.is_none() => Ok(ItemLabel::Message { key: m.clone() }),
        (None, Some(item)) if ["role", "role-short", "raw"].contains(&item.as_str()) => {
            Ok(ItemLabel::Join { join: l.join.clone().unwrap_or_default(), item: item.clone() })
        }
        _ => Err(("C002", format!("choice {key}: item_label needs `message`, or `item` = role | role-short | raw"))),
    }
}

/// Diagnostic helper used by the mount.
pub(crate) fn diag(code: &'static str, file: &str, src: &str, key: &str, msg: String) -> Diagnostic {
    Diagnostic::error(code, file, msg).near(src, &format!("\"{key}\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    fn info(items: Vec<Vec<String>>, option_roles: &[&str], axis: Option<Axis>) -> ChoiceInfo {
        ChoiceInfo { key: String::new(), items, item_label: None, option_roles: s(option_roles), axis, numbers: None, differs: None }
    }

    #[test]
    fn an_axis_follows_the_roles_its_parents_designate() {
        let mut m = Infos::new();
        m.insert("low".into(), info(combinations(&role_keys(), 4), &[], None));
        let ax = |rest| Some(Axis { from: vec!["low".into()], rest, on: AxisOn::Slots });
        m.insert("lo".into(), info(permutations(&s(&["1", "2", "3", "4"])), &[], ax(false)));
        m.insert("hi".into(), info(permutations(&s(&["5", "6", "7", "8"])), &[], ax(true)));
        // lb / db: a role each; the ranks of `light` are among the six others; `kinds` are among those lights
        m.insert("lb".into(), info(vec![], &["t1", "t2", "h1", "h2", "m1", "m2", "r1", "r2"], None));
        m.insert("db".into(), info(vec![], &["t1", "t2", "h1", "h2", "m1", "m2", "r1", "r2"], None));
        let six = Axis { from: vec!["lb".into(), "db".into()], rest: true, on: AxisOn::Items };
        m.insert("light".into(), info(combinations(&s(&["1", "2", "3", "4", "5", "6"]), 3), &[], Some(six)));
        let kinds = |rest| Some(Axis { from: vec!["light".into()], rest, on: AxisOn::Items });
        m.insert("lk".into(), info(permutations(&s(&["1", "2", "3"])), &[], kinds(false)));
        m.insert("dk".into(), info(permutations(&s(&["1", "2", "3"])), &[], kinds(true)));
        assert!(check_axes(&m).is_empty(), "{:?}", check_axes(&m));
        // low = option 1 (t1 t2 h1 m1), lb = h2 (3), db = t1 (0), light = ranks 1 2 3 of [t2 h1 m1 m2 r1 r2]
        let v = |k: &str| match k {
            "low" => Some(1),
            "lb" => Some(3),
            "db" => Some(0),
            "light" => Some(0),
            _ => None,
        };
        assert_eq!(axis_roles(&m, "lo", &v), Some(s(&["t1", "t2", "h1", "m1"])));
        assert_eq!(axis_roles(&m, "hi", &v), Some(s(&["h2", "m2", "r1", "r2"])));
        assert_eq!(axis_roles(&m, "light", &v), Some(s(&["t2", "h1", "m1", "m2", "r1", "r2"])));
        assert_eq!(axis_roles(&m, "lk", &v), Some(s(&["t2", "h1", "m1"])));
        assert_eq!(axis_roles(&m, "dk", &v), Some(s(&["m2", "r1", "r2"])));
        // a parent without a value: no roles
        assert_eq!(axis_roles(&m, "lo", &|_| None), None);
        // a wrong size or an unknown parent is reported
        m.insert("bad".into(), info(permutations(&s(&["1", "2", "3"])), &[], ax(false)));
        m.insert("ghost".into(), info(permutations(&s(&["1", "2", "3"])), &[], Some(Axis { from: vec!["nope".into()], rest: false, on: AxisOn::Slots })));
        let errs = check_axes(&m);
        assert!(errs.iter().any(|(k, _)| k == "bad") && errs.iter().any(|(k, _)| k == "ghost"), "{errs:?}");
    }

    #[test]
    fn choice_enumeration_matches_oracle() {
        let p = permutations(&s(&["WN", "WF", "EN", "EF"]));
        assert_eq!(p.len(), 24);
        assert_eq!(p[0], s(&["WN", "WF", "EN", "EF"]));
        assert_eq!(p[1], s(&["WN", "WF", "EF", "EN"]));
        assert_eq!(p[6], s(&["WF", "WN", "EN", "EF"]));
        let roles = role_keys();
        let c = combinations(&roles, 4);
        assert_eq!(c.len(), 70);
        assert_eq!(c[0], s(&["t1", "t2", "h1", "h2"]));
        assert_eq!(c[1], s(&["t1", "t2", "h1", "m1"]));
        assert_eq!(c[69], s(&["m1", "m2", "r1", "r2"]));
        let o = ordered_pairs(&s(&["m1", "m2", "r1", "r2"]));
        assert_eq!(o.len(), 12);
        assert_eq!(o[0], s(&["m1", "m2"]));
        assert_eq!(o[3], s(&["m2", "m1"]));
    }
}
