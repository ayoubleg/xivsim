//! `hkaSplineCompressedAnimation` decoder.
//!
//! Behaviour follows the trusted C# decoder (`Waju-Sims/tools/XivExport/Anim/Havok/SplineCompressedAnimation.cs`),
//! validated in `Anim/ANIM.md` (unit quaternions, ground truth against a recorded idle). Float maths is f32 throughout,
//! in the same order, so the samples are the ones the C# exporter baked into the `.glb` clips.
//!
//! Data layout per block (`blockOffsets[b]`): a mask area of 4 bytes per track (packed quantization types, then the
//! translation, rotation and scale masks), and the curve data at `blockOffsets[b] + (maskAndQuantizationSize &
//! 0x7fffffff)`, read in track order: translation curve, align 4, rotation curve, align 4, scale curve, align 4.
//! Alignment is relative to the start of `data`.
//!
//! - quantization byte: bits 0..1 translation scalar type (0 = 8 bit, 1 = 16 bit), bits 2..5 rotation type (0
//!   POLAR32, 1 THREECOMP40, 2 THREECOMP48, 3 THREECOMP24, 4 STRAIGHT16, 5 UNCOMPRESSED), bits 6..7 scale scalar type.
//! - scalar curve mask: bits 0..2 static components (one f32 each), bits 4..6 dynamic components (f32 min, f32 max,
//!   then quantized control points). A component in neither keeps the default (0 translation, 1 scale).
//! - a curve with dynamic components starts with its knots: u16 `n`, u8 degree `p`, `n + p + 2` knot bytes (quantized
//!   frame index within the block); control points of the span's window are evaluated as a B-spline (Cox-de Boor) at
//!   the block-local time. Knot window: the standard `knot[span - p + 1 ..= span + p]` (Piegl & Tiller), the C#
//!   decoder's documented choice (ANIM.md deviation 1).
//! - rotation mask: any of bits 4..7 = spline of packed quaternions; else any of bits 0..3 = one static packed
//!   quaternion; else identity.
//!
//! Rotation codecs decoded: POLAR32, THREECOMP40, THREECOMP48, UNCOMPRESSED (as the C# decoder). THREECOMP24 and
//! STRAIGHT16 have no public description among the sources cited by the C# port, so they give
//! [`FormatError::Unsupported`] naming the codec (the caller adds the file).

use crate::{FormatError, Result};

const F: &str = "hkaSplineCompressedAnimation";

/// Rotation quantization of one track.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RotationQuantization {
    Polar32 = 0,
    ThreeComp40 = 1,
    ThreeComp48 = 2,
    ThreeComp24 = 3,
    Straight16 = 4,
    Uncompressed = 5,
}

impl RotationQuantization {
    pub fn from_raw(raw: u8) -> Result<Self> {
        Ok(match raw {
            0 => Self::Polar32,
            1 => Self::ThreeComp40,
            2 => Self::ThreeComp48,
            3 => Self::ThreeComp24,
            4 => Self::Straight16,
            5 => Self::Uncompressed,
            _ => return Err(FormatError::invalid(F, format!("rotation quantization {raw}"))),
        })
    }
    pub fn align(self) -> usize {
        match self {
            Self::Polar32 | Self::Uncompressed => 4,
            Self::ThreeComp48 | Self::Straight16 => 2,
            Self::ThreeComp40 | Self::ThreeComp24 => 1,
        }
    }
    pub fn bytes(self) -> usize {
        match self {
            Self::Polar32 => 4,
            Self::ThreeComp40 => 5,
            Self::ThreeComp48 => 6,
            Self::ThreeComp24 => 3,
            Self::Straight16 => 2,
            Self::Uncompressed => 16,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Polar32 => "POLAR32",
            Self::ThreeComp40 => "THREECOMP40",
            Self::ThreeComp48 => "THREECOMP48",
            Self::ThreeComp24 => "THREECOMP24",
            Self::Straight16 => "STRAIGHT16",
            Self::Uncompressed => "UNCOMPRESSED",
        }
    }
    /// Whether this decoder handles the codec.
    pub fn supported(self) -> bool {
        !matches!(self, Self::ThreeComp24 | Self::Straight16)
    }
}

