//! Text rendering (06): Fluent bundles per language (engine UI + common + fight, merged by message id), game names by
//! id, fallback chain "language -> en -> key" (never panics).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource, FluentValue};
use fluent_syntax::ast::Entry;
use unic_langid::LanguageIdentifier;
use xivsim_sim_core::journal::TextRenderer;
use xivsim_sim_core::{GameRef, GameSheet, Text, TextArg};

use crate::diag::Diagnostic;

/// `.ftl` sources per language, in layering order (later files override earlier ones message by message).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocaleSet {
    /// lang -> [(origin "<layer>:<path>", ftl text)]
    pub ftl: BTreeMap<String, Vec<(String, String)>>,
}

impl LocaleSet {
    pub fn add(&mut self, lang: &str, origin: impl Into<String>, text: impl Into<String>) {
        self.ftl.entry(lang.to_string()).or_default().push((origin.into(), text.into()));
    }
}

/// Raw locale files of a mounted pack (03 §3.10): `.ftl` of both layers in order, merged `game.<lang>.toml`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocaleFiles {
    pub ftl: LocaleSet,
    /// lang -> sheet -> id -> name (after layering)
    pub game: BTreeMap<String, BTreeMap<GameSheet, BTreeMap<u32, String>>>,
}

/// Sheet name used in `game.<lang>.toml` (06 §6.1).
pub fn sheet_name(s: GameSheet) -> &'static str {
    match s {
        GameSheet::Action => "Action",
        GameSheet::Status => "Status",
        GameSheet::BNpcName => "BNpcName",
        GameSheet::PlaceName => "PlaceName",
        GameSheet::ContentFinderCondition => "ContentFinderCondition",
        GameSheet::ClassJob => "ClassJob",
        GameSheet::TerritoryType => "TerritoryType",
    }
}

pub fn sheet_from_name(s: &str) -> Option<GameSheet> {
    use GameSheet::*;
    [Action, Status, BNpcName, PlaceName, ContentFinderCondition, ClassJob, TerritoryType]
        .into_iter()
        .find(|g| sheet_name(*g) == s)
}

/// Parses one game names file (06 §6.1). `[meta]` is ignored; unknown sheets and non-string values are errors.
pub fn parse_game_names(t: &toml::Table) -> Result<BTreeMap<GameSheet, BTreeMap<u32, String>>, String> {
    let mut out = BTreeMap::new();
    for (sheet, v) in t {
        if sheet == "meta" {
            continue;
        }
        let g = sheet_from_name(sheet).ok_or_else(|| format!("unknown sheet [{sheet}]"))?;
        let tab = v.as_table().ok_or_else(|| format!("[{sheet}] must be a table"))?;
        let mut names = BTreeMap::new();
        for (id, name) in tab {
            let id: u32 = id.parse().map_err(|_| format!("[{sheet}] key {id:?} is not a decimal id"))?;
            let name = name.as_str().ok_or_else(|| format!("[{sheet}] {id}: expected a string"))?;
            names.insert(id, name.to_string());
        }
        out.insert(g, names);
    }
    Ok(out)
}

/// Fluent message ids of one resource (06 §3).
pub fn message_ids(res: &FluentResource) -> Vec<String> {
    res.entries()
        .filter_map(|e| match e {
            Entry::Message(m) => Some(m.id.name.to_string()),
            _ => None,
        })
        .collect()
}

/// Parses an `.ftl` text; errors are L002 diagnostics with line numbers.
pub fn parse_ftl(origin: &str, text: &str) -> Result<FluentResource, Vec<Diagnostic>> {
    match FluentResource::try_new(text.to_string()) {
        Ok(r) => Ok(r),
        Err((_, errs)) => Err(errs
            .into_iter()
            .map(|e| {
                let (l, c) = crate::diag::line_col(text, e.pos.start);
                Diagnostic::error("L002", origin, format!("invalid Fluent: {:?}", e.kind)).at(l, c)
            })
            .collect()),
    }
}

pub struct Localizer {
    bundles: BTreeMap<String, FluentBundle<FluentResource>>,
    ids: BTreeMap<String, BTreeSet<String>>,
    game: BTreeMap<String, BTreeMap<GameSheet, BTreeMap<u32, String>>>,
    /// keys rendered without any message (06 §4: shown as is, warned)
    missing_seen: Mutex<BTreeSet<String>>,
    /// generated choice options (03 §3.4): choice key -> (item tuple of each option, item_label)
    generated: BTreeMap<String, (Vec<Vec<String>>, Option<crate::choices::ItemLabel>)>,
}

