//! Command line of `xivsim-cli` (05): argument definitions and dispatch. Every command returns its exit code.

use std::io::Write;
use std::path::{Path, PathBuf};

use clap::{Args, Parser, Subcommand};
use xivsim_pack::i18n::Localizer;

use crate::check::{diagnostics_json, dry_runs, static_diagnostics, test_diagnostics};
use crate::diff::{self, DiffOptions, IgnoreRule};
use crate::run::{self, default_strat, execute, PackLoc, RunSpec, Select};
use crate::{host, info, journalcmd, oracle, testrun};

pub const EXIT_OK: i32 = 0;
pub const EXIT_FAIL: i32 = 1;
pub const EXIT_USAGE: i32 = 2;

#[derive(Parser)]
#[command(name = "xivsim-cli", version, about = "Headless runner of xivsim: run, check, test, choices, journal diff / parity")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run a mechanic, a phase or a full pull with every seat on a bot
    Run(RunArgs),
    /// Validate a pack: static rules, scripts, dry runs (R001), tests (R002)
    Check(CheckArgs),
    /// Run the pack's tests/*.toml
    Test(TestArgs),
    /// List phases, mechanics and choices (use --json for machine-readable output)
    Choices(PackArgs),
    /// Human listing of phases, start points, mechanics and choices
    List(PackArgs),
    /// Journal tools
    #[command(subcommand)]
    Journal(JournalCmd),
    /// Same as `journal diff`
    Diff(DiffArgs),
    /// Same as `journal parity`, pack first: `parity <PACK> --oracle-dir oracle/p1`
    Parity(ParityTop),
    /// Pack tools
    #[command(subcommand)]
    Pack(PackCmd),
    /// Tools for recordings of the game
    #[command(subcommand)]
    Replay(ReplayCmd),
    /// Host a run with simulated in-memory clients
    Host(HostArgs),
    /// Host a run on the relay server (xivsim-server) and print the session code
    NetHost(crate::netcmd::NetHostArgs),
    /// Join a session of the relay server (docs/tech/multiplayer.md)
    NetJoin(crate::netcmd::NetJoinArgs),
    /// Play a whole session through a relay: a headless host, N simulated guests, a scenario, a verdict
    NetSim(crate::netsim::NetSimArgs),
}

#[derive(Args, Clone)]
struct PackArgs {
    /// pack folder (packs/tea)
    pack: PathBuf,
    /// base layer folder (default: the sibling folder named by pack.toml `base`)
    #[arg(long)]
    base: Option<PathBuf>,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Clone)]
struct RunArgs {
    pack: PathBuf,
    #[arg(long)]
    base: Option<PathBuf>,
    /// phase id (p1) or game phase number (1)
    #[arg(long)]
    phase: Option<String>,
    /// mechanic key
    #[arg(long, conflicts_with_all = ["mech_index", "start", "full_pull"])]
    mech: Option<String>,
    /// mechanic number of the phase menu, 1-based
    #[arg(long, conflicts_with_all = ["start", "full_pull"])]
    mech_index: Option<usize>,
    /// start point key: the phase from there
    #[arg(long, conflicts_with = "full_pull")]
    start: Option<String>,
    #[arg(long)]
    full_pull: bool,
    #[arg(long)]
    strat: Option<String>,
    #[arg(long, default_value_t = 0)]
    seed: u64,
    /// force a choice or a hidden roll: key=value (repeatable)
    #[arg(long = "choice")]
    choices: Vec<String>,
    /// write the journal (oracle format, schema 2)
    #[arg(long)]
    journal: Option<PathBuf>,
    #[arg(long, default_value = "en")]
    lang: String,
    /// enable a script debug tag (repeatable); implies --direct
    #[arg(long = "debug")]
    debug: Vec<String>,
    /// stop after this many seconds of game time (exit code 4)
    #[arg(long, default_value_t = run::DEFAULT_MAX_S)]
    max_s: f64,
    /// print the busiest script ticks (Rhai operations); implies --direct
    #[arg(long)]
    profile_scripts: bool,
    /// run on sim-core + sim-script without the session
    #[arg(long)]
    direct: bool,
    #[arg(long)]
    quiet: bool,
    /// a human seat that stands still (no input), as the application with `--seat` and nobody at the keys:
    /// t1|t2|h1|h2|m1|m2|r1|r2 (mt / ot accepted)
    #[arg(long)]
    seat: Option<String>,
    /// the "you" seat of the run (`RunConfig::focus`, default t1; `--seat` also sets it): t1|t2|h1|h2|m1|m2|r1|r2
    #[arg(long)]
    focus: Option<String>,
    /// practice setting (R10 / R12): deaths of the human-piloted seats are recorded but prevented (the seat stays
    /// alive); `--immortal` is the old name
    #[arg(long, alias = "immortal")]
    immortal_players: bool,
    /// practice setting (R12): the same for the bot seats
    #[arg(long)]
    immortal_bots: bool,
}

