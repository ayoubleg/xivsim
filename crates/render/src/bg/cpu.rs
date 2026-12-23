//! CPU side of the level geometry: the layers of a phase expanded into an instance tree (LGB layers, SGB shared groups
//! nested to depth 8 like `XivExport/Program.cs:726-747`), the `.mdl` LOD 0 meshes, the `.mtrl` parameters the bg
//! shader reads and the `.tex` mip chains, all read raw from the pack through a [`GameFiles`] reader (folder on
//! native and asynchronous requests on the web). The native SqPack source may supply cached texture bytes.

use std::collections::{BTreeMap, BTreeSet};

use bevy::tasks::{BoxedFuture, ConditionalSend};
use xivsim_xivformats::amb::AmbFile;
use xivsim_xivformats::layer::{mat_mul, InstanceKind, Layer, Transform, IDENTITY};
use xivsim_xivformats::lgb::LgbFile;
use xivsim_xivformats::mdl::MdlFile;
use xivsim_xivformats::mtrl::MtrlFile;
use xivsim_xivformats::sgb::SgbFile;
use xivsim_xivformats::svb::SkyVisibility;
use xivsim_xivformats::tex::{GpuFormat, TexFile};

use super::lights::{engine_light, EngineLight, LightSkip};
use crate::progress::{LoadProgress, LoadStep};

/// Reads one game file by game path (`bg/ex1/...`): the fight layer first, then its base (03 §4).
pub trait GameFiles: ConditionalSend + Sync + 'static {
    fn read(&self, game_path: &str) -> BoxedFuture<'static, Result<Vec<u8>, String>>;

    fn progress(&self) -> Option<&LoadProgress> {
        None
    }
}

/// Files read at once by [`read_many`]: on the web each one is an HTTP request that waits its turn behind everything else
/// the page asks for, so reading them one after the other costs one wait per file (docs/tech/perf.md). Small enough to
/// keep the raw bytes in flight (textures: some MB each) in check.
const READ_AHEAD: usize = 16;

