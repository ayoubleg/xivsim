//! The decided flow end to end, in memory: the sharer sends only what no hosted pack holds, a receiver that owns the game
//! downloads nothing, one that does not gets the hosted-pack files from the pack and the rest from the cache, and a hostile
//! sender is shot, flagged and banned.

use std::collections::{BTreeMap, BTreeSet};
use xivsim_skinshare::guard::{Identity, Ledger, Policy, Reason};
use xivsim_skinshare::memserver::{MemServer, MemTransport, ServerConfig};
use xivsim_skinshare::resolve::{resolve, Layer};
use xivsim_skinshare::{build_manifest, Chunk, Downloader, Hash, Limits, LruCache, Manifest, MemStore, PlanReply, PlanRequest, SkinError, SkinTransport, TransferState, Uploader};

type Files = BTreeMap<String, Vec<u8>>;

fn blob(tag: u8, len: usize, magic: &[u8]) -> Vec<u8> {
    let mut v = vec![tag; len];
    v[..magic.len()].copy_from_slice(magic);
    v
}

/// Six files: three are the game's own (`chara_8.0` style, in a hosted pack), three are the player's.
fn skin() -> (Files, Manifest, BTreeSet<String>) {
    let mut f = Files::new();
    let pack: Vec<(&str, Vec<u8>)> = vec![
        ("chara/human/c0101/obj/body/b0001/texture/c0101b0001_norm.tex", blob(1, 20_000, &[])),
        ("chara/xls/charadb/faceskeletontemplate.est", blob(2, 2_000, &[])),
        ("chara/human/c0101/skeleton/base/b0001/skl_c0101b0001.sklb", blob(3, 1_500, b"blks0021")),
    ];
    let own: Vec<(&str, Vec<u8>)> = vec![
        ("chara/equipment/e9001/model/c0101e9001_top.mdl", blob(4, 3_000, &[6, 0, 0, 1])),
        ("chara/equipment/e9001/texture/v01_c0101e9001_top_d.tex", blob(5, 40_000, &[])),
        ("chara/equipment/e9001/texture/v01_c0101e9001_top_n.tex", blob(6, 30_000, &[])),
    ];
    let mut hosted = BTreeSet::new();
    for (p, b) in pack.iter().chain(own.iter()) {
        f.insert(p.to_string(), b.clone());
    }
    for (p, _) in &pack {
        hosted.insert(p.to_string());
    }
    let roots: Vec<String> = f.keys().cloned().collect();
    let m = build_manifest("{}".into(), &roots, &f, &|_, _| Vec::new(), &Limits::default()).unwrap().manifest;
    (f, m, hosted)
}

fn run_up(u: &mut Uploader, t: &mut MemTransport, src: &Files) {
    for _ in 0..200 {
        if u.step(t, src).state == TransferState::Done {
            return;
        }
    }
    panic!("upload does not end: {:?}", u.progress());
}

fn run_down(d: &mut Downloader, t: &mut dyn SkinTransport, c: &mut LruCache<MemStore>) -> TransferState {
    for _ in 0..500 {
        let s = d.step(t, c, 5).state;
        if matches!(s, TransferState::Done | TransferState::Failed | TransferState::Paused | TransferState::Waiting) {
            return s;
        }
    }
    panic!("download does not end");
}

