//! The two generations of an appearance and the conversion between them (docs/tech/npc-re/chara-8.0.md section 12).
//!
//! An appearance is **legacy** (the game before 8.0: 26 customise bytes, colours are palette indices) or **8.0** (56 bytes, byte 26
//! set: skin, hair and eyes are RGB bytes, the new settings are read). The generation is derived from the data, never stored:
//! byte 26 is the executable's own switch (`FUN_140446f90` takes the extended branch when it is not zero), so a legacy appearance is
//! one whose extension is empty. Every entry (a `.dat` file, a design, a Meddle export, a replay, the creator, a shared skin) goes
//! through [`generation`] / [`CharaCustomize::generation`](crate::chara::CharaCustomize::generation).
//!
//! What the 8.0 files do with each generation:
//!
//! | appearance | files: game before 8.0 only | files: 8.0 source (pack or benchmark folder) |
//! |---|---|---|
//! | legacy | drawn as before | [`legacy_on_8_files`]: old branch kept, paint colour index moved; the saved appearance is untouched |
//! | 8.0 | files provided to the player (session server, skin sharing); last resort [`first_26_only`] + [`FALLBACK_NOTE`] | drawn as 8.0 |
//!
//! [`representation`] is the one function that applies the table. No 8.0 to legacy colour conversion exists on purpose.
//!
//! The conversion rule is read from the benchmark's own saves (real v9 saves made from a legacy one): the skin, hair, highlight
//! and eye colours are the bytes of the entry of the **8.0** palette that the old index named (skin `(8, 36, 37)`, hair
//! `(10, 27, 28)`, highlight `(11, 29, 30)`, left eye `(40, 41, 42)`, right eye `(9, 38, 39)`); the 8.0 skin ramp is recoloured so
//! that the same index looks as before under the 8.0 shaders (measured: docs/tech/npc-re/chara-8.0.md section 12). The face paint
//! colour index is moved to the entry that holds the same colour ([`paint_index_8_0`]: 0x24 becomes 0x3C) and its opacity byte is
//! the palette alpha over 15 (0x0A for 170).

use crate::chara::BYTES_8_0;
use crate::cmp::{CmpFile, Shared};

/// Opacity byte of an unused face paint layer 2 and 3 in the benchmark's saves (both layers, every save).
pub(crate) const UNUSED_LAYER_OPACITY: u8 = 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Generation {
    /// 26 customise bytes (no extension): palette indices
    Legacy,
    /// 56 customise bytes with byte 26 set: RGB bytes and the new settings
    V8,
}

/// The generation of 56 customise bytes (byte 26 set = 8.0).
pub fn generation(b: &[u8; BYTES_8_0]) -> Generation {
    if b[26] != 0 {
        Generation::V8
    } else {
        Generation::Legacy
    }
}

/// What the 8.0 executable writes into the extended fields of an appearance read in the old layout (byte 26 zero): function
/// `14195F960` of the benchmark executable, docs/tech/npc-re/customize-8.0-exe.md section 8 (all `[lu]`). Only the resolution for
/// drawing: the saved appearance is never rewritten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LegacyDefaults {
    /// byte 31, eyelash colour index: 7 by default, 6 or [`UNSET`] by race / clan / sex
    pub eyelash: u8,
    /// byte 32, eyebrow colour: [`UNSET`] fixed
    pub eyebrow: u8,
    /// byte 33, eye catchlights: 7 fixed
    pub catchlight: u8,
    /// byte 35, lip outline: 0 fixed
    pub outline: u8,
}

/// The executable's own value (`0xFF`) in the eyebrow and eyelash bytes. What the shaders do with it is NOT established (no reader
/// of the palette index was found): the sim keeps what it did before, the main hair colour.
pub const UNSET: u8 = 0xFF;

/// The extended fields the game fills in for an old-layout appearance. `race` byte 0, `clan` byte 4 (the tribe, base 1), `gender`
/// byte 1 (0 male, 1 female), `face` byte 5. Conditions as read: the start value is 7; 6 when the race is 1, the clan is even
/// (`(clan - 1) & 1 == 0`) and the sex is 1; [`UNSET`] when the race is 6 and the sex 0, or when the race is 1, the clan odd, the
/// sex 0 and `face % 100` is 1, 3 or 4; otherwise 7. (The lip byte 34 comes from a table function the note did not decompile: not
/// part of this.)
pub fn legacy_defaults(race: u8, clan: u8, gender: u8, face: u8) -> LegacyDefaults {
    let even_clan = clan.wrapping_sub(1) & 1 == 0;
    let eyelash = if race == 1 && even_clan && gender == 1 {
        6
    } else if (race == 6 && gender == 0) || (race == 1 && !even_clan && gender == 0 && matches!(face % 100, 1 | 3 | 4)) {
        UNSET
    } else {
        7
    };
    LegacyDefaults { eyelash, eyebrow: UNSET, catchlight: 7, outline: 0 }
}

