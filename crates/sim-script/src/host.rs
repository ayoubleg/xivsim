//! The script host (02 §3, §6-§8, §12): compiled script sets per phase, hooks, timeline calls, declarative strat steps,
//! operation budget, errors with file:line, hot reload. No run state: the active set is chosen from
//! `world.clock.phase` on every call, and the script state lives in `World::script`.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use rhai::{Array, CallFnOptions, Dynamic, Engine, EvalAltResult, Module, Position, Scope, AST};
use xivsim_pack::{North, Pack, StepDecl, StratPhase, When};
use xivsim_sim_core::geom::CENTER;
use xivsim_sim_core::{RunDefs, ScriptErrorInfo, ScriptTarget, Scripts, Value, World};

use crate::convert::{err, from_dyn, to_dyn, NativeResult};
use crate::ctx::{self, FrameInfo};

/// Operations for every call of one tick (02 §6). Chosen without measurement (02 §13 point 1).
pub const TICK_OPS_BUDGET: u64 = 250_000;
/// Operations for `setup()` / `skip_to()` (outside the tick budget, 02 §6).
pub const SETUP_OPS_BUDGET: u64 = 2_000_000;
/// Name of the timer callback of the declarative strat steps (not a valid Rhai identifier: no clash possible).
pub const STEP_FN: &str = "@step";

/// Hooks and their arities (02 §3.3, S004).
pub const HOOKS: &[(&str, usize)] = &[("setup", 0), ("skip_to", 1), ("on_tick", 0), ("on_teardown", 0)];

// ---------------------------------------------------------------------------------------------------------------------
// Budget and log
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Debug, Default)]
pub struct Budget {
    /// operations left for the running call(s)
    remaining: Cell<u64>,
    /// last operation count reported by Rhai for the running call
    last_ops: Cell<u64>,
    used_this_tick: Cell<u64>,
    max_last_tick: Cell<u64>,
}

