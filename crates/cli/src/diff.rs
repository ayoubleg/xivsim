//! Journal comparison (design 05 §4): streams two oracle-format JSONL journals, aligns them frame by frame, and
//! reports every divergence with the tolerances of §4.3.
//!
//! Terminology: `A` is the first file (ours when called from `journal oracle`), `B` the second (the oracle).
//! `only_a` = present in A and absent in B, `only_b` the opposite.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};

use serde::Serialize;
use serde_json::{json, Value};

/// Events missing from the historical reference recordings (05 §4.4, 01 §7).
const ORACLE_ONLY_EXCLUSIONS: &[&str] = &[
    "status_expired", "script_error", "silent_fail", "status_replaced", "cast_cleared", "npc_rekeyed", "npc_name_id",
    "npc_look", "npc_fx",
    // additions versus Godot (user rulings 2026-12-02): the aggro holder of an NPC (R6), its expected-HP checkpoints (R8)
    "aggro", "hp",
    // additions versus Godot (user ruling R22, 2026-12-03): visibility / targetability changes and teleports of an NPC
    "npc_state", "npc_teleport",
];

/// Categories of divergence, in the order of the summary.
pub const CATEGORIES: &[&str] = &["header", "event", "timing", "draw", "entity", "position", "height", "facing", "status", "flags", "verdict"];

// ---------------------------------------------------------------------------------------------------------------------
// Options
// ---------------------------------------------------------------------------------------------------------------------

/// One ignored event (05 §4.4), from `--ignore` or from `tests/oracle_divergences.toml`.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct IgnoreRule {
    pub event: String,
    pub game_phase: Option<u8>,
    pub reason: String,
    pub approved_by: String,
    /// declared in a divergences file (true) or on the command line (false)
    pub declared: bool,
    /// only for `rng_draw` / `config_read` (and the header `choices`): the rule covers the choices and rolls whose key
    /// starts with one of these prefixes (e.g. the Godot-only attribution keys a pack rewrote for every role); empty =
    /// every event of that name
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub key_prefixes: Vec<String>,
}

impl IgnoreRule {
    /// Does the rule cover the draw / choice `key`? (a rule without `key_prefixes` covers every key)
    pub fn covers_key(&self, key: &str) -> bool {
        self.key_prefixes.is_empty() || self.key_prefixes.iter().any(|p| key.starts_with(p.as_str()))
    }

    /// `tether_removed@1` -> event + game phase.
    pub fn parse_cli(s: &str) -> Result<IgnoreRule, String> {
        let (ev, ph) = match s.split_once('@') {
            Some((e, p)) => (e, Some(p.parse::<u8>().map_err(|_| format!("bad phase in --ignore {s:?}"))?)),
            None => (s, None),
        };
        if ev.is_empty() {
            return Err(format!("empty event name in --ignore {s:?}"));
        }
        Ok(IgnoreRule { event: ev.to_string(), game_phase: ph, reason: "command line".into(), approved_by: String::new(), declared: false, key_prefixes: Vec::new() })
    }

    pub fn label(&self) -> String {
        match self.game_phase {
            Some(p) => format!("{}@{}", self.event, p),
            None => self.event.clone(),
        }
    }
}

/// `tests/oracle_divergences.toml` (05 §4.4).
pub fn parse_divergences(text: &str) -> Result<Vec<IgnoreRule>, String> {
    #[derive(serde::Deserialize)]
    struct Item {
        event: String,
        game_phase: Option<u8>,
        #[serde(default)]
        reason: String,
        #[serde(default)]
        approved_by: String,
        #[serde(default)]
        key_prefixes: Vec<String>,
    }
    #[derive(serde::Deserialize)]
    struct File {
        #[serde(default)]
        ignore: Vec<Item>,
    }
    let f: File = toml::from_str(text).map_err(|e| e.to_string())?;
    Ok(f
        .ignore
        .into_iter()
        .map(|i| IgnoreRule {
            event: i.event,
            game_phase: i.game_phase,
            reason: i.reason,
            approved_by: i.approved_by,
            declared: true,
            key_prefixes: i.key_prefixes,
        })
        .collect())
}

/// An approved divergence (`[[exception]]` of `tests/oracle_divergences.toml`): a DIFF of exactly these journals is
/// reported as `approved_divergence` when EVERY divergence of the comparison falls inside the scope below (one
/// divergence outside it and the journal stays DIFF, so an exception never hides a new, different divergence). Only
/// applied when `approved_by` is filled.
#[derive(Clone, Debug, Serialize, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exception {
    pub id: String,
    /// journal paths without `.jsonl`, relative to the repository root (`oracle/p4/m2_optical_sight__default`); a
    /// journal matches when its path ends with one of them (after `\` -> `/`); `oracle/p4/*` (or `oracle/human/p4_*`)
    /// matches every journal of the folder (whose name starts with the prefix)
    pub journals: Vec<String>,
    /// divergence categories allowed (`CATEGORIES`)
    pub categories: Vec<String>,
    /// entity / event identities allowed (`Divergence::id`); empty = any. A divergence without an id passes.
    #[serde(default)]
    pub entities: Vec<String>,
    /// event names allowed (`Divergence::ev`, `tick` for samples); empty = any
    #[serde(default)]
    pub events: Vec<String>,
    /// field names allowed (`x`, `face`, `targets`, `text`, `pt`, ...; the part before the first `.` / `[` is also
    /// accepted); empty = any
    #[serde(default)]
    pub fields: Vec<String>,
    /// `[first, last]` frame `f` allowed
    #[serde(default)]
    pub frames: Option<[i64; 2]>,
    /// largest numeric delta allowed on any field (yalms for positions, degrees for faces, seconds for times)
    #[serde(default)]
    pub max_delta: Option<f64>,
    /// smallest numeric delta allowed (e.g. a constant time offset); with `max_delta`, a band
    #[serde(default)]
    pub min_delta: Option<f64>,
    /// Additions approved as such (R7, the statuses of the player actions): in these journals, the statuses with these
    /// game Status ids are taken out of both samples' `st` lists and their `status_added` / `status_removed` /
    /// `status_param` lines are ignored, and the `action_effect` lines with these game Action ids (`strip_aids`) are
    /// ignored; counted under `ignored` as `approved:<id>`. Nothing else is touched. Such an exception may have an empty
    /// `categories`.
    #[serde(default)]
    pub strip_sids: Vec<u32>,
    #[serde(default)]
    pub strip_aids: Vec<u32>,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub approved_by: String,
}

impl Exception {
    pub fn matches_journal(&self, path: &str) -> bool {
        let p = path.replace('\\', "/");
        let p = p.strip_suffix(".jsonl").unwrap_or(&p);
        self.journals.iter().any(|j| {
            let j = j.replace('\\', "/");
            // `dir/prefix*`: every journal of that folder whose name starts with `prefix`
            if let Some(pre) = j.strip_suffix('*') {
                return p.starts_with(pre) || p.contains(&format!("/{pre}"));
            }
            p == j || p.ends_with(&format!("/{j}"))
        })
    }

    pub fn covers(&self, d: &Divergence) -> bool {
        if !self.categories.iter().any(|c| c == d.category) {
            return false;
        }
        if let (false, Some(id)) = (self.entities.is_empty(), &d.id) {
            if !self.entities.contains(id) {
                return false;
            }
        }
        if !self.events.is_empty() && !d.ev.as_ref().is_some_and(|e| self.events.contains(e)) {
            return false;
        }
        if let Some([a, b]) = self.frames {
            if d.f < a || d.f > b {
                return false;
            }
        }
        d.diffs.iter().all(|fd| {
            let head = fd.field.split(['.', '[']).next().unwrap_or("");
            let field_ok = self.fields.is_empty() || self.fields.iter().any(|f| *f == fd.field || f == head);
            let delta_ok = match fd.delta {
                Some(x) => self.max_delta.map_or(true, |m| x <= m) && self.min_delta.map_or(true, |m| x >= m),
                None => true,
            };
            field_ok && delta_ok
        })
    }
}

