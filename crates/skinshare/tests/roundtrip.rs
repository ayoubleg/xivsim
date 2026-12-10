//! A whole sharing, in memory: one player sends, others receive. Dedup, resume, eviction, refusals, old peers.

use std::collections::BTreeMap;
use xivsim_skinshare::memserver::{MemServer, MemTransport, ServerConfig, Shared};
use xivsim_skinshare::{
    build_manifest, decode, displayed, encode, with_capability, Decoded, Downloader, HostBook, LruCache, Manifest, MemStore, Out, PlanFile, PlanMode, PlanRequest, Shown, SkinError, SkinMsg, SkinTransport, TransferState, Uploader,
};
use xivsim_skinshare::{Hash, Limits};

type Files = BTreeMap<String, Vec<u8>>;

const BODY_TEX: &str = "chara/human/c0101/obj/body/b0001/texture/c0101b0001_norm.tex";
const TABLE: &str = "chara/xls/charadb/faceskeletontemplate.est";

fn file(tag: u8, len: usize, magic: &[u8]) -> Vec<u8> {
    let mut v = vec![tag; len];
    v[..magic.len()].copy_from_slice(magic);
    v
}

/// A character: a shared body texture and table, its own gear (a model, a material that names a texture of its own).
fn character(gear: u8, tex_len: usize) -> (Files, Vec<String>) {
    let mut f = Files::new();
    let mdl = format!("chara/equipment/e{gear:04}/model/c0101e{gear:04}_top.mdl");
    let mtrl = format!("chara/equipment/e{gear:04}/material/v0001/mt_c0101e{gear:04}_top_a.mtrl");
    let tex = format!("chara/equipment/e{gear:04}/texture/v01_c0101e{gear:04}_top_d.tex");
    f.insert(mdl.clone(), file(gear, 3000, &[6, 0, 0, 1]));
    let mut mt = vec![0, 0, 3, 1];
    mt.extend_from_slice(format!(" tex:{tex} tex:{BODY_TEX} tex:chara/none/absent.tex").as_bytes());
    f.insert(mtrl.clone(), mt);
    f.insert(tex, file(gear.wrapping_add(100), tex_len, &[]));
    f.insert(BODY_TEX.to_string(), file(77, 20_000, &[]));
    f.insert(TABLE.to_string(), file(78, 2_000, &[]));
    f.insert("chara/human/c0101/skeleton/base/b0001/skl_c0101b0001.sklb".to_string(), file(79, 1_500, b"blks0021"));
    (f, vec![mdl, mtrl, TABLE.to_string(), "chara/human/c0101/skeleton/base/b0001/skl_c0101b0001.sklb".to_string()])
}

fn expand(_p: &str, b: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(b).split(' ').filter_map(|s| s.strip_prefix("tex:").map(String::from)).collect()
}

fn manifest_of(files: &Files, roots: &[String]) -> Manifest {
    build_manifest("{\"race\":\"Hyur\"}".into(), roots, files, &expand, &Limits::default()).unwrap().manifest
}

fn up(u: &mut Uploader, t: &mut MemTransport, src: &Files) -> TransferState {
    for _ in 0..500 {
        let s = u.step(t, src).state;
        if matches!(s, TransferState::Done | TransferState::Failed | TransferState::Paused | TransferState::Waiting) {
            if s != TransferState::Done {
                eprintln!("uploader ends {s:?}: {:?}", u.progress());
            }
            return s;
        }
    }
    panic!("uploader does not end");
}

fn down(d: &mut Downloader, t: &mut MemTransport, c: &mut LruCache<MemStore>) -> TransferState {
    for _ in 0..2000 {
        let s = d.step(t, c, 5).state;
        if matches!(s, TransferState::Done | TransferState::Failed | TransferState::Paused | TransferState::Waiting) {
            if s != TransferState::Done {
                eprintln!("downloader ends {s:?}: {:?}", d.progress());
            }
            return s;
        }
    }
    panic!("downloader does not end");
}

fn server() -> Shared {
    MemServer::new(ServerConfig::default())
}

fn cache() -> LruCache<MemStore> {
    LruCache::open(MemStore::default(), 1 << 30)
}

