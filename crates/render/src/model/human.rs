//! Materials of the dressed humans (`skin.shpk`, `hair.shpk`, `iris.shpk`, `characterocclusion.shpk`) built from the game's own
//! `.mtrl` files, for the pixel shaders the players already use (`xiv_model.wesl`: SkinBody / SkinFace / SkinFur / Hair /
//! HairFace / Iris). The players get the same fields from the Meddle blob (`meddle.rs`); here the material file gives them.
//!
//! Where each value comes from (docs/tech/render-models.md "Humains"):
//! - the shader variant is read from the shader keys of the file: skin key `0x380CAED0` (value `0x2BDB45F1` body, `0x57FF3B64`
//!   body with fur, anything else - the file lists no key for a face - face), hair key `0x24826489` (`0x6E5B8F10` = the face
//!   hair of eyebrows and lashes, none = hair); the ids of the keys and values are the shader package's own and are the ones
//!   Penumbra publishes;
//! - the constants are read by id: `g_AlphaThreshold` `29AC0223`, `g_DiffuseColor` `2C2A34DD`, `g_NormalScale` `B5545FBB`,
//!   `g_WhiteEyeColor` `11C90091`, `g_SpecularColorMask` `CB0338DC`, `g_IrisThickness` `66C93D3E`, `g_IrisOptionColorRate`
//!   `29253809`, `1A60F60E` and the vertex-alpha mix `AD94E254` (the last two unnamed in the files). Their values in the
//!   DSR files are the ones the players' export dumps give for the same names (diffuse 1.4, normal scale 0.5 for hair and 1.0
//!   for skin / iris, white of the eye 0.72 0.69 0.67).
//!
//! The customisation colours (skin, hair, eyes, lips, facial features) come from `human.cmp` by the `BNpcCustomize` indices
//! ([`HumanColors`]); face paint is off (no NPC of the pack has one). `MuscleTone` stays 1 (OPEN).

use std::collections::BTreeMap;

use bevy::math::Vec4;
use xivsim_xivformats::chara_ext::ExtLook;
use xivsim_xivformats::chara_ext::{eyebrow_color, eyelash_color};
use xivsim_xivformats::chara_face::legacy_lip;
use xivsim_xivformats::chara_legacy::legacy_defaults;
use xivsim_xivformats::cmp::{CmpFile, Rgba, Shared};
use xivsim_xivformats::mtrl::MtrlFile;

use super::cpu::{CpuMaterial, CpuTexture};
use super::load::ColorSpec;
use super::material::{AlphaKind, ShaderKind, XivMaterialUniform};
use super::monster::{SAMPLER_DIFFUSE, SAMPLER_INDEX, SAMPLER_MASK, SAMPLER_NORMAL};

const KEY_SKIN_TYPE: u32 = 0x380C_AED0;
const SKIN_BODY: u32 = 0x2BDB_45F1;
const SKIN_BODY_FUR: u32 = 0x57FF_3B64;
const KEY_HAIR_SUB_COLOR: u32 = 0x2482_6489;
const HAIR_SUB_COLOR_FACE: u32 = 0x6E5B_8F10;
const HAIR_SUB_COLOR_LASH: u32 = 0x4B3D_7863;

const C_ALPHA_THRESHOLD: u32 = 0x29AC_0223;
const C_SHADOW_ALPHA_THRESHOLD: u32 = 0xD925_FF32;
pub(super) const FACE_ALPHA_THRESHOLD: f32 = 0.5;
const C_DIFFUSE_COLOR: u32 = 0x2C2A_34DD;
const C_NORMAL_SCALE: u32 = 0xB554_5FBB;
const C_WHITE_EYE: u32 = 0x11C9_0091;
const C_SPECULAR_MASK: u32 = 0xCB03_38DC;
const C_IRIS_THICKNESS: u32 = 0x66C9_3D3E;
const C_IRIS_OPTION_RATE: u32 = 0x2925_3809;
const C_IRIS_UNNAMED: u32 = 0x1A60_F60E;
const C_VERTEX_ALPHA_MIX: u32 = 0xAD94_E254;
/// hair.shpk `cb0[16].x` (byte 256): added to the engine's mip bias for every sample of the hair pixel shaders
const C_MIP_BIAS: u32 = 0x3955_1220;
/// Selects the row of `g_ShaderTypeParameter` (`CHARA` index) the geometry pass writes (skin and hair).
const C_SHADER_ROW: u32 = 0x59BD_A0B1;
/// iris.shpk: `cb0[12].w` (the radius of the iris in UV), `cb0[7].zw` and `cb0[8].xy` (the limbal ring), `cb0[5].xyz` (the forced ring
/// colour), `cb0[13].y` (left / right mix of the ring weight), `cb0[4].w` (`g_SphereMapIndex`, 8.0 only): the ids and offsets are the
/// ones of the 8.0 package's material parameter table (chara-8.0-shaders.md section 10)
const C_IRIS_RADIUS: u32 = 0x37DE_A328;
const C_IRIS_RING_RADII: u32 = 0xE183_98AE;
const C_IRIS_RING_FADE: u32 = 0x5B60_8CFE;
const C_IRIS_RING_FORCE: u32 = 0x58DE_06E2;
const C_IRIS_RING_MIX: u32 = 0x285F_72D2;
const C_SPHERE_INDEX: u32 = 0x0749_53E9;
/// skin.shpk `cb0[26].y` (offset 420, default 0): non-zero = the lip weight is the normal's alpha instead of the lip mask texture
const C_LIP_USES_NORMAL: u32 = 0xD4F2_D701;
// skin.shpk material parameter map (ref/model_port/asm_players/mt_face.txt,
// ot_body.txt and mt_body.txt). One tile per skin, independent of colour tables.
const C_SKIN_LIP_ROUGH: u32 = 0x3632_401A;
const C_SKIN_TILE_SCALE: u32 = 0x2E60_B071;
const C_SKIN_TILE_INDEX: u32 = 0x4255_F2F4;
const C_SKIN_TILE_WEIGHT: u32 = 0x12C6_AC9F;
const C_SKIN_TILE_BIAS: u32 = 0x6421_DD30;