impl std::fmt::Debug for Localizer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Localizer").field("languages", &self.languages()).finish()
    }
}

const BASE: &str = "en";

impl Localizer {
    /// `ui_ftl`: crates/app/locales (None in cli). Languages without a file fall back to en.
    pub fn new(pack: &crate::Pack, ui_ftl: Option<&LocaleSet>) -> Result<Localizer, Vec<Diagnostic>> {
        let mut set = LocaleSet::default();
        if let Some(ui) = ui_ftl {
            for (lang, files) in &ui.ftl {
                for (o, t) in files {
                    set.add(lang, o.clone(), t.clone());
                }
            }
        }
        for (lang, files) in &pack.locales.ftl.ftl {
            for (o, t) in files {
                set.add(lang, o.clone(), t.clone());
            }
        }
        let mut loc = Localizer::from_parts(&set, pack.locales.game.clone())?;
        for (k, i) in &pack.choice_info {
            if !i.items.is_empty() {
                loc.generated.insert(k.clone(), (i.items.clone(), i.item_label.clone()));
            }
        }
        Ok(loc)
    }

    /// Builds a localizer from raw sources (tests, tools).
    pub fn from_parts(set: &LocaleSet, game: BTreeMap<String, BTreeMap<GameSheet, BTreeMap<u32, String>>>)
        -> Result<Localizer, Vec<Diagnostic>> {
        let mut diags = Vec::new();
        let mut bundles = BTreeMap::new();
        let mut ids = BTreeMap::new();
        for (lang, files) in &set.ftl {
            let lid: LanguageIdentifier = match lang.parse() {
                Ok(l) => l,
                Err(_) => {
                    diags.push(Diagnostic::error("L002", files.first().map(|f| f.0.clone()).unwrap_or_default(),
                        format!("invalid language tag {lang:?}")));
                    continue;
                }
            };
            let mut bundle = FluentBundle::new_concurrent(vec![lid]);
            // Unicode isolation marks would break byte equality with the Godot journal texts (06 §4).
            bundle.set_use_isolating(false);
            let mut lang_ids = BTreeSet::new();
            for (origin, text) in files {
                match parse_ftl(origin, text) {
                    Ok(res) => {
                        lang_ids.extend(message_ids(&res));
                        bundle.add_resource_overriding(res);
                    }
                    Err(d) => diags.extend(d),
                }
            }
            bundles.insert(lang.clone(), bundle);
            ids.insert(lang.clone(), lang_ids);
        }
        if !diags.is_empty() {
            return Err(diags);
        }
        Ok(Localizer { bundles, ids, game, missing_seen: Mutex::new(BTreeSet::new()), generated: BTreeMap::new() })
    }

    /// Adds one more `.ftl` source to a language after construction (messages override earlier ones of the same id).
    /// Same fallback chain as the rest: language -> en -> key.
    pub fn add_ftl(&mut self, lang: &str, origin: &str, text: &str) -> Result<(), Vec<Diagnostic>> {
        let res = parse_ftl(origin, text)?;
        if !self.bundles.contains_key(lang) {
            let lid: LanguageIdentifier = lang
                .parse()
                .map_err(|_| vec![Diagnostic::error("L002", origin.to_string(), format!("invalid language tag {lang:?}"))])?;
            let mut bundle = FluentBundle::new_concurrent(vec![lid]);
            bundle.set_use_isolating(false);
            self.bundles.insert(lang.to_string(), bundle);
        }
        self.ids.entry(lang.to_string()).or_default().extend(message_ids(&res));
        if let Some(b) = self.bundles.get_mut(lang) {
            b.add_resource_overriding(res);
        }
        Ok(())
    }

    /// Languages with at least one `.ftl` file, e.g. ["en", "fr"].
    pub fn languages(&self) -> Vec<String> {
        self.bundles.keys().cloned().collect()
    }

    pub fn has_key(&self, lang: &str, key: &str) -> bool {
        self.ids.get(lang).is_some_and(|s| s.contains(key))
    }

    /// Fallback chain of 06 §1: `lang` -> en -> the key itself. Never panics.
    pub fn render(&self, lang: &str, text: &Text) -> String {
        for l in [lang, BASE] {
            if let Some(s) = self.format_in(l, lang, text) {
                return s;
            }
        }
        if let Ok(mut m) = self.missing_seen.lock() {
            m.insert(text.key.clone());
        }
        text.key.clone()
    }

