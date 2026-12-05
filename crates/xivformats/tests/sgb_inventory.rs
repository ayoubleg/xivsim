//! Survey of the timelines embedded in the TEA `.sgb` files: item codes and state names (prints with --nocapture).
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use xivsim_xivformats::sgb::SgbFile;

fn walk(d: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(d) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "sgb") {
            out.push(p);
        }
    }
}

#[test]
fn item_code_histogram() {
    let mut files = Vec::new();
    walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/tea/game"), &mut files);
    let mut hist: BTreeMap<String, usize> = BTreeMap::new();
    for p in &files {
        let s = SgbFile::parse(&std::fs::read(p).unwrap()).unwrap();
        for t in &s.timelines {
            for i in &t.items {
                *hist.entry(i.magic.clone()).or_default() += 1;
            }
        }
        if !s.timelines.is_empty() {
            let clips = s.clips();
            let moving: Vec<String> = clips.iter().filter(|c| c.actors.iter().any(|a| !a.curves.is_empty())).map(|c| format!("{}:{}", c.index, c.name.clone().unwrap_or_default())).collect();
            println!("  clips {} (actor table {}), with curves {moving:?}", clips.len(), if clips.is_empty() { "REJECTED" } else { "ok" });
            println!("{} tmb {} names {:?}", p.file_name().unwrap().to_string_lossy(), s.timelines.len(), s.state_names);
        }
    }
    println!("{hist:?}");
}