#[derive(Args, Clone)]
struct CheckArgs {
    pack: PathBuf,
    #[arg(long)]
    base: Option<PathBuf>,
    /// Validate missing indexed game assets against this game installation's SqPack files
    #[arg(long)]
    game_dir: Option<PathBuf>,
    /// skip the dry runs (R001) and the tests (R002)
    #[arg(long)]
    no_run: bool,
    /// R001 on the default run of each mechanic only
    #[arg(long)]
    quick: bool,
    /// list every logic file and the layer it resolves from
    #[arg(long)]
    show_sources: bool,
    /// print the expanded timeline of a phase
    #[arg(long)]
    show_timeline: Option<String>,
    #[arg(long)]
    strat: Option<String>,
    #[arg(long)]
    json: bool,
    /// warnings fail the check
    #[arg(long)]
    werror: bool,
    /// worker threads for the dry runs
    #[arg(short = 'j', long)]
    jobs: Option<usize>,
}

#[derive(Args, Clone)]
struct TestArgs {
    pack: PathBuf,
    /// only the tests whose file name contains this
    filter: Option<String>,
    #[arg(long)]
    base: Option<PathBuf>,
    /// repository root for expect.oracle paths (default: the first ancestor with an oracle folder)
    #[arg(long)]
    oracle_root: Option<PathBuf>,
}

#[derive(Args, Clone)]
struct DiffOpts {
    #[arg(long, default_value_t = 0.002)]
    pos_tol: f64,
    #[arg(long, default_value_t = 0.5)]
    face_tol: f64,
    #[arg(long, default_value_t = 0.05, conflicts_with = "no_height")]
    y_tol: f64,
    #[arg(long)]
    no_height: bool,
    /// ignore an event, `name` or `name@game_phase` (repeatable)
    #[arg(long = "ignore")]
    ignore: Vec<String>,
    /// divergences file (default: <pack>/tests/oracle_divergences.toml for oracle / parity)
    #[arg(long)]
    divergences: Option<PathBuf>,
    #[arg(long)]
    compare_names: bool,
    #[arg(long, default_value_t = 50)]
    max_report: usize,
    /// do not compare rng_draw / config_read even when both journals have them
    #[arg(long)]
    no_draws: bool,
    /// compare even when the headers describe different runs
    #[arg(long)]
    no_header_check: bool,
    /// machine-readable output
    #[arg(long)]
    json: bool,
}

impl DiffOpts {
    fn build(&self) -> Result<DiffOptions, String> {
        let mut o = DiffOptions {
            pos_tol: self.pos_tol,
            face_tol: self.face_tol,
            y_tol: if self.no_height { None } else { Some(self.y_tol) },
            compare_names: self.compare_names,
            max_report: self.max_report,
            compare_draws: if self.no_draws { Some(false) } else { None },
            check_header: !self.no_header_check,
            ..Default::default()
        };
        for i in &self.ignore {
            o.ignore.push(IgnoreRule::parse_cli(i)?);
        }
        if let Some(p) = &self.divergences {
            let text = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
            o.ignore.extend(diff::parse_divergences(&text).map_err(|e| format!("{}: {e}", p.display()))?);
            o.exceptions.extend(diff::parse_exceptions(&text).map_err(|e| format!("{}: {e}", p.display()))?);
        }
        Ok(o)
    }
}

#[derive(Args, Clone)]
struct DiffArgs {
    /// first journal (ours)
    a: PathBuf,
    /// second journal (the oracle)
    b: PathBuf,
    #[command(flatten)]
    opts: DiffOpts,
}

#[derive(Subcommand)]
enum JournalCmd {
    /// Compare two journals
    Diff(DiffArgs),
    /// Run our sim with an oracle journal's configuration, then diff
    Oracle {
        oracle: PathBuf,
        #[arg(long)]
        pack: PathBuf,
        #[arg(long)]
        base: Option<PathBuf>,
        #[arg(long)]
        strat: Option<String>,
        /// also write our journal here
        #[arg(long)]
        journal: Option<PathBuf>,
        #[command(flatten)]
        opts: DiffOpts,
    },
    /// Replay every journal of an oracle folder and print a table
    Parity {
        oracle_dir: PathBuf,
        #[arg(long)]
        pack: PathBuf,
        #[arg(long)]
        base: Option<PathBuf>,
        #[arg(long)]
        strat: Option<String>,
        #[arg(short = 'j', long)]
        jobs: Option<usize>,
        #[arg(long)]
        csv: Option<PathBuf>,
        /// only journals whose file name contains this
        #[arg(long)]
        filter: Option<String>,
        #[command(flatten)]
        opts: DiffOpts,
    },
    /// Show a journal: summary, one frame, or one entity
    Show {
        file: PathBuf,
        #[arg(long)]
        frame: Option<i64>,
        #[arg(long)]
        entity: Option<String>,
        /// with --entity and no --frame: one sample every N frames
        #[arg(long, default_value_t = 10)]
        every: i64,
    },
}

#[derive(Args, Clone)]
struct ParityTop {
    pack: PathBuf,
    #[arg(long)]
    oracle_dir: PathBuf,
    #[arg(long)]
    base: Option<PathBuf>,
    #[arg(long)]
    strat: Option<String>,
    #[arg(short = 'j', long)]
    jobs: Option<usize>,
    #[arg(long)]
    csv: Option<PathBuf>,
    #[arg(long)]
    filter: Option<String>,
    #[command(flatten)]
    opts: DiffOpts,
}

