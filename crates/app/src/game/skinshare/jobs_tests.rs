//! The look through the pack mounted in the page (the browser's rank 1), driven here without a browser: a reader that answers like the
//! page's pack reader, a link that counts every request (docs/tech/skin-share.md section 16.2).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use bevy::tasks::BoxedFuture;
use xivsim_render::model::load::FileReader;
use xivsim_skinshare::http::{HttpReply, HttpRequest, HttpSend, HttpSkin};
use xivsim_skinshare::{AppearanceKind, Hash, LruCache, Manifest, ManifestFile, SkinError, MANIFEST_VERSION};

use super::jobs::{DlJob, Job, Step};
use super::layers::{Cache, Layers, ManifestReader};

/// A pack that reads `game/<path>` out of a map, like `PackReader` on the page (a path it lacks is an error).
struct FakePack(BTreeMap<String, Vec<u8>>);

impl FileReader for FakePack {
    fn read(&self, path: &str) -> BoxedFuture<'static, Result<Vec<u8>, String>> {
        let r = path.strip_prefix("game/").and_then(|p| self.0.get(p)).cloned().ok_or_else(|| format!("{path}: HTTP 404 in 1 pack layer(s)"));
        Box::pin(async move { r })
    }
}

/// A link that is down and counts what the transfer machine tried to send over it.
struct CountingLink(Arc<AtomicU32>);

impl HttpSend for CountingLink {
    fn send(&mut self, _: &HttpRequest) -> Result<HttpReply, SkinError> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Err(SkinError::Offline)
    }
}

fn manifest(files: &[(&str, &[u8])]) -> Manifest {
    Manifest {
        version: MANIFEST_VERSION,
        description: String::new(),
        files: files.iter().map(|(p, b)| ManifestFile { path: p.to_string(), size: b.len() as u32, sha256: Hash::of(b) }).collect(),
    }
}

/// A cache of the kind the build has (a folder natively, memory in the page) and its folder, to remove when the test is over.
fn cache(tag: &str) -> (Cache, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("xivsim-skin-jobs-{tag}-{}", std::process::id()));
    let store = super::layers::Store::open(&dir).unwrap();
    (Arc::new(Mutex::new(LruCache::open(store, 1 << 20))), dir)
}