impl Budget {
    fn begin_tick(&self) {
        self.max_last_tick.set(self.used_this_tick.get());
        self.used_this_tick.set(0);
        self.remaining.set(TICK_OPS_BUDGET);
    }
    fn account(&self) {
        let ops = self.last_ops.replace(0);
        self.remaining.set(self.remaining.get().saturating_sub(ops));
        self.used_this_tick.set(self.used_this_tick.get() + ops);
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Compiled sets
// ---------------------------------------------------------------------------------------------------------------------

/// The two script sets of one phase (02 §3.1) and what they read.
pub struct PhaseSet {
    pub id: String,
    pub engine: Engine,
    pub mech: Option<AST>,
    pub strat: Option<AST>,
    /// function name -> arity
    pub mech_fns: BTreeMap<String, usize>,
    pub strat_fns: BTreeMap<String, usize>,
    /// (set, function) -> "<layer>:<path>" (02 §7)
    pub fn_files: BTreeMap<(ScriptTarget, String), String>,
    /// `[[<p>.step]]` of the strat (02 §5.8)
    pub steps: Vec<StepDecl>,
    pub strat_data: StratPhase,
}

impl PhaseSet {
    pub fn fns(&self, t: ScriptTarget) -> &BTreeMap<String, usize> {
        match t {
            ScriptTarget::Mechanics => &self.mech_fns,
            ScriptTarget::Strat => &self.strat_fns,
        }
    }
    pub fn ast(&self, t: ScriptTarget) -> Option<&AST> {
        match t {
            ScriptTarget::Mechanics => self.mech.as_ref(),
            ScriptTarget::Strat => self.strat.as_ref(),
        }
    }
}

/// Immutable data of a loaded host, reachable from the natives (ctx frames).
pub struct Shared {
    pub phases: Vec<PhaseSet>,
    pub choice_items: BTreeMap<String, Vec<Vec<String>>>,
    pub rules: BTreeMap<String, xivsim_sim_core::FailRule>,
    pub budget: Rc<Budget>,
    pub log: Rc<RefCell<Vec<String>>>,
    pub strat: String,
    pub logic_hash: [u8; 32],
    /// The pack declares `engine_best` above this sim: a function the sim does not have skips the mechanic that calls it
    /// instead of ending the run (`ScriptHost::call`).
    pub newer_pack: bool,
}

/// Engine with the settings of 02 §2, the natives of 02 §5 and the static modules `ids::`, `p::`, `sp::`.
pub fn build_engine(ids: &BTreeMap<String, i64>, params: &BTreeMap<String, Value>, sp: &BTreeMap<String, Value>,
    budget: Rc<Budget>, log: Rc<RefCell<Vec<String>>>) -> Engine {
    let mut e = Engine::new();
    e.set_strict_variables(true);
    e.set_fail_on_invalid_map_property(true);
    // Fast operators (on by default in rhai 1.27) bypass registered operator functions for built-in types: off, so that
    // the exact float comparisons of api::register_exact_float_comparisons replace the epsilon ones (09 "tea-p4").
    e.set_fast_operators(false);
    e.disable_symbol("eval");
    e.set_module_resolver(rhai::module_resolvers::DummyModuleResolver::new());
    // Limits fixed explicitly (02 §2: Rhai defaults differ between debug and release builds).
    e.set_max_call_levels(32);
    e.set_max_expr_depths(64, 32);
    e.set_max_string_size(16384);
    e.set_max_array_size(4096);
    e.set_max_map_size(1024);
    e.set_max_operations(SETUP_OPS_BUDGET);
    let b = budget.clone();
    e.on_progress(move |ops| {
        b.last_ops.set(ops);
        if ops > b.remaining.get() {
            Some(Dynamic::from("operation budget exceeded".to_string()))
        } else {
            None
        }
    });
    let l1 = log.clone();
    e.on_print(move |s| l1.borrow_mut().push(format!("PRINT {s}")));
    let l2 = log;
    e.on_debug(move |s, src, pos| {
        let line = pos.line().unwrap_or(0);
        l2.borrow_mut().push(format!("DEBUG {}:{line} {s}", src.unwrap_or("")));
    });
    crate::api::register(&mut e);
    let module = |vals: Vec<(String, Dynamic)>| {
        let mut m = Module::new();
        for (k, v) in vals {
            m.set_var(k, v);
        }
        m.build_index();
        m
    };
    e.register_static_module("ids", module(ids.iter().map(|(k, v)| (k.clone(), Dynamic::from_int(*v))).collect()).into());
    e.register_static_module("p", module(params.iter().map(|(k, v)| (k.clone(), to_dyn(v))).collect()).into());
    e.register_static_module("sp", module(sp.iter().map(|(k, v)| (k.clone(), to_dyn(v))).collect()).into());
    e
}

/// One compiled `.rhai` file.
pub struct CompiledFile {
    pub origin: String,
    pub source: String,
    pub ast: AST,
}

pub fn compile_file(engine: &Engine, origin: &str, source: &str) -> Result<CompiledFile, ScriptErrorInfo> {
    match engine.compile(source) {
        Ok(mut ast) => {
            ast.set_source(origin);
            Ok(CompiledFile { origin: origin.to_string(), source: source.to_string(), ast })
        }
        Err(e) => {
            let (line, col) = pos_of(e.1);
            Err(ScriptErrorInfo { file: origin.to_string(), line, col, function: None, message: e.0.to_string() })
        }
    }
}

pub fn pos_of(p: Position) -> (u32, u32) {
    (p.line().unwrap_or(0) as u32, p.position().unwrap_or(0) as u32)
}

/// Named (non-closure) functions of an AST with their arity.
pub fn named_fns(ast: &AST) -> Vec<(String, usize)> {
    ast.iter_functions()
        .filter(|f| !f.name.starts_with("anon$"))
        .map(|f| (f.name.to_string(), f.params.len()))
        .collect()
}

/// The strat key of a `"<layer>:strats/<s>/bots/<p>.rhai"` origin (None for any other file).
pub fn strat_of_origin(origin: &str) -> Option<&str> {
    let path = origin.split_once(':').map(|(_, p)| p).unwrap_or(origin);
    path.strip_prefix("strats/")?.split('/').next()
}

/// Merges the files of a set; duplicate function names are an error (S003), except that a function of a strat file
/// replaces the same function of the file of its base strat (03 §3.8.1).
fn merge_set(files: Vec<CompiledFile>, target: ScriptTarget, fn_files: &mut BTreeMap<(ScriptTarget, String), String>,
    errors: &mut Vec<ScriptErrorInfo>) -> (Option<AST>, BTreeMap<String, usize>) {
    let mut fns = BTreeMap::new();
    let mut merged: Option<AST> = None;
    for f in files {
        for (name, arity) in named_fns(&f.ast) {
            if let Some(prev) = fn_files.get(&(target, name.clone())) {
                // Strat files come in base-first order: a function of a later strat file replaces the same function
                // of an earlier one (03 §3.8.1). Rhai's `AST::merge` does the replacement; the arity must not change.
                let same_strat = strat_of_origin(prev) == strat_of_origin(&f.origin);
                if target == ScriptTarget::Strat && !same_strat {
                    if fns.get(&name) != Some(&arity) {
                        let (line, col) = xivsim_pack::diag::locate(&f.source, &format!("fn {name}"));
                        errors.push(ScriptErrorInfo { file: f.origin.clone(), line, col, function: Some(name.clone()),
                            message: format!("function {name} overrides {prev} with another number of parameters ({} instead of {})",
                                arity, fns.get(&name).copied().unwrap_or(0)) });
                        continue;
                    }
                    fn_files.insert((target, name.clone()), f.origin.clone());
                    continue;
                }
                let (line, col) = xivsim_pack::diag::locate(&f.source, &format!("fn {name}"));
                errors.push(ScriptErrorInfo { file: f.origin.clone(), line, col, function: Some(name.clone()),
                    message: format!("function {name} is already defined in {prev} (one name per set, S003)") });
                continue;
            }
            fn_files.insert((target, name.clone()), f.origin.clone());
            fns.insert(name, arity);
        }
        merged = Some(match merged {
            None => f.ast,
            Some(m) => m.merge(&f.ast),
        });
    }
    (merged, fns)
}

/// Source files of a set: (origin "<layer>:<path>", text), in load order.
pub type SourceFiles = Vec<(String, String)>;

/// Script files of the two sets of a phase: (mechanics, strat), each in load order (02 §3.1).
pub fn set_files(pack: &Pack, strat: &str, phase: &xivsim_pack::PhaseFiles) -> (SourceFiles, SourceFiles) {
    let get = |p: &xivsim_pack::PackPath| pack.files.get(p).map(|f| (f.origin(), f.text().to_string()));
    let mech = phase.scripts.iter().filter_map(get).collect();
    // the strat's bot files: root base first, the strat itself last (a later file overrides the functions of an earlier
    // one, 03 §3.8.1)
    let strat_files = pack
        .strat_for_phase(strat, &phase.id)
        .and_then(|s| s.bot_chain.get(&phase.id))
        .into_iter()
        .flatten()
        .filter_map(|(_, p)| get(p))
        .collect();
    (mech, strat_files)
}

// ---------------------------------------------------------------------------------------------------------------------
// ScriptHost
// ---------------------------------------------------------------------------------------------------------------------

pub struct ScriptHost {
    shared: Box<Shared>,
}

impl std::fmt::Debug for ScriptHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScriptHost").field("strat", &self.shared.strat).field("phases", &self.shared.phases.len()).finish()
    }
}

