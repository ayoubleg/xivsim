//! AVFX curve nodes (layouts only; evaluation belongs to `xvfx`).
//!
//! Port of `Waju-Sims/tools/XivExport/Vfx/Avfx/AvfxCurve.cs` (from VFXEditor, MIT, 0ceal0t:
//! `Formats/AvfxFormat/Curve/AvfxCurveData.cs`, `AvfxCurveKey.cs`, `AvfxCurveKeys.cs`, `AvfxCurve3Axis.cs`,
//! `AvfxCurveColor.cs`).

use super::chunk::{Chunk, ChunkList};
use crate::bytes::{f32_at, i16_at};

/// One curve key: 16 bytes = i16 time (frames), i16 type (0 Spline, 1 Linear, 2 Step), f32 x, y, z.
/// For value curves x = out weight, y = in weight, z = value. For colour curves xyz = RGB (AvfxCurve.cs:6-8).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub time: i16,
    pub kind: i16,
    pub data: [f32; 3],
}

impl Key {
    /// The value of a value-curve key (z).
    pub fn value(&self) -> f32 {
        self.data[2]
    }
}

/// Size of one key record in a `Keys` chunk.
pub const KEY_SIZE: usize = 16;

/// Parses a `Keys` leaf. Trailing bytes that do not fill a record are ignored, as in C# (they stay in the chunk tree).
pub fn parse_keys(raw: &[u8]) -> Vec<Key> {
    raw.chunks_exact(KEY_SIZE)
        .map(|r| Key {
            time: i16_at(r, 0).unwrap_or(0),
            kind: i16_at(r, 2).unwrap_or(0),
            data: [f32_at(r, 4).unwrap_or(0.0), f32_at(r, 8).unwrap_or(0.0), f32_at(r, 12).unwrap_or(0.0)],
        })
        .collect()
}

/// A value curve node (for example `Gra` or `X`): keys, pre/post behaviour and random type.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    pub tag: String,
    /// `BvPr`: CurveBehavior (0 Const, 1 Repeat, 2 Add, -1 None). 0 when absent.
    pub pre: i32,
    /// `BvPo`: same table.
    pub post: i32,
    /// `RanT`: RandomType.
    pub random: i32,
    pub keys: Vec<Key>,
}

impl Curve {
    /// Reads the curve node `tag` under `parent`; `None` when the node is absent (AvfxCurve.cs `From`).
    pub fn from(parent: Option<&(impl ChunkList + ?Sized)>, tag: &str) -> Option<Curve> {
        let c = parent?.child(tag)?;
        Some(Curve::from_node(c))
    }
    /// Reads a curve node directly.
    pub fn from_node(c: &Chunk) -> Curve {
        Curve {
            tag: c.name(),
            pre: c.int("BvPr").unwrap_or(0),
            post: c.int("BvPo").unwrap_or(0),
            random: c.int("RanT").unwrap_or(0),
            keys: c.child("Keys").map(|k| parse_keys(k.raw())).unwrap_or_default(),
        }
    }
    pub fn has_keys(&self) -> bool {
        !self.keys.is_empty()
    }
    /// Value of the first key, or 0 when empty.
    pub fn first(&self) -> f32 {
        self.keys.first().map(|k| k.value()).unwrap_or(0.0)
    }
}

/// Three-axis curve group (`Pos`, `Rot`, `Scl` on particles and emitters; `Scl`/`Scr` in UV sets).
#[derive(Clone, Debug, PartialEq)]
pub struct Curve3 {
    pub tag: String,
    /// `ACT`: AxisConnect (0 None, 1 X_YZ, ...).
    pub axis_connect: i32,
    /// `ACTR`: AxisConnect of the random curves.
    pub axis_connect_random: i32,
    pub x: Option<Curve>,
    pub y: Option<Curve>,
    pub z: Option<Curve>,
    /// `XR`, `YR`, `ZR`: random ranges.
    pub rx: Option<Curve>,
    pub ry: Option<Curve>,
    pub rz: Option<Curve>,
}

impl Curve3 {
    pub fn from(parent: Option<&(impl ChunkList + ?Sized)>, tag: &str) -> Option<Curve3> {
        let c = parent?.child(tag)?;
        Some(Curve3 {
            tag: tag.to_string(),
            axis_connect: c.int("ACT").unwrap_or(0),
            axis_connect_random: c.int("ACTR").unwrap_or(0),
            x: Curve::from(Some(c), "X"),
            y: Curve::from(Some(c), "Y"),
            z: Curve::from(Some(c), "Z"),
            rx: Curve::from(Some(c), "XR"),
            ry: Curve::from(Some(c), "YR"),
            rz: Curve::from(Some(c), "ZR"),
        })
    }
}

/// Colour curve group (`Col` on particles, emitters and effectors; `ColB`/`ColE`/`CEI`/`CEO` under particle `Data`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct CurveColor {
    pub rgb: Option<Curve>,
    pub a: Option<Curve>,
    pub scl_r: Option<Curve>,
    pub scl_g: Option<Curve>,
    pub scl_b: Option<Curve>,
    pub scl_a: Option<Curve>,
    pub bri: Option<Curve>,
    pub ran_r: Option<Curve>,
    pub ran_g: Option<Curve>,
    pub ran_b: Option<Curve>,
    pub ran_a: Option<Curve>,
    pub ran_bri: Option<Curve>,
}

impl CurveColor {
    pub fn from(parent: Option<&(impl ChunkList + ?Sized)>, tag: &str) -> Option<CurveColor> {
        let c = Some(parent?.child(tag)?);
        Some(CurveColor {
            rgb: Curve::from(c, "RGB"),
            a: Curve::from(c, "A"),
            scl_r: Curve::from(c, "SclR"),
            scl_g: Curve::from(c, "SclG"),
            scl_b: Curve::from(c, "SclB"),
            scl_a: Curve::from(c, "SclA"),
            bri: Curve::from(c, "Bri"),
            ran_r: Curve::from(c, "RanR"),
            ran_g: Curve::from(c, "RanG"),
            ran_b: Curve::from(c, "RanB"),
            ran_a: Curve::from(c, "RanA"),
            ran_bri: Curve::from(c, "RBri"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_records() {
        let mut raw = Vec::new();
        raw.extend_from_slice(&(-3i16).to_le_bytes());
        raw.extend_from_slice(&1i16.to_le_bytes());
        for f in [0.5f32, 1.0, 2.5] {
            raw.extend_from_slice(&f.to_le_bytes());
        }
        raw.extend_from_slice(&[9, 9]); // partial record: ignored
        let k = parse_keys(&raw);
        assert_eq!(k, vec![Key { time: -3, kind: 1, data: [0.5, 1.0, 2.5] }]);
        assert_eq!(k[0].value(), 2.5);
    }
}
