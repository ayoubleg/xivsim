//! Static checks of the scripts (03 §5: S001-S011, T010, T011, T015, T030, G003, and L001 for `t("…")` literals).
//!
//! The files are compiled without optimisation and their AST is walked (`rhai` feature `internals`). A node belongs to
//! the innermost function whose body contains its position; closures are the anonymous functions `anon$…`.

use std::collections::{BTreeMap, BTreeSet};

use rhai::{ASTNode, Engine, Expr, OptimizationLevel, Position, Stmt, AST};
use xivsim_pack::{Diagnostic, Pack};
use xivsim_sim_core::{EntrySource, ScriptTarget};

use crate::api::MECH_ONLY;
use crate::host::{build_engine, compile_file, set_files, Budget, CompiledFile, HOOKS};

type Pos = (usize, usize);

fn pos(p: Position) -> Pos {
    (p.line().unwrap_or(0), p.position().unwrap_or(0))
}

struct FnSpan {
    name: String,
    params: Vec<String>,
    start: Pos,
    end: Pos,
}

/// One analysed file.
pub struct FileInfo {
    pub origin: String,
    pub source: String,
    fns: Vec<FnSpan>,
    /// named functions: name -> arity
    pub named: BTreeMap<String, usize>,
    /// function -> properties of `this` assigned with a plain `=`
    assigned: BTreeMap<String, BTreeSet<String>>,
    /// function -> methods called on `this`
    methods: BTreeMap<String, BTreeSet<String>>,
    /// (function, property, position) read from `this`
    reads: Vec<(String, String, Pos)>,
    /// (function or "", called name, positions, args)
    calls: Vec<Call>,
}

struct Call {
    owner: String,
    name: String,
    pos: Pos,
    /// literal string args (index -> value)
    strings: BTreeMap<usize, String>,
    /// literal array lengths (index -> len)
    arrays: BTreeMap<usize, usize>,
    /// index of args that are closures
    closures: Vec<usize>,
    /// operator call (==, != ...): (variable name, integer literal) operands
    var_vs_int: Option<String>,
    nargs: usize,
    method: bool,
}

impl FileInfo {
    fn owner(&self, p: Pos) -> Option<&FnSpan> {
        self.fns.iter().filter(|f| f.start <= p && p <= f.end).min_by_key(|f| span_len(f))
    }
    fn diag(&self, d: Diagnostic, p: Pos) -> Diagnostic {
        d.at(p.0 as u32, p.1 as u32)
    }
    fn line(&self, l: usize) -> &str {
        self.source.lines().nth(l.saturating_sub(1)).unwrap_or("")
    }
}

/// Size of a function body, for "innermost function" (lines first, then columns).
fn span_len(f: &FnSpan) -> (usize, usize) {
    if f.end.1 == usize::MAX {
        // expression closure (end unknown): innermost by construction. Limit: a `this` written AFTER such a closure
        // on the same line is attributed to the closure.
        return (0, 0);
    }
    let lines = f.end.0.saturating_sub(f.start.0);
    let cols = if lines == 0 { f.end.1.saturating_sub(f.start.1) } else { f.end.1 };
    (lines, cols)
}

/// leftmost property of the rhs of a `this.` chain
fn first_prop(e: &Expr) -> Option<String> {
    match e {
        Expr::Property(x, _) => Some(x.2.to_string()),
        Expr::Dot(b, ..) | Expr::Index(b, ..) => first_prop(&b.lhs),
        _ => None,
    }
}

fn is_closure_expr(e: &Expr) -> bool {
    format!("{e:?}").contains("anon$")
}