fn scalar_bytes(raw: u8) -> Result<usize> {
    match raw {
        0 => Ok(1),
        1 => Ok(2),
        _ => Err(FormatError::invalid(F, format!("scalar quantization {raw}"))),
    }
}

/// One sampled track: translation xyz, rotation xyzw (as decoded, not normalised), scale xyz.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackSample {
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
}

/// The stored fields of an `hkaSplineCompressedAnimation`.
#[derive(Clone, Debug, PartialEq)]
pub struct SplineCompressedAnimation {
    /// Seconds.
    pub duration: f32,
    pub number_of_transform_tracks: usize,
    pub num_frames: i64,
    pub num_blocks: i64,
    pub max_frames_per_block: i64,
    pub mask_and_quantization_size: u32,
    pub block_inverse_duration: f32,
    pub frame_duration: f32,
    pub block_offsets: Vec<u32>,
    pub data: Vec<u8>,
}

/// Bounds-checked little-endian cursor over the animation data.
#[derive(Clone)]
struct Rd<'a> {
    d: &'a [u8],
    pos: usize,
}

impl<'a> Rd<'a> {
    fn short(&self, n: usize) -> FormatError {
        FormatError::invalid(F, format!("data ends early (need {n} bytes at {}, size {})", self.pos, self.d.len()))
    }
    fn get(&self, at: usize, n: usize) -> Result<&'a [u8]> {
        at.checked_add(n).and_then(|e| self.d.get(at..e)).ok_or_else(|| FormatError::invalid(F, format!("data ends early (need {n} bytes at {at}, size {})", self.d.len())))
    }
    fn u8(&mut self) -> Result<u8> {
        let b = *self.d.get(self.pos).ok_or_else(|| self.short(1))?;
        self.pos += 1;
        Ok(b)
    }
    fn u16(&mut self) -> Result<u16> {
        let v = u16::from_le_bytes(self.get(self.pos, 2)?.try_into().unwrap());
        self.pos += 2;
        Ok(v)
    }
    fn f32(&mut self) -> Result<f32> {
        let v = f32::from_le_bytes(self.get(self.pos, 4)?.try_into().unwrap());
        self.pos += 4;
        Ok(v)
    }
    fn align(&mut self, a: usize) {
        if a != 0 {
            let r = self.pos % a;
            if r != 0 {
                self.pos += a - r;
            }
        }
    }
    fn seek(&mut self, n: usize) {
        self.pos += n;
    }
}

/// Knot span of `u` in the raw knot bytes `k` (n + p + 2 bytes): the largest i in p..=n with k[i] <= u < k[i + 1].
fn find_span(n: usize, p: usize, u: u8, k: &[u8]) -> Result<usize> {
    let at = |i: usize| k.get(i).copied().ok_or_else(|| FormatError::invalid(F, format!("knot {i} out of range ({} knots)", k.len())));
    if u >= at(n + 1)? {
        return Ok(n);
    }
    if u <= at(0)? {
        return Ok(p);
    }
    let (mut low, mut high) = (p, n + 1);
    let mut mid = (low + high) / 2;
    let mut guard = 0;
    while u < at(mid)? || u >= at(mid + 1)? {
        if u < at(mid)? {
            high = mid;
        } else {
            low = mid;
        }
        mid = (low + high) / 2;
        guard += 1;
        if guard > 64 {
            return Err(FormatError::invalid(F, "knot vector is not sorted"));
        }
    }
    Ok(mid)
}

struct Knots {
    n: usize,
    p: usize,
    span: usize,
    /// 2p knots of the span window, in seconds.
    u: [f32; 6],
}

fn read_knots(r: &mut Rd, qt: u8, frame_duration: f32) -> Result<Knots> {
    let n = r.u16()? as usize;
    let p = r.u8()? as usize;
    if p > 3 {
        return Err(FormatError::unsupported(F, format!("spline degree {p} (max 3)")));
    }
    let raw = r.get(r.pos, n + p + 2)?;
    let span = find_span(n, p, qt, raw)?;
    if span < p {
        return Err(FormatError::invalid(F, format!("knot span {span} below degree {p}")));
    }
    let mut u = [0f32; 6];
    for (i, k) in u.iter_mut().enumerate().take(2 * p) {
        let b = *raw.get(span - p + 1 + i).ok_or_else(|| FormatError::invalid(F, "knot window out of range"))?;
        *k = b as f32 * frame_duration;
    }
    r.seek(n + p + 2);
    Ok(Knots { n, p, span, u })
}

