//! Asynchronous model loading: the files come through a [`FileReader`] (native: the pack folders; web: HTTP), are
//! parsed by `xivsim-xivformats` and turned into a [`CpuModel`]. Nothing is written to disk, nothing is cached: the
//! game files are read raw every run (docs/tech/render-models.md section 1).

use bevy::tasks::BoxedFuture;

use crate::progress::{LoadProgress, LoadStep};
use super::cpu::CpuModel;
pub use super::anim::AnimSpec;

/// Measurement hook (docs/tech/perf.md): the app sets it in `memstat` builds to log the heap at a few load stages.
pub static PROBE: std::sync::OnceLock<fn(&str)> = std::sync::OnceLock::new();

/// Calls the [`PROBE`] when set (nothing otherwise).
pub fn probe(label: &str) {
    if let Some(f) = PROBE.get() {
        f(label);
    }
}

/// Gives the thread back to the host for one turn of its event loop (web build: a timer / message, so the page can draw,
/// answer the mouse and run the other loads). `None` (native, tests): the loaders never slice their work, nothing changes.
/// The app sets it once at start (docs/tech/web.md, "Chargement sans tâche longue").
pub static YIELD: std::sync::OnceLock<fn() -> BoxedFuture<'static, ()>> = std::sync::OnceLock::new();

/// Whether the loaders cut their CPU work into slices (the web build, where one thread draws and decodes).
pub fn slicing() -> bool {
    YIELD.get().is_some()
}

/// Cuts a long CPU job into slices of about [`Slicer::SLICE_MS`]: call [`Slicer::tick`] between small steps; once the
/// slice is spent it gives the thread back with [`YIELD`] and starts a new one. Without a [`YIELD`] it does nothing.
pub struct Slicer {
    started: bevy::platform::time::Instant,
    on: bool,
}

impl Slicer {
    /// Work done between two yields (ms).
    pub const SLICE_MS: u128 = 8;

    pub fn new() -> Slicer {
        Slicer { started: bevy::platform::time::Instant::now(), on: slicing() }
    }

    /// Whether this slicer cuts at all.
    pub fn on(&self) -> bool {
        self.on
    }

    pub async fn tick(&mut self) {
        if !self.on || self.started.elapsed().as_millis() < Self::SLICE_MS {
            return;
        }
        if let Some(f) = YIELD.get() {
            f().await;
        }
        self.started = bevy::platform::time::Instant::now();
    }
}

impl Default for Slicer {
    fn default() -> Self {
        Self::new()
    }
}

/// Reads one file of the mounted pack by its pack-relative path (`game/chara/...`, `players/h2/Sage.glb`): the fight
/// layer first, then its base (03 §4). Native: the folders; web: `fetch` (the app implements both).
/// The reader itself is `Send + Sync` on every target (it sits in a Bevy resource); its futures are `Send` only off
/// the web (`BoxedFuture`).
pub trait FileReader: Send + Sync + 'static {
    fn read(&self, path: &str) -> BoxedFuture<'static, Result<Vec<u8>, String>>;

    /// The textures this reader's earlier models decoded and uploaded (the creator's preview builds the same character again and again
    /// with one thing changed). `None` = every model decodes and uploads its own textures, as always.
    fn memo(&self) -> Option<&TexMemo> {
        None
    }
}

/// A texture of the memo: the game path and whether it is read with point sampling (the index textures).
pub type TexKey = (String, bool);

#[derive(Default)]
struct MemoInner {
    decoded: std::collections::HashMap<TexKey, super::cpu::CpuTexture>,
    arrays: std::collections::HashMap<String, super::cpu::CpuTexArray>,
    images: std::collections::HashMap<TexKey, (bevy::asset::Handle<bevy::image::Image>, usize)>,
    decoded_bytes: usize,
    image_bytes: usize,
    hits: usize,
    misses: usize,
}

impl MemoInner {
    /// Arrays and ordinary textures share one CPU budget.
    fn reserve_decoded(&mut self, bytes: usize) {
        if self.decoded_bytes + bytes > TexMemo::LIMIT {
            self.decoded.clear();
            self.arrays.clear();
            self.decoded_bytes = 0;
        }
        self.decoded_bytes += bytes;
    }
}

