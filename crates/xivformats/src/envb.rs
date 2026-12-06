//! `.envb` environment sets (`bgcommon/env/.../genv_*.envb`): one entry per weather id, each a directory of key blocks
//! by kind. Typed here: kind 0 ([`LightKey`]: three colour blocks + words), kind 1 ([`DirKey`]: three directional lights,
//! angles + colours), kind 9 (tone map / adaptation) and kind 10 (colour filter) of the post chain, and kind 13 (fog /
//! sky colour block: [`FogKey`]).
//!
//! Layout (ref/apricot_port/constbuf/envb_active_entry_tea.md, post_chain_colour_filter_and_pixel_order.md section 1;
//! same walk as tools/re/scripts/envb_dump.py): the ENVS data starts at file + 0x14; the entry table is at
//! data + u32[data + 4], `u32[data + 8]` rows of 0x10 bytes `{dir offset, dir count, id, end offset}` (offsets from the
//! row); a directory entry is 12 bytes `{block offset (from the entry), key count, kind}`; a block is a u32 offset
//! header (4) followed by its key, whose first word is the time.

use std::collections::BTreeMap;

use crate::bytes::{f32_at, u32_at};
use crate::FormatError;

const DATA: usize = 0x14;

/// Kind 9 key: the six words after the time (rate, key, min, max, lerp, strength).
pub type ToneKey = [f32; 6];

/// Kind 10 key, the words the colour filter of the post chain reads (parser 140083580: `s` = stored floats).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterKey {
    /// s2: LUT curve p1 (`F ? 2 w3 : 0`)
    pub lut_p1: f32,
    /// s5 = w2
    pub sat: f32,
    /// s6 = `F ? 0 : w3`
    pub fade: f32,
    /// s7 = `F ? 0 : w4`
    pub contrast: f32,
    /// s8..s10: the colour bytes (r, g, b) / 255 at key byte offset w5
    pub tint: [f32; 3],
    /// s11 = w6
    pub tint_strength: f32,
}

/// Words of the fog state `v[i]` as the game stores them after parsing a kind 13 key (parser 140084160; destination
/// `EnvState+0x190+4i`, docs/tech/decor-re/envb.md section 9 and fog-sky.md section 1):
/// `v0..v3` colour 1 (bytes read at key + p1, divided by 255), `v4..v9` = file words p2..p7, `v10..v20` = p9..p19,
/// `v21..v24` colour 2 (bytes at key + p20 / 255), `v25` = the signed byte at key + 4 * 21 (as a float).
/// The colour bytes are taken in FILE order as (r, g, b, a): the order is settled by the game captures (DSR weather 1 =
/// orange (255, 172, 76)), see fog-sky.md section 3.
pub const FOG_WORDS: usize = 26;

/// Tag of a V007 kind 13 key (word p8): without it the parser writes constants for `v10..v25`.
pub const FOG_TAG_V007: u32 = 0x5637_3030;

/// Kind 13 key (fog / sky colour block), the 26 state words of the game plus its time key.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogKey {
    /// p0: time key, seconds of the day (57600 in every DSR entry, 43200 / 0 in TEA)
    pub time: f32,
    pub v: [f32; FOG_WORDS],
    /// false: not a V007 key, `v10..v25` are not read from the file (all zero here: no fog)
    pub v007: bool,
}