/// POLAR32: bits 0..17 an angle pair packed as a^2 + b (a, b integers, b in 0..=2a), bits 18..27 the w magnitude
/// (10 bits), bits 28..31 the signs of x, y, z, w. a = floor(sqrt(low)) as in the C# decoder ("PLAYERS-ANIM fix").
fn polar32(d: &[u8]) -> [f32; 4] {
    let input = u32::from_le_bytes(d[..4].try_into().unwrap());
    let low = (input & 0x3FFFF) as f32;
    let high = ((input & 0xFFC_0000) >> 18) as f32 / 1023.0;
    let value = 1.0 - high * high;
    let a = (low.sqrt().floor() as u32) as f32;
    let b = low - a * a;
    let c = if a == 0.0 { f32::MAX } else { 1.0 / (a + a) };
    let theta = a / 511.0 * (std::f32::consts::PI / 2.0);
    let phi = b * c * (std::f32::consts::PI / 2.0);
    let mut r = [theta.sin() * phi.cos(), theta.sin() * phi.sin(), theta.cos(), 1.0];
    let m = (1.0 - value * value).sqrt();
    for v in &mut r {
        *v *= m;
    }
    r[3] = value;
    let mask = input >> 28;
    for (i, v) in r.iter_mut().enumerate() {
        if mask & (1 << i) != 0 {
            *v = -*v;
        }
    }
    r
}

/// THREECOMP40: three 12-bit components (bits 0..11, 12..23, 24..35), bits 36..37 the index of the dropped
/// component, bit 38 its sign. Component = (c - 2047) / 2895.
fn three_comp40(d: &[u8]) -> [f32; 4] {
    let a = |i: usize| d[i] as u32;
    let x = (a(0) | a(1) << 8) & 0xFFF;
    let y = ((a(1) | a(2) << 8) >> 4) & 0xFFF;
    let z = (a(3) | a(4) << 8) & 0xFFF;
    let r = [(x as f32 - 2047.0) / 2895.0, (y as f32 - 2047.0) / 2895.0, (z as f32 - 2047.0) / 2895.0, 0.0]; // 4th slot: (2047 - 2047) / 2895
    let ls: f32 = r.iter().map(|v| v * v).sum();
    let mut rem = (1.0 - ls).sqrt();
    let w1 = a(4);
    if w1 & 64 == 64 {
        rem = -rem;
    }
    match w1 & 48 {
        0 => [rem, r[0], r[1], r[2]],
        16 => [r[0], rem, r[1], r[2]],
        32 => [r[0], r[1], rem, r[2]],
        _ => [r[0], r[1], r[2], rem],
    }
}

/// THREECOMP48: three u16 words, 15 bits each for the kept components ((c - 16383) / 23169), top bits of words 0 and
/// 1 the dropped component index, top bit of word 2 its sign.
fn three_comp48(d: &[u8]) -> [f32; 4] {
    let w = |i: usize| u16::from_le_bytes([d[2 * i], d[2 * i + 1]]) as i32;
    let (w0, w1, w2) = (w(0), w(1), w(2));
    let items = [w0 & 0x7FFF, w1 & 0x7FFF, w2 & 0x7FFF];
    let missing = (((w1 & 0x8000) >> 14) | ((w0 & 0x8000) >> 15)) as usize;
    let mut vals = [0x3fff; 4];
    let mut index = if missing == 0 { 1 } else { 0 };
    vals[index] = items[0];
    index += 1 + usize::from(missing == index + 1);
    vals[index] = items[1];
    index += 1 + usize::from(missing == index + 1);
    vals[index] = items[2];
    let mut r = [0f32; 4];
    for i in 0..4 {
        r[i] = (vals[i] as f32 - 16383.0) / 23169.0;
    }
    let ls: f32 = r.iter().map(|v| v * v).sum();
    let mut rem = (1.0 - ls).sqrt();
    if w2 & 0x8000 != 0 {
        rem = -rem;
    }
    r[missing] = rem;
    r
}

