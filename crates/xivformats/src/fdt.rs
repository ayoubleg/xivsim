//! `.fdt` font descriptions (`common/font/*.fdt`): the glyph table, the kerning table and the line metrics of one game font.
//!
//! The pixels are not in the FDT: each glyph names a page of the font atlas (`common/font/fontN.tex`, 4 pages per texture,
//! one per colour channel, 4-bit channels) and a rectangle in it. Layout facts [proved on the game files unless noted]:
//!
//! ```text
//! 0x00  "fcsv0100"  u32 fthd offset (0x20)  u32 knhd offset  16 bytes padding        (0x20 bytes)
//! fthd  "fthd" u32 glyph_count u32 kerning_count(copy) u32 0 | u16 tex_w u16 tex_h f32 size u32 line_height u32 ascent
//!       then glyph_count * 16 bytes (starts at 0x40):
//!       u32 utf8 (LE read of the UTF-8 bytes packed big-endian: "é" = 0xC3A9) | u16 sjis | u16 texture_index
//!       u16 x u16 y | u8 width u8 height | i8 next_offset_x | i8 offset_y
//! knhd  "knhd" u32 count u64 0, then count * 16 bytes: u32 left_utf8 u32 right_utf8 u16 left_sjis u16 right_sjis i32 offset
//! ```
//!
//! `texture_index / 4` is the font texture file (0 = `font1.tex`), `texture_index % 4` the channel [proved by the survey
//! rendering: only one channel of the page holds the glyph]. The glyph is drawn with its top-left at
//! `(pen_x, line_top + offset_y)`; the pen then moves by `width + next_offset_x` plus the kerning of the pair
//! [the game's `FdtReader` / `SeString` text layout as other tools implement it; checked by eye on the survey rendering].

use crate::{FormatError, Result};
use std::collections::HashMap;

/// One glyph of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glyph {
    /// UTF-8 bytes packed big-endian into a `u32` (ASCII = the byte).
    pub utf8: u32,
    pub sjis: u16,
    /// `file * 4 + channel`.
    pub texture_index: u16,
    pub x: u16,
    pub y: u16,
    pub width: u8,
    pub height: u8,
    /// Added to `width` to get the pen advance.
    pub next_offset_x: i8,
    /// Vertical shift from the line top.
    pub offset_y: i8,
}

impl Glyph {
    /// Which `font{N+1}.tex` holds this glyph (0-based).
    pub fn texture_file(&self) -> usize {
        self.texture_index as usize / 4
    }
    /// Which of the 4 pages of that texture (0..4, a colour channel).
    pub fn channel(&self) -> usize {
        self.texture_index as usize % 4
    }
    pub fn character(&self) -> Option<char> {
        unpack_utf8(self.utf8)
    }
    pub fn advance(&self) -> i32 {
        self.width as i32 + self.next_offset_x as i32
    }
}

/// One kerning pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kerning {
    pub left: u32,
    pub right: u32,
    pub left_sjis: u16,
    pub right_sjis: u16,
    /// Added to the pen after `left` when `right` follows.
    pub offset: i32,
}

/// A parsed font description.
#[derive(Clone, Debug)]
pub struct Fdt {
    pub texture_width: u16,
    pub texture_height: u16,
    /// Nominal size in points as stored (AXIS_14 = 14.0).
    pub size: f32,
    pub line_height: u32,
    pub ascent: u32,
    pub glyphs: Vec<Glyph>,
    pub kerning: Vec<Kerning>,
    index: HashMap<u32, usize>,
    kern_index: HashMap<(u32, u32), i32>,
}

/// A glyph placed by [`Fdt::layout`].
#[derive(Clone, Copy, Debug)]
pub struct Placed {
    pub glyph: usize,
    /// Top-left of the glyph rectangle, in pixels from the text origin (top-left of the first line).
    pub x: i32,
    pub y: i32,
}

