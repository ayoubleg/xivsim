// Shadow pass of the game models (Bevy renders the shadow map of the directional light with the material's prepass shaders).
// Only what decides whether a pixel is there: cut-outs for face skin, hair, legacy coverage and generic materials.
// Materials that are not solid (blended, multiplied: the veils, the eyelid
// shadow, the tattoo layers) cast nothing: every pixel is dropped. Opaque materials have no fragment stage at all (Bevy's
// depth-only pipeline), this shader runs for the test and blended ones only.

import bevy_pbr::prepass::io::VertexOutput;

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
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> mat: XivMaterialUniform;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var diffuse_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var diffuse_smp: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var normal_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var normal_smp: sampler;

const K_LEGACY_B: u32 = 0u;
const K_LEGACY_A: u32 = 1u;
const K_LEGACY_C: u32 = 2u;
const K_SKIN_FACE: u32 = 4u;
const K_HAIR: u32 = 6u;
const K_HAIR_FACE: u32 = 7u;
const K_TATTOO: u32 = 9u;
const K_TRANSPARENCY: u32 = 10u;
const K_GENERIC: u32 = 12u;
const K_HAIR_LASH: u32 = 14u;
const K_OCCLUSION: u32 = 15u;

fn sat(x: f32) -> f32 { return clamp(x, 0.0, 1.0); }

@fragment
fn fragment(in: VertexOutput) {
    var uv = vec2<f32>(0.0);
@if(VERTEX_UVS_A) {
    uv = in.uv;
}
    var vc = vec4<f32>(1.0);
@if(VERTEX_COLORS) {
    vc = in.color;
}
    let kind = u32(mat.mode.x + 0.5);
    // blended, premultiplied, multiplied: not a solid surface
    if (mat.mode.y > 1.5) { discard; }
    if (kind == K_OCCLUSION || kind == K_TATTOO || kind == K_TRANSPARENCY) { discard; }
    if (mat.mode.y < 0.5) { return; }

    if (kind == K_SKIN_FACE) {
        // skin.shpk ApplyAlphaClipOn, PS 34 (E412A2D4): diffuse.a times vertex.a, using the shadow threshold.
        let a = textureSampleBias(diffuse_tex, diffuse_smp, uv, mat.misc.z).a * vc.w;
        if (a < mat.mode.w) { discard; }
    } else if (kind == K_HAIR || kind == K_HAIR_FACE || kind == K_HAIR_LASH) {
        // the opaque hair pass: alpha N.a (k (1 - vc.w) + vc.w) against g_AlphaThreshold (the sharp alpha when extended or biased)
        let bias = select(0.0, mat.misc.z, mat.ext.x > 0.5 || mat.misc.z < -0.5);
        let n_alpha = textureSampleBias(normal_tex, normal_smp, uv, bias).a;
        let a = n_alpha * (mat.mode.w * (1.0 - vc.w) + vc.w);
        if (a < mat.mode.z) { discard; }
    } else if (kind == K_LEGACY_B || kind == K_LEGACY_A || kind == K_LEGACY_C) {
        // coverage of the legacy cut-outs: sat(AO / threshold), texels below 1/255 dropped
        var ao = 1.0;
        if (mat.has.y > 0.5) { ao = textureSample(normal_tex, normal_smp, uv).b * (mat.mode.w * (1.0 - vc.w) + vc.w); }
        var cov = ao;
        if (mat.mode.z > 0.0) { cov = sat(ao / mat.mode.z); }
        if (cov < 1.0 / 255.0) { discard; }
    } else if (kind == K_GENERIC) {
        var a = 1.0;
        if (mat.has.x > 0.5) { a = textureSample(diffuse_tex, diffuse_smp, uv).a; }
        if (a * mat.generic_color.a < mat.mode.z) { discard; }
    }
}
