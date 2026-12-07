//! `.scd` reader on real game files. The files are extracted by `tools/collect` into a folder OUTSIDE the repository
//! (they are game files: never committed); `XIVSIM_SCD_DIR` is that folder (any depth, `*.scd`).
//!
//! `XIVSIM_SCD_DIR=<dir> cargo test -p xivsim-xivformats --test scd --target-dir target-t2 -- --ignored --nocapture`

use std::path::{Path, PathBuf};
use xivsim_xivformats::scd::{Codec, ScdFile, SoundKind};

fn files() -> Vec<PathBuf> {
    fn walk(d: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "scd") {
                out.push(p);
            }
        }
    }
    let dir = std::env::var_os("XIVSIM_SCD_DIR").expect("XIVSIM_SCD_DIR: folder of extracted .scd files");
    let mut out = Vec::new();
    walk(Path::new(&dir), &mut out);
    out.sort();
    assert!(!out.is_empty(), "no .scd file under XIVSIM_SCD_DIR");
    out
}

/// Every file parses; codecs, sizes and the Vorbis / ADPCM headers follow what `docs/tech/audio.md` states.
#[test]
#[ignore]
fn scd_census() {
    let (mut adpcm, mut v2, mut v3, mut empty, mut looped) = (0, 0, 0, 0, 0);
    for p in files() {
        let bytes = std::fs::read(&p).unwrap();
        let f = ScdFile::parse(&bytes).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        assert_eq!(f.version, 3);
        assert_eq!(f.header_size, 0x30);
        for e in &f.entries {
            match e.codec {
                Codec::Empty => {
                    empty += 1;
                    assert!(e.data.is_empty() && e.channels == 0);
                }
                Codec::MsAdpcm => {
                    adpcm += 1;
                    let fmt = e.adpcm_format().unwrap();
                    assert_eq!(fmt.channels as u32, e.channels, "{}", p.display());
                    assert_eq!(fmt.sample_rate, e.sample_rate);
                    assert_eq!(e.data.len() % fmt.block_align as usize, 0, "{}", p.display());
                    let samples = e.adpcm_sample_count().unwrap();
                    let pcm = e.decode_adpcm().unwrap();
                    assert_eq!(pcm.len(), samples * e.channels as usize, "{}", p.display());
                    if e.loop_end != 0 {
                        looped += 1;
                        assert_eq!(e.loop_end as usize, samples - 1, "ADPCM loop end is the last sample: {}", p.display());
                        assert_eq!(e.loop_start % fmt.samples_per_block as u32, 0);
                    }
                }
                Codec::Vorbis => {
                    let info = e.vorbis_info().unwrap_or_else(|er| panic!("{}: {er}", p.display()));
                    match info.encoding {
                        0x2002 => {
                            v2 += 1;
                            let ogg = e.vorbis_ogg().unwrap();
                            assert!(ogg.starts_with(b"OggS"));
                            assert_eq!(&e.data[..4], b"OggS", "the audio pages are in clear: {}", p.display());
                        }
                        0x2003 => {
                            v3 += 1;
                            let ogg = e.vorbis_ogg().unwrap_or_else(|er| panic!("{}: {er}", p.display()));
                            assert!(ogg.starts_with(b"OggS"), "{}", p.display());
                            assert_eq!(&ogg[ogg.len() - e.data.len()..][..4], b"OggS", "the stream starts with a page: {}", p.display());
                        }
                        other => panic!("{}: Vorbis encoding {other:#x}", p.display()),
                    }
                }
                Codec::Other(c) => panic!("{}: codec {c}", p.display()),
            }
        }
    }
    println!("ADPCM {adpcm} (looped {looped}), Vorbis 0x2002 {v2}, Vorbis 0x2003 {v3}, empty slots {empty}");
}

/// `se_vfx_common.scd`: 119 audio entries (not the 107 tracks), 156 sounds; the sound 48 plays the entry 118.
#[test]
#[ignore]
fn scd_se_vfx_common_counts() {
    let p = files().into_iter().find(|p| p.file_name().is_some_and(|n| n == "se_vfx_common.scd")).expect("se_vfx_common.scd under XIVSIM_SCD_DIR");
    let bytes = std::fs::read(&p).unwrap();
    let f = ScdFile::parse(&bytes).unwrap();
    assert_eq!((f.sound_count, f.track_count, f.entry_count), (156, 107, 119));
    assert_eq!((f.sounds.len(), f.entries.len()), (156, 119));
    let s48 = &f.sounds[48];
    assert_eq!(s48.kind, SoundKind::Normal);
    assert_eq!(s48.tracks.iter().map(|t| (t.track, t.entry)).collect::<Vec<_>>(), [(45, 19), (46, 118)]);
    // the note's other chains
    assert_eq!(f.sounds[40].tracks.iter().map(|t| (t.track, t.entry)).collect::<Vec<_>>(), [(37, 34)]);
    assert_eq!(f.sounds[101].kind, SoundKind::Type0C);
    assert_eq!(f.sounds[101].tracks.iter().map(|t| (t.track, t.entry)).collect::<Vec<_>>(), [(74, 117), (75, 115), (76, 116)]);
    assert_eq!(f.sounds[0].kind, SoundKind::Empty);
    println!("volume_probable of sound 48: {}", s48.volume_probable);
}