/// The customise colours of a human, in the form the players' shaders take them (linear: `(byte / 255)^2`, the lip weight and the
/// iris ring weight as stored), computed from `human.cmp` by the `BNpcCustomize` indices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HumanColors {
    pub skin: Vec4,
    pub lip: Vec4,
    pub main: Vec4,
    pub mesh: Vec4,
    pub option: Vec4,
    /// left and right iris colours (the weights are 0: the iris ring weight of the players' blobs)
    pub eyes: Vec4,
    pub eyes_right: Vec4,
    /// face paint colour (palette entry squared, alpha = weight); zero without paint
    pub decal: Vec4,
    /// index of the decal texture in the model's textures, set by the loader once it has read it
    pub decal_tex: Option<usize>,
    /// the 8.0 extended branch (docs/tech/npc-re/chara-8.0-shaders.md): the values of the extended customise parameter this
    /// figure takes, `None` = the game before 8.0, nothing below is read
    pub ext: Option<ExtLook>,
    /// the eyebrow and eyelash colours of a figure in the old layout, as the 8.0 executable resolves them (`legacy_defaults`: the
    /// eyebrow byte 0xFF, the lash index 7, 6 or 0xFF; 0xFF is the main hair colour, `chara_ext::eyebrow_color` / `eyelash_color`);
    /// `None` on the extended branch (`ext` carries them)
    pub legacy_lash: Option<([f32; 3], [f32; 3])>,
    /// `Race` (byte 0): the scale of the lip mask differs for the Au Ra
    pub race: u8,
    /// `m_LipGlossRate` of the extended branch (1 = neutral); the old branch writes none
    pub lip_gloss: f32,
    /// `m_EyeHighlightRate`: byte 33 of the extended branch, 1 on the old branch (what an old appearance has: byte 33 = 7)
    pub highlight: f32,
    /// the lip outline (byte 35 of the extended branch): the mask file is `lip<n + 1>`; `None` on the old branch (the mask is the normal's alpha)
    pub lip_outline: Option<u8>,
    /// index of the lip mask texture in the model's textures, set by the loader once it has read it
    pub lip_mask_tex: Option<usize>,
    /// indices of the decal textures of the face paint layers 2 and 3, set by the loader
    pub decal_ext_tex: [Option<usize>; 2],
    /// bit 7 of the paint byte (`FacePaintReversed`): the decal is mirrored left to right (`decal_uv`)
    pub decal_reversed: bool,
    /// the pupil of an 8.0 figure: `(min, max, size)` of the executable's bounds for its race, clan and sex and the size byte; the
    /// `EyePupilRate` is `chara_face::pupil_rate` of them and the `p0` of the iris material. `None` = the rate stays 1
    pub pupil: Option<(f32, f32, u8)>,
    /// `m_SkinColor.w`, the muscle tone: byte 21 through the range of `human.cmp` for races 1 and 5, 1 (neutral) for the others
    /// (customize-8.0-exe.md 11.2)
    pub muscle: f32,
}

/// `g_CustomizeParameter` `MainColor.w` (scale) and `MeshColor.w` (offset) of the paint layer 1: `u = scale * uv1.x + offset`;
/// the executable writes (-1, 1) when bit 7 of the paint byte is set, (1, 0) otherwise (chara-8.0-shaders.md section 5, row 2 and 3).
pub fn decal_uv(reversed: bool) -> Vec4 {
    if reversed {
        Vec4::new(-1.0, 1.0, 0.0, 0.0)
    } else {
        Vec4::new(1.0, 0.0, 0.0, 0.0)
    }
}

impl HumanColors {
    /// `None` when the clan is outside the file (the materials then keep the shader's neutral white).
    pub fn from_cmp(cmp: &CmpFile, c: &ColorSpec) -> Option<Self> {
        let clan = CmpFile::clan(c.tribe, c.gender)?;
        let v = |e: Rgba| Vec4::from_array(e.shaded());
        let rgb = |e: Rgba| Vec4::from_array(e.shaded()).truncate().extend(1.0);
        let (main, _sheen) = cmp.hair(clan, c.hair)?;
        // the second hair colour of a player without highlights is its main colour (checked on the players' blobs)
        let mesh = c.highlight.map_or(main, |i| cmp.shared(Shared::HairHighlights, i));
        // LipColor 0 is the sheet's "none": no tint (entry 0 of the palette is a real grey, 0x99 weight)
        let lip = if c.lip == 0 { Vec4::ZERO } else { v(cmp.shared(Shared::Lips, c.lip)) };
        let mut h = Self {
            skin: rgb(cmp.skin(clan, c.skin)?),
            lip,
            main: rgb(main),
            mesh: rgb(mesh),
            option: rgb(cmp.shared(Shared::FacialFeatures, c.feature)),
            // the iris ring weight (w) is 0 in the players' blobs
            eyes: rgb(cmp.shared(Shared::Eyes, c.eyes)).truncate().extend(0.0),
            eyes_right: rgb(cmp.shared(Shared::Eyes, c.eyes_right.unwrap_or(c.eyes))).truncate().extend(0.0),
            decal: if c.paint != 0 { v(cmp.shared(Shared::FacePaint, c.paint_color)) } else { Vec4::ZERO },
            decal_tex: None,
            ext: None,
            legacy_lash: None,
            race: c.race,
            lip_gloss: 1.0,
            highlight: xivsim_xivformats::chara_face::eye_highlight_rate(7),
            lip_outline: None,
            lip_mask_tex: None,
            decal_ext_tex: [None; 2],
            decal_reversed: c.paint_reversed,
            pupil: None,
            muscle: match (c.race, c.muscle_size) {
                (1 | 5, Some(v)) => cmp.tail_range(c.tribe, c.gender).map_or(1.0, |(lo, hi)| lo + (hi - lo) * if v > 100 { 0.0 } else { v as f32 / 100.0 }),
                _ => 1.0,
            },
        };
        // 8.0 extended branch (chara-8.0-shaders.md section 5): the colours of the skin, the hair and the eyes are RGB bytes, the lips
        // and the paint carry their own opacity byte
        // direct colours (a Meddle export: the shader values themselves): they replace the palette entries, skin and hair included
        if let Some(d) = &c.direct {
            let c3 = |x: [f32; 3]| Vec4::new(x[0], x[1], x[2], 1.0);
            if let Some(x) = d.skin {
                h.skin = c3(x);
            }
            if let Some(x) = d.lip {
                h.lip = Vec4::from_array(x);
            }
            if let Some(x) = d.hair {
                h.main = c3(x);
                if d.highlight.is_none() && c.highlight.is_none() {
                    h.mesh = c3(x);
                }
            }
            if let Some(x) = d.highlight {
                h.mesh = c3(x);
            }
            if let Some(x) = d.feature {
                h.option = c3(x);
            }
            if let Some(x) = d.eye_left {
                h.eyes = c3(x).truncate().extend(0.0);
                if d.eye_right.is_none() {
                    h.eyes_right = h.eyes;
                }
            }
            if let Some(x) = d.eye_right {
                h.eyes_right = c3(x).truncate().extend(0.0);
            }
            if let Some(x) = d.paint {
                h.decal = Vec4::from_array(x);
            }
        }
        if let Some(e) = c.ext.as_ref().and_then(|b| ExtLook::compute(b, cmp)) {
            let c3 = |x: [f32; 3]| Vec4::new(x[0], x[1], x[2], 1.0);
            h.skin = c3(e.skin);
            h.lip = Vec4::from_array(e.lip);
            h.main = c3(e.main);
            h.mesh = c3(e.mesh);
            h.option = c3(e.option);
            // the `.w` of the two eye colours is the limbal ring weight (`float4` 4 and 5)
            h.eyes = c3(e.left_eye).truncate().extend(e.ring[0]);
            h.eyes_right = c3(e.right_eye).truncate().extend(e.ring[1]);
            let (min, max) = xivsim_xivformats::chara_face::pupil_bounds(c.race, c.tribe, c.gender);
            h.pupil = Some((min, max, e.pupil_size));
            h.decal = Vec4::from_array(e.paint[0]);
            h.lip_gloss = e.lip_gloss;
            h.highlight = e.highlight;
            h.lip_outline = Some(e.lip_outline);
            h.ext = Some(e);
        } else {
            // the old layout on 8.0 files: the executable fills the extended fields in (customize-8.0-exe.md sections 8.2, 9.4): the
            // eyebrow byte is 0xFF and the eyelash byte 7, 6 or 0xFF (`legacy_defaults`); 0xFF is the main hair colour, the eyebrow
            // cases that multiply it are those of the extended branch (10.4)
            let d = legacy_defaults(c.race, c.tribe, c.gender, c.face);
            let main = [h.main.x, h.main.y, h.main.z];
            let brow = eyebrow_color(cmp, d.eyebrow, main, c.race, c.gender, c.tribe, c.face, c.facial_feature);
            h.legacy_lash = Some((brow, eyelash_color(cmp, d.eyelash, main)));
            // the lips: bytes 20 and 34 as the executable writes them for an old appearance (9.4: `legacy_lip`); the mask stays the
            // normal's alpha and the gloss is not written (the old branch fills 7 `float4` only)
            if let (Some(mouth), true) = (c.mouth, c.direct.as_ref().map_or(true, |d| d.lip.is_none())) {
                let (b20, b34) = legacy_lip(c.race, c.gender, mouth, c.lip);
                let e = cmp.shared(Shared::Lips, b20).shaded();
                h.lip = Vec4::new(e[0], e[1], e[2], xivsim_xivformats::chara_face::lip_opacity(b34));
            }
        }
        Some(h)
    }
}

