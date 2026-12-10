// Game model pixel shader: the per-pixel formulas of the game's character shader packages, run in real time
// (nothing baked). Bevy's mesh vertex shader feeds it (world position / normal / tangent, UV0, UV1, vertex colour).
// Output: LINEAR scene colour (the game writes sqrt(linear) = its "gamma 2" domain; that encode is done after the
// main pass by xivsim_render's encode_pass, or by Bevy's tone map when the game post chain is off).
//
// Sources (project notes on the game's model pipeline):
//   02_pixel_shaders.md   characterlegacy PS 130-144: colour-table row pair (2k, 2k+1) blended by 1 - id.g, normal
//                         (x, y) = n.rg - 0.5, z = sqrt(max(0.25 - x^2 - y^2, 1e-6)), albedo / specular / emissive of the
//                         key sets A, B, C (G-buffer and lit pass), AO = n.b * (k (1 - vc.w) + vc.w)
//   03_lighting.md        lit pass PS 137: I_d = LightDiffuse + camera light + 0.6 amb^2 occ, Schlick F with exponent 4,
//                         camera light at the eye + (0, 0.2, 0), its specular min(1, 3 - 3 (1 - N.L)^2) pow(R.L, P),
//                         E = T2 m_EmissiveColor max(1, luma(I_d)), occ = pow(AO, 1 - min(Base, 0.7)) [I]
//   20_player_skin_hair_iris.md  skin (body PS 6, face PS 0, fur PS 10), hair (PS 1 / 7, alpha test), iris PS 6,
//                         tattoo PS 1, transparency PS 25; binormal B = w cross(T, N) (section 7)
//   21_player_skin_lit_pass.md   skin lit pass: GGX with roughness = mask.r * vc.z, F0 0.04, saturation term
//   22_player_lighting_inputs.md SH ambient amb_c = clamp(dot((N, 1), v_c), 0, S); camera light 0.75; exposure 1
// What is not in these notes (env cube reflection, rim constants, the scene-light specular shape) is listed in
// docs/tech/render-models.md section 5 and marked OPEN in 09-implementation-notes.md (render-models).

import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::mesh_view_bindings::lights as scene_lights;
import bevy_pbr::render::mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT;
import bevy_pbr::render::shadows::fetch_directional_shadow;

struct XivMaterialUniform {
    mode: vec4<f32>,
    has: vec4<f32>,
    misc: vec4<f32>,
    diffuse_mul: vec4<f32>,
    skin: vec4<f32>,
    lip: vec4<f32>,
    main_color: vec4<f32>,
    mesh_color: vec4<f32>,
    option_color: vec4<f32>,
    left_color: vec4<f32>,
    right_color: vec4<f32>,
    decal: vec4<f32>,
    decal_uv: vec4<f32>,
    sclera: vec4<f32>,
    iris: vec4<f32>,
    row_diffuse: array<vec4<f32>, 32>,
    row_specular: array<vec4<f32>, 32>,
    row_emissive: array<vec4<f32>, 32>,
    generic_color: vec4<f32>,
    extra: vec4<f32>,
    row_extra: array<vec4<f32>, 32>,
    row_sheen: array<vec4<f32>, 32>,
    ext: vec4<f32>,
    skin_adjusted: vec4<f32>,
    brow: vec4<f32>,
    lash: vec4<f32>,
    decal2: vec4<f32>,
    decal3: vec4<f32>,
    decal_rev: vec4<f32>,
    tile: vec4<f32>,
    row_tile: array<vec4<f32>, 32>,
    row_tmat: array<vec4<f32>, 32>,
    hair: vec4<f32>,
    hair2: vec4<f32>,
};

