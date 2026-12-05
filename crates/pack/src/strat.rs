//! strats/<s>/strat.toml (03 §3.8): placements, lists, parameters (module `sp::`), declarative steps, strat values.
//!
//! A strat may declare `base = "<other strat>"` (03 §3.8.1): every position, table, list, parameter, step group, strat
//! value and guide step it does not define resolves, key by key, from its base (and the base's base). [`resolve`]
//! merges a chain of raw strat files into one [`StratDef`] whose `per_phase` data is already complete, so the script
//! host reads it exactly as for a strat without base; [`StratDef::origins`] records where each key came from.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use xivsim_sim_core::{Slot, TimelineEntry, Value, Vec2};

use crate::diag::{toml_error, Diagnostic};
use crate::schema::{NumOrRef, StepToml, StratHeaderToml, StratPhaseToml};
use crate::source::PackPath;
use crate::timeline::toml_to_value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frame {
    /// offsets, relative north up, rotated by `rel()` around the arena centre (SEQ:671-673)
    Rel,
    /// absolute XIV coordinates, rotated around the centre by the north
    Xiv,
}

impl Frame {
    fn parse(s: &str) -> Option<Frame> {
        match s {
            "rel" => Some(Frame::Rel),
            "xiv" => Some(Frame::Xiv),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TableValue {
    Point(Vec2),
    List(Vec<Vec2>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct StratTable {
    pub frame: Frame,
    /// declared key order (`keys = [...]`), or the seats in seat order (or `roles = [...]`)
    pub keys: Vec<String>,
    pub role_keyed: bool,
    pub values: BTreeMap<String, TableValue>,
}

/// North of a declarative step (03 §3.8).
#[derive(Clone, Debug, PartialEq)]
pub enum North {
    Deg(f64),
    /// property of `mech_state()` read when the step fires
    Mech(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum When {
    PhaseTimeLe(f64),
    PhaseTimeGt(f64),
}

/// `[[<p>.step]]` resolved at load (p:: and sp:: replaced by their values).
#[derive(Clone, Debug, PartialEq)]
pub struct StepDecl {
    pub on: String,
    pub when: Vec<When>,
    pub delay: f64,
    pub table: String,
    pub north: North,
    pub roles: Option<Vec<Slot>>,
    /// seat -> [<p>.points] name, moved after the table move (P1:537-539)
    pub overrides: Vec<(Slot, String)>,
}

/// One `[[<p>.guide]]` step (03 §3.8.2): optional metadata for a generated guide page, never read by the simulation.
#[derive(Clone, Debug, PartialEq)]
pub struct GuideStep {
    pub id: String,
    pub mechanic: Option<String>,
    /// i18n key
    pub title: String,
    /// i18n key
    pub text: Option<String>,
    /// tables / points / lists drawn for this step
    pub show: Vec<String>,
    /// role key -> i18n key
    pub roles: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StratPhase {
    pub frame: Option<Frame>,
    pub points: BTreeMap<String, Vec2>,
    pub tables: BTreeMap<String, StratTable>,
    pub lists: BTreeMap<String, Vec<Vec2>>,
    pub params: BTreeMap<String, Value>,
    pub values: Vec<String>,
    pub steps: Vec<StepDecl>,
    pub guide: Vec<GuideStep>,
}

/// Kinds of key a strat file defines (the unit of inheritance, 03 §3.8.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum KeyKind {
    Frame,
    Point,
    Table,
    List,
    Param,
    Value,
    /// a group of `[[<p>.step]]` sharing the same `on`
    Step,
    Guide,
    /// the whole `strats/<s>/phases/<p>/timeline.toml` of a phase
    Timeline,
    /// a function of `strats/<s>/bots/<p>.rhai` (filled by `sim-script`, which compiles the files)
    Function,
}

impl KeyKind {
    /// Plural used in key paths (`p1.tables.POS_PULL`) and in `expects`.
    pub fn plural(self) -> &'static str {
        match self {
            KeyKind::Frame => "frame",
            KeyKind::Point => "points",
            KeyKind::Table => "tables",
            KeyKind::List => "lists",
            KeyKind::Param => "params",
            KeyKind::Value => "values",
            KeyKind::Step => "steps",
            KeyKind::Guide => "guide",
            KeyKind::Timeline => "timeline",
            KeyKind::Function => "functions",
        }
    }

    pub fn parse(s: &str) -> Option<KeyKind> {
        [KeyKind::Frame, KeyKind::Point, KeyKind::Table, KeyKind::List, KeyKind::Param, KeyKind::Value, KeyKind::Step,
            KeyKind::Guide, KeyKind::Timeline, KeyKind::Function]
            .into_iter()
            .find(|k| k.plural() == s)
    }

    /// Kinds a strat with a base is expected to define when `expects` is absent: positions and steps.
    pub const DEFAULT_EXPECTED: [KeyKind; 4] = [KeyKind::Point, KeyKind::Table, KeyKind::List, KeyKind::Step];
}

/// Where the value of a key comes from, seen from the strat that is loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// defined by this strat only
    Own,
    /// defined by this strat and by the named ancestor (nearest one): this strat's value wins
    Overrides(String),
    /// not defined by this strat: the value of the named strat (nearest ancestor that defines it)
    Inherited(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct KeyOrigin {
    pub phase: String,
    pub kind: KeyKind,
    pub name: String,
    pub origin: Origin,
}

impl KeyOrigin {
    /// `p1.tables.POS_PULL`
    pub fn path(&self) -> String {
        format!("{}.{}.{}", self.phase, self.kind.plural(), self.name)
    }
}

/// Nearest ancestor of the leaf among the layers that define a key (`defs` = chain indices, ascending).
pub fn origin_of(defs: &[usize], chain: &[String]) -> Origin {
    let leaf = chain.len() - 1;
    match defs.iter().rev().find(|i| **i != leaf) {
        Some(anc) if defs.contains(&leaf) => Origin::Overrides(chain[*anc].clone()),
        Some(anc) => Origin::Inherited(chain[*anc].clone()),
        None => Origin::Own,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StratDef {
    pub key: String,
    /// i18n key
    pub label: String,
    pub phases: Vec<String>,
    pub source: Option<String>,
    /// `[strat].base`
    pub base: Option<String>,
    /// strat keys from the root base to this strat (this strat last); just `[key]` without base
    pub chain: Vec<String>,
    /// kinds of key this strat is expected to define (`[strat].expects`, 03 §3.8.1)
    pub expects: Vec<KeyKind>,
    /// key paths deliberately inherited (`[strat].shared`)
    pub shared: BTreeSet<String>,
    /// Resolved data per phase (base values merged in).
    pub per_phase: BTreeMap<String, StratPhase>,
    /// Origin of every key of `per_phase` and of the timeline of each phase, sorted by (phase, kind, name). Function
    /// keys are not here: `sim-script` reports them (it compiles the files).
    pub origins: Vec<KeyOrigin>,
    /// strats/<s>/bots/<p>.rhai of this strat only, when present
    pub bots: BTreeMap<String, PackPath>,
    /// Bot script files of a phase in load order: (strat key, path), root base first (a later file overrides the
    /// functions of an earlier one, 03 §3.8.1).
    pub bot_chain: BTreeMap<String, Vec<(String, PackPath)>>,
    /// strats/<s>/phases/<p>/timeline.toml, expanded (source = Strat): this strat's own file or, without one, the
    /// nearest ancestor's.
    pub timeline: BTreeMap<String, Vec<TimelineEntry>>,
    /// "<layer>:strats/<s>/strat.toml"
    pub file: String,
}

impl StratDef {
    /// Keys whose origin is `Inherited` and whose kind is expected (and not `shared`): the work left to do.
    pub fn inherited_expected(&self) -> impl Iterator<Item = &KeyOrigin> {
        self.origins.iter().filter(move |o| {
            matches!(o.origin, Origin::Inherited(_)) && self.expects.contains(&o.kind) && !self.shared.contains(&o.path())
        })
    }
}

#[derive(Deserialize)]
struct StratFileToml {
    strat: StratHeaderToml,
    #[serde(flatten)]
    phases: BTreeMap<String, StratPhaseToml>,
}

/// One strat file as read: header and per-phase tables, not yet merged with its base.
#[derive(Clone, Debug)]
pub struct RawStrat {
    /// "<layer>:strats/<s>/strat.toml"
    pub file: String,
    pub src: String,
    pub header: StratHeaderToml,
    pub phases: BTreeMap<String, StratPhaseToml>,
}

fn is_role(s: &str) -> bool {
    Slot::from_key(s).is_some()
}

fn vec2_of(v: &toml::Value) -> Option<Vec2> {
    let a = v.as_array()?;
    if a.len() != 2 {
        return None;
    }
    Some(Vec2::new(crate::timeline::num(&a[0])?, crate::timeline::num(&a[1])?))
}

/// Reads one strat.toml (P011 on a schema error).
pub fn parse_raw(file: &str, src: &str, diags: &mut Vec<Diagnostic>) -> Option<RawStrat> {
    match toml::from_str::<StratFileToml>(src) {
        Ok(d) => Some(RawStrat { file: file.to_string(), src: src.to_string(), header: d.strat, phases: d.phases }),
        Err(e) => {
            diags.push(toml_error("P011", file, src, &e));
            None
        }
    }
}

/// Parses one strat.toml that has no base. `phase_params(p)` gives the p:: values of a phase (for `when`).
pub fn parse(file: &str, src: &str, phase_params: &dyn Fn(&str) -> Option<BTreeMap<String, Value>>,
    diags: &mut Vec<Diagnostic>) -> Option<StratDef> {
    let raw = parse_raw(file, src, diags)?;
    Some(resolve(&[&raw], phase_params, diags))
}

/// Defining layers (indices into the chain) of each key of one kind.
type Defs = BTreeMap<String, Vec<usize>>;

/// Merges a chain of raw strats (root base first, the strat itself last) into one [`StratDef`] (03 §3.8.1).
///
/// Granularity, per phase: `frame`, each point, each table (replaced whole: its role / key set must stay complete),
/// each list, each parameter, each strat value name; steps by `on` (all the steps of an `on` of a layer replace the
/// steps of that `on` of the base, in place); guide steps by `id`. References are resolved after the merge: a step of
/// the base that names a table or reads `sp::X` sees the value of the strat that is loaded.
pub fn resolve(chain: &[&RawStrat], phase_params: &dyn Fn(&str) -> Option<BTreeMap<String, Value>>,
    diags: &mut Vec<Diagnostic>) -> StratDef {
    let leaf = chain.last().expect("a chain has at least the strat itself");
    let keys: Vec<String> = chain.iter().map(|r| r.header.key.clone()).collect();
    let n = chain.len();
    let phase_ids: BTreeSet<String> = chain.iter().flat_map(|r| r.phases.keys().cloned()).collect();
    let mut per_phase = BTreeMap::new();
    let mut origins = Vec::new();
    for p in &phase_ids {
        let layer: Vec<Option<&StratPhaseToml>> = chain.iter().map(|r| r.phases.get(p)).collect();
        let err = |i: usize, code: &'static str, near: &str, msg: String| {
            Diagnostic::error(code, &chain[i].file, msg).near(&chain[i].src, near)
        };
        let near_p = format!("[{p}");
        // frame
        let mut frame: Option<Frame> = None;
        let mut layer_frame: Vec<Option<Frame>> = vec![None; n];
        let mut frame_defs = Vec::new();
        for i in 0..n {
            if let Some(f) = layer[i].and_then(|l| l.frame.as_ref()) {
                match Frame::parse(f) {
                    Some(f) => {
                        frame = Some(f);
                        frame_defs.push(i);
                    }
                    None => diags.push(err(i, "G001", &near_p, format!("[{p}] frame {f:?}: expected \"rel\" or \"xiv\""))),
                }
            }
            layer_frame[i] = frame;
        }
        // points, tables (raw), lists, params (raw), values, steps, guide: merged layer by layer
        let mut points: BTreeMap<String, Vec2> = BTreeMap::new();
        let mut point_defs = Defs::new();
        let mut raw_tables: BTreeMap<String, (toml::Table, usize)> = BTreeMap::new();
        let mut table_defs = Defs::new();
        let mut lists: BTreeMap<String, Vec<Vec2>> = BTreeMap::new();
        let mut list_defs = Defs::new();
        let mut raw_params: BTreeMap<String, (toml::Value, usize)> = BTreeMap::new();
        let mut param_defs = Defs::new();
        let mut values: Vec<String> = Vec::new();
        let mut value_defs = Defs::new();
        let mut raw_steps: Vec<(StepToml, usize)> = Vec::new();
        let mut step_defs = Defs::new();
        let mut guide: Vec<(crate::schema::GuideToml, usize)> = Vec::new();
        let mut guide_defs = Defs::new();
        for i in 0..n {
            let Some(l) = layer[i] else { continue };
            for (k, v) in &l.points {
                points.insert(k.clone(), Vec2::new(v[0], v[1]));
                point_defs.entry(k.clone()).or_default().push(i);
            }
            for (k, t) in &l.tables {
                raw_tables.insert(k.clone(), (t.clone(), i));
                table_defs.entry(k.clone()).or_default().push(i);
            }
            for (k, v) in &l.lists {
                lists.insert(k.clone(), v.iter().map(|a| Vec2::new(a[0], a[1])).collect());
                list_defs.entry(k.clone()).or_default().push(i);
            }
            for (k, v) in &l.params {
                raw_params.insert(k.clone(), (v.clone(), i));
                param_defs.entry(k.clone()).or_default().push(i);
            }
            for v in &l.values {
                if !values.contains(v) {
                    values.push(v.clone());
                }
                let d = value_defs.entry(v.clone()).or_default();
                if !d.contains(&i) {
                    d.push(i);
                }
            }
            // steps: the steps of an `on` of this layer replace those of the same `on` of the layers before
            let mut groups: Vec<(String, Vec<StepToml>)> = Vec::new();
            for s in &l.step {
                match groups.iter_mut().find(|g| g.0 == s.on) {
                    Some(g) => g.1.push(s.clone()),
                    None => groups.push((s.on.clone(), vec![s.clone()])),
                }
            }
            for (on, g) in groups {
                let at = raw_steps.iter().position(|(s, _)| s.on == on).unwrap_or(raw_steps.len());
                raw_steps.retain(|(s, _)| s.on != on);
                for (j, s) in g.into_iter().enumerate() {
                    raw_steps.insert(at + j, (s, i));
                }
                step_defs.entry(on).or_default().push(i);
            }
            for g in &l.guide {
                match guide.iter().position(|(x, _)| x.id == g.id) {
                    Some(at) => guide[at] = (g.clone(), i),
                    None => guide.push((g.clone(), i)),
                }
                guide_defs.entry(g.id.clone()).or_default().push(i);
            }
        }
        // tables, parsed against the final points, each in the frame of the layer that wrote it
        let mut tables = BTreeMap::new();
        for (name, (t, i)) in &raw_tables {
            let mut msgs = Vec::new();
            let tb = parse_table(p, name, t, &points, layer_frame[*i].unwrap_or(Frame::Rel), &mut |m| msgs.push(m));
            diags.extend(msgs.into_iter().map(|m| err(*i, "G001", name, m)));
            if let Some(tb) = tb {
                tables.insert(name.clone(), tb);
            }
        }
        // params
        let mut params = BTreeMap::new();
        for (k, (v, i)) in &raw_params {
            match toml_to_value(v, false) {
                Ok(val) => {
                    if let Value::Map(m) = &val {
                        let mut msgs = Vec::new();
                        check_role_map(p, k, m, &mut |msg| msgs.push(msg));
                        diags.extend(msgs.into_iter().map(|m| err(*i, "G004", k, m)));
                    }
                    params.insert(k.clone(), val);
                }
                Err(e) => diags.push(err(*i, "P011", k, format!("[{p}.params] {k}: {e}"))),
            }
        }
        // steps, once everything they refer to is merged
        let pp = phase_params(p).unwrap_or_default();
        let mut steps = Vec::new();
        for (s, i) in &raw_steps {
            match parse_step(s, &pp, &params, &points, &tables) {
                Ok(d) => steps.push(d),
                Err(m) => diags.push(err(*i, "G005", &format!("\"{}\"", s.on), format!("[[{p}.step]] on {:?}: {m}", s.on))),
            }
        }
        // guide: roles and drawn names must exist (the mechanic key and the i18n keys are checked by `pack`)
        let mut guide_steps = Vec::new();
        for (g, i) in &guide {
            for name in &g.show {
                if !points.contains_key(name) && !tables.contains_key(name) && !lists.contains_key(name) {
                    diags.push(err(*i, "G009", name, format!(
                        "[[{p}.guide]] {:?}: show {name:?} is not a point, table or list of phase {p}", g.id)));
                }
            }
            for role in g.roles.keys() {
                if !is_role(role) {
                    diags.push(err(*i, "G009", role, format!("[[{p}.guide]] {:?}: {role:?} is not a role key", g.id)));
                }
            }
            guide_steps.push(GuideStep {
                id: g.id.clone(),
                mechanic: g.mechanic.clone(),
                title: g.title.clone(),
                text: g.text.clone(),
                show: g.show.clone(),
                roles: g.roles.clone(),
            });
        }
        for (kind, defs) in [(KeyKind::Point, &point_defs), (KeyKind::Table, &table_defs), (KeyKind::List, &list_defs),
            (KeyKind::Param, &param_defs), (KeyKind::Value, &value_defs), (KeyKind::Step, &step_defs),
            (KeyKind::Guide, &guide_defs)] {
            for (name, d) in defs {
                origins.push(KeyOrigin { phase: p.clone(), kind, name: name.clone(), origin: origin_of(d, &keys) });
            }
        }
        if !frame_defs.is_empty() {
            origins.push(KeyOrigin { phase: p.clone(), kind: KeyKind::Frame, name: "frame".into(), origin: origin_of(&frame_defs, &keys) });
        }
        per_phase.insert(p.clone(), StratPhase { frame, points, tables, lists, params, values, steps, guide: guide_steps });
    }
    origins.sort_by(|a, b| (&a.phase, a.kind, &a.name).cmp(&(&b.phase, b.kind, &b.name)));
    let h = &leaf.header;
    let mut expects = Vec::new();
    match &h.expects {
        None => expects.extend(KeyKind::DEFAULT_EXPECTED),
        Some(l) => {
            for e in l {
                match KeyKind::parse(e) {
                    Some(k) => expects.push(k),
                    None => diags.push(Diagnostic::error("G008", &leaf.file, format!(
                        "[strat].expects: {e:?} is not a kind of key (frame, points, tables, lists, params, values, steps, guide, timeline, functions)"))
                        .near(&leaf.src, "expects")),
                }
            }
        }
    }
    StratDef {
        key: h.key.clone(),
        label: h.label.clone(),
        phases: h.phases.clone(),
        source: h.source.clone(),
        base: h.base.clone(),
        chain: keys,
        expects,
        shared: h.shared.iter().cloned().collect(),
        per_phase,
        origins,
        bots: BTreeMap::new(),
        bot_chain: BTreeMap::new(),
        timeline: BTreeMap::new(),
        file: leaf.file.clone(),
    }
}

fn parse_table(p: &str, name: &str, t: &toml::Table, points: &BTreeMap<String, Vec2>, phase_frame: Frame,
    err: &mut dyn FnMut(String)) -> Option<StratTable> {
    let mut frame = phase_frame;
    let mut keys: Option<Vec<String>> = None;
    let mut roles: Option<Vec<String>> = None;
    let mut values = BTreeMap::new();
    let mut ok = true;
    let str_list = |v: &toml::Value| -> Option<Vec<String>> {
        v.as_array()?.iter().map(|e| e.as_str().map(str::to_string)).collect()
    };
    for (k, v) in t {
        match k.as_str() {
            "frame" => match v.as_str().and_then(Frame::parse) {
                Some(f) => frame = f,
                None => {
                    err(format!("[{p}.tables.{name}] frame: expected \"rel\" or \"xiv\""));
                    ok = false;
                }
            },
            "keys" => keys = str_list(v).or_else(|| {
                err(format!("[{p}.tables.{name}] keys: expected an array of strings"));
                None
            }),
            "roles" => roles = str_list(v).or_else(|| {
                err(format!("[{p}.tables.{name}] roles: expected an array of role keys"));
                None
            }),
            _ => {
                let tv = if let Some(pt) = vec2_of(v) {
                    Some(TableValue::Point(pt))
                } else if let Some(s) = v.as_str() {
                    match points.get(s) {
                        Some(pt) => Some(TableValue::Point(*pt)),
                        None => {
                            err(format!("[{p}.tables.{name}] {k}: unknown point {s:?}"));
                            None
                        }
                    }
                } else if let Some(a) = v.as_array() {
                    let l: Option<Vec<Vec2>> = a.iter().map(vec2_of).collect();
                    if l.is_none() {
                        err(format!("[{p}.tables.{name}] {k}: expected [x, z], a point name or a list of [x, z]"));
                    }
                    l.map(TableValue::List)
                } else {
                    err(format!("[{p}.tables.{name}] {k}: expected [x, z], a point name or a list of [x, z]"));
                    None
                };
                match tv {
                    Some(tv) => {
                        values.insert(k.clone(), tv);
                    }
                    None => ok = false,
                }
            }
        }
    }
    let (expected, role_keyed): (Vec<String>, bool) = match (keys, roles) {
        (Some(_), Some(_)) => {
            err(format!("[{p}.tables.{name}] has both `keys` and `roles`"));
            return None;
        }
        (Some(k), None) => (k, false),
        (None, Some(r)) => {
            if let Some(bad) = r.iter().find(|x| !is_role(x)) {
                err(format!("[{p}.tables.{name}] roles: {bad:?} is not a role key"));
                return None;
            }
            // seat order
            (Slot::ALL.iter().map(|s| s.key().to_string()).filter(|k| r.contains(k)).collect(), true)
        }
        (None, None) => (Slot::ALL.iter().map(|s| s.key().to_string()).collect(), true),
    };
    let have: Vec<&String> = values.keys().collect();
    let missing: Vec<&String> = expected.iter().filter(|k| !values.contains_key(*k)).collect();
    let extra: Vec<&&String> = have.iter().filter(|k| !expected.contains(k)).collect();
    if !missing.is_empty() || !extra.is_empty() {
        err(format!("[{p}.tables.{name}] keys differ from the declared set: missing {missing:?}, unexpected {extra:?}"));
        ok = false;
    }
    ok.then_some(StratTable { frame, keys: expected, role_keyed, values })
}

fn check_role_map(p: &str, k: &str, m: &BTreeMap<String, Value>, err: &mut dyn FnMut(String)) {
    let any_role_key = m.keys().any(|x| is_role(x));
    let all_str_values = m.values().all(|v| matches!(v, Value::Str(_)));
    if !(any_role_key && all_str_values) {
        return;
    }
    for (key, v) in m {
        let val = v.as_str().unwrap_or("");
        if !is_role(key) || !is_role(val) {
            err(format!("[{p}.params] {k}: role -> role map has a non-role entry {key:?} = {val:?}"));
        }
    }
}

fn resolve_num(v: &NumOrRef, pp: &BTreeMap<String, Value>, sp: &BTreeMap<String, Value>) -> Result<f64, String> {
    match v {
        NumOrRef::Num(f) => Ok(*f),
        NumOrRef::Int(i) => Ok(*i as f64),
        NumOrRef::Ref(r) => {
            let (map, name, prefix) = if let Some(n) = r.strip_prefix("p::") {
                (pp, n, "p")
            } else if let Some(n) = r.strip_prefix("sp::") {
                (sp, n, "sp")
            } else {
                return Err(format!("{r:?}: expected a number, \"p::NAME\" or \"sp::NAME\""));
            };
            map.get(name).and_then(Value::as_f64).ok_or_else(|| format!("unknown or non-numeric {prefix}::{name}"))
        }
    }
}

fn parse_step(s: &StepToml, pp: &BTreeMap<String, Value>, sp: &BTreeMap<String, Value>,
    points: &BTreeMap<String, Vec2>, tables: &BTreeMap<String, StratTable>) -> Result<StepDecl, String> {
    let mut when = Vec::new();
    if let Some(w) = &s.when {
        if let Some(v) = &w.phase_time_le {
            when.push(When::PhaseTimeLe(resolve_num(v, pp, sp)?));
        }
        if let Some(v) = &w.phase_time_gt {
            when.push(When::PhaseTimeGt(resolve_num(v, pp, sp)?));
        }
    }
    let delay = match &s.delay {
        None => 0.0,
        Some(d) => resolve_num(d, pp, sp)?,
    };
    if !tables.contains_key(&s.table) {
        return Err(format!("unknown table {:?}", s.table));
    }
    let north = match &s.north {
        None => North::Deg(0.0),
        Some(NumOrRef::Ref(r)) if r.starts_with("mech.") => North::Mech(r["mech.".len()..].to_string()),
        Some(n) => North::Deg(resolve_num(n, pp, sp)?),
    };
    let roles = match &s.roles {
        None => None,
        Some(r) => Some(r.iter().map(|x| Slot::from_key(x).ok_or_else(|| format!("{x:?} is not a role"))).collect::<Result<_, _>>()?),
    };
    let mut overrides = Vec::new();
    for s_key in Slot::ALL {
        if let Some(pt) = s.override_.get(s_key.key()) {
            if !points.contains_key(pt) {
                return Err(format!("override {}: unknown point {pt:?}", s_key.key()));
            }
            overrides.push((s_key, pt.clone()));
        }
    }
    if let Some(bad) = s.override_.keys().find(|k| !is_role(k)) {
        return Err(format!("override: {bad:?} is not a role"));
    }
    Ok(StepDecl { on: s.on.clone(), when, delay, table: s.table.clone(), north, roles, overrides })
}

/// Absolute position of a raw strat value for a given north (02 §5.8 `frame`): `rel` -> `rel(v, north, center)`,
/// `xiv` -> rotation of `v` around the centre by `north`.
pub fn place(frame: Frame, v: Vec2, north: f64, center: Vec2) -> Vec2 {
    match frame {
        Frame::Rel => xivsim_sim_core::geom::rel(v, north, center),
        Frame::Xiv => center + (v - center).rotated(north.to_radians()),
    }
}