/// Steps the job to the end of its look through the pack (the asynchronous read is a task: give it its turns).
fn steps_until_searched(job: &mut DlJob<CountingLink>, shared: &super::jobs::DlShared) {
    for _ in 0..2000 {
        if shared.probe_total.load(Ordering::Relaxed) == 0 {
            return;
        }
        assert_eq!(shared.counts.plans.load(Ordering::Relaxed), 0, "nothing is asked of the share while the pack is looked through");
        if let Step::Finished = job.step() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("the look through the pack does not end");
}

#[test]
fn the_pack_is_looked_through_first_and_what_it_holds_is_neither_asked_nor_downloaded() {
    bevy::tasks::AsyncComputeTaskPool::get_or_init(bevy::tasks::TaskPool::default);
    let (a, b, c) = (&b"model bytes"[..], &b"texture d"[..], &b"texture n"[..]);
    let m = manifest(&[("chara/a/x.mdl", a), ("chara/a/d.tex", b), ("chara/a/n.tex", c)]);
    // the pack holds the model; the texture is there with other content (not a match); the last is nowhere
    let mut files = BTreeMap::new();
    files.insert("chara/a/x.mdl".to_string(), a.to_vec());
    files.insert("chara/a/d.tex".to_string(), b"other content".to_vec());
    let pack: Arc<dyn FileReader> = Arc::new(FakePack(files));
    let requests = Arc::new(AtomicU32::new(0));
    let (cache, dir) = cache("one");
    let (mut job, shared) = DlJob::new(m.clone(), Arc::new(Layers::default()), cache.clone(), 7, HttpSkin::new(CountingLink(requests.clone()), "code", "player"), AppearanceKind::Game26, Some(pack.clone()));
    assert_eq!((shared.probe_total.load(Ordering::Relaxed), shared.at_home.load(Ordering::Relaxed)), (3, 0), "looking through the pack, nothing known yet");
    assert_eq!(requests.load(Ordering::Relaxed), 0);
    steps_until_searched(&mut job, &shared);
    assert_eq!(shared.at_home.load(Ordering::Relaxed), 1, "only the file whose path AND hash agree counts");
    // the transfer machine now asks for the two others and for no more
    let p = shared.progress.lock().unwrap().clone();
    assert_eq!((p.files_done, p.files_total, p.bytes_total), (1, 3, 18), "the model in the pack counts as done and is not part of the bytes to fetch: {p:?}");
    let _ = job.step();
    assert!(requests.load(Ordering::Relaxed) >= 1, "the plan goes out for the files not at home");

    // the reader the figure gets serves the pack's file from the pack, the others from the cache
    let res = {
        let probe = {
            let mut p = xivsim_skinshare::resolve::Probe::new(&m, 0);
            while let Some(w) = p.wanted().cloned() {
                let got = bevy::tasks::block_on(pack.read(&format!("game/{}", w.path))).ok();
                p.offer(got.as_deref());
            }
            p
        };
        xivsim_skinshare::resolve::resolve_with(&m, &[], &xivsim_skinshare::LruCache::open(xivsim_skinshare::MemStore::default(), 1 << 20), &probe)
    };
    let reader = ManifestReader::new(&m, Arc::new(Layers::default()), res.local.clone(), cache.clone()).with_pack(Some(pack));
    assert_eq!(bevy::tasks::block_on(reader.read("game/chara/a/x.mdl")).unwrap(), a);
    assert!(bevy::tasks::block_on(reader.read("game/chara/a/d.tex")).is_err(), "not at home and not in the cache");
    cache.lock().unwrap().put(&Hash::of(b), b, 1).unwrap();
    assert_eq!(bevy::tasks::block_on(reader.read("game/chara/a/d.tex")).unwrap(), b);
    assert!(bevy::tasks::block_on(reader.read("game/chara/other.mdl")).is_err(), "outside the manifest");
    drop(job);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_pack_that_holds_everything_makes_the_download_ask_for_nothing() {
    bevy::tasks::AsyncComputeTaskPool::get_or_init(bevy::tasks::TaskPool::default);
    let a = b"model bytes";
    let m = manifest(&[("chara/a/x.mdl", a)]);
    let mut files = BTreeMap::new();
    files.insert("chara/a/x.mdl".to_string(), a.to_vec());
    let requests = Arc::new(AtomicU32::new(0));
    let (cache, dir) = cache("all");
    let (mut job, shared) = DlJob::new(m, Arc::new(Layers::default()), cache, 8, HttpSkin::new(CountingLink(requests.clone()), "code", "player"), AppearanceKind::Game26, Some(Arc::new(FakePack(files))));
    steps_until_searched(&mut job, &shared);
    for _ in 0..5 {
        let _ = job.step();
    }
    assert_eq!(requests.load(Ordering::Relaxed), 0, "every file is in the pack: no request at all");
    drop(job);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_pack_that_cannot_answer_costs_nothing_but_time_and_the_share_is_asked() {
    bevy::tasks::AsyncComputeTaskPool::get_or_init(bevy::tasks::TaskPool::default);
    let m = manifest(&[("chara/a/x.mdl", b"model bytes")]);
    let requests = Arc::new(AtomicU32::new(0));
    let (cache, dir) = cache("none");
    let (mut job, shared) = DlJob::new(m, Arc::new(Layers::default()), cache, 9, HttpSkin::new(CountingLink(requests.clone()), "code", "player"), AppearanceKind::Game26, Some(Arc::new(FakePack(BTreeMap::new()))));
    steps_until_searched(&mut job, &shared);
    assert_eq!(shared.at_home.load(Ordering::Relaxed), 0);
    let _ = job.step();
    assert!(requests.load(Ordering::Relaxed) >= 1, "nothing in the pack: the share is asked");
    drop(job);
    let _ = std::fs::remove_dir_all(dir);
}