struct LightUniform {
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    sun_specular: vec4<f32>,
    camera: vec4<f32>,
    sh_r: vec4<f32>,
    sh_g: vec4<f32>,
    sh_b: vec4<f32>,
    misc: vec4<f32>,
    env: vec4<f32>,
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> mat: XivMaterialUniform;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<uniform> lights: LightUniform;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var diffuse_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var diffuse_smp: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var normal_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var normal_smp: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(6) var mask_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(7) var mask_smp: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(8) var index_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(9) var index_smp: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(10) var decal_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(11) var decal_smp: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(12) var decal2_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(13) var decal2_smp: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(14) var decal3_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(15) var decal3_smp: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(16) var env_tex: texture_cube<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(17) var env_smp: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(18) var tile_orb_tex: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(19) var tile_orb_smp: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(20) var tile_norm_tex: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(21) var tile_norm_smp: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(22) var sphere_tex: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(23) var sphere_smp: sampler;

const K_LEGACY_B: u32 = 0u;
const K_LEGACY_A: u32 = 1u;
const K_LEGACY_C: u32 = 2u;
const K_SKIN_BODY: u32 = 3u;
const K_SKIN_FACE: u32 = 4u;
const K_SKIN_FUR: u32 = 5u;
const K_HAIR: u32 = 6u;
const K_HAIR_FACE: u32 = 7u;
const K_IRIS: u32 = 8u;
const K_TATTOO: u32 = 9u;
const K_TRANSPARENCY: u32 = 10u;
const K_FLAT: u32 = 11u;
const K_GENERIC: u32 = 12u;
const K_CHARACTER: u32 = 13u;
const K_HAIR_LASH: u32 = 14u;
const K_OCCLUSION: u32 = 15u;

const LUMA: vec3<f32> = vec3<f32>(0.29891, 0.58661, 0.11448);
const PI: f32 = 3.14159265;

fn sat(x: f32) -> f32 { return clamp(x, 0.0, 1.0); }

// Visibility of the scene light for the shadow map of Bevy's first directional light (1 = lit; also 1 when no such light
// casts shadows: the "off" setting). Cascades, bias and filtering come from the light entity (`ui::video`).
fn sun_shadow(world_pos: vec4<f32>, n: vec3<f32>, frag: vec4<f32>) -> f32 {
    if (scene_lights.n_directional_lights == 0u) { return 1.0; }
    if ((scene_lights.directional_lights[0].flags & DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) == 0u) { return 1.0; }
    let view_z = dot(vec4<f32>(
        view.view_from_world[0].z,
        view.view_from_world[1].z,
        view.view_from_world[2].z,
        view.view_from_world[3].z
    ), world_pos);
    return fetch_directional_shadow(0u, world_pos, n, view_z, frag.xy);
}

// 8.0 face paint seam rule (CustomizeFlag): h = 0.5 / width; u < 0.5 -> min(u, 0.5 - h), else max(u, 0.5 + h).
fn seam_u(u: f32, width: u32) -> f32 {
    let h = 0.5 / f32(max(width, 1u));
    return select(max(u, 0.5 + h), min(u, 0.5 - h), u < 0.5);
}

// One colour-table field for the pair k = floor((id.r * 255 + 8) / 17), rows 2k and 2k + 1 blended by w = 1 - id.g
// (02 section 1). A 16-row legacy table uses the same pair rule clamped (OPEN: no TEA file has one).
struct Row {
    diffuse: vec4<f32>,
    specular: vec4<f32>,
    emissive: vec4<f32>,
    ra: u32,
    rb: u32,
    w: f32,
};

fn table_row(id: vec2<f32>) -> Row {
    var r: Row;
    let rows = mat.row_emissive[0].w;
    let k = floor((id.x * 255.0 + 8.0) / 17.0);
    let w = 1.0 - id.y;
    let r0 = u32(clamp(2.0 * k, 0.0, rows - 1.0));
    let r1 = u32(clamp(2.0 * k + 1.0, 0.0, rows - 1.0));
    r.ra = r0;
    r.rb = r1;
    r.w = w;
    r.diffuse = mix(mat.row_diffuse[r0], mat.row_diffuse[r1], w);
    r.specular = mix(mat.row_specular[r0], mat.row_specular[r1], w);
    r.emissive = mix(mat.row_emissive[r0], mat.row_emissive[r1], w);
    return r;
}

// character.shpk row (30 section 2): the pair 2k, 2k + 1 of the lit pass PS 119, sampled by the game at the fractional row
// 2k + w with a linear sampler, w = (1 - id.g) or, when half 19 of row 2k is positive, (1 - (1 - |n.v|)^(1 / h19)) (1 - id.g).
struct CRow {
    diffuse: vec3<f32>,
    specular: vec3<f32>,
    spec7: f32,
    emissive: vec3<f32>,
    exposure: f32,
    rough: f32,
    metal: f32,
    sheen_rate: f32,
    sheen_tint: f32,
    sheen_ap: f32,
    // sphere map (characterglass PS 1 l.723-740): strength (half 21, the linear row mix of the game's fractional-row read) and
    // map index (half 27 of row 2k if w <= 0.5, else of row 2k + 1: the point-sampled texel 6, l.409-414)
    sph_f: f32,
    sph_i: f32,
    // the pair of rows and the blend between them (the detail tiles read the same two rows)
    ra: u32,
    rb: u32,
    w: f32,
};

// One row's detail tile (character.shpk G-buffer pass, `g_SamplerTileNormal` / `g_SamplerTileOrb`, chara-7x-shaders.md "Tuiles"):
// the tile UV is the row's 2 x 2 matrix times the UV; the tile normal is read as xy - 0.5 scaled by the row's alpha, z completed,
// then turned by the matrix with its columns normalised; the orb value is the tile blended with (1, 0.5, 1, 1) by the alpha.
// The mip bias is max(log2(min(|column 0|, |column 1|) / 128), 0), the constant `g_TextureMipBias` (cb0[19].x) taken as 0.
struct Tile {
    n: vec3<f32>,
    orb: vec4<f32>,
};

// `rot`: the character.shpk pass turns the tile normal by the matrix; the characterlegacy passes (PS 130 to 141) use it as read.
fn tile_one(r: u32, uv: vec2<f32>, rot: bool) -> Tile {
    var t: Tile;
    let m = mat.row_tmat[r];
    let a = mat.row_tile[r].y;
    let c0 = length(vec2<f32>(m.x, m.z));
    let c1 = length(vec2<f32>(m.y, m.w));
    t.n = vec3<f32>(0.0, 0.0, 1.0);
    t.orb = vec4<f32>(1.0, 0.5, 1.0, 1.0);
    let layer = min(i32(mat.row_tile[r].x + 0.5), i32(textureNumLayers(tile_norm_tex)) - 1);
    let tuv = vec2<f32>(m.x * uv.x + m.y * uv.y, m.z * uv.x + m.w * uv.y);
    let bias = max(log2(min(c0, c1) * 0.0078125), 0.0);
    // both samples come before the early return: the row `r` differs from pixel to pixel, and a browser's validator (WebGPU) refuses
    // an implicit-derivative sample after a return that depends on it ("must only be called from uniform control flow")
    let s0 = textureSampleBias(tile_norm_tex, tile_norm_smp, tuv, layer, bias);
    let o = textureSampleBias(tile_orb_tex, tile_orb_smp, tuv, layer, bias);
    if (c0 < 1e-4 || c1 < 1e-4) { return t; }
    let s = s0.xy - vec2<f32>(0.5);
    let tn = normalize(vec3<f32>(s * a, sqrt(max(0.25 - dot(s, s), 1e-6))));
    t.n = tn;
    if (rot) {
        t.n = vec3<f32>((m.x / c0) * tn.x + (m.y / c1) * tn.y, (m.z / c0) * tn.x + (m.w / c1) * tn.y, tn.z);
    }
    t.orb = mix(t.orb, o, sat(a));
    return t;
}

fn char_row(id: vec2<f32>, n: vec3<f32>, v: vec3<f32>) -> CRow {
    var c: CRow;
    let rows = mat.row_emissive[0].w;
    let k = floor((id.x * 255.0 + 8.0) / 17.0);
    let a = u32(clamp(2.0 * k, 0.0, rows - 1.0));
    let b = u32(clamp(2.0 * k + 1.0, 0.0, rows - 1.0));
    var w = 1.0 - id.y;
    let h19 = mat.row_extra[a].w;
    if (h19 > 0.0) {
        w = (1.0 - pow(max(1.0 - abs(dot(n, v)), 0.0), 1.0 / h19)) * w;
    }
    c.ra = a;
    c.rb = b;
    c.w = w;
    c.diffuse = mix(mat.row_diffuse[a].rgb, mat.row_diffuse[b].rgb, w);
    c.specular = mix(mat.row_specular[a].rgb, mat.row_specular[b].rgb, w);
    c.spec7 = mix(mat.row_specular[a].a, mat.row_specular[b].a, w);
    c.emissive = mix(mat.row_emissive[a].rgb, mat.row_emissive[b].rgb, w);
    c.exposure = mix(mat.row_extra[a].x, mat.row_extra[b].x, w);
    c.rough = mix(mat.row_extra[a].y, mat.row_extra[b].y, w);
    c.metal = mix(mat.row_extra[a].z, mat.row_extra[b].z, w);
    c.sheen_rate = mix(mat.row_sheen[a].x, mat.row_sheen[b].x, w);
    c.sheen_tint = mix(mat.row_sheen[a].y, mat.row_sheen[b].y, w);
    c.sheen_ap = mix(mat.row_sheen[a].z, mat.row_sheen[b].z, w);
    c.sph_f = mix(mat.row_tile[a].z, mat.row_tile[b].z, w);
    c.sph_i = select(mat.row_tile[a].w, mat.row_tile[b].w, w > 0.5);
    return c;
}

// Scene-light specular of the character lit pass (PS 119, plain branch): D F G / (4 |n.v| n.l) times pi n.l, with
// D = a^2 / (pi (1 + (n.h)^2 (a^2 - 1))^2), a = max(R^2, 0.001), Smith-Schlick k = (R + 1)^2 / 8, F Schlick with F0.
fn ggx_char(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, rough: f32, f0: vec3<f32>) -> vec3<f32> {
    let nl = dot(n, l);
    let nv = abs(dot(n, v));
    if (nl <= 0.0 || nv <= 0.0) { return vec3<f32>(0.0); }
    let h = normalize(v + l);
    let nh = sat(dot(n, h));
    let vh = sat(dot(v, h));
    let a = max(rough * rough, 0.001);
    let a2 = a * a;
    let d0 = 1.0 + nh * nh * (a2 - 1.0);
    let d = a2 / (PI * d0 * d0);
    let k = (rough + 1.0) * (rough + 1.0) / 8.0;
    let g = (nl / (nl * (1.0 - k) + k)) * (nv / (nv * (1.0 - k) + k));
    let f = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - vh, 5.0);
    return f * (d * g / (4.0 * nv * nl)) * (PI * nl);
}

