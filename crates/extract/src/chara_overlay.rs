//! `xivsim-extract chara-overlay --bench <folder> --game <folder> --out <folder>`: writes the files of a second installation (a
//! newer client, such as the official character creation benchmark) that serve player characters and are NEW or DIFFERENT compared
//! with the installed game, as a folder of raw files under their game path (what `Overlay` reads as a `Folder`). The result is a
//! local pack that stays on the user's machine. Usage and options: docs/tech/chara-overlay.md.
//!
//! The archives only hold hashes of paths, so the files are found by path candidates, three ways added together:
//! 1. the known families of paths (shaders, the colour file, the creation sheets, face decals, human face / hair / body / tail /
//!    ear sets of every race code, their skeletons);
//! 2. the references of the files found (a model names its materials, a material its textures and its shader);
//! 3. a trace: files of journals written by `XIVSIM_OVERLAY_TRACE` while a viewer or the creator ran over the benchmark.
//!
//! A candidate is kept when the benchmark has it and the installed game has it not, or with other bytes. Read only on both sides.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::locate::game_dir;
use crate::sqpack::{ReadError, SqPack};

const USAGE: &str = "usage: xivsim-extract chara-overlay --bench <benchmark folder> --game <game folder> --out <pack folder> [--trace <journal>]... [--add <game path>]... [--force]\n\
  --add adds the named files to an existing pack folder and writes nothing else (no other file is removed or replaced).\n\
  writes <pack folder>/game/<game path> for each file of the benchmark that is new or different, <pack folder>/manifest.toml, and\n\
  <pack folder>/pack.toml when it is missing. --trace adds the paths of a journal written with XIVSIM_OVERLAY_TRACE (any number).\n\
  --force replaces an earlier pack folder of this tool. Nothing is written to the benchmark or the game folder.";

/// Where a candidate came from (bit set).
const FAMILY: u8 = 1;
const REFERENCE: u8 = 2;
const TRACE: u8 = 4;

/// Shaders used by characters (`shader/sm5/shpk/<name>.shpk`).
const SHADERS: &[&str] = &[
    "character",
    "characterglass",
    "characterinc",
    "characterlegacy",
    "characterocclusion",
    "characterreflection",
    "characterscroll",
    "characterstain",
    "characterstockings",
    "charactertattoo",
    "charactertransparency",
    "hair",
    "iris",
    "skin",
];

/// Single files of the character data.
const FIXED: &[&str] = &[
    "chara/xls/charamake/human.cmp",
    "chara/xls/bonedeformer/human.pbd",
    "chara/xls/equipmentparameter/equipmentparameter.eqp",
    "chara/xls/charadb/faceskeletontemplate.est",
    "chara/xls/charadb/hairskeletontemplate.est",
    "chara/common/texture/transparent.tex",
    "chara/common/texture/decal_equip/_stigma.tex",
    // the detail tiles of the equipment colour tables (`g_SamplerTileOrb` / `g_SamplerTileNormal`, 64 layers each)
    "chara/common/texture/tile_orb_array.tex",
    "chara/common/texture/tile_norm_array.tex",
    // the sphere map array (`g_SamplerSphereMap`, 32 layers): the catchlights of the eyes, the glass (an isolated shared file, not a decor)
    "chara/common/texture/sphere_d_array.tex",
    "exd/root.exl",
];

/// Sheets of the character creation (lower case prefixes of their names).
const SHEETS: &[&str] = &["charamake", "cmtlooks2", "hmtlooks2", "hairmake", "bnpccustomize", "lobby", "race", "tribe"];

/// Language suffixes of the sheet pages.
const LANGS: &[&str] = &["", "_ja", "_en", "_de", "_fr", "_chs", "_cht", "_ko"];

/// Set kinds of a human race folder: folder, letter, highest number tried, model suffixes, skeleton folder.
const SETS: &[(&str, char, u32, &[&str], &str)] = &[
    ("face", 'f', 400, &["fac", "iri", "etc", "hir"], "face"),
    ("hair", 'h', 700, &["hir", "acc"], "hair"),
    ("body", 'b', 20, &["top"], "base"),
    ("tail", 't', 100, &["til"], "tail"),
    ("zear", 'z', 100, &["zer"], "zear"),
];