pub fn pack_utf8(c: char) -> u32 {
    let mut b = [0u8; 4];
    c.encode_utf8(&mut b).bytes().fold(0u32, |a, x| (a << 8) | x as u32)
}

pub fn unpack_utf8(v: u32) -> Option<char> {
    let b = v.to_be_bytes();
    let start = b.iter().position(|&x| x != 0).unwrap_or(3);
    std::str::from_utf8(&b[start..]).ok()?.chars().next()
}

impl Fdt {
    pub fn parse(d: &[u8]) -> Result<Fdt> {
        let bad = |m: &str| FormatError::invalid("FDT", m.to_string());
        if d.get(0..8) != Some(b"fcsv0100") {
            return Err(bad("signature is not fcsv0100"));
        }
        let r32 = |o: usize| d.get(o..o + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).ok_or_else(|| bad("file ends early"));
        let r16 = |o: usize| d.get(o..o + 2).map(|b| u16::from_le_bytes(b.try_into().unwrap())).ok_or_else(|| bad("file ends early"));
        let fthd = r32(8)? as usize;
        let knhd = r32(12)? as usize;
        if d.get(fthd..fthd + 4) != Some(b"fthd") {
            return Err(bad("no fthd block"));
        }
        let count = r32(fthd + 4)? as usize;
        let texture_width = r16(fthd + 16)?;
        let texture_height = r16(fthd + 18)?;
        let size = f32::from_bits(r32(fthd + 20)?);
        let line_height = r32(fthd + 24)?;
        let ascent = r32(fthd + 28)?;
        let mut glyphs = Vec::with_capacity(count);
        for i in 0..count {
            let o = fthd + 32 + i * 16;
            let b = d.get(o..o + 16).ok_or_else(|| bad("glyph table is truncated"))?;
            glyphs.push(Glyph {
                utf8: u32::from_le_bytes(b[0..4].try_into().unwrap()),
                sjis: u16::from_le_bytes(b[4..6].try_into().unwrap()),
                texture_index: u16::from_le_bytes(b[6..8].try_into().unwrap()),
                x: u16::from_le_bytes(b[8..10].try_into().unwrap()),
                y: u16::from_le_bytes(b[10..12].try_into().unwrap()),
                width: b[12],
                height: b[13],
                next_offset_x: b[14] as i8,
                offset_y: b[15] as i8,
            });
        }
        let mut kerning = Vec::new();
        if knhd != 0 {
            if d.get(knhd..knhd + 4) != Some(b"knhd") {
                return Err(bad("no knhd block"));
            }
            let n = r32(knhd + 4)? as usize;
            for i in 0..n {
                let o = knhd + 16 + i * 16;
                let b = d.get(o..o + 16).ok_or_else(|| bad("kerning table is truncated"))?;
                kerning.push(Kerning {
                    left: u32::from_le_bytes(b[0..4].try_into().unwrap()),
                    right: u32::from_le_bytes(b[4..8].try_into().unwrap()),
                    left_sjis: u16::from_le_bytes(b[8..10].try_into().unwrap()),
                    right_sjis: u16::from_le_bytes(b[10..12].try_into().unwrap()),
                    offset: i32::from_le_bytes(b[12..16].try_into().unwrap()),
                });
            }
        }
        let index = glyphs.iter().enumerate().map(|(i, g)| (g.utf8, i)).collect();
        let kern_index = kerning.iter().map(|k| ((k.left, k.right), k.offset)).collect();
        Ok(Fdt { texture_width, texture_height, size, line_height, ascent, glyphs, kerning, index, kern_index })
    }

    pub fn glyph(&self, c: char) -> Option<&Glyph> {
        self.index.get(&pack_utf8(c)).map(|&i| &self.glyphs[i])
    }

    /// Kerning offset between two characters (0 when the pair is not in the table).
    pub fn kerning_between(&self, a: char, b: char) -> i32 {
        self.kern_index.get(&(pack_utf8(a), pack_utf8(b))).copied().unwrap_or(0)
    }