fn uncompressed(d: &[u8]) -> [f32; 4] {
    let f = |i: usize| f32::from_le_bytes(d[4 * i..4 * i + 4].try_into().unwrap());
    [f(0), f(1), f(2), f(3)]
}

fn unpack_quaternion(q: RotationQuantization, r: &Rd, at: usize) -> Result<[f32; 4]> {
    if !q.supported() {
        return Err(FormatError::unsupported(F, format!("rotation quantization {} (decoded: POLAR32, THREECOMP40, THREECOMP48, UNCOMPRESSED)", q.name())));
    }
    let d = r.get(at, q.bytes())?;
    Ok(match q {
        RotationQuantization::Polar32 => polar32(d),
        RotationQuantization::ThreeComp40 => three_comp40(d),
        RotationQuantization::ThreeComp48 => three_comp48(d),
        _ => uncompressed(d),
    })
}

/// B-spline evaluation at `time` of degree p (<= 3) over the 2p window knots `u` and the p + 1 control points.
fn evaluate(time: f32, p: usize, u: &[f32; 6], pts: &[[f32; 4]; 4]) -> [f32; 4] {
    let mut result = [0f32; 4];
    if p == 1 {
        let t = (time - u[0]) / (u[1] - u[0]);
        for i in 0..4 {
            result[i] = pts[0][i] + t * (pts[1][i] - pts[0][i]);
        }
        return result;
    }
    let mut values = [1f32; 4];
    let mut low = [0f32; 4];
    let mut high = [0f32; 4];
    for i in 1..=p {
        high[i] = time - u[p - i];
        low[i] = u[i + p - 1] - time;
        let mut val = 0f32;
        for j in 0..i {
            let a = low[j + 1] + high[i - j];
            let b = values[j] / a;
            let c = low[j + 1] * b;
            values[j] = val + c;
            val = high[i - j] * b;
        }
        values[i] = val;
    }
    for i in 0..=p {
        for j in 0..4 {
            result[j] += values[i] * pts[i][j];
        }
    }
    result
}

fn recompose(stat: u8, dyn_: u8, s: &[f32; 4], i: &[f32; 4], out: &mut [f32; 4]) {
    for k in 0..4 {
        if stat & (1 << k) != 0 {
            out[k] = s[k];
        }
    }
    for k in 0..4 {
        if dyn_ & (1 << k) != 0 {
            out[k] = i[k];
        }
    }
}

fn read_nurbs_curve(scalar: u8, r: &mut Rd, qt: u8, frame_duration: f32, time: f32, mask: u8, default: [f32; 4]) -> Result<[f32; 4]> {
    let mut max_p = [0f32, 0.0, 0.0, 1.0];
    let mut min_p = [0f32, 0.0, 0.0, 1.0];
    let mut s = [0f32, 0.0, 0.0, 1.0];
    let knots = if mask & 0xf0 != 0 { Some(read_knots(r, qt, frame_duration)?) } else { None };
    r.align(4);
    for k in 0..3 {
        if (1 << k) & mask != 0 {
            s[k] = r.f32()?;
        } else if (1 << (k + 4)) & mask != 0 {
            min_p[k] = r.f32()?;
            max_p[k] = r.f32()?;
        }
    }
    let stat = mask & 0x0f;
    let not = !mask;
    let dyn_ = (not >> 4) & (not & 0x0f);

    let Some(kn) = knots else {
        let mut out = default;
        recompose(stat, dyn_, &s, &default, &mut out);
        return Ok(out);
    };
    let bpc = scalar_bytes(scalar)?;
    r.align(2);
    const SIZES: [usize; 8] = [0, 1, 1, 2, 1, 2, 2, 3];
    let size = SIZES[((mask >> 4) & 7) as usize];
    let mut nd = r.clone();
    nd.seek(bpc * size * (kn.span - kn.p));
    let mut pts = [[0f32, 0.0, 0.0, 1.0]; 4];
    for pt in pts.iter_mut().take(kn.p + 1) {
        let mut v = [0f32, 0.0, 0.0, 1.0];
        for j in 0..3 {
            if (1 << (j + 4)) & mask != 0 {
                v[j] = if bpc == 1 { nd.u8()? as f32 / 255.0 } else { nd.u16()? as f32 / 65535.0 };
            } else {
                v[j] = 0.0;
            }
        }
        // vals[3] stays 0: w = 0 * (max - min) + min
        v[3] = 0.0;
        for i in 0..4 {
            pt[i] = v[i] * (max_p[i] - min_p[i]) + min_p[i];
        }
        recompose(stat, dyn_, &s, &default, pt);
    }
    let out = evaluate(time, kn.p, &kn.u, &pts);
    r.seek(bpc * size * (kn.n + 1));
    Ok(out)
}

