// Water (`water.shpk`, material d2a0_w1_watr1a.mtrl, TEA P1 `d2a0_a3_wat02`): vertex shader 1 + pixel shader 8 of the shpk
// (blobs 1 and 27, DXBC disassembled with d3dcompiler_47; the `l.N` of the comments are the lines of that listing, which
// docs/tech/decor-re/water.md S8 reproduces). Reverse and open points: docs/tech/decor-re/water.md (French).
//
// The listing works in VIEW space: `v6.xyz` (the VS's `o6`) is the position seen from the camera (-z forward), `v1` / `v2` are
// the object's Y and Z axes in view space, and `t0` (`g_SamplerVPosition`) holds the VIEW-space position of the scene
// (bg_composite reads it as `V = -normalize(P)`, ambient.md S8). Bevy's view space is the same one (-z forward), so every
// `v6` / `t0` quantity below is a Bevy view-space value. The scene position comes from the copy of the opaque depth
// (reverse-Z, bg/depth.rs) and `view_from_clip`; the scene colour (`t9`) from the copy of the opaque target (bg/water.rs).
// The engine encodes the scene with sqrt AFTER the passes: the game's stored value S = sqrt(linear) * exposure, so the
// listing's `t9 / s` squared is `linear / s^2` and its output `sqrt(C) * s` is the linear value `C * s^2`.
//
// DRAWN: wave normals (RNM of two scrolling layers), refraction vector and screen offset, depth fades, absorption and tint,
// sky + cube reflection, Fresnel, composition with the scene (PS l.447-448).
// CUT (docs/tech/decor-re/water.md S9; the term is replaced by its value for "absent" and each is named where it was):
//   - caustics, noise and distortion (l.308-326, 332-348): feed only `Ca`; need LightDiffuse at the pixel and cb5[16].zw
//   - sun glint lobe (cb4, l.389, 422-434)
//   - specular light of the scene (t1, l.361-362, 439-446)
//   - alpha output (l.453-459)
// Host constants (cb1, cb2[3].w, cb3[3].xyz, cb5): `WaterHost::ASSUMED` in water.rs, nowhere else.

import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_view_bindings::{view, globals};
import bevy_pbr::render::mesh_functions::get_world_from_local;

struct WaterParams {
    absorb: vec4<f32>,   // xyz cb0[7].xyz, w cb0[9].w
    tint: vec4<f32>,     // xyz cb0[8].xyz, w cb0[14].w
    wave: vec4<f32>,     // x cb0[15].x, y cb0[15].y, z cb0[15].z, w cb0[14].z
    misc: vec4<f32>,     // x cb0[16].z, y cb0[16].w, z cb1[3].x, w cb2[3].w
    host: vec4<f32>,     // xy cb1[2].zw, zw cb5[18].xy
    volume: vec4<f32>,   // xyz cb3[3].xyz, w time scale (cb5[0].x = globals.time * w)
    light: vec4<f32>,    // xyz Ld
    offset: vec4<f32>,   // xyz game -> Bevy offset
};

