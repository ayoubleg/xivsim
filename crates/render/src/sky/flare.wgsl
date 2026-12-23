// LensFlareVS and LensFlarePS (Bench80). The scene pass blends the resulting gamma2 RGB additively.

struct Flare {
    c0: vec4<f32>,
    c1: vec4<f32>,
    c2: vec4<f32>,
    c3: vec4<f32>,
    window: vec4<f32>,
}

struct FlareVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) tint: vec3<f32>,
    @location(1) uv: vec2<f32>,
}

@group(0) @binding(0) var<uniform> flare: Flare;
@group(0) @binding(1) var depth_tex: texture_depth_2d;

// Half pairs from the benchmark's 140364c80 transform and the reproducible xorshift128
// seed in solar.rs. The client fills this stream from its shared RNG at initialization.
var<private> ghost_pairs = array<u32, 200>(
    0x2ed4c107u, 0x3ac4b9fau, 0x386e391du, 0x3158ba87u, 0x2de43b3bu, 0x36702dd4u, 0x346cc055u, 0x3b91b8f2u,
    0x2eafb7ccu, 0x32f63867u, 0x3b5337eau, 0x3915397du, 0x3230b94fu, 0x300eb705u, 0x31ee3be2u, 0x320cb33bu,
    0x38a7bf6au, 0x3a4139a6u, 0x3b5539d0u, 0x3bbb2deau, 0x3830b41du, 0x3bd4ad33u, 0x3bcabd91u, 0x321ebdadu,
    0x3a6db902u, 0x32d1ba25u, 0x2590b9f3u, 0x3b3fb906u, 0x3204303cu, 0x3433c012u, 0x3845af53u, 0x31fdc0ecu,
    0x3214bda8u, 0x331a3750u, 0x3a7b3b5du, 0x3b6530beu, 0x3964ba9eu, 0x38d2b01bu, 0x36ab2cb2u, 0x39792c12u,
    0x391eb70eu, 0x2f0cbc77u, 0x3ba6c0cbu, 0x320cbbc7u, 0x3a63bda6u, 0x3764ad54u, 0x3049bfb9u, 0x39db3beau,
    0x358929ceu, 0x3b9b3b5au, 0x316f3a0au, 0x3a0c2321u, 0x37a5c20au, 0x35d83b48u, 0x3900b411u, 0x3a75b9d9u,
    0x2c60b9a5u, 0x3bde3743u, 0x34e7aba7u, 0x39bcb817u, 0x38ccba16u, 0x369bb90bu, 0x3a1ec138u, 0x38ddb3f4u,
    0x39e3c12du, 0x3107b818u, 0x38ac3160u, 0x24e1c3a5u, 0x24d8bd48u, 0x38ddba34u, 0x3906398du, 0x314e366cu,
    0x351b3742u, 0x3813be52u, 0x373bbbcbu, 0x3272b6a4u, 0x3b383746u, 0x319fb494u, 0x3bddb0c7u, 0x3b12b142u,
    0x3abf3983u, 0x3b0eb363u, 0x2de9b8cbu, 0x343c342fu, 0x286e3ad7u, 0x37ff3b58u, 0x39c62b46u, 0x38a632deu,
    0x35443975u, 0x25b53628u, 0x38b93ae8u, 0x3be5ad5bu, 0x37f3bcf8u, 0x325cc224u, 0x33ccc2e0u, 0x3aeb3bb4u,
    0x3986b70eu, 0x3b1fb955u, 0x34c2387au, 0x36813affu, 0x399cc35du, 0x3abc3928u, 0x2e22b8fau, 0x31d9be3au,
    0x394bb8f4u, 0x359eada1u, 0x3830c202u, 0x3079b0a4u, 0x2e743422u, 0x3a90c045u, 0x32a8bc39u, 0x3a8c3992u,
    0x38b02c57u, 0x387fc1a9u, 0x34c3bb12u, 0x388fbb52u, 0x3155399au, 0x37a1c0dau, 0x3805c1a3u, 0x361ea87du,
    0x39643917u, 0x3b07b303u, 0x386ebcc6u, 0x3348bb92u, 0x3311c315u, 0x3bff36f6u, 0x3780b2b6u, 0x348dc3f6u,
    0x3433c396u, 0x2f413777u, 0x3b48c2f3u, 0x3b0fc26du, 0x39dd8d60u, 0x3b9a37beu, 0x36023303u, 0x3bd93902u,
    0x3b9fbb67u, 0x3b37ba19u, 0x34ed3a74u, 0x38bb360du, 0x380fb42bu, 0x3bfdbe9fu, 0x3928392eu, 0x2ababae3u,
    0x304abc88u, 0x3624c01au, 0x30f3b805u, 0x30b9b9c2u, 0x38abb3cdu, 0x3840c186u, 0x3664c323u, 0x385cbd71u,
    0x3bdd2f0au, 0x38eebc9eu, 0x39143143u, 0x2dba3b76u, 0x391d3550u, 0x37c8ae96u, 0x39bb302bu, 0x35003bb7u,
    0x33b9c0fcu, 0x305b2da7u, 0x392fbf02u, 0x3143bd1au, 0x32c9c04du, 0x3acb345au, 0x3b12b85fu, 0x363936d2u,
    0x3a6533e5u, 0x38cf3212u, 0x3a9eba5cu, 0x36e7bce9u, 0x37b3b9dbu, 0x3bfb34a8u, 0x2d6338bcu, 0x3b83bf1au,
    0x266cb7ecu, 0x3942b870u, 0x3106b5b1u, 0x2113c0c6u, 0x352dc356u, 0x3972c16au, 0x330c3a70u, 0x3675c091u,
    0x38372e63u, 0x35f1b7eeu, 0x38aebad6u, 0x21fe3a61u, 0x373fb8c7u, 0x3bcb3bdfu, 0x2c9e3bddu, 0x38023586u,
    0x384c379fu, 0x396b29cdu, 0x39b7c23fu, 0x2f35af66u, 0x30f3c311u, 0x3511c26bu, 0x3b5cb771u, 0x3816baa3u,
);