fn read_nurbs_quaternion(q: RotationQuantization, r: &mut Rd, qt: u8, frame_duration: f32, time: f32, mask: u8) -> Result<[f32; 4]> {
    if mask & 0xf0 != 0 {
        let kn = read_knots(r, qt, frame_duration)?;
        r.align(q.align());
        let base = r.pos;
        let mut pts = [[0f32; 4]; 4];
        for (i, pt) in pts.iter_mut().enumerate().take(kn.p + 1) {
            *pt = unpack_quaternion(q, r, base + q.bytes() * (i + kn.span - kn.p))?;
        }
        r.seek(q.bytes() * (kn.n + 1));
        return Ok(evaluate(time, kn.p, &kn.u, &pts));
    }
    if mask & 0x0f != 0 {
        r.align(q.align());
        let v = unpack_quaternion(q, r, r.pos)?;
        r.seek(q.bytes());
        return Ok(v);
    }
    Ok([0.0, 0.0, 0.0, 1.0])
}

impl SplineCompressedAnimation {
    /// Every rotation quantization used by any track of any block (read from the mask areas).
    pub fn rotation_quantizations(&self) -> Result<Vec<RotationQuantization>> {
        let mut out = Vec::new();
        for &off in &self.block_offsets {
            let r = Rd { d: &self.data, pos: 0 };
            let n = self.number_of_transform_tracks.checked_mul(4).ok_or_else(|| FormatError::invalid(F, "track count overflows"))?;
            let masks = r.get(off as usize, n)?;
            for t in 0..self.number_of_transform_tracks {
                let q = RotationQuantization::from_raw((masks[4 * t] >> 2) & 0x0f)?;
                if !out.contains(&q) {
                    out.push(q);
                }
            }
        }
        out.sort();
        Ok(out)
    }

    /// Block holding `time` (seconds), as [`Self::sample`] chooses it.
    pub fn block_of(&self, time: f32) -> usize {
        let frame_float = if self.duration > 0.0 { (time / self.duration) * (self.num_frames as f32 - 1.0) } else { 0.0 };
        let frame = if frame_float <= 0.0 || frame_float.is_nan() { 0 } else { frame_float as i64 };
        self.block_and_time(frame, frame_float - frame as f32).0
    }

    /// The 4 mask bytes of each track in a block: packed quantization types, translation, rotation, scale masks.
    pub fn block_masks(&self, block: usize) -> Result<Vec<[u8; 4]>> {
        let off = *self.block_offsets.get(block).ok_or_else(|| FormatError::invalid(F, format!("block {block} out of range")))? as usize;
        let r = Rd { d: &self.data, pos: 0 };
        let n = self.number_of_transform_tracks.checked_mul(4).ok_or_else(|| FormatError::invalid(F, "track count overflows"))?;
        let m = r.get(off, n)?;
        Ok(m.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect())
    }

    /// Block, block-local time (seconds) and quantized block time of a frame position.
    fn block_and_time(&self, frame: i64, delta: f32) -> (usize, f32, u8) {
        let per = self.max_frames_per_block - 1;
        let block = if per > 0 { frame / per } else { 0 }.max(0).min(self.num_blocks - 1).max(0);
        let first = block * per;
        let real_frame = (frame - first) as f32 + delta;
        let block_time = real_frame * self.frame_duration;
        // Rust's `as u8` saturates and maps NaN to 0, as the C# SaturatingU8.
        let qt = ((block_time * self.block_inverse_duration) * (self.max_frames_per_block as f32 - 1.0)) as u8;
        (block as usize, block_time, qt)
    }