// Prefix of the level light buffer (lights.rs `GpuLevelHeader`): the fill `cb2_fill_from_amb` writes for bg_composite is what
// the water reads as `g_AmbientParam` (cb3): the rows line up (bg_composite cb2[4..6] volume SH -> cb3[0..2], cb2[7].w -> cb3[3].w,
// cb2[9] -> cb3[5], cb2[1..3] sky SH -> cb3[6..8], cb2[0].y -> cb3[9].x; ambient.md S8 and the PS l.391-421).
struct Level {
    sh_r: vec4<f32>,
    sh_g: vec4<f32>,
    sh_b: vec4<f32>,
    misc: vec4<f32>,
    ctl: vec4<f32>,      // z = cb3[3].w (volume SH scale), w = cb3[9].x (sky SH scale)
    att: vec4<f32>,
    refl: vec4<f32>,     // cb3[5]: x scale, y offset, z mix
    bg_amb: vec4<f32>,
    vol: array<vec4<f32>, 3>,   // cb3[0..2]
    sky: array<vec4<f32>, 3>,   // cb3[6..8]
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: WaterParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var wave0_tex: texture_2d<f32>;      // t4 g_SamplerWaveMap
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var wave0_smp: sampler;              // s2
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var wave1_tex: texture_2d<f32>;      // t5 g_SamplerWaveMap1
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var wave1_smp: sampler;              // s3
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var fresnel_tex: texture_2d<f32>;    // t3 g_SamplerFresnel (A8 -> .r)
@group(constants::MATERIAL_BIND_GROUP) @binding(6) var fresnel_smp: sampler;            // s1
@group(constants::MATERIAL_BIND_GROUP) @binding(7) var env_tex: texture_cube<f32>;      // t2 g_SamplerReflection
@group(constants::MATERIAL_BIND_GROUP) @binding(8) var env_smp: sampler;                // s0
@group(constants::MATERIAL_BIND_GROUP) @binding(9) var<storage, read> level: Level;     // cb3
@group(constants::MATERIAL_BIND_GROUP) @binding(10) var scene_depth: texture_depth_2d;  // t0 g_SamplerVPosition (rebuilt)
@group(constants::MATERIAL_BIND_GROUP) @binding(11) var scene_colour: texture_2d<f32>;  // t9 g_SamplerRefractionMap

const LUMA: vec3<f32> = vec3<f32>(0.298910, 0.586610, 0.114480);   // l.325, 356, 400

/// `t0` at a pixel: the view-space position of the opaque scene there. No geometry (reverse-Z depth 0) reads as a point
/// far behind (depth 1e-7 = 1e6 units at near 0.1), so that nothing is found in front of the water.
fn scene_view_pos(px: vec2<i32>, dim: vec2<u32>) -> vec3<f32> {
    let p = clamp(px, vec2<i32>(0), vec2<i32>(dim) - vec2<i32>(1));
    let d = max(textureLoad(scene_depth, p, 0), 1.0e-7);
    let uv = (vec2<f32>(p) + 0.5) / vec2<f32>(dim);
    let v = view.view_from_clip * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, d, 1.0);
    return v.xyz / v.w;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let dim = textureDimensions(scene_depth);
    if dim.x <= 1u {
        discard;   // the copies of the scene are not made (setting off, or the first frame): no water, never a flat plane
    }
    let size = vec2<f32>(dim);
    let inv = 1.0 / size;
    let s = params.misc.z;                                        // cb1[3].x
    let time = globals.time * params.volume.w;                    // cb5[0].x

    // ---- VS 1 outputs ------------------------------------------------------------------------------------------------
    // The curvature of the VS (l.4-9, 142-146: object y lowered by 0.5 * sat((-z - 400) * 0.02)) acts beyond 400 units
    // from the camera; the water of TEA is nowhere that far (the level is ~150 across), so it is not ported.
    let m = get_world_from_local(in.instance_index);
    let wp = in.world_position.xyz;
    let v6 = (view.view_from_world * vec4<f32>(wp, 1.0)).xyz;                      // o6.xyz = P (l.168)
    let v1 = (view.view_from_world * vec4<f32>(m[1].xyz, 0.0)).xyz;                // o1.xyz: object Y axis (l.155-157)
    let v2 = (view.view_from_world * vec4<f32>(m[2].xyz, 0.0)).xyz;                // o2.xyz: object Z axis (l.161-163)
    let v4 = (wp.xz - params.offset.xz) * params.wave.w;                           // o4.xy: game-frame (x, z) * cb0[14].z (l.166-167, 172)
    let a_inst = clamp(params.misc.w, 0.0, 1.0);                                   // sat(v6.w) = sat(v0.w * cb2[3].w) (l.176, PS l.350)

    // ---- A. phases (l.227-232) -------------------------------------------------------------------------------------
    let ph_s = fract(params.wave.x * time);          // cb0[15].x * cb5[0].x
    let ph_c = fract(params.tint.w * time);          // cb0[14].w * cb5[0].x