fn sun_green() -> f32 {
    let size = textureDimensions(depth_tex);
    let bounds = vec2<i32>(size) - vec2<i32>(1);
    var visible = 0.0;
    for (var y = 0u; y < 4u; y++) {
        for (var x = 0u; x < 4u; x++) {
            // VSSampling16 uses the centres of the 16 equal cells of the visibility crop.
            let cell = (vec2<f32>(f32(x), f32(y)) + vec2<f32>(0.5)) * 0.25;
            let uv = flare.window.zw + cell * flare.window.xy;
            let texel = clamp(vec2<i32>(uv * vec2<f32>(size)), vec2<i32>(0), bounds);
            visible += select(0.0, 1.0, textureLoad(depth_tex, texel, 0) == 0.0);
        }
    }

    // Undo c1's ghost tint gain for the visibility signal. This estimates the 1x1 green
    // channel from clear sky and solar irradiance, without intermediate godrays passes.
    return (visible / 16.0) * (flare.c1.g / 0.08);
}

@vertex
fn flare_vs(
    @builtin(vertex_index) vertex: u32,
    @builtin(instance_index) instance: u32,
) -> FlareVertex {
    // All four vertices see the same crop. Collapse fully occluded quads before rasterization.
    let visibility = clamp(sun_green() - flare.c0.w, 0.0, 1.0);
    if visibility == 0.0 {
        return FlareVertex(vec4<f32>(0.0, 0.0, 0.0, 1.0), vec3<f32>(0.0), vec2<f32>(0.0));
    }
    let uv = vec2<f32>(f32(vertex & 1u), f32(vertex >> 1u));
    let corner = 2.0 * uv - vec2<f32>(1.0);
    let ghost = unpack2x16float(ghost_pairs[instance]);
    let axis_distance = abs(ghost.x);
    let radius = 2.0 + (axis_distance + max(-ghost.x, 0.0)) * (0.2 + 0.8 * ghost.y) * flare.c0.z;
    let pos2 = dot(flare.c0.xy, flare.c0.xy);
    let centre = flare.c0.xy * ghost.x * mix(1.0 / (1.0 + pos2), 1.0, ghost.y);

    let phase = vec3<f32>(ghost.x * 20.0) + vec3<f32>(0.0, 2.0943951, 4.1887902);
    let spectrum = clamp(
        (flare.c2.rgb + sin(phase)) / max(1.0, axis_distance),
        vec3<f32>(0.0),
        vec3<f32>(1.0),
    );
    let weighting = min(1.0, 0.2 + 2.0 * pos2) * mix(flare.c2.w, 1.0, axis_distance);
    let tint = weighting * flare.c1.rgb * mix(vec3<f32>(1.0), spectrum, flare.c1.w);

    var out: FlareVertex;
    out.position = vec4<f32>(centre + corner * flare.c3.xy * radius, 0.0, 1.0);
    out.tint = tint * visibility;
    out.uv = uv;
    return out;
}

@fragment
fn flare_fs(in: FlareVertex) -> @location(0) vec4<f32> {
    let delta = 2.0 * in.uv - vec2<f32>(1.0);
    let inside = 1.0 - dot(delta, delta);
    let mask = 0.5 * (max(0.0, inside) + select(0.0, 1.0, inside >= 0.0));
    return vec4<f32>(mask * in.tint, 0.0);
}
