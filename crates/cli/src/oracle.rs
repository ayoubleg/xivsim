//! `journal oracle` / `journal parity` (05 §4.1): rebuild the run an oracle journal describes, run it, diff it.

use std::path::Path;

use serde_json::Value;
use xivsim_pack::i18n::Localizer;
use xivsim_pack::Pack;
use xivsim_sim_core::Text;

use crate::diff::{self, DiffOptions, IgnoreRule, Report};
use crate::run::{run_direct, RunOutcome, RunSpec, Select};

/// What the oracle header says about the run, translated to a [`RunSpec`].
#[derive(Debug)]
pub struct OracleRun {
    pub spec: RunSpec,
    /// facts worth printing (forced values count, missing hidden rolls...)
    pub notes: Vec<String>,
    /// the header is schema 1: hidden rolls are not recorded
    pub schema: i64,
}

fn norm(s: &str) -> String {
    s.trim().to_lowercase()
}

/// Builds the run spec of an oracle header against `pack`. Err = the pack and the journal disagree (the mechanic
/// label, the phase), reported instead of comparing something else (05 §4.1).
pub fn spec_from_header(pack: &Pack, header: &Value, strat_override: Option<&str>) -> Result<OracleRun, String> {
    let loc = Localizer::new(pack, None).map_err(|d| crate::run::fmt_diags(&d))?;
    let label = |k: &str| loc.render("en", &Text::key(k));
    let strat = match strat_override {
        Some(s) => s.to_string(),
        None => {
            let s = norm(header["strat"].as_str().unwrap_or(""));
            if s.is_empty() {
                crate::run::default_strat(pack)
            } else {
                s
            }
        }
    };
    let mode = header["mode"].as_str().unwrap_or("");
    let gp = header["game_phase"].as_u64().unwrap_or(1) as usize;
    let phase = pack
        .phases
        .iter()
        .find(|p| p.index as usize + 1 == gp)
        .ok_or_else(|| format!("config mismatch: the journal is for game phase {gp}, the pack has no such phase"))?;
    let mut notes = Vec::new();
    let select = match mode {
        "mechanic" => {
            let idx = header["mechanic"]["index"].as_u64().ok_or("the journal header has no mechanic.index")? as usize;
            let m = idx
                .checked_sub(1)
                .and_then(|i| phase.mechanics.get(i))
                .ok_or_else(|| format!("config mismatch: mechanic {idx} of phase {} does not exist in the pack ({} mechanics)", phase.id, phase.mechanics.len()))?;
            if let Some(name) = header["mechanic"]["name"].as_str() {
                let ours = label(&m.label);
                if norm(&ours) != norm(name) {
                    return Err(format!("config mismatch: mechanic {idx} is {ours:?} in the pack and {name:?} in the journal"));
                }
            }
            Select::Mech(m.key.clone())
        }
        "phase" => {
            let si = header["start"]["index"].as_u64().unwrap_or(0) as usize;
            let s = phase.starts.get(si).ok_or_else(|| format!("config mismatch: start point {si} of phase {} does not exist", phase.id))?;
            if let Some(name) = header["start"]["name"].as_str() {
                let ours = label(&s.label);
                if norm(&ours) != norm(name) {
                    return Err(format!("config mismatch: start point {si} is {ours:?} in the pack and {name:?} in the journal"));
                }
            }
            Select::Start(s.key.clone())
        }
        "full_pull" => Select::FullPull,
        other => return Err(format!("the journal header has an unknown mode {other:?}")),
    };
    let mut spec = RunSpec::new(&phase.id, select, &strat);
    spec.direct = true;
    spec.seed = header["seed"].as_u64().unwrap_or(0);
    // debugging a replay: XIVSIM_DEBUG=plan,trace turns the script debug tags on (as `run --debug`)
    if let Ok(tags) = std::env::var("XIVSIM_DEBUG") {
        spec.debug.extend(tags.split(',').filter(|t| !t.is_empty()).map(str::to_string));
    }
    let schema = header["schema"].as_i64().unwrap_or(1);
    // Every value the oracle resolved is forced. `draws` (schema 2) has them all, hidden rolls included; `rolled`
    // (schema 1) has the menu choices only (REC:320-323).
    let mut forced: Vec<(String, u32)> = Vec::new();
    if let Some(draws) = header["draws"].as_array() {
        for d in draws {
            let (Some(key), Some(result)) = (d["key"].as_str(), d["result"].as_u64()) else { continue };
            let kind = d["kind"].as_str().unwrap_or("");
            // a fixed default is a read, not a draw: the declaration supplies it
            if kind == "config_read" || d["source"] == "default" {
                continue;
            }
            let k = match kind {
                "roll" | "roll_shuffle" => format!("_{key}"),
                _ => key.to_string(),
            };
            if !forced.iter().any(|(x, _)| x == &k) {
                forced.push((k, result as u32));
            }
        }
    } else if let Some(rolled) = header["rolled"].as_object() {
        for (k, v) in rolled {
            let key = k.split_once('.').map_or(k.as_str(), |(_, b)| b);
            if let Some(v) = v.as_u64() {
                forced.push((key.to_string(), v as u32));
            }
        }
    }
    // keep only keys the pack knows (a Godot-only key would be a usage error)
    let known = |k: &str| k.starts_with('_') || pack.choices.iter().any(|c| c.key == k);
    let (keep, dropped): (Vec<_>, Vec<_>) = forced.into_iter().partition(|(k, _)| known(k));
    if !dropped.is_empty() {
        notes.push(format!("{} oracle value(s) have no declared choice in the pack and are not forced: {}", dropped.len(),
            dropped.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>().join(", ")));
    }
    spec.choices = keep;
    // Godot's `player_role` seat is the `Player` node, which keeps its own gravity even when a bot drives it in
    // spectate (sim-core: focus seat), so the replay uses the same seat as "you" (REC header `player_role`).
    if let Some(r) = header["player_role"].as_str().and_then(xivsim_sim_core::Slot::from_key) {
        spec.focus = Some(r);
    }
    // Without --spectate the `player_role` seat is driven by the keyboard (REC `human_controlled`): a human seat here,
    // which stands still unless the journal has `input` events (tea_oracle_input.gd, `input_commands`).
    if header["spectate"] == false {
        let humans: Vec<xivsim_sim_core::Slot> = header["human_controlled"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().and_then(xivsim_sim_core::Slot::from_key)).collect())
            .unwrap_or_default();
        match humans.as_slice() {
            [] => {}
            [s] => {
                spec.still_seat = Some(*s);
                notes.push(format!("human seat {} (journal without --spectate)", s.key()));
            }
            _ => return Err(format!("config mismatch: {} human seats in the journal, the replay supports one", humans.len())),
        }
    }
    notes.push(format!("{} value(s) forced from the {} of the journal (schema {schema})", spec.choices.len(), if header["draws"].is_array() { "draws" } else { "rolled" }));
    Ok(OracleRun { spec, notes, schema })
}