#[test]
fn one_sends_two_receive_and_common_files_are_sent_once() {
    let srv = server();
    let (files_a, roots_a) = character(1, 40_000);
    let ma = manifest_of(&files_a, &roots_a);
    assert!(ma.files.iter().any(|f| f.path == BODY_TEX), "the texture named by the material is in the manifest");
    assert!(!ma.files.iter().any(|f| f.path.contains("absent")));
    assert_eq!(ma.files.len(), 6);

    // the host relays the announcement; B and C speak the protocol, O is an old program
    let mut book = HostBook::new(Limits::default(), true);
    for (id, v) in [(1, with_capability("0.0.1")), (2, with_capability("0.0.1")), (3, with_capability("0.0.1")), (9, "0.0.0".to_string())] {
        book.join(id, &v);
    }
    let wire = encode(&SkinMsg::Announce { manifest: ma.clone(), kind: None });
    let Decoded::Msg(msg) = decode(&wire) else { panic!("announce does not decode") };
    let out = book.on_message(1, msg);
    assert_eq!(out.len(), 1);
    assert!(!book.may_receive(9), "the old program is not sent anything");
    let Out { msg: SkinMsg::PlayerSkin { manifest, manifest_id, .. }, .. } = &out[0] else { panic!() };
    assert_eq!(*manifest_id, ma.id());

    // A sends
    let mut ta = MemTransport::new(&srv, 1);
    let mut ua = Uploader::new(ma.clone());
    assert_eq!(up(&mut ua, &mut ta, &files_a), TransferState::Done);
    assert_eq!(ua.progress().files_done, 6);
    assert_eq!(ua.progress().bytes_done, ma.total_bytes());
    assert_eq!(srv.borrow().stats.puts, 6);
    book.on_message(1, SkinMsg::Uploaded { manifest_id: ma.id(), sourced: Vec::new() });

    // B and C receive: drawn only when all is there
    let (mut cb, mut cc) = (cache(), cache());
    let (mut tb, mut tc) = (MemTransport::new(&srv, 2), MemTransport::new(&srv, 3));
    let (mut db, mut dc) = (Downloader::new(manifest.clone()).with_chunk(10_000), Downloader::new(manifest.clone()));
    assert!(!db.ready());
    assert!(matches!(displayed(&"R1", Some(ma.id()), db.ready()), Shown::RoleDefault(_)), "the role's default character while it loads");
    assert_eq!(down(&mut db, &mut tb, &mut cb), TransferState::Done);
    assert_eq!(down(&mut dc, &mut tc, &mut cc), TransferState::Done);
    assert!(matches!(displayed(&"R1", Some(ma.id()), db.ready()), Shown::Custom(_)));
    for f in &ma.files {
        assert_eq!(db.read(&mut cb, &f.path, 9).unwrap(), files_a[&f.path]);
        assert_eq!(dc.read(&mut cc, &f.path, 9).unwrap(), files_a[&f.path]);
    }
    assert_eq!(db.progress().fraction(), 1.0);
    assert_eq!(db.progress().files_done, 6);

    // a second appearance sharing the body, the table and the skeleton: only its own files travel
    let (files_d, roots_d) = character(2, 30_000);
    let md = manifest_of(&files_d, &roots_d);
    let before = srv.borrow().stats.puts;
    let mut td = MemTransport::new(&srv, 4);
    assert_eq!(up(&mut Uploader::new(md.clone()), &mut td, &files_d), TransferState::Done);
    assert_eq!(srv.borrow().stats.puts - before, 3, "its model, material and texture only");

    // B already has the common files: a second download asks for three files, not six
    let mut dd = Downloader::new(md.clone());
    let served = srv.borrow().stats.gets;
    assert_eq!(down(&mut dd, &mut tb, &mut cb), TransferState::Done);
    assert_eq!(srv.borrow().stats.gets - served, 3);

    // a warm cache makes no request at all
    let plans = srv.borrow().stats.plans;
    let mut again = Downloader::new(ma.clone());
    assert_eq!(down(&mut again, &mut tb, &mut cb), TransferState::Done);
    assert_eq!(srv.borrow().stats.plans, plans);
}

#[test]
fn an_upload_cut_in_the_middle_resumes_without_resending() {
    let srv = server();
    let (files, roots) = character(1, 40_000);
    let m = manifest_of(&files, &roots);
    let mut t = MemTransport::new(&srv, 1);
    t.online_for = Some(3); // the plan and two files, then nothing
    let mut u = Uploader::new(m.clone());
    assert_eq!(up(&mut u, &mut t, &files), TransferState::Paused);
    assert_eq!(u.progress().error, Some(SkinError::Offline));
    let sent = srv.borrow().stats.puts;
    assert_eq!(sent, 2);
    assert!(u.progress().bytes_done > 0 && u.progress().bytes_done < m.total_bytes());
    t.reconnect();
    assert_eq!(up(&mut u, &mut t, &files), TransferState::Done);
    assert_eq!(srv.borrow().stats.puts, 6, "each file stored once");
    assert_eq!(u.progress().bytes_done, m.total_bytes());

    // a fresh machine after a restart of the program also finds what is there
    let mut u2 = Uploader::new(m.clone());
    let puts = srv.borrow().stats.puts;
    assert_eq!(up(&mut u2, &mut t, &files), TransferState::Done);
    assert_eq!(srv.borrow().stats.puts, puts);
}