/// The native readers do blocking file I/O and decompression when first polled. Schedule the
/// complete read + decode on the existing I/O pool, up to 16 jobs in flight. Join in source
/// order so missing files never shift a material, a model or the warnings that identify it.
/// Keep at most one batch of raw bytes, including in the sliced, single-threaded web loader.
async fn read_many<T, F>(files: &dyn GameFiles, paths: &[&String], progress: Option<&LoadProgress>, decode: F) -> Vec<Result<T, String>>
where
    T: ConditionalSend + 'static,
    F: Fn(&str, &[u8]) -> Result<T, String> + Copy + ConditionalSend + 'static,
{
    let mut out = Vec::with_capacity(paths.len());
    #[cfg(not(target_arch = "wasm32"))]
    let probe = {
        static PROBE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        (*PROBE.get_or_init(|| std::env::var_os("XIVSIM_IO_PROBE").is_some())).then(std::time::Instant::now)
    };
    let mut slicer = crate::model::load::Slicer::new();
    #[cfg(not(target_arch = "wasm32"))]
    let pool = bevy::tasks::IoTaskPool::try_get().filter(|pool| pool.thread_num() > 1);
    for chunk in paths.chunks(READ_AHEAD) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(pool) = pool.filter(|_| chunk.len() > 1) {
            // The caller already runs on a loading worker. A direct, scoped batch avoids
            // rescheduling that parent for each finished file. Bevy preserves spawn order
            // when all jobs are spawned by this closure, with no nested scope jobs.
            out.extend(pool.scope(|scope| {
                for &path in chunk {
                    let read = files.read(path);
                    scope.spawn(async move {
                        let result = read.await.and_then(|bytes| decode(path, &bytes));
                        if let Some(progress) = progress {
                            progress.advance();
                        }
                        result
                    });
                }
            }));
            continue;
        }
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
        for (path, result) in chunk.iter().zip(done) {
            slicer.tick().await;
            out.push(result.unwrap_or_else(|| Err("read dropped".into())).and_then(|bytes| decode(path, &bytes)));
            if let Some(progress) = progress {
                progress.advance();
            }
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(started) = probe.filter(|_| !paths.is_empty()) {
        let kind = paths[0].rsplit('.').next().unwrap_or("");
        bevy::log::info!("XIVSIM_IO {} {} files, {} pool threads, {:.2} ms", paths.len(), kind, pool.map_or(1, |p| p.thread_num()), started.elapsed().as_secs_f64()*1000.);
    }
    out
}

/// Shared-group nesting limit (`XivExport/Program.cs:737`, `tools/collect` `Walk`).
pub const MAX_SGB_DEPTH: usize = 8;

/// `bg.shpk` sampler and constant ids, identified on the TEA materials by the texture each sampler binds (every
/// `bg.shpk` material of d2az binds `*_d.tex` / `dummy_d.tex` to 0x1E6FEF9C, `*_n.tex` to 0xAAB4D9E9, `*_s.tex` to
/// 0x1BBC2F12: survey `tests/level.rs d2az_material_survey`; names as in Penumbra: g_SamplerColorMap0 / NormalMap0 /
/// SpecularMap0). Material constant mappings come from the `bg.shpk` table (docs/tech/decor.md §5c).
pub mod ids {
    pub const SAMPLER_COLOR0: u32 = 0x1E6F_EF9C;
    pub const SAMPLER_COLOR1: u32 = 0x6968_DF0A;
    pub const SAMPLER_NORMAL0: u32 = 0xAAB4_D9E9;
    pub const SAMPLER_NORMAL1: u32 = 0xDDB3_E97F;
    /// 0x1BBC2F12 (`*_s.tex`, `dummy_s.tex`): its ALPHA is the emissive mask (bg.shpk PS 9, G-buffer: r1 = t2 sample,
    /// `E' = tex_d^2 x lerp(cb0[13], instance colour, blend) x instance power x r1.w`)
    pub const SAMPLER_SPEC0: u32 = 0x1BBC_2F12;
    /// 0x2C2A34DD: (0, 0, 0) on the black trim material, (0.5) on the red emissive trim, (1) elsewhere: the diffuse
    /// colour multiplier, squared as characterlegacy's `g_DiffuseColor` (OPEN for bg.shpk).
    pub const CONST_DIFFUSE: u32 = 0x2C2A_34DD;
    pub const CONST_EMISSIVE: u32 = 0x38A6_4362;
    /// `g_EmissiveGlarePower`, read by G-buffer PS 9 as `cb0[19].y`.
    pub const CONST_EMISSIVE_GLARE_POWER: u32 = 0xBFE9_D12D;
    /// Shader key 0xA9A3EE25 = 0x72AAA9AE: on the net / grating / gear materials (`*_net01a`, `*_ami01a`, gears).
    /// Taken as "alpha test on the colour map alpha", threshold [`super::ALPHA_TEST_THRESHOLD`] (OPEN: not read in bg.shpk).
    pub const KEY_ALPHA: u32 = 0xA9A3_EE25;
    pub const KEY_ALPHA_ON: u32 = 0x72AA_A9AE;
    /// Constant 0x29AC0223 = 0.5: present on exactly the materials that carry [`KEY_ALPHA`] = [`KEY_ALPHA_ON`]
    /// (`phase_material_survey`), read as the alpha reference (name not resolved: DEDUCED from the co-occurrence).
    pub const CONST_ALPHA_REF: u32 = 0x29AC_0223;
    pub const KEY_LAYER_BLEND: u32 = 0xB616_DC5A;
    pub const LAYER_BLEND_VERTEX: u32 = 0x1DF2_985C;
    pub const LAYER_BLEND_NORMAL_ALPHA: u32 = 0x9418_20BE;
    pub const KEY_VERTEX_COLOR: u32 = 0x4F4F_0636;
    pub const VERTEX_COLOR_ADD: u32 = 0xBD94_649A;
    pub const CONST_LAYER_COLOR_SCALE: u32 = 0xA5D0_2C52; // cb0[0]
    pub const CONST_LAYER_UV_SCALE: u32 = 0xBB99_CF76; // cb0[2]
    pub const CONST_LAYER_BLEND: u32 = 0x07ED_A444; // cb0[3]
    pub const KEY_LAYER_RESAMPLE: u32 = 0x36F7_2D5F;
    pub const LAYER_RESAMPLE_ON: u32 = 0x9807_BAC4;
    pub const CONST_LAYER_RESAMPLE_DEPTH: u32 = 0xB8AC_CE58; // cb0[7]
    pub const CONST_DIFFUSE1: u32 = 0x3F8A_C211; // cb0[10].rgb
    pub const CONST_EMISSIVE1: u32 = 0xAA67_6D0F; // cb0[14].rgb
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
    /// When provided, track the layers' object switches. Entries from this
    /// index on are alternatives, off if weather information is incomplete.
    pub obset_start: Option<usize>,
    /// A preview can sample the territory at a different hour and include terrain plates outside the LGB.
    pub time_override: Option<f32>,
    pub plates: Vec<Node>,
    /// model paths (any case) of the layers above that this phase does not show: coplanar variants of one floor stacked in the same
    /// layer (index key `hide_models` of the phase, docs/tech/pack-format.md)
    pub hide_models: Vec<String>,
    /// `.amb` files of the territory (the first readable one is used)
    pub ambient: Vec<String>,
    /// Scene containing the weather slot ids and the duty time.
    pub lvb: Option<String>,
    pub envb: Option<String>,
    pub cached_weather: Option<super::weather::WeatherAmbient>,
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
    /// the instance casts into the shadow maps of the level lights (byte `+0x52` of the instance, rule of the game:
    /// [`super::shadow_lights::decor_casts_light_shadow`]); a shared group carries `true`, it is not a model
    pub casts_light_shadow: bool,
}

#[derive(Clone, Debug)]
pub struct CpuMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    /// TEXCOORD0.zw, used by the second layer of a `bg.shpk` surface.
    pub(super) layer_uvs: Option<Vec<[f32; 2]>>,
    /// xyz tangent, w handedness, in -1..1 (the `.mdl` stores NBYTE4 0..1, mapped `x * 2 - 1`)
    pub tangents: Option<Vec<[f32; 4]>>,
    /// Vertex colour, only when some vertex differs from white (the light-shaft pixel shader reads `.w`)
    pub colors: Option<Vec<[f32; 4]>>,
    /// `COLOR1.rgb` for bg.shpk waving. Missing and zero-displacement streams need no GPU attribute.
    pub wind_mask: Option<Vec<[f32; 3]>>,
    pub indices: Vec<u16>,
    pub material: String,
    /// Extra streams used by the creator's river vertex shader.
    pub(super) river: Option<RiverMesh>,
}