    /// Keys rendered at run time without any message (06 §4 warning).
    pub fn runtime_missing(&self) -> Vec<String> {
        self.missing_seen.lock().map(|m| m.iter().cloned().collect()).unwrap_or_default()
    }

    /// Formats `text` with the bundle of `bundle_lang`; arguments are rendered in `arg_lang`.
    fn format_in(&self, bundle_lang: &str, arg_lang: &str, text: &Text) -> Option<String> {
        let bundle = self.bundles.get(bundle_lang)?;
        let msg = bundle.get_message(&text.key)?;
        let pattern = msg.value()?;
        let mut args = FluentArgs::new();
        for (name, a) in &text.args {
            let v: FluentValue = match a {
                TextArg::Int(i) => FluentValue::from(*i),
                other => FluentValue::from(self.arg_string(arg_lang, other)),
            };
            args.set(name.clone(), v);
        }
        let mut errors = Vec::new();
        let s = bundle.format_pattern(pattern, Some(&args), &mut errors);
        Some(s.into_owned())
    }

    fn arg_string(&self, lang: &str, a: &TextArg) -> String {
        match a {
            TextArg::Int(i) => i.to_string(),
            TextArg::Num { value, decimals } => format_num(lang, *value, *decimals),
            TextArg::Raw(s) => s.clone(),
            TextArg::Role(s) => self.render(lang, &Text::key(format!("role-{}", s.key()))),
            TextArg::Game(g) => self.game_name(lang, *g),
            TextArg::Text(t) => self.render(lang, t),
        }
    }

    /// 06 §6.2: `game.<lang>` -> `game.en` -> "<Sheet>#<id>".
    /// The game name of `g` in `lang` or in the base language, None when no locale file has it.
    pub fn game_name_opt(&self, lang: &str, g: GameRef) -> Option<String> {
        [lang, BASE].into_iter().find_map(|l| self.game.get(l).and_then(|s| s.get(&g.sheet)).and_then(|m| m.get(&g.id)).cloned())
    }

    pub fn game_name(&self, lang: &str, g: GameRef) -> String {
        for l in [lang, BASE] {
            if let Some(n) = self.game.get(l).and_then(|s| s.get(&g.sheet)).and_then(|m| m.get(&g.id)) {
                return n.clone();
            }
        }
        format!("{}#{}", sheet_name(g.sheet), g.id)
    }

    /// Display label of option `index` of the choice `key` (03 §3.4): the message of a declared option; for a
    /// generated option, its items labelled by `item_label` (`join` of `role` / `role-short` / `raw` items, or one
    /// message receiving the items as `$a`, `$b`, ...: a role key is passed as its short label `role-short-*`, as the
    /// Godot labels do with ROLE_SHORT, P3:268-272, P3:291-293; other items raw); without `item_label`, the raw items
    /// joined with "+". None for an unknown choice or index.
    pub fn option_label(&self, pack: &crate::Pack, lang: &str, key: &str, index: usize) -> Option<String> {
        let decl = pack.choices.iter().find(|c| c.key == key)?;
        if let Some(s) = self.generated_label(lang, key, index) {
            return Some(s);
        }
        decl.options.get(index).map(|o| self.render(lang, &Text::key(o.clone())))
    }

    /// Label of option `index` of a generated choice (see [`Localizer::option_label`]); None for a declared choice.
    pub fn generated_label(&self, lang: &str, key: &str, index: usize) -> Option<String> {
        self.generated_label_in(lang, key, index, None)
    }

    /// [`Localizer::generated_label`] where the items are ranks 1..n into `axis` (the roles of the choice's `axis_from`):
    /// each rank is shown as the role it stands for. A rank out of the axis stays as it is.
    pub fn generated_label_in(&self, lang: &str, key: &str, index: usize, axis: Option<&[String]>) -> Option<String> {
        let (all, item_label) = self.generated.get(key)?;
        let items = all.get(index)?;
        let is_role = |s: &str| xivsim_sim_core::Slot::from_key(s).is_some();
        let ranked: Vec<String>;
        let (items, from_axis) = match axis {
            Some(roles) => {
                ranked = items.iter().map(|it| it.parse::<usize>().ok().and_then(|r| r.checked_sub(1)).and_then(|r| roles.get(r)).unwrap_or(it).clone()).collect();
                (&ranked, true)
            }
            None => (items, false),
        };
        Some(match item_label.as_ref() {
            Some(crate::choices::ItemLabel::Join { join, item }) => items
                .iter()
                .map(|it| match item.as_str() {
                    "role" => self.render(lang, &Text::key(format!("role-{it}"))),
                    "role-short" => self.render(lang, &Text::key(format!("role-short-{it}"))),
                    _ if from_axis && is_role(it) => self.render(lang, &Text::key(format!("role-short-{it}"))),
                    _ => it.clone(),
                })
                .collect::<Vec<_>>()
                .join(join),
            Some(crate::choices::ItemLabel::Message { key: msg }) => {
                let mut args = Vec::new();
                for (i, it) in items.iter().enumerate() {
                    let name = char::from(b'a' + (i as u8 % 26)).to_string();
                    let a = if is_role(it) {
                        TextArg::Text(Box::new(Text::key(format!("role-short-{it}"))))
                    } else {
                        TextArg::Raw(it.clone())
                    };
                    args.push((name, a));
                }
                self.render(lang, &Text { key: msg.clone(), args })
            }
            None => items.join("+"),
        })
    }

