//! The two transfers of a shared look as jobs: the upload of the local player's files, the download of another player's. A job is a loop of
//! `step`s of the machines of `xivsim_skinshare` (`Uploader`, `Downloader`); natively it runs on a thread of its own (the HTTP exchange
//! blocks), in the page it is stepped by the frame (the exchange answers `Pending` and never blocks). Everything the interface and the
//! session layer need comes out through `Arc`s the job shares with the main thread: the progress, the counts, the outcome.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use bevy::log::warn;
use xivsim_render::model::load::FileReader;
use xivsim_skinshare::guard::Violation;
use xivsim_skinshare::http::{HttpSend, HttpSkin};
use xivsim_skinshare::resolve::{resolve_with, Layer, Probe};
use xivsim_skinshare::skinload::{check_load, skin_player_table, LoadLimits};
use xivsim_skinshare::{AppearanceKind, Downloader, FileSource, Hash, KindTag, Manifest, Progress, SkinError, TransferState, Uploader};

use super::analyze::{AnalysisBudget, FormatAnalyzer, ANALYSIS_BUDGET_MS};
use super::layers::{probe_pack, unix_now, Cache, CacheFiles, Layers, ManifestReader};
use super::net::{Counted, Counts};
use crate::game::actors::index::GameIndex;

/// What a job asks of its runner after a step.
pub enum Step {
    Again,
    Sleep(u64),
    Finished,
}

pub trait Job: Send {
    fn step(&mut self) -> Step;
}

/// Runs a job: natively on its own thread, in the page by `tick`.
pub struct Runner {
    /// (a `Mutex` only so the resource that holds the runner is `Sync`; the page has one thread)
    #[cfg(target_arch = "wasm32")]
    job: Option<Mutex<Box<dyn Job>>>,
    #[cfg(target_arch = "wasm32")]
    wake_ms: f64,
}

impl Runner {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn start(name: &str, mut job: Box<dyn Job>) -> Runner {
        let spawned = std::thread::Builder::new().name(name.to_string()).spawn(move || loop {
            match job.step() {
                Step::Again => {}
                Step::Sleep(ms) => std::thread::sleep(std::time::Duration::from_millis(ms)),
                Step::Finished => break,
            }
        });
        if let Err(e) = spawned {
            bevy::log::warn!("XIVSIM_SKIN thread {name}: {e}");
        }
        Runner {}
    }

    #[cfg(target_arch = "wasm32")]
    pub fn start(_name: &str, job: Box<dyn Job>) -> Runner {
        Runner { job: Some(Mutex::new(job)), wake_ms: 0.0 }
    }

    /// The page: one step per frame when its time has come.
    #[cfg(target_arch = "wasm32")]
    pub fn tick(&mut self, now_ms: f64) {
        if now_ms < self.wake_ms {
            return;
        }
        if let Some(j) = self.job.as_mut() {
            match j.get_mut().unwrap_or_else(|e| e.into_inner()).step() {
                Step::Again => {}
                Step::Sleep(ms) => self.wake_ms = now_ms + ms as f64,
                Step::Finished => self.job = None,
            }
        }
    }
}

// ---- upload ---------------------------------------------------------------------------------------------------------------------

pub enum UpOutcome {
    Done,
    /// the server has no sharing (or no live session): the default characters show everywhere, nothing is said
    Disabled,
    Failed(String),
}

pub struct UpShared {
    pub progress: Mutex<Progress>,
    pub counts: Arc<Counts>,
    pub outcome: Mutex<Option<UpOutcome>>,
    pub cancel: AtomicBool,
    /// files the server already had (hosted pack, or sent before by anybody) out of the distinct files, known after the first plan
    pub already: AtomicU32,
}

pub struct UpJob<H: HttpSend + Send> {
    up: Uploader,
    t: Counted<HttpSkin<H>>,
    src: Arc<dyn FileSource + Send + Sync>,
    shared: Arc<UpShared>,
    waits: u32,
    distinct: u32,
}

impl<H: HttpSend + Send + 'static> UpJob<H> {
    /// `None` = the manifest may not be shared (a converted skin whose author did not allow it): nothing is started.
    pub fn new(manifest: Manifest, src: Arc<dyn FileSource + Send + Sync>, http: HttpSkin<H>, kind: KindTag, sourced: &[Hash]) -> Result<(UpJob<H>, Arc<UpShared>), &'static str> {
        let distinct = manifest.blobs().len() as u32;
        let up = Uploader::checked(manifest, src.as_ref())?.with_kind(kind).with_sourced(sourced.iter().copied().collect());
        let counts = Arc::new(Counts::default());
        let shared = Arc::new(UpShared { progress: Mutex::new(up.progress().clone()), counts: counts.clone(), outcome: Mutex::new(None), cancel: AtomicBool::new(false), already: AtomicU32::new(0) });
        Ok((UpJob { up, t: Counted { inner: http, counts }, src, shared: shared.clone(), waits: 0, distinct }, shared))
    }
}

