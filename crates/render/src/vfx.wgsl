// Apricot (game VFX) pixel pipeline, the variants the spike set uses, drawn into the scene target in the game's stored
// "gamma 2" domain BEFORE bloom and tone map (unit constbuf/post_chain_order_and_effect_brightness.md sections 2, 4, 6).
//
// Transcribed from the strict + new-pipeline path of xiv_vfx_shaders.gd (HEAD template, :22-335) and
// the project's notes on the Apricot pipeline order (steps 1-10), WITHOUT the Godot workarounds (overlay premultiplication, transmittance
// layers, S pass, emulated samplers, sRGB round trips): blend factors are real hardware factors, address modes real
// samplers, textures raw values. One shader for every particle class; per-draw switches come from the DrawData record
// (frame.rs `GpuDraw`) indexed by instance_index. Decal boxes use the `fragment_decal` entry point (explicit LOD 1.0).

struct View {
    // engine space (left-handed, yalm) -> clip (Bevy reverse-Z); = clip_from_world x mirror(z)
    clip_from_engine: mat4x4<f32>,
    // clip -> engine space
    engine_from_clip: mat4x4<f32>,
    // xyz = camera eye in engine space
    eye: vec4<f32>,
    // xy = viewport size in pixels, z = k5 of the active ENVB entry (g_ToneMapParameter.x), w = near plane (reverse-Z
    // infinite projection: clip z = near, ndc z = near / view depth)
    misc: vec4<f32>,
};

struct DrawData {
    world: mat4x4<f32>,
    inv_world: mat4x4<f32>,
    color: vec4<f32>,
    uv: array<vec4<f32>, 8>,
    layer: array<vec4<i32>, 4>,
    lod_bias: vec4<f32>,
    fres_c1: vec4<f32>,
    fres_c2: vec4<f32>,
    // soft range, depth-offset bias, fresnel power (<= 0 off), bATM
    params: vec4<f32>,
    // DecalRing: wid_eff, box scale, fan half angle. w: particle camera fade distance.
    ring: vec4<f32>,
    // x: FinalColor key (0 NoneControl, 1 ModulateAlpha, 2 LerpWhite); y: bit0 decal, bit1 ring, bit2 ring polar UV
    // z: palette enabled; w: decal receiver mask (level, water; zero for unfiltered).
    mode: vec4<u32>,
    // TD UV rows, then (strength, TD LOD bias, TP offset, TP derivative multiplier).
    td_uv: array<vec4<f32>, 2>,
    td: vec4<f32>,
};

struct Adapt {
    // x = adapted luminance A of the previous frame (AdaptLum), yzw unused
    a: vec4<f32>,
};

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var<storage, read> draws: array<DrawData>;
@group(0) @binding(2) var<storage, read> adapt: Adapt;
@group(0) @binding(3) var scene_depth: texture_depth_2d;
@group(0) @binding(4) var level_depth: texture_depth_2d;
@group(0) @binding(5) var opaque_depth: texture_depth_2d;

@group(1) @binding(0) var tex0: texture_2d<f32>;
@group(1) @binding(1) var smp0: sampler;
@group(1) @binding(2) var tex1: texture_2d<f32>;
@group(1) @binding(3) var smp1: sampler;
@group(1) @binding(4) var tex2: texture_2d<f32>;
@group(1) @binding(5) var smp2: sampler;
@group(1) @binding(6) var tex3: texture_2d<f32>;
@group(1) @binding(7) var smp3: sampler;
@group(1) @binding(8) var tex_td: texture_2d<f32>;
@group(1) @binding(9) var smp_td: sampler;
@group(1) @binding(10) var tex_tp: texture_2d<f32>;
@group(1) @binding(11) var smp_tp: sampler;