fn rgb(e: crate::cmp::Rgba) -> [u8; 3] {
    [e.0[0], e.0[1], e.0[2]]
}

pub(crate) fn opacity(alpha: u8) -> u8 {
    ((alpha as u32 * 15 + 127) / 255) as u8
}

/// The 8.0 index of a face paint colour of the game before 8.0 (same colour): the 8.0 palette `0x1000` is laid out in other rows.
/// Read from the two `human.cmp` files (every old entry 0..71 and 200..223 that has an identical entry in the 8.0 file sits at this
/// delta: +0 for 0..15, +8 per row of 8 from 16, so 16..23 +8, 24..31 +16 ... 64..71 +56; 200..207 -64, 208..215 -56, 216..223 -48);
/// the old entries 72..199 have no counterpart and keep their index (the executable's own old branch reads them at the same index).
pub fn paint_index_8_0(old: u8) -> u8 {
    match old {
        0..=15 => old,
        16..=71 => old + 8 * ((old - 16) / 8 + 1),
        200..=223 => (old as i32 - 64 + 8 * ((old as i32 - 200) / 8)) as u8,
        _ => old,
    }
}

/// A legacy appearance (`b[26] == 0`) as the 8.0 bytes of the same figure, read in `active` (the 8.0 `human.cmp`: the benchmark
/// itself reads an old index in it, and its skin ramp is recoloured to look as before under the 8.0 shaders). Unchanged when the
/// clan is outside the palette file or `b` is already 8.0.
pub fn legacy_to_8_0(b: &[u8; BYTES_8_0], active: &CmpFile) -> [u8; BYTES_8_0] {
    let mut o = *b;
    let Some(clan) = CmpFile::clan(b[4], b[1]) else { return o };
    if generation(b) == Generation::V8 {
        return o;
    }
    let p = active;
    let (Some(skin), Some((main, _))) = (p.skin(clan, b[8]), p.hair(clan, b[10])) else { return o };
    let (skin, main) = (rgb(skin), rgb(main));
    let mesh = if b[7] != 0 { rgb(p.shared(Shared::HairHighlights, b[11])) } else { main };
    let (left, right) = (rgb(p.shared(Shared::Eyes, b[15])), rgb(p.shared(Shared::Eyes, b[9])));
    let put = |o: &mut [u8; BYTES_8_0], at: [usize; 3], c: [u8; 3]| at.iter().zip(c).for_each(|(i, v)| o[*i] = v);
    put(&mut o, [8, 36, 37], skin);
    put(&mut o, [10, 27, 28], main);
    put(&mut o, [11, 29, 30], mesh);
    put(&mut o, [40, 41, 42], left);
    put(&mut o, [9, 38, 39], right);
    // lips: same index (the executable's old branch); no lip tint without the flag (bit 7 of the mouth byte); opacity = palette alpha
    let lip = p.shared(Shared::Lips, b[20]);
    o[34] = if b[19] & 0x80 != 0 { opacity(lip.0[3]) } else { 0 };
    // face paint layer 1: the index moves to the entry of the same colour; layers 2 and 3 empty
    o[25] = paint_index_8_0(b[25]);
    o[47] = opacity(p.shared(Shared::FacePaint, o[25]).0[3]);
    o[50] = UNUSED_LAYER_OPACITY;
    o[53] = UNUSED_LAYER_OPACITY;
    // eyelashes, eyebrows, catchlights, lip outline: what the executable writes for an old appearance (`legacy_defaults`)
    let d = legacy_defaults(b[0], b[4], b[1], b[5]);
    (o[31], o[32], o[33], o[35]) = (d.eyelash, d.eyebrow, d.catchlight, d.outline);
    o[26] = 1;
    o
}

/// An 8.0 appearance on files that have no 8.0 source (neither local nor provided by the session server): drawn from its first 26
/// bytes, the extension dropped. No colour is converted back (the first 26 bytes of an 8.0 appearance are not palette indices: the
/// caller journals [`FALLBACK_NOTE`] once per appearance). Never fails.
pub fn first_26_only(b: &[u8; BYTES_8_0]) -> [u8; BYTES_8_0] {
    let mut o = [0u8; BYTES_8_0];
    o[..26].copy_from_slice(&b[..26]);
    o
}

