//! Music, scenery ambience and cutscene sound files of the audio packs (`collect audio`, docs/tech/audio.md section 7) against their
//! index. Game files are never in git, so this test is `#[ignore]`: `XIVSIM_AUDIO_PACKS` is the `packs/` folder holding `tea`, `dsr`,
//! `common`, `tea-audio` and `dsr-audio` (the combat packs' LGB / SGB are re-read here, independently of the C# tool that wrote the index).
//!
//! `XIVSIM_AUDIO_PACKS=<packs dir> cargo test -p xivsim-xivformats --test audio_scene_pack --target-dir target-t1 -- --ignored --nocapture`
//!
//! Checks: every collected file of the music / ambience / essb / cutscene lanes reads and decodes; every music file's Ogg (decrypted) starts
//! with `OggS`, its loop equals the index, and `ffprobe` reads it (when found); every `[[ambience.object]]` is found again by the Rust LGB / SGB
//! reader (same count, same scd, same world position, effect type, flags and parameter block); the ESSB ids and slot strings are in the
//! file; every reference leads to a decodable entry.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use xivsim_xivformats::layer::{mat_mul, mat_point, Instance, InstanceKind, IDENTITY};
use xivsim_xivformats::lgb::LgbFile;
use xivsim_xivformats::scd::{Codec, ScdFile};
use xivsim_xivformats::sgb::SgbFile;

fn unquote(v: &str) -> String {
    v.trim().trim_matches('"').to_string()
}

/// All double-quoted strings of a value (`["a", "b"]`, `[["a", ""], ["c"]]`).
fn strings(v: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    for ch in v.chars() {
        match (&mut cur, ch) {
            (None, '"') => cur = Some(String::new()),
            (Some(_), '"') => out.push(cur.take().unwrap()),
            (Some(s), c) => s.push(c),
            _ => {}
        }
    }
    out
}

fn floats(v: &str) -> Vec<f32> {
    v.trim().trim_start_matches('[').trim_end_matches(']').split(',').map(|x| x.trim().parse().unwrap_or_else(|_| panic!("float {x:?}"))).collect()
}

#[derive(Default, Debug)]
struct FileRef {
    path: String,
    size: u64,
    via: Vec<String>,
}

#[derive(Default, Debug)]
struct Track {
    bgm: u32,
    role: String,
    path: String,
    encoding: String,
    channels: u32,
    frequency: u32,
    stream_bytes: u32,
    loop_start: u32,
    loop_end: u32,
}

#[derive(Default, Debug)]
struct Phase {
    phase: String,
    bgm: u32,
    proof: String,
}

#[derive(Default, Debug)]
struct Obj {
    layer: String,
    chain: Vec<String>,
    instance_id: u32,
    scd: String,
    position: [f32; 3],
    effect_type: i32,
    auto_play: u8,
    no_far_clip: u8,
    param_hex: String,
}

#[derive(Default, Debug)]
struct Weather {
    id: u32,
    slots: Vec<String>,
}

#[derive(Default, Debug)]
struct Index {
    files: Vec<FileRef>,
    tracks: Vec<Track>,
    phases: Vec<Phase>,
    objects: Vec<Obj>,
    objects_declared: usize,
    essb_file: String,
    weather: Vec<Weather>,
    cutscene_scd: Vec<String>,
    voice: Vec<(String, String)>,
}