    // ---- B. wave normals (l.229-263) -------------------------------------------------------------------------------
    let d_s = textureSample(wave1_tex, wave1_smp, v4 + vec2<f32>(ph_s, ph_s)).xy;                // l.229-230
    let a_s = textureSample(wave0_tex, wave0_smp, v4 * 4.0 + vec2<f32>(ph_c, 0.0)).xy;            // l.235-236
    let b_s = textureSample(wave1_tex, wave1_smp, v4 * 2.0 + vec2<f32>(ph_s, 0.0)).xy;            // l.234, 237
    let c_s = textureSample(wave0_tex, wave0_smp, v4 * 2.0 + vec2<f32>(0.0, ph_c)).xy;            // l.234, 238
    let n1 = (a_s + c_s) * 0.5 - 0.5;                                                              // l.239-240
    let n2 = (b_s + d_s) * 0.5 - 0.5;                                                              // l.241-242
    let z2 = sqrt(max(0.25 - dot(n2, n2), 1.0e-6));                                                // l.243, 245-247
    let g2 = normalize(vec3<f32>(n2 * params.misc.y, z2));                                         // l.244, 248-250 (cb0[16].w)
    let u2 = g2 * vec3<f32>(-1.0, -1.0, 1.0);                                                      // l.251
    let z1 = sqrt(max(0.25 - dot(n1, n1), 1.0e-6));                                                // l.252, 254-256
    let g1 = normalize(vec3<f32>(n1 * params.misc.x, z1));                                         // l.253, 257-258 (cb0[16].z)
    let tt = g1 + vec3<f32>(0.0, 0.0, 1.0);                                                        // l.259
    let n_tan = tt * dot(tt, u2) / tt.z - u2;                                                      // l.260-263 (reoriented normal mapping)
    let n_v = normalize(v1);                                                                       // l.264-266
    let bt = cross(v2, n_v);                                                                       // l.267-268
    let n_w = n_tan.x * v2 + n_tan.y * bt + n_tan.z * n_v;                                         // l.269-271 (view space)

    // ---- C. view vector and refraction (l.272-283) -----------------------------------------------------------------
    let vv = normalize(-v6);                                                                       // l.272-274
    let c = dot(-vv, n_w);                                                                         // l.275
    let k = 1.0 - 0.562444 * (1.0 - c * c);                                                        // l.276-277 (eta^2, eta = 0.75)
    let rd = 0.749963 * (-vv) - (c * 0.749963 + sqrt(max(k, 0.0))) * n_w;                          // l.278, 280-282
    let refr = select(vec3<f32>(0.0), rd, k >= 0.0);                                               // l.279, 283

    // ---- D. screen offset (l.284-307) ------------------------------------------------------------------------------
    let px = vec2<i32>(floor(in.position.xy));
    let zs = scene_view_pos(px, dim).z;                                                            // l.284-285 (own pixel, .z)
    let dz = min(v6.z - zs, 0.1);                                                                  // l.286-287
    let p2 = v6 + refr * dz;                                                                       // l.288
    let clip = view.clip_from_view * vec4<f32>(p2, 1.0);                                           // l.290-292 (cb2[18], [19], [21])
    var uv = (clip.xy / clip.w) * vec2<f32>(0.5, -0.5) + 0.5;                                      // l.293-294
    let pc = round(uv * size) + 0.5;                                                               // l.295-297 (round_ne)
    uv = pc * inv;                                                                                 // l.298-301
    let edge = params.host.zw;                                                                     // cb5[18].xy
    if uv.x > edge.x { uv.x = 2.0 * edge.x - uv.x; }                                               // l.302-304: mirror past the valid part
    if uv.y > edge.y { uv.y = 2.0 * edge.y - uv.y; }
    let ps = vec2<i32>(floor(uv * size));
    let r5 = scene_view_pos(ps, dim);                                                              // l.305 (t0 at the offset pixel)
    let pcl = clamp(ps, vec2<i32>(0), vec2<i32>(dim) - vec2<i32>(1));
    let rf2 = textureLoad(scene_colour, pcl, 0).rgb / (s * s);                                     // l.306-307 squared (see the header)

    // ---- F. depth fades (l.327-348) -----------------------------------------------------------------------------------
    let d1 = max(v6.z - zs, 0.0);                                                                  // l.328-329 (own pixel)
    let d2 = max(v6.z - r5.z, 0.0);                                                                // (offset pixel)
    let f1 = min(d1 * params.absorb.w, 1.0);                                                       // l.330-331, cb0[9].w
    let f2 = min(d2 * params.absorb.w, 1.0);
    // The caustic brightening F_c = 1 + 0.5 cb5[16].z E (l.340-347) is 1: with no caustics Ca = 0, Ca' = 1, E = max(0.9, 1) - 1 = 0.
    let f_c = 1.0;
    let rf_c = f_c * rf2;                                                                          // l.348

