//! Report (not a check): the `ModelState` rows of the game (state number -> `ActionTimeline` row, load type) that the replay of DSR
//! sets on the knights, Thordan and the others (docs/tech/animation.md 2.1 bis). Run, with `XIVSIM_GAME_DIR` set:
//! `cargo test --target-dir target-t5 -p xivsim-xivformats --test model_state_sheet -- --ignored --nocapture`.

use std::path::Path;
use xivsim_extract::sqpack::{ReadError, SqPack};
use xivsim_xivformats::excel::{Language, Sheet};
use xivsim_xivformats::{FormatError, GameSource};

struct Arch(SqPack);

impl GameSource for Arch {
    fn read(&self, p: &str) -> xivsim_xivformats::Result<Vec<u8>> {
        self.0.read(p).map_err(|e| match e {
            ReadError::NotFound => FormatError::NotFound(p.to_string()),
            e => FormatError::Io { path: p.to_string(), message: e.to_string() },
        })
    }
    fn exists(&self, p: &str) -> bool {
        self.0.exists(p)
    }
}

#[test]
#[ignore = "needs the installed game"]
fn model_state_rows() {
    let Ok(game) = std::env::var("XIVSIM_GAME_DIR") else { return };
    let Some(root) = xivsim_extract::locate::game_dir(Path::new(&game)) else { return };
    let src = Arch(SqPack::open(&root.join("sqpack")));
    let ms = Sheet::load(&src, "ModelState", Language::English).unwrap();
    let at = Sheet::load(&src, "ActionTimeline", Language::English).unwrap();
    println!("ModelState columns: {:?}", ms.header.columns.iter().map(|c| (c.offset, c.ty)).collect::<Vec<_>>());
    for r in [0u32, 1, 2, 3, 4, 5, 6, 7, 12, 27, 28] {
        let cells: Vec<_> = (0..ms.header.columns.len()).map(|c| ms.cell(r, c)).collect();
        let tl = ms.cell(r, 1).and_then(|c| c.as_u64()).map(|t| (t, at.cell(t as u32, 6).and_then(|c| c.as_str().map(String::from))));
        println!("row {r}: {cells:?} timeline {tl:?}");
    }
    // the rows the collector writes to `game/index.toml` (`[model_state."<row>"]`: those whose timeline is an `idle_sp/*`)
    for r in ms.row_ids() {
        let ty = ms.cell(r, 0).and_then(|c| c.as_u64()).unwrap_or(0);
        let Some(t) = ms.cell(r, 1).and_then(|c| c.as_u64()).filter(|t| *t != 0) else { continue };
        let key = at.cell(t as u32, 6).and_then(|c| c.as_str().map(String::from)).unwrap_or_default();
        if key.starts_with("idle_sp/") {
            println!("[model_state.\"{r}\"]\ntype = {ty}\ntimeline = \"{key}\"\n");
        }
    }
}