/// `m_IrisParam` of one eye (customize-8.0-exe.md 10.1, `FUN_14045D250`): `(S.x, S.y, 1 / S.z, 0)` with `S` the local scale of the bone
/// `j_f_irisprm_l` / `j_f_irisprm_r` in the pose, `(1, 1, 1, 0)` when the skeleton has no such bone. (A zero z scale, which the executable
/// would divide by, is read as no bone.)
pub fn iris_param(scale: Option<[f32; 3]>) -> Vec4 {
    match scale {
        Some([x, y, z]) if z != 0.0 && z.is_finite() => Vec4::new(x, y, 1.0 / z, 0.0),
        _ => Vec4::new(1.0, 1.0, 1.0, 0.0),
    }
}

/// Writes the two `m_IrisParam` of a model's iris materials from the local scales of the two iris bones (`None` = the bone is missing).
pub fn set_iris_params(materials: &mut [CpuMaterial], left: Option<[f32; 3]>, right: Option<[f32; 3]>) -> usize {
    let (l, r) = (iris_param(left), iris_param(right));
    let mut n = 0;
    for m in materials.iter_mut().filter(|m| m.kind == ShaderKind::Iris) {
        m.params.eye_l = l;
        m.params.eye_r = r;
        n += 1;
    }
    n
}

/// Whether `monster::material` hands this shader package to [`material`].
///
/// `human` is true for a dressed human (the entry has customise colours): its `charactertattoo.shpk` layers (facial features)
/// are then handled here (see [`material`]); other models keep the generic path.
pub fn handles(package: &str, human: bool) -> bool {
    matches!(package, "skin.shpk" | "hair.shpk" | "iris.shpk" | "characterocclusion.shpk") || (human && package == "charactertattoo.shpk")
}