struct VsIn {
    @builtin(instance_index) instance: u32,
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) col: vec4<f32>,
    // Model UV sets 2..4 (stored f16, centred on 0 like the file): (uv2, uv3), uv4. Zero on the other geometry.
    @location(4) uv_b: vec4<f32>,
    @location(5) uv_c: vec2<f32>,
    @location(6) draw_offset: u32,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tc0: vec2<f32>,
    @location(3) col: vec4<f32>,
    @location(4) @interpolate(flat) draw: u32,
    @location(5) tc1: vec2<f32>,
    @location(6) tc2: vec2<f32>,
    @location(7) tc3: vec2<f32>,
    @location(8) td: vec2<f32>,
};

@vertex
fn vertex(in: VsIn) -> VsOut {
    // Static geometry is instanced, dynamic geometry carries the record
    // per vertex. Either way a fragment uses its original particle data.
    let draw = in.instance + in.draw_offset;
    let d = draws[draw];
    let wp = d.world * vec4<f32>(in.pos, 1.0);
    var p = view.clip_from_engine * wp;
    // DEPTH OFFSET (unit sort/1403e3740, apricot_powder/vs_*.asm: z_clip' = min(w, z_clip + bias / w)): "a view-space depth
    // bias towards the camera" (apricot_engine.md). The game's clip z depends on its own projection, which the files do
    // not give; this camera's is `z_clip = near` (misc.w), so the same formula would shift by bias / near yalm (30 yalm for
    // a 0.3 offset at the 0.1 near) and the sprites would leave their surface. The bias is applied as the distance it
    // names: view depth w -> w - bias, never past the near plane. `frame::biased_clip_z` is the CPU twin (tested).
    if (d.params.y != 0.0 && p.w > 0.0) {
        p.z = view.misc.w * p.w / max(p.w - d.params.y, view.misc.w);
    }
    var out: VsOut;
    out.clip = p;
    out.world_pos = wp.xyz;
    // Normal: the game's apricot_model vertex shaders (all 46, e.g. vs_0 `mad o3.xyz, r0.zzzz, cb2[2]..` on `v1 - 0.5`)
    // rotate it by rows 0..2 of g_VS_PerInstanceParameters.WorldMatrix, the same matrix as the position, scale included:
    // NOT the inverse transpose. The pixel shader only normalises it. docs/tech/vfx-fresnel.md.
    let w3 = mat3x3<f32>(d.world[0].xyz, d.world[1].xyz, d.world[2].xyz);
    out.normal = w3 * in.normal;
    // The per-layer affine map commutes with perspective interpolation.
    // Keep texture displacement, derivatives and palette lookup per pixel.
    // Projected decals derive their coordinates from scene depth instead.
    if (LAYERS > 0u) { out.tc0 = uv_xf(d, 0u, layer_uv(d, 0u, in)); }
    if (LAYERS > 1u) { out.tc1 = uv_xf(d, 1u, layer_uv(d, 1u, in)); }
    if (LAYERS > 2u) { out.tc2 = uv_xf(d, 2u, layer_uv(d, 2u, in)); }
    if (LAYERS > 3u) { out.tc3 = uv_xf(d, 3u, layer_uv(d, 3u, in)); }
    if (HAS_TD) { out.td = td_xf(d, in.uv); }
    out.col = in.col;
    out.draw = draw;
    return out;
}

fn pixel_ndc(pixel: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(pixel.x / view.misc.x * 2.0 - 1.0, 1.0 - pixel.y / view.misc.y * 2.0);
}

fn point_at_depth(ndc: vec2<f32>, depth: f32) -> vec3<f32> {
    let h = view.engine_from_clip * vec4<f32>(ndc, depth, 1.0);
    return h.xyz / h.w;
}

// Both buffers contain the same reverse-Z depth on visible level geometry.
// A closer opaque model replaces that depth in the main pass only.
fn decal_receiver(pixel: vec2<i32>, depth: f32) -> u32 {
    // Water replaces an opaque pixel in the transparent pass (R32 stencil 0x40).
    if (depth > textureLoad(opaque_depth, pixel, 0)) {
        return 2u;
    }
    return select(1u, 0u, depth > textureLoad(level_depth, pixel, 0));
}

