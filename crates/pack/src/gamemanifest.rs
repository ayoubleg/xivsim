//! `game/manifest.tsv` of a layer (docs/tech/game-dir-source.md section 4): the game files the layer uses, with the size and
//! the SHA-256 they had in the game version the pack was made from, and that version. No game data, only names and numbers:
//! it is what lets a public pack (without `game/`) say which files it expects, and what lets the application tell that the
//! installed game is not the one the pack was made for.
//!
//! Text, one record per line, fields separated by a tab, blank lines and lines starting with `#` ignored:
//!
//! ```text
//! format<TAB>1
//! version<TAB><content of ffxivgame.ver>
//! <game path><TAB><size in bytes><TAB><sha256, lower-case hex>
//! ```
//!
//! A line of two fields is a header (an unknown header is ignored: a later format may add some), a line of three fields is a
//! file. A line that does not read is skipped, so an old executable reads a newer file as far as it understands it, and a
//! pack without the file is simply a pack without a manifest.

use std::collections::BTreeMap;

/// Where the manifest sits in a layer.
pub const FILE: &str = "game/manifest.tsv";
/// Version of the layout above.
pub const FORMAT: u32 = 1;

/// Size and hex SHA-256 of a game file in the reference version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub size: u64,
    pub sha256: String,
}

/// The parsed manifest of one layer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Manifest {
    /// `ffxivgame.ver` of the game the pack was made from, when the builder knew it
    pub version: Option<String>,
    pub files: BTreeMap<String, Entry>,
}

impl Manifest {
    /// Reads the text of a manifest; never fails (what does not read is skipped).
    pub fn parse(text: &str) -> Manifest {
        let mut m = Manifest::default();
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let f: Vec<&str> = line.split('\t').collect();
            match f.as_slice() {
                ["version", v] if !v.trim().is_empty() => m.version = Some(v.trim().to_string()),
                [path, size, sha] if !path.is_empty() => {
                    if let Ok(size) = size.trim().parse::<u64>() {
                        m.files.insert(path.to_string(), Entry { size, sha256: sha.trim().to_ascii_lowercase() });
                    }
                }
                _ => {}
            }
        }
        m
    }

    /// Deterministic text: files sorted by path.
    pub fn to_text(&self) -> String {
        let mut t = String::from("# Game files this layer uses: path, size, SHA-256 of the reference game version. No game data.\n# Written by `xivsim-cli pack game-manifest`, read by the application (docs/tech/game-dir-source.md).\n");
        t.push_str(&format!("format\t{FORMAT}\n"));
        if let Some(v) = &self.version {
            t.push_str(&format!("version\t{v}\n"));
        }
        for (p, e) in &self.files {
            t.push_str(&format!("{p}\t{}\t{}\n", e.size, e.sha256));
        }
        t
    }
}

/// The manifest of the layer folder `root` as it stands: every game file under `<root>/game/` that the installation can serve
/// ([`crate::fallback::serves`]: not the pack's own indexes, tables and texts, not sounds), hashed on `threads` threads. The
/// version is the caller's (`ffxivgame.ver` of the game the files come from).
pub fn collect(root: &std::path::Path, version: Option<String>, threads: usize) -> Result<Manifest, String> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let game = root.join("game");
    let mut paths: Vec<(String, std::path::PathBuf)> = Vec::new();
    let mut stack = vec![game.clone()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Ok(rel) = p.strip_prefix(&game) {
                let rel = rel.to_string_lossy().replace('\\', "/");
                if crate::fallback::serves(&rel) {
                    paths.push((rel, p));
                }
            }
        }
    }
    let next = AtomicUsize::new(0);
    let done: std::sync::Mutex<Vec<(String, Result<Entry, String>)>> = Default::default();
    std::thread::scope(|s| {
        for _ in 0..threads.max(1).min(paths.len().max(1)) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some((rel, file)) = paths.get(i) else { break };
                let r = std::fs::read(file).map(|b| Entry { size: b.len() as u64, sha256: crate::fallback::sha256_hex(&b) }).map_err(|e| format!("{}: {e}", file.display()));
                done.lock().unwrap_or_else(|e| e.into_inner()).push((rel.clone(), r));
            });
        }
    });
    let mut m = Manifest { version, files: BTreeMap::new() };
    for (p, r) in done.into_inner().unwrap_or_else(|e| e.into_inner()) {
        m.files.insert(p, r?);
    }
    Ok(m)
}

/// How a file read from the installation compares with the manifest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// as in the reference version (or the manifest does not list it)
    Same,
    /// not the size of the reference version
    Size,
    /// same size, other bytes
    Hash,
}

/// Compares `bytes` with `entry`: the size first, the hash only when the sizes agree.
pub fn verdict(entry: &Entry, bytes: &[u8]) -> Verdict {
    if bytes.len() as u64 != entry.size {
        Verdict::Size
    } else if crate::fallback::sha256_hex(bytes) != entry.sha256 {
        Verdict::Hash
    } else {
        Verdict::Same
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_tolerance() {
        let mut m = Manifest { version: Some("2026.01.01.0000.0000".into()), files: BTreeMap::new() };
        m.files.insert("bg/a.mdl".into(), Entry { size: 3, sha256: crate::fallback::sha256_hex(b"abc") });
        m.files.insert("chara/b.tex".into(), Entry { size: 0, sha256: "00".into() });
        let text = m.to_text();
        assert_eq!(Manifest::parse(&text), m);
        // deterministic, and an unknown header, a broken line and CRLF are tolerated
        assert_eq!(text, m.to_text());
        let odd = "format\t9\nfuture\tx\nbg/a.mdl\tnotanumber\tff\r\nbg/b.mdl\t5\tAB\r\n\n# note\n";
        let p = Manifest::parse(odd);
        assert_eq!(p.version, None);
        assert_eq!(p.files.len(), 1);
        assert_eq!(p.files["bg/b.mdl"], Entry { size: 5, sha256: "ab".into() });
    }

    #[test]
    fn size_is_compared_before_the_hash() {
        let e = Entry { size: 3, sha256: crate::fallback::sha256_hex(b"abc") };
        assert_eq!(verdict(&e, b"abc"), Verdict::Same);
        assert_eq!(verdict(&e, b"abcd"), Verdict::Size);
        assert_eq!(verdict(&e, b"abd"), Verdict::Hash);
    }
}