    /// L003: keys of `en` absent from `lang`.
    pub fn missing_keys(&self, lang: &str) -> Vec<String> {
        let Some(en) = self.ids.get(BASE) else { return Vec::new() };
        let other = self.ids.get(lang);
        en.iter().filter(|k| !other.is_some_and(|o| o.contains(*k))).cloned().collect()
    }
}

/// `%.Nf` (GDScript rounding: ties away from zero, `journal::format_fixed`) with the decimal separator of the
/// language (06 §4: comma for fr and de).
pub fn format_num(lang: &str, value: f64, decimals: u8) -> String {
    let s = xivsim_sim_core::journal::format_fixed(value, decimals);
    let primary = lang.split(['-', '_']).next().unwrap_or(lang);
    if matches!(primary, "fr" | "de") {
        s.replace('.', ",")
    } else {
        s
    }
}

impl TextRenderer for Localizer {
    fn render(&self, lang: &str, text: &Text) -> String {
        Localizer::render(self, lang, text)
    }

    fn choice_option(&self, lang: &str, choice: &str, index: usize, option: &str) -> String {
        self.generated_label(lang, choice, index).unwrap_or_else(|| Localizer::render(self, lang, &Text::key(option.to_string())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xivsim_sim_core::Slot;

    fn loc() -> Localizer {
        let mut set = LocaleSet::default();
        set.add("en", "common:locales/en.ftl", "role-t1 = Tank 1\nfail-death = DEATH: { $reason }\nx-hit = { $who } was hit by { $n } at { $v }.\nx-only-en = only\n");
        set.add("en", "tea:locales/en.ftl", "x-only-en = overridden\n");
        set.add("fr", "common:locales/fr.ftl", "role-t1 = Tank 1 fr\nx-hit = { $who } touché { $n } fois à { $v }.\n");
        let mut game = BTreeMap::new();
        let mut en = BTreeMap::new();
        en.insert(GameSheet::Action, [(18864u32, "Fluid Swing".to_string())].into_iter().collect());
        game.insert("en".to_string(), en);
        Localizer::from_parts(&set, game).unwrap()
    }

    #[test]
    fn render_fallbacks_and_args() {
        let l = loc();
        let t = Text::with("x-hit", vec![("who", TextArg::Role(Slot::T1)), ("n", TextArg::Int(2)),
            ("v", TextArg::Num { value: 1.25, decimals: 1 })]);
        // GDScript "%.1f" rounds the tie 1.25 away from zero (format_fixed; "%.0f" of 22.5 = "23", ORA p2/m4)
        assert_eq!(l.render("en", &t), "Tank 1 was hit by 2 at 1.3.");
        assert_eq!(l.render("fr", &t), "Tank 1 fr touché 2 fois à 1,3.");
        // fr lacks fail-death: en is used, the nested argument still in fr
        let d = Text::with("fail-death", vec![("reason", TextArg::Text(Box::new(t)))]);
        assert_eq!(l.render("fr", &d), "DEATH: Tank 1 fr touché 2 fois à 1,3.");
        assert_eq!(l.render("en", &Text::key("x-only-en")), "overridden");
        assert_eq!(l.render("ja", &Text::key("nope")), "nope");
        assert_eq!(l.runtime_missing(), vec!["nope".to_string()]);
        assert_eq!(l.game_name("fr", GameRef { sheet: GameSheet::Action, id: 18864 }), "Fluid Swing");
        assert_eq!(l.game_name("fr", GameRef { sheet: GameSheet::Status, id: 7 }), "Status#7");
        assert_eq!(l.missing_keys("fr"), vec!["fail-death".to_string(), "x-only-en".to_string()]);
    }
}
