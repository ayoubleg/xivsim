//! CPU side of the level geometry: the layers of a phase expanded into an instance tree (LGB layers, SGB shared groups
//! nested to depth 8 like `XivExport/Program.cs:726-747`), the `.mdl` LOD 0 meshes, the `.mtrl` parameters the bg
//! shader reads and the `.tex` mip chains, all read raw from the pack through a [`GameFiles`] reader (folder on
//! native, HTTP on the web) inside one task. Nothing is converted on disk or cached on disk.

use std::collections::{BTreeMap, BTreeSet};

use bevy::tasks::{BoxedFuture, ConditionalSend};
use xivsim_xivformats::amb::AmbFile;
use xivsim_xivformats::layer::{mat_mul, InstanceKind, Layer, Mat4, Transform, IDENTITY};
use xivsim_xivformats::lgb::LgbFile;
use xivsim_xivformats::mdl::MdlFile;
use xivsim_xivformats::mtrl::MtrlFile;
use xivsim_xivformats::sgb::SgbFile;
use xivsim_xivformats::tex::{GpuFormat, TexFile};

use super::lights::{engine_light, EngineLight, LightSkip};

/// Reads one game file by game path (`bg/ex1/...`): the fight layer first, then its base (03 §4).
pub trait GameFiles: ConditionalSend + Sync + 'static {
    fn read(&self, game_path: &str) -> BoxedFuture<'static, Result<Vec<u8>, String>>;
}

/// Files read at once by [`read_many`]: on the web each one is an HTTP request that waits its turn behind everything else
/// the page asks for, so reading them one after the other costs one wait per file (docs/tech/perf.md). Small enough to
/// keep the raw bytes in flight (textures: some MB each) in check.
const READ_AHEAD: usize = 16;

/// Reads the files of `paths` with up to [`READ_AHEAD`] requests in flight; the results are in the order of `paths`, so
/// the caller parses them exactly as if it had read them one by one.
async fn read_many(files: &dyn GameFiles, paths: &[&String]) -> Vec<Result<Vec<u8>, String>> {
    let mut out = Vec::with_capacity(paths.len());
    for chunk in paths.chunks(READ_AHEAD) {
        let mut futs: Vec<Option<BoxedFuture<'static, Result<Vec<u8>, String>>>> = chunk.iter().map(|p| Some(files.read(p))).collect();
        let mut done: Vec<Option<Result<Vec<u8>, String>>> = (0..chunk.len()).map(|_| None).collect();
        std::future::poll_fn(|cx| {
            let mut pending = false;
            for (slot, res) in futs.iter_mut().zip(done.iter_mut()) {
                if let Some(f) = slot {
                    match f.as_mut().poll(cx) {
                        std::task::Poll::Ready(r) => {
                            *res = Some(r);
                            *slot = None;
                        }
                        std::task::Poll::Pending => pending = true,
                    }
                }
            }
            if pending {
                std::task::Poll::Pending
            } else {
                std::task::Poll::Ready(())
            }
        })
        .await;
        out.extend(done.into_iter().map(|r| r.unwrap_or_else(|| Err("read dropped".into()))));
    }
    out
}

/// Shared-group nesting limit (`XivExport/Program.cs:737`, `tools/collect` `Walk`).
pub const MAX_SGB_DEPTH: usize = 8;

/// `bg.shpk` sampler and constant ids, identified on the TEA materials by the texture each sampler binds (every
/// `bg.shpk` material of d2az binds `*_d.tex` / `dummy_d.tex` to 0x1E6FEF9C, `*_n.tex` to 0xAAB4D9E9, `*_s.tex` to
/// 0x1BBC2F12: survey `tests/level.rs d2az_material_survey`; names as in Penumbra: g_SamplerColorMap0 / NormalMap0 /
/// SpecularMap0). The two constants: reverse33 S3.1 (0x38A64362 emissive colour, DEDUCED mapping to the G-buffer PS).
pub mod ids {
    pub const SAMPLER_COLOR0: u32 = 0x1E6F_EF9C;
    pub const SAMPLER_NORMAL0: u32 = 0xAAB4_D9E9;
    /// 0x1BBC2F12 (`*_s.tex`, `dummy_s.tex`): its ALPHA is the emissive mask (bg.shpk PS 9, G-buffer: r1 = t2 sample,
    /// `E' = tex_d^2 x lerp(cb0[13], instance colour, blend) x instance power x r1.w`)
    pub const SAMPLER_SPEC0: u32 = 0x1BBC_2F12;
    /// 0x2C2A34DD: (0, 0, 0) on the black trim material, (0.5) on the red emissive trim, (1) elsewhere: the diffuse
    /// colour multiplier, squared as characterlegacy's `g_DiffuseColor` (OPEN for bg.shpk).
    pub const CONST_DIFFUSE: u32 = 0x2C2A_34DD;
    pub const CONST_EMISSIVE: u32 = 0x38A6_4362;
    /// Shader key 0xA9A3EE25 = 0x72AAA9AE: on the net / grating / gear materials (`*_net01a`, `*_ami01a`, gears).
    /// Taken as "alpha test on the colour map alpha", threshold [`super::ALPHA_TEST_THRESHOLD`] (OPEN: not read in bg.shpk).
    pub const KEY_ALPHA: u32 = 0xA9A3_EE25;
    pub const KEY_ALPHA_ON: u32 = 0x72AA_A9AE;
    /// Constant 0x29AC0223 = 0.5: present on exactly the materials that carry [`KEY_ALPHA`] = [`KEY_ALPHA_ON`]
    /// (`phase_material_survey`), read as the alpha reference (name not resolved: DEDUCED from the co-occurrence).
    pub const CONST_ALPHA_REF: u32 = 0x29AC_0223;
}

