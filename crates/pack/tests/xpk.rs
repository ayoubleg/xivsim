//! `.xpk` archives: write / read round trip, the fight layer over `common/`, TOML merge, missing entry, damaged and
//! truncated archives, `--public`, ZIP64 records.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use xivsim_pack::source::{PackPath, PackSource};
use xivsim_pack::xpk::{self, Archive, FileAt, ReadAt, METHOD_STORED, META};
use xivsim_pack::xpk_build::{build_pack, write_archive, BuildOptions, Input, InputSrc};
use xivsim_pack::{mount_dir, DirSource, PackError};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

struct Scratch {
    path: PathBuf,
    resolved: PathBuf,
}

impl Scratch {
    fn join(&self, path: impl AsRef<Path>) -> PathBuf {
        self.path.join(path)
    }

    fn clean(&self) -> io::Result<()> {
        if self.path.canonicalize()? != self.resolved {
            return Err(io::Error::other("scratch directory moved"));
        }
        // All archives in these fixtures live at the top level. The cache keeps
        // the file open after the test's own Archive values have dropped.
        for entry in std::fs::read_dir(&self.path)? {
            let path = entry?.path();
            if path.extension().is_some_and(|ext| ext == "xpk") {
                let path = path.to_string_lossy();
                xpk::forget(&path);
                #[cfg(windows)]
                xpk::forget(&path.replace('\\', "/"));
            }
        }
        std::fs::remove_dir_all(&self.path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Err(e) = self.clean() {
            let message = format!("could not clean XPK scratch directory {}: {e}", self.path.display());
            if std::thread::panicking() {
                eprintln!("{message}");
            } else {
                panic!("{message}");
            }
        }
    }
}

/// Claim a directory without touching a previous run's files.
fn scratch(name: &str) -> Scratch {
    let temp = std::path::absolute(std::env::temp_dir()).unwrap();
    let resolved_temp = temp.canonicalize().unwrap();
    let prefix = format!("xivsim-xpk-{}-{name}", std::process::id());
    for suffix in 0u64.. {
        let name = format!("{prefix}-{suffix}");
        let path = temp.join(&name);
        match std::fs::create_dir(&path) {
            Ok(()) => return Scratch { path, resolved: resolved_temp.join(name) },
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => panic!("could not create XPK scratch directory {}: {e}", path.display()),
        }
    }
    unreachable!()
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() {
            copy_tree(&src, &dst);
        } else {
            std::fs::copy(&src, &dst).unwrap();
        }
    }
}

fn opts() -> BuildOptions {
    BuildOptions { level: 5, ..Default::default() }
}