impl<H: HttpSend + Send + 'static> Job for UpJob<H> {
    fn step(&mut self) -> Step {
        if self.shared.cancel.load(Ordering::Relaxed) {
            return Step::Finished;
        }
        let p = self.up.step(&mut self.t, self.src.as_ref()).clone();
        *self.shared.progress.lock().unwrap_or_else(|e| e.into_inner()) = p.clone();
        let done = |o: UpOutcome| {
            *self.shared.outcome.lock().unwrap_or_else(|e| e.into_inner()) = Some(o);
            Step::Finished
        };
        match p.state {
            TransferState::Done => {
                let sent = self.shared.counts.puts.load(Ordering::Relaxed);
                self.shared.already.store(self.distinct.saturating_sub(sent), Ordering::Relaxed);
                done(UpOutcome::Done)
            }
            TransferState::Failed => match p.error {
                Some(SkinError::Disabled) => done(UpOutcome::Disabled),
                e => done(UpOutcome::Failed(e.map_or("failed".to_string(), |e| e.to_string()))),
            },
            TransferState::Waiting | TransferState::Paused => {
                self.waits += 1;
                if self.waits > 300 {
                    return done(UpOutcome::Failed("the server did not answer in time".into()));
                }
                Step::Sleep(900)
            }
            _ => {
                self.waits = 0;
                Step::Again
            }
        }
    }
}

// ---- download -------------------------------------------------------------------------------------------------------------------

/// A shared look, complete and checked: its index (under the key it was given) and the reader of its files.
pub struct Built {
    pub index: GameIndex,
    pub reader: Arc<dyn FileReader>,
}

/// A received converted skin, complete, checked, and within the caps of the load: its files and the player table of its snippet.
pub struct SkinBuilt {
    pub files: Arc<dyn FileSource + Send + Sync>,
    pub table: toml::Table,
    pub load: xivsim_skinshare::skinload::LoadReport,
}

pub enum DlOutcome {
    /// every file is here and conforms: the look can be drawn
    Ready(Option<Built>),
    /// the same for a converted skin
    Skin(SkinBuilt),
    /// a file did not conform: the look is refused and the sender is flagged
    Rejected(Violation),
    Disabled,
    Failed(String),
}

pub struct DlShared {
    pub progress: Mutex<Progress>,
    pub counts: Arc<Counts>,
    pub outcome: Mutex<Option<DlOutcome>>,
    pub cancel: AtomicBool,
    /// distinct files found at home (layers or cache): no request
    pub at_home: AtomicU32,
    pub distinct: AtomicU32,
    /// files the server says it does not have (the owner is asked to send them again)
    pub unavailable: Mutex<Vec<Hash>>,
    /// the files the owner said it does not send (hosted pack files), from its `Uploaded`: what this download may settle for
    pub sourced: Mutex<Vec<Hash>>,
    /// files settled for: the server has no pack that holds them, the look is drawn without them (fallback)
    pub absent: AtomicU32,
    /// the pack mounted in the page is being looked through (files asked about so far / in all); 0 in all = not probing
    pub probe_done: AtomicU32,
    pub probe_total: AtomicU32,
    /// milliseconds the readers spent on the files of this look (set when it is complete)
    pub analysis_ms: AtomicU32,
}

/// The look through the mounted pack (the page only; natively the layers are read at once).
struct Probing {
    probe: Arc<Mutex<Probe>>,
    stop: Arc<AtomicBool>,
    steps: u32,
}

/// Steps (one every [`PROBE_SLEEP_MS`]) after which the look through the pack is cut short: what it found is used, the rest is asked of the share.
const PROBE_MAX_STEPS: u32 = 600;
const PROBE_SLEEP_MS: u64 = 50;

pub struct DlJob<H: HttpSend + Send> {
    kind: AppearanceKind,
    dl: Downloader,
    t: Counted<HttpSkin<H>>,
    cache: Cache,
    manifest: Manifest,
    layers: Arc<Layers>,
    oid: u32,
    at_home: std::collections::BTreeMap<Hash, usize>,
    shared: Arc<DlShared>,
    waits: u32,
    /// the pack mounted in the page and the look through it, until it is over
    pack: Option<Arc<dyn FileReader>>,
    probing: Option<Probing>,
    /// the time the readers may spend on this appearance's files in all (`ANALYSIS_BUDGET_MS`)
    budget: Arc<AnalysisBudget>,
}