/// OPEN: threshold of the assumed alpha test (see [`ids::KEY_ALPHA`]).
pub const ALPHA_TEST_THRESHOLD: f32 = 0.5;

/// The mask texture of the plane lights, level 0 as RGBA8 (rows top to bottom).
#[derive(Clone, Debug, PartialEq)]
pub struct CpuLightMask {
    /// game path (lower case), what `PlaneLight::texture` names
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// What to load for one phase.
#[derive(Clone, Debug, Default)]
pub struct ArenaPlan {
    /// label for logs (phase id)
    pub label: String,
    /// `(lgb game path, layer name)` of the layers shown in this phase
    pub layers: Vec<(String, String)>,
    /// model paths (any case) of the layers above that this phase does not show: coplanar variants of one floor stacked in the same
    /// layer (index key `hide_models` of the phase, docs/tech/pack-format.md)
    pub hide_models: Vec<String>,
    /// `.amb` files of the territory (the first readable one is used)
    pub ambient: Vec<String>,
    /// the light attenuation LUT (`common/graphics/texture/-attenuation.tex`)
    pub attenuation_lut: Option<String>,
    /// the Fresnel LUT of the water shader (`common/graphics/texture/-fresnel.tex`, A8 64 x 64): read only when a water
    /// material is among the phase's materials
    pub water_fresnel: Option<String>,
    /// the device takes BC1..BC7 textures as stored (`CompressedImageFormats::BC`)
    pub bc_supported: bool,
    /// models / materials / textures the app already holds (not read again)
    pub have_models: BTreeSet<String>,
    pub have_materials: BTreeSet<String>,
    pub have_textures: BTreeSet<String>,
}

/// One node of the instance tree: a shared group (no model) or a BG model instance, with its LOCAL transform (game
/// frame, the parent's frame for children). Trees keep shear-free TRS at every level, as the game composes them.
#[derive(Clone, Debug)]
pub struct Node {
    pub parent: Option<usize>,
    pub transform: Transform,
    /// model game path (BG instance)
    pub model: Option<String>,
    pub instance_id: u32,
    pub layer: String,
}

#[derive(Clone, Debug)]
pub struct CpuMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    /// xyz tangent, w handedness, in -1..1 (the `.mdl` stores NBYTE4 0..1, mapped `x * 2 - 1`)
    pub tangents: Option<Vec<[f32; 4]>>,
    /// Vertex colour, only when some vertex differs from white (the light-shaft pixel shader reads `.w`)
    pub colors: Option<Vec<[f32; 4]>>,
    pub indices: Vec<u16>,
    pub material: String,
}

#[derive(Clone, Debug)]
pub struct CpuModel {
    pub path: String,
    pub meshes: Vec<CpuMesh>,
}

/// Parameters of a bg material as the bg shader reads them.
#[derive(Clone, Debug, PartialEq)]
pub struct CpuMaterial {
    pub path: String,
    pub shader_package: String,
    pub diffuse: Option<String>,
    pub normal: Option<String>,
    /// specular / mask map (`g_SamplerSpecularMap0`), alpha = emissive mask
    pub spec: Option<String>,
    /// `0x2C2A34DD` squared
    pub diffuse_mul: [f32; 3],
    /// `0x38A64362`
    pub emissive: [f32; 3],
    pub alpha_test: Option<f32>,
    pub cull_back: bool,
    /// `lightshaft.shpk` material: its constants and its two textures (`g_Sampler0`, `g_Sampler1`); `diffuse` /
    /// `normal` are not used then
    pub shaft: Option<ShaftMtrl>,
    /// `verticalfog.shpk` material: its `g_MaterialParameter` (cb0) with the `.shpk` defaults filled in
    /// ([`super::vfog`]); no texture is read (the default shader variant has none, docs/tech/decor-re/verticalfog.md S2)
    pub vfog: Option<super::vfog::VfogConsts>,
    /// `water.shpk` material: its constants and its two wave maps ([`super::water`])
    pub water: Option<WaterMtrl>,
    /// `bguvscroll.shpk` material: its scroll constants ([`super::uvscroll`]); drawn by the bg shader
    pub uvscroll: Option<super::uvscroll::UvScrollConsts>,
    /// not drawn, and why (shader package without a port)
    pub skip: Option<String>,
}

/// What a water material carries ([`super::water`]).
#[derive(Clone, Debug, PartialEq)]
pub struct WaterMtrl {
    pub consts: super::water::WaterConsts,
    /// constants the `.mtrl` lacks (CRC), read as 0
    pub missing: Vec<u32>,
    /// `g_SamplerWaveMap` / `g_SamplerWaveMap1`
    pub wave0: Option<String>,
    pub wave1: Option<String>,
}

/// What a light-shaft material carries ([`super::shaft`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ShaftMtrl {
    pub consts: super::shaft::ShaftConsts,
    pub tex0: Option<String>,
    pub tex1: Option<String>,
}

/// GPU texel layout of a texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TexLayout {
    /// stored bytes, BC block format
    Bc(GpuFormat),
    /// decoded on the CPU, raw RGBA8 values (no sRGB decode: the shader squares where the game does)
    Rgba8,
}

