//! Interface fonts, "Signal" direction: Chakra Petch (display), Barlow / Barlow Condensed (text), JetBrains Mono
//! (figures), all SIL OFL 1.1; Noto Sans JP and Noto Sans Symbols 2 (OFL 1.1) are the fallback for what they do not
//! cover (Japanese, Greek, arrows, symbols), so no glyph of a language of the pack is drawn as a box.
//!
//! The files live in `crates/app/assets/fonts` (licences next to them, `OFL-*.txt`) and are compiled into the binary
//! with `include_bytes!`: the same bytes serve the native build and the browser build, with no file access and no
//! request at run time. Each file is a [`Font`] asset registered in Bevy's font collection under the family name
//! written inside the font; text then names families (`FontSource::Families`, a CSS list) and the layout picks, for
//! each character, the first family of the list that has a glyph for it.

use bevy::prelude::*;
use bevy::text::{Font, FontSource, FontWeight};

/// (file contents) of every bundled face. One entry per file of `assets/fonts`.
const FACES: &[&[u8]] = &[
    include_bytes!("../../assets/fonts/ChakraPetch-Regular.ttf"),
    include_bytes!("../../assets/fonts/ChakraPetch-Medium.ttf"),
    include_bytes!("../../assets/fonts/ChakraPetch-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/ChakraPetch-Bold.ttf"),
    include_bytes!("../../assets/fonts/Barlow-Regular.ttf"),
    include_bytes!("../../assets/fonts/Barlow-Medium.ttf"),
    include_bytes!("../../assets/fonts/Barlow-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/Barlow-Bold.ttf"),
    include_bytes!("../../assets/fonts/BarlowCondensed-Regular.ttf"),
    include_bytes!("../../assets/fonts/BarlowCondensed-Medium.ttf"),
    include_bytes!("../../assets/fonts/BarlowCondensed-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/BarlowCondensed-Bold.ttf"),
    include_bytes!("../../assets/fonts/JetBrainsMono-VF.ttf"),
];

macro_rules! fallback_font {
    ($fn:ident, $file:literal) => {
        pub(crate) fn $fn() -> Vec<u8> {
            #[cfg(not(target_arch="wasm32"))]
            { miniz_oxide::inflate::decompress_to_vec(include_bytes!(concat!(env!("OUT_DIR"), "/", $file, ".deflate")))
                .expect("valid embedded font") }
            #[cfg(target_arch="wasm32")]
            { include_bytes!(concat!("../../assets/fonts/", $file)).to_vec() }
        }
    }
}

fallback_font!(japanese, "NotoSansJP-VF.ttf");
fallback_font!(symbols, "NotoSansSymbols2-Regular.ttf");

fn faces() -> impl Iterator<Item=Vec<u8>> {
    FACES.iter().map(|bytes| bytes.to_vec()).chain([japanese, symbols].into_iter().map(|load|load()))
}

/// Fallback families, after the family a text asks for.
const FALLBACK: &str = "'Noto Sans JP', 'Noto Sans Symbols 2'";

/// Which family a piece of interface text uses (the final interface will use all four; the debug overlay uses two).
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    /// Running text and labels.
    Text,
    /// Narrow text (long labels in little room).
    Condensed,
    /// Titles and verdicts.
    Display,
    /// Figures and times.
    Mono,
}

impl Face {
    fn css(self) -> String {
        let first = match self {
            Face::Text => "Barlow",
            Face::Condensed => "'Barlow Condensed'",
            Face::Display => "'Chakra Petch'",
            Face::Mono => "'JetBrains Mono'",
        };
        // no generic family at the end: system font discovery is off (a generic name would resolve to nothing)
        format!("{first}, {FALLBACK}")
    }
}

/// A [`TextFont`] of this face and size (px), regular weight.
pub fn font(face: Face, size_px: f32) -> TextFont {
    TextFont { font: FontSource::Families(face.css().into()), font_size: bevy::text::FontSize::Px(size_px), ..default() }
}

/// The same with a weight (400 regular, 500 medium, 600 semi-bold, 700 bold; the faces bundled for each family).
pub fn font_weighted(face: Face, size_px: f32, weight: u16) -> TextFont {
    TextFont { weight: FontWeight(weight), ..font(face, size_px) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::text::FontCx;

    /// Every bundled face registers, under the family names the CSS lists above use.
    #[test]
    fn families_resolve() {
        let mut cx = FontCx::default();
        let mut names = std::collections::BTreeSet::new();
        for bytes in faces() {
            let font = Font::from_bytes(bytes);
            for (id, _) in cx.collection.register_fonts(font.data.clone(), None) {
                names.insert(cx.collection.family_name(id).unwrap_or("?").to_string());
            }
        }
        eprintln!("families: {names:?}");
        for n in ["Barlow", "Barlow Condensed", "Chakra Petch", "JetBrains Mono", "Noto Sans JP", "Noto Sans Symbols 2"] {
            assert!(names.contains(n), "{n} not registered; got {names:?}");
            assert!(cx.collection.family_id(n).is_some(), "{n} has no id");
        }
    }
}

/// Startup: adds every bundled face to the font assets (Bevy registers them in its font collection on the next frame
/// and refreshes the texts that name them).
pub fn setup(mut commands: Commands, mut fonts: ResMut<Assets<Font>>) {
    // The handles must live as long as the app: an asset whose last strong handle is dropped is removed, and Bevy then
    // rebuilds its font collection without it (the text would fall back to nothing: no system fonts).
    let handles: Vec<Handle<Font>> = faces().map(|bytes| fonts.add(Font::from_bytes(bytes))).collect();
    commands.insert_resource(BundledFonts(handles));
}

/// Strong handles of the bundled faces (kept so the font assets stay alive).
#[derive(Resource)]
#[allow(dead_code)]
pub struct BundledFonts(Vec<Handle<Font>>);