/// Kind 7 key (parser `1400845a0`, writer of the cbuffer `1402bb560`, docs/tech/decor-re/fog-tint.md section 1). File key, in
/// 32-bit words: `t, w1 (0), o_colour0, o_radiance, f4, f5` then the two colour blocks `{r, g, b, a, float I}` at the byte
/// offsets `o_colour0`, `o_radiance` (from the key start). The game fills the `g_Parameter` cbuffer of the vertical fog slab
/// with `cb4[1] = (S * colour0.rgb, f4)`, `cb4[2] = (S * radiance.rgb, f5)` (`S` = exposure factor, applied by the renderer);
/// the pixel shader of `verticalfog.shpk` reads `cb4[1].xyzw` and `cb4[2].xyz` (asm l.239, 245-246,
/// docs/tech/decor-re/verticalfog.md). Proven: `f4` is the thickness scale (`cb4[1].w`; 0.1 in DSR entries 1 / 47 / 105 / 146,
/// 1.0 elsewhere), `f5` goes to `cb4[2].w`, which the pixel shader does not read; the colours are `byte / 255` (the intensity
/// float is ignored by the game).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShaftKey {
    pub time: f32,
    /// `colour0.rgb / 255` (near tint, `cb4[1].xyz` before `S`)
    pub colour: [f32; 3],
    /// `radiance.rgb / 255` (thick tint, `cb4[2].xyz` before `S`)
    pub radiance: [f32; 3],
    /// `f4` (the thickness scale, `cb4[1].w`)
    pub scale: f32,
    /// `f5`
    pub f5: f32,
}

/// Kind 0 key, as the loader 140083ee0 stores it (0x48-byte stored key; `ref/model_port/06_zone_lights.md` section 1,
/// `ref/apricot_port/constbuf/glare_chain_on_tea.md`). The file key is 19 words: `t, o1, w2, w3, w4, o5, o6, w7, w8, w9, w10,
/// tag, w12, colour1 (r g b a, I), colour2, colour3` where `o1`, `o5`, `o6` are the byte offsets (from the key start) of
/// the colour blocks `{r, g, b, a, float I}`. A colour is stored as `byte * I / 255`.
///
/// What the three colours are is NOT PROVEN (docs/tech/decor-re/dsr-p3-light.md). Proven by the files: they are black
/// for the interior / night DSR entries (44, 45) and for every TEA entry but the lobby's second colour; the loader
/// stores them as stored `+0x00` = colour 1, `+0x0c` = colour 3, `+0x18` = colour 2 (note the swap), and the game copies
/// stored `+0x00..0x0c` x a runtime factor to the renderer scene block `+0x36620` (`r16_d.c` l.589-595).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightKey {
    /// w0: time key
    pub time: f32,
    /// the three colour blocks in FILE order (`o1`, `o5`, `o6`), each `(r, g, b) * I / 255`
    pub colour: [[f32; 3]; 3],
    /// the intensity float `I` of each block (before the division by 255)
    pub intensity: [f32; 3],
    /// w2, w3, w4, w7 (glare `c`, 0.5 in every DSR / TEA entry), w8, w9, w10, w12 (zero unless the V007 tag is present)
    pub w: [f32; 8],
    pub v007: bool,
}

/// Kind 1 key (loader 140083b80, 06_zone_lights.md section 1.1): three directional lights (the game feeds them to
/// `g_FakeSpecularParam` of `directionallighting.shpk`), file key `t, o1, o2, o3, a1, a2, a3, w7, colours`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DirKey {
    pub time: f32,
    /// a1, a2, a3: pitch angles in degrees
    pub pitch: [f32; 3],
    /// w7: the yaw base in degrees (light 1 at `w7 - 240`, light 2 at `w7 - 120`, light 3 at `w7`, 140074d90)
    pub yaw: f32,
    /// `(r, g, b) * I / 255` of the three lights
    pub colour: [[f32; 3]; 3],
}

