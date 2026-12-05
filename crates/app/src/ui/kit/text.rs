//! Text of the interface: the bundled faces (`game::fonts`, Signal typography: Chakra Petch titles in spaced
//! capitals, Barlow text, JetBrains Mono figures) and the engine strings (`crates/app/locales/<lang>.ftl`, keys `ui-*`).
//!
//! Every displayed string goes through [`Tr`]; static labels carry an [`I18n`] component and are re-rendered when the
//! language changes, so the language switch applies live.

use bevy::prelude::*;
use bevy::text::{FontStyle, LetterSpacing};
use xivsim_pack::i18n::{LocaleSet, Localizer};
use xivsim_sim_core::{Text as Msg, TextArg};

use crate::game::fonts::font_weighted;

/// English base and French, German, Japanese interface texts (06-i18n.md), compiled in (the web build has no folder).
pub const UI_FTL_EN: &str = include_str!("../../../locales/en.ftl");
pub const UI_FTL_FR: &str = include_str!("../../../locales/fr.ftl");
pub const UI_FTL_DE: &str = include_str!("../../../locales/de.ftl");
pub const UI_FTL_JA: &str = include_str!("../../../locales/ja.ftl");

/// Languages of the language switch, in its order.
pub const LANGS: [&str; 4] = ["en", "fr", "de", "ja"];

/// The interface's localizer (engine texts only; pack texts and game names come from the pack's localizer).
#[derive(Resource)]
pub struct Tr {
    pub loc: Localizer,
    pub lang: String,
}

impl Tr {
    pub fn new(lang: &str) -> Tr {
        let mut set = LocaleSet::default();
        set.add("en", "app:locales/en.ftl", UI_FTL_EN);
        set.add("fr", "app:locales/fr.ftl", UI_FTL_FR);
        set.add("de", "app:locales/de.ftl", UI_FTL_DE);
        set.add("ja", "app:locales/ja.ftl", UI_FTL_JA);
        let loc = Localizer::from_parts(&set, Default::default()).expect("crates/app/locales/*.ftl parse (unit test)");
        let lang = if LANGS.contains(&lang) { lang.to_string() } else { "en".to_string() };
        Tr { loc, lang }
    }

    pub fn t(&self, key: &str) -> String {
        self.loc.render(&self.lang, &Msg::key(key))
    }

    pub fn ta(&self, key: &str, args: Vec<(&str, TextArg)>) -> String {
        self.loc.render(&self.lang, &Msg::with(key, args))
    }
}

/// A label whose text is the key's message in the current language (optionally upper-cased: titles, buttons).
#[derive(Component, Clone)]
pub struct I18n {
    pub key: String,
    pub upper: bool,
}

/// Re-renders the [`I18n`] labels: new ones, and all of them when the language changes.
pub fn refresh_i18n(tr: Res<Tr>, theme: Res<super::theme::Theme>, mut q: Query<(Ref<I18n>, &mut Text)>) {
    let _cost = super::Cost::start();
    let all = tr.is_changed() || theme.is_changed();
    let caps = theme.typo.caps;
    for (k, mut text) in &mut q {
        if all || k.is_added() || k.is_changed() {
            let mut s = tr.t(&k.key);
            if k.upper && caps {
                s = s.to_uppercase();
            }
            if text.0 != s {
                text.0 = s;
            }
        }
    }
}

/// Text styles of the kit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// screen title (Chakra Petch bold, spaced capitals)
    H1,
    /// panel / card title
    H2,
    /// HUD widget label (small spaced capitals, cyan)
    Label,
    /// button text
    Button,
    /// running text
    Body,
    /// secondary text
    Small,
    /// figures (JetBrains Mono)
    Num,
    /// large figure (clock)
    NumBig,
    /// condensed small text (timeline labels)
    Tiny,
}

impl Style {
    /// Strike typography: heavy italic condensed titles and buttons (Barlow Condensed Bold, slanted by the text
    /// engine: no italic file is bundled), Barlow text, JetBrains Mono figures; HUD labels in condensed small capitals
    /// like the game's window titles.
    pub fn font(self) -> TextFont {
        let sp = super::theme::active().typo.of(self);
        let f = font_weighted(sp.face, sp.size, sp.weight);
        if sp.italic {
            TextFont { style: FontStyle::Italic, ..f }
        } else {
            TextFont { style: FontStyle::Normal, ..f }
        }
    }

    pub fn spacing(self) -> f32 {
        super::theme::active().typo.of(self).spacing
    }
}

/// The style a text node was made with (the theme switch re-applies it, [`super::skin`]).
#[derive(Component, Clone, Copy)]
pub struct StyleTag(pub Style);

/// Dark edge under every text of the interface (readable over the 3D scene, the game's outlined text).
pub fn edge() -> TextShadow {
    let a = super::theme::active();
    TextShadow { offset: a.typo.shadow, color: a.edge }
}

/// A text node of a style and colour.
pub fn text(s: impl Into<String>, style: Style, color: Color) -> impl Bundle {
    (Text::new(s), style.font(), StyleTag(style), TextColor(color), LetterSpacing::Px(style.spacing()), TextLayout::no_wrap(), edge())
}

/// A wrapping text node.
pub fn para(s: impl Into<String>, style: Style, color: Color) -> impl Bundle {
    (Text::new(s), style.font(), StyleTag(style), TextColor(color), LetterSpacing::Px(style.spacing()), edge())
}

/// A localized label (re-rendered on language change).
pub fn label(key: &str, upper: bool, style: Style, color: Color) -> impl Bundle {
    (text("", style, color), I18n { key: key.to_string(), upper })
}
