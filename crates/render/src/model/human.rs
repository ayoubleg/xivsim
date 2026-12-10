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
    /// indices of the decal textures of the face paint layers 2 and 3, set by the loader
    pub decal_ext_tex: [Option<usize>; 2],
    /// bit 7 of the paint byte (`FacePaintReversed`): the decal is mirrored left to right (`decal_uv`)
    pub decal_reversed: bool,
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
            decal_ext_tex: [None; 2],
            decal_reversed: c.paint_reversed,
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
            h.eyes = c3(e.left_eye).truncate().extend(0.0);
            h.eyes_right = c3(e.right_eye).truncate().extend(0.0);
            h.decal = Vec4::from_array(e.paint[0]);
            h.ext = Some(e);
        }
        Some(h)
    }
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
    let thr = c(C_ALPHA_THRESHOLD, 0, 0.0);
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
                Some(HAIR_SUB_COLOR_LASH) if colors.is_some_and(|h| h.ext.is_some()) => ShaderKind::HairLash,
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
    u.mode = Vec4::new(kind as u32 as f32, alpha as u32 as f32, thr, c(C_VERTEX_ALPHA_MIX, 0, 0.0));
    u.has = Vec4::new(textures[0].is_some() as u32 as f32, textures[1].is_some() as u32 as f32, textures[2].is_some() as u32 as f32, 0.0);
    u.misc = Vec4::new(0.0, 1.0, 0.0, c(C_NORMAL_SCALE, 0, 1.0));
    // the alpha of every hair pixel shader of the game (hair.shpk PS 1 and PS 7 of the current files, 8.0 PS 17 / 22) is read with the
    // mip bias cb0[16].x + m_MipBias - 4 (`sample_b`): the thin strokes of the face layers survive the minification (the engine's
    // bias is taken as 0: OPEN). The shader tells this bias (< -0.5) from the unset 0 of the other materials
    if matches!(kind, ShaderKind::Hair | ShaderKind::HairFace | ShaderKind::HairLash) {
        u.misc.z = c(C_MIP_BIAS, 0, 0.0) - 4.0;
    }
    // the shading-model row of the material (constant 0x59bda0b1 -> `CHARA` index, geometry pass `o0.w = (32 + int(cb2.w)) / 255`); a row
    // of lighting type HAIR (the hair, row 3) makes the lit pass run the lobes (hair.shpk PS 3 lines 328-484), fed by the strand flow
    // that `monster.rs` puts in the tangent slot of the mesh
    if kind == ShaderKind::Hair {
        let row = super::shader_type::chara_row(c(C_SHADER_ROW, 0, 0.0).max(0.0) as u8);
        if row.lighting_type == xivsim_xivformats::spm::LightingType::Hair {
            u.hair = Vec4::new(1.0, row.hair_specular_primary_shift, row.hair_specular_back_scatter_shift, row.hair_specular_secondary_shift);
            u.hair2 = Vec4::new(row.back_scatter_power, row.hair_back_scatter_roughness_offset_rate, row.hair_secondary_roughness_offset_rate, 0.0);
        }
    }
    if let Some(h) = colors {
        u.skin = h.skin;
        u.lip = h.lip;
        u.main_color = h.main;
        u.mesh_color = h.mesh;
        u.option_color = h.option;
        u.left_color = h.eyes;
        u.right_color = h.eyes_right;
        // face paint: the decal the face skin layers over its colour (`SkinFace` only), mirrored by (scale, offset) = (-1, 1)
        if let (ShaderKind::SkinFace, Some(_)) = (kind, h.decal_tex) {
            u.decal = h.decal;
            u.decal_uv = decal_uv(h.decal_reversed);
            u.misc.x = 1.0;
            textures[4] = h.decal_tex;
        }
        if let Some(e) = &h.ext {
            // the extended customise parameter: second skin colour, eyebrow / eyelash colours, the paint layers 2 and 3
            // hair alpha of the test: bias of the material (`39551220`, cb0[16].x) plus the engine's mip bias (cb1[0].w, taken as 0: OPEN) - 4
            u.misc.z = c(C_MIP_BIAS, 0, 0.0) - 4.0;
            u.ext = Vec4::new(1.0, e.flag as f32, h.decal_ext_tex[0].is_some() as u32 as f32, h.decal_ext_tex[1].is_some() as u32 as f32);
            u.skin_adjusted = Vec4::new(e.skin_adjusted[0], e.skin_adjusted[1], e.skin_adjusted[2], 1.0);
            u.brow = Vec4::new(e.brow[0], e.brow[1], e.brow[2], 1.0);
            u.lash = Vec4::new(e.lash[0], e.lash[1], e.lash[2], 1.0);
            u.decal2 = Vec4::from_array(e.paint[1]);
            u.decal3 = Vec4::from_array(e.paint[2]);
            u.decal_rev = Vec4::new(e.mirrored[0] as u32 as f32, e.mirrored[1] as u32 as f32, e.mirrored[2] as u32 as f32, 0.0);
            // layer 1: u = scale x uv1.x + offset, (-1, 1) when mirrored
            u.decal_uv = decal_uv(e.mirrored[0]);
            if kind == ShaderKind::SkinFace {
                textures[5] = h.decal_ext_tex[0];
                textures[6] = h.decal_ext_tex[1];
            }
        }
    }
    CpuMaterial { name, kind, params: u, textures, cull_back: m.hide_backfaces(), alpha, hidden }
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
}
