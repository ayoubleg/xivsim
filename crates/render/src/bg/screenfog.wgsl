// Distance fog of the level as a screen pass: `shader/sm5/posteffect/Fog_GU.shcd` of the game (ps_5_0, 101 slots), transcribed
// from its disassembly (docs/tech/decor-re/screen-fog.md, French). Input = the depth of the opaque level; output = (fog colour in
// the stored domain, weight), blended SrcAlpha / OneMinusSrcAlpha onto the stored scene (the .shcd holds no blend state: the
// shader reads no scene colour and writes a weight, so a straight alpha blend is the only reading; OPEN, note S6).
//
//   P      = world point of the pixel (inverse view-projection of (ndc, depth), asm: cb3 = cC2W rows . (ndc, depth, 1) / w)
//   z      = linear view depth; LUT.R, LUT.G at u = lutX + lutY * z, v = 0.5; both zeroed where depth <= 0 (asm: ge / movc)
//   skymix = mix(fogColor, sky, LUT.G)    sky = the sky target t1: NOT available here (the sky is painted by the encode pass
//                                         after the level, post.wgsl): LUT.G has no reader, skymix = fogColor (x S, fog.rs)
//   cfog, F = the exponential height fog of `fog_apply` / vfog.wesl (same constants, asm l.20-72 of the listing), but the two
//             densities (cb2[0].z, cb2[1].z) are multiplied by 0.693 (`[0x14215d488]`, `140368c00`): the shader itself holds no
//             compensation (re-disassembled: `exp` = exp2 of the product x * density, no 1 / 0.693), see fog-tint.md section 5
//   out    = ( mix(skymix, cfog, sat(F)),  max(LUT.R, F) )
// The listing's last branch (cb1[2].w != 1.0, a 3D volume map t3) is not taken: cb1[2].w = sunDir.w = 1.0 (fog-lut.md section 6).
// Sky pixels (depth = 0) are drawn like the game does: the depth is floored at cb1[5].w = near / far (asm `max r2.z, r0.z,
// cb1[5].w`), which places them on the far plane (fog-tint.md section 2.4); LUT = 0 there; alpha = F.

struct Params {
    world_from_clip: mat4x4<f32>,
    view_from_clip: mat4x4<f32>,
    // xyz = camera position; w = cb1[5].w, the depth floor near / far of the camera
    eye: vec4<f32>,
};
struct Fog {
    // the shared block of fog.rs: a[0..10] = bg.wesl's, a[12] = (lutParamX, lutParamY), a[13 + i] = LUT texels (2i, 2i + 1) as (R, G, R, G)
    a: array<vec4<f32>, 141>,
};
@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var<storage, read> fog: Fog;
@group(0) @binding(2) var scene_depth: texture_depth_2d;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

// `[0x14215d488]` = 0.6930000186: the factor `140368c00` applies to fogDensity and fogDensity2 of cExpHeightFogParam (Fog_GU only)
const FOG_DENSITY_FACTOR: f32 = 0.693;

fn lut_texel_r(i: u32) -> f32 {
    let v = fog.a[13u + i / 2u];
    return select(v.x, v.z, (i & 1u) == 1u);
}

// LUT.R at a linear view depth (asm: u = cb1[4].w * z + cb1[3].w), clamp, linear filter between texel centres
fn lut_r(z: f32) -> f32 {
    let u = clamp(fog.a[12].x + fog.a[12].y * z, 0.0, 1.0);
    let t = clamp(u * 256.0 - 0.5, 0.0, 255.0);
    let i = min(u32(floor(t)), 254u);
    let f = t - f32(i);
    return mix(lut_texel_r(i), lut_texel_r(i + 1u), f);
}

@fragment
fn fs(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let dim = textureDimensions(scene_depth);
    let px = vec2<i32>(frag.xy);
    if px.x >= i32(dim.x) || px.y >= i32(dim.y) || fog.a[0].w <= 0.5 {
        discard;
    }
    let d = textureLoad(scene_depth, px, 0);
    // asm: ndc.z = max(depth, cb1[5].w); a pixel without depth lands on the far plane
    let ndc = vec4<f32>(frag.x / f32(dim.x) * 2.0 - 1.0, 1.0 - frag.y / f32(dim.y) * 2.0, max(d, p.eye.w), 1.0);
    let wp = p.world_from_clip * ndc;
    let pos = wp.xyz / wp.w;
    let vp = p.view_from_clip * ndc;
    let z = -vp.z / vp.w;
    // asm: LUT x (depth > 0 ? 1 : 0)
    let lut = select(0.0, lut_r(z), d > 0.0);

    let fog_colour = fog.a[0].xyz;
    let rel = pos - p.eye.xyz;
    let d2 = max(dot(rel, rel), 1.0e-12);
    let inv_d = inverseSqrt(d2);
    let dist = d2 * inv_d;
    let dir = rel * inv_d;
    let y = pos.y - fog.a[5].w;
    let start = max(fog.a[1].x, 0.0);
    let k = 1.0 - start * inv_d;
    let x = k * dist;
    let fall1 = max(fog.a[2].x, 0.0001);
    let fall2 = max(fog.a[2].w, 0.0001);
    let dens1 = exp2(-(fall1 * (y - fog.a[1].w)) * 0.545968);
    let dens2 = exp2(-(fall2 * (y - fog.a[2].z)) * 0.545968) * (fog.a[2].y * FOG_DENSITY_FACTOR);
    let dens = dens1 * (fog.a[1].z * FOG_DENSITY_FACTOR) + dens2;
    let t = max(min(exp2(-x * dens), 1.0), fog.a[1].y);
    let di = max(k * dist - fog.a[3].x, 0.0);
    let g = 1.0 - min(exp2(-di * dens), 1.0);
    let sun = fog.a[5].xyz;
    let dp = clamp(dot(dir, sun), 0.0, 1.0);
    let lobe = select(0.0, pow(dp, max(fog.a[3].z, 1.0)), dp > 0.0);
    let di_lobe = lobe * fog.a[4].w * fog.a[4].w * fog.a[4].xyz;
    let c = dir.y * 1.075 - 0.075;
    let a = c * 12740000.0;
    let b = sqrt(a * a + 407936008192.0);
    let trans = exp2((-c * 12740000.0 + b) * -0.00001);
    let cos_s = dot(-dir, sun);
    let o = (cos_s * cos_s + 1.0) * (1.0 - trans);
    let cfog = max(fog_colour + vec3<f32>(o * 0.059683) + di_lobe * g, vec3<f32>(0.0));
    let f_raw = (1.0 - t) * fog.a[3].w;
    let skymix = max(fog_colour, vec3<f32>(0.0));
    let rgb = mix(skymix, cfog, clamp(f_raw, 0.0, 1.0));
    return vec4<f32>(rgb, min(max(lut, f_raw), 1.0));
}