/// The `[[exception]]` entries of `tests/oracle_divergences.toml`.
pub fn parse_exceptions(text: &str) -> Result<Vec<Exception>, String> {
    #[derive(serde::Deserialize)]
    struct File {
        #[serde(default)]
        exception: Vec<Exception>,
    }
    let f: File = toml::from_str(text).map_err(|e| e.to_string())?;
    for e in &f.exception {
        if let Some(c) = e.categories.iter().find(|c| !CATEGORIES.contains(&c.as_str())) {
            return Err(format!("exception {}: unknown category {c:?}", e.id));
        }
        let strips = !e.strip_sids.is_empty() || !e.strip_aids.is_empty();
        if e.journals.is_empty() || (e.categories.is_empty() && !strips) {
            return Err(format!("exception {}: journals and categories (or strip_sids / strip_aids) must not be empty", e.id));
        }
    }
    Ok(f.exception)
}

#[derive(Clone, Debug)]
pub struct DiffOptions {
    /// yalms (05 §4.6)
    pub pos_tol: f64,
    /// degrees
    pub face_tol: f64,
    /// yalms; `None` = heights are not compared (`--no-height`)
    pub y_tol: Option<f64>,
    /// seconds, `t`, `pt`, `cast`, `dur`, `ago`, `hitbox`, `since` (both sides are rounded to 1e-4)
    pub time_tol: f64,
    pub speed_tol: f64,
    pub tick_left_tol: f64,
    pub ignore: Vec<IgnoreRule>,
    pub compare_names: bool,
    /// stop on a header mismatch (05 §4.2)
    pub check_header: bool,
    /// divergences kept per category in the report (counts are always complete)
    pub max_report: usize,
    /// `None` = compare `rng_draw` / `config_read` when both journals are schema 2; `Some(false)` = never
    pub compare_draws: Option<bool>,
    /// approved divergences scoped to journals (`[[exception]]`)
    pub exceptions: Vec<Exception>,
}

