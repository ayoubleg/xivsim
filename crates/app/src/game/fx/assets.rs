//! Raw game files for the effect layer, read at run time from the pack's `game/` folders (fight layer first, then the
//! base): `.avfx` with their textures, and plain bytes (`.tmb`, `.eid`, `.sklb`). No conversion, no cache on disk.
//!
//! Native: one loader thread reads and parses (std::fs is only used here, behind `cfg(not(wasm32))`). Web: one
//! `spawn_local` fetch per request over HTTP (`load::WebFetch`, the same transport as the pack's logic files), tried
//! layer by layer. Results land in an inbox the frame drains; nothing blocks a frame.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use xivsim_xivformats::avfx::AvfxFile;
use xivsim_xivformats::tex::TexFile;

pub enum Payload {
    /// An effect and its textures in `Tex` order (`None` = unreadable, or already sent with an earlier effect).
    Avfx(Box<AvfxFile>, Vec<(String, Option<TexFile>)>),
    Bytes(Vec<u8>),
}

pub struct Loaded {
    pub path: String,
    pub result: Result<Payload, String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Avfx,
    Bytes,
}

type Inbox = Arc<Mutex<Vec<Loaded>>>;

pub struct Loader {
    inbox: Inbox,
    requested: HashSet<String>,
    /// requests sent, results drained (for the "still loading" state)
    pub sent: usize,
    pub received: usize,
    #[cfg(not(target_arch = "wasm32"))]
    tx: std::sync::mpsc::Sender<(String, Kind)>,
    #[cfg(target_arch = "wasm32")]
    dirs: Arc<Vec<String>>,
    #[cfg(target_arch = "wasm32")]
    textures_seen: Arc<Mutex<HashSet<String>>>,
}

fn norm(p: &str) -> String {
    p.to_ascii_lowercase().replace('\\', "/")
}

impl Loader {
    /// `dirs` = the `game/` folders (native) or URL prefixes (web) of each layer, the fight layer first.
    pub fn new(dirs: Vec<String>) -> Loader {
        let inbox: Inbox = Default::default();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (tx, rx) = std::sync::mpsc::channel::<(String, Kind)>();
            let weak = Arc::downgrade(&inbox);
            std::thread::Builder::new()
                .name("xivsim-fx-loader".into())
                .spawn(move || {
                    let mut seen: HashSet<String> = HashSet::new();
                    let read = |p: &str| -> Result<Vec<u8>, String> {
                        for d in &dirs {
                            if let Ok(b) = xivsim_pack::xpk::read_file(&format!("{d}/{p}")) {
                                return Ok(b);
                            }
                        }
                        Err(format!("{p}: not found in {dirs:?}"))
                    };
                    while let Ok((path, kind)) = rx.recv() {
                        // Leaving the preview can discard hundreds of queued files.
                        // Finish at most the current read when nobody can use the result.
                        if weak.strong_count() == 0 { break; }
                        let result = read(&path).and_then(|bytes| match kind {
                            Kind::Bytes => Ok(Payload::Bytes(bytes)),
                            Kind::Avfx => {
                                let file = AvfxFile::parse(&bytes).map_err(|e| format!("{path}: {e}"))?;
                                let mut tex = Vec::new();
                                for t in &file.textures {
                                    if weak.strong_count() == 0 { return Err("scene unloaded".into()); }
                                    let tn = norm(t);
                                    if !seen.insert(tn.clone()) {
                                        tex.push((t.clone(), None));
                                        continue;
                                    }
                                    let parsed = read(&tn).and_then(|b| TexFile::parse(&b).map_err(|e| e.to_string()));
                                    if let Err(e) = &parsed {
                                        bevy::log::warn!("XIVSIM_FX texture {t}: {e}");
                                    }
                                    tex.push((t.clone(), parsed.ok()));
                                }
                                Ok(Payload::Avfx(Box::new(file), tex))
                            }
                        });
                        let Some(out) = weak.upgrade() else { break };
                        out.lock().unwrap().push(Loaded { path, result });
                    }
                })
                .expect("loader thread");
            Loader { inbox, requested: HashSet::new(), sent: 0, received: 0, tx }
        }
        #[cfg(target_arch = "wasm32")]
        {
            Loader {
                inbox,
                requested: HashSet::new(),
                sent: 0,
                received: 0,
                dirs: Arc::new(dirs),
                textures_seen: Default::default(),
            }
        }
    }

    fn request(&mut self, path: &str, kind: Kind) {
        let p = norm(path);
        if !self.requested.insert(p.clone()) {
            return;
        }
        self.sent += 1;
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = self.tx.send((p, kind));
        }
        #[cfg(target_arch = "wasm32")]
        {
            let dirs = self.dirs.clone();
            let out = self.inbox.clone();
            let seen = self.textures_seen.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let result = web_load(&dirs, &p, kind, &seen).await;
                out.lock().unwrap().push(Loaded { path: p, result });
            });
        }
    }

    pub fn request_avfx(&mut self, path: &str) {
        self.request(path, Kind::Avfx)
    }

    pub fn request_bytes(&mut self, path: &str) {
        self.request(path, Kind::Bytes)
    }

    pub fn was_requested(&self, path: &str) -> bool {
        self.requested.contains(&norm(path))
    }

    /// The `max` oldest results (the others stay for the next frames and still count as "loading"): the arrivals are turned
    /// into effects, textures included, a few per frame.
    pub fn drain_some(&mut self, max: usize) -> Vec<Loaded> {
        let mut g = self.inbox.lock().unwrap();
        let n = max.min(g.len());
        let v: Vec<Loaded> = g.drain(..n).collect();
        self.received += v.len();
        v
    }
}

