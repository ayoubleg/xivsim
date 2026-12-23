//! A converted skin (second profile) through the real HTTP transport against a fake Worker: the permission to share, the
//! `x-skin-player` header, the check of each received file, and a hosted file served as the archive stores it.

use serde_json::json;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use xivsim_skinshare::guard::Reason;
use xivsim_skinshare::http::{HttpReply, HttpRequest, HttpSend, HttpSkin};
use xivsim_skinshare::memserver::{MemServer, MemTransport, ServerConfig, Shared};
use xivsim_skinshare::{Downloader, Hash, LruCache, Manifest, ManifestFile, MemStore, PlanRequest, SkinError, SkinTransport, TransferState, Uploader, MANIFEST_VERSION};

const PLAYER: &str = "0123456789abcdef";
const CODE: &str = "ABCDEF";

#[derive(Default)]
struct Seen {
    puts: Vec<(String, Option<String>)>,
    plans: u32,
}

/// What the Worker does on the wire, over the in-memory cache.
struct FakeWorker {
    mem: MemTransport,
    seen: Rc<RefCell<Seen>>,
    /// hash -> (decoded size, zstd frame): served the way a hosted pack serves it
    packed: BTreeMap<Hash, (u64, Vec<u8>)>,
}

fn status_of(e: &SkinError) -> (u16, &'static str) {
    match e {
        SkinError::TooBig => (413, "too_big"),
        SkinError::BadType => (415, "bad_type"),
        SkinError::BadHash => (422, "hash_mismatch"),
        SkinError::QuotaFull => (507, "quota_full"),
        SkinError::NotFound => (404, "gone"),
        _ => (403, "no_grant"),
    }
}

fn reply(status: u16, body: serde_json::Value) -> HttpReply {
    HttpReply { status, headers: vec![], body: body.to_string().into_bytes() }
}

impl HttpSend for FakeWorker {
    fn send(&mut self, req: &HttpRequest) -> Result<HttpReply, SkinError> {
        if req.method == "POST" {
            self.seen.borrow_mut().plans += 1;
            let v: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
            assert_eq!(v["player"], PLAYER);
            assert_eq!(v["code"], CODE);
            let plan: PlanRequest = serde_json::from_value(v).unwrap();
            return Ok(match self.mem.plan(&plan) {
                Ok(r) => {
                    let grants: BTreeMap<String, String> = r.upload.iter().map(|h| (h.hex(), format!("g-{}", h.hex()))).collect();
                    reply(200, json!({"v": 1, "token": "tok", "exp": 9, "have": r.have, "upload": r.upload, "wait": r.wait, "missing": r.missing, "grants": grants}))
                }
                Err(e) => {
                    let (s, c) = status_of(&e);
                    reply(s, json!({ "error": c }))
                }
            });
        }
        let hex = req.path.rsplit('/').next().unwrap();
        let hash = Hash::from_hex(hex).unwrap();
        if req.method == "PUT" {
            self.seen.borrow_mut().puts.push((hex.to_string(), req.header("x-skin-player").map(str::to_string)));
            if req.header("x-skin-grant") != Some(&format!("g-{hex}")) || req.header("x-skin-session") != Some(CODE) {
                return Ok(reply(403, json!({"error": "no_grant"})));
            }
            return Ok(match self.mem.put(&hash, &req.body) {
                Ok(()) => reply(201, json!({"ok": true})),
                Err(e) => {
                    let (s, c) = status_of(&e);
                    reply(s, json!({ "error": c }))
                }
            });
        }
        if req.header("authorization") != Some("Bearer tok") {
            return Ok(reply(401, json!({"error": "no_token"})));
        }
        if let Some((size, frame)) = self.packed.get(&hash) {
            return Ok(HttpReply { status: 200, headers: vec![("x-skin-codec".into(), "zstd".into()), ("x-skin-size".into(), size.to_string())], body: frame.clone() });
        }
        let range = req.header("range").unwrap().strip_prefix("bytes=").unwrap();
        let (a, b) = range.split_once('-').unwrap();
        let (a, b): (u64, u64) = (a.parse().unwrap(), b.parse().unwrap());
        Ok(match self.mem.get(&hash, a, (b - a + 1) as usize) {
            Ok(c) => HttpReply { status: 206, headers: vec![("content-range".into(), format!("bytes {a}-{}/{}", a + c.bytes.len() as u64 - 1, c.total))], body: c.bytes },
            Err(e) => {
                let (s, c) = status_of(&e);
                reply(s, json!({ "error": c }))
            }
        })
    }
}