#[test]
fn a_sends_only_the_unhosted_b_downloads_nothing_c_gets_the_pack_files_from_the_pack() {
    let srv = MemServer::new(ServerConfig::default());
    let (files, m, hosted) = skin();
    for p in &hosted {
        srv.borrow_mut().host_pack_file(&files[p]);
    }

    // A: the server is asked first; only the three files no pack holds travel
    let mut ta = MemTransport::new(&srv, 1);
    run_up(&mut Uploader::new(m.clone()), &mut ta, &files);
    assert_eq!(srv.borrow().stats.puts, 3);

    // B owns the game (all six files at the same path and hash): nothing is requested
    let game = files.clone();
    let layers = [Layer { label: "game", src: &game }];
    let mut cb = LruCache::open(MemStore::default(), 1 << 30);
    let rb = resolve(&m, &layers, &cb);
    assert!(rb.remote.is_empty());
    let mut tb = MemTransport::new(&srv, 2);
    let (plans, gets) = (srv.borrow().stats.plans, srv.borrow().stats.gets);
    let mut db = Downloader::new(m.clone()).with_local(rb.at_home());
    assert_eq!(run_down(&mut db, &mut tb, &mut cb), TransferState::Done);
    assert_eq!((srv.borrow().stats.plans, srv.borrow().stats.gets), (plans, gets), "no request for files held at home");
    assert_eq!(db.progress().files_done, 6);

    // C owns only the three pack files' worth of game? No: nothing at all. Everything comes from the server,
    // the hosted ones out of the pack, the others out of the cache of sent files; all hash-verified on arrival.
    let empty = Files::new();
    let layers = [Layer { label: "game", src: &empty }];
    let mut cc = LruCache::open(MemStore::default(), 1 << 30);
    let rc = resolve(&m, &layers, &cc);
    assert_eq!(rc.remote.len(), 6);
    let mut tc = MemTransport::new(&srv, 3);
    let mut dc = Downloader::new(m.clone()).with_local(rc.at_home());
    assert_eq!(run_down(&mut dc, &mut tc, &mut cc), TransferState::Done);
    for f in &m.files {
        assert_eq!(dc.read(&mut cc, &f.path, 9).unwrap(), files[&f.path]);
        assert!(cc.contains(&Hash::of(&files[&f.path])));
    }
    let from_pack: u64 = hosted.iter().map(|p| files[p].len() as u64).sum();
    assert_eq!(srv.borrow().stats.hosted_served, from_pack);
    // the cache of sent files holds only the three that were sent
    assert_eq!(srv.borrow().stats.puts, 3);

    // a receiver with the same path but another hash (a modded file) asks the server for that one only
    let mut modded = files.clone();
    modded.insert("chara/xls/charadb/faceskeletontemplate.est".into(), blob(9, 2_000, &[]));
    let layers = [Layer { label: "game", src: &modded }];
    let cd = LruCache::open(MemStore::default(), 1 << 30);
    let rd = resolve(&m, &layers, &cd);
    assert_eq!(rd.remote, vec![Hash::of(&files["chara/xls/charadb/faceskeletontemplate.est"])]);
}

/// 8.0 character files: the sender does not send them, whether or not the server hosts the pack.
#[test]
fn the_sender_never_sends_hosted_pack_files_and_a_viewer_settles_when_the_server_has_no_pack() {
    use xivsim_skinshare::manifest::AppearanceKind;
    let (files, m, hosted) = skin();
    let sourced: BTreeSet<Hash> = hosted.iter().map(|p| Hash::of(&files[p])).collect();
    let tag = AppearanceKind::Game80.tag();
    let nothing = Files::new();
    let empty = [Layer { label: "game", src: &nothing }];

    // the server hosts the pack: the viewer gets everything, the sender sent only its own three (and asked about nothing else)
    let srv = MemServer::new(ServerConfig::default());
    for p in &hosted {
        srv.borrow_mut().host_pack_file(&files[p]);
    }
    let mut ta = MemTransport::new(&srv, 1);
    run_up(&mut Uploader::new(m.clone()).with_kind(tag).with_sourced(sourced.clone()), &mut ta, &files);
    assert_eq!(srv.borrow().stats.puts, 3);
    let mut c = LruCache::open(MemStore::default(), 1 << 30);
    let r = resolve(&m, &empty, &c);
    let mut d = Downloader::new(m.clone()).with_kind(tag).with_local(r.at_home());
    let mut t = MemTransport::new(&srv, 3);
    assert_eq!(run_down(&mut d, &mut t, &mut c), TransferState::Done);
    assert!(d.absent().is_empty());

    // no pack on the server: the sender still sends only its own; the viewer waits on the three, then settles for them
    let srv = MemServer::new(ServerConfig::default());
    let mut ta = MemTransport::new(&srv, 1);
    run_up(&mut Uploader::new(m.clone()).with_kind(tag).with_sourced(sourced.clone()), &mut ta, &files);
    assert_eq!(srv.borrow().stats.puts, 3, "the files of the pack are not sent even where nobody hosts them");
    let mut c = LruCache::open(MemStore::default(), 1 << 30);
    let r = resolve(&m, &empty, &c);
    let mut d = Downloader::new(m.clone()).with_kind(tag).with_local(r.at_home());
    let mut t = MemTransport::new(&srv, 3);
    assert_eq!(run_down(&mut d, &mut t, &mut c), TransferState::Waiting);
    let missing = d.progress().unavailable.clone();
    assert_eq!(missing.len(), 3);
    assert!(missing.iter().all(|h| sourced.contains(h)));
    d.settle(&missing);
    assert_eq!(run_down(&mut d, &mut t, &mut c), TransferState::Done);
    assert_eq!(d.absent().len(), 3);
    // a hash the manifest does not name cannot be settled for
    d.settle(&[Hash::of(b"stranger")]);
    assert_eq!(d.absent().len(), 3);
}

