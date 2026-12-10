//! The third rank of the resolution of a shared look: the packs, then the installed game, then the share (the server's cache of
//! deposited files). The sender deposits nothing at the announcement; a receiver that cannot find a file at home asks for exactly
//! that file, and only it is deposited (docs/tech/skin-share.md section 16).

use std::collections::{BTreeMap, BTreeSet};
use xivsim_skinshare::memserver::{MemServer, MemTransport, ServerConfig};
use xivsim_skinshare::resolve::{resolve, Layer};
use xivsim_skinshare::{build_manifest, Downloader, Hash, Limits, LruCache, Manifest, MemStore, TransferState, Uploader};

type Files = BTreeMap<String, Vec<u8>>;

fn blob(tag: u8, len: usize, magic: &[u8]) -> Vec<u8> {
    let mut v = vec![tag; len];
    v[..magic.len()].copy_from_slice(magic);
    v
}

fn look() -> (Files, Manifest) {
    let mut f = Files::new();
    f.insert("chara/equipment/e9001/model/c0101e9001_top.mdl".into(), blob(4, 3_000, &[6, 0, 0, 1]));
    f.insert("chara/equipment/e9001/texture/v01_c0101e9001_top_d.tex".into(), blob(5, 40_000, &[]));
    f.insert("chara/equipment/e9001/texture/v01_c0101e9001_top_n.tex".into(), blob(6, 30_000, &[]));
    f.insert("chara/equipment/e9001/material/v0001/mt_c0101e9001_top_a.mtrl".into(), blob(7, 900, &[0, 0, 3, 1]));
    f.insert("chara/xls/charadb/faceskeletontemplate.est".into(), blob(2, 2_000, &[]));
    let roots: Vec<String> = f.keys().cloned().collect();
    let m = build_manifest("{}".into(), &roots, &f, &|_, _| Vec::new(), &Limits::default()).unwrap().manifest;
    (f, m)
}

fn finish(d: &mut Downloader, t: &mut MemTransport, c: &mut LruCache<MemStore>) -> TransferState {
    for _ in 0..500 {
        let s = d.step(t, c, 5).state;
        if matches!(s, TransferState::Done | TransferState::Failed | TransferState::Paused | TransferState::Waiting) {
            return s;
        }
    }
    panic!("download does not end");
}

/// The sender's deposit for a request: everything of the manifest EXCEPT what was not asked for (how the app builds its `skip`).
fn deposit(m: &Manifest, files: &Files, t: &mut MemTransport, asked: &[Hash]) {
    let skip: BTreeSet<Hash> = m.blobs().into_keys().filter(|h| !asked.contains(h)).collect();
    let mut u = Uploader::new(m.clone()).with_sourced(skip);
    for _ in 0..200 {
        if u.step(t, files).state == TransferState::Done {
            return;
        }
    }
    panic!("deposit does not end");
}

#[test]
fn the_order_is_pack_then_game_then_share() {
    let (files, m) = look();
    let est = "chara/xls/charadb/faceskeletontemplate.est";
    let tex = "chara/equipment/e9001/texture/v01_c0101e9001_top_d.tex";
    // the pack holds the table, the game holds the table AND the texture, a third file is nowhere
    let mut pack = Files::new();
    pack.insert(est.into(), files[est].clone());
    let mut game = Files::new();
    game.insert(est.into(), files[est].clone());
    game.insert(tex.into(), files[tex].clone());
    let layers = [Layer { label: "pack", src: &pack }, Layer { label: "game", src: &game }];
    let mut cache = LruCache::open(MemStore::default(), 1 << 30);
    let r = resolve(&m, &layers, &cache);
    assert_eq!(r.local[&Hash::of(&files[est])], 0, "pack first");
    assert_eq!(r.local[&Hash::of(&files[tex])], 1, "game second");
    assert_eq!(r.remote.len(), 3, "the rest is for the share");
    // the share is the last rank: once a file is in the local cache it is not asked again
    let model = &files["chara/equipment/e9001/model/c0101e9001_top.mdl"];
    cache.put(&Hash::of(model), model, 1).unwrap();
    let r = resolve(&m, &layers, &cache);
    assert_eq!(r.remote.len(), 2);
    assert!(r.cached.contains(&Hash::of(model)));
}

/// The browser has no synchronous read of the mounted pack: the same ranks, with the pack probed asynchronously (no installed game).
#[test]
fn a_file_in_the_mounted_pack_is_neither_asked_nor_downloaded_in_the_browser() {
    use xivsim_skinshare::resolve::{resolve_with, Probe};
    let srv = MemServer::new(ServerConfig::default());
    let (files, m) = look();
    let est = "chara/xls/charadb/faceskeletontemplate.est";
    let tex = "chara/equipment/e9001/texture/v01_c0101e9001_top_d.tex";
    let mdl = "chara/equipment/e9001/model/c0101e9001_top.mdl";
    // the mounted pack holds two files; the texture is there too but with other bytes: it must still come from the share
    let mut pack = Files::new();
    pack.insert(est.into(), files[est].clone());
    pack.insert(mdl.into(), files[mdl].clone());
    pack.insert(tex.into(), vec![9; files[tex].len()]);
    let mut probe = Probe::new(&m, 0);
    while let Some(w) = probe.wanted().cloned() {
        probe.offer(pack.get(&w.path).map(|b| b.as_slice()));
    }
    let mut c = LruCache::open(MemStore::default(), 1 << 30);
    let r = resolve_with(&m, &[], &c, &probe);
    assert_eq!(r.local.len(), 2);
    assert_eq!(r.remote.len(), 3);
    // the sender deposits only what the receiver asked for
    let mut ta = MemTransport::new(&srv, 1);
    let mut t = MemTransport::new(&srv, 2);
    let mut d = Downloader::new(m.clone()).with_local(r.at_home());
    assert_eq!(finish(&mut d, &mut t, &mut c), TransferState::Waiting);
    let asked = d.progress().unavailable.clone();
    assert_eq!(asked.len(), 3);
    assert!(!asked.contains(&Hash::of(&files[est])) && !asked.contains(&Hash::of(&files[mdl])), "a file of the pack is never asked for");
    deposit(&m, &files, &mut ta, &asked);
    assert_eq!(srv.borrow().stats.puts, 3, "only the three missing files are deposited");
    assert_eq!(finish(&mut d, &mut t, &mut c), TransferState::Done);
    assert_eq!(srv.borrow().stats.gets, 3, "and only those are downloaded");
    assert!(!c.contains(&Hash::of(&files[est])) && !c.contains(&Hash::of(&files[mdl])));
}