#[derive(Subcommand)]
enum ReplayCmd {
    /// The looks of the eight party members of a recording: one appearance file (.json) and one Glamourer design (.txt) per seat, and a report
    Looks {
        /// the recording (a file of the game's own replay recorder)
        replay: PathBuf,
        /// folder written to (mt.json, mt.txt, ..., rapport.txt)
        #[arg(long)]
        out: PathBuf,
        /// the game folder (default: the XIVSIM_GAME_DIR variable); without one the designs are not written
        #[arg(long)]
        game_dir: Option<PathBuf>,
        /// jobs (abbreviations, comma separated) that take the first seat of their pair, e.g. DRG,AST
        #[arg(long, value_delimiter = ',')]
        first: Vec<String>,
    },
}

#[derive(Subcommand)]
enum PackCmd {
    /// Write <PACK>/manifest.json: logic files with SHA-256
    Manifest {
        pack: PathBuf,
        #[arg(long)]
        base: Option<PathBuf>,
    },
    /// Write <PACKS>/index.json: the ids of the fight packs served there (the browser has no folder listing)
    Index {
        /// the packs folder (packs/)
        dir: PathBuf,
    },
    /// Build <PACK>.xpk: the pack and its base layer in one ZIP file (zstd per entry), docs/tech/pack-format.md.
    /// An audio pack (kind = "audio", packs/tea-audio) gives a separate private archive; --public is refused for it
    Build {
        /// pack folder (packs/tea); its base folder (packs/common) is taken from pack.toml
        pack: PathBuf,
        /// archive to write
        #[arg(short, long)]
        out: PathBuf,
        /// leave out the raw game files of game/ (listed in game/files.toml for xivsim-extract); players/ stays. The sound index of
        /// packs/<id>-audio (lists only) is added when that folder exists
        #[arg(long)]
        public: bool,
        /// zstd level 1..19
        #[arg(long, default_value_t = 12)]
        level: i32,
        /// compression threads (default: all cores)
        #[arg(long)]
        threads: Option<usize>,
        /// with --public: game installation the game/ files come from, to record its version in game/files.toml
        #[arg(long)]
        game: Option<PathBuf>,
    },
    /// Write <LAYER>/game/manifest.tsv for each layer folder given (packs/common packs/tea): the game files under its game/ with
    /// size and SHA-256, and the game version (--game). No game data in it; it is what a public pack ships to say which files it
    /// expects (docs/tech/game-dir-source.md). With --check, write nothing and fail when a manifest is missing or differs
    GameManifest {
        /// layer folders
        #[arg(required = true)]
        layers: Vec<PathBuf>,
        /// game installation, to record its version (without it the version of the manifest already there is kept)
        #[arg(long)]
        game: Option<PathBuf>,
        /// compare instead of writing
        #[arg(long)]
        check: bool,
        /// hashing threads (default: all cores)
        #[arg(long)]
        threads: Option<usize>,
    },
    /// Write the PUBLIC form of a pack as folders under --out (<out>/tea, <out>/common): the logic files, game/index.toml,
    /// game/ui_index.toml, game/manifest.tsv and players/<seat>.json; no other game file, no player export. A copy for a machine
    /// that has the game, nothing is published (docs/tech/pack-format.md section 12)
    Public {
        /// pack folder (packs/tea); its base folder is taken from pack.toml
        pack: PathBuf,
        /// folder that receives one folder per layer (outside the repository)
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Moved: completing a public pack from your game is done by the separate `xivsim-extract` program
    /// ([--game <folder>] [--out <folder>] [--threads N] [<pack>...]); this subcommand only says so.
    Extract {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Print what an .xpk says about itself (xpk.toml) and its entry statistics
    Info { file: PathBuf },
    /// Write the skin-sharing index of an .xpk (hash -> place of each character file in the archive), docs/tech/skin-share.md.
    /// Upload it next to the archive when the pack is published; the old index goes with the old archive
    SkinIndex {
        file: PathBuf,
        /// index to write (default: <FILE>.skinidx.json)
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
}

#[derive(Args, Clone)]
struct HostArgs {
    pack: PathBuf,
    #[arg(long)]
    base: Option<PathBuf>,
    #[arg(long)]
    nickname: String,
    #[arg(long, default_value_t = 0)]
    memory_clients: usize,
    /// network transport (phase 7): not available yet
    #[arg(long)]
    listen: Option<String>,
    #[arg(long)]
    phase: Option<String>,
    #[arg(long, conflicts_with_all = ["mech_index", "start"])]
    mech: Option<String>,
    #[arg(long, conflicts_with = "start")]
    mech_index: Option<usize>,
    #[arg(long)]
    start: Option<String>,
    #[arg(long)]
    strat: Option<String>,
    #[arg(long, default_value_t = 0)]
    seed: u64,
    #[arg(long = "choice")]
    choices: Vec<String>,
    #[arg(long)]
    journal: Option<PathBuf>,
}

// ---------------------------------------------------------------------------------------------------------------------

fn usage_err(msg: impl std::fmt::Display) -> i32 {
    eprintln!("error: {msg}");
    EXIT_USAGE
}

fn load(loc: &PackLoc) -> Result<xivsim_pack::Pack, String> {
    loc.load().map_err(|d| run::fmt_diags(&d))
}

fn run_spec(phase: &Option<String>, mech: &Option<String>, mech_index: Option<usize>, start: &Option<String>, full_pull: bool, strat: Option<String>, pack: &xivsim_pack::Pack) -> Result<RunSpec, String> {
    let select = if full_pull {
        Select::FullPull
    } else if let Some(m) = mech {
        Select::Mech(m.clone())
    } else if let Some(i) = mech_index {
        Select::MechIndex(i)
    } else if let Some(s) = start {
        Select::Start(s.clone())
    } else {
        Select::Phase
    };
    let phase = match phase {
        Some(p) => p.clone(),
        None if full_pull => String::new(),
        None => return Err("--phase is required (unless --full-pull)".into()),
    };
    let strat = strat.unwrap_or_else(|| default_strat(pack));
    Ok(RunSpec::new(&phase, select, &strat))
}

fn cmd_run(a: RunArgs) -> i32 {
    let loc = PackLoc::new(&a.pack, a.base.clone());
    let pack = match load(&loc) {
        Ok(p) => p,
        Err(e) => return usage_err(e),
    };
    let mut spec = match run_spec(&a.phase, &a.mech, a.mech_index, &a.start, a.full_pull, a.strat.clone(), &pack) {
        Ok(s) => s,
        Err(e) => return usage_err(e),
    };
    drop(pack);
    spec.seed = a.seed;
    spec.lang = a.lang.clone();
    spec.debug = a.debug.clone();
    spec.max_s = a.max_s;
    spec.profile = a.profile_scripts;
    spec.direct = a.direct;
    spec.immortal_players = a.immortal_players;
    spec.immortal_bots = a.immortal_bots;
    if let Some(s) = &a.seat {
        let key = match s.to_ascii_lowercase().as_str() {
            "mt" => "t1".to_string(),
            "ot" => "t2".to_string(),
            k => k.to_string(),
        };
        match xivsim_sim_core::Slot::from_key(&key) {
            Some(slot) => spec.still_seat = Some(slot),
            None => return usage_err(format!("--seat {s:?}: expected t1|t2|h1|h2|m1|m2|r1|r2 (or mt|ot)")),
        }
    }
    if let Some(f) = &a.focus {
        match xivsim_sim_core::Slot::from_key(&f.to_ascii_lowercase()) {
            Some(slot) => spec.focus = Some(slot),
            None => return usage_err(format!("--focus {f:?}: expected t1|t2|h1|h2|m1|m2|r1|r2")),
        }
    }
    spec.args = std::env::args().skip(1).collect();
    for c in &a.choices {
        match run::parse_choice(c) {
            Ok(kv) => spec.choices.push(kv),
            Err(e) => return usage_err(e),
        }
    }
    let out = match execute(&loc, &spec) {
        Ok(o) => o,
        Err(e) => return usage_err(e),
    };
    if let Some(p) = &a.journal {
        if let Err(e) = run::write_journal(p, &out.journal) {
            return usage_err(e);
        }
    }
    if !a.quiet {
        println!("{}", out.resolution);
        for l in &out.console {
            println!("{l}");
        }
        for l in &out.script_log {
            println!("[SCRIPT] {l}");
        }
        if spec.profile {
            for (ops, t) in &out.profile {
                println!("[PROFILE] {ops} operations at phase time {t:.3}");
            }
        }
    }
    if let Some(e) = &out.script_error {
        eprintln!("SCRIPT ERROR {}", run::fmt_script_error(e));
    }
    if !out.missing_text.is_empty() {
        eprintln!("warning: text key(s) missing at run time: {}", out.missing_text.join(", "));
    }
    let verdict = if out.script_error.is_some() {
        "script error".to_string()
    } else if out.timed_out {
        format!("timed out after {:.0} s of game time", spec.max_s)
    } else if out.clean {
        "clean".to_string()
    } else {
        format!("{} error(s)", out.fail_count)
    };
    println!(
        "[SIM] result: {verdict}; phase time {:.2} s, {} ticks, {}{}",
        out.phase_time,
        out.ticks,
        if out.used_session { "via session" } else { "direct" },
        if out.dead.is_empty() { String::new() } else { format!(", dead: {}", out.dead.join(",")) }
    );
    if out.prevented_deaths_players + out.prevented_deaths_bots > 0 {
        println!(
            "[SIM] completed with prevented deaths: {} (players {}, bots {}; practice settings --immortal-players / --immortal-bots; not clean)",
            out.prevented_deaths_players + out.prevented_deaths_bots,
            out.prevented_deaths_players,
            out.prevented_deaths_bots
        );
    }
    out.exit_code()
}

/// `check` on an audio pack (`kind = "audio"`): pack.toml and game/index.toml only; there is no fight to run.
fn cmd_check_audio(a: &CheckArgs) -> i32 {
    let (diags, id) = match xivsim_pack::audio::load_dir(&a.pack) {
        Ok(p) => (p.notes.clone(), p.id),
        Err(d) => (d, a.pack.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()),
    };
    let errors = diags.iter().filter(|d| d.is_error()).count();
    let warns = diags.iter().filter(|d| d.severity == xivsim_pack::Severity::Warn).count();
    if a.json {
        println!("{}", diagnostics_json(&diags));
    } else {
        for d in &diags {
            println!("{d}");
        }
        println!("check {id} (audio pack): {errors} error(s), {warns} warning(s)");
    }
    if errors > 0 || (a.werror && warns > 0) {
        EXIT_FAIL
    } else {
        EXIT_OK
    }
}

fn cmd_check(a: CheckArgs) -> i32 {
    let game = match a.game_dir.as_deref().map(|dir| xivsim_extract::Game::open_plain(Some(dir))).transpose() {
        Ok(game) => game,
        Err(e) => return usage_err(e),
    };
    if let Some(game) = &game {
        if let Err(e) = game.sqpack.read("exd/root.exl") {
            return usage_err(format!("cannot read SqPack installation at {}: {e}", game.root.display()));
        }
    }
    if xivsim_pack::audio::is_audio_dir(&a.pack) {
        return cmd_check_audio(&a);
    }
    let loc = PackLoc::new(&a.pack, a.base.clone());
    let pack = match load(&loc) {
        Ok(p) => p,
        Err(e) => {
            // a pack that does not even mount: the diagnostics are the answer
            if a.json {
                println!("{}", serde_json::json!({"mount_error": e}));
            } else {
                eprintln!("{e}");
            }
            return EXIT_USAGE;
        }
    };
    if a.show_sources {
        let _ = info::sources_text(&pack, &mut std::io::stdout());
    }
    if let Some(ph) = &a.show_timeline {
        let strat = a.strat.clone().unwrap_or_else(|| default_strat(&pack));
        if let Err(e) = info::timeline_text(&pack, ph, &strat, &mut std::io::stdout()) {
            return usage_err(e);
        }
    }
    let mut checked = std::collections::HashMap::new();
    let mut game_has_file = |path: &str| {
        if let Some(found) = checked.get(path) {
            return *found;
        }
        let found = game.as_ref().is_some_and(|g| g.sqpack.read(path).is_ok());
        checked.insert(path.to_owned(), found);
        found
    };
    let fallback: Option<&mut dyn FnMut(&str) -> bool> = if game.is_some() { Some(&mut game_has_file) } else { None };
    let mut diags = static_diagnostics(&pack, fallback);
    let static_errors = diags.iter().filter(|d| d.is_error()).count();
    if !a.no_run && static_errors == 0 {
        diags.extend(dry_runs(&loc, &pack, a.quick, a.jobs));
        diags.extend(test_diagnostics(&pack, &a.pack));
    }
    let errors = diags.iter().filter(|d| d.is_error()).count();
    let warns = diags.iter().filter(|d| d.severity == xivsim_pack::Severity::Warn).count();
    if a.json {
        println!("{}", diagnostics_json(&diags));
    } else {
        for d in &diags {
            println!("{d}");
        }
        let skipped = if !a.no_run && static_errors > 0 { " (dry runs skipped: static errors)" } else { "" };
        println!("check {}: {errors} error(s), {warns} warning(s){skipped}", pack.id());
    }
    if errors > 0 || (a.werror && warns > 0) {
        EXIT_FAIL
    } else {
        EXIT_OK
    }
}

fn cmd_test(a: TestArgs) -> i32 {
    let loc = PackLoc::new(&a.pack, a.base.clone());
    let pack = match load(&loc) {
        Ok(p) => p,
        Err(e) => return usage_err(e),
    };
    let root = a.oracle_root.clone().unwrap_or_else(|| testrun::guess_root(&a.pack));
    let results = testrun::run_tests(&pack, a.filter.as_deref(), &root, None);
    if results.is_empty() {
        println!("no test found{}", a.filter.as_ref().map(|f| format!(" matching {f:?}")).unwrap_or_default());
        return EXIT_OK;
    }
    let mut failed = 0;
    for r in &results {
        println!("{} {}", if r.passed { "PASS" } else { "FAIL" }, r.name);
        for m in &r.messages {
            println!("     {m}");
        }
        if !r.passed {
            failed += 1;
        }
    }
    println!("{} test(s), {failed} failed", results.len());
    if failed > 0 {
        EXIT_FAIL
    } else {
        EXIT_OK
    }
}

fn cmd_choices(a: PackArgs, human: bool) -> i32 {
    let loc = PackLoc::new(&a.pack, a.base.clone());
    let pack = match load(&loc) {
        Ok(p) => p,
        Err(e) => return usage_err(e),
    };
    let ftl = match Localizer::new(&pack, None) {
        Ok(l) => l,
        Err(d) => return usage_err(run::fmt_diags(&d)),
    };
    if human && !a.json {
        let _ = info::list_text(&pack, &ftl, &mut std::io::stdout());
    } else {
        println!("{}", serde_json::to_string_pretty(&info::choices_json(&pack, &ftl)).unwrap_or_default());
    }
    EXIT_OK
}

fn cmd_diff(a: DiffArgs) -> i32 {
    let opt = match a.opts.build() {
        Ok(o) => o,
        Err(e) => return usage_err(e),
    };
    report_diff(diff::diff_files(&a.a, &a.b, &opt), a.opts.json)
}

fn report_diff(r: Result<diff::Report, String>, json: bool) -> i32 {
    match r {
        Err(e) => usage_err(e),
        Ok(r) => {
            if json {
                println!("{}", serde_json::to_string_pretty(&r.full_json()).unwrap_or_default());
            } else {
                let _ = diff::print_report(&r, &mut std::io::stdout(), true);
            }
            if r.is_identical() {
                EXIT_OK
            } else {
                EXIT_FAIL
            }
        }
    }
}

fn cmd_oracle(oracle_path: &Path, pack: &Path, base: Option<PathBuf>, strat: Option<String>, journal: Option<PathBuf>, opts: &DiffOpts) -> i32 {
    let loc = PackLoc::new(pack, base);
    let p = match load(&loc) {
        Ok(p) => p,
        Err(e) => return usage_err(e),
    };
    let mut opt = match opts.build() {
        Ok(o) => o,
        Err(e) => return usage_err(e),
    };
    if opts.divergences.is_none() {
        match oracle::divergence_rules(&p, None) {
            Ok(r) => opt.ignore.extend(r),
            Err(e) => return usage_err(e),
        }
        match oracle::divergence_exceptions(&p, None) {
            Ok(r) => opt.exceptions.extend(r),
            Err(e) => return usage_err(e),
        }
    }
    match oracle::replay(&p, oracle_path, &opt, strat.as_deref(), "en") {
        Err(e) => usage_err(e),
        Ok(r) => {
            if let Some(j) = journal {
                if let Err(e) = run::write_journal(&j, &r.outcome.journal) {
                    return usage_err(e);
                }
            }
            if !opts.json {
                for n in &r.notes {
                    println!("note: {n}");
                }
                if !r.unforced_hidden.is_empty() {
                    println!("note: hidden rolls missing in oracle header (schema 1), drawn from our streams: {}", r.unforced_hidden.join(", "));
                }
            }
            report_diff(Ok(r.report), opts.json)
        }
    }
}

fn cmd_parity(pack: &Path, base: Option<PathBuf>, dir: &Path, strat: Option<String>, jobs: Option<usize>, csv: Option<PathBuf>, filter: Option<String>, opts: &DiffOpts) -> i32 {
    let loc = PackLoc::new(pack, base);
    let opt = match opts.build() {
        Ok(o) => o,
        Err(e) => return usage_err(e),
    };
    let rows = match journalcmd::parity(&loc, dir, &opt, jobs, strat.as_deref(), "en", filter.as_deref()) {
        Ok(r) => r,
        Err(e) => return usage_err(e),
    };
    if let Some(c) = csv {
        if let Err(e) = run::write_journal(&c, &journalcmd::csv(&rows)) {
            return usage_err(e);
        }
    }
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&journalcmd::rows_json(&rows)).unwrap_or_default());
    } else {
        let _ = journalcmd::print_table(&rows, &mut std::io::stdout());
    }
    if rows.iter().all(|r| r.ok()) {
        EXIT_OK
    } else {
        EXIT_FAIL
    }
}

