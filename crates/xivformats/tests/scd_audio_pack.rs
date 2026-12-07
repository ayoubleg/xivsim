//! The `.scd` files collected into the audio packs (`collect audio`, docs/tech/audio.md section 4) against their index.
//! Game files are never in git, so this test is `#[ignore]`: `XIVSIM_AUDIO_PACKS` is the `packs/` folder holding
//! `tea-audio` and `dsr-audio`.
//!
//! `XIVSIM_AUDIO_PACKS=<packs dir> cargo test -p xivsim-xivformats --test scd_audio_pack --target-dir target-t2 -- --ignored --nocapture`

use std::collections::BTreeMap;
use std::path::Path;
use xivsim_xivformats::scd::{Codec, ScdFile, SoundKind};

/// What `game/index.toml` says, read line by line (the file is written by `collect audio`: one `key = value` per line).
#[derive(Default)]
struct Index {
    files: Vec<(String, u64)>,
    tmb_refs: Vec<(String, i64)>,
    avfx_refs: Vec<(String, i64)>,
}

fn unquote(v: &str) -> String {
    v.trim().trim_matches('"').to_string()
}

fn read_index(path: &Path) -> Index {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut ix = Index::default();
    let (mut table, mut scd, mut delay) = (String::new(), String::new(), 0i64);
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        if line.starts_with("[[") {
            table = line.to_string();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let (k, v) = (k.trim(), v.trim());
        match (table.as_str(), k) {
            ("[[file]]", "path") => scd = unquote(v),
            ("[[file]]", "size") => {
                ix.files.push((scd.clone(), v.parse().unwrap()));
            }
            ("[[tmb.c063]]", "delay") => delay = v.parse().unwrap(),
            ("[[tmb.c063]]", "scd") => ix.tmb_refs.push((unquote(v), delay)),
            ("[[avfx.emitter]]", "scd") => scd = unquote(v),
            ("[[avfx.emitter]]", "sound_no") => ix.avfx_refs.push((scd.clone(), v.parse().unwrap())),
            _ => {}
        }
    }
    ix
}

#[derive(Default, Debug)]
struct Counts {
    files: usize,
    bytes: u64,
    index_bytes: u64,
    tmb_refs: usize,
    avfx_refs: usize,
    failures: Vec<String>,
    /// a referenced sound that leads to a slot without audio (not a failure: noted)
    empty_sounds: usize,
    entries_decoded: usize,
}

fn check_pack(packs: &Path, id: &str) -> Counts {
    let root = packs.join(id).join("game");
    let ix = read_index(&root.join("index.toml"));
    let mut c = Counts { files: ix.files.len(), tmb_refs: ix.tmb_refs.len(), avfx_refs: ix.avfx_refs.len(), ..Default::default() };
    let mut parsed: BTreeMap<String, Result<(Vec<usize>, usize), String>> = BTreeMap::new(); // per file: sound -> entry counts
    let mut data: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for (path, size) in &ix.files {
        c.index_bytes += size;
        match std::fs::read(root.join(path)) {
            Err(e) => c.failures.push(format!("{path}: {e}")),
            Ok(b) => {
                c.bytes += b.len() as u64;
                if b.len() as u64 != *size {
                    c.failures.push(format!("{path}: {} bytes on disk, {size} in the index", b.len()));
                }
                data.insert(path.clone(), b);
            }
        }
    }
    // every audio entry of every file decodes (ADPCM to PCM, Vorbis to an Ogg stream); empty slots are fine
    for (path, b) in &data {
        let r = (|| -> Result<(Vec<usize>, usize), String> {
            let f = ScdFile::parse(b).map_err(|e| e.to_string())?;
            let mut decoded = 0;
            for (i, e) in f.entries.iter().enumerate() {
                match e.codec {
                    Codec::Empty => {}
                    Codec::MsAdpcm => {
                        let pcm = e.decode_adpcm().map_err(|er| format!("entry {i}: {er}"))?;
                        if pcm.is_empty() {
                            return Err(format!("entry {i}: no sample"));
                        }
                        decoded += 1;
                    }
                    Codec::Vorbis => {
                        e.vorbis_ogg().map_err(|er| format!("entry {i}: {er}"))?;
                        decoded += 1;
                    }
                    Codec::Other(o) => return Err(format!("entry {i}: codec {o}")),
                }
            }
            Ok((f.sounds.iter().map(|s| s.tracks.len()).collect(), decoded))
        })();
        if let Err(e) = &r {
            c.failures.push(format!("{path}: {e}"));
        }
        parsed.insert(path.clone(), r);
    }
    for r in parsed.values().flatten() {
        c.entries_decoded += r.1;
    }
    // each (path, sound number) of the index leads to a sound of the table whose tracks lead to entries
    for (path, no) in &ix.avfx_refs {
        let Some(b) = data.get(path) else { continue };
        let Ok(f) = ScdFile::parse(b) else { continue };
        let Some(s) = usize::try_from(*no).ok().and_then(|n| f.sounds.get(n)) else {
            c.failures.push(format!("{path}: sound {no} not in the table ({} sounds)", f.sounds.len()));
            continue;
        };
        if s.kind == SoundKind::Empty || s.tracks.is_empty() {
            c.empty_sounds += 1;
        }
        for t in &s.tracks {
            match f.entries.get(t.entry as usize) {
                None => c.failures.push(format!("{path}: sound {no} track {} -> entry {} out of {}", t.track, t.entry, f.entries.len())),
                Some(e) if e.codec == Codec::Empty => c.empty_sounds += 1,
                Some(_) => {}
            }
        }
    }
    // a C063 names no sound number: the file must at least have a sound 0 that leads to entries in bounds
    for (path, _) in &ix.tmb_refs {
        let Some(b) = data.get(path) else { continue };
        let Ok(f) = ScdFile::parse(b) else { continue };
        let Some(s) = f.sounds.first() else {
            c.failures.push(format!("{path}: no sound"));
            continue;
        };
        for t in &s.tracks {
            if f.entries.get(t.entry as usize).is_none() {
                c.failures.push(format!("{path}: sound 0 track {} -> entry {} out of {}", t.track, t.entry, f.entries.len()));
            }
        }
    }
    c
}

#[test]
#[ignore]
fn audio_packs_decode() {
    let packs = std::env::var_os("XIVSIM_AUDIO_PACKS").expect("XIVSIM_AUDIO_PACKS: the packs/ folder with tea-audio and dsr-audio");
    let packs = Path::new(&packs);
    let mut bad = 0;
    for id in ["tea-audio", "dsr-audio"] {
        let c = check_pack(packs, id);
        println!(
            "{id}: {} files, {} bytes ({:.1} MB; index says {}), {} C063 refs, {} AVFX refs, {} audio entries decoded, {} refs to an empty sound/slot, {} failures",
            c.files,
            c.bytes,
            c.bytes as f64 / 1e6,
            c.index_bytes,
            c.tmb_refs,
            c.avfx_refs,
            c.entries_decoded,
            c.empty_sounds,
            c.failures.len()
        );
        for f in c.failures.iter().take(20) {
            println!("  FAIL {f}");
        }
        bad += c.failures.len();
    }
    assert_eq!(bad, 0, "{bad} failure(s)");
}