    /// Places the glyphs of `text` (newline starts a new line of `line_height`). Characters without a glyph are skipped.
    /// Returns the placed glyphs and the text width in pixels.
    pub fn layout(&self, text: &str) -> (Vec<Placed>, i32) {
        let mut out = Vec::new();
        let (mut pen, mut line, mut width) = (0i32, 0i32, 0i32);
        let mut prev: Option<char> = None;
        for c in text.chars() {
            if c == '\n' {
                width = width.max(pen);
                pen = 0;
                line += self.line_height as i32;
                prev = None;
                continue;
            }
            let Some(&gi) = self.index.get(&pack_utf8(c)) else { continue };
            let g = &self.glyphs[gi];
            if let Some(p) = prev {
                pen += self.kerning_between(p, c);
            }
            out.push(Placed { glyph: gi, x: pen, y: line + g.offset_y as i32 });
            pen += g.advance();
            prev = Some(c);
        }
        (out, width.max(pen))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny() -> Vec<u8> {
        let mut d = Vec::new();
        d.extend_from_slice(b"fcsv0100");
        d.extend_from_slice(&0x20u32.to_le_bytes());
        let knhd = 0x40 + 2 * 16;
        d.extend_from_slice(&(knhd as u32).to_le_bytes());
        d.resize(0x20, 0);
        d.extend_from_slice(b"fthd");
        d.extend_from_slice(&2u32.to_le_bytes());
        d.extend_from_slice(&1u32.to_le_bytes());
        d.extend_from_slice(&0u32.to_le_bytes());
        d.extend_from_slice(&64u16.to_le_bytes());
        d.extend_from_slice(&32u16.to_le_bytes());
        d.extend_from_slice(&14f32.to_le_bytes());
        d.extend_from_slice(&19u32.to_le_bytes());
        d.extend_from_slice(&15u32.to_le_bytes());
        for (u, tex, x) in [(0x41u32, 5u16, 3u16), (0xC3A9, 0, 9)] {
            d.extend_from_slice(&u.to_le_bytes());
            d.extend_from_slice(&0u16.to_le_bytes());
            d.extend_from_slice(&tex.to_le_bytes());
            d.extend_from_slice(&x.to_le_bytes());
            d.extend_from_slice(&7u16.to_le_bytes());
            d.extend_from_slice(&[8, 10, 0xff, 2]);
        }
        d.extend_from_slice(b"knhd");
        d.extend_from_slice(&1u32.to_le_bytes());
        d.extend_from_slice(&[0; 8]);
        d.extend_from_slice(&0x41u32.to_le_bytes());
        d.extend_from_slice(&0xC3A9u32.to_le_bytes());
        d.extend_from_slice(&[0; 4]);
        d.extend_from_slice(&(-2i32).to_le_bytes());
        d
    }

    #[test]
    fn parses_header_glyphs_and_kerning() {
        let f = Fdt::parse(&tiny()).unwrap();
        assert_eq!((f.texture_width, f.texture_height, f.size, f.line_height, f.ascent), (64, 32, 14.0, 19, 15));
        let a = f.glyph('A').unwrap();
        assert_eq!((a.texture_file(), a.channel(), a.x, a.y, a.width, a.height), (1, 1, 3, 7, 8, 10));
        assert_eq!(a.advance(), 7);
        assert_eq!(a.offset_y, 2);
        assert_eq!(f.glyph('é').unwrap().character(), Some('é'));
        assert_eq!(f.kerning_between('A', 'é'), -2);
        let (p, w) = f.layout("Aé");
        assert_eq!(p.len(), 2);
        assert_eq!(p[1].x, 7 - 2);
        assert_eq!(w, 5 + 7);
    }

    #[test]
    fn rejects_bad_signature() {
        assert!(Fdt::parse(b"nope0000").is_err());
    }
}