/// Kind 2 key (CLOUDS in a third-party viewer, MIT: `alt_cloud`, `main_cloud`, `diffuse_color`, `ambient_color`,
/// `main_intensity`; the loader is NOT read in the exe). File key in 32-bit words, read on DSR `genv_r1fz.envb`:
/// `t, alt, main, f3, f4, o_c1, o_c2` (7 words) then two colour blocks `{r, g, b, a, float I}` at the byte offsets from the key
/// start (0x1c, 0x24 in every DSR entry): 11 words, one key per entry (time 57600). `alt` / `main` are the numbers of
/// `bgcommon/nature/cloud/texture/`: the exe reads (docs/tech/decor-re/clouds.md §5.1, PROVEN) `alt` as the number of
/// `cloud_NNN.tex` (the sheet above the level) and `main` as the number of `cloudside_NNN.tex` (the band around the camera),
/// 0 = none (the viewer's names say the opposite). `f4` is the exponent and `f3` the weight of the band; the first colour
/// block is the side lit by the sun direction, the second the opposite side (file order kept).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloudKey {
    pub time: f32,
    /// word 1
    pub alt: u32,
    /// word 2
    pub main: u32,
    /// words 3 and 4, raw
    pub f3: f32,
    pub f4: f32,
    /// the two colour blocks in FILE order, `(r, g, b) * I / 255`
    pub colour: [[f32; 3]; 2],
    /// the intensity float `I` of each block
    pub intensity: [f32; 2],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EnvbEntry {
    pub cloud: Option<CloudKey>,
    pub light: Option<LightKey>,
    pub dirs: Option<DirKey>,
    pub tone: Option<ToneKey>,
    pub filter: Option<FilterKey>,
    pub fog: Option<FogKey>,
    pub shaft: Option<ShaftKey>,
}

/// The entries of the file by id (= weather id).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EnvbFile {
    pub entries: BTreeMap<u32, EnvbEntry>,
}

