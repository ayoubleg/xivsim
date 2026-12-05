//! Timeline expansion (03 §3.5): `repeat`, anchors `at` + `offset`, `"p::NAME"` / `"ids::NAME"` substitution, `"$k"`
//! argument forms. Sorting by (fire_tick, source, declaration) is done by the caller with `defs::sort_entries`.

use std::collections::BTreeMap;

use xivsim_sim_core::{EntrySource, TimelineEntry, Value, Vec2};

use crate::diag::Diagnostic;
use crate::schema::{EntryToml, NumOrRef};

/// TOML value -> script value. `vec2_pairs`: an array of exactly two numbers is a `Vec2` (params.toml, 03 §3.6).
pub fn toml_to_value(v: &toml::Value, vec2_pairs: bool) -> Result<Value, String> {
    Ok(match v {
        toml::Value::String(s) => Value::Str(s.clone()),
        toml::Value::Integer(i) => Value::Int(*i),
        toml::Value::Float(f) => Value::Float(*f),
        toml::Value::Boolean(b) => Value::Bool(*b),
        toml::Value::Datetime(d) => return Err(format!("date values are not supported ({d})")),
        toml::Value::Array(a) => {
            if vec2_pairs && a.len() == 2 {
                if let (Some(x), Some(z)) = (num(&a[0]), num(&a[1])) {
                    return Ok(Value::Vec2(Vec2::new(x, z)));
                }
            }
            Value::Array(a.iter().map(|e| toml_to_value(e, vec2_pairs)).collect::<Result<_, _>>()?)
        }
        toml::Value::Table(t) => Value::Map(
            t.iter().map(|(k, e)| Ok((k.clone(), toml_to_value(e, vec2_pairs)?))).collect::<Result<_, String>>()?,
        ),
    })
}

pub fn num(v: &toml::Value) -> Option<f64> {
    match v {
        toml::Value::Integer(i) => Some(*i as f64),
        toml::Value::Float(f) => Some(*f),
        _ => None,
    }
}

/// What the expansion reads.
pub struct ExpandCtx<'a> {
    /// phases/<p>/params.toml (p::)
    pub params: &'a BTreeMap<String, Value>,
    /// ids.toml flattened (ids::)
    pub ids: &'a BTreeMap<String, i64>,
    /// "<layer>:<path>" for diagnostics
    pub file: &'a str,
    pub src: &'a str,
}

impl ExpandCtx<'_> {
    fn err(&self, code: &'static str, near: &str, msg: String) -> Diagnostic {
        Diagnostic::error(code, self.file, msg).near(self.src, near)
    }

    /// `t` value: a number, or "p::NAME" naming a numeric parameter (T013).
    pub fn time(&self, t: &NumOrRef, near: &str) -> Result<f64, Diagnostic> {
        match t {
            NumOrRef::Num(f) => Ok(*f),
            NumOrRef::Int(i) => Ok(*i as f64),
            NumOrRef::Ref(r) => {
                let Some(name) = r.strip_prefix("p::") else {
                    return Err(self.err("T013", near, format!("time {r:?}: expected a number or \"p::NAME\"")));
                };
                match self.params.get(name) {
                    Some(v) => v.as_f64().ok_or_else(|| {
                        self.err("T013", r, format!("parameter p::{name} is not a number"))
                    }),
                    None => Err(self.err("T013", r, format!("unknown parameter p::{name}"))),
                }
            }
        }
    }

    /// One argument after substitution of "ids::", "p::" and the "$k" forms (`k` = repeat index).
    fn arg(&self, v: &toml::Value, k: Option<i64>) -> Result<Value, Diagnostic> {
        if let toml::Value::String(s) = v {
            if let Some(name) = s.strip_prefix("ids::") {
                return self.ids.get(name).map(|i| Value::Int(*i)).ok_or_else(|| {
                    self.err("T012", s, format!("unknown id ids::{name}"))
                });
            }
            if let Some(name) = s.strip_prefix("p::") {
                return self.params.get(name).cloned().ok_or_else(|| {
                    self.err("T013", s, format!("unknown parameter p::{name}"))
                });
            }
            if s.starts_with('$') {
                let Some((a, b)) = parse_k_form(s) else {
                    return Err(self.err("T014", s, format!("malformed argument {s:?} (accepted: \"$k\", \"$<a>k+<b>\")")));
                };
                let Some(k) = k else {
                    return Err(self.err("T014", s, format!("argument {s:?} used without `repeat`")));
                };
                return Ok(Value::Int(a * k + b));
            }
        }
        toml_to_value(v, false).map_err(|e| Diagnostic::error("P011", self.file, e).at(1, 1))
    }
}