// SH ambient irradiance (22 section 1): per channel clamp(dot((N, 1), v_c), 0, S).
fn sh_ambient(n: vec3<f32>) -> vec3<f32> {
    let n4 = vec4<f32>(n, 1.0);
    let s = lights.misc.x;
    return vec3<f32>(clamp(dot(n4, lights.sh_r), 0.0, s), clamp(dot(n4, lights.sh_g), 0.0, s), clamp(dot(n4, lights.sh_b), 0.0, s));
}

// Environment reflection of the character lit pass (character.shpk PS 119 `dp4_sat` .. `mul r10.xyz, r2.yyyy, r10.xyzx`, iris.shpk PS 8
// the same chain; docs/tech/npc-re/chara-8.0-shaders.md section 9). `n`, `v` world normal and unit vector to the eye, `rough` the
// roughness R, `f0` the Fresnel colour at normal incidence, `ld` the light the pixel receives without the ambient (sun + camera):
//   LOD = 6 (1 - (1 - R)^2); the cube array (`g_SamplerReflectionArray`) is read along reflect(-v, n); c = rgb^2 / (a + 1e-4) x scale + offset;
//   with the ambient SH `A` of the reflected direction: X = mix(A, A c, a), Y = mix(A, c, a), E = mix(3 pi / 4 X, Y, bake);
//   F = f0 + (max(f0, 1 - R) - f0) (1 - |n.v|)^5; result E F x (0.35 + 0.65 sat(sum of ld)).
// Both spherical harmonics the game blends are the one `.amb` band here (the decor's choice: the file has no separate sky), so the blend
// of the two is that band itself.
fn env_reflection(n: vec3<f32>, v: vec3<f32>, rough: f32, f0: vec3<f32>, ld: vec3<f32>) -> vec3<f32> {
    if (lights.env.w < 0.5) { return vec3<f32>(0.0); }
    let sm = 1.0 - clamp(rough, 0.0, 1.0);
    let lod = 6.0 * (1.0 - sm * sm);
    let e = env_radiance(n, v, lod);
    let om = 1.0 - abs(dot(n, v));
    let om2 = om * om;
    let f = f0 + (max(f0, vec3<f32>(sm)) - f0) * (om * om2 * om2);
    return e * f * (0.35 + 0.65 * sat(ld.x + ld.y + ld.z));
}

// The environment radiance E of the chain above, at cube level `lod` (the part both lit passes share: character.shpk PS 119, characterlegacy
// PS 137 lines 379-436 of `ref/model_port/asm/ps_137.asm`).
fn env_radiance(n: vec3<f32>, v: vec3<f32>, lod: f32) -> vec3<f32> {
    let r = reflect(-v, n);
    let amb_r = sh_ambient(r);
    let c = textureSampleLevel(env_tex, env_smp, normalize(r), lod);
    let env = (c.rgb * c.rgb) / (c.a + 0.0001) * lights.env.x + lights.env.y;
    let x = mix(amb_r, amb_r * env, c.a);
    let y = mix(amb_r, env, c.a);
    let k = 2.356194; // 3 pi / 4
    return lights.env.z * (y - k * x) + k * x;
}

// characterlegacy lit pass PS 137 (lines 387-445): the cube is read at LOD 6 (1 - (1 - 8 / (P' + 9))^2) with the exponent P' = P + (10 - P) g^2,
// g = exp(-P / 15) (lines 351-361), the radiance is scaled by sat(0.65 luma(Ld + A^2) + 0.35) (cb1[2].zw, the 0.35 / 0.65 of the character
// pass) and by 0.679061 (line 445), then goes through S F with the direct specular. `ld` the diffuse light of the pixel without ambient,
// `amb` the ambient SH of the normal (depth attenuation not applied, as in the rest of this branch).
fn legacy_env(n: vec3<f32>, v: vec3<f32>, p: f32, ld: vec3<f32>, amb: vec3<f32>) -> vec3<f32> {
    if (lights.env.w < 0.5) { return vec3<f32>(0.0); }
    let g = exp(-p / 15.0);
    let pe = p + (10.0 - p) * g * g;
    let t = 1.0 - 8.0 / (pe + 9.0);
    let lod = 6.0 * (1.0 - t * t);
    let k = sat(0.65 * dot(ld + amb * amb, LUMA) + 0.35);
    return env_radiance(n, v, lod) * (k * 0.679061);
}

// GGX specular (21 section 2): D = a^2 / (pi ((n.h)^2 (a^2 - 1) + 1)^2), Schlick-Smith k = (r + 1)^2 / 8, Fresnel
// F0 + (1 - F0)(1 - v.h)^5, a = r^2. Returns the specular radiance factor (times N.L).
fn ggx(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, rough: f32, f0: vec3<f32>) -> vec3<f32> {
    let h = normalize(v + l);
    let nl = sat(dot(n, l));
    let nv = max(dot(n, v), 1e-4);
    let nh = sat(dot(n, h));
    let vh = sat(dot(v, h));
    let r = max(rough, 0.02);
    let a = r * r;
    let a2 = a * a;
    let d0 = nh * nh * (a2 - 1.0) + 1.0;
    let d = a2 / (PI * d0 * d0);
    let k = (r + 1.0) * (r + 1.0) / 8.0;
    let vis = 1.0 / ((nl * (1.0 - k) + k) * (nv * (1.0 - k) + k));
    let f = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - vh, 5.0);
    return f * (d * vis * nl / 4.0);
}

// The character pass's own light lobe (03 section 1, camera light): min(1, 3 - 3 (1 - N.L)^2) pow(sat(R.L), P).
fn legacy_lobe(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, p: f32) -> f32 {
    let nl = dot(n, l);
    let r = reflect(-v, n);
    // (the min term goes below 0 for N.L < -0.73: clamped at 0, the light cannot subtract)
    return max(0.0, min(1.0, 3.0 - 3.0 * (1.0 - nl) * (1.0 - nl))) * pow(sat(dot(r, l)), max(p, 0.0));
}

// acos of the game's hair pass (hair.shpk PS 3 lines 370-377): sqrt(1 - |x|) (pi/2 - 0.156583 |x|), pi minus that below 0.
fn hair_acos(x: f32) -> f32 {
    let q = (1.570796 - 0.156583 * abs(x)) * sqrt(1.0 - abs(x));
    return select(3.141593 - q, q, x >= 0.0);
}