impl ScriptHost {
    /// Compiles every script set of the pack for the given strat. Errors carry file:line:col.
    pub fn load(pack: &Pack, strat: &str) -> Result<ScriptHost, Vec<ScriptErrorInfo>> {
        let budget = Rc::new(Budget::default());
        budget.remaining.set(SETUP_OPS_BUDGET);
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut errors = Vec::new();
        if !pack.strats.is_empty() && !pack.strats.contains_key(strat) {
            errors.push(ScriptErrorInfo::engine(format!("unknown strat {strat:?}")));
            return Err(errors);
        }
        let mut phases = Vec::new();
        for ph in &pack.phases {
            let sd = pack.strat_for_phase(strat, &ph.id);
            let strat_data = sd.and_then(|s| s.per_phase.get(&ph.id)).cloned().unwrap_or_default();
            let engine = build_engine(&pack.ids.consts, &ph.params, &strat_data.params, budget.clone(), log.clone());
            let (mech_src, strat_src) = set_files(pack, strat, ph);
            let mut fn_files = BTreeMap::new();
            let mut compile = |files: &[(String, String)]| -> Vec<CompiledFile> {
                files.iter().filter_map(|(o, t)| compile_file(&engine, o, t).map_err(|e| errors.push(e)).ok()).collect()
            };
            let mc = compile(&mech_src);
            let sc = compile(&strat_src);
            let (mech, mech_fns) = merge_set(mc, ScriptTarget::Mechanics, &mut fn_files, &mut errors);
            let (strat_ast, strat_fns) = merge_set(sc, ScriptTarget::Strat, &mut fn_files, &mut errors);
            phases.push(PhaseSet {
                id: ph.id.clone(),
                engine,
                mech,
                strat: strat_ast,
                mech_fns,
                strat_fns,
                fn_files,
                steps: strat_data.steps.clone(),
                strat_data,
            });
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        let choice_items = pack
            .choice_info
            .iter()
            .filter(|(_, i)| !i.items.is_empty())
            .map(|(k, i)| (k.clone(), i.items.clone()))
            .collect();
        let shared = Shared {
            phases,
            choice_items,
            rules: pack.rules.clone(),
            budget,
            log,
            strat: strat.to_string(),
            logic_hash: pack.logic_hash,
            newer_pack: pack.declares_newer_than_sim(),
        };
        Ok(ScriptHost { shared: Box::new(shared) })
    }

    /// Hot reload (02 §8): compiles the new pack; on error the old version stays active and the errors are returned.
    /// The caller applies its restart policy (snapshots taken with the old logic hash are dropped).
    pub fn reload(&mut self, pack: &Pack, strat: &str) -> Result<(), Vec<ScriptErrorInfo>> {
        let fresh = ScriptHost::load(pack, strat)?;
        self.shared = fresh.shared;
        Ok(())
    }

    /// Logic hash of the pack the scripts were compiled from (02 §8, 03 §6).
    pub fn logic_hash(&self) -> [u8; 32] {
        self.shared.logic_hash
    }

    pub fn strat(&self) -> &str {
        &self.shared.strat
    }

    /// Maximum operations used by one tick, measured on the previous tick (`cli run --profile-scripts`, 02 §6).
    pub fn max_ops_last_tick(&self) -> u64 {
        self.shared.budget.max_last_tick.get().max(self.shared.budget.used_this_tick.get())
    }

    /// Engine log (print / debug lines with file:line), drained.
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut *self.shared.log.borrow_mut())
    }

    /// Does the set of `phase` define `name`?
    pub fn defines_in(&self, phase: usize, target: ScriptTarget, name: &str) -> bool {
        self.shared.phases.get(phase).is_some_and(|p| p.fns(target).contains_key(name))
    }

    pub fn phase_set(&self, phase: usize) -> Option<&PhaseSet> {
        self.shared.phases.get(phase)
    }

    /// One call of a script function with `this` bound to its set state (02 §3.4).
    fn call(&self, world: &mut World, defs: &RunDefs, target: ScriptTarget, name: &str, args: &[Value])
        -> Result<Value, ScriptErrorInfo> {
        let phase = world.clock.phase as usize;
        let set = self.shared.phases.get(phase).ok_or_else(|| ScriptErrorInfo::engine(format!("no script set for phase {phase}")))?;
        let ast = set.ast(target).ok_or_else(|| ScriptErrorInfo::engine(format!("{name}: no {target:?} scripts in phase {}", set.id)))?;
        let mut this = to_dyn(match target {
            ScriptTarget::Mechanics => &world.script.mech,
            ScriptTarget::Strat => &world.script.strat,
        });
        let dargs: Vec<Dynamic> = args.iter().map(to_dyn).collect();
        let info = FrameInfo { phase, target, read_only: false };
        let budget = &self.shared.budget;
        budget.last_ops.set(0);
        let result = {
            let _frame = ctx::enter(world as *mut World, defs as *const RunDefs, &*self.shared as *const Shared, info);
            let opts = CallFnOptions::new().eval_ast(false).rewind_scope(true).bind_this_ptr(&mut this);
            set.engine.call_fn_with_options::<Dynamic>(opts, &mut Scope::new(), ast, name, dargs)
        };
        budget.account();
        // A function the sim does not have, called by a pack written for a newer sim (two-way compatibility): the
        // function that called it is skipped and said once in the script log; the run goes on without it.
        if let Err(e) = &result {
            // Only for a pack that declares it is made for a newer sim (`engine_best` above this sim): a registered function
            // called with the wrong types gives the same Rhai error, and that stays an error for every other pack.
            if let Some(missing) = unknown_host_fn(e)
                .filter(|m| self.shared.newer_pack && !self.defines(ScriptTarget::Mechanics, m) && !self.defines(ScriptTarget::Strat, m))
            {
                let mut log = self.shared.log.borrow_mut();
                let line = format!("skipped {name}: the sim has no function {missing} (pack made for a newer sim)");
                if !log.contains(&line) {
                    log.push(line);
                }
                return Ok(Value::Unit);
            }
        }
        let r = result.map_err(|e| error_info(&e, set, target, name))?;
        let state = from_dyn(&this).map_err(|m| ScriptErrorInfo {
            file: set.fn_files.get(&(target, name.to_string())).cloned().unwrap_or_default(),
            line: 0,
            col: 0,
            function: Some(name.to_string()),
            message: format!("this: {m}"),
        })?;
        match target {
            ScriptTarget::Mechanics => world.script.mech = state,
            ScriptTarget::Strat => world.script.strat = state,
        }
        from_dyn(&r).map_err(|m| ScriptErrorInfo {
            file: set.fn_files.get(&(target, name.to_string())).cloned().unwrap_or_default(),
            line: 0,
            col: 0,
            function: Some(name.to_string()),
            message: format!("return value: {m}"),
        })
    }

    /// Calls with the setup budget (02 §6) when `name` is `setup` / `skip_to`.
    fn call_budgeted(&self, world: &mut World, defs: &RunDefs, target: ScriptTarget, name: &str, args: &[Value])
        -> Result<Value, ScriptErrorInfo> {
        if name == "setup" || name == "skip_to" {
            let b = &self.shared.budget;
            let saved = b.remaining.replace(SETUP_OPS_BUDGET);
            let r = self.call(world, defs, target, name, args);
            b.remaining.set(saved);
            r
        } else {
            self.call(world, defs, target, name, args)
        }
    }

    /// Declarative steps of the timeline call `on` (02 §5.8): timers created in file order after the Strat function.
    fn schedule_steps(&self, world: &mut World, on: &str) {
        let phase = world.clock.phase as usize;
        let Some(set) = self.shared.phases.get(phase) else { return };
        let now = world.now();
        for (i, s) in set.steps.iter().enumerate() {
            if s.on != on {
                continue;
            }
            let ok = s.when.iter().all(|w| match *w {
                When::PhaseTimeLe(v) => now <= v,
                When::PhaseTimeGt(v) => now > v,
            });
            if ok {
                world.after(ScriptTarget::Strat, s.delay, STEP_FN, vec![Value::Int(i as i64)]);
            }
        }
    }

    /// Fires one declarative step: `move_step(table, north)` (roles subset), then the overrides (P1:537-539).
    fn run_step(&self, world: &mut World, idx: usize) -> Result<(), ScriptErrorInfo> {
        let phase = world.clock.phase as usize;
        let set = self.shared.phases.get(phase).ok_or_else(|| ScriptErrorInfo::engine("no script set"))?;
        let s = set.steps.get(idx).ok_or_else(|| ScriptErrorInfo::engine(format!("unknown step {idx}")))?;
        let file = |m: String| ScriptErrorInfo { file: String::new(), line: 0, col: 0, function: Some(s.on.clone()), message: m };
        let north = match &s.north {
            North::Deg(d) => *d,
            // read when the step fires (P1:534: the lambda reads the member then)
            North::Mech(p) => world
                .script
                .mech
                .as_map()
                .and_then(|m| m.get(p))
                .and_then(Value::as_f64)
                .ok_or_else(|| file(format!("step on {:?}: mech.{p} is not a number in the mechanics state", s.on)))?,
        };
        let pos = crate::api::frame_positions(&self.shared, phase, &s.table, north, s.roles.as_deref(), "step")
            .map_err(|e| file(e.to_string()))?;
        world.move_all(&pos);
        let frame = set.strat_data.frame.unwrap_or(xivsim_pack::Frame::Rel);
        for (slot, point) in &s.overrides {
            let p = set.strat_data.points.get(point).ok_or_else(|| file(format!("unknown point {point:?}")))?;
            world.move_to(*slot, xivsim_pack::strat::place(frame, *p, north, CENTER));
        }
        Ok(())
    }
}