fn cmd_manifest(pack: &Path, base: Option<PathBuf>) -> i32 {
    let loc = PackLoc::new(pack, base);
    let p = match load(&loc) {
        Ok(p) => p,
        Err(e) => return usage_err(e),
    };
    match info::manifest_json(&p) {
        Ok(v) => {
            let path = pack.join("manifest.json");
            match std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap_or_default() + "\n") {
                Ok(()) => {
                    println!("wrote {} ({} files)", path.display(), v["files"].as_array().map_or(0, |f| f.len()));
                    EXIT_OK
                }
                Err(e) => usage_err(format!("{}: {e}", path.display())),
            }
        }
        Err(e) => usage_err(e),
    }
}

/// `pack index`: `<dir>/index.json` = `{"format":1,"packs":["dsr","tea"]}`, the sorted folders of `dir` that hold a
/// `pack.toml` and a `manifest.json` (the base layer `common` is not a fight and is left out).
fn cmd_index(dir: &Path) -> i32 {
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(e) => return usage_err(format!("{}: {e}", dir.display())),
    };
    let mut ids: Vec<String> = rd
        .flatten()
        .filter(|e| e.file_name() != "common" && e.path().join("pack.toml").is_file() && e.path().join("manifest.json").is_file() && !xivsim_pack::audio::is_audio_dir(e.path()))
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    ids.sort();
    let path = dir.join("index.json");
    let v = serde_json::json!({ "format": 1, "packs": ids });
    match std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap_or_default() + "\n") {
        Ok(()) => {
            println!("wrote {} ({} packs)", path.display(), ids.len());
            EXIT_OK
        }
        Err(e) => usage_err(format!("{}: {e}", path.display())),
    }
}

