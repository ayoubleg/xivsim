//! `journal oracle` / `journal parity` (05 §4.1): rebuild the run an oracle journal describes, run it, diff it.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;
use xivsim_pack::i18n::Localizer;
use xivsim_pack::Pack;
use xivsim_sim_core::{SimEvent, Text};

use crate::diff::{self, DiffOptions, IgnoreRule, Report};
use crate::run::{run_for_recording, RunOutcome, RunSpec, Select};

/// Only recordings from the former 4.x runtime have the double spawn impulse and
/// early sprint expiry. Earlier native journals used the same field with value "xivsim".
pub(crate) fn archived_physics(header: &Value) -> bool {
    header["godot"].as_str().is_some_and(|v| v.starts_with("4."))
}

#[derive(Debug)]
struct FrenchYell {
    key: &'static str,
    current: &'static str,
    legacy: &'static str,
}

const LEGACY_FRENCH_YELLS: [FrenchYell; 2] = [
    FrenchYell {
        key: "tea-p2-yell-final-judgment",
        current: "Unités de combat... Mode “Justice ultime” !",
        legacy: "Mode Justice ultime",
    },
    FrenchYell {
        key: "tea-p3-yell-creator",
        current: "Je suis Alexander... Le Créateur mécanique... Que mon jugement vous conduise vers l'utopie !",
        legacy: "Le Créateur mécanique",
    },
];

#[derive(Debug, Default)]
pub(crate) struct GodotYells {
    // The exported JSON has no Fluent key. Keep it alongside the replay's line number.
    lines: BTreeMap<usize, &'static FrenchYell>,
}

impl GodotYells {
    pub(crate) fn record(&mut self, line: usize, event: &SimEvent) {
        if let SimEvent::NpcYell { text, .. } = event {
            if text.args.is_empty() {
                if let Some(yell) = LEGACY_FRENCH_YELLS.iter().find(|yell| yell.key == text.key) {
                    self.lines.insert(line, yell);
                }
            }
        }
    }

    pub(crate) fn equivalent(&self, line: usize, actual: &Value, oracle: &Value) -> bool {
        let Some(yell) = self.lines.get(&line) else { return false };
        actual["ev"] == "npc_yell"
            && oracle["ev"] == "npc_yell"
            && actual["src"] == oracle["src"]
            && actual["text_fr"] == yell.current
            && oracle["text_fr"] == yell.legacy
    }

    fn notes(&self) -> impl Iterator<Item = String> + '_ {
        LEGACY_FRENCH_YELLS.iter().filter_map(|yell| {
            self.lines
                .values()
                .any(|recorded| recorded.key == yell.key)
                .then(|| format!("Godot French wording compatibility for {} (exact historical and current text)", yell.key))
        })
    }
}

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
    // Keep the seat used for player-specific messages, including in spectator recordings.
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
            rot = replay_lerp_angle(rot, target, 0.15); // PMC:169, rotation_speed 0.15
            let bearing = xivsim_sim_core::geom::fposmod(-rot.to_degrees(), 360.0);
            out.push((f, PlayerCommand { slot, kind: CommandKind::Face { bearing } }));
        }
    }
    out.sort_by_key(|(f, _)| *f);
    Ok(out)
}

/// GDScript `lerp_angle` (math_funcs.h): `d = fmod(to - from, TAU); from + (fmod(2d, TAU) - d) * weight`.
fn replay_lerp_angle(from: f64, to: f64, weight: f64) -> f64 {
    let tau = std::f64::consts::TAU;
    let d = (to - from) % tau;
    from + ((2.0 * d) % tau - d) * weight
}

/// Runs our sim with the oracle's configuration and diffs the two journals.
pub fn replay(pack: &Pack, oracle_path: &Path, opt: &DiffOptions, strat: Option<&str>, lang: &str) -> Result<OracleResult, String> {
    let mut reader = diff::Reader::open(oracle_path)?;
    let or = spec_from_header(pack, &reader.header, strat)?;
    let mut spec = or.spec;
    spec.lang = lang.to_string();
    if spec.still_seat.is_some() {
        spec.inputs = input_commands(oracle_path)?;
    }
    let (outcome, report, compatibility_notes) = compare_recording(pack, &spec, &mut reader, opt)?;
    if std::env::var("XIVSIM_DEBUG").is_ok() {
        for l in &outcome.script_log {
            println!("[SCRIPT] {l}");
        }
    }
    let mut notes = or.notes;
    notes.extend(compatibility_notes);
    let unforced_hidden = if or.schema < 2 { outcome.hidden_drawn.iter().map(|(k, _)| k.clone()).collect() } else { Vec::new() };
    Ok(OracleResult { outcome, report, notes, unforced_hidden })
}