#[derive(Clone, Debug)]
pub struct CpuTexture {
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub layout: TexLayout,
    pub mips: Vec<Vec<u8>>,
}

/// The environment cube map of the ambient file (`evl8097323.tex`): BC7 cube, `layers` = 6 faces in file order
/// (+X -X +Y -Y +Z -Z), each face's mip chain concatenated (layer-major, the order wgpu uploads).
#[derive(Clone, Debug)]
pub struct CpuCube {
    pub path: String,
    pub size: u32,
    pub format: GpuFormat,
    pub mips: u32,
    pub data: Vec<u8>,
}

/// Cube map from a TEX whose array size is 6: the file stores, per mip level, the 6 faces one after the other
/// (`mip_offsets[l + 1] - mip_offsets[l] = 6 x face size` on `evl8097323.tex`).
pub fn cube_texture(path: &str, t: &TexFile) -> Result<CpuCube, String> {
    let h = &t.header;
    let fmt = t.gpu_format().ok_or("no GPU format")?;
    if h.array_size != 6 || h.width != h.height {
        return Err(format!("not a cube map (array size {}, {}x{})", h.array_size, h.width, h.height));
    }
    let mut levels: Vec<(usize, usize)> = Vec::new();
    for l in 0..(h.mip_count as usize).min(13) {
        let s = (h.width as u32 >> l).max(1);
        let face = h.format.surface_size(s, s).ok_or("unknown size")?;
        let off = h.mip_offsets[l] as usize;
        if off == 0 || off + 6 * face > t.bytes.len() {
            break;
        }
        levels.push((off, face));
    }
    if levels.is_empty() {
        return Err("no complete mip level".into());
    }
    let mut data = Vec::new();
    for f in 0..6 {
        for &(off, face) in &levels {
            data.extend_from_slice(&t.bytes[off + f * face..off + (f + 1) * face]);
        }
    }
    Ok(CpuCube { path: path.to_string(), size: h.width as u32, format: fmt, mips: levels.len() as u32, data })
}

/// Everything one phase needs, ready for the main thread.
#[derive(Clone, Debug, Default)]
pub struct CpuArena {
    pub label: String,
    pub nodes: Vec<Node>,
    pub models: Vec<CpuModel>,
    pub materials: Vec<CpuMaterial>,
    pub textures: Vec<CpuTexture>,
    /// lights of the phase layers, game frame
    pub lights: Vec<EngineLight>,
    pub skipped_lights: Vec<(u32, LightSkip)>,
    /// SH L2 of the first key of the ambient file (R, G, B x 9)
    pub sh: Option<[[f32; 9]; 3]>,
    /// environment cube map next to the ambient file (same name, `.tex`; the plan does not name it)
    pub env_cube: Option<CpuCube>,
    /// attenuation LUT, 0..1
    pub lut: Option<Vec<f32>>,
    /// Fresnel LUT of the water (A8, 64 x 64 = 4096 bytes, row-major, as stored)
    pub water_fresnel: Option<Vec<u8>>,
    /// mask texture of the plane lights (`planelighting` PS 181), read from the first plane light that names one and whose
    /// file loads; without it the plane lights use the variant without mask (PS 130)
    pub light_mask: Option<CpuLightMask>,
    /// missing files, skipped materials, reader errors
    pub warnings: Vec<String>,
    pub bg_instances: usize,
    pub invisible_instances: usize,
    /// BG instances left out because their model is in `ArenaPlan::hide_models`
    pub hidden_by_plan: usize,
}

struct Walker<'a> {
    files: &'a dyn GameFiles,
    out: CpuArena,
    sgb_cache: BTreeMap<String, Option<SgbFile>>,
    /// lower-case model paths left out of the tree (`ArenaPlan::hide_models`)
    hide: BTreeSet<String>,
}

