//! Headless run of one mechanic / phase / full pull (05 §2.1) and everything the other commands build on it.
//!
//! Two paths produce the same journal: through a local session (`xivsim_session::solo`, the path of the application)
//! and directly on `sim-core` + `sim-script` (needed for `--debug`, `--profile-scripts` and script error details).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;
use xivsim_pack::i18n::Localizer;
use xivsim_pack::{mount, DirSource, Diagnostic, Pack};
use xivsim_session::{
    solo, HostCtl, JournalSpec, PackLibrary, RunRequest,
};
use xivsim_sim_core::journal::{Header, HeaderChoice, HeaderMechanic, HeaderStart, JournalWriter, TextRenderer};
use xivsim_sim_core::{
    ChoiceSetting, DrawSource, RunConfig, RunMode, RunState, ScriptErrorInfo, Sim, SimError, Slot, StampedEvent, Text, World,
};
use xivsim_sim_script::ScriptHost;

/// Default bound of a run, in seconds of game time (05 §1, `--oracle-max-s` of REC:22).
pub const DEFAULT_MAX_S: f64 = 1500.0;

// ---------------------------------------------------------------------------------------------------------------------
// Pack location and loading
// ---------------------------------------------------------------------------------------------------------------------

/// A pack folder and its optional base folder (05 §1).
#[derive(Clone, Debug)]
pub struct PackLoc {
    pub dir: PathBuf,
    pub base: Option<PathBuf>,
}

impl PackLoc {
    pub fn new(dir: impl Into<PathBuf>, base: Option<PathBuf>) -> PackLoc {
        PackLoc { dir: dir.into(), base }
    }

    pub fn load(&self) -> Result<Pack, Vec<Diagnostic>> {
        // a `.xpk` file is a whole pack (its base layer is inside): same rules as the two folders
        if self.dir.is_file() && xivsim_pack::xpk::is_xpk_location(&self.dir.to_string_lossy()) {
            return xivsim_pack::xpk::mount_xpk(&self.dir);
        }
        match &self.base {
            Some(b) => mount(Some(&DirSource::new(b)), &DirSource::new(&self.dir)),
            None => xivsim_pack::mount_dir(&self.dir),
        }
    }
}

pub fn fmt_diags(d: &[Diagnostic]) -> String {
    d.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("\n")
}

pub fn fmt_script_error(e: &ScriptErrorInfo) -> String {
    let f = e.function.as_deref().map(|f| format!(" in {f}()")).unwrap_or_default();
    format!("{}:{}:{}{} {}", e.file, e.line, e.col, f, e.message)
}

/// The strat to use when `--strat` is not given: the pack's default, else the only one, else `lpdu`.
pub fn default_strat(pack: &Pack) -> String {
    pack.manifest
        .pack
        .default_strat
        .clone()
        .or_else(|| pack.strats.keys().next().cloned())
        .unwrap_or_else(|| "lpdu".to_string())
}

// ---------------------------------------------------------------------------------------------------------------------
// Specification
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Select {
    /// `--mech <key>`
    Mech(String),
    /// `--mech-index <n>` (1-based, Godot `--mech=N`)
    MechIndex(usize),
    /// `--start <key>`: the phase from that start point
    Start(String),
    /// the whole phase from its first start point
    Phase,
    FullPull,
}

#[derive(Clone, Debug)]
pub struct RunSpec {
    pub phase: String,
    pub select: Select,
    pub strat: String,
    pub seed: u64,
    pub choices: Vec<(String, u32)>,
    pub lang: String,
    pub debug: Vec<String>,
    pub max_s: f64,
    pub profile: bool,
    /// bypass the session (also implied by `debug` and `profile`)
    pub direct: bool,
    /// recorded in the journal header `args`
    pub args: Vec<String>,
    /// "you" seat (`RunConfig::focus`); Godot's `player_role` (oracle header). None = the RunConfig default.
    pub focus: Option<Slot>,
    /// A human seat that never sends an input (stands still): the application's `--seat` with nobody at the keys.
    /// Also the focus seat unless `focus` is given (the session's default focus is the host's seat).
    pub still_seat: Option<Slot>,
    /// Commands replayed on the direct path, each before the tick whose journal frame `f` it names (an oracle journal's
    /// `input` events, `oracle::input_commands`): (frame, command), sorted by frame.
    pub inputs: Vec<(u64, xivsim_sim_core::PlayerCommand)>,
    /// R10 / R12 practice settings: deaths of the human-piloted seats / of the bot seats are prevented (recorded, the
    /// seat stays alive)
    pub immortal_players: bool,
    pub immortal_bots: bool,
}

