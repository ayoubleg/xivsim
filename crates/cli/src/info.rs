//! Read-only views of a mounted pack: `choices`, `list`, `check --show-sources`, `check --show-timeline`,
//! `pack manifest`.

use std::io::Write;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use xivsim_pack::i18n::Localizer;
use xivsim_pack::Pack;
use xivsim_sim_core::Text;

fn en(loc: &Localizer, key: &str) -> String {
    loc.render("en", &Text::key(key))
}

/// `choices --json`: the format of Godot `--list-choices` (GLO:75-97), English labels, hidden rolls left out.
pub fn choices_json(pack: &Pack, loc: &Localizer) -> Value {
    let by_key = |key: &str| -> Option<Value> {
        let d = pack.choices.iter().find(|c| c.key == key)?;
        Some(json!({
            "key": d.key,
            "label": en(loc, &d.label),
            "options": (0..d.options.len()).map(|i| loc.option_label(pack, "en", &d.key, i).unwrap_or_default()).collect::<Vec<_>>(),
            "default": match d.default { xivsim_sim_core::ChoiceSetting::Random => Value::String("random".into()), xivsim_sim_core::ChoiceSetting::Fixed(i) => json!(i) },
        }))
    };
    let phases: Vec<Value> = pack
        .phases
        .iter()
        .map(|p| {
            let mut seen: Vec<String> = Vec::new();
            let mechs: Vec<Value> = p
                .mechanics
                .iter()
                .map(|m| {
                    let cs: Vec<Value> = m.choices.iter().filter_map(|k| by_key(k)).collect();
                    for k in &m.choices {
                        if !seen.contains(k) {
                            seen.push(k.clone());
                        }
                    }
                    json!({"key": m.key, "name": en(loc, &m.label), "choices": cs})
                })
                .collect();
            let all: Vec<Value> = seen.iter().filter_map(|k| by_key(k)).collect();
            json!({"phase": p.index + 1, "id": p.id, "mechanics": mechs, "choices": all})
        })
        .collect();
    json!({"phases": phases})
}

/// Human listing: phases, start points, mechanics and their choices (the `list` command).
pub fn list_text(pack: &Pack, loc: &Localizer, out: &mut dyn Write) -> std::io::Result<()> {
    writeln!(out, "pack {} {} (logic hash {})", pack.id(), pack.manifest.pack.version, &pack.logic_hash_hex()[..16])?;
    if let Some(b) = &pack.base_id {
        writeln!(out, "base layer: {b}")?;
    }
    writeln!(out, "strats: {}", pack.strats.keys().cloned().collect::<Vec<_>>().join(", "))?;
    for p in &pack.phases {
        writeln!(out, "\nphase {} (game phase {}): {}", p.id, p.index + 1, en(loc, &p.label))?;
        writeln!(out, "  start points:")?;
        for (i, s) in p.starts.iter().enumerate() {
            writeln!(out, "    {i:>2}  {:<24} t={:<8} {:<7} {}", s.key, s.t, format!("{:?}", s.reach).to_lowercase(), en(loc, &s.label))?;
        }
        writeln!(out, "  mechanics:")?;
        for (i, m) in p.mechanics.iter().enumerate() {
            let end = m.end.map_or("phase end".to_string(), |e| format!("t={e}"));
            writeln!(out, "    {:>2}  {:<24} start={:<16} {end:<12} {}", i + 1, m.key, p.starts.get(m.start).map_or("?", |s| s.key.as_str()), en(loc, &m.label))?;
            for k in &m.choices {
                if let Some(d) = pack.choices.iter().find(|c| &c.key == k) {
                    let def = match d.default {
                        xivsim_sim_core::ChoiceSetting::Random => "random".to_string(),
                        xivsim_sim_core::ChoiceSetting::Fixed(i) => format!("fixed {i}"),
                    };
                    writeln!(out, "        choice {:<22} {} options, default {def}  ({})", d.key, d.options.len(), en(loc, &d.label))?;
                }
            }
        }
        writeln!(out, "  timeline entries: {}  scripts: {}", p.entries.len(), p.scripts.len())?;
    }
    Ok(())
}

/// `check --show-sources`: every logic file and the layer it resolves from.
pub fn sources_text(pack: &Pack, out: &mut dyn Write) -> std::io::Result<()> {
    for (path, layer) in pack.sources() {
        writeln!(out, "{layer}: {path}")?;
    }
    Ok(())
}

fn fmt_value(v: &xivsim_sim_core::Value) -> String {
    use xivsim_sim_core::Value as V;
    match v {
        V::Unit => "()".into(),
        V::Bool(b) => b.to_string(),
        V::Int(i) => i.to_string(),
        V::Float(f) => f.to_string(),
        V::Str(s) => format!("{s:?}"),
        V::Vec2(p) => format!("({}, {})", p.x, p.z),
        V::Array(a) => format!("[{}]", a.iter().map(fmt_value).collect::<Vec<_>>().join(", ")),
        V::Map(m) => format!("#{{{}}}", m.iter().map(|(k, v)| format!("{k}: {}", fmt_value(v))).collect::<Vec<_>>().join(", ")),
    }
}

/// `check --show-timeline <phase>`: the expanded and sorted timeline of the phase with `strat`.
pub fn timeline_text(pack: &Pack, phase: &str, strat: &str, out: &mut dyn Write) -> Result<(), String> {
    let pid = crate::run::resolve_phase(pack, phase)?;
    let defs = pack.run_defs(strat).map_err(|d| crate::run::fmt_diags(&d))?;
    let (_, p) = defs.phase(&pid).ok_or("phase missing from the run data")?;
    let w = |r: std::io::Result<()>| r.map_err(|e| e.to_string());
    w(writeln!(out, "# timeline of {pid} (strat {strat}): {} entries; columns: t, fire tick, source, call, args", p.entries.len()))?;
    for e in &p.entries {
        let args: Vec<String> = e.args.iter().map(fmt_value).collect();
        w(writeln!(out, "{:>9.3}  {:>6}  {:<6} {}({})", e.t, e.fire_tick, format!("{:?}", e.source).to_lowercase(), e.call, args.join(", ")))?;
    }
    Ok(())
}

/// `pack manifest`: the logic files of the fight layer with their SHA-256 (03 §4).
pub fn manifest_json(pack: &Pack) -> Result<Value, String> {
    let layer = pack.layer_files.iter().find(|(id, _)| id == pack.id()).ok_or("the pack has no layer of its own")?;
    let mut files = Vec::new();
    for (path, bytes) in &layer.1 {
        if !xivsim_pack::is_logic_path(path) {
            continue;
        }
        let mut h = Sha256::new();
        h.update(bytes);
        let sha: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
        files.push(json!({"path": path.as_str(), "sha256": sha, "size": bytes.len()}));
    }
    Ok(json!({
        "format": 1,
        "pack": pack.id(),
        "version": pack.manifest.pack.version,
        "base": pack.base_id,
        "logic_hash": pack.logic_hash_hex(),
        "files": files,
    }))
}
