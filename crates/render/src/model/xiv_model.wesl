// Game model pixel shader: the per-pixel formulas of the game's character shader packages, run in real time
// (nothing baked). Bevy's mesh vertex shader feeds it (world position / normal / tangent, UV0, UV1, vertex colour).
// Output: LINEAR scene colour (the game writes sqrt(linear) = its "gamma 2" domain; that encode is done after the
// main pass by xivsim_render's encode_pass, or by Bevy's tone map when the game post chain is off).
//
// Sources (project notes on the game's model pipeline):
//   02_pixel_shaders.md   characterlegacy PS 130-144: colour-table row pair (2k, 2k+1) blended by 1 - id.g, normal
//                         (x, y) = n.rg - 0.5, z = sqrt(max(0.25 - x^2 - y^2, 1e-6)), albedo / specular / emissive of the
//                         key sets A, B, C (G-buffer and lit pass), AO = n.b * (k (1 - vc.w) + vc.w)
//   03_lighting.md        lit pass PS 137: I_d = LightDiffuse + camera light + 0.6 amb^2 occ, Schlick F with exponent 4,
//                         camera light at the eye + (0, 0.2, 0), its specular min(1, 3 - 3 (1 - N.L)^2) pow(R.L, P),
//                         E = T2 m_EmissiveColor max(1, luma(I_d)), occ = pow(AO, 1 - min(Base, 0.7)) [I]
//   20_player_skin_hair_iris.md  skin (body PS 6, face PS 0, fur PS 10), hair (PS 1 / 7, alpha test), iris PS 6,
//                         tattoo PS 1, transparency PS 25; binormal B = w cross(T, N) (section 7)
//   21_player_skin_lit_pass.md   skin lit pass: GGX with roughness = mask.r * vc.z, F0 0.04, saturation term
//   22_player_lighting_inputs.md SH ambient amb_c = clamp(dot((N, 1), v_c), 0, S); camera light 0.75; exposure 1
// What is not in these notes (env cube reflection, rim constants, the scene-light specular shape) is listed in
// docs/tech/render-models.md section 5 and marked OPEN in 09-implementation-notes.md (render-models).

import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_view_bindings::view;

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
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> mat: XivMaterialUniform;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<uniform> lights: LightUniform;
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

const LUMA: vec3<f32> = vec3<f32>(0.29891, 0.58661, 0.11448);
const PI: f32 = 3.14159265;

fn sat(x: f32) -> f32 { return clamp(x, 0.0, 1.0); }

// One colour-table field for the pair k = floor((id.r * 255 + 8) / 17), rows 2k and 2k + 1 blended by w = 1 - id.g
// (02 section 1). A 16-row legacy table uses the same pair rule clamped (OPEN: no TEA file has one).
struct Row {
    diffuse: vec4<f32>,
    specular: vec4<f32>,
    emissive: vec4<f32>,
};

fn table_row(id: vec2<f32>) -> Row {
    var r: Row;
    let rows = mat.row_emissive[0].w;
    let k = floor((id.x * 255.0 + 8.0) / 17.0);
    let w = 1.0 - id.y;
    let r0 = u32(clamp(2.0 * k, 0.0, rows - 1.0));
    let r1 = u32(clamp(2.0 * k + 1.0, 0.0, rows - 1.0));
    r.diffuse = mix(mat.row_diffuse[r0], mat.row_diffuse[r1], w);
    r.specular = mix(mat.row_specular[r0], mat.row_specular[r1], w);
    r.emissive = mix(mat.row_emissive[r0], mat.row_emissive[r1], w);
    return r;
}

// SH ambient irradiance (22 section 1): per channel clamp(dot((N, 1), v_c), 0, S).
fn sh_ambient(n: vec3<f32>) -> vec3<f32> {
    let n4 = vec4<f32>(n, 1.0);
    let s = lights.misc.x;
    return vec3<f32>(clamp(dot(n4, lights.sh_r), 0.0, s), clamp(dot(n4, lights.sh_g), 0.0, s), clamp(dot(n4, lights.sh_b), 0.0, s));
}