impl RunSpec {
    pub fn new(phase: &str, select: Select, strat: &str) -> RunSpec {
        RunSpec {
            phase: phase.to_string(),
            select,
            strat: strat.to_string(),
            seed: 0,
            choices: Vec::new(),
            lang: "en".to_string(),
            debug: Vec::new(),
            max_s: DEFAULT_MAX_S,
            profile: false,
            direct: false,
            args: Vec::new(),
            focus: None,
            still_seat: None,
            inputs: Vec::new(),
            immortal_players: false,
            immortal_bots: false,
        }
    }

    pub fn uses_session(&self) -> bool {
        !self.direct && !self.profile && self.debug.is_empty()
    }
}

/// `p1`, or `1` (Godot `--phase=N`, 1-based) to the phase id.
pub fn resolve_phase(pack: &Pack, arg: &str) -> Result<String, String> {
    if pack.phase(arg).is_some() {
        return Ok(arg.to_string());
    }
    if let Ok(n) = arg.parse::<usize>() {
        if let Some(p) = pack.phases.iter().find(|p| p.index as usize + 1 == n) {
            return Ok(p.id.clone());
        }
    }
    Err(format!("unknown phase {arg:?} (phases: {})", pack.phases.iter().map(|p| p.id.as_str()).collect::<Vec<_>>().join(", ")))
}

pub fn resolve_mode(pack: &Pack, spec: &RunSpec) -> Result<RunMode, String> {
    if spec.select == Select::FullPull {
        return Ok(RunMode::FullPull);
    }
    let pid = resolve_phase(pack, &spec.phase)?;
    let ph = pack.phase(&pid).unwrap();
    match &spec.select {
        Select::Mech(k) => {
            if !ph.mechanics.iter().any(|m| &m.key == k) {
                return Err(format!("phase {pid} has no mechanic {k:?} (mechanics: {})", ph.mechanics.iter().map(|m| m.key.as_str()).collect::<Vec<_>>().join(", ")));
            }
            Ok(RunMode::Mechanic { phase: pid, mechanic: k.clone() })
        }
        Select::MechIndex(n) => match n.checked_sub(1).and_then(|i| ph.mechanics.get(i)) {
            Some(m) => Ok(RunMode::Mechanic { phase: pid, mechanic: m.key.clone() }),
            None => Err(format!("phase {pid} has {} mechanics, no number {n}", ph.mechanics.len())),
        },
        Select::Start(k) => {
            if !ph.starts.iter().any(|s| &s.key == k) {
                return Err(format!("phase {pid} has no start point {k:?} (starts: {})", ph.starts.iter().map(|s| s.key.as_str()).collect::<Vec<_>>().join(", ")));
            }
            Ok(RunMode::Phase { phase: pid, start: k.clone() })
        }
        Select::Phase => match ph.starts.first() {
            Some(s) => Ok(RunMode::Phase { phase: pid, start: s.key.clone() }),
            None => Err(format!("phase {pid} has no start point")),
        },
        Select::FullPull => unreachable!(),
    }
}

