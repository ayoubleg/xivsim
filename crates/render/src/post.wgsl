// The game's post chain around the effect passes (unit constbuf/post_chain_order_and_effect_brightness.md,
// post_chain_bloom_parts_and_adaptation.md, envb_active_entry_tea.md):
//   encode   : Bevy's lit scene (linear HDR) -> the game's stored "gamma 2" value sqrt(linear); alpha 0
//   (effects layers 7..0 are drawn here by vfx.wgsl)
//   measure / adapt : harmonic-mean luminance Lh of the decoded image, AdaptLum step -> A
//   tonemap  : c = (g * cCommon.y)^2, G(L), out = sqrt(c G), then written as linear so that the sRGB swapchain shows
//              `out` itself (the game shows its 8-bit stored value as is).

struct Post {
    // k0 rate, key = k1^2, k2 min, k3 max (ENVB kind 9 of the active entry)
    env_a: vec4<f32>,
    // k4 (lerp factor), k5 (strength), cCommonTexParam.y, dt (seconds of this frame)
    env_b: vec4<f32>,
    // image size in pixels, number of measure groups (x, y)
    size: vec4<u32>,
    // x > 0: A forced to this value (viewer option, like the sim's `--xadapt=`), yzw unused
    extra: vec4<f32>,
    // ENVB kind 10 colour filter words: x = LUT curve p1 (s2), y = Sat (s5), z = Fade (s6), w = Contrast (s7); all 0 =
    // stage off
    cfilter: vec4<f32>,
    // Tint stage of the same key: rgb = colour (s8..s10), w = strength (s11); w = 0 = identity
    ctint: vec4<f32>,
};

struct Adapt {
    // x = A, y = valid (0 before the first measurement), z = Lh, w = mean of 1 / (lum + 0.1)
    a: vec4<f32>,
};

@group(0) @binding(0) var<uniform> post: Post;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var<storage, read_write> adapt: Adapt;
@group(0) @binding(3) var<storage, read_write> partial: array<vec2<f32>>;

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

// ENCODE: the opaque scene enters the stored domain (stored = sqrt(linear), post_chain section 4; bg_composite
// o0.xyz = sqrt(colour) x 1.0, reverse33 Q1 1.3). The alpha is what the opaque passes wrote: the glare ratio of the lit passes of
// `character` / `characterlegacy` (xiv_model.wesl), 0 for every other family (docs/tech/npc-re/glare-exe.md section 9) and for the
// clear (alpha 0). Bevy's scene stores it inverted (1 - alpha): what writes no glare alpha leaves 1.
@fragment
fn encode(in: FsOut) -> @location(0) vec4<f32> {
    let c = textureLoad(src, vec2<i32>(in.pos.xy), 0);
    return vec4<f32>(sqrt(max(c.rgb, vec3<f32>(0.0))), 1.0 - clamp(c.a, 0.0, 1.0));
}

fn decoded_lum(g: vec3<f32>) -> f32 {
    let c = max(g, vec3<f32>(0.0)) * post.env_b.z;
    let c2 = c * c;
    return dot(c2, vec3<f32>(0.29891, 0.58661, 0.11448));
}

var<workgroup> wsum: array<f32, 256>;

// MeasureLumInitial / Iterative (envb_active_entry_tea.md section 5): mean of 1 / (lum(c) + 0.1) over every pixel.
// Pass 1: one 16 x 16 group per 32 x 32 tile (2 x 2 pixels per thread), partial sums.
@compute @workgroup_size(16, 16, 1)
fn measure(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) li: u32,
           @builtin(local_invocation_id) lid: vec3<u32>) {
    var acc = 0.0;
    var n = 0.0;
    for (var k = 0u; k < 4u; k++) {
        let p = vec2<u32>(wg.x * 32u + lid.x * 2u + (k & 1u), wg.y * 32u + lid.y * 2u + (k >> 1u));
        if (p.x < post.size.x && p.y < post.size.y) {
            let g = textureLoad(src, vec2<i32>(p), 0).rgb;
            acc += 1.0 / (decoded_lum(g) + 0.1);
            n += 1.0;
        }
    }
    wsum[li] = acc;
    workgroupBarrier();
    var stride = 128u;
    loop {
        if (stride == 0u) { break; }
        if (li < stride) {
            wsum[li] += wsum[li + stride];
        }
        workgroupBarrier();
        stride = stride >> 1u;
    }
    // pixel count of the tile
    let x0 = wg.x * 32u;
    let y0 = wg.y * 32u;
    let cnt = f32(min(32u, post.size.x - x0) * min(32u, post.size.y - y0));
    if (li == 0u) {
        partial[wg.y * post.size.z + wg.x] = vec2<f32>(wsum[0], cnt);
    }
}

var<workgroup> wcnt: array<f32, 256>;

