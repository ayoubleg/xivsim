//! Static checks of 03 §5 owned by `pack`: P003, L001-L003, H001 (at mount), A001-A003, plus the mount warnings.
//! Script checks (S*, T010/T011/T015/T030, G003, L001 for `t("…")` literals) live in `sim-script`.

use std::collections::BTreeSet;

use xivsim_sim_core::types::keys;

use crate::diag::Diagnostic;
use crate::i18n::{message_ids, parse_ftl};
use crate::{ItemLabel, Pack, ENGINE_API_VERSION};

/// Extensions of game paths in `game/index.toml` (03 §3.13).
pub const GAME_EXTENSIONS: &[&str] =
    &[".avfx", ".atex", ".tex", ".mdl", ".mtrl", ".pap", ".sklb", ".tmb", ".sgb", ".lgb", ".obsb", ".amb", ".shpk", ".eid"];

/// Keys the engine itself emits (sim-core `types::keys`): they must exist in `en` (06 §3.1).
pub const ENGINE_KEYS: &[&str] = &[
    keys::FAIL_DEATH,
    keys::FAIL_HIT_WITH_VULN,
    keys::FAIL_HIT_BY_N,
    keys::FAIL_DEATHWALL,
    keys::NODE_NAME_BOT,
    keys::NODE_NAME_HUMAN,
    keys::END_CLEAN,
    keys::END_OVER,
    keys::FAIL_HIT_FOREIGN,
    keys::FAIL_STACK_TOO_SMALL,
    keys::GAME_NAME,
    keys::NPC_HELPER,
];

/// Message ids of `en` after layering.
pub fn en_keys(pack: &Pack) -> BTreeSet<String> {
    lang_keys(pack, "en")
}

pub fn lang_keys(pack: &Pack, lang: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if let Some(files) = pack.locales.ftl.ftl.get(lang) {
        for (o, t) in files {
            if let Ok(r) = parse_ftl(o, t) {
                out.extend(message_ids(&r));
            }
        }
    }
    out
}

/// Every i18n key referenced by the TOML files, with the file citing it (L001).
pub fn referenced_keys(pack: &Pack) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mf = format!("{}:pack.toml", pack.id());
    if let Some(n) = &pack.manifest.pack.name {
        out.push((n.clone(), mf.clone()));
    }
    for p in &pack.manifest.phase {
        out.push((p.label.clone(), mf.clone()));
    }
    for p in &pack.phases {
        for s in &p.starts {
            out.push((s.label.clone(), p.timeline_file.clone()));
        }
        for m in &p.mechanics {
            out.push((m.label.clone(), p.timeline_file.clone()));
        }
    }
    let cf = pack.file("choices.toml").map(|f| f.origin()).unwrap_or_default();
    for c in &pack.choices {
        out.push((c.label.clone(), cf.clone()));
        let info = pack.choice_info.get(&c.key);
        let generated = info.is_some_and(|i| !i.items.is_empty());
        if !generated {
            for o in &c.options {
                out.push((o.clone(), cf.clone()));
            }
        }
        if let Some(n) = info.and_then(|i| i.numbers.as_ref()) {
            out.push((n.label.clone(), cf.clone()));
        }
        if let Some(i) = info {
            match &i.item_label {
                Some(ItemLabel::Message { key }) => out.push((key.clone(), cf.clone())),
                Some(ItemLabel::Join { item, .. }) => {
                    for it in i.items.iter().flatten() {
                        match item.as_str() {
                            "role" => out.push((format!("role-{it}"), cf.clone())),
                            "role-short" => out.push((format!("role-short-{it}"), cf.clone())),
                            _ => {}
                        }
                    }
                }
                None => {}
            }
        }
    }
    let idf = pack.file("ids.toml").map(|f| f.origin()).unwrap_or_default();
    for n in pack.ids.npcs.values() {
        if let Some(k) = &n.name {
            out.push((k.clone(), idf.clone()));
        }
    }
    for s in pack.strats.values() {
        out.push((s.label.clone(), s.file.clone()));
        for sp in s.per_phase.values() {
            for g in &sp.guide {
                out.push((g.title.clone(), s.file.clone()));
                out.extend(g.text.iter().map(|t| (t.clone(), s.file.clone())));
                out.extend(g.roles.values().map(|t| (t.clone(), s.file.clone())));
            }
        }
    }
    out
}