fn analyse(c: &CompiledFile, diags: &mut Vec<Diagnostic>) -> FileInfo {
    let ast: &AST = &c.ast;
    let mut fns = Vec::new();
    let mut named = BTreeMap::new();
    for f in ast.iter_fn_def() {
        let start = pos(f.body.start_position());
        let mut end = pos(f.body.end_position());
        // a closure with an expression body has no closing brace: its body ends with its line (parser.rs:3875)
        if end == (0, 0) {
            end = (start.0, usize::MAX);
        }
        let params: Vec<String> = f.params.iter().map(|p| p.to_string()).collect();
        if !f.name.starts_with("anon$") {
            named.insert(f.name.to_string(), params.len());
        }
        fns.push(FnSpan { name: f.name.to_string(), params, start, end });
    }
    let mut info = FileInfo {
        origin: c.origin.clone(),
        source: c.source.clone(),
        fns,
        named,
        assigned: BTreeMap::new(),
        methods: BTreeMap::new(),
        reads: Vec::new(),
        calls: Vec::new(),
    };
    // S002: statements at the root level
    if let Some(s) = ast.statements().first() {
        diags.push(info.diag(Diagnostic::error("S002", &c.origin, "only `fn` definitions are allowed at the root level of a script"), pos(s.position())));
    }
    let mut events: Vec<(Pos, String, Event)> = Vec::new();
    ast.walk(&mut |path: &[ASTNode]| {
        let Some(node) = path.last() else { return true };
        let p = pos(node.position());
        let parent = path.len().checked_sub(2).map(|i| &path[i]);
        match node {
            ASTNode::Expr(Expr::ThisPtr(_)) => events.push((p, String::new(), Event::This)),
            ASTNode::Expr(e @ Expr::Dot(b, ..)) if matches!(b.lhs, Expr::ThisPtr(_)) => {
                // plain assignment target?
                let assign = match parent {
                    Some(ASTNode::Stmt(Stmt::Assignment(a))) if std::ptr::eq(&a.1.lhs, *e) => Some(!a.0.is_op_assignment()),
                    _ => None,
                };
                match &b.rhs {
                    Expr::MethodCall(fc, _) => events.push((p, fc.name.to_string(), Event::Method)),
                    Expr::Property(x, _) if assign == Some(true) => events.push((p, x.2.to_string(), Event::Assign)),
                    rhs => {
                        if let Some(prop) = first_prop(rhs) {
                            events.push((p, prop, Event::Read));
                        }
                    }
                }
            }
            ASTNode::Expr(Expr::FnCall(fc, fpos)) | ASTNode::Expr(Expr::MethodCall(fc, fpos))
            | ASTNode::Stmt(Stmt::FnCall(fc, fpos)) => {
                let method = matches!(node, ASTNode::Expr(Expr::MethodCall(..)));
                let mut strings = BTreeMap::new();
                let mut arrays = BTreeMap::new();
                let mut closures = Vec::new();
                for (i, a) in fc.args.iter().enumerate() {
                    match a {
                        Expr::StringConstant(s, _) => {
                            strings.insert(i, s.to_string());
                        }
                        Expr::Array(items, _) => {
                            arrays.insert(i, items.len());
                        }
                        Expr::DynamicConstant(d, _) if d.is_array() => {
                            arrays.insert(i, d.clone().cast::<rhai::Array>().len());
                        }
                        _ => {}
                    }
                    if is_closure_expr(a) {
                        closures.push(i);
                    }
                }
                let var_vs_int = if fc.is_operator_call() && fc.args.len() == 2 {
                    match (&fc.args[0], &fc.args[1]) {
                        (Expr::Variable(v, ..), Expr::IntegerConstant(..)) | (Expr::IntegerConstant(..), Expr::Variable(v, ..)) => {
                            Some(v.1.to_string())
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                let call_pos = if fpos.is_none() { p } else { pos(*fpos) };
                events.push((call_pos, fc.name.to_string(), Event::Call(Box::new(Call {
                    owner: String::new(),
                    name: fc.name.to_string(),
                    pos: call_pos,
                    strings,
                    arrays,
                    closures,
                    var_vs_int,
                    nargs: fc.args.len(),
                    method,
                }))));
            }
            ASTNode::Expr(Expr::StringConstant(s, _)) => {
                let exempt = path.iter().rev().skip(1).any(|n| match n {
                    ASTNode::Expr(Expr::FnCall(fc, _)) | ASTNode::Stmt(Stmt::FnCall(fc, _)) => {
                        matches!(fc.name.as_str(), "debug" | "print")
                    }
                    _ => false,
                }) || match parent {
                    Some(ASTNode::Expr(Expr::FnCall(fc, _))) | Some(ASTNode::Stmt(Stmt::FnCall(fc, _))) => fc.name == "t",
                    _ => false,
                };
                if !exempt && (s.contains(' ') || !s.is_ascii()) {
                    events.push((p, s.to_string(), Event::Text));
                }
            }
            _ => {}
        }
        true
    });
    for (p, name, ev) in events {
        let owner = info.owner(p).map(|f| (f.name.clone(), f.name.starts_with("anon$")));
        let (oname, in_closure) = owner.clone().unwrap_or_default();
        // the named function enclosing a closure
        let named_owner = info
            .fns
            .iter()
            .filter(|f| !f.name.starts_with("anon$") && f.start <= p && p <= f.end)
            .min_by_key(|f| span_len(f))
            .map(|f| f.name.clone())
            .unwrap_or_default();
        match ev {
            Event::This => {
                if in_closure {
                    diags.push(info.diag(Diagnostic::error("S007", &info.origin,
                        "`this` inside a closure: copy the value into a local before the closure (02 §3.4, rule 10)"), p));
                }
            }
            Event::Assign => {
                info.assigned.entry(oname).or_default().insert(name);
            }
            Event::Method => {
                info.methods.entry(oname).or_default().insert(name);
            }
            Event::Read => info.reads.push((named_owner, name, p)),
            Event::Call(mut c) => {
                c.owner = named_owner;
                info.calls.push(*c);
            }
            Event::Text => {
                diags.push(info.diag(Diagnostic::warn("S006", &info.origin, format!(
                    "string literal {name:?} looks like displayed text: use t(\"key\") (06 §5)")), p));
            }
        }
    }
    info
}

enum Event {
    This,
    Assign,
    Method,
    Read,
    Call(Box<Call>),
    Text,
}

/// Checks that need the whole set (S003-S005, S008-S011, T030, L001 literals).
fn check_set(files: &[&FileInfo], target: ScriptTarget, en: &BTreeSet<String>, diags: &mut Vec<Diagnostic>) -> BTreeMap<String, usize> {
    // S003
    let mut fns: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for f in files {
        for (n, a) in &f.named {
            if let Some((pa, prev)) = fns.get(n).cloned() {
                // a strat file replaces the functions of its base strat's file (03 §3.8.1), same parameter count
                let overrides = target == ScriptTarget::Strat
                    && crate::host::strat_of_origin(&prev) != crate::host::strat_of_origin(&f.origin);
                let (l, c) = xivsim_pack::diag::locate(&f.source, &format!("fn {n}"));
                if !overrides {
                    diags.push(Diagnostic::error("S003", &f.origin, format!("function {n} is already defined in {prev}")).at(l, c));
                } else if pa != *a {
                    diags.push(Diagnostic::error("S003", &f.origin, format!(
                        "function {n} overrides {prev} with {a} parameter(s) instead of {pa}")).at(l, c));
                } else {
                    fns.insert(n.clone(), (*a, f.origin.clone()));
                }
            } else {
                fns.insert(n.clone(), (*a, f.origin.clone()));
            }
        }
    }
    let arity: BTreeMap<String, usize> = fns.iter().map(|(k, (a, _))| (k.clone(), *a)).collect();
    // S004
    for (hook, want) in HOOKS {
        if let Some((a, file)) = fns.get(*hook) {
            if a != want {
                diags.push(Diagnostic::error("S004", file, format!("hook {hook} takes {want} parameter(s), defined with {a}")));
            }
        }
    }
    let mut assigned_by: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut methods_of: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for f in files {
        for (k, v) in &f.assigned {
            assigned_by.entry(k.clone()).or_default().extend(v.iter().cloned());
        }
        for (k, v) in &f.methods {
            methods_of.entry(k.clone()).or_default().extend(v.iter().cloned());
        }
        for c in &f.calls {
            // S005
            if target == ScriptTarget::Strat && !c.method && MECH_ONLY.contains(&c.name.as_str()) {
                diags.push(f.diag(Diagnostic::error("S005", &f.origin, format!("{} is reserved to the mechanics scripts", c.name)), c.pos));
            }
            // S012: a mechanic never reads the seat of "the player": every attribution covers all the roles
            if target == ScriptTarget::Mechanics && !c.method && c.name == "focus_role" {
                diags.push(f.diag(Diagnostic::error("S012", &f.origin,
                    "focus_role() in a mechanics script: an attribution (numbers, debuffs, targets) is drawn for every role, \
                     never around the player (choices.toml, docs/PACK_GUIDE.md section 7)"), c.pos));
            }
            // S008 / S009
            let named_args: &[(usize, usize)] = match (c.name.as_str(), c.nargs) {
                ("after", 2) => &[(1, usize::MAX)],
                ("after", 3) => &[(1, 2)],
                ("bait_circle", 4 | 5) => &[(1, 2)],
                ("bait_cone", 7) => &[(1, 2), (3, 4)],
                ("slide_to", 5) => &[(3, 4)],
                _ => &[],
            };
            if !c.closures.is_empty() && matches!(c.name.as_str(), "after" | "bait_circle" | "bait_cone" | "slide_to") {
                diags.push(f.diag(Diagnostic::error("S008", &f.origin, format!(
                    "{} takes a function name; captured values go in the args array", c.name)), c.pos));
            }
            for (ni, ai) in named_args {
                let Some(name) = c.strings.get(ni) else { continue };
                let want = if *ai == usize::MAX { Some(0) } else { c.arrays.get(ai).copied() };
                match arity.get(name) {
                    None => diags.push(f.diag(Diagnostic::error("S009", &f.origin, format!(
                        "{}: no function {name} in this script set", c.name)), c.pos)),
                    Some(a) => {
                        if let Some(w) = want {
                            if *a != w {
                                diags.push(f.diag(Diagnostic::error("S009", &f.origin, format!(
                                    "{}: {name} takes {a} parameter(s), {w} given", c.name)), c.pos));
                            }
                        }
                    }
                }
            }
            // S011
            if c.method && (c.name == "keys" || c.name == "values") && !f.line(c.pos.0).contains("// sorted-ok") {
                diags.push(f.diag(Diagnostic::warn("S011", &f.origin, format!(
                    ".{}() is sorted by key, not in Godot insertion order (02 §9 rule 3); add `// sorted-ok` if intended", c.name)), c.pos));
            }
            // T030
            if c.owner == "skip_to" {
                if let Some(v) = &c.var_vs_int {
                    let param = f.fns.iter().find(|s| s.name == "skip_to").and_then(|s| s.params.first());
                    if param == Some(v) {
                        diags.push(f.diag(Diagnostic::error("T030", &f.origin,
                            "skip_to receives the start key (a string), never an index: compare with a key"), c.pos));
                    }
                }
            }
            // L001 for t("…") literals
            if c.name == "t" && !c.method {
                if let Some(k) = c.strings.get(&0) {
                    if !en.contains(k) {
                        diags.push(f.diag(Diagnostic::error("L001", &f.origin, format!("key {k:?} is missing from en.ftl")), c.pos));
                    }
                }
            }
        }
    }
    // S010: properties read but never assigned by setup (or by methods it calls, transitively)
    let mut init: BTreeSet<String> = BTreeSet::new();
    let mut todo = vec!["setup".to_string()];
    let mut seen = BTreeSet::new();
    while let Some(fname) = todo.pop() {
        if !seen.insert(fname.clone()) {
            continue;
        }
        if let Some(a) = assigned_by.get(&fname) {
            init.extend(a.iter().cloned());
        }
        if let Some(m) = methods_of.get(&fname) {
            todo.extend(m.iter().cloned());
        }
    }
    let mut reported = BTreeSet::new();
    for f in files {
        for (owner, prop, p) in &f.reads {
            if !init.contains(prop) && reported.insert(prop.clone()) {
                diags.push(f.diag(Diagnostic::error("S010", &f.origin, format!(
                    "this.{prop} is read (in {owner}) but never assigned in setup()")), *p));
            }
        }
    }
    arity
}

/// G006 / G007 for the functions of the bot files of a strat with a base: which ones this strat defines (new, or
/// overriding a base function) and which ones it inherits. Same rules as `pack::check::strat_inheritance`.
fn function_inheritance(sd: &xivsim_pack::StratDef, phase: &str, strat_src: &[(String, String)],
    analysed: &BTreeMap<String, FileInfo>) -> Vec<Diagnostic> {
    use xivsim_pack::{KeyKind, KeyOrigin, Origin};
    let mut defs: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (origin, _) in strat_src {
        let Some(key) = crate::host::strat_of_origin(origin) else { continue };
        let Some(layer) = sd.chain.iter().position(|k| k == key) else { continue };
        let Some(fi) = analysed.get(origin) else { continue };
        for (name, _) in &fi.named {
            // the strat's own functions that only the base calls (`setup`, helpers) are keys like the others
            let d = defs.entry(name.clone()).or_default();
            if !d.contains(&layer) {
                d.push(layer);
            }
        }
    }
    let origins: Vec<KeyOrigin> = defs
        .iter()
        .map(|(name, d)| KeyOrigin { phase: phase.to_string(), kind: KeyKind::Function, name: name.clone(), origin: xivsim_pack::strat::origin_of(d, &sd.chain) })
        .collect();
    let mut out = Vec::new();
    let inherited: Vec<&str> = origins
        .iter()
        .filter(|o| matches!(o.origin, Origin::Inherited(_)) && !sd.shared.contains(&o.path()))
        .map(|o| o.name.as_str())
        .collect();
    if sd.expects.contains(&KeyKind::Function) && !inherited.is_empty() {
        out.push(Diagnostic::warn("G006", &sd.file, format!(
            "strat {} inherits {} expected key(s) of phase {phase} from {}: functions {}", sd.key, inherited.len(),
            sd.base.as_deref().unwrap_or(""), inherited.join(", "))));
    }
    let over: Vec<&str> = origins.iter().filter(|o| matches!(o.origin, Origin::Overrides(_))).map(|o| o.name.as_str()).collect();
    let own: Vec<&str> = origins.iter().filter(|o| matches!(o.origin, Origin::Own)).map(|o| o.name.as_str()).collect();
    let n_inh = origins.iter().filter(|o| matches!(o.origin, Origin::Inherited(_))).count();
    let mut seg = format!("functions: {n_inh} inherited");
    if !over.is_empty() {
        seg.push_str(&format!(", overridden [{}]", over.join(", ")));
    }
    if !own.is_empty() {
        seg.push_str(&format!(", new [{}]", own.join(", ")));
    }
    out.push(Diagnostic::info("G007", &sd.file, format!("strat {} (base {}) phase {phase} bots: {seg}", sd.key, sd.base.as_deref().unwrap_or(""))));
    out
}

/// Every static check of the scripts of `pack`, for every strat of pack.toml.
pub fn check(pack: &Pack) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    let en = xivsim_pack::check::en_keys(pack);
    let strats: Vec<String> = if pack.strats.is_empty() { vec![String::new()] } else { pack.strats.keys().cloned().collect() };
    let mut analysed: BTreeMap<String, FileInfo> = BTreeMap::new();
    let mut set_checked: BTreeSet<(String, String)> = BTreeSet::new();
    for strat in &strats {
        for ph in &pack.phases {
            let sd = pack.strat_for_phase(strat, &ph.id);
            let strat_data = sd.and_then(|s| s.per_phase.get(&ph.id)).cloned().unwrap_or_default();
            let budget = std::rc::Rc::new(Budget::default());
            let mut engine: Engine = build_engine(&pack.ids.consts, &ph.params, &strat_data.params, budget,
                std::rc::Rc::new(std::cell::RefCell::new(Vec::new())));
            engine.set_optimization_level(OptimizationLevel::None);
            let (mech_src, strat_src) = set_files(pack, strat, ph);
            let mut sets: Vec<(ScriptTarget, Vec<String>)> = Vec::new();
            for (target, src) in [(ScriptTarget::Mechanics, &mech_src), (ScriptTarget::Strat, &strat_src)] {
                let mut origins = Vec::new();
                for (o, t) in src {
                    if !analysed.contains_key(o) {
                        match compile_file(&engine, o, t) {
                            Ok(c) => {
                                let mut d = Vec::new();
                                let fi = analyse(&c, &mut d);
                                diags.extend(d);
                                analysed.insert(o.clone(), fi);
                            }
                            Err(e) => {
                                diags.push(Diagnostic::error("S001", &e.file, e.message.clone()).at(e.line, e.col));
                                continue;
                            }
                        }
                    }
                    origins.push(o.clone());
                }
                sets.push((target, origins));
            }
            let mut arity: BTreeMap<ScriptTarget, BTreeMap<String, usize>> = BTreeMap::new();
            for (target, origins) in &sets {
                let files: Vec<&FileInfo> = origins.iter().filter_map(|o| analysed.get(o)).collect();
                let key = (format!("{target:?}"), origins.join("|"));
                let mut local = Vec::new();
                let a = check_set(&files, *target, &en, &mut local);
                if set_checked.insert(key) {
                    diags.extend(local);
                }
                arity.insert(*target, a);
            }
            let mech = arity.get(&ScriptTarget::Mechanics).cloned().unwrap_or_default();
            let strat_fns = arity.get(&ScriptTarget::Strat).cloned().unwrap_or_default();
            let steps: BTreeSet<&str> = strat_data.steps.iter().map(|s| s.on.as_str()).collect();
            let label = if strat.is_empty() { String::new() } else { format!(" (strat {strat})") };
            // T010 / T011
            let mut seen_calls = BTreeSet::new();
            for e in &ph.entries {
                let (m, s) = (mech.get(&e.call), strat_fns.get(&e.call));
                let tl_src = ph.timeline_file.split_once(':').and_then(|(_, p)| pack.file(p)).map(|f| f.text().to_string()).unwrap_or_default();
                if m.is_none() && s.is_none() && !steps.contains(e.call.as_str()) {
                    if seen_calls.insert(e.call.clone()) {
                        diags.push(Diagnostic::error("T010", &ph.timeline_file, format!(
                            "call {:?} is defined neither in the mechanics nor in the strat{label}", e.call)).near(&tl_src, &format!("\"{}\"", e.call)));
                    }
                    continue;
                }
                for (set, a) in [("mechanics", m), ("strat", s)] {
                    if let Some(a) = a {
                        if *a != e.args.len() && seen_calls.insert(format!("{}#{set}", e.call)) {
                            diags.push(Diagnostic::error("T011", &ph.timeline_file, format!(
                                "call {:?} passes {} argument(s), the {set} function takes {a}{label}", e.call, e.args.len()))
                                .near(&tl_src, &format!("\"{}\"", e.call)));
                        }
                    }
                }
            }
            // T015 (strat timeline) and G003 (strat values)
            if let Some(sd) = sd {
                if let Some(entries) = sd.timeline.get(&ph.id) {
                    for e in entries.iter().filter(|e| e.source == EntrySource::Strat) {
                        match strat_fns.get(&e.call) {
                            None => diags.push(Diagnostic::error("T015", &sd.file, format!(
                                "strat timeline call {:?} of phase {} is not defined in the strat set{label}", e.call, ph.id))),
                            Some(a) if *a != e.args.len() => diags.push(Diagnostic::error("T011", &sd.file, format!(
                                "strat timeline call {:?} passes {} argument(s), the function takes {a}", e.call, e.args.len()))),
                            _ => {}
                        }
                    }
                }
                for v in &strat_data.values {
                    if !strat_fns.contains_key(v) {
                        diags.push(Diagnostic::error("G003", &sd.file, format!(
                            "strat value {v:?} of phase {} is not defined in strats/{}/bots/{}.rhai (nor in a base strat)", ph.id, sd.key, ph.id)));
                    }
                }
                if sd.key == *strat && sd.base.is_some() && set_checked.insert((format!("fn-origin {strat}"), ph.id.clone())) {
                    diags.extend(function_inheritance(sd, &ph.id, &strat_src, &analysed));
                }
            }
        }
    }
    // S012 and the other rules newer than the pack's declared version are warnings for it (`RULES_SINCE`)
    pack.relax(&mut diags);
    diags
}