impl<H: HttpSend + Send + 'static> DlJob<H> {
    /// `pack` = the pack mounted in the page (`Some` only there): it is looked through, asynchronously, before anything is asked of the
    /// share, in the rank natively held by `packs/*/game` (docs/tech/skin-share.md section 16.2).
    pub fn new(manifest: Manifest, layers: Arc<Layers>, cache: Cache, oid: u32, http: HttpSkin<H>, kind: AppearanceKind, pack: Option<Arc<dyn FileReader>>) -> (DlJob<H>, Arc<DlShared>) {
        let res = layers.resolve(&manifest, &cache.lock().unwrap_or_else(|e| e.into_inner()));
        let counts = Arc::new(Counts::default());
        let home = res.at_home();
        let budget = Arc::new(AnalysisBudget::new(ANALYSIS_BUDGET_MS));
        let dl = Downloader::new(manifest.clone()).with_kind(kind.tag()).with_local(home.clone()).with_analyzer(Box::new(FormatAnalyzer::with_budget(budget.clone())));
        let shared = Arc::new(DlShared {
            progress: Mutex::new(dl.progress().clone()),
            counts: counts.clone(),
            outcome: Mutex::new(None),
            cancel: AtomicBool::new(false),
            at_home: AtomicU32::new(home.len() as u32),
            distinct: AtomicU32::new(manifest.blobs().len() as u32),
            unavailable: Mutex::new(Vec::new()),
            sourced: Mutex::new(Vec::new()),
            absent: AtomicU32::new(0),
            probe_done: AtomicU32::new(0),
            probe_total: AtomicU32::new(0),
            analysis_ms: AtomicU32::new(0),
        });
        // a converted skin has no pack layer (it is not made of game files)
        let pack = pack.filter(|_| !manifest.is_skin() && !manifest.files.is_empty());
        let probing = pack.clone().map(|pack| {
            let probe = Arc::new(Mutex::new(Probe::new(&manifest, layers.list.len())));
            let stop = Arc::new(AtomicBool::new(false));
            shared.probe_total.store(probe.lock().unwrap_or_else(|e| e.into_inner()).progress().1 as u32, Ordering::Relaxed);
            bevy::tasks::AsyncComputeTaskPool::get_or_init(bevy::tasks::TaskPool::default).spawn(probe_pack(pack.clone(), probe.clone(), stop.clone())).detach();
            Probing { probe, stop, steps: 0 }
        });
        (DlJob { kind, dl, t: Counted { inner: http, counts }, cache, manifest, layers, oid, at_home: res.local, shared: shared.clone(), waits: 0, pack, probing, budget }, shared)
    }

    /// One look at the probe of the mounted pack. `true` = still going; once it is over the resolution is redone with what it found and the
    /// transfer machine is rebuilt with those files at home (nothing has been asked of the share before this).
    fn probing_step(&mut self) -> bool {
        let Some(pr) = self.probing.as_mut() else { return false };
        pr.steps += 1;
        let (asked, done) = {
            let p = pr.probe.lock().unwrap_or_else(|e| e.into_inner());
            (p.progress().0, p.is_done())
        };
        self.shared.probe_done.store(asked as u32, Ordering::Relaxed);
        if !done && pr.steps < PROBE_MAX_STEPS {
            return true;
        }
        pr.stop.store(true, Ordering::Relaxed);
        let probe = pr.probe.lock().unwrap_or_else(|e| e.into_inner()).clone();
        self.probing = None;
        self.shared.probe_total.store(0, Ordering::Relaxed);
        let res = {
            let cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            let layers: Vec<Layer> = self.layers.list.iter().map(|(label, src)| Layer { label, src: src.as_ref() }).collect();
            resolve_with(&self.manifest, &layers, &cache, &probe)
        };
        let home = res.at_home();
        self.dl = Downloader::new(self.manifest.clone()).with_kind(self.kind.tag()).with_local(home.clone()).with_analyzer(Box::new(FormatAnalyzer::with_budget(self.budget.clone())));
        self.shared.at_home.store(home.len() as u32, Ordering::Relaxed);
        *self.shared.progress.lock().unwrap_or_else(|e| e.into_inner()) = self.dl.progress().clone();
        self.at_home = res.local;
        false
    }

    fn finish(&mut self) -> Step {
        let out = if self.manifest.is_skin() {
            // the files are all here and each conforms; the skin as a whole must also be drawable (caps of the load, height, snippet)
            let files = Arc::new(CacheFiles::new(&self.manifest, self.cache.clone()));
            let read = |p: &str| files.read(p);
            match check_load(&self.manifest, &read, &LoadLimits::default()) {
                Err(v) => DlOutcome::Rejected(v),
                Ok(load) => match skin_player_table(&self.manifest, &read) {
                    Ok(table) => DlOutcome::Skin(SkinBuilt { files, table, load }),
                    Err(e) => DlOutcome::Failed(e),
                },
            }
        } else {
            // files settled for (the server hosts no pack that holds them): this figure reads its own copy of the path, if it has one
            let absent = self.dl.absent().clone();
            let reader: Arc<dyn FileReader> = Arc::new(ManifestReader::new(&self.manifest, self.layers.clone(), self.at_home.clone(), self.cache.clone()).with_absent(absent.clone()).with_pack(self.pack.clone()));
            // an 8.0 appearance without its 8.0 source files: first 26 bytes only, the extension dropped (xivformats::chara_legacy::first_26_only)
            let fallback = self.kind == AppearanceKind::Game80 && !absent.is_empty();
            match super::figure_index_with(&self.manifest.description, self.oid, fallback) {
                Ok(index) => DlOutcome::Ready(Some(Built { index, reader })),
                Err(e) => DlOutcome::Failed(e),
            }
        };
        *self.shared.outcome.lock().unwrap_or_else(|e| e.into_inner()) = Some(out);
        Step::Finished
    }

    fn end(&mut self, o: DlOutcome) -> Step {
        *self.shared.outcome.lock().unwrap_or_else(|e| e.into_inner()) = Some(o);
        Step::Finished
    }
}

