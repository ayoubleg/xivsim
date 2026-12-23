// Evercold river.shpk, material node 0x7EA753AA, colour pass VS 1 / PS 6.
// Wave/foam UVs, channel weights, normal maps and the reflection lookup come from
// that pass. The creator has no opaque colour/depth copies. Transmission uses the
// material tint and ordinary alpha blending in linear space; screen refraction,
// light accumulations, shore depth fades and caustics are omitted.

import bevy_pbr::render::mesh_functions::{get_world_from_local, mesh_normal_local_to_world};
import bevy_pbr::render::mesh_view_bindings::{globals, view};

struct RiverParams { rows: array<vec4<f32>, 11>, };

// The prefix of GpuLevelHeader shared with other decor passes.
struct RiverLighting {
    sh_r: vec4<f32>,
    sh_g: vec4<f32>,
    sh_b: vec4<f32>,
    misc: vec4<f32>,
    ctl: vec4<f32>,
    att: vec4<f32>,
    refl: vec4<f32>,
    bg_amb: vec4<f32>,
    vol: array<vec4<f32>, 3>,
    sky: array<vec4<f32>, 3>,
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: RiverParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var wave_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var wave_smp: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var foam_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var foam_smp: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var env_tex: texture_cube<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(6) var env_smp: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(7) var<storage, read> light: RiverLighting;
@group(constants::MATERIAL_BIND_GROUP) @binding(8) var fresnel_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(9) var fresnel_smp: sampler;

const LUMA: vec3<f32> = vec3<f32>(0.298910, 0.586610, 0.114480);

struct RiverVertex {
    @builtin(instance_index) instance: u32,
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec4<f32>,
    @location(3) binormal: vec4<f32>,
    @location(4) uv0: vec4<f32>,
    @location(5) uv1: vec4<f32>,
    @location(6) uv2: vec2<f32>,
    @location(7) color: vec4<f32>,
    @location(8) reflection_weight: f32, // POSITION.w
};

struct RiverVaryings {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tangent: vec3<f32>,
    @location(3) binormal: vec3<f32>,
    @location(4) wave0: vec4<f32>,
    @location(5) wave1: vec4<f32>,
    @location(6) whitecap01: vec4<f32>,
    @location(7) whitecap2: vec2<f32>,
    @location(8) color: vec4<f32>,
    @location(9) reflection_weight: f32,
};

@vertex
fn vertex(in: RiverVertex) -> RiverVaryings {
    let m = get_world_from_local(in.instance);
    let phase = fract(globals.time * params.rows[6].w);
    let world = m * vec4<f32>(in.position, 1.0);
    var out: RiverVaryings;
    out.clip = view.clip_from_world * world;
    out.world = world.xyz;
    out.normal = mesh_normal_local_to_world(in.normal, in.instance);
    out.tangent = normalize((m * vec4<f32>(in.tangent.xyz, 0.0)).xyz);
    // Both creator plates use the packed neutral (127,127,127) when a second
    // tangent is unset. Rebuild that axis from the supplied normal and tangent.
    var binormal = (m * vec4<f32>(in.binormal.xyz, 0.0)).xyz;
    if dot(in.binormal.xyz, in.binormal.xyz) < 0.001 {
        binormal = cross(out.tangent, out.normal) * in.tangent.w;
    }
    out.binormal = normalize(binormal);
    out.wave0 = in.uv0.xyxy * params.rows[0] - phase * vec4<f32>(0.0, params.rows[2].x, 0.0, params.rows[2].y);
    out.wave1 = in.uv0.zwzw * params.rows[1] - phase * vec4<f32>(0.0, params.rows[2].z, 0.0, params.rows[2].w);
    out.whitecap01 = in.uv1 * params.rows[7] - phase * vec4<f32>(0.0, params.rows[6].x, 0.0, params.rows[6].y);
    out.whitecap2 = in.uv2 * params.rows[8].xy - vec2<f32>(0.0, phase * params.rows[6].z);
    out.color = in.color;
    out.reflection_weight = in.reflection_weight;
    return out;
}

fn wave_normal(uv: vec4<f32>, n: vec3<f32>, axis: vec3<f32>) -> vec3<f32> {
    let a = textureSample(wave_tex, wave_smp, uv.xy).xy;
    let b = textureSample(wave_tex, wave_smp, uv.zw).xy;
    let xy = (a + b) * 0.5 - 0.5;
    let z = sqrt(max(0.25 - dot(xy, xy), 1.0e-6));
    let tn = normalize(vec3<f32>(xy * params.rows[9].w, z));
    let along = normalize(axis);
    return normalize(tn.x * cross(along, n) + tn.y * along + tn.z * n);
}

fn reflected_light(r: vec3<f32>) -> vec3<f32> {
    let probe = vec4<f32>(r, 1.0);
    let sky = clamp(vec3<f32>(dot(probe, light.sky[0]), dot(probe, light.sky[1]), dot(probe, light.sky[2])), vec3<f32>(0.0), vec3<f32>(1.0)) * light.ctl.w;
    let vol = clamp(vec3<f32>(dot(probe, light.vol[0]), dot(probe, light.vol[1]), dot(probe, light.vol[2])), vec3<f32>(0.0), vec3<f32>(1.0)) * light.ctl.z;
    let sky_luma = dot(sky, LUMA);
    var result = mix(sky, vol, min(sky_luma / max(dot(vol, LUMA) + sky_luma, 1.0e-6), 0.5));
    let e = textureSampleLevel(env_tex, env_smp, r, 2.16);
    let decoded = e.rgb * e.rgb / (e.a + 0.0001) * light.refl.x + light.refl.y;
    result = mix(result, vol * decoded, e.a * light.ctl.y);
    return mix(2.356194 * result, decoded, light.refl.z * light.ctl.y);
}

@fragment
fn fragment(in: RiverVaryings) -> @location(0) vec4<f32> {
    let n = normalize(in.normal);
    let first = wave_normal(in.wave0, n, in.binormal);
    let second = wave_normal(in.wave1, n, in.tangent);
    let waves = normalize(mix(first, second, clamp(in.color.w, 0.0, 1.0)));
    let v = normalize(view.world_position - in.world);
    let reflection_normal = normalize(mix(n, waves, 0.1));
    let reflection_dir = normalize(reflect(-v, reflection_normal));

    let n_view = (view.view_from_world * vec4<f32>(waves, 0.0)).xyz;
    let tilt = length(n_view.xz);
    let foam_r = textureSample(foam_tex, foam_smp, in.whitecap01.xy + tilt * vec2<f32>(0.01, 0.02)).r;
    let foam_g = textureSample(foam_tex, foam_smp, in.whitecap01.zw + tilt * vec2<f32>(0.02, 0.04)).g;
    let foam_b = textureSample(foam_tex, foam_smp, in.whitecap2 + vec2<f32>(0.1 * tilt)).b;
    let foam = clamp(dot(in.color.rgb, vec3<f32>(foam_r, foam_g, foam_b)), 0.0, 1.0);

    let probe = vec4<f32>(n, 1.0);
    let ambient = max(vec3<f32>(dot(probe, light.sh_r), dot(probe, light.sh_g), dot(probe, light.sh_b)), vec3<f32>(0.0));
    let cosine = clamp(dot(v, n), 0.0, 1.0);
    let fresnel = textureSampleLevel(fresnel_tex, fresnel_smp, vec2<f32>(cosine, 0.25), 0.0).r;
    let reflection = fresnel * params.rows[8].w * clamp(in.reflection_weight, 0.0, 1.0) * reflected_light(reflection_dir);

    // Approximate RGB transmission with a single opacity for the creator camera.
    let tint = clamp(params.rows[4].rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    let surface = ambient * mix(params.rows[3].rgb, tint, cosine) + reflection;
    let whitecap = ambient * params.rows[5].rgb;
    let opacity = 1.0 - dot(tint, LUMA);
    let alpha = mix(opacity, 1.0, foam);
    return vec4<f32>(max(mix(surface, whitecap, foam), vec3<f32>(0.0)), alpha);
}