fn mib(b: u64) -> String {
    format!("{:.1} MiB", b as f64 / 1_048_576.0)
}

/// Version (`ffxivgame.ver`) of the game installation at `given`: the install root, its `game` folder or its `sqpack`
/// folder (same rules as the extractor, which is a separate program).
fn game_install_version(given: &Path) -> Result<String, String> {
    let has = |p: &Path| p.join("sqpack").join("ffxiv").is_dir();
    let root = if has(given) {
        given.to_path_buf()
    } else if has(&given.join("game")) {
        given.join("game")
    } else if given.join("ffxiv").is_dir() && given.file_name().is_some_and(|n| n.eq_ignore_ascii_case("sqpack")) {
        given.parent().map(Path::to_path_buf).unwrap_or_default()
    } else {
        return Err(format!("no game installation at {} (expected a folder holding sqpack/ffxiv)", given.display()));
    };
    let v = std::fs::read_to_string(root.join("ffxivgame.ver")).map(|s| s.trim().to_string()).ok().filter(|s| !s.is_empty());
    Ok(v.unwrap_or_else(|| "unknown".into()))
}

/// `pack game-manifest`: `<layer>/game/manifest.tsv` of each layer folder (see `xivsim_pack::gamemanifest`).
fn cmd_game_manifest(layers: &[PathBuf], game: Option<&Path>, check: bool, threads: Option<usize>) -> i32 {
    use xivsim_pack::gamemanifest::{self, Manifest};
    let version = match game.map(game_install_version) {
        Some(Ok(v)) => Some(v),
        Some(Err(e)) => return usage_err(e),
        None => None,
    };
    let threads = threads.unwrap_or_else(|| std::thread::available_parallelism().map_or(4, |n| n.get())).max(1);
    let mut bad = false;
    for layer in layers {
        let file = layer.join(gamemanifest::FILE);
        let old = std::fs::read_to_string(&file).ok().map(|t| Manifest::parse(&t));
        let m = match gamemanifest::collect(layer, version.clone().or_else(|| old.as_ref().and_then(|o| o.version.clone())), threads) {
            Ok(m) => m,
            Err(e) => return usage_err(e),
        };
        if check {
            let same = old.as_ref().is_some_and(|o| o.files == m.files);
            println!("{}: {} ({} files, version {})", layer.display(), if same { "ok" } else if old.is_some() { "DIFFERS" } else { "MISSING" }, m.files.len(), m.version.as_deref().unwrap_or("unknown"));
            bad |= !same;
            continue;
        }
        if m.files.is_empty() {
            println!("{}: no game files, nothing written", layer.display());
            continue;
        }
        let text = m.to_text();
        if let Err(e) = std::fs::write(&file, &text) {
            return usage_err(format!("{}: {e}", file.display()));
        }
        println!("wrote {} ({} files, {} KiB, version {})", file.display(), m.files.len(), text.len().div_ceil(1024), m.version.as_deref().unwrap_or("unknown"));
    }
    if bad {
        EXIT_FAIL
    } else {
        EXIT_OK
    }
}