impl<H: HttpSend + Send + 'static> Job for DlJob<H> {
    /// One step. The files it handles come from another player: a panic in a reader (native build; the web build aborts, see
    /// docs/tech/skin-share.md, audit) ends THIS download as a failure, the role's character stays, and the client goes on.
    fn step(&mut self) -> Step {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.advance())) {
            Ok(s) => s,
            Err(_) => {
                warn!("XIVSIM_SKIN a reader gave up on a file of this look (panic caught): the role's character stays");
                self.end(DlOutcome::Failed("a reader gave up on a file of this look".into()))
            }
        }
    }
}

impl<H: HttpSend + Send + 'static> DlJob<H> {
    fn advance(&mut self) -> Step {
        if self.shared.cancel.load(Ordering::Relaxed) {
            if let Some(pr) = &self.probing {
                pr.stop.store(true, Ordering::Relaxed);
            }
            return Step::Finished;
        }
        // the pack mounted in the page is looked through first (rank 1), before anything is asked of the share
        if self.probing_step() {
            return Step::Sleep(PROBE_SLEEP_MS);
        }
        let p = {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            self.dl.step(&mut self.t, &mut cache, unix_now()).clone()
        };
        let mut p = p;
        // files the owner does not send (hosted pack files) and the server does not have: settle for them, draw without
        if p.state == TransferState::Waiting && !p.unavailable.is_empty() {
            let sourced = self.shared.sourced.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if p.unavailable.iter().all(|h| sourced.contains(h)) {
                self.dl.settle(&p.unavailable.clone());
                self.shared.absent.store(self.dl.absent().len() as u32, Ordering::Relaxed);
                p.unavailable.clear();
                return Step::Again;
            }
        }
        *self.shared.unavailable.lock().unwrap_or_else(|e| e.into_inner()) = p.unavailable.clone();
        *self.shared.progress.lock().unwrap_or_else(|e| e.into_inner()) = p.clone();
        match p.state {
            TransferState::Done => {
                self.shared.analysis_ms.store(self.budget.spent_ms() as u32, Ordering::Relaxed);
                self.finish()
            }
            TransferState::Failed => match (self.dl.violation().cloned(), p.error) {
                // the ceiling of analysis time of this appearance: the role's character stays, nobody is flagged (a slow machine, or files
                // that each pass their bounds and add up: the sender is not the one to be blamed on this evidence)
                (Some(_), _) if self.budget.is_over() => {
                    self.end(DlOutcome::Failed(format!("analysing the files of this look took more than {:.0} s in all ({:.0} ms spent): the generic character is kept", ANALYSIS_BUDGET_MS / 1000.0, self.budget.spent_ms())))
                }
                (Some(v), _) => self.end(DlOutcome::Rejected(v)),
                (None, Some(SkinError::Disabled)) => self.end(DlOutcome::Disabled),
                (None, e) => self.end(DlOutcome::Failed(e.map_or("failed".to_string(), |e| e.to_string()))),
            },
            TransferState::Waiting | TransferState::Paused => {
                self.waits += 1;
                if self.waits > 600 {
                    return self.end(DlOutcome::Failed("the files did not arrive in time".into()));
                }
                Step::Sleep(if p.state == TransferState::Waiting { 700 } else { 1000 })
            }
            _ => {
                self.waits = 0;
                Step::Again
            }
        }
    }
}