fn read_index(path: &Path) -> Index {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut ix = Index::default();
    let mut table = String::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        if line.starts_with('[') {
            table = line.to_string();
            match table.as_str() {
                "[[file]]" => ix.files.push(FileRef::default()),
                "[[music.track]]" => ix.tracks.push(Track::default()),
                "[[music.phase]]" => ix.phases.push(Phase::default()),
                "[[ambience.object]]" => ix.objects.push(Obj::default()),
                "[[ambience.essb.weather]]" => ix.weather.push(Weather::default()),
                _ => {}
            }
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let (k, v) = (k.trim(), v.trim());
        match table.as_str() {
            "[[file]]" => {
                let f = ix.files.last_mut().unwrap();
                match k {
                    "path" => f.path = unquote(v),
                    "size" => f.size = v.parse().unwrap(),
                    "via" => f.via = strings(v),
                    _ => {}
                }
            }
            "[[music.track]]" => {
                let t = ix.tracks.last_mut().unwrap();
                match k {
                    "bgm" => t.bgm = v.parse().unwrap(),
                    "role" => t.role = unquote(v),
                    "path" => t.path = unquote(v),
                    "encoding" => t.encoding = unquote(v),
                    "channels" => t.channels = v.parse().unwrap(),
                    "frequency" => t.frequency = v.parse().unwrap(),
                    "stream_bytes" => t.stream_bytes = v.parse().unwrap(),
                    "loop_start_byte" => t.loop_start = v.parse().unwrap(),
                    "loop_end_byte" => t.loop_end = v.parse().unwrap(),
                    _ => {}
                }
            }
            "[[music.phase]]" => {
                let p = ix.phases.last_mut().unwrap();
                match k {
                    "phase" => p.phase = unquote(v),
                    "bgm" => p.bgm = v.parse().unwrap(),
                    "proof" => p.proof = unquote(v),
                    _ => {}
                }
            }
            "[ambience]" if k == "objects" => ix.objects_declared = v.parse().unwrap(),
            "[[ambience.object]]" => {
                let o = ix.objects.last_mut().unwrap();
                match k {
                    "layer" => o.layer = unquote(v),
                    "chain" => o.chain = strings(v),
                    "instance_id" => o.instance_id = v.parse().unwrap(),
                    "scd" => o.scd = unquote(v),
                    "position" => o.position = floats(v).try_into().unwrap(),
                    "effect_type" => o.effect_type = v.parse().unwrap(),
                    "auto_play" => o.auto_play = v.parse().unwrap(),
                    "no_far_clip" => o.no_far_clip = v.parse().unwrap(),
                    "param_hex" => o.param_hex = unquote(v),
                    _ => {}
                }
            }
            "[ambience.essb]" if k == "file" => ix.essb_file = unquote(v),
            "[[ambience.essb.weather]]" => {
                let w = ix.weather.last_mut().unwrap();
                match k {
                    "id" => w.id = v.parse().unwrap(),
                    "slots" => w.slots = strings(v),
                    _ => {}
                }
            }
            "[cutscene]" if k == "scd" => ix.cutscene_scd = strings(v),
            "[voice]" => ix.voice.push((k.to_string(), unquote(v))),
            _ => {}
        }
    }
    ix
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A file of a combat pack or of `common`.
fn game_file(packs: &Path, fight: &str, game_path: &str) -> Option<Vec<u8>> {
    for p in [fight, "common"] {
        if let Ok(b) = std::fs::read(packs.join(p).join("game").join(game_path)) {
            return Some(b);
        }
    }
    None
}

/// The Sound instances reached from a layer's instances, with their world matrix (parent * local), as (layer key, chain ids, matrix, instance).
struct Found {
    chain: Vec<String>,
    world: [f32; 3],
    id: u32,
    scd: String,
    effect_type: i32,
    auto_play: u8,
    no_far_clip: u8,
    param_hex: String,
}

fn walk(packs: &Path, fight: &str, insts: &[Instance], parent: &[f32; 16], chain: &mut Vec<String>, depth: usize, out: &mut Vec<Found>, bad: &mut Vec<String>) {
    for i in insts {
        let world = mat_mul(parent, &i.transform.matrix());
        match &i.kind {
            InstanceKind::Sound(s) => out.push(Found {
                chain: chain.clone(),
                world: mat_point(&world, [0.0; 3]),
                id: i.instance_id,
                scd: s.asset_path.to_ascii_lowercase(),
                effect_type: s.effect_type,
                auto_play: s.auto_play,
                no_far_clip: s.is_no_far_clip,
                param_hex: hex(&s.binaries),
            }),
            InstanceKind::SharedGroup(g) if !g.asset_path.is_empty() && depth < 8 => {
                let p = g.asset_path.to_ascii_lowercase();
                match game_file(packs, fight, &p).map(|b| SgbFile::parse(&b)) {
                    Some(Ok(f)) => {
                        chain.push(format!("{p}#{}", i.instance_id));
                        for l in f.layers() {
                            walk(packs, fight, &l.instances, &world, chain, depth + 1, out, bad);
                        }
                        chain.pop();
                    }
                    Some(Err(e)) => bad.push(format!("{p}: {e}")),
                    None => bad.push(format!("{p}: not in the packs")),
                }
            }
            _ => {}
        }
    }
}

#[derive(Default, Debug)]
struct Counts {
    files: usize,
    bytes: u64,
    lane: BTreeMap<String, (usize, u64)>,
    objects: usize,
    objects_matched: usize,
    tracks: usize,
    ffprobe_ok: usize,
    entries_decoded: usize,
    failures: Vec<String>,
    notes: Vec<String>,
}

fn ffprobe(path: &Path) -> Option<Result<String, String>> {
    let out = std::process::Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "stream=codec_name,channels,sample_rate", "-of", "csv=p=0"])
        .arg(path)
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let e = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Some(if out.status.success() && e.is_empty() && !s.is_empty() { Ok(s) } else { Err(format!("{e} {s}")) })
}