// MeasureLumFinal + AdaptLum (envb_active_entry_tea.md section 5; xiv_vfx_engine.gd:5450-5461):
//   Lh = max(1 / max(mean, 0.001) - 0.1, 0)
//   z  = 1 - 0.98^(30 dt k0)   (z = 1 when dt <= 0 or before the first measurement: steady state)
//   A  = clamp(key / (key/A + (Lh - key/A) z), min, max)
@compute @workgroup_size(256, 1, 1)
fn adapt_step(@builtin(local_invocation_index) li: u32) {
    let total = post.size.z * post.size.w;
    var s = 0.0;
    var c = 0.0;
    for (var i = li; i < total; i += 256u) {
        s += partial[i].x;
        c += partial[i].y;
    }
    wsum[li] = s;
    wcnt[li] = c;
    workgroupBarrier();
    var stride = 128u;
    loop {
        if (stride == 0u) { break; }
        if (li < stride) {
            wsum[li] += wsum[li + stride];
            wcnt[li] += wcnt[li + stride];
        }
        workgroupBarrier();
        stride = stride >> 1u;
    }
    if (li == 0u) {
        let mean = wsum[0] / max(wcnt[0], 1.0);
        let lh = max(1.0 / max(mean, 0.001) - 0.1, 0.0);
        let key = post.env_a.y;
        let dt = post.env_b.w;
        var z = 1.0;
        if (dt > 0.0 && adapt.a.y > 0.5) {
            z = 1.0 - pow(0.98, 30.0 * dt * post.env_a.x);
        }
        let a_prev = select(1.0, adapt.a.x, adapt.a.y > 0.5);
        let kp = key / a_prev;
        var a_new = clamp(key / max(kp + (lh - kp) * z, 0.0001), post.env_a.z, post.env_a.w);
        if (post.extra.x > 0.0) {
            a_new = post.extra.x;
        }
        adapt.a = vec4<f32>(a_new, 1.0, lh, mean);
    }
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

// ColorFilter_DarkBlend with the ENVB kind 10 words of the active entry (unit
// constbuf/post_chain_colour_filter_and_pixel_order.md sections 1-3), on the gamma-2 encoded image after the tone map:
//   l = LUT(c) per channel (256-entry LUT, levels black 0 / white 1 = identity, curve y = x + (sqrt(0.5 - (x - 0.5)^2)
//       - 0.5) s2; the LUT input is clamped to [0, 1]: clamp addressing ASSUMED, the sampler was not read)
//   g = cFilter . (l, 1) with cFilter = Hue(0) Sat(s5) Fade(s6) Contrast(s7) (the other factories are identity in TEA)
//   dark weight 0 for every TEA entry (cDarkFilterParam = 0), cLutParam.z = 1: out = g
fn colour_filter(c: vec3<f32>) -> vec3<f32> {
    let f = post.cfilter;
    if (all(f == vec4<f32>(0.0)) && post.ctint.w == 0.0) {
        return c;
    }
    var x = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let d = x - vec3<f32>(0.5);
    x = clamp(x + (sqrt(max(vec3<f32>(0.5) - d * d, vec3<f32>(0.0))) - vec3<f32>(0.5)) * f.x, vec3<f32>(0.0), vec3<f32>(1.0));
    // Sat(s): g = s <= 0 ? -s : 1 - 1 / (1.001 - s); out = c - g (c - mean(c))
    let gs = select(1.0 - 1.0 / (1.001 - f.y), -f.y, f.y <= 0.0);
    let m = (x.r + x.g + x.b) / 3.0;
    x = x - gs * (x - vec3<f32>(m));
    // Fade(p): out = c (1 - |p|) + max(p, 0)
    x = x * (1.0 - abs(f.z)) + vec3<f32>(max(f.z, 0.0));
    // Contrast(p): p > 0: (c - 0.5) / max(1 - p, 0.001) + 0.5 ; p <= 0: (c - 0.5)(1 + p) + 0.5
    if (f.w > 0.0) {
        x = (x - vec3<f32>(0.5)) / max(1.0 - f.w, 0.001) + vec3<f32>(0.5);
    } else {
        x = (x - vec3<f32>(0.5)) * (1.0 + f.w) + vec3<f32>(0.5);
    }
    // Tint(col, k), the factory after Contrast in the composer 1400669a0 (factory 140345af0, tools/re/work/r20_h.c:
    // M[0] = M[5] = M[10] += 1 - k, column j = k col_j on its three rows, no translation):
    //   out = c (1 - k) + k col (r + g + b)
    let k = post.ctint.w;
    x = x * (1.0 - k) + post.ctint.rgb * (k * (x.r + x.g + x.b));
    return x;
}

// ToneMapping (ToneMapLut.shcd decoded; envb_active_entry_tea.md section 5, e = ToneMapScale = 1):
//   c = (max(g, 0) * cCommon.y)^2 ; L = dot(c, (0.29891, 0.58661, 0.11448)) clamped to [0.001, 1]
//   Y = max(1 - (1 - L)^A, 0.001 A) ; G = 1 + k5 (lerp(A, Y / L, k4) - 1) ; out = sqrt(c G)
// then the colour filter (above; the target is FP16 until the last stage, so the filter sees the unclamped value).
// The final 8-bit stage clamps to [0, 1] (post_chain_bloom_parts section 3). The game presents `out` as is; Bevy's
// swapchain is sRGB, so the linear value whose sRGB encoding is `out` is written.
@fragment
fn tonemap(in: FsOut) -> @location(0) vec4<f32> {
    let g = textureLoad(src, vec2<i32>(in.pos.xy), 0).rgb;
    let a = adapt.a.x;
    let c0 = max(g, vec3<f32>(0.0)) * post.env_b.z;
    let c = c0 * c0;
    let l = clamp(dot(c, vec3<f32>(0.29891, 0.58661, 0.11448)), 0.001, 1.0);
    let y = max(1.0 - pow(max(1.0 - l, 0.0), a), 0.001 * a);
    let gain = 1.0 + post.env_b.y * (mix(a, y / l, post.env_b.x) - 1.0);
    let t = colour_filter(sqrt(max(c * gain, vec3<f32>(0.0))));
    let o = clamp(t, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(srgb_to_linear(o), 1.0);
}
