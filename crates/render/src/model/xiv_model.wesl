// Game model pixel shader: the per-pixel formulas of the game's character shader packages, run in real time
// (nothing baked). Bevy's mesh vertex shader feeds it (world position / normal / tangent, UV0, UV1, vertex colour).
// Output: LINEAR scene colour (the game writes sqrt(linear) = its "gamma 2" domain; that encode is done after the
// main pass by xivsim_render's encode_pass, or by Bevy's tone map when the game post chain is off).
//
// Sources (project notes on the game's model pipeline):
//   02_pixel_shaders.md   characterlegacy PS 130-144: colour-table row pair (2k, 2k+1) blended by 1 - id.g, normal
//                         (x, y) = n.rg - 0.5, z = sqrt(max(0.25 - x^2 - y^2, 1e-6)), albedo / specular / emissive of the
//                         key sets A, B, C (G-buffer and lit pass), AO = n.b * (k (1 - vc.w) + vc.w)
//   03_lighting.md        lit pass PS 137: I_d = LightDiffuse + camera light + 0.6 amb occ (ASM correction in player-lighting-review.md),
//                         camera light at the eye + (0, 0.2, 0), its specular min(1, 3 - 3 (1 - N.L)^2) pow(R.L, P),
//                         E = T2 m_EmissiveColor max(1, luma(I_d)), occ = pow(AO, 1 - min(Base, 0.7)) [I]
//   20_player_skin_hair_iris.md  skin (body PS 6, face PS 0, fur PS 10), hair (PS 1 / 7, alpha test), iris PS 6,
//                         tattoo PS 1, transparency PS 25; binormal B = w cross(T, N) (section 7)
//   21_player_skin_lit_pass.md   skin lit pass: GGX with separate scene and camera roughness, F0 0.04, saturation term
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
    eye_l: vec4<f32>,
    eye_r: vec4<f32>,
    eye: vec4<f32>,
    eye_c: vec4<f32>,
    ring_a: vec4<f32>,
    ring_b: vec4<f32>,
    lip_uv: vec4<f32>,
    lip2: vec4<f32>,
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
    // x m_Misc.x (cb1[2].x of the lit passes): the gain of the glare alpha, ENVB kind 8 (glare-exe.md section 9)
    glare: vec4<f32>,
};

@if(MODEL_LOCAL_LIGHTS)
struct RoomLights {
    sizes: vec4<u32>, // light count, attenuation LUT texel count, plane mask width and height
    grid_origin: vec4<f32>, // position and inverse cell size
    grid: vec4<u32>, // dimensions and offset in data
    outside: vec4<u32>, // first grid word and length for positions outside the grid
    data: array<vec4<u32>>, // records, LUT, plane mask, grid
};

@if(MODEL_LOCAL_LIGHTS)
@group(constants::MATERIAL_BIND_GROUP) @binding(25) var<storage, read> room_lights: RoomLights;

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> mat: XivMaterialUniform;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<storage, read> lights: LightUniform;
@group(constants::MATERIAL_BIND_GROUP) @binding(24) var<storage, read> emission_tint: vec4<f32>;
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
    return tile_sample(mat.row_tmat[r], mat.row_tile[r].xy, uv, rot, 0.0);
}