// unit uvset/1403e3d00: U = a S0 + b S1 + S3, V = a S4 + b S5 + S7 with (a, b) = uv - 0.5
fn uv_xf(d: DrawData, i: u32, uv: vec2<f32>) -> vec2<f32> {
    let a = uv - vec2<f32>(0.5);
    let r0 = d.uv[2u * i];
    let r1 = d.uv[2u * i + 1u];
    return vec2<f32>(a.x * r0.x + a.y * r0.y + r0.z, a.x * r1.x + a.y * r1.y + r1.z);
}

// Vertex UV set read by layer i (layer.w = the TC number 0..3 of the layer on a Model, 0 elsewhere). The game's pixel
// shaders read TC1 from uv1, TC2 from uv2, TC3 from uv3, TC4 from uv4 (apricot_model ps_1102: v2.xy, v2.zw, v3.xy;
// ps_1024: TC1 v2.xy, TC4 v3.zw), whatever the other layers; the layer's UvSN only picks its transform.
fn layer_uv(d: DrawData, i: u32, in: VsIn) -> vec2<f32> {
    switch d.layer[i].w {
        case 1: { return in.uv_b.xy + vec2<f32>(0.5); }
        case 2: { return in.uv_b.zw + vec2<f32>(0.5); }
        case 3: { return in.uv_c + vec2<f32>(0.5); }
        default: { return in.uv; }
    }
}

// TD slot UV (same transform form as uv_xf, its own UV set)
fn td_xf(d: DrawData, uv: vec2<f32>) -> vec2<f32> {
    let a = uv - vec2<f32>(0.5);
    return vec2<f32>(a.x * d.td_uv[0].x + a.y * d.td_uv[0].y + d.td_uv[0].z, a.x * d.td_uv[1].x + a.y * d.td_uv[1].y + d.td_uv[1].z);
}

// Distortion offset of layer i (unit constbuf/td_distortion_and_default_textures section 1: apricot_shape ps_1213 /
// ps_1757 `uv(TC1) += (TD.xy - 0.5) * strength`; apricot_model ps_104 the same on TC1 and TC2 after their transforms).
// `off` = (TD.xy - 0.5) * strength, 0 when the draw has no TD; layer flag bit3 = this layer is displaced.
fn displaced(d: DrawData, i: u32, q: vec2<f32>, off: vec2<f32>) -> vec2<f32> {
    if ((d.layer[i].x & 8) != 0) {
        return q + off;
    }
    return q;
}

// TC2..TC4 colour combine by TCCT: 0 multiply, 1 add, 2 subtract, 3 max, 4 min (xiv_vfx_shaders.gd:120-126)
fn comb_c(c: vec3<f32>, t: vec3<f32>, m: i32) -> vec3<f32> {
    switch m {
        case 1: { return c + t; }
        case 2: { return c - t; }
        case 3: { return max(c, t); }
        case 4: { return min(c, t); }
        default: { return c * t; }
    }
}

// TCAT: 0 multiply, 1 max, 2 min, 3 none (xiv_vfx_shaders.gd:128-133)
fn comb_a(a: f32, t: f32, m: i32) -> f32 {
    switch m {
        case 1: { return max(a, t); }
        case 2: { return min(a, t); }
        case 3: { return a; }
        default: { return a * t; }
    }
}