// GGX specular (21 section 2): D = a^2 / (pi ((n.h)^2 (a^2 - 1) + 1)^2), Schlick-Smith k = (r + 1)^2 / 8, Fresnel
// F0 + (1 - F0)(1 - v.h)^5, a = r^2. Returns the specular radiance factor (times N.L).
fn ggx(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, rough: f32, f0: vec3<f32>) -> vec3<f32> {
    let h = normalize(v + l);
    let nl = sat(dot(n, l));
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

// The character pass's own light lobe (03 section 1, camera light): min(1, 3 - 3 (1 - N.L)^2) pow(sat(R.L), P).
fn legacy_lobe(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, p: f32) -> f32 {
    let nl = dot(n, l);
    let r = reflect(-v, n);
    // (the min term goes below 0 for N.L < -0.73: clamped at 0, the light cannot subtract)
    return max(0.0, min(1.0, 3.0 - 3.0 * (1.0 - nl) * (1.0 - nl))) * pow(sat(dot(r, l)), max(p, 0.0));
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    let kind = u32(mat.mode.x + 0.5);
    let uv = in.uv;
    let uv2 = in.uv_b;
    let vc = in.color;

    // every texture sampled up front (uniform control flow); absent textures are ignored through mat.has
    let d_s = textureSample(diffuse_tex, diffuse_smp, uv);
    let n_s = textureSample(normal_tex, normal_smp, uv);
    let m_s = textureSample(mask_tex, mask_smp, uv);
    let id_s = textureSampleLevel(index_tex, index_smp, uv, 0.0);
    let dec_uv = vec2<f32>(mat.decal_uv.x * uv2.x + mat.decal_uv.y, uv2.y);
    let dec_s = textureSample(decal_tex, decal_smp, dec_uv);

    // geometric frame (world). Back faces of double-sided parts use the flipped normal.
    var ng = normalize(in.world_normal);
    if (!is_front) { ng = -ng; }
    let t_raw = in.world_tangent;
    var n = ng;
    if (mat.has.y > 0.5 && dot(t_raw.xyz, t_raw.xyz) > 1e-8) {
        let t = normalize(t_raw.xyz - ng * dot(ng, t_raw.xyz));
        let b = select(-1.0, 1.0, t_raw.w >= 0.0) * cross(t, ng);
        var x = n_s.r - 0.5;
        var y = n_s.g - 0.5;
        let z = sqrt(max(0.25 - x * x - y * y, 1e-6));
        // strength: skin x (1 + vc.x (MuscleTone - 1)) (20 section 2), hair / iris x g_NormalScale (cb0[11].y)
        var s = 1.0;
        if (kind == K_SKIN_BODY || kind == K_SKIN_FACE || kind == K_SKIN_FUR) {
            s = 1.0 + vc.x * vc.x * (mat.diffuse_mul.w - 1.0);
        } else if (kind == K_HAIR || kind == K_HAIR_FACE || kind == K_IRIS) {
            s = mat.misc.w;
        }
        x = x * s;
        y = y * s;
        n = normalize(x * t + y * b + z * ng);
    }

    let v = normalize(view.world_position - in.world_position.xyz);
    let ls = normalize(lights.sun_dir.xyz);
    let cam_up = normalize(view.world_from_view[1].xyz);
    let lc = normalize(view.world_position + 0.2 * cam_up - in.world_position.xyz);
    let D = d_s.rgb * d_s.rgb;
    let M = m_s;
    let N = n_s;

    var alpha = 1.0;
    var color = vec3<f32>(0.0);

    if (kind <= K_LEGACY_C || kind == K_TRANSPARENCY || kind == K_FLAT) {
        // ---- characterlegacy (02 section 2 / 4, 03 section 1) ----
        var row: Row;
        if (mat.has.w > 0.5) {
            row = table_row(id_s.rg);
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
        // AO = normal.b (k (1 - vc.w) + vc.w), k = cb0[15].x
        var ao = 1.0;
        if (mat.has.y > 0.5) { ao = N.b * (mat.mode.w * (1.0 - vc.w) + vc.w); }
        // cut-out material (alpha kind 1, set by the loader from the data): coverage of PS 131 / 136 / 141
        // sat(a / g_AlphaThreshold) (02 section 3), texels below 1/255 dropped
        if (mat.mode.y > 0.5 && mat.mode.y < 1.5 && kind != K_TRANSPARENCY) {
            var cov = ao;
            if (mat.mode.z > 0.0) { cov = sat(ao / mat.mode.z); }
            if (cov < 1.0 / 255.0) { discard; }
        }
        let occ = pow(vec3<f32>(max(ao, 1e-4)), vec3<f32>(1.0) - min(base, vec3<f32>(0.7)));
        let amb = sh_ambient(n);
        let i_d = lights.sun_color.rgb * sat(dot(n, ls))
            + vec3<f32>(lights.camera.x * sat(dot(n, lc)))
            + lights.misc.z * amb * amb * occ;
        let fres = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - min(abs(dot(v, n)), 1.0), 4.0);
        let l_s = lights.sun_specular.rgb * legacy_lobe(n, v, ls, p) + vec3<f32>(lights.camera.y * legacy_lobe(n, v, lc, p));
        let spec = s * fres * l_s;
        let e = row.emissive.rgb * mat.misc.y * max(1.0, dot(i_d, LUMA));
        color = i_d * base + spec + e;
        if (kind == K_TRANSPARENCY) {
            alpha = select(1.0, N.b * (mat.mode.w * (1.0 - vc.w) + vc.w), mat.has.y > 0.5);
        }
    } else {
        // ---- players: skin / hair / iris / tattoo (20, 21) ----
        var albedo = vec3<f32>(1.0);
        var rough = 1.0;
        var spec_strength = 1.0;
        var sat_term = 0.0;
        let vc2 = vc.rgb * vc.rgb; // the player vertex shaders output vertex colour squared (20 section 7)
        if (kind == K_SKIN_BODY || kind == K_SKIN_FACE || kind == K_SKIN_FUR) {
            let skin = mat.skin.rgb;
            var a = mix(vec3<f32>(1.0), skin, N.b) * D;
            if (kind == K_SKIN_FUR) {
                let u = mix(vec3<f32>(1.0), mix(mat.main_color.rgb, mat.mesh_color.rgb, M.a), N.a);
                a = mix(u, skin, N.b) * D;
            }
            if (kind == K_SKIN_FACE) {
                a = mix(a, mat.lip.rgb, N.a * mat.lip.w);
            }
            if (mat.misc.x > 0.5) {
                a = mix(a, mat.decal.rgb, dec_s.r * mat.decal.w);
            }
            albedo = a * mat.diffuse_mul.rgb;
            rough = M.r * vc.z;
            sat_term = M.b;
        } else if (kind == K_HAIR || kind == K_HAIR_FACE) {
            let t = sat((N.b - 0.015) / 0.985);
            var other = mat.mesh_color.rgb;
            if (kind == K_HAIR_FACE) { other = mat.option_color.rgb; }
            albedo = mix(mat.main_color.rgb, other, t) * M.a * M.a * vc2 * mat.diffuse_mul.rgb;
            // alpha: N.a * (k (1 - vc.w) + vc.w), test against g_AlphaThreshold, or blended sat(a / threshold)
            let a = N.a * (mat.mode.w * (1.0 - vc.w) + vc.w);
            if (mat.mode.y > 1.5) {
                alpha = sat(a / max(mat.mode.z, 1e-4));
            } else if (a < mat.mode.z) {
                discard;
            }
            spec_strength = M.r * M.r;
            // Blinn exponent P = -15 ln(mask.g), as GGX roughness (2 / (P + 2))^0.25 (declared conversion, OPEN)
            let p = -15.0 * log(clamp(M.g, 1e-4, 1.0));
            rough = pow(2.0 / (p + 2.0), 0.25);
        } else if (kind == K_IRIS) {
            let skin = mat.skin.rgb;
            let tone = vec3<f32>(1.0) + mix(mat.iris.x, mat.iris.y, dot(skin, LUMA)) * (skin - vec3<f32>(1.0));
            let eye = mat.left_color.rgb * vc.x + mat.right_color.rgb * vc.y;
            let eye2 = mix(eye, mat.option_color.rgb, M.r * mat.iris.z);
            albedo = D * mix(mat.sclera.rgb * tone, eye2, M.b);
            spec_strength = mat.sclera.w;
            let p = -15.0 * log(clamp(M.g, 1e-4, 1.0));
            rough = pow(2.0 / (p + 2.0), 0.25);
        } else if (kind == K_TATTOO) {
            albedo = mix(vc2, mat.option_color.rgb, N.b) * mat.diffuse_mul.rgb;
            alpha = N.a * vc.w;
            spec_strength = 0.0;
        }
        if (sat_term > 0.0) {
            albedo = albedo + 0.1 * min(2.857 * sat_term, 1.0) * (albedo * albedo - albedo);
        }
        let f0 = vec3<f32>(0.04);
        let amb = sh_ambient(n);
        let i_d = lights.sun_color.rgb * sat(dot(n, ls)) + vec3<f32>(lights.camera.x * sat(dot(n, lc))) + amb;
        let spec = spec_strength * (lights.sun_specular.rgb * ggx(n, v, ls, rough, f0) + vec3<f32>(lights.camera.y) * ggx(n, v, lc, rough, f0));
        color = i_d * albedo + spec;
    }

    color = max(color, vec3<f32>(0.0)) * lights.misc.y;
    return vec4<f32>(color, alpha);
}