fn check_pack(packs: &Path, fight: &str, tmp: &Path) -> Counts {
    let id = format!("{fight}-audio");
    let root = packs.join(&id).join("game");
    let ix = read_index(&root.join("index.toml"));
    let mut c = Counts::default();
    let new_lanes = ["music", "ambience", "essb", "cutscene"];

    // files of the new lanes: they read, sizes are the index's, every entry decodes
    let mut data: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for f in &ix.files {
        let counted: Vec<&String> = f.via.iter().filter(|v| new_lanes.contains(&v.as_str())).collect();
        for v in &f.via {
            let e = c.lane.entry(v.clone()).or_default();
            e.0 += 1;
            e.1 += f.size;
        }
        c.files += 1;
        c.bytes += f.size;
        if counted.is_empty() {
            continue;
        }
        match std::fs::read(root.join(&f.path)) {
            Err(e) => c.failures.push(format!("{}: {e}", f.path)),
            Ok(b) => {
                if b.len() as u64 != f.size {
                    c.failures.push(format!("{}: {} bytes on disk, {} in the index", f.path, b.len(), f.size));
                }
                data.insert(f.path.clone(), b);
            }
        }
    }
    for (path, b) in &data {
        let r = (|| -> Result<usize, String> {
            let f = ScdFile::parse(b).map_err(|e| e.to_string())?;
            let mut n = 0;
            for (i, e) in f.entries.iter().enumerate() {
                match e.codec {
                    Codec::Empty => {}
                    Codec::MsAdpcm => {
                        if e.decode_adpcm().map_err(|er| format!("entry {i}: {er}"))?.is_empty() {
                            return Err(format!("entry {i}: no sample"));
                        }
                        n += 1;
                    }
                    Codec::Vorbis => {
                        let ogg = e.vorbis_ogg().map_err(|er| format!("entry {i}: {er}"))?;
                        if !ogg.starts_with(b"OggS") {
                            return Err(format!("entry {i}: the Ogg does not start with OggS"));
                        }
                        n += 1;
                    }
                    Codec::Other(o) => return Err(format!("entry {i}: codec {o}")),
                }
            }
            if f.sounds.is_empty() {
                return Err("no sound".into());
            }
            Ok(n)
        })();
        match r {
            Ok(n) => c.entries_decoded += n,
            Err(e) => c.failures.push(format!("{path}: {e}")),
        }
    }

    // music: Ogg of the first entry, loop, ffprobe
    for t in &ix.tracks {
        c.tracks += 1;
        let Some(b) = data.get(&t.path) else {
            c.failures.push(format!("music {}: file not read", t.path));
            continue;
        };
        let Ok(f) = ScdFile::parse(b) else { continue };
        let Some(e) = f.entries.first() else {
            c.failures.push(format!("music {}: no entry", t.path));
            continue;
        };
        if e.codec != Codec::Vorbis {
            c.failures.push(format!("music {}: codec {:?}, expected Vorbis", t.path, e.codec));
            continue;
        }
        if e.channels != t.channels || e.sample_rate != t.frequency || e.data.len() as u32 != t.stream_bytes {
            c.failures.push(format!("music {}: channels / frequency / stream size differ from the index", t.path));
        }
        match e.vorbis_loop() {
            Some(l) if l.start_byte == t.loop_start && l.end_byte == t.loop_end => {}
            Some(l) => c.failures.push(format!("music {}: loop {}..{} vs index {}..{}", t.path, l.start_byte, l.end_byte, t.loop_start, t.loop_end)),
            None => c.failures.push(format!("music {}: no loop in the entry", t.path)),
        }
        let ogg = e.vorbis_ogg().unwrap_or_default();
        if !ogg.starts_with(b"OggS") {
            c.failures.push(format!("music {}: the decrypted stream does not start with OggS", t.path));
            continue;
        }
        let p = tmp.join(format!("{fight}_{}.ogg", t.bgm));
        std::fs::write(&p, &ogg).unwrap();
        match ffprobe(&p) {
            Some(Ok(s)) => {
                c.ffprobe_ok += 1;
                if !s.starts_with("vorbis") {
                    c.failures.push(format!("music {}: ffprobe says {s}", t.path));
                }
            }
            Some(Err(e)) => c.failures.push(format!("music {}: ffprobe: {e}", t.path)),
            None => c.notes.push("ffprobe not found: Ogg check by OggS only".into()),
        }
    }
    // phases: a track for each named music; "table" = the instance's
    for p in &ix.phases {
        if p.proof == "none" {
            if p.bgm != 0 {
                c.failures.push(format!("phase {}: proof none with bgm {}", p.phase, p.bgm));
            }
        } else {
            match ix.tracks.iter().find(|t| t.bgm == p.bgm) {
                None => c.failures.push(format!("phase {}: bgm {} has no track", p.phase, p.bgm)),
                Some(t) if p.proof == "table" && t.role != "instance" => c.failures.push(format!("phase {}: table proof but role {}", p.phase, t.role)),
                _ => {}
            }
        }
    }

    // ambience: re-read the layout with the Rust readers
    if ix.objects.len() != ix.objects_declared {
        c.failures.push(format!("ambience: {} objects declared, {} written", ix.objects_declared, ix.objects.len()));
    }
    let level_dirs: Vec<PathBuf> = {
        let mut v = Vec::new();
        fn rec(d: &Path, v: &mut Vec<PathBuf>) {
            if let Ok(rd) = std::fs::read_dir(d) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        if p.file_name().is_some_and(|n| n == "level") && p.parent().is_some_and(|q| !q.ends_with("game")) {
                            v.push(p.clone());
                        }
                        rec(&p, v);
                    }
                }
            }
        }
        rec(&packs.join(fight).join("game").join("bg"), &mut v);
        v
    };
    let mut found: Vec<(String, Found)> = Vec::new();
    let mut bad = Vec::new();
    for dir in &level_dirs {
        for name in ["bg", "planmap", "planevent", "planlive", "planner", "sound", "vfx"] {
            let Ok(b) = std::fs::read(dir.join(format!("{name}.lgb"))) else { continue };
            match LgbFile::parse(&b) {
                Ok(l) => {
                    for layer in &l.layers {
                        let mut out = Vec::new();
                        walk(packs, fight, &layer.instances, &IDENTITY, &mut Vec::new(), 0, &mut out, &mut bad);
                        found.extend(out.into_iter().map(|f| (format!("{name}.lgb:{}", layer.name), f)));
                    }
                }
                Err(e) => bad.push(format!("{}: {e}", dir.join(format!("{name}.lgb")).display())),
            }
        }
    }
    c.failures.extend(bad.into_iter().map(|b| format!("layout: {b}")));
    // eobj groups: [[ambience.object]] with layer "eobj:<id>" start from a shared group's own origin
    let layout_objs: Vec<&Obj> = ix.objects.iter().filter(|o| !o.layer.starts_with("eobj:")).collect();
    if layout_objs.len() != found.len() {
        c.failures.push(format!("ambience: the index has {} layout sound objects, the Rust reader finds {}", layout_objs.len(), found.len()));
    }
    for o in &ix.objects {
        c.objects += 1;
        let hit = if let Some(rest) = o.layer.strip_prefix("eobj:") {
            // the shared group is the chain's only element ("<path>#eobj"): read it and find the instance by id
            let _ = rest;
            let p = o.chain.first().and_then(|c| c.strip_suffix("#eobj")).unwrap_or("");
            game_file(packs, fight, p).and_then(|b| SgbFile::parse(&b).ok()).and_then(|f| {
                let mut out = Vec::new();
                let mut bad = Vec::new();
                for l in f.layers() {
                    walk(packs, fight, &l.instances, &IDENTITY, &mut vec![format!("{p}#eobj")], 1, &mut out, &mut bad);
                }
                out.into_iter().find(|x| x.id == o.instance_id && x.scd == o.scd && x.chain == o.chain)
            })
        } else {
            found.iter().find(|(k, f)| *k == o.layer && f.id == o.instance_id && f.scd == o.scd && f.chain == o.chain).map(|(_, f)| Found { chain: f.chain.clone(), world: f.world, id: f.id, scd: f.scd.clone(), effect_type: f.effect_type, auto_play: f.auto_play, no_far_clip: f.no_far_clip, param_hex: f.param_hex.clone() })
        };
        match hit {
            None => c.failures.push(format!("object {} {} in {}: not found by the Rust reader", o.instance_id, o.scd, o.layer)),
            Some(f) => {
                let near = (0..3).all(|k| (f.world[k] - o.position[k]).abs() <= 0.01_f32.max(o.position[k].abs() * 1e-4));
                if !near || f.effect_type != o.effect_type || f.auto_play != o.auto_play || f.no_far_clip != o.no_far_clip || f.param_hex != o.param_hex {
                    c.failures.push(format!("object {} {}: position {:?} vs {:?} / type {} vs {} / param blob equal {}", o.instance_id, o.scd, f.world, o.position, f.effect_type, o.effect_type, f.param_hex == o.param_hex));
                } else {
                    c.objects_matched += 1;
                }
                if !ix.files.iter().any(|x| x.path == o.scd && x.via.iter().any(|v| v == "ambience")) {
                    c.failures.push(format!("object {}: {} is not a [[file]] via ambience", o.instance_id, o.scd));
                }
            }
        }
    }

    // ESSB: ids and slot strings are in the file
    if !ix.essb_file.is_empty() {
        match game_file(packs, fight, &ix.essb_file) {
            None => c.failures.push(format!("ESSB {}: not in the packs", ix.essb_file)),
            Some(b) => {
                let count = u32::from_le_bytes(b[0x1C..0x20].try_into().unwrap()) as usize;
                let ids: Vec<u32> = (0..count).map(|j| u32::from_le_bytes(b[0x20 + 16 * j + 12..0x20 + 16 * j + 16].try_into().unwrap())).collect();
                let want: Vec<u32> = ix.weather.iter().map(|w| w.id).collect();
                if ids != want {
                    c.failures.push(format!("ESSB: weather ids {ids:?} in the file, {want:?} in the index"));
                }
                let lower = String::from_utf8_lossy(&b).to_ascii_lowercase();
                for w in &ix.weather {
                    for s in w.slots.iter().filter(|s| !s.is_empty()) {
                        if !lower.contains(s.as_str()) {
                            c.failures.push(format!("ESSB weather {}: slot {s} is not in the file", w.id));
                        }
                        if !ix.files.iter().any(|x| x.path == *s && x.via.iter().any(|v| v == "essb")) {
                            c.failures.push(format!("ESSB weather {}: {s} is not a [[file]] via essb", w.id));
                        }
                    }
                }
            }
        }
    }
    // cutscene files are in the index with their lane; voices: every route says none
    for s in &ix.cutscene_scd {
        if !ix.files.iter().any(|x| x.path == *s && x.via.iter().any(|v| v == "cutscene")) {
            c.failures.push(format!("cutscene: {s} is not a [[file]] via cutscene"));
        }
    }
    if ix.voice.is_empty() || ix.voice.iter().any(|(_, v)| v != "none") {
        c.notes.push(format!("voice section: {:?}", ix.voice));
    }
    c
}