#[test]
fn a_download_cut_resumes_from_the_byte_it_had() {
    let srv = server();
    let (files, roots) = character(1, 40_000);
    let m = manifest_of(&files, &roots);
    let mut ta = MemTransport::new(&srv, 1);
    assert_eq!(up(&mut Uploader::new(m.clone()), &mut ta, &files), TransferState::Done);

    let mut t = MemTransport::new(&srv, 2);
    t.chunk_cap = 5_000;
    t.online_for = Some(8);
    let mut c = cache();
    let mut d = Downloader::new(m.clone()).with_chunk(100_000);
    assert_eq!(down(&mut d, &mut t, &mut c), TransferState::Paused);
    let part = d.progress().bytes_done;
    assert!(part > 0 && part < m.total_bytes());
    t.reconnect();
    assert_eq!(down(&mut d, &mut t, &mut c), TransferState::Done);
    assert_eq!(srv.borrow().stats.bytes_served, m.total_bytes(), "not one byte read twice");
    for f in &m.files {
        assert_eq!(d.read(&mut c, &f.path, 9).unwrap(), files[&f.path]);
    }
}

#[test]
fn the_server_evicts_the_least_recently_used_and_the_owner_can_send_again() {
    // room for one appearance of ~100 KB and a bit more
    let srv = MemServer::new(ServerConfig { cap: 100_000, ..ServerConfig::default() });
    let (fa, ra) = character(1, 40_000);
    let ma = manifest_of(&fa, &ra);
    let (fb, rb) = character(2, 40_000);
    let mb = manifest_of(&fb, &rb);
    let mut ta = MemTransport::new(&srv, 1);
    let mut tb = MemTransport::new(&srv, 2);
    assert_eq!(up(&mut Uploader::new(ma.clone()), &mut ta, &fa), TransferState::Done);
    let a_only: Vec<Hash> = ma.files.iter().filter(|f| f.path.contains("e0001")).map(|f| f.sha256).collect();

    // B arrives, a long time later: A's own files make room (the shared ones are in B's request, so they stay)
    srv.borrow_mut().now += 7_200;
    assert_eq!(up(&mut Uploader::new(mb.clone()), &mut tb, &fb), TransferState::Done);
    {
        let s = srv.borrow();
        assert!(s.used() <= 100_000);
        assert!(!s.stats.evicted.is_empty());
        assert!(s.stats.evicted.iter().all(|h| a_only.contains(h)), "only A's own files were dropped");
        assert!(ma.files.iter().filter(|f| !f.path.contains("e0001")).all(|f| s.has(&f.sha256)), "files B shares are kept");
    }

    // a viewer of A's appearance finds files missing: it waits and reports them
    let mut tv = MemTransport::new(&srv, 3);
    let mut dv2 = Downloader::new(ma.clone());
    let mut cv2 = cache();
    // what the server still has is read, then the viewer is told the evicted files are gone
    let state = down(&mut dv2, &mut tv, &mut cv2);
    assert_eq!(state, TransferState::Waiting);
    assert!(!dv2.progress().unavailable.is_empty());
    assert!(dv2.progress().unavailable.iter().all(|h| a_only.contains(h)));

    // A is asked (Resend), plans again (B's files are old enough to make room again), and the viewer finishes
    srv.borrow_mut().now += 7_200;
    assert_eq!(up(&mut Uploader::new(ma.clone()), &mut ta, &fa), TransferState::Done);
    assert_eq!(down(&mut dv2, &mut tv, &mut cv2), TransferState::Done);
}

#[test]
fn an_appearance_that_cannot_fit_pauses_and_a_quota_refuses() {
    let srv = MemServer::new(ServerConfig { cap: 50_000, ..ServerConfig::default() });
    let (f, r) = character(1, 40_000);
    let m = manifest_of(&f, &r);
    let mut t = MemTransport::new(&srv, 1);
    let mut u = Uploader::new(m);
    assert_eq!(up(&mut u, &mut t, &f), TransferState::Paused);
    assert_eq!(u.progress().error, Some(SkinError::QuotaFull));

    let srv = MemServer::new(ServerConfig { per_player_hour: 30_000, ..ServerConfig::default() });
    let mut t = MemTransport::new(&srv, 1);
    let (f, r) = character(1, 40_000);
    let mut u = Uploader::new(manifest_of(&f, &r));
    assert_eq!(up(&mut u, &mut t, &f), TransferState::Failed);
    assert_eq!(u.progress().error, Some(SkinError::QuotaExceeded("player")));

    let srv = MemServer::new(ServerConfig { max_file: 10_000, ..ServerConfig::default() });
    let mut t = MemTransport::new(&srv, 1);
    let mut u = Uploader::new(manifest_of(&f, &r));
    assert_eq!(up(&mut u, &mut t, &f), TransferState::Failed);
    assert_eq!(u.progress().error, Some(SkinError::TooBig));
}