impl Walker<'_> {
    async fn sgb(&mut self, path: &str) -> Option<SgbFile> {
        if let Some(s) = self.sgb_cache.get(path) {
            return s.clone();
        }
        let s = match self.files.read(path).await {
            Ok(b) => match SgbFile::parse(&b) {
                Ok(s) => Some(s),
                Err(e) => {
                    self.out.warnings.push(format!("{path}: {e}"));
                    None
                }
            },
            Err(e) => {
                self.out.warnings.push(format!("{path}: {e}"));
                None
            }
        };
        self.sgb_cache.insert(path.to_string(), s.clone());
        s
    }

    /// Reads (together) the shared groups of a layer that the walk will ask for, into the cache.
    async fn prefetch_sgbs(&mut self, layer: &Layer, depth: usize) {
        if depth >= MAX_SGB_DEPTH {
            return;
        }
        let mut want: Vec<String> = Vec::new();
        for o in &layer.instances {
            if let InstanceKind::SharedGroup(g) = &o.kind {
                let p = g.asset_path.to_ascii_lowercase();
                if !g.asset_path.is_empty() && !self.sgb_cache.contains_key(&p) && !want.contains(&p) {
                    want.push(p);
                }
            }
        }
        if want.len() < 2 {
            return;
        }
        let refs: Vec<&String> = want.iter().collect();
        let read = read_many(self.files, &refs).await;
        for (p, r) in want.into_iter().zip(read) {
            let s = match r.and_then(|b| SgbFile::parse(&b).map_err(|e| e.to_string())) {
                Ok(s) => Some(s),
                Err(e) => {
                    self.out.warnings.push(format!("{p}: {e}"));
                    None
                }
            };
            self.sgb_cache.insert(p, s);
        }
    }

    /// Iterative walk (async recursion would need boxing): a stack of (layer, parent node, parent world, depth).
    async fn walk(&mut self, root: &Layer, layer_name: &str) {
        let mut stack: Vec<(Layer, Option<usize>, Mat4, usize)> = vec![(root.clone(), None, IDENTITY, 0)];
        while let Some((layer, parent, parent_world, depth)) = stack.pop() {
            self.prefetch_sgbs(&layer, depth).await;
            for o in &layer.instances {
                let world = mat_mul(&parent_world, &o.transform.matrix());
                match &o.kind {
                    InstanceKind::Bg(b) if !b.asset_path.is_empty() => {
                        if self.hide.contains(&b.asset_path.to_ascii_lowercase()) {
                            self.out.hidden_by_plan += 1;
                            continue;
                        }
                        self.out.bg_instances += 1;
                        if b.is_visible == 0 {
                            self.out.invisible_instances += 1;
                        }
                        self.out.nodes.push(Node {
                            parent,
                            transform: o.transform,
                            model: Some(b.asset_path.to_ascii_lowercase()),
                            instance_id: o.instance_id,
                            layer: layer_name.to_string(),
                        });
                    }
                    InstanceKind::SharedGroup(g) if !g.asset_path.is_empty() && depth < MAX_SGB_DEPTH => {
                        let id = self.out.nodes.len();
                        self.out.nodes.push(Node { parent, transform: o.transform, model: None, instance_id: o.instance_id, layer: layer_name.to_string() });
                        if let Some(s) = self.sgb(&g.asset_path.to_ascii_lowercase()).await {
                            for l in s.layers() {
                                stack.push((l.clone(), Some(id), world, depth + 1));
                            }
                        }
                    }
                    InstanceKind::Light(l) => match engine_light(o.instance_id, l, &world) {
                        Ok(e) => self.out.lights.push(e),
                        Err(s) => self.out.skipped_lights.push((o.instance_id, s)),
                    },
                    _ => {}
                }
            }
        }
    }
}