/// "$k" -> (1, 0); "$2k+1" -> (2, 1); "$k-1" -> (1, -1); "$3k" -> (3, 0).
pub fn parse_k_form(s: &str) -> Option<(i64, i64)> {
    let body = s.strip_prefix('$')?;
    let kpos = body.find('k')?;
    let a_txt = &body[..kpos];
    let a = if a_txt.is_empty() { 1 } else { a_txt.parse::<i64>().ok()? };
    let rest = &body[kpos + 1..];
    let b = if rest.is_empty() {
        0
    } else if let Some(n) = rest.strip_prefix('+') {
        n.parse::<i64>().ok()?
    } else {
        -rest.strip_prefix('-')?.parse::<i64>().ok()?
    };
    Some((a, b))
}

/// Times of one entry and the `k` of each (empty without `repeat`).
type Times = (Vec<f64>, Vec<i64>);

/// Times and k values of one entry, before anchors.
fn own_times(ctx: &ExpandCtx, e: &EntryToml) -> Result<Option<Times>, Diagnostic> {
    let near = format!("\"{}\"", e.call);
    if e.at.is_some() {
        return Ok(None);
    }
    match (&e.t, &e.repeat) {
        (Some(t), None) => Ok(Some((vec![ctx.time(t, &near)?], Vec::new()))),
        (None, Some(r)) => {
            if let Some(ts) = &r.ts {
                if r.k.is_some() || r.t0.is_some() || r.every.is_some() {
                    return Err(ctx.err("T014", &near, "repeat: `ts` excludes `k`, `t0`, `every`".into()));
                }
                Ok(Some((ts.clone(), (0..ts.len() as i64).collect())))
            } else {
                let (Some([a, b]), Some(t0), Some(every)) = (r.k, r.t0, r.every) else {
                    return Err(ctx.err("T014", &near, "repeat needs `k = [a, b]`, `t0` and `every` (or `ts`)".into()));
                };
                if b < a {
                    return Err(ctx.err("T014", &near, format!("repeat: k = [{a}, {b}] is empty")));
                }
                let ks: Vec<i64> = (a..=b).collect();
                Ok(Some((ks.iter().map(|k| t0 + every * *k as f64).collect(), ks)))
            }
        }
        (Some(_), Some(_)) => Err(ctx.err("T014", &near, "an entry has `t` or `repeat`, not both".into())),
        (None, None) => Err(ctx.err("T001", &near, format!("entry {:?} has no time (`t`, `repeat` or `at`)", e.call))),
    }
}