    // ---- G. absorption and colour of the water (l.349-376) --------------------------------------------------------
    let c3 = params.volume.xyz;                                                                    // cb3[3].xyz
    let ld = params.light.xyz;                                                                     // t10 at the pixel
    let c7 = params.absorb.xyz;                                                                    // cb0[7].xyz
    let c8 = params.tint.xyz;                                                                      // cb0[8].xyz
    let r9 = c7 * (a_inst * c3) + c7 * ld;                                                         // l.351-353
    let lit = a_inst * c3 + ld;                                                                    // l.354
    let a_r = a_inst * params.wave.z * clamp(params.host.x * dot(lit, LUMA) + params.host.y, 0.0, 1.0);   // l.355-358 (cb1[2].zw)
    let t8 = c8 * rf_c;                                                                            // l.349
    let t_abs = f2 * (r9 - t8) + t8;                                                               // l.359-360
    let sq = textureLoad(scene_colour, clamp(px, vec2<i32>(0), vec2<i32>(dim) - vec2<i32>(1)), 0).rgb / (s * s);   // l.361, 363-364
    let f_sq = f_c * sq;                                                                           // l.365
    let t_2 = c8 * f_sq + f1 * (r9 - c8 * f_sq);                                                   // l.366-368
    let below = select(0.0, 1.0, dot(r5 - v6, n_v) <= 0.0);                                        // l.370-374
    let tc = max(t_2 + below * (t_abs - t_2), vec3<f32>(0.0));                                     // l.369, 375-376

    // ---- H. reflection (l.377-421) ------------------------------------------------------------------------------------
    let n_r = normalize(n_v + 0.1 * (n_w - n_v));                                                  // l.377-382
    let rr = normalize(reflect(-vv, n_r));                                                         // l.383-388
    let r4 = vec4<f32>(rr, 1.0);
    let sky = vec3<f32>(dot(r4, level.sky[0]), dot(r4, level.sky[1]), dot(r4, level.sky[2]));    // l.391-393
    let sa = clamp(sky, vec3<f32>(0.0), vec3<f32>(1.0)) * level.ctl.w;                            // l.394 (cb3[9].x)
    let vol = vec3<f32>(dot(r4, level.vol[0]), dot(r4, level.vol[1]), dot(r4, level.vol[2]));     // l.395-397
    let sb = clamp(vol, vec3<f32>(0.0), vec3<f32>(1.0)) * level.ctl.z;                            // l.398-399 (cb3[3].w)
    let w1 = dot(sb, LUMA);                                                                        // l.400
    let w2 = dot(sa, LUMA);                                                                        // l.401
    let kb = min(w2 / (w1 + w2), 0.5);                                                             // l.402-404
    var r1 = sa + kb * (sb - sa);                                                                  // l.405
    let rw = normalize((view.world_from_view * vec4<f32>(rr, 0.0)).xyz);                           // l.406-411 (cb2[3..5] . R)
    let e0 = textureSampleLevel(env_tex, env_smp, rw, 2.16);                                       // l.412
    let e = (e0.rgb * e0.rgb) / (e0.a + 0.0001) * level.refl.x + level.refl.y;                     // l.413-416 (same decode as bg.wesl)
    r1 = r1 + e0.a * (sb * e - r1);                                                                // l.417-418
    r1 = 2.356194 * r1 + level.refl.z * (e - 2.356194 * r1);                                       // l.419-421
    // the lobe of cb4 (l.389, 422-434) is cut: r1 += z * cb4[1].xyz with z = 0
    r1 = r1 * a_r;                                                                                 // l.435

    // ---- I. Fresnel and composition (l.436-448) ---------------------------------------------------------------------
    let cos_v = dot(vv, n_w);                                                                      // l.378
    let fr = textureSampleLevel(fresnel_tex, fresnel_smp, vec2<f32>(cos_v, 0.25), 0.0).r;          // l.436-437 (alpha of the A8 LUT)
    var col = fr * r1 + tc;                                                                        // l.438
    // the scene's specular light (t1: l.439, 444-446) is absent: + A_d * F * Ls = 0
    let a_d = min(clamp((-v6.z - 30.0) * 0.01, 0.0, 1.0) + d1 * params.wave.y, 1.0);              // l.440-443 (cb0[15].y)
    col = a_d * (col - sq) + sq;                                                                   // l.447-448
    return vec4<f32>(max(col, vec3<f32>(0.0)) * (s * s), 1.0);                                    // l.449-452, 460 (sqrt(C) * s, squared by the post chain)
}
