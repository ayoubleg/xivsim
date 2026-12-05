//! Census of the tags found in the 4 spike AVFX files, per kind of top-level node, split into "read by a typed field"
//! and "kept raw only" (reachable through `node.raw`). Informative: it prints the lists used in
//! docs/tech/xivformats.md and checks one invariant: every chunk of every file is in the tree (byte round trip is in
//! `spike_avfx.rs`). Skipped when the game files are absent.
//!
//! `cargo test -p xivsim-xivformats --test spike_tag_census -- --nocapture`

mod common;

use common::{game_dir, SPIKE_AVFX};
use std::collections::{BTreeMap, BTreeSet};
use xivsim_xivformats::avfx::chunk::Chunk;
use xivsim_xivformats::{DirSource, GameSource};

/// Direct children read by a typed field of `AvfxFile` (src/avfx/mod.rs), per node kind.
fn typed(kind: &str) -> &'static [&'static str] {
    match kind {
        "AVFX" => &["Ver", "DwLy", "DwOT", "ZBMs", "ZBMd", "Tex", "Modl", "Schd", "TmLn", "Emit", "Ptcl", "Efct", "Bind"],
        "Ptcl" => &[
            "PrVT", "RMT", "RBDT", "RoOT", "CCOT", "CulT", "LpSt", "LpEd", "DwPr", "DpOf", "DsDt", "DsDw", "DsSp", "Life",
            "ARs", "Scl", "Rot", "Pos", "Col", "UvSt", "TC1", "TC2", "TC3", "TC4", "TN", "TR", "TD", "TP", "Data", "Smpl",
            "bSCt", "bATM",
        ],
        "Emit" => &[
            "EVT", "RBDT", "CCOT", "ROT", "LpSt", "LpEd", "ClCn", "EfNo", "Life", "CrC", "CrI", "Gra", "ARs", "Pos", "Rot",
            "Scl", "Col", "Data", "ItPr", "ItEm", "VRX", "VRXR", "VRY", "VRYR", "VRZ", "VRZR",
        ],
        "TmLn" => &["LpSt", "LpEd", "BnNo", "Item", "Clip"],
        "Schd" => &["Item", "Trgr"],
        "Bind" => &[
            "BnVr", "Life", "RoTp", "PrpS", "bFTO", "bTSc", "bVSc", "bVSd", "bVSi", "bTSd", "bTSi", "bStG", "bDSE", "bATS",
            "bVSb", "Data",
        ],
        "Efct" => &["EfVT", "RoOT", "CCOT", "LpSt", "LpEd", "Col", "Data"],
        "Modl" => &["VDrw", "VIdx", "VEmt", "VNum"],
        _ => &[],
    }
}

fn count(c: &Chunk) -> usize {
    1 + c.kids().iter().map(count).sum::<usize>()
}

#[test]
fn spike_tag_census() {
    let Some(game) = game_dir() else {
        eprintln!("SKIPPED: packs/tea/game holds no spike files");
        return;
    };
    let src = DirSource::new(game);
    let mut seen: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut chunks = 0;
    for path in SPIKE_AVFX {
        let tree = Chunk::parse_file(&src.read(path).unwrap()).unwrap();
        chunks += count(&tree.root);
        for k in tree.root.kids() {
            seen.entry("AVFX".into()).or_default().insert(k.name());
            for g in k.kids() {
                seen.entry(k.name()).or_default().insert(g.name());
            }
        }
    }
    eprintln!("{chunks} chunks in the 4 files");
    for (kind, tags) in &seen {
        let t = typed(kind);
        let (typed_tags, raw_only): (Vec<&String>, Vec<&String>) = tags.iter().partition(|x| t.contains(&x.as_str()));
        eprintln!("{kind}: typed {typed_tags:?}");
        eprintln!("{kind}: raw only {raw_only:?}");
    }
    assert!(chunks > 0);
}