/// What the models of one reader keep from one build to the next: the decoded textures (no decoding again), and the images that were made
/// of them (no upload again: the new model's materials point at the images already on the graphics card). Shared by clones.
/// Each of the two parts is emptied when it holds more than [`TexMemo::LIMIT`] bytes (a model on the screen keeps its own images alive).
#[derive(Clone, Default)]
pub struct TexMemo(std::sync::Arc<std::sync::Mutex<MemoInner>>);

impl TexMemo {
    pub const LIMIT: usize = 320 << 20;

    fn inner(&self) -> std::sync::MutexGuard<'_, MemoInner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// (textures served from the memo, textures decoded) since it was made.
    pub fn counts(&self) -> (usize, usize) {
        let g = self.inner();
        (g.hits, g.misses)
    }

    /// A texture decoded earlier (the chain is shared, not copied).
    pub fn decoded(&self, path: &str, nearest: bool) -> Option<super::cpu::CpuTexture> {
        let mut g = self.inner();
        let r = g.decoded.get(&(path.to_string(), nearest)).cloned();
        if r.is_some() {
            g.hits += 1;
        } else {
            g.misses += 1;
        }
        r
    }

    pub fn keep(&self, t: &super::cpu::CpuTexture) {
        let n: usize = t.mips.iter().map(|m| m.len()).sum();
        if n > Self::LIMIT {
            return;
        }
        let key = (t.path.clone(), t.nearest);
        let mut g = self.inner();
        if let Some(old) = g.decoded.remove(&key) {
            g.decoded_bytes -= old.mips.iter().map(|m| m.len()).sum::<usize>();
        }
        g.reserve_decoded(n);
        g.decoded.insert(key, t.clone());
    }

    /// An array texture (the detail tiles, the sphere maps) decoded earlier.
    pub fn array(&self, path: &str) -> Option<super::cpu::CpuTexArray> {
        self.inner().arrays.get(path).cloned()
    }

    pub fn keep_array(&self, path: &str, a: &super::cpu::CpuTexArray) {
        let n: usize = a.mips.iter().map(|m| m.len()).sum();
        if n > Self::LIMIT {
            return;
        }
        let mut g = self.inner();
        if let Some(old) = g.arrays.remove(path) {
            g.decoded_bytes -= old.mips.iter().map(|m| m.len()).sum::<usize>();
        }
        g.reserve_decoded(n);
        g.arrays.insert(path.to_string(), a.clone());
    }

    /// The image already made of a texture, when it is still on the graphics card.
    pub fn image(&self, key: &TexKey) -> Option<bevy::asset::Handle<bevy::image::Image>> {
        self.inner().images.get(key).map(|(h, _)| h.clone())
    }

    /// Remembers the image of a texture (`bytes` = what it weighs on the card).
    pub fn keep_image(&self, key: TexKey, handle: bevy::asset::Handle<bevy::image::Image>, bytes: usize) {
        if bytes > Self::LIMIT {
            return;
        }
        let mut g = self.inner();
        if let Some((_, old)) = g.images.remove(&key) {
            g.image_bytes -= old;
        }
        if g.image_bytes + bytes > Self::LIMIT {
            g.images.clear();
            g.image_bytes = 0;
        }
        g.image_bytes += bytes;
        g.images.insert(key, (handle, bytes));
    }

    /// Lets go of everything (the screen that used it is left).
    pub fn clear(&self) {
        *self.inner() = MemoInner::default();
    }
}

#[test]
fn scene_memory_counts_replaced_textures_once_and_limits_arrays() {
    use super::cpu::{CpuTexArray, CpuTexture};
    let m = TexMemo::default();
    let t = CpuTexture::with_box_mips("body".into(), 1, 1, vec![0; 4], false);
    let a = CpuTexArray { width: 1, height: 1, layers: 2, mips: vec![vec![0; 8]].into(), clamp: false };
    for _ in 0..16 {
        m.keep(&t);
        m.keep_array("detail", &a);
        m.keep_image(("body".into(), false), Default::default(), 4);
    }
    {
        let mut g = m.inner();
        assert_eq!((g.decoded_bytes, g.image_bytes), (12, 4));
        g.decoded_bytes = TexMemo::LIMIT - 1;
    }
    m.keep_array("sphere", &a);
    assert_eq!(m.inner().decoded_bytes, 8);
    assert!(m.decoded("body", false).is_none());
    assert!(m.array("detail").is_none());
    assert!(m.array("sphere").is_some());
    m.keep_image(("huge".into(), false), Default::default(), TexMemo::LIMIT + 1);
    assert_eq!(m.inner().image_bytes, 4);
}