#[derive(Clone, Debug)]
pub(super) struct RiverMesh {
    pub uv0: Vec<[f32; 4]>,
    pub uv1: Vec<[f32; 4]>,
    pub uv2: Vec<[f32; 2]>,
    pub flow: Vec<[f32; 4]>,
    pub colour: Vec<[f32; 4]>,
    pub reflection_weight: Vec<f32>,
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
    pub(super) layers: Option<LayeredBg>,
    /// specular / mask map (`g_SamplerSpecularMap0`), alpha = emissive mask
    pub spec: Option<String>,
    /// Encoded-space `0x2C2A34DD`, applied before the vertex tint and squaring.
    pub diffuse_mul: [f32; 3],
    pub(super) additive_vertex_color: bool,
    /// `0x38A64362`
    pub emissive: [f32; 3],
    /// Floored weight for the `bg.shpk` G-buffer, zero for packages without a verified glare path.
    pub emissive_glare_weight: f32,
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
    /// `river.shpk` uses its own constants, wave texture and whitecap texture.
    pub(super) river: Option<RiverMtrl>,
    /// `bguvscroll.shpk` material: its scroll constants ([`super::uvscroll`]); drawn by the bg shader
    pub uvscroll: Option<super::uvscroll::UvScrollConsts>,
    /// not drawn, and why (shader package without a port)
    pub skip: Option<String>,
}

/// Texture lookups and layer blend of bg.shpk G-buffer PS 6/8 and 52/54.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct LayeredBg {
    pub diffuse1: String,
    pub normal1: Option<String>,
    pub uv_scale: [f32; 4],
    pub color_uv_scale: [f32; 4],
    pub blend: [f32; 4],
    pub resample_depth: Option<[f32; 4]>,
    pub diffuse1_mul: [f32; 3],
    pub emissive1: [f32; 3],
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

#[derive(Clone, Debug, PartialEq)]
pub(super) struct RiverMtrl {
    pub rows: [[f32; 4]; 11],
    pub wave: Option<String>,
    pub whitecap: Option<String>,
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
#[derive(Clone, Debug, PartialEq)]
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
    pub switches: super::obset::Switches,
    pub skipped_lights: Vec<(u32, LightSkip)>,
    /// SH L2 of the first key of the ambient file (R, G, B x 9)
    pub sh: Option<[[f32; 9]; 3]>,
    pub weather: super::weather::WeatherAmbient,
    pub sky_visibility: SkyVisibility,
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

impl CpuArena {
    /// Duty time is fixed by the scene. The simulation owns weather changes.
    pub fn select_weather(&mut self, weather: Option<u32>) {
        self.switches.apply(weather, self.weather.time.unwrap_or(0.0), self.nodes.len());
    }

    pub fn select_lights(&mut self, hidden: &[bool], objects: &BTreeMap<(usize, u32), bool>) -> bool {
        self.switches.lights(&self.nodes, hidden, objects, &mut self.lights)
    }