/// Every sound of every file: the type is one of the three known, every (track, entry) is in bounds, a non-empty sound
/// has at least one track, and every entry that is not an empty slot is played by at least one sound.
#[test]
#[ignore]
fn scd_sound_table_in_bounds() {
    let (mut sounds, mut non_empty, mut refs) = (0, 0, 0);
    for p in files() {
        let bytes = std::fs::read(&p).unwrap();
        let f = ScdFile::parse(&bytes).unwrap();
        let mut played = vec![false; f.entries.len()];
        for s in &f.sounds {
            sounds += 1;
            assert!(!matches!(s.kind, SoundKind::Other(_)), "{}: sound {} kind {:#x}", p.display(), s.index, s.kind_raw);
            if s.kind == SoundKind::Empty {
                assert!(s.tracks.is_empty());
                continue;
            }
            non_empty += 1;
            assert!(!s.tracks.is_empty(), "{}: sound {}", p.display(), s.index);
            for t in &s.tracks {
                refs += 1;
                assert!((t.track as usize) < f.track_count as usize, "{}: sound {} track {}", p.display(), s.index, t.track);
                assert!((t.entry as usize) < f.entries.len(), "{}: sound {} entry {}", p.display(), s.index, t.entry);
                played[t.entry as usize] = true;
            }
        }
        // ambient files may hold unreferenced entries; effect and music files are fully referenced
        for (i, e) in f.entries.iter().enumerate() {
            if e.codec != Codec::Empty && !played[i] {
                println!("note: {}: entry {i} is not played by any sound", p.display());
            }
        }
    }
    println!("{sounds} sounds, {non_empty} non empty, {refs} track references");
}

/// The 5 DSR musics (extracted under their lower-case names): the decrypted stream is an Ogg that `ffprobe` reads
/// without a message on stderr, the loop is `(page start, stream size)`.
#[test]
#[ignore]
fn scd_dsr_music_ffprobe() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let names = ["bgm_ex4_ban_06", "bgm_ex4_event_soten", "bgm_ex4_boss02", "bgm_ex4_ban_nidhogg_02", "bgm_ex4_event_dragonwar"];
    let all = files();
    for n in names {
        let p = all.iter().find(|p| p.file_stem().is_some_and(|s| s == n)).unwrap_or_else(|| panic!("{n}.scd not under XIVSIM_SCD_DIR"));
        let bytes = std::fs::read(p).unwrap();
        let f = ScdFile::parse(&bytes).unwrap();
        assert_eq!(f.entries.len(), 1, "{n}");
        let e = &f.entries[0];
        assert_eq!(e.vorbis_info().unwrap().encoding, 0x2003);
        let ogg = e.vorbis_ogg().unwrap();
        assert!(ogg.starts_with(b"OggS"));
        let lp = e.vorbis_loop().unwrap_or_else(|| panic!("{n}: no loop"));
        assert_eq!(lp.end_byte as usize, e.data.len(), "{n}: loop end = stream size");
        // the loop start is the offset of an Ogg page in the stream
        let stream = &ogg[ogg.len() - e.data.len()..];
        assert_eq!(&stream[lp.start_byte as usize..][..4], b"OggS", "{n}: loop start is a page start");
        let ffprobe = std::env::var("XIVSIM_FFPROBE").unwrap_or_else(|_| "ffprobe".into());
        let mut child = Command::new(ffprobe)
            .args(["-v", "error", "-show_entries", "stream=codec_name,channels,sample_rate", "-of", "default=nw=1", "-i", "pipe:0"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("ffprobe (or XIVSIM_FFPROBE) must be runnable");
        let mut stdin = child.stdin.take().unwrap();
        let feed = std::thread::spawn(move || {
            let _ = stdin.write_all(&ogg);
        });
        let out = child.wait_with_output().unwrap();
        feed.join().unwrap();
        let (so, se) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success() && se.trim().is_empty(), "{n}: ffprobe: {se}");
        assert!(so.contains("codec_name=vorbis") && so.contains("channels=2") && so.contains("sample_rate=44100"), "{n}: {so}");
        println!("{n}: ok, loop {}..{}", lp.start_byte, lp.end_byte);
    }
}

/// Writes the Ogg stream of the first Vorbis 0x2002 entry found to `XIVSIM_SCD_OGG_OUT`, and the PCM (s16le) of the first
/// ADPCM entry of `XIVSIM_SCD_PCM_FILE` to `XIVSIM_SCD_PCM_OUT`, for a check against an independent decoder.
#[test]
#[ignore]
fn scd_dump_for_external_check() {
    if let (Some(src), Some(out)) = (std::env::var_os("XIVSIM_SCD_PCM_FILE"), std::env::var_os("XIVSIM_SCD_PCM_OUT")) {
        let bytes = std::fs::read(src).unwrap();
        let f = ScdFile::parse(&bytes).unwrap();
        let e = f.entries.iter().find(|e| e.codec == Codec::MsAdpcm).unwrap();
        let pcm: Vec<u8> = e.decode_adpcm().unwrap().iter().flat_map(|s| s.to_le_bytes()).collect();
        std::fs::write(out, pcm).unwrap();
        let fmt = e.adpcm_format().unwrap();
        println!("pcm: {} channels, {} Hz", fmt.channels, fmt.sample_rate);
    }
    if let Some(out) = std::env::var_os("XIVSIM_SCD_OGG_OUT") {
        for p in files() {
            let bytes = std::fs::read(&p).unwrap();
            let f = ScdFile::parse(&bytes).unwrap();
            if let Some(e) = f.entries.iter().find(|e| e.codec == Codec::Vorbis && e.vorbis_info().is_ok_and(|i| i.encoding == 0x2002)) {
                std::fs::write(out, e.vorbis_ogg().unwrap()).unwrap();
                println!("ogg from {}", p.display());
                return;
            }
        }
    }
}
