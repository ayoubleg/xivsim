// Light shaft (`lightshaft.shpk`) pixel shader, from docs/tech/decor-re/water-shaft.md S2 (PS blob 2 PROVEN, VS blob 0
// transcribed with what the note proves; the rest is OPEN there and in docs/tech/decor.md S4b):
//
//   o.rgb = tex(s0, uv.xy).rgb * colour * tex(s1, uv.zw).rgb        o.a = 0        (blend: additive, set in shaft.rs)
//   uv.xy = mesh UV0                                          (VS `mov o1.xy, v2.xy`)
//   uv.zw = ( (R c1) . p , (R c2) . p )                      (VS `dp3 r1.z / r1.w`: c1 = cb0[1].xyz, c2 = cb0[2].xyz,
//                                                              R = cb4[3..5], p = world position; R read as the
//                                                              rotation of the instance matrix: OPEN)
//   colour = cb0[3].xyz (material constant D27C58B9)
//
// Also applied (PROVEN, note S2 03/12): the angular fall-off F and the vertex colour v3.w (see the end of `fragment`).
// NOT applied (OPEN in the note): the instance and engine terms cb4[7], cb4[6].w, cb1[3].x,
// cb3[0].w (scroll scale), the blob 1 terms, and the clamp sat(cb0[2].w cb4[6].w - 1). Where a factor is missing it
// is 1. Which VS (blob 0 or 1) the game uses is not established either.

import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_functions::get_world_from_local;
import bevy_pbr::render::mesh_view_bindings::view;

struct ShaftParams {
    // xyz cb0[1] (5926A043), w 1 when the s0 texture is bound
    c1: vec4<f32>,
    // xyz cb0[2] (C02FF1F9), w 1 when the s1 texture is bound
    c2: vec4<f32>,
    // xyz cb0[3] (D27C58B9), w cb0[3].w (71DBDA81)
    tint: vec4<f32>,
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: ShaftParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var tex0: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var smp0: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var tex1: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var smp1: sampler;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    var uv = vec2<f32>(0.0);
@if(VERTEX_UVS_A) {
    uv = in.uv;
}
    let m = get_world_from_local(in.instance_index);
    let r = mat3x3<f32>(normalize(m[0].xyz), normalize(m[1].xyz), normalize(m[2].xyz));
    let p = in.world_position.xyz;
    let uv2 = vec2<f32>(dot(r * params.c1.xyz, p), dot(r * params.c2.xyz, p));
    // Absent material slots use a neutral factor. The CPU skips shafts with unresolved texture references.
    var a = vec3<f32>(1.0);
    if params.c1.w > 0.5 {
        a = textureSample(tex0, smp0, uv).rgb;
    }
    var b = vec3<f32>(1.0);
    if params.c2.w > 0.5 {
        b = textureSample(tex1, smp1, uv2).rgb;
    }
    // vertex colour w (v3.w, PROVEN factor of the colour; 1 when the mesh has none)
    var vw = 1.0;
@if(VERTEX_COLORS) {
    vw = in.color.w;
}
    // angular fall-off F = c^2 (1 - cb0[3].w) + cb0[3].w, c = cb2[2].xyz . N_i  (note S2, l.146-152). cb2 is
    // g_CameraParameter (struct dump, ref/model_port/asm/ps_130.asm): vec4 2 = third row of m_ViewMatrix = the view-space
    // z axis in world = world_from_view column 2. N_i = world normal (cb4[3..5] . v1, read as a rotation: OPEN, so
    // normalised here).
    let n = normalize(in.world_normal);
    let c = dot(view.world_from_view[2].xyz, n);
    let f = c * c * (1.0 - params.tint.w) + params.tint.w;
    return vec4<f32>(a * params.tint.rgb * vw * f * b, 0.0);
}