fn file_name(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

/// Face colour atlases can contain cut-outs for meshes that sit over the skin.
/// Select skin.shpk's ApplyAlphaClip path when the diffuse has sub-threshold coverage.
pub(super) fn face_alpha_kind(diffuse: Option<&CpuTexture>, threshold: f32) -> AlphaKind {
    if diffuse.is_some_and(|texture| {
        texture.mips.iter().any(|mip| {
            mip.chunks_exact(4).any(|pixel| f32::from(pixel[3]) / 255.0 < threshold)
        })
    }) {
        AlphaKind::Test
    } else {
        AlphaKind::Opaque
    }
}

/// The material of a human part from its `.mtrl` (`handles(package)` is true).
pub fn material(
    path: &str,
    m: &MtrlFile,
    tex: &BTreeMap<String, Option<usize>>,
    texs: &[CpuTexture],
    colors: Option<&HumanColors>,
    notes: &mut Vec<String>,
) -> CpuMaterial {
    let t = |s: u32| m.sampler_texture(s).and_then(|p| tex.get(p).copied().flatten());
    let mut textures = [t(SAMPLER_DIFFUSE), t(SAMPLER_NORMAL), t(SAMPLER_MASK), t(SAMPLER_INDEX), None, None, None];
    let c =|id: u32, i: usize, d: f32| m.constant(id).and_then(|v| v.get(i).copied()).unwrap_or(d);
    let mut thr = c(C_ALPHA_THRESHOLD, 0, 0.0);
    let max_alpha = |i: Option<usize>| i.and_then(|i| texs.get(i)).and_then(|t| t.mips.first()).map(|px| px.chunks_exact(4).map(|p| p[3]).max().unwrap_or(0) as f32 / 255.0);
    let mut alpha = AlphaKind::Opaque;
    let hidden = false;
    let name = file_name(path).to_string();
    let kind = match m.shader_package_name.as_str() {
        "skin.shpk" => match m.key(KEY_SKIN_TYPE) {
            Some(SKIN_BODY) => ShaderKind::SkinBody,
            Some(SKIN_BODY_FUR) => ShaderKind::SkinFur,
            _ => ShaderKind::SkinFace,
        },
        "hair.shpk" => {
            // alpha test at g_AlphaThreshold; a layer whose normal.a never reaches it only exists in the translucent pass:
            // blended with alpha = sat(normal.a / threshold) (the rule of the players' hair, meddle.rs)
            alpha = if max_alpha(textures[1]).is_some_and(|a| a < thr - 1e-4) { AlphaKind::Blend } else { AlphaKind::Test };
            match m.key(KEY_HAIR_SUB_COLOR) {
                Some(HAIR_SUB_COLOR_FACE) => ShaderKind::HairFace,
                // the 8.0 eyebrows and eyelashes (`etc_d` of the face): only a figure on the extended branch has their two colours
                Some(HAIR_SUB_COLOR_LASH) if colors.is_some_and(|h| h.ext.is_some() || h.legacy_lash.is_some()) => ShaderKind::HairLash,
                _ => ShaderKind::Hair,
            }
        }
        "iris.shpk" => ShaderKind::Iris,
        "charactertattoo.shpk" => {
            // The layer of the facial features (the groups `atr_fv_e..g` of the face's `etc_b` mesh, kept by the character's
            // feature bits): charactertattoo PS 1, alpha = normal.a x vertex alpha, colour mix(vc^2, OptionColor, normal.b),
            // blended over the face (chara-7x-shaders.md)
            alpha = AlphaKind::Blend;
            ShaderKind::Tattoo
        }
        _ => {
            // characterocclusion (PS 0): the eyelid shadow, a multiplier written into the albedo, drawn as `dst * src`
            alpha = AlphaKind::Multiply;
            ShaderKind::Occlusion
        }
    };
    let mut alpha_param = c(C_VERTEX_ALPHA_MIX, 0, 0.0);
    if kind == ShaderKind::SkinFace {
        thr = c(C_ALPHA_THRESHOLD, 0, FACE_ALPHA_THRESHOLD);
        alpha_param = c(C_SHADOW_ALPHA_THRESHOLD, 0, FACE_ALPHA_THRESHOLD);
        alpha = face_alpha_kind(textures[0].and_then(|i| texs.get(i)), thr.max(alpha_param));
    }
    if kind == ShaderKind::HairLash {
        notes.push(format!("{name}: 8.0 eyebrows and eyelashes (hair.shpk key 4B3D7863): drawn with the eyebrow and eyelash colours"));
    }
    if std::env::var_os("XIVSIM_MESH_TRACE").is_some() {
        let tex_info = |i: Option<usize>| match i.and_then(|i| texs.get(i)) {
            Some(t) => {
                let px = t.mips.first().map(|m| m.as_slice()).unwrap_or(&[]);
                let n = (px.len() / 4).max(1);
                let over = px.chunks_exact(4).filter(|p| p[3] as f32 / 255.0 >= thr).count();
                format!("{} {}x{} alpha>=thr {:.1}%", t.path, t.width, t.height, 100.0 * over as f32 / n as f32)
            }
            None => "none".to_string(),
        };
        eprintln!(
            "MESH_TRACE material {name}: {} kind {kind:?} alpha {alpha:?} thr {thr} vertex-alpha-mix {} diffuse {} normal {} mask {}",
            m.shader_package_name,
            c(C_VERTEX_ALPHA_MIX, 0, 0.0),
            tex_info(textures[0]),
            tex_info(textures[1]),
            tex_info(textures[2]),
        );
        let keys: Vec<String> = m.shader_keys.iter().map(|k| format!("{:08X}={:08X}", k.key, k.value)).collect();
        let consts: Vec<String> = m.constants.iter().map(|k| format!("{:08X}={:?}", k.id, m.constant_values(k).unwrap_or_default())).collect();
        eprintln!("MESH_TRACE   shader flags {:#x} (backface hidden {}, transparency {})", m.shader_flags, m.hide_backfaces(), m.enable_transparency());
        eprintln!("MESH_TRACE   keys {keys:?} constants {consts:?} samplers {:?}", m.samplers.iter().map(|s| format!("{:08X}->{}", s.id, m.textures.get(s.texture_index as usize).map_or("?", |t| t.path.as_str()))).collect::<Vec<_>>());
    }
    if !hidden && textures[1].is_none() && textures[0].is_none() {
        notes.push(format!("{name}: no texture could be read: flat grey"));
    }
    let mut u = XivMaterialUniform::default();
    let sq = |x: f32| x * x;
    // g_DiffuseColor squared as the shaders do; MuscleTone stays 1 (a customize value, OPEN)
    u.diffuse_mul = Vec4::new(sq(c(C_DIFFUSE_COLOR, 0, 1.0)), sq(c(C_DIFFUSE_COLOR, 1, 1.0)), sq(c(C_DIFFUSE_COLOR, 2, 1.0)), 1.0);
    let spec = [c(C_SPECULAR_MASK, 0, 1.0), c(C_SPECULAR_MASK, 1, 1.0), c(C_SPECULAR_MASK, 2, 1.0)];
    let lum = 0.29891 * spec[0] + 0.58661 * spec[1] + 0.11448 * spec[2];
    u.sclera = Vec4::new(sq(c(C_WHITE_EYE, 0, 1.0)), sq(c(C_WHITE_EYE, 1, 1.0)), sq(c(C_WHITE_EYE, 2, 1.0)), lum);
    // the iris selects row 47 of the shading-model table: its back scatter makes the metalness 0 (not g_IrisThickness) and its
    // `HALF` lighting type drops the camera light's specular (shader_type.rs, chara-7x-shaders.md "Table d'ombrage")
    let iris_row = super::shader_type::chara_row(super::shader_type::IRIS_INDEX);
    u.iris = Vec4::new(
        c(C_IRIS_UNNAMED, 0, 0.0),
        c(C_IRIS_UNNAMED, 1, 0.0),
        c(C_IRIS_OPTION_RATE, 0, 0.0),
        super::shader_type::iris_metal(&iris_row, c(C_IRIS_THICKNESS, 0, 0.0)),
    );
    u.extra.z = super::shader_type::camera_specular_scale(&iris_row);
    if matches!(kind, ShaderKind::SkinFace | ShaderKind::SkinBody | ShaderKind::SkinFur) {
        let row = super::shader_type::chara_row(c(C_SHADER_ROW, 0, 0.0) as u8);
        u.tile.z = row.sub_surface_width;
        u.lip2.z = c(C_SKIN_LIP_ROUGH, 0, 1.0).max(0.0);
        let layer = c(C_SKIN_TILE_INDEX, 0, -1.0);
        let sx = c(C_SKIN_TILE_SCALE, 0, 0.0);
        let sy = c(C_SKIN_TILE_SCALE, 1, 0.0);
        let weight = c(C_SKIN_TILE_WEIGHT, 0, 0.0);
        if layer >= 0.0 && sx > 0.0 && sy > 0.0 && weight > 0.0 && [layer, sx, sy, weight].iter().all(|n| n.is_finite()) {
            u.tile.x = 1.0;
            u.tile.w = c(C_SKIN_TILE_BIAS, 0, 0.0).clamp(-16.0, 15.99);
            u.row_tile[0] = Vec4::new(layer.trunc(), weight, 0.0, 0.0);
            u.row_tmat[0] = Vec4::new(sx, 0.0, 0.0, sy);
        }
    }
    if kind == ShaderKind::Iris {
        // the radial deformation of the iris UV and its limbal ring (iris PS 6 / 13): the constants of the material, 0 when it lacks the
        // radius (the UV is then left as it is); the pupil table index of an 8.0 iris is in its additional data word (bits 18 to 22)
        u.eye_c = Vec4::new(c(C_IRIS_RADIUS, 0, 0.0), c(C_IRIS_RING_MIX, 0, 0.0), 0.0, 0.0);
        u.ring_a = Vec4::new(c(C_IRIS_RING_RADII, 0, 0.0), c(C_IRIS_RING_RADII, 1, 0.0), c(C_IRIS_RING_FADE, 0, 0.0), c(C_IRIS_RING_FADE, 1, 0.0));
        u.ring_b = Vec4::new(c(C_IRIS_RING_FORCE, 0, 0.0), c(C_IRIS_RING_FORCE, 1, 0.0), c(C_IRIS_RING_FORCE, 2, 0.0), 0.0);
        if m.constant(C_SPHERE_INDEX).is_some() {
            u.eye.w = xivsim_xivformats::chara_face::PUPIL_P0[xivsim_xivformats::chara_face::pupil_p0_index(m.table_flags())];
            // the catchlights: the layer of the sphere map array is a constant of the material (`cb0[4].w`, 0 in every iris of the 8.0
            // package; customize-8.0-exe.md 10.2); the sphere map is bound by the loader (`monster::load_sphere`) when `tile.y` asks for it
            u.eye.z = c(C_SPHERE_INDEX, 0, -1.0);
            u.tile.y = (u.eye.z >= 0.0) as u32 as f32;
        }
    }
    u.mode = Vec4::new(kind as u32 as f32, alpha as u32 as f32, thr, alpha_param);
    u.has = Vec4::new(textures[0].is_some() as u32 as f32, textures[1].is_some() as u32 as f32, textures[2].is_some() as u32 as f32, 0.0);
    u.misc = Vec4::new(0.0, 1.0, 0.0, c(C_NORMAL_SCALE, 0, 1.0));
    if kind == ShaderKind::SkinFace {
        u.misc.z = c(C_MIP_BIAS, 0, 0.0);
    }
    // the alpha of every hair pixel shader of the game (hair.shpk PS 1 and PS 7 of the current files, 8.0 PS 17 / 22) is read with the
    // mip bias cb0[16].x + m_MipBias - 4 (`sample_b`): the thin strokes of the face layers survive the minification (the engine's
    // bias is taken as 0: OPEN). The shader tells this bias (< -0.5) from the unset 0 of the other materials
    if matches!(kind, ShaderKind::Hair | ShaderKind::HairFace | ShaderKind::HairLash) {
        u.misc.z = c(C_MIP_BIAS, 0, 0.0) - 4.0;
        // the translucent twin (npc-re/chara-face-hair-exe.md): a material whose shader flags have 0x10 or 0x20 is submitted by
        // `FUN_1402840b0` to the extra pass `FUN_140284e50` as well, which draws the hair passes 4 (`6006067F`) and 0xb (`C885BBD3`,
        // `ge a, thr: discard` then alpha = sat(a / thr)): what the opaque pass (`a >= thr`) drops is blended, 1/255 <= a < thr
        if m.shader_flags & 0x30 != 0 {
            u.hair2.w = 1.0;
        }
    }
    // the shading-model row of the material (constant 0x59bda0b1 -> `CHARA` index, geometry pass `o0.w = (32 + int(cb2.w)) / 255`); a row
    // of lighting type HAIR (the hair, row 3) makes the lit pass run the lobes (hair.shpk PS 3 lines 328-484), fed by the strand flow
    // that `monster.rs` puts in the tangent slot of the mesh
    if kind == ShaderKind::Hair {
        let row = super::shader_type::chara_row(c(C_SHADER_ROW, 0, 0.0).max(0.0) as u8);
        // The directional pass uses the transmission profile even for DEFAULT
        // lighting. Only the specular strand lobes depend on LightingType::Hair.
        if row.sub_surface_profile_id == 5 {
            u.hair2.x = row.back_scatter_power;
        }
        if row.lighting_type == xivsim_xivformats::spm::LightingType::Hair {
            u.hair = Vec4::new(1.0, row.hair_specular_primary_shift, row.hair_specular_back_scatter_shift, row.hair_specular_secondary_shift);
            u.hair2.y = row.hair_back_scatter_roughness_offset_rate;
            u.hair2.z = row.hair_secondary_roughness_offset_rate;
        }
    }
    if let Some(h) = colors {
        // face paint: the decal the face skin layers over its colour (`SkinFace` only)
        if let (ShaderKind::SkinFace, Some(_)) = (kind, h.decal_tex) {
            u.misc.x = 1.0;
            textures[4] = h.decal_tex;
        }
        if let Some(e) = &h.ext {
            // the extended customise parameter: second skin colour, eyebrow / eyelash colours, the paint layers 2 and 3
            u.ext = Vec4::new(1.0, e.flag as f32, h.decal_ext_tex[0].is_some() as u32 as f32, h.decal_ext_tex[1].is_some() as u32 as f32);
            if kind == ShaderKind::SkinFace {
                textures[5] = h.decal_ext_tex[0];
                textures[6] = h.decal_ext_tex[1];
                // the lip mask (`LipMask`, a face skin never has an index texture, so its slot carries it); `D4F2D701` != 0 asks for the
                // normal's alpha instead (the old behaviour, chara-8.0-shaders.md 2.2)
                if let (Some(t), true) = (h.lip_mask_tex, c(C_LIP_USES_NORMAL, 0, 0.0) == 0.0) {
                    textures[3] = Some(t);
                    u.lip2.y = 1.0;
                }
            }
        }
        recolor(&mut u, kind, h);
    }
    CpuMaterial { name, kind, params: u, textures, cull_back: m.hide_backfaces(), alpha, hidden }
}

/// Writes the customise colours into the parameters of a human material: everything that is a colour, nothing that is a texture, a
/// shader variant or a switch ([`material`] sets those from the files and the structure of the colours). So it is what a change of colour
/// does to a material that is already built: the same values, written again.
pub fn recolor(u: &mut XivMaterialUniform, kind: ShaderKind, h: &HumanColors) {
    u.skin = h.skin;
    // `m_SkinColor.w` (the muscle tone of races 1 and 5), read by the skin shaders only
    if matches!(kind, ShaderKind::SkinBody | ShaderKind::SkinFace | ShaderKind::SkinFur) {
        u.diffuse_mul.w = h.muscle;
    }
    u.lip = h.lip;
    u.main_color = h.main;
    u.mesh_color = h.mesh;
    u.option_color = h.option;
    u.left_color = h.eyes;
    u.right_color = h.eyes_right;
    if kind == ShaderKind::Iris {
        // `EyePupilRate`: the size of the figure and the `p0` of this iris (set when the material was built; 0 = not an 8.0 iris)
        u.eye.x = match h.pupil {
            Some((min, max, size)) if u.eye.w > 0.0 => xivsim_xivformats::chara_face::pupil_rate(u.eye.w, min, max, size),
            _ => 1.0,
        };
        // `m_EyeHighlightRate` (`float4` 7 `.w`): the strength of the sphere-map catchlight
        u.eye.y = h.highlight;
    }
    if kind == ShaderKind::SkinFace && h.ext.is_some() {
        // `m_LipMaskUvScale` / `m_LipMaskUvOffset` (`float4` 14) and `m_LipGlossRate` (`float4` 9 `.w`)
        u.lip_uv = Vec4::from_array(xivsim_xivformats::chara_face::lip_mask_uv(h.race));
        u.lip2.x = h.lip_gloss;
    }
    // face paint (the decal is bound when `misc.x` is 1), mirrored by (scale, offset) = (-1, 1)
    if kind == ShaderKind::SkinFace && u.misc.x > 0.5 {
        u.decal = h.decal;
        u.decal_uv = decal_uv(h.decal_reversed);
    }
    if let Some(e) = &h.ext {
        u.skin_adjusted = Vec4::new(e.skin_adjusted[0], e.skin_adjusted[1], e.skin_adjusted[2], 1.0);
        u.brow = Vec4::new(e.brow[0], e.brow[1], e.brow[2], 1.0);
        u.lash = Vec4::new(e.lash[0], e.lash[1], e.lash[2], 1.0);
        u.decal2 = Vec4::from_array(e.paint[1]);
        u.decal3 = Vec4::from_array(e.paint[2]);
        u.decal_rev = Vec4::new(e.mirrored[0] as u32 as f32, e.mirrored[1] as u32 as f32, e.mirrored[2] as u32 as f32, 0.0);
        // layer 1: u = scale x uv1.x + offset, (-1, 1) when mirrored
        u.decal_uv = decal_uv(e.mirrored[0]);
    } else if let Some((brow, lash)) = h.legacy_lash {
        u.brow = Vec4::new(brow[0], brow[1], brow[2], 1.0);
        u.lash = Vec4::new(lash[0], lash[1], lash[2], 1.0);
    }
}

/// Whether a change from the colours `old` to `new` only changes colour values: both exist, both on the same branch (8.0 extended or not:
/// the eyebrow and eyelash material variant depends on it), and the same face paint layers (the patterns are textures). Then
/// [`recolor_model`] gives the model its new colours without building it again; otherwise it has to be built again.
pub fn only_colours_differ(old: (&ColorSpec, &HumanColors), new: (&ColorSpec, &HumanColors)) -> bool {
    let (o, n) = (old.1, new.1);
    o.ext.is_some() == n.ext.is_some()
        && o.legacy_lash.is_some() == n.legacy_lash.is_some()
        && o.ext.map(|e| e.pattern) == n.ext.map(|e| e.pattern)
        && o.lip_outline == n.lip_outline
        && old.0.paint == new.0.paint
        && old.0.paint_decal == new.0.paint_decal
        && old.0.paint_reversed == new.0.paint_reversed
        && (old.0.paint != 0) == (new.0.paint != 0)
}

/// The materials of a built model that are human materials, given new colours. Returns how many were written.
pub fn recolor_model(mats: &mut bevy::asset::Assets<super::material::XivMaterial>, a: &super::cpu::ModelAssets, h: &HumanColors) -> usize {
    use ShaderKind::*;
    let mut seen: Vec<bevy::asset::AssetId<super::material::XivMaterial>> = Vec::new();
    let mut written = 0;
    for p in &a.parts {
        if seen.contains(&p.material.id()) {
            continue;
        }
        seen.push(p.material.id());
        let Some(k) = mats.get(&p.material).map(|m| m.params.mode.x) else { continue };
        let Some(kind) = [SkinBody, SkinFace, SkinFur, Hair, HairFace, HairLash, Iris, Tattoo, Occlusion].into_iter().find(|s| *s as u32 as f32 == k) else { continue };
        if let Some(mut m) = mats.get_mut(&p.material) {
            recolor(&mut m.params, kind, h);
            written += 1;
        }
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reversed bit of the paint byte mirrors the decal left to right: u' = 1 - u on the whole face, the same on both
    /// branches (the 8.0 one reads bit 7 of byte 24 for layer 1, `ExtLook::mirrored`).
    #[test]
    fn the_reversed_paint_mirrors_u_about_the_middle() {
        let (n, r) = (decal_uv(false), decal_uv(true));
        for u in [0.0f32, 0.1, 0.25, 0.5, 0.8, 1.0] {
            assert_eq!(n.x * u + n.y, u);
            assert!((r.x * u + r.y - (1.0 - u)).abs() < 1e-6);
        }
        // v is never touched
        assert_eq!((n.z, n.w, r.z, r.w), (0.0, 0.0, 0.0, 0.0));
    }

    #[test]
    fn colors_come_from_the_palettes_squared() {
        let mut b = vec![0u8; xivsim_xivformats::cmp::SIZE];
        let clan = 4usize;
        let at = 0x4800 + clan * 0x1400;
        b[at + 4 * 3..at + 4 * 3 + 4].copy_from_slice(&[255, 255, 255, 255]); // skin 3
        b[at + 0x400 + 8 * 7..at + 0x400 + 8 * 7 + 4].copy_from_slice(&[51, 0, 0, 255]); // hair 7
        b[0x400 + 4 * 2..0x400 + 4 * 2 + 4].copy_from_slice(&[0, 51, 0, 255]); // highlight 2
        b[0x800 + 4 * 9..0x800 + 4 * 9 + 4].copy_from_slice(&[0, 0, 255, 153]); // lip 9
        let f = CmpFile::parse(&b).unwrap();
        let spec = ColorSpec { cmp: String::new(), tribe: 3, gender: 0, skin: 3, hair: 7, highlight: Some(2), eyes: 0, lip: 9, feature: 0, ..Default::default() };
        let c = HumanColors::from_cmp(&f, &spec).unwrap();
        assert_eq!(c.skin, Vec4::ONE);
        assert!((c.main.x - 0.04).abs() < 1e-6 && c.main.w == 1.0);
        assert!((c.mesh.y - 0.04).abs() < 1e-6);
        assert!((c.lip.z - 1.0).abs() < 1e-6 && (c.lip.w - 0.6).abs() < 1e-6);
        // no highlight: the second colour is the main one; lip index 0 = no tint
        let plain = HumanColors::from_cmp(&f, &ColorSpec { highlight: None, lip: 0, ..spec.clone() }).unwrap();
        assert_eq!(plain.mesh, plain.main);
        assert_eq!(plain.lip, Vec4::ZERO);
        // a tribe outside the file keeps the neutral colours
        assert!(HumanColors::from_cmp(&f, &ColorSpec { tribe: 17, ..spec }).is_none());
    }

    fn bare_mtrl(package: &str) -> MtrlFile {
        MtrlFile {
            version: 0,
            file_size: 0,
            data_set_size: 0,
            string_table_size: 0,
            shader_package_name_offset: 0,
            textures: Vec::new(),
            uv_sets: Vec::new(),
            color_sets: Vec::new(),
            strings: Vec::new(),
            shader_package_name: package.into(),
            additional_data: Vec::new(),
            color_table: None,
            dye_table: None,
            data_set: Vec::new(),
            shader_value_list_size: 0,
            shader_flags: 0,
            shader_keys: Vec::new(),
            constants: Vec::new(),
            samplers: Vec::new(),
            shader_values: Vec::new(),
            tail: Vec::new(),
        }
    }

    #[test]
    fn face_feature_coverage_uses_diffuse_alpha_and_keeps_separate_thresholds() {
        use xivsim_xivformats::mtrl::{Constant, MtrlTexture, Sampler};

        let path = "fac_base.tex";
        let mut m = bare_mtrl("skin.shpk");
        m.textures.push(MtrlTexture { offset: 0, flags: 0, path: path.into() });
        m.samplers.push(Sampler { id: SAMPLER_DIFFUSE, flags: 0, texture_index: 0, padding: [0; 3] });
        for (id, value) in [(C_ALPHA_THRESHOLD, 0.5_f32), (C_SHADOW_ALPHA_THRESHOLD, 0.625)] {
            m.constants.push(Constant { id, byte_offset: m.shader_values.len() as u16, byte_size: 4 });
            m.shader_values.extend_from_slice(&value.to_le_bytes());
        }
        let atlas = |edge_alpha| CpuTexture::with_box_mips(
            path.into(), 2, 1, vec![139, 106, 92, edge_alpha, 119, 89, 77, 255], false,
        );
        let load = |textures: &[CpuTexture]| {
            let bound = BTreeMap::from([(path.into(), (!textures.is_empty()).then_some(0))]);
            material("fac_a.mtrl", &m, &bound, textures, None, &mut Vec::new())
        };
        let scar = load(&[atlas(0)]);
        assert_eq!(scar.kind, ShaderKind::SkinFace);
        assert_eq!(scar.alpha, AlphaKind::Test);
        assert_eq!((scar.params.mode.z, scar.params.mode.w), (0.5, 0.625));
        assert_eq!(load(&[atlas(255)]).alpha, AlphaKind::Opaque);
        assert_eq!(load(&[]).alpha, AlphaKind::Opaque);
    }

    #[test]
    fn skin_uses_the_materials_own_tile_and_shading_row() {
        let mut m = bare_mtrl("skin.shpk");
        let load = |m: &MtrlFile| material("c0101f0001_fac_a.mtrl", m, &BTreeMap::new(), &[], None, &mut Vec::new()).params;
        let plain = load(&m);
        assert_eq!((plain.tile.x, plain.lip2.z), (0.0, 1.0));
        for (id, values) in [
            (C_SHADER_ROW, &[16.0_f32][..]), (C_SKIN_TILE_INDEX, &[41.0]),
            (C_SKIN_TILE_SCALE, &[65.0, 100.0]), (C_SKIN_TILE_WEIGHT, &[0.9]), (C_SKIN_LIP_ROUGH, &[0.7]),
        ] {
            m.constants.push(xivsim_xivformats::mtrl::Constant { id, byte_offset: m.shader_values.len() as u16, byte_size: (4 * values.len()) as u16 });
            for value in values {
                m.shader_values.extend_from_slice(&value.to_le_bytes());
            }
        }
        let p = load(&m);
        assert_eq!((p.tile.x, p.tile.z, p.lip2.z), (1.0, 0.25, 0.7));
        assert_eq!(p.row_tile[0], Vec4::new(41.0, 0.9, 0.0, 0.0));
        assert_eq!(p.row_tmat[0], Vec4::new(65.0, 0.0, 0.0, 100.0));
    }

    /// Every hair pixel shader reads its alpha at the mip bias -4 (`sample_b`, hair.shpk PS 1 / PS 7); the other human materials
    /// leave the field at 0. The facial feature layer (`charactertattoo`) is drawn, blended.
    #[test]
    fn hair_alpha_is_read_sharp_and_the_feature_layer_is_drawn() {
        let mut notes = Vec::new();
        let hair = material("c0101f0001_etc_a.mtrl", &bare_mtrl("hair.shpk"), &BTreeMap::new(), &[], None, &mut notes);
        assert_eq!(hair.params.misc.z, -4.0);
        let skin = material("c0101b0001_a.mtrl", &bare_mtrl("skin.shpk"), &BTreeMap::new(), &[], None, &mut notes);
        assert_eq!(skin.params.misc.z, 0.0);
        let tattoo = material("c0101f0001_etc_b.mtrl", &bare_mtrl("charactertattoo.shpk"), &BTreeMap::new(), &[], None, &mut notes);
        assert!(!tattoo.hidden);
        assert_eq!((tattoo.kind, tattoo.alpha), (ShaderKind::Tattoo, AlphaKind::Blend));
    }

    /// The colours of a figure, from a palette file whose entries are `base + index` (old branch) or from the 56 bytes (8.0 branch).
    fn figure(base: u8, extended: bool) -> (ColorSpec, HumanColors) {
        let mut b = vec![0u8; xivsim_xivformats::cmp::SIZE];
        for (i, x) in b.iter_mut().enumerate() {
            *x = (i as u8).wrapping_mul(7).wrapping_add(base);
        }
        let cmp = CmpFile::parse(&b).unwrap();
        let mut bytes = [0u8; 56];
        (bytes[0], bytes[1], bytes[4]) = (1, 0, 1);
        if extended {
            bytes[26] = 1;
            for (k, i) in [8usize, 36, 37, 10, 27, 28, 11, 29, 30, 9, 38, 39, 40, 41, 42].into_iter().enumerate() {
                bytes[i] = base.wrapping_add(k as u8 * 11);
            }
            (bytes[20], bytes[34], bytes[25], bytes[47], bytes[49], bytes[50]) = (base, 0x8F, base, 9, base, 5);
        }
        let spec = ColorSpec { tribe: 1, gender: 0, skin: base, hair: base, highlight: Some(base / 2), eyes: base, eyes_right: Some(base / 3), lip: base | 1, feature: base, paint: 0, ext: extended.then_some(bytes), ..Default::default() };
        let h = HumanColors::from_cmp(&cmp, &spec).unwrap();
        (spec, h)
    }

    /// A material built with some colours and then given other ones (`recolor`, what a change of colour does to a model that is already
    /// built) is the material built with the other colours: every human shader variant, both branches.
    #[test]
    fn recolouring_a_built_material_is_building_it_with_the_new_colours() {
        for extended in [false, true] {
            let (_, one) = figure(40, extended);
            let (_, two) = figure(171, extended);
            assert_ne!(one, two);
            for package in ["skin.shpk", "hair.shpk", "iris.shpk", "characterocclusion.shpk"] {
                let m = bare_mtrl(package);
                let mut notes = Vec::new();
                let built = material("c0101f0001_x.mtrl", &m, &BTreeMap::new(), &[], Some(&one), &mut notes);
                let want = material("c0101f0001_x.mtrl", &m, &BTreeMap::new(), &[], Some(&two), &mut notes);
                let mut p = built.params.clone();
                recolor(&mut p, built.kind, &two);
                assert_eq!(format!("{p:?}"), format!("{:?}", want.params), "{package} extended {extended}");
                assert_ne!(format!("{:?}", built.params), format!("{:?}", want.params), "{package}: the two colourings differ");
            }
        }
    }

    /// An old-layout figure gets the eyelash palette entry the executable gives it (7 by default) and the eyebrow byte 0xFF (the main
    /// hair colour, times the palette entry in the five cases of the note); where the executable gives the unset lash value (race 6
    /// male) the lashes are the main hair colour too.
    #[test]
    fn an_old_layout_figure_takes_the_default_eyelash_colour() {
        let mut b = vec![0u8; xivsim_xivformats::cmp::SIZE];
        for (i, x) in b.iter_mut().enumerate() {
            *x = (i as u8).wrapping_mul(7);
        }
        let cmp = CmpFile::parse(&b).unwrap();
        let spec = ColorSpec { tribe: 1, gender: 0, race: 1, face: 2, ..Default::default() };
        let h = HumanColors::from_cmp(&cmp, &spec).unwrap();
        let (brow, lash) = h.legacy_lash.unwrap();
        assert_eq!(brow, [h.main.x, h.main.y, h.main.z]);
        let want = cmp.shared(Shared::Eyelashes, 7).shaded();
        assert_eq!(lash, [want[0], want[1], want[2]]);
        // race 1, odd clan... here clan 1 is even and male: default 7; race 1 female even clan: 6
        let f = HumanColors::from_cmp(&cmp, &ColorSpec { gender: 1, ..spec.clone() }).unwrap();
        let want = cmp.shared(Shared::Eyelashes, 6).shaded();
        assert_eq!(f.legacy_lash.unwrap().1, [want[0], want[1], want[2]]);
        // race 6, male: the unset value, the lashes are the main hair colour
        let u = HumanColors::from_cmp(&cmp, &ColorSpec { race: 6, tribe: 11, ..spec.clone() }).unwrap();
        let (ub, ul) = u.legacy_lash.unwrap();
        assert_eq!((ub, ul), ([u.main.x, u.main.y, u.main.z], [u.main.x, u.main.y, u.main.z]));
        // race 1, female, odd tribe (p = 0): the eyebrows are the main colour times the squared entry 4 of the eyebrow palette
        let w = HumanColors::from_cmp(&cmp, &ColorSpec { gender: 1, tribe: 1, ..spec.clone() }).unwrap();
        let e4 = cmp.shared(Shared::Eyebrows, 4).shaded();
        assert_eq!(w.legacy_lash.unwrap().0, [w.main.x * e4[0], w.main.y * e4[1], w.main.z * e4[2]]);
        // the extended branch keeps its own bytes
        assert!(figure(40, true).1.legacy_lash.is_none());
        // a hair material is the eyebrow and eyelash variant when the figure has their colours
        let mut mt = bare_mtrl("hair.shpk");
        mt.shader_keys.push(xivsim_xivformats::mtrl::ShaderKey { key: KEY_HAIR_SUB_COLOR, value: HAIR_SUB_COLOR_LASH });
        let mut notes = Vec::new();
        let lash = material("c0101f0001_etc_d.mtrl", &mt, &BTreeMap::new(), &[], Some(&h), &mut notes);
        assert_eq!(lash.kind, ShaderKind::HairLash);
        let plain = material("c0101f0001_etc_d.mtrl", &mt, &BTreeMap::new(), &[], Some(&u), &mut notes);
        assert_eq!(plain.kind, ShaderKind::HairLash);
        let none = material("c0101f0001_etc_d.mtrl", &mt, &BTreeMap::new(), &[], None, &mut notes);
        assert_eq!(none.kind, ShaderKind::Hair, "a figure without customise colours keeps the plain hair shader");
    }

    /// The lips of an old-layout figure are the executable's bytes 20 and 34 (`legacy_lip`): no tint without the lipstick flag (a Hrothgar
    /// excepted), else the palette entry at the opacity of the table; the extended gloss and mask are not written by that branch.
    #[test]
    fn an_old_layout_figure_takes_the_lips_of_the_executable() {
        let mut b = vec![0u8; xivsim_xivformats::cmp::SIZE];
        for (i, x) in b.iter_mut().enumerate() {
            *x = (i as u8).wrapping_mul(7).wrapping_add(3);
        }
        let cmp = CmpFile::parse(&b).unwrap();
        let spec = ColorSpec { tribe: 1, gender: 1, race: 4, face: 2, lip: 0x2B, mouth: Some(0x81), ..Default::default() };
        let on = HumanColors::from_cmp(&cmp, &spec).unwrap();
        let e = cmp.shared(Shared::Lips, 0x2B).shaded();
        assert_eq!(on.lip, Vec4::new(e[0], e[1], e[2], 9.0 / 15.0), "race 4, female: table T68[3] = 9");
        assert_eq!((on.lip_gloss, on.lip_outline, on.highlight), (1.0, None, 1.0));
        let off = HumanColors::from_cmp(&cmp, &ColorSpec { mouth: Some(0x01), lip: 0, ..spec.clone() }).unwrap();
        assert_eq!(off.lip.w, 0.0, "no flag: opacity 0");
        let hroth = HumanColors::from_cmp(&cmp, &ColorSpec { race: 7, mouth: Some(0x01), ..spec.clone() }).unwrap();
        assert!(hroth.lip.w > 0.0, "a Hrothgar needs no flag");
        // a figure that gives no mouth byte keeps the palette entry as before
        let none = HumanColors::from_cmp(&cmp, &ColorSpec { mouth: None, ..spec.clone() }).unwrap();
        assert_eq!(none.lip, Vec4::from_array(cmp.shared(Shared::Lips, 0x2B).shaded()));
    }

    /// Which changes are only colours: the same branch and the same paint layers.
    #[test]
    fn only_a_change_of_colour_values_is_a_recolouring() {
        let (a, ha) = figure(40, true);
        let (b, hb) = figure(90, true);
        assert!(only_colours_differ((&a, &ha), (&b, &hb)));
        // the other branch: the eyebrow and eyelash variant of the hair material depends on it
        let (c, hc) = figure(40, false);
        assert!(!only_colours_differ((&a, &ha), (&c, &hc)));
        // another face paint layer is another texture
        let (mut d, _) = figure(40, true);
        let mut bytes = d.ext.unwrap();
        bytes[24] = 22;
        d.ext = Some(bytes);
        let mut hd = ha;
        hd.ext = Some(xivsim_xivformats::chara_ext::ExtLook::compute(&bytes, &CmpFile::parse(&vec![0u8; xivsim_xivformats::cmp::SIZE]).unwrap()).unwrap());
        assert!(!only_colours_differ((&a, &ha), (&d, &hd)));
    }

    /// A change of colour writes into the human materials of a built model and into nothing else: the other materials, the meshes and the
    /// images stay the very same assets (nothing to read, decode or build).
    #[test]
    fn a_colour_change_touches_the_human_materials_only() {
        use bevy::asset::Assets;
        use super::super::cpu::{ModelAssets, ModelPart};
        use super::super::material::{MODEL_LIGHTS, XivMaterial};
        let make = |kind: ShaderKind| {
            let mut params = XivMaterialUniform::default();
            params.mode.x = kind as u32 as f32;
            XivMaterial {
                params,
                lights: MODEL_LIGHTS, level_lights: super::super::material::LEVEL_LIGHTS,
                local_lights: false,
                emission_tint: super::super::material::NEUTRAL_EMISSION,
                diffuse: None,
                normal: None,
                mask: None,
                index: None,
                decal: None,
                decal2: None,
                decal3: None,
                env: None,
                tile_orb: None,
                tile_norm: None,
                sphere: None,
                cull_back: true,
                alpha: AlphaKind::Opaque,
            }
        };
        let mut mats = Assets::<XivMaterial>::default();
        let (skin, gear) = (mats.add(make(ShaderKind::SkinBody)), mats.add(make(ShaderKind::Character)));
        let mesh = bevy::asset::Handle::<bevy::prelude::Mesh>::default();
        let a = ModelAssets {
            parts: vec![ModelPart { mesh: mesh.clone(), material: skin.clone(), skin: None }, ModelPart { mesh: mesh.clone(), material: gear.clone(), skin: None }, ModelPart { mesh: mesh.clone(), material: skin.clone(), skin: None }],
            ..Default::default()
        };
        let before = a.parts.iter().map(|p| (p.mesh.id(), p.material.id())).collect::<Vec<_>>();
        let (_, h) = figure(171, false);
        let gear_before = mats.get(&gear).unwrap().params.skin;
        assert_ne!(gear_before, h.skin);
        assert_eq!(recolor_model(&mut mats, &a, &h), 1, "one human material (shared by two parts)");
        assert_eq!(mats.get(&skin).unwrap().params.skin, h.skin);
        assert_eq!(mats.get(&gear).unwrap().params.skin, gear_before, "equipment keeps its parameters");
        assert_eq!(before, a.parts.iter().map(|p| (p.mesh.id(), p.material.id())).collect::<Vec<_>>());
    }
}