/// Family of a game path, for the summary.
pub fn family_of(path: &str) -> &'static str {
    if path.starts_with("shader/") {
        "shaders"
    } else if path == "chara/xls/charamake/human.cmp" {
        "palette"
    } else if path.starts_with("exd/") {
        "exd sheets"
    } else if path.starts_with("chara/common/texture/decal_face/") {
        "face decals"
    } else if path.starts_with("chara/common/") {
        "common textures"
    } else if path.starts_with("chara/human/") {
        if path.contains("/skeleton/") {
            "skeletons"
        } else if path.contains("/obj/face/") {
            "faces"
        } else if path.contains("/obj/hair/") {
            "hair"
        } else if path.contains("/obj/body/") {
            "bodies"
        } else if path.contains("/obj/tail/") || path.contains("/obj/zear/") {
            "tails and ears"
        } else {
            "other human"
        }
    } else if path.starts_with("chara/xls/") {
        "other tables"
    } else {
        "other"
    }
}

/// Candidate set: path to the bits of the ways it was found.
#[derive(Default)]
struct Sel {
    map: BTreeMap<String, u8>,
}

impl Sel {
    fn add(&mut self, p: &str, how: u8) -> bool {
        let new = !self.map.contains_key(p);
        *self.map.entry(p.to_string()).or_insert(0) |= how;
        new
    }
}

fn be16(b: &[u8], o: usize) -> Option<usize> {
    Some(u16::from_be_bytes(b.get(o..o + 2)?.try_into().ok()?) as usize)
}
fn be32(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

/// First row numbers of the pages of a sheet header (`.exh`, big endian: 0x20-byte header, `columns` * 4 bytes, then 8 bytes a page).
pub fn exh_pages(exh: &[u8]) -> Vec<u32> {
    let (Some(cols), Some(pages)) = (be16(exh, 8), be16(exh, 10)) else { return Vec::new() };
    if exh.get(..4) != Some(b"EXHF") {
        return Vec::new();
    }
    (0..pages).filter_map(|i| be32(exh, 0x20 + cols * 4 + i * 8)).collect()
}

/// Sheet names of `exd/root.exl` (lines `Name,id`, the first line is a signature).
pub fn sheet_names(exl: &str) -> Vec<String> {
    exl.lines().skip(1).filter_map(|l| l.split_once(',')).map(|(n, _)| n.trim().to_ascii_lowercase()).filter(|n| !n.is_empty() && !n.starts_with('#')).collect()
}

/// True for a sheet of the character creation.
pub fn is_creation_sheet(lower_name: &str) -> bool {
    SHEETS.iter().any(|p| lower_name.starts_with(p))
}

/// Sheet a path of `exd/` belongs to (`exd/lobby_0_en.exd` is `lobby`).
fn sheet_of(path: &str) -> Option<String> {
    let f = path.strip_prefix("exd/")?;
    let stem = f.strip_suffix(".exh").or_else(|| f.strip_suffix(".exd"))?;
    if f.ends_with(".exh") {
        return Some(stem.to_string());
    }
    // `<name>_<first row>[_<language>]`: cut at the first `_<digits>` that follows the name
    let mut at = None;
    for (i, _) in stem.match_indices('_') {
        if stem[i + 1..].chars().next().is_some_and(|c| c.is_ascii_digit()) {
            at = Some(i);
        }
    }
    at.map(|i| stem[..i].to_string())
}

/// Texts of a file that look like game paths or names: runs of printable characters ending with `.mtrl`, `.tex` or `.shpk`.
pub fn scan_refs(bytes: &[u8]) -> Vec<String> {
    let mut v = Vec::new();
    let mut start = None;
    for i in 0..=bytes.len() {
        let printable = bytes.get(i).is_some_and(|b| (0x21..0x7f).contains(b));
        match (printable, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                start = None;
                if i - s >= 5 {
                    let t = String::from_utf8_lossy(&bytes[s..i]).to_ascii_lowercase();
                    if [".mtrl", ".tex", ".shpk"].iter().any(|e| t.ends_with(e)) {
                        v.push(t);
                    }
                }
            }
            _ => {}
        }
    }
    v
}