// apricot_pipeline.md order 2-4 (game pipeline of xiv_vfx_shaders.gd:426-434): colour-to-alpha = white rgb and
// luminance alpha (0.298912, 0.586611, 0.114478); TC1 = lerp(1, tex, weight); TC2..4 combined (TCCT 5 = alpha only).
fn apply_layer(st: ptr<function, vec4<f32>>, cfg: vec4<i32>, t_in: vec4<f32>) {
    if ((cfg.x & 1) == 0) {
        return;
    }
    var t = t_in;
    if ((cfg.x & 4) != 0) {
        t = vec4<f32>(1.0, 1.0, 1.0, dot(t.rgb, vec3<f32>(0.298912, 0.586611, 0.114478)));
    }
    var s = *st;
    if ((cfg.x & 2) != 0) {
        s = vec4<f32>(mix(vec3<f32>(1.0), t.rgb, f32(cfg.y)), mix(1.0, t.a, f32(cfg.z)));
    } else {
        if (cfg.y != 5) {
            s = vec4<f32>(comb_c(s.rgb, t.rgb, cfg.y), s.a);
        }
        s.a = comb_a(s.a, t.a, cfg.z);
    }
    *st = s;
}

struct Prep {
    buv: vec2<f32>,
    // 1 = keep, 0 = discard at the end
    keep: f32,
    fade: f32,
};

// Decal / DecalRing box projected on the scene depth (unit decal/apricot_decal_ps_family.md section 4,
// decalring/apricot_decal_ring_ps100_polar_uv.md; xiv_vfx_shaders.gd:551-560, :172-201): local scene point in the
// drawn box, discard outside [-0.5, 0.5]^3; PS position = local x (box, 1, box).
fn decal_prep(d: DrawData, clip: vec4<f32>) -> Prep {
    var buv: vec2<f32>;
    var keep = 1.0;
    let pixel = vec2<i32>(clip.xy);
    let depth = textureLoad(scene_depth, pixel, 0);
    if (d.mode.w != 0u && (d.mode.w & decal_receiver(pixel, depth)) == 0u) {
        keep = 0.0;
    }
    let sp = point_at_depth(pixel_ndc(clip.xy), depth);
    let lp = (d.inv_world * vec4<f32>(sp, 1.0)).xyz;
    if (any(abs(lp) > vec3<f32>(0.5))) {
        keep = 0.0;
    }
    let pp = lp * vec3<f32>(d.ring.y, 1.0, d.ring.y);
    let pc = pp.xz;
    if ((d.mode.y & 2u) != 0u) {
        let w = d.ring.x;
        let rr = length(pc);
        if (rr > 0.5 + w || rr < 0.5 - w) {
            keep = 0.0;
        }
        if ((d.mode.y & 4u) != 0u) {
            // ps_100: ratio = (r - (0.5 - w)) / (2 w); base (u, v) = (0.5 - ratio, atan2(X, Z) / 2pi) (+ 0.5 for the UV sets)
            let ratio = (rr - (0.5 - w)) / (2.0 * w);
            buv = vec2<f32>(1.0 - ratio, atan2(pc.x, pc.y) / 6.2831853 + 0.5);
        } else {
            buv = vec2<f32>(0.5 - pp.x, 0.5 - pp.z);
        }
        // fan: discard when |angle around +Z| > half angle (unit decalring/decal_ring_cone_width_rf.md)
        if (d.ring.z > 0.0 && abs(atan2(pc.x, pc.y)) > d.ring.z) {
            keep = 0.0;
        }
    } else {
        // decal: uv_in = (-L.x, -L.z), the UV sets act on it (+ 0.5)
        buv = vec2<f32>(0.5 - pp.x, 0.5 - pp.z);
    }
    // ps_100 vertical fade (negative removed by the final saturate)
    return Prep(buv, keep, min((0.5 - abs(pp.y)) * 5.0, 1.0));
}

// Pipeline-creation constants (frame.rs `PipelineKey::layers` / `td`): the colour layers the draw reads (0..4, the
// layers of index >= LAYERS are absent: their flag is clear, `apply_layer` returns before using them) and whether it has
// a TD distortion texture (without one the strength `d.td.x` is 0 and the offset is 0). The generic pipeline is 4 / true.
// The reads of a layer or of the TD slot that the draw does not have are then not made at all, and the results are the
// same: a skipped read only ever fed a value that is not used.
override LAYERS: u32 = 4u;
override HAS_TD: bool = true;
// Only a draw with a TP lookup or the generic fallback needs palette gradients.
override HAS_TP: bool = true;
// Only Model draws with a pair of owner light slots need this variant.
override OWNER_LIGHT: bool = false;