/// A server that announces the right size and then never stops sending: every read returns as many bytes as were asked for plus
/// a bit more, forever. Counts what it served.
struct Flood {
    served: u64,
    reads: u32,
}

impl SkinTransport for Flood {
    fn plan(&mut self, req: &PlanRequest) -> Result<PlanReply, SkinError> {
        Ok(PlanReply { have: req.files.iter().map(|f| f.hash).collect(), ..Default::default() })
    }
    fn put(&mut self, _: &Hash, _: &[u8]) -> Result<(), SkinError> {
        Err(SkinError::Refused("not here".into()))
    }
    fn get(&mut self, hash: &Hash, _offset: u64, max: usize) -> Result<Chunk, SkinError> {
        let _ = hash;
        self.reads += 1;
        // never less than 1 KiB, even when fewer were asked
        let n = max.max(1024);
        self.served += n as u64;
        Ok(Chunk::plain(vec![7; n], 5_000))
    }
}

#[test]
fn a_stream_longer_than_announced_is_cut_while_it_arrives_not_after() {
    let mut files = Files::new();
    // 5 000 bytes announced
    files.insert("chara/equipment/e9003/texture/v01_c0101e9003_top_d.tex".into(), blob(7, 5_000, &[]));
    let roots: Vec<String> = files.keys().cloned().collect();
    let m = build_manifest("{}".into(), &roots, &files, &|_, _| Vec::new(), &Limits::default()).unwrap().manifest;
    let mut t = Flood { served: 0, reads: 0 };
    let mut cache = LruCache::open(MemStore::default(), 1 << 30);
    // chunks of 1 000 bytes: the read that would cross 5 000 is the 6th, the one that is cut
    let mut d = Downloader::new(m.clone()).with_chunk(1_000);
    let end = run_down(&mut d, &mut t, &mut cache);
    assert_eq!(end, TransferState::Failed);
    let v = d.violation().expect("the overrun is a violation").clone();
    assert_eq!(v.reason, Reason::LargerThanAnnounced);
    assert!(v.reason.malicious());
    assert!(cache.is_empty(), "not one byte of it is kept");
    assert!(t.reads <= 6, "the stream was cut at the first read over, not read to the end: {} reads", t.reads);
    assert!(t.served <= 5_000 + 1024 + 1_000, "served {} for 5 000 announced", t.served);
    let mut ledger = Ledger::new(Policy::default());
    let who = Identity::derive(b"server salt", &[b"installation id"]);
    assert!(ledger.report(who, &v, Some(m.files[0].sha256), 1).banned_until.is_some(), "ban at once");
}

#[test]
fn a_renamed_executable_is_shot_flagged_and_banned_at_the_first_offence() {
    let srv = MemServer::new(ServerConfig::default());
    let mut pe = b"MZ\x90\0\x03".to_vec();
    pe.resize(4_000, 0);
    let mut files = Files::new();
    files.insert("chara/equipment/e9002/texture/v01_c0101e9002_top_d.tex".into(), pe);
    let roots: Vec<String> = files.keys().cloned().collect();
    let m = build_manifest("{}".into(), &roots, &files, &|_, _| Vec::new(), &Limits::default()).unwrap().manifest;

    // the server (magic of `tex` is open) stores it; the receiving client refuses it before use
    let mut ta = MemTransport::new(&srv, 1);
    run_up(&mut Uploader::new(m.clone()), &mut ta, &files);
    let mut cc = LruCache::open(MemStore::default(), 1 << 30);
    let mut tc = MemTransport::new(&srv, 3);
    let mut dc = Downloader::new(m.clone());
    assert_eq!(run_down(&mut dc, &mut tc, &mut cc), TransferState::Failed);
    let v = dc.violation().expect("a violation is reported").clone();
    assert_eq!(v.reason, Reason::Executable);
    assert!(cc.is_empty(), "nothing hostile enters the cache");

    let mut ledger = Ledger::new(Policy::default());
    let who = Identity::derive(b"server salt", &[b"installation id", b"session token"]);
    let s = ledger.report(who, &v, Some(m.files[0].sha256), 100);
    assert!(s.shoot && s.banned_until.is_some() && s.flag.reason == Reason::Executable);
    assert!(ledger.is_banned(&who, 101));
}
