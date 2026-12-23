//! `cargo run -p xivsim-xivformats --example tmb_frames -- <file.tmb> [more.tmb ...]`
//!
//! Lists the timeline items of action timelines that matter for sound / image timing, one line per item: the file, the
//! item's magic, its frame (`time`, 30 per second) and its time in seconds, plus the path of a VFX (`C012`) or of a sound
//! (`C063`, the string at +20 relative to `item + 8`). Used to compare the instants the sim plays with the timeline's own
//! (`docs/tech/audio.md`, "Synchronisation du son").
use xivsim_xivformats::tmb::{TmbData, TmbFile};

fn main() {
    for path in std::env::args().skip(1) {
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("{path}: {e}");
                continue;
            }
        };
        let t = match TmbFile::parse(&bytes) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("{path}: {e}");
                continue;
            }
        };
        println!("{path} length {} frames ({:.3} s)", t.length, f64::from(t.length) / 30.0);
        for it in &t.items {
            let what = match (&it.data, it.magic.as_str()) {
                (TmbData::Vfx(e), _) => e.path.clone(),
                (_, "C063") => c063_path(&it.raw),
                _ => String::new(),
            };
            if matches!(it.magic.as_str(), "C012" | "C063" | "C011" | "C010" | "C173") {
                println!("  {} frame {:>4} = {:>7.3} s  {}", it.magic, it.time, f64::from(it.time) / 30.0, what);
            }
        }
    }
}

/// The path string of a `C063` item: the i32 at +20 is relative to `item + 8` (`docs/tech/audio.md`).
fn c063_path(raw: &[u8]) -> String {
    let Some(off) = raw.get(20..24).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]])) else { return String::new() };
    let Ok(start) = usize::try_from(i64::from(off) + 8) else { return String::new() };
    let Some(tail) = raw.get(start..) else { return String::new() };
    let end = tail.iter().position(|b| *b == 0).unwrap_or(tail.len());
    String::from_utf8_lossy(&tail[..end]).into_owned()
}
