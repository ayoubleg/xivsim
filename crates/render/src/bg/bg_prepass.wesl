// Depth pre-pass of the level geometry (bg material). Only what decides whether a pixel is there: the alpha test of bg.wesl, on the
// same texel (scrolled UV, map factor) and the same threshold. Opaque materials have no fragment stage at all (Bevy's depth-only
// pipeline); this shader runs for the alpha-tested ones. The colour pass then shades each pixel once: it passes the depth test only
// where its depth equals the pre-pass depth (same vertex stage, same position), so the image is the one of the pass alone.

import bevy_pbr::prepass::io::VertexOutput;

struct BgParams {
    diffuse_mul: vec4<f32>,
    emissive: vec4<f32>,
    flags: vec4<f32>,
    scroll: vec4<f32>,
    uv_dn: vec4<f32>,
    uv_s: vec4<f32>,
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: BgParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(15) var<storage, read> uv_clock: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var diffuse_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var diffuse_smp: sampler;

@fragment
fn fragment(in: VertexOutput) {
    var uv = vec2<f32>(0.0);
@if(VERTEX_UVS_A) {
    uv = in.uv;
}
    var uvs = uv;
    if any(params.scroll.xy != vec2<f32>(0.0)) {
        uvs = uv + uv_clock.x * params.scroll.xy;
    }
    let d = textureSample(diffuse_tex, diffuse_smp, uvs * params.uv_dn.xy);
    if params.flags.x > 0.0 && d.a < params.flags.x {
        discard;
    }
}
