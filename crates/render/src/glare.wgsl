// The client's glare pass (docs/tech/npc-re/glare-exe.md sections 1, 2, 7, 9), one fullscreen fragment per step. Every size is the
// size of the render target: the source and `sGeometry` at W/2, the bright pass and the first Gauss at W/4, the rest of the
// pyramid at W/8; the taps are read in texels of the texture they sample (`1 / textureDimensions`).
//
//   fs_source : GlareSource.shcd   4 taps of the stored scene (alpha = the glare alpha of the lit passes), a = mean, rgb = a^2
//                                  (no history: o = a, the game's value when `prevWeight` is cut and the fixed-image limit otherwise)
//   fs_geom   : ViewDepth + the two alpha pieces of the `sGeometry` chain (4 steps of 7.3 with `A_prev` = 0)
//   fs_bright : BrightPassFilterUpdate.shcd
//   fs_gauss  : GaussBlur5x5_Linear (VSSampling9 offsets, 7.4)     fs_down : DownScale2x2_Linear (one bilinear tap)
//   fs_bloom_h / fs_bloom_v : BloomBlur_Linear (VSSampling7 offsets, 7.4)
//   fs_merge  : GlareMerge.shcd (the star weight w.y = 0 on the normal path)
//   fs_composite : MergeTextures1 (x 1.0, a copy) + GlareComposite: out = (X, rate = 0), blend ONE / INV_SRC_ALPHA on RGB.

struct GlareU {
    // x: near plane of the camera (reverse-Z infinite projection: view depth = near / depth), y: cMergeWeight.x = EM+0x850,
    // zw unused
    params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> gu: GlareU;
@group(0) @binding(1) var tex_a: texture_2d<f32>;
@group(0) @binding(2) var tex_b: texture_2d<f32>;
@group(0) @binding(3) var smp: sampler;
@group(0) @binding(4) var depth_tex: texture_depth_2d;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) i: u32) -> VOut {
    let c = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: VOut;
    o.pos = vec4<f32>(c * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(c.x, 1.0 - c.y);
    return o;
}

fn inv_size(t: texture_2d<f32>) -> vec2<f32> {
    return 1.0 / vec2<f32>(textureDimensions(t));
}

fn tap(t: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t, smp, uv, 0.0);
}

// The four taps of GlareSource sit at the corners of the 2 x 2 block of the scene under the pixel of the half-size target, a
// half texel from its centre (each bilinear tap then reads one texel). NOT ESTABLISHED: the vertex-shader constants of that piece
// were not read (glare-exe.md section 9); against the blur support (+-40 to +-113 pixels) a 1 to 2 pixel change of the footprint is
// below the resolution of the result.
const SOURCE_TAP: f32 = 0.5;

@fragment
fn fs_source(in: VOut) -> @location(0) vec4<f32> {
    let h = SOURCE_TAP * inv_size(tex_a);
    let a = 0.25 * (tap(tex_a, in.uv + vec2<f32>(-h.x, -h.y)) + tap(tex_a, in.uv + vec2<f32>(h.x, -h.y))
        + tap(tex_a, in.uv + vec2<f32>(-h.x, h.y)) + tap(tex_a, in.uv + vec2<f32>(h.x, h.y)));
    let m = max(a, vec4<f32>(0.0));
    return vec4<f32>(m.rgb * m.rgb, m.a);
}

// sGeometry (7.3): x y = the view depth d coded as 6502.5 gx + 25.5 gy = d, z = 1 - gw0, w = gw. d is the view depth of the nearest
// of the four depths of the block (the half-size depth of the game); gw0 = 1 for the far plane (here: depth 0, no geometry; the
// game's 65000 when the camera has no far flag). tex_a = the scene (alpha = glare alpha after the layers 11, 3, 2, 1 and the
// opaque passes), `gw = A_scene + gw0 A_prev (1 - A_scene)` with `A_prev` = 0.
@fragment
fn fs_geom(in: VOut) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(depth_tex));
    let p0 = (vec2<i32>(in.uv * vec2<f32>(dims)) / 2) * 2;
    var dmax = 0.0;
    for (var k = 0; k < 4; k++) {
        let p = min(p0 + vec2<i32>(k & 1, k >> 1), dims - vec2<i32>(1));
        dmax = max(dmax, textureLoad(depth_tex, p, 0));
    }
    let gw0 = select(0.0, 1.0, dmax <= 0.0);
    let d = select(gu.params.x / dmax, 65000.0, dmax <= 0.0);
    let q = floor(d / 25.5);
    let gx = q / 255.0;
    let gy = (d - 25.5 * q) / 25.5;
    let a_scene = clamp(tap(tex_a, in.uv).a, 0.0, 1.0);
    return vec4<f32>(gx, gy, 1.0 - gw0, a_scene);
}