#[cfg(target_arch = "wasm32")]
async fn web_read(dirs: &[String], p: &str) -> Result<Vec<u8>, String> {
    use xivsim_pack::remote::Fetch;
    let mut last = String::new();
    for d in dirs {
        // A read that fails for a passing reason (a range that came back short, a network error) is asked again; "HTTP 404" is the
        // layer not having the file (the next layer is tried). A file given up on is never drawn white (render `push_item`).
        for attempt in 0..3u32 {
            match super::super::load::WebFetch.fetch(&format!("{d}/{p}")).await {
                Ok(b) => return Ok(b),
                Err(e) => {
                    let absent = e.contains("HTTP 404");
                    last = e;
                    if absent {
                        break;
                    }
                    bevy::log::warn!("XIVSIM_FETCH_RETRY {d}/{p}: {last} (attempt {} of 3)", attempt + 1);
                    super::super::webio::sleep_ms(250 << attempt).await;
                }
            }
        }
    }
    Err(last)
}

#[cfg(target_arch = "wasm32")]
async fn web_load(dirs: &[String], p: &str, kind: Kind, seen: &Mutex<HashSet<String>>) -> Result<Payload, String> {
    let bytes = web_read(dirs, p).await?;
    match kind {
        Kind::Bytes => Ok(Payload::Bytes(bytes)),
        Kind::Avfx => {
            let file = AvfxFile::parse(&bytes).map_err(|e| format!("{p}: {e}"))?;
            let mut tex = Vec::new();
            for t in &file.textures {
                let tn = norm(t);
                if !seen.lock().unwrap().insert(tn.clone()) {
                    tex.push((t.clone(), None));
                    continue;
                }
                let parsed = match web_read(dirs, &tn).await {
                    Ok(b) => TexFile::parse(&b).map_err(|e| e.to_string()),
                    Err(e) => Err(e),
                };
                if let Err(e) = &parsed {
                    bevy::log::warn!("XIVSIM_FX texture {t}: {e}");
                    // not read: the next effect that names it asks again (it stays unseen), instead of never getting it
                    seen.lock().unwrap().remove(&tn);
                }
                tex.push((t.clone(), parsed.ok()));
            }
            Ok(Payload::Avfx(Box::new(file), tex))
        }
    }
}