// Particles (everything but the decal boxes). The reads sit under conditions that are pipeline constants, so they are
// uniform control flow for the implicit derivatives; an absent layer is not read (see LAYERS).
@fragment
fn fragment(in: VsOut) -> @location(0) vec4<f32> {
    let d = draws[in.draw];
    var off = vec2<f32>(0.0);
    if (HAS_TD) {
        let td = textureSampleBias(tex_td, smp_td, in.td, d.td.y);
        off = (td.xy - vec2<f32>(0.5)) * d.td.x;
    }
    var t0 = vec4<f32>(1.0);
    var t1 = vec4<f32>(1.0);
    var t2 = vec4<f32>(1.0);
    var t3 = vec4<f32>(1.0);
    if (LAYERS > 0u) {
        t0 = textureSampleBias(tex0, smp0, displaced(d, 0u, in.tc0, off), d.lod_bias.x);
    }
    if (LAYERS > 1u) {
        t1 = textureSampleBias(tex1, smp1, displaced(d, 1u, in.tc1, off), d.lod_bias.y);
    }
    if (LAYERS > 2u) {
        t2 = textureSampleBias(tex2, smp2, displaced(d, 2u, in.tc2, off), d.lod_bias.z);
    }
    if (LAYERS > 3u) {
        t3 = textureSampleBias(tex3, smp3, displaced(d, 3u, in.tc3, off), d.lod_bias.w);
    }
    var first = base_layer(d, t0);
    if (HAS_TP) {
        first = palette(d, first);
    }
    let o = finish(in, d, first, t1, t2, t3, 1.0);
    if (o.a < 0.0) {
        discard;
    }
    return o;
}

struct DecalSamples {
    t0: vec4<f32>,
    t1: vec4<f32>,
    t2: vec4<f32>,
    t3: vec4<f32>,
}

// All decal reads have an explicit LOD (apricot_decal_ps_family.md section 4).
fn sample_decal(d: DrawData, p: Prep) -> DecalSamples {
    // the TD read follows the colour reads of the decal family (LOD 1); the unit does not name its LOD: ASSUMED
    var off = vec2<f32>(0.0);
    if (HAS_TD) {
        let td = textureSampleLevel(tex_td, smp_td, td_xf(d, p.buv), 1.0);
        off = (td.xy - vec2<f32>(0.5)) * d.td.x;
    }
    var t0 = vec4<f32>(1.0);
    var t1 = vec4<f32>(1.0);
    var t2 = vec4<f32>(1.0);
    var t3 = vec4<f32>(1.0);
    if (LAYERS > 0u) {
        t0 = textureSampleLevel(tex0, smp0, displaced(d, 0u, uv_xf(d, 0u, p.buv), off), 1.0);
    }
    if (LAYERS > 1u) {
        t1 = textureSampleLevel(tex1, smp1, displaced(d, 1u, uv_xf(d, 1u, p.buv), off), 1.0);
    }
    if (LAYERS > 2u) {
        t2 = textureSampleLevel(tex2, smp2, displaced(d, 2u, uv_xf(d, 2u, p.buv), off), 1.0);
    }
    if (LAYERS > 3u) {
        t3 = textureSampleLevel(tex3, smp3, displaced(d, 3u, uv_xf(d, 3u, p.buv), off), 1.0);
    }
    return DecalSamples(t0, t1, t2, t3);
}

