//! Asynchronous model loading: the files come through a [`FileReader`] (native: the pack folders; web: HTTP), are
//! parsed by `xivsim-xivformats` and turned into a [`CpuModel`]. Nothing is written to disk, nothing is cached: the
//! game files are read raw every run (docs/tech/render-models.md section 1).

use bevy::tasks::BoxedFuture;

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

/// Reads one file of the mounted pack by its pack-relative path (`game/chara/...`, `players/h2/Sage.glb`): the fight
/// layer first, then its base (03 §4). Native: the folders; web: `fetch` (the app implements both).
/// The reader itself is `Send + Sync` on every target (it sits in a Bevy resource); its futures are `Send` only off
/// the web (`BoxedFuture`).
pub trait FileReader: Send + Sync + 'static {
    fn read(&self, path: &str) -> BoxedFuture<'static, Result<Vec<u8>, String>>;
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
    /// attribute names hidden on top of the mask (`hide_attributes` of the index, optional)
    pub hide_attributes: Vec<String>,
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
    super::monster::load(reader, spec).await
}

pub async fn load_player(reader: &dyn FileReader, spec: PlayerSpec) -> Result<CpuModel, String> {
    super::meddle::load(reader, spec).await
}