/// Result of one oracle replay.
pub struct OracleResult {
    pub outcome: RunOutcome,
    pub report: Report,
    pub notes: Vec<String>,
    /// hidden rolls our run drew that the (schema 1) oracle could not tell us: the comparison cannot be exact
    pub unforced_hidden: Vec<String>,
}

pub fn divergence_rules(pack: &Pack, file: Option<&Path>) -> Result<Vec<IgnoreRule>, String> {
    if let Some(p) = file {
        let text = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
        return diff::parse_divergences(&text).map_err(|e| format!("{}: {e}", p.display()));
    }
    match pack.file("tests/oracle_divergences.toml") {
        Some(f) => diff::parse_divergences(f.text()).map_err(|e| format!("tests/oracle_divergences.toml: {e}")),
        None => Ok(Vec::new()),
    }
}

/// The approved-divergence `[[exception]]` entries of the same file as [`divergence_rules`].
pub fn divergence_exceptions(pack: &Pack, file: Option<&Path>) -> Result<Vec<diff::Exception>, String> {
    if let Some(p) = file {
        let text = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
        return diff::parse_exceptions(&text).map_err(|e| format!("{}: {e}", p.display()));
    }
    match pack.file("tests/oracle_divergences.toml") {
        Some(f) => diff::parse_exceptions(f.text()).map_err(|e| format!("tests/oracle_divergences.toml: {e}")),
        None => Ok(Vec::new()),
    }
}

