// Clouds of the sky (`cloud.shpk` of the game): the sheet above the level ("Top", VS blob00 + PS blob06) and the band around the
// camera ("Side", VS blob02 + PS blob08), transcribed from the listings of tools/re/work/decor_sky/cloud_asm (single texture
// variant `GetColor0`, steady state of the weather fade) and from docs/tech/decor-re/clouds.md §5.3 / §5.4 for the values of
// the cbuffers. One instruction per line is kept in the comments' order; `rN` names are the listing's registers.
//
// HLSL swizzle rule used everywhere below: destination component k reads the k-th entry of the source swizzle.
//
// Output = premultiplied (alpha * rgb, alpha) in the stored (sqrt) domain: the PS already ends with a sqrt, so the pass runs
// on the stored scene (after the encode) and blends ONE / ONE_MINUS_SRC_ALPHA (blend: deduced from the premultiplied output).

struct Cloud {
    // clip_from_world of the camera (g_CameraParameter m_ViewProjectionMatrix, cb0[6..9])
    clip_from_world: mat4x4<f32>,
    // g_WorldMatrix, 3 rows of a row-major float3x4 (cb1)
    world: array<vec4<f32>, 3>,
    // g_VSParam[5] (cb2 of the VS), g_PSParam[5] (cb3 of the top VS, cb1 of the PS)
    vs: array<vec4<f32>, 5>,
    ps: array<vec4<f32>, 5>,
    // g_CommonParameter[3] of the PS: .x = output factor (m_Misc2.x, the bg header's exposure, 1.0)
    misc2: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: Cloud;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var smp: sampler;

struct VIn {
    // half4 (x, y, z, 1) and half2 uv of the generated meshes
    @location(0) pos: vec4<f32>,
    @location(1) uv: vec2<f32>,
};
struct VOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) v1: vec4<f32>,
    @location(1) v2: vec4<f32>,
    @location(2) v3: vec4<f32>,
    @location(3) v4: vec4<f32>,
    @location(4) v5: vec4<f32>,
};

// The depth the game's VS writes: z = max(w * 1.5e-5, z) (the clouds never go beyond the far end of the depth range).
fn clip_of(world: vec3<f32>) -> vec4<f32> {
    let c = u.clip_from_world * vec4<f32>(world, 1.0);
    return vec4<f32>(c.x, c.y, max(c.w * 0.000015, c.z), c.w);
}

fn dp4_yxzw(m: vec4<f32>, l: vec4<f32>) -> f32 {
    return dot(vec4<f32>(m.y, m.x, m.z, m.w), l);
}

// ---- band (Side) -------------------------------------------------------------------------------------------------------------
@vertex
fn vs_side(in: VIn) -> VOut {
    let p = in.pos.xyz;
    let P1 = u.vs[1];
    let P2 = u.vs[2];
    let P3 = u.vs[3];
    let P4 = u.vs[4];
    let s = dot(P1.xy, p.xz) + 0.5;
    let a = 1.0 - s * s;                                  // r0.x
    let b = 0.5 - s * s;                                  // r0.y
    let ry = (0.5 - abs(b)) * 5.0;
    let off = vec2<f32>(ry * P1.x, ry * P1.y) * P1.w;     // r0.yz
    let h = p.y + 1.0;                                    // r0.w
    let off2 = h * off;
    let scale = h * h * P4.w + 1.0;
    let r1x = (1.0 - P1.w) + P1.w * a;                    // r1.x
    let base = P1.w * a + P1.z;                           // r0.x
    let hgt = p.y * r1x + base;                           // r1.x: the band's local height
    let m = (1.0 - hgt) * (1.0 - hgt) + 1.0;
    let r2 = m * p.xz;
    // mad r1.yz, r2.xyxx, r0.wwww, r0.yyzy: r1.y reads r2.y, r1.z reads r2.x
    let r1y = r2.y * scale + off2.x;
    let r1z = r2.x * scale + off2.y;
    let l = vec4<f32>(hgt, r1y, r1z, 1.0);
    let world = vec3<f32>(dp4_yxzw(u.world[0], l), dp4_yxzw(u.world[1], l), dp4_yxzw(u.world[2], l));
    let sh = clamp(hgt, 0.0, 1.0);
    let q = -(1.0 - sh) * (1.0 - sh) * 1.5 + 0.5;         // r2.y
    let c = sqrt(1.0 - q * q);
    let n = vec3<f32>(-c * p.x, q, -c * p.z);             // r2.xyz
    var o: VOut;
    o.clip = clip_of(world);
    o.v1 = vec4<f32>(in.uv, in.uv);
    o.v2 = vec4<f32>(r1y, r1z, 0.0, dot(P3.xyz, -n));
    o.v3 = vec4<f32>(n, 0.0);
    let w = dot(P2.xy, p.xz) + 0.5;
    let w2 = P2.z * w + P2.w;                             // r0.x
    let t = vec3<f32>(-p.z, 0.0, p.x);                    // r0.xyz
    o.v4 = vec4<f32>(t, 1.0 - w2);
    o.v5 = vec4<f32>(cross(n, t), w2);
    return o;
}

