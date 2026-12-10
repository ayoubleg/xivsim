//! The private `chara_8.0` pack against the benchmark it was made from (docs/tech/npc-re/chara-8.0.md, section "Pack chara_8.0").
//! Needs `XIVSIM_GAME_DIR` (the installed game), `XIVSIM_BENCH_DIR` (the benchmark, read only) and `XIVSIM_PACK_DIR` (the pack's `game`
//! folder); each test returns at once without them. Nothing is written.

use std::path::{Path, PathBuf};

use xivsim_extract::overlay::Overlay;
use xivsim_extract::sqpack::{ReadError, SqPack};
use xivsim_xivformats::creator::Creator;
use xivsim_xivformats::excel::Language;
use xivsim_xivformats::source::{GameSource, Layered};
use xivsim_xivformats::FormatError;

struct Arch(SqPack);
struct Ov(Overlay);

fn conv(p: &str, e: ReadError) -> FormatError {
    match e {
        ReadError::NotFound => FormatError::NotFound(p.to_string()),
        e => FormatError::Io { path: p.to_string(), message: e.to_string() },
    }
}

impl GameSource for Arch {
    fn read(&self, p: &str) -> xivsim_xivformats::Result<Vec<u8>> {
        self.0.read(p).map_err(|e| conv(p, e))
    }
    fn exists(&self, p: &str) -> bool {
        self.0.exists(p)
    }
}

impl GameSource for Ov {
    fn read(&self, p: &str) -> xivsim_xivformats::Result<Vec<u8>> {
        self.0.read(p).map_err(|e| conv(p, e))
    }
    fn exists(&self, p: &str) -> bool {
        self.0.exists(p)
    }
}

fn var(n: &str) -> Option<PathBuf> {
    std::env::var_os(n).filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn game() -> Option<SqPack> {
    let root = xivsim_extract::locate::game_dir(&var("XIVSIM_GAME_DIR")?)?;
    Some(SqPack::open(&root.join("sqpack")))
}

/// (benchmark overlay, pack overlay), both opened as the sim does.
fn overlays() -> Option<(Overlay, Overlay)> {
    let (b, p) = (var("XIVSIM_BENCH_DIR")?, var("XIVSIM_PACK_DIR")?);
    Some((Overlay::open(&b).unwrap(), Overlay::open(&p).unwrap()))
}

fn files_of(root: &Path, out: &mut Vec<String>, rel: &str) {
    for e in std::fs::read_dir(root).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let p = if rel.is_empty() { name } else { format!("{rel}/{name}") };
        if e.path().is_dir() {
            files_of(&e.path(), out, &p);
        } else {
            out.push(p);
        }
    }
}

#[test]
fn every_file_of_the_pack_is_what_the_benchmark_serves() {
    let Some((bench, pack)) = overlays() else { return };
    let mut all = Vec::new();
    files_of(&var("XIVSIM_PACK_DIR").unwrap(), &mut all, "");
    assert!(!all.is_empty());
    assert!(matches!(pack, Overlay::Folder(_)));
    for p in &all {
        assert!(pack.exists(p), "{p}");
        assert_eq!(pack.read(p).unwrap(), bench.read(p).unwrap(), "{p}");
    }
    // sheets and shaders are served from a folder of raw files like any other file
    assert!(all.iter().any(|p| p.starts_with("exd/") && p.ends_with(".exd")) && all.iter().any(|p| p.ends_with(".shpk")));
}

#[test]
fn the_creator_catalog_is_the_same_from_the_pack_as_from_the_benchmark() {
    let (Some(g), Some((bench, pack))) = (game(), overlays()) else { return };
    let from_bench = Layered::new().with(Box::new(Ov(bench))).with(Box::new(Arch(g)));
    let from_pack = Layered::new().with(Box::new(Ov(pack))).with(Box::new(Arch(game().unwrap())));
    let (a, b) = (Creator::load(&from_bench, Language::English).unwrap(), Creator::load(&from_pack, Language::English).unwrap());
    assert_eq!(a.clans(), b.clans());
    assert_eq!(a.clans().len(), 32);
    let mut controls = 0;
    for c in a.clans().to_vec() {
        let (x, y) = (a.catalog(c.race, c.tribe, c.gender).unwrap(), b.catalog(c.race, c.tribe, c.gender).unwrap());
        controls += x.controls.len();
        assert_eq!(x, y, "{c:?}");
    }
    assert!(controls > 32 * 20, "{controls} controls compared");
}