/// G006 / G007: for every strat with a base, what it inherits and what it overrides, per phase. The inherited keys of
/// an expected kind (`[strat].expects`, positions and steps by default) that are not `shared` are warnings: they are
/// what a person still has to describe for that strat. Function keys are reported by `sim-script`.
pub fn strat_inheritance(pack: &Pack) -> Vec<Diagnostic> {
    use crate::strat::{KeyKind, Origin};
    let mut d = Vec::new();
    for s in pack.strats.values().filter(|s| s.base.is_some()) {
        let phases: BTreeSet<&String> = s.origins.iter().map(|o| &o.phase).collect();
        for ph in phases {
            let of_phase: Vec<_> = s.origins.iter().filter(|o| &o.phase == ph).collect();
            // G006: expected keys still inherited
            let mut todo: std::collections::BTreeMap<KeyKind, Vec<&str>> = Default::default();
            for o in s.inherited_expected().filter(|o| &o.phase == ph) {
                todo.entry(o.kind).or_default().push(&o.name);
            }
            if !todo.is_empty() {
                let list = todo
                    .iter()
                    .map(|(k, v)| format!("{} {}", k.plural(), v.join(", ")))
                    .collect::<Vec<_>>()
                    .join("; ");
                let n: usize = todo.values().map(Vec::len).sum();
                d.push(Diagnostic::warn("G006", &s.file, format!(
                    "strat {} inherits {n} expected key(s) of phase {ph} from {}: {list}", s.key, s.base.as_deref().unwrap_or(""))));
            }
            // G007: summary of the phase, by kind
            let mut parts = Vec::new();
            for kind in [KeyKind::Frame, KeyKind::Point, KeyKind::Table, KeyKind::List, KeyKind::Param, KeyKind::Value,
                KeyKind::Step, KeyKind::Guide, KeyKind::Timeline] {
                let of_kind: Vec<_> = of_phase.iter().filter(|o| o.kind == kind).collect();
                if of_kind.is_empty() {
                    continue;
                }
                let pick = |f: &dyn Fn(&Origin) -> bool| -> Vec<&str> {
                    of_kind.iter().filter(|o| f(&o.origin)).map(|o| o.name.as_str()).collect()
                };
                let over = pick(&|o| matches!(o, Origin::Overrides(_)));
                let own = pick(&|o| matches!(o, Origin::Own));
                let inh = of_kind.iter().filter(|o| matches!(o.origin, Origin::Inherited(_))).count();
                let mut seg = format!("{}: {inh} inherited", kind.plural());
                if !over.is_empty() {
                    seg.push_str(&format!(", overridden [{}]", over.join(", ")));
                }
                if !own.is_empty() {
                    seg.push_str(&format!(", new [{}]", own.join(", ")));
                }
                parts.push(seg);
            }
            d.push(Diagnostic::info("G007", &s.file, format!("strat {} (base {}) phase {ph}: {}", s.key,
                s.base.as_deref().unwrap_or(""), parts.join("; "))));
        }
    }
    d
}

pub fn check_static(pack: &Pack) -> Vec<Diagnostic> {
    check_static_with_game(pack, None)
}

