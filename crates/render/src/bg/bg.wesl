// Level (bg) model pixel shader: a first real-time transcription of the game's deferred bg chain
// (bg.shpk G-buffer -> pointlighting / spotlighting accumulation -> bg_composite.shpk), run per pixel in Bevy's opaque
// pass. Bevy's mesh vertex shader feeds it (world position / normal / tangent, UV0). Output: LINEAR scene colour (the
// game stores sqrt(linear); that encode is done after the main pass by xivsim_render's game post chain, or by Bevy's
// tone map when that chain is off) - the same contract as the character shader (xiv_model.wesl).
//
// Sources (project notes on the game's model and effect pipeline):
//   14_level_lights_to_engine.md  light colour (c I)^2, range, A.z = 1/R^2, A.w = 1/RangeRate, u = d^2 A.z (discard
//                                 u > 1), LUT -attenuation.tex at (u, 0), Linear / Quadratic / Cubic, x sat(N.L),
//                                 spot hard cut at cos(theta2 / 2)  (lights.rs does the CPU half)
//   07_light_accumulation.md      the light passes read the G-buffer albedo as rgb^2
//   22_player_lighting_inputs.md  SH ambient amb_c = clamp(dot((N, 1), v_c), 0, S)
//   03_lighting.md                lit-pass composition I_d = Ld + 0.6 amb^2 occ (characterlegacy; ASSUMED for bg)
//   reverse33_glare_lights_loco.md S3.1  emissive E' = tex.d^2 x 0x38A64362; bg_composite colour = D + R + E
//   02_pixel_shaders.md           normal (x, y) = n.rg - 0.5, z = sqrt(max(0.25 - x^2 - y^2, 1e-6)), B = w cross(T, N)
//                                 (characterlegacy / skin convention, ASSUMED for bg.shpk)
// OPEN (docs/design/09-implementation-notes.md "arena"): bg.shpk albedo / normal decoding (only the character shaders
// were read), the specular and reflection terms R of bg_composite (not drawn), vertex colour, shadows, the alpha test
// key, the second texture layer, occlusion (1).

import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_view_bindings::view;

struct BgParams {
    diffuse_mul: vec4<f32>,
    emissive: vec4<f32>,
    flags: vec4<f32>,
};

struct LevelLight {
    pos_range: vec4<f32>,
    color: vec4<f32>,
    axis: vec4<f32>,
    att: vec4<f32>,
};

struct LevelScene {
    sh_r: vec4<f32>,
    sh_g: vec4<f32>,
    sh_b: vec4<f32>,
    misc: vec4<f32>,
    // bg_composite inputs (cb2 / cb3 as the host fills them, see lights.rs `cb2_fill_from_amb`, NOT PROVEN)
    ctl: vec4<f32>,      // x mode (1 = bg_composite, 0 = old), y cube present, z cb2[7].w, w cb2[0].y
    att: vec4<f32>,      // cb2[8]
    refl: vec4<f32>,     // cb2[9]
    bg_amb: vec4<f32>,   // cb3[0]
    vol: array<vec4<f32>, 3>, // cb2[4..6]
    sky: array<vec4<f32>, 3>, // cb2[1..3]
    // light grid (lights.rs `LightGrid`)
    grid_o: vec4<f32>,   // xyz origin, w 1 / cell
    grid_d: vec4<f32>,   // xyz cells per axis, w 1 = grid used
    grid_g: vec4<f32>,   // x offset of the list beyond the grid, y its length, w vec4 offset of the grid words
};