/// Expands every `[[entry]]` of one timeline file. `decl` continues from `first_decl` in file order.
pub fn expand(ctx: &ExpandCtx, entries: &[EntryToml], source: EntrySource, first_decl: u32, diags: &mut Vec<Diagnostic>)
    -> Vec<TimelineEntry> {
    // times[i] = Some((times, ks)) once resolved
    let mut times: Vec<Option<Times>> = Vec::with_capacity(entries.len());
    let mut failed = vec![false; entries.len()];
    for (i, e) in entries.iter().enumerate() {
        match own_times(ctx, e) {
            Ok(t) => times.push(t),
            Err(d) => {
                diags.push(d);
                failed[i] = true;
                times.push(None);
            }
        }
    }
    let ids: BTreeMap<&str, usize> =
        entries.iter().enumerate().filter_map(|(i, e)| e.id.as_deref().map(|id| (id, i))).collect();
    // Anchors (chains allowed): resolve until no progress.
    loop {
        let mut progress = false;
        for (i, e) in entries.iter().enumerate() {
            if times[i].is_some() || failed[i] {
                continue;
            }
            let Some(at) = &e.at else { continue };
            let near = format!("\"{at}\"");
            let Some(&j) = ids.get(at.as_str()) else {
                diags.push(ctx.err("T014", &near, format!("anchor {at:?}: unknown entry id")));
                failed[i] = true;
                continue;
            };
            if failed[j] {
                failed[i] = true;
                continue;
            }
            let Some((at_t, at_k)) = times[j].clone() else { continue };
            if e.t.is_some() {
                diags.push(ctx.err("T014", &near, "an anchored entry has no `t`".into()));
                failed[i] = true;
                continue;
            }
            let offset = e.offset.unwrap_or(0.0);
            let ks: Vec<i64> = match &e.repeat {
                None => {
                    if at_t.len() != 1 {
                        diags.push(ctx.err("T014", &near, format!(
                            "anchor {at:?} repeats {} times: the anchored entry needs `repeat = {{ k = [a, b] }}`", at_t.len())));
                        failed[i] = true;
                        continue;
                    }
                    Vec::new()
                }
                Some(r) => {
                    let ok = r.ts.is_none() && r.t0.is_none() && r.every.is_none();
                    match (ok, r.k) {
                        (true, Some([a, b])) if b >= a && (b - a + 1) as usize == at_t.len() => (a..=b).collect(),
                        _ => {
                            diags.push(ctx.err("T014", &near, format!(
                                "anchored repeat must be `{{ k = [a, b] }}` with {} values (as the anchor)", at_t.len())));
                            failed[i] = true;
                            continue;
                        }
                    }
                }
            };
            let _ = at_k;
            times[i] = Some((at_t.iter().map(|t| t + offset).collect(), ks));
            progress = true;
        }
        if !progress {
            break;
        }
    }
    let mut out = Vec::new();
    let mut decl = first_decl;
    for (i, e) in entries.iter().enumerate() {
        if failed[i] {
            continue;
        }
        let Some((ts, ks)) = &times[i] else {
            diags.push(ctx.err("T014", &format!("\"{}\"", e.call), "anchor cycle".into()));
            continue;
        };
        for (n, t) in ts.iter().enumerate() {
            let k = ks.get(n).copied();
            let mut args = Vec::with_capacity(e.args.len());
            let mut ok = true;
            for a in &e.args {
                match ctx.arg(a, k) {
                    Ok(v) => args.push(v),
                    Err(d) => {
                        diags.push(d);
                        ok = false;
                    }
                }
            }
            if ok {
                out.push(TimelineEntry::new(*t, e.call.clone(), args, decl, source));
            }
            decl += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::TimelineToml;

    #[test]
    fn k_forms() {
        assert_eq!(parse_k_form("$k"), Some((1, 0)));
        assert_eq!(parse_k_form("$2k+1"), Some((2, 1)));
        assert_eq!(parse_k_form("$k-1"), Some((1, -1)));
        assert_eq!(parse_k_form("$x"), None);
        assert_eq!(parse_k_form("$2k*1"), None);
    }

    #[test]
    fn repeat_anchor_and_substitution() {
        let src = r#"
[[entry]]
id = "salvo"
repeat = { k = [0, 2], t0 = 4.13, every = 2.2 }
call = "hawk"
args = ["$k", "ids::AID_X", "p::R"]

[[entry]]
at = "salvo"
offset = -1.6
repeat = { k = [0, 2] }
call = "lock"
args = ["$2k+1"]

[[entry]]
t = "p::T"
call = "late"
"#;
        let tl: TimelineToml = toml::from_str(src).unwrap();
        let params: BTreeMap<String, Value> =
            [("R".to_string(), Value::Float(5.0)), ("T".to_string(), Value::Float(7.5))].into_iter().collect();
        let ids: BTreeMap<String, i64> = [("AID_X".to_string(), 42)].into_iter().collect();
        let ctx = ExpandCtx { params: &params, ids: &ids, file: "x:timeline.toml", src };
        let mut d = Vec::new();
        let e = expand(&ctx, &tl.entry, EntrySource::Phase, 0, &mut d);
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(e.len(), 7);
        assert!((e[2].t - 8.53).abs() < 1e-9);
        assert_eq!(e[2].args, vec![Value::Int(2), Value::Int(42), Value::Float(5.0)]);
        assert!((e[4].t - (6.33 - 1.6)).abs() < 1e-9);
        assert_eq!(e[4].args, vec![Value::Int(3)]);
        assert_eq!(e[6].t, 7.5);
        assert_eq!(e[6].decl, 6);
    }
}