#[test]
#[ignore]
fn audio_scene_packs_decode() {
    let packs = std::env::var_os("XIVSIM_AUDIO_PACKS").expect("XIVSIM_AUDIO_PACKS: the packs/ folder with tea, dsr, common, tea-audio, dsr-audio");
    let packs = Path::new(&packs);
    let tmp = std::env::temp_dir().join(format!("xivsim_audio_scene_{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let mut bad = 0;
    for fight in ["tea", "dsr"] {
        let c = check_pack(packs, fight, &tmp);
        println!("{fight}-audio: {} files, {} bytes ({:.1} MB) in the index", c.files, c.bytes, c.bytes as f64 / 1e6);
        for (lane, (n, b)) in &c.lane {
            println!("  lane {lane}: {n} files, {b} bytes ({:.1} MB)", *b as f64 / 1e6);
        }
        println!(
            "  {} music tracks ({} read by ffprobe), {} sound objects ({} matched by the Rust reader), {} audio entries decoded, {} failures",
            c.tracks,
            c.ffprobe_ok,
            c.objects,
            c.objects_matched,
            c.entries_decoded,
            c.failures.len()
        );
        for n in c.notes.iter().collect::<std::collections::BTreeSet<_>>() {
            println!("  note: {n}");
        }
        for f in c.failures.iter().take(30) {
            println!("  FAIL {f}");
        }
        bad += c.failures.len();
    }
    std::fs::remove_dir_all(&tmp).ok();
    assert_eq!(bad, 0, "{bad} failure(s)");
}