pub fn build_config(pack: &Pack, spec: &RunSpec) -> Result<RunConfig, String> {
    let mode = resolve_mode(pack, spec)?;
    let mut cfg = RunConfig::new(mode, &spec.strat);
    cfg.seed = spec.seed;
    for (k, v) in &spec.choices {
        // hidden rolls ("_" prefix, `roll()` / `roll_shuffle()`) are drawn by key without a declaration (01 §13.2)
        if k.starts_with('_') {
            cfg.choices.insert(k.clone(), ChoiceSetting::Fixed(*v));
            continue;
        }
        let Some(decl) = pack.choices.iter().find(|c| &c.key == k) else {
            let known: Vec<&str> = pack.choices.iter().map(|c| c.key.as_str()).collect();
            return Err(format!("unknown choice {k:?} (declared: {})", known.join(", ")));
        };
        if !decl.options.is_empty() && *v as usize >= decl.options.len() {
            return Err(format!("choice {k} has {} options, {v} is out of range", decl.options.len()));
        }
        cfg.choices.insert(k.clone(), ChoiceSetting::Fixed(*v));
    }
    for d in &spec.debug {
        cfg.debug_tags.insert(d.clone());
    }
    cfg.immortal_players = spec.immortal_players;
    cfg.immortal_bots = spec.immortal_bots;
    if let Some(s) = spec.still_seat {
        cfg.pilots[s.index()] = xivsim_sim_core::Pilot::Human;
        cfg.focus = s;
    }
    if let Some(f) = spec.focus {
        cfg.focus = f;
    }
    Ok(cfg)
}

// ---------------------------------------------------------------------------------------------------------------------
// Outcome
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Debug, Default)]
pub struct RunOutcome {
    pub ended: bool,
    pub clean: bool,
    pub fail_count: u32,
    pub dead: Vec<String>,
    /// R10 / R12: deaths prevented by the practice settings (human-piloted seats / bot seats)
    pub prevented_deaths_players: u32,
    pub prevented_deaths_bots: u32,
    pub script_error: Option<ScriptErrorInfo>,
    pub timed_out: bool,
    pub ticks: u64,
    /// phase time at the end, seconds
    pub phase_time: f64,
    pub journal: String,
    /// `[SIM t] FAIL ...` / `END ...` / `SCRIPT ERROR ...` lines
    pub console: Vec<String>,
    /// `[SIM] resolution: ...`
    pub resolution: String,
    /// print / debug lines of the scripts (direct path only)
    pub script_log: Vec<String>,
    /// (operations, phase time) of the busiest ticks (direct path with `profile`)
    pub profile: Vec<(u64, f64)>,
    /// text keys rendered at run time that no locale has (06 §4)
    pub missing_text: Vec<String>,
    /// hidden rolls (`_key`) this run drew from its own streams, not forced: (key, value)
    pub hidden_drawn: Vec<(String, u32)>,
    pub used_session: bool,
}

impl RunOutcome {
    /// Exit code of 05 §1.
    pub fn exit_code(&self) -> i32 {
        if self.script_error.is_some() {
            3
        } else if self.timed_out || !self.ended {
            4
        } else if self.fail_count > 0 || !self.clean {
            1
        } else {
            0
        }
    }
}

fn render_en(loc: &Localizer, lang: &str, key: &str) -> String {
    loc.render(lang, &Text::key(key))
}