fn cmd_pack_build(pack: &Path, out: &Path, public: bool, level: i32, threads: Option<usize>, game: Option<&Path>) -> i32 {
    if !(1..=19).contains(&level) {
        return usage_err("--level must be between 1 and 19");
    }
    let game_version = match game.map(game_install_version) {
        Some(Ok(v)) => Some(v),
        Some(Err(e)) => return usage_err(e),
        None => None,
    };
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        if let Err(e) = std::fs::create_dir_all(parent) {
            return usage_err(format!("{}: {e}", parent.display()));
        }
    }
    let mut o = xivsim_pack::xpk_build::BuildOptions { level, public, game_version, ..Default::default() };
    if let Some(t) = threads {
        o.threads = t.max(1);
    }
    match xivsim_pack::xpk_build::build_pack(pack, out, &o) {
        Ok(r) => {
            let m = r.meta.as_ref();
            println!(
                "wrote {}: {} entries ({} zstd, {} stored), {} -> {} ({:.1} %), {:.1} s, {}",
                out.display(),
                r.entries,
                r.zstd_entries,
                r.stored_entries,
                mib(r.raw_bytes),
                mib(r.archive_bytes),
                100.0 * r.archive_bytes as f64 / r.raw_bytes.max(1) as f64,
                r.seconds,
                if public { "public (no raw game files, no player exports)" } else { "private (everything: do not publish)" },
            );
            for (what, (n, b)) in [("players/", r.aliased_players), ("game/", r.aliased_game), ("other", r.aliased_other)] {
                println!("not stored twice, {what}: {n} identical files, {} saved", mib(b));
            }
            if let Some(m) = m {
                println!("id {} version {} logic_hash {} content_hash {}", m.id, m.version, m.logic_hash, m.content_hash);
            }
            EXIT_OK
        }
        Err(e) => usage_err(e),
    }
}

