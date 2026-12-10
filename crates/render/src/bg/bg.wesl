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
import bevy_pbr::render::mesh_view_bindings::clustered_lights;
import bevy_pbr::render::mesh_view_types::POINT_LIGHT_FLAGS_SPOT_LIGHT_BIT;
import bevy_pbr::render::mesh_view_types::POINT_LIGHT_FLAGS_SHADOWS_ENABLED_BIT;
import bevy_pbr::render::shadows::fetch_spot_shadow;
import bevy_pbr::render::shadows::fetch_point_shadow;

struct BgParams {
    diffuse_mul: vec4<f32>,
    emissive: vec4<f32>,
    flags: vec4<f32>,
    scroll: vec4<f32>,   // bguvscroll: xy speed (mtrl 0x9A696A17), w clock T (0 / 0 on bg.shpk)
    uv_dn: vec4<f32>,    // xy diffuse map UV factor, zw normal map's
    uv_s: vec4<f32>,     // xy specular map UV factor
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

// After the header: LIGHT_STRIDE vec4 per light (LevelLight, then the 6 vec4 of a plane light), then the grid words (u32
// stored as the bits of an f32). lights.rs `LIGHT_STRIDE`.
const LIGHT_STRIDE: u32 = 10u;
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

// g_FogParameter of bg.shpk PS 138 (fog.rs): a[0] fogColor.rgb + 1 when fog is present, a[1] (startDistance, fogMinOpacity,
// fogDensity, expFogHeight), a[2] (fogHeightFallOff, fogDensity2, expFogHeight2, fogHeightFallOff2), a[3] (diStartDistance, -,
// diExponent, useHeightFogUpdate), a[4] (diColor.rgb, diColorIntensity), a[5] (sunDir.xyz, game->Bevy height offset),
// a[6] (angleAttenStart, invAngleAttenLength, angleAttenIntensity), a[7] (LUT.x, LUT.y).
// a[8].xyz = unit vector toward the weather's directional light, a[9].xyz = its linear colour (bg/sun.rs; black = none).
struct Fog {
    a: array<vec4<f32>, 10>,
};
@group(constants::MATERIAL_BIND_GROUP) @binding(12) var<storage, read> fog: Fog;
// planelighting PS 181 `g_SamplerLight` (t9 / s8): the mask of the plane lights that name this texture (lights.rs `PlaneHost`)
@group(constants::MATERIAL_BIND_GROUP) @binding(13) var light_mask_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(14) var light_mask_smp: sampler;

// Distance fog, term by term from ref/model_port/asm/ps_138.asm l.596-667 (HLSL `exp` is base 2 in the listing: exp2 here).
// The game works on the stored value sqrt(linear): `lit` is linear here, so the blend is done on sqrt(lit) and squared back.
fn fog_apply(lit: vec3<f32>, p: vec3<f32>) -> vec3<f32> {
    if fog.a[0].w < 0.5 {
        return lit;                                              // no kind 13 block: the entry has no fog
    }
    let fog_colour = fog.a[0].xyz;                               // cb6[0].xyz
    let rel = p - view.world_position;                           // l.605: world position - cameraPos (cb6[7])
    let d2 = dot(rel, rel);                                      // l.606
    if d2 <= 0.0 {
        return lit;
    }
    let inv_d = inverseSqrt(d2);                                 // l.608
    let d = d2 * inv_d;                                          // l.609
    let dir = rel * inv_d;                                       // l.610: r4.x, r4.z, r4.w
    let y = p.y - fog.a[5].w;                                    // l.596-597: r4.y, the game-frame height
    let start = max(fog.a[1].x, 0.0);                            // l.611
    let k = 1.0 - start * inv_d;                                 // l.612
    let x = k * d;                                               // l.613: d - startDistance
    let fall1 = max(fog.a[2].x, 0.0001);                         // l.614
    let fall2 = max(fog.a[2].w, 0.0001);
    let dens1 = exp2(-(fall1 * (y - fog.a[1].w)) * 0.545968);    // l.615-618 (0.545968: literal of the listing, meaning not known)
    let dens2 = exp2(-(fall2 * (y - fog.a[2].z)) * 0.545968) * fog.a[2].y;   // l.619-623
    let dens = dens1 * fog.a[1].z + dens2;                       // l.624
    let t = max(min(exp2(-x * dens), 1.0), fog.a[1].y);          // l.625-628: T, floored by fogMinOpacity
    let di = max(k * d - fog.a[3].x, 0.0);                       // l.629-630
    let g = 1.0 - min(exp2(-di * dens), 1.0);                    // l.631-634
    let sun = fog.a[5].xyz;                                      // cb6[8]
    let dp = clamp(dot(dir, sun), 0.0, 1.0);                     // l.635
    let lobe = select(0.0, pow(dp, max(fog.a[3].z, 1.0)), dp > 0.0);   // l.636-639
    let di_lobe = lobe * fog.a[4].w * fog.a[4].w * fog.a[4].xyz;     // l.640-642: diColor x I^2 x lobe
    // atmosphere term O (l.643-653)
    let c = dir.y * 1.075 - 0.075;                               // l.643
    let a = c * 12740000.0;                                      // l.644
    let b = sqrt(a * a + 407936008192.0);                        // l.645-646
    let path = -c * 12740000.0 + b;                              // l.647
    let trans = exp2(path * -0.00001);                           // l.649-650
    let cos_s = dot(-dir, sun);                                  // l.648
    let o = (cos_s * cos_s + 1.0) * (1.0 - trans);               // l.651-653
    let cfog = max(fog_colour + vec3<f32>(o * 0.059683) + di_lobe * g, vec3<f32>(0.0));   // l.654-657
    let f = clamp((1.0 - t) * fog.a[3].w, 0.0, 1.0);             // l.656: F
    // sky term (l.598-604, 658-662): the FogWeight LUT (fog.rs `FogLut`) is NOT applied to the level (a[7] stays 0): on TEA its R
    // channel is not null (cap 1 from 20-60 y) and no proof says the level's own pass reads it (docs/tech/decor-re/fog-lut.md)
    let sky_fog = max(fog_colour, vec3<f32>(0.0));               // mix(fogColor, t9, LUT.y) with LUT.y = 0
    let atten = clamp((fog.a[6].x - rel.y * inv_d) * fog.a[6].y, 0.0, 1.0) * fog.a[6].z;   // l.658-661
    let base = (1.0 - atten) * sky_fog;                          // l.662
    let mixed = base + f * (cfog - base);                        // l.663-664
    let alpha = max(f, fog.a[7].x);                              // l.665
    let lit_s = sqrt(max(lit, vec3<f32>(0.0)));                  // l.590-592 (exposure already inside `lit`)
    let out_s = lit_s + alpha * (mixed - lit_s);                 // l.666-667
    return out_s * out_s;
}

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

// Visibility of each level light that holds a shadow slot for this pixel (1 = lit), by slot (bg/shadow_lights.rs): the slots
// are Bevy spot lights (intensity 0) whose shadow maps are read here; no slot, no spot light: 1.
const MAX_SHADOW_SLOTS: u32 = 20u;

// The pixel the visibilities are read for (set by `fill_spot_shadows`).
var<private> g_pos: vec4<f32>;
var<private> g_nrm: vec3<f32>;
var<private> g_frag: vec2<f32>;

fn fill_spot_shadows(world_pos: vec4<f32>, n: vec3<f32>, frag: vec4<f32>) {
    g_pos = world_pos;
    g_nrm = n;
    g_frag = frag.xy;
}

// Visibility of the map of slot `k` at the pixel. Lazy: called only for a light that reaches the pixel (in range, in its cone,
// facing it), so the map is read where its share is not zero and the result is the same as reading every map everywhere. The
// table (lights.rs `apply_shadow_slots`, at the vec4 offset `grid_g.z` of the data) lists the position of the light of each slot;
// Bevy numbers the clustered lights in its own order, so the spot light of a slot is found by position. The comparison sampler
// is the Level variant (`textureSampleCompareLevel`, no derivative), which allows the sampling under a branch.
fn slot_visibility(k: u32) -> f32 {
    let t = u32(level.scene.grid_g.z + 0.5);
    if t == 0u { return 1.0; }
    let count = min(u32(level.data[t].x + 0.5), MAX_SHADOW_SLOTS);
    if k >= count { return 1.0; }
    let pk = level.data[t + 1u + k].xyz;
    let is_spot = level.data[t + 1u + k].w > 2.5;
    for (var j = 0u; j < count; j = j + 1u) {
        let c = clustered_lights.data[j];
        if all(abs(c.position_radius.xyz - pk) < vec3<f32>(0.02)) && ((c.flags & POINT_LIGHT_FLAGS_SPOT_LIGHT_BIT) != 0u) == is_spot {
            // a light whose cone (or sphere) holds no shadow caster has its map switched off (`shadow_lights.rs`): nothing to read, lit
            if (c.flags & POINT_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) == 0u {
                return 1.0;
            }
            if (c.flags & POINT_LIGHT_FLAGS_SPOT_LIGHT_BIT) != 0u {
                return fetch_spot_shadow(j, g_pos, g_nrm, c.shadow_map_near_z, g_frag);
            }
            return fetch_point_shadow(j, g_pos, g_nrm, g_frag);
        }
    }
    return 1.0;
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

/// Diffuse term of a plane light (type 4) at world position `p`: planelighting PS 130, and PS 181 (the mask) when the light
/// has one, term by term from docs/tech/decor-re/plane-light.md S1 / S2 (`ps_130.asm` l.200-239, 309-316, 600-601; `ps_181.asm`
/// l.609-612). `e0..e5` = the 6 vec4 after the 4 of the light (lights.rs `GpuLight::plane`). The specular output (`o1`) is not
/// read by the forward bg shader.
fn plane_diffuse(i: u32, p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let base = i * LIGHT_STRIDE;
    let color = level.data[base + 1u].rgb;
    let att = level.data[base + 3u];                              // x mode (Quadratic), y 1 / RangeRate, z 1 / R^2
    let r0 = level.data[base + 4u];
    let r1 = level.data[base + 5u];
    let r2 = level.data[base + 6u];
    let e3 = level.data[base + 7u];                               // xyz D_world, w cb2[5].z
    let e4 = level.data[base + 8u];                               // xyz cb2[9], w mask flag
    let e5 = level.data[base + 9u];                               // cb2[7].xy, cb2[8].xy
    // l.200-204: P_loc = cb2[10..12] . P, rejected behind the plane
    let loc = vec3<f32>(dot(r0.xyz, p) + r0.w, dot(r1.xyz, p) + r1.w, dot(r2.xyz, p) + r2.w);
    if loc.z < 0.0 {
        return vec3<f32>(0.0);
    }
    // l.205-212: ray t cb2[9] to the plane, rejected beyond cb2[5].z
    let t = -loc.z / e4.z;
    let ray = t * e4.xyz;
    let dist2 = dot(ray, ray);
    if sqrt(dist2) > e3.w {
        return vec3<f32>(0.0);
    }
    // l.230-239: u = dist^2 cb2[4].z (rejected above 1), att = sat(lut(u) cb2[4].w / dist^2); occlusion r1.w = 1 (PlaneHost)
    let u = dist2 * att.z;
    if 1.0 - u < 0.0 {
        return vec3<f32>(0.0);
    }
    var a = 1.0;
    if dist2 > 0.0 {
        a = clamp(lut(u) * att.y / dist2, 0.0, 1.0);
    }
    // l.309-314: edge fade on the point where the ray meets the plane (uv = cb2[9].xy t + P_loc.xy), squared
    let uv = e4.xy * t + loc.xy;
    let lo = uv * e5.zw + vec2<f32>(0.5);
    let hi = vec2<f32>(0.5) - uv * e5.zw;
    let s = clamp(min(hi, lo) * e5.xy, vec2<f32>(0.0), vec2<f32>(1.0));
    let m = min(s.y, s.x);
    let fade = m * m;
    // l.316: sat(N . -cb2[1]) with cb2[1] = D_world (the shader reads -D as the direction to the light)
    let ndl = clamp(dot(n, -e3.xyz), 0.0, 1.0);
    if fade <= 0.0 || ndl <= 0.0 {
        return vec3<f32>(0.0);
    }
    var res = color * (fade * a * ndl);
    if e4.w > 0.5 {
        // ps_181 l.609-611: t9 at (0.5 - uv cb2[8].xy), rgb squared (the same `hi` of l.310)
        let tx = textureSampleLevel(light_mask_tex, light_mask_smp, hi, 0.0).rgb;
        res = res * (tx * tx);
    }
    return res;
}

/// Diffuse contribution of light `i` at `p` (zero when out of range / cone / facing away).
fn light_diffuse(i: u32, p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    // a spot light that holds a shadow slot (`plane[0].x` = slot + 1, set by lights.rs `apply_shadow_slots`; free on a spot): its share
    // is multiplied by the visibility of its map
    let slot = u32(level.data[i * LIGHT_STRIDE + 4u].x + 0.5);
    let kind = level.data[i * LIGHT_STRIDE + 1u].w;
    if slot > 0u && (kind == 3.0 || kind == 2.0) {
        let raw = light_diffuse_raw(i, p, n);
        if raw.x + raw.y + raw.z <= 0.0 {
            return raw;
        }
        return raw * slot_visibility(min(slot - 1u, MAX_SHADOW_SLOTS - 1u));
    }
    return light_diffuse_raw(i, p, n);
}

fn light_diffuse_raw(i: u32, p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    var l: LevelLight;
    l.pos_range = level.data[i * LIGHT_STRIDE];
    l.color = level.data[i * LIGHT_STRIDE + 1u];
    l.axis = level.data[i * LIGHT_STRIDE + 2u];
    l.att = level.data[i * LIGHT_STRIDE + 3u];
    if l.color.w > 3.5 && l.color.w < 4.5 {
        return plane_diffuse(i, p, n);
    }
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

/// Directional light of the weather (bg/sun.rs), the diffuse term of directionallighting.shpk ps_1: `o0.xyz = fade x occlusion x
/// sat(N . L) x m_DiffuseColor` (l.274, 565, 587, 592; fade = 1 without depth fade, occlusion = 1 as `GB_AO`).
fn sun_diffuse(n: vec3<f32>) -> vec3<f32> {
    return clamp(dot(n, fog.a[8].xyz), 0.0, 1.0) * fog.a[9].xyz;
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
    // bguvscroll PS blob 25 (decor-re/uvscroll.md): uv' = uv + T C, then each map's own factor (all neutral on bg.shpk)
    let uvs = uv + params.scroll.w * params.scroll.xy;
    let d = textureSample(diffuse_tex, diffuse_smp, uvs * params.uv_dn.xy);
    let ns = textureSample(normal_tex, normal_smp, uvs * params.uv_dn.zw);
    if params.flags.x > 0.0 && d.a < params.flags.x {
        discard;
    }
    let n = shading_normal(in, is_front, ns);
    let albedo = d.rgb * d.rgb * params.diffuse_mul.rgb;
    // bg.shpk PS 9 (G-buffer): E' = tex^2 x cb0[13] x t2.w (the _s map alpha); instance power 1, blend 0 assumed (OPEN)
    let mask = textureSample(spec_tex, spec_smp, uvs * params.uv_s.xy).a;
    let e = d.rgb * d.rgb * params.emissive.rgb * mask;
    fill_spot_shadows(in.world_position, n, in.position);
    let diff = level_diffuse(in.world_position.xyz, n) + sun_diffuse(n);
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
    return vec4<f32>(fog_apply(max(colour, vec3<f32>(0.0)), in.world_position.xyz), 1.0);
}