/// Reads and converts everything a phase shows. Errors on single files become warnings (the file is left out).
pub async fn load_arena(files: &dyn GameFiles, plan: ArenaPlan) -> CpuArena {
    let hide = plan.hide_models.iter().map(|p| p.to_ascii_lowercase()).collect();
    let mut w = Walker { files, out: CpuArena { label: plan.label.clone(), ..Default::default() }, sgb_cache: BTreeMap::new(), hide };
    // layers -> instance tree and lights
    let mut lgbs: BTreeMap<String, Option<LgbFile>> = BTreeMap::new();
    for (lgb_path, layer_name) in &plan.layers {
        if !lgbs.contains_key(lgb_path) {
            let f = match files.read(lgb_path).await {
                Ok(b) => LgbFile::parse(&b).map_err(|e| e.to_string()),
                Err(e) => Err(e),
            };
            if let Err(e) = &f {
                w.out.warnings.push(format!("{lgb_path}: {e}"));
            }
            lgbs.insert(lgb_path.clone(), f.ok());
        }
        let Some(Some(lgb)) = lgbs.get(lgb_path) else { continue };
        match lgb.layer(layer_name) {
            Some(l) => {
                let l = l.clone();
                w.walk(&l, layer_name).await;
            }
            None => w.out.warnings.push(format!("{lgb_path}: no layer {layer_name:?}")),
        }
    }
    let mut out = w.out;

    // ambient: first readable .amb, first key (which key the engine picks is OPEN)
    for a in &plan.ambient {
        match files.read(a).await.and_then(|b| AmbFile::parse(&b).map_err(|e| e.to_string())) {
            Ok(f) if !f.keys.is_empty() => {
                out.sh = Some(f.keys[0].sh);
                // the cube map of the same environment: `evl8097323.amb` -> `evl8097323.tex` (15_ambient.md §2: the
                // engine loads it with the .amb; the pairing by name is the pack's layout, not a proven rule)
                if plan.bc_supported {
                    let tp = format!("{}.tex", a.trim_end_matches(".amb"));
                    match files.read(&tp).await.and_then(|b| TexFile::parse(&b).map_err(|e| e.to_string())).and_then(|t| cube_texture(&tp, &t)) {
                        Ok(c) => out.env_cube = Some(c),
                        Err(e) => out.warnings.push(format!("{tp}: {e}")),
                    }
                }
                break;
            }
            Ok(_) => out.warnings.push(format!("{a}: no key")),
            Err(e) => out.warnings.push(format!("{a}: {e}")),
        }
    }
    if let Some(p) = &plan.attenuation_lut {
        match files.read(p).await.and_then(|b| TexFile::parse(&b).map_err(|e| e.to_string())) {
            Ok(t) => match t.decode_rgba8(0) {
                Ok(px) => out.lut = Some(px.chunks_exact(4).map(|c| c[0] as f32 / 255.0).collect()),
                Err(e) => out.warnings.push(format!("{p}: {e}")),
            },
            Err(e) => out.warnings.push(format!("{p}: {e}")),
        }
    }

    // mask of the plane lights: one texture is bound for the whole level (docs/tech/decor.md S6.2: a second distinct mask
    // would be left unmasked; no DSR / TEA layer has two)
    if let Some(p) = out.lights.iter().find_map(|l| l.plane.as_ref().map(|p| p.texture.clone()).filter(|t| !t.is_empty())) {
        match files.read(&p).await.and_then(|b| TexFile::parse(&b).map_err(|e| e.to_string())) {
            Ok(t) => match t.decode_rgba8(0) {
                Ok(px) => out.light_mask = Some(CpuLightMask { path: p, width: t.mips[0].width, height: t.mips[0].height, rgba: px }),
                Err(e) => out.warnings.push(format!("{p}: {e}")),
            },
            // a missing file is the state before the texture loads in the game: PS 130
            Err(e) => out.warnings.push(format!("{p}: {e} (plane lights without mask)")),
        }
    }

    // models
    let model_paths: BTreeSet<String> = out.nodes.iter().filter_map(|n| n.model.clone()).collect();
    let mut material_paths: BTreeSet<String> = BTreeSet::new();
    let wanted: Vec<&String> = model_paths.iter().filter(|p| !plan.have_models.contains(*p)).collect();
    let read = read_many(files, &wanted).await;
    let mut slicer = crate::model::load::Slicer::new();
    for (p, bytes) in wanted.into_iter().zip(read) {
        slicer.tick().await;
        let m = match bytes.and_then(|b| MdlFile::parse(&b).map_err(|e| e.to_string())) {
            Ok(m) => m,
            Err(e) => {
                out.warnings.push(format!("{p}: {e}"));
                continue;
            }
        };
        match model_meshes(&m) {
            Ok(meshes) => {
                for mesh in &meshes {
                    material_paths.insert(mesh.material.clone());
                }
                out.models.push(CpuModel { path: p.clone(), meshes });
            }
            Err(e) => out.warnings.push(format!("{p}: {e}")),
        }
    }

    // materials
    let mut tex_paths: BTreeSet<String> = BTreeSet::new();
    let wanted: Vec<&String> = material_paths.iter().filter(|p| !plan.have_materials.contains(*p)).collect();
    let read = read_many(files, &wanted).await;
    for (p, bytes) in wanted.into_iter().zip(read) {
        slicer.tick().await;
        match bytes.and_then(|b| MtrlFile::parse(&b).map_err(|e| e.to_string())) {
            Ok(f) => {
                let m = material(p, &f);
                if m.skip.is_none() {
                    tex_paths.extend(m.diffuse.iter().cloned());
                    tex_paths.extend(m.normal.iter().cloned());
                    tex_paths.extend(m.spec.iter().cloned());
                    if let Some(s) = &m.shaft {
                        tex_paths.extend(s.tex0.iter().cloned());
                        tex_paths.extend(s.tex1.iter().cloned());
                    }
                    if let Some(w) = &m.water {
                        tex_paths.extend(w.wave0.iter().cloned());
                        tex_paths.extend(w.wave1.iter().cloned());
                    }
                }
                out.materials.push(m);
            }
            Err(e) => out.warnings.push(format!("{p}: {e}")),
        }
    }
    // the Fresnel LUT of the water shader: a game file outside the level's tree, read when a water material is in this phase
    if let (Some(p), true) = (&plan.water_fresnel, out.materials.iter().any(|m| m.water.is_some())) {
        match files.read(p).await.and_then(|b| TexFile::parse(&b).map_err(|e| e.to_string())).and_then(|t| fresnel_lut(&t)) {
            Ok(b) => out.water_fresnel = Some(b),
            Err(e) => out.warnings.push(format!("{p}: {e} (water drawn without its Fresnel term)")),
        }
    }

    // textures
    let wanted: Vec<&String> = tex_paths.iter().filter(|p| !plan.have_textures.contains(*p)).collect();
    crate::model::load::probe(&format!("arena: {} textures to read", wanted.len()));
    let read = read_many(files, &wanted).await;
    crate::model::load::probe(&format!("arena: textures read ({:.1} MB raw)", read.iter().map(|b| b.as_ref().map_or(0, |b| b.len())).sum::<usize>() as f64 / 1048576.0));
    for (p, bytes) in wanted.into_iter().zip(read) {
        slicer.tick().await;
        match bytes.and_then(|b| TexFile::parse(&b).map_err(|e| e.to_string())) {
            Ok(t) => match texture(p, &t, plan.bc_supported) {
                Ok(t) => out.textures.push(t),
                Err(e) => out.warnings.push(format!("{p}: {e}")),
            },
            Err(e) => out.warnings.push(format!("{p}: {e}")),
        }
    }
    crate::model::load::probe(&format!("arena: textures parsed ({:.1} MB)", out.textures.iter().map(|t| t.mips.iter().map(|m| m.len()).sum::<usize>()).sum::<usize>() as f64 / 1048576.0));
    out
}

/// The Fresnel LUT of the water shader: A8, 64 x 64, the first mip as stored (the PS reads its alpha, `t3.wxyz` at l.437).
pub fn fresnel_lut(t: &TexFile) -> Result<Vec<u8>, String> {
    use xivsim_xivformats::tex::TexFormat;
    if t.header.format != TexFormat::A8 || t.width() != 64 || t.height() != 64 || t.is_volume() {
        return Err(format!("not the A8 64 x 64 Fresnel LUT ({:?} {}x{}x{})", t.header.format, t.width(), t.height(), t.depth()));
    }
    let b = t.mip(0).ok_or("no mip level")?;
    if b.len() < 64 * 64 {
        return Err("truncated".into());
    }
    Ok(b[..64 * 64].to_vec())
}

