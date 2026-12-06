// Vertical fog (`verticalfog.shpk`, VS 0 + PS 0 = the default keys of a material without keys), from
// docs/tech/decor-re/verticalfog.md (asm lines cited there: blob 6 = PS, blob 0 = VS). Output = (rgb, alpha) with a straight
// alpha blend set by Bevy's AlphaMode::Blend (the .shpk holds no blend state: OPEN, note S6).
//
//   F      = sat((1 - T) * useHeightFogUpdate)                         exponential fog of g_FogParameter (PS l.156-187)
//   col    = mix(skymix, fogRGB1, F)                                    (l.226-229, 248)
//   h      = max(s * (Yf - Ys) * cb4[1].w * |cb0[3].y|, 0)              (l.230-243), s = sign(cb0[3].y)
//   a      = min(h, cb0[0].w)                                           (l.244)
//   tint   = mix(cb4[2].rgb, cb4[1].rgb, 1 / (1 + cb0[3].z * h))        (l.245-247)
//   out    = mix(cb0[0].rgb * tint, col, max(F, LUT.R))                 (l.248-250)
//
// cb4 = g_Parameter: cb4[1].xyz / cb4[2].xyz / cb4[1].w = the ENVB kind 7 of the weather (S x colour 0, S x radiance colour, f4),
// S = the exposure factor (fog.rs): writer `1402bb560`, proven (docs/tech/decor-re/fog-tint.md section 1); f4 is the thickness
// scale (f5 goes to cb4[2].w, which the PS does not read).
//
// NOT PROVEN, documented placeholders (note S5):
//  - Ys, the world height of the scene behind the pixel (t0 depth + inverse view-projection): read from a COPY of the opaque
//    level's depth taken before the transparent pass (bg/depth.rs; Bevy's transparent pass cannot sample its own depth).
//    Without a depth (sky pixel, lowest quality) Ys = NO_DEPTH_Y: nothing found below the plane, h saturates, a = cb0[0].w;
//  - the sky target t1 (not drawn in the level pass: skymix = fogColor, as LUT.G = 0 in fog.rs), LUT, sunDir, angleAtten
//    (the placeholders of fog.rs, read from the same storage buffer as bg.wesl).
// The game computes in the stored domain (sqrt of linear): the result is squared back, like `fog_apply`.

import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_view_bindings::view;

struct VfogParams {
    // g_MaterialParameter, cb0[0..5] (note S1): [0] colour.rgb + alpha cap, [3].y thickness scale, [3].z tint fall-off
    c: array<vec4<f32>, 5>,
};
struct Fog {
    // a[0..10] = bg.wesl's block; a[10] = (cb4[1].xyz, cb4[1].w), a[11] = (cb4[2].xyz, 1 = kind 7 present), from ENVB kind 7
    // a[12] = (lutParamX, lutParamY), a[13 + i] = texels (2i, 2i + 1) of the weight table as (R, G, R, G): fog.rs `FogLut`
    a: array<vec4<f32>, 141>,
};
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: VfogParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<storage, read> fog: Fog;

fn lut_texel_r(i: u32) -> f32 {
    let v = fog.a[13u + i / 2u];
    return select(v.x, v.z, (i & 1u) == 1u);
}

// LUT.R at a view depth (-v6.z): u = lutParamX - lutParamY * v6.z (PS l.215-218), clamp, linear filter between texel centres
fn lut_r(depth: f32) -> f32 {
    let u = clamp(fog.a[12].x + fog.a[12].y * depth, 0.0, 1.0);
    let t = clamp(u * 256.0 - 0.5, 0.0, 255.0);
    let i = min(u32(floor(t)), 254u);
    let f = t - f32(i);
    return mix(lut_texel_r(i), lut_texel_r(i + 1u), f);
}

// copy of the opaque level's depth (bg/depth.rs): reverse-Z, 0 = nothing drawn; 1 x 1 and never written at the lowest quality
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var scene_depth: texture_depth_2d;

// world height of the scene behind the pixel when there is none (sky, or depth switched off by the quality)
const NO_DEPTH_Y: f32 = -1.0e6;

