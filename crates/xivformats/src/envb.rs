//! `.envb` environment sets (`bgcommon/env/.../genv_*.envb`): one entry per weather id, each a directory of key blocks
//! by kind. Typed here: kind 0 ([`LightKey`]: three colour blocks + words), kind 1 ([`DirKey`]: three directional lights,
//! angles + colours), kind 6 ([`WindKey`]: two wind layers), kind 9 (tone map / adaptation) and kind 10 (colour filter) of the post chain, and kind 13 (fog /
//! sky colour block: [`FogKey`]).
//!
//! Layout (ref/apricot_port/constbuf/envb_active_entry_tea.md, post_chain_colour_filter_and_pixel_order.md section 1;
//! same walk as tools/re/scripts/envb_dump.py): the ENVS data starts at file + 0x14; the entry table is at
//! data + u32[data + 4], `u32[data + 8]` rows of 0x10 bytes `{dir offset, dir count, id, end offset}` (offsets from the
//! row); a directory entry is 12 bytes `{block offset (from the entry), key count, kind}`; each block starts with one relative u32
//! offset per key. A key's first word is its time of day in seconds.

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

/// A kind 6 wind layer in game world axes (Y up). The angles are engine radians.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WindLayer {
    /// Azimuth, measured from world −Z toward +X. The file stores degrees plus 180.
    pub azimuth: f32,
    /// Elevation above XZ. The ENVB reader initializes it to zero for both layers.
    pub elevation: f32,
    /// Speed in the original ENVB units. Consumer-specific gains are applied separately.
    pub speed: f32,
}

impl WindLayer {
    /// XYZ velocity of this layer, in ENVB speed units.
    pub fn velocity(self) -> [f32; 3] {
        let (sin_azimuth, cos_azimuth) = self.azimuth.sin_cos();
        let (sin_elevation, cos_elevation) = self.elevation.sin_cos();
        [cos_elevation * sin_azimuth * self.speed, sin_elevation * self.speed, -cos_elevation * cos_azimuth * self.speed]
    }
}

/// Kind 6 key, from `140084a90` (r15_d4.c). The primary layer uses file words 1 and 3.
/// V007 adds the secondary layer at words 5 and 7. Legacy records have a still secondary layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindKey {
    /// Time of day in seconds, or the sampled time for an interpolated key.
    pub time: f32,
    pub layers: [WindLayer; 2],
}

impl WindKey {
    /// Game-world XYZ wind before the consumer's response curve. Each layer velocity is
    /// weighted by its fraction of the combined scalar speed (`r16_d.c`, `140074d90`).
    pub fn world_velocity(self) -> [f32; 3] {
        let [a, b] = self.layers;
        let sum = a.speed + b.speed;
        let weight = if sum > 0.0 { a.speed / sum } else { 1.0 };
        let (a, b) = (a.velocity(), b.velocity());
        std::array::from_fn(|i| a[i] * weight + b[i] * (1.0 - weight))
    }

    /// Game-world XYZ after the cloud object's magnitude curve. The later cloud UV
    /// conversion is separate (see `docs/tech/decor-re/clouds.md`, §5.1).
    pub fn cloud_velocity(self) -> [f32; 3] {
        let velocity = self.world_velocity();
        let magnitude = velocity[0].hypot(velocity[1]).hypot(velocity[2]);
        if magnitude > 0.0 {
            let gain = 10.0 * (magnitude / 30.0).min(1.0).powi(2);
            velocity.map(|axis| axis / magnitude * gain)
        } else {
            velocity
        }
    }

    /// Blend two weather states, using the same shortest arc and calm-wind handling as the day cycle.
    pub fn lerp(self, next: Self, t: f32) -> Self {
        let t = t.clamp(0., 1.);
        self.interpolate(next, t, self.time + (next.time - self.time) * t)
    }