fn worker(srv: &Shared, pid: u32, seen: &Rc<RefCell<Seen>>) -> HttpSkin<FakeWorker> {
    HttpSkin::new(FakeWorker { mem: MemTransport::new(srv, pid), seen: seen.clone(), packed: BTreeMap::new() }, CODE, PLAYER)
}

// ---- a small valid skin, shaped like skinfit's output ------------------------------------------------------------------------

fn png() -> Vec<u8> {
    let mut o = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut chunk = |ty: &[u8; 4], data: &[u8]| {
        o.extend_from_slice(&(data.len() as u32).to_be_bytes());
        o.extend_from_slice(ty);
        o.extend_from_slice(data);
        o.extend_from_slice(&xivsim_skinshare::skinprofile::png_crc(&[ty, data]).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&16u32.to_be_bytes());
    ihdr.extend_from_slice(&16u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &[1, 2, 3, 4, 5, 6, 7, 8]);
    chunk(b"IEND", &[]);
    o
}

fn glb() -> Vec<u8> {
    let mut bin = Vec::new();
    for f in [0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend_from_slice(&f.to_le_bytes());
    }
    for i in [0u32, 1, 2] {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    let doc = json!({
        "asset": {"version": "2.0", "generator": "xivsim-skinfit"},
        "scene": 0,
        "scenes": [{"nodes": [0, 1]}],
        "nodes": [{"name": "Character-x", "children": [2]}, {"name": "m", "mesh": 0, "skin": 0}, {"name": "j_kosi"}],
        "skins": [{"joints": [2], "skeleton": 2}],
        "meshes": [{"name": "m", "primitives": [{"attributes": {"POSITION": 0}, "indices": 1, "material": 0, "mode": 4}]}],
        "materials": [{"name": "0_x", "extras": {"ShaderPackage": "xivsim_generic", "Material": "skinfit/X/0_x", "g_SamplerDiffuse_PngCachePath": "skinfit/X/tex00.png", "RenderBackfaces": true}}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}, {"bufferView": 1, "componentType": 5125, "count": 3, "type": "SCALAR"}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 36, "target": 34962}, {"buffer": 0, "byteOffset": 36, "byteLength": 12, "target": 34963}],
        "buffers": [{"byteLength": 48}],
    });
    let mut js = serde_json::to_vec(&doc).unwrap();
    while js.len() % 4 != 0 {
        js.push(b' ');
    }
    let total = 12 + 8 + js.len() + 8 + bin.len();
    let mut o = b"glTF".to_vec();
    o.extend_from_slice(&2u32.to_le_bytes());
    o.extend_from_slice(&(total as u32).to_le_bytes());
    o.extend_from_slice(&(js.len() as u32).to_le_bytes());
    o.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
    o.extend_from_slice(&js);
    o.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    o.extend_from_slice(&0x004E4942u32.to_le_bytes());
    o.extend_from_slice(&bin);
    o
}

fn skin(sharing: Option<bool>, png_bytes: Vec<u8>) -> (BTreeMap<String, Vec<u8>>, Manifest) {
    let mut blob = json!({"GenderRace": 801, "Skeleton": {"Transform": {}}, "Models": [], "Attaches": [], "SkinFit": {"source": "x"}});
    if let Some(b) = sharing {
        blob["SharingAllowed"] = json!(b);
    }
    let mut files = BTreeMap::new();
    files.insert("X.glb".to_string(), glb());
    files.insert("cache/skinfit/X/tex00.png".to_string(), png_bytes);
    files.insert("X_blob.json".to_string(), blob.to_string().into_bytes());
    let manifest = Manifest { version: MANIFEST_VERSION, description: "{}".into(), files: files.iter().map(|(p, b)| ManifestFile { path: p.clone(), size: b.len() as u32, sha256: Hash::of(b) }).collect() };
    let mut m = manifest;
    m.files.sort_by(|a, b| a.path.cmp(&b.path));
    (files, m)
}

fn server() -> Shared {
    MemServer::new(ServerConfig::default())
}