/// Header fields Godot's recorder writes from the sequence (REC header): selection, labels, choices.
pub fn fill_header(h: &mut Header, pack: &Pack, cfg: &RunConfig, world: &xivsim_sim_core::World, loc: &Localizer, lang: &str, args: &[String]) {
    h.args = args.to_vec();
    h.git_commit = format!("xivsim-logic:{}", pack.logic_hash_hex());
    h.player_role = cfg.focus.key().to_string();
    let (phase_id, mech, start_key): (Option<&str>, Option<&str>, Option<&str>) = match &cfg.mode {
        RunMode::Mechanic { phase, mechanic } => (Some(phase), Some(mechanic), None),
        RunMode::Phase { phase, start } => (Some(phase), None, Some(start)),
        RunMode::FullPull => (pack.phases.first().map(|p| p.id.as_str()), None, None),
    };
    let Some(ph) = phase_id.and_then(|p| pack.phase(p)) else { return };
    h.game_phase = Some(ph.index + 1);
    let mut start_idx: Option<usize> = None;
    if let Some(mk) = mech {
        if let Some((i, m)) = ph.mechanics.iter().enumerate().find(|(_, m)| m.key == mk) {
            h.mechanic = Some(HeaderMechanic { index: i as u32 + 1, name: render_en(loc, lang, &m.label), end: m.end.unwrap_or(-1.0) });
            start_idx = Some(m.start);
        }
    }
    if let Some(sk) = start_key {
        start_idx = ph.starts.iter().position(|s| s.key == sk);
    }
    if let Some(si) = start_idx {
        if let Some(s) = ph.starts.get(si) {
            h.start = Some(HeaderStart { index: si as u32, name: render_en(loc, lang, &s.label), t: s.t });
        }
    }
    // REC:502-512: the sequence's choices in declaration order (choices.toml = TeaSeq.choices() order) that were
    // rolled (choice_or defaults included); in mechanic mode only the mechanic's keys. Phase mode lists every rolled
    // choice of the phase (measured: ORA p1/phase__default.jsonl header lists all six P1 choices).
    let keys: Option<&Vec<String>> = mech.and_then(|mk| ph.mechanics.iter().find(|m| m.key == mk)).map(|m| &m.choices);
    for decl in &pack.choices {
        if let Some(keys) = keys {
            if !keys.contains(&decl.key) {
                continue;
            }
        }
        let Some(r) = world.choices.resolved.get(&decl.key) else { continue };
        if keys.is_none() && r.phase != ph.index {
            continue;
        }
        h.choices.push(HeaderChoice {
            key: decl.key.clone(),
            label: render_en(loc, lang, &decl.label),
            value: r.value as i64,
            option: loc.option_label(pack, lang, &decl.key, r.value as usize),
            forced: cfg.choices.contains_key(&decl.key),
        });
    }
}

/// `[SIM] resolution: seed=0 · p1_tornado1=1 (compass-ne, forced) · ...` (05 §2.1, a format of this crate).
pub fn resolution_line(pack: &Pack, world: &xivsim_sim_core::World, loc: &Localizer, lang: &str) -> String {
    let mut s = format!("[SIM] resolution: seed={}", world.config.seed);
    let mut items: Vec<(&String, &xivsim_sim_core::ResolvedChoice)> = world.choices.resolved.iter().collect();
    items.sort_by_key(|(_, r)| r.order);
    for (k, r) in items {
        let label = loc.option_label(pack, lang, k, r.value as usize);
        let src = match r.source {
            DrawSource::Rng => "drawn",
            DrawSource::Forced => "forced",
            DrawSource::Default => "default",
        };
        match label {
            Some(l) => s += &format!(" \u{b7} {k}={} ({l}, {src})", r.value),
            None => s += &format!(" \u{b7} {k}={} ({src})", r.value),
        }
    }
    s
}

/// Console lines of a journal: fails, deaths, silent fails, the end summary and script errors.
pub fn console_from_journal(journal: &str) -> Vec<String> {
    let mut out = Vec::new();
    for l in journal.lines() {
        if !l.contains("\"type\":\"event\"") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(l) else { continue };
        let t = v["t"].as_f64().unwrap_or(0.0);
        let text = v["text"].as_str().unwrap_or("");
        match v["ev"].as_str() {
            Some("fail") | Some("silent_fail") => out.push(format!("[SIM {t:.2}] FAIL {text}")),
            Some("end_summary") => out.push(format!("[SIM {t:.2}] END {text}")),
            Some("script_error") => {
                let e = &v["error"];
                if e.is_object() {
                    out.push(format!("[SIM {t:.2}] SCRIPT ERROR {}:{}:{} {}", e["file"].as_str().unwrap_or("?"), e["line"], e["col"], e["message"].as_str().unwrap_or("")));
                } else {
                    out.push(format!("[SIM {t:.2}] SCRIPT ERROR {}", v));
                }
            }
            _ => {}
        }
    }
    out
}

