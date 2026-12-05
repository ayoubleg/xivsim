//! choices.toml (03 §3.4): declarations, the "roles" shorthand and generated options.

use xivsim_sim_core::{ChoiceDecl, ChoiceSetting, Slot};

use crate::diag::Diagnostic;
use crate::schema::{ChoiceToml, DefaultToml, ItemLabelToml, ItemsToml, OptionsToml};

/// Everything the UI and the scripts need about one choice beyond [`ChoiceDecl`].
#[derive(Clone, Debug, PartialEq)]
pub struct ChoiceInfo {
    pub key: String,
    /// Generated options: the item tuple of each option, enumerated once at load (read by `choice_items`, 02 §5.2).
    /// Empty for declared options.
    pub items: Vec<Vec<String>>,
    /// How the UI labels a generated option (03 §3.4).
    pub item_label: Option<ItemLabel>,
    /// "your ..." choice, shown per focus seat (P2:334-339)
    pub player_dependent: bool,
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
pub fn build(c: &ChoiceToml) -> Result<(ChoiceDecl, ChoiceInfo), (&'static str, String)> {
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
    let info = ChoiceInfo { key: c.key.clone(), items, item_label, player_dependent: c.player_dependent };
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

    #[test]
    fn godot_enumeration_orders() {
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