impl Scripts for ScriptHost {
    fn call_hook(&mut self, world: &mut World, defs: &RunDefs, name: &str, args: &[Value]) -> Result<(), ScriptErrorInfo> {
        let phase = world.clock.phase as usize;
        if self.defines_in(phase, ScriptTarget::Mechanics, name) {
            self.call_budgeted(world, defs, ScriptTarget::Mechanics, name, args)?;
        }
        // on_teardown is a mechanics hook only (02 §3.3)
        if name != "on_teardown" && self.defines_in(phase, ScriptTarget::Strat, name) {
            self.call_budgeted(world, defs, ScriptTarget::Strat, name, args)?;
        }
        self.schedule_steps(world, name);
        Ok(())
    }

    fn call_fn(&mut self, world: &mut World, defs: &RunDefs, target: ScriptTarget, name: &str, args: &[Value])
        -> Result<Value, ScriptErrorInfo> {
        if target == ScriptTarget::Strat && name == STEP_FN {
            let idx = args.first().and_then(Value::as_int).unwrap_or(-1);
            self.run_step(world, usize::try_from(idx).unwrap_or(usize::MAX))?;
            return Ok(Value::Unit);
        }
        let phase = world.clock.phase as usize;
        if !self.defines_in(phase, target, name) {
            // `defines` has no phase (01 §17): it answers for every phase; a function of another phase is absent here.
            if self.defines(target, name) {
                return Ok(Value::Unit);
            }
            return Err(ScriptErrorInfo::engine(format!("function {name} not defined in the {target:?} set")));
        }
        self.call_budgeted(world, defs, target, name, args)
    }