fn run_up(u: &mut Uploader, t: &mut dyn SkinTransport, src: &BTreeMap<String, Vec<u8>>) -> TransferState {
    for _ in 0..50 {
        let s = u.step(t, src).state;
        if matches!(s, TransferState::Done | TransferState::Failed) {
            return s;
        }
    }
    u.progress().state
}

fn run_down(d: &mut Downloader, t: &mut dyn SkinTransport, c: &mut LruCache<MemStore>) -> TransferState {
    for _ in 0..50 {
        let s = d.step(t, c, 1).state;
        if matches!(s, TransferState::Done | TransferState::Failed) {
            return s;
        }
    }
    d.progress().state
}

#[test]
fn converted_skin_waits_for_a_viewer_and_only_deposits_the_missing_texture() {
    use xivsim_skinshare::{HostBook, SkinMsg};
    let (files, m) = skin(Some(true), png());
    let srv = server();
    let seen = Rc::new(RefCell::new(Seen::default()));
    let mut host = HostBook::new(Default::default(), true);
    host.join(1, "skin/1");
    host.on_message(1, SkinMsg::Announce { manifest: m.clone(), kind: Some(m.appearance_kind().tag()) });
    assert_eq!(host.join(2, "skin/1").len(), 1);
    let mut cache = LruCache::open(MemStore::default(), 64 << 20);
    let texture = Hash::of(&files["cache/skinfit/X/tex00.png"]);
    for data in files.values().filter(|b| Hash::of(b) != texture) {
        cache.put(&Hash::of(data), data, 1).unwrap();
    }
    let mut d = Downloader::new(m.clone());
    let mut viewer = worker(&srv, 2, &seen);
    assert_eq!(d.step(&mut viewer, &mut cache, 1).state, TransferState::Waiting);
    assert_eq!(d.progress().unavailable, vec![texture]);
    assert_eq!(srv.borrow().stats.puts, 0);
    let request = SkinMsg::Resend { manifest_id: m.id(), hashes: d.progress().unavailable.clone() };
    let routed = host.on_message(2, request);
    assert_eq!(routed[0].to, Some(1));
    let SkinMsg::Resend { hashes, .. } = &routed[0].msg else { panic!("expected request") };
    let wanted = m.requested(hashes.clone(), &[]);
    let mut up = Uploader::requested(m.clone(), &files, &wanted).unwrap();
    assert_eq!(up.progress().files_total, 1);
    assert_eq!(run_up(&mut up, &mut worker(&srv, 1, &seen), &files), TransferState::Done);
    assert_eq!(run_down(&mut d, &mut viewer, &mut cache), TransferState::Done);
    assert_eq!((srv.borrow().stats.puts, srv.borrow().stats.gets), (1, 1));
    let plans = seen.borrow().plans;
    assert_eq!(run_down(&mut Downloader::new(m), &mut viewer, &mut cache), TransferState::Done);
    assert_eq!(seen.borrow().plans, plans, "all files cached, no plan");
    let (blocked, denied) = skin(Some(false), png());
    assert!(Uploader::requested(denied, &blocked, &wanted).is_err());
}

#[test]
fn a_skin_the_author_allows_is_shared_and_checked_on_arrival() {
    let (files, m) = skin(Some(true), png());
    assert!(m.is_skin() && m.validate(&Default::default()).is_ok());
    let srv = server();
    let seen = Rc::new(RefCell::new(Seen::default()));
    let mut up = Uploader::checked(m.clone(), &files).expect("allowed");
    assert_eq!(run_up(&mut up, &mut worker(&srv, 1, &seen), &files), TransferState::Done);
    // every PUT carries the installation id, as the Worker's grant requires
    assert_eq!(seen.borrow().puts.len(), 3);
    assert!(seen.borrow().puts.iter().all(|(_, p)| p.as_deref() == Some(PLAYER)));

    let mut cache = LruCache::open(MemStore::default(), 64 << 20);
    let mut d = Downloader::new(m.clone());
    assert_eq!(run_down(&mut d, &mut worker(&srv, 2, &seen), &mut cache), TransferState::Done);
    for (p, b) in &files {
        assert_eq!(d.read(&mut cache, p, 2).as_deref(), Some(b.as_slice()), "{p}");
    }
}