// BrightPassFilterUpdate (2.2): c = sqrt(t0.rgb) t0.a, w1 = 1 - 1 / (2 + d), w2 = 1 - gw^2, kept when mean(c) >= cBrightPassParam.x.
const BRIGHT_THRESHOLD: f32 = 0.0098039;

@fragment
fn fs_bright(in: VOut) -> @location(0) vec4<f32> {
    let t0 = tap(tex_a, in.uv);
    let g = tap(tex_b, in.uv);
    var c = sqrt(max(t0.rgb, vec3<f32>(0.0))) * t0.a;
    let w1 = 1.0 - 1.0 / (2.0 + 6502.5 * g.x + 25.5 * g.y);
    let w2 = 1.0 - g.w * g.w;
    c = c * w1 * w2;
    let keep = (c.r + c.g + c.b) / 3.0 >= BRIGHT_THRESHOLD;
    return vec4<f32>(select(vec3<f32>(0.0), c, keep), t0.a);
}

// GaussBlur5x5_Linear: nine bilinear taps (7.4), weights 0.162103 / 0.120259 x 4 / 0.089216 x 4
const GAUSS_OFF: f32 = 1.18243;

@fragment
fn fs_gauss(in: VOut) -> @location(0) vec4<f32> {
    let s = inv_size(tex_a) * GAUSS_OFF;
    var o = 0.162103 * tap(tex_a, in.uv);
    o += 0.120259 * (tap(tex_a, in.uv + vec2<f32>(-s.x, 0.0)) + tap(tex_a, in.uv + vec2<f32>(s.x, 0.0))
        + tap(tex_a, in.uv + vec2<f32>(0.0, -s.y)) + tap(tex_a, in.uv + vec2<f32>(0.0, s.y)));
    o += 0.089216 * (tap(tex_a, in.uv + vec2<f32>(-s.x, -s.y)) + tap(tex_a, in.uv + vec2<f32>(s.x, -s.y))
        + tap(tex_a, in.uv + vec2<f32>(-s.x, s.y)) + tap(tex_a, in.uv + vec2<f32>(s.x, s.y)));
    return o;
}

@fragment
fn fs_down(in: VOut) -> @location(0) vec4<f32> {
    return tap(tex_a, in.uv);
}

// BloomBlur_Linear: seven taps (7.4), weights 0.598413 / 0.891054 / 0.275263 / 0.032940 (the pair), no normalisation (gain 2.9969)
fn bloom(uv: vec2<f32>, dir: vec2<f32>) -> vec4<f32> {
    let s = inv_size(tex_a) * dir;
    var o = 0.598413 * tap(tex_a, uv);
    o += 0.891054 * (tap(tex_a, uv + s * 1.40733) + tap(tex_a, uv - s * 1.40733));
    o += 0.275263 * (tap(tex_a, uv + s * 3.29421) + tap(tex_a, uv - s * 3.29421));
    o += 0.032940 * (tap(tex_a, uv + s * 5.20181) + tap(tex_a, uv - s * 5.20181));
    return o;
}

@fragment
fn fs_bloom_h(in: VOut) -> @location(0) vec4<f32> {
    return bloom(in.uv, vec2<f32>(1.0, 0.0));
}

@fragment
fn fs_bloom_v(in: VOut) -> @location(0) vec4<f32> {
    return bloom(in.uv, vec2<f32>(0.0, 1.0));
}

// GlareMerge (2.5): w = (EM+0x850, 0, 10)
@fragment
fn fs_merge(in: VOut) -> @location(0) vec4<f32> {
    let m = gu.params.y * tap(tex_a, in.uv);
    let s = m.r + m.g + m.b;
    let k = clamp(s * 10.0 / 3.0, 0.0, 1.0);
    return vec4<f32>(k * (m.rgb - vec3<f32>(0.5 * s)) + vec3<f32>(0.5 * s), m.a);
}

// MergeTextures1 (x 1.0) then GlareComposite (out.a = glareCompositeRate = 0): the pipeline blends ONE / INV_SRC_ALPHA on RGB
@fragment
fn fs_composite(in: VOut) -> @location(0) vec4<f32> {
    return vec4<f32>(tap(tex_a, in.uv).rgb, 0.0);
}