/// Check indexed game assets against an optional installation after looking in the pack layers.
pub fn check_static_with_game(pack: &Pack, mut game_has_file: Option<&mut dyn FnMut(&str) -> bool>) -> Vec<Diagnostic> {
    let mut d = pack.mount_warnings.clone();
    let mf = format!("{}:pack.toml", pack.id());
    let mtext = pack.file("pack.toml").map(|f| f.text().to_string()).unwrap_or_default();

    // P003
    match (semver::VersionReq::parse(&pack.manifest.pack.engine), semver::Version::parse(ENGINE_API_VERSION)) {
        (Ok(req), Ok(v)) if req.matches(&v) => {}
        (Ok(_), Ok(_)) => d.push(Diagnostic::error("P003", &mf, format!(
            "engine {:?} does not accept the script API {ENGINE_API_VERSION}", pack.manifest.pack.engine)).near(&mtext, "engine")),
        (Err(e), _) => d.push(Diagnostic::error("P003", &mf, format!("engine {:?}: {e}", pack.manifest.pack.engine)).near(&mtext, "engine")),
        (_, Err(e)) => d.push(Diagnostic::error("P003", &mf, format!("engine API version: {e}"))),
    }
    if semver::Version::parse(&pack.manifest.pack.version).is_err() {
        d.push(Diagnostic::error("P011", &mf, format!("version {:?} is not semver", pack.manifest.pack.version)).near(&mtext, "version"));
    }

    // L002: Fluent validity and key prefixes of the fight layer (a fight message may override a message of the base
    // layer with the same id, 03 §2.2 / 06 §3: those keep the base name)
    let en = en_keys(pack);
    for (lang, files) in &pack.locales.ftl.ftl {
        let base_ids: BTreeSet<String> = files
            .iter()
            .filter(|(o, _)| pack.base_id.as_deref().is_some_and(|b| o.starts_with(&format!("{b}:"))))
            .filter_map(|(o, t)| parse_ftl(o, t).ok())
            .flat_map(|r| message_ids(&r))
            .collect();
        for (origin, text) in files {
            match parse_ftl(origin, text) {
                Err(e) => d.extend(e),
                Ok(r) => {
                    let layer = origin.split(':').next().unwrap_or("");
                    if layer != "common" && pack.base_id.as_deref() != Some(layer) {
                        let prefix = format!("{layer}-");
                        for id in message_ids(&r) {
                            if !id.starts_with(&prefix) && !base_ids.contains(&id) {
                                d.push(Diagnostic::error("L002", origin, format!(
                                    "key {id:?} of pack {layer:?} must start with {prefix:?}")).near(text, &id));
                            }
                        }
                    }
                }
            }
        }
        let _ = lang;
    }
    if !pack.locales.ftl.ftl.contains_key("en") {
        d.push(Diagnostic::error("L001", format!("{}:locales/en.ftl", pack.id()), "no locales/en.ftl in any layer"));
    }

    // L001: referenced keys and engine keys
    let mut reported = BTreeSet::new();
    for (k, file) in referenced_keys(pack) {
        if !en.contains(&k) && reported.insert(k.clone()) {
            let src = file.split_once(':').and_then(|(_, p)| pack.file(p)).map(|f| f.text().to_string()).unwrap_or_default();
            d.push(Diagnostic::error("L001", &file, format!("key {k:?} is missing from en.ftl")).near(&src, &k));
        }
    }
    for k in ENGINE_KEYS {
        if !en.contains(*k) {
            d.push(Diagnostic::error("L001", format!("{}:locales/en.ftl", pack.base_id.as_deref().unwrap_or(pack.id())),
                format!("engine key {k:?} is missing from en.ftl")));
        }
    }
    for s in xivsim_sim_core::Slot::ALL {
        for k in [format!("role-{}", s.key()), format!("role-short-{}", s.key())] {
            if !en.contains(&k) && reported.insert(k.clone()) {
                d.push(Diagnostic::error("L001", format!("{}:locales/en.ftl", pack.base_id.as_deref().unwrap_or(pack.id())),
                    format!("key {k:?} is missing from en.ftl")));
            }
        }
    }

    // L003: per language
    for lang in pack.locales.ftl.ftl.keys().filter(|l| l.as_str() != "en") {
        let have = crate::check::lang_keys(pack, lang);
        let missing: Vec<&String> = en.iter().filter(|k| !have.contains(*k)).collect();
        if !missing.is_empty() {
            d.push(Diagnostic::warn("L003", format!("locales/{lang}.ftl"), format!(
                "{} key(s) of en missing in {lang}: {}", missing.len(),
                missing.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "))));
        }
    }

    // H001 colour keys used by ids.toml npc definitions must exist in theme [npc]
    for (k, n) in &pack.ids.npcs {
        if let Some(c) = &n.color {
            if !pack.theme.npc.contains_key(c) {
                d.push(Diagnostic::error("H001", pack.file("ids.toml").map(|f| f.origin()).unwrap_or_default(),
                    format!("[npc.{k}] color {c:?} is not a theme.toml [npc] key")));
            }
        }
    }

    // G006 / G007
    d.extend(strat_inheritance(pack));

    // A001 / A002
    if pack.has_game_files() || game_has_file.is_some() {
        if let Some(idx) = pack.file("game/index.toml") {
            if let Ok(t) = idx.text().parse::<toml::Table>() {
                let mut paths = Vec::new();
                collect_game_paths(&toml::Value::Table(t), &mut paths);
                for p in paths {
                    if pack.resolve_game_path(&p).is_none()
                        && !(crate::source::installation_serves(&p) && game_has_file.as_mut().is_some_and(|has_file| has_file(&p)))
                    {
                        d.push(Diagnostic::error("A001", idx.origin(), format!("game file {p:?} is missing")).near(idx.text(), &p));
                    }
                }
            }
        }
    } else {
        d.push(Diagnostic::info("A002", format!("{}:game/", pack.id()), "game/ absent: logic checked without game files"));
    }

    // A003
    if pack.has_players() {
        for (role, r) in &pack.party_roles {
            if let Some(p) = &r.player {
                let prefix = format!("players/{p}/");
                // the export folder, or the look file the assembled player is made from (the exports may be removed from a pack)
                let look = format!("players/{p}.json");
                let found = pack.layer_paths.iter().any(|(_, all)| all.iter().any(|x| x.starts_with(&prefix) || x.as_str() == look));
                if !found {
                    d.push(Diagnostic::error("A003", pack.file("party.toml").map(|f| f.origin()).unwrap_or_default(),
                        format!("[role.{role}] player folder {p:?} is missing under players/")));
                }
            }
        }
    }
    pack.relax(&mut d);
    d
}

fn collect_game_paths(v: &toml::Value, out: &mut Vec<String>) {
    match v {
        toml::Value::String(s) => {
            if GAME_EXTENSIONS.iter().any(|e| s.to_ascii_lowercase().ends_with(e)) {
                out.push(s.clone());
            }
        }
        toml::Value::Array(a) => a.iter().for_each(|e| collect_game_paths(e, out)),
        toml::Value::Table(t) => t.values().for_each(|e| collect_game_paths(e, out)),
        _ => {}
    }
}