fn tile_sample(m: vec4<f32>, param: vec2<f32>, uv: vec2<f32>, rot: bool, extra_bias: f32) -> Tile {
    var t: Tile;
    let a = param.y;
    let c0 = length(vec2<f32>(m.x, m.z));
    let c1 = length(vec2<f32>(m.y, m.w));
    t.n = vec3<f32>(0.0, 0.0, 1.0);
    t.orb = vec4<f32>(1.0, 0.5, 1.0, 1.0);
    let last = min(textureNumLayers(tile_norm_tex), textureNumLayers(tile_orb_tex)) - 1u;
    let layer = clamp(i32(param.x + 0.5), 0, i32(last));
    let tuv = vec2<f32>(m.x * uv.x + m.y * uv.y, m.z * uv.x + m.w * uv.y);
    if (lights.misc.w <= 0.5) {
        // Details off: no relief, but the tile's mean (its last mip) still sets the roughness and the tint. Without it the material is
        // another one: skin has most of its roughness there and looked wet.
        if (c0 >= 1e-4 && c1 >= 1e-4) {
            let mean = textureSampleLevel(tile_orb_tex, tile_orb_smp, vec2<f32>(0.5), layer, f32(textureNumLevels(tile_orb_tex) - 1u));
            t.orb = mix(t.orb, mean, sat(a));
        }
        return t;
    }
    let bias = max(log2(max(min(c0, c1) * 0.0078125, 1.0)), 0.0) + extra_bias;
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

fn tile_roughness(r: f32, amount: f32) -> f32 {
    if (amount <= 0.5) {
        return 2.0 * r * amount + (1.0 - 2.0 * amount) * r * r;
    }
    return 2.0 * r * (1.0 - amount) + (2.0 * amount - 1.0) * sqrt(max(r, 0.0));
}

fn detail_normal(base: vec3<f32>, detail: vec3<f32>) -> vec3<f32> {
    let u = vec3<f32>(-detail.x, -detail.y, detail.z);
    let tt = base + vec3<f32>(0.0, 0.0, 1.0);
    return normalize(tt * (dot(tt, u) / tt.z) - u);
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

// characterlegacy lit pass PS 137 (lines 387-445): the cube is read at LOD 6 (1 - (1 - 8 / (P' + 9))^2), the radiance is scaled by
// sat(0.65 luma(Ld + A^2) + 0.35) (cb1[2].zw, the 0.35 / 0.65 of the character pass) and by 0.679061 (line 445), then goes through
// (mean F)^2 and S F with the direct specular (lines 482-492, in the caller). P' = P + (10 - P) G1.w^2 where G1.w is the vertex ramp
// clamp(W.x (Y P.x + W.y), W.z, W.w) of vs_2 (lines 183-186) from `g_InstanceParameter.m_Wetness` (+0x40), written by the model class
// (`14043e950`: W.z = (1 - (1 - m_2e0)^2) k and W.w = max(W.z, 1 - (1 - m_2e4)^2), both 0 for a model whose wetness fields are at their
// constructor value 0, `140430250`): G1.w = 0 for a dry character or monster, so P' = P and the wet branch (lines 354-373, 452-455)
// is never taken. The remaining PS137 switch only selects the mean(F)^2 weight.
fn legacy_env(n: vec3<f32>, v: vec3<f32>, p: f32, ld: vec3<f32>, amb: vec3<f32>) -> vec3<f32> {
    if (lights.env.w < 0.5) { return vec3<f32>(0.0); }
    let t = 1.0 - 8.0 / (p + 9.0);
    let lod = 6.0 * (1.0 - t * t);
    let k = sat(0.65 * dot(ld + amb * amb, LUMA) + 0.35);
    return env_radiance(n, v, lod) * (k * 0.679061);
}

// GGX specular (21 section 2): D = a^2 / (pi ((n.h)^2 (a^2 - 1) + 1)^2), Schlick-Smith k = (r + 1)^2 / 8, Fresnel
// F0 + (1 - F0)(1 - v.h)^5, a = r^2. Returns the specular radiance factor (times N.L).
fn ggx(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, rough: f32, f0: vec3<f32>) -> vec3<f32> {
    let nl = sat(dot(n, l));
    if (nl <= 0.0) { return vec3<f32>(0.0); }
    let half_sum = v + l;
    let h = half_sum * inverseSqrt(max(dot(half_sum, half_sum), 1e-8));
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

// Iris and skin with SubSurfaceWidth > 0. The directional pass (PS 1 lines 446-510, 555-560) and iris PS 8 (lines 647-711)
// blend two Schlick-Smith lobes. After cancelling N.L and |N.V| in G / (4 N.L |N.V|),
// each lobe is weighted by pi N.L. The second lobe uses the square of the first alpha.
fn dual_ggx(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, rough: f32, f0: vec3<f32>) -> vec3<f32> {
    let nl = sat(dot(n, l));
    if (nl <= 0.0) { return vec3<f32>(0.0); }
    let nv = abs(dot(n, v));
    let half_sum = v + l;
    let h = half_sum * inverseSqrt(max(dot(half_sum, half_sum), 1e-8));
    let nh = sat(dot(n, h));
    let nh2 = nh * nh;
    let a = max(rough * rough, 0.001);
    let a2 = max(a * a, 0.001);
    let alpha = vec2<f32>(a, a2);
    let distribution = mix(vec2<f32>(1.0), alpha * alpha, nh2);
    let smith_r = vec2<f32>(rough, a);
    let k = (smith_r + 1.0) * (smith_r + 1.0) * 0.125;
    let vis = (nl * (1.0 - k) + k) * (nv * (1.0 - k) + k);
    let lobes = alpha * alpha / (distribution * distribution * vis);
    let f = mix(f0, vec3<f32>(1.0), pow(1.0 - sat(dot(v, h)), 5.0));
    return f * (mix(lobes.y, lobes.x, 0.85) * nl * 0.25);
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
    let ax = sat(abs(x));
    let q = (1.570796 - 0.156583 * ax) * sqrt(1.0 - ax);
    return select(3.141593 - q, q, x >= 0.0);
}

// The ASM Gaussian is singular at zero width. Drop the degenerate lobe when
// the mask or angular width is zero instead of producing a pixel-sized spike.
fn hair_gaussian(x: f32, sigma: f32) -> f32 {
    let width = max(sigma, 1e-6);
    let t = x / width;
    return select(0.0, exp(-0.5 * t * t) / (width * 2.506628), sigma > 1e-6);
}

// Directional diffuse transmission, directionallighting PS 1 lines 565-586.
// Hair PS 1 stores mask.b as thickness. SubSurfaceProfileID 5 has equal RGB
// in the three sampled columns (28..30). Fold them here without an extra
// texture binding. The last column is not sampled by this pass.
fn hair_transmission(nl: f32, thickness: f32, power: f32) -> f32 {
    if (power <= 0.0 || nl >= 0.3 || thickness >= 1.0) { return 0.0; }
    let d = 4.0 * thickness;
    let profile = exp2((-d * d) * vec3<f32>(40.074863, 10.304965, 1.585379));
    let weights = vec3<f32>(0.412353515625, 0.392578125, 0.1873779296875);
    return power * sat(0.3 - nl) * dot(profile, weights);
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
    let s = tv + tl;                                          // l407
    let x = s - 2.0 * sa * hh;                                // l408
    var m_r = hair_gaussian(x, 1.414214 * w);                 // l406-415
    m_r = m_r * ch;                                           // l416
    let f1 = 1.0 - sqrt(sat(0.5 * vl + 0.5));                 // l417-419
    let f1p = f1 * f1 * f1 * f1 * f1;                         // l420-422
    m_r = m_r * (f1p * 0.953479 + 0.046521) * 0.25;           // l423-425
    let bk = sat(-vl);                                        // l426
    let fac_r = 1.0 + bk * ((1.0 - mb) * hp.x - 1.0);         // l427-428 (r4.z)
    let w_tt = hp.x * (1.0 - mb);                             // l361-362 (r4.w)
    let xb = s - shift.y;                                     // l429
    let xs = s - shift.z;
    let g_tt = hair_gaussian(xb, rb);                         // l430-437
    let g_trt = hair_gaussian(xs, rs);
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

@if(MODEL_LOCAL_LIGHTS)
struct RoomSurface {
    normal: vec3<f32>,
    viewer: vec3<f32>,
    f0: vec3<f32>,
    roughness: f32, // legacy materials pass their specular exponent
    kind: u32,
};

@if(MODEL_LOCAL_LIGHTS)
struct RoomHair {
    flow: vec3<f32>,
    albedo: vec3<f32>,
    thickness: f32,
};

@if(MODEL_LOCAL_LIGHTS)
struct RoomDirect {
    diffuse: vec3<f32>,
    specular: vec3<f32>,
};

@if(MODEL_LOCAL_LIGHTS)
const ROOM_LIGHT_STRIDE: u32 = 10u; // bg/lights.rs LIGHT_STRIDE

@if(MODEL_LOCAL_LIGHTS)
fn room_word(index: u32) -> vec4<f32> {
    return bitcast<vec4<f32>>(room_lights.data[index]);
}

@if(MODEL_LOCAL_LIGHTS)
fn room_attenuation_lut(u: f32) -> f32 {
    let count = room_lights.sizes.y;
    if (count == 0u) { return 1.0; }
    // Same linear, clamp-to-edge sampling as the decor's attenuation texture.
    let x = clamp(u * f32(count) - 0.5, 0.0, f32(count - 1u));
    let a = u32(x);
    let b = min(a + 1u, count - 1u);
    let base = room_lights.sizes.x * ROOM_LIGHT_STRIDE;
    return mix(room_word(base + (a >> 2u))[a & 3u], room_word(base + (b >> 2u))[b & 3u], fract(x));
}

@if(MODEL_LOCAL_LIGHTS)
fn room_mask_texel(coord: vec2<u32>) -> vec3<f32> {
    let base = room_lights.sizes.x * ROOM_LIGHT_STRIDE + ((room_lights.sizes.y + 3u) >> 2u);
    let pixel = coord.y * room_lights.sizes.z + coord.x;
    return unpack4x8unorm(room_lights.data[base + (pixel >> 2u)][pixel & 3u]).rgb;
}

@if(MODEL_LOCAL_LIGHTS)
fn room_plane_mask(uv: vec2<f32>) -> vec3<f32> {
    let size = room_lights.sizes.zw;
    let side = vec2<f32>(size);
    let pos = clamp(uv * side - 0.5, vec2<f32>(0.0), side - 1.0);
    let lo = vec2<u32>(pos);
    let hi = min(lo + 1u, size - 1u);
    let f = fract(pos);
    let texel = mix(
        mix(room_mask_texel(lo), room_mask_texel(vec2<u32>(hi.x, lo.y)), f.x),
        mix(room_mask_texel(vec2<u32>(lo.x, hi.y)), room_mask_texel(hi), f.x), f.y);
    return texel * texel;
}

@if(MODEL_LOCAL_LIGHTS)
struct RoomRay {
    direction: vec3<f32>,
    energy: vec3<f32>,
};

@if(MODEL_LOCAL_LIGHTS)
fn room_point(base: u32, p: vec3<f32>, color: vec3<f32>, att: vec4<f32>) -> RoomRay {
    var delta = room_word(base).xyz - p;
    let axis = room_word(base + 2u);
    if (room_word(base + 1u).w > 4.5) {
        // Closest point on a line light. The engine stores 1 / |B|² in att.w.
        delta = delta + sat(dot(axis.xyz, -delta) * att.w) * axis.xyz;
    }
    let d2 = dot(delta, delta);
    let u = d2 * att.z;
    if (u > 1.0 || d2 <= 0.0) { return RoomRay(); }
    let d = sqrt(d2);
    let l = delta / d;
    // Same hard outer cone as the current decor port (bg.wesl).
    if (axis.w > -1.5 && dot(-l, axis.xyz) < axis.w) { return RoomRay(); }
    var denom = d;
    if (att.x >= 1.5) {
        denom = d * d2;
    } else if (att.x >= 0.5) {
        denom = d2;
    }
    return RoomRay(l, color * sat(room_attenuation_lut(u) * att.y / denom));
}

@if(MODEL_LOCAL_LIGHTS)
fn room_plane(base: u32, p: vec3<f32>, color: vec3<f32>, att: vec4<f32>) -> RoomRay {
    // bg.wesl plane_diffuse: intersect the baked ray with the plane and apply the rectangular fade.
    let r0 = room_word(base + 4u);
    let r1 = room_word(base + 5u);
    let r2 = room_word(base + 6u);
    let direction = room_word(base + 7u);
    let axis = room_word(base + 8u);
    let fade = room_word(base + 9u);
    let loc = vec3<f32>(dot(r0.xyz, p) + r0.w, dot(r1.xyz, p) + r1.w, dot(r2.xyz, p) + r2.w);
    if (loc.z < 0.0 || abs(axis.z) < 1e-8) { return RoomRay(); }
    let t = -loc.z / axis.z;
    let ray = t * axis.xyz;
    let dist2 = dot(ray, ray);
    let u = dist2 * att.z;
    if (sqrt(dist2) > direction.w || u > 1.0) { return RoomRay(); }
    let uv = (axis.xy * t + loc.xy) * fade.zw;
    let mask_uv = vec2<f32>(0.5) - uv;
    let edge = clamp(min(mask_uv, uv + 0.5) * fade.xy, vec2<f32>(0.0), vec2<f32>(1.0));
    let edge_fade = min(edge.x, edge.y);
    if (edge_fade <= 0.0) { return RoomRay(); }
    var attenuation = 1.0;
    if (dist2 > 0.0) {
        attenuation = sat(room_attenuation_lut(u) * att.y / dist2);
    }
    var energy = color * (edge_fade * edge_fade * attenuation);
    if (axis.w > 0.5) {
        energy = energy * room_plane_mask(mask_uv);
    }
    return RoomRay(-direction.xyz, energy);
}

@if(MODEL_LOCAL_LIGHTS)
fn room_grid_word(k: u32) -> u32 {
    return room_lights.data[room_lights.grid.w + (k >> 2u)][k & 3u];
}

@if(MODEL_LOCAL_LIGHTS)
fn room_direct(p: vec3<f32>, visibility: f32, surface: RoomSurface, hair: RoomHair) -> RoomDirect {
    var sum: RoomDirect;
    let n = surface.normal;
    let v = surface.viewer;
    let rough = surface.roughness;
    let f0 = surface.f0;
    let kind = surface.kind;
    let hair_kind = kind == K_HAIR || kind == K_HAIR_FACE || kind == K_HAIR_LASH;
    let strand = hair.flow - n * dot(n, hair.flow);
    let strand2 = dot(strand, strand);
    let has_grid = room_lights.grid.w > 0u;
    var start = 0u;
    var len = room_lights.sizes.x;
    if (has_grid) {
        let g = (p - room_lights.grid_origin.xyz) * room_lights.grid_origin.w;
        let dims = room_lights.grid.xyz;
        start = room_lights.outside.x;
        len = room_lights.outside.y;
        if (all(g >= vec3<f32>(0.0)) && all(g < vec3<f32>(dims))) {
            let cell = (u32(g.z) * dims.y + u32(g.y)) * dims.x + u32(g.x);
            start = room_grid_word(2u * cell);
            len = room_grid_word(2u * cell + 1u);
        }
    }
    for (var k = 0u; k < len; k = k + 1u) {
        var i = k;
        if (has_grid) { i = room_grid_word(start + k); }
        let base = i * ROOM_LIGHT_STRIDE;
        let flags = u32(room_word(base).w);
        if (lights.sun_color.w > 0.5 && (flags & 2u) == 0u) { continue; }
        let rgba = room_word(base + 1u);
        let att = room_word(base + 3u);
        var ray: RoomRay;
        if (rgba.w == 4.0) {
            ray = room_plane(base, p, rgba.rgb, att);
        } else {
            ray = room_point(base, p, rgba.rgb, att);
        }
        if ((flags & 4u) != 0u && lights.sun_dir.w > 0.5) {
            ray.energy = ray.energy * visibility;
        }
        if (all(ray.energy == vec3<f32>(0.0))) { continue; }
        let l = ray.direction;
        let cos_n = dot(n, l);
        let nl = sat(cos_n);
        if (nl <= 0.0 && !hair_kind) { continue; }
        var diffuse = nl;
        if (hair_kind) {
            diffuse = diffuse + hair_transmission(cos_n, hair.thickness, mat.hair2.x);
        }
        sum.diffuse = sum.diffuse + ray.energy * diffuse;
        if ((flags & 1u) == 0u || nl <= 0.0) { continue; }
        var spec: vec3<f32>;
        switch kind {
            case K_CHARACTER: {
                spec = ggx_char(n, v, l, rough, f0);
            }
            case K_LEGACY_A, K_LEGACY_B, K_LEGACY_C, K_TRANSPARENCY, K_FLAT: {
                spec = vec3<f32>(legacy_lobe(n, v, l, rough));
            }
            case K_IRIS: {
                let half_sum = l + v;
                let half_l = half_sum * inverseSqrt(max(dot(half_sum, half_sum), 1e-8));
                let iris_l = select(l, half_l, mat.extra.z == 0.0);
                spec = min(dual_ggx(n, v, iris_l, rough, f0), vec3<f32>(100.0));
            }
            case K_SKIN_BODY, K_SKIN_FACE, K_SKIN_FUR: {
                if (mat.tile.z > 0.0) {
                    spec = dual_ggx(n, v, l, rough, f0);
                } else {
                    spec = PI * ggx(n, v, l, rough, f0);
                }
                spec = min(spec, vec3<f32>(100.0));
            }
            case K_HAIR, K_HAIR_FACE, K_HAIR_LASH: {
                if (mat.hair.x > 0.5 && strand2 > 1e-8) {
                    let t = strand * inverseSqrt(strand2);
                    let shift = mat.hair.yzw;
                    spec = (PI * nl) * hair_lobes(t, v, l, rough, hair.thickness, hair.albedo, shift, mat.hair2.xyz);
                } else {
                    spec = min(ggx_char(n, v, l, rough, f0), vec3<f32>(100.0));
                }
            }
            case K_GENERIC: {
                spec = vec3<f32>(pow(sat(dot(n, normalize(v + l))), 24.0) * nl);
            }
            default: {
                spec = ggx(n, v, l, rough, f0);
            }
        }
        sum.specular = sum.specular + ray.energy * spec;
    }
    return sum;
}

// The radial deformation of the iris UV (iris.shpk PS 6 lines 171-201 of the game before 8.0, PS 13 of the 8.0 benchmark: the same chain with
// the exponent `IrisParam.z x EyePupilRate`; docs/tech/npc-re/chara-8.0-shaders.md section 10). `d` = cb0[12].w; `ip` = m_IrisParam of
// the eye, `rate` = EyePupilRate. `uv_a` samples the mask and the diffuse (r0.xy), `uv_b` the normal (r0.zw = (uv - 0.5) IrisParam.xy +
// 0.5), `ring` is the distance of the ring (r1.z). With IrisParam (1, 1, 1) and a rate of 1 the map is the identity.
struct IrisUv {
    uv_a: vec2<f32>,
    uv_b: vec2<f32>,
    ring: f32,
}

fn iris_uv(uv: vec2<f32>, ip: vec4<f32>, d: f32, rate: f32) -> IrisUv {
    let p = uv - vec2<f32>(0.5);                              // l171
    let dir = p / max(length(p), 0.00001);                    // l172-175
    let inv = 1.0 / d;                                        // l176
    let s = vec2<f32>(inv * ip.x, inv * ip.y);                // l179
    let ps = p * s;                                           // l181 (r0.xy)
    let half_dir = dir * s * 0.5;                             // l180, l182
    let a = length(half_dir);                                 // l183, l185
    let rr = length(ps);                                      // l184, l185
    let k_out = (rr - 1.0) * 0.5 / a + d;                     // l186-189
    let unit = ps / max(rr, 0.00001);                         // l190-191
    let pd = ps * d;                                          // l192 (r2.zw)
    let out_uv = k_out * unit;                                // l193
    let pw = exp(log(rr) * (ip.z * rate));                    // l194-197 (8.0: cb4[10].w x IrisParam.z)
    let in_uv = pw * unit * d;                                // l198-199
    let xy = select(out_uv, in_uv, rr < 1.0);                 // l195, l200
    var g: IrisUv;
    g.uv_a = xy + vec2<f32>(0.5);                             // l201
    g.uv_b = pd + vec2<f32>(0.5);
    g.ring = length(pd);                                      // l203-204
    return g;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    let kind = u32(mat.mode.x + 0.5);
    let uv = in.uv;
    let uv2 = in.uv_b;
    let vc = in.color;
    // iris: the eye (0 left, 1 right) is the vertex colour y (l177-178); the mask and the diffuse take the deformed UV, the normal the
    // other one. A material without the iris radius (`mat.eye_c.x` 0) or any other kind keeps the UV.
    var uv_a = uv;
    var uv_b = uv;
    var ring_dist = 0.0;
    if (kind == K_IRIS && mat.eye_c.x > 0.0) {
        let ip = select(mat.eye_l, mat.eye_r, vc.y > 0.5);
        let g = iris_uv(uv, ip, mat.eye_c.x, mat.eye.x);
        uv_a = g.uv_a;
        uv_b = g.uv_b;
        ring_dist = g.ring;
    }

    // screen-space derivatives of position and UV (generic material tangent frame), taken in uniform control flow
    let dp1 = dpdx(in.world_position.xyz);
    let dp2 = dpdy(in.world_position.xyz);
    let duv1 = dpdx(uv);
    let duv2 = dpdy(uv);

    // Select samples by the material uniform, so implicit derivatives stay in uniform
    // control flow. A model with no face paint never reads the decal samplers.
    let hair = kind == K_HAIR || kind == K_HAIR_FACE || kind == K_HAIR_LASH;
    let skin_kind = kind == K_SKIN_BODY || kind == K_SKIN_FACE || kind == K_SKIN_FUR;
    let legacy = kind <= K_LEGACY_C;
    let table_kind = legacy || kind == K_CHARACTER || kind == K_TRANSPARENCY || kind == K_FLAT;
    let n_s = textureSample(normal_tex, normal_smp, uv_b);
    var d_s = vec4<f32>(1.0);
    if (kind == K_SKIN_FACE && mat.has.x > 0.5) {
        d_s = textureSampleBias(diffuse_tex, diffuse_smp, uv, mat.misc.z);
    } else if (skin_kind || kind == K_IRIS || kind == K_LEGACY_B || kind == K_LEGACY_C ||
        ((kind == K_CHARACTER || kind == K_GENERIC) && mat.has.x > 0.5)) {
        d_s = textureSample(diffuse_tex, diffuse_smp, uv_a);
    }
    var m_s = vec4<f32>(1.0);
    if (hair || skin_kind || kind == K_IRIS || kind == K_TRANSPARENCY || kind == K_LEGACY_A ||
        kind == K_LEGACY_C || ((kind == K_LEGACY_B || kind == K_CHARACTER) && mat.has.z > 0.5)) {
        m_s = textureSample(mask_tex, mask_smp, uv_a);
    }
    var hair_alpha = n_s.a;
    if (hair && (mat.ext.x > 0.5 || mat.misc.z < -0.5)) {
        hair_alpha = textureSampleBias(normal_tex, normal_smp, uv, mat.misc.z).a;
    }
    var id_s = vec2<f32>(0.0);
    if (table_kind && mat.has.w > 0.5) {
        id_s = textureSampleLevel(index_tex, index_smp, uv, 0.0).rg;
    }
    // Face paint, chara-8.0-shaders.md §2.3. Clamp the eyelid UVs to the edge of
    // the texture. A flagged layer stays on its side of the centre seam.
    var paint = vec3<f32>(0.0);
    let ext_face = kind == K_SKIN_FACE && mat.ext.x > 0.5;
    let seam_flags = u32(mat.ext.y + 0.5);
    let dec_v = clamp(uv2.y, 0.0, 1.0);
    if (skin_kind && mat.misc.x > 0.5 && (mat.ext.x <= 0.5 || ext_face)) {
        var u = mat.decal_uv.x * uv2.x + mat.decal_uv.y;
        if (ext_face && (seam_flags & 1u) != 0u) {
            u = seam_u(u, textureDimensions(decal_tex).x);
        }
        paint.x = textureSample(decal_tex, decal_smp, vec2<f32>(clamp(u, 0.0, 1.0), dec_v)).r;
    }
    if (ext_face && mat.ext.z > 0.5) {
        var u = select(uv2.x, 1.0 - uv2.x, mat.decal_rev.y > 0.5);
        if ((seam_flags & 2u) != 0u) { u = seam_u(u, textureDimensions(decal2_tex).x); }
        paint.y = textureSample(decal2_tex, decal2_smp, vec2<f32>(clamp(u, 0.0, 1.0), dec_v)).r;
    }
    if (ext_face && mat.ext.w > 0.5) {
        var u = select(uv2.x, 1.0 - uv2.x, mat.decal_rev.z > 0.5);
        if ((seam_flags & 4u) != 0u) { u = seam_u(u, textureDimensions(decal3_tex).x); }
        paint.z = textureSample(decal3_tex, decal3_smp, vec2<f32>(clamp(u, 0.0, 1.0), dec_v)).r;
    }

    // Hair cards carry the smoothed normals of the whole lock, on both sides.
    // hair.shpk PS 1 (183-205) builds the frame from v3/v4/v5 without a face
    // sign. Flipping the back of a crossed card draws a dark seam down the fur.
    var ng = normalize(in.world_normal);
    if (!is_front && !hair) { ng = -ng; }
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
            let f = t_raw.xyz - n0 * dot(n0, t_raw.xyz);
            let f0 = f * inverseSqrt(max(dot(f, f), 1e-8));
            let f_ng = t_raw.xyz - ng * dot(ng, t_raw.xyz);
            flow = f_ng * inverseSqrt(max(dot(f_ng, f_ng), 1e-8));
            let tn = cos(in.uv_b.x) * f0 + sin(in.uv_b.x) * cross(n0, f0);
            let t = tn - ng * dot(ng, tn);
            let t2 = dot(t, t);
            frame_t = t * inverseSqrt(max(t2, 1e-8));
            frame_b = select(-1.0, 1.0, in.uv_b.y >= 0.0) * cross(frame_t, ng);
            have_frame = t2 > 1e-8;
        } else {
            frame_t = normalize(t_raw.xyz - ng * dot(ng, t_raw.xyz));
            frame_b = select(-1.0, 1.0, t_raw.w >= 0.0) * cross(frame_t, ng);
            have_frame = true;
        }
    }
    if (mat.has.y > 0.5 && have_frame) {
        // The stored `Tangent1` is the game's BINORMAL (green axis: it lies along -dP/dv on every vertex of the player body, measured in
        // tests/skin_seams.rs), and w cross(T1, N) is its TANGENT (red axis, along +dP/du on every vertex): skin_vs0.asm outputs
        // v4 = w cross(T1, N), v5 = T1 and the pixel shaders read n = x v4 + y v5 + z N (docs/tech/npc-re/skin-seams-diagnostic.md)
        let t = frame_b;
        let b = frame_t;
        tan_t = t;
        tan_b = b;
        tan_ok = true;
        var x = n_s.r - 0.5;
        var y = n_s.g - 0.5;
        var z = sqrt(max(0.25 - x * x - y * y, 1e-6));
        // strength: skin x (1 + v1.x (MuscleTone - 1)) on the two components of the decoded normal, z recomputed from them
        // (customize-8.0-exe.md 11.2; v1.x = the red of COLOR0 as the vertex shader outputs it, squared); hair / iris x g_NormalScale
        // (cb0[11].y), z kept
        var s = 1.0;
        if (skin_kind) {
            s = 1.0 + vc.x * vc.x * (mat.diffuse_mul.w - 1.0);
            x = x * s;
            y = y * s;
            z = sqrt(max(0.25 - x * x - y * y, 1e-6));
        } else if (kind == K_HAIR || kind == K_HAIR_FACE || kind == K_HAIR_LASH || kind == K_IRIS) {
            s = mat.misc.w;
            x = x * s;
            y = y * s;
        }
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
    // numerator of the glare alpha written by the opaque lit pass of `character` / `characterlegacy` (direct specular of the lit
    // pass, glare-exe.md section 9); `glare_on` stays false for every family whose alpha is not established: they write 0
    var glare_spec = vec3<f32>(0.0);
    var glare_emissive = vec3<f32>(0.0);
    var glare_on = false;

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
        var e_sun = sun_c * sat(dot(gn, ls));
        let e_cam = vec3<f32>(lights.camera.x * sat(dot(gn, lc)));
        let spec_k = 0.04 * 0.5;
        let hs = normalize(v + ls);
        let hc = normalize(v + lc);
        let shin = 24.0; // Blinn exponent standing for roughness 0.6
        var spec = spec_k * (sun_s * pow(sat(dot(gn, hs)), shin) * sat(dot(gn, ls))
            + vec3<f32>(lights.camera.y * pow(sat(dot(gn, hc)), shin) * sat(dot(gn, lc))));
        @if(MODEL_LOCAL_LIGHTS) {
            let room = room_direct(in.world_position.xyz, shadow, RoomSurface(gn, v, vec3<f32>(0.0), 0.0, kind), RoomHair());
            e_sun = e_sun + room.diffuse;
            spec = spec + spec_k * room.specular;
        }
        // same incident light as the game's character formula below (`i_d`: sun + camera light + 0.6 x ambient), so a
        // converted skin is exposed like its neighbours
        color = albedo * (lights.misc.z * amb + e_sun + e_cam) + spec;
    } else if (kind == K_CHARACTER) {
        // ---- character.shpk / characterglass.shpk (30): G-buffer PS 167 / 1 then lit pass PS 119 / 3 ----
        let glass = mat.extra.x > 0.5;
        // character.shpk PS 123 (303-315) and PS 124 (452,983-985):
        // the coverage lives in normal.b, including on an opaque diffuse map.
        // Retain full coverage in the depth-writing pass, scale by the material
        // threshold for a blended surface. Glass has its own transmission below.
        if (!glass && mat.has.y > 0.5 && mat.mode.y > 0.5) {
            let a = N.b * (mat.mode.w * (1.0 - vc.w) + vc.w);
            if (mat.mode.y < 1.5) {
                if (a < mat.mode.z) { discard; }
            } else {
                // The covered texels of a two-pass material already wrote depth.
                if (mat.extra.w > 0.5 && (a >= mat.mode.z || a < 1.0 / 255.0)) { discard; }
                alpha = a;
                if (mat.mode.z > 0.0) { alpha = sat(a / mat.mode.z); }
            }
        }
        var row: CRow;
        if (mat.has.w > 0.5) {
            row = char_row(id_s, n, v);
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
        // z albedo, w specular strength). Off when the arrays are not bound (older pack); at the lowest graphics level only the tile's mean is read.
        var orb = vec4<f32>(1.0, 0.5, 1.0, 1.0);
        if (mat.tile.x > 0.5 && mat.has.w > 0.5) {
            let ta = tile_one(row.ra, uv, true);
            let tb = tile_one(row.rb, uv, true);
            orb = mix(ta.orb, tb.orb, row.w);
            if (tan_ok) {
                let tn = normalize(mix(ta.n, tb.n, row.w));
                let r = detail_normal(nt, tn);
                n = normalize(r.x * tan_t + r.y * tan_b + r.z * ng);
            }
        }
        var msk = vec3<f32>(1.0);
        if (mat.has.z > 0.5) { msk = M.rgb; }
        // character.shpk VS3 squares COLOR0 before interpolation. The last material key
        // selects full RGB (PS1) or diffuse G and specular B (PS117/119, PS122/124).
        // The presence of a base texture is an independent choice.
        let mb = mix(mat.extra.y, 1.0, msk.b);
        var albedo = row.diffuse * vc.rgb;
        var spec_vc = 1.0;
        if (!glass) {
            let factors = mat.extra.z > 0.5;
            albedo = row.diffuse * select(vc.rgb, vc.yyy, factors) * (mb * mb);
            if (mat.has.x > 0.5) { albedo = albedo * D; }
            spec_vc = select(1.0, vc.z, factors);
        }
        albedo = albedo * orb.z;
        // roughness from the row (half 16) and mask.g, then the tile's orb y: R' = 2 R T + (1 - 2 T) R^2 for T <= 0.5, else
        // 2 R (1 - T) + (2 T - 1) sqrt(R) (the pass writes R'); metalness (half 18)
        let r2 = 2.0 * row.rough - 1.0;
        var rough = msk.g * (1.0 + r2);
        if (r2 >= 0.0) { rough = r2 * (1.0 - msk.g) + msk.g; }
        rough = tile_roughness(rough, orb.y);
        let metal = row.metal;
        let f0 = mix(vec3<f32>(0.04), albedo, metal);
        let spec_col = row.specular * (msk.r * msk.r) * spec_vc * orb.w;
        // coverage of the glass: normal.b (k (1 - vc.w) + vc.w) (PS 1 of characterglass, cb0[14].w = 0)
        if (glass && mat.has.y > 0.5) { alpha = N.b * (mat.mode.w * (1.0 - vc.w) + vc.w); }
        let amb = sh_ambient(n);
        let nl_s = sat(dot(n, ls));
        let nl_c = sat(dot(n, lc));
        var ld = sun_c * nl_s + vec3<f32>(lights.camera.x * nl_c);
        var l_s = sun_s * ggx_char(n, v, ls, rough, f0) + vec3<f32>(lights.camera.y) * ggx_char(n, v, lc, rough, f0);
        @if(MODEL_LOCAL_LIGHTS) {
            let room = room_direct(in.world_position.xyz, shadow, RoomSurface(n, v, f0, rough, kind), RoomHair());
            ld = ld + room.diffuse;
            l_s = l_s + room.specular;
        }
        let i_d = ld + lights.misc.z * amb;
        // specular tinted by the albedo, strength (1 - metal) half 7
        l_s = l_s * (vec3<f32>(1.0) + (1.0 - metal) * row.spec7 * (albedo - vec3<f32>(1.0)));
        // diffuse base: exposure x albedo plus the sheen lobe, scaled by (1 - metal)
        let base = row.exposure * albedo;
        let chroma = base / (dot(base, LUMA) + 0.001);
        let sheen = row.sheen_rate * spec_vc * (vec3<f32>(1.0) + row.sheen_tint * (chroma - vec3<f32>(1.0)))
            * pow(1.0 - sat(dot(n, v)), max(row.sheen_ap, 0.01));
        var dfac = base + sheen;
        if (!glass) { dfac = dfac * (1.0 - metal); }
        let e = row.emissive * mat.misc.y * emission_tint.rgb * max(1.0, dot(i_d, LUMA));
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
            glare_spec = l_s * sph_mul * spec_col;
            glare_emissive = e;
            glare_on = true;
            // PS 119 l.764-777, 841-846. Dielectrics reflect too (F0 = 0.04).
            // The probe enters the colour, but only direct specular enters glare.
            color = color + env_reflection(n, v, rough, f0, ld) * spec_col * sph_mul;
        }
    } else if (kind <= K_LEGACY_C || kind == K_TRANSPARENCY || kind == K_FLAT) {
        // ---- characterlegacy (02 section 2 / 4, 03 section 1) ----
        var row: Row;
        if (mat.has.w > 0.5) {
            row = table_row(id_s);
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
        var tile_occ = 1.0;
        // detail tiles (G-buffer passes PS 130 to 141, chara-7x-shaders.md "Tuiles"): the albedo takes the tile's orb z (blended by the row
        // weight), and the normal n_b becomes normalize(n_b + (1 - |n_b|) T) per component, T the tile normal of the two rows blended
        // (not turned by the matrix). Only for a table that has a tile (a row alpha above 0; the TEA / DSR tables sit on the neutral layer 0).
        if (mat.tile.x > 0.5 && lights.misc.w > 0.5 && mat.has.w > 0.5 && kind != K_FLAT && kind != K_TRANSPARENCY) {
            let ta = tile_one(row.ra, uv, false);
            let tb = tile_one(row.rb, uv, false);
            let tile_xz = mix(ta.orb.xz, tb.orb.xz, row.w);
            tile_occ = tile_xz.x;
            base = base * tile_xz.y;
            if (tan_ok) {
                let tn = normalize(mix(ta.n, tb.n, row.w));
                let r = normalize(nt + (vec3<f32>(1.0) - abs(nt)) * tn);
                n = normalize(r.x * tan_t + r.y * tan_b + r.z * ng);
            }
        }
        // The coverage sample is not the final occlusion (PS 137 lines 298-309, 456-471).
        var coverage = 1.0;
        if (mat.has.y > 0.5) { coverage = N.b * (mat.mode.w * (1.0 - vc.w) + vc.w); }
        // cut-out material (alpha kind 1, set by the loader from the data): coverage of PS 131 / 136 / 141
        // sat(a / g_AlphaThreshold) (02 section 3), texels below 1/255 dropped
        if (mat.mode.y > 0.5 && mat.mode.y < 1.5 && kind != K_TRANSPARENCY) {
            var cov = coverage;
            if (mat.mode.z > 0.0) { cov = sat(coverage / mat.mode.z); }
            if (cov < 1.0 / 255.0) { discard; }
        }
        // PS 132:454-469, 137:456-471, 142:466-481. With SSAO = 1 the
        // screen-space factor reduces to sat(2 - coverage). The red tile channel
        // modulates both the ambient base and the reflected radiance.
        let ao = select(coverage, tile_occ * sat(2.0 - coverage), legacy);
        let occ = pow(vec3<f32>(max(ao, 0.0)), clamp(vec3<f32>(1.0) - base, vec3<f32>(0.3), vec3<f32>(1.0)));
        let amb = sh_ambient(n);
        var ld_l = sun_c * sat(dot(n, ls)) + vec3<f32>(lights.camera.x * sat(dot(n, lc)));
        var l_s = sun_s * legacy_lobe(n, v, ls, p) + vec3<f32>(lights.camera.y * legacy_lobe(n, v, lc, p));
        @if(MODEL_LOCAL_LIGHTS) {
            let room = room_direct(in.world_position.xyz, shadow, RoomSurface(n, v, f0, p, kind), RoomHair());
            ld_l = ld_l + room.diffuse;
            l_s = l_s + room.specular;
        }
        // PS 132:479, 137:481 and 142:504 use the unsquared SH here. Its square only enters legacy_env.
        let i_d = ld_l + lights.misc.z * select(amb * amb, amb, legacy) * occ;
        let fres = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - min(abs(dot(v, n)), 1.0), 4.0);
        // PS 137 lines 482-492: spec = S F (mean(F)^2 r0.x T_env + Ls). F is bounded nowhere (T1 reaches 3.6 in the Living Liquid's table);
        let game_env = lights.glare.y > 0.5;
        let mf = (fres.x + fres.y + fres.z) * 0.333333;
        let w_env = select(1.0, mf * mf, game_env) * select(1.0, ao, legacy);
        let spec = s * fres * (l_s + w_env * legacy_env(n, v, p, ld_l, amb));
        let e = row.emissive.rgb * mat.misc.y * emission_tint.rgb * max(1.0, dot(i_d, LUMA));
        color = i_d * base + spec + e;
        if (kind <= K_LEGACY_C) {
            glare_spec = spec;
            glare_emissive = e;
            glare_on = true;
        }
        if (kind == K_TRANSPARENCY) {
            alpha = coverage;
        }
    } else {
        // ---- players: skin / hair / iris / tattoo (20, 21) ----
        var albedo = vec3<f32>(1.0);
        var rough = 1.0;
        var skin_scene_rough = 1.0;
        var spec_strength = 1.0;
        var sat_term = 0.0;
        var f0 = vec3<f32>(0.04);
        let vc2 = vc.rgb * vc.rgb; // the player vertex shaders output vertex colour squared (20 section 7)
        if (skin_kind) {
            // skin.shpk PS 0/6/10. Faces read UV1, bodies and fur read UV0.
            // The body uses N.a as a detail mask. Fur suppresses the tile at M.b = 1.
            var orb = vec4<f32>(1.0, 0.5, 1.0, 1.0);
            if (mat.tile.x > 0.5) {
                let tile_uv = select(uv, uv2, kind == K_SKIN_FACE);
                let mask = select(select(1.0, N.a, kind == K_SKIN_BODY), 0.0, kind == K_SKIN_FUR && M.b >= 1.0);
                let weight = mask * N.b * vc.w * mat.row_tile[0].y;
                let tile = tile_sample(mat.row_tmat[0], vec2<f32>(mat.row_tile[0].x, weight), tile_uv, false, mat.tile.w);
                orb = tile.orb;
                if (tan_ok) {
                    let r = detail_normal(nt, tile.n);
                    n = normalize(r.x * tan_t + r.y * tan_b + r.z * ng);
                }
            }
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
            // the lips of the 8.0 face skin (chara-8.0-shaders.md 2.2): weight = the lip mask texture at (uv0 - offset) x scale where
            // uv0.y >= offset.y (clamped to the edge texels), else the normal's alpha (also the old behaviour,
            // `D4F2D701` != 0 or no mask file); the gloss rate scales the roughness: k = sat(max(g - 1, 2.5 (1 - g))), lerp(1 - 0.333 N.a k, g, lip)
            var lip_w = N.a;
            var lip_rough = 1.0;
            if (kind == K_SKIN_FACE && mat.ext.x > 0.5) {
                if (mat.lip2.y > 0.5 && uv.y >= mat.lip_uv.w) {
                    // Face skins reuse the index slot. Explicit LOD permits sampling only below the lip boundary.
                    let h = vec2<f32>(0.5) / vec2<f32>(textureDimensions(index_tex));
                    let lip_uv = clamp((uv - mat.lip_uv.zw) * mat.lip_uv.xy, h, vec2<f32>(1.0) - h);
                    lip_w = textureSampleLevel(index_tex, index_smp, lip_uv, 0.0).r;
                }
                let g = mat.lip2.x;
                let k = sat(max(g - 1.0, 2.5 * (1.0 - g)));
                lip_rough = mix(1.0 - 0.333 * N.a * k, g, lip_w);
            }
            var scene_r = M.g;
            if (kind == K_SKIN_FACE) {
                let lip = lip_w * mat.lip.w;
                a = mix(a, mat.lip.rgb, lip);
                scene_r = scene_r * mix(1.0, mat.lip2.z, lip);
            }
            a = a * orb.z;
            if (mat.ext.x > 0.5) {
                if (kind == K_SKIN_FACE) {
                    // 8.0 (2.3): the three layers composed "over" in the order 1, 2, 3, then lerp(base, colour, total alpha)
                    var tot = 0.0;
                    var col = vec3<f32>(0.0);
                    let a1 = paint.x * mat.decal.w;
                    let a2 = paint.y * mat.decal2.w;
                    let a3 = paint.z * mat.decal3.w;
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
                a = mix(a, mat.decal.rgb, paint.x * mat.decal.w);
            }
            // the geometry pass stores sqrt(albedo x cb0[0]^2) in the G-buffer's third target, B8G8R8A8_UNORM (docs/tech/npc-re/chara-7x-shaders.md
            // "Cible albedo du G-buffer"), and the lit pass reads it back squared (skin_ps2 l.298-299): the albedo is bounded to 1 per channel
            albedo = min(a * mat.diffuse_mul.rgb, vec3<f32>(1.0));
            // Camera samples G1.x, scene samples G1.y. The vertex shader
            // squares RGB and preserves alpha (skin_vs0.asm 287-290).
            rough = M.r * vc2.z * lip_rough * orb.w;
            skin_scene_rough = tile_roughness(scene_r, orb.y);
            sat_term = M.b;
            // skin.shpk ApplyAlphaClipOn, PS 30 (03AC862E): the diffuse atlas alpha
            // masks facial feature meshes such as scars, at g_AlphaThreshold.
            if (kind == K_SKIN_FACE && mat.mode.y > 0.5 && mat.mode.y < 1.5 && d_s.a < mat.mode.z) {
                discard;
            }
        } else if (hair) {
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
            // PS 1 writes sqrt(albedo) to a UNORM target. The translucent
            // pass shades the material directly, without that round trip.
            if (mat.mode.y < 1.5) { albedo = min(albedo, vec3<f32>(1.0)); }
            // alpha: N.a * (k (1 - vc.w) + vc.w), test against g_AlphaThreshold, or blended sat(a / threshold)
            // 8.0: lerp(alpha at bias -4, alpha, p) with p = `99936A9C` = 0 in every material read, so the sharp alpha
            let a = hair_alpha * (mat.mode.w * (1.0 - vc.w) + vc.w);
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
        } else if (kind == K_IRIS) {
            let skin = mat.skin.rgb;
            let tone = vec3<f32>(1.0) + mix(mat.iris.x, mat.iris.y, dot(skin, LUMA)) * (skin - vec3<f32>(1.0));
            let eye = mat.left_color.rgb * vc.x + mat.right_color.rgb * vc.y;
            let eye2 = mix(eye, mat.option_color.rgb, M.r * mat.iris.z);
            // lit pass (iris.shpk PS 8 lines 507-508, 868): the albedo is multiplied by cb0[0]^2 (g_DiffuseColor^2, 1.96 in
            // every player's iris material read); the geometry pass (PS 6) has no such factor
            // (the geometry pass stores sqrt of the albedo before cb0[0]^2 in an unsigned normalised target: bounded to 1 per channel,
            // then the lit pass multiplies by cb0[0]^2)
            var a_lin = D * mix(mat.sclera.rgb * tone, eye2, M.b);
            if (mat.eye_c.x > 0.0) {
                // the limbal ring (PS 6 lines 275-316 of the game before 8.0, the same in PS 13): weight = the eye's `.w` (the ring weight
                // of `m_LeftColor` / `m_RightColor`, mixed left to right by cb0[13].y) or 1 where g_IrisRingForceColor is not zero; colour
                // = the force colour squared in that case, else the option colour; profile = a smooth ramp of the distance
                // `ring_dist` between `cb0[7].z` and `cb0[7].w` (width `cb0[8].xy`). Zero weights: the albedo is not changed.
                let wl = mat.left_color.w;
                let ring_w = mix(wl, mat.right_color.w, mat.eye_c.y) * vc.y + wl * vc.x;      // l276-280
                let forced = select(0.0, 1.0, dot(mat.ring_b.xyz, vec3<f32>(1.0)) > 0.0);    // l294-296
                let ring_col = mix(mat.option_color.rgb, mat.ring_b.xyz * mat.ring_b.xyz, forced); // l293, l297
                let mid = 0.5 * (mat.ring_a.x + mat.ring_a.y);                                // l300-301
                let half_w = 0.5 * (mat.ring_a.y - mat.ring_a.x);                             // l302
                let t = ring_dist - mid;                                                      // l303
                let fade = mat.ring_a.zw + vec2<f32>(0.000001);                               // l305
                let inner = sat((t + half_w + fade.x) / fade.x);                              // l306-309
                let outer = sat((-t + half_w + fade.y) / fade.y);
                let prof = select(outer, inner, t < 0.0);                                     // l304, l310
                let p2 = prof * prof;                                                         // l311-312
                let ring_k = p2 * ((forced * (1.0 - p2) + p2) * max(forced, ring_w));         // l313-315
                a_lin = a_lin + ring_k * (ring_col - a_lin);                                  // l298, l316
            }
            let a_raw = min(a_lin, vec3<f32>(1.0));
            // metalness (`mat.iris.w`, computed on the CPU by shader_type.rs): g_IrisThickness (cb0[13].z) unless the table row of
            // the shading model 47 has back scatter / fur / a sub-surface rate (PS 8 lines 490-515); the game's row has back scatter,
            // so 0. F0 = lerp(0.04, albedo, metal) (line 505-506, with the albedo before cb0[0]^2), diffuse x (1 - metal) (867-868)
            let metal = clamp(mat.iris.w, 0.0, 1.0);
            f0 = mix(vec3<f32>(0.04), a_raw, metal);
            albedo = a_raw * mat.diffuse_mul.rgb * (1.0 - metal);
            spec_strength = mat.sclera.w;
            rough = M.g;
        } else if (kind == K_TATTOO) {
            albedo = mix(vc2, mat.option_color.rgb, N.b) * mat.diffuse_mul.rgb;
            alpha = N.a * vc.w;
            spec_strength = 0.0;
        }
        if (sat_term > 0.0) {
            albedo = albedo + 0.1 * min(2.857 * sat_term, 1.0) * (albedo * albedo - albedo);
        }
        let amb = sh_ambient(n);
        var scene_d = sun_c * sat(dot(n, ls));
        @if(MODEL_LOCAL_LIGHTS)
        let room = room_direct(in.world_position.xyz, shadow,
            RoomSurface(n, v, f0, select(select(rough, M.g, hair), skin_scene_rough, skin_kind), kind),
            RoomHair(flow, albedo, M.b));
        @if(MODEL_LOCAL_LIGHTS) {
            scene_d = scene_d + room.diffuse;
        }
        if (kind == K_IRIS) {
            // iris.shpk PS 8 lines 760-763 and 837-846 / 864-869: the camera light adds m_DiffuseSpecular.x (sat(0.5 N.L + 0.3)^2 + 0.36)
            // (a floor of 0.36, no black side), the ambient is scaled by 0.75 (0.85 when m_Param.z == 3, not read) and by the occlusion
            // (1 here: no screen-space occlusion in the sim)
            let w = sat(0.5 * dot(n, lc) + 0.3);
            let ld = scene_d + vec3<f32>(lights.camera.x * (w * w + 0.36));
            let i_d = ld + 0.75 * amb;
            // The iris geometry pass stores M.g in G1.y. The HALF type uses normalize(L + V)
            // for directional specular (directionallighting PS 1 lines 275-284), and zero camera specular.
            let half_sum = ls + v;
            let half_l = half_sum * inverseSqrt(max(dot(half_sum, half_sum), 1e-8));
            let iris_l = select(ls, half_l, mat.extra.z == 0.0);
            var spec = sun_s * min(dual_ggx(n, v, iris_l, rough, f0), vec3<f32>(100.0));
            @if(MODEL_LOCAL_LIGHTS) {
                spec = spec + room.specular;
            }
            if (mat.extra.z > 0.0) {
                spec = spec + vec3<f32>(lights.camera.y * mat.extra.z) * dual_ggx(n, v, lc, rough, f0);
            }
            color = i_d * albedo + spec_strength * (spec + env_reflection(n, v, rough, f0, ld));
            // iris.shpk PS 8 lines 539-567 (8.0) / 870-889 (7.x): the sphere uses the same LightDiffuse
            // with the camera contribution. The 8.0 radial gain adds the layer-6 mask and eye highlight rate.
            if (mat.tile.y > 0.5 && mat.eye.z >= 0.0 && mat.eye.y > 0.0) {
                let vn = vec2<f32>(dot(n, view.world_from_view[0].xyz), dot(n, view.world_from_view[1].xyz));
                let suv = vn * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5);
                let layer = clamp(i32(round(mat.eye.z)), 0, i32(textureNumLayers(sphere_tex)) - 1);
                let s = textureSampleLevel(sphere_tex, sphere_smp, suv, layer, 0.0).rgb;
                let s6 = textureSampleLevel(sphere_tex, sphere_smp, suv, min(6, i32(textureNumLayers(sphere_tex)) - 1), 0.0).r;
                let h = mat.eye.y;
                let h1 = min(h, 1.0);
                let fall = 1.0 - sat((ring_dist / max(mat.eye_c.x, 0.00001) - 0.7) * 4.0);
                let rim_w = 0.8 * lights.camera.x / 0.75;
                let k_lum = 1.1 * sat(dot(ld, LUMA)) + 0.7;
                let gain = h1 + (h - h1) * (M.b * s6 * fall);
                color = color + gain * (s * s) * (rim_w * k_lum * (0.4 + 0.6 * M.b));
            }
        } else if (hair) {
            // hair.shpk lit pass composition (PS 3 lines 597-737): ld = camera diffuse N.L + LightDiffuse (l604), ambient x 0.6 (l732),
            // specular = scene + camera light specular (l605) + environment reflection F0 0.04 (l683-696, mask.g roughness), all scaled by
            // (2 lum(albedo) + 1) mask.r^2 (l734-736); colour = i_d albedo + that (l737). AO (SSAO) = 1, wetness 0 (dry), edge term
            // cb0[11].zw = 0 (every hair material read) [supposé : g_ShaderTypeParameter row read from the constant, not from the G-buffer]
            let cos_s = dot(n, ls);
            let nl_s = sat(cos_s);
            let nl_c = sat(dot(n, lc));
            let back = hair_transmission(cos_s, M.b, mat.hair2.x);
            let ld = scene_d + sun_c * back + vec3<f32>(lights.camera.x * nl_c);
            let i_d = ld + lights.misc.z * amb;
            let strand = flow - n * dot(n, flow);
            let strand2 = dot(strand, strand);
            var spec_dir: vec3<f32>;
            if (mat.hair.x > 0.5 && strand2 > 1e-8) {
                // lobes: pi N.L times the sum, for the scene light and the camera light (l594-605, directionallighting PS 1 l555-560)
                let sh = vec3<f32>(mat.hair.y, mat.hair.z, mat.hair.w);
                let hp = mat.hair2.xyz;
                let t_s = strand * inverseSqrt(strand2);
                spec_dir = sun_s * (PI * nl_s) * hair_lobes(t_s, v, ls, M.g, M.b, albedo, sh, hp)
                    + vec3<f32>(lights.camera.y) * (PI * nl_c) * hair_lobes(t_s, v, lc, M.g, M.b, albedo, sh, hp);
            } else {
                // Fur (CHARA 5) uses DEFAULT lighting. PS 1 writes mask.g to
                // G1.y, read directly as GGX roughness in PS 3 (550-596).
                // The logarithmic exponent belongs to LEGACY lighting.
                spec_dir = sun_s * min(ggx_char(n, v, ls, M.g, f0), vec3<f32>(100.0))
                    + vec3<f32>(lights.camera.y) * ggx_char(n, v, lc, M.g, f0);
            }
            let env = env_reflection(n, v, M.g, vec3<f32>(0.04), ld);
            let k = (2.0 * dot(albedo, LUMA) + 1.0) * spec_strength;
            @if(MODEL_LOCAL_LIGHTS) {
                spec_dir = spec_dir + room.specular;
            }
            color = i_d * albedo + k * (spec_dir + env);
        } else if (skin_kind) {
            // skin PS 2/8/12 uses the same wrapped camera diffuse as iris.
            // The camera light's zw pair (14042c2c0) is (0.75, 0.85)
            // times the host gain. lights.camera.xy holds (0.75, 0.75).
            let w = sat(0.5 * dot(n, lc) + 0.3);
            let i_d = scene_d + vec3<f32>(lights.camera.x * (w * w + 0.36)) + 0.75 * amb;
            var direct: vec3<f32>;
            var camera: vec3<f32>;
            if (mat.tile.z > 0.0) {
                direct = dual_ggx(n, v, ls, skin_scene_rough, f0);
                camera = dual_ggx(n, v, lc, rough, f0);
            } else {
                direct = PI * ggx(n, v, ls, skin_scene_rough, f0);
                camera = PI * ggx(n, v, lc, rough, f0);
            }
            var spec = sun_s * min(direct, vec3<f32>(100.0)) + (lights.camera.y * (17.0 / 15.0)) * camera;
            @if(MODEL_LOCAL_LIGHTS) {
                spec = spec + room.specular;
            }
            color = i_d * albedo + spec;
        } else {
            let i_d = scene_d + vec3<f32>(lights.camera.x * sat(dot(n, lc))) + amb;
            var spec = sun_s * ggx(n, v, ls, rough, f0)
                + vec3<f32>(lights.camera.y) * ggx(n, v, lc, rough, f0);
            @if(MODEL_LOCAL_LIGHTS) {
                spec = spec + room.specular;
            }
            color = i_d * albedo + spec_strength * spec;
        }
    }

    // the glare alpha: o0.w = max(g Spec + cb4[1].w E') / max(max(Colour), 0.001), Colour before exposure (cut-out and blended passes write
    // their coverage and keep the target's alpha by their blend state: only the opaque lit pass writes the ratio)
    // The target's alpha is stored INVERTED (1 - glare alpha) up to the encode pass: every opaque writer of the scene that knows no
    // glare alpha (Bevy's own materials, the level, the clear) leaves 1 = no glare, and `post.wgsl` `encode` turns it back.
    var out_alpha = alpha;
    if (mat.mode.y < 1.5) {
        out_alpha = 1.0;
        if (glare_on && mat.mode.y < 0.5) {
            let gains = lights.glare.xz;
            let num = gains.x * glare_spec + gains.y * glare_emissive;
            let ratio = max(num.x, max(num.y, num.z)) / max(max(color.x, max(color.y, color.z)), 0.001);
            out_alpha = 1.0 - clamp(ratio, 0.0, 1.0);
        }
    }
    color = max(color, vec3<f32>(0.0)) * lights.misc.y;
    return vec4<f32>(color, out_alpha);
}