    fn interpolate(self, next: Self, t: f32, time: f32) -> Self {
        use std::f32::consts::{PI, TAU};

        // 140068cc0 always interpolates the primary speed. If only one key has wind,
        // it holds that key's directions and secondary speed while the primary ramps.
        let active = |key: Self| key.layers.iter().any(|layer| layer.speed > 0.0);
        let direction_weight = match (active(self), active(next)) {
            (true, false) => 0.0,
            (false, true) => 1.0,
            _ => t,
        };
        let layers = std::array::from_fn(|i| {
            let (a, b) = (self.layers[i], next.layers[i]);
            let wrapped = (b.azimuth - a.azimuth).rem_euclid(TAU);
            let delta = if wrapped > PI { wrapped - TAU } else { wrapped };
            WindLayer {
                azimuth: (a.azimuth + delta * direction_weight).rem_euclid(TAU),
                elevation: blend(a.elevation, b.elevation, direction_weight),
                speed: blend(a.speed, b.speed, if i == 0 { t } else { direction_weight }),
            }
        });
        Self { time, layers }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EnvbEntry {
    /// Sky lighting table id and intensity in the entry header, separate from the cloud textures.
    pub sky_light: Option<(u32, f32)>,
    pub cloud: Option<CloudKey>,
    pub wind: Option<WindKey>,
    pub light: Option<LightKey>,
    pub dirs: Option<DirKey>,
    pub tone: Option<ToneKey>,
    pub filter: Option<FilterKey>,
    pub fog: Option<FogKey>,
    pub shaft: Option<ShaftKey>,
    /// kind 8 words (p3, p2, p4): the glare gains `a`, `b` and `e` of the environment manager (`EM+0x258`, `+0x25c`, `+0x260`)
    pub glare: Option<[f32; 3]>,
}

/// The entries of the file by id (= weather id).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EnvbFile {
    pub entries: BTreeMap<u32, EnvbEntry>,
}

impl EnvbFile {
    pub fn parse(d: &[u8]) -> Result<EnvbFile, FormatError> {
        Self::read(d, None)
    }

    /// Sample every track at the requested time of day, wrapping through midnight.
    pub fn parse_at(d: &[u8], time: f32) -> Result<EnvbFile, FormatError> {
        if !time.is_finite() {
            return Err(FormatError::Invalid {
                format: "envb",
                message: "nonfinite scene time".into(),
            });
        }
        Self::read(d, Some(time.rem_euclid(86_400.0)))
    }