    fn defines(&self, target: ScriptTarget, name: &str) -> bool {
        if target == ScriptTarget::Strat && name == STEP_FN {
            return true;
        }
        self.shared.phases.iter().any(|p| p.fns(target).contains_key(name))
    }

    fn begin_tick(&mut self) {
        self.shared.budget.begin_tick();
    }
}

/// `strat_value(name, args)` (02 §3.4): the Strat function `name`, read-only, `this` bound to a copy of the strat
/// state, recomputed on every call.
pub fn strat_value(name: &str, args: Array) -> NativeResult<Dynamic> {
    let copy = ctx::with_world(|w, _, _, _| Ok(to_dyn(&w.script.strat)))?;
    let (phase, shared) = ctx::with_static(|_, s, i| Ok((i.phase, s as *const Shared)))?;
    // SAFETY: the shared data outlives the call (see ctx::enter).
    let shared = unsafe { &*shared };
    let set = &shared.phases[phase];
    if !set.strat_data.values.iter().any(|v| v == name) {
        return err(format!("strat_value: {name:?} is not declared in strat.toml [{}] values", set.id));
    }
    let Some(ast) = set.strat.as_ref() else { return err("strat_value: no strat script in this phase") };
    if set.strat_fns.get(name) != Some(&args.len()) {
        return err(format!("strat_value: no strat function {name} with {} parameter(s)", args.len()));
    }
    let mut this = copy;
    let budget = &shared.budget;
    let outer_ops = budget.last_ops.get();
    let r = {
        let _frame = ctx::enter_nested(FrameInfo { phase, target: ScriptTarget::Strat, read_only: true })?;
        let opts = CallFnOptions::new().eval_ast(false).rewind_scope(true).bind_this_ptr(&mut this);
        set.engine.call_fn_with_options::<Dynamic>(opts, &mut Scope::new(), ast, name, args)
    };
    // the nested call counted its own operations from zero: charge them, then restore the outer count
    budget.account();
    budget.last_ops.set(outer_ops);
    let r = r.or_else(|e| err(format!("strat_value {name}: {}", error_info(&e, set, ScriptTarget::Strat, name).message)))?;
    from_dyn(&r).or_else(|m| err(format!("strat_value {name}: {m}")))?;
    Ok(r)
}