/// `mt_c0101f0001_fac_a.mtrl` gives (`0101`, `f`, `0001`, `fac_a`).
fn material_set(file: &str) -> Option<(String, char, String, String)> {
    let r = file.strip_prefix("mt_c")?;
    let code = r.get(..4).filter(|c| c.bytes().all(|b| b.is_ascii_digit()))?;
    let letter = r[4..].chars().next().filter(char::is_ascii_lowercase)?;
    let id = r.get(5..9).filter(|c| c.bytes().all(|b| b.is_ascii_digit()))?;
    let slot = r.get(10..)?.strip_suffix(".mtrl")?;
    Some((code.to_string(), letter, id.to_string(), slot.to_string()))
}

/// Civil date (year, month, day) of a day count since 1970-01-01.
pub fn civil_date(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn human_codes() -> Vec<u32> {
    (1..=40u32).flat_map(|r| (1..=4u32).map(move |s| r * 100 + s)).collect()
}

/// Way 1: the known families of paths, kept when the benchmark has them.
fn families(bench: &SqPack, sel: &mut Sel) {
    let mut try_add = |p: String| {
        if bench.exists(&p) {
            sel.add(&p, FAMILY);
        }
    };
    for p in FIXED {
        try_add((*p).to_string());
    }
    for n in SHADERS {
        try_add(format!("shader/sm5/shpk/{n}.shpk"));
    }
    for n in 1..=400 {
        try_add(format!("chara/common/texture/decal_face/_decal_{n}.tex"));
    }
    for n in 1..=300 {
        for v in 1..=20 {
            try_add(format!("chara/common/texture/decal_face/_decal_{n}_{v}.tex"));
        }
    }
    for cd in human_codes() {
        let c = format!("c{cd:04}");
        for (sub, l, max, suffixes, skel) in SETS {
            for n in 1..=*max {
                let base = format!("chara/human/{c}/obj/{sub}/{l}{n:04}");
                for s in *suffixes {
                    try_add(format!("{base}/model/{c}{l}{n:04}_{s}.mdl"));
                }
                try_add(format!("chara/human/{c}/skeleton/{skel}/{l}{n:04}/skl_{c}{l}{n:04}.sklb"));
                try_add(format!("chara/human/{c}/skeleton/{skel}/{l}{n:04}/eid_{c}{l}{n:04}.eid"));
                if *l == 'f' {
                    for k in 1..=8 {
                        try_add(format!("{base}/texture/{c}f{n:04}_lip{k:02}_mask.tex"));
                    }
                }
            }
        }
    }
}

/// Way 1, sheets: every page of every creation sheet the benchmark lists in `exd/root.exl`.
fn sheets(bench: &SqPack, sel: &mut Sel) {
    let Ok(exl) = bench.read("exd/root.exl") else { return };
    for name in sheet_names(&String::from_utf8_lossy(&exl)).into_iter().filter(|n| is_creation_sheet(n)) {
        let head = format!("exd/{name}.exh");
        let Ok(exh) = bench.read(&head) else { continue };
        sel.add(&head, FAMILY);
        for start in exh_pages(&exh) {
            for l in LANGS {
                let p = format!("exd/{name}_{start}{l}.exd");
                if bench.exists(&p) {
                    sel.add(&p, FAMILY);
                }
            }
        }
    }
}

/// Way 2: what a model, a material names, to a fixed point. Only files the benchmark has are added.
fn references(bench: &SqPack, sel: &mut Sel) {
    let codes = human_codes();
    let mut queue: VecDeque<String> = sel.map.keys().filter(|p| p.ends_with(".mdl") || p.ends_with(".mtrl")).cloned().collect();
    let mut seen: BTreeSet<String> = queue.iter().cloned().collect();
    while let Some(p) = queue.pop_front() {
        let Ok(bytes) = bench.read(&p) else { continue };
        let mut found: Vec<String> = Vec::new();
        for r in scan_refs(&bytes) {
            if r.ends_with(".shpk") {
                found.push(format!("shader/sm5/shpk/{}", r.rsplit('/').next().unwrap_or(&r)));
            } else if p.ends_with(".mtrl") {
                match r.strip_prefix('/') {
                    Some(rel) => {
                        if let Some(i) = p.find("/material/") {
                            found.push(format!("{}/texture/{rel}", &p[..i]));
                        }
                    }
                    None => found.push(r),
                }
            } else if r.ends_with(".mtrl") {
                let file = r.trim_start_matches('/').to_string();
                let Some(model_dir) = p.rfind("/model/").map(|i| &p[..i]) else { continue };
                let mut dirs = vec![format!("{model_dir}/material")];
                dirs.extend((1..=12).map(|v| format!("{model_dir}/material/v{v:04}")));
                if let Some((code, letter, id, slot)) = material_set(&file) {
                    let sub = match letter {
                        'f' => "face",
                        'h' => "hair",
                        't' => "tail",
                        'z' => "zear",
                        _ => "body",
                    };
                    let own = format!("chara/human/c{code}/obj/{sub}/{letter}{id}/material");
                    dirs.push(own.clone());
                    dirs.extend((1..=12).map(|v| format!("{own}/v{v:04}")));
                    if letter == 'b' {
                        // a body slot of the skin: the material of the body set of the race code that wears it
                        dirs.extend(codes.iter().map(|cd| format!("chara/human/c{cd:04}/obj/body/b0001/material/v0001")));
                        found.extend(codes.iter().map(|cd| format!("chara/human/c{cd:04}/obj/body/b0001/material/v0001/mt_c{cd:04}b0001_{slot}.mtrl")));
                    }
                }
                found.extend(dirs.into_iter().map(|d| format!("{d}/{file}")));
            }
        }
        for f in found {
            if bench.exists(&f) {
                sel.add(&f, REFERENCE);
                if (f.ends_with(".mtrl") || f.ends_with(".mdl")) && seen.insert(f.clone()) {
                    queue.push_back(f);
                }
            }
        }
    }
}

/// What the benchmark's file is compared with the installed game's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Status {
    New,
    Modified,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Status::New => "new",
            Status::Modified => "modified",
        }
    }
}