impl Default for DiffOptions {
    fn default() -> DiffOptions {
        DiffOptions {
            pos_tol: 0.002,
            face_tol: 0.5,
            y_tol: Some(0.05),
            time_tol: 1e-4 + 1e-9,
            speed_tol: 1e-3 + 1e-9,
            tick_left_tol: 1.0 / 60.0 + 1e-4,
            ignore: Vec::new(),
            compare_names: false,
            check_header: true,
            max_report: 50,
            compare_draws: None,
            exceptions: Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Streaming reader
// ---------------------------------------------------------------------------------------------------------------------

/// The lines of one frame `f`: events first (file order), then the sample.
#[derive(Debug, Default)]
pub struct Frame {
    pub f: i64,
    pub events: Vec<(usize, Value)>,
    pub tick: Option<(usize, Value)>,
}

pub struct Reader {
    pub name: String,
    lines: Box<dyn Iterator<Item = std::io::Result<String>>>,
    line_no: usize,
    pub header: Value,
    pub header_line: usize,
    pub verdict: Option<(usize, Value)>,
    pending: Option<(usize, Value)>,
}

impl Reader {
    pub fn open(path: &std::path::Path) -> Result<Reader, String> {
        let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Reader::new(Box::new(BufReader::new(file)), path.display().to_string())
    }

    pub fn from_text(text: &str, name: &str) -> Result<Reader, String> {
        Reader::new(Box::new(std::io::Cursor::new(text.as_bytes().to_vec())), name.to_string())
    }

    pub fn new(read: Box<dyn BufRead>, name: String) -> Result<Reader, String> {
        let mut r = Reader { name, lines: Box::new(read.lines()), line_no: 0, header: Value::Null, header_line: 0, verdict: None, pending: None };
        match r.read_line()? {
            Some((ln, v)) if v["type"] == "header" => {
                r.header = v;
                r.header_line = ln;
            }
            Some((ln, _)) => return Err(format!("{}:{ln}: the first line is not a journal header", r.name)),
            None => return Err(format!("{}: empty journal", r.name)),
        }
        Ok(r)
    }

    fn read_line(&mut self) -> Result<Option<(usize, Value)>, String> {
        loop {
            let Some(l) = self.lines.next() else { return Ok(None) };
            self.line_no += 1;
            let l = l.map_err(|e| format!("{}:{}: {e}", self.name, self.line_no))?;
            let l = l.trim();
            if l.is_empty() {
                continue;
            }
            let v: Value = serde_json::from_str(l).map_err(|e| format!("{}:{}: invalid JSON: {e}", self.name, self.line_no))?;
            return Ok(Some((self.line_no, v)));
        }
    }

    pub fn schema(&self) -> i64 {
        self.header["schema"].as_i64().unwrap_or(1)
    }

    pub fn next_frame(&mut self) -> Result<Option<Frame>, String> {
        let mut frame: Option<Frame> = None;
        loop {
            let item = match self.pending.take() {
                Some(x) => Some(x),
                None => self.read_line()?,
            };
            let Some((ln, v)) = item else { break };
            match v["type"].as_str() {
                Some("verdict") => {
                    self.verdict = Some((ln, v));
                    break;
                }
                Some("event") | Some("tick") => {
                    let f = v["f"].as_i64().unwrap_or(-1);
                    match &mut frame {
                        None => frame = Some(Frame { f, ..Default::default() }),
                        Some(fr) if fr.f != f => {
                            self.pending = Some((ln, v));
                            return Ok(frame);
                        }
                        _ => {}
                    }
                    let fr = frame.as_mut().unwrap();
                    if v["type"] == "tick" {
                        fr.tick = Some((ln, v));
                    } else {
                        fr.events.push((ln, v));
                    }
                }
                _ => {}
            }
        }
        Ok(frame)
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Report
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
pub struct FieldDiff {
    pub field: String,
    pub a: Value,
    pub b: Value,
    /// numeric difference (angular for `face`)
    pub delta: Option<f64>,
    /// the tolerance that applied, when numeric
    pub tol: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Divergence {
    pub category: &'static str,
    /// `changed` | `only_a` | `only_b` | `shifted`
    pub kind: &'static str,
    pub f: i64,
    pub t: Option<f64>,
    pub line_a: Option<usize>,
    pub line_b: Option<usize>,
    pub ev: Option<String>,
    pub id: Option<String>,
    pub diffs: Vec<FieldDiff>,
    /// the lines (event) or entities (tick) themselves, when small
    pub a: Option<Value>,
    pub b: Option<Value>,
    /// frames of shift (`shifted`: B - A)
    pub shift_frames: Option<i64>,
    /// distance-to-threshold information for hits and fails (05 §4.5)
    pub hint: Option<Value>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct EntityStat {
    /// largest ground distance between the two samples (yalms)
    pub max_pos: f64,
    pub max_pos_f: i64,
    /// frames beyond the position tolerance
    pub frames_out: usize,
    pub max_y: f64,
    pub max_face: f64,
    /// frames where some field of the entity diverged
    pub frames_diverged: usize,
    /// first and last of those frames (-1 = none)
    pub first_div_f: i64,
    pub last_div_f: i64,
}

#[derive(Debug, Serialize)]
pub struct Report {
    /// `identical` | `within_tol` | `DIFF` | `config_mismatch`
    pub status: String,
    pub a: String,
    pub b: String,
    pub frames_a: usize,
    pub frames_b: usize,
    pub frames_compared: usize,
    pub events_compared: usize,
    pub ticks_compared: usize,
    /// total divergences per category (complete)
    pub counts: BTreeMap<String, usize>,
    /// kept divergences, at most `max_report` per category, in file order
    pub divergences: Vec<Divergence>,
    pub entities: BTreeMap<String, EntityStat>,
    /// differences that exist but are inside the tolerances
    pub within_tol_fields: usize,
    pub max_pos_diff: f64,
    /// events ignored, `name` or `name@phase` -> count
    pub ignored: BTreeMap<String, usize>,
    /// divergence rules applied that nobody approved (05 §4.4)
    pub unapproved: Vec<IgnoreRule>,
    /// approved exceptions that apply to this journal (ids); the status is `approved_divergence` when they cover
    /// every divergence
    pub approved: Vec<String>,
    /// divergences outside the scope of every applicable approved exception
    pub uncovered: usize,
    /// the first of them (when some exception applies), to see what an exception does not cover
    pub first_uncovered: Option<Value>,
    pub schema_a: i64,
    pub schema_b: i64,
    /// `rng_draw` / `config_read` were compared
    pub draws_compared: bool,
    #[serde(skip)]
    pub max_report: usize,
}

impl Report {
    pub fn total(&self) -> usize {
        self.counts.values().sum()
    }

    /// Conforming: identical, within the tolerances, or an approved divergence (every divergence inside the scope of
    /// an approved `[[exception]]`).
    pub fn is_identical(&self) -> bool {
        self.status == "identical" || self.status == "within_tol" || self.status == "approved_divergence"
    }

    pub fn first(&self, category: &str) -> Option<&Divergence> {
        self.divergences.iter().find(|d| d.category == category)
    }

    /// Machine-readable summary (05 §2.5 `--json`): everything but the bulky raw lines of the divergences.
    pub fn summary_json(&self) -> Value {
        let first: BTreeMap<&str, Value> = CATEGORIES
            .iter()
            .filter_map(|c| self.first(c).map(|d| (*c, brief(d))))
            .collect();
        json!({
            "status": self.status,
            "a": self.a, "b": self.b,
            "schema_a": self.schema_a, "schema_b": self.schema_b,
            "frames_a": self.frames_a, "frames_b": self.frames_b, "frames_compared": self.frames_compared,
            "events_compared": self.events_compared, "ticks_compared": self.ticks_compared,
            "draws_compared": self.draws_compared,
            "counts": self.counts,
            "total": self.total(),
            "first": first,
            "entities": self.entities,
            "max_pos_diff": self.max_pos_diff,
            "within_tol_fields": self.within_tol_fields,
            "ignored": self.ignored,
            "unapproved_divergences": self.unapproved,
            "approved_exceptions": self.approved,
            "uncovered": self.uncovered,
            "first_uncovered": self.first_uncovered,
        })
    }

    pub fn full_json(&self) -> Value {
        let mut v = self.summary_json();
        v["divergences"] = serde_json::to_value(&self.divergences).unwrap_or(Value::Null);
        v
    }
}

fn brief(d: &Divergence) -> Value {
    json!({
        "kind": d.kind, "f": d.f, "t": d.t, "line_a": d.line_a, "line_b": d.line_b, "ev": d.ev, "id": d.id,
        "diffs": d.diffs, "shift_frames": d.shift_frames, "hint": d.hint,
    })
}

// ---------------------------------------------------------------------------------------------------------------------
// Field comparison
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
enum Cls {
    Exact,
    Time,
    Pos,
    Y,
    Face,
    Speed,
    TickLeft,
    Skip,
}

fn classify(key: &str, opt: &DiffOptions) -> Cls {
    match key {
        "t" | "pt" | "cast" | "dur" | "ago" | "hitbox" | "since" => Cls::Time,
        "pos" | "x" | "z" => Cls::Pos,
        "y" => {
            if opt.y_tol.is_some() {
                Cls::Y
            } else {
                Cls::Skip
            }
        }
        "face" => Cls::Face,
        "speed" => Cls::Speed,
        "tick_left" => Cls::TickLeft,
        "f" => Cls::Skip,
        _ => Cls::Exact,
    }
}

fn tol_of(c: Cls, opt: &DiffOptions) -> f64 {
    match c {
        Cls::Time => opt.time_tol,
        Cls::Pos => opt.pos_tol,
        Cls::Y => opt.y_tol.unwrap_or(f64::INFINITY),
        Cls::Face => opt.face_tol,
        Cls::Speed => opt.speed_tol,
        Cls::TickLeft => opt.tick_left_tol,
        Cls::Exact | Cls::Skip => 0.0,
    }
}

/// Angular distance in degrees, 0..=180.
pub fn ang_diff(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

/// Result of comparing two JSON values: out-of-tolerance differences and the count of in-tolerance nonzero ones.
#[derive(Default)]
struct Cmp {
    bad: Vec<FieldDiff>,
    within: usize,
}

fn walk(path: &str, _key: &str, cls: Cls, a: &Value, b: &Value, skip: &[&str], opt: &DiffOptions, out: &mut Cmp) {
    if cls == Cls::Skip {
        return;
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let mut keys: Vec<&String> = x.keys().chain(y.keys()).collect();
            keys.sort();
            keys.dedup();
            for k in keys {
                if skip.contains(&k.as_str()) {
                    continue;
                }
                let p = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
                let kc = classify(k, opt);
                walk(&p, k, kc, x.get(k).unwrap_or(&Value::Null), y.get(k).unwrap_or(&Value::Null), skip, opt, out);
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            if x.len() != y.len() {
                out.bad.push(FieldDiff { field: format!("{path}.len"), a: json!(x.len()), b: json!(y.len()), delta: None, tol: None });
                // still compare the common prefix: the first differing element is the most useful report
            }
            for i in 0..x.len().min(y.len()) {
                walk(&format!("{path}[{i}]"), _key, cls, &x[i], &y[i], skip, opt, out);
            }
        }
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap_or(f64::NAN), y.as_f64().unwrap_or(f64::NAN));
            if x == y {
                return;
            }
            let delta = if cls == Cls::Face { ang_diff(x, y) } else { (x - y).abs() };
            if cls != Cls::Exact && delta <= tol_of(cls, opt) {
                out.within += 1;
            } else {
                let tol = if cls == Cls::Exact { None } else { Some(tol_of(cls, opt)) };
                out.bad.push(FieldDiff { field: path.to_string(), a: Value::from(x), b: Value::from(y), delta: Some(delta), tol });
            }
        }
        _ => {
            if a != b {
                out.bad.push(FieldDiff { field: path.to_string(), a: a.clone(), b: b.clone(), delta: None, tol: None });
            }
        }
    }
}

fn compare_values(a: &Value, b: &Value, skip: &[&str], opt: &DiffOptions) -> Cmp {
    let mut c = Cmp::default();
    walk("", "", Cls::Exact, a, b, skip, opt, &mut c);
    c
}

/// Keys never compared inside an event line (`f` is the alignment key).
fn event_skip(ev: &str, opt: &DiffOptions, native_pair: bool) -> Vec<&'static str> {
    let mut s = vec!["type"];
    match ev {
        "npc_spawned" if !opt.compare_names => s.extend(["name", "name_id"]),
        // draw indices are offset by one (no cam_mode read on our side) and the call sites are Godot-only
        // `source` (rng | forced | config | replay) says how Godot obtained the value; a replay forces every value
        // the oracle drew, so it is not comparable (kind, key, n and result are)
        "rng_draw" if !native_pair => s.extend(["i", "via", "site", "callers", "options", "source"]),
        // Replaying the same roll changes its provenance from random to forced.
        "rng_draw" => s.push("source"),
        "config_read" if !native_pair => s.extend(["i", "via", "site", "callers", "stored"]),
        _ => {}
    }
    s
}

// ---------------------------------------------------------------------------------------------------------------------
// The differ
// ---------------------------------------------------------------------------------------------------------------------

struct Pending {
    f: i64,
    line: usize,
    ev: Value,
}

struct Differ<'a> {
    opt: &'a DiffOptions,
    godot_yells: Option<&'a crate::oracle::GodotYells>,
    rep: Report,
    kept: BTreeMap<&'static str, usize>,
    only_a: Vec<Pending>,
    only_b: Vec<Pending>,
    used_rules: Vec<bool>,
    phase: u8,
    prev_a: Option<Value>,
    prev_b: Option<Value>,
    effect_a: Vec<(i64, Value)>,
    effect_b: Vec<(i64, Value)>,
    compare_draws: bool,
    native_pair: bool,
    /// approved exceptions applying to this pair of journals (indices in `opt.exceptions`)
    exc: Vec<usize>,
    /// per applicable exception: it covered at least one divergence
    exc_used: Vec<bool>,
    /// approved additions of the applicable exceptions (`Exception::strip_sids` / `strip_aids`)
    strip_sids: Vec<u32>,
    strip_aids: Vec<u32>,
}

/// `st` of a sampled entity without the statuses whose sid is in `sids` (approved additions).
fn strip_statuses(e: &Value, sids: &[u32]) -> Value {
    let mut e = e.clone();
    if let Some(st) = e.get_mut("st").and_then(|s| s.as_array_mut()) {
        st.retain(|s| !s["sid"].as_u64().is_some_and(|x| sids.contains(&(x as u32))));
    }
    e
}

fn evname(v: &Value) -> &str {
    v["ev"].as_str().unwrap_or("")
}

impl<'a> Differ<'a> {
    /// Scope check of one divergence against the applicable approved exceptions.
    fn check_scope(&mut self, d: &Divergence) {
        let mut covered = false;
        for (k, &i) in self.exc.iter().enumerate() {
            if self.opt.exceptions[i].covers(d) {
                self.exc_used[k] = true;
                covered = true;
            }
        }
        if !covered {
            self.rep.uncovered += 1;
            if self.rep.first_uncovered.is_none() && !self.exc.is_empty() {
                self.rep.first_uncovered = Some(brief(d));
            }
        }
    }

    fn push(&mut self, d: Divergence) {
        self.check_scope(&d);
        *self.rep.counts.entry(d.category.to_string()).or_insert(0) += 1;
        let kept = self.kept.entry(d.category).or_insert(0);
        if *kept < self.opt.max_report {
            *kept += 1;
            self.rep.divergences.push(d);
        }
    }

    /// Filter out ignored events; counts them.
    fn keep_event(&mut self, ev: &Value) -> bool {
        let name = evname(ev);
        if !self.native_pair && ORACLE_ONLY_EXCLUSIONS.contains(&name) {
            *self.rep.ignored.entry(name.to_string()).or_insert(0) += 1;
            return false;
        }
        if (name == "rng_draw" || name == "config_read") && !self.compare_draws {
            *self.rep.ignored.entry(name.to_string()).or_insert(0) += 1;
            return false;
        }
        if !self.native_pair && name == "config_read" && ev["logic"] == Value::Bool(false) {
            return false;
        }
        // approved additions (R7): the statuses and the action lines of the player actions
        let sid_of = |v: &Value| v["sid"].as_u64().map(|x| x as u32);
        if matches!(name, "status_added" | "status_removed" | "status_param") && sid_of(ev).is_some_and(|s| self.strip_sids.contains(&s)) {
            *self.rep.ignored.entry(format!("approved:{name}")).or_insert(0) += 1;
            return false;
        }
        if name == "action_effect" && ev["aid"].as_u64().is_some_and(|a| self.strip_aids.contains(&(a as u32))) {
            *self.rep.ignored.entry("approved:action_effect".to_string()).or_insert(0) += 1;
            return false;
        }
        // the oracle's scripted input of a human seat (tea_oracle_input.gd): replayed as commands, not a sim event
        if !self.native_pair && name == "input" {
            *self.rep.ignored.entry(name.to_string()).or_insert(0) += 1;
            return false;
        }
        for (i, r) in self.opt.ignore.iter().enumerate() {
            if r.event == name && r.game_phase.map_or(true, |p| p == self.phase) && ev["key"].as_str().map_or(r.key_prefixes.is_empty(), |k| r.covers_key(k)) {
                self.used_rules[i] = true;
                *self.rep.ignored.entry(r.label()).or_insert(0) += 1;
                return false;
            }
        }
        true
    }

    fn events_equal(&self, (line_a, a): (usize, &Value), (_, b): (usize, &Value)) -> Cmp {
        let name = evname(a);
        let mut compared = compare_values(a, b, &event_skip(name, self.opt, self.native_pair), self.opt);
        if self.godot_yells.is_some_and(|yells| yells.equivalent(line_a, a, b)) {
            compared.bad.retain(|difference| difference.field != "text_fr");
        }
        compared
    }

    fn compare_frame(&mut self, fa: Option<&Frame>, fb: Option<&Frame>) {
        let f = fa.map(|x| x.f).or(fb.map(|x| x.f)).unwrap_or(-1);
        // phase for `--ignore ev@N`: the last sample's phase (either side)
        for fr in [fb, fa].into_iter().flatten() {
            if let Some((_, t)) = &fr.tick {
                if let Some(p) = t["phase"].as_u64() {
                    self.phase = p as u8;
                }
            }
        }
        let ea: Vec<(usize, &Value)> = match fa {
            Some(fr) => fr.events.iter().map(|(l, v)| (*l, v)).collect::<Vec<_>>(),
            None => Vec::new(),
        };
        let eb: Vec<(usize, &Value)> = match fb {
            Some(fr) => fr.events.iter().map(|(l, v)| (*l, v)).collect::<Vec<_>>(),
            None => Vec::new(),
        };
        let ea: Vec<(usize, &Value)> = ea.into_iter().filter(|(_, v)| self.keep_event(v)).collect();
        let eb: Vec<(usize, &Value)> = eb.into_iter().filter(|(_, v)| self.keep_event(v)).collect();
        // effects ring for hints
        for (_, v) in &ea {
            if evname(v) == "action_effect" {
                self.effect_a.push((f, (*v).clone()));
                if self.effect_a.len() > 12 {
                    self.effect_a.remove(0);
                }
            }
        }
        for (_, v) in &eb {
            if evname(v) == "action_effect" {
                self.effect_b.push((f, (*v).clone()));
                if self.effect_b.len() > 12 {
                    self.effect_b.remove(0);
                }
            }
        }
        self.rep.events_compared += ea.len().max(eb.len());
        self.compare_events(f, &ea, &eb, fa.and_then(|x| x.tick.as_ref()), fb.and_then(|x| x.tick.as_ref()));
        match (fa.and_then(|x| x.tick.as_ref()), fb.and_then(|x| x.tick.as_ref())) {
            (Some(ta), Some(tb)) => {
                self.rep.ticks_compared += 1;
                self.compare_ticks(f, ta, tb);
            }
            (Some((la, ta)), None) => self.push(Divergence {
                category: "entity", kind: "only_a", f, t: ta["t"].as_f64(), line_a: Some(*la), line_b: None, ev: Some("tick".into()),
                id: None, diffs: vec![], a: None, b: None, shift_frames: None, hint: None,
            }),
            (None, Some((lb, tb))) => self.push(Divergence {
                category: "entity", kind: "only_b", f, t: tb["t"].as_f64(), line_a: None, line_b: Some(*lb), ev: Some("tick".into()),
                id: None, diffs: vec![], a: None, b: None, shift_frames: None, hint: None,
            }),
            (None, None) => {}
        }
        if let Some((_, t)) = fa.and_then(|x| x.tick.as_ref()) {
            self.prev_a = Some(t.clone());
        }
        if let Some((_, t)) = fb.and_then(|x| x.tick.as_ref()) {
            self.prev_b = Some(t.clone());
        }
    }

    fn compare_events(&mut self, f: i64, ea: &[(usize, &Value)], eb: &[(usize, &Value)], ta: Option<&(usize, Value)>, tb: Option<&(usize, Value)>) {
        let (n, m) = (ea.len(), eb.len());
        if n == 0 && m == 0 {
            return;
        }
        // matrix of tolerant equality (only when needed)
        let mut pairs: Vec<(Option<usize>, Option<usize>)> = Vec::new();
        let fast = n == m && (0..n).all(|i| self.events_equal(ea[i], eb[i]).bad.is_empty());
        if fast {
            for i in 0..n {
                let c = self.events_equal(ea[i], eb[i]);
                self.rep.within_tol_fields += c.within;
            }
            return;
        }
        if n * m <= 4_000_000 {
            let mut eq = vec![false; n * m];
            for i in 0..n {
                for j in 0..m {
                    eq[i * m + j] = evname(ea[i].1) == evname(eb[j].1) && self.events_equal(ea[i], eb[j]).bad.is_empty();
                }
            }
            let mut dp = vec![0u32; (n + 1) * (m + 1)];
            for i in (0..n).rev() {
                for j in (0..m).rev() {
                    dp[i * (m + 1) + j] = if eq[i * m + j] {
                        dp[(i + 1) * (m + 1) + j + 1] + 1
                    } else {
                        dp[(i + 1) * (m + 1) + j].max(dp[i * (m + 1) + j + 1])
                    };
                }
            }
            let (mut i, mut j) = (0, 0);
            while i < n || j < m {
                if i < n && j < m && eq[i * m + j] && dp[i * (m + 1) + j] == dp[(i + 1) * (m + 1) + j + 1] + 1 {
                    pairs.push((Some(i), Some(j)));
                    i += 1;
                    j += 1;
                } else if i < n && (j == m || dp[(i + 1) * (m + 1) + j] >= dp[i * (m + 1) + j + 1]) {
                    pairs.push((Some(i), None));
                    i += 1;
                } else {
                    pairs.push((None, Some(j)));
                    j += 1;
                }
            }
        } else {
            for k in 0..n.max(m) {
                pairs.push((if k < n { Some(k) } else { None }, if k < m { Some(k) } else { None }));
            }
        }
        // matched pairs: count in-tolerance differences; gaps: pair same-name events as "changed"
        let mut gap_a: Vec<usize> = Vec::new();
        let mut gap_b: Vec<usize> = Vec::new();
        let mut gaps: Vec<(Vec<usize>, Vec<usize>)> = Vec::new();
        for (x, y) in &pairs {
            match (x, y) {
                (Some(i), Some(j)) => {
                    let c = self.events_equal(ea[*i], eb[*j]);
                    if c.bad.is_empty() {
                        self.rep.within_tol_fields += c.within;
                        if !gap_a.is_empty() || !gap_b.is_empty() {
                            gaps.push((std::mem::take(&mut gap_a), std::mem::take(&mut gap_b)));
                        }
                        continue;
                    }
                    gap_a.push(*i);
                    gap_b.push(*j);
                }
                (Some(i), None) => gap_a.push(*i),
                (None, Some(j)) => gap_b.push(*j),
                (None, None) => {}
            }
        }
        if !gap_a.is_empty() || !gap_b.is_empty() {
            gaps.push((gap_a, gap_b));
        }
        for (ga, gb) in gaps {
            let mut used = vec![false; ga.len()];
            for &j in &gb {
                let name = evname(eb[j].1);
                let found = ga.iter().enumerate().position(|(k, &i)| !used[k] && evname(ea[i].1) == name && same_identity(ea[i].1, eb[j].1));
                let found = found.or_else(|| ga.iter().enumerate().position(|(k, &i)| !used[k] && evname(ea[i].1) == name));
                match found {
                    Some(k) => {
                        used[k] = true;
                        let i = ga[k];
                        let c = self.events_equal(ea[i], eb[j]);
                        let hint = self.event_hint(ea[i].1, eb[j].1, &c.bad, ta, tb);
                        let ev = evname(ea[i].1).to_string();
                        self.push(Divergence {
                            category: if ev == "rng_draw" || ev == "config_read" { "draw" } else { "event" },
                            kind: "changed", f, t: ea[i].1["t"].as_f64(), line_a: Some(ea[i].0), line_b: Some(eb[j].0),
                            ev: Some(ev), id: ident(ea[i].1), diffs: c.bad, a: Some(ea[i].1.clone()), b: Some(eb[j].1.clone()),
                            shift_frames: None, hint,
                        });
                    }
                    None => self.pending_b(f, eb[j].0, eb[j].1),
                }
            }
            for (k, &i) in ga.iter().enumerate() {
                if !used[k] {
                    self.pending_a(f, ea[i].0, ea[i].1);
                }
            }
        }
    }

    fn pending_a(&mut self, f: i64, line: usize, ev: &Value) {
        self.only_a.push(Pending { f, line, ev: ev.clone() });
    }
    fn pending_b(&mut self, f: i64, line: usize, ev: &Value) {
        self.only_b.push(Pending { f, line, ev: ev.clone() });
    }

    fn players_of(tick: &Value) -> BTreeMap<String, (f64, f64)> {
        let mut m = BTreeMap::new();
        if let Some(ents) = tick["ents"].as_array() {
            for e in ents {
                if let (Some(id), Some(x), Some(z)) = (e["id"].as_str(), e["x"].as_f64(), e["z"].as_f64()) {
                    if !id.contains('#') {
                        m.insert(id.to_string(), (x, z));
                    }
                }
            }
        }
        m
    }

    /// Distance-to-threshold information (05 §4.5). The journal has no shape, so the report gives distances: for an
    /// `action_effect` whose `targets` differ, the ground distance from the effect position to the players that are
    /// only on one side, with the largest distance of a player both sides hit; the true shape edge lies between.
    fn event_hint(&self, a: &Value, b: &Value, bad: &[FieldDiff], ta: Option<&(usize, Value)>, tb: Option<&(usize, Value)>) -> Option<Value> {
        if evname(a) != "action_effect" || !bad.iter().any(|d| d.field.starts_with("targets")) {
            return None;
        }
        let pos = b["pos"].as_array().or(a["pos"].as_array())?;
        let (px, pz) = (pos.first()?.as_f64()?, pos.get(1)?.as_f64()?);
        let sa: Vec<String> = a["targets"].as_array()?.iter().filter_map(|v| v.as_str().map(String::from)).collect();
        let sb: Vec<String> = b["targets"].as_array()?.iter().filter_map(|v| v.as_str().map(String::from)).collect();
        // samples: previous frame and current frame of the journal that carries the player positions (A, else B)
        let cur = ta.map(|t| &t.1).or(tb.map(|t| &t.1));
        let prev = self.prev_a.as_ref().or(self.prev_b.as_ref());
        let dist = |tick: Option<&Value>, id: &str| -> Option<f64> {
            let m = Self::players_of(tick?);
            let (x, z) = m.get(id)?;
            Some(((x - px).powi(2) + (z - pz).powi(2)).sqrt())
        };
        let round = |v: Option<f64>| v.map(|d| (d * 10000.0).round() / 10000.0);
        let describe = |id: &String| json!({"id": id, "dist_prev_frame": round(dist(prev, id)), "dist_this_frame": round(dist(cur, id))});
        let only_a: Vec<Value> = sa.iter().filter(|i| !sb.contains(i)).map(describe).collect();
        let only_b: Vec<Value> = sb.iter().filter(|i| !sa.contains(i)).map(describe).collect();
        let common: Vec<&String> = sa.iter().filter(|i| sb.contains(i)).collect();
        let common_max = common.iter().filter_map(|i| dist(prev, i)).fold(None, |m: Option<f64>, d| Some(m.map_or(d, |x| x.max(d))));
        Some(json!({
            "effect_pos": [px, pz], "aid": b["aid"], "src": b["src"],
            "only_in_a": only_a, "only_in_b": only_b, "max_dist_of_players_hit_by_both": round(common_max),
            "note": "positions are those of the journal samples; hit tests use the exact shape edge, which lies between the distances above",
        }))
    }

    fn fail_hint(&self, side_a: bool, f: i64, tick: Option<&Value>) -> Option<Value> {
        let ring = if side_a { &self.effect_a } else { &self.effect_b };
        let (ef, ev) = ring.iter().rev().find(|(ef, _)| f - *ef <= 120)?;
        let pos = ev["pos"].as_array()?;
        let (px, pz) = (pos.first()?.as_f64()?, pos.get(1)?.as_f64()?);
        let prev = if side_a { self.prev_a.as_ref() } else { self.prev_b.as_ref() };
        let snap = prev.or(tick)?;
        let mut near: Vec<(String, f64)> = Self::players_of(snap)
            .into_iter()
            .map(|(id, (x, z))| (id, (((x - px).powi(2) + (z - pz).powi(2)).sqrt() * 10000.0).round() / 10000.0))
            .collect();
        near.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        near.truncate(4);
        Some(json!({
            "last_effect": {"f": ef, "aid": ev["aid"], "src": ev["src"], "pos": ev["pos"], "targets": ev["targets"]},
            "nearest_players": near.iter().map(|(i, d)| json!({"id": i, "dist": d})).collect::<Vec<_>>(),
            "note": "ground distance from the last action_effect position (previous sample); the shape edge is not in the journal",
        }))
    }

    fn compare_ticks(&mut self, f: i64, ta: &(usize, Value), tb: &(usize, Value)) {
        let t = tb.1["t"].as_f64();
        // frame-level fields
        let c = compare_values(&json!({"t": ta.1["t"], "pt": ta.1["pt"], "phase": ta.1["phase"]}),
            &json!({"t": tb.1["t"], "pt": tb.1["pt"], "phase": tb.1["phase"]}), &[], self.opt);
        self.rep.within_tol_fields += c.within;
        if !c.bad.is_empty() {
            self.push(Divergence {
                category: "flags", kind: "changed", f, t, line_a: Some(ta.0), line_b: Some(tb.0), ev: Some("tick".into()), id: None,
                diffs: c.bad, a: None, b: None, shift_frames: None, hint: None,
            });
        }
        let ents_a = ta.1["ents"].as_array().cloned().unwrap_or_default();
        let ents_b = tb.1["ents"].as_array().cloned().unwrap_or_default();
        let map_a: BTreeMap<&str, &Value> = ents_a.iter().filter_map(|e| e["id"].as_str().map(|i| (i, e))).collect();
        let map_b: BTreeMap<&str, &Value> = ents_b.iter().filter_map(|e| e["id"].as_str().map(|i| (i, e))).collect();
        for (id, ea) in &map_a {
            if !map_b.contains_key(id) {
                self.push(Divergence {
                    category: "entity", kind: "only_a", f, t, line_a: Some(ta.0), line_b: Some(tb.0), ev: Some("tick".into()),
                    id: Some(id.to_string()), diffs: vec![], a: Some((*ea).clone()), b: None, shift_frames: None, hint: None,
                });
            }
        }
        for (id, eb) in &map_b {
            if !map_a.contains_key(id) {
                self.push(Divergence {
                    category: "entity", kind: "only_b", f, t, line_a: Some(ta.0), line_b: Some(tb.0), ev: Some("tick".into()),
                    id: Some(id.to_string()), diffs: vec![], a: None, b: Some((*eb).clone()), shift_frames: None, hint: None,
                });
            }
        }
        for (id, ea) in &map_a {
            let Some(eb) = map_b.get(id) else { continue };
            if self.strip_sids.is_empty() {
                self.compare_entity(f, t, ta.0, tb.0, id, ea, eb);
            } else {
                let (sa, sb) = (strip_statuses(ea, &self.strip_sids), strip_statuses(eb, &self.strip_sids));
                self.compare_entity(f, t, ta.0, tb.0, id, &sa, &sb);
            }
        }
    }

    fn compare_entity(&mut self, f: i64, t: Option<f64>, la: usize, lb: usize, id: &str, a: &Value, b: &Value) {
        let c = compare_values(a, b, &["id"], self.opt);
        self.rep.within_tol_fields += c.within;
        let stat = self.rep.entities.entry(id.to_string()).or_default();
        // position error, tolerance-independent
        if let (Some(ax), Some(az), Some(bx), Some(bz)) = (a["x"].as_f64(), a["z"].as_f64(), b["x"].as_f64(), b["z"].as_f64()) {
            let d = ((ax - bx).powi(2) + (az - bz).powi(2)).sqrt();
            if d > stat.max_pos {
                stat.max_pos = d;
                stat.max_pos_f = f;
            }
            if (ax - bx).abs().max((az - bz).abs()) > self.opt.pos_tol {
                stat.frames_out += 1;
            }
            if d > self.rep.max_pos_diff {
                self.rep.max_pos_diff = d;
            }
        }
        if let (Some(ay), Some(by)) = (a["y"].as_f64(), b["y"].as_f64()) {
            stat.max_y = stat.max_y.max((ay - by).abs());
        }
        if let (Some(af), Some(bf)) = (a["face"].as_f64(), b["face"].as_f64()) {
            stat.max_face = stat.max_face.max(ang_diff(af, bf));
        }
        if c.bad.is_empty() {
            return;
        }
        if stat.frames_diverged == 0 {
            stat.first_div_f = f;
        }
        stat.last_div_f = f;
        stat.frames_diverged += 1;
        let mut by_cat: BTreeMap<&'static str, Vec<FieldDiff>> = BTreeMap::new();
        for d in c.bad {
            let head = d.field.split(['.', '[']).next().unwrap_or("");
            let cat = match head {
                "x" | "z" => "position",
                "y" => "height",
                "face" => "facing",
                "st" => "status",
                _ => "flags",
            };
            by_cat.entry(cat).or_default().push(d);
        }
        for (cat, diffs) in by_cat {
            // keep the bulk of per-frame divergences out of memory: first few per (category, entity)
            let key = format!("{cat}:{id}");
            let seen = self.rep.counts.get(&format!("#{key}")).copied().unwrap_or(0);
            *self.rep.counts.entry(format!("#{key}")).or_insert(0) += 1;
            let div = Divergence {
                category: cat, kind: "changed", f, t, line_a: Some(la), line_b: Some(lb), ev: Some("tick".into()), id: Some(id.to_string()),
                diffs, a: if seen < 2 { Some(a.clone()) } else { None }, b: if seen < 2 { Some(b.clone()) } else { None },
                shift_frames: None, hint: None,
            };
            if seen < 3 {
                self.push(div);
            } else {
                self.check_scope(&div);
                *self.rep.counts.entry(cat.to_string()).or_insert(0) += 1;
            }
        }
    }

    /// Pairs the events seen on one side only: same content on both sides at a different frame is a timing
    /// divergence (with the shift), the rest are plain missing / extra events.
    fn finish_events(&mut self) {
        let mut oa = std::mem::take(&mut self.only_a);
        let ob = std::mem::take(&mut self.only_b);
        let mut shifted: Vec<(Pending, Pending)> = Vec::new();
        let mut used_b = vec![false; ob.len()];
        let mut rest_a: Vec<Pending> = Vec::new();
        for pa in oa.drain(..) {
            let name = evname(&pa.ev).to_string();
            let skip: Vec<&str> = {
                let mut s = event_skip(&name, self.opt, self.native_pair);
                s.extend(["t", "pt"]);
                s
            };
            let mut best: Option<(usize, i64)> = None;
            for (k, pb) in ob.iter().enumerate() {
                if used_b[k] || evname(&pb.ev) != name {
                    continue;
                }
                if (pb.f - pa.f).abs() > 600 {
                    continue;
                }
                if compare_values(&pa.ev, &pb.ev, &skip, self.opt).bad.is_empty() {
                    let d = (pb.f - pa.f).abs();
                    if best.map_or(true, |(_, bd)| d < bd) {
                        best = Some((k, d));
                    }
                }
            }
            match best {
                Some((k, _)) => {
                    used_b[k] = true;
                    shifted.push((pa, Pending { f: ob[k].f, line: ob[k].line, ev: ob[k].ev.clone() }));
                }
                None => rest_a.push(pa),
            }
        }
        let rest_b: Vec<Pending> = ob.into_iter().enumerate().filter(|(k, _)| !used_b[*k]).map(|(_, p)| p).collect();
        let mut all: Vec<Divergence> = Vec::new();
        for (pa, pb) in shifted {
            let ev = evname(&pa.ev).to_string();
            all.push(Divergence {
                category: "timing", kind: if pa.f == pb.f { "reordered" } else { "shifted" }, f: pa.f.min(pb.f), t: pa.ev["t"].as_f64(), line_a: Some(pa.line), line_b: Some(pb.line),
                ev: Some(ev), id: ident(&pa.ev), diffs: vec![], a: Some(pa.ev), b: Some(pb.ev), shift_frames: Some(pb.f - pa.f), hint: None,
            });
        }
        for pa in rest_a {
            let ev = evname(&pa.ev).to_string();
            let hint = if ev == "fail" { self.fail_hint(true, pa.f, None) } else { None };
            all.push(Divergence {
                category: if ev == "rng_draw" || ev == "config_read" { "draw" } else { "event" }, kind: "only_a", f: pa.f, t: pa.ev["t"].as_f64(),
                line_a: Some(pa.line), line_b: None, ev: Some(ev), id: ident(&pa.ev), diffs: vec![], a: Some(pa.ev), b: None, shift_frames: None, hint,
            });
        }
        for pb in rest_b {
            let ev = evname(&pb.ev).to_string();
            let hint = if ev == "fail" { self.fail_hint(false, pb.f, None) } else { None };
            all.push(Divergence {
                category: if ev == "rng_draw" || ev == "config_read" { "draw" } else { "event" }, kind: "only_b", f: pb.f, t: pb.ev["t"].as_f64(),
                line_a: None, line_b: Some(pb.line), ev: Some(ev), id: ident(&pb.ev), diffs: vec![], a: None, b: Some(pb.ev), shift_frames: None, hint,
            });
        }
        all.sort_by_key(|d| d.f);
        for d in all {
            self.push(d);
        }
    }
}

/// A short identity of an event for reports: the entity or target it concerns.
fn ident(ev: &Value) -> Option<String> {
    for k in ["id", "src", "tgt", "key"] {
        if let Some(s) = ev[k].as_str() {
            return Some(s.to_string());
        }
    }
    None
}

/// Same event "slot": the ids and the action / status it concerns agree.
fn same_identity(a: &Value, b: &Value) -> bool {
    ["id", "src", "tgt", "aid", "sid", "key", "tether", "icon"].iter().all(|k| a[*k] == b[*k] || a[*k].is_null() || b[*k].is_null())
}

// ---------------------------------------------------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------------------------------------------------

fn header_diffs(a: &Value, b: &Value, ignore: &[IgnoreRule], native_pair: bool) -> Vec<FieldDiff> {
    let mut out = Vec::new();
    let mut cmp = |field: &str, x: Value, y: Value| {
        if x != y {
            out.push(FieldDiff { field: field.to_string(), a: x, b: y, delta: None, tol: None });
        }
    };
    cmp("mode", a["mode"].clone(), b["mode"].clone());
    cmp("game_phase", a["game_phase"].clone(), b["game_phase"].clone());
    cmp("mechanic.index", a["mechanic"]["index"].clone(), b["mechanic"]["index"].clone());
    cmp("start.index", a["start"]["index"].clone(), b["start"]["index"].clone());
    let choices = |h: &Value| -> BTreeMap<String, Value> {
        h["choices"].as_array().map(|c| c.iter().filter_map(|x| x["key"].as_str().map(|k| (k.to_string(), x["value"].clone()))).collect()).unwrap_or_default()
    };
    let (ca, cb) = (choices(a), choices(b));
    let keys: std::collections::BTreeSet<&String> = ca.keys().chain(cb.keys()).collect();
    for k in keys {
        // a choice only the pack has (added after the Godot sim, e.g. R23 p1_hand2 / p1_embolus2) cannot be in the oracle header
        if !native_pair && !cb.contains_key(k) && ca.get(k).is_some_and(|v| !v.is_null()) && !k.starts_with('_') {
            continue;
        }
        // a choice a declared rule covers by key prefix (the Godot-only keys of a rewritten attribution, and their
        // replacements): not compared, like its draws
        if ignore.iter().any(|r| r.event == "rng_draw" && !r.key_prefixes.is_empty() && r.covers_key(k)) {
            continue;
        }
        cmp(&format!("choices.{k}"), ca.get(k).cloned().unwrap_or(Value::Null), cb.get(k).cloned().unwrap_or(Value::Null));
    }
    out
}

/// Compares two journals. Err = unreadable input (exit code 2).
pub fn diff(a: &mut Reader, b: &mut Reader, opt: &DiffOptions) -> Result<Report, String> {
    compare_journals(a, b, opt, None)
}

pub(crate) fn diff_with_godot_yells(
    a: &mut Reader,
    b: &mut Reader,
    opt: &DiffOptions,
    yells: &crate::oracle::GodotYells,
) -> Result<Report, String> {
    compare_journals(a, b, opt, Some(yells))
}

fn compare_journals(
    a: &mut Reader,
    b: &mut Reader,
    opt: &DiffOptions,
    godot_yells: Option<&crate::oracle::GodotYells>,
) -> Result<Report, String> {
    // Older xivsim builds stored the producer in the reference recorder's field.
    let native = |h: &Value| h["engine"] == "xivsim" || h["godot"] == "xivsim";
    let native_pair = native(&a.header) && native(&b.header);
    let compare_draws = match opt.compare_draws {
        Some(v) => v,
        None => a.schema() >= 2 && b.schema() >= 2,
    };
    let rep = Report {
        status: String::new(), a: a.name.clone(), b: b.name.clone(), frames_a: 0, frames_b: 0, frames_compared: 0, events_compared: 0,
        ticks_compared: 0, counts: BTreeMap::new(), divergences: Vec::new(), entities: BTreeMap::new(), within_tol_fields: 0,
        max_pos_diff: 0.0, ignored: BTreeMap::new(), unapproved: Vec::new(), approved: Vec::new(), uncovered: 0, first_uncovered: None, schema_a: a.schema(),
        schema_b: b.schema(), draws_compared: compare_draws, max_report: opt.max_report,
    };
    let exc: Vec<usize> = opt
        .exceptions
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.approved_by.is_empty() && (e.matches_journal(&a.name) || e.matches_journal(&b.name)))
        .map(|(i, _)| i)
        .collect();
    let mut d = Differ {
        opt, godot_yells, rep, kept: BTreeMap::new(), only_a: Vec::new(), only_b: Vec::new(), used_rules: vec![false; opt.ignore.len()],
        phase: b.header["game_phase"].as_u64().unwrap_or(0) as u8, prev_a: None, prev_b: None, effect_a: Vec::new(), effect_b: Vec::new(),
        compare_draws, native_pair, exc_used: vec![false; exc.len()],
        strip_sids: exc.iter().flat_map(|&i| opt.exceptions[i].strip_sids.iter().copied()).collect(),
        strip_aids: exc.iter().flat_map(|&i| opt.exceptions[i].strip_aids.iter().copied()).collect(),
        exc,
    };
    if opt.check_header {
        let hd = header_diffs(&a.header, &b.header, &opt.ignore, native_pair);
        if !hd.is_empty() {
            d.push(Divergence {
                category: "header", kind: "changed", f: -1, t: None, line_a: Some(a.header_line), line_b: Some(b.header_line),
                ev: Some("header".into()), id: None, diffs: hd, a: None, b: None, shift_frames: None, hint: None,
            });
            d.rep.status = "config_mismatch".into();
            return Ok(d.rep);
        }
    }
    let mut fa = a.next_frame()?;
    let mut fb = b.next_frame()?;
    while fa.is_some() || fb.is_some() {
        let (take_a, take_b) = match (&fa, &fb) {
            (Some(x), Some(y)) if x.f == y.f => (true, true),
            (Some(x), Some(y)) if x.f < y.f => (true, false),
            (Some(_), Some(_)) => (false, true),
            (Some(_), None) => (true, false),
            _ => (false, true),
        };
        d.rep.frames_compared += 1;
        d.compare_frame(if take_a { fa.as_ref() } else { None }, if take_b { fb.as_ref() } else { None });
        if take_a {
            d.rep.frames_a += 1;
            fa = a.next_frame()?;
        }
        if take_b {
            d.rep.frames_b += 1;
            fb = b.next_frame()?;
        }
    }
    d.finish_events();
    // verdict
    match (&a.verdict, &b.verdict) {
        (Some((la, va)), Some((lb, vb))) => {
            let mut diffs = Vec::new();
            for k in ["ended", "reason", "clean", "fail_count", "fails_listed", "dead"] {
                let (x, y) = (&va[k], &vb[k]);
                if x != y {
                    diffs.push(FieldDiff { field: k.to_string(), a: x.clone(), b: y.clone(), delta: None, tol: None });
                }
            }
            if !diffs.is_empty() {
                d.push(Divergence {
                    category: "verdict", kind: "changed", f: vb["f"].as_i64().unwrap_or(-1), t: vb["t"].as_f64(), line_a: Some(*la), line_b: Some(*lb),
                    ev: Some("verdict".into()), id: None, diffs, a: None, b: None, shift_frames: None, hint: None,
                });
            }
        }
        (None, Some((lb, vb))) => d.push(Divergence {
            category: "verdict", kind: "only_b", f: vb["f"].as_i64().unwrap_or(-1), t: None, line_a: None, line_b: Some(*lb), ev: Some("verdict".into()),
            id: None, diffs: vec![], a: None, b: None, shift_frames: None, hint: None,
        }),
        (Some((la, va)), None) => d.push(Divergence {
            category: "verdict", kind: "only_a", f: va["f"].as_i64().unwrap_or(-1), t: None, line_a: Some(*la), line_b: None, ev: Some("verdict".into()),
            id: None, diffs: vec![], a: None, b: None, shift_frames: None, hint: None,
        }),
        (None, None) => {}
    }
    let unapproved: Vec<IgnoreRule> = opt
        .ignore
        .iter()
        .enumerate()
        .filter(|(i, r)| d.used_rules[*i] && r.declared && r.approved_by.is_empty())
        .map(|(_, r)| r.clone())
        .collect();
    d.rep.unapproved = unapproved;
    // internal per-(category, entity) counters are not categories
    d.rep.counts.retain(|k, _| !k.starts_with('#'));
    let total: usize = d.rep.counts.values().sum();
    // an exception whose approved additions were met is applied too
    let stripped = d.rep.ignored.keys().any(|k| k.starts_with("approved:"));
    for (k, &i) in d.exc.iter().enumerate() {
        let e = &opt.exceptions[i];
        if stripped && (!e.strip_sids.is_empty() || !e.strip_aids.is_empty()) {
            d.exc_used[k] = true;
        }
    }
    d.rep.approved = d.exc.iter().zip(&d.exc_used).filter(|(_, u)| **u).map(|(i, _)| opt.exceptions[*i].id.clone()).collect();
    d.rep.status = if (total > 0 || stripped) && d.rep.uncovered == 0 && !d.rep.approved.is_empty() {
        "approved_divergence".into()
    } else if total > 0 {
        "DIFF".into()
    } else if d.rep.within_tol_fields > 0 {
        "within_tol".into()
    } else {
        "identical".into()
    };
    Ok(d.rep)
}

pub fn diff_files(a: &std::path::Path, b: &std::path::Path, opt: &DiffOptions) -> Result<Report, String> {
    let mut ra = Reader::open(a)?;
    let mut rb = Reader::open(b)?;
    diff(&mut ra, &mut rb, opt)
}

pub fn diff_texts(a: &str, b: &str, opt: &DiffOptions) -> Result<Report, String> {
    let mut ra = Reader::from_text(a, "A")?;
    let mut rb = Reader::from_text(b, "B")?;
    diff(&mut ra, &mut rb, opt)
}

// ---------------------------------------------------------------------------------------------------------------------
// Human report
// ---------------------------------------------------------------------------------------------------------------------

fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.len() > 160 {
        format!("{}...", &s[..s.char_indices().nth(157).map_or(s.len(), |(i, _)| i)])
    } else {
        s
    }
}

fn describe(d: &Divergence) -> String {
    let mut s = format!("f={} t={} ", d.f, d.t.map_or("-".into(), |t| format!("{t:.4}")));
    s += &format!("[A:{} B:{}] ", d.line_a.map_or("-".into(), |l| l.to_string()), d.line_b.map_or("-".into(), |l| l.to_string()));
    s += &format!("{} {}", d.kind, d.ev.clone().unwrap_or_default());
    if let Some(id) = &d.id {
        s += &format!(" {id}");
    }
    if let Some(sh) = d.shift_frames {
        if sh == 0 {
            s += " (same frame, different order)";
        } else {
            s += &format!(" (B is {sh:+} frames from A)");
        }
    }
    for fd in d.diffs.iter().take(6) {
        s += &format!("\n      {}: A={} B={}", fd.field, short(&fd.a), short(&fd.b));
        if let Some(dl) = fd.delta {
            s += &format!("  delta={dl:.6}");
            if let Some(t) = fd.tol {
                s += &format!(" (tol {t})");
            }
        }
    }
    if d.diffs.len() > 6 {
        s += &format!("\n      ... {} more field(s)", d.diffs.len() - 6);
    }
    if d.diffs.is_empty() && d.kind != "shifted" {
        if let Some(a) = &d.a {
            s += &format!("\n      A: {}", short(a));
        }
        if let Some(b) = &d.b {
            s += &format!("\n      B: {}", short(b));
        }
    }
    if let Some(h) = &d.hint {
        s += &format!("\n      hint: {}", short(h));
    }
    s
}

/// Lines `n-ctx..=n+ctx` of a file (1-based), for the context of the first divergence.
fn context_lines(path: &str, n: usize, ctx: usize) -> Vec<String> {
    let Ok(f) = std::fs::File::open(path) else { return Vec::new() };
    BufReader::new(f)
        .lines()
        .enumerate()
        .filter(|(i, _)| (i + 1) + ctx >= n && *i < n + ctx)
        .filter_map(|(i, l)| {
            l.ok().map(|l| {
                let cut: String = l.chars().take(220).collect();
                format!("{:>7}| {}{}", i + 1, cut, if l.chars().count() > 220 { "..." } else { "" })
            })
        })
        .collect()
}

pub fn print_report(r: &Report, out: &mut dyn Write, verbose_context: bool) -> std::io::Result<()> {
    writeln!(out, "A: {}\nB: {}", r.a, r.b)?;
    writeln!(
        out,
        "frames: A={} B={} compared={}  events={} samples={}  schema A={} B={}  draws compared: {}",
        r.frames_a, r.frames_b, r.frames_compared, r.events_compared, r.ticks_compared, r.schema_a, r.schema_b, r.draws_compared
    )?;
    if r.status == "config_mismatch" {
        writeln!(out, "RESULT: config mismatch (the journals do not describe the same run)")?;
        for d in &r.divergences {
            for fd in &d.diffs {
                writeln!(out, "  {}: A={} B={}", fd.field, short(&fd.a), short(&fd.b))?;
            }
        }
        return Ok(());
    }
    if !r.ignored.is_empty() {
        let v: Vec<String> = r.ignored.iter().map(|(k, n)| format!("{k} x{n}")).collect();
        writeln!(out, "ignored events: {}", v.join(", "))?;
    }
    for u in &r.unapproved {
        writeln!(out, "unapproved divergence applied: {} ({}) approved_by is empty", u.label(), u.reason)?;
    }
    if r.total() == 0 {
        writeln!(out, "RESULT: {} (max position gap {:.6}, {} field(s) inside tolerance)", r.status, r.max_pos_diff, r.within_tol_fields)?;
        return Ok(());
    }
    if r.status == "approved_divergence" {
        writeln!(out, "RESULT: approved divergence ({}), {} divergence(s), all inside the approved scope", r.approved.join(", "), r.total())?;
    } else {
        writeln!(out, "RESULT: DIFF, {} divergence(s)", r.total())?;
        if !r.approved.is_empty() {
            writeln!(out, "approved exception(s) {} apply but {} divergence(s) are outside their scope", r.approved.join(", "), r.uncovered)?;
        }
    }
    for c in CATEGORIES {
        let n = r.counts.get(*c).copied().unwrap_or(0);
        if n == 0 {
            continue;
        }
        writeln!(out, "\n== {c}: {n} divergence(s)")?;
        for d in r.divergences.iter().filter(|d| d.category == *c).take(5) {
            writeln!(out, "  {}", describe(d))?;
        }
    }
    if let Some(first) = r.divergences.iter().min_by_key(|d| (d.f, d.line_a.unwrap_or(usize::MAX))) {
        writeln!(out, "\nearliest divergence: f={} category={} {}", first.f, first.category, first.ev.clone().unwrap_or_default())?;
        if verbose_context {
            if let Some(l) = first.line_a {
                writeln!(out, "-- context A ({}):", r.a)?;
                for c in context_lines(&r.a, l, 2) {
                    writeln!(out, "{c}")?;
                }
            }
            if let Some(l) = first.line_b {
                writeln!(out, "-- context B ({}):", r.b)?;
                for c in context_lines(&r.b, l, 2) {
                    writeln!(out, "{c}")?;
                }
            }
        }
    }
    let mut ents: Vec<(&String, &EntityStat)> = r.entities.iter().filter(|(_, s)| s.max_pos > 0.0 || s.frames_diverged > 0).collect();
    ents.sort_by(|a, b| b.1.max_pos.partial_cmp(&a.1.max_pos).unwrap_or(std::cmp::Ordering::Equal));
    if !ents.is_empty() {
        writeln!(out, "\nper entity (largest position gap first, top 12):")?;
        for (id, s) in ents.into_iter().take(12) {
            writeln!(
                out,
                "  {id:<8} max_pos={:.6} at f={}  frames_out_of_tol={}  frames_diverged={} (f={}..{})  max_y={:.4} max_face={:.3}",
                s.max_pos, s.max_pos_f, s.frames_out, s.frames_diverged, s.first_div_f, s.last_div_f, s.max_y, s.max_face
            )?;
        }
    }
    Ok(())
}