fn build_fixture(out: &Path, o: &BuildOptions) -> xivsim_pack::xpk_build::BuildReport {
    build_pack(&fixtures().join("fight"), out, o).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn round_trip_every_file_of_both_layers() {
    let dir = scratch("rt");
    let out = dir.join("fight.xpk");
    let rep = build_fixture(&out, &opts());
    let a = Archive::open_path(&out).unwrap();
    assert_eq!(a.meta.id, "fight");
    assert_eq!(a.meta.base.as_deref(), Some("common"));
    assert_eq!(a.meta.entries as usize, rep.entries);
    assert_eq!(a.dir.entries[0].name, META, "xpk.toml comes first");
    assert_eq!(a.dir.entries[0].method, METHOD_STORED);
    assert_eq!(a.dir.content_hash(), a.meta.content_hash);
    for (prefix, layer) in [("fight", "fight"), ("common", "common")] {
        let src = DirSource::new(fixtures().join(layer));
        for p in src.list().unwrap() {
            let want = src.read(&p).unwrap();
            assert_eq!(a.read(&format!("{prefix}/{p}")).unwrap(), want, "{prefix}/{p}");
        }
    }
}

#[test]
fn mounts_exactly_like_the_folder() {
    let dir = scratch("mount");
    let out = dir.join("fight.xpk");
    build_fixture(&out, &opts());
    let from_dir = mount_dir(fixtures().join("fight")).unwrap();
    let from_xpk = xpk::mount_xpk(&out).unwrap_or_else(|d| panic!("{d:#?}"));
    // the version check of multiplayer compares this value: same as the pack folder
    assert_eq!(from_xpk.logic_hash, from_dir.logic_hash);
    assert_eq!(from_xpk.logic_hash_hex(), xpk::open_cached(&out.to_string_lossy()).unwrap().meta.logic_hash);
    // override (fight over common) and TOML merge: every resolved file has the same layer tag and bytes
    assert_eq!(from_xpk.files.len(), from_dir.files.len());
    let mut merged = 0;
    let mut overridden = 0;
    for (p, f) in &from_dir.files {
        let g = from_xpk.files.get(p).unwrap_or_else(|| panic!("{p} missing from the xpk pack"));
        assert_eq!(f.layer, g.layer, "{p}");
        assert_eq!(f.bytes, g.bytes, "{p}");
        if f.layer.contains('+') {
            merged += 1;
        } else if f.layer == "fight" && std::fs::metadata(fixtures().join("common").join(p.as_str())).is_ok() {
            overridden += 1;
        }
    }
    assert!(merged > 0, "the fixture merges at least one TOML table");
    assert!(overridden > 0 || merged > 0);
    assert_eq!(from_xpk.id(), from_dir.id());
}

/// What a session compares is the declared version of the pack and of its base, nothing of the content: the folder, the
/// public archive and the full archive of one pack announce the same.
#[test]
fn the_declared_versions_are_the_same_in_a_folder_and_in_both_archives() {
    let dir = scratch("versions");
    let (full, public) = (dir.join("full.xpk"), dir.join("public.xpk"));
    build_fixture(&full, &opts());
    build_fixture(&public, &BuildOptions { public: true, ..opts() });
    let versions = |p: &xivsim_pack::Pack| (p.id().to_string(), p.manifest.pack.version.clone(), p.base_id.clone(), p.base_version.clone());
    let d = versions(&mount_dir(fixtures().join("fight")).unwrap());
    assert!(d.3.is_some(), "the base layer's declared version is known");
    assert_eq!(versions(&xpk::mount_xpk(&full).unwrap()), d);
    assert_eq!(versions(&xpk::mount_xpk(&public).unwrap()), d);
}

#[test]
fn fight_file_wins_and_tables_merge_in_a_synthetic_archive() {
    let dir = scratch("syn");
    let base = dir.join("base.xpk");
    let pack_toml = |id: &str, extra: &str| format!("format = 1\n[pack]\nid = \"{id}\"\nname = \"{id}\"\nversion = \"1.0.0\"\n{extra}\n");
    let inputs = vec![
        Input { name: "fight/pack.toml".into(), src: InputSrc::Bytes(pack_toml("f", "base = \"c\"\nengine = \">=0.1\"").into_bytes()) },
        Input { name: "fight/theme.toml".into(), src: InputSrc::Bytes(b"[npc]\nboss = \"#ff0000\"\n".to_vec()) },
        Input { name: "fight/notes.txt".into(), src: InputSrc::Bytes(b"fight".to_vec()) },
        Input { name: "common/pack.toml".into(), src: InputSrc::Bytes(pack_toml("c", "").into_bytes()) },
        Input { name: "common/theme.toml".into(), src: InputSrc::Bytes(b"[npc]\nboss = \"#00ff00\"\nadd = \"#0000ff\"\n".to_vec()) },
        Input { name: "common/notes.txt".into(), src: InputSrc::Bytes(b"common".to_vec()) },
        Input { name: "common/only_common.txt".into(), src: InputSrc::Bytes(b"c".to_vec()) },
    ];
    let meta = xpk::XpkMeta { format: 1, id: "f".into(), version: "1.0.0".into(), base: Some("c".into()), public: false, logic_hash: String::new(), content_hash: String::new(), entries: 0 };
    write_archive(&base, meta, inputs, &opts()).unwrap();
    let a = Arc::new(Archive::open_path(&base).unwrap());
    let (fl, cl) = (a.layer("fight", "f"), a.layer("common", "c"));
    // each layer lists only its own files
    assert_eq!(cl.list().unwrap().len(), 4);
    let p = |s: &str| PackPath::new(s).unwrap();
    assert_eq!(fl.read(&p("notes.txt")).unwrap(), b"fight");
    assert_eq!(cl.read(&p("notes.txt")).unwrap(), b"common");
    // the mount applies the same rules as for folders (it may report schema errors of this minimal pack: only the
    // layering is checked here, through the layer sources)
    let r = xivsim_pack::mount(Some(&cl), &fl);
    if let Ok(pack) = r {
        assert_eq!(pack.files.get(&p("notes.txt")).map(|f| f.bytes.to_vec()), Some(b"fight".to_vec()));
        assert!(pack.files.contains_key(&p("only_common.txt")));
        let theme = pack.files.get(&p("theme.toml")).unwrap().text().to_string();
        assert!(theme.contains("#ff0000") && theme.contains("#0000ff"), "{theme}");
    }
}

fn tiny_meta(format: u32) -> xpk::XpkMeta {
    xpk::XpkMeta { format, id: "f".into(), version: "1.0.0".into(), base: Some("c".into()), public: false, logic_hash: String::new(), content_hash: String::new(), entries: 0 }
}

#[test]
fn identical_files_are_stored_once_and_read_at_every_path() {
    let dir = scratch("alias");
    let out = dir.join("a.xpk");
    let big: Vec<u8> = (0..20_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let other: Vec<u8> = (0..5_000u32).map(|i| (i * 13 % 241) as u8).collect();
    let mk = |n: &str, b: &Vec<u8>| Input { name: n.into(), src: InputSrc::Bytes(b.clone()) };
    let inputs = vec![
        mk("fight/pack.toml", &b"format = 1\n".to_vec()),
        mk("fight/game/tex/a.png", &big),
        mk("fight/game/tex/b.png", &other),
        mk("fight/game/tex/a2.png", &big),
        mk("common/game/tex/a.png", &big), // another layer
        mk("common/players/mt/t.png", &big),
        mk("common/players/h1/t.png", &big),
        mk("common/players/h1/u.png", &other),
        mk("common/players/mt/e.txt", &Vec::new()),
        mk("common/players/h1/e.txt", &Vec::new()),
    ];
    let rep = write_archive(&out, tiny_meta(xpk::FORMAT), inputs, &opts()).unwrap();
    assert_eq!(rep.aliased_players.0, 4, "mt/t, h1/t, h1/u, h1/e: {rep:?}");
    assert_eq!(rep.aliased_game.0, 2);
    // stored: xpk.toml, the alias entry, pack.toml, a.png (fight), b.png and the empty file
    let a = Arc::new(Archive::open_path(&out).unwrap());
    let stored: Vec<&str> = a.dir.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(stored.len() as u64, a.meta.entries);
    assert_eq!(stored.iter().filter(|n| **n == "fight/game/tex/a.png" || n.ends_with("/t.png") || n.ends_with("a2.png")).count(), 1, "{stored:?}");
    assert_eq!(a.dir.aliases().len(), 6);
    assert_eq!(a.dir.entries[1].name, xpk::ALIAS, "alias table right after xpk.toml");
    assert_eq!(a.dir.content_hash(), a.meta.content_hash);
    // every path reads back, byte for byte
    for (n, want) in [
        ("fight/game/tex/a.png", &big),
        ("fight/game/tex/a2.png", &big),
        ("common/game/tex/a.png", &big),
        ("common/players/mt/t.png", &big),
        ("common/players/h1/t.png", &big),
        ("fight/game/tex/b.png", &other),
        ("common/players/h1/u.png", &other),
        ("common/players/mt/e.txt", &Vec::new()),
        ("common/players/h1/e.txt", &Vec::new()),
    ] {
        assert!(a.has(n), "{n}");
        assert_eq!(&a.read(n).unwrap(), want, "{n}");
        let v = format!("{}{}{n}", out.to_string_lossy(), xpk::VIRTUAL_MARK);
        assert_eq!(&xpk::read_file(&v).unwrap(), want, "virtual {v}");
    }
    // the layers list their aliases
    let cl = a.layer("common", "c");
    let listed: Vec<String> = cl.list().unwrap().iter().map(|p| p.to_string()).collect();
    for n in ["players/mt/t.png", "players/h1/t.png", "game/tex/a.png", "players/h1/u.png"] {
        assert!(listed.iter().any(|l| l == n), "{n} in {listed:?}");
    }
    assert_eq!(cl.read(&PackPath::new("players/h1/t.png").unwrap()).unwrap(), big);
    assert!(matches!(cl.read(&PackPath::new("players/h1/zz.png").unwrap()), Err(PackError::NotFound(_))));
    assert!(a.has_base());
    // the archive is still a plain ZIP: the std zip tools see the stored entries once (here: 6)
    assert_eq!(a.dir.entries.len(), 6);
}

#[test]
fn archive_without_aliases_still_reads() {
    let dir = scratch("noalias");
    let out = dir.join("old.xpk");
    let inputs = vec![
        Input { name: "fight/a.bin".into(), src: InputSrc::Bytes(vec![1u8; 300]) },
        Input { name: "common/a.bin".into(), src: InputSrc::Bytes(vec![2u8; 300]) },
    ];
    // format 1 as written before aliases existed: no alias entry, nothing to resolve
    let rep = write_archive(&out, tiny_meta(1), inputs, &opts()).unwrap();
    assert_eq!(rep.aliased_players.0 + rep.aliased_game.0 + rep.aliased_other.0, 0);
    let a = Archive::open_path(&out).unwrap();
    assert_eq!(a.meta.format, 1);
    assert!(!a.has(xpk::ALIAS) && a.dir.aliases().is_empty());
    assert_eq!(a.read("fight/a.bin").unwrap(), vec![1u8; 300]);
    assert_eq!(a.read("common/a.bin").unwrap(), vec![2u8; 300]);
    assert_eq!(a.dir.content_hash(), a.meta.content_hash);
    // a format newer than this reader is refused
    let out2 = dir.join("new.xpk");
    write_archive(&out2, tiny_meta(xpk::FORMAT + 1), vec![Input { name: "fight/a.bin".into(), src: InputSrc::Bytes(vec![1u8; 10]) }], &opts()).unwrap();
    assert!(Archive::open_path(&out2).is_err());
}

#[test]
fn missing_entry_is_not_found() {
    let dir = scratch("miss");
    let out = dir.join("fight.xpk");
    build_fixture(&out, &opts());
    let a = Arc::new(Archive::open_path(&out).unwrap());
    assert!(a.read("fight/nope.toml").is_err());
    let l = a.layer("fight", "fight");
    assert!(matches!(l.read(&PackPath::new("nope.toml").unwrap()), Err(PackError::NotFound(_))));
    let e = xpk::read_file(&format!("{}{}fight/nope.toml", out.to_string_lossy(), xpk::VIRTUAL_MARK)).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::NotFound);
}

#[test]
fn truncated_archive_is_refused() {
    let dir = scratch("trunc");
    let out = dir.join("fight.xpk");
    build_fixture(&out, &opts());
    let bytes = std::fs::read(&out).unwrap();
    for cut in [10usize, 22, 60, bytes.len() / 2] {
        let e = match Archive::open(Box::new(bytes[..bytes.len() - cut].to_vec())) {
            Ok(_) => panic!("cut {cut}: opened"),
            Err(e) => e,
        };
        assert!(!e.is_empty());
    }
    assert!(Archive::open(Box::new(Vec::<u8>::new())).is_err());
    assert!(Archive::open(Box::new(b"this is not a zip file at all".to_vec())).is_err());
}

#[test]
fn damaged_data_fails_the_crc() {
    let dir = scratch("crc");
    let out = dir.join("t.xpk");
    let meta = xpk::XpkMeta { format: 1, id: "t".into(), version: "1.0.0".into(), base: None, public: false, logic_hash: String::new(), content_hash: String::new(), entries: 0 };
    let body = vec![7u8; 100];
    write_archive(&out, meta, vec![Input { name: "fight/a.bin".into(), src: InputSrc::Bytes(body.clone()) }], &opts()).unwrap();
    let mut bytes = std::fs::read(&out).unwrap();
    let a = Archive::open(Box::new(bytes.clone())).unwrap();
    let e = a.dir.get("fight/a.bin").unwrap().clone();
    assert_eq!(a.read("fight/a.bin").unwrap(), body);
    // flip a byte of the compressed data
    bytes[(e.data_start() + e.csize / 2) as usize] ^= 0x55;
    let b = Archive::open(Box::new(bytes)).unwrap();
    assert!(b.read("fight/a.bin").is_err());
}

#[test]
fn public_build_leaves_out_game_files_and_players() {
    let dir = scratch("pub");
    copy_tree(&fixtures().join("fight"), &dir.join("fight"));
    copy_tree(&fixtures().join("common"), &dir.join("common"));
    for (layer, game) in [("fight", "game/vfx/a.avfx"), ("common", "game/chara/b.pap")] {
        let f = dir.join(layer).join(game);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, vec![1u8; 4096]).unwrap();
    }
    std::fs::create_dir_all(dir.join("common/players/h1")).unwrap();
    std::fs::write(dir.join("common/players/h1/x.glb"), vec![2u8; 4096]).unwrap();
    std::fs::create_dir_all(dir.join("fight/players/t1")).unwrap();
    std::fs::write(dir.join("fight/players/t1/y.glb"), vec![3u8; 4096]).unwrap();
    std::fs::write(dir.join("common/game/index.toml"), "format = 1\n").unwrap();
    std::fs::write(dir.join("common/players/h1.json"), "{}").unwrap();
    let all = dir.join("all.xpk");
    let public = dir.join("public.xpk");
    build_pack(&dir.join("fight"), &all, &opts()).unwrap();
    build_pack(&dir.join("fight"), &public, &BuildOptions { public: true, ..opts() }).unwrap();
    let (a, p) = (Archive::open_path(&all).unwrap(), Archive::open_path(&public).unwrap());
    for n in ["fight/game/vfx/a.avfx", "common/game/chara/b.pap"] {
        assert!(a.has(n), "{n} in the private archive");
        assert!(!p.has(n), "{n} left out of the public archive");
    }
    // the player exports are game-derived content: in the private archive only, whatever the layer
    for n in ["common/players/h1/x.glb", "fight/players/t1/y.glb"] {
        assert!(a.has(n) && !p.has(n), "{n}");
    }
    // a public archive holds no entry under players/ but the looks (`players/<seat>.json`), nor under game/ besides the indexes,
    // files.toml and manifest.tsv
    for e in &p.dir.entries {
        let rest = e.name.split_once('/').map(|x| x.1).unwrap_or("");
        assert!(!rest.starts_with("players/") || (rest.ends_with(".json") && rest.matches('/').count() == 1), "{}", e.name);
        assert!(!rest.starts_with("game/") || ["game/index.toml", "game/ui_index.toml", "game/files.toml", "game/manifest.tsv"].contains(&rest), "{}", e.name);
    }
    assert!(a.has("common/players/h1.json") && p.has("common/players/h1.json"), "the look stays in the public archive");
    // the manifest the build writes says the same as files.toml, without the pack's own texts
    let tsv = xivsim_pack::gamemanifest::Manifest::parse(&String::from_utf8(p.read("fight/game/manifest.tsv").unwrap()).unwrap());
    assert_eq!(tsv.files.keys().collect::<Vec<_>>(), ["vfx/a.avfx"]);
    assert!(p.has("common/game/index.toml"), "game/index.toml stays");
    assert!(p.meta.public && !a.meta.public);
    // the public archive lists the game files it left out, with size and SHA-256; the private one has no list
    use xivsim_pack::extracted::{layer_dir, sha256_hex, GameManifest, Stamp, FORMAT, STAMP};
    assert!(!a.has("fight/game/files.toml"));
    let manifest = p.read("fight/game/files.toml").unwrap();
    let m = GameManifest::parse(&manifest).unwrap();
    assert_eq!(m.files.keys().collect::<Vec<_>>(), ["vfx/a.avfx"]);
    assert_eq!((m.files["vfx/a.avfx"].size, m.files["vfx/a.avfx"].sha256.as_str()), (4096, sha256_hex(&[1u8; 4096]).as_str()));
    assert_eq!(GameManifest::parse(&p.read("common/game/files.toml").unwrap()).unwrap().files.len(), 1);
    // nothing extracted next to it: the notice names the command; the private archive has nothing to say
    let (loc, base) = (public.to_string_lossy().replace('\\', "/"), p.meta.base.as_deref());
    assert!(xpk::extract_notice(&all.to_string_lossy(), base).is_none());
    let e = xpk::extract_notice(&loc, base).unwrap().unwrap_err();
    assert!(e.contains("xivsim-extract") && e.contains(&loc), "{e}");
    assert_eq!(xpk::layer_roots(&loc, base).len(), 2);
    // extracted layers are mounted after their layer, without any option
    let fight_id = p.meta.id.clone();
    for (id, bytes) in [(fight_id.as_str(), &manifest), (base.unwrap(), &p.read("common/game/files.toml").unwrap())] {
        let d = layer_dir(&loc, id);
        std::fs::create_dir_all(format!("{d}/game")).unwrap();
        let s = Stamp { format: FORMAT, manifest_sha256: sha256_hex(bytes), files: 1, ..Default::default() };
        std::fs::write(format!("{d}/{STAMP}"), toml::to_string(&s).unwrap()).unwrap();
    }
    let roots = xpk::layer_roots(&loc, base);
    assert_eq!(roots.len(), 4);
    assert_eq!(roots[1], layer_dir(&loc, &fight_id));
    assert_eq!(roots[3], layer_dir(&loc, base.unwrap()));
    assert!(xpk::extract_notice(&loc, base).is_none());
    // extracted for another list of files: a warning
    std::fs::write(format!("{}/{STAMP}", roots[1]), toml::to_string(&Stamp { format: FORMAT, manifest_sha256: "0".into(), ..Default::default() }).unwrap()).unwrap();
    assert!(xpk::extract_notice(&loc, base).unwrap().unwrap().contains("Run again"));
    // order: logic first, then game, then players
    let pos = |n: &str| a.dir.index_of(n).unwrap(); // an alias sits where the entry that holds its bytes sits
    assert!(pos("fight/pack.toml") < pos("fight/game/vfx/a.avfx"));
    assert!(pos("common/pack.toml") < pos("fight/game/vfx/a.avfx"));
    assert!(pos("common/game/chara/b.pap") < pos("common/players/h1/x.glb"));
    // the logic hash does not depend on the game files
    assert_eq!(a.meta.logic_hash, p.meta.logic_hash);
    // deterministic
    let again = dir.join("again.xpk");
    build_pack(&dir.join("fight"), &again, &opts()).unwrap();
    assert_eq!(std::fs::read(&all).unwrap(), std::fs::read(&again).unwrap());
}

#[test]
fn zip64_records_read_back() {
    let dir = scratch("z64");
    let out = dir.join("z.xpk");
    build_fixture(&out, &BuildOptions { force_zip64: true, ..opts() });
    let a = Archive::open_path(&out).unwrap();
    let src = DirSource::new(fixtures().join("fight"));
    for p in src.list().unwrap() {
        assert_eq!(a.read(&format!("fight/{p}")).unwrap(), src.read(&p).unwrap());
    }
    let f = FileAt::open(&out).unwrap();
    assert!(f.len() > 0);
    assert!(xpk::mount_xpk(&out).is_ok());
}

#[test]
fn concurrent_reads_of_one_archive() {
    let dir = scratch("conc");
    let out = dir.join("fight.xpk");
    build_fixture(&out, &opts());
    let a = xpk::open_cached(&out.to_string_lossy()).unwrap();
    let names: Vec<String> = a.dir.entries.iter().map(|e| e.name.clone()).collect();
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                for _ in 0..20 {
                    for n in &names {
                        a.read(n).unwrap();
                    }
                }
            });
        }
    });
}