/// `XIVSIM_BG_UNSUPPORTED=draw|skip` (default `skip`): what to do with what the level port has no shader for
/// (`lightshaft.shpk`, `water.shpk`, any package outside [`BG_PACKAGES`]). `skip` leaves them out (a wrong draw hides
/// the scene); `draw` reads their mesh ranges ([`unsupported_ranges`]) and draws them with the bg shader, opaque, to see
/// where they sit. Not a port of those shaders (a reverse is under way elsewhere).
pub fn draw_unsupported() -> bool {
    std::env::var("XIVSIM_BG_UNSUPPORTED").is_ok_and(|v| v.eq_ignore_ascii_case("draw"))
}

/// Mesh indices of the ranges a model keeps apart from its ordinary LOD 0 meshes, in the order of the file: the water
/// range (`LodStruct.water_mesh_index / count`) and the light-shaft range (`ExtraLodStruct` values 0 and 1, Lumina
/// `LightShaftMeshIndex / Count`). The glass range (values 2 and 3) is NOT in this list: it is not read.
pub fn unsupported_ranges(m: &MdlFile) -> Vec<usize> {
    let mut v = Vec::new();
    let l = &m.lods[0];
    v.extend(l.water_mesh_index as usize..l.water_mesh_index as usize + l.water_mesh_count as usize);
    if let Some(x) = &m.extra_lods {
        let e = &x[0].values;
        v.extend(e[0] as usize..e[0] as usize + e[1] as usize);
    }
    v.retain(|&i| i < m.meshes.len());
    v
}

/// Mesh indices of the water range alone (`LodStruct.water_mesh_index / count` of LOD 0, docs/tech/decor-re/water.md S2.2:
/// `d2a0_a3_wat02.mdl` has index 0, count 1).
pub fn water_range(m: &MdlFile) -> Vec<usize> {
    let l = &m.lods[0];
    let mut v: Vec<usize> = (l.water_mesh_index as usize..l.water_mesh_index as usize + l.water_mesh_count as usize).collect();
    v.retain(|&i| i < m.meshes.len());
    v
}

/// Mesh indices of the light-shaft range alone (`ExtraLodStruct` values 0 and 1).
pub fn shaft_range(m: &MdlFile) -> Vec<usize> {
    let mut v = Vec::new();
    if let Some(x) = &m.extra_lods {
        let e = &x[0].values;
        v.extend(e[0] as usize..e[0] as usize + e[1] as usize);
    }
    v.retain(|&i| i < m.meshes.len());
    v
}

/// LOD 0 meshes of a model (positions, normals, UV0, tangents, indices) and their material paths. With
/// `XIVSIM_BG_UNSUPPORTED=draw` the water and light-shaft ranges follow ([`unsupported_ranges`]).
pub fn model_meshes(m: &MdlFile) -> Result<Vec<CpuMesh>, String> {
    let mut out = Vec::new();
    if m.lod_count() == 0 {
        return Ok(out);
    }
    let mut indices: Vec<usize> = m.lod_meshes(0).collect();
    // the light-shaft range is drawn by its own material ([`super::shaft`]), the water range by [`super::water`]
    let mut extra = if draw_unsupported() { unsupported_ranges(m) } else { shaft_range(m) };
    extra.extend(water_range(m));
    // the vertical-fog range ([`super::vfog`]): its own material, `verticalfog.shpk`
    extra.extend(m.vertical_fog_meshes(0));
    for i in extra {
        if !indices.contains(&i) {
            indices.push(i);
        }
    }
    for i in indices {
        let g = m.mesh_geometry(0, i).map_err(|e| e.to_string())?;
        if g.indices.is_empty() || g.positions.is_empty() {
            continue;
        }
        let n = g.positions.len();
        if g.indices.iter().any(|&x| x as usize >= n) {
            return Err(format!("mesh {i}: index outside its {n} vertices"));
        }
        out.push(CpuMesh {
            normals: g
                .normals
                .iter()
                .map(|v| {
                    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                    if l > 1e-8 {
                        [v[0] / l, v[1] / l, v[2] / l]
                    } else {
                        [0.0, 1.0, 0.0]
                    }
                })
                .collect(),
            uvs: g.uvs.iter().map(|u| [u[0], u[1]]).collect(),
            tangents: g.tangents.as_ref().map(|t| t.iter().map(|v| [v[0] * 2.0 - 1.0, v[1] * 2.0 - 1.0, v[2] * 2.0 - 1.0, v[3] * 2.0 - 1.0]).collect()),
            colors: g.colors.iter().any(|c| *c != [1.0; 4]).then(|| g.colors.clone()),
            positions: g.positions,
            indices: g.indices,
            material: g.material.trim_start_matches('/').to_ascii_lowercase(),
        });
    }
    Ok(out)
}

/// Shader packages drawn with the bg shader. Others are left out with a warning (OPEN: lightshaft.shpk is an additive
/// light volume, water.shpk a water surface; bguvscroll.shpk is drawn by the bg shader with its UV scroll, [`super::uvscroll`]).
pub const BG_PACKAGES: [&str; 2] = ["bg.shpk", "bguvscroll.shpk"];