struct Kept {
    path: String,
    size: u64,
    sha: String,
    status: Status,
    how: u8,
}

fn hex(h: &[u8]) -> String {
    h.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha(b: &[u8]) -> Vec<u8> {
    Sha256::digest(b).to_vec()
}

fn origin_label(how: u8) -> &'static str {
    match (how & FAMILY != 0, how & REFERENCE != 0, how & TRACE != 0) {
        (true, _, false) => "family",
        (true, _, true) => "family+trace",
        (false, true, false) => "reference",
        (false, true, true) => "reference+trace",
        _ => "trace",
    }
}

fn arg_value(it: &mut std::slice::Iter<'_, String>, name: &str) -> Result<String, String> {
    it.next().cloned().ok_or_else(|| format!("{name} needs a value"))
}

/// The command. Returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    match run_inner(args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("error: {e}\n{USAGE}");
            1
        }
    }
}

/// Adds `value` to the integer `key` of the section `header` of a manifest text (the section is created before the first
/// `[[file]]` when it is missing, with every counter at 0).
fn bump(lines: &mut Vec<String>, header: &str, key: &str, value: u64) {
    let start = match lines.iter().position(|l| l.trim() == header) {
        Some(i) => i,
        None => {
            let at = lines.iter().position(|l| l.trim() == "[[file]]").unwrap_or(lines.len());
            let mut block = vec![header.to_string()];
            for k in ["files", "bytes", "new", "modified", "trace_only", "trace_only_bytes"] {
                block.push(format!("{k} = 0"));
            }
            block.push(String::new());
            lines.splice(at..at, block);
            at
        }
    };
    let end = lines.iter().skip(start + 1).position(|l| l.trim_start().starts_with('[')).map_or(lines.len(), |n| start + 1 + n);
    for l in &mut lines[start + 1..end] {
        if let Some((k, v)) = l.split_once('=') {
            if k.trim() == key {
                if let Ok(n) = v.split('#').next().unwrap_or("").trim().parse::<u64>() {
                    *l = format!("{key} = {}", n + value);
                }
                return;
            }
        }
    }
}

