// Scaling of the 3D scene to the window: bilinear, or AMD FidelityFX Super Resolution 1 (EASU edge-adaptive spatial
// upsampling, then RCAS robust contrast-adaptive sharpening). docs/tech/perf-decor.md "Échelle de rendu".
//
// The EASU and RCAS functions below are a WGSL port of the scalar float paths FsrEasuCon / FsrEasuTapF / FsrEasuSetF /
// FsrEasuF and FsrRcasCon / FsrRcasF of AMD's ffx_fsr1.h (FidelityFX Super Resolution 1, v1.20210629), with the
// approximation helpers (APrxLoRcpF1, APrxLoRsqF1, APrxMedRcpF1) of its companion ffx_a.h. Formulas and constants are
// AMD's. The port reads the 12 taps with textureGather exactly as the original's FsrEasuRF / GF / BF, and works in the
// perceptual (sRGB) domain the original expects: the scene image is an sRGB texture (the hardware decodes it to linear),
// converted to the sRGB curve on entry and back on exit (the target re-encodes).
//
// Original licence (MIT), required to stay with the code:
//
// FidelityFX Super Resolution Sample
//
// Copyright (c) 2021 Advanced Micro Devices, Inc. All rights reserved.
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files(the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and / or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions :
// The above copyright notice and this permission notice shall be included in
// all copies or substantial portions of the Software.
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
// THE SOFTWARE.

struct Params {
    // x, y = size of the input image; z, w = size of the output (the window)
    size: vec4<f32>,
    // x = RCAS sharpness constant exp2(-stops) (FsrRcasCon), yzw unused
    rcas: vec4<f32>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> params: Params;

// RCAS denoise (FSR_RCAS_DENOISE of the original, off by default there and here: the input is a clean render)
const RCAS_DENOISE: bool = false;
const FSR_RCAS_LIMIT: f32 = 0.25 - (1.0 / 16.0);

struct FsOut {
    @builtin(position) pos: vec4<f32>,
};

@vertex
fn fullscreen(@builtin(vertex_index) i: u32) -> FsOut {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: FsOut;
    o.pos = vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
    return o;
}

// sRGB curve, both ways (the image is stored sRGB; the filter works on the encoded values)
fn to_perc(c: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3<f32>(0.0031308));
}
fn to_lin(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}
fn to_perc4(c: vec4<f32>) -> vec4<f32> {
    return select(1.055 * pow(c, vec4<f32>(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec4<f32>(0.0031308));
}

// What the window's target takes: an sRGB format encodes what is written as linear (params.rcas.y = 1), any other takes
// the encoded value itself
fn out_from_perc(c: vec3<f32>) -> vec3<f32> {
    return select(c, to_lin(c), params.rcas.y > 0.5);
}
fn out_from_lin(c: vec3<f32>) -> vec3<f32> {
    return select(to_perc(c), c, params.rcas.y > 0.5);
}

// ffx_a.h approximations
fn aprx_lo_rcp(a: f32) -> f32 { return bitcast<f32>(0x7ef07ebbu - bitcast<u32>(a)); }
fn aprx_lo_rsq(a: f32) -> f32 { return bitcast<f32>(0x5f347d74u - (bitcast<u32>(a) >> 1u)); }
fn aprx_med_rcp(a: f32) -> f32 {
    let b = bitcast<f32>(0x7ef19fffu - bitcast<u32>(a));
    return b * (-b * a + 2.0);
}

// bilinear: the hardware filter of the sRGB image (filtered in linear light)
@fragment
fn bilinear(in: FsOut) -> @location(0) vec4<f32> {
    let uv = in.pos.xy / params.size.zw;
    return vec4<f32>(out_from_lin(textureSampleLevel(src, samp, uv, 0.0).rgb), 1.0);
}

// FsrEasuTapF
fn easu_tap(aC: ptr<function, vec3<f32>>, aW: ptr<function, f32>, off: vec2<f32>, dir: vec2<f32>, len: vec2<f32>, lob: f32, clp: f32, c: vec3<f32>) {
    // Rotate offset by direction.
    var v: vec2<f32>;
    v.x = (off.x * dir.x) + (off.y * dir.y);
    v.y = (off.x * (-dir.y)) + (off.y * dir.x);
    // Anisotropy.
    v *= len;
    // Compute distance^2.
    var d2 = v.x * v.x + v.y * v.y;
    // Limit to the window as at corner, 2 taps can easily be outside.
    d2 = min(d2, clp);
    // Approximation of lancos2 without sin() or rcp(), or sqrt() to get x.
    var wB = (2.0 / 5.0) * d2 + -1.0;
    var wA = lob * d2 + -1.0;
    wB *= wB;
    wA *= wA;
    wB = (25.0 / 16.0) * wB + -((25.0 / 16.0) - 1.0);
    let w = wB * wA;
    // Do weighted average.
    *aC += c * w;
    *aW += w;
}

// FsrEasuSetF (the bilinear weight w is the one of the quad the call stands for: s t / u v)
fn easu_set(dir: ptr<function, vec2<f32>>, len: ptr<function, f32>, w: f32, lA: f32, lB: f32, lC: f32, lD: f32, lE: f32) {
    // Direction is the '+' diff.
    //    a
    //  b c d
    //    e
    // Then takes magnitude from abs average of both sides of 'c'.
    // Length converts gradient reversal to 0, smoothly to non-reversal at 1, shaped, then adding horz and vert terms.
    let dc = lD - lC;
    let cb = lC - lB;
    var lenX = max(abs(dc), abs(cb));
    lenX = aprx_lo_rcp(lenX);
    let dirX = lD - lB;
    (*dir).x += dirX * w;
    lenX = saturate(abs(dirX) * lenX);
    lenX *= lenX;
    *len += lenX * w;
    // Repeat for the y axis.
    let ec = lE - lC;
    let ca = lC - lA;
    var lenY = max(abs(ec), abs(ca));
    lenY = aprx_lo_rcp(lenY);
    let dirY = lE - lA;
    (*dir).y += dirY * w;
    lenY = saturate(abs(dirY) * lenY);
    lenY *= lenY;
    *len += lenY * w;
}

// FsrEasuF, with the constants of FsrEasuCon (the viewport is the whole input image)
@fragment
fn easu(in: FsOut) -> @location(0) vec4<f32> {
    let in_size = params.size.xy;
    let out_size = params.size.zw;
    // FsrEasuCon
    let con0 = vec4<f32>(in_size.x / out_size.x, in_size.y / out_size.y, 0.5 * in_size.x / out_size.x - 0.5, 0.5 * in_size.y / out_size.y - 0.5);
    let con1 = vec4<f32>(1.0 / in_size.x, 1.0 / in_size.y, 1.0 / in_size.x, -1.0 / in_size.y);
    let con2 = vec4<f32>(-1.0 / in_size.x, 2.0 / in_size.y, 1.0 / in_size.x, 2.0 / in_size.y);
    let con3 = vec4<f32>(0.0 / in_size.x, 4.0 / in_size.y, 0.0, 0.0);

    let ip = floor(in.pos.xy);
    // Get position of 'f'.
    var pp = ip * con0.xy + con0.zw;
    let fp = floor(pp);
    pp -= fp;

    // 12-tap kernel.
    //    b c
    //  e f g h
    //  i j k l
    //    n o
    let p0 = fp * con1.xy + con1.zw;
    // These are from p0 to avoid pulling two constants on pre-Navi hardware.
    let p1 = p0 + con2.xy;
    let p2 = p0 + con2.zw;
    let p3 = p0 + con3.xy;
    let bczzR = to_perc4(textureGather(0, src, samp, p0));
    let bczzG = to_perc4(textureGather(1, src, samp, p0));
    let bczzB = to_perc4(textureGather(2, src, samp, p0));
    let ijfeR = to_perc4(textureGather(0, src, samp, p1));
    let ijfeG = to_perc4(textureGather(1, src, samp, p1));
    let ijfeB = to_perc4(textureGather(2, src, samp, p1));
    let klhgR = to_perc4(textureGather(0, src, samp, p2));
    let klhgG = to_perc4(textureGather(1, src, samp, p2));
    let klhgB = to_perc4(textureGather(2, src, samp, p2));
    let zzonR = to_perc4(textureGather(0, src, samp, p3));
    let zzonG = to_perc4(textureGather(1, src, samp, p3));
    let zzonB = to_perc4(textureGather(2, src, samp, p3));

    // Simplest multi-channel approximate luma possible (luma times 2, in 2 FMA/MAD).
    let bczzL = bczzB * 0.5 + (bczzR * 0.5 + bczzG);
    let ijfeL = ijfeB * 0.5 + (ijfeR * 0.5 + ijfeG);
    let klhgL = klhgB * 0.5 + (klhgR * 0.5 + klhgG);
    let zzonL = zzonB * 0.5 + (zzonR * 0.5 + zzonG);
    // Rename.
    let bL = bczzL.x;
    let cL = bczzL.y;
    let iL = ijfeL.x;
    let jL = ijfeL.y;
    let fL = ijfeL.z;
    let eL = ijfeL.w;
    let kL = klhgL.x;
    let lL = klhgL.y;
    let hL = klhgL.z;
    let gL = klhgL.w;
    let oL = zzonL.z;
    let nL = zzonL.w;
    // Accumulate for bilinear interpolation.
    var dir = vec2<f32>(0.0);
    var len = 0.0;
    easu_set(&dir, &len, (1.0 - pp.x) * (1.0 - pp.y), bL, eL, fL, gL, jL);
    easu_set(&dir, &len, pp.x * (1.0 - pp.y), cL, fL, gL, hL, kL);
    easu_set(&dir, &len, (1.0 - pp.x) * pp.y, fL, iL, jL, kL, nL);
    easu_set(&dir, &len, pp.x * pp.y, gL, jL, kL, lL, oL);
    // Normalize with approximation, and cleanup close to zero.
    let dir2 = dir * dir;
    var dirR = dir2.x + dir2.y;
    let zro = dirR < (1.0 / 32768.0);
    dirR = aprx_lo_rsq(dirR);
    dirR = select(dirR, 1.0, zro);
    dir.x = select(dir.x, 1.0, zro);
    dir *= vec2<f32>(dirR);
    // Transform from {0 to 2} to {0 to 1} range, and shape with square.
    len = len * 0.5;
    len *= len;
    // Stretch kernel {1.0 vert|horz, to sqrt(2.0) on diagonal}.
    let stretch = (dir.x * dir.x + dir.y * dir.y) * aprx_lo_rcp(max(abs(dir.x), abs(dir.y)));
    // Anisotropic length after rotation,
    //  x := 1.0 lerp to 'stretch' on edges
    //  y := 1.0 lerp to 2x on edges
    let len2 = vec2<f32>(1.0 + (stretch - 1.0) * len, 1.0 + -0.5 * len);
    // Based on the amount of 'edge',
    // the window shifts from +/-{sqrt(2.0) to slightly beyond 2.0}.
    let lob = 0.5 + ((1.0 / 4.0 - 0.04) - 0.5) * len;
    // Set distance^2 clipping point to the end of the adjustable window.
    let clp = aprx_lo_rcp(lob);

    // Accumulation mixed with min/max of 4 nearest.
    //    b c
    //  e f g h
    //  i j k l
    //    n o
    let min4 = min(min(min(vec3<f32>(ijfeR.z, ijfeG.z, ijfeB.z), vec3<f32>(klhgR.w, klhgG.w, klhgB.w)), vec3<f32>(ijfeR.y, ijfeG.y, ijfeB.y)),
                   vec3<f32>(klhgR.x, klhgG.x, klhgB.x));
    let max4 = max(max(max(vec3<f32>(ijfeR.z, ijfeG.z, ijfeB.z), vec3<f32>(klhgR.w, klhgG.w, klhgB.w)), vec3<f32>(ijfeR.y, ijfeG.y, ijfeB.y)),
                   vec3<f32>(klhgR.x, klhgG.x, klhgB.x));
    // Accumulation.
    var aC = vec3<f32>(0.0);
    var aW = 0.0;
    easu_tap(&aC, &aW, vec2<f32>(0.0, -1.0) - pp, dir, len2, lob, clp, vec3<f32>(bczzR.x, bczzG.x, bczzB.x)); // b
    easu_tap(&aC, &aW, vec2<f32>(1.0, -1.0) - pp, dir, len2, lob, clp, vec3<f32>(bczzR.y, bczzG.y, bczzB.y)); // c
    easu_tap(&aC, &aW, vec2<f32>(-1.0, 1.0) - pp, dir, len2, lob, clp, vec3<f32>(ijfeR.x, ijfeG.x, ijfeB.x)); // i
    easu_tap(&aC, &aW, vec2<f32>(0.0, 1.0) - pp, dir, len2, lob, clp, vec3<f32>(ijfeR.y, ijfeG.y, ijfeB.y)); // j
    easu_tap(&aC, &aW, vec2<f32>(0.0, 0.0) - pp, dir, len2, lob, clp, vec3<f32>(ijfeR.z, ijfeG.z, ijfeB.z)); // f
    easu_tap(&aC, &aW, vec2<f32>(-1.0, 0.0) - pp, dir, len2, lob, clp, vec3<f32>(ijfeR.w, ijfeG.w, ijfeB.w)); // e
    easu_tap(&aC, &aW, vec2<f32>(1.0, 1.0) - pp, dir, len2, lob, clp, vec3<f32>(klhgR.x, klhgG.x, klhgB.x)); // k
    easu_tap(&aC, &aW, vec2<f32>(2.0, 1.0) - pp, dir, len2, lob, clp, vec3<f32>(klhgR.y, klhgG.y, klhgB.y)); // l
    easu_tap(&aC, &aW, vec2<f32>(2.0, 0.0) - pp, dir, len2, lob, clp, vec3<f32>(klhgR.z, klhgG.z, klhgB.z)); // h
    easu_tap(&aC, &aW, vec2<f32>(1.0, 0.0) - pp, dir, len2, lob, clp, vec3<f32>(klhgR.w, klhgG.w, klhgB.w)); // g
    easu_tap(&aC, &aW, vec2<f32>(1.0, 2.0) - pp, dir, len2, lob, clp, vec3<f32>(zzonR.z, zzonG.z, zzonB.z)); // o
    easu_tap(&aC, &aW, vec2<f32>(0.0, 2.0) - pp, dir, len2, lob, clp, vec3<f32>(zzonR.w, zzonG.w, zzonB.w)); // n
    // Normalize and dering.
    let pix = min(max4, max(min4, aC * vec3<f32>(1.0 / aW)));
    return vec4<f32>(out_from_perc(pix), 1.0);
}

// FsrRcasLoadF: the edge-clamped load of a texel, in the perceptual domain (RCAS reads the target's own format)
fn rcas_load(p: vec2<i32>) -> vec3<f32> {
    let dim = vec2<i32>(textureDimensions(src));
    let raw = textureLoad(src, clamp(p, vec2<i32>(0), dim - vec2<i32>(1)), 0).rgb;
    return select(raw, to_perc(raw), params.rcas.y > 0.5);
}

// FsrRcasF
@fragment
fn rcas(in: FsOut) -> @location(0) vec4<f32> {
    // Algorithm uses minimal 3x3 pixel neighborhood.
    //    b
    //  d e f
    //    h
    let sp = vec2<i32>(floor(in.pos.xy));
    let b = rcas_load(sp + vec2<i32>(0, -1));
    let d = rcas_load(sp + vec2<i32>(-1, 0));
    let e = rcas_load(sp);
    let f = rcas_load(sp + vec2<i32>(1, 0));
    let h = rcas_load(sp + vec2<i32>(0, 1));
    // Luma times 2.
    let bL = b.b * 0.5 + (b.r * 0.5 + b.g);
    let dL = d.b * 0.5 + (d.r * 0.5 + d.g);
    let eL = e.b * 0.5 + (e.r * 0.5 + e.g);
    let fL = f.b * 0.5 + (f.r * 0.5 + f.g);
    let hL = h.b * 0.5 + (h.r * 0.5 + h.g);
    // Noise detection.
    var nz = 0.25 * bL + 0.25 * dL + 0.25 * fL + 0.25 * hL - eL;
    nz = saturate(abs(nz) * aprx_med_rcp(max(max(max(bL, dL), eL), max(fL, hL)) - min(min(min(bL, dL), eL), min(fL, hL))));
    nz = -0.5 * nz + 1.0;
    // Min and max of ring.
    let mn4 = min(min(min(b, d), f), h);
    let mx4 = max(max(max(b, d), f), h);
    // Immediate constants for peak range.
    let peakC = vec2<f32>(1.0, -1.0 * 4.0);
    // Limiters, these need to be high precision RCPs.
    let hitMin = min(mn4, e) / (4.0 * mx4);
    let hitMax = (peakC.x - max(mx4, e)) / (4.0 * mn4 + peakC.y);
    let lobeRGB = max(-hitMin, hitMax);
    var lobe = max(-FSR_RCAS_LIMIT, min(max(max(lobeRGB.r, lobeRGB.g), lobeRGB.b), 0.0)) * params.rcas.x;
    // Apply noise removal.
    if (RCAS_DENOISE) {
        lobe *= nz;
    }
    // Resolve, which needs the medium precision rcp approximation to avoid visible tonality changes.
    let rcpL = aprx_med_rcp(4.0 * lobe + 1.0);
    let pix = (lobe * b + lobe * d + lobe * h + lobe * f + e) * rcpL;
    return vec4<f32>(out_from_perc(pix), 1.0);
}