impl EnvbFile {
    pub fn parse(d: &[u8]) -> Result<EnvbFile, FormatError> {
        let bad = |what: &str| FormatError::Invalid { format: "envb", message: what.to_string() };
        if d.len() < DATA + 12 {
            return Err(bad("file too short"));
        }
        let u = |o: usize| u32_at(d, o).map(|v| v as usize).ok_or_else(|| bad("read past the end"));
        let f = |o: usize| f32_at(d, o).ok_or_else(|| bad("read past the end"));
        let n = u(DATA + 8)?;
        let tab = DATA + u(DATA + 4)?;
        let mut entries = BTreeMap::new();
        for i in 0..n {
            let row = tab + i * 0x10;
            let (dir, count, id) = (u(row)?, u(row + 4)?, u(row + 8)? as u32);
            let mut e = EnvbEntry::default();
            for k in 0..count {
                let ent = row + dir + k * 12;
                let (block, kind) = (ent + u(ent)?, u(ent + 8)?);
                let block0 = block;
                // the key: after the u32 offset header; word 0 = time
                let key = block + 4;
                let w = |i: usize| f(key + 4 * i);
                // colour block at a byte offset from the key start: `{r, g, b, a, float I}`, value `byte * I / 255`
                let block = |off: usize| -> Result<([f32; 3], f32), FormatError> {
                    let c = key.checked_add(off).ok_or_else(|| bad("colour offset"))?;
                    let b = d.get(c..c + 3).ok_or_else(|| bad("colour block past the end"))?;
                    let i = f(c + 4)?;
                    Ok(([f32::from(b[0]) * i / 255.0, f32::from(b[1]) * i / 255.0, f32::from(b[2]) * i / 255.0], i))
                };
                match kind {
                    0 => {
                        let (a, ia) = block(u(key + 4)?)?;
                        let (b, ib) = block(u(key + 4 * 5)?)?;
                        let (c, ic) = block(u(key + 4 * 6)?)?;
                        let v007 = u32_at(d, key + 4 * 11) == Some(FOG_TAG_V007);
                        e.light = Some(LightKey {
                            time: w(0)?,
                            colour: [a, b, c],
                            intensity: [ia, ib, ic],
                            w: [w(2)?, w(3)?, w(4)?, w(7)?, w(8)?, w(9)?, w(10)?, if v007 { w(12)? } else { 0.0 }],
                            v007,
                        });
                    }
                    1 => {
                        let (a, _) = block(u(key + 4)?)?;
                        let (b, _) = block(u(key + 4 * 2)?)?;
                        let (c, _) = block(u(key + 4 * 3)?)?;
                        e.dirs = Some(DirKey { time: w(0)?, pitch: [w(4)?, w(5)?, w(6)?], yaw: w(7)?, colour: [a, b, c] });
                    }
                    7 => {
                        // first key of the block: the u32 header is the offset of the first key (4 for one key)
                        let key = block0 + u(block0)?;
                        let w = |i: usize| f(key + 4 * i);
                        let col = |off: usize| -> Result<[f32; 3], FormatError> {
                            let c = key.checked_add(off).ok_or_else(|| bad("colour offset"))?;
                            let b = d.get(c..c + 3).ok_or_else(|| bad("colour block past the end"))?;
                            // the game's parser (1400845a0) ignores the intensity float of the colour blocks
                            Ok([f32::from(b[0]) / 255.0, f32::from(b[1]) / 255.0, f32::from(b[2]) / 255.0])
                        };
                        e.shaft = Some(ShaftKey { time: w(0)?, colour: col(u(key + 8)?)?, radiance: col(u(key + 12)?)?, scale: w(4)?, f5: w(5)? });
                    }
                    2 => {
                        let key = block0 + u(block0)?;
                        let w = |i: usize| f(key + 4 * i);
                        let col = |off: usize| -> Result<([f32; 3], f32), FormatError> {
                            let c = key.checked_add(off).ok_or_else(|| bad("colour offset"))?;
                            let b = d.get(c..c + 3).ok_or_else(|| bad("colour block past the end"))?;
                            let i = f(c + 4)?;
                            Ok(([f32::from(b[0]) * i / 255.0, f32::from(b[1]) * i / 255.0, f32::from(b[2]) * i / 255.0], i))
                        };
                        let (c1, i1) = col(u(key + 4 * 5)?)?;
                        let (c2, i2) = col(u(key + 4 * 6)?)?;
                        e.cloud = Some(CloudKey { time: w(0)?, alt: u(key + 4)? as u32, main: u(key + 8)? as u32, f3: w(3)?, f4: w(4)?, colour: [c1, c2], intensity: [i1, i2] });
                    }
                    9 =>e.tone = Some([w(1)?, w(2)?, w(3)?, w(4)?, w(5)?, w(6)?]),
                    10 => {
                        let flag = d.get(key + 4 * 12).copied().ok_or_else(|| bad("read past the end"))? != 0;
                        let col = key + u(key + 4 * 5)?;
                        let c = d.get(col..col + 3).ok_or_else(|| bad("tint colour past the end"))?;
                        e.filter = Some(FilterKey {
                            lut_p1: if flag { 2.0 * w(3)? } else { 0.0 },
                            sat: w(2)?,
                            fade: if flag { 0.0 } else { w(3)? },
                            contrast: if flag { 0.0 } else { w(4)? },
                            tint: [f32::from(c[0]) / 255.0, f32::from(c[1]) / 255.0, f32::from(c[2]) / 255.0],
                            tint_strength: w(6)?,
                        });
                    }
                    13 => {
                        let mut v = [0.0f32; FOG_WORDS];
                        let colour = |off: usize| -> Result<[f32; 4], FormatError> {
                            let c = d.get(key + off..key + off + 4).ok_or_else(|| bad("fog colour past the end"))?;
                            Ok([f32::from(c[0]) / 255.0, f32::from(c[1]) / 255.0, f32::from(c[2]) / 255.0, f32::from(c[3]) / 255.0])
                        };
                        v[0..4].copy_from_slice(&colour(u(key + 4)?)?);
                        for (i, p) in (2..8).enumerate() {
                            v[4 + i] = w(p)?;
                        }
                        let v007 = u32_at(d, key + 4 * 8) == Some(FOG_TAG_V007);
                        if v007 {
                            for (i, p) in (9..20).enumerate() {
                                v[10 + i] = w(p)?;
                            }
                            v[21..25].copy_from_slice(&colour(u(key + 4 * 20)?)?);
                            v[25] = f32::from(d.get(key + 4 * 21).copied().ok_or_else(|| bad("read past the end"))? as i8);
                        }
                        e.fog = Some(FogKey { time: w(0)?, v, v007 });
                    }
                    _ => {}
                }
            }
            entries.insert(id, e);
        }
        Ok(EnvbFile { entries })
    }
}