fn cmd_pack_info(file: &Path) -> i32 {
    let a = match xivsim_pack::xpk::Archive::open_path(file) {
        Ok(a) => a,
        Err(e) => return usage_err(e),
    };
    let m = &a.meta;
    println!("{}: id {} version {} base {:?} public {}", file.display(), m.id, m.version, m.base, m.public);
    println!("logic_hash   {}", m.logic_hash);
    println!("content_hash {}", m.content_hash);
    let (mut raw, mut stored, mut z) = (0u64, 0usize, 0usize);
    for e in &a.dir.entries {
        raw += e.size;
        if e.method == xivsim_pack::xpk::METHOD_ZSTD {
            z += 1;
        } else {
            stored += 1;
        }
    }
    println!(
        "{} entries ({z} zstd, {stored} stored) and {} aliases (same bytes as another entry), {} -> {} on disk",
        a.dir.entries.len(),
        a.dir.aliases().len(),
        mib(raw),
        mib(a.file_len)
    );
    let ok = a.dir.content_hash() == m.content_hash;
    println!("content_hash {}", if ok { "matches the directory" } else { "DOES NOT match the directory (damaged or edited archive)" });
    if ok { EXIT_OK } else { EXIT_FAIL }
}

fn cmd_host(a: HostArgs) -> i32 {
    if a.listen.is_some() {
        return usage_err("transport not available yet (network transports arrive in phase 7); use --memory-clients");
    }
    let loc = PackLoc::new(&a.pack, a.base.clone());
    let pack = match load(&loc) {
        Ok(p) => p,
        Err(e) => return usage_err(e),
    };
    let mut spec = match run_spec(&a.phase, &a.mech, a.mech_index, &a.start, false, a.strat.clone(), &pack) {
        Ok(s) => s,
        Err(e) => return usage_err(e),
    };
    spec.seed = a.seed;
    for c in &a.choices {
        match run::parse_choice(c) {
            Ok(kv) => spec.choices.push(kv),
            Err(e) => return usage_err(e),
        }
    }
    match host::run_host(&loc, &spec, &a.nickname, a.memory_clients) {
        Err(e) => usage_err(e),
        Ok(r) => {
            if let Some(p) = &a.journal {
                if let Err(e) = run::write_journal(p, &r.journal) {
                    return usage_err(e);
                }
            }
            println!("[SIM] host {}: {} clients; {} ticks; {}", a.nickname, r.clients.len(), r.ticks, if r.clean { "clean".to_string() } else { format!("{} error(s)", r.fail_count) });
            for c in &r.clients {
                println!("  client {:<8} welcomed={} run={:?} events={} latest_tick={}", c.nickname, c.welcomed, c.run_id, c.events, c.latest_tick);
            }
            let all_ok = r.ended && r.clients.iter().all(|c| c.welcomed && c.run_id.is_some() && c.events > 0);
            if !all_ok {
                eprintln!("error: a client did not receive the run");
                return EXIT_FAIL;
            }
            if r.fail_count > 0 {
                EXIT_FAIL
            } else {
                EXIT_OK
            }
        }
    }
}