// ---- sheet (Top) -------------------------------------------------------------------------------------------------------------
@vertex
fn vs_top(in: VIn) -> VOut {
    let p = in.pos.xyz;
    let P0 = u.vs[0];
    let P1 = u.vs[1];
    let P2 = u.vs[2];
    let P3 = u.vs[3];
    let P4 = u.vs[4];
    let l = vec4<f32>(p, 1.0);
    let world = vec3<f32>(dot(u.world[0], l), dot(u.world[1], l), dot(u.world[2], l));
    var o: VOut;
    o.clip = clip_of(world);
    let to_cam = P4.xyz - world;
    let uvh = in.uv * 0.5 + 0.5;                          // r1.xyxy
    let r2uv = uvh + P0.zw;
    o.v1 = vec4<f32>(r2uv * P0.xy, r2uv * P0.xy);
    let vn = to_cam * inverseSqrt(dot(to_cam, to_cam));
    var wv = -vn + vec3<f32>(0.0, -1.0, 0.0);
    let cov = u.ps[0].w;                                  // cb3[0].w
    wv = cov * wv + vn;
    let ww = wv.y - P3.y;                                 // r0.w
    let inv = inverseSqrt(wv.x * wv.x + wv.z * wv.z + ww * ww);
    let hv = vec3<f32>(wv.x, ww, wv.z) * inv;             // r2.xyz
    let sq = sqrt(2.0 * (1.0 - ww * inv));
    let q1 = hv.x / sq;
    let q2 = -hv.z / sq;
    o.v2 = vec4<f32>(p.x, p.z, p.x * p.x + p.z * p.z, dot(P3.xyz, -wv));
    o.v3 = vec4<f32>(hv, 0.0);
    // bilinear weights of the four corner values VS1 (P1) / VS2 (P2) at uv / 2 + 1 / 2
    let ux = uvh.x;
    let uy = uvh.y;
    let a0 = vec4<f32>(P1.x + ux * (P1.y - P1.x), P1.z + ux * (P1.w - P1.z), P2.x + ux * (P2.y - P2.x), P2.z + ux * (P2.w - P2.z));
    let w4 = a0.x + uy * (a0.y - a0.x);
    let w5 = a0.z + uy * (a0.w - a0.z);
    o.v4 = vec4<f32>(2.0 * q1 * q1 - 1.0, -hv.x, -2.0 * q1 * q2, w4);
    o.v5 = vec4<f32>(-2.0 * q1 * q2, -hv.z, 2.0 * q2 * q2 - 1.0, w5);
    return o;
}

// ---- shading shared by both PS -------------------------------------------------------------------------------------------------
// rgb = sqrt(c1^2 * X^p + c2^2 * Y^p) * exposure with X = max(tb * A + k, 0), Y = max(tb * B + k, 0), A = 1 + d, B = 1 - d
fn shade(d: f32, tb: f32, k: f32) -> vec3<f32> {
    let p = u.ps[1].w;
    let xy = max(vec2<f32>(tb * (1.0 + d) + k, tb * (1.0 - d) + k), vec2<f32>(0.0));
    let e = exp2(log2(xy) * p);
    let rgb = u.ps[1].xyz * e.x + u.ps[2].xyz * e.y;
    // PS writes sqrt(rgb) * gain in gamma 2. Composite into linear HDR here,
    // before foreground alpha blending and the shared encode.
    return rgb * (u.misc2.x * u.misc2.x);
}

fn lit_normal(in: VOut, nm_in: vec2<f32>) -> vec3<f32> {
    let n0 = normalize(in.v3.xyz);
    let t = normalize(in.v4.xyz);
    let b = normalize(in.v5.xyz);
    let z = sqrt(max(1.0 - dot(nm_in, nm_in), 0.0));
    return normalize(z * n0 + (nm_in.x * t + b * nm_in.y));
}

@fragment
fn fs_side(in: VOut) -> @location(0) vec4<f32> {
    let tx = textureSample(tex, smp, in.v1.xy);
    let nm = tx.xy * 2.0 - 1.0;
    let nrm = lit_normal(in, nm);
    let d = dot(u.ps[0].xyz, nrm);
    let k0 = (1.0 - abs(u.ps[0].y));
    let kk = k0 * k0;
    let u1 = u.ps[3].z * kk + u.ps[3].x;
    let u2 = u.ps[3].w * kk + u.ps[3].y;
    let uh = clamp(in.v2.w, 0.0, 1.0) * 0.5;
    let z = pow(uh, 8.0);
    let kv = tx.a * (z * u2 - z * u1) + z * u1;
    let rgb = shade(d, tx.b, kv);
    let wgt = clamp(in.v4.w, 0.0, 1.0);
    let a = wgt * wgt * tx.a;
    return vec4<f32>(a * rgb, a);
}

@fragment
fn fs_top(in: VOut) -> @location(0) vec4<f32> {
    let tx = textureSample(tex, smp, in.v1.xy);
    let e = clamp(1.0 - 2.0 * in.v2.z, 0.0, 1.0);
    let nm = (tx.xy * 2.0 - 1.0) * e;
    let nrm = lit_normal(in, nm);
    let d = dot(u.ps[0].xyz, nrm);
    let cov = u.ps[0].w;
    let ed = vec2<f32>(clamp(12.0 * in.v2.z, 0.0, 1.0), clamp(3.0 - 3.0 * in.v2.z, 0.0, 1.0));
    let a0 = (tx.a + ed.x * (cov - tx.a)) * ed.y;
    let k0 = (1.0 - abs(u.ps[0].y));
    let kk = k0 * k0;
    let u1 = u.ps[3].z * kk + u.ps[3].x;
    let u2 = u.ps[3].w * kk + u.ps[3].y;
    let z = pow(clamp(in.v2.w, 0.0, 1.0), 8.0);
    let kv = a0 * (z * u2 - z * u1) + z * u1;
    let rgb = shade(d, tx.b, kv);
    let wgt = clamp(in.v4.w, 0.0, 1.0);
    let a = a0 * wgt * wgt;
    return vec4<f32>(a * rgb, a);
}