// Hair lobes of the lit pass (hair.shpk PS 3, lighting type HAIR, lines 328-484; the directional light pass computes the same sum for the
// sun, directionallighting.shpk PS 1 lines 310-441). `t` strand direction (unit, perpendicular to the normal), `v` to the eye, `l` to the
// light, `rg` mask.g, `mb` mask.b (G-buffer 1 .y / .z), `a` albedo (r3), `shift` the three specular shifts, `hp` (BackScatterPower, roughness
// offset rates). Returns the sum R + TT + TRT; the caller multiplies by pi N.L (line 594) and the light's specular.
fn hair_lobes(t: vec3<f32>, v: vec3<f32>, l: vec3<f32>, rg: f32, mb: f32, a: vec3<f32>, shift: vec3<f32>, hp: vec3<f32>) -> vec3<f32> {
    let tv = sat(dot(t, v));                                  // l363
    let vl = dot(v, l);                                       // l364
    let tl = dot(t, l);                                       // l365
    let a_v = 1.570796 - hair_acos(tv);                       // l366-369 (asin)
    let a_l = 1.570796 - hair_acos(tl);                       // l370-377
    let cd = max(cos(0.5 * abs(a_v - a_l)), 1e-4);            // l378-380: cos of the half difference angle
    let lp = l - tl * t;                                      // l381
    let vp = v - tv * t;                                      // l382
    let cphi = dot(lp, vp) * inverseSqrt(dot(lp, lp) * dot(vp, vp) + 0.0001); // l383-388: cos of the azimuth difference
    let ch = sqrt(sat(0.5 * cphi + 0.5));                     // l389-391 (r13.x -> r12.y)
    let eta = 0.36 * cd + 1.19 / cd;                          // l392-393 (r12.w)
    let a8 = 0.8 / cd;                                        // l392 (r13.w)
    let rg2 = rg * rg;                                        // l394
    let omr = 1.0 - rg;                                       // l395
    let rb = (hp.y * omr + rg) * (hp.y * omr + rg);           // l396-397 (r0.y)
    let rs = (hp.z * omr + rg) * (hp.z * omr + rg);           // l396-397 (r0.z)
    let sa = sin(shift.x);                                    // l398
    let ca = cos(shift.x);
    let hh = ch * ca * sqrt(max(1.0 - tv * tv, 0.0)) + tv * sa; // l400-404
    let w = ch * rg2;                                         // l405
    let sg = vec2<f32>(1.414214 * w, 3.544908 * w);           // l406
    let s = tv + tl;                                          // l407
    let x = s - 2.0 * sa * hh;                                // l408
    var m_r = exp(-0.5 * x * x / (sg.x * sg.x)) / sg.y;       // l409-415
    m_r = m_r * ch;                                           // l416
    let f1 = 1.0 - sqrt(sat(0.5 * vl + 0.5));                 // l417-419
    let f1p = f1 * f1 * f1 * f1 * f1;                         // l420-422
    m_r = m_r * (f1p * 0.953479 + 0.046521) * 0.25;           // l423-425
    let bk = sat(-vl);                                        // l426
    let fac_r = 1.0 + bk * ((1.0 - mb) * hp.x - 1.0);         // l427-428 (r4.z)
    let w_tt = hp.x * (1.0 - mb);                             // l361-362 (r4.w)
    let xb = s - shift.y;                                     // l429
    let xs = s - shift.z;
    let g_tt = exp(-0.5 * xb * xb / (rb * rb)) / (rb * 2.506628);   // l430-437
    let g_trt = exp(-0.5 * xs * xs / (rs * rs)) / (rs * 2.506628);
    let inv_eta = 1.0 / eta;                                  // l438
    let h = (1.0 + inv_eta * (0.6 - 0.8 * cphi)) * ch;        // l439-441
    let c1 = sqrt(max(1.0 - h * h, 0.0));                     // l442-444
    let q = 1.0 - cd * c1;                                    // l445
    let q5 = min(q * q * q * q * q, 1.0);                     // l446-449
    let f2 = q5 * 0.953479 + 0.046521;                        // l450
    let tt_f = (1.0 - f2) * (1.0 - f2);                       // l451-452
    let ih = inv_eta * h;                                     // l453
    let dpath = sqrt(max(1.0 - ih * ih, 0.0)) * 0.5 / cd;     // l454-457
    let la = log2(max(abs(a), vec3<f32>(1e-6)));              // l458
    let att = min(exp2(dpath * la), vec3<f32>(1.0));          // l459-461
    let d_tt = exp(-3.65 * cphi - 3.98);                      // l462-463
    let d_trt = exp(17.0 * cphi - 16.78);
    var sum = att * (tt_f * g_tt * d_tt) * w_tt;              // l464-467
    sum = sum + vec3<f32>(m_r * fac_r);                       // l468
    let q3 = 1.0 - 0.5 * cd;                                  // l469
    let q3p = min(q3 * q3 * q3 * q3 * q3, 1.0);               // l470-473
    let f3 = q3p * 0.953479 + 0.046521;                       // l474
    let trt_f = f3 * (1.0 - f3) * (1.0 - f3);                 // l475-477
    let att2 = min(exp2(a8 * la), vec3<f32>(1.0));            // l478-480
    sum = sum + att2 * (trt_f * g_trt * d_trt);               // l481-482
    return max(sum, vec3<f32>(0.0));                          // l483-484
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    let kind = u32(mat.mode.x + 0.5);
    let uv = in.uv;
    let uv2 = in.uv_b;
    let vc = in.color;

    // screen-space derivatives of position and UV (generic material tangent frame), taken in uniform control flow
    let dp1 = dpdx(in.world_position.xyz);
    let dp2 = dpdy(in.world_position.xyz);
    let duv1 = dpdx(uv);
    let duv2 = dpdy(uv);

    // every texture sampled up front (uniform control flow); absent textures are ignored through mat.has
    let d_s = textureSample(diffuse_tex, diffuse_smp, uv);
    let n_s = textureSample(normal_tex, normal_smp, uv);
    // 8.0 hair alpha (chara-8.0-shaders.md 2.7): the alpha of the test is sampled with a bias of -4 (`sample_b`, the sharp alpha)
    let n_sharp = textureSampleBias(normal_tex, normal_smp, uv, mat.misc.z);
    let m_s = textureSample(mask_tex, mask_smp, uv);
    let id_s = textureSampleLevel(index_tex, index_smp, uv, 0.0);
    let dec_uv = vec2<f32>(mat.decal_uv.x * uv2.x + mat.decal_uv.y, uv2.y);
    let dec_s = textureSample(decal_tex, decal_smp, dec_uv);
    // 8.0 face paint layers 2 and 3 (chara-8.0-shaders.md 2.3): u = scale x uv1.x + offset (mirrored: 1 - uv1.x); with the flag bit
    // of the layer set, u never crosses the middle of the texture (h = 0.5 / width); the layer 1 coordinate gets the same seam rule
    let seam1 = select(dec_uv.x, seam_u(dec_uv.x, textureDimensions(decal_tex).x), (u32(mat.ext.y + 0.5) & 1u) != 0u);
    let dec2_u = select(uv2.x, 1.0 - uv2.x, mat.decal_rev.y > 0.5);
    let dec3_u = select(uv2.x, 1.0 - uv2.x, mat.decal_rev.z > 0.5);
    let seam2 = select(dec2_u, seam_u(dec2_u, textureDimensions(decal2_tex).x), (u32(mat.ext.y + 0.5) & 2u) != 0u);
    let seam3 = select(dec3_u, seam_u(dec3_u, textureDimensions(decal3_tex).x), (u32(mat.ext.y + 0.5) & 4u) != 0u);
    let dec1x_s = textureSample(decal_tex, decal_smp, vec2<f32>(seam1, uv2.y));
    let dec2_s = textureSample(decal2_tex, decal2_smp, vec2<f32>(seam2, uv2.y));
    let dec3_s = textureSample(decal3_tex, decal3_smp, vec2<f32>(seam3, uv2.y));

    // geometric frame (world). Back faces of double-sided parts use the flipped normal.
    var ng = normalize(in.world_normal);
    if (!is_front) { ng = -ng; }
    let t_raw = in.world_tangent;
    var n = ng;
    // the tangent frame and the tangent-space normal kept for the detail tiles of `character.shpk` (they blend into the normal)
    var tan_t = vec3<f32>(1.0, 0.0, 0.0);
    var tan_b = vec3<f32>(0.0, 1.0, 0.0);
    var nt = vec3<f32>(0.0, 0.0, 1.0);
    var tan_ok = false;
    // hair of lighting type HAIR: the tangent slot holds the strand direction (v7 of hair.shpk) and uv1 = (angle of the normal-map tangent
    // about the normal, binormal sign), see monster.rs `bake_flow`
    var flow = vec3<f32>(0.0);
    var frame_t = vec3<f32>(1.0, 0.0, 0.0);
    var frame_b = vec3<f32>(0.0, 1.0, 0.0);
    var have_frame = false;
    if (dot(t_raw.xyz, t_raw.xyz) > 1e-8) {
        if (mat.hair.x > 0.5) {
            let n0 = normalize(in.world_normal);
            let f0 = normalize(t_raw.xyz - n0 * dot(n0, t_raw.xyz));
            flow = normalize(t_raw.xyz - ng * dot(ng, t_raw.xyz));
            let tn = cos(in.uv_b.x) * f0 + sin(in.uv_b.x) * cross(n0, f0);
            frame_t = normalize(tn - ng * dot(ng, tn));
            frame_b = select(-1.0, 1.0, in.uv_b.y >= 0.0) * cross(frame_t, ng);
        } else {
            frame_t = normalize(t_raw.xyz - ng * dot(ng, t_raw.xyz));
            frame_b = select(-1.0, 1.0, t_raw.w >= 0.0) * cross(frame_t, ng);
        }
        have_frame = true;
    }
    if (mat.has.y > 0.5 && have_frame) {
        let t = frame_t;
        let b = frame_b;
        tan_t = t;
        tan_b = b;
        tan_ok = true;
        var x = n_s.r - 0.5;
        var y = n_s.g - 0.5;
        let z = sqrt(max(0.25 - x * x - y * y, 1e-6));
        // strength: skin x (1 + vc.x (MuscleTone - 1)) (20 section 2), hair / iris x g_NormalScale (cb0[11].y)
        var s = 1.0;
        if (kind == K_SKIN_BODY || kind == K_SKIN_FACE || kind == K_SKIN_FUR) {
            s = 1.0 + vc.x * vc.x * (mat.diffuse_mul.w - 1.0);
        } else if (kind == K_HAIR || kind == K_HAIR_FACE || kind == K_HAIR_LASH || kind == K_IRIS) {
            s = mat.misc.w;
        }
        x = x * s;
        y = y * s;
        nt = normalize(vec3<f32>(x, y, z));
        n = normalize(x * t + y * b + z * ng);
    }

    let v = normalize(view.world_position - in.world_position.xyz);
    let ls = normalize(lights.sun_dir.xyz);
    // The shadow of the directional light multiplies the direct term only (diffuse and specular of the scene light): the camera
    // light, the ambient and the emissive stay (render-models.md "Ombres portees"); 1 when the shadow map is off.
    let shadow = sun_shadow(in.world_position, ng, in.position);
    let sun_c = lights.sun_color.rgb * shadow;
    let sun_s = lights.sun_specular.rgb * shadow;
    let cam_up = normalize(view.world_from_view[1].xyz);
    let lc = normalize(view.world_position + 0.2 * cam_up - in.world_position.xyz);
    let D = d_s.rgb * d_s.rgb;
    let M = m_s;
    let N = n_s;

    var alpha = 1.0;
    var color = vec3<f32>(0.0);

    if (kind == K_OCCLUSION) {
        // characterocclusion.shpk PS 0 (eyelid shadow): k = normal.a vc.w, dropped below 0.001 (`k - 0.001 < 0: discard`),
        // o2.xyz = 1 + k (v1.y - 1) with v1.y = vc.y^2 (the vertex shader squares the colour) and the G-buffer albedo stored as
        // sqrt: a factor f^2 on the linear albedo, drawn as dst * src (the form 1 + k (x - 1) is an attenuation of 1)
        let k = N.a * vc.w;
        if (k < 0.001) { discard; }
        let f = 1.0 + k * (vc.y * vc.y - 1.0);
        return vec4<f32>(vec3<f32>(f * f), 1.0);
    }

    if (kind == K_GENERIC) {
        // ---- model not from the game (tools/skinfit, docs/tech/skinfit.md section 2) ----
        var gn = ng;
        if (mat.has.y > 0.5) {
            // tangent frame from the screen derivatives (the exports carry no TANGENT); glTF UVs run downward and the
            // normal map's green points up, so the bitangent follows decreasing v
            let dp2perp = cross(dp2, ng);
            let dp1perp = cross(ng, dp1);
            let tt = dp2perp * duv1.x + dp1perp * duv2.x;
            let bb = -(dp2perp * duv1.y + dp1perp * duv2.y);
            let inv = inverseSqrt(max(max(dot(tt, tt), dot(bb, bb)), 1e-20));
            let nm = N.rgb * 2.0 - vec3<f32>(1.0);
            gn = normalize(nm.x * (tt * inv) + nm.y * (bb * inv) + nm.z * ng);
        }
        var base = vec4<f32>(1.0);
        if (mat.has.x > 0.5) { base = vec4<f32>(d_s.rgb * d_s.rgb, d_s.a); }
        let albedo = base.rgb * mat.generic_color.rgb;
        alpha = base.a * mat.generic_color.a;
        if (mat.mode.y > 0.5 && mat.mode.y < 1.5 && alpha < mat.mode.z) { discard; }
        if (mat.mode.y < 1.5) { alpha = 1.0; }
        let amb = sh_ambient(gn);
        let e_sun = sun_c * sat(dot(gn, ls));
        let e_cam = vec3<f32>(lights.camera.x * sat(dot(gn, lc)));
        let spec_k = 0.04 * 0.5;
        let hs = normalize(v + ls);
        let hc = normalize(v + lc);
        let shin = 24.0; // Blinn exponent standing for roughness 0.6
        let spec = spec_k * (sun_s * pow(sat(dot(gn, hs)), shin) * sat(dot(gn, ls))
            + vec3<f32>(lights.camera.y * pow(sat(dot(gn, hc)), shin) * sat(dot(gn, lc))));
        // same incident light as the game's character formula below (`i_d`: sun + camera light + 0.6 x ambient), so a
        // converted skin is exposed like its neighbours
        color = albedo * (lights.misc.z * amb + e_sun + e_cam) + spec;
    } else if (kind == K_CHARACTER) {
        // ---- character.shpk / characterglass.shpk (30): G-buffer PS 167 / 1 then lit pass PS 119 / 3 ----
        let glass = mat.extra.x > 0.5;
        var row: CRow;
        if (mat.has.w > 0.5) {
            row = char_row(id_s.rg, n, v);
        } else {
            row.diffuse = vec3<f32>(1.0);
            row.specular = vec3<f32>(0.0);
            row.spec7 = 0.0;
            row.emissive = vec3<f32>(0.0);
            row.exposure = 1.0;
            row.rough = 0.5;
            row.metal = 0.0;
            row.sheen_rate = 0.0;
            row.sheen_tint = 0.0;
            row.sheen_ap = 1.0;
            row.sph_f = 0.0;
            row.sph_i = -1.0;
        }
        // detail tiles (G-buffer pass): the two rows' tiles, blended by the row weight, turn the normal (reoriented normal mapping of
        // the tile onto the base normal, as the pass does it) and give the orb value (x metal for some shader types: not read, y roughness,
        // z albedo, w specular strength). Off when the arrays are not bound (older pack) or at the lowest graphics level.
        var orb = vec4<f32>(1.0, 0.5, 1.0, 1.0);
        if (mat.tile.x > 0.5 && lights.misc.w > 0.5 && mat.has.w > 0.5) {
            let ta = tile_one(row.ra, uv, true);
            let tb = tile_one(row.rb, uv, true);
            orb =mix(ta.orb, tb.orb, row.w);
            if (tan_ok) {
                let tn = normalize(mix(ta.n, tb.n, row.w));
                let u = vec3<f32>(-tn.x, -tn.y, tn.z);
                let tt = nt + vec3<f32>(0.0, 0.0, 1.0);
                let r = normalize(tt * (dot(tt, u) / tt.z) - u);
                n = normalize(r.x * tan_t + r.y * tan_b + r.z * ng);
            }
        }
        var msk = vec3<f32>(1.0);
        if (mat.has.z > 0.5) { msk = M.rgb; }
        let vc_sq = vc.rgb * vc.rgb; // the vertex shader outputs the colour squared
        let mb = mix(mat.extra.y, 1.0, msk.b);
        var albedo = row.diffuse * vc_sq;
        var spec_vc = 1.0;
        if (!glass) {
            if (mat.has.x > 0.5) {
                albedo = row.diffuse * D * (mb * mb) * vc_sq.y;
                spec_vc = vc_sq.z;
            } else {
                albedo = row.diffuse * (mb * mb) * vc_sq;
            }
        }
        albedo = albedo * orb.z;
        // roughness from the row (half 16) and mask.g, then the tile's orb y: R' = 2 R T + (1 - 2 T) R^2 for T <= 0.5, else
        // 2 R (1 - T) + (2 T - 1) sqrt(R) (the pass writes R'); metalness (half 18)
        let r2 = 2.0 * row.rough - 1.0;
        var rough = msk.g * (1.0 + r2);
        if (r2 >= 0.0) { rough = r2 * (1.0 - msk.g) + msk.g; }
        if (orb.y <= 0.5) {
            rough = 2.0 * rough * orb.y + (1.0 - 2.0 * orb.y) * rough * rough;
        } else {
            rough = 2.0 * rough * (1.0 - orb.y) + (2.0 * orb.y - 1.0) * sqrt(rough);
        }
        let metal = row.metal;
        let f0 = mix(vec3<f32>(0.04), albedo, metal);
        let spec_col = row.specular * (msk.r * msk.r) * spec_vc * orb.w;
        // coverage of the glass: normal.b (k (1 - vc.w) + vc.w) (PS 1 of characterglass, cb0[14].w = 0)
        if (glass && mat.has.y > 0.5) { alpha = N.b * (mat.mode.w * (1.0 - vc.w) + vc.w); }
        let amb = sh_ambient(n);
        let nl_s = sat(dot(n, ls));
        let nl_c = sat(dot(n, lc));
        let i_d = sun_c * nl_s + vec3<f32>(lights.camera.x * nl_c) + lights.misc.z * amb;
        var l_s = sun_s * ggx_char(n, v, ls, rough, f0) + vec3<f32>(lights.camera.y) * ggx_char(n, v, lc, rough, f0);
        // specular tinted by the albedo, strength (1 - metal) half 7
        l_s = l_s * (vec3<f32>(1.0) + (1.0 - metal) * row.spec7 * (albedo - vec3<f32>(1.0)));
        // diffuse base: exposure x albedo plus the sheen lobe, scaled by (1 - metal)
        let base = row.exposure * albedo;
        let chroma = base / (dot(base, LUMA) + 0.001);
        let sheen = row.sheen_rate * spec_vc * (vec3<f32>(1.0) + row.sheen_tint * (chroma - vec3<f32>(1.0)))
            * pow(1.0 - sat(dot(n, v)), max(row.sheen_ap, 0.01));
        var dfac = base + sheen;
        if (!glass) { dfac = dfac * (1.0 - metal); }
        let e = row.emissive * mat.misc.y * max(1.0, dot(i_d, LUMA));
        // sphere map (characterglass PS 1 l.723-740, r3.w = strength f, r14.w = index i): f != 0 (l.723); i >= 0 (l.725): uv = view-space
        // normal xy x (0.5, -0.5) + 0.5 (l.727), layer i, read at LOD 0 (l.728), squared (l.729), else 1 (l.731); f >= 0 (l.733): adds
        // f s 0.8 (l.734-735, l.740) to the reflection term; f < 0: multiplies that term by 1 - f (s - 1) (l.736-739). The sum is
        // multiplied by the specular colour (l.747-748).
        var sph_add = vec3<f32>(0.0);
        var sph_mul = vec3<f32>(1.0);
        // The lit pass of character.shpk (PS 119, l.816-840, 846) carries the same block: f >= 0 adds f s 0.8 and leaves the rest; f < 0
        // multiplies the direct specular (r0) and the reflection (r10) by 1 - f (s - 1) (PS 1 of the glass multiplies the reflection only).
        if (mat.tile.y > 0.5 && row.sph_f != 0.0) {
            var s = vec3<f32>(1.0);
            if (row.sph_i >= 0.0) {
                let vn = vec2<f32>(dot(n, view.world_from_view[0].xyz), dot(n, view.world_from_view[1].xyz));
                let layer = clamp(i32(round(row.sph_i)), 0, i32(textureNumLayers(sphere_tex)) - 1);
                let t = textureSampleLevel(sphere_tex, sphere_smp, vn * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5), layer, 0.0).rgb;
                s = t * t;
            }
            if (row.sph_f >= 0.0) {
                sph_add = row.sph_f * s * 0.8;
            } else {
                sph_mul = vec3<f32>(1.0) - row.sph_f * (s - vec3<f32>(1.0));
            }
        }
        if (glass) {
            // transmitted scene = destination: the lit colour is weighted by the coverage, the specular added whole
            // (premultiplied blend; the refraction offset and the tint of the transmitted scene are not reproduced)
            color = alpha * i_d * dfac + l_s * spec_col + e + spec_col * sph_add;
        } else {
            color = i_d * dfac + l_s * sph_mul * spec_col + e + spec_col * sph_add;
            // environment reflection (PS 119 adds it to the direct specular before the colour `S`): metal rows only, so a render
            // without metal is what it was (the game also gives the dielectric F0 0.04 a faint share: section 9, OPEN)
            if (metal > 0.001) {
                let ld = sun_c * nl_s + vec3<f32>(lights.camera.x * nl_c);
                color = color + env_reflection(n, v, rough, f0, ld) * spec_col * sph_mul;
            }
        }
    } else if (kind <= K_LEGACY_C || kind == K_TRANSPARENCY || kind == K_FLAT) {
        // ---- characterlegacy (02 section 2 / 4, 03 section 1) ----
        var row: Row;
        if (mat.has.w > 0.5) {
            row = table_row(id_s.rg);
        } else {
            row.diffuse = mat.row_diffuse[0];
            row.specular = mat.row_specular[0];
            row.emissive = mat.row_emissive[0];
        }
        let p = row.diffuse.a;
        var base = row.diffuse.rgb;
        var s = row.specular.a * vc.z;
        var f0 = row.specular.rgb;
        if (kind == K_LEGACY_B) {
            // T0 D^2 vc.y ; F0 = T1 mask.rgb^2 (lit pass PS 137) ; strength S7 vc.z
            base = base * D * vc.y;
            if (mat.has.z > 0.5) { f0 = f0 * M.rgb * M.rgb; }
        } else if (kind == K_LEGACY_C) {
            // T0 D^2 vc.y ; strength S7 vc.z mask.r^2 ; F0 = T1 mask.g^2
            base = base * D * vc.y;
            s = s * M.r * M.r;
            f0 = f0 * M.g * M.g;
        } else if (kind == K_LEGACY_A || kind == K_TRANSPARENCY) {
            // lit pass PS 132: T0 mask.b (not squared, as read; the G-buffer squares it) ; strength S7 vc.z mask.r^2
            base = base * M.b;
            s = s * M.r * M.r;
        } else {
            base = vec3<f32>(0.5);
            s = 0.0;
        }
        // detail tiles (G-buffer passes PS 130 to 141, chara-7x-shaders.md "Tuiles"): the albedo takes the tile's orb z (blended by the row
        // weight), and the normal n_b becomes normalize(n_b + (1 - |n_b|) T) per component, T the tile normal of the two rows blended
        // (not turned by the matrix). Only for a table that has a tile (a row alpha above 0: the TEA / DSR tables have none).
        if (mat.tile.x > 0.5 && lights.misc.w > 0.5 && mat.has.w > 0.5 && kind != K_FLAT && kind != K_TRANSPARENCY) {
            let ta = tile_one(row.ra, uv, false);
            let tb = tile_one(row.rb, uv, false);
            base = base * mix(ta.orb.z, tb.orb.z, row.w);
            if (tan_ok) {
                let tn = normalize(mix(ta.n, tb.n, row.w));
                let r = normalize(nt + (vec3<f32>(1.0) - abs(nt)) * tn);
                n = normalize(r.x * tan_t + r.y * tan_b + r.z * ng);
            }
        }
        // AO = normal.b (k (1 - vc.w) + vc.w), k = cb0[15].x
        var ao = 1.0;
        if (mat.has.y > 0.5) { ao = N.b * (mat.mode.w * (1.0 - vc.w) + vc.w); }
        // cut-out material (alpha kind 1, set by the loader from the data): coverage of PS 131 / 136 / 141
        // sat(a / g_AlphaThreshold) (02 section 3), texels below 1/255 dropped
        if (mat.mode.y > 0.5 && mat.mode.y < 1.5 && kind != K_TRANSPARENCY) {
            var cov = ao;
            if (mat.mode.z > 0.0) { cov = sat(ao / mat.mode.z); }
            if (cov < 1.0 / 255.0) { discard; }
        }
        let occ = pow(vec3<f32>(max(ao, 1e-4)), vec3<f32>(1.0) - min(base, vec3<f32>(0.7)));
        let amb = sh_ambient(n);
        let i_d = sun_c * sat(dot(n, ls))
            + vec3<f32>(lights.camera.x * sat(dot(n, lc)))
            + lights.misc.z * amb * amb * occ;
        let fres = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - min(abs(dot(v, n)), 1.0), 4.0);
        let l_s = sun_s * legacy_lobe(n, v, ls, p) + vec3<f32>(lights.camera.y * legacy_lobe(n, v, lc, p));
        let ld_l = sun_c * sat(dot(n, ls)) + vec3<f32>(lights.camera.x * sat(dot(n, lc)));
        let spec = s * fres * (l_s + legacy_env(n, v, p, ld_l, amb));
        let e = row.emissive.rgb * mat.misc.y * max(1.0, dot(i_d, LUMA));
        color = i_d * base + spec + e;
        if (kind == K_TRANSPARENCY) {
            alpha = select(1.0, N.b * (mat.mode.w * (1.0 - vc.w) + vc.w), mat.has.y > 0.5);
        }
    } else {
        // ---- players: skin / hair / iris / tattoo (20, 21) ----
        var albedo = vec3<f32>(1.0);
        var rough = 1.0;
        var spec_strength = 1.0;
        var sat_term = 0.0;
        var f0 = vec3<f32>(0.04);
        let vc2 = vc.rgb * vc.rgb; // the player vertex shaders output vertex colour squared (20 section 7)
        if (kind == K_SKIN_BODY || kind == K_SKIN_FACE || kind == K_SKIN_FUR) {
            var skin = mat.skin.rgb;
            if (mat.ext.x > 0.5) {
                // 8.0 (2.1): the skin tint is lerp(SkinColorAdjusted, SkinColor, sat((N.b - 0.7) * 3.571429)), then 1 + N.b (tint - 1)
                skin = mix(mat.skin_adjusted.rgb, skin, sat((N.b - 0.7) * 3.571429));
            }
            var a = mix(vec3<f32>(1.0), skin, N.b) * D;
            if (kind == K_SKIN_FUR) {
                let u = mix(vec3<f32>(1.0), mix(mat.main_color.rgb, mat.mesh_color.rgb, M.a), N.a);
                a = mix(u, skin, N.b) * D;
            }
            if (kind == K_SKIN_FACE) {
                a = mix(a, mat.lip.rgb, N.a * mat.lip.w);
            }
            if (mat.ext.x > 0.5) {
                if (kind == K_SKIN_FACE) {
                    // 8.0 (2.3): the three layers composed "over" in the order 1, 2, 3, then lerp(base, colour, total alpha)
                    var tot = 0.0;
                    var col = vec3<f32>(0.0);
                    let a1 = select(0.0, dec1x_s.r * mat.decal.w, mat.misc.x > 0.5);
                    let a2 = select(0.0, dec2_s.r * mat.decal2.w, mat.ext.z > 0.5);
                    let a3 = select(0.0, dec3_s.r * mat.decal3.w, mat.ext.w > 0.5);
                    let t1 = tot * (1.0 - a1) + a1;
                    col = mix(col, mat.decal.rgb, a1 / max(t1, 1e-5));
                    tot = t1;
                    let t2 = tot * (1.0 - a2) + a2;
                    col = mix(col, mat.decal2.rgb, a2 / max(t2, 1e-5));
                    tot = t2;
                    let t3 = tot * (1.0 - a3) + a3;
                    col = mix(col, mat.decal3.rgb, a3 / max(t3, 1e-5));
                    tot = t3;
                    a = mix(a, col, tot);
                }
            } else if (mat.misc.x > 0.5) {
                a = mix(a, mat.decal.rgb, dec_s.r * mat.decal.w);
            }
            // the geometry pass stores sqrt(albedo x cb0[0]^2) in the G-buffer's third target, B8G8R8A8_UNORM (docs/tech/npc-re/chara-7x-shaders.md
            // "Cible albedo du G-buffer"), and the lit pass reads it back squared (skin_ps2 l.298-299): the albedo is bounded to 1 per channel
            albedo = min(a * mat.diffuse_mul.rgb, vec3<f32>(1.0));
            rough = M.r * vc.z;
            sat_term = M.b;
        } else if (kind == K_HAIR || kind == K_HAIR_FACE || kind == K_HAIR_LASH) {
            var t = sat((N.b - 0.015) / 0.985);
            var other = mat.mesh_color.rgb;
            var first = mat.main_color.rgb;
            if (kind == K_HAIR_FACE) { other = mat.option_color.rgb; }
            if (kind == K_HAIR_LASH) {
                // 8.0 (2.5), PS 22: lerp(EyeBrowColor, EyeLashColor, sat((N.b - 0.015) * 1.015228))
                t = sat((N.b - 0.015) * 1.015228);
                first = mat.brow.rgb;
                other = mat.lash.rgb;
            }
            albedo = mix(first, other, t) * M.a * M.a * vc2 * mat.diffuse_mul.rgb;
            // alpha: N.a * (k (1 - vc.w) + vc.w), test against g_AlphaThreshold, or blended sat(a / threshold)
            // 8.0: lerp(alpha at bias -4, alpha, p) with p = `99936A9C` = 0 in every material read, so the sharp alpha
            let n_alpha = select(N.a, n_sharp.a, mat.ext.x > 0.5 || mat.misc.z < -0.5);
            let a = n_alpha * (mat.mode.w * (1.0 - vc.w) + vc.w);
            if (mat.has.w > 0.5) {
                // 8.0 translucent twin = the lit pass of the hair shader: it keeps what the opaque pass dropped, 1/255 <= a < threshold,
                // and writes alpha = sat(a / threshold) (`ge a, thr: discard`, `a - 1/255 < 0: discard`, `div_sat a, thr`)
                if (a >= mat.mode.z || a < 1.0 / 255.0) { discard; }
                alpha = sat(a / max(mat.mode.z, 1e-4));
            } else if (mat.mode.y > 1.5) {
                alpha = sat(a / max(mat.mode.z, 1e-4));
            } else if (a < mat.mode.z) {
                discard;
            }
            spec_strength = M.r * M.r;
            // Blinn exponent P = -15 ln(mask.g), as GGX roughness (2 / (P + 2))^0.25 (declared conversion, OPEN)
            let p = -15.0 * log(clamp(M.g, 1e-4, 1.0));
            rough = pow(2.0 / (p + 2.0), 0.25);
        } else if (kind == K_IRIS) {
            let skin = mat.skin.rgb;
            let tone = vec3<f32>(1.0) + mix(mat.iris.x, mat.iris.y, dot(skin, LUMA)) * (skin - vec3<f32>(1.0));
            let eye = mat.left_color.rgb * vc.x + mat.right_color.rgb * vc.y;
            let eye2 = mix(eye, mat.option_color.rgb, M.r * mat.iris.z);
            // lit pass (iris.shpk PS 8 lines 507-508, 868): the albedo is multiplied by cb0[0]^2 (g_DiffuseColor^2, 1.96 in
            // every player's iris material read); the geometry pass (PS 6) has no such factor
            // (the geometry pass stores sqrt of the albedo before cb0[0]^2 in an unsigned normalised target: bounded to 1 per channel,
            // then the lit pass multiplies by cb0[0]^2)
            let a_raw = min(D * mix(mat.sclera.rgb * tone, eye2, M.b), vec3<f32>(1.0));
            // metalness (`mat.iris.w`, computed on the CPU by shader_type.rs): g_IrisThickness (cb0[13].z) unless the table row of
            // the shading model 47 has back scatter / fur / a sub-surface rate (PS 8 lines 490-515); the game's row has back scatter,
            // so 0. F0 = lerp(0.04, albedo, metal) (line 505-506, with the albedo before cb0[0]^2), diffuse x (1 - metal) (867-868)
            let metal = clamp(mat.iris.w, 0.0, 1.0);
            f0 = mix(vec3<f32>(0.04), a_raw, metal);
            albedo = a_raw * mat.diffuse_mul.rgb * (1.0 - metal);
            spec_strength = mat.sclera.w;
            let p = -15.0 * log(clamp(M.g, 1e-4, 1.0));
            rough = pow(2.0 / (p + 2.0), 0.25);
        } else if (kind == K_TATTOO) {
            albedo = mix(vc2, mat.option_color.rgb, N.b) * mat.diffuse_mul.rgb;
            alpha = N.a * vc.w;
            spec_strength = 0.0;
        }
        if (sat_term > 0.0) {
            albedo = albedo + 0.1 * min(2.857 * sat_term, 1.0) * (albedo * albedo - albedo);
        }
        let amb = sh_ambient(n);
        var i_d = sun_c * sat(dot(n, ls)) + vec3<f32>(lights.camera.x * sat(dot(n, lc))) + amb;
        if (kind == K_IRIS) {
            // iris.shpk PS 8 lines 760-763 and 837-846 / 864-869: the camera light adds m_DiffuseSpecular.x (sat(0.5 N.L + 0.3)^2 + 0.36)
            // (a floor of 0.36, no black side), the ambient is scaled by 0.75 (0.85 when m_Param.z == 3, not read) and by the occlusion
            // (1 here: no screen-space occlusion in the sim)
            let w = sat(0.5 * dot(n, lc) + 0.3);
            i_d = sun_c * sat(dot(n, ls)) + vec3<f32>(lights.camera.x * (w * w + 0.36)) + 0.75 * amb;
        }
        // the camera light's specular is scaled by the lighting type of the shading model: 0 for the iris (`HALF`, row 47),
        // 1 otherwise (`mat.extra.z` is set by the iris material only: iris.shpk PS 8 line 758)
        let cam_spec = select(1.0, mat.extra.z, kind == K_IRIS);
        let spec = spec_strength * (sun_s * ggx(n, v, ls, rough, f0) + vec3<f32>(lights.camera.y * cam_spec) * ggx(n, v, lc, rough, f0));
        color = i_d * albedo + spec;
        if (kind == K_HAIR || kind == K_HAIR_FACE || kind == K_HAIR_LASH) {
            // hair.shpk lit pass composition (PS 3 lines 597-737): ld = camera diffuse N.L + LightDiffuse (l604), ambient x 0.6 (l732),
            // specular = scene + camera light specular (l605) + environment reflection F0 0.04 (l683-696, mask.g roughness), all scaled by
            // (2 lum(albedo) + 1) mask.r^2 (l734-736); colour = i_d albedo + that (l737). AO (SSAO) = 1, wetness 0 (dry), edge term
            // cb0[11].zw = 0 (every hair material read) [supposé : g_ShaderTypeParameter row read from the constant, not from the G-buffer]
            let nl_s = sat(dot(n, ls));
            let nl_c = sat(dot(n, lc));
            let ld = sun_c * nl_s + vec3<f32>(lights.camera.x * nl_c);
            i_d = ld + lights.misc.z * amb;
            var spec_dir = spec / max(spec_strength, 1e-6);
            if (mat.hair.x > 0.5) {
                // lobes: pi N.L times the sum, for the scene light and the camera light (l594-605, directionallighting PS 1 l555-560)
                let sh = vec3<f32>(mat.hair.y, mat.hair.z, mat.hair.w);
                let hp = mat.hair2.xyz;
                let t_s = normalize(flow - n * dot(n, flow));
                spec_dir = sun_s * (PI * nl_s) * hair_lobes(t_s, v, ls, M.g, M.b, albedo, sh, hp)
                    + vec3<f32>(lights.camera.y) * (PI * nl_c) * hair_lobes(t_s, v, lc, M.g, M.b, albedo, sh, hp);
            }
            let env = env_reflection(n, v, M.g, vec3<f32>(0.04), ld);
            let k = (2.0 * dot(albedo, LUMA) + 1.0) * spec_strength;
            color = i_d * albedo + k * (spec_dir + env);
        }
        if (kind == K_IRIS) {
            // the catch-lights of the eye: the same chain with the roughness mask.g of iris.shpk PS 8 (a = R^2 in its GGX) and F0 0.04,
            // scaled by the specular strength like the direct specular
            let ld = sun_c * sat(dot(n, ls)) + vec3<f32>(lights.camera.x * sat(dot(n, lc)));
            color = color + spec_strength * env_reflection(n, v, M.g, f0, ld);
        }
    }

    color = max(color, vec3<f32>(0.0)) * lights.misc.y;
    return vec4<f32>(color, alpha);
}