    pub fn check_alternate_models(&mut self, drawable: impl Fn(&str) -> bool) {
        if !self.switches.check_models(&self.nodes, drawable) {
            self.warnings.push("missing alternate model, using the nominal room".to_string());
        }
    }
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
        let read = read_many(self.files, &refs, None, |_, b| SgbFile::parse(b).map_err(|e| e.to_string())).await;
        for (p, r) in want.into_iter().zip(read) {
            let s = match r {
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
    async fn walk(&mut self, root: &Layer, layer_name: &str, nominal: Option<bool>) {
        let refs = match nominal {
            Some(on) => self.out.switches.layer(self.files, root, on, &mut self.out.warnings).await,
            None => BTreeMap::new(),
        };
        let mut stack = vec![(root.clone(), None, IDENTITY, 0, None)];
        while let Some((layer, parent, parent_world, depth, inherited)) = stack.pop() {
            self.prefetch_sgbs(&layer, depth).await;
            for o in &layer.instances {
                let track = if depth == 0 { refs.get(&(o.asset_type, o.instance_id)).copied() } else { inherited };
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
                        if let Some(t) = track {
                            self.out.switches.node(t, self.out.nodes.len());
                        }
                        self.out.nodes.push(Node {
                            parent,
                            transform: o.transform,
                            model: Some(b.asset_path.to_ascii_lowercase()),
                            instance_id: o.instance_id,
                            layer: layer_name.to_string(),
                            casts_light_shadow: super::shadow_lights::decor_casts_light_shadow(b.render_light_shadow_enabled),
                        });
                    }
                    InstanceKind::SharedGroup(g) if !g.asset_path.is_empty() && depth < MAX_SGB_DEPTH => {
                        let id = self.out.nodes.len();
                        if let Some(t) = track {
                            self.out.switches.node(t, id);
                        }
                        self.out.nodes.push(Node { parent, transform: o.transform, model: None, instance_id: o.instance_id, layer: layer_name.to_string(), casts_light_shadow: true });
                        if let Some(s) = self.sgb(&g.asset_path.to_ascii_lowercase()).await {
                            for l in s.layers() {
                                stack.push((l.clone(), Some(id), world, depth + 1, track));
                            }
                        } else if nominal == Some(false) {
                            self.out.switches.incomplete();
                        }
                    }
                    InstanceKind::Light(l) => match engine_light(o.instance_id, l, &world) {
                        Ok(e) => {
                            if let Some(p) = parent.filter(|_| nominal.is_some()) {
                                let enabled = !layer.ob_set_enable_referenced.iter()
                                    .any(|r| r.instance_id == o.instance_id && r.ob_set_enable == 0);
                                self.out.switches.group_light(p, self.out.lights.len(), o.instance_id, enabled);
                            }
                            if let Some(t) = track {
                                self.out.switches.light(t, self.out.lights.len());
                            }
                            self.out.lights.push(e);
                        }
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
    for (i, (lgb_path, layer_name)) in plan.layers.iter().enumerate() {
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
        let Some(Some(lgb)) = lgbs.get(lgb_path) else {
            w.out.switches.incomplete();
            continue;
        };
        match lgb.layer(layer_name) {
            Some(l) => {
                let l = l.clone();
                w.walk(&l, layer_name, plan.obset_start.map(|start| i < start)).await;
            }
            None => {
                w.out.switches.incomplete();
                w.out.warnings.push(format!("{lgb_path}: no layer {layer_name:?}"));
            }
        }
    }
    let mut out = w.out;

    // The visibility map and weather table share the same scene header.
    let lvb = match plan.lvb.as_deref() {
        Some(lvb) if !out.nodes.is_empty() || plan.cached_weather.is_none() => files.read(lvb).await.ok(),
        _ => None,
    };
    if !out.nodes.is_empty() {
        if let Some(path) = lvb.as_deref().and_then(SkyVisibility::path_from_lvb) {
            match files.read(path).await.and_then(|data| SkyVisibility::parse(&data).map_err(|e| e.to_string())) {
                Ok(visibility) => out.sky_visibility = visibility,
                Err(e) => out.warnings.push(format!("{path}: {e}")),
            }
        }
    }

    // Keep the first key as a fallback for older packs without a scene or weather slot.
    for a in &plan.ambient {
        match files.read(a).await.and_then(|b| AmbFile::parse(&b).map_err(|e| e.to_string())) {
            Ok(f) if !f.keys.is_empty() => {
                out.sh = Some(f.keys[0].sh);
                out.weather = super::weather::WeatherAmbient::load(files, &plan, lvb.as_deref(), &f).await;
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
    // Projection is a scene setting, including levels without an ambient probe.
    if let Some(slots) = lvb.as_deref().and_then(xivsim_xivformats::amb::WeatherSlots::from_lvb) {
        out.weather.project_decals_on_water = slots.project_decals_on_water;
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

    out.nodes.extend(plan.plates);
    let progress = files.progress();
    // models
    let model_paths: BTreeSet<String> = out.nodes.iter().filter_map(|n| n.model.clone()).collect();
    let mut material_paths: BTreeSet<String> = BTreeSet::new();
    let wanted: Vec<&String> = model_paths.iter().filter(|p| !plan.have_models.contains(*p)).collect();
    if let Some(progress) = progress {
        progress.begin(LoadStep::Geometry, wanted.len());
    }
    let models = read_many(files, &wanted, progress, |_, b| {
        let model = MdlFile::parse(b).map_err(|e| e.to_string())?;
        model_meshes(&model)
    }).await;
    for (p, result) in wanted.into_iter().zip(models) {
        match result {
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
    if let Some(progress) = progress {
        progress.begin(LoadStep::Materials, wanted.len());
    }
    let materials = read_many(files, &wanted, progress, |path, b| {
        let f = MtrlFile::parse(b).map_err(|e| e.to_string())?;
        Ok(material(path, &f))
    }).await;
    for (p, result) in wanted.into_iter().zip(materials) {
        match result {
            Ok(m) => {
                if m.skip.is_none() {
                    tex_paths.extend(m.diffuse.iter().cloned());
                    tex_paths.extend(m.normal.iter().cloned());
                    tex_paths.extend(m.spec.iter().cloned());
                    if let Some(layers) = &m.layers {
                        tex_paths.insert(layers.diffuse1.clone());
                        tex_paths.extend(layers.normal1.iter().cloned());
                    }
                    if let Some(s) = &m.shaft {
                        tex_paths.extend(s.tex0.iter().cloned());
                        tex_paths.extend(s.tex1.iter().cloned());
                    }
                    if let Some(w) = &m.water {
                        tex_paths.extend(w.wave0.iter().cloned());
                        tex_paths.extend(w.wave1.iter().cloned());
                    }
                    if let Some(r) = &m.river {
                        tex_paths.extend(r.wave.iter().cloned());
                        tex_paths.extend(r.whitecap.iter().cloned());
                    }
                }
                out.materials.push(m);
            }
            Err(e) => out.warnings.push(format!("{p}: {e}")),
        }
    }
    // the Fresnel LUT of the water shader: a game file outside the level's tree, read when a water material is in this phase
    if let (Some(p), true) = (&plan.water_fresnel, out.materials.iter().any(|m| m.water.is_some() || m.river.is_some())) {
        match files.read(p).await.and_then(|b| TexFile::parse(&b).map_err(|e| e.to_string())).and_then(|t| fresnel_lut(&t)) {
            Ok(b) => out.water_fresnel = Some(b),
            Err(e) => out.warnings.push(format!("{p}: {e} (water drawn without its Fresnel term)")),
        }
    }

    // textures
    let wanted: Vec<&String> = tex_paths.iter().filter(|p| !plan.have_textures.contains(*p)).collect();
    crate::model::load::probe(&format!("arena: {} textures to read", wanted.len()));
    let bc_supported = plan.bc_supported;
    if let Some(progress) = progress {
        progress.begin(LoadStep::Textures, wanted.len());
    }
    let textures = read_many(files, &wanted, progress, move |path, b| {
        let t = TexFile::parse(b).map_err(|e| e.to_string())?;
        texture(path, &t, bc_supported)
    }).await;
    for (p, result) in wanted.into_iter().zip(textures) {
        match result {
            Ok(t) => out.textures.push(t),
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

fn river_mesh(m: &MdlFile, index: usize) -> Option<RiverMesh> {
    use xivsim_xivformats::mdl::usage;

    let attributes = m.mesh_attributes(0, index).ok()?;
    let get = |kind, index| {
        attributes.iter().find(|a| a.element.usage == kind && a.element.usage_index == index).map(|a| &a.data)
    };
    let position = get(usage::POSITION, 0)?;
    get(usage::TANGENT1, 0)?;
    Some(RiverMesh {
        uv0: get(usage::UV, 0)?.clone(),
        uv1: get(usage::UV, 1)?.clone(),
        uv2: get(usage::UV, 2)?.iter().map(|uv| [uv[0], uv[1]]).collect(),
        flow: get(usage::TANGENT2, 0)?.iter().map(|v| v.map(|c| c * 2.0 - 1.0)).collect(),
        colour: get(usage::COLOR, 0)?.clone(),
        reflection_weight: position.iter().map(|p| p[3]).collect(),
    })
}

fn wind_mask(m: &MdlFile, index: usize) -> Result<Option<Vec<[f32; 3]>>, String> {
    use xivsim_xivformats::mdl::usage;

    let is_color1 = |element: &xivsim_xivformats::mdl::VertexElement| element.usage == usage::COLOR && element.usage_index == 1;
    // The usual static mesh has no COLOR1. Decode the extra stream only on meshes that declare it.
    if !m.vertex_declarations[index].elements.iter().any(is_color1) {
        return Ok(None);
    }
    let mask = m.mesh_attributes(0, index).map_err(|e| e.to_string())?.into_iter().rfind(|a| is_color1(&a.element));
    Ok(mask.and_then(|attribute| {
        attribute.data.iter().any(|rgba| rgba[0] != 0.0 || rgba[2] != 0.0)
            .then(|| attribute.data.into_iter().map(|[r, g, b, _]| [r, g, b]).collect())
    }))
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
    let water = water_range(m);
    // the light-shaft range is drawn by its own material ([`super::shaft`]), the water range by [`super::water`]
    let mut extra = if draw_unsupported() { unsupported_ranges(m) } else { shaft_range(m) };
    extra.extend(water.iter().copied());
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
            layer_uvs: g.uvs.iter().any(|u| u[2] != 0.0 || u[3] != 0.0)
                .then(|| g.uvs.iter().map(|u| [u[2], u[3]]).collect()),
            tangents: g.tangents.as_ref().map(|t| t.iter().map(|v| [v[0] * 2.0 - 1.0, v[1] * 2.0 - 1.0, v[2] * 2.0 - 1.0, v[3] * 2.0 - 1.0]).collect()),
            colors: g.colors.iter().any(|c| *c != [1.0; 4]).then(|| g.colors.clone()),
            wind_mask: wind_mask(m, i)?,
            positions: g.positions,
            indices: g.indices,
            material: g.material.trim_start_matches('/').to_ascii_lowercase(),
            river: if water.contains(&i) { river_mesh(m, i) } else { None },
        });
    }
    Ok(out)
}

/// Shader packages drawn with the bg shader. Others are left out with a warning (OPEN: lightshaft.shpk is an additive
/// light volume, water.shpk a water surface; bguvscroll.shpk is drawn by the bg shader with its UV scroll, [`super::uvscroll`]).
// Foliage and flowers use the same texture slots, cutout key and threshold as bg.shpk.
pub const BG_PACKAGES: [&str; 3] = ["bg.shpk", "bguvscroll.shpk", "bgprop.shpk"];

pub fn material(path: &str, f: &MtrlFile) -> CpuMaterial {
    let tex = |id: u32| f.sampler_texture(id).map(|t| t.to_ascii_lowercase());
    let c3 = |id: u32, d: f32| {
        let v = f.constant(id).unwrap_or_default();
        [v.first().copied().unwrap_or(d), v.get(1).copied().unwrap_or(d), v.get(2).copied().unwrap_or(d)]
    };
    let dm = c3(ids::CONST_DIFFUSE, 1.0);
    let alpha_cutout = f.key(ids::KEY_ALPHA) == Some(ids::KEY_ALPHA_ON);
    let layers = (|| {
        if f.shader_package_name != "bg.shpk" || alpha_cutout {
            return None;
        }
        let normal1 = match f.key(ids::KEY_LAYER_BLEND)? {
            ids::LAYER_BLEND_VERTEX => None,
            ids::LAYER_BLEND_NORMAL_ALPHA => Some(tex(ids::SAMPLER_NORMAL1)?),
            _ => return None,
        };
        let c4 = |id, default| f.constant(id).and_then(|v| v.try_into().ok()).unwrap_or(default);
        let uv_scale = c4(ids::CONST_LAYER_UV_SCALE, [1.0; 4]);
        let color_scale = c4(ids::CONST_LAYER_COLOR_SCALE, [1.0; 4]);
        Some(LayeredBg {
            diffuse1: tex(ids::SAMPLER_COLOR1)?,
            normal1,
            uv_scale,
            color_uv_scale: std::array::from_fn(|i| uv_scale[i] * color_scale[i]),
            blend: c4(ids::CONST_LAYER_BLEND, [0.0; 4]),
            resample_depth: (f.key(ids::KEY_LAYER_RESAMPLE) == Some(ids::LAYER_RESAMPLE_ON))
                .then(|| c4(ids::CONST_LAYER_RESAMPLE_DEPTH, [50.0, 100.0, 50.0, 100.0])),
            diffuse1_mul: c3(ids::CONST_DIFFUSE1, 1.0),
            emissive1: c3(ids::CONST_EMISSIVE1, 0.0),
        })
    })();
    let is_shaft = f.shader_package_name == super::shaft::ids::PACKAGE;
    let is_vfog = f.shader_package_name == super::vfog::ids::PACKAGE;
    let is_water = f.shader_package_name == super::water::ids::PACKAGE;
    let is_river = f.shader_package_name == super::river::PACKAGE;
    let uvscroll = (f.shader_package_name == super::uvscroll::ids::PACKAGE).then(|| super::uvscroll::UvScrollConsts::from_mtrl(|id| f.constant(id)));
    let vfog = is_vfog.then(|| super::vfog::VfogConsts::from_mtrl(|id| f.constant(id)));
    let water = is_water.then(|| {
        let (consts, missing) = super::water::WaterConsts::from_mtrl(|id| f.constant(id));
        WaterMtrl { consts, missing, wave0: tex(super::water::ids::SAMPLER_WAVE0), wave1: tex(super::water::ids::SAMPLER_WAVE1) }
    });
    let river = is_river.then(|| RiverMtrl {
        rows: super::river::constants(|id| f.constant(id)),
        wave: tex(super::river::WAVE_MAP),
        whitecap: tex(super::river::WHITECAP_MAP),
    });
    let skip = (!BG_PACKAGES.contains(&f.shader_package_name.as_str()) && !is_shaft && !is_vfog && !is_water && !is_river && !draw_unsupported())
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
        river,
        uvscroll,
        path: path.to_string(),
        shader_package: f.shader_package_name.clone(),
        diffuse: tex(ids::SAMPLER_COLOR0),
        normal: tex(ids::SAMPLER_NORMAL0),
        layers,
        spec: tex(ids::SAMPLER_SPEC0),
        diffuse_mul: dm,
        additive_vertex_color: f.shader_package_name == "bg.shpk" && f.key(ids::KEY_VERTEX_COLOR) == Some(ids::VERTEX_COLOR_ADD),
        emissive: c3(ids::CONST_EMISSIVE, 0.0),
        emissive_glare_weight: if f.shader_package_name == "bg.shpk" {
            // The shader package default is 1.0 when the material has no override.
            f.constant(ids::CONST_EMISSIVE_GLARE_POWER).and_then(|v| v.first().copied()).unwrap_or(1.0).max(2.0 / 255.0)
        } else {
            0.0
        },
        // the threshold is the material's own constant 0x29AC0223 (0.5 on all 14 keyed TEA materials, which carry no
        // other constant of that id); the fallback is only for a keyed material without it
        alpha_test: alpha_cutout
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

    #[test]
    fn recorded_room_switches_its_floor_and_light_list_together() {
        // The layout bytes are optional in a source checkout. Exercise the
        // walker with the exported LGB, SGB and OBSB, without a GPU or game.
        use std::path::PathBuf;
        struct Files(PathBuf, bool);
        impl GameFiles for Files {
            fn read(&self, path: &str) -> BoxedFuture<'static, Result<Vec<u8>, String>> {
                let file = self.0.join(path);
                let missing = self.1 && path.ends_with("bg_03.obsb");
                Box::pin(async move {
                    if missing { Err("missing switch".to_string()) }
                    else { std::fs::read(file).map_err(|e| e.to_string()) }
                })
            }
        }
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs/dsr/game");
        let Ok(bytes) = std::fs::read(dir.join("bg/ffxiv/roc_r1/fld/r1fz/level/bg.lgb")) else { return };
        let lgb = LgbFile::parse(&bytes).unwrap();
        let build = |missing: bool, no_ref: bool| {
            let files = Files(dir.clone(), missing);
            let mut w = Walker { files: &files, out: CpuArena::default(), sgb_cache: BTreeMap::new(), hide: BTreeSet::new() };
            for (name, nominal) in [
                ("r1fz_d00_stg_01", true), ("r1fz_d00_light01_2", true),
                ("c00_knights_ultimate___gmc02", true),
                ("r1fz_c00_stg_3456", false), ("r1fz_c00_stg_02_05_shaft", false),
                ("r1fz_c00_light02", false),
            ] {
                let mut layer = lgb.layer(name).unwrap().clone();
                if no_ref && name == "r1fz_c00_stg_3456" { layer.ob_set_referenced.clear(); }
                bevy::tasks::block_on(w.walk(&layer, name, Some(nominal)));
            }
            w.out
        };
        let mut a = build(false, false);
        assert!(a.warnings.is_empty(), "{:?}", a.warnings);
        let mut hidden: Vec<_> = a.nodes.iter().map(|n| n.layer.ends_with("gmc02")).collect();
        let eye = a.nodes.iter().position(|n| n.instance_id == 8600160).unwrap();
        let check = |a: &mut CpuArena, weather, hall: bool| {
            a.select_weather(weather);
            for (i, n) in a.nodes.iter().enumerate() {
                if n.layer.starts_with("r1fz_c00_stg") { assert_eq!(a.switches.hidden(i), hall); }
                if n.layer.starts_with("r1fz_d00_stg") { assert_ne!(a.switches.hidden(i), hall); }
            }
        };
        for (weather, hall, count) in [
            (None, true, 18), (Some(45), true, 18), (Some(44), false, 2),
            (Some(45), true, 18), (Some(44), false, 2), (Some(9999), true, 18),
        ] {
            check(&mut a, weather, hall);
            a.select_lights(&hidden, &BTreeMap::new());
            assert_eq!(a.lights.len(), count, "weather {weather:?}");
            assert!(!a.select_lights(&hidden, &BTreeMap::new()));
        }
        hidden[eye] = false;
        assert!(a.select_lights(&hidden, &BTreeMap::new()));
        assert_eq!(a.lights.len(), 19);
        assert!(a.select_lights(&hidden, &BTreeMap::from([((eye, 2), false)])));
        assert_eq!(a.lights.len(), 18);
        hidden[eye] = true;
        for (missing, no_ref) in [(true, false), (false, true), (false, false)] {
            let mut partial = build(missing, no_ref);
            if !missing && !no_ref { partial.check_alternate_models(|_| false); }
            assert!(!partial.warnings.is_empty());
            check(&mut partial, Some(44), true);
            partial.select_lights(&hidden, &BTreeMap::new());
            assert_eq!(partial.lights.len(), 18);
        }
    }

    #[test]
    fn read_many_preserves_slots_and_counts_all_results_across_batches() {
        struct Files;
        impl GameFiles for Files {
            fn read(&self, path: &str) -> BoxedFuture<'static, Result<Vec<u8>, String>> {
                let i = path.parse::<u8>().unwrap();
                Box::pin(async move {
                    if i == 2 { Err("missing".into()) } else { Ok(vec![i]) }
                })
            }
        }
        let paths: Vec<_> = (0..READ_AHEAD * 2 + 1).map(|i| i.to_string()).collect();
        let refs: Vec<_> = paths.iter().collect();
        let progress = LoadProgress::default();
        progress.begin(LoadStep::Textures, paths.len());
        let values = bevy::tasks::block_on(read_many(&Files, &refs, Some(&progress), |path, data| {
            assert_eq!(path, data[0].to_string());
            if data[0] == 17 { Err("invalid".into()) } else { Ok(data[0]) }
        }));
        let snapshot = progress.snapshot();
        assert_eq!((snapshot.step, snapshot.done, snapshot.total), (LoadStep::Textures, paths.len(), paths.len()));
        assert_eq!(values.len(), paths.len());
        for (i, result) in values.into_iter().enumerate() {
            assert_eq!(result, match i {
                2 => Err("missing".into()),
                17 => Err("invalid".into()),
                _ => Ok(i as u8),
            });
        }
    }

    #[test]
    fn bg_emissive_glare_uses_the_mtrl_override_or_shader_default() {
        use xivsim_xivformats::mtrl::Constant;

        let mut bytes = vec![0; 16]; // fixed header, with no textures, sets or additional data
        bytes[..4].copy_from_slice(&0x0103_0000u32.to_le_bytes());
        bytes[8..10].copy_from_slice(&8u16.to_le_bytes());
        bytes.extend_from_slice(b"bg.shpk\0");
        bytes.extend_from_slice(&[0; 12]); // empty shader header
        let file_size = bytes.len() as u16;
        bytes[4..6].copy_from_slice(&file_size.to_le_bytes());
        let mut mtrl = MtrlFile::parse(&bytes).unwrap();
        // This unrelated constant appeared as the weight in an earlier reverse note.
        mtrl.constants.push(Constant { id: 0x8F8B_0070, byte_offset: 0, byte_size: 4 });
        mtrl.shader_values.extend_from_slice(&0.8f32.to_le_bytes());
        assert_eq!(material("test.mtrl", &mtrl).emissive_glare_weight, 1.0);

        mtrl.constants.push(Constant { id: 0xBFE9_D12D, byte_offset: 4, byte_size: 4 });
        mtrl.shader_values.extend_from_slice(&0.3f32.to_le_bytes());
        assert_eq!(material("test.mtrl", &mtrl).emissive_glare_weight, 0.3);
        mtrl.shader_values[4..8].copy_from_slice(&0.0f32.to_le_bytes());
        assert_eq!(material("test.mtrl", &mtrl).emissive_glare_weight, 2.0 / 255.0);

        mtrl.shader_package_name = "bguvscroll.shpk".into();
        assert_eq!(material("test.mtrl", &mtrl).emissive_glare_weight, 0.0);
    }

    #[test]
    fn bg_terrain_selects_the_second_layer_from_its_shader_key() {
        use xivsim_xivformats::mtrl::{Constant, MtrlTexture, Sampler, ShaderKey};

        let package = b"bg.shpk\0";
        let mut bytes = vec![0; 16];
        bytes[..4].copy_from_slice(&0x0103_0000u32.to_le_bytes());
        bytes[8..10].copy_from_slice(&(package.len() as u16).to_le_bytes());
        bytes.extend_from_slice(package);
        bytes.extend_from_slice(&[0; 12]);
        let size = bytes.len() as u16;
        bytes[4..6].copy_from_slice(&size.to_le_bytes());
        let mut file = MtrlFile::parse(&bytes).unwrap();
        for (index, (id, name)) in [(ids::SAMPLER_COLOR1, "Layer_D.tex"), (ids::SAMPLER_NORMAL1, "Layer_N.tex")].into_iter().enumerate() {
            file.textures.push(MtrlTexture { offset: 0, flags: 0, path: name.into() });
            file.samplers.push(Sampler { id, flags: 0, texture_index: index as u8, padding: [0; 3] });
        }
        for (id, values) in [(ids::CONST_LAYER_UV_SCALE, [0.75f32, 0.75, 1.0, 1.0]), (ids::CONST_LAYER_COLOR_SCALE, [2.0, 3.0, 4.0, 5.0])] {
            file.constants.push(Constant { id, byte_offset: file.shader_values.len() as u16, byte_size: 16 });
            file.shader_values.extend(values.into_iter().flat_map(f32::to_le_bytes));
        }
        assert!(!material("ground.mtrl", &file).additive_vertex_color);

        file.shader_keys.push(ShaderKey { key: ids::KEY_VERTEX_COLOR, value: ids::VERTEX_COLOR_ADD });
        let single = material("ground_bgs0.mtrl", &file);
        assert!(single.layers.is_none());
        assert!(single.additive_vertex_color);

        file.shader_keys.push(ShaderKey { key: ids::KEY_LAYER_BLEND, value: ids::LAYER_BLEND_VERTEX });
        let ground = material("ground.mtrl", &file);
        assert!(ground.additive_vertex_color);
        let layers = ground.layers.unwrap();
        assert_eq!(layers.diffuse1, "layer_d.tex");
        assert!(layers.normal1.is_none());
        assert_eq!(layers.uv_scale, [0.75, 0.75, 1.0, 1.0]);
        assert_eq!(layers.color_uv_scale, [1.5, 2.25, 4.0, 5.0]);
        assert_eq!(layers.resample_depth, None);

        file.shader_keys.push(ShaderKey { key: ids::KEY_LAYER_RESAMPLE, value: ids::LAYER_RESAMPLE_ON });
        assert_eq!(material("ground.mtrl", &file).layers.unwrap().resample_depth, Some([50.0, 100.0, 50.0, 100.0]));
        let fade_depths = [100.0f32, 50.0, 60.0, 40.0];
        file.constants.push(Constant {
            id: ids::CONST_LAYER_RESAMPLE_DEPTH,
            byte_offset: file.shader_values.len() as u16,
            byte_size: 16,
        });
        file.shader_values.extend(fade_depths.into_iter().flat_map(f32::to_le_bytes));
        assert_eq!(material("ground.mtrl", &file).layers.unwrap().resample_depth, Some(fade_depths));

        file.shader_keys[1].value = ids::LAYER_BLEND_NORMAL_ALPHA;
        assert_eq!(material("ground.mtrl", &file).layers.unwrap().normal1.as_deref(), Some("layer_n.tex"));
        file.samplers.pop();
        assert!(material("ground.mtrl", &file).layers.is_none());
    }

    #[test]
    fn river_uses_whitecaps_without_enabling_the_water_screen_pass() {
        use super::super::river;
        use xivsim_xivformats::mtrl::{MtrlTexture, Sampler};

        let package = b"river.shpk\0";
        let mut bytes = vec![0; 16];
        bytes[..4].copy_from_slice(&0x0103_0000u32.to_le_bytes());
        bytes[8..10].copy_from_slice(&(package.len() as u16).to_le_bytes());
        bytes.extend_from_slice(package);
        bytes.extend_from_slice(&[0; 12]);
        let size = bytes.len() as u16;
        bytes[4..6].copy_from_slice(&size.to_le_bytes());
        let mut file = MtrlFile::parse(&bytes).unwrap();
        for (index, (id, name)) in [(river::WAVE_MAP, "wave.tex"), (river::WHITECAP_MAP, "whitecap.tex")].into_iter().enumerate() {
            file.textures.push(MtrlTexture { offset: 0, flags: 0, path: name.into() });
            file.samplers.push(Sampler { id, flags: 0, texture_index: index as u8, padding: [0; 3] });
        }

        let material = material("river.mtrl", &file);
        assert!(material.skip.is_none());
        assert!(material.water.is_none());
        let river = material.river.unwrap();
        assert_eq!(river.wave.as_deref(), Some("wave.tex"));
        assert_eq!(river.whitecap.as_deref(), Some("whitecap.tex"));
    }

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
        fn walk(read: &dyn Fn(&str) -> Option<Vec<u8>>, objs: &[Instance], parent: &xivsim_xivformats::layer::Mat4, depth: usize, acc: &mut Acc) {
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