/// The journal note of the fallback [`first_26_only`].
pub const FALLBACK_NOTE: &str = "8.0 appearance without 8.0 files (local or from the server): drawn from its first 26 bytes, the 8.0 settings are not drawn";

/// A legacy appearance drawn from 8.0 files: it stays on the executable's **old branch** (byte 26 zero: the 8.0 executable itself
/// draws an old save that way, reading the old indices in the 8.0 palette, and the 8.0 skin ramp is recoloured to look as before:
/// measured, docs/tech/npc-re/chara-8.0.md section 12), with one correction: the face paint colour index, which the 8.0 palette
/// lays out in other rows, is moved to the entry of the same colour ([`paint_index_8_0`]).
pub fn legacy_on_8_files(b: &[u8; BYTES_8_0]) -> [u8; BYTES_8_0] {
    let mut o = *b;
    if generation(b) == Generation::Legacy {
        o[25] = paint_index_8_0(b[25]);
    }
    o
}

/// The bytes a figure is drawn from, by the table of this module: `eight_source` = the files are the 8.0 ones.
pub fn representation(b: &[u8; BYTES_8_0], eight_source: bool) -> [u8; BYTES_8_0] {
    match (generation(b), eight_source) {
        (Generation::Legacy, false) | (Generation::V8, true) => *b,
        (Generation::Legacy, true) => legacy_on_8_files(b),
        (Generation::V8, false) => first_26_only(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cmp::SIZE;

    const CLAN: usize = 15; // tribe 8, female

    /// A palette file whose entries are `f(palette offset, index)`.
    fn file(shared: impl Fn(usize, usize) -> [u8; 4], skin: impl Fn(usize) -> [u8; 4], hair: impl Fn(usize) -> [u8; 4]) -> CmpFile {
        let mut d = vec![0u8; SIZE];
        for off in (0..0x2400).step_by(0x400) {
            for i in 0..256 {
                d[off + i * 4..off + i * 4 + 4].copy_from_slice(&shared(off, i));
            }
        }
        for i in 0..256 {
            let at = 0x4800 + CLAN * 0x1400;
            d[at + i * 4..at + i * 4 + 4].copy_from_slice(&skin(i));
            d[at + 0x400 + i * 8..at + 0x400 + i * 8 + 4].copy_from_slice(&hair(i));
        }
        CmpFile::parse(&d).unwrap()
    }

    /// an 8.0 palette: entry colours encode their index, lips and paint have alpha 153 / 170
    fn new() -> CmpFile {
        file(
            |o, i| [(i as u8).wrapping_add(o as u8), 10, 20, if o == 0x1000 { 170 } else { 153 }],
            |i| [195, 163, i as u8, 255],
            |i| [107, 132, i as u8, 255],
        )
    }

    fn legacy_bytes() -> [u8; BYTES_8_0] {
        let mut b = [0u8; BYTES_8_0];
        b[..26].copy_from_slice(&[4, 1, 1, 0x53, 8, 1, 6, 0, 0xB9, 0x9A, 0xAB, 0, 0, 2, 1, 0x9A, 2, 0, 3, 2, 0x2B, 0, 3, 0x64, 4, 0x24]);
        b
    }

    #[test]
    fn the_generation_is_byte_26() {
        let mut b = legacy_bytes();
        assert_eq!(generation(&b), Generation::Legacy);
        b[26] = 1;
        assert_eq!(generation(&b), Generation::V8);
    }

    #[test]
    fn legacy_on_the_current_game_is_left_alone() {
        let b = legacy_bytes();
        assert_eq!(representation(&b, false), b);
    }

    #[test]
    fn legacy_on_an_8_source_keeps_the_old_branch_and_moves_the_paint_colour() {
        let b = legacy_bytes();
        let r = representation(&b, true);
        assert_eq!(generation(&r), Generation::Legacy);
        let mut want = b;
        want[25] = 0x3C;
        assert_eq!(r, want);
        assert_eq!(b, legacy_bytes());
    }

    #[test]
    fn the_editor_conversion_of_a_legacy_appearance_reads_the_8_palette() {
        let b = legacy_bytes();
        let r = legacy_to_8_0(&b, &new());
        assert_eq!(generation(&r), Generation::V8);
        // skin = entry 0xB9 of the clan in the 8.0 palette (what the benchmark's saves show)
        assert_eq!([r[8], r[36], r[37]], [195, 163, 0xB9]);
        assert_eq!([r[10], r[27], r[28]], [107, 132, 0xAB]);
        // no highlight (byte 7 clear): the second hair colour is the main one
        assert_eq!([r[11], r[29], r[30]], [r[10], r[27], r[28]]);
        // eyes: both from entry 0x9A of the eye palette (offset 0): (0x9A, 10, 20)
        assert_eq!([r[40], r[41], r[42]], [0x9A, 10, 20]);
        assert_eq!([r[9], r[38], r[39]], [0x9A, 10, 20]);
        // paint: the index moves (0x24 -> 0x3C, the benchmark's own save); alpha 170 -> 10 over 15
        assert_eq!(r[25], 0x3C);
        assert_eq!(r[47], 10);
        assert_eq!((r[50], r[53]), (9, 9));
        // the mouth byte 2 has no lip flag: no lip tint
        assert_eq!(r[34], 0);
        // race 4, clan 8: the default eyelash index 7; eyebrows unset; catchlights 7; outline 0
        assert_eq!((r[31], r[32], r[33], r[35]), (7, UNSET, 7, 0));
        // the saved bytes are untouched
        assert_eq!(b, legacy_bytes());
    }

    #[test]
    fn the_paint_rows_move_like_the_palette_files_say() {
        for (old, new) in [(0u8, 0u8), (15, 15), (16, 24), (31, 47), (0x24, 0x3C), (71, 127), (72, 72), (199, 199), (200, 136), (215, 159), (223, 175)] {
            assert_eq!(paint_index_8_0(old), new, "{old}");
        }
    }

    #[test]
    fn an_8_appearance_on_an_8_source_is_drawn_as_it_is() {
        let b = legacy_to_8_0(&legacy_bytes(), &new());
        assert_eq!(representation(&b, true), b);
    }

    #[test]
    fn an_8_appearance_without_8_files_keeps_its_first_26_bytes() {
        let r8 = legacy_to_8_0(&legacy_bytes(), &new());
        let back = representation(&r8, false);
        assert_eq!(generation(&back), Generation::Legacy);
        assert_eq!(back[26..], [0u8; 30]);
        assert_eq!(back[..26], r8[..26]);
    }

    #[test]
    fn the_lip_opacity_follows_the_lip_flag() {
        let mut b = legacy_bytes();
        b[19] = 0x82;
        assert_eq!(legacy_to_8_0(&b, &new())[34] & 0xF, 9);
        b[19] = 0x02;
        assert_eq!(legacy_to_8_0(&b, &new())[34], 0);
    }

    #[test]
    fn the_old_layout_defaults_follow_the_executable_conditions() {
        // (race, clan, gender, face) -> eyelash byte
        for (race, clan, gender, face, want) in [
            (1u8, 1u8, 1u8, 5u8, 6u8), // race 1, even clan ((1 - 1) & 1 == 0), female
            (1, 3, 1, 5, 6),
            (1, 2, 1, 5, 7),  // odd clan, female
            (1, 1, 0, 1, 7),  // even clan, male
            (1, 2, 0, 1, UNSET), // odd clan, male, face 1
            (1, 2, 0, 3, UNSET),
            (1, 2, 0, 104, UNSET), // face % 100 = 4
            (1, 2, 0, 2, 7),
            (1, 2, 0, 5, 7),
            (6, 11, 0, 9, UNSET), // race 6, male
            (6, 11, 1, 1, 7),     // race 6, female
            (6, 12, 0, 1, UNSET),
            (2, 3, 0, 1, 7),
            (2, 3, 1, 1, 7),
            (4, 7, 1, 1, 7),
            (7, 13, 0, 3, 7),
            (8, 15, 1, 4, 7),
        ] {
            let d = legacy_defaults(race, clan, gender, face);
            assert_eq!(d.eyelash, want, "race {race} clan {clan} gender {gender} face {face}");
            assert_eq!((d.eyebrow, d.catchlight, d.outline), (UNSET, 7, 0));
        }
    }

    #[test]
    fn an_unknown_clan_never_panics() {
        let mut b = legacy_bytes();
        b[4] = 99;
        assert_eq!(legacy_to_8_0(&b, &new()), b);
        b[26] = 1;
        let _ = representation(&b, false);
    }
}