/// `--add <game path>`: adds the files named to a pack folder made earlier, without touching any other file. A file is written only
/// when the benchmark has it, the pack has it not and the installed game has it not or with other bytes; the manifest gets its
/// entry and its counters follow.
fn add_files(bench_root: &Path, game_root: &Path, out: &Path, adds: &[String]) -> Result<(), String> {
    let manifest_path = out.join("manifest.toml");
    let text = std::fs::read_to_string(&manifest_path).map_err(|e| format!("{}: {e} (--add needs a pack folder made by this tool)", manifest_path.display()))?;
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let bench_sq = SqPack::open(&bench_root.join("sqpack"));
    let game_sq = SqPack::open(&game_root.join("sqpack"));
    let files_dir = out.join("game");
    let mut tail = String::new();
    for raw in adds {
        let p = raw.trim().replace('\\', "/").trim_start_matches('/').to_ascii_lowercase();
        let target = p.split('/').fold(files_dir.clone(), |a, s| a.join(s));
        if target.exists() || text.contains(&format!("path = \"{p}\"")) {
            println!("{p}: already in the pack, left as it is");
            continue;
        }
        let b = bench_sq.read(&p).map_err(|e| format!("{p}: not readable in the benchmark ({e})"))?;
        let digest = sha(&b);
        let status = match game_sq.read(&p) {
            Ok(g) if sha(&g) == digest => {
                println!("{p}: identical in the installed game, not added");
                continue;
            }
            Ok(_) => Status::Modified,
            Err(_) => Status::New,
        };
        if let Some(d) = target.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        std::fs::write(&target, &b).map_err(|e| format!("{}: {e}", target.display()))?;
        let header = format!("[family.\"{}\"]", family_of(&p));
        bump(&mut lines, "[counts]", "candidates", 1);
        bump(&mut lines, "[counts]", "from_families", 1);
        bump(&mut lines, "[counts]", "kept", 1);
        bump(&mut lines, &header, "files", 1);
        bump(&mut lines, &header, "bytes", b.len() as u64);
        bump(&mut lines, &header, if matches!(status, Status::New) { "new" } else { "modified" }, 1);
        tail.push_str(&format!("\n[[file]]\npath = \"{p}\"\nsize = {}\nsha256 = \"{}\"\nstatus = \"{}\"\norigin = \"family\"\n", b.len(), hex(&digest), status.label()));
        println!("{p}: added ({} bytes, {})", b.len(), status.label());
    }
    let mut m = lines.join("\n");
    m.push('\n');
    m.push_str(&tail);
    std::fs::write(&manifest_path, m).map_err(|e| format!("manifest.toml: {e}"))
}