/// Compares a replay with a recording using the caller's run specification.
pub(crate) fn compare_recording(
    pack: &Pack,
    spec: &RunSpec,
    reader: &mut diff::Reader,
    opt: &DiffOptions,
) -> Result<(RunOutcome, Report, Vec<String>), String> {
    let mut yells = GodotYells::default();
    let legacy_yells = (pack.id() == "tea" && archived_physics(&reader.header)).then_some(&mut yells);
    let outcome = run_for_recording(pack, spec, &reader.header, legacy_yells)?;
    let mut ours = diff::Reader::from_text(&outcome.journal, "ours")?;
    let report = diff::diff_with_godot_yells(&mut ours, reader, opt, &yells)?;
    Ok((outcome, report, yells.notes().collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use xivsim_sim_core::{EntityRef, Slot};

    fn yell_event(key: &str) -> SimEvent {
        SimEvent::NpcYell { src: EntityRef::Player(Slot::T1), text: Text::key(key), ago: 0.0 }
    }

    fn comparison(actual: &Value, oracle: &Value, yells: Option<&GodotYells>) -> Report {
        let reader = |event: &Value| {
            let header = json!({"type": "header", "schema": 2});
            let journal = if event.is_null() { format!("{header}\n") } else { format!("{header}\n{event}\n") };
            diff::Reader::from_text(&journal, "test").unwrap()
        };
        let (mut actual, mut oracle) = (reader(actual), reader(oracle));
        let opt = DiffOptions::default();
        match yells {
            Some(yells) => diff::diff_with_godot_yells(&mut actual, &mut oracle, &opt, yells),
            None => diff::diff(&mut actual, &mut oracle, &opt),
        }
        .unwrap()
    }

    fn recorded_yell(french: &str) -> Value {
        json!({
            "type": "event", "ev": "npc_yell", "f": 42, "t": 0.7, "pt": 10.7,
            "src": "2C53#0", "text_en": "English text", "text_fr": french, "ago": 0.0
        })
    }

    #[test]
    fn godot_replay_matches_both_exact_french_pairs() {
        for yell in &LEGACY_FRENCH_YELLS {
            let mut yells = GodotYells::default();
            yells.record(2, &yell_event(yell.key));
            let actual = recorded_yell(yell.current);
            let oracle = recorded_yell(yell.legacy);
            assert!(comparison(&actual, &oracle, Some(&yells)).is_identical());
            assert!(!comparison(&actual, &oracle, None).is_identical());
        }
    }

    #[test]
    fn godot_yell_compatibility_requires_the_key_and_both_exact_texts() {
        let [first, second] = &LEGACY_FRENCH_YELLS;
        let actual = recorded_yell(first.current);
        let oracle = recorded_yell(first.legacy);
        let mut yells = GodotYells::default();
        yells.record(2, &yell_event("unexpected-yell-key"));
        assert!(!comparison(&actual, &oracle, Some(&yells)).is_identical());
        yells.record(2, &yell_event(second.key));
        assert!(!comparison(&actual, &oracle, Some(&yells)).is_identical());
        yells.record(2, &yell_event(first.key));
        assert!(!comparison(&actual, &recorded_yell(second.legacy), Some(&yells)).is_identical());
        assert!(!comparison(&recorded_yell("New French"), &oracle, Some(&yells)).is_identical());
        assert!(!comparison(&actual, &recorded_yell("Unexpected historical French"), Some(&yells)).is_identical());
    }

    #[test]
    fn godot_yell_compatibility_keeps_other_differences_visible() {
        let yell = &LEGACY_FRENCH_YELLS[1];
        let mut yells = GodotYells::default();
        yells.record(2, &yell_event(yell.key));
        let actual = recorded_yell(yell.current);
        let oracle = recorded_yell(yell.legacy);
        for (field, changed) in [
            ("t", json!(1.7)),
            ("pt", json!(11.7)),
            ("ago", json!(0.5)),
            ("src", json!("2C53#1")),
            ("text_en", json!("Different English text")),
        ] {
            let mut changed_oracle = oracle.clone();
            changed_oracle[field] = changed;
            let report = comparison(&actual, &changed_oracle, Some(&yells));
            assert!(!report.is_identical(), "{field}");
            assert!(report.divergences.iter().any(|d| d.diffs.iter().any(|diff| diff.field == field)), "{field}");
        }
        let mut shifted = oracle.clone();
        shifted["f"] = json!(60);
        assert!(!comparison(&actual, &shifted, Some(&yells)).is_identical());
        assert!(!comparison(&actual, &Value::Null, Some(&yells)).is_identical());
    }
}