/// Parses `args` (including the program name) and runs the command; returns the process exit code.
pub fn real_main<I, T>(args: I) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    let cli = match Cli::try_parse_from(args) {
        Ok(c) => c,
        Err(e) => {
            let code = if e.use_stderr() { EXIT_USAGE } else { EXIT_OK };
            let _ = e.print();
            return code;
        }
    };
    let code = match cli.cmd {
        Cmd::Run(a) => cmd_run(a),
        Cmd::Check(a) => cmd_check(a),
        Cmd::Test(a) => cmd_test(a),
        Cmd::Choices(a) => cmd_choices(a, false),
        Cmd::List(a) => cmd_choices(a, true),
        Cmd::Diff(a) => cmd_diff(a),
        Cmd::Parity(p) => cmd_parity(&p.pack, p.base, &p.oracle_dir, p.strat, p.jobs, p.csv, p.filter, &p.opts),
        Cmd::Journal(j) => match j {
            JournalCmd::Diff(a) => cmd_diff(a),
            JournalCmd::Oracle { oracle, pack, base, strat, journal, opts } => cmd_oracle(&oracle, &pack, base, strat, journal, &opts),
            JournalCmd::Parity { oracle_dir, pack, base, strat, jobs, csv, filter, opts } => cmd_parity(&pack, base, &oracle_dir, strat, jobs, csv, filter, &opts),
            JournalCmd::Show { file, frame, entity, every } => match journalcmd::show(&file, frame, entity.as_deref(), every, &mut std::io::stdout()) {
                Ok(()) => EXIT_OK,
                Err(e) => usage_err(e),
            },
        },
        Cmd::Pack(PackCmd::Manifest { pack, base }) => cmd_manifest(&pack, base),
        Cmd::Pack(PackCmd::Index { dir }) => cmd_index(&dir),
        Cmd::Pack(PackCmd::Build { pack, out, public, level, threads, game }) => cmd_pack_build(&pack, &out, public, level, threads, game.as_deref()),
        Cmd::Pack(PackCmd::GameManifest { layers, game, check, threads }) => cmd_game_manifest(&layers, game.as_deref(), check, threads),
        Cmd::Pack(PackCmd::Public { pack, out }) => match xivsim_pack::xpk_build::write_public_folders(&pack, &out) {
            Ok(w) => {
                for (name, n) in w {
                    println!("wrote {}: {n} files (public form: no game files, no player exports)", out.join(name).display());
                }
                EXIT_OK
            }
            Err(e) => usage_err(e),
        },
        Cmd::Pack(PackCmd::Extract { .. }) => usage_err("this program does not extract game files any more: run the separate `xivsim-extract` program (same options)"),
        Cmd::Pack(PackCmd::Info { file }) => cmd_pack_info(&file),
        Cmd::Pack(PackCmd::SkinIndex { file, out }) => {
            let out = out.unwrap_or_else(|| {
                let mut s = file.clone().into_os_string();
                s.push(".skinidx.json");
                PathBuf::from(s)
            });
            match crate::skinindex::write(&file, &out) {
                Ok(n) => {
                    println!("{}: {n} files indexed", out.display());
                    0
                }
                Err(e) => usage_err(e),
            }
        }
        Cmd::Replay(ReplayCmd::Looks { replay, out, game_dir, first }) => match crate::replaylooks::run(crate::replaylooks::LooksArgs { replay, out, game_dir, first }) {
            Ok(report) => {
                print!("{report}");
                EXIT_OK
            }
            Err(e) => usage_err(e),
        },
        Cmd::Host(a) => cmd_host(a),
        Cmd::NetHost(a) => crate::netcmd::net_host(a),
        Cmd::NetJoin(a) => crate::netcmd::net_join(a),
        Cmd::NetSim(a) => crate::netsim::net_sim(a),
    };
    let _ = std::io::stdout().flush();
    code
}