fn run_inner(args: &[String]) -> Result<(), String> {
    let (mut bench, mut game, mut out, mut traces, mut force) = (None::<PathBuf>, None::<PathBuf>, None::<PathBuf>, Vec::<PathBuf>::new(), false);
    let mut adds: Vec<String> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--bench" => bench = Some(PathBuf::from(arg_value(&mut it, a)?)),
            "--game" => game = Some(PathBuf::from(arg_value(&mut it, a)?)),
            "--out" => out = Some(PathBuf::from(arg_value(&mut it, a)?)),
            "--trace" => traces.push(PathBuf::from(arg_value(&mut it, a)?)),
            "--add" => adds.push(arg_value(&mut it, a)?),
            "--force" => force = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            other => return Err(format!("unknown option {other}")),
        }
    }
    let bench_root = bench.as_deref().and_then(game_dir).ok_or("--bench must name a folder that holds sqpack/ffxiv (the benchmark, or its game folder)")?;
    let game_root = match game.as_deref() {
        Some(g) => game_dir(g),
        None => std::env::var_os("XIVSIM_GAME_DIR").filter(|v| !v.is_empty()).and_then(|v| game_dir(Path::new(&v))).or_else(crate::locate::find_game),
    }
    .ok_or("--game must name the installed game folder")?;
    let out = out.ok_or("--out is required")?;
    if !adds.is_empty() {
        return add_files(&bench_root, &game_root, &out, &adds);
    }
    prepare_out(&out, force)?;

    let bench_sq = SqPack::open(&bench_root.join("sqpack"));
    let game_sq = SqPack::open(&game_root.join("sqpack"));

    let mut sel = Sel::default();
    families(&bench_sq, &mut sel);
    sheets(&bench_sq, &mut sel);
    let from_families = sel.map.len();
    references(&bench_sq, &mut sel);
    let from_references = sel.map.len() - from_families;
    let mut trace_lines = 0usize;
    let mut skipped_sheets: BTreeSet<String> = BTreeSet::new();
    for t in &traces {
        let text = std::fs::read_to_string(t).map_err(|e| format!("{}: {e}", t.display()))?;
        for line in text.lines() {
            let p = line.trim().replace('\\', "/").trim_start_matches('/').to_ascii_lowercase();
            if p.is_empty() {
                continue;
            }
            trace_lines += 1;
            // a sheet the creation does not need is not taken from the trace: the benchmark's sheets are stripped of most values
            if let Some(s) = sheet_of(&p) {
                if !is_creation_sheet(&s) {
                    skipped_sheets.insert(s);
                    continue;
                }
            }
            sel.add(&p, TRACE);
        }
    }
    if !traces.is_empty() {
        references(&bench_sq, &mut sel);
    }

    // compare, keep, write
    let mut kept: Vec<Kept> = Vec::new();
    let (mut same, mut absent, mut unreadable) = (0usize, 0usize, Vec::<String>::new());
    let files_dir = out.join("game");
    for (p, how) in &sel.map {
        let b = match bench_sq.read(p) {
            Ok(b) => b,
            Err(ReadError::NotFound) => {
                absent += 1;
                continue;
            }
            Err(e) => {
                unreadable.push(format!("{p}: {e}"));
                continue;
            }
        };
        let digest = sha(&b);
        let status = match game_sq.read(p) {
            Ok(g) if sha(&g) == digest => {
                same += 1;
                continue;
            }
            Ok(_) => Status::Modified,
            Err(ReadError::NotFound) => Status::New,
            // an entry of the installed game that cannot be read counts as different: the benchmark's file is kept
            Err(_) => Status::Modified,
        };
        let target = p.split('/').fold(files_dir.clone(), |a, s| a.join(s));
        if let Some(d) = target.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        std::fs::write(&target, &b).map_err(|e| format!("{}: {e}", target.display()))?;
        kept.push(Kept { path: p.clone(), size: b.len() as u64, sha: hex(&digest), status, how: *how });
    }

    let exe = bench_root.join("ffxiv_dx11.exe");
    let bench_date = std::fs::metadata(&exe).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| {
        let (y, m, dd) = civil_date((d.as_secs() / 86_400) as i64);
        format!("{y:04}-{m:02}-{dd:02}")
    });
    let bench_ver = std::fs::read_to_string(bench_root.join("ffxivgame.ver")).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let game_ver = std::fs::read_to_string(game_root.join("ffxivgame.ver")).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());

    // summary by family
    #[derive(Default)]
    struct Row {
        files: usize,
        bytes: u64,
        new: usize,
        modified: usize,
        trace_only: usize,
        trace_only_bytes: u64,
    }
    let mut rows: BTreeMap<&'static str, Row> = BTreeMap::new();
    for k in &kept {
        let r = rows.entry(family_of(&k.path)).or_default();
        r.files += 1;
        r.bytes += k.size;
        match k.status {
            Status::New => r.new += 1,
            Status::Modified => r.modified += 1,
        }
        if k.how & (FAMILY | REFERENCE) == 0 {
            r.trace_only += 1;
            r.trace_only_bytes += k.size;
        }
    }

    let mut m = String::new();
    m.push_str("# Written by `xivsim-extract chara-overlay`: the files of the pack, without their contents (docs/tech/chara-overlay.md).\nformat = 1\n\n[bench]\n");
    if let Some(d) = &bench_date {
        m.push_str(&format!("date = \"{d}\"    # date of the benchmark executable\n"));
    }
    if let Some(v) = &bench_ver {
        m.push_str(&format!("version = \"{v}\"\n"));
    }
    m.push_str("\n[game]\n");
    if let Some(v) = &game_ver {
        m.push_str(&format!("version = \"{v}\"    # the installed game this pack was compared with\n"));
    }
    m.push_str(&format!(
        "\n[counts]\ncandidates = {}\nfrom_families = {from_families}\nfrom_references = {from_references}\ntrace_lines = {trace_lines}\nidentical_to_game = {same}\nnot_in_benchmark = {absent}\nkept = {}\n",
        sel.map.len(),
        kept.len()
    ));
    for (name, r) in &rows {
        m.push_str(&format!(
            "\n[family.\"{name}\"]\nfiles = {}\nbytes = {}\nnew = {}\nmodified = {}\ntrace_only = {}\ntrace_only_bytes = {}\n",
            r.files, r.bytes, r.new, r.modified, r.trace_only, r.trace_only_bytes
        ));
    }
    if !skipped_sheets.is_empty() {
        m.push_str(&format!("\n[skipped]\n# sheets read through the overlay during the trace that the creation does not need (not taken)\nsheets = [{}]\n", skipped_sheets.iter().map(|s| format!("\"{s}\"")).collect::<Vec<_>>().join(", ")));
    }
    for k in &kept {
        m.push_str(&format!("\n[[file]]\npath = \"{}\"\nsize = {}\nsha256 = \"{}\"\nstatus = \"{}\"\norigin = \"{}\"\n", k.path, k.size, k.sha, k.status.label(), origin_label(k.how)));
    }
    std::fs::write(out.join("manifest.toml"), m).map_err(|e| format!("manifest.toml: {e}"))?;
    let pack_toml = out.join("pack.toml");
    if !pack_toml.exists() {
        let text = "# The 8.0 character files (new or different from the installed game) of the official benchmark: a local pack of raw game files,\n\
            # laid over the installed game by the sim when this folder sits next to the other packs (docs/tech/chara-overlay.md).\n\
            # game/ holds files of the game's publisher: never committed, never published. Regenerate with `xivsim-extract chara-overlay`.\n\
            format = 1\n\n[pack]\nid = \"chara_8.0\"\nversion = \"0.1.0\"\nengine = \"^0.1\"\nkind = \"chara\"\n";
        std::fs::write(&pack_toml, text).map_err(|e| format!("pack.toml: {e}"))?;
    }

    // report
    println!("candidates {} (families {from_families}, references {from_references}), trace lines {trace_lines}", sel.map.len());
    println!("identical to the game {same}, not in the benchmark {absent}, unreadable {}", unreadable.len());
    for u in unreadable.iter().take(10) {
        println!("  unreadable: {u}");
    }
    println!("{:<18} {:>7} {:>13} {:>6} {:>9} {:>11} {:>13}", "family", "files", "bytes", "new", "modified", "trace only", "trace bytes");
    let (mut tf, mut tb) = (0usize, 0u64);
    for (name, r) in &rows {
        println!("{name:<18} {:>7} {:>13} {:>6} {:>9} {:>11} {:>13}", r.files, r.bytes, r.new, r.modified, r.trace_only, r.trace_only_bytes);
        tf += r.files;
        tb += r.bytes;
    }
    println!("{:<18} {tf:>7} {tb:>13}", "total");
    if !skipped_sheets.is_empty() {
        println!("trace sheets not taken (not creation sheets): {}", skipped_sheets.iter().cloned().collect::<Vec<_>>().join(", "));
    }
    Ok(())
}