// Ys (PS l.230-236): height of the scene point behind the pixel, from the depth and the inverse view-projection (rows 1 and 3
// of m_InverseViewProjectionMatrix = y / w of `world_from_clip`), in the game frame like Yf
fn scene_height(frag: vec2<f32>) -> f32 {
    let dim = textureDimensions(scene_depth);
    let px = vec2<i32>(frag);
    if px.x < 0 || px.y < 0 || px.x >= i32(dim.x) || px.y >= i32(dim.y) {
        return NO_DEPTH_Y;
    }
    let d = textureLoad(scene_depth, px, 0);
    if d <= 0.0 {
        return NO_DEPTH_Y;
    }
    let uv = (frag - view.viewport.xy) / view.viewport.zw;
    let w = view.world_from_clip * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, d, 1.0);
    return w.y / w.w - fog.a[5].w;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let p = in.world_position.xyz;
    var f = 0.0;                                                  // F
    var fog_colour = vec3<f32>(0.0);
    var col = vec3<f32>(0.0);                                     // col (d)
    if fog.a[0].w > 0.5 {
        fog_colour = fog.a[0].xyz;                                // cb3[0].xyz
        let rel = p - view.world_position;                        // l.159-160: P - cameraPos
        let d2 = max(dot(rel, rel), 1.0e-12);
        let inv_d = inverseSqrt(d2);
        let d = d2 * inv_d;
        let dir = rel * inv_d;
        let y = p.y - fog.a[5].w;                                 // game-frame height (l.156)
        let start = max(fog.a[1].x, 0.0);
        let k = 1.0 - start * inv_d;
        let x = k * d;                                            // d - startDistance
        let fall1 = max(fog.a[2].x, 0.0001);                      // l.157
        let fall2 = max(fog.a[2].w, 0.0001);
        let dens1 = exp2(-(fall1 * (y - fog.a[1].w)) * 0.545968);
        let dens2 = exp2(-(fall2 * (y - fog.a[2].z)) * 0.545968) * fog.a[2].y;
        let dens = dens1 * fog.a[1].z + dens2;
        let t = max(min(exp2(-x * dens), 1.0), fog.a[1].y);
        let di = max(k * d - fog.a[3].x, 0.0);
        let g = 1.0 - min(exp2(-di * dens), 1.0);
        let sun = fog.a[5].xyz;
        let dp = clamp(dot(dir, sun), 0.0, 1.0);
        let lobe = select(0.0, pow(dp, max(fog.a[3].z, 1.0)), dp > 0.0);
        let di_lobe = lobe * fog.a[4].w * fog.a[4].w * fog.a[4].xyz;
        let c = dir.y * 1.075 - 0.075;                            // l.191
        let a = c * 12740000.0;
        let b = sqrt(a * a + 407936008192.0);
        let trans = exp2((-c * 12740000.0 + b) * -0.00001);
        let cos_s = dot(-dir, sun);
        let o = (cos_s * cos_s + 1.0) * (1.0 - trans);
        let cfog = max(fog_colour + vec3<f32>(o * 0.059683) + di_lobe * g, vec3<f32>(0.0));   // fogRGB1
        f = clamp((1.0 - t) * fog.a[3].w, 0.0, 1.0);
        // skymix (l.222-226): mix(fogColor, sky t1, LUT.G) with the sky not drawn here = fogColor, then (1 - A)
        let atten = clamp((fog.a[6].x - rel.y * inv_d) * fog.a[6].y, 0.0, 1.0) * fog.a[6].z;
        let skymix = max(fog_colour, vec3<f32>(0.0)) * (1.0 - atten);
        col = mix(skymix, cfog, f);
    }
    // no kind 7 block for this weather: no tint established, nothing is drawn (never a white veil)
    if fog.a[11].w < 0.5 {
        discard;
    }
    // (e) thickness under the fog plane
    let yf = p.y - fog.a[5].w;                                    // Yf = TEXCOORD1.y
    let s = sign(params.c[3].y);
    let h = max(s * (yf - scene_height(in.position.xy)) * fog.a[10].w * abs(params.c[3].y), 0.0);   // cb4[1].w = kind 7 scale
    let alpha = min(h, params.c[0].w);
    let t_near = fog.a[10].xyz;                                   // cb4[1].xyz = kind 7 colour 0
    let t_far = fog.a[11].xyz;                                    // cb4[2].xyz = kind 7 radiance colour
    let tint = mix(t_far, t_near, 1.0 / (1.0 + params.c[3].z * h));
    let depth = -(view.view_from_world * vec4<f32>(p, 1.0)).z;   // -v6.z, view-space depth
    let a_fog = max(f, lut_r(depth));                             // max(F, LUT.R) (l.221, 249)
    let out_s = mix(params.c[0].xyz * tint, col, a_fog);
    return vec4<f32>(out_s * out_s, alpha);
}