pub fn material(path: &str, f: &MtrlFile) -> CpuMaterial {
    let tex = |id: u32| f.sampler_texture(id).map(|t| t.to_ascii_lowercase());
    let c3 = |id: u32, d: f32| {
        let v = f.constant(id).unwrap_or_default();
        [v.first().copied().unwrap_or(d), v.get(1).copied().unwrap_or(d), v.get(2).copied().unwrap_or(d)]
    };
    let dm = c3(ids::CONST_DIFFUSE, 1.0);
    let is_shaft = f.shader_package_name == super::shaft::ids::PACKAGE;
    let is_vfog = f.shader_package_name == super::vfog::ids::PACKAGE;
    let is_water = f.shader_package_name == super::water::ids::PACKAGE;
    let uvscroll = (f.shader_package_name == super::uvscroll::ids::PACKAGE).then(|| super::uvscroll::UvScrollConsts::from_mtrl(|id| f.constant(id)));
    let vfog = is_vfog.then(|| super::vfog::VfogConsts::from_mtrl(|id| f.constant(id)));
    let water = is_water.then(|| {
        let (consts, missing) = super::water::WaterConsts::from_mtrl(|id| f.constant(id));
        WaterMtrl { consts, missing, wave0: tex(super::water::ids::SAMPLER_WAVE0), wave1: tex(super::water::ids::SAMPLER_WAVE1) }
    });
    let skip = (!BG_PACKAGES.contains(&f.shader_package_name.as_str()) && !is_shaft && !is_vfog && !is_water && !draw_unsupported())
        .then(|| format!("shader package {} not ported (XIVSIM_BG_UNSUPPORTED=draw draws it, wrong)", f.shader_package_name));
    let shaft = is_shaft.then(|| {
        use super::shaft::ids;
        ShaftMtrl {
            consts: super::shaft::ShaftConsts { c1: c3(ids::CONST_C1, 0.0), c2: c3(ids::CONST_C2, 0.0), tint: c3(ids::CONST_TINT, 1.0),
                fade_floor: f.constant(ids::CONST_FADE_FLOOR).and_then(|v| v.first().copied()).unwrap_or(0.0),
            },
            tex0: tex(ids::SAMPLER0),
            tex1: tex(ids::SAMPLER1),
        }
    });
    CpuMaterial {
        shaft,
        vfog,
        water,
        uvscroll,
        path: path.to_string(),
        shader_package: f.shader_package_name.clone(),
        diffuse: tex(ids::SAMPLER_COLOR0),
        normal: tex(ids::SAMPLER_NORMAL0),
        spec: tex(ids::SAMPLER_SPEC0),
        diffuse_mul: [dm[0] * dm[0], dm[1] * dm[1], dm[2] * dm[2]],
        emissive: c3(ids::CONST_EMISSIVE, 0.0),
        // the threshold is the material's own constant 0x29AC0223 (0.5 on all 14 keyed TEA materials, which carry no
        // other constant of that id); the fallback is only for a keyed material without it
        alpha_test: (f.key(ids::KEY_ALPHA) == Some(ids::KEY_ALPHA_ON))
            .then(|| f.constant(ids::CONST_ALPHA_REF).and_then(|v| v.first().copied()).unwrap_or(ALPHA_TEST_THRESHOLD)),
        cull_back: f.hide_backfaces(),
        skip,
    }
}