#[test]
fn a_false_hash_a_false_type_and_a_tampered_file_are_refused() {
    let srv = server();
    let mut t = MemTransport::new(&srv, 1);
    let good = file(5, 100, b"blks0021");
    let h = Hash::of(&good);
    let ask = |h: Hash, size: u32| PlanRequest { v: 1, mode: PlanMode::Put, files: vec![PlanFile { hash: h, size, kind: xivsim_skinshare::FileKind::Sklb.into() }], kind: None };

    // no reservation, no upload
    assert!(matches!(t.put(&h, &good), Err(SkinError::Refused(_))));
    // reserved under a hash, sent other bytes
    assert_eq!(t.plan(&ask(h, 100)).unwrap().upload, vec![h]);
    let mut other = good.clone();
    other[50] ^= 1;
    assert_eq!(t.put(&h, &other), Err(SkinError::BadHash));
    assert!(!srv.borrow().has(&h));
    assert_eq!(srv.borrow().pending_len(), 0, "the reservation went with the refusal");
    // right bytes, wrong magic for the declared type
    let exe = file(5, 100, b"MZ\x90\0");
    let he = Hash::of(&exe);
    assert_eq!(t.plan(&ask(he, 100)).unwrap().upload, vec![he]);
    assert_eq!(t.put(&he, &exe), Err(SkinError::BadType));
    // the right file goes through
    assert_eq!(t.plan(&ask(h, 100)).unwrap().upload, vec![h]);
    t.put(&h, &good).unwrap();
    assert!(srv.borrow().has(&h));

    // a tampered copy on the server (or in transit) is caught by the receiver and never reaches the cache
    let (files, roots) = character(1, 4_000);
    let m = manifest_of(&files, &roots);
    let mut ta = MemTransport::new(&srv, 2);
    assert_eq!(up(&mut Uploader::new(m.clone()), &mut ta, &files), TransferState::Done);
    srv.borrow_mut().corrupt(&m.files[0].sha256);
    let mut c = cache();
    let mut d = Downloader::new(m.clone());
    let mut tr = MemTransport::new(&srv, 3);
    let mut s = down(&mut d, &mut tr, &mut c);
    while s == TransferState::Paused {
        s = down(&mut d, &mut tr, &mut c);
    }
    assert_eq!(s, TransferState::Failed);
    assert_eq!(d.progress().error, Some(SkinError::BadHash));
    assert!(!c.contains(&m.files[0].sha256));
    assert!(!d.ready());
}

#[test]
fn two_senders_of_the_same_file_at_once_send_it_once() {
    let srv = server();
    let (files, roots) = character(1, 4_000);
    let m = manifest_of(&files, &roots);
    let (mut t1, mut t2) = (MemTransport::new(&srv, 1), MemTransport::new(&srv, 2));
    let (mut u1, mut u2) = (Uploader::new(m.clone()), Uploader::new(m.clone()));
    u1.step(&mut t1, &files); // plans: every file reserved for player 1
    assert_eq!(u2.step(&mut t2, &files).state, TransferState::Waiting, "the second sees them being sent");
    assert_eq!(up(&mut u1, &mut t1, &files), TransferState::Done);
    assert_eq!(up(&mut u2, &mut t2, &files), TransferState::Done);
    assert_eq!(srv.borrow().stats.puts as usize, m.blobs().len());
}

#[test]
fn an_old_peer_sees_nothing_and_ignores_what_it_cannot_read() {
    let mut book = HostBook::new(Limits::default(), true);
    book.join(1, &with_capability("0.0.1"));
    book.join(2, "0.0.1"); // old program
    let (files, roots) = character(1, 4_000);
    let m = manifest_of(&files, &roots);
    book.on_message(1, SkinMsg::Announce { manifest: m.clone(), kind: None });
    assert!(!book.may_receive(2));
    // the old program joins late: nothing to send it
    assert!(book.join(3, "0.0.1").is_empty());
    // a regular session message (postcard of something else) is not a skin frame
    assert_eq!(decode(&[5, 0, 0, 1, 2, 3, 4, 5, 6, 7]), Decoded::NotSkin);
    // a newer program's frame, to a program of this version: unknown, ignored
    let mut f = encode(&SkinMsg::Cleared { player: 1 });
    f[2] = 7;
    assert!(matches!(decode(&f), Decoded::Unknown { version: 7, .. }));
    // the old peer is shown the role's default character
    assert!(matches!(displayed(&"M1", None, false), Shown::RoleDefault(_)));
}