#[test]
fn nothing_is_deposited_for_a_receiver_that_has_the_game_or_the_pack_and_only_what_is_missing_otherwise() {
    let srv = MemServer::new(ServerConfig::default());
    let (files, m) = look();

    // the sender announced and deposited nothing
    assert_eq!(srv.borrow().stats.puts, 0);

    // B owns the game: no request at all, nothing deposited
    let mut cb = LruCache::open(MemStore::default(), 1 << 30);
    let layers = [Layer { label: "game", src: &files }];
    let rb = resolve(&m, &layers, &cb);
    let mut tb = MemTransport::new(&srv, 2);
    let mut db = Downloader::new(m.clone()).with_local(rb.at_home());
    assert_eq!(finish(&mut db, &mut tb, &mut cb), TransferState::Done);
    assert_eq!((srv.borrow().stats.puts, srv.borrow().stats.plans, srv.borrow().stats.gets), (0, 0, 0));

    // C has the packs' table and the game's textures, not the model nor the material: the server has nothing, the receiver says what it lacks
    let est = "chara/xls/charadb/faceskeletontemplate.est";
    let mut have = Files::new();
    for p in [est, "chara/equipment/e9001/texture/v01_c0101e9001_top_d.tex", "chara/equipment/e9001/texture/v01_c0101e9001_top_n.tex"] {
        have.insert(p.into(), files[p].clone());
    }
    let mut cc = LruCache::open(MemStore::default(), 1 << 30);
    let layers = [Layer { label: "game", src: &have }];
    let rc = resolve(&m, &layers, &cc);
    assert_eq!(rc.remote.len(), 2);
    let mut tc = MemTransport::new(&srv, 3);
    let mut dc = Downloader::new(m.clone()).with_local(rc.at_home());
    assert_eq!(finish(&mut dc, &mut tc, &mut cc), TransferState::Waiting, "the share has nothing yet: the look waits, the default character stays");
    let asked = dc.progress().unavailable.clone();
    assert_eq!(asked.len(), 2);
    assert!(asked.iter().all(|h| rc.remote.contains(h)));

    // the sender gets the `Resend` and deposits those two files and no other
    let mut ta = MemTransport::new(&srv, 1);
    deposit(&m, &files, &mut ta, &asked);
    assert_eq!(srv.borrow().stats.puts, 2);
    assert_eq!(finish(&mut dc, &mut tc, &mut cc), TransferState::Done);
    for f in &m.files {
        let got = dc.read(&mut cc, &f.path, 9).or_else(|| have.get(&f.path).cloned()).unwrap();
        assert_eq!(got, files[&f.path]);
    }

    // a later receiver without anything gets the two deposited files from the share and asks for the other three: the deposit is by hash
    let mut cd = LruCache::open(MemStore::default(), 1 << 30);
    let empty = Files::new();
    let layers = [Layer { label: "game", src: &empty }];
    let rd = resolve(&m, &layers, &cd);
    let mut td = MemTransport::new(&srv, 4);
    let mut dd = Downloader::new(m.clone()).with_local(rd.at_home());
    assert_eq!(finish(&mut dd, &mut td, &mut cd), TransferState::Waiting);
    assert_eq!(dd.progress().unavailable.len(), 3);
    deposit(&m, &files, &mut ta, &dd.progress().unavailable.clone());
    assert_eq!(srv.borrow().stats.puts, 5, "five files in all, each deposited once");
    assert_eq!(finish(&mut dd, &mut td, &mut cd), TransferState::Done);
}

#[test]
fn a_deposited_file_that_was_altered_is_refused_by_hash_and_the_look_is_abandoned() {
    let srv = MemServer::new(ServerConfig::default());
    let (files, m) = look();
    let mut ta = MemTransport::new(&srv, 1);
    let all: Vec<Hash> = m.blobs().into_keys().collect();
    deposit(&m, &files, &mut ta, &all);
    // the stored copy of one file is altered (a bad server, a bad disk)
    let victim = Hash::of(&files["chara/equipment/e9001/texture/v01_c0101e9001_top_d.tex"]);
    srv.borrow_mut().corrupt(&victim);
    let mut c = LruCache::open(MemStore::default(), 1 << 30);
    let empty = Files::new();
    let r = resolve(&m, &[Layer { label: "game", src: &empty }], &c);
    let mut t = MemTransport::new(&srv, 3);
    let mut d = Downloader::new(m.clone()).with_local(r.at_home());
    let mut last = TransferState::Planning;
    for _ in 0..40 {
        last = finish(&mut d, &mut t, &mut c);
        if last == TransferState::Failed {
            break;
        }
    }
    assert_eq!(last, TransferState::Failed);
    assert!(d.progress().error.is_some());
    assert!(!c.contains(&victim), "an altered file never enters the local cache");
}