/// Name of the function a script called that no registered function or script function answers to (Rhai
/// `ErrorFunctionNotFound`, the signature is "name (types)"); `None` for any other error and for operators.
fn unknown_host_fn(e: &EvalAltResult) -> Option<String> {
    let mut cur = e;
    while let EvalAltResult::ErrorInFunctionCall(_, _, inner, _) = cur {
        cur = inner;
    }
    let EvalAltResult::ErrorFunctionNotFound(sig, _) = cur else { return None };
    let name = sig.split(" (").next().unwrap_or(sig).trim();
    (name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') && !name.contains(' ')).then(|| name.to_string())
}

/// Maps a Rhai error to `ScriptErrorInfo` (02 §7): innermost error, its position, the function and its file from the
/// `function -> file` index.
pub fn error_info(e: &EvalAltResult, set: &PhaseSet, target: ScriptTarget, called: &str) -> ScriptErrorInfo {
    let mut cur = e;
    let mut func = called.to_string();
    let mut source: Option<String> = None;
    while let EvalAltResult::ErrorInFunctionCall(name, src, inner, _) = cur {
        if !name.starts_with("anon$") {
            func = name.clone();
        }
        if !src.is_empty() {
            source = Some(src.clone());
        }
        cur = inner;
    }
    let (line, col) = pos_of(cur.position());
    let message = match cur {
        EvalAltResult::ErrorTerminated(..) | EvalAltResult::ErrorTooManyOperations(..) => "operation budget exceeded".to_string(),
        EvalAltResult::ErrorRuntime(d, _) => d.to_string(),
        other => {
            // Display ends with " (line L, position C)": the position is reported in its own fields
            let s = other.to_string();
            match s.rfind(" (line ") {
                Some(i) if s.ends_with(')') => s[..i].to_string(),
                _ => s,
            }
        }
    };
    let file = set
        .fn_files
        .get(&(target, func.clone()))
        .cloned()
        .or(source)
        .unwrap_or_default();
    ScriptErrorInfo { file, line, col, function: Some(func), message }
}