    /// Samples every track at `time` seconds (not clamped: the caller decides how to treat times outside the clip).
    pub fn sample(&self, time: f32) -> Result<Vec<TrackSample>> {
        let frame_float = if self.duration > 0.0 { (time / self.duration) * (self.num_frames as f32 - 1.0) } else { 0.0 };
        let frame = if frame_float <= 0.0 || frame_float.is_nan() { 0 } else { frame_float as i64 };
        let delta = frame_float - frame as f32;
        let (block, block_time, qt) = self.block_and_time(frame, delta);
        let off = *self.block_offsets.get(block).ok_or_else(|| FormatError::invalid(F, format!("block {block} has no offset ({} offsets)", self.block_offsets.len())))? as usize;
        let mut data = Rd { d: &self.data, pos: off + (self.mask_and_quantization_size & 0x7fff_ffff) as usize };
        let mut mask = Rd { d: &self.data, pos: off };
        let mut out = Vec::with_capacity(self.number_of_transform_tracks.min(self.data.len() / 4 + 1));
        for _ in 0..self.number_of_transform_tracks {
            let packed = mask.u8()?;
            let (tq, rq, sq) = (packed & 0x03, RotationQuantization::from_raw((packed >> 2) & 0x0f)?, (packed >> 6) & 0x03);
            let tm = mask.u8()?;
            let t = if tm != 0 { read_nurbs_curve(tq, &mut data, qt, self.frame_duration, block_time, tm, [0.0; 4])? } else { [0.0; 4] };
            data.align(4);
            let rm = mask.u8()?;
            let rot = read_nurbs_quaternion(rq, &mut data, qt, self.frame_duration, block_time, rm)?;
            data.align(4);
            let sm = mask.u8()?;
            let s = if sm != 0 { read_nurbs_curve(sq, &mut data, qt, self.frame_duration, block_time, sm, [1.0; 4])? } else { [1.0; 4] };
            data.align(4);
            out.push(TrackSample { translation: [t[0], t[1], t[2]], rotation: rot, scale: [s[0], s[1], s[2]] });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn norm(q: [f32; 4]) -> f32 {
        q.iter().map(|v| v * v).sum::<f32>().sqrt()
    }

    #[test]
    fn polar32_is_unit_and_signed() {
        // every 18-bit angle pair with a few w values gives a unit quaternion
        for low in (0u32..0x40000).step_by(97) {
            for high in [0u32, 1, 300, 1023] {
                let q = polar32(&(low | high << 18 | 0b1010 << 28).to_le_bytes());
                assert!((norm(q) - 1.0).abs() < 1e-5, "{low} {high} {q:?}");
                assert!(q[1] <= 0.0 && q[3] <= 0.0 && q[0] >= -1e-6 && q[2] >= -1e-6, "sign bits y and w: {q:?}");
            }
        }
        // high = 1023: w = 0; low = 0: theta = 0, the vector part is +z
        assert_eq!(polar32(&(1023u32 << 18).to_le_bytes()), [0.0, 0.0, 1.0, 0.0]);
        // high = 0: w = 1, vector part scaled to 0
        assert_eq!(polar32(&12345u32.to_le_bytes()), [0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn three_comp48_known_values() {
        // missing index 3 (w): word0 bit15 = 1, word1 bit15 = 1; x = y = z = 16383 -> 0, w = +1
        let d = [0xff, 0xbf, 0xff, 0xbf, 0xff, 0x3f];
        assert_eq!(three_comp48(&d), [0.0, 0.0, 0.0, 1.0]);
        // missing index 0, sign bit set: kept components y, z, w
        let d = [0xff, 0x3f, 0xff, 0x3f, 0xff, 0xbf];
        assert_eq!(three_comp48(&d), [-1.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn three_comp40_known_values() {
        // x = y = z = 2047 (zero), selector 48 (w missing), sign clear -> identity
        let x = 2047u64;
        let bits = x | x << 12 | x << 24 | 3u64 << 36;
        let d = bits.to_le_bytes();
        assert_eq!(three_comp40(&d[..5]), [0.0, 0.0, 0.0, 1.0]);
        let bits = x | x << 12 | x << 24 | 1u64 << 38; // selector 0 (x missing), negative
        assert_eq!(three_comp40(&bits.to_le_bytes()[..5]), [-1.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn bspline_partition_of_unity() {
        // constant control points give the constant back for every degree
        let pts = [[2.0, -1.0, 0.5, 1.0]; 4];
        for p in 1..=3 {
            let u = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0];
            let mid = u[p - 1] + 0.37 * (u[p] - u[p - 1]);
            let r = evaluate(mid, p, &u, &pts);
            for k in 0..4 {
                assert!((r[k] - pts[0][k]).abs() < 1e-5, "p {p} {r:?}");
            }
        }
    }

    #[test]
    fn span_search() {
        let k = [0u8, 0, 0, 0, 5, 10, 15, 15, 15, 15];
        let n = k.len() - 3 - 2; // n + p + 2 knots with p = 3
        assert_eq!(find_span(n, 3, 0, &k).unwrap(), 3);
        assert_eq!(find_span(n, 3, 4, &k).unwrap(), 3);
        assert_eq!(find_span(n, 3, 5, &k).unwrap(), 4);
        assert_eq!(find_span(n, 3, 12, &k).unwrap(), 5);
        assert_eq!(find_span(n, 3, 15, &k).unwrap(), n);
    }

    #[test]
    fn unsupported_codecs_are_typed() {
        let r = Rd { d: &[0; 16], pos: 0 };
        for q in [RotationQuantization::ThreeComp24, RotationQuantization::Straight16] {
            let e = unpack_quaternion(q, &r, 0).unwrap_err();
            assert!(matches!(e, FormatError::Unsupported { .. }) && e.to_string().contains(q.name()), "{e}");
        }
    }

    /// One block, two tracks: track 0 fully static (translation x static, identity rotation POLAR32 static, no scale),
    /// track 1 a degree-1 dynamic translation on y (8-bit), no rotation, static scale z.
    #[test]
    fn synthetic_block() {
        let mut d = Vec::new();
        // masks: track 0
        d.extend([0x00, 0x01, 0x0f, 0x00]);
        // track 1: translation 8-bit, rotation POLAR32, scale 8-bit; t mask dyn y (bit 5), r mask 0, s mask static z
        d.extend([0x00, 0x20, 0x00, 0x04]);
        let mqs = d.len() as u32;
        // track 0 translation: static x = 3.0
        d.extend(3.0f32.to_le_bytes());
        // rotation static POLAR32 identity: low = 0, high = 0 -> value 1? high = 0 -> value = 1 - 0 = 1, xyz * 0
        d.extend(0u32.to_le_bytes());
        // track 1 translation: knots n = 1, p = 1, knots [0, 0, 2, 2]; align 4; min/max y; align 2; 2 control bytes
        d.extend(1u16.to_le_bytes());
        d.push(1);
        d.extend([0, 0, 2, 2]);
        while d.len() % 4 != 0 {
            d.push(0);
        }
        d.extend((-1.0f32).to_le_bytes());
        d.extend(1.0f32.to_le_bytes());
        d.extend([0u8, 255]);
        while d.len() % 4 != 0 {
            d.push(0);
        }
        // track 1 scale: static z = 2.0
        d.extend(2.0f32.to_le_bytes());
        let anim = SplineCompressedAnimation {
            duration: 2.0 / 30.0,
            number_of_transform_tracks: 2,
            num_frames: 3,
            num_blocks: 1,
            max_frames_per_block: 256,
            mask_and_quantization_size: mqs,
            block_inverse_duration: 1.0 / (255.0 / 30.0),
            frame_duration: 1.0 / 30.0,
            block_offsets: vec![0],
            data: d,
        };
        let s0 = anim.sample(0.0).unwrap();
        assert_eq!(s0[0].translation, [3.0, 0.0, 0.0]);
        assert_eq!(s0[0].rotation, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(s0[0].scale, [1.0, 1.0, 1.0]);
        assert_eq!(s0[1].translation, [0.0, -1.0, 0.0]);
        assert_eq!(s0[1].scale, [1.0, 1.0, 2.0]);
        let s1 = anim.sample(1.0 / 30.0).unwrap();
        assert!((s1[1].translation[1] - 0.0).abs() < 1e-5, "{:?}", s1[1]);
        let s2 = anim.sample(2.0 / 30.0).unwrap();
        assert!((s2[1].translation[1] - 1.0).abs() < 1e-5, "{:?}", s2[1]);
        assert_eq!(anim.rotation_quantizations().unwrap(), vec![RotationQuantization::Polar32]);
    }
}