/// The `input` events of a journal recorded with scripted input (tea_oracle_input.gd, oracle/README.md "Siège humain"):
/// each becomes a `Move` command of its seat, applied before the tick sampled as its frame `f`. `dir` is the world
/// direction [x, z] Godot's movement controller derived from the keys (PMC:121-123), already normalized.
///
/// The model of a keyboard seat turns on its own in Godot (PMC:131-169: `rotation_offset` from the keys, then
/// `model.rotation.y = lerp_angle(rotation.y, twist + offset, 0.15)` every physics frame); in xivsim the client sends
/// the facing (`CommandKind::Face`, 01 §6). The replay plays that client: one `Face` per frame from the first input
/// to the last frame of the journal. Not modelled: the early return of PMC:113 (frozen / sliding seat).
pub fn input_commands(path: &Path) -> Result<Vec<(u64, xivsim_sim_core::PlayerCommand)>, String> {
    use xivsim_sim_core::{CommandKind, PlayerCommand, Slot, Vec2};
    struct Input {
        f: u64,
        slot: Slot,
        keys: (f64, f64),
        twist: f64,
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut out = Vec::new();
    let mut inputs: Vec<Input> = Vec::new();
    let mut last_f = 0u64;
    for (n, line) in text.lines().enumerate() {
        if line.starts_with("{\"type\":\"tick\"") || line.starts_with("{\"type\":\"verdict\"") {
            if let Some(f) = line.split("\"f\":").nth(1).and_then(|s| s.split(',').next()).and_then(|s| s.parse::<u64>().ok()) {
                last_f = last_f.max(f);
            }
            continue;
        }
        if !line.contains("\"ev\":\"input\"") {
            continue;
        }
        let v: Value = serde_json::from_str(line).map_err(|e| format!("{}:{}: {e}", path.display(), n + 1))?;
        let bad = || format!("{}:{}: malformed input event", path.display(), n + 1);
        let f = v["f"].as_u64().ok_or_else(bad)?;
        let slot = v["seat"].as_str().and_then(Slot::from_key).ok_or_else(bad)?;
        let (x, z) = (v["dir"][0].as_f64().ok_or_else(bad)?, v["dir"][1].as_f64().ok_or_else(bad)?);
        // the journal rounds to 1e-4: a diagonal (0.7071, 0.7071) is put back to unit length like Godot's `normalized()`
        let d = Vec2::new(x, z);
        let dir = if d.length_squared() > 0.0 { d.normalized() } else { d };
        out.push((f, PlayerCommand { slot, kind: CommandKind::Move { dir } }));
        let keys = (v["input"][0].as_f64().unwrap_or(0.0), v["input"][1].as_f64().unwrap_or(0.0));
        inputs.push(Input { f, slot, keys, twist: v["twist"].as_f64().unwrap_or(0.0) });
    }
    inputs.sort_by_key(|i| i.f);
    for slot in Slot::ALL {
        let mine: Vec<&Input> = inputs.iter().filter(|i| i.slot == slot).collect();
        let Some(first) = mine.first() else { continue };
        // PMC state of an unturned model (the seat's model starts at rotation 0, face north)
        let (mut rot, mut target, mut offset) = (0.0f64, 0.0f64, 0.0f64);
        let (mut keys, mut twist) = ((0.0, 0.0), 0.0);
        let mut next = 0;
        for f in first.f..=last_f {
            while next < mine.len() && mine[next].f <= f {
                keys = mine[next].keys;
                twist = mine[next].twist;
                next += 1;
            }
            let (x, y) = keys;
            let idle = x == 0.0 && y == 0.0;
            let last_input_back = (x == 0.0 && y == 1.0) || idle;
            if x == 0.0 && y == 1.0 {
                offset = 180.0; // PMC:142-143 run backward
            } else if y < 0.0 && y > -1.0 {
                offset = -63.65 * x; // PMC:145-146 forward strafe
            } else if y > 0.0 && y < 1.0 {
                offset = -190.95 * x; // PMC:148-149 back strafe
            } else if !last_input_back {
                offset = 0.0; // PMC:151-152
            }
            if !idle {
                target = twist + offset.to_radians(); // PMC:167-168
            }
            rot = godot_lerp_angle(rot, target, 0.15); // PMC:169, rotation_speed 0.15
            let bearing = xivsim_sim_core::geom::fposmod(-rot.to_degrees(), 360.0);
            out.push((f, PlayerCommand { slot, kind: CommandKind::Face { bearing } }));
        }
    }
    out.sort_by_key(|(f, _)| *f);
    Ok(out)
}

/// GDScript `lerp_angle` (math_funcs.h): `d = fmod(to - from, TAU); from + (fmod(2d, TAU) - d) * weight`.
fn godot_lerp_angle(from: f64, to: f64, weight: f64) -> f64 {
    let tau = std::f64::consts::TAU;
    let d = (to - from) % tau;
    from + ((2.0 * d) % tau - d) * weight
}

/// Runs our sim with the oracle's configuration and diffs the two journals.
pub fn replay(pack: &Pack, oracle_path: &Path, opt: &DiffOptions, strat: Option<&str>, lang: &str) -> Result<OracleResult, String> {
    let mut reader = diff::Reader::open(oracle_path)?;
    let header = reader.header.clone();
    let or = spec_from_header(pack, &header, strat)?;
    let mut spec = or.spec;
    spec.lang = lang.to_string();
    if spec.still_seat.is_some() {
        spec.inputs = input_commands(oracle_path)?;
    }
    let outcome = run_direct(pack, &spec)?;
    if std::env::var("XIVSIM_DEBUG").is_ok() {
        for l in &outcome.script_log {
            println!("[SCRIPT] {l}");
        }
    }
    let mut ours = diff::Reader::from_text(&outcome.journal, "ours")?;
    let report = diff::diff(&mut ours, &mut reader, opt)?;
    let unforced_hidden = if or.schema < 2 { outcome.hidden_drawn.iter().map(|(k, _)| k.clone()).collect() } else { Vec::new() };
    Ok(OracleResult { outcome, report, notes: or.notes, unforced_hidden })
}