@fragment
fn fragment_decal(in: VsOut) -> @location(0) vec4<f32> {
    let d = draws[in.draw];
    let p = decal_prep(d, in.clip);
    var t: DecalSamples;
    var first: vec4<f32>;
    if (HAS_TP) {
        // Gradients require uniform control flow, even outside the decal box.
        t = sample_decal(d, p);
        first = palette(d, base_layer(d, t.t0));
        if (p.keep < 0.5) {
            discard;
        }
    } else {
        if (p.keep < 0.5) {
            discard;
        }
        t = sample_decal(d, p);
        first = base_layer(d, t.t0);
    }
    let o = finish(in, d, first, t.t1, t.t2, t.t3, p.fade);
    if (o.a < 0.0) {
        discard;
    }
    return o;
}

fn base_layer(d: DrawData, t0: vec4<f32>) -> vec4<f32> {
    var s = vec4<f32>(1.0);
    if (LAYERS > 0u) {
        apply_layer(&s, d.layer[0], t0);
    }
    return s;
}

fn palette(d: DrawData, first: vec4<f32>) -> vec4<f32> {
    var s = first;
    // apricot_shape PS 1718, apricot_model PS 420. The four samples use
    // the diagonal (q, q) and return the corresponding channel. In particular
    // an opaque edge of TC1 may map to zero opacity on the palette.
    // Take derivatives in uniform control flow. Only paletted draws read TP.
    let q = s + vec4<f32>(d.td.z);
    let dx = dpdx(q) * d.td.w;
    let dy = dpdy(q) * d.td.w;
    if (d.mode.z != 0u) {
        s = vec4<f32>(
            textureSampleGrad(tex_tp, smp_tp, q.xx, dx.xx, dy.xx).r,
            textureSampleGrad(tex_tp, smp_tp, q.yy, dx.yy, dy.yy).g,
            textureSampleGrad(tex_tp, smp_tp, q.zz, dx.zz, dy.zz).b,
            textureSampleGrad(tex_tp, smp_tp, q.ww, dx.ww, dy.ww).a
        );
    }
    return s;
}

// apricot_model PS 110, cb4[3..6]. Position is in the same engine space
// as the fragment. Empty slots have zero colour and zero radius.
fn model_light(p: vec3<f32>, n: vec3<f32>, position: vec3<f32>, rgb_radius: vec4<f32>) -> vec3<f32> {
    let v = position - p;
    let dist = length(v);
    let fade = 1.0 - min(dist / max(rgb_radius.w, 1.0e-6), 1.0);
    let lambert = max(dot(n, v) / max(dist, 1.0e-6), 0.0);
    return rgb_radius.rgb * (fade * fade * lambert);
}