    fn read(d: &[u8], time: Option<f32>) -> Result<EnvbFile, FormatError> {
        let bad = |what: &str| FormatError::Invalid {
            format: "envb",
            message: what.to_string(),
        };
        if d.len() < DATA + 12 {
            return Err(bad("file too short"));
        }
        let u = |o: usize| u32_at(d, o).map(|v| v as usize).ok_or_else(|| bad("read past the end"));
        let f = |o: usize| f32_at(d, o).ok_or_else(|| bad("read past the end"));
        let n = u(DATA + 8)?;
        let tab = DATA.checked_add(u(DATA + 4)?).ok_or_else(|| bad("invalid table offset"))?;
        if tab > d.len() || n > (d.len() - tab) / 16 {
            return Err(bad("entry table past the end"));
        }
        let mut entries = BTreeMap::new();
        for i in 0..n {
            let row = tab + i * 0x10;
            let (dir, count, id) = (u(row)?, u(row + 4)?, u(row + 8)? as u32);
            let mut e = EnvbEntry::default();
            // The offset is relative to this row, independent of the kind directory.
            if let Some(header) = u32_at(d, row + 12)
                .filter(|&off| off != 0)
                .and_then(|off| row.checked_add(off as usize))
                .and_then(|p| d.get(p..))
            {
                if let (Some(id), Some(gain)) = (u32_at(header, 4), f32_at(header, 8)) {
                    if id != 0 && gain.is_finite() && gain >= 0.0 {
                        e.sky_light = Some((id, gain));
                    }
                }
            }
            let start = row.checked_add(dir).ok_or_else(|| bad("invalid directory offset"))?;
            if start > d.len() || count > (d.len() - start) / 12 {
                return Err(bad("directory past the end"));
            }
            for k in 0..count {
                let ent = start + k * 12;
                let kind = u(ent + 8)?;
                if !matches!(kind, 0 | 1 | 2 | 6 | 7 | 8 | 9 | 10 | 13) {
                    continue;
                }
                let keys = u(ent + 4)?;
                if kind == 6 && keys == 0 {
                    continue;
                }
                let block = ent.checked_add(u(ent)?).ok_or_else(|| bad("invalid track offset"))?;
                let (a, b, t) = track_keys(d, block, keys, time).ok_or_else(|| bad("invalid time track"))?;
                let decode = |key: usize, e: &mut EnvbEntry| -> Result<(), FormatError> {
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
                            e.dirs = Some(DirKey {
                                time: w(0)?,
                                pitch: [w(4)?, w(5)?, w(6)?],
                                yaw: w(7)?,
                                colour: [a, b, c],
                            });
                        }
                        7 => {
                            let col = |off: usize| -> Result<[f32; 3], FormatError> {
                                let c = key.checked_add(off).ok_or_else(|| bad("colour offset"))?;
                                let b = d.get(c..c + 3).ok_or_else(|| bad("colour block past the end"))?;
                                // the game's parser (1400845a0) ignores the intensity float of the colour blocks
                                Ok([f32::from(b[0]) / 255.0, f32::from(b[1]) / 255.0, f32::from(b[2]) / 255.0])
                            };
                            e.shaft = Some(ShaftKey {
                                time: w(0)?,
                                colour: col(u(key + 8)?)?,
                                radiance: col(u(key + 12)?)?,
                                scale: w(4)?,
                                f5: w(5)?,
                            });
                        }
                        2 => {
                            let col = |off: usize| -> Result<([f32; 3], f32), FormatError> {
                                let c = key.checked_add(off).ok_or_else(|| bad("colour offset"))?;
                                let b = d.get(c..c + 3).ok_or_else(|| bad("colour block past the end"))?;
                                let i = f(c + 4)?;
                                Ok(([f32::from(b[0]) * i / 255.0, f32::from(b[1]) * i / 255.0, f32::from(b[2]) * i / 255.0], i))
                            };
                            let (c1, i1) = col(u(key + 4 * 5)?)?;
                            let (c2, i2) = col(u(key + 4 * 6)?)?;
                            e.cloud = Some(CloudKey {
                                time: w(0)?,
                                alt: u(key + 4)? as u32,
                                main: u(key + 8)? as u32,
                                f3: w(3)?,
                                f4: w(4)?,
                                colour: [c1, c2],
                                intensity: [i1, i2],
                            });
                        }
                        6 => {
                            let layer = |angle, speed| -> Result<WindLayer, FormatError> {
                                let (azimuth, speed) = (w(angle)?, w(speed)?);
                                if !azimuth.is_finite() || !speed.is_finite() {
                                    return Err(bad("nonfinite wind key"));
                                }
                                Ok(WindLayer { azimuth: (azimuth - 180.0).to_radians(), elevation: 0.0, speed })
                            };
                            let secondary = if u32_at(d, key + 4 * 4) == Some(FOG_TAG_V007) {
                                layer(5, 7)?
                            } else {
                                WindLayer::default()
                            };
                            e.wind = Some(WindKey { time: w(0)?, layers: [layer(1, 3)?, secondary] });
                        }
                        8 => {
                            // kind 8 (glare gains, `ref/apricot_port/constbuf/glare_chain_on_tea.md` section 1): a key `{time, w1, w2, w3, w4}`
                            // read as (p3, p2, p4) = (w3, w2, w4)
                            e.glare = Some([w(3)?, w(2)?, w(4)?]);
                        }
                        9 => e.tone = Some([w(1)?, w(2)?, w(3)?, w(4)?, w(5)?, w(6)?]),
                        10 => {
                            let flag = d.get(key + 4 * 12).copied().ok_or_else(|| bad("read past the end"))? != 0;
                            let col = key.checked_add(u(key + 4 * 5)?).ok_or_else(|| bad("colour offset"))?;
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
                                let c = key
                                    .checked_add(off)
                                    .and_then(|pos| d.get(pos..)?.get(..4))
                                    .ok_or_else(|| bad("fog colour past the end"))?;
                                Ok([
                                    f32::from(c[0]) / 255.0,
                                    f32::from(c[1]) / 255.0,
                                    f32::from(c[2]) / 255.0,
                                    f32::from(c[3]) / 255.0,
                                ])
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
                    Ok(())
                };
                if a == b || t == 0.0 {
                    decode(a, &mut e)?;
                } else {
                    let (mut left, mut right) = (EnvbEntry::default(), EnvbEntry::default());
                    decode(a, &mut left)?;
                    decode(b, &mut right)?;
                    e.apply_track(left, right, t, time.unwrap_or_default());
                }
            }
            entries.insert(id, e);
        }
        Ok(EnvbFile { entries })
    }
}

/// Offsets in an ENVB key table are all relative to its start. Tracks in the
/// same weather (fog, light, exposure, etc.) have independent times and lengths.
fn track_keys(data: &[u8], table: usize, n: usize, time: Option<f32>) -> Option<(usize, usize, f32)> {
    if n == 0 || n > data.len().checked_sub(table)? / 4 {
        return None;
    }
    let at = |i: usize| {
        let rel = u32_at(data, table + i * 4)? as usize;
        if rel < n * 4 {
            return None;
        }
        let key = table.checked_add(rel)?;
        let t = f32_at(data, key)?;
        (t.is_finite() && (0.0..=86_400.0).contains(&t)).then_some((key, t))
    };
    let first = at(0)?;
    let Some(time) = time.filter(|_| n > 1) else {
        return Some((first.0, first.0, 0.0));
    };
    let mut time = time.rem_euclid(86_400.0);
    let mut prev = first;
    for i in 1..n {
        let next = at(i)?;
        if next.1 < prev.1 {
            return None;
        }
        if time >= prev.1 && time < next.1 {
            return Some((prev.0, next.0, (time - prev.1) / (next.1 - prev.1)));
        }
        prev = next;
    }
    if time < first.1 {
        time += 86_400.0;
    }
    let span = first.1 + 86_400.0 - prev.1;
    Some((prev.0, first.0, if span > 0.0 { (time - prev.1) / span } else { 0.0 }))
}

fn blend(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn track<const N: usize>(a: [f32; N], b: [f32; N], t: f32) -> [f32; N] {
    std::array::from_fn(|i| blend(a[i], b[i], t))
}
fn colours<const N: usize>(a: [[f32; 3]; N], b: [[f32; 3]; N], t: f32) -> [[f32; 3]; N] {
    std::array::from_fn(|i| track(a[i], b[i], t))
}

impl EnvbEntry {
    /// Each temporary entry contains only a single decoded track. Interpolate
    /// colours after expanding intensity, never the packed bytes or texture IDs.
    fn apply_track(&mut self, a: Self, b: Self, t: f32, time: f32) {
        if let (Some(a), Some(b)) = (a.light, b.light) {
            self.light = Some(LightKey {
                time,
                colour: colours(a.colour, b.colour, t),
                intensity: track(a.intensity, b.intensity, t),
                w: track(a.w, b.w, t),
                v007: a.v007,
            });
        }
        if let (Some(a), Some(b)) = (a.dirs, b.dirs) {
            let delta = (b.yaw - a.yaw + 180.).rem_euclid(360.) - 180.;
            self.dirs = Some(DirKey {
                time,
                colour: colours(a.colour, b.colour, t),
                pitch: track(a.pitch, b.pitch, t),
                yaw: a.yaw + delta * t,
            });
        }
        if let (Some(a), Some(b)) = (a.cloud, b.cloud) {
            self.cloud = Some(CloudKey {
                time,
                colour: colours(a.colour, b.colour, t),
                intensity: track(a.intensity, b.intensity, t),
                f3: blend(a.f3, b.f3, t),
                f4: blend(a.f4, b.f4, t),
                ..a
            });
        }
        if let (Some(a), Some(b)) = (a.wind, b.wind) {
            self.wind = Some(a.interpolate(b, t, time));
        }
        if let (Some(a), Some(b)) = (a.shaft, b.shaft) {
            self.shaft = Some(ShaftKey {
                time,
                colour: track(a.colour, b.colour, t),
                radiance: track(a.radiance, b.radiance, t),
                scale: blend(a.scale, b.scale, t),
                f5: blend(a.f5, b.f5, t),
            });
        }
        if let (Some(a), Some(b)) = (a.glare, b.glare) {
            self.glare = Some(track(a, b, t));
        }
        if let (Some(a), Some(b)) = (a.tone, b.tone) {
            self.tone = Some(track(a, b, t));
        }
        if let (Some(a), Some(b)) = (a.filter, b.filter) {
            self.filter = Some(FilterKey {
                lut_p1: blend(a.lut_p1, b.lut_p1, t),
                sat: blend(a.sat, b.sat, t),
                fade: blend(a.fade, b.fade, t),
                contrast: blend(a.contrast, b.contrast, t),
                tint: track(a.tint, b.tint, t),
                tint_strength: blend(a.tint_strength, b.tint_strength, t),
            });
        }
        if let (Some(a), Some(b)) = (a.fog, b.fog) {
            self.fog = Some(FogKey {
                time,
                v: track(a.v, b.v, t),
                v007: a.v007,
            });
        }
    }
}