fn dead_roles(world: &xivsim_sim_core::World) -> Vec<String> {
    // order of first death; a seat can be counted dead more than once
    let mut v: Vec<String> = Vec::new();
    for s in world.fails.iter().filter_map(|f| f.death_of) {
        // R10: with the practice setting a recorded death did not kill the seat
        if world.config.any_immortal() && !world.player(s).dead {
            continue;
        }
        let k = Slot::key(s).to_string();
        if !v.contains(&k) {
            v.push(k);
        }
    }
    v
}

fn world_error(world: &xivsim_sim_core::World) -> Option<ScriptErrorInfo> {
    // the error text itself travels in the `script_error` journal event; the state only says it happened
    if world.run_state == RunState::ScriptError {
        Some(ScriptErrorInfo { file: "?".into(), line: 0, col: 0, function: None, message: "script error (see the journal event)".into() })
    } else {
        None
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Direct path
// ---------------------------------------------------------------------------------------------------------------------

pub fn run_direct(pack: &Pack, spec: &RunSpec) -> Result<RunOutcome, String> {
    run_for_recording(pack, spec, &Value::Null, None)
}

/// Old recordings applied a second vertical impulse to the camera's bot during spawn.
/// Reproduce the input only when replaying those recordings. Never change live physics
/// or the verdict of a native pack test to accommodate a reference file.
pub(crate) fn run_for_recording(
    pack: &Pack,
    spec: &RunSpec,
    header: &Value,
    mut godot_yells: Option<&mut crate::oracle::GodotYells>,
) -> Result<RunOutcome, String> {
    let archived = crate::oracle::archived_physics(header);
    let mut spawn = archived && spec.still_seat.is_none();
    let cfg = build_config(pack, spec)?;
    let defs = Arc::new(pack.run_defs(&spec.strat).map_err(|d| fmt_diags(&d))?);
    let mut host = ScriptHost::load(pack, &spec.strat).map_err(|e| e.iter().map(fmt_script_error).collect::<Vec<_>>().join("\n"))?;
    let loc = Localizer::new(pack, None).map_err(|d| fmt_diags(&d))?;
    let mode_name = xivsim_session::record::mode_name(&cfg.mode);
    let mut jw = JournalWriter::new(Vec::new(), Header::new(mode_name, &spec.strat, spec.seed));
    jw.include_extensions = true;
    let mut out = RunOutcome::default();
    let mut sim = match Sim::start(defs, cfg.clone(), &mut host) {
        Ok(s) => s,
        Err(SimError::Script(e)) => {
            out.script_error = Some(e);
            return Ok(out);
        }
        Err(e) => return Err(e.to_string()),
    };
    write_recording_events(&mut jw, &sim.drain_events(), &sim.world, &loc, godot_yells.as_deref_mut())?;
    let max_ticks = (spec.max_s * 60.0) as u64;
    let mut busiest: Vec<(u64, f64)> = Vec::new();
    let mut next_input = 0;
    let mut cmds: Vec<xivsim_sim_core::PlayerCommand> = Vec::new();
    loop {
        // the commands of the tick sampled as frame `f` (= the frame counter before the step)
        cmds.clear();
        while next_input < spec.inputs.len() && spec.inputs[next_input].0 <= sim.world.frame {
            cmds.push(spec.inputs[next_input].1.clone());
            next_input += 1;
        }
        if archived {
            // In these captures the bot timer expired before movement on the last tick
            // (P3 phase, f=10878). Feed that expiry to playback at the recorded boundary.
            let end = sim.world.clock.run_tick + 1;
            for slot in Slot::ALL {
                let p = sim.world.player_mut(slot);
                if p.pilot == xivsim_sim_core::Pilot::Bot && p.sprint_until == Some(end) {
                    p.sprint_until = None;
                }
            }
        }
        let r = sim.step(&cmds, &mut host);
        if spawn {
            let p = sim.world.player_mut(cfg.focus);
            spawn = !p.on_floor;
            if spawn {
                p.vy -= xivsim_sim_core::world::HUMAN_GRAVITY * xivsim_sim_core::DT;
            }
        }
        out.ticks += 1;
        write_recording_events(&mut jw, &sim.drain_events(), &sim.world, &loc, godot_yells.as_deref_mut())?;
        if spec.profile {
            busiest.push((host.max_ops_last_tick(), sim.phase_time()));
        }
        if let Some(e) = r.script_error {
            out.script_error = Some(e);
            break;
        }
        if r.ended {
            break;
        }
        jw.tick(&sim.world, &loc).map_err(|e| e.to_string())?;
        if sim.world.clock.phase_tick > max_ticks {
            out.timed_out = true;
            break;
        }
    }
    out.script_log = host.take_log();
    busiest.sort_by_key(|b| std::cmp::Reverse(b.0));
    busiest.truncate(5);
    out.profile = busiest;
    fill_header(jw.header_mut(), pack, &cfg, &sim.world, &loc, &spec.lang, &spec.args);
    jw.verdict(&sim.world).map_err(|e| e.to_string())?;
    out.journal = String::from_utf8(jw.into_inner()).map_err(|e| e.to_string())?;
    finish(&mut out, pack, &sim.world, &loc, &spec.lang);
    Ok(out)
}

fn write_recording_events(
    journal: &mut JournalWriter<Vec<u8>>,
    events: &[StampedEvent],
    world: &World,
    text: &Localizer,
    godot_yells: Option<&mut crate::oracle::GodotYells>,
) -> Result<(), String> {
    let Some(yells) = godot_yells else {
        return journal.events(events, world, text).map_err(|err| err.to_string());
    };
    for event in events {
        // The writer puts the header on line 1 before its buffered event and tick lines.
        let line = journal.lines().len() + 2;
        journal.events(std::slice::from_ref(event), world, text).map_err(|err| err.to_string())?;
        yells.record(line, &event.ev);
    }
    Ok(())
}

fn finish(out: &mut RunOutcome, pack: &Pack, world: &xivsim_sim_core::World, loc: &Localizer, lang: &str) {
    out.ended = matches!(world.run_state, RunState::Ended { .. });
    out.clean = matches!(world.run_state, RunState::Ended { clean: true });
    out.fail_count = world.fail_count;
    out.dead = dead_roles(world);
    out.prevented_deaths_players = world.prevented_deaths_players;
    out.prevented_deaths_bots = world.prevented_deaths_bots;
    out.phase_time = world.clock.phase_tick as f64 / 60.0;
    if out.script_error.is_none() {
        out.script_error = world_error(world);
    }
    out.console = console_from_journal(&out.journal);
    out.resolution = resolution_line(pack, world, loc, lang);
    out.missing_text = loc.runtime_missing();
    let mut hidden: Vec<(u32, String, u32)> = world
        .choices
        .resolved
        .iter()
        .filter(|(k, r)| k.starts_with('_') && r.source == DrawSource::Rng)
        .map(|(k, r)| (r.order, k.clone(), r.value))
        .collect();
    hidden.sort();
    out.hidden_drawn = hidden.into_iter().map(|(_, k, v)| (k, v)).collect();
}

// ---------------------------------------------------------------------------------------------------------------------
// Session path
// ---------------------------------------------------------------------------------------------------------------------

/// What a session host needs: the mounted pack (for headers and texts), the run factory and the text renderer.
/// The factory is the one the application uses too (`xivsim_session::pack_run`).
pub struct SessionSetup {
    pub pack: Arc<Pack>,
    pub library: PackLibrary,
    pub text: Arc<Localizer>,
}

pub fn session_setup(loc: &PackLoc) -> Result<SessionSetup, String> {
    let pack = Arc::new(loc.load().map_err(|d| fmt_diags(&d))?);
    let text = Arc::new(Localizer::new(&pack, None).map_err(|d| fmt_diags(&d))?);
    let library = xivsim_session::pack_run::library_of(pack.clone());
    Ok(SessionSetup { pack, library, text })
}

/// Runs through `session::solo` (05 §2.1): a host and one local client, every seat on a bot.
pub fn run_session(loc: &PackLoc, spec: &RunSpec) -> Result<RunOutcome, String> {
    let SessionSetup { pack, library, text: text_loc } = session_setup(loc)?;
    let cfg = build_config(&pack, spec)?;
    let (mut host, mut client) = solo(library, "xivsim-cli");
    host.set_journal(Some(JournalSpec { text: text_loc.clone() as Arc<dyn TextRenderer>, include_extensions: true }));
    let mut req = RunRequest::new(pack.id(), cfg.mode.clone(), &spec.strat);
    req.choices = cfg.choices.clone();
    req.seed = Some(spec.seed);
    req.focus = spec.focus;
    req.immortal_players = spec.immortal_players;
    req.immortal_bots = spec.immortal_bots;
    let dt = 1.0 / 60.0;
    let mut now = 0.0;
    for _ in 0..4 {
        now += dt;
        host.poll(now);
        client.poll(now);
    }
    if let Some(s) = spec.still_seat {
        // the local client sits on that seat and never sends an input (the seat stands still)
        client.take_seat(Some(s));
        for _ in 0..2 {
            now += dt;
            client.poll(now);
            host.poll(now);
        }
        req.focus = Some(spec.focus.unwrap_or(s));
    }
    host.control(HostCtl::StartRun(req)).map_err(|e| format!("{e:?}"))?;
    let mut out = RunOutcome { used_session: true, ..Default::default() };
    let max_ticks = (spec.max_s * 60.0) as u64;
    loop {
        now += dt;
        host.poll(now);
        client.poll(now);
        // events are not read from the client: the journal carries everything the console prints
        let _ = client.drain_events();
        out.ticks += 1;
        if host.run_ended() {
            break;
        }
        let Some(sim) = host.sim() else { return Err("the session did not start the run".into()) };
        if sim.world.run_state == RunState::ScriptError {
            break;
        }
        if sim.world.clock.phase_tick > max_ticks {
            out.timed_out = true;
            break;
        }
        if out.ticks > max_ticks + 10_000 {
            return Err("the session made no progress".into());
        }
    }
    let world = host.sim().map(|s| s.world.clone()).ok_or("no run")?;
    if let Some(h) = host.journal_header_mut() {
        fill_header(h, &pack, &cfg, &world, &text_loc, &spec.lang, &spec.args);
    }
    out.journal = host.take_journal().unwrap_or_default();
    finish(&mut out, &pack, &world, &text_loc, &spec.lang);
    Ok(out)
}

/// Runs a spec the way the spec asks (session by default).
pub fn execute(loc: &PackLoc, spec: &RunSpec) -> Result<RunOutcome, String> {
    if spec.uses_session() {
        run_session(loc, spec)
    } else {
        let pack = loc.load().map_err(|d| fmt_diags(&d))?;
        run_direct(&pack, spec)
    }
}

/// Atomic-ish write of a journal.
pub fn write_journal(path: &Path, journal: &str) -> Result<(), String> {
    if let Some(p) = path.parent() {
        if !p.as_os_str().is_empty() {
            std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
        }
    }
    std::fs::write(path, journal).map_err(|e| format!("{}: {e}", path.display()))
}

/// Parses `key=value` of `--choice`.
pub fn parse_choice(s: &str) -> Result<(String, u32), String> {
    let (k, v) = s.split_once('=').ok_or_else(|| format!("--choice {s:?}: expected key=value"))?;
    let v: u32 = v.trim().parse().map_err(|_| format!("--choice {s:?}: value must be a number"))?;
    if k.trim().is_empty() {
        return Err(format!("--choice {s:?}: empty key"));
    }
    Ok((k.trim().to_string(), v))
}