/// The mip chain for upload: BC blocks as stored when the device takes them and the size is block aligned, else
/// RGBA8 decoded on the CPU.
pub fn texture(path: &str, t: &TexFile, bc_supported: bool) -> Result<CpuTexture, String> {
    let (w, h) = (t.width(), t.height());
    if w == 0 || h == 0 {
        return Err("empty texture".into());
    }
    let mips: Vec<_> = t.complete_mips().collect();
    if mips.is_empty() {
        return Err("no complete mip level".into());
    }
    let max_levels = 32 - w.max(h).leading_zeros();
    let count = mips.len().min(max_levels as usize);
    let bc = t.gpu_format().filter(|f| {
        matches!(
            f,
            GpuFormat::Bc1RgbaUnorm | GpuFormat::Bc2RgbaUnorm | GpuFormat::Bc3RgbaUnorm | GpuFormat::Bc4RUnorm | GpuFormat::Bc5RgUnorm | GpuFormat::Bc7RgbaUnorm
        )
    });
    if let (Some(f), true, true) = (bc, bc_supported, w % 4 == 0 && h % 4 == 0) {
        return Ok(CpuTexture { path: path.to_string(), width: w, height: h, layout: TexLayout::Bc(f), mips: mips[..count].iter().map(|m| m.data.clone()).collect() });
    }
    let mut out = Vec::with_capacity(count);
    for level in 0..count {
        out.push(t.decode_rgba8(level).map_err(|e| e.to_string())?);
    }
    Ok(CpuTexture { path: path.to_string(), width: w, height: h, layout: TexLayout::Rgba8, mips: out })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Report (not a check): per phase of TEA, every model of the layers (shared groups expanded): instances, place,
    /// world extent, LOD 0 / water / fog mesh counts, and per material the shader package, flags, keys, samplers,
    /// constants. `--ignored --nocapture`. Reads `packs/tea/game` then `packs/common/game`.
    #[test]
    #[ignore]
    fn phase_material_survey() {
        use std::collections::BTreeMap;
        use xivsim_xivformats::layer::{mat_point, Instance};
        use xivsim_xivformats::{DirSource, GameSource};
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let srcs = [DirSource::new(root.join("packs/tea/game")), DirSource::new(root.join("packs/common/game"))];
        let read = |p: &str| srcs.iter().find_map(|s| s.read(p).ok());
        let lgb = LgbFile::parse(&read("bg/ex1/02_dra_d2/alx/d2az/level/bg.lgb").unwrap()).unwrap();
        // model -> (count, rmin, rmax, ymin, ymax, max world half extent, max scale)
        type Acc = BTreeMap<String, (usize, f32, f32, f32, f32, f32, f32)>;
        fn walk(read: &dyn Fn(&str) -> Option<Vec<u8>>, objs: &[Instance], parent: &Mat4, depth: usize, acc: &mut Acc) {
            for o in objs {
                let w = mat_mul(parent, &o.transform.matrix());
                match &o.kind {
                    InstanceKind::Bg(b) if !b.asset_path.is_empty() => {
                        let p = mat_point(&w, [0.0; 3]);
                        let r = ((p[0] - 100.0).powi(2) + (p[2] - 100.0).powi(2)).sqrt();
                        let mut half = 0.0f32;
                        if let Some(m) = read(&b.asset_path.to_ascii_lowercase()).and_then(|b| MdlFile::parse(&b).ok()) {
                            let bb = m.bounding_boxes;
                            for c in 0..8 {
                                let q = [if c & 1 == 0 { bb.min[0] } else { bb.max[0] }, if c & 2 == 0 { bb.min[1] } else { bb.max[1] }, if c & 4 == 0 { bb.min[2] } else { bb.max[2] }];
                                let v = mat_point(&w, q);
                                half = half.max((v[0] - p[0]).abs()).max((v[1] - p[1]).abs()).max((v[2] - p[2]).abs());
                            }
                        }
                        let s = o.transform.scale.iter().cloned().fold(0.0f32, f32::max);
                        let e = acc.entry(b.asset_path.to_ascii_lowercase()).or_insert((0, f32::MAX, 0.0, f32::MAX, f32::MIN, 0.0, 0.0));
                        e.0 += 1;
                        e.1 = e.1.min(r);
                        e.2 = e.2.max(r);
                        e.3 = e.3.min(p[1]);
                        e.4 = e.4.max(p[1]);
                        e.5 = e.5.max(half);
                        e.6 = e.6.max(s);
                    }
                    InstanceKind::SharedGroup(g) if depth < MAX_SGB_DEPTH => {
                        if let Some(Ok(s)) = read(&g.asset_path.to_ascii_lowercase()).map(|b| SgbFile::parse(&b)) {
                            for l in s.layers() {
                                walk(read, &l.instances, &w, depth + 1, acc);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut seen_mat: BTreeSet<String> = BTreeSet::new();
        for (phase, names) in [(1, vec!["boss1", "boss1_light"]), (2, vec!["boss2", "boss2_light"]), (3, vec!["boss3"]), (4, vec!["boss4", "boss4_en"])] {
            let mut acc = Acc::new();
            for n in names {
                if let Some(l) = lgb.layer(n) {
                    walk(&read, &l.instances, &IDENTITY, 0, &mut acc);
                }
            }
            println!("=== P{phase}: {} models", acc.len());
            for (m, (n, r0, r1, y0, y1, half, sc)) in &acc {
                let Some(mdl) = read(m).and_then(|b| MdlFile::parse(&b).ok()) else {
                    println!("  {m} x{n}: UNREADABLE");
                    continue;
                };
                let l0 = &mdl.lods[0];
                let mats: Vec<String> = mdl.lod_meshes(0).map(|i| mdl.material_names()[mdl.meshes[i].material_index as usize].trim_start_matches('/').to_ascii_lowercase()).collect::<BTreeSet<_>>().into_iter().collect();
                println!(
                    "  {} x{n} r {r0:.0}-{r1:.0} y {y0:.0}..{y1:.0} halfext {half:.0} maxscale {sc:.1} meshes {} water {} fog {} mats {} extra(shaft,glass,matchg,crest) {:?}",
                    m.rsplit('/').next().unwrap(),
                    l0.mesh_count,
                    l0.water_mesh_count,
                    l0.vertical_fog_mesh_count,
                    mats.len(),
                    mdl.extra_lods.as_ref().map(|x| x[0].values[..8].to_vec())
                );
                for mp in mats {
                    if !seen_mat.insert(mp.clone()) {
                        continue;
                    }
                    let Some(f) = read(&mp).and_then(|b| MtrlFile::parse(&b).ok()) else {
                        println!("    MTRL {mp} MISSING");
                        continue;
                    };
                    let samplers: Vec<String> = f.samplers.iter().map(|s| format!("{:08x}:{}", s.id, f.textures.get(s.texture_index as usize).map(|t| t.path.rsplit('/').next().unwrap_or("")).unwrap_or("?"))).collect();
                    let consts: Vec<String> = f.constants.iter().map(|c| format!("{:08x}={:?}", c.id, f.constant_values(c).unwrap_or_default())).collect();
                    println!(
                        "    MTRL {} shpk={} flags={:#x} keys={:?} samplers={samplers:?} consts={consts:?}",
                        mp.rsplit('/').next().unwrap(),
                        f.shader_package_name,
                        f.shader_flags,
                        f.shader_keys.iter().map(|k| format!("{:08x}={:08x}", k.key, k.value)).collect::<Vec<_>>()
                    );
                }
            }
        }
    }

    #[test]
    fn mip_count_is_bounded_by_the_size() {
        assert_eq!(32 - 256u32.leading_zeros(), 9);
        assert_eq!(32 - 1u32.leading_zeros(), 1);
    }
}