/// Files of one model read at once by [`read_many`]: on the web each read is an HTTP request that waits its turn behind
/// everything else the page asks for, so reading them one after the other costs one wait per file (docs/tech/perf.md).
pub const READ_AHEAD: usize = 16;

/// Files read at once by [`read_many`] (0 = [`READ_AHEAD`]); the app sets 1 with `--read-seq` to measure the one-by-one reading.
pub static READ_AHEAD_NOW: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Reads `paths` (pack-relative) with up to [`READ_AHEAD`] requests in flight; the results come back in the order of
/// `paths`, so the caller parses them exactly as if it had read them one by one.
pub async fn read_many(reader: &dyn FileReader, paths: &[String]) -> Vec<Result<Vec<u8>, String>> {
    let mut out = Vec::with_capacity(paths.len());
    let ahead = match READ_AHEAD_NOW.load(std::sync::atomic::Ordering::Relaxed) {
        0 => READ_AHEAD,
        n => n,
    };
    for chunk in paths.chunks(ahead) {
        let mut futs: Vec<Option<BoxedFuture<'static, Result<Vec<u8>, String>>>> = chunk.iter().map(|p| Some(reader.read(p))).collect();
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

/// What the pack index (`game/index.toml` `[npc."<oid>"]`) says about a monster / demihuman model.
#[derive(Clone, Debug, Default)]
pub struct MonsterSpec {
    /// label for logs (`m0354 b0001 v1`)
    pub name: String,
    /// game paths of the `.mdl` files (LOD 0 of each is drawn)
    pub mdl: Vec<String>,
    /// game paths of the `.mtrl` files of the variant (matched to the model's material names by file name)
    pub materials: Vec<String>,
    /// `imc_attribute_mask` of the index (attributes `atr_a`..`atr_j` shown), `None` = every submesh
    pub attribute_mask: Option<u16>,
    /// dressed humans: the IMC attribute mask of each `.mdl` of `mdl` (same order); when present it replaces
    /// `attribute_mask` for that file (each part of a human has its own `.imc` entry)
    pub part_attribute_masks: Vec<Option<u16>>,
    /// dressed humans: the body the parts are worn by and the one each file was made for
    pub deform: Option<DeformSpec>,
    /// attribute names hidden on top of the mask (`hide_attributes` of the index, optional)
    pub hide_attributes: Vec<String>,
    /// dressed humans: the slot of each `.mdl` of `mdl` (`body`, `face`, `hair`, `hands`...), same order
    pub part_slots: Vec<String>,
    /// dressed humans: the two dye numbers (`Stain`, `Stain2`; 0 = none) of each `.mdl` of `mdl`, same order; empty = no part is dyed
    pub part_dyes: Vec<[u8; 2]>,
    /// dressed humans: game paths of the dye templates, older file then newer (`chara/base_material/stainingtemplate*.stm`)
    pub dye_templates: Vec<String>,
    /// dressed humans: the worn sets, to hide the seams overlapping pieces cover (`xivsim_xivformats::eqp`)
    pub worn: Option<WornSpec>,
    /// dressed humans: the customise indices that `human.cmp` turns into skin / hair / eye / lip colours
    pub colors: Option<ColorSpec>,
    /// dressed humans: the weapons held (parts of `mdl`) and the tables that place them on the body
    pub held: Option<HeldSpec>,
    /// BNpcBase.Scale
    pub scale: f32,
    /// skeleton and paps (`skeleton`, `pap_resident`, `pap_action` of the index); `None` = static model
    pub anim: Option<AnimSpec>,
    /// the game does not draw this body mesh (pack `models.toml` `draw = false`: its look is a model effect): the
    /// model still loads for its joints (bone-bound effects), its parts spawn hidden
    pub hide_body: bool,
    /// `m_EmissiveColor` (cb5, host constant of the lit pass: E = T2 x m_EmissiveColor, ref/model_port/03 section 1, no
    /// file gives it): pack `models.toml` `emissive = <f>`, `None` = 1. Cruise Chaser's table carries red emissive on
    /// ~half of its texels that the game does not show at rest (value 0 there, docs/tech/model-emissive.md).
    pub emissive_color: Option<f32>,
    /// dressed humans: bones tweaked after the pose (`Bust` on the chest bones, a lifted visor on the helmet bones)
    pub joint_tweaks: Vec<super::cpu::JointTweak>,
    /// dressed humans: the face's shape keys the appearance turns on (`shp_brw_c`, `shp_eye_a`...: `xivsim_xivformats::face_shapes`),
    /// applied to the parts of the `face` slot; empty = none (the face as modelled)
    pub face_shapes: Vec<String>,
}

/// The equipment sets a dressed human wears (0 = nothing), with the file that says what each set covers.
#[derive(Clone, Debug, Default)]
pub struct WornSpec {
    /// game path of `equipmentparameter.eqp`
    pub eqp: String,
    /// `BNpcCustomize.Race` (2 Elezen, 4 Miqo'te, 7 Hrothgar, 8 Viera ...)
    pub race: u8,
    pub body: u32,
    pub legs: u32,
    pub hands: u32,
    pub feet: u32,
    pub head: u32,
}

/// The weapons a dressed human holds: parts of `MonsterSpec::mdl` drawn rigidly on the bone and with the offset the race's
/// `.atch` gives the weapon's type (`attach.wtd`), see `xivsim_xivformats::weapon`.
#[derive(Clone, Debug, Default)]
pub struct HeldSpec {
    /// game path of `chara/xls/weapontype/attach.wtd`
    pub attach_types: String,
    /// game path of the race's `chara/xls/attachoffset/c<race>.atch`; empty = the race has none (default hand bone)
    pub atch: String,
    /// attach state: 0 = drawn, 1 = sheathed (the `.atch` states)
    pub state: usize,
    /// (index in `MonsterSpec::mdl`, weapon model set, held in the off hand)
    pub parts: Vec<(usize, u32, bool)>,
    /// Active weapon IMC material tracks: game path of material.pap and the
    /// materials it controls. Paired weapons may share the same .mtrl files.
    pub material_paps: Vec<(String, Vec<String>)>,
    /// weapons dressed by their own skeleton and posed by their rest clip (`cbbw_id0` frame 0) instead of drawn in the model's
    /// reference pose (floating weapons: wings, nouliths, blades); empty = rigid, as before
    pub rigs: Vec<super::anim::WeaponRigSpec>,
}

/// The `BNpcCustomize` colour columns of a dressed human (indices into the palettes of `human.cmp`).
#[derive(Clone, Debug, Default)]
pub struct ColorSpec {
    /// game path of `chara/xls/charamake/human.cmp`
    pub cmp: String,
    /// `Tribe` (base 1) and `Gender` (0 male, 1 female): the clan block of the skin and hair palettes
    pub tribe: u8,
    pub gender: u8,
    pub skin: u8,
    pub hair: u8,
    /// `HairHighlightColor` when `HairHighlight` is set (the second hair colour), `None` = the main hair colour
    pub highlight: Option<u8>,
    pub eyes: u8,
    /// `LipColor`; 0 is the sheet's "none" (no lip tint)
    pub lip: u8,
    pub feature: u8,
    /// colour of the right eye when the figure gives one (a character file: byte 9); `None` = both eyes take `eyes`
    pub eyes_right: Option<u8>,
    /// `FacePaint` (0 = none; the mirror bit 0x80 is `paint_reversed`) and `FacePaintColor`
    pub paint: u8,
    pub paint_color: u8,
    pub paint_reversed: bool,
    /// game path of the decal texture of the paint (`chara/common/texture/decal_face/_decal_<n>.tex`), empty = none
    pub paint_decal: String,
    /// `Race` (byte 0; 6 = Au Ra, the one race whose second skin colour differs)
    pub race: u8,
    /// `Face` (byte 5): with the race, the clan and the sex, it picks the eyelash default the game gives an old-layout appearance
    pub face: u8,
    /// `FacialFeature` (byte 12): bit 0 enters the eyebrow colour of a Miqo'te female of the odd clan (`chara_ext::brow_factor_entry`)
    pub facial_feature: u8,
    /// `Mouth` (byte 19) when the figure gives one: its bit 7 is the lipstick flag, which the lips of an old-layout appearance follow
    /// (`chara_face::legacy_lip`); `None` = the lip byte is taken as it is
    pub mouth: Option<u8>,
    /// the 56 customise bytes when the figure takes the 8.0 extended branch (8.0 game files and byte 26 set, see
    /// `xivsim_xivformats::chara_ext`); `None` = every colour and setting is the one of the game before 8.0, unchanged
    pub ext: Option<[u8; 56]>,
    /// byte 21 (`EarMuscleTailSize`) when the figure gives it: the muscle tone of races 1 and 5 (`HumanColors::muscle`)
    pub muscle_size: Option<u8>,
    /// colours given directly (docs/tech/chara-import.md section 21): each one set replaces the colour of its palette index; `None` = none
    pub direct: Option<xivsim_xivformats::chara::DirectColors>,
}

/// Body deformation of a dressed human (`human.pbd`, `xivsim_xivformats::pbd`).
#[derive(Clone, Debug, Default)]
pub struct DeformSpec {
    /// game path of `chara/xls/bonedeformer/human.pbd`
    pub pbd: String,
    /// the wearer's code as a number (`c0501` = 501)
    pub to: u16,
    /// the code each `.mdl` of `MonsterSpec::mdl` was made for (same order); `None` = not deformed
    pub from: Vec<Option<u16>>,
}

/// A Meddle export folder of a player (`party.toml` -> `players/<role>`).
#[derive(Clone, Debug, Default)]
pub struct PlayerSpec {
    /// pack-relative folder, e.g. `players/h2`
    pub folder: String,
    /// file-name stems to try, in order (`Sage`, then the folder name: the r1 export is `r1_blob.json`)
    pub names: Vec<String>,
    /// the race's skeleton parts and paps (`[race."cXXXX"]` of the base index); `None` = the captured static pose
    pub anim: Option<AnimSpec>,
}

pub async fn load_monster(reader: &dyn FileReader, spec: MonsterSpec) -> Result<CpuModel, String> {
    load_monster_with_progress(reader, spec, None).await
}

pub async fn load_player(reader: &dyn FileReader, spec: PlayerSpec) -> Result<CpuModel, String> {
    load_player_with_progress(reader, spec, None).await
}

pub async fn load_monster_with_progress(
    reader: &dyn FileReader,
    spec: MonsterSpec,
    progress: Option<&LoadProgress>,
) -> Result<CpuModel, String> {
    checked(super::monster::load(reader, spec, progress).await?)
}

pub async fn load_player_with_progress(
    reader: &dyn FileReader,
    spec: PlayerSpec,
    progress: Option<&LoadProgress>,
) -> Result<CpuModel, String> {
    checked(super::meddle::load(reader, spec, progress).await?)
}

pub(super) fn begin_batch(progress: Option<&LoadProgress>, step: LoadStep, units: usize) {
    if let Some(progress) = progress.filter(|_| units != 0) {
        progress.begin(step, units);
    }
}

/// Count an attempted unit after processing it, including a skip or a read/parse error.
pub(super) struct LoadUnit<'a>(pub Option<&'a LoadProgress>);

impl Drop for LoadUnit<'_> {
    fn drop(&mut self) {
        if let Some(progress) = self.0 {
            progress.advance();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_monster_files_finish_the_attempted_progress_units() {
        #[derive(Default)]
        struct MissingFiles(LoadProgress);

        impl FileReader for MissingFiles {
            fn read(&self, path: &str) -> BoxedFuture<'static, Result<Vec<u8>, String>> {
                let expected = match path {
                    "game/test.mtrl" => LoadStep::Materials,
                    "game/test.mdl" => LoadStep::Geometry,
                    _ => panic!("unexpected read of {path}"),
                };
                let state = self.0.snapshot();
                assert_eq!((state.step, state.done, state.total), (expected, 0, 1));
                let error = format!("missing {path}");
                Box::pin(async move { Err(error) })
            }
        }

        let files = MissingFiles::default();
        let spec = MonsterSpec {
            materials: vec!["test.mtrl".into()],
            mdl: vec!["test.mdl".into()],
            ..Default::default()
        };
        let result = bevy::tasks::block_on(load_monster_with_progress(&files, spec, Some(&files.0)));
        assert_eq!(result.err().as_deref(), Some("missing game/test.mdl"));
        let state = files.0.snapshot();
        assert_eq!((state.step, state.done, state.total), (LoadStep::Geometry, 1, 1));
    }
}

/// What the builders made of the files is checked before anything is made of it (`sanity`): a shared look's files are valid for their
/// format but their values are another player's. Repairs are notes of the model; a model with nothing drawable is an error (the role's
/// character stays).
fn checked(mut m: CpuModel) -> Result<CpuModel, String> {
    let notes = super::sanity::sanitize(&mut m).map_err(|e| format!("{}: {e}", m.name))?;
    m.notes.extend(notes);
    Ok(m)
}