/// Makes `out` ready: absent or empty, or an earlier pack folder of this tool (it holds `manifest.toml`) when `force`.
fn prepare_out(out: &Path, force: bool) -> Result<(), String> {
    if out.exists() {
        let empty = std::fs::read_dir(out).map_err(|e| format!("{}: {e}", out.display()))?.next().is_none();
        if !empty {
            if !(force && out.join("manifest.toml").is_file()) {
                return Err(format!("{}: not empty (--force replaces a folder this tool wrote earlier)", out.display()));
            }
            // only what the tool writes: the game files and the manifest; pack.toml stays
            let g = out.join("game");
            if g.exists() {
                std::fs::remove_dir_all(&g).map_err(|e| format!("{}: {e}", g.display()))?;
            }
            std::fs::remove_file(out.join("manifest.toml")).map_err(|e| format!("manifest.toml: {e}"))?;
        }
    }
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_are_the_printable_runs_that_name_files() {
        let mut b = b"\0\0/mt_c0101f0001_fac_a.mtrl\0skin.shpk\0abc\0chara/human/c0101/obj/face/f0001/texture/--x_n.tex\0".to_vec();
        b.extend_from_slice(b"\x01\x02/ignored.bin\0");
        assert_eq!(scan_refs(&b), vec!["/mt_c0101f0001_fac_a.mtrl", "skin.shpk", "chara/human/c0101/obj/face/f0001/texture/--x_n.tex"]);
    }

    #[test]
    fn a_material_name_gives_its_set() {
        assert_eq!(material_set("mt_c0101f0001_fac_a.mtrl"), Some(("0101".into(), 'f', "0001".into(), "fac_a".into())));
        assert_eq!(material_set("mt_c0101b0001_a.mtrl"), Some(("0101".into(), 'b', "0001".into(), "a".into())));
        assert_eq!(material_set("other.mtrl"), None);
    }

    #[test]
    fn sheets_and_families_are_told_by_path() {
        assert_eq!(sheet_of("exd/lobby_0_en.exd").as_deref(), Some("lobby"));
        assert_eq!(sheet_of("exd/cmtlooks2base.exh").as_deref(), Some("cmtlooks2base"));
        assert_eq!(sheet_of("exd/item_0.exd").as_deref(), Some("item"));
        assert!(is_creation_sheet("cmtlooks2face") && is_creation_sheet("charamakecustomize") && !is_creation_sheet("item"));
        assert_eq!(family_of("chara/human/c0101/obj/hair/h0172/model/c0101h0172_hir.mdl"), "hair");
        assert_eq!(family_of("chara/human/c0101/skeleton/face/f0001/skl_c0101f0001.sklb"), "skeletons");
        assert_eq!(family_of("shader/sm5/shpk/skin.shpk"), "shaders");
    }

    #[test]
    fn a_sheet_header_gives_its_pages_and_the_list_its_names() {
        let mut h = vec![0u8; 0x20 + 2 * 4 + 2 * 8];
        h[..4].copy_from_slice(b"EXHF");
        h[8..10].copy_from_slice(&2u16.to_be_bytes());
        h[10..12].copy_from_slice(&2u16.to_be_bytes());
        h[0x28..0x2C].copy_from_slice(&0u32.to_be_bytes());
        h[0x30..0x34].copy_from_slice(&500u32.to_be_bytes());
        assert_eq!(exh_pages(&h), vec![0, 500]);
        assert_eq!(sheet_names("EXLT,2\nLobby,1\n#Gone,-1\nCMTLooks2,3\n"), vec!["lobby".to_string(), "cmtlooks2".to_string()]);
    }

    #[test]
    fn days_give_dates() {
        assert_eq!(civil_date(0), (1970, 1, 1));
        assert_eq!(civil_date(20_453), (2025, 12, 31));
        assert_eq!(civil_date(20_454), (2026, 1, 1));
    }
}