// After the header: 4 vec4 per light (LevelLight), then the grid words (u32 stored as the bits of an f32).
struct LevelLights {
    scene: LevelScene,
    data: array<vec4<f32>>,
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: BgParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var diffuse_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var diffuse_smp: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var normal_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var normal_smp: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var<storage, read> level: LevelLights;
@group(constants::MATERIAL_BIND_GROUP) @binding(6) var att_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(7) var att_smp: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(8) var env_tex: texture_cube<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(9) var env_smp: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(10) var spec_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(11) var spec_smp: sampler;

// `s` = the normal map texel (sampled by the caller in uniform control flow)
fn shading_normal(in: VertexOutput, is_front: bool, s: vec4<f32>) -> vec3<f32> {
    var n = normalize(in.world_normal);
    if !is_front {
        n = -n;
    }
@if(VERTEX_TANGENTS) {
    if params.flags.y > 0.5 {
        let t_raw = in.world_tangent.xyz;
        if dot(t_raw, t_raw) > 1e-10 {
            let t = normalize(t_raw - n * dot(n, t_raw));
            let b = in.world_tangent.w * cross(t, n);
            let x = s.r - 0.5;
            let y = s.g - 0.5;
            let z = sqrt(max(0.25 - x * x - y * y, 1e-6));
            n = normalize(x * t + y * b + z * n);
        }
    }
}
    return n;
}

fn lut(u: f32) -> f32 {
    return textureSampleLevel(att_tex, att_smp, vec2<f32>(u, 0.5), 0.0).r;
}

/// Diffuse light accumulation of the level lights at `p` (LightDiffuse, stored squared colours).
fn level_diffuse(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    let count = u32(level.scene.misc.y);
    if level.scene.grid_d.w > 0.5 && count > 0u {
        // grid: only the lights whose range box overlaps the cell of `p`, in light order (same sum as the full loop)
        let g = (p - level.scene.grid_o.xyz) * level.scene.grid_o.w;
        let dims = level.scene.grid_d.xyz;
        var start = u32(level.scene.grid_g.x);
        var len = u32(level.scene.grid_g.y);
        if all(g >= vec3<f32>(0.0)) && all(g < dims) {
            let c = (u32(g.z) * u32(dims.y) + u32(g.y)) * u32(dims.x) + u32(g.x);
            start = grid_word(2u * c);
            len = grid_word(2u * c + 1u);
        }
        for (var k = 0u; k < len; k = k + 1u) {
            sum = sum + light_diffuse(grid_word(start + k), p, n);
        }
        return sum;
    }
    for (var i = 0u; i < count; i = i + 1u) {
        sum = sum + light_diffuse(i, p, n);
    }
    return sum;
}

/// u32 `k` of the grid words (after the lights).
fn grid_word(k: u32) -> u32 {
    let v = bitcast<vec4<u32>>(level.data[u32(level.scene.grid_g.w) + (k >> 2u)]);
    return v[k & 3u];
}

/// Diffuse contribution of light `i` at `p` (zero when out of range / cone / facing away).
fn light_diffuse(i: u32, p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    var l: LevelLight;
    l.pos_range = level.data[i * 4u];
    l.color = level.data[i * 4u + 1u];
    l.axis = level.data[i * 4u + 2u];
    l.att = level.data[i * 4u + 3u];
    {
        var lv = l.pos_range.xyz - p;
        if l.color.w > 4.5 {
            // linelighting (ps_99 l.248-251): t = sat(dot(B, P - A) cb2[4].x), Q = A + t B, L = Q - P
            // A = pos_range.xyz, B = axis.xyz, cb2[4].x = att.w; the rest (range discard, LUT, Lambert) is shared
            let t = clamp(dot(l.axis.xyz, p - l.pos_range.xyz) * l.att.w, 0.0, 1.0);
            lv = l.pos_range.xyz + t * l.axis.xyz - p;
        }
        let d2 = dot(lv, lv);
        let u = d2 * l.att.z;
        if u > 1.0 || d2 <= 0.0 {
            return vec3<f32>(0.0);
        }
        let d = sqrt(d2);
        let ln = lv / d;
        if l.axis.w > -1.5 && dot(-ln, l.axis.xyz) < l.axis.w {
            return vec3<f32>(0.0);
        }
        let ndl = clamp(dot(n, ln), 0.0, 1.0);
        if ndl <= 0.0 {
            return vec3<f32>(0.0);
        }
        let lu = lut(u);
        var att = 0.0;
        if l.att.x < 0.5 {
            att = lu * l.att.y / d;
        } else if l.att.x < 1.5 {
            att = l.att.y / d2 * lu;
        } else {
            att = l.att.y * lu / (d * d2);
        }
        return clamp(att, 0.0, 1.0) * ndl * l.color.rgb;
    }
}

fn sh_ambient(n: vec3<f32>) -> vec3<f32> {
    let s = level.scene.misc.x;
    let n4 = vec4<f32>(n, 1.0);
    return clamp(vec3<f32>(dot(n4, level.scene.sh_r), dot(n4, level.scene.sh_g), dot(n4, level.scene.sh_b)), vec3<f32>(0.0), vec3<f32>(s));
}

// ---- bg_composite PS#1 ambient + environment reflection (behaviour of the game's
// bg_composite pixel shader, re-implemented here). Single global volume (paramNum = 1: the volume loop l.334-428 does not run, the
// volume is the fallback with weight 1). Everything the deferred G-buffer carried that the forward path does not have is
// fixed here, in ONE place, NOT PROVEN (the game reads it from bg.shpk's G-buffer textures t1 / t2 / t6 / t8):

const GB_METAL: f32 = 0.0;          // r4.z (t6.z): metal mask; no mask texture is read
const GB_ROUGH: f32 = 1.0;          // r4.y (t6.y) with r4.w = 0: l.296 gives roughness = r4.y; 1 = rough, cube LOD 6
const GB_SPEC: f32 = 0.5;           // r4.x (t6.x): specular colour, l.279 x 1.003937; no spec map is read
const GB_SKYVIS: f32 = 1.0;         // r6.z (t8.z): sky visibility of the pixel (scales the SH volume, l.473, 546)
const GB_AO: f32 = 1.0;             // r2.w (l.458): no SSAO / occlusion (t1) -> 1
// t2 ShaderTypeParameter = 0 (no rim term, l.297-311), t4 specular light accumulation = 0 (specular lights not drawn).

const LUMA: vec3<f32> = vec3<f32>(0.298910, 0.586610, 0.114480);

fn sat3(v: vec3<f32>) -> vec3<f32> {
    return clamp(v, vec3<f32>(0.0), vec3<f32>(1.0));
}

/// `sat(dp4((n, 1), cb2[b..b+2]))` per channel (l.468-470, 517-519, 521-523)
fn sh_dp4_sat(n: vec3<f32>, a: ptr<function, array<vec4<f32>, 3>>) -> vec3<f32> {
    let n4 = vec4<f32>(n, 1.0);
    return sat3(vec3<f32>(dot(n4, (*a)[0]), dot(n4, (*a)[1]), dot(n4, (*a)[2])));
}

/// Final colour of PS#1 for one pixel, linear, before the exposure: l.463-473 + 508-509 (ambient diffuse), 510-551
/// (reflection radiance), 609-626 (Fresnel, mix). `v` = unit vector to the camera, `d` = diffuse light, `e` = emissive.
fn bg_composite_colour(n: vec3<f32>, v: vec3<f32>, albedo: vec3<f32>, d: vec3<f32>, e: vec3<f32>) -> vec3<f32> {
    let sc = level.scene;
    var vol = sc.vol;
    var sky = sc.sky;
    let recip = sc.ctl.z;
    let sky_recip = sc.ctl.w;
    let smooth_ = 1.0 - GB_ROUGH;                      // r0.y (l.513)

    // ambient diffuse: volume SH at N x shRecipScale x attenuation (l.463-473), mixed with cb3[0].xyz (l.508-509)
    var att = sc.att.y;                                 // cb2[8].x * view depth + cb2[8].y; the fill's slope is 0, no depth term
    att = min(max(att * abs(att), sc.att.z), 1.0);      // l.463-466
    let r13 = GB_SKYVIS * (sh_dp4_sat(n, &vol) * recip * att);
    let s = min(GB_SKYVIS * sc.bg_amb.w, 1.0);          // l.434-443
    let amb = mix(sc.bg_amb.xyz, r13, s);

    // reflection radiance (l.510-551)
    let r = reflect(-v, n);                             // l.510-512
    let lod = 6.0 * (1.0 - smooth_ * smooth_);           // l.513-515
    let vol_r = sh_dp4_sat(r, &vol) * recip;            // r12, l.517-520
    let sky_r = sh_dp4_sat(r, &sky) * sky_recip;        // r13, l.521-524
    let w = min(dot(sky_r, LUMA) / (dot(vol_r, LUMA) + 0.001), 0.5);   // l.525-529
    let r2 = mix(sky_r, vol_r, w);                      // l.530-531
    var env = vec3<f32>(0.0);
    var a = 0.0;
    if sc.ctl.y > 0.5 {
        let c = textureSampleLevel(env_tex, env_smp, normalize(r), lod);   // l.539 (cube array slice 0.1 + idx -> 0)
        env = (c.rgb * c.rgb) / (c.a + 0.0001) * sc.refl.x + sc.refl.y;    // l.540-545
        a = c.a;
    }
    let r12 = GB_SKYVIS * mix(r2, vol_r * env, a);      // l.544-546
    let r2b = mix(r2, env, a);                          // l.547-548
    let k = 2.356194;                                   // 3 pi / 4, l.549
    let lum_r = sc.refl.z * (r2b - k * r12) + k * r12;  // l.550-551

    // Fresnel (Schlick^5 with the smoothness as floor, l.609-615) and mix (l.616-626)
    let f0 = vec3<f32>(0.04) + GB_METAL * (albedo - vec3<f32>(0.04)); // l.313-314 (albedo here = tex^2 * colour)
    let nv = dot(n, v);
    let om = 1.0 - abs(nv);
    let om2 = om * om;
    let f = f0 + (max(f0, vec3<f32>(smooth_)) - f0) * (om * om2 * om2);
    var refl = f * lum_r;
    refl = refl * (0.35 + 0.65 * clamp(d.x + d.y + d.z, 0.0, 1.0));    // l.617-621
    refl = vec3<f32>(GB_SPEC * 1.003937) * (refl * GB_AO);              // l.622-624 (t4 = 0)
    return albedo * (1.0 - GB_METAL) * (amb * GB_AO + d) + refl + e;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    var uv = vec2<f32>(0.0);
@if(VERTEX_UVS_A) {
    uv = in.uv;
}
    let d = textureSample(diffuse_tex, diffuse_smp, uv);
    let ns = textureSample(normal_tex, normal_smp, uv);
    if params.flags.x > 0.0 && d.a < params.flags.x {
        discard;
    }
    let n = shading_normal(in, is_front, ns);
    let albedo = d.rgb * d.rgb * params.diffuse_mul.rgb;
    // bg.shpk PS 9 (G-buffer): E' = tex^2 x cb0[13] x t2.w (the _s map alpha); instance power 1, blend 0 assumed (OPEN)
    let mask = textureSample(spec_tex, spec_smp, uv).a;
    let e = d.rgb * d.rgb * params.emissive.rgb * mask;
    let diff = level_diffuse(in.world_position.xyz, n);
    var colour: vec3<f32>;
    if level.scene.ctl.x > 0.5 {
        let v = normalize(view.world_position - in.world_position.xyz);
        // (sqrt(c) x exposure) is squared back by the post chain: c x exposure^2
        colour = bg_composite_colour(n, v, albedo, diff, e) * level.scene.misc.w * level.scene.misc.w;
    } else {
        let amb = sh_ambient(n);
        let i_d = diff + level.scene.misc.z * amb * amb;
        colour = (i_d * albedo + e) * level.scene.misc.w;
    }
    return vec4<f32>(max(colour, vec3<f32>(0.0)), 1.0);
}