// Layers -> colour -> blend-specific output. Returns alpha -1 for a pixel to discard.
fn finish(in: VsOut, d: DrawData, first: vec4<f32>, t1: vec4<f32>, t2: vec4<f32>, t3: vec4<f32>, fade: f32) -> vec4<f32> {
    var s = first;
    if (LAYERS > 1u) {
        apply_layer(&s, d.layer[1], t1);
    }
    if (LAYERS > 2u) {
        apply_layer(&s, d.layer[2], t2);
    }
    if (LAYERS > 3u) {
        apply_layer(&s, d.layer[3], t3);
    }
    let col = s.rgb;
    var a = s.a * fade;

    // Soft particle (apricot_shape PS 2581, apricot_powder PS 25):
    // fade = min(|scene point - fragment| / SPFR, 1)^2 on the alpha.
    if (d.params.x > 0.0) {
        let scene_z = textureLoad(scene_depth, vec2<i32>(in.clip.xy), 0);
        // Zero reverse-Z depth represents infinity. It contributes no intersection fade.
        if (scene_z > 0.0 && in.clip.z > 0.0) {
            let ndc = pixel_ndc(in.clip.xy);
            let scene = point_at_depth(ndc, scene_z);
            // Fragment position.z is raster depth and already includes the vertex depth offset.
            let particle = point_at_depth(ndc, in.clip.z);
            let sf = min(length(scene - particle) / d.params.x, 1.0);
            a = a * sf * sf;
        }
    }

    // particle colour x vertex colour (Model / LightModel vertex colour, Disc edge colours, Powder / Line items)
    var base = vec4<f32>(col, a) * d.color * in.col;

    // Fresnel (apricot_pipeline.md order 5, unit model/1403ee040): base *= lerp(ColB, ColE, |N.V|^power)
    if (d.params.z > 0.0) {
        let v = normalize(view.eye.xyz - in.world_pos);
        let nrm = normalize(in.normal);
        let f = pow(max(abs(dot(nrm, v)), 0.00001), d.params.z);
        base = base * mix(d.fres_c1, d.fres_c2, f);
    }

    if (OWNER_LIGHT) {
        // A model never needs the inverse decal box. Reuse those four columns
        // without enlarging the per-instance data of any other effect.
        let n = in.normal * inverseSqrt(max(dot(in.normal, in.normal), 1.0e-12));
        let a_light = model_light(in.world_pos, n, d.inv_world[0].xyz, d.inv_world[1]);
        let b_light = model_light(in.world_pos, n, d.inv_world[2].xyz, d.inv_world[3]);
        base = vec4<f32>(base.rgb * max(a_light + b_light, vec3<f32>(0.0)), base.a);
    }

    // order 6-7: max 0, alpha min 1. The colour is NOT capped: the apricot_shape / apricot_model pixel shaders (ref/
    // apricot_shaders/apricot_shape/ps_0.asm, ps_3000.asm, apricot_model/ps_1592.asm) only do `max rgba, 0` and
    // `min a, 1` before `mul rgb, ToneMap.w` / `mov o0`, and apricot_pipeline.md item 6 says "No cap on rgb: it is HDR":
    // an HDR colour (Bri > 1, e.g. the tether chn_water01f (0.78, 1.5, 5.3)) keeps its hue in the FP16 scene target.
    // (post_chain_order_and_effect_brightness.md section 6 `s = saturate(PS)` is the port formula, not the asm.)
    // Decal / DecalRing saturate the ALPHA only (decal/apricot_decal_ps_family.md). ModulateAlpha saturates rgb * a and
    // LerpWhite saturate(rgb) below, as their units say.
    base = max(base, vec4<f32>(0.0));
    base.a = min(base.a, 1.0);
    // A tall beam can cross the eye while its origin is far below. Only
    // attenuate the fragments next to the eye, keeping the rest of the beam.
    if (d.ring.w > 0.0) {
        base.a *= smoothstep(0.5 * d.ring.w, d.ring.w, distance(view.eye.xyz, in.world_pos));
    }
    // alpha test: discard a < 1/255 (order 7)
    if (base.a < 0.003922) {
        return vec4<f32>(0.0, 0.0, 0.0, -1.0);
    }

    var o: vec4<f32>;
    if (d.mode.x == 1u) {
        // ModulateAlpha (Screen, quad_screen_blend_ps_and_size: o0 = saturate(c.a * rgb)); blend ONE, INV_SRC_COLOR
        o = vec4<f32>(clamp(base.rgb * base.a, vec3<f32>(0.0), vec3<f32>(1.0)), base.a);
    } else if (d.mode.x == 2u) {
        // LerpWhite (Multiply, order 10): rgb = lerp(1, saturate(rgb), a); blend ZERO, SRC_COLOR
        o = vec4<f32>(mix(vec3<f32>(1.0), min(base.rgb, vec3<f32>(1.0)), base.a), base.a);
    } else {
        o = base;
    }
    // bATM exposure compensation (section 5.4 / reverse-19): rgb *= (1 + k5 (A - 1))^-0.5 when bATM; A = previous
    // frame's adapted luminance. Not on the Multiply factor (xiv_vfx_shaders.gd:272-275).
    if (d.params.w > 0.5 && d.mode.x != 2u) {
        o = vec4<f32>(o.rgb * pow(max(1.0 + view.misc.z * (adapt.a.x - 1.0), 0.0001), -0.5), o.a);
    }
    return o;
}