#[test]
fn a_skin_without_the_permission_announces_nothing_and_sends_nothing() {
    for sharing in [None, Some(false)] {
        let (files, m) = skin(sharing, png());
        assert!(Uploader::checked(m.clone(), &files).is_err());
        assert!(xivsim_skinshare::announce_allowed(&m, &files).is_err());
        // the plain constructor cannot be used to get around it
        let srv = server();
        let seen = Rc::new(RefCell::new(Seen::default()));
        let mut up = Uploader::new(m);
        assert_eq!(run_up(&mut up, &mut worker(&srv, 1, &seen), &files), TransferState::Failed);
        assert_eq!(seen.borrow().plans, 0, "not even a plan reached the server");
        assert_eq!(srv.borrow().used(), 0);
    }
}

#[test]
fn a_file_that_hashes_right_but_is_not_a_png_is_refused_by_the_receiver() {
    // a PNG with bytes after IEND: the right hash, the right magic, a lie inside
    let mut bad = png();
    bad.extend_from_slice(&[7; 40]);
    let (files, m) = skin(Some(true), bad);
    let srv = server();
    let seen = Rc::new(RefCell::new(Seen::default()));
    let mut up = Uploader::checked(m.clone(), &files).unwrap();
    assert_eq!(run_up(&mut up, &mut worker(&srv, 1, &seen), &files), TransferState::Done, "the server only checks size and magic");

    let mut cache = LruCache::open(MemStore::default(), 64 << 20);
    let mut d = Downloader::new(m.clone());
    let mut t = worker(&srv, 2, &seen);
    let mut s = run_down(&mut d, &mut t, &mut cache);
    for _ in 0..4 {
        if s == TransferState::Paused {
            s = run_down(&mut d, &mut t, &mut cache);
        }
    }
    assert_eq!(s, TransferState::Failed);
    assert_eq!(d.violation().map(|v| v.reason), Some(Reason::TrailingData));
    let png_hash = m.files.iter().find(|f| f.path.ends_with(".png")).unwrap().sha256;
    assert!(!cache.contains(&png_hash), "the file never entered the cache");
}

/// A zstd frame of one raw block (what an archive that did not compress would still wrap): descriptor 0x20 = single segment, 1-byte size.
fn raw_frame(b: &[u8]) -> Vec<u8> {
    assert!(b.len() < 256);
    let mut o = vec![0x28, 0xB5, 0x2F, 0xFD, 0x20, b.len() as u8];
    let head = ((b.len() as u32) << 3) | 1; // last block, raw
    o.extend_from_slice(&head.to_le_bytes()[..3]);
    o.extend_from_slice(b);
    o
}

#[test]
fn a_hosted_file_is_decoded_under_the_manifests_size() {
    let content = br#"{"GenderRace":801,"Skeleton":{},"Models":[],"Attaches":[],"SharingAllowed":true}"#.to_vec();
    let h = Hash::of(&content);
    let m = Manifest { version: MANIFEST_VERSION, description: String::new(), files: vec![ManifestFile { path: "X_blob.json".into(), size: content.len() as u32, sha256: h }] };
    let srv = server();
    let seen = Rc::new(RefCell::new(Seen::default()));
    srv.borrow_mut().host_pack_file(&content); // the plan says "have"
    let mut t = worker(&srv, 2, &seen);
    t.http_mut().packed.insert(h, (content.len() as u64, raw_frame(&content)));
    let mut cache = LruCache::open(MemStore::default(), 1 << 20);
    let mut d = Downloader::new(m.clone());
    let s = run_down(&mut d, &mut t, &mut cache);
    assert_eq!((s, d.violation().cloned(), d.progress().error.clone()), (TransferState::Done, None, None));
    assert_eq!(d.read(&mut cache, "X_blob.json", 1).unwrap(), content);

    // a server that announces another size than the manifest is not believed
    let mut d = Downloader::new(m);
    let mut cache = LruCache::open(MemStore::default(), 1 << 20);
    let mut t = worker(&srv, 3, &seen);
    t.http_mut().packed.insert(h, (content.len() as u64 + 5, raw_frame(&content)));
    let mut s = run_down(&mut d, &mut t, &mut cache);
    for _ in 0..3 {
        if s == TransferState::Paused {
            s = run_down(&mut d, &mut t, &mut cache);
        }
    }
    assert_eq!(s, TransferState::Failed);
    assert!(!cache.contains(&h));
}
