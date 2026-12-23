// Sky.shcd. The original writes a gamma-2 colour. This pass runs in the
// linear HDR target, after opaque depth and before any alpha blending.
// Reverse Z = 0 restricts the triangle to pixels at infinity.
// Sky.shcd (docs/tech/decor-re/sky-shader.md): the view
// direction Dn of the pixel, X = dot(c21.xyz, Dn), h = |Dn.y + c21.w| / (1 + c21.w), S = tex3d(sSky1, (c23.x X + c22.x,
// c23.y h + c22.y, c24.x)), out = c25.w (c25.rgb - c24.z S) + c24.z S.
struct Sky {
    world_from_clip: mat4x4<f32>,
    eye: vec4<f32>,
    c21: vec4<f32>,
    c22: vec4<f32>,
    c23: vec4<f32>,
    c24: vec4<f32>,
    c25: vec4<f32>,
    sun0: vec4<f32>,
    sun1: vec4<f32>,
    sun2: vec4<f32>,
    sun3: vec4<f32>,
    sun4: vec4<f32>,
};
@group(0) @binding(0) var<uniform> sky: Sky;
@group(0) @binding(1) var sky_tex: texture_3d<f32>;
@group(0) @binding(2) var sky_smp: sampler;

struct SkyOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn fullscreen(@builtin(vertex_index) i: u32) -> SkyOut {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    let ndc = uv * 2.0 - 1.0;
    return SkyOut(vec4<f32>(ndc, 0.0, 1.0), ndc);
}

// Sun.shcd: project the disk, six rays and wide halo into the sky only.
// The render pass tests zero reverse depth before transparent hair or cloud coverage.
fn sunlight(ndc: vec2<f32>) -> vec3<f32> {
    if (sky.sun4.w <= 0.0) { return vec3<f32>(0.0); }
    let p = (ndc * vec2<f32>(1.0, -1.0) + vec2<f32>(1.0) - 2.0 * sky.sun0.zw) * sky.sun0.xy;
    let d2 = dot(p, p);
    let halo = sky.sun4.w / (1.0 + d2);
    // Beyond this bound even the slowest ray falls below the isotropic halo.
    if (d2 * (-sky.sun2.x - 1.0) > 3.0) { return halo * sky.sun4.rgb; }
    // With c1.xy = (3, 0), cos(3*atan2(p.x,-p.y)) is a cubic.
    let c = -p.y * inverseSqrt(max(d2, 1.0e-12));
    let ray = clamp(abs(c * (4.0 * c * c - 3.0)), 1.0e-16, 1.0);
    let exponent = sky.sun1.z * exp2(vec3<f32>(-13.287712, -6.643856, 0.0) * d2);
    let falloff = exp(d2 * sky.sun2);
    let rays = exp2(log2(ray) * exponent) * sky.sun1.w * falloff.rgb;
    let disk = min(falloff.w, sky.sun3.w) * sky.sun3.rgb;
    return max(max(rays, disk), vec3<f32>(halo)) * sky.sun4.rgb;
}

@fragment
fn background(in: SkyOut) -> @location(0) vec4<f32> {
    let wp = sky.world_from_clip * vec4<f32>(in.ndc, 1.0, 1.0);
    let dn = normalize(wp.xyz / wp.w - sky.eye.xyz);
    let x = dot(sky.c21.xyz, dn);
    let h = abs(dn.y + sky.c21.w) / (1.0 + sky.c21.w);
    let uvw = vec3<f32>(sky.c23.x * x + sky.c22.x, sky.c23.y * h + sky.c22.y, sky.c24.x);
    let s = textureSample(sky_tex, sky_smp, uvw).rgb * sky.c24.z;
    // c25.w >= 1: the game draws the Clear pass instead (sky1.c l.729-764: `cClearColor = c25.rgb * c25.w * e`)
    let sky_rgb = select(sky.c25.w * (sky.c25.rgb - s) + s, sky.c25.rgb * sky.c25.w, sky.c25.w >= 1.0);
    let stored = max(sky_rgb + sunlight(in.ndc), vec3<f32>(0.0));
    // The scene stores the inverse of the glare mask. The sky has no glare.
    return vec4<f32>(stored * stored, 1.0);
}
